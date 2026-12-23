//! Client-side secret scrubbing, local `.env` literal redaction, path normalization, and
//! base64 image stripping before any transcript or git diff leaves the machine.
//!
//! Structured JSON / JSONL transcripts are parsed record-by-record and scrubbed over decoded
//! string values before re-serialization so JSON-escaped quotes/backslashes never hide secrets
//! and regex replacements can never corrupt JSON syntax or span lines.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use aho_corasick::{AhoCorasick, MatchKind};
use anyhow::{anyhow, Result};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::select::{glob_match, project_slug};
use crate::config::RedactMode;

/// Bumped whenever the built-in redaction ruleset changes meaningfully.
pub const RULESET_VERSION: &str = "2";
/// Minimum length for a local `.env` value to be scrubbed literally (avoids redacting `"true"`,
/// `"8080"`, `"us-west1"`, etc.).
const MIN_ENV_SECRET_LEN: usize = 12;
const ENV_STORE_PREFIX: &str = "v1z:";

thread_local! {
    /// Per-thread stand-in for `os::secrets` while running under `cargo test` (`os::in_tests()`),
    /// storing the exact `v1z:<base64url>` encoded payload so tests exercise serialization without
    /// touching the developer's OS keychain.
    static TEST_ENV_SECRETS: RefCell<HashMap<String, String>> = RefCell::new(HashMap::new());
}

/// Process-local fallback map used outside tests when the OS secret store is unavailable (e.g.,
/// headless Linux without Secret Service or a locked keychain), so rotated `.env` secrets remain
/// remembered at least for the lifetime of the running server.
fn fallback_env_secrets() -> &'static Mutex<HashMap<String, BTreeMap<String, String>>> {
    static MAP: OnceLock<Mutex<HashMap<String, BTreeMap<String, String>>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Clears the thread-local test stand-in for remembered `.env` secrets.
#[cfg(test)]
pub fn clear_test_env_secrets() {
    TEST_ENV_SECRETS.with(|m| m.borrow_mut().clear());
}

/// OS secret store service name for remembered `.env` secret literals of one project
/// (`project_slug` emits only ASCII `[a-z0-9-]`, safe inside macOS `security -i` double quotes).
pub fn env_secrets_service(project_name: &str) -> String {
    format!("codealong-archive-env-{}", project_slug(project_name))
}

/// Encodes remembered `(value -> key)` `.env` secrets in a compact, quote-safe representation
/// (`v1z:<base64url(gzip(json))>`) so macOS `security -i` and Windows Credential Manager
/// round-trip arbitrary secret characters cleanly.
pub fn encode_env_secrets(secrets: &BTreeMap<String, String>) -> Result<String> {
    let json = serde_json::to_vec(secrets)?;
    let gz = super::bundle::gzip_bytes(&json)?;
    Ok(format!("{ENV_STORE_PREFIX}{}", data_encoding::BASE64URL_NOPAD.encode(&gz)))
}

/// Decodes a payload produced by `encode_env_secrets`.
pub fn decode_env_secrets(raw: &str) -> Result<BTreeMap<String, String>> {
    let trimmed = raw.trim();
    if let Some(b64) = trimmed.strip_prefix(ENV_STORE_PREFIX) {
        let gz = data_encoding::BASE64URL_NOPAD.decode(b64.as_bytes())?;
        let json = super::bundle::gunzip_bytes(&gz)?;
        return Ok(serde_json::from_slice(&json)?);
    }
    Ok(serde_json::from_str(trimmed)?)
}

fn read_stored_env_secrets(service: &str) -> BTreeMap<String, String> {
    if crate::os::in_tests() {
        return TEST_ENV_SECRETS.with(|m| {
            m.borrow()
                .get(service)
                .and_then(|raw| decode_env_secrets(raw).ok())
                .unwrap_or_default()
        });
    }
    let mut out = crate::os::secrets::read(service)
        .and_then(|raw| decode_env_secrets(&raw).ok())
        .unwrap_or_default();
    if let Ok(guard) = fallback_env_secrets().lock() {
        if let Some(mem) = guard.get(service) {
            for (v, k) in mem {
                out.entry(v.clone()).or_insert_with(|| k.clone());
            }
        }
    }
    out
}

fn save_stored_env_secrets(service: &str, secrets: &BTreeMap<String, String>) {
    let Ok(encoded) = encode_env_secrets(secrets) else { return };
    if crate::os::in_tests() {
        TEST_ENV_SECRETS.with(|m| {
            m.borrow_mut().insert(service.to_string(), encoded);
        });
        return;
    }
    if let Ok(mut guard) = fallback_env_secrets().lock() {
        guard.insert(service.to_string(), secrets.clone());
    }
    let _ = crate::os::secrets::save(service, &encoded);
}

