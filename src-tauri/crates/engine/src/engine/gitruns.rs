//! Git in the worktrees and checkout-level ref refresh (`GitRuns`): the workers that run it
//! (`spawn_git_workers`, each run answered even when it falls over), asking for a run where
//! something changed (`queue_git`, spaced per worktree by throttle.rs `GitQueue`), routing moved
//! refs to only the affected worktrees (`CheckoutRefs`, `apply_resolved_refs`), and taking in
//! what comes back (`on_git`, `on_checkout_git`). It's handed the worktrees as the repo scan
//! listed them, and the published board where who's at work in them counts.

use super::*;

const GIT_WORKERS: usize = 4;

/// Git as the engine has it: what it said of each worktree, which runs are out and which wait, and
/// the checkouts they're of, as the last repo scan (`engine/reposcan.rs`) found them.
pub(super) struct GitRuns {
    /// What git last said of each worktree.
    pub(super) info: HashMap<PathBuf, GitInfo>,
    pub(super) jobs: Sender<GitJob>,
    /// Which worktrees git runs in, and which wait their turn (see throttle.rs).
    pub(super) queue: GitQueue<PathBuf>,
    /// Per-checkout ref state and checkout-level git job coordination.
    pub(super) checkout_refs: CheckoutRefs,
    /// What events the watcher dropped call for (throttle.rs `Drops`).
    pub(super) drops: Drops<PathBuf>,
    /// What git said of the idle worktrees, for the next server (engine/gitkept.rs).
    pub(super) kept: gitkept::GitKept,
    /// Only git results changed since the last publish; they go out in batches.
    pub(super) dirty: bool,
    pub(super) checkouts: Vec<(String, Checkout)>,
    /// `<main>/.git/worktrees/<name>` → the linked worktree's path.
    pub(super) gitdir_to_lane: HashMap<PathBuf, PathBuf>,
    /// Checkout root → default branch ref (`origin/main`).
    pub(super) default_branch: HashMap<PathBuf, Option<String>>,
    pub(super) lane_base: HashMap<PathBuf, Option<String>>,
    /// Lane path → the main checkout it belongs to.
    pub(super) lane_checkout: HashMap<PathBuf, PathBuf>,
    /// Worktrees whose files the last scan couldn't read. Git would wait on them too, so it
    /// runs there once a scan has read them.
    pub(super) held_worktrees: HashSet<PathBuf>,
}

impl GitRuns {
    pub(super) fn new(back: Sender<Msg>) -> GitRuns {
        GitRuns {
            info: HashMap::new(),
            jobs: spawn_git_workers(back),
            queue: GitQueue::default(),
            checkout_refs: CheckoutRefs::default(),
            drops: Drops::default(),
            kept: gitkept::GitKept::default(),
            dirty: false,
            checkouts: Vec::new(),
            gitdir_to_lane: HashMap::new(),
            default_branch: HashMap::new(),
            lane_base: HashMap::new(),
            lane_checkout: HashMap::new(),
            held_worktrees: HashSet::new(),
        }
    }
}

/// What branch a worktree currently has checked out, kept fresh from `LaneSeed`, `HEAD` watcher
/// events (`repos::read_head_branch`), and `git::status` (`git::last_branch`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum BranchState {
    /// Checked out on a named local branch (without `refs/heads/`).
    Named(String),
    /// Detached HEAD.
    Detached,
    /// Branch not yet known (e.g. reftable stub before first `git::status`).
    Unknown,
}

/// One moved non-default remote ref resolved to its current OID (or `None` when deleted).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct MovedRemote {
    pub(super) remote: String,
    pub(super) branch: String,
    pub(super) full: String,
    pub(super) short: String,
    pub(super) oid: Option<String>,
}

/// A resolved ref change ready to route to affected worktrees (from either loose FSEvents or a
/// `list_checkout_refs` snapshot diff).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum ResolvedRef {
    LocalBranch { branch: String, oid: Option<String> },
    DefaultBranch { oid: Option<String> },
    DefaultHead,
    RemoteBranch(MovedRemote),
    Shallow,
}

/// Coalesced checkout-level git work queued for one checkout (`CheckoutRefs`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct CheckoutAsk {
    /// Run `list_checkout_refs` and diff against the last snapshot (`packed-refs`, `reftable`,
    /// folded `refs/`).
    pub(super) snapshot_diff: bool,
    /// Capture an initial `list_checkout_refs` snapshot without refreshing worktrees (startup on
    /// a reftable repo).
    pub(super) seed_snapshot: bool,
    /// Run `refresh_default_branch` to update unaffected worktrees in place and refresh only
    /// merged/overlapping ones.
    pub(super) default_branch: bool,
    /// Newly updated non-default remote ref OIDs to match against unpushed worktree branches.
    pub(super) remote_oids: BTreeSet<String>,
}

impl CheckoutAsk {
    pub(super) fn is_empty(&self) -> bool {
        !self.snapshot_diff && !self.seed_snapshot && !self.default_branch && self.remote_oids.is_empty()
    }

    fn merge(&mut self, other: CheckoutAsk) {
        self.snapshot_diff |= other.snapshot_diff;
        self.seed_snapshot |= other.seed_snapshot;
        self.default_branch |= other.default_branch;
        self.remote_oids.extend(other.remote_oids);
    }

    fn take_next(&mut self) -> Option<NextCheckoutStep> {
        if self.snapshot_diff {
            self.snapshot_diff = false;
            self.seed_snapshot = false;
            return Some(NextCheckoutStep::Snapshot { seed_only: false });
        }
        if self.seed_snapshot {
            self.seed_snapshot = false;
            return Some(NextCheckoutStep::Snapshot { seed_only: true });
        }
        if self.default_branch {
            self.default_branch = false;
            return Some(NextCheckoutStep::DefaultBranch);
        }
        if !self.remote_oids.is_empty() {
            return Some(NextCheckoutStep::RemoteMatch(std::mem::take(&mut self.remote_oids).into_iter().collect()));
        }
        None
    }
}

enum NextCheckoutStep {
    Snapshot { seed_only: bool },
    DefaultBranch,
    RemoteMatch(Vec<String>),
}

/// Per-checkout ref state and serialized checkout-level git job queue. Keeps each worktree's
/// current branch, the last seen ref OIDs (to suppress duplicate FSEvents deliveries), optional
/// ref snapshots (for `packed-refs`, `reftable`, and folded `refs/` events), and at most one
/// in-flight checkout job per checkout.
#[derive(Default)]
pub(super) struct CheckoutRefs {
    lane_branch: HashMap<PathBuf, BranchState>,
    base_oid: HashMap<PathBuf, String>,
    seen_local: HashMap<PathBuf, HashMap<String, Option<String>>>,
    seen_remote: HashMap<PathBuf, HashMap<String, Option<String>>>,
    snapshots: HashMap<PathBuf, HashMap<String, String>>,
    inflight: HashSet<PathBuf>,
    pending: HashMap<PathBuf, CheckoutAsk>,
}

