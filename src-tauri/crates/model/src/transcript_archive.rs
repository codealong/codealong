//! Per-project transcript archiving configuration and status wire types.
//!
//! Targets (`[[transcript_archive.targets]]`) name a destination bucket or folder (GCS, S3 /
//! S3-compatible such as Cloudflare R2 or MinIO, or a local directory); credentials stay in the
//! OS secret store (`os/secrets.rs`) or short-lived cloud identity (ADC / `gcloud` / AWS CLI),
//! never in `config.toml`. Each project opts in explicitly via `[projects.archive]` (or inline
//! `archive = { target = "..." }`), and boundary-group sessions are excluded by default unless
//! `include_boundary = true` is explicitly set.

use serde::{Deserialize, Serialize};

/// Default idle delay (minutes) after a session's last activity before snapshotting it.
pub const DEFAULT_IDLE_MINUTES: u32 = 10;
/// Default cap (uncompressed bytes) for each captured git diff (`start_patch`, `end_patch`).
pub const DEFAULT_MAX_PATCH_BYTES: u64 = 2 * 1024 * 1024;
/// Default prefix under a target bucket or folder.
pub const DEFAULT_PREFIX: &str = "codealong/v1";
/// Default gitignored env file patterns scrubbed for exact secret values inside a project
/// worktree (example/template files such as `.env.example` are skipped automatically).
pub const DEFAULT_ENV_REDACT_FILES: [&str; 2] = [".env", ".env.*"];

fn default_idle_minutes() -> u32 {
    DEFAULT_IDLE_MINUTES
}

fn default_max_patch_bytes() -> u64 {
    DEFAULT_MAX_PATCH_BYTES
}

fn default_prefix() -> String {
    DEFAULT_PREFIX.to_string()
}

fn yes() -> bool {
    true
}

/// Destination backend for archived transcripts.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum ArchiveProvider {
    Gcs,
    S3,
    #[default]
    Local,
}

impl ArchiveProvider {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Gcs => "gcs",
            Self::S3 => "s3",
            Self::Local => "local",
        }
    }
}

/// How Codealong authenticates to a storage target. Static keys live in the OS keychain, never
/// in `config.toml`.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum ArchiveAuth {
    /// Google Application Default Credentials (`GOOGLE_APPLICATION_CREDENTIALS` or
    /// `~/.config/gcloud/application_default_credentials.json`), with optional SA impersonation.
    Adc,
    /// Short-lived token from `gcloud auth print-access-token` (with optional impersonation).
    Gcloud,
    /// Google service account JSON key file (`credentials_file`), signed locally with RS256.
    ServiceAccount,
    /// S3 access key ID + secret access key stored in the OS keychain (`codealong archive auth`).
    Keychain,
    /// Short-lived credentials from `aws configure export-credentials --format process`.
    AwsCli,
    /// Standard environment variables (`AWS_ACCESS_KEY_ID`/`AWS_SECRET_ACCESS_KEY` or `GCS_ACCESS_TOKEN`).
    Env,
    /// No authentication (local directory backend).
    None,
}

impl ArchiveAuth {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Adc => "adc",
            Self::Gcloud => "gcloud",
            Self::ServiceAccount => "service_account",
            Self::Keychain => "keychain",
            Self::AwsCli => "aws_cli",
            Self::Env => "env",
            Self::None => "none",
        }
    }
}

/// What Codealong does when pre-upload secret scrubbing matches a secret in a transcript or diff.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum RedactMode {
    /// Scrub matched secrets with typed placeholders (`[REDACTED:...]`), upload, and record hit
    /// counts in `manifest.json`.
    #[default]
    Redact,
    /// Refuse to upload if any high-severity secret matches, recording the session as quarantined
    /// and surfacing a notice.
    Quarantine,
    /// Disable secret scrubbing (for air-gapped personal backups only).
    Off,
}

impl RedactMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Redact => "redact",
            Self::Quarantine => "quarantine",
            Self::Off => "off",
        }
    }
}