/// Merges currently on-disk `.env*` secrets for `project_name` with previously remembered values
/// persisted in `os::secrets`, so rotating or deleting a `.env` file never lets a later full
/// rebuild (session resumed, ruleset bumped, or custom pattern edited) upload an earlier secret in
/// clear. When `persist` is true and new values appear, writes the merged set back to the secret
/// store. `cache` avoids repeated keychain reads across sessions within a single archive pass.
pub fn remember_env_secrets(
    project_name: &str,
    on_disk: &[(String, String)],
    persist: bool,
    cache: Option<&mut HashMap<String, BTreeMap<String, String>>>,
) -> Vec<(String, String)> {
    let service = env_secrets_service(project_name);
    let mut merged = match &cache {
        Some(c) if c.contains_key(&service) => c[&service].clone(),
        _ => read_stored_env_secrets(&service),
    };
    let mut changed = false;
    for (key, val) in on_disk {
        if !merged.contains_key(val) {
            merged.insert(val.clone(), key.clone());
            changed = true;
        }
    }
    if changed && persist {
        save_stored_env_secrets(&service, &merged);
    }
    if let Some(c) = cache {
        c.insert(service, merged.clone());
    }
    merged.into_iter().map(|(v, k)| (k, v)).collect()
}

/// Summary of everything scrubbed from a blob or bundle, stored in `manifest.json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RedactionReport {
    pub total_redactions: u64,
    pub high_severity_hits: u64,
    pub images_stripped: u64,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub counts_by_rule: BTreeMap<String, u64>,
}

impl RedactionReport {
    pub fn merge(&mut self, other: &RedactionReport) {
        self.total_redactions += other.total_redactions;
        self.high_severity_hits += other.high_severity_hits;
        self.images_stripped += other.images_stripped;
        for (k, v) in &other.counts_by_rule {
            *self.counts_by_rule.entry(k.clone()).or_insert(0) += v;
        }
    }

    fn record(&mut self, rule: &str, count: u64, high_severity: bool) {
        if count == 0 {
            return;
        }
        self.total_redactions += count;
        if high_severity {
            self.high_severity_hits += count;
        }
        *self.counts_by_rule.entry(rule.to_string()).or_insert(0) += count;
    }
}

/// Runtime options for scrubbing one session's blobs.
#[derive(Debug, Clone)]
pub struct RedactOptions {
    pub mode: RedactMode,
    pub include_images: bool,
    pub normalize_paths: bool,
    pub home_dir: Option<String>,
    pub env_secrets: Vec<(String, String)>,
    pub custom_patterns: Vec<String>,
}

/// Stable hash of the effective config-level export & redaction policy, used to invalidate
/// reused ledger blobs whenever redaction/inclusion rules change. Intentionally excludes transient
/// local `.env` values so deleting or rotating a `.env` file doesn't churn unchanged sessions
/// (while `remember_env_secrets` retains previously seen values in `os::secrets` so any later full
/// rebuild still scrubs them).
pub fn policy_hash(
    opts: &RedactOptions,
    env_files: &[String],
    include_git_diff: bool,
    max_patch_bytes: u64,
    project_prefix: Option<&str>,
) -> String {
    let mut h = Sha256::new();
    h.update(RULESET_VERSION.as_bytes());
    h.update(b"|");
    h.update(opts.mode.as_str().as_bytes());
    h.update([u8::from(opts.include_images), u8::from(opts.normalize_paths), u8::from(include_git_diff)]);
    h.update(max_patch_bytes.to_le_bytes());
    if let Some(p) = project_prefix {
        h.update(p.as_bytes());
    }
    h.update(b"|env:");
    for f in env_files {
        h.update(f.as_bytes());
        h.update(b"\0");
    }
    h.update(b"|custom:");
    for pat in &opts.custom_patterns {
        h.update(pat.as_bytes());
        h.update(b"\0");
    }
    data_encoding::HEXLOWER.encode(&h.finalize()[..16])
}

