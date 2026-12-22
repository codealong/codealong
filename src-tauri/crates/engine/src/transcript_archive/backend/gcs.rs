//! Google Cloud Storage (GCS) archive backend.
//!
//! Uploads via the GCS JSON API (`uploadType=media` up to 5 MiB, `uploadType=resumable` above)
//! with `ifGenerationMatch=0` for immutable write-only safety (`roles/storage.objectCreator`).
//! Supports zero-static-key auth via Application Default Credentials (`adc`, with optional
//! service-account impersonation via IAM Credentials API) or `gcloud auth print-access-token`
//! (`gcloud`), plus explicit `service_account` JSON keys (RS256 via `ring`) and `env` tokens.

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use reqwest::Method;
use ring::rand::SystemRandom;
use ring::signature::{RsaKeyPair, RSA_PKCS1_SHA256};
use serde_json::{json, Value};

use super::{sanitize_diagnostic, send_request, validate_key, Backend};
use crate::config::{ArchiveAuth, ArchiveTargetCfg};
use crate::procs;
use crate::util::{expand, home, now_ms};

const RESUMABLE_THRESHOLD: usize = 5 * 1024 * 1024;
const GCS_SCOPE: &str = "https://www.googleapis.com/auth/devstorage.read_write";
/// IAM Credentials `generateAccessToken` requires `cloud-platform` (or `iam`) on the *source*
/// token; the impersonated destination token still requests strictly `GCS_SCOPE`.
const IMPERSONATE_SOURCE_SCOPE: &str = "https://www.googleapis.com/auth/cloud-platform";

struct CachedToken {
    token: String,
    expires_at: Instant,
}

pub struct GcsBackend {
    target: ArchiveTargetCfg,
    cached: Mutex<Option<CachedToken>>,
}

impl GcsBackend {
    pub fn new(target: &ArchiveTargetCfg) -> Result<Self> {
        if target.bucket.trim().is_empty() {
            bail!("GCS target {} needs a bucket name.", target.name);
        }
        Ok(Self { target: target.clone(), cached: Mutex::new(None) })
    }

    fn access_token(&self) -> Result<String> {
        if let Ok(guard) = self.cached.lock() {
            if let Some(c) = guard.as_ref().filter(|c| Instant::now() < c.expires_at) {
                return Ok(c.token.clone());
            }
        }
        let impersonate_sa_email = self.target.impersonate_service_account.as_deref().map(str::trim).filter(|s| !s.is_empty());
        let source_scope = source_token_scope(impersonate_sa_email.is_some());
        let (mut token, mut ttl) = match self.target.effective_auth() {
            ArchiveAuth::Adc => token_from_adc(source_scope)?,
            ArchiveAuth::Gcloud => token_from_gcloud(self.target.gcloud_account.as_deref(), impersonate_sa_email)?,
            ArchiveAuth::ServiceAccount => {
                let path = self.target.credentials_file.as_deref().ok_or_else(|| anyhow!("GCS target {} missing credentials_file", self.target.name))?;
                token_from_service_account_file(&expand(path), source_scope)?
            }
            ArchiveAuth::Env => {
                let t = std::env::var("GCS_ACCESS_TOKEN").or_else(|_| std::env::var("GOOGLE_OAUTH_ACCESS_TOKEN")).context("GCS_ACCESS_TOKEN is not set")?;
                (t, Duration::from_secs(300))
            }
            other => bail!("GCS target {} does not support auth {:?}", self.target.name, other.as_str()),
        };

        if !matches!(self.target.effective_auth(), ArchiveAuth::Gcloud) {
            if let Some(sa) = impersonate_sa_email {
                let (imp_tok, imp_ttl) = impersonate_sa(&token, sa, self.target.project_id.as_deref())?;
                token = imp_tok;
                ttl = imp_ttl;
            }
        }

        if let Ok(mut guard) = self.cached.lock() {
            *guard = Some(CachedToken { token: token.clone(), expires_at: Instant::now() + ttl });
        }
        Ok(token)
    }

    fn clear_cached_token(&self) {
        if let Ok(mut guard) = self.cached.lock() {
            *guard = None;
        }
    }

