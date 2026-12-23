//! Pure session-eligibility rules for per-project transcript archiving.
//!
//! Enforces project boundary isolation (refusing sessions whose `cwd`, `session.work`, or exported
//! transcript paths enter another project's folders/lanes, hidden/chat lanes, or repos excluded by
//! `only_repos`/`exclude_repos`, while allowing removed worktrees and non-project paths such as
//! `/tmp`), boundary-group isolation (`include_boundary` defaults to `false`), per-project
//! repo/account filters, and idle debounce.

use std::path::{Component, PathBuf};

use serde_json::Value;

use crate::boundary;
use crate::config::{Config, ProjectArchiveCfg, ProjectCfg};
use crate::harness::ExportedBlob;
use crate::model::{Board, Lane, Session, Status, ELSEWHERE};
use crate::util::expand;

/// Why a session is or isn't eligible to archive right now.
#[derive(Debug, Clone, PartialEq)]
pub enum Decision<'a> {
    Eligible { project: &'a ProjectCfg, archive: &'a ProjectArchiveCfg },
    NoConfig,
    SkippedRemote,
    SkippedBoundary,
    SkippedOutsideProject,
    SkippedFilter(&'static str),
    SkippedNotIdle,
}

/// Evaluates whether `session` in `lane` should be archived under `cfg` at wall time `now_ms`.
/// When `ignore_idle` is true (manual `codealong archive run` / backfill), idle debounce is
/// bypassed while safety gates (project containment, boundary isolation, repo/account filters)
/// still apply unconditionally.
pub fn evaluate<'a>(cfg: &'a Config, board: &Board, lane: &Lane, session: &Session, now_ms: i64, ignore_idle: bool) -> Decision<'a> {
    if lane.device.is_some() {
        return Decision::SkippedRemote;
    }
    if lane.hidden || lane.chats || lane.starts_chats || lane.project.is_empty() || lane.project == ELSEWHERE {
        return Decision::NoConfig;
    }
    let Some(project) = cfg.projects.iter().find(|p| p.name.trim() == lane.project.trim()) else {
        return Decision::NoConfig;
    };
    let Some(archive) = project.archive.as_ref() else {
        return Decision::NoConfig;
    };
    if cfg.transcript_archive.target(&archive.target).is_none() {
        return Decision::NoConfig;
    }
    // Boundary-group accounts stay local unless the project explicitly opted in.
    if !archive.include_boundary && boundary::group_of(cfg, &session.account).is_some() {
        return Decision::SkippedBoundary;
    }
    if !contained_in_project(cfg, board, session, project.name.trim(), archive) {
        return Decision::SkippedOutsideProject;
    }
    if !passes_account_filter(&session.account, archive) {
        return Decision::SkippedFilter("account");
    }
    if !passes_repo_filter(lane.repo_slug.as_deref(), archive) {
        return Decision::SkippedFilter("repo");
    }
    if !ignore_idle && !is_ready(cfg, session, now_ms) {
        return Decision::SkippedNotIdle;
    }
    Decision::Eligible { project, archive }
}

/// Canonicalizes `path` (or its longest existing ancestor when the leaf was deleted) and resolves
/// lexical `.` / `..` components so symlinks (e.g. `/var` -> `/private/var`) and relative
/// segments can't bypass project containment.
pub(crate) fn canonical_or_clean(path: &str) -> Option<PathBuf> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return None;
    }
    let expanded = if trimmed.starts_with("~/") || trimmed == "~" {
        expand(trimmed)
    } else {
        PathBuf::from(trimmed)
    };
    let p = expanded.as_path();
    if let Ok(canon) = dunce::canonicalize(p) {
        return Some(canon);
    }
    let mut clean = PathBuf::new();
    for comp in p.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if !clean.pop() {
                    return None;
                }
            }
            other => clean.push(other.as_os_str()),
        }
    }
    if clean.as_os_str().is_empty() {
        return None;
    }
    let mut tail = Vec::new();
    let mut cur = clean.clone();
    while let Some(name) = cur.file_name().map(|n| n.to_os_string()) {
        cur.pop();
        tail.push(name);
        if let Ok(mut base) = dunce::canonicalize(&cur) {
            for part in tail.into_iter().rev() {
                base.push(part);
            }
            return Some(base);
        }
    }
    Some(clean)
}

