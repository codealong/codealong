//! Per-lane git state. Read-only: every command runs with `GIT_OPTIONAL_LOCKS=0` so it never
//! takes the index lock out from under you or an agent.

use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::model::GitInfo;
use crate::procs;

const TIMEOUT: Duration = Duration::from_secs(15);
/// How much of the end of a reflog is read at most: it keeps 90 days of entries by default, the
/// latest last, a few hundred KB for a busy worktree.
const REFLOG_TAIL: usize = 1024 * 1024;

#[cfg(test)]
thread_local! {
    /// The git processes this thread ran, for tests to count.
    static RUNS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn test_runs() -> u32 {
    RUNS.with(|r| r.get())
}

#[cfg(test)]
pub(crate) fn reset_test_runs() {
    RUNS.with(|r| r.set(0));
}

/// How `GitInfo::unpushed` was arrived at for a worktree's HEAD, so checkout-level ref moves can
/// tell whether that worktree's `unpushed` count could have changed without running `status` there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum UnpushedOrigin {
    /// HEAD is reachable from at least one remote ref (`base_ahead == 0`, or
    /// `git rev-list --count HEAD --not --remotes == 0`).
    OnRemote,
    /// HEAD has commits on no remote; `landed` says whether `landed(base)` cleared them, and
    /// `watch_files` tracks the file set that can flip `landed` on a fast-forward of `base`:
    /// - when `landed == true`, `own` (all files changed in `merge-base(base, HEAD)..HEAD`):
    ///   touching any of them on `base` can un-land the branch;
    /// - when `landed == false`, a non-empty subset of `own ∩ diff(base, HEAD)` (files still
    ///   known to differ between `HEAD` and `base`): only when every file in `watch_files` has
    ///   been touched on `base` can `landed` flip to `true`.
    /// `None` when `merge-base` had no common ancestor or `base` was `None`.
    Local { landed: bool, watch_files: Option<HashSet<String>> },
}

/// Result of refreshing a checkout's default branch (`origin/main`) in one `for-each-ref` pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum BaseRefreshOutcome {
    /// The default branch OID matches `prior_base_oid` (e.g. duplicate FSEvents notification).
    Unchanged,
    /// Resolved the default branch and every requested checked-out branch in one `for-each-ref`.
    Resolved {
        base_oid: String,
        /// `Some(files)` when `prior_base_oid` is an ancestor of `base_oid` (fast-forward) and
        /// `diff-tree` listed every path changed between them; `None` on force-push, unknown prior
        /// OID, or a failed check (callers fall back to per-worktree `status`).
        fast_forward_changed: Option<HashSet<String>>,
        /// Commits added in `prior_base_oid..base_oid` on a fast-forward, when requested so
        /// detached worktrees already at `base_ahead == 0` can advance `base_behind` in place.
        fast_forward_delta: Option<u32>,
        /// Local branch name (without `refs/heads/`) -> `(head_oid, base_ahead, base_behind)`.
        branches: HashMap<String, (String, u32, u32)>,
    },
    /// `git` doesn't support `%(ahead-behind:...)` (< 2.41) or failed; callers fall back to
    /// per-worktree `status`.
    Fallback,
}

fn git(path: &Path, args: &[&str]) -> Option<String> {
    let dir = path.to_string_lossy();
    #[cfg(test)]
    RUNS.with(|r| r.set(r.get() + 1));
    let mut full = vec!["-C", dir.as_ref()];
    full.extend_from_slice(args);
    procs::run_background("git", &full, None, TIMEOUT).ok()
}

/// Status, last commit, and the commits and diff against `base` (e.g. `origin/main`).
///
/// Most refreshes come from edits to the working tree, which move only what `status` and the
/// diff say. What the commits say (the last one, the counts against `base`, what's unpushed)
/// depends only on HEAD, `base` and the remote branches, so it's taken from the last refresh's
/// memo while none of those moved (`Memo`, `reusable`), and the diff too while the tree is
/// clean. A refresh after an edit runs two processes rather than five.
pub fn status(path: &Path, base: Option<&str>) -> GitInfo {
    let mut info = GitInfo::default();
    let mut head = None;
    let mut branch = None;
    let mut upstream_present = false;
    if let Some(out) = git(path, &["status", "--porcelain=v2", "--branch"]) {
        let s = parse_status(&out);
        info.upstream = s.upstream;
        info.ahead = s.ahead;
        info.behind = s.behind;
        info.dirty = s.dirty;
        head = s.oid;
        branch = Some(s.branch);
        upstream_present = s.has_ab;
    }
    // The refs are stamped after status read HEAD: a ref that moves in between moves the stamp
    // the next refresh compares with, never one this refresh trusts.
    let key = head.and_then(|head| Some(Key { head, base: base.map(str::to_string), refs: refs_stamp(&common_dir(path)?, base)? }));
    let prior = memos().get(path).cloned().unwrap_or_default();
    let reuse = reusable(&prior, key.as_ref(), info.dirty, Instant::now());
    let mut memo = Memo { key: key.clone(), branch, upstream_present, at: if reuse.commits { prior.at } else { Some(Instant::now()) }, reflog: prior.reflog.clone(), ..Memo::default() };

    memo.last_commit = prior.last_commit.filter(|_| reuse.commits).or_else(|| {
        let out = git(path, &["log", "-1", "--format=%s%x1f%ct"])?;
        let (subject, ts) = out.trim_end().split_once('\u{1f}')?;
        Some((subject.to_string(), ts.parse::<i64>().ok().map(|s| s * 1000)))
    });
    if let Some((subject, at)) = &memo.last_commit {
        info.last_commit = Some(subject.clone());
        info.last_commit_at = *at;
    }
    if let Some(base) = base {
        info.base = Some(base.to_string());
        // A branch that tracks the default branch has its counts from status already.
        if info.upstream.as_deref() == Some(base) {
            info.base_ahead = Some(info.ahead);
            info.base_behind = Some(info.behind);
        } else {
            memo.base_counts = prior.base_counts.filter(|_| reuse.commits).or_else(|| {
                let out = git(path, &["rev-list", "--left-right", "--count", &format!("{base}...HEAD")])?;
                let (behind, ahead) = parse_left_right(&out)?;
                Some((ahead, behind))
            });
            if let Some((ahead, behind)) = memo.base_counts {
                info.base_ahead = Some(ahead);
                info.base_behind = Some(behind);
            }
        }
        // A clean tree's diff is HEAD's commit against the base, read from the commit status
        // named rather than the files, so an edit made and undone between the two can't be kept
        // as what the clean tree says (`stat_clean`). A dirty tree's is the files'.
        let committed = key.as_ref().map(|k| k.head.clone()).filter(|_| info.dirty == 0);
        memo.stat = prior.stat.filter(|_| reuse.stat).or_else(|| {
            let stat = match &committed {
                Some(head) => git(path, &["diff", "--shortstat", &format!("{base}...{head}")])?,
                // One process finds the merge base and diffs (git 2.30+); older gits take two.
                None => git(path, &["diff", "--shortstat", "--merge-base", base])
                    .or_else(|| git(path, &["merge-base", "HEAD", base]).and_then(|mb| git(path, &["diff", "--shortstat", mb.trim()])))?,
            };
            Some(parse_shortstat(&stat))
        });
        memo.stat_clean = memo.stat.is_some() && committed.is_some();
        if let Some((added, removed)) = memo.stat {
            info.added = Some(added);
            info.removed = Some(removed);
        }
    }
    info.reset_at = memo.reset_at(path, base);
    info.unpushed = if info.base_ahead == Some(0) {
        memo.unpushed = Some(0);
        memo.unpushed_origin = Some(UnpushedOrigin::OnRemote);
        Some(0)
    } else if reuse.commits && prior.unpushed.is_some() {
        memo.unpushed = prior.unpushed;
        memo.unpushed_origin = prior.unpushed_origin.clone();
        memo.unpushed
    } else {
        let (count, origin) = unpushed_detail(path, base, info.base_ahead);
        memo.unpushed = count;
        memo.unpushed_origin = origin;
        memo.unpushed
    };
    info.locked = locked(path);
    memos().insert(path.to_path_buf(), memo);
    info
}