    fn common_headers(&self, token: &str, content_type: &str) -> Vec<(String, String)> {
        let mut h = vec![
            ("authorization".into(), format!("Bearer {token}")),
            ("content-type".into(), content_type.to_string()),
        ];
        if let Some(proj) = self.target.project_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            h.push(("x-goog-user-project".into(), proj.to_string()));
        }
        h
    }

    fn put_media(&self, key: &str, bytes: &[u8], content_type: &str, immutable: bool) -> Result<()> {
        let token = self.access_token()?;
        let bucket = urlencoding::encode(self.target.bucket.trim());
        let name = urlencoding::encode(key);
        let pre = if immutable { "&ifGenerationMatch=0" } else { "" };
        let url = format!("https://storage.googleapis.com/upload/storage/v1/b/{bucket}/o?uploadType=media&name={name}{pre}");
        let hdrs = self.common_headers(&token, content_type);
        let reply = send_request(Method::POST, &url, &hdrs, bytes.to_vec(), None)?;
        if (200..300).contains(&reply.status) || (immutable && reply.status == 412) {
            return Ok(());
        }
        if reply.status == 401 {
            self.clear_cached_token();
        }
        bail!("GCS upload {key} failed ({}): {}", reply.status, sanitize_diagnostic(&reply.body));
    }

    fn put_resumable(&self, key: &str, bytes: &[u8], content_type: &str, immutable: bool) -> Result<()> {
        let token = self.access_token()?;
        let bucket = urlencoding::encode(self.target.bucket.trim());
        let name = urlencoding::encode(key);
        let pre = if immutable { "&ifGenerationMatch=0" } else { "" };
        let init_url = format!("https://storage.googleapis.com/upload/storage/v1/b/{bucket}/o?uploadType=resumable&name={name}{pre}");
        let mut init_hdrs = self.common_headers(&token, "application/json; charset=UTF-8");
        init_hdrs.push(("x-upload-content-type".into(), content_type.to_string()));
        init_hdrs.push(("x-upload-content-length".into(), bytes.len().to_string()));
        let init_reply = send_request(Method::POST, &init_url, &init_hdrs, b"{}".to_vec(), Some(Duration::from_secs(30)))?;
        if immutable && init_reply.status == 412 {
            return Ok(());
        }
        if !(200..300).contains(&init_reply.status) {
            if init_reply.status == 401 {
                self.clear_cached_token();
            }
            bail!("GCS resumable init {key} failed ({}): {}", init_reply.status, sanitize_diagnostic(&init_reply.body));
        }
        let upload_uri = init_reply.headers.get("location").ok_or_else(|| anyhow!("GCS resumable response missing Location header"))?;
        let put_hdrs = vec![("content-type".into(), content_type.to_string())];
        let put_reply = send_request(Method::PUT, upload_uri, &put_hdrs, bytes.to_vec(), Some(Duration::from_secs(300)))
            .map_err(|e| anyhow!("GCS resumable upload {key} transport error: {}", sanitize_diagnostic(&e.to_string())))?;
        if (200..300).contains(&put_reply.status) || (immutable && put_reply.status == 412) {
            return Ok(());
        }
        bail!("GCS resumable upload {key} failed ({}): {}", put_reply.status, sanitize_diagnostic(&put_reply.body));
    }
}

fn source_token_scope(impersonating: bool) -> &'static str {
    if impersonating {
        IMPERSONATE_SOURCE_SCOPE
    } else {
        GCS_SCOPE
    }
}

impl Backend for GcsBackend {
    fn put_object(&self, key: &str, bytes: &[u8], content_type: &str, immutable: bool) -> Result<()> {
        validate_key(key)?;
        if bytes.len() > RESUMABLE_THRESHOLD {
            self.put_resumable(key, bytes, content_type, immutable)
        } else {
            self.put_media(key, bytes, content_type, immutable)
        }
    }