impl CheckoutRefs {
    /// Syncs ref state with a fresh repo scan. Returns reftable checkouts that do not yet have a
    /// baseline snapshot so the engine can seed them in the background.
    pub(super) fn on_repos(
        &mut self,
        checkouts: &[(String, Checkout)],
        seeds: &[LaneSeed],
        lane_checkout: &HashMap<PathBuf, PathBuf>,
        default_branch: &HashMap<PathBuf, Option<String>>,
    ) -> Vec<PathBuf> {
        let live_lanes: HashSet<&PathBuf> = seeds.iter().map(|s| &s.path).collect();
        self.lane_branch.retain(|p, _| live_lanes.contains(p));
        for s in seeds {
            if s.elsewhere || s.origin == Origin::Folder {
                continue;
            }
            self.lane_branch.entry(s.path.clone()).or_insert_with(|| match &s.branch {
                Some(b) => BranchState::Named(b.clone()),
                None => BranchState::Detached,
            });
        }
        let live_roots: HashSet<&PathBuf> = checkouts.iter().map(|(_, c)| &c.root).collect();
        self.base_oid.retain(|r, _| live_roots.contains(r));
        self.seen_local.retain(|r, _| live_roots.contains(r));
        self.seen_remote.retain(|r, _| live_roots.contains(r));
        self.snapshots.retain(|r, _| live_roots.contains(r));
        self.pending.retain(|r, _| live_roots.contains(r));

        let mut reftables = Vec::new();
        for (_, c) in checkouts {
            if !self.base_oid.contains_key(&c.root) {
                if let Some(base) = default_branch.get(&c.root).and_then(|b| b.as_deref()) {
                    if let Some(oid) = repos::read_ref_oid(&c.git_dir, &full_base_ref(base)) {
                        self.base_oid.insert(c.root.clone(), oid);
                    }
                }
            }
            if let Some(snap) = self.snapshots.get_mut(&c.root) {
                for s in seeds {
                    if lane_checkout.get(&s.path) == Some(&c.root) {
                        if let (Some(b), Some(h)) = (&s.branch, &s.head) {
                            snap.entry(format!("refs/heads/{b}")).or_insert_with(|| h.clone());
                        }
                    }
                }
            } else if c.git_dir.join("reftable/tables.list").exists() {
                reftables.push(c.root.clone());
            }
        }
        reftables
    }

    pub(super) fn update_head(&mut self, lane: &Path, git_dir: &Path) {
        let state = match repos::read_head_branch(git_dir) {
            Some(Some(b)) => BranchState::Named(b),
            Some(None) => BranchState::Detached,
            None => BranchState::Unknown,
        };
        self.lane_branch.insert(lane.to_path_buf(), state);
    }

    pub(super) fn set_branch(&mut self, lane: &Path, branch: Option<String>) {
        let state = match branch {
            Some(b) => BranchState::Named(b),
            None => BranchState::Detached,
        };
        self.lane_branch.insert(lane.to_path_buf(), state);
    }

    pub(super) fn branch_of(&self, lane: &Path) -> &BranchState {
        self.lane_branch.get(lane).unwrap_or(&BranchState::Unknown)
    }

    pub(super) fn base_oid(&self, root: &Path) -> Option<&str> {
        self.base_oid.get(root).map(String::as_str)
    }

    pub(super) fn clear_base(&mut self, root: &Path) {
        self.base_oid.remove(root);
    }

    pub(super) fn set_base_oid(&mut self, root: &Path, base: &str, oid: String) {
        self.note_in_snapshot(root, &full_base_ref(base), Some(&oid));
        self.base_oid.insert(root.to_path_buf(), oid);
    }

    fn note_in_snapshot(&mut self, root: &Path, full_ref: &str, oid: Option<&str>) {
        if let Some(snap) = self.snapshots.get_mut(root) {
            match oid {
                Some(o) => {
                    snap.insert(full_ref.to_string(), o.to_string());
                }
                None => {
                    snap.remove(full_ref);
                }
            }
        }
    }

    /// Returns `true` if `branch`'s OID is new or unseen since the last loose event, updating
    /// dedup state and any cached snapshot.
    pub(super) fn record_local(&mut self, root: &Path, branch: &str, oid: Option<String>) -> bool {
        let entry = self.seen_local.entry(root.to_path_buf()).or_default();
        if entry.get(branch) == Some(&oid) {
            return false;
        }
        entry.insert(branch.to_string(), oid.clone());
        self.note_in_snapshot(root, &format!("refs/heads/{branch}"), oid.as_deref());
        true
    }

    /// Returns `true` if `full_ref`'s OID is new or unseen since the last loose event, updating
    /// dedup state and any cached snapshot.
    pub(super) fn record_remote(&mut self, root: &Path, full_ref: &str, oid: Option<String>) -> bool {
        let entry = self.seen_remote.entry(root.to_path_buf()).or_default();
        if entry.get(full_ref) == Some(&oid) {
            return false;
        }
        entry.insert(full_ref.to_string(), oid.clone());
        self.note_in_snapshot(root, full_ref, oid.as_deref());
        true
    }

    fn sync_seen_from_snapshot(&mut self, root: &Path, snap: &HashMap<String, String>) {
        let mut locals = HashMap::new();
        let mut remotes = HashMap::new();
        for (k, v) in snap {
            if let Some(b) = k.strip_prefix("refs/heads/") {
                locals.insert(b.to_string(), Some(v.clone()));
            } else if k.starts_with("refs/remotes/") && !v.starts_with("symref:") {
                remotes.insert(k.clone(), Some(v.clone()));
            }
        }
        self.seen_local.insert(root.to_path_buf(), locals);
        self.seen_remote.insert(root.to_path_buf(), remotes);
    }

    fn enqueue(&mut self, root: PathBuf, ask: CheckoutAsk) {
        if !ask.is_empty() {
            self.pending.entry(root).or_default().merge(ask);
        }
    }

    fn take_next(&mut self, root: &Path) -> Option<NextCheckoutStep> {
        let ask = self.pending.get_mut(root)?;
        let step = ask.take_next();
        if ask.is_empty() {
            self.pending.remove(root);
        }
        step
    }
}

pub(super) fn full_base_ref(base: &str) -> String {
    if base.starts_with("refs/") {
        base.to_string()
    } else if base.contains('/') {
        format!("refs/remotes/{base}")
    } else {
        format!("refs/heads/{base}")
    }
}

/// Whether `upstream` (as git prints `# branch.upstream`, e.g. `origin/feat` or local `main` or
/// local `feat/base`) names a remote-tracking ref of one of `remotes`.
pub(super) fn is_remote_ref(upstream: &str, remotes: &[String]) -> bool {
    remotes.iter().any(|r| upstream.strip_prefix(r.as_str()).is_some_and(|rest| rest.starts_with('/')))
}