/// Commits HEAD has that no remote branch has, but for those whose change is in `base` already
/// (`unpushed_by`), along with how that answer was reached (`UnpushedOrigin`). The default branch
/// is a remote's (`origin/main`), so a HEAD it holds has none, and git isn't run again to say so.
fn unpushed_detail(path: &Path, base: Option<&str>, base_ahead: Option<u32>) -> (Option<u32>, Option<UnpushedOrigin>) {
    if base_ahead == Some(0) {
        return (Some(0), Some(UnpushedOrigin::OnRemote));
    }
    let run = |args: &[&str]| git(path, args).ok_or_else(|| "git failed".to_string());
    let Ok(out) = run(&["rev-list", "--count", "HEAD", "--not", "--remotes"]) else {
        return (None, None);
    };
    let Ok(count) = out.trim().parse::<u32>() else {
        return (None, None);
    };
    if count == 0 {
        return (Some(0), Some(UnpushedOrigin::OnRemote));
    }
    let Some(base) = base else {
        return (Some(count), Some(UnpushedOrigin::Local { landed: false, watch_files: None }));
    };
    let Ok(fork) = run(&["merge-base", base, "HEAD"]) else {
        return (Some(count), Some(UnpushedOrigin::Local { landed: false, watch_files: None }));
    };
    match landed_with_fork(&run, fork.trim(), base) {
        Some((is_landed, watch_files)) => (Some(if is_landed { 0 } else { count }), Some(UnpushedOrigin::Local { landed: is_landed, watch_files: Some(watch_files) })),
        None => (Some(count), None),
    }
}

/// Commits HEAD has that no remote branch has (`git rev-list HEAD --not --remotes`), with git
/// run by `run`: they'd go with the worktree. None counts when what they change is in `base`
/// (the default branch) already (`landed`): a squash or rebase merge puts a branch's work there
/// in commits of its own and leaves the branch's on no remote. A commit that changes nothing, an
/// empty one, holds nothing either. cleanup.rs runs it with a git whose failure keeps the
/// worktree.
pub fn unpushed_by(run: &dyn Fn(&[&str]) -> Result<String, String>, base: Option<&str>) -> Result<u32, String> {
    let count = run(&["rev-list", "--count", "HEAD", "--not", "--remotes"])?.trim().parse::<u32>().map_err(|_| "its count of commits didn't read".to_string())?;
    if count > 0 && base.is_some_and(|base| landed(run, base)) {
        return Ok(0);
    }
    Ok(count)
}

/// Whether all HEAD changed since it parted from `base` is in `base` as it is in HEAD: no file
/// HEAD changed differs between the two. Trees are compared by their objects, so no merge
/// driver, filter or external diff runs. `base` having changed one of those files again since
/// says it isn't, as does histories with nothing in common or a git that fails.
fn landed(run: &dyn Fn(&[&str]) -> Result<String, String>, base: &str) -> bool {
    let Ok(fork) = run(&["merge-base", base, "HEAD"]) else { return false };
    landed_with_fork(run, fork.trim(), base).is_some_and(|(ok, _)| ok)
}

fn landed_with_fork(run: &dyn Fn(&[&str]) -> Result<String, String>, fork: &str, base: &str) -> Option<(bool, HashSet<String>)> {
    let changed = |from: &str| run(&["diff-tree", "-r", "-z", "--name-only", from, "HEAD"]).ok().map(|out| out.split('\0').filter(|p| !p.is_empty()).map(String::from).collect::<HashSet<_>>());
    let own = changed(fork)?;
    let apart = changed(base)?;
    let unlanded: HashSet<String> = own.intersection(&apart).cloned().collect();
    if unlanded.is_empty() {
        Some((true, own))
    } else {
        Some((false, unlanded))
    }
}

/// What the commit facts of a worktree's last refresh were read under: they hold while HEAD,
/// the base asked about and every ref in the repository stay as they were.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Key {
    /// HEAD's commit, as status says it (`# branch.oid`).
    head: String,
    base: Option<String>,
    /// The refs as `refs_stamp` found them. Not written down, as no stamp is: what makes them can
    /// hash differently in the next build.
    #[serde(skip)]
    refs: u64,
}

/// A worktree's last refresh, for the next to take what can't have changed (`status`), and for
/// the next server to start from (engine/gitkept.rs).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Memo {
    /// None when the refresh couldn't say (status failed, the git folder isn't where it's
    /// looked for): nothing of it is taken.
    key: Option<Key>,
    /// Current branch (`None` = detached) from `# branch.head` when `status` succeeded.
    #[serde(with = "branch_written")]
    branch: Option<Option<String>>,
    /// Whether `# branch.ab` was printed by `git status --porcelain=v2 --branch`: false when the
    /// configured upstream ref is gone (pruned), so `ahead == 0` must not be read as in sync.
    upstream_present: bool,
    /// When the commit facts were read: they're read again after `MEMO_FOR` whatever the key
    /// says, in case something moved a ref without the stamp showing it. Not written down: the next
    /// server's first refresh reads them all.
    #[serde(skip)]
    at: Option<Instant>,
    /// The last commit's subject and time.
    last_commit: Option<(String, Option<i64>)>,
    /// Commits ahead of and behind the base, when they took a run of their own.
    base_counts: Option<(u32, u32)>,
    /// Lines added and removed against the base's merge base.
    stat: Option<(u32, u32)>,
    /// `stat` was read with nothing changed in the tree, so it's what the commits alone say.
    stat_clean: bool,
    unpushed: Option<u32>,
    /// How `unpushed` was computed for `key.head` and `key.base`.
    unpushed_origin: Option<UnpushedOrigin>,
    /// When the worktree last started new work, read from HEAD's reflog, with the base it was
    /// read for and the stamp of the reflog it was read from (not written down, like `Key::refs`).
    #[serde(skip)]
    reflog: Option<(u64, Option<String>, Option<i64>)>,
}

/// `Memo::branch` written down: a detached HEAD as no name, as JSON has one null for that and for
/// not knowing.
mod branch_written {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(branch: &Option<Option<String>>, to: S) -> Result<S::Ok, S::Error> {
        branch.as_ref().map(|b| b.as_deref().unwrap_or_default()).serialize(to)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Option<Option<String>>, D::Error> {
        Ok(Option::<String>::deserialize(from)?.map(|b| Some(b).filter(|b| !b.is_empty())))
    }
}

/// The longest the commit facts are taken from a memo before they're read again.
const MEMO_FOR: Duration = Duration::from_secs(300);

/// What a refresh may take from the last one's memo instead of running git again.
#[derive(Debug, Default, PartialEq)]
struct Reuse {
    /// The last commit, the counts against the base and what's unpushed.
    commits: bool,
    /// The diff against the base's merge base.
    stat: bool,
}

/// What can be taken from `prior` by a refresh that found `key`, with `dirty` changes in the
/// tree: the commit facts when nothing they hang on moved and they're not old, and the diff too
/// when the tree is clean and was when it was read (with edits, the diff moves with them).
fn reusable(prior: &Memo, key: Option<&Key>, dirty: u32, now: Instant) -> Reuse {
    let fresh = prior.at.is_some_and(|at| now.saturating_duration_since(at) < MEMO_FOR);
    let commits = fresh && key.is_some() && prior.key.as_ref() == key;
    Reuse { commits, stat: commits && dirty == 0 && prior.stat_clean }
}

impl Memo {
    /// Whether what was read is of a worktree at `head`, on `branch` (none when detached), held
    /// against `base`.
    pub(crate) fn is_of(&self, head: &str, branch: Option<&str>, base: Option<&str>) -> bool {
        self.key.as_ref().is_some_and(|k| k.head == head && k.base.as_deref() == base) && self.branch.as_ref().is_some_and(|b| b.as_deref() == branch)
    }

