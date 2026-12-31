//! Per-project transcript archiving to GCS, S3/R2, or a local directory.
//!
//! Each project opts in via `[[projects]] archive = { target = "..." }` referencing a target in
//! `[[transcript_archive.targets]]`. Eligible sessions are scrubbed client-side (`redact.rs`),
//! paired with lightweight git workspace deltas (`git_state.rs`: `remote_anchor_sha` +
//! `start_patch.diff.gz` + `end_patch.diff.gz`) and a rich outcome `manifest.json` (`bundle.rs`),
//! and uploaded to immutable, content-addressed paths (`blobs/<sha256>.<ext>.gz` +
//! `snapshots/dt=YYYY-MM-DD/<session_uid>/rev-*.manifest.json`).
//!
//! Safety invariants:
//! - Default off per project; never archives `Elsewhere`, `Chats`, or remote-device lanes.
//! - Boundary-group accounts (`boundary.rs`) are skipped unless `include_boundary = true`.
//! - Project boundary isolation (`select.rs`): refuses sessions whose `cwd`, `session.work`, or
//!   exported transcript paths enter another project's folders/lanes, hidden/chat lanes, or a
//!   repo excluded by `only_repos`/`exclude_repos` (while allowing removed worktrees and
//!   non-project paths such as `/tmp`).
//! - Per-harness session-isolated raw extraction (`harness::Export`) never uploads shared SQLite
//!   databases (`opencode.db`, `state.vscdb`, `conversation_summaries.db`).

pub mod backend;
pub mod bundle;
pub mod git_state;
pub mod redact;
pub mod select;
pub mod store;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock, TryLockError};

use anyhow::{anyhow, bail, Result};
use serde::{Deserialize, Serialize};

use crate::archived::ArchivedIndex;
use crate::automate::Automation;
use crate::config::{ArchiveTargetCfg, Config, ProjectArchiveCfg, ProjectCfg, RedactMode};
use crate::engine::{Handle, Trouble};
use crate::harness;
use crate::model::{Board, Lane, Session};
use crate::util::{home, now_ms};

use self::backend::{sanitize_diagnostic, Backend};
use self::bundle::{build, env_roots, gzip_bytes, is_detached_from_lane, outcome_fingerprint, BuildInput, Manifest, ManifestBlob, ManifestGit, ManifestPr, ManifestRedaction, PreparedBundle};
use self::redact::{load_env_secrets, policy_hash, remember_env_secrets, scrub_text, start_patch_policy_hash, RedactOptions};
use self::select::{canonical_or_clean, Decision, ScopeIndex};
use self::store::{destination_key, SessionRecord, Store, StoredStartGit};
use sha2::{Digest, Sha256};

pub use codealong_model::transcript_archive::{
    ArchiveAction, ArchiveOverview, ArchiveProjectStatus, ArchiveRunSummary, ArchiveSessionResult, ArchiveTargetStatus,
};

/// Only capture `start_patch` for genuinely new sessions observed within this window of their
/// start/last-activity timestamp, so enabling archiving never stamps today's checkout onto
/// historical sessions.
const START_CAPTURE_MAX_AGE_MS: i64 = 5 * 60_000;

/// Options for an explicit `codealong archive run` or snapshot dry-run.
#[derive(Debug, Clone, Default)]
pub struct RunOptions {
    pub project: Option<String>,
    pub session_key: Option<String>,
    pub dry_run: bool,
    pub ignore_idle: bool,
    pub force: bool,
}

/// Output of `codealong archive inspect <session>`: exact scrubbed manifest + redaction counts.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct InspectReport {
    pub session_key: String,
    pub project: String,
    pub target: String,
    pub manifest_key: String,
    pub raw_bytes: u64,
    pub compressed_bytes: u64,
    pub would_quarantine: bool,
    pub manifest: Manifest,
}

/// Reusable fields loaded from an existing ledger record for manifest-only outcome revisions.
struct ReuseState {
    blobs: Vec<ManifestBlob>,
    git: Option<ManifestGit>,
    redaction: Option<ManifestRedaction>,
    prior_pr: Option<ManifestPr>,
}

/// Iterates every local `(lane, session)` across the live board and optional archived index,
/// deduplicated by session key.
fn all_local_sessions<'a>(board: &'a Board, archived: Option<&'a ArchivedIndex>) -> Vec<(&'a Lane, &'a Session)> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for lane in &board.lanes {
        if lane.device.is_some() {
            continue;
        }
        for s in &lane.sessions {
            if seen.insert(s.key.as_str()) {
                out.push((lane, s));
            }
        }
    }
    if let Some(arch) = archived {
        for (lane, s) in arch.iter() {
            if lane.device.is_none() && seen.insert(s.key.as_str()) {
                out.push((lane, s));
            }
        }
    }
    out
}

/// Returns per-target and per-project status counters (used by Settings and `codealong archive status`).
pub fn overview(cfg: &Config, board: &Board, archived: Option<&ArchivedIndex>) -> ArchiveOverview {
    let store = Store::open_default().ok();
    let now = now_ms();
    let scope = ScopeIndex::new(cfg, board);
    let all = all_local_sessions(board, archived);
    let targets = cfg
        .transcript_archive
        .targets
        .iter()
        .map(|t| ArchiveTargetStatus {
            name: t.name.clone(),
            provider: t.provider,
            bucket: t.bucket.clone(),
            prefix: t.prefix.clone(),
            auth: t.effective_auth(),
            has_credentials: backend::has_credentials(t),
            error: None,
        })
        .collect();

    let mut projects = Vec::new();
    for p in &cfg.projects {
        let Some(arch) = &p.archive else { continue };
        let Some(target) = cfg.transcript_archive.target(&arch.target) else { continue };
        let dest_key = destination_key(target);
        let counts = store.as_ref().and_then(|s| s.project_counts(&p.name, &dest_key).ok()).unwrap_or_default();
        let (mut pending, mut skipped_boundary) = (0u64, 0u64);
        for &(lane, s) in &all {
            if lane.project.trim() != p.name.trim() {
                continue;
            }
            match scope.evaluate(cfg, lane, s, now, true) {
                Decision::SkippedBoundary => skipped_boundary += 1,
                Decision::Eligible { archive, .. } => {
                    if needs_upload(cfg, lane, s, archive, &dest_key, store.as_ref()) {
                        pending += 1;
                    }
                }
                _ => {}
            }
        }
        projects.push(ArchiveProjectStatus {
            project: p.name.clone(),
            target: target.name.clone(),
            provider: target.provider,
            include_boundary: arch.include_boundary,
            archived: counts.archived,
            pending,
            skipped_boundary,
            quarantined: counts.quarantined,
            failed: counts.failed,
            last_uploaded_at: counts.last_uploaded_at,
            last_error: counts.last_error,
        });
    }
    ArchiveOverview { targets, projects }
}

fn effective_policy_hash(cfg: &Config, archive: &ProjectArchiveCfg) -> String {
    let include_git = archive.include_git_diff.unwrap_or(cfg.transcript_archive.include_git_diff);
    let opts = RedactOptions {
        mode: archive.redact.unwrap_or(cfg.transcript_archive.redact),
        include_images: archive.include_images.unwrap_or(cfg.transcript_archive.include_images),
        normalize_paths: cfg.transcript_archive.normalize_paths,
        home_dir: None,
        env_secrets: Vec::new(),
        custom_patterns: archive.custom_redact_patterns.clone(),
    };
    policy_hash(&opts, &archive.effective_env_redact_files(), include_git, cfg.transcript_archive.max_patch_bytes, archive.prefix.as_deref())
}

fn effective_start_policy_hash(cfg: &Config, archive: &ProjectArchiveCfg, opts: &RedactOptions) -> String {
    let include_git = archive.include_git_diff.unwrap_or(cfg.transcript_archive.include_git_diff);
    start_patch_policy_hash(opts, &archive.effective_env_redact_files(), include_git, cfg.transcript_archive.max_patch_bytes, archive.prefix.as_deref())
}

/// Returns the checkout directory whose git state belongs to `session`: normally `session.cwd`,
/// or `lane.path` when a live session started in one checkout (e.g. main) and works in a sibling
/// worktree lane (`session.cwd` is outside `lane.path` and `lane.path` exists on disk).
fn git_capture_path<'a>(lane: &'a Lane, session: &'a Session) -> &'a Path {
    if !lane.path.is_empty() && !session.cwd.is_empty() {
        if let (Some(cwd_c), Some(lane_c)) = (canonical_or_clean(&session.cwd), canonical_or_clean(&lane.path)) {
            if !cwd_c.starts_with(&lane_c) && Path::new(&lane.path).exists() {
                return Path::new(&lane.path);
            }
        }
    }
    Path::new(&session.cwd)
}

/// Fingerprint of the board's project/lane boundaries and repo filters, used to cache
/// `OutsideProject` refusals until either the transcript grows or project scope changes.
fn scope_fingerprint(cfg: &Config, board: &Board, archive: &ProjectArchiveCfg) -> String {
    let mut h = Sha256::new();
    let mut lane_entries: Vec<(&str, &str, &str)> = board
        .lanes
        .iter()
        .filter(|l| l.device.is_none() && !l.path.is_empty())
        .map(|l| (l.path.as_str(), l.project.as_str(), l.repo_slug.as_deref().unwrap_or("")))
        .collect();
    lane_entries.sort();
    for (p, proj, slug) in lane_entries {
        h.update(p.as_bytes());
        h.update(b"|");
        h.update(proj.as_bytes());
        h.update(b"|");
        h.update(slug.as_bytes());
        h.update(b"\n");
    }
    for proj in &cfg.projects {
        h.update(proj.name.as_bytes());
        for f in &proj.folders {
            h.update(b":");
            h.update(f.as_bytes());
        }
        h.update(b"\n");
    }
    for r in archive.only_repos.iter().chain(&archive.exclude_repos) {
        h.update(r.as_bytes());
        h.update(b"\0");
    }
    data_encoding::HEXLOWER.encode(&h.finalize()[..16])
}

/// True only when capturing the worktree's current git diff accurately reflects this session's
/// ending state: not detached from the lane, close enough to `last_activity` (so turning on
/// archiving doesn't stamp today's checkout onto historical idle sessions), and no other session
/// in this checkout has had newer activity since.
fn can_capture_end_git(cfg: &Config, lane: &Lane, session: &Session, now: i64) -> bool {
    if is_detached_from_lane(lane, session) {
        return false;
    }
    let max_age_ms = i64::from(cfg.transcript_archive.idle_minutes).max(1) * 60_000 + 30 * 60_000;
    if session.last_activity <= 0 || now.saturating_sub(session.last_activity) > max_age_ms {
        return false;
    }
    !lane.sessions.iter().any(|other| other.key != session.key && other.last_activity > session.last_activity)
}

/// Computes active per-target board notice messages directly from the ledger so failure and
/// quarantine notices persist across retry backoffs and subsequent passes until resolved.
pub fn compute_target_notices(cfg: &Config, store: &Store) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let mut checked = HashSet::new();
    for p in &cfg.projects {
        let Some(arch) = &p.archive else { continue };
        let Some(target) = cfg.transcript_archive.target(&arch.target) else { continue };
        if !checked.insert(target.name.clone()) {
            continue;
        }
        let dest_key = destination_key(target);
        if let Ok((failed, quarantined, latest)) = store.destination_issues(&dest_key) {
            if failed > 0 || quarantined > 0 {
                let mut parts = Vec::new();
                if failed > 0 {
                    parts.push(format!("{failed} failed"));
                }
                if quarantined > 0 {
                    parts.push(format!("{quarantined} quarantined"));
                }
                let detail = latest.map(|e| format!(": {e}")).unwrap_or_default();
                out.insert(target.name.clone(), format!("Transcript archive to {} has {} session(s){detail}", target.name, parts.join(", ")));
            }
        }
    }
    out
}