impl GitRuns {
    /// Asks for git in a worktree. Runs at once when it's been quiet, otherwise once the
    /// current run ends or the spacing allows, whichever is later.
    pub(super) fn queue_git(&mut self, path: PathBuf) {
        if self.held_worktrees.contains(&path) {
            return;
        }
        if let Verdict::Run = self.queue.request(path.clone(), Instant::now()) {
            self.send_git(path);
        }
    }

    pub(super) fn send_git(&mut self, path: PathBuf) {
        self.drops.on_run(&path);
        let base = self.base_for(&path);
        // With no worker left to take it, nothing is running there.
        if let Err(unsent) = self.jobs.send(GitJob::Lane(path, base)) {
            if let GitJob::Lane(path, _) = unsent.0 {
                self.queue.done(&path, Instant::now());
            }
        }
    }

    /// Git in every worktree.
    pub(super) fn queue_git_all(&mut self, seeds: &[LaneSeed], published: &RwLock<Published>) {
        for p in self.git_targets_by_activity(seeds, published) {
            self.queue_git(p);
        }
    }

    pub(super) fn git_targets(&self, seeds: &[LaneSeed]) -> Vec<PathBuf> {
        seeds.iter().filter(|s| !s.elsewhere && s.origin != Origin::Folder && !self.held_worktrees.contains(&s.path)).map(|s| s.path.clone()).collect()
    }

    /// Every worktree, the ones with the latest activity first: with many worktrees and a busy
    /// Mac the first results take a while, and those are the ones on screen.
    pub(super) fn git_targets_by_activity(&self, seeds: &[LaneSeed], published: &RwLock<Published>) -> Vec<PathBuf> {
        let activity: HashMap<String, (bool, i64)> = published
            .read()
            .map(|p| p.board.lanes.iter().map(|l| (l.id.clone(), (l.sessions.iter().any(|s| s.live), l.sessions.iter().map(|s| s.last_activity).max().unwrap_or(0)))).collect())
            .unwrap_or_default();
        let mut targets = self.git_targets(seeds);
        targets.sort_by_key(|p| std::cmp::Reverse(activity.get(&p.to_string_lossy().to_string()).copied().unwrap_or((false, 0))));
        targets
    }

    pub(super) fn base_for(&self, path: &Path) -> Option<String> {
        self.lane_base.get(path).cloned().flatten()
    }

    /// Takes in git's word on a worktree, and runs git there again where something waited on the
    /// run. Whether it said anything new.
    fn on_git(&mut self, seeds: &[LaneSeed], path: PathBuf, info: Option<GitInfo>) -> bool {
        let mut changed = false;
        // A run that fell over leaves what was known of the worktree as it is, and one that found
        // it as it was changes nothing to publish: most runs, after a fetch or a build.
        if let Some(info) = info.filter(|_| seeds.iter().any(|s| s.path == path)) {
            if let Some(branch) = git::last_branch(&path) {
                self.checkout_refs.set_branch(&path, branch);
            }
            if self.info.get(&path) != Some(&info) {
                self.info.insert(path.clone(), info);
                self.dirty = true;
                changed = true;
            }
        }
        if self.queue.done(&path, Instant::now()) {
            self.queue_git(path);
        }
        changed
    }

    /// All non-held worktree paths belonging to checkout `root`.
    pub(super) fn checkout_worktrees(&self, seeds: &[LaneSeed], root: &Path) -> Vec<PathBuf> {
        seeds
            .iter()
            .filter(|s| self.lane_checkout.get(&s.path).map(PathBuf::as_path) == Some(root) && !self.held_worktrees.contains(&s.path))
            .map(|s| s.path.clone())
            .collect()
    }

    pub(super) fn queue_checkout_worktrees(&mut self, seeds: &[LaneSeed], root: &Path) {
        for wt in self.checkout_worktrees(seeds, root) {
            self.queue_git(wt);
        }
    }

    fn checkout_named_branches(&self, seeds: &[LaneSeed], root: &Path) -> Vec<String> {
        let mut out: Vec<String> = self
            .checkout_worktrees(seeds, root)
            .into_iter()
            .filter_map(|wt| match self.checkout_refs.branch_of(&wt) {
                BranchState::Named(b) => Some(b.clone()),
                _ => None,
            })
            .collect();
        out.sort();
        out.dedup();
        out
    }

    /// Checked-out branches plus any local branch tracked as an upstream by a worktree of `root`.
    fn checkout_watched_branches(&self, seeds: &[LaneSeed], root: &Path) -> Vec<String> {
        let remotes = self.checkout_remotes(root);
        let mut out = self.checkout_named_branches(seeds, root);
        for wt in self.checkout_worktrees(seeds, root) {
            if let Some(u) = self.info.get(&wt).and_then(|g| g.upstream.as_deref()) {
                if !is_remote_ref(u, &remotes) {
                    out.push(u.to_string());
                }
            }
        }
        out.sort();
        out.dedup();
        out
    }

    fn checkout_git_dir(&self, root: &Path) -> Option<PathBuf> {
        self.checkouts.iter().find(|(_, c)| c.root == root).map(|(_, c)| c.git_dir.clone())
    }

    fn worktree_git_dir(&self, root: &Path, wt: &Path) -> Option<PathBuf> {
        if wt == root {
            return self.checkout_git_dir(root);
        }
        self.gitdir_to_lane.iter().find(|(_, lane)| lane.as_path() == wt).map(|(admin, _)| admin.clone())
    }

    fn has_detached_at_base(&self, seeds: &[LaneSeed], root: &Path) -> bool {
        self.checkout_worktrees(seeds, root).into_iter().any(|wt| {
            matches!(self.checkout_refs.branch_of(&wt), BranchState::Detached)
                && self.info.get(&wt).is_some_and(|g| g.base_ahead == Some(0))
        })
    }

    fn checkout_remotes(&self, root: &Path) -> Vec<String> {
        self.checkouts.iter().find(|(_, c)| c.root == root).map(|(_, c)| c.remotes.clone()).unwrap_or_default()
    }

    /// Named branches of worktrees in `root` that currently hold unpushed commits not already
    /// cleared by `base` or their own remote upstream.
    fn checkout_unpushed_candidates(&self, seeds: &[LaneSeed], root: &Path) -> Vec<String> {
        let mut out = Vec::new();
        for wt in self.checkout_worktrees(seeds, root) {
            let BranchState::Named(b) = self.checkout_refs.branch_of(&wt) else { continue };
            let Some(g) = self.info.get(&wt) else { continue };
            if g.base_ahead != Some(0) && g.unpushed.is_none_or(|n| n > 0) {
                out.push(b.clone());
            }
        }
        out.sort();
        out.dedup();
        out
    }

    /// Queues checkout-level git work for `root`, coalescing while another checkout job is out.
    pub(super) fn request_checkout_git(&mut self, seeds: &[LaneSeed], root: PathBuf, ask: CheckoutAsk) {
        if ask.is_empty() {
            return;
        }
        self.checkout_refs.enqueue(root.clone(), ask);
        self.dispatch_checkout_git(seeds, root);
    }