    /// `reset_at`, read again only when HEAD's reflog or the base changed.
    fn reset_at(&mut self, path: &Path, base: Option<&str>) -> Option<i64> {
        let stamp = git_dir(path).and_then(|d| stamp_of(&d.join("logs/HEAD")));
        if let (Some(stamp), Some((was, was_base, at))) = (stamp, &self.reflog) {
            if stamp == *was && was_base.as_deref() == base {
                return *at;
            }
        }
        let at = reset_at(path, base);
        self.reflog = stamp.map(|s| (s, base.map(str::to_string), at));
        at
    }
}

/// HEAD's commit as the latest refresh of `path` read it (`status`), which a commit moves before
/// the worktree listing hears of it.
pub fn last_head(path: &Path) -> Option<String> {
    memos().get(path)?.key.as_ref().map(|k| k.head.clone())
}

/// The latest refresh of `path` as it's written down: none when it couldn't say what HEAD is.
pub(crate) fn memo_of(path: &Path) -> Option<Memo> {
    let memo = memos().get(path)?.clone();
    let key = Key { refs: 0, ..memo.key? };
    Some(Memo { key: Some(key), at: None, reflog: None, ..memo })
}

/// Goes on from a refresh of `path` another server made (`memo_of`), unless this one has made its
/// own.
pub(crate) fn take_back(path: &Path, memo: Memo) {
    memos().entry(path.to_path_buf()).or_insert(memo);
}

/// Branch name (`Some(Some(branch))`, or `Some(None)` when detached) from the latest `status` of
/// `path`.
pub fn last_branch(path: &Path) -> Option<Option<String>> {
    memos().get(path)?.branch.clone()
}

/// Whether the configured upstream existed when `status` last ran in `path` (`# branch.ab` was
/// present, i.e. the upstream has not been deleted/pruned).
pub(crate) fn upstream_present(path: &Path) -> bool {
    memos().get(path).is_some_and(|m| m.upstream_present)
}

/// How `unpushed` was arrived at for `path`'s latest `status`, when its memo still matches `head`
/// and `base`.
pub(crate) fn last_unpushed_origin(path: &Path, head: &str, base: Option<&str>) -> Option<UnpushedOrigin> {
    let m = memos();
    let memo = m.get(path)?;
    let key = memo.key.as_ref()?;
    (key.head == head && key.base.as_deref() == base).then(|| memo.unpushed_origin.clone()).flatten()
}

/// Updates the cached `base_counts` (and narrows `watch_files` for unlanded branches across
/// sequential fast-forwards of `base`) after a checkout-level `refresh_default_branch` confirmed
/// `head` and `base` are unchanged and computed new `(ahead, behind)`.
pub(crate) fn patch_base_counts(path: &Path, head: &str, base: &str, ahead: u32, behind: u32, changed_files: &HashSet<String>) {
    let mut m = memos();
    if let Some(memo) = m.get_mut(path) {
        if memo.key.as_ref().is_some_and(|k| k.head == head && k.base.as_deref() == Some(base)) {
            memo.base_counts = Some((ahead, behind));
            if let Some(UnpushedOrigin::Local { landed: false, watch_files: Some(files) }) = &mut memo.unpushed_origin {
                files.retain(|f| !changed_files.contains(f));
            }
        }
    }
}

/// Maximum number of commits ahead of `base` across moved non-default remote refs for which
/// `branches_sharing_unpushed` checks `--contains` in one pass before falling back to refreshing
/// candidate unpushed worktrees.
const MAX_REMOTE_COMMITS: usize = 32;

fn full_base_ref(base: &str) -> String {
    if base.starts_with("refs/") {
        base.to_string()
    } else if base.contains('/') {
        format!("refs/remotes/{base}")
    } else {
        format!("refs/heads/{base}")
    }
}

/// Answers how every checked-out branch in a checkout stands against its moved default branch
/// `base` (e.g. `origin/main`) in one `git for-each-ref` call, plus `merge-base --is-ancestor`
/// and `diff-tree` when `prior_base_oid` is known so the engine can update unaffected worktrees
/// in place and run `git::status` only in worktrees that merged or whose changed files overlap
/// the newly landed commits on `base`.
pub(crate) fn refresh_default_branch(root: &Path, base: &str, prior_base_oid: Option<&str>, branches: &[String], want_delta: bool) -> BaseRefreshOutcome {
    let base_ref = full_base_ref(base);
    let fmt = format!("--format=%(refname)%09%(objectname)%09%(ahead-behind:{base_ref})");
    let mut ref_args: Vec<String> = Vec::with_capacity(branches.len() + 1);
    ref_args.push(base_ref.clone());
    let mut seen: HashSet<&str> = HashSet::new();
    for b in branches {
        if seen.insert(b.as_str()) {
            ref_args.push(format!("refs/heads/{b}"));
        }
    }
    let mut args = vec!["for-each-ref", fmt.as_str()];
    args.extend(ref_args.iter().map(String::as_str));
    let Some(out) = git(root, &args) else {
        return BaseRefreshOutcome::Fallback;
    };
    let Some((base_oid, parsed)) = parse_ahead_behind(&out, &base_ref) else {
        return BaseRefreshOutcome::Fallback;
    };
    if prior_base_oid == Some(base_oid.as_str()) {
        return BaseRefreshOutcome::Unchanged;
    }
    let ff_old = prior_base_oid.filter(|old| git(root, &["merge-base", "--is-ancestor", old, &base_oid]).is_some());
    let fast_forward_changed = ff_old
        .and_then(|old| git(root, &["diff-tree", "-r", "-z", "--name-only", old, &base_oid]))
        .map(|out| out.split('\0').filter(|p| !p.is_empty()).map(String::from).collect());
    let fast_forward_delta = if want_delta {
        ff_old.and_then(|old| git(root, &["rev-list", "--count", &format!("{old}..{base_oid}")])).and_then(|s| s.trim().parse().ok())
    } else {
        None
    };
    BaseRefreshOutcome::Resolved { base_oid, fast_forward_changed, fast_forward_delta, branches: parsed }
}

fn parse_ahead_behind(out: &str, base_ref: &str) -> Option<(String, HashMap<String, (String, u32, u32)>)> {
    let mut base_oid = None;
    let mut branches = HashMap::new();
    for line in out.lines() {
        let mut parts = line.split('\t');
        let (Some(refname), Some(oid), Some(ab)) = (parts.next(), parts.next(), parts.next()) else {
            continue;
        };
        if refname == base_ref {
            base_oid = Some(oid.to_string());
        } else if let Some(name) = refname.strip_prefix("refs/heads/") {
            let mut nums = ab.split_whitespace();
            let (Some(ahead), Some(behind)) = (nums.next().and_then(|n| n.parse().ok()), nums.next().and_then(|n| n.parse().ok())) else {
                return None;
            };
            branches.insert(name.to_string(), (oid.to_string(), ahead, behind));
        }
    }
    Some((base_oid?, branches))
}

/// Given newly updated non-default remote ref OIDs and candidate branches that currently hold
/// unpushed commits not covered by `base` or their own remote upstream, returns the subset of
/// candidate branches that share at least one commit outside `base` with `remote_oids` (so only
/// those worktrees need `git::status`). Returns `None` to fall back to refreshing all candidates.
pub(crate) fn branches_sharing_unpushed(root: &Path, base: Option<&str>, remote_oids: &[String], candidate_branches: &[String]) -> Option<HashSet<String>> {
    if remote_oids.is_empty() || candidate_branches.is_empty() {
        return Some(HashSet::new());
    }
    let base_ref = full_base_ref(base?);
    let max_arg = format!("--max-count={}", MAX_REMOTE_COMMITS + 1);
    let mut rev_args = vec!["rev-list", max_arg.as_str()];
    rev_args.extend(remote_oids.iter().map(String::as_str));
    rev_args.push("--not");
    rev_args.push(&base_ref);
    let out = git(root, &rev_args)?;
    let commits: Vec<&str> = out.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    if commits.is_empty() {
        return Some(HashSet::new());
    }
    if commits.len() > MAX_REMOTE_COMMITS {
        return None;
    }
    let contains: Vec<String> = commits.iter().map(|c| format!("--contains={c}")).collect();
    let refs: Vec<String> = candidate_branches.iter().collect::<HashSet<_>>().into_iter().map(|b| format!("refs/heads/{b}")).collect();
    let mut fer_args = vec!["for-each-ref", "--format=%(refname)"];
    fer_args.extend(contains.iter().map(String::as_str));
    fer_args.extend(refs.iter().map(String::as_str));
    let matched = git(root, &fer_args)?;
    Some(matched.lines().filter_map(|l| l.trim().strip_prefix("refs/heads/").map(String::from)).collect())
}

/// A commit's page on GitHub (`repo`, `owner/name`), by its hash as a conversation about the
/// worktree in `folder` writes it (none for one that isn't here). One that's only on this machine has
/// none yet, and says so; one the checkout doesn't have may have come to GitHub since it last
/// fetched. No remote branch here having one doesn't settle it, since a merged PR's branch goes and
/// GitHub keeps its commits, so then GitHub is asked (`there`, github.rs `has_commit`).
pub(crate) fn commit_page(folder: Option<&Path>, repo: &str, sha: &str, there: impl Fn(&str, &str) -> Option<bool>) -> Result<String, String> {
    if !(7..=40).contains(&sha.len()) || !sha.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(format!("“{sha}” isn't a commit."));
    }
    if folder.is_some_and(|f| on_no_remote(f, sha)) && there(repo, sha) == Some(false) {
        return Err(format!("{sha} isn't on GitHub yet: it's only on this machine."));
    }
    Ok(format!("https://github.com/{repo}/commit/{sha}"))
}