    fn test_access(&self) -> Result<String> {
        let pfx = self.target.prefix.trim().trim_matches('/');
        let key = if pfx.is_empty() {
            format!("_probes/probe-{}.json", now_ms())
        } else {
            format!("{pfx}/_probes/probe-{}.json", now_ms())
        };
        self.put_media(&key, br#"{"ok":true}"#, "application/json", true)?;
        Ok(format!("Uploaded probe to gs://{}/{key}", self.target.bucket.trim()))
    }
}

fn adc_path() -> Option<PathBuf> {
    if let Ok(env) = std::env::var("GOOGLE_APPLICATION_CREDENTIALS") {
        let p = PathBuf::from(env);
        if p.is_file() {
            return Some(p);
        }
    }
    let default = home().join(".config/gcloud/application_default_credentials.json");
    default.is_file().then_some(default)
}

pub fn has_credentials(target: &ArchiveTargetCfg) -> bool {
    match target.effective_auth() {
        ArchiveAuth::Adc => adc_path().is_some(),
        ArchiveAuth::Gcloud => true,
        ArchiveAuth::ServiceAccount => target.credentials_file.as_deref().is_some_and(|p| expand(p).is_file()),
        ArchiveAuth::Env => std::env::var("GCS_ACCESS_TOKEN").or_else(|_| std::env::var("GOOGLE_OAUTH_ACCESS_TOKEN")).is_ok(),
        _ => false,
    }
}

fn token_from_gcloud(account: Option<&str>, impersonate: Option<&str>) -> Result<(String, Duration)> {
    let mut args = vec!["auth", "print-access-token"];
    let acc_flag;
    if let Some(a) = account.map(str::trim).filter(|s| !s.is_empty()) {
        acc_flag = format!("--account={a}");
        args.push(&acc_flag);
    }
    let imp_flag;
    if let Some(sa) = impersonate.map(str::trim).filter(|s| !s.is_empty()) {
        imp_flag = format!("--impersonate-service-account={sa}");
        args.push(&imp_flag);
    }
    let out = procs::run_background("gcloud", &args, None, Duration::from_secs(20)).context("running `gcloud auth print-access-token`")?;
    let tok = out.trim().to_string();
    if tok.is_empty() {
        bail!("`gcloud auth print-access-token` returned an empty token.");
    }
    Ok((tok, Duration::from_secs(40 * 60)))
}

fn token_from_adc(scope: &str) -> Result<(String, Duration)> {
    let path = adc_path().ok_or_else(|| anyhow!("No Google Application Default Credentials found; run `gcloud auth application-default login` or switch auth = \"gcloud\"."))?;
    let text = std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    let v: Value = serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
    match v.get("type").and_then(Value::as_str) {
        Some("authorized_user") => refresh_authorized_user(&v),
        Some("service_account") => token_from_service_account_json(&v, scope),
        other => bail!("Unsupported ADC credential type {other:?} in {}; try auth = \"gcloud\".", path.display()),
    }
}

fn refresh_authorized_user(v: &Value) -> Result<(String, Duration)> {
    let client_id = v.get("client_id").and_then(Value::as_str).ok_or_else(|| anyhow!("ADC missing client_id"))?;
    let client_secret = v.get("client_secret").and_then(Value::as_str).ok_or_else(|| anyhow!("ADC missing client_secret"))?;
    let refresh_token = v.get("refresh_token").and_then(Value::as_str).ok_or_else(|| anyhow!("ADC missing refresh_token"))?;
    let body = format!(
        "client_id={}&client_secret={}&refresh_token={}&grant_type=refresh_token",
        urlencoding::encode(client_id),
        urlencoding::encode(client_secret),
        urlencoding::encode(refresh_token),
    );
    let hdrs = vec![("content-type".into(), "application/x-www-form-urlencoded".into())];
    let reply = send_request(Method::POST, "https://oauth2.googleapis.com/token", &hdrs, body.into_bytes(), Some(Duration::from_secs(20)))?;
    if !(200..300).contains(&reply.status) {
        bail!("Google OAuth token refresh failed ({}): {}", reply.status, sanitize_diagnostic(&reply.body));
    }
    parse_oauth_reply(&reply.body)
}

fn token_from_service_account_file(path: &std::path::Path, scope: &str) -> Result<(String, Duration)> {
    let text = std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let v: Value = serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
    token_from_service_account_json(&v, scope)
}

fn token_from_service_account_json(v: &Value, scope: &str) -> Result<(String, Duration)> {
    let email = v.get("client_email").and_then(Value::as_str).ok_or_else(|| anyhow!("service account JSON missing client_email"))?;
    let pem = v.get("private_key").and_then(Value::as_str).ok_or_else(|| anyhow!("service account JSON missing private_key"))?;
    let token_uri = v.get("token_uri").and_then(Value::as_str).unwrap_or("https://oauth2.googleapis.com/token");
    let der = decode_pem_pkcs8(pem)?;
    let key_pair = RsaKeyPair::from_pkcs8(&der).map_err(|_| anyhow!("invalid PKCS#8 RSA private key in service account JSON"))?;
    let iat = now_ms() / 1000;
    let exp = iat + 3600;
    let header = data_encoding::BASE64URL_NOPAD.encode(br#"{"alg":"RS256","typ":"JWT"}"#);
    let claims_json = json!({ "iss": email, "scope": scope, "aud": token_uri, "iat": iat, "exp": exp }).to_string();
    let claims = data_encoding::BASE64URL_NOPAD.encode(claims_json.as_bytes());
    let signing_input = format!("{header}.{claims}");
    let mut sig = vec![0u8; key_pair.public().modulus_len()];
    key_pair
        .sign(&RSA_PKCS1_SHA256, &SystemRandom::new(), signing_input.as_bytes(), &mut sig)
        .map_err(|_| anyhow!("failed signing service account JWT"))?;
    let assertion = format!("{signing_input}.{}", data_encoding::BASE64URL_NOPAD.encode(&sig));
    let body = format!(
        "grant_type={}&assertion={}",
        urlencoding::encode("urn:ietf:params:oauth:grant-type:jwt-bearer"),
        urlencoding::encode(&assertion),
    );
    let hdrs = vec![("content-type".into(), "application/x-www-form-urlencoded".into())];
    let reply = send_request(Method::POST, token_uri, &hdrs, body.into_bytes(), Some(Duration::from_secs(20)))?;
    if !(200..300).contains(&reply.status) {
        bail!("Google service account token exchange failed ({}): {}", reply.status, sanitize_diagnostic(&reply.body));
    }
    parse_oauth_reply(&reply.body)
}

fn impersonate_sa(source_token: &str, service_account: &str, project_id: Option<&str>) -> Result<(String, Duration)> {
    let sa = urlencoding::encode(service_account);
    let url = format!("https://iamcredentials.googleapis.com/v1/projects/-/serviceAccounts/{sa}:generateAccessToken");
    let body = json!({ "scope": [GCS_SCOPE], "lifetime": "3600s" }).to_string();
    let mut hdrs = vec![
        ("authorization".into(), format!("Bearer {source_token}")),
        ("content-type".into(), "application/json".into()),
    ];
    if let Some(proj) = project_id.map(str::trim).filter(|s| !s.is_empty()) {
        hdrs.push(("x-goog-user-project".into(), proj.to_string()));
    }
    let reply = send_request(Method::POST, &url, &hdrs, body.into_bytes(), Some(Duration::from_secs(20)))?;
    if !(200..300).contains(&reply.status) {
        bail!("GCS impersonation of {service_account} failed ({}): {}", reply.status, sanitize_diagnostic(&reply.body));
    }
    let v: Value = serde_json::from_str(&reply.body).context("parsing IAM generateAccessToken reply")?;
    let tok = v.get("accessToken").and_then(Value::as_str).ok_or_else(|| anyhow!("missing accessToken in impersonation reply"))?.to_string();
    Ok((tok, Duration::from_secs(50 * 60)))
}

fn parse_oauth_reply(body: &str) -> Result<(String, Duration)> {
    let v: Value = serde_json::from_str(body).context("parsing Google OAuth token response")?;
    let tok = v.get("access_token").and_then(Value::as_str).ok_or_else(|| anyhow!("OAuth reply missing access_token"))?.to_string();
    let secs = v.get("expires_in").and_then(Value::as_u64).unwrap_or(3600).saturating_sub(120).max(60);
    Ok((tok, Duration::from_secs(secs)))
}

fn decode_pem_pkcs8(pem: &str) -> Result<Vec<u8>> {
    let b64: String = pem
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("-----"))
        .collect();
    data_encoding::BASE64.decode(b64.as_bytes()).map_err(|e| anyhow!("decoding PEM private key: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uses_cloud_platform_scope_only_when_impersonating_source_token() {
        assert_eq!(source_token_scope(false), GCS_SCOPE);
        assert_eq!(source_token_scope(true), IMPERSONATE_SOURCE_SCOPE);
    }
}