    fn dispatch_checkout_git(&mut self, seeds: &[LaneSeed], root: PathBuf) {
        if self.checkout_refs.inflight.contains(&root) {
            return;
        }
        while let Some(step) = self.checkout_refs.take_next(&root) {
            let job = match step {
                NextCheckoutStep::Snapshot { seed_only } => CheckoutJob::Snapshot { root: root.clone(), branches: self.checkout_watched_branches(seeds, &root), seed_only },
                NextCheckoutStep::DefaultBranch => {
                    let Some(base) = self.default_branch.get(&root).cloned().flatten() else {
                        self.queue_checkout_worktrees(seeds, &root);
                        continue;
                    };
                    let prior_base_oid = self.checkout_refs.base_oid(&root).map(str::to_string);
                    let want_delta = self.has_detached_at_base(seeds, &root);
                    CheckoutJob::DefaultBranch { root: root.clone(), base, prior_base_oid, branches: self.checkout_named_branches(seeds, &root), want_delta }
                }
                NextCheckoutStep::RemoteMatch(remote_oids) => {
                    let candidates = self.checkout_unpushed_candidates(seeds, &root);
                    if candidates.is_empty() {
                        continue;
                    }
                    let base = self.default_branch.get(&root).cloned().flatten();
                    CheckoutJob::RemoteMatch { root: root.clone(), base, remote_oids, candidates }
                }
            };
            self.checkout_refs.inflight.insert(root.clone());
            if self.jobs.send(GitJob::Checkout(job)).is_err() {
                self.checkout_refs.inflight.remove(&root);
            }
            return;
        }
    }

    /// Takes in what a move of the default branch came to. Whether any worktree's numbers changed
    /// in place.
    fn apply_base_refresh(&mut self, seeds: &[LaneSeed], root: &Path, base: &str, outcome: git::BaseRefreshOutcome) -> bool {
        let mut changed = false;
        match outcome {
            git::BaseRefreshOutcome::Unchanged => {}
            git::BaseRefreshOutcome::Fallback => {
                self.checkout_refs.clear_base(root);
                self.queue_checkout_worktrees(seeds, root);
            }
            git::BaseRefreshOutcome::Resolved { base_oid, fast_forward_changed, fast_forward_delta, branches } => {
                self.checkout_refs.set_base_oid(root, base, base_oid);
                let (mut patched, mut queued) = (0usize, 0usize);
                for wt in self.checkout_worktrees(seeds, root) {
                    if self.try_patch_worktree_for_base(root, &wt, base, fast_forward_changed.as_ref(), fast_forward_delta, &branches, &mut changed) {
                        patched += 1;
                    } else {
                        self.queue_git(wt);
                        queued += 1;
                    }
                }
                if perf::enabled() {
                    perf::log(&format!("git base refresh ({}): patched {patched}, queued {queued}", root.display()));
                }
            }
        }
        changed
    }

    /// Patches `self.info[wt]` in place after a fast-forward move of `base` when every other field
    /// (`base_ahead`, `added`, `removed`, `unpushed`, `upstream`) is provably unchanged. Returns
    /// `false` whenever `wt` must run `git::status` instead, and says in `any_changed` when what's
    /// shown of it changed.
    fn try_patch_worktree_for_base(
        &mut self,
        root: &Path,
        wt: &Path,
        base: &str,
        fast_forward_changed: Option<&HashSet<String>>,
        fast_forward_delta: Option<u32>,
        branches: &HashMap<String, (String, u32, u32)>,
        any_changed: &mut bool,
    ) -> bool {
        let Some(changed_files) = fast_forward_changed else { return false };
        if self.queue.is_running(&wt.to_path_buf()) {
            return false;
        }
        let branch = match self.checkout_refs.branch_of(wt) {
            BranchState::Named(b) => b,
            BranchState::Detached => return self.try_patch_detached_for_base(root, wt, base, fast_forward_delta, changed_files, any_changed),
            BranchState::Unknown => return false,
        };
        let Some((head_now, new_ahead, new_behind)) = branches.get(branch) else { return false };
        let Some(last_head) = git::last_head(wt) else { return false };
        if &last_head != head_now {
            return false;
        }
        let Some(g) = self.info.get(wt) else { return false };
        if g.base.as_deref() != Some(base) || g.base_ahead != Some(*new_ahead) {
            return false;
        }
        let unpushed_ok = if *new_ahead == 0 {
            g.unpushed == Some(0)
        } else {
            match git::last_unpushed_origin(wt, head_now, Some(base)) {
                Some(git::UnpushedOrigin::OnRemote) => true,
                Some(git::UnpushedOrigin::Local { watch_files: None, .. }) => true,
                Some(git::UnpushedOrigin::Local { landed: true, watch_files: Some(own) }) => own.is_disjoint(changed_files),
                // For an unlanded branch, `landed` stays false as long as at least one file in
                // `unlanded` was not touched by this fast-forward; `patch_base_counts` shrinks
                // `unlanded` by `changed_files` to preserve that invariant across future moves.
                Some(git::UnpushedOrigin::Local { landed: false, watch_files: Some(unlanded) }) => unlanded.iter().any(|f| !changed_files.contains(f)),
                None => false,
            }
        };
        if !unpushed_ok {
            return false;
        }
        let g = self.info.get_mut(wt).expect("checked above");
        let mut changed = false;
        if g.base_behind != Some(*new_behind) {
            g.base_behind = Some(*new_behind);
            changed = true;
        }
        if g.upstream.as_deref() == Some(base) && (g.ahead != *new_ahead || g.behind != *new_behind) {
            g.ahead = *new_ahead;
            g.behind = *new_behind;
            changed = true;
        }
        git::patch_base_counts(wt, head_now, base, *new_ahead, *new_behind, changed_files);
        if changed {
            self.dirty = true;
            *any_changed = true;
        }
        true
    }

    /// Detached HEADs that are already ancestors of `base` (`base_ahead == 0`) stay at
    /// `base_ahead == 0` when `base` fast-forwards by `delta` commits: `anc(B_new) \ anc(HEAD)`
    /// is the disjoint union `(anc(B_new) \ anc(B_old)) ⊔ (anc(B_old) \ anc(HEAD))`.
    fn try_patch_detached_for_base(&mut self, root: &Path, wt: &Path, base: &str, fast_forward_delta: Option<u32>, changed_files: &HashSet<String>, any_changed: &mut bool) -> bool {
        let Some(delta) = fast_forward_delta else { return false };
        let Some(wt_git_dir) = self.worktree_git_dir(root, wt) else { return false };
        let Some(head_now) = repos::read_detached_head_oid(&wt_git_dir) else { return false };
        if git::last_head(wt).as_deref() != Some(head_now.as_str()) {
            return false;
        }
        let Some(g) = self.info.get_mut(wt) else { return false };
        if g.base.as_deref() != Some(base) || g.base_ahead != Some(0) || g.unpushed != Some(0) {
            return false;
        }
        let Some(old_behind) = g.base_behind else { return false };
        let new_behind = old_behind.saturating_add(delta);
        if g.base_behind != Some(new_behind) {
            g.base_behind = Some(new_behind);
            self.dirty = true;
            *any_changed = true;
        }
        git::patch_base_counts(wt, &head_now, base, 0, new_behind, changed_files);
        true
    }