/// The sessions a copy of which failed to go to some target, and will be tried again.
/// `support` is Codealong's folder.
pub fn failed_sessions(support: &Path) -> Result<HashSet<String>> {
    let path = Store::path_in(support);
    if !path.exists() {
        return Ok(HashSet::new());
    }
    Store::open(&path)?.failed_sessions()
}

fn needs_upload(cfg: &Config, lane: &Lane, s: &Session, archive: &ProjectArchiveCfg, dest_key: &str, store: Option<&Store>) -> bool {
    let Some(acc) = cfg.accounts.iter().find(|a| a.name == s.account) else { return false };
    let prev = store.and_then(|st| st.get_session(&s.key, dest_key).ok().flatten());
    let prior_pr = prev.as_ref().and_then(parse_prior_pr);
    let outcome_fp = outcome_fingerprint(lane, s, prior_pr.as_ref());
    let policy_tag = format!(":p={}", effective_policy_hash(cfg, archive));
    let Some(raw_fp) = harness::adapter(s.harness).export_fingerprint(acc, s) else {
        return prev.as_ref().is_some_and(|r| r.status == "archived" && r.blobs_json.is_some() && r.source_fp.ends_with(&policy_tag) && r.outcome_fp != outcome_fp);
    };
    let fp = format!("{raw_fp}{policy_tag}");
    match prev {
        None => true,
        Some(rec) => rec.status != "archived" || rec.source_fp != fp || rec.outcome_fp != outcome_fp,
    }
}

/// Tests connectivity and write permissions for the named target.
pub fn test_target(cfg: &Config, target_name: &str) -> Result<String> {
    let target = cfg
        .transcript_archive
        .target(target_name)
        .ok_or_else(|| anyhow!("No transcript archive target named {target_name:?} in config.toml."))?;
    backend::build(target)?.test_access()
}

/// Saves S3 credentials for a named target into the OS secret store.
pub fn save_s3_credentials(cfg: &Config, target_name: &str, access_key_id: &str, secret_access_key: &str, session_token: Option<&str>) -> Result<()> {
    let target = cfg
        .transcript_archive
        .target(target_name)
        .ok_or_else(|| anyhow!("No transcript archive target named {target_name:?} in config.toml."))?;
    if target.provider != crate::config::ArchiveProvider::S3 {
        bail!("Target {target_name:?} uses provider {:?}; keychain access keys are for provider = \"s3\".", target.provider.as_str());
    }
    backend::s3::save_keychain_creds(target, access_key_id, secret_access_key, session_token)
}

/// Deletes stored S3 credentials for a named target from the OS secret store.
pub fn delete_s3_credentials(cfg: &Config, target_name: &str) -> Result<()> {
    let target = cfg
        .transcript_archive
        .target(target_name)
        .ok_or_else(|| anyhow!("No transcript archive target named {target_name:?} in config.toml."))?;
    backend::s3::delete_keychain_creds(target);
    Ok(())
}

/// Builds the exact scrubbed archive bundle for one session without uploading anything.
pub fn inspect_session(cfg: &Config, board: &Board, archived: Option<&ArchivedIndex>, session_key: &str) -> Result<InspectReport> {
    let (lane, session) = find_session(board, archived, session_key).ok_or_else(|| anyhow!("Session {session_key:?} not found on the board."))?;
    let scope = ScopeIndex::new(cfg, board);
    let Decision::Eligible { project, archive } = scope.evaluate(cfg, lane, session, now_ms(), true) else {
        bail!("Session {session_key:?} is not eligible for archiving under current project/boundary settings.");
    };
    let target = cfg.transcript_archive.target(&archive.target).ok_or_else(|| anyhow!("Missing target {:?}", archive.target))?;
    let store = Store::open_default()?;
    let prepared = match prepare_session(cfg, &scope, target, project, archive, lane, session, &store, 1, None, None, now_ms(), false, None)? {
        PrepareOutcome::Ready(p) => p,
        PrepareOutcome::NoRecords => bail!("No local transcript records found for {session_key}."),
        PrepareOutcome::OutsideProject => bail!("Session {session_key:?} contains records from outside project {:?}.", project.name),
    };
    let mode = archive.redact.unwrap_or(cfg.transcript_archive.redact);
    let would_quarantine = mode == RedactMode::Quarantine && prepared.report.high_severity_hits > 0;
    Ok(InspectReport {
        session_key: session.key.clone(),
        project: project.name.clone(),
        target: target.name.clone(),
        manifest_key: prepared.manifest_key,
        raw_bytes: prepared.raw_bytes,
        compressed_bytes: prepared.compressed_bytes,
        would_quarantine,
        manifest: prepared.manifest,
    })
}

/// Serializes write-capable archive passes (`run` and the periodic background automation) so a
/// manual `--backfill` and the 60s background worker never race on `archive.sqlite` or upload the
/// same sessions concurrently.
fn archive_pass_lock() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

/// Runs one archive pass over `board` (plus optional `archived` index), optionally scoped to one
/// project or session.
pub fn run(cfg: &Config, board: &Board, archived: Option<&ArchivedIndex>, opts: &RunOptions) -> Result<ArchiveRunSummary> {
    let _pass_guard = if opts.dry_run {
        None
    } else {
        Some(archive_pass_lock().lock().unwrap_or_else(|e| e.into_inner()))
    };
    let store = Store::open_default()?;
    run_with_store(cfg, board, archived, opts, &store, now_ms())
}

/// Acquires `archive_pass_lock()` (when `!opts.dry_run`) BEFORE invoking `load`, so a manual
/// `archive_run` waiting behind a background pass snapshots fresh config and board state instead
/// of acting on pre-wait `last_activity` or stale archive settings.
pub fn run_locked<F>(opts: &RunOptions, load: F) -> Result<ArchiveRunSummary>
where
    F: FnOnce() -> Result<(Arc<Config>, Arc<Board>, Option<Arc<ArchivedIndex>>)>,
{
    let _pass_guard = if opts.dry_run {
        None
    } else {
        Some(archive_pass_lock().lock().unwrap_or_else(|e| e.into_inner()))
    };
    let (cfg, board, archived) = load()?;
    let store = Store::open_default()?;
    run_with_store(&cfg, &board, archived.as_deref(), opts, &store, now_ms())
}

/// Scope of a short-circuitable auth error within a single archive pass:
/// - `Destination`: whole-target auth failure (401, missing/invalid credentials, expired OAuth/SSO)
///   that will fail identically for every project targeting the same destination.
/// - `Project`: HTTP 403 without a destination-wide signature/key error (e.g., prefix-scoped
///   `AccessDenied`), which only blocks further uploads for the same `(destination, project)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AuthBlockScope {
    Destination,
    Project,
}

fn auth_block_scope(err: &str) -> Option<AuthBlockScope> {
    if err.contains("failed (401)")
        || err.contains("No S3 credentials stored")
        || err.contains("AWS_ACCESS_KEY_ID is not set")
        || err.contains("AWS_SECRET_ACCESS_KEY is not set")
        || err.contains("running `aws configure export-credentials`")
        || err.contains("No Google Cloud ADC")
        || err.contains("GCS_ACCESS_TOKEN is not set")
        || err.contains("Google OAuth token refresh failed")
        || err.contains("gcloud auth")
        || err.contains("SignatureDoesNotMatch")
        || err.contains("InvalidAccessKeyId")
    {
        return Some(AuthBlockScope::Destination);
    }
    if err.contains("failed (403)") {
        return Some(AuthBlockScope::Project);
    }
    None
}

struct RunState<'a> {
    scope: ScopeIndex<'a>,
    backends: HashMap<String, Box<dyn Backend>>,
    env_cache: HashMap<String, BTreeMap<String, String>>,
    scope_fps: HashMap<String, String>,
    blocked_destinations: HashMap<String, String>,
    blocked_projects: HashMap<(String, String), String>,
}

pub fn run_with_store(cfg: &Config, board: &Board, archived: Option<&ArchivedIndex>, opts: &RunOptions, store: &Store, now: i64) -> Result<ArchiveRunSummary> {
    let mut summary = ArchiveRunSummary { dry_run: opts.dry_run, ..Default::default() };
    let mut state = RunState {
        scope: ScopeIndex::new(cfg, board),
        backends: HashMap::new(),
        env_cache: HashMap::new(),
        scope_fps: HashMap::new(),
        blocked_destinations: HashMap::new(),
        blocked_projects: HashMap::new(),
    };

    for (lane, s) in all_local_sessions(board, archived) {
        if let Some(p) = opts.project.as_deref() {
            if !lane.project.eq_ignore_ascii_case(p.trim()) {
                continue;
            }
        }
        if let Some(k) = opts.session_key.as_deref() {
            if s.key != k && s.id != k {
                continue;
            }
        }
        process_one(cfg, board, lane, s, opts, store, &mut state, &mut summary, now);
    }
    Ok(summary)
}

#[allow(clippy::too_many_arguments)]
fn process_one<'a>(
    cfg: &'a Config,
    board: &'a Board,
    lane: &Lane,
    session: &Session,
    opts: &RunOptions,
    store: &Store,
    state: &mut RunState<'a>,
    summary: &mut ArchiveRunSummary,
    now: i64,
) {
    let target_name = cfg.projects.iter().find(|p| p.name.trim() == lane.project.trim()).and_then(|p| p.archive.as_ref()).map(|a| a.target.clone()).unwrap_or_default();
    match state.scope.evaluate(cfg, lane, session, now, opts.ignore_idle) {
        Decision::NoConfig | Decision::SkippedRemote => return,
        Decision::SkippedBoundary => {
            summary.scanned += 1;
            summary.skipped_boundary += 1;
            summary.sessions.push(simple_result(session, &lane.project, &target_name, ArchiveAction::SkippedBoundary, None));
            return;
        }
        Decision::SkippedOutsideProject | Decision::SkippedFilter(_) => {
            summary.scanned += 1;
            summary.skipped_filter += 1;
            summary.sessions.push(simple_result(session, &lane.project, &target_name, ArchiveAction::SkippedFilter, None));
            return;
        }
        Decision::SkippedNotIdle => {
            summary.scanned += 1;
            summary.skipped_not_idle += 1;
            return;
        }
        Decision::Eligible { project, archive } => {
            summary.scanned += 1;
            let Some(target) = cfg.transcript_archive.target(&archive.target) else { return };
            let res = archive_eligible(cfg, board, target, project, archive, lane, session, opts, store, state, now);
            tally_result(summary, res);
        }
    }
}

fn parse_prior_pr(rec: &SessionRecord) -> Option<ManifestPr> {
    rec.pr_json.as_deref().and_then(|j| serde_json::from_str::<ManifestPr>(j).ok())
}

fn parse_reuse(rec: &SessionRecord) -> Option<ReuseState> {
    let blobs = rec.blobs_json.as_deref().and_then(|j| serde_json::from_str::<Vec<ManifestBlob>>(j).ok())?;
    if blobs.is_empty() {
        return None;
    }
    let git = rec.git_json.as_deref().and_then(|j| serde_json::from_str::<ManifestGit>(j).ok());
    let redaction = rec.redaction_json.as_deref().and_then(|j| serde_json::from_str::<ManifestRedaction>(j).ok());
    let prior_pr = parse_prior_pr(rec);
    Some(ReuseState { blobs, git, redaction, prior_pr })
}

