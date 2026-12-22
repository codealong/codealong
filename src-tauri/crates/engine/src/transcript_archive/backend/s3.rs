//! S3 and S3-compatible (Cloudflare R2, MinIO, Backblaze B2) archive backend.
//!
//! Uses pure-Rust SigV4 (`sigv4.rs`) over `reqwest`. Supports single-shot `PUT` (up to 50 MiB)
//! with `If-None-Match: *` for immutable write-only uploads, and standard S3 Multipart Upload
//! for larger objects (validating `<CompleteMultipartUploadResult>` on 2xx responses since S3
//! can return HTTP 200 with an embedded `<Error>`). Credentials come from the OS keychain
//! (`os/secrets.rs`, encoded as quote-safe `v1:<base64url>`), `aws configure export-credentials`
//! (AWS SSO / STS, zero static keys), or `AWS_*` env vars.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use reqwest::Method;
use serde::{Deserialize, Serialize};
use url::Url;

use super::sigv4::{sign_request, uri_encode, AwsCredentials};
use super::{sanitize_diagnostic, send_request, validate_key, Backend};
use crate::config::{ArchiveAuth, ArchiveTargetCfg};
use crate::os::secrets;
use crate::procs;
use crate::util::now_ms;

const MULTIPART_THRESHOLD: usize = 50 * 1024 * 1024;
const PART_SIZE: usize = 16 * 1024 * 1024;
const KEYCHAIN_PREFIX: &str = "v1:";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct StoredKeychainCreds {
    access_key_id: String,
    secret_access_key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    session_token: Option<String>,
}

struct CachedCreds {
    creds: AwsCredentials,
    expires_at: Instant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CompleteOutcome {
    Uploaded,
    AlreadyExists,
}

pub struct S3Backend {
    target: ArchiveTargetCfg,
    base_url: Url,
    region: String,
    path_style: bool,
    cached: Mutex<Option<CachedCreds>>,
}

impl S3Backend {
    pub fn new(target: &ArchiveTargetCfg) -> Result<Self> {
        let bucket = target.bucket.trim();
        let region = target.region.as_deref().map(str::trim).filter(|s| !s.is_empty()).unwrap_or("us-east-1").to_string();
        let (base_url, path_style) = match target.endpoint.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(ep) => {
                let url = Url::parse(ep).with_context(|| format!("invalid S3 endpoint {ep:?}"))?;
                (url, true)
            }
            None if target.path_style => (Url::parse(&format!("https://s3.{region}.amazonaws.com"))?, true),
            None => (Url::parse(&format!("https://{bucket}.s3.{region}.amazonaws.com"))?, false),
        };
        Ok(Self { target: target.clone(), base_url, region, path_style, cached: Mutex::new(None) })
    }

    fn host_header(&self) -> Result<String> {
        let host = self.base_url.host_str().ok_or_else(|| anyhow!("S3 endpoint missing host"))?;
        Ok(match self.base_url.port() {
            Some(port) => format!("{host}:{port}"),
            None => host.to_string(),
        })
    }

    fn object_path(&self, key: &str) -> String {
        let base_path = self.base_url.path().trim_end_matches('/');
        let encoded_key = uri_encode(key, false);
        if self.path_style {
            format!("{base_path}/{}/{encoded_key}", uri_encode(self.target.bucket.trim(), true))
        } else {
            format!("{base_path}/{encoded_key}")
        }
    }

    fn request_url(&self, canonical_uri: &str, query: &[(String, String)]) -> String {
        let origin = format!("{}://{}", self.base_url.scheme(), self.host_header().unwrap_or_default());
        if query.is_empty() {
            format!("{origin}{canonical_uri}")
        } else {
            let qs: Vec<String> = query.iter().map(|(k, v)| format!("{}={}", uri_encode(k, true), uri_encode(v, true))).collect();
            format!("{origin}{canonical_uri}?{}", qs.join("&"))
        }
    }