    fn apply_remote_match(&mut self, seeds: &[LaneSeed], root: &Path, matched: Option<HashSet<String>>, candidates: &[String]) {
        let targets: HashSet<&str> = match &matched {
            Some(m) => m.iter().map(String::as_str).collect(),
            None => candidates.iter().map(String::as_str).collect(),
        };
        if targets.is_empty() {
            return;
        }
        for wt in self.checkout_worktrees(seeds, root) {
            if let BranchState::Named(b) = self.checkout_refs.branch_of(&wt) {
                if targets.contains(b.as_str()) {
                    self.queue_git(wt);
                }
            }
        }
    }

    fn apply_local_branch_move(&self, seeds: &[LaneSeed], root: &Path, branch: &str, oid: Option<&str>, lanes: &mut BTreeSet<PathBuf>) {
        for wt in self.checkout_worktrees(seeds, root) {
            let state = self.checkout_refs.branch_of(&wt);
            let tracks_local = self.info.get(&wt).and_then(|g| g.upstream.as_deref()) == Some(branch);
            let is_base = self.base_for(&wt).as_deref() == Some(branch);
            if tracks_local || is_base {
                lanes.insert(wt);
                continue;
            }
            match state {
                BranchState::Unknown => {
                    lanes.insert(wt);
                }
                BranchState::Named(b) if b == branch => {
                    let already_read = oid.is_some() && git::last_head(&wt).as_deref() == oid && !self.queue.is_running(&wt);
                    if !already_read {
                        lanes.insert(wt);
                    }
                }
                _ => {}
            }
        }
    }

    fn apply_remote_branch_moves(&self, seeds: &[LaneSeed], root: &Path, moved: &[MovedRemote], lanes: &mut BTreeSet<PathBuf>) -> Vec<String> {
        let remotes = self.checkout_remotes(root);
        let git_dir = self.checkout_git_dir(root);
        let moved_shorts: HashSet<&str> = moved.iter().map(|r| r.short.as_str()).collect();
        let moved_branches: HashSet<&str> = moved.iter().map(|r| r.branch.as_str()).collect();
        let updated_oids: Vec<String> = moved.iter().filter_map(|r| r.oid.clone()).collect();
        let mut need_remote_match = false;

        for wt in self.checkout_worktrees(seeds, root) {
            let state = self.checkout_refs.branch_of(&wt);
            let Some(g) = self.info.get(&wt) else {
                lanes.insert(wt);
                continue;
            };
            // Group A: unknown branch, direct upstream match, or matching branch name.
            let direct = matches!(state, BranchState::Unknown)
                || g.upstream.as_deref().is_some_and(|u| moved_shorts.contains(u))
                || matches!(state, BranchState::Named(b) if moved_branches.contains(b.as_str()));
            if direct {
                lanes.insert(wt);
                continue;
            }
            // Group B: HEAD is on base, synced with its own live (not pruned/gone) unaffected
            // remote upstream, holds its HEAD on an unaffected same-named remote branch
            // (`git push origin HEAD` without `-u`), or already cleared by `landed(base)` — none
            // of these depend on `moved`. When an upstream is gone, git prints `# branch.upstream`
            // without `# branch.ab` (`ahead == 0`), so `git::upstream_present` gates both shortcuts.
            let live_remote_upstream = git::upstream_present(&wt) && g.upstream.as_deref().is_some_and(|u| is_remote_ref(u, &remotes));
            let same_named_remote = g.unpushed == Some(0)
                && matches!(state, BranchState::Named(b) if same_named_remote_holds_head(git_dir.as_deref(), &remotes, b, &wt));
            let landed = git::last_head(&wt)
                .and_then(|h| git::last_unpushed_origin(&wt, &h, g.base.as_deref()))
                .is_some_and(|o| matches!(o, git::UnpushedOrigin::Local { landed: true, .. }));
            if g.base_ahead == Some(0) || (live_remote_upstream && g.ahead == 0) || same_named_remote || landed {
                continue;
            }
            // Group C: has commits ahead of base not synced on its own upstream. If every commit
            // outside `{base, own live remote upstream}` is already counted as unpushed, deleting
            // a remote ref cannot change `unpushed`, and an update can only matter if a moved ref
            // shares one of those commits (checked in one checkout-level pass).
            let all_unpushed = (g.unpushed.is_some() && g.unpushed == g.base_ahead) || (live_remote_upstream && g.unpushed == Some(g.ahead));
            if !all_unpushed {
                lanes.insert(wt);
            } else if !updated_oids.is_empty() {
                if matches!(state, BranchState::Named(_)) {
                    need_remote_match = true;
                } else {
                    lanes.insert(wt);
                }
            }
        }
        if need_remote_match { updated_oids } else { Vec::new() }
    }
}

/// What takes more of the engine than git's own: each worktree's HEAD for the board, and what moved
/// refs mean for the repos' team files and the repo scan.
impl Engine {
    /// Each worktree's HEAD as git last read it (`git::last_head`), else as the worktree listing
    /// had it: a commit moves HEAD long before the listing is read again.
    pub(super) fn heads_now(&self) -> HashMap<PathBuf, String> {
        self.seeds.iter().filter_map(|s| Some((s.path.clone(), crate::git::last_head(&s.path).or_else(|| s.head.clone())?))).collect()
    }

