//! Lightweight git workspace delta capture for transcript archiving.
//!
//! Stores `remote_anchor_sha` (nearest commit pushed to a remote branch) plus non-binary unified
//! diffs scoped strictly to `cwd` (`-- .`, so an opted-in subdirectory of a larger repo never
//! leaks sibling directory diffs), capped at `max_patch_bytes`. When a starting anchor is still an
//! ancestor of `HEAD`, `end_patch` computes against the exact same anchor; if a rebase moved
//! `HEAD` off the starting anchor, `end_remote_anchor_sha` records the new validated anchor.

use std::path::Path;
use std::time::Duration;

use crate::procs;

const GIT_TIMEOUT: Duration = Duration::from_secs(10);

/// Git state and bounded diff captured from a session's working tree at a point in time.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GitSnapshot {
    pub remote_anchor_sha: Option<String>,
    pub head_sha: Option<String>,
    pub branch: Option<String>,
    pub dirty_files: u32,
    pub diff_stat: Option<String>,
    /// Unified diff relative to `remote_anchor_sha` (or `HEAD` when no remote anchor exists),
    /// scoped to `cwd`, omitted when empty or when exceeding `max_patch_bytes`.
    pub patch_bytes: Option<Vec<u8>>,
    pub patch_uncompressed_bytes: u64,
    pub patch_capped: bool,
}

fn git_out(dir: &Path, args: &[&str]) -> Option<String> {
    let dir_s = dir.to_string_lossy();
    let mut full = vec!["-C", dir_s.as_ref()];
    full.extend_from_slice(args);
    procs::run_background("git", &full, None, GIT_TIMEOUT).ok()
}

fn git_ok(dir: &Path, args: &[&str]) -> bool {
    git_out(dir, args).is_some()
}

fn trim_sha(s: Option<String>) -> Option<String> {
    let s = s?.trim().to_string();
    (s.len() >= 7 && s.chars().all(|c| c.is_ascii_hexdigit())).then_some(s)
}

/// Finds the nearest ancestor of `HEAD` present on a tracked remote branch (`@{upstream}`,
/// `origin/HEAD`, `origin/main`, `origin/master`). Returns `None` rather than guessing an
/// unpushed local commit when no remote tracking branch is reachable.
fn find_remote_anchor(dir: &Path) -> Option<String> {
    for candidate in ["@{upstream}", "refs/remotes/origin/HEAD", "refs/remotes/origin/main", "refs/remotes/origin/master"] {
        if let Some(sha) = trim_sha(git_out(dir, &["merge-base", "HEAD", candidate])) {
            return Some(sha);
        }
    }
    None
}