/// True when `path` resolves inside a lane or configured project folder belonging to a DIFFERENT
/// project or an excluded repo. Paths outside every project (such as removed sibling worktrees
/// that `board.rs` already resolved to this project's main checkout lane, or benign `/tmp`
/// directories) return `false` so they aren't falsely rejected.
pub fn hits_other_project_or_excluded_repo(cfg: &Config, board: &Board, path: &str, project_name: &str, archive: &ProjectArchiveCfg) -> bool {
    let Some(target) = canonical_or_clean(path) else {
        return false;
    };
    let owner = board
        .lanes
        .iter()
        .filter(|l| l.device.is_none() && !l.path.is_empty())
        .filter_map(|l| canonical_or_clean(&l.path).map(|lp| (l, lp)))
        .filter(|(_, lp)| target.starts_with(lp))
        .max_by_key(|(_, lp)| lp.as_os_str().len());
    if let Some((owner, _)) = owner {
        return owner.project.trim() != project_name || owner.chats || owner.hidden || !passes_repo_filter(owner.repo_slug.as_deref(), archive);
    }
    // Also check other projects' configured `folders` even when no active lane exists there yet.
    for other in &cfg.projects {
        if other.name.trim() == project_name {
            continue;
        }
        for folder in &other.folders {
            if let Some(fp) = canonical_or_clean(folder) {
                if target.starts_with(&fp) {
                    return true;
                }
            }
        }
    }
    false
}

/// True when `path` is non-empty and does not cross into another project or an excluded repo.
pub fn path_contained_in_project(cfg: &Config, board: &Board, path: &str, project_name: &str, archive: &ProjectArchiveCfg) -> bool {
    if canonical_or_clean(path).is_none() {
        return false;
    }
    !hits_other_project_or_excluded_repo(cfg, board, path, project_name, archive)
}

/// True when the session's `cwd` (non-empty) and every path in `session.work` stay out of other
/// projects and excluded repos.
fn contained_in_project(cfg: &Config, board: &Board, session: &Session, project_name: &str, archive: &ProjectArchiveCfg) -> bool {
    if session.cwd.trim().is_empty() {
        return false;
    }
    path_contained_in_project(cfg, board, &session.cwd, project_name, archive)
        && session.work.iter().all(|p| path_contained_in_project(cfg, board, p, project_name, archive))
}

fn looks_like_abs_path(s: &str) -> bool {
    s.starts_with('/') || s.starts_with("~/") || (s.len() >= 3 && s.as_bytes()[1] == b':' && matches!(s.as_bytes()[2], b'\\' | b'/'))
}

fn is_workdir_key(k: &str) -> bool {
    matches!(k.to_ascii_lowercase().as_str(), "cwd" | "directory" | "workdir" | "working_dir" | "working_directory" | "searchdirectory")
}

fn is_filepath_key(k: &str) -> bool {
    matches!(k.to_ascii_lowercase().as_str(), "file_path" | "filepath" | "targetfile" | "absolutepath" | "notebookpath" | "path")
}

fn value_paths_contained(val: &Value, cfg: &Config, board: &Board, project_name: &str, archive: &ProjectArchiveCfg) -> bool {
    match val {
        Value::Object(map) => {
            for (k, v) in map {
                if let Value::String(s) = v {
                    let s = s.trim();
                    if looks_like_abs_path(s) && (is_workdir_key(k) || is_filepath_key(k)) && hits_other_project_or_excluded_repo(cfg, board, s, project_name, archive) {
                        return false;
                    }
                } else if !value_paths_contained(v, cfg, board, project_name, archive) {
                    return false;
                }
            }
            true
        }
        Value::Array(items) => items.iter().all(|v| value_paths_contained(v, cfg, board, project_name, archive)),
        _ => true,
    }
}

/// Recursively scans every exported JSON/JSONL record for working directories (`cwd`, `Cwd`,
/// `directory`, `workdir`, `SearchDirectory`) and file paths (`file_path`, `TargetFile`,
/// `AbsolutePath`, `path`) across all nesting depths and verifies none crossed into another
/// project or an excluded repo.
pub fn exported_blobs_contained(cfg: &Config, board: &Board, blobs: &[ExportedBlob], project_name: &str, archive: &ProjectArchiveCfg) -> bool {
    for blob in blobs {
        if !(blob.logical_path.ends_with(".jsonl") || blob.logical_path.ends_with(".json")) {
            continue;
        }
        let text = String::from_utf8_lossy(&blob.bytes);
        if let Ok(val) = serde_json::from_str::<Value>(&text) {
            if !value_paths_contained(&val, cfg, board, project_name, archive) {
                return false;
            }
            continue;
        }
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Ok(val) = serde_json::from_str::<Value>(trimmed) else { continue };
            if !value_paths_contained(&val, cfg, board, project_name, archive) {
                return false;
            }
        }
    }
    true
}