    /// The worktrees as the listing had them, each with its HEAD as git last read it, for the
    /// board: a fork's PR is a worktree's while its head commit is the worktree's HEAD (board/prs.rs
    /// `holds_branch`), and an agent that commits and pushes to the fork by its address moves
    /// HEAD with no rescan. Borrowed while no HEAD has moved, as most of the time.
    pub(super) fn seeds_now(&self) -> std::borrow::Cow<'_, [LaneSeed]> {
        let moved = |s: &LaneSeed| crate::git::last_head(&s.path).filter(|h| s.head.as_ref() != Some(h));
        if !self.seeds.iter().any(|s| moved(s).is_some()) {
            return std::borrow::Cow::Borrowed(&self.seeds);
        }
        std::borrow::Cow::Owned(self.seeds.iter().map(|s| LaneSeed { head: moved(s).or_else(|| s.head.clone()), ..s.clone() }).collect())
    }

    pub(super) fn on_git(&mut self, path: PathBuf, info: Option<GitInfo>) {
        self.perf.git_jobs += 1;
        if self.git.on_git(&self.seeds, path, info) {
            self.asked(|| "git".into());
        }
    }

    pub(super) fn notify_team_files_moved(&mut self, root: &Path) {
        if let Some((owner, name)) = self.git.checkouts.iter().find(|(_, c)| c.root == root).and_then(|(_, c)| c.github.clone()) {
            self.team_files.on_refs_moved(&format!("{owner}/{name}"));
        }
    }

    /// Whether `branch` on `origin` is read for team settings in `root` (open PR base branch).
    fn is_team_file_branch(&self, root: &Path, branch: &str) -> bool {
        let Some((owner, name)) = self.git.checkouts.iter().find(|(_, c)| c.root == root).and_then(|(_, c)| c.github.as_ref()) else {
            return false;
        };
        let slug = format!("{owner}/{name}");
        self.github
            .prs()
            .iter()
            .chain(self.github.requested())
            .filter(|(s, _)| s.eq_ignore_ascii_case(&slug))
            .flat_map(|(_, prs)| prs.iter())
            .any(|p| p.state.is_open() && p.base_ref.as_deref() == Some(branch))
    }

    /// Handles the completion of a checkout-level git job (`Msg::CheckoutGitDone`).
    pub(super) fn on_checkout_git(&mut self, root: PathBuf, result: Option<CheckoutResult>) {
        self.git.checkout_refs.inflight.remove(&root);
        match result.map(|r| r.0) {
            None => {
                // Job panicked: fall back conservatively so no worktree is left stale.
                self.git.checkout_refs.clear_base(&root);
                self.git.queue_checkout_worktrees(&self.seeds, &root);
            }
            Some(CheckoutOutcome::Snapshot { refs: None, seed_only }) => {
                if !seed_only {
                    self.notify_team_files_moved(&root);
                    self.git.queue_checkout_worktrees(&self.seeds, &root);
                }
            }
            Some(CheckoutOutcome::Snapshot { refs: Some(new_snap), seed_only }) => {
                self.apply_snapshot_diff(&root, new_snap, seed_only);
            }
            Some(CheckoutOutcome::DefaultBranch { base, outcome }) => {
                if self.git.apply_base_refresh(&self.seeds, &root, &base, outcome) {
                    self.asked(|| "git base".into());
                }
            }
            Some(CheckoutOutcome::RemoteMatch { matched, candidates }) => {
                self.git.apply_remote_match(&self.seeds, &root, matched, &candidates);
            }
        }
        self.git.dispatch_checkout_git(&self.seeds, root);
    }

    fn apply_snapshot_diff(&mut self, root: &Path, new_snap: HashMap<String, String>, seed_only: bool) {
        let default_branch = self.git.default_branch.get(root).cloned().flatten();
        let old_snap = self.git.checkout_refs.snapshots.insert(root.to_path_buf(), new_snap.clone());
        if seed_only {
            if let Some(base) = default_branch.as_deref() {
                if self.git.checkout_refs.base_oid(root).is_none() {
                    if let Some(oid) = new_snap.get(&full_base_ref(base)).filter(|v| !v.starts_with("symref:")) {
                        self.git.checkout_refs.base_oid.insert(root.to_path_buf(), oid.clone());
                    }
                }
            }
            self.git.checkout_refs.sync_seen_from_snapshot(root, &new_snap);
            return;
        }
        let Some(old) = old_snap else {
            // First snapshot for this checkout: we don't know what refs held before, so refresh
            // conservatively once while caching the baseline for all future packs/reftable writes.
            if let Some(base) = default_branch.as_deref() {
                if let Some(oid) = new_snap.get(&full_base_ref(base)).filter(|v| !v.starts_with("symref:")) {
                    self.git.checkout_refs.base_oid.insert(root.to_path_buf(), oid.clone());
                }
            }
            self.git.checkout_refs.sync_seen_from_snapshot(root, &new_snap);
            self.notify_team_files_moved(root);
            self.git.queue_checkout_worktrees(&self.seeds, root);
            return;
        };
        let watched: HashSet<String> = self.git.checkout_watched_branches(&self.seeds, root).into_iter().collect();
        let resolved = diff_ref_snapshots(&old, &new_snap, default_branch.as_deref(), &watched);
        self.git.checkout_refs.sync_seen_from_snapshot(root, &new_snap);
        if resolved.is_empty() {
            return;
        }
        let mut lanes = BTreeSet::new();
        let mut reload_repos = false;
        let mut reload_git_all = false;
        let ask = self.apply_resolved_refs(root, resolved, &mut lanes, &mut reload_repos, &mut reload_git_all);
        if reload_repos {
            self.rescan_repos_with(AfterScan { git_all: reload_git_all, ..AfterScan::default() });
        }
        for l in lanes {
            self.git.queue_git(l);
        }
        self.git.checkout_refs.enqueue(root.to_path_buf(), ask);
    }

    /// Routes resolved ref changes for one checkout to only the worktrees that can be affected,
    /// returning any checkout-level git work (`DefaultBranch`, `RemoteMatch`) to run off-thread.
    pub(super) fn apply_resolved_refs(&mut self, root: &Path, resolved: Vec<ResolvedRef>, lanes: &mut BTreeSet<PathBuf>, reload_repos: &mut bool, reload_git_all: &mut bool) -> CheckoutAsk {
        let mut ask = CheckoutAsk::default();
        let mut moved_remotes = Vec::new();
        let mut default_moved = false;
        for change in resolved {
            match change {
                ResolvedRef::Shallow => {
                    self.notify_team_files_moved(root);
                    lanes.extend(self.git.checkout_worktrees(&self.seeds, root));
                    return CheckoutAsk::default();
                }
                ResolvedRef::DefaultHead => {
                    // Clear the cached default branch and let the rescan recompute `lane_base`
                    // before queueing git in existing worktrees (`AfterScan::git_all`).
                    self.git.default_branch.remove(root);
                    self.git.checkout_refs.clear_base(root);
                    *reload_repos = true;
                    *reload_git_all = true;
                    self.notify_team_files_moved(root);
                    return CheckoutAsk::default();
                }
                ResolvedRef::DefaultBranch { oid } => {
                    if oid.is_some() && self.git.checkout_refs.base_oid(root) == oid.as_deref() {
                        continue;
                    }
                    default_moved = true;
                }
                ResolvedRef::LocalBranch { branch, oid } => {
                    self.git.apply_local_branch_move(&self.seeds, root, &branch, oid.as_deref(), lanes);
                }
                ResolvedRef::RemoteBranch(r) => moved_remotes.push(r),
            }
        }
        if default_moved {
            self.notify_team_files_moved(root);
            ask.default_branch = true;
        }
        if !moved_remotes.is_empty() {
            if moved_remotes.iter().any(|r| r.remote == "origin" && self.is_team_file_branch(root, &r.branch)) {
                self.notify_team_files_moved(root);
            }
            ask.remote_oids.extend(self.git.apply_remote_branch_moves(&self.seeds, root, &moved_remotes, lanes));
        }
        ask
    }
}