/// Policy hash for a cached `start_patch` that ALSO includes a digest of the currently loaded
/// local `.env` secrets, so newly added `.env` secrets re-scrub cached start patches before first
/// upload without ever invalidating already-archived transcripts when `.env` files are deleted.
pub fn start_patch_policy_hash(
    opts: &RedactOptions,
    env_files: &[String],
    include_git_diff: bool,
    max_patch_bytes: u64,
    project_prefix: Option<&str>,
) -> String {
    let mut h = Sha256::new();
    h.update(policy_hash(opts, env_files, include_git_diff, max_patch_bytes, project_prefix).as_bytes());
    h.update(b"|env_vals:");
    let mut secret_digests: Vec<(&str, [u8; 32])> = opts
        .env_secrets
        .iter()
        .map(|(k, v)| (k.as_str(), Sha256::digest(v.as_bytes()).into()))
        .collect();
    secret_digests.sort();
    for (k, d) in secret_digests {
        h.update(k.as_bytes());
        h.update(b"=");
        h.update(d);
    }
    data_encoding::HEXLOWER.encode(&h.finalize()[..16])
}

struct BuiltinRule {
    name: &'static str,
    placeholder: &'static str,
    high_severity: bool,
    /// Keeps capture group 1 and replaces capture group 2 (plus optional group 3 suffix) when set.
    split_groups: bool,
    re: Regex,
}

fn builtin_rules() -> &'static [BuiltinRule] {
    static RULES: OnceLock<Vec<BuiltinRule>> = OnceLock::new();
    RULES.get_or_init(|| {
        let compile = |name, placeholder, high_severity, split_groups, pat| BuiltinRule {
            name,
            placeholder,
            high_severity,
            split_groups,
            re: Regex::new(pat).expect("valid builtin redaction regex"),
        };
        vec![
            compile("pem_private_key", "[REDACTED:PRIVATE_KEY]", true, false, r"-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----[\s\S]*?-----END [A-Z0-9 ]*PRIVATE KEY-----"),
            compile("aws_access_key", "[REDACTED:AWS_ACCESS_KEY]", true, false, r"\b(?:AKIA|ASIA)[0-9A-Z]{16}\b"),
            compile("aws_secret_key", "[REDACTED:AWS_SECRET_KEY]", true, true, r"(?i)((?:aws_secret_access_key|secret_access_key|secretaccesskey)\\?\x22?\s*[:=]\s*\\?\x22?)([A-Za-z0-9/+=]{30,})()"),
            compile("aws_session_token", "[REDACTED:AWS_SESSION_TOKEN]", true, true, r"(?i)((?:aws_session_token|session_token|sessiontoken)\\?\x22?\s*[:=]\s*\\?\x22?)([A-Za-z0-9/+=_-]{24,})()"),
            compile("github_token", "[REDACTED:GITHUB_TOKEN]", true, false, r"\b(?:gh[pousr]_[A-Za-z0-9_]{20,}|github_pat_[A-Za-z0-9_]{22,})\b"),
            compile("anthropic_key", "[REDACTED:ANTHROPIC_KEY]", true, false, r"\bsk-ant-[A-Za-z0-9_-]{20,}\b"),
            compile("openai_key", "[REDACTED:OPENAI_KEY]", true, false, r"\bsk-(?:proj-|svcacct-|admin-)?[A-Za-z0-9_-]{24,}\b"),
            compile("gcp_oauth_token", "[REDACTED:GCP_OAUTH_TOKEN]", true, false, r"\bya29\.[A-Za-z0-9._-]{20,}\b"),
            compile("gcp_api_key", "[REDACTED:GCP_API_KEY]", true, false, r"\bAIza[0-9A-Za-z_-]{35}\b"),
            compile("slack_token", "[REDACTED:SLACK_TOKEN]", true, false, r"\bxox[baprs]-[0-9A-Za-z-]{10,}\b"),
            compile("slack_webhook", "[REDACTED:SLACK_WEBHOOK]", false, false, r"https://hooks\.slack\.com/services/T[A-Z0-9]+/B[A-Z0-9]+/[A-Za-z0-9]+"),
            compile("stripe_key", "[REDACTED:STRIPE_KEY]", true, false, r"\b[sr]k_(?:live|test)_[0-9A-Za-z]{20,}\b"),
            compile("jwt", "[REDACTED:JWT]", false, false, r"\beyJ[A-Za-z0-9_-]{10,}\.eyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\b"),
            compile("bearer_auth", "[REDACTED:AUTH_TOKEN]", false, true, r"(?i)(authorization\\?\x22?\s*[:=]\s*\\?\x22?(?:bearer|basic)\s+)([A-Za-z0-9._~+/=-]{12,})()"),
            compile("url_credentials", "[REDACTED:URL_PASSWORD]", true, true, r"\b([a-z][a-z0-9+.-]{1,15}://[^/\s:@\x22'`\\]+:)([^/\s@\x22'`\\]{6,})(@[^\s\x22'`\\]+)"),
        ]
    })
}