fn passes_account_filter(account: &str, archive: &ProjectArchiveCfg) -> bool {
    if !archive.include_accounts.is_empty() && !archive.include_accounts.iter().any(|a| a.trim() == account) {
        return false;
    }
    !archive.exclude_accounts.iter().any(|a| a.trim() == account)
}

/// Checks `only_repos` and `exclude_repos` against `repo_slug` (`"owner/name"`). Patterns may be
/// written as `"owner/name"`, `"github.com/owner/name"`, or with `*` wildcards.
pub fn passes_repo_filter(repo_slug: Option<&str>, archive: &ProjectArchiveCfg) -> bool {
    if archive.only_repos.is_empty() && archive.exclude_repos.is_empty() {
        return true;
    }
    let Some(slug) = repo_slug else {
        return archive.only_repos.is_empty();
    };
    if !archive.only_repos.is_empty() && !archive.only_repos.iter().any(|p| repo_pattern_matches(p, slug)) {
        return false;
    }
    !archive.exclude_repos.iter().any(|p| repo_pattern_matches(p, slug))
}

fn repo_pattern_matches(pattern: &str, slug: &str) -> bool {
    let pat = pattern.trim().strip_prefix("github.com/").unwrap_or(pattern.trim()).to_ascii_lowercase();
    let slug = slug.trim().strip_prefix("github.com/").unwrap_or(slug.trim()).to_ascii_lowercase();
    glob_match(&pat, &slug)
}

