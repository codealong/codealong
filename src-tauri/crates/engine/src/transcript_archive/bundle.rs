//! Builds immutable archive bundles (`manifest.json` + gzipped content-addressed blobs).
//!
//! Layout under `<target.prefix>[/<project.prefix>]`:
//!   `project=<slug>/blobs/<sha256>.<ext>.gz`
//!   `project=<slug>/snapshots/dt=YYYY-MM-DD/<session_uid>/rev-<0001>-<ts_ms>.manifest.json`

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use anyhow::Result;
use flate2::{read::GzDecoder, write::GzEncoder, Compression};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::git_state::GitSnapshot;
use super::redact::{scrub_plain_string, scrub_text, RedactOptions, RedactionReport, RULESET_VERSION};
use super::select::project_slug;
use super::store::StoredStartGit;
use crate::boundary;
use crate::config::{ArchiveTargetCfg, Config, ProjectArchiveCfg, ProjectCfg, RedactMode};
use crate::harness::ExportedBlob;
use crate::model::{Lane, Pr, Session};

pub const SCHEMA_VERSION: u32 = 1;

/// One compressed blob ready to upload to `object_key` (skipped if `object_key` is already
/// uploaded for the resolved destination unless `--force` is set).
#[derive(Debug, Clone)]
pub struct PreparedBlob {
    pub meta: ManifestBlob,
    pub compressed_bytes: Vec<u8>,
}