fn data_image_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"data:image/[A-Za-z0-9.+-]+(?:;[A-Za-z0-9=._-]+)*;base64,[A-Za-z0-9+/=\r\n]+").expect("valid data-image regex"))
}

struct CompiledRedactor {
    env_ac: Option<(AhoCorasick, Vec<String>)>,
    custom: Vec<Regex>,
}

impl CompiledRedactor {
    fn compile(opts: &RedactOptions) -> Result<Self> {
        if opts.mode == RedactMode::Off {
            return Ok(Self { env_ac: None, custom: Vec::new() });
        }
        let mut custom = Vec::with_capacity(opts.custom_patterns.len());
        for pat in &opts.custom_patterns {
            let re = Regex::new(pat).map_err(|e| anyhow!("invalid custom_redact_patterns regex {pat:?}: {e}"))?;
            custom.push(re);
        }
        let env_ac = if opts.env_secrets.is_empty() {
            None
        } else {
            let mut needles = Vec::new();
            let mut replacements = Vec::new();
            for (key, val) in &opts.env_secrets {
                let placeholder = format!("[REDACTED:LOCAL_ENV:{key}]");
                needles.push(val.clone());
                replacements.push(placeholder.clone());
                let encoded = urlencoding::encode(val).into_owned();
                if encoded != *val {
                    needles.push(encoded);
                    replacements.push(placeholder);
                }
            }
            let ac = AhoCorasick::builder()
                .match_kind(MatchKind::LeftmostLongest)
                .build(&needles)
                .map_err(|e| anyhow!("building env literal scrubber: {e}"))?;
            Some((ac, replacements))
        };
        Ok(Self { env_ac, custom })
    }

    fn scrub_string(&self, input: &str, opts: &RedactOptions, report: &mut RedactionReport) -> String {
        let mut text = input.to_string();
        if !opts.include_images && text.contains("data:image/") && text.contains(";base64,") {
            let mut stripped = 0u64;
            let replaced = data_image_regex().replace_all(&text, |caps: &regex::Captures| {
                stripped += 1;
                image_placeholder(&caps[0])
            });
            if stripped > 0 {
                text = replaced.into_owned();
                report.images_stripped += stripped;
            }
        }
        if opts.mode != RedactMode::Off {
            if let Some((ac, replacements)) = &self.env_ac {
                text = apply_aho_corasick(&text, ac, replacements, report);
            }
            text = scrub_builtin_rules(&text, report);
            for re in &self.custom {
                let mut count = 0u64;
                let replaced = re.replace_all(&text, |_: &regex::Captures| {
                    count += 1;
                    "[REDACTED:CUSTOM]"
                });
                if count > 0 {
                    text = replaced.into_owned();
                    report.record("custom", count, true);
                }
            }
        }
        if opts.normalize_paths {
            if let Some(home) = opts.home_dir.as_deref().filter(|h| h.len() > 3) {
                text = normalize_home_paths(&text, home);
            }
        }
        text
    }

    fn scrub_value(&self, v: &mut Value, opts: &RedactOptions, report: &mut RedactionReport) {
        match v {
            Value::Object(map) => {
                if !opts.include_images {
                    let is_image_b64 = map.get("type").and_then(Value::as_str) == Some("base64")
                        || map.get("mimeType").or_else(|| map.get("mime_type")).and_then(Value::as_str).is_some_and(|m| m.starts_with("image/"));
                    if is_image_b64 {
                        if let Some(data) = map.get("data").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                            let placeholder = image_placeholder(data);
                            map.insert("data".to_string(), Value::String(placeholder));
                            report.images_stripped += 1;
                        }
                    }
                }
                if opts.mode != RedactMode::Off {
                    // Structured header pair object: `{"name": "Authorization", "value": "Bearer ..."}`.
                    let is_auth_pair = map
                        .get("name")
                        .or_else(|| map.get("key"))
                        .and_then(Value::as_str)
                        .is_some_and(is_auth_header_name);
                    if is_auth_pair {
                        if let Some(Value::String(s)) = map.get_mut("value") {
                            scrub_auth_header_value(s, report);
                        }
                    }
                }
                for (key, val) in map.iter_mut() {
                    if opts.mode != RedactMode::Off {
                        if let Value::String(s) = val {
                            if is_auth_header_name(key) {
                                scrub_auth_header_value(s, report);
                            } else if is_aws_secret_key_name(key) && s.trim().len() >= 30 {
                                *s = "[REDACTED:AWS_SECRET_KEY]".to_string();
                                report.record("aws_secret_key", 1, true);
                                continue;
                            } else if is_aws_session_token_name(key) && s.trim().len() >= 24 {
                                *s = "[REDACTED:AWS_SESSION_TOKEN]".to_string();
                                report.record("aws_session_token", 1, true);
                                continue;
                            }
                        }
                    }
                    self.scrub_value(val, opts, report);
                }
            }
            Value::Array(items) => {
                for item in items {
                    self.scrub_value(item, opts, report);
                }
            }
            Value::String(s) => {
                let scrubbed = self.scrub_string(s, opts, report);
                if scrubbed != *s {
                    *s = scrubbed;
                }
            }
            _ => {}
        }
    }
}