    fn credentials(&self) -> Result<AwsCredentials> {
        if let Ok(guard) = self.cached.lock() {
            if let Some(c) = guard.as_ref().filter(|c| Instant::now() < c.expires_at) {
                return Ok(c.creds.clone());
            }
        }
        let (creds, ttl) = match self.target.effective_auth() {
            ArchiveAuth::Keychain => (read_keychain_creds(&self.target)?, Duration::from_secs(300)),
            ArchiveAuth::AwsCli => read_aws_cli_creds(self.target.aws_profile.as_deref())?,
            ArchiveAuth::Env => (read_env_creds()?, Duration::from_secs(300)),
            other => bail!("S3 target {} does not support auth {:?}", self.target.name, other.as_str()),
        };
        if let Ok(mut guard) = self.cached.lock() {
            *guard = Some(CachedCreds { creds: creds.clone(), expires_at: Instant::now() + ttl });
        }
        Ok(creds)
    }

    fn clear_cached_creds(&self) {
        if let Ok(mut guard) = self.cached.lock() {
            *guard = None;
        }
    }

    fn put_single(&self, key: &str, bytes: &[u8], content_type: &str, immutable: bool) -> Result<()> {
        let creds = self.credentials()?;
        let host = self.host_header()?;
        let uri = self.object_path(key);
        let mut extra = vec![("content-type".to_string(), content_type.to_string())];
        if immutable {
            extra.push(("if-none-match".to_string(), "*".to_string()));
        }
        let headers = sign_request("PUT", &host, &uri, &[], &extra, bytes, &self.region, "s3", &creds, now_ms() / 1000);
        let url = self.request_url(&uri, &[]);
        let reply = send_request(Method::PUT, &url, &headers, bytes.to_vec(), None)?;
        if (200..300).contains(&reply.status) || (immutable && reply.status == 412) {
            return Ok(());
        }
        if matches!(reply.status, 401 | 403) {
            self.clear_cached_creds();
        }
        bail!("S3 PUT {} failed ({}): {}", key, reply.status, sanitize_diagnostic(&reply.body));
    }