/// Complete archive snapshot ready for a backend (or inspection in dry-run).
#[derive(Debug, Clone)]
pub struct PreparedBundle {
    pub manifest_key: String,
    pub manifest: Manifest,
    pub manifest_json: Vec<u8>,
    pub blobs: Vec<PreparedBlob>,
    pub raw_bytes: u64,
    pub compressed_bytes: u64,
    pub report: RedactionReport,
    pub manifest_only: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ManifestBlob {
    pub logical_path: String,
    pub kind: String,
    pub content_type: String,
    pub sha256: String,
    pub object_key: String,
    pub raw_bytes: u64,
    pub compressed_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ManifestGit {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote_anchor_sha: Option<String>,
    /// Populated when a rebase or upstream advance moved `end_patch` to a different anchor than
    /// `start_patch` (`remote_anchor_sha`), so both patches remain unambiguously reconstructable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_remote_anchor_sha: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_head_sha: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end_head_sha: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    pub dirty_files: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_diff_stat: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end_diff_stat: Option<String>,
    pub start_patch_capped: bool,
    pub end_patch_capped: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ManifestPr {
    pub number: u64,
    pub state: String,
    pub checks_passed: u32,
    pub checks_failed: u32,
    pub checks_pending: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ManifestOutcome {
    pub status: String,
    pub archived: bool,
    pub started_at: Option<i64>,
    pub last_activity_at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pr: Option<ManifestPr>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ManifestRedaction {
    pub mode: RedactMode,
    pub ruleset_version: String,
    pub total_redactions: u64,
    pub images_stripped: u64,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub counts_by_rule: std::collections::BTreeMap<String, u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub schema_version: u32,
    pub codealong_version: String,
    pub session_uid: String,
    pub revision: u32,
    pub uploaded_at: i64,
    pub device_hash: String,
    pub harness: String,
    pub surface: String,
    pub account: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub boundary_group: Option<String>,
    pub project: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repo_slug: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    pub normalized_cwd: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub origin_how: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub origin_session_uid: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub helper_parent_uid: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bot: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub git: Option<ManifestGit>,
    pub outcome: ManifestOutcome,
    pub redaction: ManifestRedaction,
    pub blobs: Vec<ManifestBlob>,
}

/// Stable, path-safe session UID (`<harness>_<id>`).
pub fn session_uid(session: &Session) -> String {
    let raw = format!("{}_{}", session.harness.config(), session.id);
    raw.chars()
        .map(|c| if c.is_ascii_alphanumeric() || "-_.".contains(c) { c } else { '_' })
        .collect()
}

fn origin_uid_from_key(key: &str) -> Option<String> {
    let mut parts = key.splitn(3, ':');
    let (h, _acc, id) = (parts.next()?, parts.next()?, parts.next()?);
    let raw = format!("{h}_{id}");
    Some(raw.chars().map(|c| if c.is_ascii_alphanumeric() || "-_.".contains(c) { c } else { '_' }).collect())
}

/// True when `session` no longer owns `lane`'s current git checkout / PR:
/// - marked `earlier` by reusable-worktree tracking (`board.rs`),
/// - already `archived` on a reusable worktree or a lane where a newer non-archived session exists,
/// - its worktree was removed and it was folded under its repo's main checkout lane (`lane.path`
///   exists on disk while `session.cwd` no longer exists).
///
/// Note: a live session started in one checkout (e.g. main) and working in a sibling worktree lane
/// has BOTH `session.cwd` and `lane.path` present on disk and is NOT detached.
pub fn is_detached_from_lane(lane: &Lane, session: &Session) -> bool {
    if session.earlier {
        return true;
    }
    if !session.cwd.is_empty() && !lane.path.is_empty() && Path::new(&lane.path).exists() && !Path::new(&session.cwd).exists() {
        return true;
    }
    if !session.archived {
        return false;
    }
    lane.reuse.is_some() || lane.sessions.iter().any(|other| other.key != session.key && !other.archived && other.last_activity > session.last_activity)
}

/// Deterministic fingerprint of mutable non-transcript outcomes (status, archived flag, and PR
/// when the session still owns the lane).
pub fn outcome_fingerprint(lane: &Lane, session: &Session, prior_pr: Option<&ManifestPr>) -> String {
    let mut h = Sha256::new();
    h.update(format!("{:?}|{}|", session.status, session.archived).as_bytes());
    let pr = effective_pr(lane, session, prior_pr);
    if let Some(pr) = pr {
        h.update(format!("pr:{}:{}:{}:{}:{}|", pr.number, pr.state, pr.checks_passed, pr.checks_failed, pr.checks_pending).as_bytes());
    }
    data_encoding::HEXLOWER.encode(&h.finalize()[..16])
}

/// Resolves which PR applies to `session`: when detached from the lane (reused worktree or newer
/// session), keeps the session's previously recorded PR instead of adopting the new branch's PR.
pub fn effective_pr(lane: &Lane, session: &Session, prior_pr: Option<&ManifestPr>) -> Option<ManifestPr> {
    if is_detached_from_lane(lane, session) {
        return prior_pr.cloned();
    }
    lane.pr.as_ref().map(pr_summary)
}

pub fn gzip_bytes(raw: &[u8]) -> Result<Vec<u8>> {
    let mut enc = GzEncoder::new(Vec::new(), Compression::default());
    enc.write_all(raw)?;
    Ok(enc.finish()?)
}

pub fn gunzip_bytes(gz: &[u8]) -> Result<Vec<u8>> {
    let mut dec = GzDecoder::new(gz);
    let mut out = Vec::new();
    dec.read_to_end(&mut out)?;
    Ok(out)
}

fn sha256_hex(bytes: &[u8]) -> String {
    data_encoding::HEXLOWER.encode(&Sha256::digest(bytes))
}

fn base_prefix(target: &ArchiveTargetCfg, proj_arch: &ProjectArchiveCfg, project: &ProjectCfg) -> String {
    let mut segs = Vec::new();
    let tp = target.prefix.trim().trim_matches('/');
    if !tp.is_empty() {
        segs.push(tp.to_string());
    }
    if let Some(pp) = proj_arch.prefix.as_deref().map(|s| s.trim().trim_matches('/')).filter(|s| !s.is_empty()) {
        segs.push(pp.to_string());
    }
    segs.push(format!("project={}", project_slug(&project.name)));
    segs.join("/")
}

fn blob_extension(logical_path: &str) -> &'static str {
    if logical_path.ends_with(".jsonl") {
        "jsonl"
    } else if logical_path.ends_with(".diff") {
        "diff"
    } else {
        "json"
    }
}

fn utc_date_partition(ms: i64) -> String {
    let secs = ms.div_euclid(1000);
    let days = secs.div_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}")
}

fn device_hash(cfg: &Config) -> String {
    let seed = if !cfg.devices.name.trim().is_empty() {
        cfg.devices.name.trim().to_string()
    } else {
        std::env::var("HOSTNAME").or_else(|_| std::env::var("COMPUTERNAME")).unwrap_or_else(|_| "local".into())
    };
    let digest = Sha256::digest(seed.as_bytes());
    data_encoding::HEXLOWER.encode(&digest[..8])
}

fn pr_summary(pr: &Pr) -> ManifestPr {
    ManifestPr {
        number: pr.number,
        state: format!("{:?}", pr.state).to_ascii_lowercase(),
        checks_passed: pr.checks.passed,
        checks_failed: pr.checks.failed,
        checks_pending: pr.checks.pending,
        url: (!pr.url.is_empty()).then(|| pr.url.clone()),
    }
}

fn scrub_opt(value: Option<String>, opts: &RedactOptions, report: &mut RedactionReport) -> Result<Option<String>> {
    match value {
        Some(s) => {
            let (clean, r) = scrub_plain_string(&s, opts)?;
            report.merge(&r);
            Ok(Some(clean))
        }
        None => Ok(None),
    }
}

/// Inputs required to assemble one archive revision.
pub struct BuildInput<'a> {
    pub cfg: &'a Config,
    pub target: &'a ArchiveTargetCfg,
    pub project: &'a ProjectCfg,
    pub proj_arch: &'a ProjectArchiveCfg,
    pub lane: &'a Lane,
    pub session: &'a Session,
    pub revision: u32,
    pub uploaded_at: i64,
    pub raw_blobs: Vec<ExportedBlob>,
    pub reused_blobs: Option<Vec<ManifestBlob>>,
    pub reused_git: Option<ManifestGit>,
    pub reused_redaction: Option<ManifestRedaction>,
    pub prior_pr: Option<ManifestPr>,
    pub start_git: Option<&'a StoredStartGit>,
    pub end_git: Option<&'a GitSnapshot>,
    pub redact_opts: &'a RedactOptions,
    pub current_policy_hash: &'a str,
}

fn attach_start_patch(
    start: &StoredStartGit,
    prefix: &str,
    redact_opts: &RedactOptions,
    current_policy_hash: &str,
    report: &mut RedactionReport,
) -> Result<Option<PreparedBlob>> {
    if let Some(rj) = &start.redactions_json {
        if let Ok(r) = serde_json::from_str::<RedactionReport>(rj) {
            report.merge(&r);
        }
    }
    let Some(gz) = &start.patch_gz else {
        return Ok(None);
    };
    let (final_gz, raw_len) = if start.policy_hash != current_policy_hash {
        let plain = gunzip_bytes(gz)?;
        let (scrubbed, r) = scrub_text(&plain, false, redact_opts)?;
        report.merge(&r);
        (gzip_bytes(&scrubbed)?, scrubbed.len() as u64)
    } else {
        (gz.clone(), start.patch_raw_bytes)
    };
    let sha = sha256_hex(&final_gz);
    let object_key = format!("{prefix}/blobs/{sha}.diff.gz");
    let comp_len = final_gz.len() as u64;
    let meta = ManifestBlob {
        logical_path: "git/start_patch.diff".into(),
        kind: "git_start_patch".into(),
        content_type: "text/x-diff".into(),
        sha256: sha,
        object_key,
        raw_bytes: raw_len,
        compressed_bytes: comp_len,
    };
    Ok(Some(PreparedBlob { meta, compressed_bytes: final_gz }))
}

/// Builds a scrubbed, gzipped bundle ready for upload (or inspection).
pub fn build(input: BuildInput<'_>) -> Result<PreparedBundle> {
    let prefix = base_prefix(input.target, input.proj_arch, input.project);
    let uid = session_uid(input.session);
    let mut report = RedactionReport::default();
    let mut prepared_blobs = Vec::new();
    let mut manifest_blobs = Vec::new();
    let mut total_raw = 0u64;
    let mut total_comp = 0u64;
    let manifest_only = input.reused_blobs.is_some();

    if let Some(reused) = input.reused_blobs {
        manifest_blobs = reused;
    } else {
        for blob in input.raw_blobs {
            let is_json = blob.logical_path.ends_with(".jsonl") || blob.logical_path.ends_with(".json");
            let (scrubbed, r) = scrub_text(&blob.bytes, is_json, input.redact_opts)?;
            report.merge(&r);
            let gz = gzip_bytes(&scrubbed)?;
            let sha = sha256_hex(&gz);
            let ext = blob_extension(&blob.logical_path);
            let object_key = format!("{prefix}/blobs/{sha}.{ext}.gz");
            let raw_len = scrubbed.len() as u64;
            let comp_len = gz.len() as u64;
            total_raw += raw_len;
            total_comp += comp_len;
            let meta = ManifestBlob {
                logical_path: blob.logical_path,
                kind: blob.kind.to_string(),
                content_type: blob.content_type.to_string(),
                sha256: sha,
                object_key,
                raw_bytes: raw_len,
                compressed_bytes: comp_len,
            };
            manifest_blobs.push(meta.clone());
            prepared_blobs.push(PreparedBlob { meta, compressed_bytes: gz });
        }
        if let Some(start) = input.start_git {
            if let Some(pb) = attach_start_patch(start, &prefix, input.redact_opts, input.current_policy_hash, &mut report)? {
                total_raw += pb.meta.raw_bytes;
                total_comp += pb.meta.compressed_bytes;
                manifest_blobs.push(pb.meta.clone());
                prepared_blobs.push(pb);
            }
        }
        if let Some(end) = input.end_git {
            if let Some(patch) = &end.patch_bytes {
                let (scrubbed, r) = scrub_text(patch, false, input.redact_opts)?;
                report.merge(&r);
                let gz = gzip_bytes(&scrubbed)?;
                let sha = sha256_hex(&gz);
                let object_key = format!("{prefix}/blobs/{sha}.diff.gz");
                let raw_len = scrubbed.len() as u64;
                let comp_len = gz.len() as u64;
                total_raw += raw_len;
                total_comp += comp_len;
                let meta = ManifestBlob {
                    logical_path: "git/end_patch.diff".into(),
                    kind: "git_end_patch".into(),
                    content_type: "text/x-diff".into(),
                    sha256: sha,
                    object_key,
                    raw_bytes: raw_len,
                    compressed_bytes: comp_len,
                };
                manifest_blobs.push(meta.clone());
                prepared_blobs.push(PreparedBlob { meta, compressed_bytes: gz });
            }
        }
    }

    let lane_branch = if is_detached_from_lane(input.lane, input.session) {
        input
            .reused_git
            .as_ref()
            .and_then(|g| g.branch.clone())
            .or_else(|| input.session.branch.as_deref().filter(|b| !b.is_empty()).map(String::from))
            .or_else(|| input.start_git.and_then(|g| g.branch.as_deref()).filter(|b| !b.is_empty()).map(String::from))
    } else {
        input.lane.branch.as_deref().filter(|b| !b.is_empty()).map(String::from)
    };
    let scrubbed_lane_branch = scrub_opt(lane_branch, input.redact_opts, &mut report)?;

    let git = if manifest_only {
        input.reused_git
    } else {
        match (input.start_git, input.end_git) {
            (None, None) => None,
            (s, e) => {
                let start_anchor = s.and_then(|x| x.remote_anchor_sha.clone());
                let end_anchor = e.and_then(|x| x.remote_anchor_sha.clone());
                let (remote_anchor_sha, end_remote_anchor_sha) = match (start_anchor, end_anchor) {
                    (Some(sa), Some(ea)) if sa != ea => (Some(sa), Some(ea)),
                    (Some(sa), _) => (Some(sa), None),
                    (None, Some(ea)) => (Some(ea), None),
                    (None, None) => (None, None),
                };
                let raw_branch = e
                    .and_then(|x| x.branch.clone())
                    .or_else(|| s.and_then(|x| x.branch.clone()))
                    .or_else(|| scrubbed_lane_branch.clone());
                Some(ManifestGit {
                    remote_anchor_sha,
                    end_remote_anchor_sha,
                    start_head_sha: s.and_then(|x| x.head_sha.clone()),
                    end_head_sha: e.and_then(|x| x.head_sha.clone()),
                    branch: scrub_opt(raw_branch, input.redact_opts, &mut report)?,
                    dirty_files: e.map_or(0, |x| x.dirty_files),
                    start_diff_stat: scrub_opt(s.and_then(|x| x.diff_stat.clone()), input.redact_opts, &mut report)?,
                    end_diff_stat: scrub_opt(e.and_then(|x| x.diff_stat.clone()), input.redact_opts, &mut report)?,
                    start_patch_capped: s.is_some_and(|x| x.patch_capped),
                    end_patch_capped: e.is_some_and(|x| x.patch_capped),
                })
            }
        }
    };

    let (normalized_cwd, cwd_report) = scrub_plain_string(&input.session.cwd, input.redact_opts)?;
    report.merge(&cwd_report);

    let redaction = if manifest_only {
        input.reused_redaction.unwrap_or(ManifestRedaction {
            mode: input.redact_opts.mode,
            ruleset_version: RULESET_VERSION.to_string(),
            total_redactions: report.total_redactions,
            images_stripped: report.images_stripped,
            counts_by_rule: report.counts_by_rule.clone(),
        })
    } else {
        ManifestRedaction {
            mode: input.redact_opts.mode,
            ruleset_version: RULESET_VERSION.to_string(),
            total_redactions: report.total_redactions,
            images_stripped: report.images_stripped,
            counts_by_rule: report.counts_by_rule.clone(),
        }
    };

    let manifest = Manifest {
        schema_version: SCHEMA_VERSION,
        codealong_version: crate::APP_VERSION.to_string(),
        session_uid: uid.clone(),
        revision: input.revision,
        uploaded_at: input.uploaded_at,
        device_hash: device_hash(input.cfg),
        harness: input.session.harness.config().to_string(),
        surface: format!("{:?}", input.session.surface).to_ascii_lowercase(),
        account: input.session.account.clone(),
        boundary_group: boundary::group_of(input.cfg, &input.session.account).map(|g| g.name.trim().to_string()),
        project: input.project.name.clone(),
        repo_slug: input.lane.repo_slug.clone(),
        branch: scrubbed_lane_branch,
        normalized_cwd,
        origin_how: input.session.origin.as_ref().map(|o| format!("{:?}", o.how).to_ascii_lowercase()),
        origin_session_uid: input.session.origin.as_ref().and_then(|o| origin_uid_from_key(&o.key)),
        helper_parent_uid: input.session.helper.as_ref().and_then(|h| h.parent.as_deref()).and_then(origin_uid_from_key),
        bot: input.session.bot.as_ref().map(|b| b.slug.clone()),
        git,
        outcome: ManifestOutcome {
            status: format!("{:?}", input.session.status).to_ascii_lowercase(),
            archived: input.session.archived,
            started_at: input.session.started_at,
            last_activity_at: input.session.last_activity,
            pr: effective_pr(input.lane, input.session, input.prior_pr.as_ref()),
        },
        redaction,
        blobs: manifest_blobs,
    };

    let anchor_ts = input.session.started_at.filter(|&t| t > 0).unwrap_or_else(|| if input.session.last_activity > 0 { input.session.last_activity } else { input.uploaded_at });
    let date_part = utc_date_partition(anchor_ts);
    let manifest_key = format!("{prefix}/snapshots/dt={date_part}/{uid}/rev-{:04}-{}.manifest.json", input.revision, input.uploaded_at);
    let manifest_json = serde_json::to_vec_pretty(&manifest)?;

    Ok(PreparedBundle {
        manifest_key,
        manifest,
        manifest_json,
        blobs: prepared_blobs,
        raw_bytes: total_raw,
        compressed_bytes: total_comp,
        report,
        manifest_only,
    })
}

/// Collects candidate repository/worktree root folders for exact `.env` literal scrubbing.
pub fn env_roots(lane: &Lane, session: &Session) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for p in [&lane.path, &session.cwd] {
        if !p.is_empty() {
            let pb = PathBuf::from(p);
            if !out.contains(&pb) {
                out.push(pb);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utc_date_partition_formats_epoch_ms_accurately() {
        assert_eq!(utc_date_partition(0), "1970-01-01");
        assert_eq!(utc_date_partition(1_767_225_600_000), "2026-01-01");
    }
}