/// Scrubs a plain string (e.g., git branch, diff stat, path) using the active redactor.
pub fn scrub_plain_string(input: &str, opts: &RedactOptions) -> Result<(String, RedactionReport)> {
    let compiled = CompiledRedactor::compile(opts)?;
    let mut report = RedactionReport::default();
    let out = compiled.scrub_string(input, opts, &mut report);
    Ok((out, report))
}

/// Scrubs text bytes according to `opts`. When `is_json` is true (`.jsonl` or `.json`), parses
/// records and scrubs decoded JSON string values before re-serializing so JSON escapes never hide
/// secrets and regexes never corrupt JSON syntax or span JSONL lines.
pub fn scrub_text(input: &[u8], is_json: bool, opts: &RedactOptions) -> Result<(Vec<u8>, RedactionReport)> {
    let compiled = CompiledRedactor::compile(opts)?;
    let mut report = RedactionReport::default();
    let text = String::from_utf8_lossy(input);

    if is_json {
        // Single-document `.json` sidecar (no multi-line JSONL records).
        if !text.trim_end().contains('\n') || serde_json::from_str::<Value>(&text).is_ok() {
            if let Ok(mut val) = serde_json::from_str::<Value>(&text) {
                compiled.scrub_value(&mut val, opts, &mut report);
                let mut out = serde_json::to_string(&val)?;
                if text.ends_with('\n') {
                    out.push('\n');
                }
                return Ok((out.into_bytes(), report));
            }
        }
        // Line-by-line JSONL scrubbing so each record stays valid JSON.
        let mut out = String::with_capacity(text.len());
        for (idx, line) in text.split('\n').enumerate() {
            if idx > 0 {
                out.push('\n');
            }
            if line.trim().is_empty() {
                out.push_str(line);
                continue;
            }
            if let Ok(mut val) = serde_json::from_str::<Value>(line) {
                compiled.scrub_value(&mut val, opts, &mut report);
                out.push_str(&serde_json::to_string(&val)?);
            } else {
                out.push_str(&compiled.scrub_string(line, opts, &mut report));
            }
        }
        return Ok((out.into_bytes(), report));
    }

    let scrubbed = compiled.scrub_string(&text, opts, &mut report);
    Ok((scrubbed.into_bytes(), report))
}

fn apply_aho_corasick(input: &str, ac: &AhoCorasick, replacements: &[String], report: &mut RedactionReport) -> String {
    let mut out = String::with_capacity(input.len());
    let mut last = 0usize;
    let mut hits = 0u64;
    for m in ac.find_iter(input) {
        out.push_str(&input[last..m.start()]);
        out.push_str(&replacements[m.pattern().as_usize()]);
        last = m.end();
        hits += 1;
    }
    if hits == 0 {
        return input.to_string();
    }
    out.push_str(&input[last..]);
    report.record("local_env", hits, true);
    out
}

fn scrub_builtin_rules(input: &str, report: &mut RedactionReport) -> String {
    let mut text = input.to_string();
    for rule in builtin_rules() {
        let mut count = 0u64;
        if rule.split_groups {
            let replaced = rule.re.replace_all(&text, |caps: &regex::Captures| {
                count += 1;
                format!("{}{}{}", &caps[1], rule.placeholder, &caps[3])
            });
            if count > 0 {
                text = replaced.into_owned();
                report.record(rule.name, count, rule.high_severity);
            }
        } else {
            let replaced = rule.re.replace_all(&text, |_: &regex::Captures| {
                count += 1;
                rule.placeholder
            });
            if count > 0 {
                text = replaced.into_owned();
                report.record(rule.name, count, rule.high_severity);
            }
        }
    }
    text
}

fn normalize_home_paths(input: &str, home: &str) -> String {
    let clean = home.trim_end_matches(['/', '\\']);
    let mut text = input.replace(clean, "~");
    if clean.contains('\\') {
        let escaped = clean.replace('\\', "\\\\");
        text = text.replace(&escaped, "~");
    }
    text
}