enum Plan {
    Skip(ArchiveAction),
    Build { source_fp: String, outcome_fp: String, next_rev: u32, reuse: Option<ReuseState>, prior_pr: Option<ManifestPr> },
}

fn plan_session(
    cfg: &Config,
    archive: &ProjectArchiveCfg,
    lane: &Lane,
    session: &Session,
    raw_fp: Option<String>,
    scope_fp: &str,
    prev: Option<&SessionRecord>,
    opts: &RunOptions,
    now: i64,
) -> Plan {
    let mode = archive.redact.unwrap_or(cfg.transcript_archive.redact);
    let prior_pr = prev.and_then(parse_prior_pr);
    let outcome_fp = outcome_fingerprint(lane, session, prior_pr.as_ref());

    if !opts.force && !opts.dry_run {
        if let Some(rec) = prev {
            if rec.status == "failed" && rec.retry_after > now {
                return Plan::Skip(ArchiveAction::Unchanged);
            }
        }
    }

    let policy_tag = format!(":p={}", effective_policy_hash(cfg, archive));

    let Some(raw_fp) = raw_fp else {
        // Local transcript expired or was pruned: allow manifest-only outcome updates ONLY when
        // the previously archived blobs match the current active redaction/export policy and were
        // not quarantined.
        if let Some(rec) = prev {
            if !opts.force && rec.status == "archived" && rec.revision > 0 && rec.source_fp.ends_with(&policy_tag) && rec.outcome_fp != outcome_fp {
                if let Some(reuse) = parse_reuse(rec) {
                    return Plan::Build {
                        source_fp: rec.source_fp.clone(),
                        outcome_fp,
                        next_rev: rec.revision.saturating_add(1),
                        reuse: Some(reuse),
                        prior_pr,
                    };
                }
            }
            if rec.status == "archived" && rec.source_fp.ends_with(&policy_tag) && rec.outcome_fp == outcome_fp {
                return Plan::Skip(ArchiveAction::Unchanged);
            }
        }
        return Plan::Skip(ArchiveAction::SkippedNoRecords);
    };

    let source_fp = format!("{raw_fp}{policy_tag}");

    if let Some(rec) = prev {
        if !opts.force && !opts.dry_run && rec.status == "excluded" && rec.source_fp == source_fp && rec.outcome_fp == scope_fp {
            return Plan::Skip(ArchiveAction::Unchanged);
        }
        if !opts.force && !opts.dry_run && rec.status == "quarantined" && mode == RedactMode::Quarantine && rec.source_fp == source_fp {
            return Plan::Skip(ArchiveAction::Unchanged);
        }
        if !opts.force && rec.status == "archived" && rec.source_fp == source_fp && rec.outcome_fp == outcome_fp {
            return Plan::Skip(ArchiveAction::Unchanged);
        }
        // Keep manifest-only reuse across retries even if the previous manifest-only upload failed.
        if !opts.force && rec.revision > 0 && rec.source_fp == source_fp {
            if let Some(reuse) = parse_reuse(rec) {
                return Plan::Build { source_fp, outcome_fp, next_rev: rec.revision.saturating_add(1), reuse: Some(reuse), prior_pr };
            }
        }
        return Plan::Build { source_fp, outcome_fp, next_rev: rec.revision.saturating_add(1).max(1), reuse: None, prior_pr };
    }
    Plan::Build { source_fp, outcome_fp, next_rev: 1, reuse: None, prior_pr }
}

#[allow(clippy::too_many_arguments)]
fn archive_eligible<'a>(
    cfg: &'a Config,
    board: &'a Board,
    target: &ArchiveTargetCfg,
    project: &ProjectCfg,
    archive: &ProjectArchiveCfg,
    lane: &Lane,
    session: &Session,
    opts: &RunOptions,
    store: &Store,
    state: &mut RunState<'a>,
    now: i64,
) -> ArchiveSessionResult {
    let Some(account) = cfg.accounts.iter().find(|a| a.name == session.account) else {
        return simple_result(session, &project.name, &target.name, ArchiveAction::SkippedFilter, Some("account missing".into()));
    };
    let dest_key = destination_key(target);
    let prev = store.get_session(&session.key, &dest_key).ok().flatten();
    let raw_fp = harness::adapter(session.harness).export_fingerprint(account, session);
    let scope_fp = state
        .scope_fps
        .entry(project.name.clone())
        .or_insert_with(|| scope_fingerprint(cfg, board, archive))
        .clone();

    let (source_fp, outcome_fp, next_rev, reuse, prior_pr) = match plan_session(cfg, archive, lane, session, raw_fp, &scope_fp, prev.as_ref(), opts, now) {
        Plan::Skip(action) => return simple_result(session, &project.name, &target.name, action, None),
        Plan::Build { source_fp, outcome_fp, next_rev, reuse, prior_pr } => (source_fp, outcome_fp, next_rev, reuse, prior_pr),
    };

    if !opts.dry_run {
        let blocked = state
            .blocked_destinations
            .get(&dest_key)
            .or_else(|| state.blocked_projects.get(&(dest_key.clone(), project.name.clone())));
        if let Some(err) = blocked.cloned() {
            // Still remember any local `.env` values from this worktree so they stay scrubbed if
            // `.env` is deleted before credentials recover.
            let _ = build_redact_options(cfg, &project.name, archive, lane, session, true, Some(&mut state.env_cache));
            return simple_result(session, &project.name, &target.name, ArchiveAction::Failed, Some(err));
        }
    }

    let prepared = match prepare_session(cfg, &state.scope, target, project, archive, lane, session, store, next_rev, reuse, prior_pr, now, !opts.dry_run, Some(&mut state.env_cache)) {
        Ok(PrepareOutcome::Ready(p)) => p,
        Ok(PrepareOutcome::NoRecords) => return simple_result(session, &project.name, &target.name, ArchiveAction::SkippedNoRecords, None),
        Ok(PrepareOutcome::OutsideProject) => {
            if !opts.dry_run {
                let _ = store.record_excluded(&session.key, &dest_key, &project.name, &source_fp, &scope_fp, "records span outside project");
            }
            return simple_result(session, &project.name, &target.name, ArchiveAction::SkippedFilter, Some("records span outside project".into()));
        }
        Err(e) => {
            let err = sanitize_diagnostic(&format!("{e:#}"));
            if !opts.dry_run {
                let _ = store.record_failure(&session.key, &dest_key, &project.name, &err, now);
            }
            return simple_result(session, &project.name, &target.name, ArchiveAction::Failed, Some(err));
        }
    };

    let mode = archive.redact.unwrap_or(cfg.transcript_archive.redact);
    if mode == RedactMode::Quarantine && prepared.report.high_severity_hits > 0 {
        let msg = format!("Quarantined: {} high-severity secret match(es) detected", prepared.report.high_severity_hits);
        if !opts.dry_run {
            let _ = store.record_quarantined(&session.key, &dest_key, &project.name, &source_fp, &msg);
        }
        return make_result(session, project, target, ArchiveAction::Quarantined, next_rev, &prepared, Some(msg));
    }

    if opts.dry_run {
        let action = if prepared.manifest_only { ArchiveAction::WouldUpdateManifest } else { ArchiveAction::WouldUpload };
        return make_result(session, project, target, action, next_rev, &prepared, None);
    }

    if let Err(e) = upload_prepared(target, &dest_key, &prepared, store, &mut state.backends, opts.force) {
        let err = sanitize_diagnostic(&format!("{e:#}"));
        let _ = store.record_failure(&session.key, &dest_key, &project.name, &err, now);
        match auth_block_scope(&err) {
            Some(AuthBlockScope::Destination) => {
                state.blocked_destinations.insert(dest_key, err.clone());
            }
            Some(AuthBlockScope::Project) => {
                state.blocked_projects.insert((dest_key, project.name.clone()), err.clone());
            }
            None => {}
        }
        return make_result(session, project, target, ArchiveAction::Failed, next_rev, &prepared, Some(err));
    }

    let blobs_json = serde_json::to_string(&prepared.manifest.blobs).unwrap_or_else(|_| "[]".into());
    let git_json = prepared.manifest.git.as_ref().and_then(|g| serde_json::to_string(g).ok());
    let redaction_json = serde_json::to_string(&prepared.manifest.redaction).ok();
    let pr_json = prepared.manifest.outcome.pr.as_ref().and_then(|p| serde_json::to_string(p).ok());
    if let Err(e) = store.record_success(
        &session.key,
        &dest_key,
        &project.name,
        next_rev,
        &source_fp,
        &outcome_fp,
        &prepared.manifest_key,
        &blobs_json,
        git_json.as_deref(),
        redaction_json.as_deref(),
        pr_json.as_deref(),
        now,
    ) {
        return make_result(session, project, target, ArchiveAction::Failed, next_rev, &prepared, Some(format!("{LEDGER_RECORD_ERR_PREFIX} {e}")));
    }
    let action = if prepared.manifest_only { ArchiveAction::ManifestOnly } else { ArchiveAction::Uploaded };
    make_result(session, project, target, action, next_rev, &prepared, None)
}

fn make_result(
    session: &Session,
    project: &ProjectCfg,
    target: &ArchiveTargetCfg,
    action: ArchiveAction,
    revision: u32,
    prepared: &PreparedBundle,
    error: Option<String>,
) -> ArchiveSessionResult {
    ArchiveSessionResult {
        session_key: session.key.clone(),
        project: project.name.clone(),
        target: target.name.clone(),
        action,
        revision,
        raw_bytes: prepared.raw_bytes,
        compressed_bytes: prepared.compressed_bytes,
        redactions: prepared.manifest.redaction.total_redactions,
        error,
    }
}

enum PrepareOutcome {
    Ready(PreparedBundle),
    NoRecords,
    OutsideProject,
}

#[allow(clippy::too_many_arguments)]
fn prepare_session(
    cfg: &Config,
    scope: &ScopeIndex<'_>,
    target: &ArchiveTargetCfg,
    project: &ProjectCfg,
    archive: &ProjectArchiveCfg,
    lane: &Lane,
    session: &Session,
    store: &Store,
    revision: u32,
    reuse: Option<ReuseState>,
    prior_pr: Option<ManifestPr>,
    now: i64,
    persist_env_secrets: bool,
    env_cache: Option<&mut HashMap<String, BTreeMap<String, String>>>,
) -> Result<PrepareOutcome> {
    let Some(account) = cfg.accounts.iter().find(|a| a.name == session.account) else {
        return Ok(PrepareOutcome::NoRecords);
    };
    let manifest_only = reuse.is_some();
    let raw_blobs = if manifest_only {
        Vec::new()
    } else {
        let blobs = harness::adapter(session.harness).export_raw(account, session)?;
        if blobs.is_empty() {
            return Ok(PrepareOutcome::NoRecords);
        }
        // Whole-session isolation check across every exported record (catches visits dropped
        // from `session.work`'s 12-entry cap and cross-project subagent descendants).
        if !scope.exported_blobs_contained(&blobs, project.name.trim(), archive) {
            return Ok(PrepareOutcome::OutsideProject);
        }
        blobs
    };
    let redact_opts = build_redact_options(cfg, &project.name, archive, lane, session, persist_env_secrets, env_cache);
    let current_start_policy = effective_start_policy_hash(cfg, archive, &redact_opts);
    let want_git = !manifest_only && archive.include_git_diff.unwrap_or(cfg.transcript_archive.include_git_diff);
    let start_git = if want_git { store.get_start(&session.key).ok().flatten() } else { None };
    let preferred_anchor = start_git.as_ref().and_then(|s| s.remote_anchor_sha.as_deref());
    // Capture end_git only when the session still owns the checkout and its activity is recent
    // (avoiding stamping today's checkout onto historical idle sessions or shared worktrees).
    let end_git = (want_git && can_capture_end_git(cfg, lane, session, now))
        .then(|| git_state::capture(git_capture_path(lane, session), cfg.transcript_archive.max_patch_bytes, preferred_anchor))
        .flatten();

    let (reused_blobs, reused_git, reused_redaction, effective_prior_pr) = match reuse {
        Some(r) => (Some(r.blobs), r.git, r.redaction, r.prior_pr.or(prior_pr)),
        None => (None, None, None, prior_pr),
    };
    let prepared = build(BuildInput {
        cfg,
        target,
        project,
        proj_arch: archive,
        lane,
        session,
        revision,
        uploaded_at: now,
        raw_blobs,
        reused_blobs,
        reused_git,
        reused_redaction,
        prior_pr: effective_prior_pr,
        start_git: start_git.as_ref(),
        end_git: end_git.as_ref(),
        redact_opts: &redact_opts,
        current_policy_hash: &current_start_policy,
    })?;
    Ok(PrepareOutcome::Ready(prepared))
}

