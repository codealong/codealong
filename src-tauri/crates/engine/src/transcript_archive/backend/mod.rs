//! Storage backends for transcript archiving (`local`, `gcs`, `s3`).
//!
//! Uses `reqwest` + `rustls` (with iroh's installed crypto provider, matching `decisions.rs`) so
//! credentials and payloads stay inside the process without heavy cloud SDK crates.

pub mod gcs;
pub mod local;
pub mod s3;
pub mod sigv4;

use std::collections::BTreeMap;
use std::sync::OnceLock;
use std::time::Duration;

use anyhow::{anyhow, Result};
use regex::Regex;

use crate::config::{ArchiveProvider, ArchiveTargetCfg};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(120);

/// Common upload interface implemented by every storage backend.
pub trait Backend: Send + Sync {
    /// Writes `bytes` to `key`. When `immutable` is true, existing objects are never overwritten
    /// and a precondition failure (`412` / `AlreadyExists`) is treated as idempotent success so
    /// write-only credentials (`roles/storage.objectCreator`) work cleanly.
    fn put_object(&self, key: &str, bytes: &[u8], content_type: &str, immutable: bool) -> Result<()>;

    /// Verifies authentication and write access by uploading a tiny probe object under
    /// `<prefix>/_probes/`. Returns a short human summary.
    fn test_access(&self) -> Result<String>;
}

/// Builds the concrete backend for `target`.
pub fn build(target: &ArchiveTargetCfg) -> Result<Box<dyn Backend>> {
    match target.provider {
        ArchiveProvider::Local => Ok(Box::new(local::LocalBackend::new(target)?)),
        ArchiveProvider::Gcs => Ok(Box::new(gcs::GcsBackend::new(target)?)),
        ArchiveProvider::S3 => Ok(Box::new(s3::S3Backend::new(target)?)),
    }
}

/// Fast local check for whether credentials appear configured for `target` (no network call).
pub fn has_credentials(target: &ArchiveTargetCfg) -> bool {
    match target.provider {
        ArchiveProvider::Local => !target.bucket.trim().is_empty(),
        ArchiveProvider::Gcs => gcs::has_credentials(target),
        ArchiveProvider::S3 => s3::has_credentials(target),
    }
}

/// Validates that an object key is relative and free of traversal segments.
pub fn validate_key(key: &str) -> Result<()> {
    if key.is_empty() || key.starts_with('/') || key.contains('\\') || key.split('/').any(|p| p.is_empty() || p == "." || p == "..") {
        anyhow::bail!("invalid archive object key: {key:?}");
    }
    Ok(())
}

/// Strips URLs (including sensitive GCS resumable session URIs and signed query strings) and
/// bounds length before returning or persisting provider error diagnostics.
pub fn sanitize_diagnostic(raw: &str) -> String {
    static URL_RE: OnceLock<Regex> = OnceLock::new();
    let re = URL_RE.get_or_init(|| Regex::new(r"https?://[^\s\x22'<>)]+").expect("valid url regex"));
    let scrubbed = re.replace_all(raw.trim(), "[URL_OMITTED]");
    scrubbed.chars().take(240).collect()
}

/// Shared HTTP runtime and client for archive uploads (safe to invoke from any thread or runtime).
struct Http {
    runtime: tokio::runtime::Runtime,
    client: reqwest::Client,
}

fn http() -> Result<&'static Http> {
    static HTTP: OnceLock<std::result::Result<Http, String>> = OnceLock::new();
    HTTP.get_or_init(|| {
        let _ = std::sync::Arc::unwrap_or_clone(iroh::tls::default_provider()).install_default();
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .thread_name("archive-http")
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .pool_idle_timeout(Duration::from_secs(120))
            .user_agent(format!("codealong/{}", crate::APP_VERSION))
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Http { runtime, client })
    })
    .as_ref()
    .map_err(|e| anyhow!("{e}"))
}

/// HTTP response captured across the runtime boundary.
#[derive(Debug, Clone)]
pub struct HttpReply {
    pub status: u16,
    pub headers: BTreeMap<String, String>,
    pub body: String,
}

/// Executes a single HTTP request on the dedicated archive runtime. Strips request URLs from
/// transport errors (`reqwest::Error::without_url`) so sensitive resumable upload URIs are never
/// leaked into logs, SQLite, or board notices, and propagates response-body read errors.
pub fn send_request(method: reqwest::Method, url: &str, headers: &[(String, String)], body: Vec<u8>, timeout: Option<Duration>) -> Result<HttpReply> {
    let http = http()?;
    let mut req = http.client.request(method, url).timeout(timeout.unwrap_or(REQUEST_TIMEOUT));
    for (k, v) in headers {
        req = req.header(k.as_str(), v.as_str());
    }
    if !body.is_empty() {
        req = req.body(body);
    }
    let built = req.build().map_err(|e| anyhow!("{}", e.without_url()))?;
    let client = http.client.clone();
    let (tx, rx) = std::sync::mpsc::channel();
    http.runtime.spawn(async move {
        let res = async {
            let resp = client.execute(built).await.map_err(|e| anyhow!("{}", e.without_url()))?;
            let status = resp.status().as_u16();
            let mut hdrs = BTreeMap::new();
            for (k, v) in resp.headers() {
                if let Ok(val) = v.to_str() {
                    hdrs.insert(k.as_str().to_ascii_lowercase(), val.to_string());
                }
            }
            let body = resp.text().await.map_err(|e| anyhow!("reading response body: {}", e.without_url()))?;
            Ok::<_, anyhow::Error>(HttpReply { status, headers: hdrs, body })
        }
        .await;
        let _ = tx.send(res);
    });
    rx.recv().map_err(|_| anyhow!("archive HTTP request ended without a reply"))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_diagnostic_strips_resumable_session_uris() {
        let msg = "error sending request for url (https://storage.googleapis.com/upload/storage/v1/b/bucket/o?upload_id=SECRET_SESSION_TOKEN_123): connection reset";
        let clean = sanitize_diagnostic(msg);
        assert!(!clean.contains("SECRET_SESSION_TOKEN_123"), "{clean}");
        assert!(clean.contains("[URL_OMITTED]"), "{clean}");
        assert!(clean.contains("connection reset"), "{clean}");
    }
}