    fn put_multipart(&self, key: &str, bytes: &[u8], content_type: &str, immutable: bool) -> Result<()> {
        let creds = self.credentials()?;
        let host = self.host_header()?;
        let uri = self.object_path(key);

        // 1. InitiateMultipartUpload
        let init_q = vec![("uploads".to_string(), String::new())];
        let init_hdrs = sign_request("POST", &host, &uri, &init_q, &[("content-type".into(), content_type.into())], b"", &self.region, "s3", &creds, now_ms() / 1000);
        let init_reply = send_request(Method::POST, &self.request_url(&uri, &init_q), &init_hdrs, Vec::new(), None)?;
        if !(200..300).contains(&init_reply.status) {
            if matches!(init_reply.status, 401 | 403) {
                self.clear_cached_creds();
            }
            bail!("S3 initiate multipart {} failed ({}): {}", key, init_reply.status, sanitize_diagnostic(&init_reply.body));
        }
        let upload_id = extract_xml_tag(&init_reply.body, "UploadId").ok_or_else(|| anyhow!("S3 multipart response missing <UploadId>"))?;

        // 2. Upload parts
        let mut etags: Vec<(usize, String)> = Vec::new();
        for (idx, chunk) in bytes.chunks(PART_SIZE).enumerate() {
            let part_num = idx + 1;
            let q = vec![("partNumber".into(), part_num.to_string()), ("uploadId".into(), upload_id.clone())];
            let hdrs = sign_request("PUT", &host, &uri, &q, &[], chunk, &self.region, "s3", &creds, now_ms() / 1000);
            let r = match send_request(Method::PUT, &self.request_url(&uri, &q), &hdrs, chunk.to_vec(), None) {
                Ok(r) => r,
                Err(e) => {
                    let _ = self.abort_multipart(&uri, &host, &upload_id, &creds);
                    return Err(e);
                }
            };
            if !(200..300).contains(&r.status) {
                let _ = self.abort_multipart(&uri, &host, &upload_id, &creds);
                bail!("S3 part {part_num} of {key} failed ({}): {}", r.status, sanitize_diagnostic(&r.body));
            }
            let Some(etag) = r.headers.get("etag").cloned() else {
                let _ = self.abort_multipart(&uri, &host, &upload_id, &creds);
                bail!("S3 part {part_num} missing ETag");
            };
            etags.push((part_num, etag));
        }

        // 3. CompleteMultipartUpload
        let mut xml = String::from("<CompleteMultipartUpload>");
        for (n, etag) in etags {
            xml.push_str(&format!("<Part><PartNumber>{n}</PartNumber><ETag>{etag}</ETag></Part>"));
        }
        xml.push_str("</CompleteMultipartUpload>");
        let q = vec![("uploadId".into(), upload_id.clone())];
        let mut complete_extra = vec![("content-type".into(), "application/xml".into())];
        if immutable {
            complete_extra.push(("if-none-match".into(), "*".into()));
        }
        let hdrs = sign_request("POST", &host, &uri, &q, &complete_extra, xml.as_bytes(), &self.region, "s3", &creds, now_ms() / 1000);
        let r = match send_request(Method::POST, &self.request_url(&uri, &q), &hdrs, xml.into_bytes(), None) {
            Ok(r) => r,
            Err(e) => {
                let _ = self.abort_multipart(&uri, &host, &upload_id, &creds);
                return Err(e);
            }
        };
        match validate_complete_multipart_response(key, r.status, &r.body, immutable) {
            Ok(CompleteOutcome::Uploaded) => Ok(()),
            Ok(CompleteOutcome::AlreadyExists) => {
                let _ = self.abort_multipart(&uri, &host, &upload_id, &creds);
                Ok(())
            }
            Err(e) => {
                if matches!(r.status, 401 | 403) {
                    self.clear_cached_creds();
                }
                let _ = self.abort_multipart(&uri, &host, &upload_id, &creds);
                Err(e)
            }
        }
    }

    fn abort_multipart(&self, uri: &str, host: &str, upload_id: &str, creds: &AwsCredentials) -> Result<()> {
        let q = vec![("uploadId".into(), upload_id.to_string())];
        let hdrs = sign_request("DELETE", host, uri, &q, &[], b"", &self.region, "s3", creds, now_ms() / 1000);
        let _ = send_request(Method::DELETE, &self.request_url(uri, &q), &hdrs, Vec::new(), Some(Duration::from_secs(15)));
        Ok(())
    }
}

/// Validates an S3 `CompleteMultipartUpload` HTTP response. S3 may return HTTP 200 with an
/// embedded `<Error>` XML body or truncated payload; only a complete `<CompleteMultipartUploadResult>`
/// with an `<ETag>` counts as uploaded.
fn validate_complete_multipart_response(key: &str, status: u16, body: &str, immutable: bool) -> Result<CompleteOutcome> {
    if immutable && status == 412 {
        return Ok(CompleteOutcome::AlreadyExists);
    }
    if !(200..300).contains(&status) {
        bail!("S3 complete multipart {key} failed ({status}): {}", sanitize_diagnostic(body));
    }
    if body.contains("<Error>") {
        let code = extract_xml_tag(body, "Code").unwrap_or_else(|| "Unknown".into());
        let msg = extract_xml_tag(body, "Message").unwrap_or_else(|| sanitize_diagnostic(body));
        bail!("S3 complete multipart {key} returned embedded error {code}: {msg}");
    }
    if !body.contains("<CompleteMultipartUploadResult")
        || !body.contains("</CompleteMultipartUploadResult>")
        || extract_xml_tag(body, "ETag").filter(|s| !s.is_empty()).is_none()
    {
        bail!("S3 complete multipart {key} returned incomplete response: {}", sanitize_diagnostic(body));
    }
    Ok(CompleteOutcome::Uploaded)
}