/// One named storage target under `[[transcript_archive.targets]]`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct ArchiveTargetCfg {
    pub name: String,
    pub provider: ArchiveProvider,
    /// Bucket name for GCS/S3, or destination directory path for `local`.
    pub bucket: String,
    /// Key prefix inside the bucket or folder (default `"codealong/v1"`).
    #[serde(default = "default_prefix")]
    pub prefix: String,
    /// Custom S3 endpoint URL (Cloudflare R2, MinIO, Backblaze B2, LocalStack).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoint: Option<String>,
    /// AWS/S3 signing region (default `"us-east-1"`, or `"auto"` for Cloudflare R2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<String>,
    /// Use path-style S3 URLs (`<endpoint>/<bucket>/<key>`) instead of virtual-hosted style.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub path_style: bool,
    /// Auth mechanism; defaults to `adc` (GCS), `keychain` (S3), or `none` (Local).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth: Option<ArchiveAuth>,
    /// Optional GCS service account email to impersonate (zero static SA keys).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub impersonate_service_account: Option<String>,
    /// Optional `--account` passed to `gcloud auth print-access-token`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gcloud_account: Option<String>,
    /// Optional `--profile` passed to `aws configure export-credentials`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aws_profile: Option<String>,
    /// Optional path to a GCS service account JSON file (`auth = "service_account"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credentials_file: Option<String>,
    /// Optional GCP billing/quota project (`X-Goog-User-Project`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
}

impl ArchiveTargetCfg {
    /// Auth method in effect when `auth` is omitted.
    pub fn effective_auth(&self) -> ArchiveAuth {
        self.auth.unwrap_or(match self.provider {
            ArchiveProvider::Gcs => ArchiveAuth::Adc,
            ArchiveProvider::S3 => ArchiveAuth::Keychain,
            ArchiveProvider::Local => ArchiveAuth::None,
        })
    }

    /// OS secret-store service name for this target's stored credentials (S3 access key JSON).
    pub fn keychain_service(&self) -> String {
        format!("codealong-archive-{}", self.name.trim())
    }
}

/// Global `[transcript_archive]` defaults and named destination targets.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct TranscriptArchiveCfg {
    /// Minutes after `last_activity` before snapshotting an idle session (0 = immediate on idle).
    #[serde(default = "default_idle_minutes")]
    pub idle_minutes: u32,
    /// Default pre-upload secret redaction behavior.
    #[serde(default)]
    pub redact: RedactMode,
    /// Keep inline base64 image payloads in raw transcripts (false strips them to save space and
    /// avoid uploading screenshots).
    #[serde(default)]
    pub include_images: bool,
    /// Rewrite the local home directory path (`/Users/<name>`) to `~` before uploading.
    #[serde(default = "yes")]
    pub normalize_paths: bool,
    /// Capture lightweight git workspace deltas (`remote_anchor_sha`, `start_patch.diff.gz`,
    /// `end_patch.diff.gz`) alongside transcripts so starting and ending repo states can be
    /// reconstructed after branches are rebased or deleted.
    #[serde(default = "yes")]
    pub include_git_diff: bool,
    /// Maximum uncompressed size in bytes for each captured git diff; larger diffs store only
    /// `git diff --stat`.
    #[serde(default = "default_max_patch_bytes")]
    pub max_patch_bytes: u64,
    /// Named storage destinations referenced by `[[projects]] archive`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub targets: Vec<ArchiveTargetCfg>,
}

impl Default for TranscriptArchiveCfg {
    fn default() -> Self {
        Self {
            idle_minutes: DEFAULT_IDLE_MINUTES,
            redact: RedactMode::default(),
            include_images: false,
            normalize_paths: true,
            include_git_diff: true,
            max_patch_bytes: DEFAULT_MAX_PATCH_BYTES,
            targets: Vec::new(),
        }
    }
}

impl TranscriptArchiveCfg {
    pub fn target(&self, name: &str) -> Option<&ArchiveTargetCfg> {
        let name = name.trim();
        self.targets.iter().find(|t| t.name.trim() == name)
    }
}