/// Whether the checkout has a commit that none of its remotes' branches has, as far as its last
/// fetch or push knows. Not one it doesn't have at all.
fn on_no_remote(root: &Path, sha: &str) -> bool {
    let Some(oid) = git(root, &["rev-parse", "--verify", "--quiet", &format!("{sha}^{{commit}}")]) else { return false };
    git(root, &["for-each-ref", "--count=1", "--format=%(refname)", &format!("--contains={}", oid.trim()), "refs/remotes"]).is_some_and(|refs| refs.trim().is_empty())
}

/// Lists `refname -> target` for all `refs/remotes/*` plus the given `refs/heads/*` branches in
/// one `git for-each-ref` call. Symbolic refs (such as `refs/remotes/origin/HEAD`) are stored as
/// `"symref:<target>"` so moving `origin/main` doesn't look like `origin/HEAD` changed. Used on
/// `packed-refs`, `reftable`, and folded `refs/` directory events so unchanged packs (`git gc` /
/// `pack-refs`) refresh zero worktrees and reftable ref moves refresh only the refs that moved.
pub(crate) fn list_checkout_refs(root: &Path, branches: &[String]) -> Option<HashMap<String, String>> {
    let mut ref_args: Vec<String> = Vec::with_capacity(branches.len() + 1);
    ref_args.push("refs/remotes".to_string());
    let mut seen: HashSet<&str> = HashSet::new();
    for b in branches {
        if seen.insert(b.as_str()) {
            ref_args.push(format!("refs/heads/{b}"));
        }
    }
    let mut args = vec!["for-each-ref", "--format=%(refname)%09%(objectname)%09%(symref)"];
    args.extend(ref_args.iter().map(String::as_str));
    let out = git(root, &args)?;
    let mut map = HashMap::new();
    for line in out.lines() {
        let mut parts = line.split('\t');
        let (Some(name), Some(oid)) = (parts.next(), parts.next()) else { continue };
        let symref = parts.next().unwrap_or("").trim();
        let val = if symref.is_empty() { oid.trim().to_string() } else { format!("symref:{symref}") };
        map.insert(name.to_string(), val);
    }
    Some(map)
}

fn memos() -> std::sync::MutexGuard<'static, HashMap<PathBuf, Memo>> {
    static MEMOS: OnceLock<Mutex<HashMap<PathBuf, Memo>>> = OnceLock::new();
    MEMOS.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// A file's or folder's size and time, hashed: what moves when it's written.
fn stamp_of(path: &Path) -> Option<u64> {
    let m = std::fs::metadata(path).ok()?;
    let mut h = DefaultHasher::new();
    (m.len(), m.modified().ok()).hash(&mut h);
    Some(h.finish())
}

/// The folder a repository's refs are kept in: `.git` in a main checkout, the one a linked
/// worktree's git folder names in its `commondir`.
fn common_dir(path: &Path) -> Option<PathBuf> {
    let dot = path.join(".git");
    if dot.is_dir() {
        return Some(dot);
    }
    let gitdir = crate::repos::linked_gitdir(path)?;
    let common = std::fs::read_to_string(gitdir.join("commondir")).ok()?;
    let common = PathBuf::from(common.trim());
    Some(if common.is_absolute() { common } else { gitdir.join(common) })
}

/// A stamp of the refs that a worktree's memoized commit facts (`base_counts`, `stat`, `unpushed`)
/// depend on: `packed-refs`, a reftable's list of tables, `shallow`, and the time of each folder
/// under `refs/remotes/` (plus `refs/heads/` only when `base` is a local branch without `/`).
/// Other worktrees' local commits, tags, and internal refs (`refs/codealong/*`) do not bust an
/// untouched worktree's memo; a commit in this worktree itself already moves `Key::head`.
/// None when there's no `refs/` folder.
fn refs_stamp(common: &Path, base: Option<&str>) -> Option<u64> {
    if !common.join("refs").is_dir() {
        return None;
    }
    let mut h = DefaultHasher::new();
    stamp_of(&common.join("packed-refs")).hash(&mut h);
    stamp_of(&common.join("reftable/tables.list")).hash(&mut h);
    // A deepened or unshallowed clone's history changes with no ref moving.
    stamp_of(&common.join("shallow")).hash(&mut h);
    let mut roots = vec![common.join("refs/remotes")];
    if base.is_some_and(|b| !b.contains('/')) {
        roots.push(common.join("refs/heads"));
    }
    for root in roots {
        let mut dirs = vec![root];
        while let Some(dir) = dirs.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                None::<u64>.hash(&mut h);
                continue;
            };
            dir.hash(&mut h);
            stamp_of(&dir).hash(&mut h);
            let mut under: Vec<PathBuf> = entries.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.path()).collect();
            under.sort();
            dirs.extend(under);
        }
    }
    Some(h.finish())
}

/// Why a linked worktree is locked (`git worktree lock`), from its git folder's `locked` file,
/// which holds the reason; empty for a lock given none. None when it isn't locked, and for a
/// main checkout, which can't be.
pub fn locked(path: &Path) -> Option<String> {
    let dir = crate::repos::linked_gitdir(path)?;
    std::fs::read_to_string(dir.join("locked")).ok().map(|reason| reason.trim().to_string())
}

/// When the worktree at `path` last started new work (a branch switch, or resetting onto the
/// default branch or resetting its branch in place), from its HEAD's reflog, so a reusable
/// worktree sets aside earlier sessions (`board::earlier`). A file read, not a git run. None when
/// the reflog has none, or can't be read.
pub fn reset_at(path: &Path, base: Option<&str>) -> Option<i64> {
    let log = read_reflog(path)?;
    reset_at_from_log(&log, base)
}

fn read_reflog(path: &Path) -> Option<String> {
    let log = git_dir(path).and_then(|d| std::fs::read(d.join("logs/HEAD")).ok())?;
    let tail = &log[log.len().saturating_sub(REFLOG_TAIL)..];
    Some(String::from_utf8_lossy(tail).into_owned())
}

/// `reset_at` over the contents of a `HEAD` reflog: tracks the `(branch, oid)` last left for a
/// detached HEAD so inspecting commits (`checkout <sha>`, `checkout HEAD~1`, `checkout v1`,
/// `checkout --detach main`) and returning to that same branch at the same commit doesn't count.
fn reset_at_from_log(log: &str, base: Option<&str>) -> Option<i64> {
    let lines: Vec<&str> = log.lines().collect();
    let mut detached_from = None;
    let mut out = None;
    for (i, line) in lines.iter().enumerate() {
        if let Some(ts) = reset_step(line, &lines[i + 1..], base, &mut detached_from) {
            out = Some(ts);
        }
    }
    out
}