impl Backend for S3Backend {
    fn put_object(&self, key: &str, bytes: &[u8], content_type: &str, immutable: bool) -> Result<()> {
        validate_key(key)?;
        if bytes.len() > MULTIPART_THRESHOLD {
            self.put_multipart(key, bytes, content_type, immutable)
        } else {
            self.put_single(key, bytes, content_type, immutable)
        }
    }

    fn test_access(&self) -> Result<String> {
        let pfx = self.target.prefix.trim().trim_matches('/');
        let key = if pfx.is_empty() {
            format!("_probes/probe-{}.json", now_ms())
        } else {
            format!("{pfx}/_probes/probe-{}.json", now_ms())
        };
        self.put_single(&key, br#"{"ok":true}"#, "application/json", true)?;
        Ok(format!("Uploaded probe to s3://{}/{key}", self.target.bucket.trim()))
    }
}

/// Encodes credentials in a quote-safe, whitespace-free representation (`v1:<base64url>`) so
/// macOS `security -i` (which interpolates the secret inside double quotes) round-trips cleanly.
fn encode_keychain_creds(payload: &StoredKeychainCreds) -> Result<String> {
    let json = serde_json::to_string(payload)?;
    Ok(format!("{KEYCHAIN_PREFIX}{}", data_encoding::BASE64URL_NOPAD.encode(json.as_bytes())))
}

fn decode_keychain_creds(raw: &str) -> Result<StoredKeychainCreds> {
    let trimmed = raw.trim();
    if let Some(b64) = trimmed.strip_prefix(KEYCHAIN_PREFIX) {
        let bytes = data_encoding::BASE64URL_NOPAD.decode(b64.as_bytes()).context("stored S3 credentials in keychain have invalid base64")?;
        return serde_json::from_slice(&bytes).context("stored S3 credentials in keychain are malformed");
    }
    serde_json::from_str(trimmed).context("stored S3 credentials in keychain are malformed")
}

/// Saves S3 access credentials for `target` in the OS secret store (`os/secrets.rs`).
pub fn save_keychain_creds(target: &ArchiveTargetCfg, access_key_id: &str, secret_access_key: &str, session_token: Option<&str>) -> Result<()> {
    let payload = StoredKeychainCreds {
        access_key_id: access_key_id.trim().to_string(),
        secret_access_key: secret_access_key.trim().to_string(),
        session_token: session_token.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()),
    };
    let encoded = encode_keychain_creds(&payload)?;
    secrets::save(&target.keychain_service(), &encoded)
}

pub fn delete_keychain_creds(target: &ArchiveTargetCfg) {
    secrets::delete(&target.keychain_service());
}

pub fn has_credentials(target: &ArchiveTargetCfg) -> bool {
    match target.effective_auth() {
        ArchiveAuth::Keychain => secrets::has(&target.keychain_service()),
        ArchiveAuth::AwsCli => true,
        ArchiveAuth::Env => std::env::var("AWS_ACCESS_KEY_ID").is_ok() && std::env::var("AWS_SECRET_ACCESS_KEY").is_ok(),
        _ => false,
    }
}

fn read_keychain_creds(target: &ArchiveTargetCfg) -> Result<AwsCredentials> {
    let raw = secrets::read(&target.keychain_service())
        .ok_or_else(|| anyhow!("No S3 credentials stored for target {:?}; run `codealong archive auth {}`.", target.name, target.name))?;
    let parsed = decode_keychain_creds(&raw)?;
    Ok(AwsCredentials { access_key_id: parsed.access_key_id, secret_access_key: parsed.secret_access_key, session_token: parsed.session_token })
}