/// Per-project archive opt-in (`[[projects]] archive = { target = "..." }` or `[projects.archive]`).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct ProjectArchiveCfg {
    /// Name of the target in `[[transcript_archive.targets]]`.
    pub target: String,
    /// Optional sub-prefix appended after `target.prefix`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefix: Option<String>,
    /// Allow archiving sessions on boundary-group accounts. Default `false` so production /
    /// customer-data accounts stay off the archive unless explicitly opted in.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub include_boundary: bool,
    /// Optional repo allowlist (`owner/name` or `github.com/owner/name`, supports `*` globs).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub only_repos: Vec<String>,
    /// Optional repo denylist (`owner/name` or `github.com/owner/name`, supports `*` globs).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclude_repos: Vec<String>,
    /// Optional account allowlist.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub include_accounts: Vec<String>,
    /// Optional account denylist.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclude_accounts: Vec<String>,
    /// Override `[transcript_archive] include_git_diff` for this project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub include_git_diff: Option<bool>,
    /// Override `[transcript_archive] include_images` for this project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub include_images: Option<bool>,
    /// Override `[transcript_archive] redact` for this project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub redact: Option<RedactMode>,
    /// Local env file globs relative to the worktree/repo root whose secret values are scrubbed
    /// literally before upload. `None` uses `[".env", ".env.local", ".env.*.local"]`; `Some([])`
    /// disables exact-value env scrubbing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env_redact_files: Option<Vec<String>>,
    /// Additional regex patterns scrubbed as `[REDACTED:CUSTOM]` for this project.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub custom_redact_patterns: Vec<String>,
}

impl ProjectArchiveCfg {
    pub fn effective_env_redact_files(&self) -> Vec<String> {
        match &self.env_redact_files {
            Some(list) => list.clone(),
            None => DEFAULT_ENV_REDACT_FILES.iter().map(|s| (*s).to_string()).collect(),
        }
    }
}

/// Per-target health/credential summary returned by `archive_status` and `codealong archive status`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ArchiveTargetStatus {
    pub name: String,
    pub provider: ArchiveProvider,
    pub bucket: String,
    pub prefix: String,
    pub auth: ArchiveAuth,
    pub has_credentials: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Per-project archive counters returned by `archive_status` and `codealong archive status`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ArchiveProjectStatus {
    pub project: String,
    pub target: String,
    pub provider: ArchiveProvider,
    pub include_boundary: bool,
    pub archived: u64,
    pub pending: u64,
    pub skipped_boundary: u64,
    pub quarantined: u64,
    pub failed: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_uploaded_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
}

/// Full status overview for Settings and `codealong archive status`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ArchiveOverview {
    pub targets: Vec<ArchiveTargetStatus>,
    pub projects: Vec<ArchiveProjectStatus>,
}

/// Outcome of archiving (or dry-running) one session.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum ArchiveAction {
    Uploaded,
    WouldUpload,
    ManifestOnly,
    WouldUpdateManifest,
    Unchanged,
    SkippedBoundary,
    SkippedFilter,
    SkippedNotIdle,
    SkippedNoRecords,
    Quarantined,
    Failed,
}

/// Per-session line in `ArchiveRunSummary`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ArchiveSessionResult {
    pub session_key: String,
    pub project: String,
    pub target: String,
    pub action: ArchiveAction,
    pub revision: u32,
    pub raw_bytes: u64,
    pub compressed_bytes: u64,
    pub redactions: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Result of `codealong archive run` or the Settings "Archive now" call.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ArchiveRunSummary {
    pub dry_run: bool,
    pub scanned: u64,
    pub uploaded: u64,
    pub manifest_only: u64,
    pub unchanged: u64,
    pub skipped_boundary: u64,
    pub skipped_filter: u64,
    pub skipped_not_idle: u64,
    pub quarantined: u64,
    pub failed: u64,
    pub sessions: Vec<ArchiveSessionResult>,
}