/// Captures git anchor, HEAD, dirty file count, `--stat`, and bounded non-binary diff scoped to
/// `cwd` (`-- .`). If `preferred_anchor` is provided and is still an ancestor of `HEAD`, it is
/// reused so start and end patches anchor against the same commit.
pub fn capture(cwd: &Path, max_patch_bytes: u64, preferred_anchor: Option<&str>) -> Option<GitSnapshot> {
    if !cwd.exists() {
        return None;
    }
    let head_sha = trim_sha(git_out(cwd, &["rev-parse", "HEAD"]))?;
    let branch = git_out(cwd, &["rev-parse", "--abbrev-ref", "HEAD"])
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && s != "HEAD");
    let remote_anchor_sha = match preferred_anchor.map(str::trim).filter(|s| !s.is_empty()) {
        Some(a) if git_ok(cwd, &["merge-base", "--is-ancestor", a, "HEAD"]) => Some(a.to_string()),
        _ => find_remote_anchor(cwd),
    };
    let dirty_files = git_out(cwd, &["status", "--porcelain", "--", "."])
        .map(|s| s.lines().filter(|l| !l.trim().is_empty()).count() as u32)
        .unwrap_or(0);

    let base = remote_anchor_sha.as_deref().unwrap_or(head_sha.as_str());
    let diff_stat = git_out(cwd, &["diff", "--no-ext-diff", "--stat", base, "--", "."])
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let diff = git_out(cwd, &["diff", "--no-ext-diff", "--no-textconv", base, "--", "."]).unwrap_or_default();
    let patch_uncompressed_bytes = diff.len() as u64;
    let (patch_bytes, patch_capped) = if diff.is_empty() {
        (None, false)
    } else if max_patch_bytes > 0 && patch_uncompressed_bytes > max_patch_bytes {
        (None, true)
    } else {
        (Some(diff.into_bytes()), false)
    };

    Some(GitSnapshot {
        remote_anchor_sha,
        head_sha: Some(head_sha),
        branch,
        dirty_files,
        diff_stat,
        patch_bytes,
        patch_uncompressed_bytes,
        patch_capped,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_git(dir: &Path, args: &[&str]) {
        let out = std::process::Command::new("git")
            .current_dir(dir)
            .args(args)
            .env("GIT_AUTHOR_NAME", "Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.com")
            .env("GIT_COMMITTER_NAME", "Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.com")
            .output()
            .unwrap();
        assert!(out.status.success(), "git {:?} failed: {}", args, String::from_utf8_lossy(&out.stderr));
    }

    #[test]
    fn captures_remote_anchor_scopes_to_subdirectory_and_handles_rebase() {
        let root = crate::fixtures::scratch("archive-git-state");
        let bare = root.join("origin.git");
        let work = root.join("work");
        std::fs::create_dir_all(&bare).unwrap();
        std::fs::create_dir_all(work.join("enrolled")).unwrap();
        std::fs::create_dir_all(work.join("sibling")).unwrap();
        run_git(&bare, &["init", "--bare", "-b", "main"]);
        run_git(&work, &["init", "-b", "main"]);
        std::fs::write(work.join("enrolled/app.txt"), "line 1\n").unwrap();
        std::fs::write(work.join("sibling/secret.txt"), "private 1\n").unwrap();
        run_git(&work, &["add", "."]);
        run_git(&work, &["commit", "-m", "initial"]);
        run_git(&work, &["remote", "add", "origin", bare.to_str().unwrap()]);
        run_git(&work, &["push", "-u", "origin", "main"]);

        // Make a local branch commit + dirty edits in BOTH enrolled/ and sibling/.
        run_git(&work, &["checkout", "-b", "feat"]);
        std::fs::write(work.join("enrolled/app.txt"), "line 1\nline 2\n").unwrap();
        std::fs::write(work.join("sibling/secret.txt"), "private 1\nsibling-leak\n").unwrap();
        run_git(&work, &["commit", "-am", "feat commit"]);
        std::fs::write(work.join("enrolled/app.txt"), "line 1\nline 2\nline 3 dirty\n").unwrap();

        // Capturing inside enrolled/ excludes unrelated sibling/ diffs.
        let sub_snap = capture(&work.join("enrolled"), 1024 * 1024, None).unwrap();
        assert!(sub_snap.remote_anchor_sha.is_some());
        assert_eq!(sub_snap.dirty_files, 1);
        let sub_patch = String::from_utf8(sub_snap.patch_bytes.unwrap()).unwrap();
        assert!(sub_patch.contains("+line 3 dirty"), "{sub_patch}");
        assert!(!sub_patch.contains("sibling-leak"), "sibling diff leaked: {sub_patch}");

        // Tiny cap drops patch bytes while keeping diff_stat and flag.
        let capped = capture(&work.join("enrolled"), 10, None).unwrap();
        assert!(capped.patch_capped);
        assert!(capped.patch_bytes.is_none());
        assert!(capped.diff_stat.is_some());

        // Advance origin/main and rebase feat onto it; verify both same-anchor reuse and
        // non-ancestor fallback cleanly.
        let start_anchor = sub_snap.remote_anchor_sha.clone().unwrap();
        run_git(&work, &["stash", "--include-untracked"]);
        run_git(&work, &["checkout", "main"]);
        std::fs::write(work.join("enrolled/upstream.txt"), "up\n").unwrap();
        run_git(&work, &["add", "."]);
        run_git(&work, &["commit", "-m", "upstream advance"]);
        run_git(&work, &["push", "origin", "main"]);
        run_git(&work, &["checkout", "feat"]);
        run_git(&work, &["rebase", "origin/main"]);
        // Old start_anchor IS still an ancestor of rebased HEAD, so passing it reuses the exact start anchor.
        let same_anchor = capture(&work.join("enrolled"), 1024 * 1024, Some(&start_anchor)).unwrap();
        assert_eq!(same_anchor.remote_anchor_sha.as_deref(), Some(start_anchor.as_str()));
        // Passing a non-ancestor SHA falls back cleanly to the new merge-base on origin/main.
        let new_anchor = capture(&work.join("enrolled"), 1024 * 1024, Some("0000000000000000000000000000000000000000")).unwrap();
        assert_ne!(new_anchor.remote_anchor_sha.as_deref(), Some(start_anchor.as_str()));
    }
}