fn is_auth_header_name(key: &str) -> bool {
    key.eq_ignore_ascii_case("authorization") || key.eq_ignore_ascii_case("proxy-authorization")
}

fn is_aws_secret_key_name(key: &str) -> bool {
    let k = key.to_ascii_lowercase();
    matches!(k.as_str(), "aws_secret_access_key" | "secret_access_key" | "secretaccesskey")
}

fn is_aws_session_token_name(key: &str) -> bool {
    let k = key.to_ascii_lowercase();
    matches!(k.as_str(), "aws_session_token" | "session_token" | "sessiontoken")
}

fn is_env_example_file(name: &str) -> bool {
    let low = name.to_ascii_lowercase();
    [".example", ".sample", ".template", ".dist", ".defaults"].iter().any(|suf| low.ends_with(suf))
}

fn auth_value_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)^(\s*(?:bearer|basic)\s+)([A-Za-z0-9._~+/=-]{12,})").expect("valid auth value regex"))
}

fn scrub_auth_header_value(s: &mut String, report: &mut RedactionReport) {
    let mut count = 0u64;
    let replaced = auth_value_regex().replace(s.as_str(), |caps: &regex::Captures| {
        count += 1;
        format!("{}[REDACTED:AUTH_TOKEN]", &caps[1])
    });
    if count > 0 {
        *s = replaced.into_owned();
        report.record("bearer_auth", count, false);
    }
}

fn image_placeholder(b64: &str) -> String {
    let digest = Sha256::digest(b64.as_bytes());
    let short = data_encoding::HEXLOWER.encode(&digest[..6]);
    format!("[IMAGE_OMITTED:{short}:{}]", b64.len())
}

/// Scans matching env files (e.g. `.env`, `.env.local`, `.env.*.local`) under `roots` (plus
/// immediate `apps/*` subdirectories common in monorepos) and extracts high-signal secret values
/// for deterministic exact-match redaction.
pub fn load_env_secrets(roots: &[PathBuf], globs: &[String]) -> Vec<(String, String)> {
    if globs.is_empty() {
        return Vec::new();
    }
    let mut dirs = Vec::new();
    for root in roots {
        if !root.is_dir() {
            continue;
        }
        dirs.push(root.clone());
        let apps = root.join("apps");
        if let Ok(entries) = std::fs::read_dir(&apps) {
            for e in entries.flatten() {
                if e.file_type().is_ok_and(|t| t.is_dir()) {
                    dirs.push(e.path());
                }
            }
        }
    }
    let mut out = BTreeMap::<String, String>::new();
    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            if !entry.file_type().is_ok_and(|t| t.is_file()) {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if is_env_example_file(&name) || !globs.iter().any(|g| glob_match(g.trim(), &name)) {
                continue;
            }
            if let Ok(content) = std::fs::read_to_string(entry.path()) {
                parse_env_file(&content, &mut out);
            }
        }
    }
    out.into_iter().map(|(v, k)| (k, v)).collect()
}

fn parse_env_file(content: &str, out: &mut BTreeMap<String, String>) {
    for raw in content.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").unwrap_or(line).trim();
        let Some((k, v)) = line.split_once('=') else { continue };
        let key = k.trim();
        if key.is_empty() || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            continue;
        }
        let val = unquote_env_value(v.trim());
        if looks_like_env_secret(key, val) {
            out.entry(val.to_string()).or_insert_with(|| key.to_string());
        }
    }
}

fn unquote_env_value(v: &str) -> &str {
    if v.len() >= 2 && ((v.starts_with('"') && v.ends_with('"')) || (v.starts_with('\'') && v.ends_with('\''))) {
        &v[1..v.len() - 1]
    } else {
        v
    }
}

fn looks_like_env_secret(key: &str, val: &str) -> bool {
    if val.len() < MIN_ENV_SECRET_LEN || val.contains('\n') {
        return false;
    }
    let low = val.to_ascii_lowercase();
    if low.starts_with("http://localhost") || low.starts_with("http://127.0.0.1") || low.starts_with("https://localhost") {
        return false;
    }
    if (low.starts_with("https://") || low.starts_with("http://")) && !low.contains('@') && !low.contains("token") && !low.contains("key=") && !key_suggests_secret(key) {
        return false;
    }
    key_suggests_secret(key) || val.len() >= 24
}