/// What git has under way in the worktree at `path`, keeping its state in the worktree's own git
/// folder until it's finished or called off: a rebase (whose `--autostash` holds edits of yours
/// until it ends), a merge (`--autostash` too), a cherry-pick or revert, a bisect, or a notes
/// merge (whose conflicts you resolve in a folder of its own there). Removing the worktree takes
/// that state with it, clean as its tree may be. A file read, not a git run.
pub fn under_way(path: &Path) -> Option<&'static str> {
    let dir = git_dir(path)?;
    const STATES: [(&str, &str); 9] = [
        ("rebase-merge", "rebase"),
        ("rebase-apply", "rebase"),
        ("MERGE_HEAD", "merge"),
        ("MERGE_AUTOSTASH", "merge"),
        ("CHERRY_PICK_HEAD", "cherry-pick"),
        ("REVERT_HEAD", "revert"),
        ("sequencer", "cherry-pick or revert"),
        ("BISECT_LOG", "bisect"),
        ("NOTES_MERGE_WORKTREE", "notes merge"),
    ];
    STATES.into_iter().find(|(file, _)| dir.join(file).exists()).map(|(_, what)| what)
}

/// A worktree's git folder: `.git` in a main checkout, the folder its `.git` file names in a
/// linked worktree.
fn git_dir(path: &Path) -> Option<PathBuf> {
    let dot = path.join(".git");
    if dot.is_dir() {
        return Some(dot);
    }
    crate::repos::linked_gitdir(path)
}

/// When a reflog line starts new work (a branch switch or an in-place/base reset), in ms. A line
/// is `<old> <new> <who> <seconds> <zone>`, a tab, then what happened. Going to the branch you're
/// on (`switch -C` writes that after its reset), detaching HEAD to inspect commits and returning
/// to the same branch at the same commit, and resets anywhere but the default branch (undoing a
/// commit) aren't counted. `detached_from` carries `(branch, oid)` across lines while HEAD is
/// detached.
fn reset_step<'a>(line: &'a str, rest_lines: &[&'a str], base: Option<&str>, detached_from: &mut Option<(&'a str, &'a str)>) -> Option<i64> {
    let (old_oid, new_oid, seconds, message) = parse_reflog_line(line)?;
    let ts = seconds * 1000;
    if let Some(rest) = message.strip_prefix("checkout: moving from ") {
        let (from, to) = rest.split_once(" to ")?;
        let from_detached = is_oid(from, old_oid);
        let to_detached = is_detached_target(to, new_oid) || next_checkout_leaves_detached(rest_lines);
        if to_detached {
            if !from_detached {
                *detached_from = Some((from, old_oid));
            }
            return None;
        }
        let left = detached_from.take();
        if from_detached {
            match left {
                Some((branch, oid)) if branch == to && oid == new_oid => None,
                _ => Some(ts),
            }
        } else if from != to {
            Some(ts)
        } else {
            None
        }
    } else if let Some(to) = message.strip_prefix("reset: moving to ") {
        base.is_some_and(|b| to == b || b.split_once('/').is_some_and(|(_, name)| to == name)).then_some(ts)
    } else if message.starts_with("branch: Reset to ") || message.starts_with("branch: Created from ") {
        Some(ts)
    } else {
        None
    }
}

fn parse_reflog_line(line: &str) -> Option<(&str, &str, i64, &str)> {
    let (head, message) = line.split_once('\t')?;
    let mut head_front = head.splitn(3, ' ');
    let old_oid = head_front.next()?;
    let new_oid = head_front.next()?;
    let mut parts = head.rsplitn(3, ' ');
    let _zone = parts.next()?;
    let seconds: i64 = parts.next()?.parse().ok()?;
    Some((old_oid, new_oid, seconds, message))
}

/// Whether the next `checkout: moving from …` in `rest_lines` starts from a detached HEAD (its
/// `from` is the full `old_oid`), without a rebase or branch operation intervening. Catches
/// detached checkouts whose target looked like a name (`checkout v1`, `checkout --detach main`,
/// `checkout origin/main`).
fn next_checkout_leaves_detached(rest_lines: &[&str]) -> bool {
    for line in rest_lines {
        let Some((old_oid, _, _, message)) = parse_reflog_line(line) else { continue };
        if let Some(rest) = message.strip_prefix("checkout: moving from ") {
            return rest.split_once(" to ").is_some_and(|(from, _)| is_oid(from, old_oid));
        }
        if message.starts_with("rebase") || message.starts_with("branch:") {
            return false;
        }
    }
    false
}

/// Whether `s` is a commit hash in a `checkout: moving from … to …` reflog message: a full
/// SHA-1/SHA-256 hash, or an abbreviated hex prefix (4+ chars, git's minimum) of the line's
/// commit `oid`.
fn is_oid(s: &str, oid: &str) -> bool {
    let hex = |t: &str| t.bytes().all(|b| b.is_ascii_hexdigit());
    ((s.len() == 40 || s.len() == 64) && hex(s))
        || (s.len() >= 4 && hex(s) && (oid.len() == 40 || oid.len() == 64) && oid.get(..s.len()).is_some_and(|p| p.eq_ignore_ascii_case(s)))
}

/// Whether `to` in `checkout: moving from … to <to>` detaches HEAD onto a commit rather than
/// moving to a branch: a commit hash, `HEAD`, or a revspec (`~`, `^`, `@{`) git forbids in branch
/// names.
fn is_detached_target(to: &str, new_oid: &str) -> bool {
    is_oid(to, new_oid) || to == "HEAD" || to.contains(['~', '^']) || to.contains("@{")
}

#[derive(Debug, Default, PartialEq)]
pub struct StatusSummary {
    /// HEAD's commit; none on a branch with no commits yet (`(initial)`).
    pub oid: Option<String>,
    /// Current branch name; none when HEAD is detached (`(detached)`).
    pub branch: Option<String>,
    pub upstream: Option<String>,
    /// True when `# branch.ab` was present (false when no upstream is configured or it is gone).
    pub has_ab: bool,
    pub ahead: u32,
    pub behind: u32,
    pub dirty: u32,
}

pub fn parse_status(out: &str) -> StatusSummary {
    let mut s = StatusSummary::default();
    for line in out.lines() {
        if let Some(oid) = line.strip_prefix("# branch.oid ") {
            s.oid = Some(oid.trim().to_string()).filter(|o| o != "(initial)");
        } else if let Some(head) = line.strip_prefix("# branch.head ") {
            let head = head.trim();
            s.branch = Some(head.to_string()).filter(|b| b != "(detached)");
        } else if let Some(u) = line.strip_prefix("# branch.upstream ") {
            s.upstream = Some(u.to_string());
        } else if let Some(ab) = line.strip_prefix("# branch.ab ") {
            s.has_ab = true;
            let mut parts = ab.split_whitespace();
            s.ahead = parts.next().and_then(|a| a.trim_start_matches('+').parse().ok()).unwrap_or(0);
            s.behind = parts.next().and_then(|b| b.trim_start_matches('-').parse().ok()).unwrap_or(0);
        } else if line.starts_with("1 ") || line.starts_with("2 ") || line.starts_with("u ") || line.starts_with("? ") {
            s.dirty += 1;
        }
    }
    s
}

/// `rev-list --left-right --count A...B`: commits only in A, then only in B.
pub fn parse_left_right(out: &str) -> Option<(u32, u32)> {
    let mut parts = out.split_whitespace();
    let left = parts.next()?.parse().ok()?;
    let right = parts.next()?.parse().ok()?;
    Some((left, right))
}