/// Whether any remote's `<remote>/<branch>` ref still points to `wt`'s exact HEAD commit
/// (covering branches pushed with `git push origin HEAD` without setting an upstream). Only
/// called after Group A has already confirmed `branch` is not among the moved remote refs.
fn same_named_remote_holds_head(git_dir: Option<&Path>, remotes: &[String], branch: &str, wt: &Path) -> bool {
    let Some(git_dir) = git_dir else { return false };
    let Some(head) = git::last_head(wt) else { return false };
    remotes.iter().any(|r| repos::read_ref_oid(git_dir, &format!("refs/remotes/{r}/{branch}")).as_deref() == Some(head.as_str()))
}

fn diff_ref_snapshots(old: &HashMap<String, String>, new: &HashMap<String, String>, default_branch: Option<&str>, watched_locals: &HashSet<String>) -> Vec<ResolvedRef> {
    let mut out = Vec::new();
    for (k, v) in new {
        if old.get(k) != Some(v) {
            if let Some(r) = classify_snapshot_ref(k, Some(v.as_str()), default_branch, watched_locals) {
                out.push(r);
            }
        }
    }
    for k in old.keys() {
        if !new.contains_key(k) {
            if let Some(r) = classify_snapshot_ref(k, None, default_branch, watched_locals) {
                out.push(r);
            }
        }
    }
    out
}

fn classify_snapshot_ref(full: &str, val: Option<&str>, default_branch: Option<&str>, watched_locals: &HashSet<String>) -> Option<ResolvedRef> {
    if full == "refs/remotes/origin/HEAD" {
        return Some(ResolvedRef::DefaultHead);
    }
    if let Some(rest) = full.strip_prefix("refs/remotes/") {
        let (remote, branch) = rest.split_once('/')?;
        if branch == "HEAD" {
            return None;
        }
        let oid = val.filter(|v| !v.starts_with("symref:")).map(str::to_string);
        if default_branch == Some(rest) {
            return Some(ResolvedRef::DefaultBranch { oid });
        }
        if default_branch.is_none() && remote == "origin" && matches!(branch, "main" | "master") {
            return Some(ResolvedRef::DefaultHead);
        }
        return Some(ResolvedRef::RemoteBranch(MovedRemote {
            remote: remote.to_string(),
            branch: branch.to_string(),
            full: full.to_string(),
            short: rest.to_string(),
            oid,
        }));
    }
    if let Some(branch) = full.strip_prefix("refs/heads/") {
        // Deleted local refs outside watched branches are simply branches no longer checked out.
        if val.is_none() && !watched_locals.contains(branch) {
            return None;
        }
        return Some(ResolvedRef::LocalBranch { branch: branch.to_string(), oid: val.map(str::to_string) });
    }
    None
}

/// Work for the git worker pool: either a per-worktree `git::status` or a checkout-level ref query.
pub(super) enum GitJob {
    Lane(PathBuf, Option<String>),
    Checkout(CheckoutJob),
}

pub(super) enum CheckoutJob {
    Snapshot { root: PathBuf, branches: Vec<String>, seed_only: bool },
    DefaultBranch { root: PathBuf, base: String, prior_base_oid: Option<String>, branches: Vec<String>, want_delta: bool },
    RemoteMatch { root: PathBuf, base: Option<String>, remote_oids: Vec<String>, candidates: Vec<String> },
}

impl CheckoutJob {
    fn root(&self) -> &PathBuf {
        match self {
            CheckoutJob::Snapshot { root, .. } | CheckoutJob::DefaultBranch { root, .. } | CheckoutJob::RemoteMatch { root, .. } => root,
        }
    }
}

pub(super) enum CheckoutOutcome {
    Snapshot { refs: Option<HashMap<String, String>>, seed_only: bool },
    DefaultBranch { base: String, outcome: git::BaseRefreshOutcome },
    RemoteMatch { matched: Option<HashSet<String>>, candidates: Vec<String> },
}

/// Opaque result carried by `Msg::CheckoutGitDone`.
pub struct CheckoutResult(pub(super) CheckoutOutcome);

pub(super) fn run_checkout_job(job: CheckoutJob) -> CheckoutResult {
    let t = Instant::now();
    let outcome = match job {
        CheckoutJob::Snapshot { root, branches, seed_only } => {
            let refs = git::list_checkout_refs(&root, &branches);
            if perf::enabled() {
                perf::log(&format!("git checkout snapshot {} ms ({} refs): {}", t.elapsed().as_millis(), refs.as_ref().map_or(0, HashMap::len), root.display()));
            }
            CheckoutOutcome::Snapshot { refs, seed_only }
        }
        CheckoutJob::DefaultBranch { root, base, prior_base_oid, branches, want_delta } => {
            let outcome = git::refresh_default_branch(&root, &base, prior_base_oid.as_deref(), &branches, want_delta);
            if perf::enabled() {
                perf::log(&format!("git checkout base {} ms ({} branches): {}", t.elapsed().as_millis(), branches.len(), root.display()));
            }
            CheckoutOutcome::DefaultBranch { base, outcome }
        }
        CheckoutJob::RemoteMatch { root, base, remote_oids, candidates } => {
            let matched = git::branches_sharing_unpushed(&root, base.as_deref(), &remote_oids, &candidates);
            if perf::enabled() {
                perf::log(&format!("git checkout remote-match {} ms ({} candidates): {}", t.elapsed().as_millis(), candidates.len(), root.display()));
            }
            CheckoutOutcome::RemoteMatch { matched, candidates }
        }
    };
    CheckoutResult(outcome)
}

fn spawn_git_workers(back: Sender<Msg>) -> Sender<GitJob> {
    let (jobs, rx) = channel::<GitJob>();
    let rx = Arc::new(Mutex::new(rx));
    for i in 0..GIT_WORKERS {
        let rx = rx.clone();
        let back = back.clone();
        let _ = std::thread::Builder::new().name(format!("codealong-git-{i}")).spawn(move || {
            crate::os::system::utility_thread();
            let status = |path: &Path, base: Option<&str>| {
                let t = Instant::now();
                let info = git::status(path, base);
                if perf::enabled() {
                    perf::log(&format!("git status {} ms: {}", t.elapsed().as_millis(), path.display()));
                }
                info
            };
            git_worker(&rx, status, run_checkout_job, |msg| back.send(msg).is_ok());
        });
    }
    jobs
}