fn upload_prepared(
    target: &ArchiveTargetCfg,
    dest_key: &str,
    prepared: &PreparedBundle,
    store: &Store,
    backends: &mut HashMap<String, Box<dyn Backend>>,
    force: bool,
) -> Result<()> {
    if !backends.contains_key(dest_key) {
        backends.insert(dest_key.to_string(), backend::build(target)?);
    }
    let b = backends.get(dest_key).ok_or_else(|| anyhow!("missing backend {}", target.name))?;
    for blob in &prepared.blobs {
        if !force && store.has_blob(dest_key, &blob.meta.object_key)? {
            continue;
        }
        b.put_object(&blob.meta.object_key, &blob.compressed_bytes, "application/gzip", true)?;
        store.mark_blob_uploaded(dest_key, &blob.meta.object_key, &blob.meta.sha256, blob.meta.compressed_bytes)?;
    }
    b.put_object(&prepared.manifest_key, &prepared.manifest_json, "application/json", true)?;
    Ok(())
}

fn build_redact_options(
    cfg: &Config,
    project_name: &str,
    archive: &ProjectArchiveCfg,
    lane: &Lane,
    session: &Session,
    persist_env_secrets: bool,
    env_cache: Option<&mut HashMap<String, BTreeMap<String, String>>>,
) -> RedactOptions {
    let mode = archive.redact.unwrap_or(cfg.transcript_archive.redact);
    let env_secrets = if mode == RedactMode::Off {
        Vec::new()
    } else {
        let on_disk = load_env_secrets(&env_roots(lane, session), &archive.effective_env_redact_files());
        remember_env_secrets(project_name, &on_disk, persist_env_secrets, env_cache)
    };
    RedactOptions {
        mode,
        include_images: archive.include_images.unwrap_or(cfg.transcript_archive.include_images),
        normalize_paths: cfg.transcript_archive.normalize_paths,
        home_dir: Some(home().to_string_lossy().into_owned()),
        env_secrets,
        custom_patterns: archive.custom_redact_patterns.clone(),
    }
}

/// Captures a session's starting git delta once for genuinely new active sessions on an
/// archive-enabled project. Skips historical, archived, `earlier`, or detached sessions so
/// enabling archiving never stamps today's checkout onto older or removed-worktree sessions.
pub fn capture_start_if_needed(cfg: &Config, board: &Board, lane: &Lane, session: &Session, store: &Store, now: i64) {
    let scope = ScopeIndex::new(cfg, board);
    capture_start_if_needed_with(cfg, &scope, lane, session, store, now);
}

fn capture_start_if_needed_with(cfg: &Config, scope: &ScopeIndex<'_>, lane: &Lane, session: &Session, store: &Store, now: i64) {
    if session.archived || session.earlier || is_detached_from_lane(lane, session) {
        return;
    }
    let origin_ts = session.started_at.filter(|&t| t > 0).unwrap_or(session.last_activity);
    if origin_ts <= 0 || now.saturating_sub(origin_ts) > START_CAPTURE_MAX_AGE_MS {
        return;
    }
    let Decision::Eligible { project, archive } = scope.evaluate(cfg, lane, session, now, true) else { return };
    if !archive.include_git_diff.unwrap_or(cfg.transcript_archive.include_git_diff) {
        return;
    }
    if store.has_start(&session.key).unwrap_or(true) {
        return;
    }
    let Some(snap) = git_state::capture(git_capture_path(lane, session), cfg.transcript_archive.max_patch_bytes, None) else {
        return;
    };
    let opts = build_redact_options(cfg, &project.name, archive, lane, session, true, None);
    let p_hash = effective_start_policy_hash(cfg, archive, &opts);
    let (patch_gz, patch_raw_bytes, redactions_json) = match &snap.patch_bytes {
        Some(raw) => match scrub_text(raw, false, &opts) {
            Ok((scrubbed, report)) => (gzip_bytes(&scrubbed).ok(), scrubbed.len() as u64, serde_json::to_string(&report).ok()),
            Err(_) => return,
        },
        None => (None, snap.patch_uncompressed_bytes, None),
    };
    let start = StoredStartGit {
        captured_at: now,
        remote_anchor_sha: snap.remote_anchor_sha,
        head_sha: snap.head_sha,
        branch: snap.branch,
        dirty_files: snap.dirty_files,
        diff_stat: snap.diff_stat,
        patch_gz,
        patch_raw_bytes,
        patch_capped: snap.patch_capped,
        redactions_json,
        policy_hash: p_hash,
    };
    let _ = store.save_start_if_absent(&session.key, &start);
}

fn find_session<'a>(board: &'a Board, archived: Option<&'a ArchivedIndex>, key: &str) -> Option<(&'a Lane, &'a Session)> {
    for (lane, s) in all_local_sessions(board, archived) {
        if s.key == key || s.id == key {
            return Some((lane, s));
        }
    }
    None
}

fn simple_result(session: &Session, project: &str, target: &str, action: ArchiveAction, error: Option<String>) -> ArchiveSessionResult {
    ArchiveSessionResult {
        session_key: session.key.clone(),
        project: project.to_string(),
        target: target.to_string(),
        action,
        revision: 0,
        raw_bytes: 0,
        compressed_bytes: 0,
        redactions: 0,
        error,
    }
}

fn tally_result(summary: &mut ArchiveRunSummary, res: ArchiveSessionResult) {
    match res.action {
        ArchiveAction::Uploaded | ArchiveAction::WouldUpload => summary.uploaded += 1,
        ArchiveAction::ManifestOnly | ArchiveAction::WouldUpdateManifest => summary.manifest_only += 1,
        ArchiveAction::Unchanged | ArchiveAction::SkippedNoRecords => summary.unchanged += 1,
        ArchiveAction::SkippedBoundary => summary.skipped_boundary += 1,
        ArchiveAction::SkippedFilter => summary.skipped_filter += 1,
        ArchiveAction::SkippedNotIdle => summary.skipped_not_idle += 1,
        ArchiveAction::Quarantined => summary.quarantined += 1,
        ArchiveAction::Failed => summary.failed += 1,
    }
    if !matches!(res.action, ArchiveAction::Unchanged | ArchiveAction::SkippedNoRecords) {
        summary.sessions.push(res);
    }
}

// ---- Background automation (`serve.rs` Supervisor) ----

struct WorkerState {
    running: bool,
    last_run_ms: i64,
    seen_starts: HashSet<String>,
}

/// Board-driven automation registered with `serve.rs` `Supervisor`. Captures starting git state
/// for genuinely new sessions on archive-enabled projects and periodically runs a background
/// upload pass through `throttle::background` so `running` always clears even on panic.
pub struct TranscriptArchiveAutomation {
    state: Arc<Mutex<WorkerState>>,
}

impl Default for TranscriptArchiveAutomation {
    fn default() -> Self {
        Self {
            state: Arc::new(Mutex::new(WorkerState {
                running: false,
                last_run_ms: 0,
                seen_starts: HashSet::new(),
            })),
        }
    }
}

/// Minimum spacing between automatic background archive passes (ms).
const AUTO_INTERVAL_MS: i64 = 60_000;

struct WorkerOutcome {
    skipped: bool,
    newly_seen: Vec<String>,
    failed_targets: HashMap<String, String>,
    worker_error: Option<String>,
}

const LEDGER_RECORD_ERR_PREFIX: &str = "recording archive ledger:";

fn unpersisted_failure_notice(summary: &ArchiveRunSummary, failed_targets: &HashMap<String, String>) -> Option<String> {
    if summary.failed == 0 {
        return None;
    }
    let unpersisted: Vec<&ArchiveSessionResult> = summary
        .sessions
        .iter()
        .filter(|s| {
            s.action == ArchiveAction::Failed
                && (s.error.as_deref().is_some_and(|e| e.starts_with(LEDGER_RECORD_ERR_PREFIX))
                    || !failed_targets.contains_key(&s.target))
        })
        .collect();
    if unpersisted.is_empty() {
        return None;
    }
    let detail = unpersisted
        .iter()
        .find_map(|s| s.error.as_deref())
        .map(|e| format!(": {e}"))
        .unwrap_or_default();
    Some(format!("Transcript archive had {} failed session(s){detail}", unpersisted.len()))
}

fn run_background_tick(
    cfg: &Config,
    board: &Board,
    archived: Option<&ArchivedIndex>,
    seen_snapshot: &HashSet<String>,
    store: &Store,
    now: i64,
) -> WorkerOutcome {
    // Capture starting git state BEFORE trying the upload pass lock so fresh sessions created
    // during a long manual `--backfill` still capture within `START_CAPTURE_MAX_AGE_MS`.
    // `save_start_if_absent` uses `INSERT OR IGNORE`, so running alongside a manual pass is safe.
    let mut newly_seen = Vec::new();
    let scope = ScopeIndex::new(cfg, board);
    for (lane, s) in all_local_sessions(board, archived) {
        if !seen_snapshot.contains(&s.key) {
            capture_start_if_needed_with(cfg, &scope, lane, s, store, now);
            newly_seen.push(s.key.clone());
        }
    }
    let _pass_guard = match archive_pass_lock().try_lock() {
        Ok(g) => g,
        Err(TryLockError::Poisoned(p)) => p.into_inner(),
        Err(TryLockError::WouldBlock) => {
            return WorkerOutcome { skipped: true, newly_seen, failed_targets: HashMap::new(), worker_error: None };
        }
    };
    let (failed_targets, worker_error) = match run_with_store(cfg, board, archived, &RunOptions::default(), store, now) {
        Ok(summary) => {
            // Derive notices directly from the ledger so failures and quarantines stay visible
            // across retry backoffs and subsequent ticks until resolved.
            let targets = compute_target_notices(cfg, store);
            let err = unpersisted_failure_notice(&summary, &targets);
            (targets, err)
        }
        Err(e) => (
            compute_target_notices(cfg, store),
            Some(format!("Transcript archive pass failed: {}", sanitize_diagnostic(&format!("{e:#}")))),
        ),
    };
    WorkerOutcome { skipped: false, newly_seen, failed_targets, worker_error }
}