pub fn parse_shortstat(out: &str) -> (u32, u32) {
    let mut added = 0;
    let mut removed = 0;
    for part in out.split(',') {
        let part = part.trim();
        let n: u32 = part.split_whitespace().next().and_then(|n| n.parse().ok()).unwrap_or(0);
        if part.contains("insertion") {
            added = n;
        } else if part.contains("deletion") {
            removed = n;
        }
    }
    (added, removed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_porcelain_v2() {
        let out = "# branch.oid 0ef4ed2\n# branch.head portal\n# branch.upstream gwen/portal\n# branch.ab +3 -1\n1 .M N... 100644 100644 100644 a b src/x.ts\n? new-file.ts\n? other.ts\n";
        assert_eq!(
            parse_status(out),
            StatusSummary { oid: Some("0ef4ed2".into()), branch: Some("portal".into()), upstream: Some("gwen/portal".into()), has_ab: true, ahead: 3, behind: 1, dirty: 3 }
        );
        assert_eq!(parse_status("# branch.oid (initial)\n# branch.head main\n").oid, None);
        assert_eq!(parse_status("# branch.oid 0ef4ed2\n# branch.head (detached)\n").branch, None);
        let gone = parse_status("# branch.oid 0ef4ed2\n# branch.head portal\n# branch.upstream origin/portal\n");
        assert_eq!((gone.upstream.as_deref(), gone.has_ab, gone.ahead), (Some("origin/portal"), false, 0));
    }

    /// The commit facts are taken from the last refresh only while HEAD, the base and the refs
    /// are as they were and the memo isn't old; the diff only while the tree is clean and was.
    #[test]
    fn a_refresh_takes_from_the_last_only_what_cant_have_moved() {
        let t0 = Instant::now();
        let key = |head: &str, base: Option<&str>, refs: u64| Key { head: head.into(), base: base.map(str::to_string), refs };
        let k = key("abc", Some("origin/main"), 7);
        let memo = |stat_clean: bool| Memo { key: Some(k.clone()), at: Some(t0), stat_clean, ..Memo::default() };
        let all = Reuse { commits: true, stat: true };
        let commits_only = Reuse { commits: true, stat: false };
        let none = Reuse::default();
        assert_eq!(reusable(&memo(true), Some(&k), 0, t0), all, "nothing moved, a clean tree");
        assert_eq!(reusable(&memo(true), Some(&k), 2, t0), commits_only, "an edit moves the diff");
        assert_eq!(reusable(&memo(false), Some(&k), 0, t0), commits_only, "the diff was read with edits, since undone");
        assert_eq!(reusable(&memo(true), Some(&key("abd", Some("origin/main"), 7)), 0, t0), none, "a commit");
        assert_eq!(reusable(&memo(true), Some(&key("abc", Some("origin/dev"), 7)), 0, t0), none, "another base");
        assert_eq!(reusable(&memo(true), Some(&key("abc", Some("origin/main"), 8)), 0, t0), none, "a ref moved: a fetch, a push");
        assert_eq!(reusable(&memo(true), None, 0, t0), none, "status couldn't say");
        assert_eq!(reusable(&Memo::default(), Some(&k), 0, t0), none, "no refresh before");
        assert_eq!(reusable(&Memo { key: None, ..memo(true) }, Some(&k), 0, t0), none);
        assert_eq!(reusable(&memo(true), Some(&k), 0, t0 + MEMO_FOR), none, "too old");
    }

    fn run_git(dir: &Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git").arg("-C").arg(dir).args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"]).args(args).output().unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    #[test]
    fn a_commit_opens_on_github_unless_its_only_here() {
        let root = crate::fixtures::scratch("only-here");
        run_git(&root, &["init", "-q", "-b", "main"]);
        run_git(&root, &["commit", "-qm", "first", "--allow-empty"]);
        let first = run_git(&root, &["rev-parse", "HEAD"]).trim().to_string();
        assert!(on_no_remote(&root, &first[..9]), "no remote at all");
        run_git(&root, &["update-ref", "refs/remotes/origin/main", &first]);
        run_git(&root, &["commit", "-qm", "second", "--allow-empty"]);
        let second = run_git(&root, &["rev-parse", "HEAD"]).trim().to_string();
        assert!(!on_no_remote(&root, &first[..9]) && on_no_remote(&root, &second));
        // One it doesn't have may be on GitHub since the last fetch, and a tree isn't a commit.
        assert!(!on_no_remote(&root, "0123456789abcdef"));
        let tree = run_git(&root, &["rev-parse", "HEAD^{tree}"]);
        assert!(!on_no_remote(&root, tree.trim()));
        let page = |folder: Option<&Path>, sha: &str, there: Option<bool>| commit_page(folder, "acme/web", sha, |repo, asked| {
            assert_eq!((repo, asked), ("acme/web", second.as_str()), "asked only of one no remote branch has");
            there
        });
        let on_github = |sha: &str| Ok(format!("https://github.com/acme/web/commit/{sha}"));
        assert_eq!(page(Some(&root), &first[..9], None), on_github(&first[..9]));
        assert!(page(Some(&root), &second, Some(false)).unwrap_err().contains("only on this machine"));
        // A merged PR's, whose branch is gone from the remote; and one GitHub didn't say of.
        assert_eq!(page(Some(&root), &second, Some(true)), on_github(&second));
        assert_eq!(page(Some(&root), &second, None), on_github(&second));
        assert_eq!(page(None, "0123456789abcdef", None), on_github("0123456789abcdef"), "a session on another machine's");
        assert!(page(Some(&root), "--upload-pack", None).is_err());
    }

    /// The refs' stamp moves with every way a ref moves, from a linked worktree's folder too, and
    /// a refresh after an edit says what one that ran everything would.
    #[test]
    fn the_refs_stamp_moves_with_the_refs_and_a_memo_says_what_git_would() {
        let root = crate::fixtures::scratch("refs-stamp");
        let main = root.join("main");
        std::fs::create_dir_all(&main).unwrap();
        run_git(&main, &["init", "-q", "-b", "main"]);
        std::fs::write(main.join("a.txt"), "one\n").unwrap();
        run_git(&main, &["add", "."]);
        run_git(&main, &["commit", "-qm", "first"]);
        let head = run_git(&main, &["rev-parse", "HEAD"]);
        run_git(&main, &["update-ref", "refs/remotes/origin/main", head.trim()]);
        run_git(&main, &["worktree", "add", "-q", "-b", "topic", "../wt"]);
        let wt = root.join("wt");
        let common = common_dir(&wt).unwrap();
        assert_eq!(dunce::canonicalize(&common).unwrap(), dunce::canonicalize(main.join(".git")).unwrap());
        let stamp = || refs_stamp(&common, Some("origin/main")).unwrap();
        let mut was = stamp();
        assert_eq!(stamp(), was, "nothing moved");
        // Local commits and tags don't move the remote-refs stamp (the committing worktree's own
        // `Key::head` moves, while sibling worktrees keep their memos warm).
        std::fs::write(wt.join("a.txt"), "two\n").unwrap();
        run_git(&wt, &["commit", "-qam", "second"]);
        assert_eq!(stamp(), was, "local commit leaves remote-refs stamp untouched");
        run_git(&wt, &["tag", "v1"]);
        assert_eq!(stamp(), was, "tag leaves remote-refs stamp untouched");
        let mut moved = |what: &str, args: &[&str]| {
            run_git(&wt, args);
            let now = stamp();
            assert_ne!(now, was, "{what}");
            was = now;
        };
        moved("a remote branch moved", &["update-ref", "refs/remotes/origin/main", "HEAD"]);
        moved("a remote branch in a folder of its own", &["update-ref", "refs/remotes/origin/team/x", "HEAD"]);
        moved("a remote branch in that folder moved", &["update-ref", "refs/remotes/origin/team/x", "HEAD~1"]);
        moved("packed", &["pack-refs", "--all"]);
        moved("a packed ref moved", &["update-ref", "refs/remotes/origin/team/x", "HEAD"]);
        moved("removed", &["update-ref", "-d", "refs/remotes/origin/team/x"]);
        // A deepened clone's history changes with no ref moving; its `shallow` file says so.
        std::fs::write(common.join("shallow"), format!("{head}")).unwrap();
        assert_ne!(stamp(), was, "a clone made shallow");
        was = stamp();
        std::fs::remove_file(common.join("shallow")).unwrap();
        assert_ne!(stamp(), was, "a clone unshallowed");

        // An edit after a full refresh: the memo's answer is the one git gives afresh.
        let base = Some("origin/main");
        let runs = |f: &mut dyn FnMut()| {
            let before = RUNS.with(|r| r.get());
            f();
            RUNS.with(|r| r.get()) - before
        };
        // Here, the first refresh: status, log, rev-list and diff (HEAD is the base's, so nothing's
        // unpushed without asking).
        assert_eq!(runs(&mut || drop(status(&wt, base))), 4);
        assert_eq!(runs(&mut || drop(status(&wt, base))), 1, "nothing moved: status alone");
        std::fs::write(wt.join("a.txt"), "three\nfour\n").unwrap();
        let mut memoed = GitInfo::default();
        assert_eq!(runs(&mut || memoed = status(&wt, base)), 2, "an edit: status and the diff");
        memos().remove(&wt);
        let fresh = status(&wt, base);
        assert_eq!(memoed, fresh);
        assert_eq!((memoed.dirty, memoed.added, memoed.last_commit.as_deref()), (1, Some(2), Some("second")));
        // And after the edit's undone, the diff is read again rather than taken.
        std::fs::write(wt.join("a.txt"), "two\n").unwrap();
        let undone = status(&wt, base);
        assert_eq!((undone.dirty, undone.added, undone.base_ahead), (0, Some(0), Some(0)));
        // A fetch that moves the base (back to the first commit) moves the counts.
        run_git(&main, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
        let after = status(&wt, base);
        assert_eq!((after.base_ahead, after.unpushed, after.added), (Some(1), Some(1), Some(1)));
        memos().remove(&wt);
        assert_eq!(status(&wt, base), after);
    }

    #[test]
    fn parses_left_right_counts() {
        assert_eq!(parse_left_right("42\t3\n"), Some((42, 3)));
        assert_eq!(parse_left_right("0\t0\n"), Some((0, 0)));
        assert_eq!(parse_left_right("fatal: bad revision\n"), None);
        assert_eq!(parse_left_right(""), None);
    }

    #[test]
    fn branch_switches_and_resets_advance_reset_at() {
        let log_line = |m: &str| format!("aaa bbb Some One <one@x.y> 1790785361 -0700\t{m}");
        let reset_of = |m: &str| reset_at_from_log(&log_line(m), Some("origin/main"));
        let ts = 1_790_785_361_000;
        // Switching to another branch, in-place branch resets, and resets onto the default branch
        // advance reset_at so reusable worktrees set aside earlier sessions.
        assert_eq!(reset_of("checkout: moving from app3 to feature"), Some(ts));
        for reset in ["branch: Reset to origin/main", "branch: Reset to b1bc798e3b6e4b204297b7f87c48157a8f20aaf7", "branch: Created from origin/main", "reset: moving to origin/main", "reset: moving to main"] {
            assert_eq!(reset_of(reset), Some(ts), "{reset}");
        }
        // Going to the branch it's on, detaching onto a commit or revspec, undoing a commit,
        // committing and pulling don't.
        assert_eq!(reset_of("checkout: moving from app3 to app3"), None);
        let oid = "48a1673b11512e868fc1d6a4c0e664b444a018d7";
        let reset_oid = |m: &str| reset_at_from_log(&format!("{oid} {oid} Some One <one@x.y> 1790785361 -0700\t{m}"), Some("origin/main"));
        assert_eq!(reset_oid(&format!("checkout: moving from app3 to {oid}")), None);
        assert_eq!(reset_oid("checkout: moving from app3 to 48a1673b"), None);
        assert_eq!(reset_oid("checkout: moving from app3 to 48a16"), None);
        assert_eq!(reset_oid("checkout: moving from app3 to HEAD~1"), None);
        assert_eq!(reset_oid("checkout: moving from app3 to HEAD^"), None);
        assert_eq!(reset_of("reset: moving to HEAD~1"), None);
        assert_eq!(reset_of("reset: moving to HEAD"), None);
        assert_eq!(reset_of("commit: Fix the thing"), None);
        assert_eq!(reset_of("pull: Fast-forward"), None);
        assert_eq!(reset_at_from_log("no tab here", None), None);
    }

    #[test]
    fn detaching_to_inspect_commits_and_returning_to_the_same_branch_does_not_advance_reset_at() {
        let a = "48a1673b11512e868fc1d6a4c0e664b444a018d7";
        let b = "833f210a81eb69faf4abf815deff0063e20c11b9";
        let c = "711e0613bcfd52ca05b6be5876994827949f0f77";
        let d = "e9ef7e329a0ee71f0a453f6131540cfada4d1ed5";
        let line = |old: &str, new: &str, t: i64, m: &str| format!("{old} {new} A <a@b.c> {t} +0000\t{m}\n");
        let log = [
            line(c, a, 100, &format!("checkout: moving from worktree-agent to {a}")),
            line(a, b, 110, &format!("checkout: moving from {a} to {b}")),
            line(b, c, 120, &format!("checkout: moving from {b} to {c}")),
            line(c, c, 130, &format!("checkout: moving from {c} to worktree-agent")),
            // Short SHA (down to 4 chars), revspec, and tag/remote-branch detachments returning
            // to the same branch at the same commit don't count either.
            line(c, a, 140, "checkout: moving from worktree-agent to 48a16"),
            line(a, c, 150, &format!("checkout: moving from {a} to worktree-agent")),
            line(c, b, 160, "checkout: moving from worktree-agent to HEAD~1"),
            line(b, c, 170, &format!("checkout: moving from {b} to worktree-agent")),
            line(c, a, 172, "checkout: moving from worktree-agent to origin/main"),
            line(a, c, 174, &format!("checkout: moving from {a} to worktree-agent")),
            line(c, b, 176, "checkout: moving from worktree-agent to v1.0"),
            line(b, c, 178, &format!("checkout: moving from {b} to worktree-agent")),
            // Resetting or recreating the same branch onto a different commit while detached
            // advances reset_at.
            line(c, a, 180, &format!("checkout: moving from worktree-agent to {a}")),
            line(a, d, 185, &format!("checkout: moving from {a} to worktree-agent")),
            // Switching from a detached HEAD onto a different branch advances reset_at.
            line(d, a, 190, &format!("checkout: moving from worktree-agent to {a}")),
            line(a, a, 195, &format!("checkout: moving from {a} to next-feature")),
        ]
        .concat();
        let inspections_only: String = log.lines().take(12).map(|l| format!("{l}\n")).collect();
        assert_eq!(reset_at_from_log(&inspections_only, Some("origin/main")), None);
        let before_switch: String = log.lines().take(14).map(|l| format!("{l}\n")).collect();
        assert_eq!(reset_at_from_log(&before_switch, Some("origin/main")), Some(185_000));
        assert_eq!(reset_at_from_log(&log, Some("origin/main")), Some(195_000));
    }

    #[test]
    fn reads_when_a_linked_worktree_last_took_new_work() {
        let root = crate::fixtures::scratch("reflog");
        let (wt, admin) = (root.join("app3"), root.join("main/.git/worktrees/app3"));
        std::fs::create_dir_all(admin.join("logs")).unwrap();
        std::fs::create_dir_all(&wt).unwrap();
        std::fs::write(wt.join(".git"), format!("gitdir: {}\n", admin.display())).unwrap();
        let line = |t: i64, m: &str| format!("aaa bbb A <a@b.c> {t} +0000\t{m}\n");
        let log = [line(100, "branch: Created from origin/main"), line(200, "checkout: moving from app3 to feat"), line(300, "branch: Reset to origin/main"), line(301, "checkout: moving from feat to feat"), line(400, "commit: more")].concat();
        std::fs::write(admin.join("logs/HEAD"), log).unwrap();
        assert_eq!(reset_at(&wt, Some("origin/main")), Some(300_000));
        assert_eq!(reset_at(&root.join("nowhere"), None), None);
    }

    #[test]
    fn parses_shortstat() {
        assert_eq!(parse_shortstat(" 12 files changed, 412 insertions(+), 88 deletions(-)\n"), (412, 88));
        assert_eq!(parse_shortstat(" 1 file changed, 5 deletions(-)\n"), (0, 5));
        assert_eq!(parse_shortstat(""), (0, 0));
    }

    #[test]
    fn refresh_default_branch_tracks_fast_forward_merges_overlaps_and_force_push() {
        let root = crate::fixtures::scratch("refresh-default-branch");
        let main = root.join("main");
        std::fs::create_dir_all(&main).unwrap();
        run_git(&main, &["init", "-q", "-b", "main"]);
        std::fs::write(main.join("base.txt"), "v1\n").unwrap();
        run_git(&main, &["add", "."]);
        run_git(&main, &["commit", "-qm", "base"]);
        let base_v1 = run_git(&main, &["rev-parse", "HEAD"]).trim().to_string();
        run_git(&main, &["update-ref", "refs/remotes/origin/main", &base_v1]);

        // Disjoint unpushed branch
        run_git(&main, &["checkout", "-qb", "disjoint"]);
        std::fs::write(main.join("x.txt"), "x\n").unwrap();
        run_git(&main, &["add", "."]);
        run_git(&main, &["commit", "-qm", "x"]);
        let disjoint_oid = run_git(&main, &["rev-parse", "HEAD"]).trim().to_string();

        // Overlapping branch (will be squash-landed on origin/main)
        run_git(&main, &["checkout", "-qb", "overlap", "main"]);
        std::fs::write(main.join("shared.txt"), "s\n").unwrap();
        run_git(&main, &["add", "."]);
        run_git(&main, &["commit", "-qm", "shared"]);
        let overlap_oid = run_git(&main, &["rev-parse", "HEAD"]).trim().to_string();

        // Branch that will be fast-forward merged into origin/main
        run_git(&main, &["checkout", "-qb", "merged-br", "main"]);
        std::fs::write(main.join("m.txt"), "m\n").unwrap();
        run_git(&main, &["add", "."]);
        run_git(&main, &["commit", "-qm", "m"]);

        // Advance origin/main via a temporary branch (merging `merged-br` + squash-landing `shared.txt`)
        run_git(&main, &["checkout", "-qb", "next-base", "merged-br"]);
        std::fs::write(main.join("shared.txt"), "s\n").unwrap();
        run_git(&main, &["add", "."]);
        run_git(&main, &["commit", "-qm", "squash shared"]);
        let base_v2 = run_git(&main, &["rev-parse", "HEAD"]).trim().to_string();
        run_git(&main, &["update-ref", "refs/remotes/origin/main", &base_v2]);
        run_git(&main, &["checkout", "-q", "main"]);

        let branches: Vec<String> = ["main", "disjoint", "overlap", "merged-br"].into_iter().map(String::from).collect();
        assert_eq!(refresh_default_branch(&main, "origin/main", Some(&base_v2), &branches, false), BaseRefreshOutcome::Unchanged);

        let BaseRefreshOutcome::Resolved { base_oid, fast_forward_changed, fast_forward_delta, branches: got } =
            refresh_default_branch(&main, "origin/main", Some(&base_v1), &branches, true)
        else {
            panic!("expected Resolved");
        };
        assert_eq!(base_oid, base_v2);
        assert_eq!(fast_forward_delta, Some(2));
        let changed = fast_forward_changed.expect("fast-forward diff-tree");
        assert!(changed.contains("shared.txt") && changed.contains("m.txt"));
        assert!(!changed.contains("x.txt"));
        assert_eq!(got["main"], (base_v1.clone(), 0, 2));
        assert_eq!(got["disjoint"], (disjoint_oid, 1, 2));
        assert_eq!(got["overlap"], (overlap_oid, 1, 2));
        assert_eq!(got["merged-br"].1, 0, "merged branch now has base_ahead == 0");

        // Force-push origin/main to a diverged commit -> `fast_forward_changed` is None.
        run_git(&main, &["checkout", "-qb", "diverged", "main"]);
        std::fs::write(main.join("div.txt"), "d\n").unwrap();
        run_git(&main, &["add", "."]);
        run_git(&main, &["commit", "-qm", "div"]);
        let div_oid = run_git(&main, &["rev-parse", "HEAD"]).trim().to_string();
        run_git(&main, &["update-ref", "refs/remotes/origin/main", &div_oid]);
        let BaseRefreshOutcome::Resolved { fast_forward_changed, fast_forward_delta, .. } =
            refresh_default_branch(&main, "origin/main", Some(&base_v2), &branches, true)
        else {
            panic!("expected Resolved on force-push");
        };
        assert!(fast_forward_changed.is_none() && fast_forward_delta.is_none(), "non-fast-forward falls back to per-worktree refresh");
    }

    #[test]
    fn branches_sharing_unpushed_and_list_checkout_refs_handle_cross_pushes_and_symrefs() {
        let root = crate::fixtures::scratch("remote-match-and-snap");
        let main = root.join("main");
        std::fs::create_dir_all(&main).unwrap();
        run_git(&main, &["init", "-q", "-b", "main"]);
        std::fs::write(main.join("a.txt"), "1\n").unwrap();
        run_git(&main, &["add", "."]);
        run_git(&main, &["commit", "-qm", "base"]);
        let base_oid = run_git(&main, &["rev-parse", "HEAD"]).trim().to_string();
        run_git(&main, &["update-ref", "refs/remotes/origin/main", &base_oid]);
        run_git(&main, &["symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/main"]);

        run_git(&main, &["checkout", "-qb", "feat-a"]);
        std::fs::write(main.join("a.txt"), "a\n").unwrap();
        run_git(&main, &["commit", "-qam", "a"]);
        let a_oid = run_git(&main, &["rev-parse", "HEAD"]).trim().to_string();

        run_git(&main, &["checkout", "-qb", "feat-b", "main"]);
        std::fs::write(main.join("b.txt"), "b\n").unwrap();
        run_git(&main, &["add", "."]);
        run_git(&main, &["commit", "-qm", "b"]);
        let b_oid = run_git(&main, &["rev-parse", "HEAD"]).trim().to_string();

        run_git(&main, &["checkout", "-qb", "unrelated", "main"]);
        std::fs::write(main.join("u.txt"), "u\n").unwrap();
        run_git(&main, &["add", "."]);
        run_git(&main, &["commit", "-qm", "u"]);
        let u_oid = run_git(&main, &["rev-parse", "HEAD"]).trim().to_string();

        let candidates = vec!["feat-a".to_string(), "feat-b".to_string()];
        assert_eq!(branches_sharing_unpushed(&main, Some("origin/main"), &[a_oid.clone()], &candidates), Some(HashSet::from(["feat-a".to_string()])));
        assert_eq!(branches_sharing_unpushed(&main, Some("origin/main"), &[u_oid], &candidates), Some(HashSet::new()));
        assert_eq!(branches_sharing_unpushed(&main, Some("origin/main"), &[base_oid], &candidates), Some(HashSet::new()));

        // `list_checkout_refs` stores `origin/HEAD` as its symref target so advancing `origin/main`
        // changes only `refs/remotes/origin/main`, not `refs/remotes/origin/HEAD`.
        let snap1 = list_checkout_refs(&main, &["feat-a".into()]).unwrap();
        assert_eq!(snap1.get("refs/remotes/origin/HEAD").map(String::as_str), Some("symref:refs/remotes/origin/main"));
        assert_eq!(snap1.get("refs/heads/feat-a"), Some(&a_oid));
        assert!(!snap1.contains_key("refs/heads/feat-b"));

        run_git(&main, &["update-ref", "refs/remotes/origin/main", &b_oid]);
        let snap2 = list_checkout_refs(&main, &["feat-a".into()]).unwrap();
        assert_eq!(snap2.get("refs/remotes/origin/HEAD"), snap1.get("refs/remotes/origin/HEAD"));
        assert_eq!(snap2.get("refs/remotes/origin/main"), Some(&b_oid));
    }
}