fn key_suggests_secret(key: &str) -> bool {
    let k = key.to_ascii_uppercase();
    ["KEY", "SECRET", "TOKEN", "PASS", "AUTH", "CREDENTIAL", "PRIVATE", "DATABASE_URL", "REDIS_URL", "WEBHOOK", "SIGNING", "COOKIE"]
        .iter()
        .any(|needle| k.contains(needle))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn default_opts() -> RedactOptions {
        RedactOptions {
            mode: RedactMode::Redact,
            include_images: false,
            normalize_paths: true,
            home_dir: Some("/Users/alice".into()),
            env_secrets: vec![
                ("INTERCOM_TOKEN".into(), "dG9rOmFiYzEyMzQ1Njc4OTAxMjM0NTY3ODkw".into()),
                ("QUOTED_PASS".into(), "p@ss\"with\\slash99".into()),
            ],
            custom_patterns: vec![r"ACME-INTERNAL-\d{6}".into()],
        }
    }

    #[test]
    fn scrubs_decoded_json_secrets_escaped_literals_embedded_images_and_preserves_valid_jsonl() {
        let small_b64 = "iVBORw0KGgo=";
        let line1 = serde_json::json!({
            "text": "key AKIAIOSFODNN7EXAMPLE gh ghp_1234567890abcdefghij123456 url postgres://u:supersecret123@db.internal/app env dG9rOmFiYzEyMzQ1Njc4OTAxMjM0NTY3ODkw quoted p@ss\"with\\slash99 custom ACME-INTERNAL-123456 home /Users/alice/code",
            "markdown": format!("Here is a tiny screenshot: ![shot](data:image/png;base64,{small_b64}) done"),
            "pem": "-----BEGIN RSA PRIVATE KEY-----\nMIIEowIBAAKCAQEA\n-----END RSA PRIVATE KEY-----",
            "headers": { "Authorization": "Bearer supersecrettoken123456" },
            "headerList": [{ "name": "Proxy-Authorization", "value": "Basic dXNlcjpwYXNzd29yZDEyMw==" }],
            "source": { "type": "base64", "media_type": "image/png", "data": small_b64 },
        });
        let input = format!("{}\n", serde_json::to_string(&line1).unwrap());
        let (out, report) = scrub_text(input.as_bytes(), true, &default_opts()).unwrap();
        let text = String::from_utf8(out).unwrap();
        // Every output line must reparse as valid JSON.
        let parsed: Value = serde_json::from_str(text.trim()).unwrap();
        let body = parsed["text"].as_str().unwrap();
        assert!(body.contains("[REDACTED:AWS_ACCESS_KEY]"), "{body}");
        assert!(body.contains("[REDACTED:GITHUB_TOKEN]"), "{body}");
        assert!(body.contains("postgres://u:[REDACTED:URL_PASSWORD]@db.internal/app"), "{body}");
        assert!(body.contains("[REDACTED:LOCAL_ENV:INTERCOM_TOKEN]"), "{body}");
        assert!(body.contains("[REDACTED:LOCAL_ENV:QUOTED_PASS]"), "{body}");
        assert!(body.contains("[REDACTED:CUSTOM]"), "{body}");
        assert!(body.contains("~/code") && !body.contains("/Users/alice"), "{body}");
        assert_eq!(parsed["pem"].as_str().unwrap(), "[REDACTED:PRIVATE_KEY]");
        assert_eq!(parsed["headers"]["Authorization"].as_str().unwrap(), "Bearer [REDACTED:AUTH_TOKEN]");
        assert_eq!(parsed["headerList"][0]["value"].as_str().unwrap(), "Basic [REDACTED:AUTH_TOKEN]");
        assert!(parsed["markdown"].as_str().unwrap().contains("[IMAGE_OMITTED:") && !parsed["markdown"].as_str().unwrap().contains(small_b64));
        assert!(parsed["source"]["data"].as_str().unwrap().starts_with("[IMAGE_OMITTED:"));
        assert_eq!(report.images_stripped, 2);
        assert!(report.high_severity_hits >= 7);

        // Adding a new `.env` secret value must change `start_patch_policy_hash` (re-scrubbing
        // cached start patches) while leaving `policy_hash` stable (so deleting/rotating `.env`
        // never triggers a less-redacted re-upload of already-archived sessions).
        let opts1 = default_opts();
        let mut opts2 = default_opts();
        opts2.env_secrets.push(("NEW_KEY".into(), "new-secret-value-999999".into()));
        assert_eq!(
            policy_hash(&opts1, &[".env".into()], true, 1024, None),
            policy_hash(&opts2, &[".env".into()], true, 1024, None),
        );
        assert_ne!(
            start_patch_policy_hash(&opts1, &[".env".into()], true, 1024, None),
            start_patch_policy_hash(&opts2, &[".env".into()], true, 1024, None),
        );

        // AWS secret access keys and session tokens are scrubbed in both INI text and JSON output.
        let aws_ini = "aws_access_key_id = AKIAIOSFODNN7EXAMPLE\naws_secret_access_key = wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY\naws_session_token = FwoGZXIvYXdzEBYaDExampleSessionToken1234567890\n";
        let (ini_out, _) = scrub_text(aws_ini.as_bytes(), false, &opts1).unwrap();
        let ini_s = String::from_utf8(ini_out).unwrap();
        assert!(ini_s.contains("[REDACTED:AWS_ACCESS_KEY]"), "{ini_s}");
        assert!(ini_s.contains("[REDACTED:AWS_SECRET_KEY]") && !ini_s.contains("wJalrXUtnFEMI"), "{ini_s}");
        assert!(ini_s.contains("[REDACTED:AWS_SESSION_TOKEN]") && !ini_s.contains("FwoGZXIvYXdzEBY"), "{ini_s}");

        let aws_json = r#"{"AccessKeyId":"ASIAIOSFODNN7EXAMPLE","SecretAccessKey":"wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY","SessionToken":"FwoGZXIvYXdzEBYaDExampleSessionToken1234567890"}"#;
        let (json_out, _) = scrub_text(aws_json.as_bytes(), true, &opts1).unwrap();
        let parsed_aws: Value = serde_json::from_slice(&json_out).unwrap();
        assert_eq!(parsed_aws["SecretAccessKey"], "[REDACTED:AWS_SECRET_KEY]");
        assert_eq!(parsed_aws["SessionToken"], "[REDACTED:AWS_SESSION_TOKEN]");
    }

    #[test]
    fn refuses_invalid_custom_redaction_regex_instead_of_silently_skipping() {
        let mut opts = default_opts();
        opts.custom_patterns = vec!["[unclosed".into()];
        assert!(scrub_text(b"{\"text\":\"hello\"}\n", true, &opts).is_err());
        assert!(scrub_plain_string("hello", &opts).is_err());
    }

    #[test]
    fn loads_local_env_secrets_while_skipping_trivial_and_example_files() {
        let dir = crate::fixtures::scratch("archive-env-redact");
        std::fs::write(
            dir.join(".env.production"),
            "# comment\nPORT=3000\nLOCAL_URL=http://localhost:3000\nVENDOR_CLIENT_SECRET=\"very-secret-vendor-value-999\"\nPUBLIC_SITE=https://example.com/docs\n",
        ).unwrap();
        std::fs::write(dir.join(".env.example"), "EXAMPLE_API_KEY=\"not-a-real-secret-placeholder-123\"\n").unwrap();
        let globs: Vec<String> = codealong_model::transcript_archive::DEFAULT_ENV_REDACT_FILES.iter().map(|s| (*s).to_string()).collect();
        let secrets = load_env_secrets(&[dir.to_path_buf()], &globs);
        assert_eq!(secrets, vec![("VENDOR_CLIENT_SECRET".into(), "very-secret-vendor-value-999".into())]);
    }

    #[test]
    fn env_secrets_encoding_is_quote_safe_and_remembered_across_deletion() {
        clear_test_env_secrets();
        let mut map = BTreeMap::new();
        map.insert("val\"with\\quote and space\nline".into(), "TRICKY_KEY".into());
        let encoded = encode_env_secrets(&map).unwrap();
        assert!(encoded.starts_with("v1z:"));
        assert!(!encoded.contains('"') && !encoded.contains('\\') && !encoded.contains(' ') && !encoded.contains('\n'), "{encoded}");
        assert_eq!(decode_env_secrets(&encoded).unwrap(), map);

        let initial = vec![("VENDOR_SECRET".into(), "super-unique-vendor-token-9999".into())];
        let first = remember_env_secrets("Demo-Persist", &initial, true, None);
        assert_eq!(first, initial);

        // Even after `.env.local` is deleted (`on_disk = []`), the remembered value stays active.
        let after_delete = remember_env_secrets("Demo-Persist", &[], true, None);
        assert_eq!(after_delete, initial);

        // Rotating to a new value keeps BOTH the rotated-out secret and the new one.
        let rotated = vec![("VENDOR_SECRET".into(), "rotated-vendor-token-8888".into())];
        let merged = remember_env_secrets("Demo-Persist", &rotated, true, None);
        assert!(merged.iter().any(|(_, v)| v == "super-unique-vendor-token-9999"));
        assert!(merged.iter().any(|(_, v)| v == "rotated-vendor-token-8888"));
        clear_test_env_secrets();
    }
}