fn format_operational_trouble(worker_error: Option<String>, failed_targets: HashMap<String, String>) -> std::result::Result<(), String> {
    let mut parts = Vec::new();
    if let Some(err) = worker_error {
        parts.push(err);
    }
    let mut targets: Vec<(String, String)> = failed_targets.into_iter().collect();
    targets.sort_by(|a, b| a.0.cmp(&b.0));
    for (_, msg) in targets {
        parts.push(msg);
    }
    if parts.is_empty() {
        Ok(())
    } else {
        Err(parts.join(" "))
    }
}

impl Automation for TranscriptArchiveAutomation {
    fn name(&self) -> &'static str {
        "transcript-archive"
    }

    fn on_board(&mut self, engine: &Handle, board: &Board) -> std::result::Result<(), String> {
        if board.loading {
            return Ok(());
        }
        let Ok(cfg) = crate::config::current() else {
            return Ok(());
        };
        if !cfg.projects.iter().any(|p| p.archive.is_some()) {
            return Ok(());
        }
        let now = now_ms();
        let mut guard = self.state.lock().map_err(|_| "transcript-archive mutex poisoned".to_string())?;
        if guard.running || now.saturating_sub(guard.last_run_ms) < AUTO_INTERVAL_MS {
            return Ok(());
        }
        guard.running = true;
        guard.last_run_ms = now;
        let seen_snapshot = guard.seen_starts.clone();
        drop(guard);

        let state_done = Arc::clone(&self.state);
        let engine_work = engine.clone();
        let engine_done = engine.clone();
        codealong_sys::throttle::background(
            "transcript-archive",
            move || {
                let (board, archived) = engine_work.snapshot();
                match Store::open_default() {
                    Ok(store) => run_background_tick(&cfg, &board, Some(&archived), &seen_snapshot, &store, now),
                    Err(e) => WorkerOutcome {
                        skipped: false,
                        newly_seen: Vec::new(),
                        failed_targets: HashMap::new(),
                        worker_error: Some(format!("Could not open transcript archive ledger: {}", sanitize_diagnostic(&format!("{e:#}")))),
                    },
                }
            },
            move |outcome| {
                let Ok(mut g) = state_done.lock() else { return };
                g.running = false;
                let Some(outcome) = outcome else {
                    engine_done.automation_fault("archive-worker", Some("Transcript archive background pass stopped unexpectedly.".into()));
                    return;
                };
                g.seen_starts.extend(outcome.newly_seen);
                if outcome.skipped {
                    return;
                }
                engine_done.automation_fault("archive-worker", None);
                // Surface operational upload/quarantine/ledger problems via `Trouble::TranscriptArchive`
                // rather than `automation_fault` (which is reserved for stopped/panicked automations).
                engine_done.went(Trouble::TranscriptArchive, format_operational_trouble(outcome.worker_error, outcome.failed_targets));
            },
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{AccountCfg, ArchiveProvider};
    use crate::fixtures::{lane, session};
    use crate::model::{Pr, PrState, Status};

    fn demo_pr(number: u64, state: PrState, at: i64) -> Pr {
        Pr {
            number,
            title: format!("PR #{number}"),
            url: format!("https://github.com/acme/demo/pull/{number}"),
            state,
            checks: crate::model::Checks::default(),
            merge: crate::model::Merge::Clean,
            updated_at: at,
            merged_at: (state == PrState::Merged).then_some(at),
            closed_at: None,
            stale_approval: None,
        }
    }

    fn base_cfg(claude_home: &Path, claude_work_home: &Path, dest: &Path) -> Config {
        let mut cfg = Config::default();
        cfg.accounts.push(AccountCfg { name: "claude".into(), harness: "claude".into(), home: claude_home.to_string_lossy().into_owned(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None });
        cfg.accounts.push(AccountCfg { name: "claude-work".into(), harness: "claude".into(), home: claude_work_home.to_string_lossy().into_owned(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None });
        cfg.boundaries.push(crate::config::BoundaryCfg { name: "work".into(), accounts: vec!["claude-work".into()], ..Default::default() });
        cfg.transcript_archive.idle_minutes = 5;
        cfg.transcript_archive.include_git_diff = false;
        cfg.transcript_archive.targets.push(ArchiveTargetCfg {
            name: "local".into(),
            provider: ArchiveProvider::Local,
            bucket: dest.to_string_lossy().into_owned(),
            prefix: "v1".into(),
            endpoint: None,
            region: None,
            path_style: false,
            auth: None,
            impersonate_service_account: None,
            gcloud_account: None,
            aws_profile: None,
            credentials_file: None,
            project_id: None,
        });
        cfg.projects.push(ProjectCfg {
            name: "Demo".into(),
            repos: vec!["github.com/acme/*".into()],
            folders: vec![],
            chrome_profile: None,
            default: None,
            decisions: None,
            routing_prompt: None,
            default_bot: None,
            icon: None,
            env: Default::default(),
            archive: Some(ProjectArchiveCfg { target: "local".into(), ..Default::default() }),
        });
        cfg
    }

    #[test]
    fn end_to_end_archive_handles_redaction_pr_updates_repoint_force_expiry_and_worktree_reuse() {
        redact::clear_test_env_secrets();
        let root = crate::fixtures::scratch("archive-e2e");
        let claude_home = root.join("claude");
        let dest1 = root.join("bucket1");
        let dest2 = root.join("bucket2");
        let work = root.join("repo");
        let proj_dir = claude_home.join("projects/-work-repo");
        std::fs::create_dir_all(proj_dir.join("s1/subagents")).unwrap();
        std::fs::create_dir_all(&work).unwrap();
        std::fs::write(work.join(".env.local"), "VENDOR_SECRET=super-unique-vendor-token-9999\n").unwrap();
        let main_jsonl = proj_dir.join("s1.jsonl");
        std::fs::write(
            &main_jsonl,
            format!("{{\"type\":\"user\",\"cwd\":{},\"text\":\"token ghp_1234567890abcdefghij123456 and super-unique-vendor-token-9999\"}}\n", serde_json::to_string(&work.to_string_lossy()).unwrap()),
        ).unwrap();
        std::fs::write(proj_dir.join("s1/subagents/agent-1.jsonl"), "{\"isSidechain\":true,\"text\":\"sub\"}\n").unwrap();

        let mut cfg = base_cfg(&claude_home, &root.join("claude-work"), &dest1);
        let mut s1 = session("claude:claude:s1");
        s1.id = "s1".into();
        s1.account = "claude".into();
        s1.cwd = work.to_string_lossy().into_owned();
        s1.status = Status::Idle;
        s1.started_at = Some(1_000);
        s1.last_activity = 1_000;

        let mut s_bound = session("claude:claude-work:s2");
        s_bound.id = "s2".into();
        s_bound.account = "claude-work".into();
        s_bound.cwd = work.to_string_lossy().into_owned();
        s_bound.status = Status::Idle;
        s_bound.last_activity = 1_000;

        let mut l = lane(&work.to_string_lossy(), vec![s1, s_bound]);
        l.project = "Demo".into();
        l.repo_slug = Some("acme/demo".into());
        let mut board = Board { lanes: vec![l], ..Board::default() };

        let store = Store::open(&root.join("archive.sqlite")).unwrap();
        let now = 1_000 + 10 * 60_000;
        let dest1_key = destination_key(&cfg.transcript_archive.targets[0]);

        // Pass 1: uploads s1 (2 blobs), skips boundary s2.
        let r1 = run_with_store(&cfg, &board, None, &RunOptions::default(), &store, now).unwrap();
        assert_eq!(r1.uploaded, 1);
        assert_eq!(r1.skipped_boundary, 1);
        let rec1 = store.get_session("claude:claude:s1", &dest1_key).unwrap().unwrap();
        assert_eq!(rec1.revision, 1);
        let m1: Manifest = serde_json::from_slice(&std::fs::read(dest1.join(rec1.manifest_key.as_ref().unwrap())).unwrap()).unwrap();
        assert_eq!(m1.blobs.len(), 2);
        assert!(m1.redaction.total_redactions >= 2);
        let main_blob = m1.blobs.iter().find(|b| b.logical_path == "raw/main.jsonl").unwrap();
        let plain = String::from_utf8(bundle::gunzip_bytes(&std::fs::read(dest1.join(&main_blob.object_key)).unwrap()).unwrap()).unwrap();
        assert!(plain.contains("[REDACTED:GITHUB_TOKEN]") && plain.contains("[REDACTED:LOCAL_ENV:VENDOR_SECRET]"));
        assert!(!plain.contains("ghp_1234567890") && !plain.contains("super-unique-vendor-token-9999"));

        // Pass 2 (unchanged, even AFTER deleting `.env.local`!): deleting or rotating `.env`
        // must NEVER trigger an unnecessary re-upload of an already-archived transcript.
        std::fs::remove_file(work.join(".env.local")).unwrap();
        let r2 = run_with_store(&cfg, &board, None, &RunOptions::default(), &store, now + 60_000).unwrap();
        assert_eq!((r2.uploaded, r2.manifest_only, r2.unchanged), (0, 0, 1));

        // Pass 2b (full rebuild AFTER deleting `.env.local`!): resuming the session appends to
        // `s1.jsonl`, triggering a full rebuild while `.env.local` is gone. Remembered `.env`
        // secrets MUST still scrub `super-unique-vendor-token-9999` from the new blob!
        {
            use std::io::Write;
            let mut f = std::fs::OpenOptions::new().append(true).open(&main_jsonl).unwrap();
            writeln!(f, "{{\"type\":\"assistant\",\"text\":\"follow-up turn\"}}").unwrap();
        }
        let r2b = run_with_store(&cfg, &board, None, &RunOptions::default(), &store, now + 90_000).unwrap();
        assert_eq!(r2b.uploaded, 1);
        let rec2b = store.get_session("claude:claude:s1", &dest1_key).unwrap().unwrap();
        assert_eq!(rec2b.revision, 2);
        let m2b: Manifest = serde_json::from_slice(&std::fs::read(dest1.join(rec2b.manifest_key.as_ref().unwrap())).unwrap()).unwrap();
        let main_blob_2b = m2b.blobs.iter().find(|b| b.logical_path == "raw/main.jsonl").unwrap();
        let plain_2b = String::from_utf8(bundle::gunzip_bytes(&std::fs::read(dest1.join(&main_blob_2b.object_key)).unwrap()).unwrap()).unwrap();
        assert!(plain_2b.contains("[REDACTED:LOCAL_ENV:VENDOR_SECRET]"), "remembered env secret must still be scrubbed: {plain_2b}");
        assert!(!plain_2b.contains("super-unique-vendor-token-9999"), "rotated/deleted env secret leaked on full rebuild: {plain_2b}");

        // Pass 3 (PR opens & merges AFTER local transcript expires!): still emits manifest-only rev 3
        // AND preserves original redaction counts!
        std::fs::remove_file(&main_jsonl).unwrap();
        std::fs::remove_file(proj_dir.join("s1/subagents/agent-1.jsonl")).unwrap();
        board.lanes[0].pr = Some(demo_pr(42, PrState::Merged, now + 120_000));
        let r3 = run_with_store(&cfg, &board, None, &RunOptions::default(), &store, now + 120_000).unwrap();
        assert_eq!((r3.uploaded, r3.manifest_only), (0, 1));
        let rec2 = store.get_session("claude:claude:s1", &dest1_key).unwrap().unwrap();
        assert_eq!(rec2.revision, 3);
        let m2: Manifest = serde_json::from_slice(&std::fs::read(dest1.join(rec2.manifest_key.as_ref().unwrap())).unwrap()).unwrap();
        assert_eq!(m2.outcome.pr.as_ref().map(|p| p.number), Some(42));
        assert_eq!(m2.redaction.total_redactions, m2b.redaction.total_redactions);

        // Worktree reuse: s1 becomes `earlier = true` and lane moves to a brand-new PR #99.
        // s1 must NOT adopt PR #99 (stays unchanged with its original PR #42!).
        board.lanes[0].sessions[0].earlier = true;
        board.lanes[0].pr = Some(demo_pr(99, PrState::Open, now + 180_000));
        let r_reuse = run_with_store(&cfg, &board, None, &RunOptions::default(), &store, now + 180_000).unwrap();
        assert_eq!((r_reuse.uploaded, r_reuse.manifest_only, r_reuse.unchanged), (0, 0, 1));

        // Archived session on a reusable worktree (even with `earlier = false`, as board.rs sets)
        // must also NOT adopt a newer PR #100 on the reused worktree.
        board.lanes[0].sessions[0].earlier = false;
        board.lanes[0].sessions[0].archived = true;
        board.lanes[0].reuse = Some(crate::model::Reuse::Open);
        board.lanes[0].pr = Some(demo_pr(100, PrState::Open, now + 190_000));
        let r_arch_reuse = run_with_store(&cfg, &board, None, &RunOptions::default(), &store, now + 190_000).unwrap();
        assert_eq!(r_arch_reuse.manifest_only, 1); // archived flag changed from false -> true
        let rec_ar = store.get_session("claude:claude:s1", &dest1_key).unwrap().unwrap();
        let m_ar: Manifest = serde_json::from_slice(&std::fs::read(dest1.join(rec_ar.manifest_key.as_ref().unwrap())).unwrap()).unwrap();
        assert_eq!(m_ar.outcome.pr.as_ref().map(|p| p.number), Some(42), "archived session on reusable worktree must not adopt new PR #100");

        // Expired local transcript must NOT reuse old blobs when redaction policy changes.
        cfg.transcript_archive.redact = RedactMode::Quarantine;
        board.lanes[0].sessions[0].archived = false;
        board.lanes[0].reuse = None;
        board.lanes[0].pr = Some(demo_pr(101, PrState::Merged, now + 200_000));
        let r_exp_pol = run_with_store(&cfg, &board, None, &RunOptions::default(), &store, now + 200_000).unwrap();
        assert_eq!((r_exp_pol.uploaded, r_exp_pol.manifest_only), (0, 0), "expired transcript must not reuse blobs after policy change");
        cfg.transcript_archive.redact = RedactMode::Redact;

        // Restore transcript and test: (a) --force re-uploads a deleted blob; (b) repointing target
        // to bucket2 uploads both blobs + manifest into bucket2!
        board.lanes[0].sessions[0].earlier = false;
        std::fs::write(&main_jsonl, format!("{{\"type\":\"user\",\"cwd\":{},\"text\":\"hello clean\"}}\n", serde_json::to_string(&work.to_string_lossy()).unwrap())).unwrap();
        let r_re = run_with_store(&cfg, &board, None, &RunOptions::default(), &store, now + 240_000).unwrap();
        assert_eq!(r_re.uploaded, 1);
        let rec3 = store.get_session("claude:claude:s1", &dest1_key).unwrap().unwrap();
        let m3: Manifest = serde_json::from_slice(&std::fs::read(dest1.join(rec3.manifest_key.as_ref().unwrap())).unwrap()).unwrap();
        let blob_path = dest1.join(&m3.blobs[0].object_key);
        std::fs::remove_file(&blob_path).unwrap();
        assert!(!blob_path.exists());
        let r_force = run_with_store(&cfg, &board, None, &RunOptions { force: true, ..Default::default() }, &store, now + 300_000).unwrap();
        assert_eq!(r_force.uploaded, 1);
        assert!(blob_path.exists(), "--force must reassert immutable blob write");

        // Repoint target `local` from dest1 to dest2: blobs + manifest must upload to dest2.
        cfg.transcript_archive.targets[0].bucket = dest2.to_string_lossy().into_owned();
        let r_repoint = run_with_store(&cfg, &board, None, &RunOptions::default(), &store, now + 360_000).unwrap();
        assert_eq!(r_repoint.uploaded, 1);
        let dest2_key = destination_key(&cfg.transcript_archive.targets[0]);
        let rec_d2 = store.get_session("claude:claude:s1", &dest2_key).unwrap().unwrap();
        let m_d2: Manifest = serde_json::from_slice(&std::fs::read(dest2.join(rec_d2.manifest_key.as_ref().unwrap())).unwrap()).unwrap();
        assert!(dest2.join(&m_d2.blobs[0].object_key).exists());
    }

    #[test]
    fn start_patch_captured_with_redact_off_is_rescrubbed_and_quarantined_when_policy_tightens() {
        let root = crate::fixtures::scratch("archive-policy-upgrade");
        let claude_home = root.join("claude");
        let dest = root.join("bucket");
        let work = root.join("repo");
        let proj_dir = claude_home.join("projects/-work-repo");
        std::fs::create_dir_all(&proj_dir).unwrap();
        std::fs::create_dir_all(&work).unwrap();
        std::fs::write(
            proj_dir.join("s1.jsonl"),
            format!("{{\"type\":\"user\",\"cwd\":{},\"text\":\"clean prompt\"}}\n", serde_json::to_string(&work.to_string_lossy()).unwrap()),
        ).unwrap();

        let mut cfg = base_cfg(&claude_home, &root.join("cw"), &dest);
        cfg.transcript_archive.include_git_diff = true;
        cfg.transcript_archive.redact = RedactMode::Quarantine;

        let mut s1 = session("claude:claude:s1");
        s1.id = "s1".into();
        s1.account = "claude".into();
        s1.cwd = work.to_string_lossy().into_owned();
        s1.status = Status::Idle;
        s1.last_activity = 1_000;
        let mut l = lane(&work.to_string_lossy(), vec![s1]);
        l.project = "Demo".into();
        let board = Board { lanes: vec![l], ..Board::default() };

        // Simulate a start_patch that had been cached while `redact = "off"`, containing a secret.
        let store = Store::open(&root.join("archive.sqlite")).unwrap();
        store
            .save_start_if_absent(
                "claude:claude:s1",
                &StoredStartGit {
                    captured_at: 900,
                    remote_anchor_sha: Some("abcdef1".into()),
                    head_sha: Some("1234567".into()),
                    branch: Some("feat".into()),
                    dirty_files: 1,
                    diff_stat: Some("1 file changed".into()),
                    patch_gz: Some(gzip_bytes(b"+token = ghp_1234567890abcdefghij123456\n").unwrap()),
                    patch_raw_bytes: 40,
                    patch_capped: false,
                    redactions_json: None,
                    policy_hash: "old-off-policy".into(),
                },
            )
            .unwrap();

        let res = run_with_store(&cfg, &board, None, &RunOptions::default(), &store, 1_000 + 10 * 60_000).unwrap();
        assert_eq!(res.quarantined, 1, "start_patch secret must trigger quarantine when policy tightens");
        assert_eq!(res.uploaded, 0);
    }

    #[test]
    fn historical_session_does_not_capture_current_checkout_as_start_state() {
        let root = crate::fixtures::scratch("archive-historical-start");
        let work = root.join("repo");
        std::fs::create_dir_all(&work).unwrap();
        let cfg = base_cfg(&root.join("c"), &root.join("cw"), &root.join("b"));
        let mut s = session("claude:claude:old");
        s.cwd = work.to_string_lossy().into_owned();
        s.started_at = Some(1_000);
        s.last_activity = 1_000;
        let mut l = lane(&work.to_string_lossy(), vec![s.clone()]);
        l.project = "Demo".into();
        let board = Board { lanes: vec![l.clone()], ..Board::default() };
        let store = Store::open(&root.join("archive.sqlite")).unwrap();
        capture_start_if_needed(&cfg, &board, &l, &s, &store, 1_000 + 60 * 60_000);
        assert!(!store.has_start(&s.key).unwrap());
        // Old idle session (past idle + 30m window) also does not capture today's checkout as end_git.
        assert!(!can_capture_end_git(&cfg, &l, &s, 1_000 + 60 * 60_000));
        // Fresh idle session DOES capture end_git, unless another session worked in the lane later.
        assert!(can_capture_end_git(&cfg, &l, &s, 1_000 + 10 * 60_000));
        let mut newer = session("claude:claude:newer");
        newer.last_activity = 2_000;
        let mut shared = l.clone();
        shared.sessions.push(newer);
        assert!(!can_capture_end_git(&cfg, &shared, &s, 1_000 + 10 * 60_000));
    }

    #[test]
    fn removed_nested_worktree_preserves_merged_pr_and_backoff_preserves_notice() {
        let root = crate::fixtures::scratch("archive-removed-wt-and-notices");
        let claude_home = root.join("claude");
        let dest = root.join("bucket");
        let main_checkout = root.join("repo");
        let nested_wt = main_checkout.join(".claude/worktrees/feat-1");
        let proj_dir = claude_home.join("projects/-repo");
        std::fs::create_dir_all(&proj_dir).unwrap();
        std::fs::create_dir_all(&nested_wt).unwrap();
        std::fs::write(proj_dir.join("s1.jsonl"), "{\"type\":\"user\",\"text\":\"ship it\"}\n").unwrap();

        let cfg = base_cfg(&claude_home, &root.join("cw"), &dest);
        let mut s1 = session("claude:claude:s1");
        s1.id = "s1".into();
        s1.account = "claude".into();
        s1.cwd = nested_wt.to_string_lossy().into_owned();
        s1.status = Status::Idle;
        s1.last_activity = 1_000;
        let mut l = lane(&nested_wt.to_string_lossy(), vec![s1]);
        l.project = "Demo".into();
        l.branch = Some("feat-1".into());
        l.pr = Some(demo_pr(77, PrState::Merged, 2_000));
        let mut board = Board { lanes: vec![l], ..Board::default() };

        let store = Store::open(&root.join("archive.sqlite")).unwrap();
        let now = 1_000 + 10 * 60_000;
        let dest_key = destination_key(&cfg.transcript_archive.targets[0]);

        let r1 = run_with_store(&cfg, &board, None, &RunOptions::default(), &store, now).unwrap();
        assert_eq!(r1.uploaded, 1);

        // Now remove the nested worktree and fold the session onto the main checkout lane (`main`, no PR).
        std::fs::remove_dir_all(&nested_wt).unwrap();
        board.lanes[0].path = main_checkout.to_string_lossy().into_owned();
        board.lanes[0].branch = Some("main".into());
        board.lanes[0].pr = None;
        let r2 = run_with_store(&cfg, &board, None, &RunOptions::default(), &store, now + 60_000).unwrap();
        assert_eq!((r2.uploaded, r2.manifest_only, r2.unchanged), (0, 0, 1), "removing worktree must not drop merged PR #77 or stamp main branch");

        // Ledger-driven target notices stay visible during retry backoff and clear only on recovery.
        store.record_failure("claude:claude:s2", &dest_key, "Demo", "boom", now).unwrap();
        let notices_during_backoff = compute_target_notices(&cfg, &store);
        assert!(notices_during_backoff.get("local").is_some_and(|m| m.contains("1 failed") && m.contains("boom")));
        store.record_success("claude:claude:s2", &dest_key, "Demo", 1, "fp", "out", "m", "[]", None, None, None, now + 10_000).unwrap();
        assert!(compute_target_notices(&cfg, &store).is_empty());
    }

    #[test]
    fn live_cross_checkout_session_keeps_pr_branch_and_captures_lane_git_state() {
        redact::clear_test_env_secrets();
        let root = crate::fixtures::scratch("archive-cross-checkout");
        let claude_home = root.join("claude");
        let dest = root.join("bucket");
        let main_checkout = root.join("repo");
        let sibling_wt = root.join("repo-feat");
        let proj_dir = claude_home.join("projects/-repo");
        std::fs::create_dir_all(&proj_dir).unwrap();
        std::fs::create_dir_all(&main_checkout).unwrap();

        // Create a real git repo + sibling worktree so end_git captures the sibling's diff.
        let run_git = |cwd: &Path, args: &[&str]| {
            let status = std::process::Command::new("git")
                .current_dir(cwd)
                .env("GIT_AUTHOR_NAME", "Test")
                .env("GIT_AUTHOR_EMAIL", "test@example.com")
                .env("GIT_COMMITTER_NAME", "Test")
                .env("GIT_COMMITTER_EMAIL", "test@example.com")
                .args(args)
                .status()
                .unwrap();
            assert!(status.success(), "git {args:?} failed");
        };
        run_git(&main_checkout, &["init", "-b", "main"]);
        std::fs::write(main_checkout.join("file.txt"), "base\n").unwrap();
        run_git(&main_checkout, &["add", "."]);
        run_git(&main_checkout, &["commit", "-m", "init"]);
        run_git(&main_checkout, &["worktree", "add", "-b", "feat-sibling", sibling_wt.to_str().unwrap()]);
        std::fs::write(sibling_wt.join("file.txt"), "base\nsibling-edit\n").unwrap();

        std::fs::write(proj_dir.join("s1.jsonl"), "{\"type\":\"user\",\"text\":\"cross checkout\"}\n").unwrap();

        let mut cfg = base_cfg(&claude_home, &root.join("cw"), &dest);
        cfg.transcript_archive.include_git_diff = true;
        let mut s1 = session("claude:claude:s1");
        s1.id = "s1".into();
        s1.account = "claude".into();
        // Session started in main_checkout, but `board.rs` placed it on the sibling worktree lane.
        s1.cwd = main_checkout.to_string_lossy().into_owned();
        s1.status = Status::Idle;
        s1.last_activity = 1_000;

        let mut l_main = lane(&main_checkout.to_string_lossy(), vec![]);
        l_main.project = "Demo".into();
        l_main.branch = Some("main".into());
        let mut l_sib = lane(&sibling_wt.to_string_lossy(), vec![s1]);
        l_sib.project = "Demo".into();
        l_sib.branch = Some("feat-sibling".into());
        l_sib.pr = Some(demo_pr(55, PrState::Open, 2_000));
        let board = Board { lanes: vec![l_main, l_sib], ..Board::default() };

        assert!(!is_detached_from_lane(&board.lanes[1], &board.lanes[1].sessions[0]));

        let store = Store::open(&root.join("archive.sqlite")).unwrap();
        let now = 1_000 + 10 * 60_000;
        let dest_key = destination_key(&cfg.transcript_archive.targets[0]);
        let r = run_with_store(&cfg, &board, None, &RunOptions::default(), &store, now).unwrap();
        assert_eq!(r.uploaded, 1);

        let rec = store.get_session("claude:claude:s1", &dest_key).unwrap().unwrap();
        let m: Manifest = serde_json::from_slice(&std::fs::read(dest.join(rec.manifest_key.as_ref().unwrap())).unwrap()).unwrap();
        assert_eq!(m.branch.as_deref(), Some("feat-sibling"));
        assert_eq!(m.outcome.pr.as_ref().map(|p| p.number), Some(55));
        let end_patch = m.blobs.iter().find(|b| b.kind == "git_end_patch").expect("sibling worktree end_patch must be captured");
        let patch_text = String::from_utf8(bundle::gunzip_bytes(&std::fs::read(dest.join(&end_patch.object_key)).unwrap()).unwrap()).unwrap();
        assert!(patch_text.contains("sibling-edit"), "expected diff from sibling worktree lane, got: {patch_text}");
    }

    #[test]
    fn removed_worktree_first_archive_and_full_rebuild_preserve_session_branch() {
        redact::clear_test_env_secrets();
        let root = crate::fixtures::scratch("archive-removed-wt-branch");
        let claude_home = root.join("claude");
        let dest = root.join("bucket");
        let main_checkout = root.join("repo");
        let gone_wt = root.join("repo-gone");
        let proj_dir = claude_home.join("projects/-repo");
        std::fs::create_dir_all(&proj_dir).unwrap();
        std::fs::create_dir_all(&main_checkout).unwrap();
        let main_jsonl = proj_dir.join("s1.jsonl");
        std::fs::write(&main_jsonl, "{\"type\":\"user\",\"text\":\"first turn\"}\n").unwrap();

        let cfg = base_cfg(&claude_home, &root.join("cw"), &dest);
        let mut s1 = session("claude:claude:s1");
        s1.id = "s1".into();
        s1.account = "claude".into();
        s1.cwd = gone_wt.to_string_lossy().into_owned(); // does not exist on disk
        s1.branch = Some("feat-removed".into());
        s1.status = Status::Idle;
        s1.last_activity = 1_000;

        let mut l = lane(&main_checkout.to_string_lossy(), vec![s1]);
        l.project = "Demo".into();
        l.branch = Some("main".into());
        let board = Board { lanes: vec![l], ..Board::default() };

        let store = Store::open(&root.join("archive.sqlite")).unwrap();
        let now = 1_000 + 10 * 60_000;
        let dest_key = destination_key(&cfg.transcript_archive.targets[0]);

        // First archive after worktree removal preserves `session.branch`.
        let r1 = run_with_store(&cfg, &board, None, &RunOptions::default(), &store, now).unwrap();
        assert_eq!(r1.uploaded, 1);
        let rec1 = store.get_session("claude:claude:s1", &dest_key).unwrap().unwrap();
        let m1: Manifest = serde_json::from_slice(&std::fs::read(dest.join(rec1.manifest_key.as_ref().unwrap())).unwrap()).unwrap();
        assert_eq!(m1.branch.as_deref(), Some("feat-removed"));

        // Full rebuild (transcript grows) also preserves `session.branch`.
        {
            use std::io::Write;
            let mut f = std::fs::OpenOptions::new().append(true).open(&main_jsonl).unwrap();
            writeln!(f, "{{\"type\":\"assistant\",\"text\":\"second turn\"}}").unwrap();
        }
        let r2 = run_with_store(&cfg, &board, None, &RunOptions::default(), &store, now + 60_000).unwrap();
        assert_eq!(r2.uploaded, 1);
        let rec2 = store.get_session("claude:claude:s1", &dest_key).unwrap().unwrap();
        let m2: Manifest = serde_json::from_slice(&std::fs::read(dest.join(rec2.manifest_key.as_ref().unwrap())).unwrap()).unwrap();
        assert_eq!(m2.branch.as_deref(), Some("feat-removed"));
    }

    #[test]
    fn excluded_and_quarantined_clear_cached_blobs_preventing_stale_rearchive() {
        redact::clear_test_env_secrets();
        let root = crate::fixtures::scratch("archive-excluded-clears-blobs");
        let claude_home = root.join("claude");
        let dest = root.join("bucket");
        let work_demo = root.join("demo");
        let work_other = root.join("other");
        let proj_dir = claude_home.join("projects/-demo");
        std::fs::create_dir_all(&proj_dir).unwrap();
        std::fs::create_dir_all(&work_demo).unwrap();
        std::fs::create_dir_all(&work_other).unwrap();
        let main_jsonl = proj_dir.join("s1.jsonl");
        std::fs::write(&main_jsonl, format!("{{\"type\":\"user\",\"cwd\":{},\"text\":\"clean\"}}\n", serde_json::to_string(&work_demo.to_string_lossy()).unwrap())).unwrap();

        let cfg = base_cfg(&claude_home, &root.join("cw"), &dest);
        let mut s1 = session("claude:claude:s1");
        s1.id = "s1".into();
        s1.account = "claude".into();
        s1.cwd = work_demo.to_string_lossy().into_owned();
        s1.status = Status::Idle;
        s1.last_activity = 1_000;

        let mut l_demo = lane(&work_demo.to_string_lossy(), vec![s1]);
        l_demo.project = "Demo".into();
        let mut l_other = lane(&work_other.to_string_lossy(), vec![]);
        l_other.project = "Other".into();
        let mut board = Board { lanes: vec![l_demo, l_other], ..Board::default() };

        let store = Store::open(&root.join("archive.sqlite")).unwrap();
        let now = 1_000 + 10 * 60_000;
        let dest_key = destination_key(&cfg.transcript_archive.targets[0]);

        // Rev 1 archives cleanly.
        assert_eq!(run_with_store(&cfg, &board, None, &RunOptions::default(), &store, now).unwrap().uploaded, 1);
        assert!(store.get_session("claude:claude:s1", &dest_key).unwrap().unwrap().blobs_json.is_some());

        // Session resumes and touches another project -> excluded, clearing cached `blobs_json`.
        {
            use std::io::Write;
            let mut f = std::fs::OpenOptions::new().append(true).open(&main_jsonl).unwrap();
            writeln!(f, "{{\"type\":\"tool_use\",\"file_path\":{}}}", serde_json::to_string(&work_other.join("secret.rs").to_string_lossy()).unwrap()).unwrap();
        }
        let r_excl = run_with_store(&cfg, &board, None, &RunOptions::default(), &store, now + 60_000).unwrap();
        assert_eq!((r_excl.uploaded, r_excl.manifest_only, r_excl.skipped_filter), (0, 0, 1));
        let rec_excl = store.get_session("claude:claude:s1", &dest_key).unwrap().unwrap();
        assert_eq!(rec_excl.status, "excluded");
        assert!(rec_excl.blobs_json.is_none(), "record_excluded must clear cached blobs_json");

        // Another worktree is added -> `scope_fp` changes -> must re-check and stay excluded, NEVER
        // reuse rev-1's blobs and mark `archived`!
        let mut l_extra = lane(&root.join("extra").to_string_lossy(), vec![]);
        l_extra.project = "Demo".into();
        board.lanes.push(l_extra);
        let r_scope = run_with_store(&cfg, &board, None, &RunOptions::default(), &store, now + 120_000).unwrap();
        assert_eq!((r_scope.uploaded, r_scope.manifest_only, r_scope.skipped_filter), (0, 0, 1));
        assert_eq!(store.get_session("claude:claude:s1", &dest_key).unwrap().unwrap().status, "excluded");

        // `record_quarantined` also clears cached `blobs_json` on an existing archived record.
        store.record_success("claude:claude:q1", &dest_key, "Demo", 1, "fp1", "out1", "m1", "[{}]", Some("{}"), Some("{}"), None, now).unwrap();
        store.record_quarantined("claude:claude:q1", &dest_key, "Demo", "fp2", "secret hit").unwrap();
        let rec_q = store.get_session("claude:claude:q1", &dest_key).unwrap().unwrap();
        assert_eq!(rec_q.status, "quarantined");
        assert!(rec_q.blobs_json.is_none() && rec_q.git_json.is_none() && rec_q.redaction_json.is_none());
    }

    #[test]
    fn operational_archive_notice_uses_trouble_title_not_automation_stopped() {
        let (handle, mut next_board) = Handle::for_tests_engine();
        let mut failed = HashMap::new();
        failed.insert("r2".into(), "Transcript archive to r2 has 1 failed session(s): timeout".into());
        handle.went(Trouble::TranscriptArchive, format_operational_trouble(None, failed));
        let board = next_board();
        let notice = board.notices.iter().find(|n| n.key == "transcript-archive").expect("expected transcript-archive notice");
        assert_eq!(notice.title, "Transcript archiving has a problem");
        assert!(!notice.title.to_ascii_lowercase().contains("stopped"));
        assert!(notice.text.contains("r2"));

        handle.went(Trouble::TranscriptArchive, format_operational_trouble(None, HashMap::new()));
        let cleared = next_board();
        assert!(!cleared.notices.iter().any(|n| n.key == "transcript-archive"));

        // Ledger write errors that never persist a failed row in `session_archives` must still
        // surface via `Trouble::TranscriptArchive` — even when another (or the same) target
        // already has an unrelated quarantined row in `failed_targets`.
        let mut unpersisted = ArchiveRunSummary { failed: 1, ..Default::default() };
        unpersisted.sessions.push(ArchiveSessionResult {
            session_key: "claude:claude:s1".into(),
            project: "Alpha".into(),
            target: "r2".into(),
            action: ArchiveAction::Failed,
            revision: 1,
            raw_bytes: 0,
            compressed_bytes: 0,
            redactions: 0,
            error: Some("recording archive ledger: disk I/O error".into()),
        });
        let worker_err = unpersisted_failure_notice(&unpersisted, &HashMap::new()).expect("unpersisted failure notice");
        assert!(worker_err.contains("1 failed session(s)"), "{worker_err}");
        assert!(worker_err.contains("recording archive ledger"), "{worker_err}");

        let mut unrelated_quarantine = HashMap::new();
        unrelated_quarantine.insert("gcs".into(), "Transcript archive to gcs has 1 quarantined session(s)".into());
        assert!(unpersisted_failure_notice(&unpersisted, &unrelated_quarantine).is_some());

        let mut same_target_quarantine = HashMap::new();
        same_target_quarantine.insert("r2".into(), "Transcript archive to r2 has 1 quarantined session(s)".into());
        assert!(unpersisted_failure_notice(&unpersisted, &same_target_quarantine).is_some());

        // Ordinary upload failure already represented in `failed_targets` isn't duplicated.
        let mut persisted_upload = ArchiveRunSummary { failed: 1, ..Default::default() };
        persisted_upload.sessions.push(ArchiveSessionResult {
            session_key: "claude:claude:s2".into(),
            project: "Alpha".into(),
            target: "r2".into(),
            action: ArchiveAction::Failed,
            revision: 1,
            raw_bytes: 0,
            compressed_bytes: 0,
            redactions: 0,
            error: Some("S3 PUT failed (500)".into()),
        });
        assert_eq!(unpersisted_failure_notice(&persisted_upload, &same_target_quarantine), None);
    }

    #[test]
    fn background_tick_still_captures_start_git_while_pass_lock_is_held() {
        redact::clear_test_env_secrets();
        let root = crate::fixtures::scratch("archive-bg-lock-start");
        let claude_home = root.join("claude");
        let work = root.join("repo");
        let dest = root.join("dest");
        let proj_dir = claude_home.join("projects/-repo");
        std::fs::create_dir_all(&proj_dir).unwrap();
        std::fs::create_dir_all(&work).unwrap();
        assert!(std::process::Command::new("git").args(["init", "-q"]).current_dir(&work).status().unwrap().success());
        assert!(std::process::Command::new("git").args(["config", "user.email", "t@example.com"]).current_dir(&work).status().unwrap().success());
        assert!(std::process::Command::new("git").args(["config", "user.name", "T"]).current_dir(&work).status().unwrap().success());
        std::fs::write(work.join("a.txt"), "initial\n").unwrap();
        assert!(std::process::Command::new("git").args(["add", "."]).current_dir(&work).status().unwrap().success());
        assert!(std::process::Command::new("git").args(["commit", "-qm", "init"]).current_dir(&work).status().unwrap().success());
        std::fs::write(proj_dir.join("s1.jsonl"), "{\"type\":\"user\",\"text\":\"fresh session\"}\n").unwrap();
        std::fs::write(proj_dir.join("s2.jsonl"), "{\"type\":\"user\",\"text\":\"idle session\"}\n").unwrap();

        let mut cfg = base_cfg(&claude_home, &root.join("claude-work"), &dest);
        cfg.transcript_archive.include_git_diff = true;
        let now = 2_000_000_000i64;
        let mut l = lane("l1", vec![]);
        l.project = "Demo".into();
        l.path = work.to_string_lossy().into_owned();
        let mut s1 = session("claude:claude:s1");
        s1.id = "s1".into();
        s1.account = "claude".into();
        s1.cwd = l.path.clone();
        s1.started_at = Some(now - 10_000);
        s1.last_activity = now - 10_000;
        s1.status = Status::Working;

        let mut s2 = session("claude:claude:s2");
        s2.id = "s2".into();
        s2.account = "claude".into();
        s2.cwd = l.path.clone();
        s2.started_at = Some(now - 3_600_000);
        s2.last_activity = now - 3_600_000;
        s2.status = Status::Idle;

        l.sessions = vec![s1, s2];
        let mut board = Board::default();
        board.lanes = vec![l];
        let store = Store::open(&root.join("archive.sqlite")).unwrap();

        // Hold the write pass lock as a manual `--backfill` would.
        let held = archive_pass_lock().lock().unwrap_or_else(|e| e.into_inner());
        let outcome = run_background_tick(&cfg, &board, None, &HashSet::new(), &store, now);
        assert!(outcome.skipped, "upload pass should yield while manual pass holds archive_pass_lock");
        assert!(outcome.newly_seen.iter().any(|k| k == "claude:claude:s1"), "fresh session should still be marked seen");
        assert!(store.has_start("claude:claude:s1").unwrap(), "starting git state must be captured even while manual pass holds the lock");
        assert!(!dest.exists(), "idle session s2 must not be uploaded while pass lock is held");

        // Once the manual pass releases the lock, the next background tick uploads idle `s2`.
        drop(held);
        let seen: HashSet<String> = outcome.newly_seen.into_iter().collect();
        let after = run_background_tick(&cfg, &board, None, &seen, &store, now);
        assert!(!after.skipped);
        assert!(after.worker_error.is_none(), "{:?}", after.worker_error);
        let dest_key = destination_key(&cfg.transcript_archive.targets[0]);
        let rec = store.get_session("claude:claude:s2", &dest_key).unwrap().expect("s2 archived once lock released");
        assert_eq!(rec.status, "archived");
    }

    #[test]
    fn destination_auth_error_short_circuits_remaining_sessions_in_pass() {
        redact::clear_test_env_secrets();
        let root = crate::fixtures::scratch("archive-auth-short-circuit");
        let claude_home = root.join("claude");
        let work = root.join("repo");
        let proj_dir = claude_home.join("projects/-repo");
        std::fs::create_dir_all(&proj_dir).unwrap();
        std::fs::create_dir_all(&work).unwrap();
        std::fs::write(proj_dir.join("s1.jsonl"), "{\"type\":\"user\",\"text\":\"one\"}\n").unwrap();
        std::fs::write(proj_dir.join("s2.jsonl"), "{\"type\":\"user\",\"text\":\"two\"}\n").unwrap();

        let mut cfg = base_cfg(&claude_home, &root.join("cw"), &root.join("bucket"));
        // Verify destination-wide vs per-project auth error classification.
        assert_eq!(auth_block_scope("S3 PUT k failed (401): Unauthorized"), Some(AuthBlockScope::Destination));
        assert_eq!(auth_block_scope("S3 PUT k failed (403): SignatureDoesNotMatch"), Some(AuthBlockScope::Destination));
        assert_eq!(auth_block_scope("S3 PUT k failed (403): AccessDenied"), Some(AuthBlockScope::Project));
        assert_eq!(auth_block_scope("No S3 credentials stored for target \"r2\""), Some(AuthBlockScope::Destination));
        assert_eq!(auth_block_scope("running `aws configure export-credentials`: expired"), Some(AuthBlockScope::Destination));
        assert_eq!(auth_block_scope("GCS_ACCESS_TOKEN is not set"), Some(AuthBlockScope::Destination));
        assert_eq!(auth_block_scope("Google OAuth token refresh failed (400): invalid_grant"), Some(AuthBlockScope::Destination));
        assert_eq!(auth_block_scope("connection reset by peer"), None);

        cfg.transcript_archive.targets[0].provider = ArchiveProvider::S3;
        cfg.transcript_archive.targets[0].bucket = "codealong-test-bucket".into();
        cfg.transcript_archive.targets[0].endpoint = Some("https://127.0.0.1:1".into());
        cfg.transcript_archive.targets[0].auth = Some(crate::config::ArchiveAuth::Env);
        // Ensure missing env vars trigger an immediate credential error without network I/O.
        if std::env::var("AWS_ACCESS_KEY_ID").is_ok() {
            // Skip live env mutation when developer shell happens to export AWS keys.
            return;
        }

        let mut s1 = session("claude:claude:s1");
        s1.id = "s1".into();
        s1.account = "claude".into();
        s1.cwd = work.to_string_lossy().into_owned();
        s1.status = Status::Idle;
        s1.last_activity = 1_000;
        let mut s2 = s1.clone();
        s2.key = "claude:claude:s2".into();
        s2.id = "s2".into();
        let mut s3 = s1.clone();
        s3.key = "claude:claude:s3".into();
        s3.id = "s3".into();
        std::fs::write(proj_dir.join("s3.jsonl"), "{\"type\":\"user\",\"text\":\"already archived\"}\n").unwrap();

        let mut l = lane(&work.to_string_lossy(), vec![s1, s2, s3.clone()]);
        l.project = "Demo".into();
        let board = Board { lanes: vec![l.clone()], ..Board::default() };
        let store = Store::open(&root.join("archive.sqlite")).unwrap();
        let dest_key = destination_key(&cfg.transcript_archive.targets[0]);

        // Pre-mark s3 as already archived and unchanged: after s1 hits a destination auth error,
        // s2 (which needs upload) must short-circuit as Failed without entering backoff, while s3
        // (which is Plan::Skip) must remain Unchanged rather than being falsely reported as Failed.
        let acc = &cfg.accounts[0];
        let arch = cfg.projects[0].archive.as_ref().unwrap();
        let s3_fp = format!(
            "{}:p={}",
            harness::adapter(s3.harness).export_fingerprint(acc, &s3).unwrap(),
            effective_policy_hash(&cfg, arch),
        );
        let s3_out = outcome_fingerprint(&l, &s3, None);
        store
            .record_success(&s3.key, &dest_key, "Demo", 1, &s3_fp, &s3_out, "snap/m.json", "[{}]", None, None, None, 2_000)
            .unwrap();

        let res = run_with_store(&cfg, &board, None, &RunOptions::default(), &store, 1_000 + 10 * 60_000).unwrap();
        assert_eq!(res.failed, 2);
        assert_eq!(res.unchanged, 1, "already-archived unchanged sessions must not be reported as Failed");
        // Only the first failing session is recorded in backoff; s2 was short-circuited in-pass.
        assert!(store.get_session("claude:claude:s1", &dest_key).unwrap().is_some());
        assert!(store.get_session("claude:claude:s2", &dest_key).unwrap().is_none());
    }
}