/// Simple `*` glob matcher (case-normalized by caller).
pub(crate) fn glob_match(pattern: &str, text: &str) -> bool {
    let (p, t) = (pattern.as_bytes(), text.as_bytes());
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star, mut match_ti) = (None::<usize>, 0usize);
    while ti < t.len() {
        if pi < p.len() && p[pi] == t[ti] {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == b'*' {
            star = Some(pi);
            pi += 1;
            match_ti = ti;
        } else if let Some(s) = star {
            pi = s + 1;
            match_ti += 1;
            ti = match_ti;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == b'*' {
        pi += 1;
    }
    pi == p.len()
}

fn is_ready(cfg: &Config, session: &Session, now_ms: i64) -> bool {
    if session.archived {
        return true;
    }
    if session.status == Status::Working {
        return false;
    }
    let wait_ms = i64::from(cfg.transcript_archive.idle_minutes) * 60_000;
    now_ms.saturating_sub(session.last_activity) >= wait_ms
}

/// Slugifies a project name for safe bucket path partitioning (`project=<slug>`).
pub fn project_slug(name: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for c in name.trim().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() { "project".to_string() } else { out }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{ArchiveProvider, ArchiveTargetCfg, GroupMemberCfg, RoutingGroupCfg};
    use crate::fixtures::{lane, session};

    fn test_cfg() -> Config {
        let mut cfg = Config::default();
        cfg.transcript_archive.idle_minutes = 10;
        cfg.transcript_archive.targets.push(ArchiveTargetCfg {
            name: "r2".into(),
            provider: ArchiveProvider::Local,
            bucket: "/tmp/archive".into(),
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
            name: "Codealong".into(),
            repos: vec!["github.com/codealong/*".into()],
            folders: vec![],
            chrome_profile: None,
            default: None,
            decisions: None,
            routing_prompt: None,
            icon: None,
            env: Default::default(),
            archive: Some(ProjectArchiveCfg { target: "r2".into(), exclude_repos: vec!["github.com/codealong/private".into()], ..Default::default() }),
        });
        cfg.routing.groups.push(RoutingGroupCfg {
            name: "authorized".into(),
            members: vec![GroupMemberCfg { account: "claude-work".into(), model: String::new(), effort: String::new() }],
            boundary: true,
            ..RoutingGroupCfg::default()
        });
        cfg
    }

    #[test]
    fn enforces_boundary_containment_filters_and_idle_debounce() {
        let cfg = test_cfg();
        let mut s = session("claude:claude:s1");
        s.cwd = "/work/codealong".into();
        s.status = Status::Idle;
        s.last_activity = 1_000;
        let mut l = lane("/work/codealong", vec![s.clone()]);
        l.project = "Codealong".into();
        l.repo_slug = Some("codealong/codealong".into());
        let mut other = lane("/work/other", vec![]);
        other.project = "Other".into();
        let board = Board { lanes: vec![l.clone(), other], ..Board::default() };

        // Empty cwd is refused as ambiguous scope.
        let mut empty_cwd = s.clone();
        empty_cwd.cwd = String::new();
        assert_eq!(evaluate(&cfg, &board, &l, &empty_cwd, 1_000 + 60 * 60_000, true), Decision::SkippedOutsideProject);
        // Too recent -> waits for idle_minutes.
        assert_eq!(evaluate(&cfg, &board, &l, &s, 1_000 + 5 * 60_000, false), Decision::SkippedNotIdle);
        // Past idle_minutes -> eligible.
        assert!(matches!(evaluate(&cfg, &board, &l, &s, 1_000 + 10 * 60_000, false), Decision::Eligible { .. }));
        // Working session is skipped even if old.
        let mut working = s.clone();
        working.status = Status::Working;
        assert_eq!(evaluate(&cfg, &board, &l, &working, 1_000 + 60 * 60_000, false), Decision::SkippedNotIdle);
        // Boundary-group account is skipped by default.
        let mut bound = s.clone();
        bound.account = "claude-work".into();
        assert_eq!(evaluate(&cfg, &board, &l, &bound, 1_000 + 60 * 60_000, true), Decision::SkippedBoundary);
        // Session that also worked in another project is refused.
        let mut cross = s.clone();
        cross.work = vec!["/work/other/sub".into()];
        assert_eq!(evaluate(&cfg, &board, &l, &cross, 1_000 + 60 * 60_000, true), Decision::SkippedOutsideProject);
        // Path traversal out of project via `..` is refused.
        let mut dotdot = s.clone();
        dotdot.work = vec!["/work/codealong/../other".into()];
        assert_eq!(evaluate(&cfg, &board, &l, &dotdot, 1_000 + 60 * 60_000, true), Decision::SkippedOutsideProject);
        // Excluded repo is filtered out.
        let mut priv_lane = l.clone();
        priv_lane.repo_slug = Some("codealong/private".into());
        assert_eq!(evaluate(&cfg, &board, &priv_lane, &s, 1_000 + 60 * 60_000, true), Decision::SkippedFilter("repo"));
        // Archived session skips idle wait.
        let mut done = s.clone();
        done.archived = true;
        assert!(matches!(evaluate(&cfg, &board, &l, &done, 1_000 + 100, false), Decision::Eligible { .. }));

        // Removed sibling worktree (`../codealong-fix`) listed under the repo's main checkout lane
        // (`board.rs` `removed_worktree_seed`) stays eligible rather than being refused.
        let mut removed_wt = s.clone();
        removed_wt.cwd = "/work/codealong-fix".into();
        assert!(matches!(evaluate(&cfg, &board, &l, &removed_wt, 1_000 + 60 * 60_000, true), Decision::Eligible { .. }));

        // Cross-project visits nested inside Codex `/payload/item/cwd`, Antigravity
        // `tool_calls[].args.Cwd`, and Claude `input.file_path` are all caught, while benign
        // `/tmp` dirs and file reads stay allowed.
        let arch = cfg.projects[0].archive.as_ref().unwrap();
        for leaked in [
            "{\"cwd\":\"/work/codealong\"}\n{\"cwd\":\"/work/other/secret\"}\n",
            "{\"type\":\"response_item\",\"payload\":{\"item\":{\"cwd\":\"/work/other\"}}}\n",
            "{\"tool_calls\":[{\"args\":{\"Cwd\":\"/work/other/sub\"}}]}\n",
            "{\"type\":\"tool_use\",\"input\":{\"file_path\":\"/work/other/secret.rs\"}}\n",
        ] {
            let blob = ExportedBlob { logical_path: "raw/main.jsonl".into(), kind: "transcript", content_type: "application/x-ndjson", bytes: leaked.as_bytes().to_vec() };
            assert!(!exported_blobs_contained(&cfg, &board, &[blob], "Codealong", arch), "expected leak to fail: {leaked}");
        }
        let clean_blob = ExportedBlob {
            logical_path: "raw/main.jsonl".into(),
            kind: "transcript",
            content_type: "application/x-ndjson",
            bytes: b"{\"cwd\":\"/work/codealong\"}\n{\"cwd\":\"/tmp/build\"}\n{\"type\":\"tool_use\",\"input\":{\"file_path\":\"/tmp/scratch.log\"}}\n".to_vec(),
        };
        assert!(exported_blobs_contained(&cfg, &board, &[clean_blob], "Codealong", arch));
    }

    #[test]
    fn project_slug_normalizes_punctuation_and_case() {
        assert_eq!(project_slug("My Cool Project!"), "my-cool-project");
        assert_eq!(project_slug("  Codealong "), "codealong");
        assert_eq!(project_slug("///"), "project");
    }
}