fn read_env_creds() -> Result<AwsCredentials> {
    let access_key_id = std::env::var("AWS_ACCESS_KEY_ID").context("AWS_ACCESS_KEY_ID is not set")?;
    let secret_access_key = std::env::var("AWS_SECRET_ACCESS_KEY").context("AWS_SECRET_ACCESS_KEY is not set")?;
    let session_token = std::env::var("AWS_SESSION_TOKEN").ok().filter(|s| !s.is_empty());
    Ok(AwsCredentials { access_key_id, secret_access_key, session_token })
}

fn read_aws_cli_creds(profile: Option<&str>) -> Result<(AwsCredentials, Duration)> {
    let mut args = vec!["configure", "export-credentials", "--format", "process"];
    if let Some(p) = profile.map(str::trim).filter(|s| !s.is_empty()) {
        args.push("--profile");
        args.push(p);
    }
    let out = procs::run_background("aws", &args, None, Duration::from_secs(15)).context("running `aws configure export-credentials`")?;
    let v: serde_json::Value = serde_json::from_str(&out).context("parsing `aws configure export-credentials` JSON")?;
    let access_key_id = v.get("AccessKeyId").and_then(|s| s.as_str()).ok_or_else(|| anyhow!("missing AccessKeyId"))?.to_string();
    let secret_access_key = v.get("SecretAccessKey").and_then(|s| s.as_str()).ok_or_else(|| anyhow!("missing SecretAccessKey"))?.to_string();
    let session_token = v.get("SessionToken").and_then(|s| s.as_str()).map(String::from);
    Ok((AwsCredentials { access_key_id, secret_access_key, session_token }, Duration::from_secs(10 * 60)))
}

fn extract_xml_tag(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = xml.find(&open)? + open.len();
    let end = xml[start..].find(&close)?;
    Some(xml[start..start + end].trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keychain_payload_encoding_is_quote_safe_and_round_trips() {
        let orig = StoredKeychainCreds {
            access_key_id: "AKIA123".into(),
            secret_access_key: "sec\"ret\\with spaces+=/".into(),
            session_token: Some("tok\"en".into()),
        };
        let encoded = encode_keychain_creds(&orig).unwrap();
        assert!(encoded.starts_with("v1:"));
        assert!(!encoded.contains('"') && !encoded.contains('\\') && !encoded.contains(' ') && !encoded.contains('\n'), "{encoded}");
        assert_eq!(decode_keychain_creds(&encoded).unwrap(), orig);
    }

    #[test]
    fn complete_multipart_rejects_embedded_200_error_and_truncated_body_while_allowing_412() {
        let ok_xml = r#"<?xml version="1.0" encoding="UTF-8"?><CompleteMultipartUploadResult><Bucket>b</Bucket><Key>k</Key><ETag>"abc-2"</ETag></CompleteMultipartUploadResult>"#;
        assert_eq!(validate_complete_multipart_response("k", 200, ok_xml, true).unwrap(), CompleteOutcome::Uploaded);

        assert_eq!(validate_complete_multipart_response("k", 412, "", true).unwrap(), CompleteOutcome::AlreadyExists);

        let err_200 = r#"<?xml version="1.0" encoding="UTF-8"?><Error><Code>InternalError</Code><Message>Try again</Message></Error>"#;
        assert!(validate_complete_multipart_response("k", 200, err_200, true).unwrap_err().to_string().contains("InternalError"));

        let truncated = r#"<?xml version="1.0"?><CompleteMultipartUploadResult><Bucket>b</Bucket>"#;
        assert!(validate_complete_multipart_response("k", 200, truncated, true).unwrap_err().to_string().contains("incomplete"));

        let truncated_after_etag = r#"<?xml version="1.0"?><CompleteMultipartUploadResult><ETag>"abc-2"</ETag>"#;
        assert!(validate_complete_multipart_response("k", 200, truncated_after_etag, true).unwrap_err().to_string().contains("incomplete"));
    }
}