/// One git worker: runs the jobs as they come, until there are no more to come or nobody to
/// answer. Every job is answered, with none when its run panicked, and the worker goes on to
/// the next: the engine counts a worktree (or checkout) as running until it hears, so one it
/// never heard of would get no git again, and a worker that died would take a quarter of the
/// git with it.
fn git_worker(
    jobs: &Mutex<Receiver<GitJob>>,
    run_lane: impl Fn(&Path, Option<&str>) -> GitInfo,
    run_checkout: impl Fn(CheckoutJob) -> CheckoutResult,
    answer: impl Fn(Msg) -> bool,
) {
    loop {
        let job = match jobs.lock() {
            Ok(r) => r.recv(),
            Err(_) => return,
        };
        let Ok(job) = job else { return };
        let msg = match job {
            GitJob::Lane(path, base) => {
                let info = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run_lane(&path, base.as_deref()))).ok();
                Msg::GitDone(path, info)
            }
            GitJob::Checkout(job) => {
                let root = job.root().clone();
                let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run_checkout(job))).ok();
                Msg::CheckoutGitDone(root, res)
            }
        };
        if !answer(msg) {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    /// A commit moves HEAD before the worktree listing is read again; the board has the HEAD git
    /// read since, so a fork's PR at that commit, pushed there by the fork's address, is the
    /// worktree's with no rescan.
    #[test]
    fn the_board_has_each_worktrees_head_as_git_last_read_it() {
        use super::*;
        let wt = crate::fixtures::scratch("seeds-now").join("app");
        std::fs::create_dir_all(&wt).unwrap();
        let git = |args: &[&str]| {
            let out = std::process::Command::new("git").args(["-c", "user.name=T", "-c", "user.email=t@example.com"]).args(args).current_dir(&wt).output().unwrap();
            assert!(out.status.success(), "git {args:?}");
            String::from_utf8(out.stdout).unwrap().trim().to_string()
        };
        git(&["init", "-q", "-b", "portal"]);
        std::fs::write(wt.join("a.txt"), "one\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-qm", "first"]);
        let listed = git(&["rev-parse", "HEAD"]);
        let (tx, _rx) = channel();
        let mut engine = Engine::new(Box::new(|_| {}), tx, Arc::default());
        let seed = LaneSeed { repo_slug: Some("sprucehq/spark".into()), head_owners: vec!["sprucehq".into()], branch: Some("portal".into()), head: Some(listed.clone()), default_branch: Some("main".into()), ..folder_seed(wt.clone(), "P", "spark", false) };
        engine.seeds = vec![seed];
        assert!(matches!(engine.seeds_now(), std::borrow::Cow::Borrowed(_)), "nothing read since the listing");

        std::fs::write(wt.join("a.txt"), "two\n").unwrap();
        git(&["commit", "-qam", "second"]);
        let now = git(&["rev-parse", "HEAD"]);
        crate::git::status(&wt, None);
        assert_eq!(engine.seeds_now()[0].head.as_deref(), Some(now.as_str()));
        assert_eq!(engine.seeds[0].head.as_deref(), Some(listed.as_str()), "the listing's is kept as it was");

        let fork = |head: &str| crate::github::PrRaw { head_owner: Some("ana".into()), head_oid: Some(head.into()), ..board::fixtures::pr(crate::model::PrState::Open, 0) };
        let prs = |head: &str| HashMap::from([("sprucehq/spark".to_string(), vec![fork(head)])]);
        assert!(board::find_pr(&engine.seeds_now()[0], &prs(&now), 0).is_some(), "the fork's PR at the commit made since");
        assert!(board::find_pr(&engine.seeds[0], &prs(&now), 0).is_none(), "which the listing's HEAD would miss");
    }

    /// A git run that finds a worktree as it was changes nothing to publish.
    #[test]
    fn git_that_finds_nothing_new_asks_for_no_publish() {
        use super::*;
        let (tx, _rx) = channel();
        let mut engine = Engine::new(Box::new(|_| {}), tx, Arc::default());
        let wt = PathBuf::from("/work/app");
        engine.seeds = vec![folder_seed(wt.clone(), "p", "app", false)];
        let info = GitInfo { ahead: 1, dirty: 2, ..GitInfo::default() };
        engine.on_git(wt.clone(), Some(info.clone()));
        assert!(engine.git.dirty, "the first word on it");
        engine.git.dirty = false;
        engine.on_git(wt.clone(), Some(info.clone()));
        assert!(!engine.git.dirty, "the same again");
        engine.on_git(wt.clone(), Some(GitInfo { dirty: 3, ..info }));
        assert!(engine.git.dirty, "a file changed");
        engine.git.dirty = false;
        engine.on_git(wt, None);
        assert!(!engine.git.dirty, "a run that fell over leaves it as it was");
    }

    /// Git isn't run in a worktree (or checkout) while a run there is out, so every run has to answer.
    #[test]
    fn a_git_run_that_falls_over_still_answers() {
        use super::*;
        let (jobs, rx) = channel::<GitJob>();
        let (answers, answered) = channel();
        for name in ["first", "bad", "next"] {
            jobs.send(GitJob::Lane(PathBuf::from(name), None)).unwrap();
        }
        jobs.send(GitJob::Checkout(CheckoutJob::Snapshot { root: PathBuf::from("bad-co"), branches: vec![], seed_only: false })).unwrap();
        drop(jobs);
        let run_lane = |path: &Path, _: Option<&str>| {
            if path == Path::new("bad") {
                // A panic, without the hook's lines on stderr.
                std::panic::resume_unwind(Box::new("git fell over"));
            }
            GitInfo::default()
        };
        let run_checkout = |job: CheckoutJob| {
            if job.root() == Path::new("bad-co") {
                std::panic::resume_unwind(Box::new("checkout git fell over"));
            }
            CheckoutResult(CheckoutOutcome::Snapshot { refs: None, seed_only: false })
        };
        // The worker returns once the jobs run out: it went on past the ones that fell over.
        git_worker(&Mutex::new(rx), run_lane, run_checkout, |msg| match msg {
            Msg::GitDone(p, i) => answers.send((p, i.is_some())).is_ok(),
            Msg::CheckoutGitDone(r, res) => answers.send((r, res.is_some())).is_ok(),
            _ => true,
        });
        let all: Vec<(PathBuf, bool)> = answered.try_iter().collect();
        assert_eq!(all, [("first".into(), true), ("bad".into(), false), ("next".into(), true), ("bad-co".into(), false)]);

        // The engine has the worktree's run as over either way, and keeps what it knew of it.
        let (tx, _rx) = channel();
        let mut engine = Engine::new(Box::new(|_| {}), tx, Arc::default());
        let wt = PathBuf::from("/x/wt");
        engine.seeds = vec![folder_seed(wt.clone(), "P", "repo", false)];
        assert_eq!(engine.git.queue.request(wt.clone(), Instant::now()), Verdict::Run);
        engine.on_git(wt.clone(), None);
        assert_eq!(engine.git.queue.running(), 0);
        assert!(!engine.git.info.contains_key(&wt) && !engine.git.dirty);
        engine.on_git(wt.clone(), Some(GitInfo::default()));
        assert!(engine.git.info.contains_key(&wt) && engine.git.dirty);

        // With no worker to take a job, nothing is left running either.
        let (gone, _) = channel::<GitJob>();
        engine.git.jobs = gone;
        engine.git.queue = GitQueue::default();
        engine.git.queue_git(wt.clone());
        assert_eq!(engine.git.queue.running(), 0);
    }
}
