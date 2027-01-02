//! The file watcher and what it brings: which folders are watched (`watch`), the paths that
//! never matter (`is_noise`), and a batch of changed paths sorted into what each calls for
//! (`apply_fs`): one of Codealong's own files read again, a harness's records handed to its
//! reader, git in the worktree a path is in (`classify_repo_path`, with what the batch has found
//! out so far in `FsBatch`), or the repos read again. And what's done when the watcher dropped
//! events (`on_dropped`).

use std::time::SystemTime;

use super::*;

/// What one batch from the file watcher has found out so far (`Engine::apply_fs`). A build or an
/// install writes thousands of files in a few folders, and each was compared with every lane and
/// matched against every folder above it in its worktree's gitignore: up to 20 s for 30,000
/// paths, with the engine hearing nothing else meanwhile (2026-10-12). Within a batch each
/// folder's lane and gitignore are looked at once, and each lane's folder.
struct FsBatch {
    seeds: board::SeedIndex,
    /// What's known of each folder paths were in.
    dirs: HashMap<PathBuf, Folder>,
    /// Whether each lane's folder is there, by seed.
    lanes_there: HashMap<usize, bool>,
    /// Whether each other folder looked for is there.
    present: HashMap<PathBuf, bool>,
    /// Whether a path is a directory on disk, cached for the batch.
    dir_flags: HashMap<PathBuf, bool>,
    /// The lanes git will run in for this batch.
    changed: HashSet<usize>,
}

#[derive(Clone, Copy)]
struct Folder {
    /// The lane of what's in it (`SeedIndex::holding`).
    lane: Option<usize>,
    /// Whether the lane's gitignore ignores it or a folder above it, once asked.
    ignored: Option<bool>,
}

impl FsBatch {
    fn new(seeds: &[LaneSeed]) -> FsBatch {
        FsBatch { seeds: board::SeedIndex::new(seeds), dirs: HashMap::new(), lanes_there: HashMap::new(), present: HashMap::new(), dir_flags: HashMap::new(), changed: HashSet::new() }
    }

    /// The seed `p` is in (`board::SeedIndex::best`).
    fn lane_of(&mut self, p: &Path) -> Option<usize> {
        if let Some(i) = self.seeds.own(p) {
            return Some(i);
        }
        match p.parent() {
            Some(dir) => self.folder(dir).lane,
            None => self.seeds.best(p),
        }
    }

    fn folder(&mut self, dir: &Path) -> &mut Folder {
        if !self.dirs.contains_key(dir) {
            let lane = self.seeds.holding(dir);
            self.dirs.insert(dir.to_path_buf(), Folder { lane, ignored: None });
        }
        self.dirs.get_mut(dir).expect("just put there")
    }

    fn lane_there(&mut self, lane: usize, folder: &Path) -> bool {
        *self.lanes_there.entry(lane).or_insert_with(|| folder.exists())
    }

    fn exists(&mut self, p: &Path) -> bool {
        if let Some(&there) = self.present.get(p) {
            return there;
        }
        let there = p.exists();
        self.present.insert(p.to_path_buf(), there);
        there
    }

    fn is_dir(&mut self, p: &Path) -> bool {
        if let Some(&dir) = self.dir_flags.get(p) {
            return dir;
        }
        let dir = p.is_dir();
        self.dir_flags.insert(p.to_path_buf(), dir);
        dir
    }

    /// `gi.matched_path_or_any_parents(p, p.is_dir()).is_ignore()` for `p` in the lane whose
    /// folder is `root` and whose gitignore is `gi`: the path's own rule, else its folder's, kept
    /// for the next path there.
    fn ignored(&mut self, gi: &Gitignore, root: &Path, p: &Path) -> bool {
        let Some(dir) = p.parent().filter(|_| p != root) else {
            return gi.matched_path_or_any_parents(p, p.is_dir()).is_ignore();
        };
        // Whether it's a folder is asked of the disk only when a rule tells files and folders
        // apart (`build/`), and one says something different of each.
        let said = |m: ignore::Match<&ignore::gitignore::Glob>| (!m.is_none()).then(|| m.is_ignore());
        let (as_file, as_folder) = (said(gi.matched(p, false)), said(gi.matched(p, true)));
        let own = if as_file == as_folder || !p.is_dir() { as_file } else { as_folder };
        if let Some(ignored) = own {
            return ignored;
        }
        let folder = self.folder(dir);
        *folder.ignored.get_or_insert_with(|| gi.matched_path_or_any_parents(dir, true).is_ignore())
    }
}

/// What moved inside a checkout's `.git` ref storage (`classify_refs_path`).
#[derive(Clone, Debug, PartialEq, Eq)]
enum RefChange {
    LocalBranch(String),
    LocalPrefix(String),
    DefaultBranch,
    DefaultHead,
    RemoteBranch { remote: String, branch: String, full: String },
    RemotePrefix(String),
    Snapshot,
    Shallow,
}

enum RepoEvent {
    Lane(PathBuf),
    /// Main checkout's `.git/HEAD` changed: carries both the lane path and its `.git` directory
    /// so its tracked branch updates before refs in the same batch are routed.
    LaneHead(PathBuf, PathBuf),
    /// Event under `.git/worktrees/<name>` for a known linked worktree: carries the lane path
    /// (for git status), admin directory (to detect recreation during an in-flight rescan), and
    /// whether `HEAD` itself changed.
    WorktreeLane { lane: PathBuf, admin: PathBuf, head: bool },
    /// One ref-storage event inside a checkout's `.git` directory.
    Ref(PathBuf, RefChange),
    Worktrees,
    Ignore,
}

/// Whether `rel`, a path in a checkout's `.git`, is a FETCH_HEAD: the checkout's own, or a
/// linked worktree's in `worktrees/<name>`. Every fetch writes one, whether or not it moved
/// anything, and what it did move is written where the refs are too (`refs`, `packed-refs`, a
/// reftable's tables, `shallow`), which runs git where it should: so a FETCH_HEAD runs no git. Taken as the refs moving until 2026-12-05, it ran git in every
/// worktree of the checkout at each fetch: the app's own look for a newer Codealong
/// (updates.rs `dev_check`) fetches every 15 minutes, and agents' scripts more often still; half
/// the week's 220,000 git runs to 2026-12-05 were such rounds in one checkout's worktrees, most
/// of them with no ref moved.
fn is_fetch_head(rel: &Path) -> bool {
    let parts: Vec<&std::ffi::OsStr> = rel.components().map(|c| c.as_os_str()).collect();
    match parts.as_slice() {
        [file] => *file == "FETCH_HEAD",
        [folder, _, file] => *folder == "worktrees" && *file == "FETCH_HEAD",
        _ => false,
    }
}

impl GitRuns {
    /// The watcher dropped events under `roots`, the folders it watches, so what changed there
    /// isn't known; FSEvents says so for every folder of the stream at once. Git runs as often as
    /// `Drops` allows in the worktrees each holds and those of the checkout it is, whose index
    /// and HEAD are in its `.git`. What isn't a repo's folder (a harness's records, the support
    /// folder) is handed back, to be taken as a change as it always was, and so is a worktree
    /// that's gone, deleted while its own events were dropped: a path of its in the batch reads
    /// the repos again (`classify_repo_path`).
    pub(super) fn on_dropped(&mut self, seeds: &[LaneSeed], published: &RwLock<Published>, roots: Vec<PathBuf>) -> Vec<PathBuf> {
        if roots.is_empty() {
            return roots;
        }
        let roots: BTreeSet<PathBuf> = roots.into_iter().collect();
        let targets = self.git_targets(seeds);
        let mut lanes = BTreeSet::new();
        let mut rest = Vec::new();
        for root in &roots {
            lanes.extend(targets.iter().filter(|p| p.starts_with(root) || self.lane_checkout.get(*p) == Some(root)).cloned());
            if !targets.contains(root) && !self.checkouts.iter().any(|(_, c)| &c.root == root) {
                rest.push(root.clone());
            }
        }
        let (lanes, gone): (BTreeSet<PathBuf>, BTreeSet<PathBuf>) = lanes.into_iter().partition(|p| p.exists());
        rest.extend(gone);
        let idle = gitkept::idle_worktrees(published);
        let run = self.drops.on_dropped(lanes.iter().cloned(), |p| idle.contains(p), Instant::now());
        if perf::enabled() {
            perf::log(&format!("watcher dropped events in {} folders: git now in {} of their {} worktrees", roots.len(), run.len(), lanes.len()));
        }
        for p in run {
            self.queue_git(p);
        }
        rest
    }
}

impl Engine {
    fn classify_repo_path(&self, p: &Path, batch: &mut FsBatch) -> RepoEvent {
        for (_, c) in &self.git.checkouts {
            if let Ok(rel) = p.strip_prefix(&c.git_dir) {
                return self.classify_git_dir_path(c, rel, p, batch);
            }
        }
        let Some(i) = batch.lane_of(p) else { return RepoEvent::Ignore };
        let seed = &self.seeds[i];
        if seed.elsewhere || seed.origin == Origin::Folder {
            return RepoEvent::Ignore;
        }
        // A worktree deleted without git (`rm -rf`) leaves its folder in `.git/worktrees`, where
        // nothing changes: its own files going are the only sign.
        if !batch.lane_there(i, &seed.path) {
            return RepoEvent::Worktrees;
        }
        // Git runs there already, whatever else changed in it.
        if batch.changed.contains(&i) {
            return RepoEvent::Lane(seed.path.clone());
        }
        if p.components().any(|c| c.as_os_str() == "node_modules" || c.as_os_str() == ".git") {
            return RepoEvent::Ignore;
        }
        if let Some(gi) = self.ignores.get(&seed.path) {
            if batch.ignored(gi, &seed.path, p) {
                return RepoEvent::Ignore;
            }
        }
        batch.changed.insert(i);
        RepoEvent::Lane(seed.path.clone())
    }

    fn classify_git_dir_path(&self, c: &Checkout, rel: &Path, full_path: &Path, batch: &mut FsBatch) -> RepoEvent {
        if is_fetch_head(rel) {
            return RepoEvent::Ignore;
        }
        let mut comps = rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned());
        match comps.next().as_deref() {
            Some("worktrees") => match comps.next() {
                Some(name) => {
                    let admin = c.git_dir.join("worktrees").join(&name);
                    match self.git.gitdir_to_lane.get(&admin) {
                        // `git worktree remove` deletes the worktree's folder, then its
                        // folder here: a lane with either gone is gone, and only a rescan
                        // takes it off the board.
                        Some(lane) if batch.exists(&admin) && batch.exists(lane) => {
                            let head = comps.next().as_deref() == Some("HEAD") && comps.next().is_none();
                            RepoEvent::WorktreeLane { lane: lane.clone(), admin, head }
                        }
                        _ => RepoEvent::Worktrees,
                    }
                }
                None => RepoEvent::Worktrees,
            },
            Some("refs") => match self.classify_refs_path(c, comps, full_path, batch) {
                Some(rc) => RepoEvent::Ref(c.root.clone(), rc),
                None => RepoEvent::Ignore,
            },
            // `packed-refs` (exact, not `packed-refs.new`) and reftable tables are diffed
            // against the checkout's last ref snapshot so unchanged packs refresh nothing.
            Some("packed-refs") if comps.next().is_none() => RepoEvent::Ref(c.root.clone(), RefChange::Snapshot),
            Some("reftable") => RepoEvent::Ref(c.root.clone(), RefChange::Snapshot),
            // A deepened or unshallowed clone's history changes with no ref moving.
            Some("shallow") if comps.next().is_none() => RepoEvent::Ref(c.root.clone(), RefChange::Shallow),
            Some("HEAD") if comps.next().is_none() => RepoEvent::LaneHead(c.root.clone(), c.git_dir.clone()),
            Some("index") | Some("ORIG_HEAD") | Some("MERGE_HEAD") => RepoEvent::Lane(c.root.clone()),
            // A remote added, or a branch pushed to a fork by its address, changes the
            // forks whose PRs its worktrees can hold (repos.rs `load_checkout`).
            Some("config") if comps.next().is_none() => RepoEvent::Worktrees,
            _ => RepoEvent::Ignore,
        }
    }

    fn classify_refs_path(&self, c: &Checkout, rest: impl Iterator<Item = String>, full_path: &Path, batch: &mut FsBatch) -> Option<RefChange> {
        let parts: Vec<String> = rest.collect();
        let strs: Vec<&str> = parts.iter().map(String::as_str).collect();
        let default_branch = self.git.default_branch.get(&c.root).and_then(|b| b.as_deref());
        match strs.as_slice() {
            [] | ["heads"] | ["remotes"] => Some(RefChange::Snapshot),
            ["heads", tail @ ..] => {
                let branch = tail.join("/");
                Some(if batch.is_dir(full_path) { RefChange::LocalPrefix(branch) } else { RefChange::LocalBranch(branch) })
            }
            ["remotes", remote] => Some(RefChange::RemotePrefix(format!("refs/remotes/{remote}"))),
            ["remotes", remote, tail @ ..] => {
                if tail == ["HEAD"] {
                    return (*remote == "origin").then_some(RefChange::DefaultHead);
                }
                let branch = tail.join("/");
                let short = format!("{remote}/{branch}");
                let full = format!("refs/remotes/{short}");
                if batch.is_dir(full_path) {
                    Some(RefChange::RemotePrefix(full))
                } else if default_branch == Some(short.as_str()) {
                    Some(RefChange::DefaultBranch)
                } else if default_branch.is_none() && *remote == "origin" && matches!(branch.as_str(), "main" | "master") {
                    Some(RefChange::DefaultHead)
                } else {
                    Some(RefChange::RemoteBranch { remote: (*remote).to_string(), branch, full })
                }
            }
            ["replace", ..] => Some(RefChange::Shallow),
            // `refs/tags/*`, `refs/codealong/*`, `refs/stash`, `refs/notes/*`, etc. affect nothing
            // `git::status` or `team_files` reads.
            _ => None,
        }
    }

    fn apply_ref_changes(&mut self, by_checkout: BTreeMap<PathBuf, Vec<RefChange>>, lanes: &mut BTreeSet<PathBuf>, reload_repos: &mut bool, reload_git_all: &mut bool) {
        for (root, changes) in by_checkout {
            let Some(git_dir) = self.git.checkouts.iter().find(|(_, c)| c.root == root).map(|(_, c)| c.git_dir.clone()) else {
                continue;
            };
            if changes.iter().any(|c| matches!(c, RefChange::Shallow)) {
                self.apply_resolved_refs(&root, vec![ResolvedRef::Shallow], lanes, reload_repos, reload_git_all);
                continue;
            }
            if changes.iter().any(|c| matches!(c, RefChange::DefaultHead)) {
                self.apply_resolved_refs(&root, vec![ResolvedRef::DefaultHead], lanes, reload_repos, reload_git_all);
                continue;
            }
            // `packed-refs`, `reftable`, or a bare `refs/` directory event subsumes loose events
            // in the same batch: `git pack-refs --all` deletes every loose ref alongside writing
            // `packed-refs`, so diffing one snapshot handles both with zero spurious runs.
            if changes.iter().any(|c| matches!(c, RefChange::Snapshot)) {
                self.git.request_checkout_git(&self.seeds, root, CheckoutAsk { snapshot_diff: true, ..CheckoutAsk::default() });
                continue;
            }
            if self.git.prefixes_need_snapshot(&self.seeds, &root, &changes) {
                self.git.request_checkout_git(&self.seeds, root, CheckoutAsk { snapshot_diff: true, ..CheckoutAsk::default() });
                continue;
            }
            let resolved = self.git.resolve_loose_ref_changes(&root, &git_dir, &changes);
            if !resolved.is_empty() {
                let ask = self.apply_resolved_refs(&root, resolved, lanes, reload_repos, reload_git_all);
                self.git.request_checkout_git(&self.seeds, root, ask);
            }
        }
    }
}

/// What a batch's moved refs come to, by what git is known to have said of them before.
impl GitRuns {
    /// Whether a directory-prefix event in `changes` arrived without a child ref in the same
    /// batch (e.g. folded FSEvents) and could affect a worktree of `root`.
    fn prefixes_need_snapshot(&self, seeds: &[LaneSeed], root: &Path, changes: &[RefChange]) -> bool {
        let default_full = self.default_branch.get(root).and_then(|b| b.as_deref()).map(full_base_ref);
        let local_names: Vec<&str> = changes
            .iter()
            .filter_map(|c| match c {
                RefChange::LocalBranch(b) => Some(b.as_str()),
                _ => None,
            })
            .collect();
        let mut remote_fulls: Vec<&str> = changes
            .iter()
            .filter_map(|c| match c {
                RefChange::RemoteBranch { full, .. } => Some(full.as_str()),
                _ => None,
            })
            .collect();
        if changes.iter().any(|c| matches!(c, RefChange::DefaultBranch)) {
            if let Some(df) = default_full.as_deref() {
                remote_fulls.push(df);
            }
        }
        for c in changes {
            match c {
                RefChange::RemotePrefix(p) if !has_child_ref(&remote_fulls, p) => return true,
                RefChange::LocalPrefix(p) if !has_child_ref(&local_names, p) && self.checkout_has_branch_under(seeds, root, p) => return true,
                _ => {}
            }
        }
        false
    }

    fn checkout_has_branch_under(&self, seeds: &[LaneSeed], root: &Path, prefix: &str) -> bool {
        let slash = format!("{prefix}/");
        self.checkout_worktrees(seeds, root).into_iter().any(|wt| {
            matches!(self.checkout_refs.branch_of(&wt), BranchState::Unknown)
                || matches!(self.checkout_refs.branch_of(&wt), BranchState::Named(b) if b.starts_with(&slash))
                || self.info.get(&wt).and_then(|g| g.upstream.as_deref()).is_some_and(|u| u.starts_with(&slash))
        })
    }

    fn resolve_loose_ref_changes(&mut self, root: &Path, git_dir: &Path, changes: &[RefChange]) -> Vec<ResolvedRef> {
        let default_branch = self.default_branch.get(root).cloned().flatten();
        let default_full = default_branch.as_deref().map(full_base_ref);
        let local_names: Vec<&str> = changes
            .iter()
            .filter_map(|c| match c {
                RefChange::LocalBranch(b) => Some(b.as_str()),
                _ => None,
            })
            .collect();
        let mut remote_fulls: Vec<&str> = changes
            .iter()
            .filter_map(|c| match c {
                RefChange::RemoteBranch { full, .. } => Some(full.as_str()),
                _ => None,
            })
            .collect();
        if changes.iter().any(|c| matches!(c, RefChange::DefaultBranch)) {
            if let Some(df) = default_full.as_deref() {
                remote_fulls.push(df);
            }
        }

        let mut out = Vec::new();
        let mut seen_default = false;
        let mut seen_locals = HashSet::new();
        let mut seen_remotes = HashSet::new();
        for c in changes {
            match c {
                RefChange::LocalBranch(branch) => {
                    if !seen_locals.insert(branch.as_str()) || has_child_ref(&local_names, branch) {
                        continue;
                    }
                    let oid = repos::read_ref_oid(git_dir, &format!("refs/heads/{branch}"));
                    if self.checkout_refs.record_local(root, branch, oid.clone()) {
                        out.push(ResolvedRef::LocalBranch { branch: branch.clone(), oid });
                    }
                }
                RefChange::DefaultBranch => {
                    if seen_default {
                        continue;
                    }
                    seen_default = true;
                    let oid = default_full.as_deref().and_then(|f| repos::read_ref_oid(git_dir, f));
                    out.push(ResolvedRef::DefaultBranch { oid });
                }
                RefChange::RemoteBranch { remote, branch, full } => {
                    if !seen_remotes.insert(full.as_str()) || has_child_ref(&remote_fulls, full) {
                        continue;
                    }
                    let oid = repos::read_ref_oid(git_dir, full);
                    if self.checkout_refs.record_remote(root, full, oid.clone()) {
                        out.push(ResolvedRef::RemoteBranch(MovedRemote {
                            short: format!("{remote}/{branch}"),
                            remote: remote.clone(),
                            branch: branch.clone(),
                            full: full.clone(),
                            oid,
                        }));
                    }
                }
                RefChange::LocalPrefix(_) | RefChange::RemotePrefix(_) | RefChange::Snapshot | RefChange::Shallow | RefChange::DefaultHead => {}
            }
        }
        out
    }
}

impl Engine {
    /// When FSEvents drops or coalesces events on `config::support_dir()` (as `on_dropped` hands
    /// back on macOS stream overflow), re-check the files watched directly inside it so edits to
    /// `config.toml`, `todos.json`, `reviews.json`, or a mended `state.json` aren't silently
    /// missed. Each check short-circuits when unchanged so steady-state drops cost nothing.
    fn recheck_support_dir(&mut self, reload_config: &mut bool) {
        if config::read_text().ok().flatten() != self.config_text {
            *reload_config = true;
        }
        self.reload_todos();
        self.reload_reviews_if_changed();
        if self.state_unreadable {
            self.recover_state_file();
        }
    }

    fn recover_state_file(&mut self) {
        if crate::state::path().exists() {
            self.load_state();
        } else {
            // Deleted: what's in memory is the state from here on.
            self.state_unreadable = false;
            self.set_trouble(Trouble::State, None);
        }
        if !self.state_unreadable {
            self.remember_accounts();
            self.save_state();
            // What's archived and pinned decides what the harnesses' readers keep.
            self.scan_sessions();
            self.scan_pr_marks(false);
        }
        self.mark_dirty("state.json");
    }

    pub(super) fn apply_fs(&mut self, mut paths: Vec<PathBuf>) {
        paths.sort();
        paths.dedup();
        let support_dir = config::support_dir();
        let bots_dir = crate::bots::folders_in(&support_dir);
        let config_path = config::config_path();
        let todos_path = todos::path();
        let state_path = crate::state::path();
        // Each harness's own files, by reader and account, in the order they're read.
        let accounts: Vec<Vec<AccountCfg>> = self.readers.iter().map(|r| harness::accounts_of(&self.cfg, r.harness())).collect();
        let mut owned: BTreeMap<(usize, usize), Vec<PathBuf>> = BTreeMap::new();
        let mut lanes = BTreeSet::new();
        let mut reload_repos = false;
        let mut reload_git_all = false;
        let mut reload_config = false;
        let (pr_links_path, reviews_path, previews_path, reusable_path) = (prlinks::path(), autoreview::path(), previews::path(), reusable::path());
        let mut batch = FsBatch::new(&self.seeds);
        let mut ref_changes: BTreeMap<PathBuf, Vec<RefChange>> = BTreeMap::new();
        'paths: for p in paths {
            if p == support_dir {
                self.recheck_support_dir(&mut reload_config);
                continue;
            }
            if p == bots_dir {
                if self.load_bot_asks() {
                    self.mark_dirty("a bot's conversation");
                }
                continue;
            }
            if p == config_path {
                reload_config = true;
                continue;
            }
            if p == todos_path {
                self.reload_todos();
                continue;
            }
            if p == state_path {
                // The engine's own writes come back here; only a file that didn't read is read
                // again, now that it's been fixed or deleted.
                if self.state_unreadable {
                    self.recover_state_file();
                }
                continue;
            }
            if p == pr_links_path {
                self.load_pr_links();
                self.mark_dirty("PR links file");
                continue;
            }
            if p == reviews_path {
                self.load_reviews();
                self.mark_dirty("reviews file");
                continue;
            }
            if p == crate::schedules::path() || p == crate::schedules::runs_path() || p == crate::schedules::looks_path() || p == crate::bots::path() {
                self.reload_schedules();
                self.mark_dirty("schedules file");
                continue;
            }
            // A bot's conversation or status, which its row and panel show (`bots::Item`).
            if crate::bots::voice::is_said(&config::support_dir(), &p) {
                self.load_bot_asks();
                self.mark_dirty("a bot's conversation");
                continue;
            }
            if p == previews_path {
                self.load_previews();
                self.mark_dirty("previews file");
                continue;
            }
            if p == reusable_path {
                self.load_reusable();
                self.mark_dirty("reusable file");
                continue;
            }
            for (i, r) in self.readers.iter().enumerate() {
                if let Some(j) = accounts[i].iter().position(|a| r.owns(a, &p)) {
                    owned.entry((i, j)).or_default().push(p);
                    continue 'paths;
                }
            }
            match self.classify_repo_path(&p, &mut batch) {
                RepoEvent::Lane(l) => {
                    self.git.drops.on_change(l.clone(), Instant::now());
                    lanes.insert(l);
                }
                RepoEvent::LaneHead(l, git_dir) => {
                    self.git.checkout_refs.update_head(&l, &git_dir);
                    self.git.drops.on_change(l.clone(), Instant::now());
                    lanes.insert(l);
                }
                RepoEvent::WorktreeLane { lane, admin, head } => {
                    if head {
                        self.git.checkout_refs.update_head(&lane, &admin);
                    }
                    self.reposcan.note_gitdir(admin);
                    self.git.drops.on_change(lane.clone(), Instant::now());
                    lanes.insert(lane);
                }
                RepoEvent::Ref(root, change) => {
                    ref_changes.entry(root).or_default().push(change);
                }
                RepoEvent::Worktrees => reload_repos = true,
                RepoEvent::Ignore => {}
            }
        }

        // A reload that scanned the sessions again read this batch's records with the rest, and
        // reads the repos again and runs git in every worktree. One that didn't leaves the batch
        // to be read as any other is, its records by the accounts matched above: which accounts
        // are read, and from which folders, is as it was.
        if reload_config && self.reload() == Reload::Sessions {
            return;
        }
        self.apply_ref_changes(ref_changes, &mut lanes, &mut reload_repos, &mut reload_git_all);
        // While a window shows the heartbeat, the ledger reads the calls in what was written now
        // (pulse.rs `written`): here what the readers skip, as subagents' records, and in `take`
        // what they found.
        crate::pulse::written(owned.values().flatten().cloned(), now_ms());
        let look = Self::look(&self.seen, &self.processes, &self.scheduled_targets);
        let mut all = harness::Applied::default();
        let mut asked = Vec::new();
        for ((i, j), paths) in owned {
            let applied = self.readers[i].apply(&accounts[i][j], &paths, &look);
            if applied.dirty && perf::enabled() {
                asked.push(format!("files {}", accounts[i][j].name));
            }
            all.and(applied);
        }
        for a in asked {
            self.asked(|| a);
        }
        let added = self.take(all);
        if reload_repos {
            self.rescan_repos_with(AfterScan { git_all: reload_git_all, ..AfterScan::default() });
        } else if added {
            self.place_sessions();
        }
        for l in lanes {
            self.git.queue_git(l);
        }
    }

    /// Watches the folders there are now: each stream that watches what it should already goes on,
    /// and the rest are started before the ones they replace are stopped.
    pub(super) fn watch(&mut self) {
        let mut records: Vec<Watched> = Vec::new();
        self.missing_homes = self.cfg.accounts.iter().map(|a| a.home_path()).filter(|h| !h.exists()).collect();
        let _ = std::fs::create_dir_all(config::support_dir());
        records.push((config::support_dir(), RecursiveMode::NonRecursive));
        // The bots' folders, for what they say (`bots::voice::is_said`).
        let bots = crate::bots::folders_in(&config::support_dir());
        let _ = std::fs::create_dir_all(&bots);
        records.push((bots, RecursiveMode::Recursive));
        for r in &self.readers {
            for a in harness::accounts_of(&self.cfg, r.harness()) {
                records.extend(r.watch(&a).into_iter().map(|(p, deep)| (p, if deep { RecursiveMode::Recursive } else { RecursiveMode::NonRecursive })));
            }
        }
        let roots: Vec<PathBuf> = self.git.checkouts.iter().map(|(_, c)| c.root.clone()).collect();
        let apart = self.seeds.iter().filter(|s| !s.elsewhere && s.origin != Origin::Folder && !roots.iter().any(|r| s.path.starts_with(r))).map(|s| s.path.clone());
        let repos: Vec<Watched> = roots.iter().cloned().chain(apart).map(|p| (p, RecursiveMode::Recursive)).collect();
        let there = |folders: Vec<Watched>| -> Vec<Watched> { folders.into_iter().filter(|(p, _)| p.exists()).collect() };

        let mut before = std::mem::take(&mut self.streams);
        let (mut kept, mut wanted) = (Vec::new(), Vec::new());
        for (i, folders) in streams_for(there(records), there(repos)).into_iter().enumerate() {
            let made = made_at(&folders);
            match before.iter().position(|s| s.goes_on(&folders, &made)) {
                Some(at) => kept.push(before.swap_remove(at)),
                None => wanted.push((i == 0, folders, made)),
            }
        }
        // Side by side: at a load of 500, 62 of them took 1.2 s one after another (2027-01-01).
        let tx = self.tx.clone();
        let started = crate::util::parallel_map(wanted, |(first, folders, made)| Some((first, folders.len(), WatchStream::start(folders, made, heard(tx.clone())))));
        let (mut off, mut failed) = (None, 0);
        for (first, folders, stream) in started {
            match stream {
                Ok((stream, 0)) => kept.push(stream),
                // Not kept as it is, so the next look tries again what it couldn't watch.
                Ok((stream, missed)) => {
                    failed += missed;
                    kept.push(WatchStream { made: Vec::new(), ..stream });
                }
                // The first has the records and the settings: without it nothing is live.
                Err(e) if first => off = Some(e),
                Err(_) => failed += folders,
            }
        }
        if off.is_some() {
            // What was watched before is still better than nothing.
            kept.append(&mut before);
        }
        let trouble = match off {
            Some(e) => Some(format!("Live updates are off: {e}")),
            None => (failed > 0).then(|| format!("Couldn't watch {failed} folders; their lanes update every 10 seconds.")),
        };
        self.set_trouble(Trouble::Watch, trouble);
        self.streams = kept;
    }
}

/// A folder to watch, with all that's in it or only what's right inside.
type Watched = (PathBuf, RecursiveMode);

/// What a stream does with what it hears.
fn heard(tx: Sender<Msg>) -> impl Fn(notify::Result<notify::Event>) {
    move |res| {
        let Ok(ev) = res else { return };
        if matches!(ev.kind, EventKind::Access(_)) {
            return;
        }
        // notify says why FSEvents asks for a look again in the event's info: events dropped
        // (`rescan: user dropped`, `rescan: kernel dropped`), which it says for every folder of the
        // stream, or events folded into their folder, which say where.
        let dropped = ev.need_rescan() && ev.info().is_some_and(|i| i.ends_with("dropped"));
        let paths: Vec<PathBuf> = ev.paths.into_iter().filter(|p| !is_noise(p)).collect();
        if !paths.is_empty() {
            // A conversation a window reads is told of as it grows, not in the batch.
            crate::reading::changed(&paths);
            let _ = tx.send(if dropped { Msg::Dropped(paths) } else { Msg::Fs(paths) });
        }
    }
}

/// One stream of the file watcher.
pub(super) struct WatchStream {
    folders: Vec<Watched>,
    /// When each folder was made (`made_at`).
    made: Vec<Option<SystemTime>>,
    /// Watches until it's let go of.
    _watcher: RecommendedWatcher,
}

impl WatchStream {
    /// A stream over `folders`, and how many of them it couldn't watch.
    fn start(folders: Vec<Watched>, made: Vec<Option<SystemTime>>, heard: impl Fn(notify::Result<notify::Event>) + Send + 'static) -> std::result::Result<(WatchStream, usize), notify::Error> {
        let mut watcher = notify::recommended_watcher(heard)?;
        match watch_paths(&mut watcher, folders.clone()) {
            (_, Some(e)) => Err(e),
            (missed, None) => Ok((WatchStream { folders, made, _watcher: watcher }, missed)),
        }
    }

    fn goes_on(&self, folders: &[Watched], made: &[Option<SystemTime>]) -> bool {
        goes_on((&self.folders, &self.made), (folders, made))
    }
}

/// Whether a stream over the folders `had` names, made when it says, does for the ones `now`
/// names: the same, none made anew at its path since, which a stream may not follow. Only on
/// macOS, where starting one costs more than the look: elsewhere the folders are added again each
/// time, as a folder whose watch was lost is then watched again.
fn goes_on(had: (&[Watched], &[Option<SystemTime>]), now: (&[Watched], &[Option<SystemTime>])) -> bool {
    crate::os::current() == crate::os::Os::MacOs && had == now && now.1.iter().all(Option::is_some)
}

/// When each of `folders` was made, where the disk says.
fn made_at(folders: &[Watched]) -> Vec<Option<SystemTime>> {
    folders.iter().map(|(p, _)| std::fs::metadata(p).and_then(|m| m.created()).ok()).collect()
}

/// Which folders each stream watches, the harnesses' records and Codealong's own files in the
/// first.
///
/// On macOS each repo has one of its own. FSEvents queues what a stream is to hear, and when a
/// build overflows that it says so of every folder of the stream: with all of them in one, a build
/// in one repo had git run in the worktrees of all, and the records read again. Side by side for
/// 15 minutes at a load of 500 to 670 over the same 62 folders (2027-01-01), one stream was told
/// 145,948 times that a folder's events were dropped, and one a folder 2,277 times. A longer
/// latency (250 ms) and a raised thread for the callback, each tried on the one stream, changed
/// nothing. Elsewhere one does for all: Linux gives a user 128 in all (inotify's instances).
fn streams_for(records: Vec<Watched>, repos: Vec<Watched>) -> Vec<Vec<Watched>> {
    if crate::os::current() != crate::os::Os::MacOs {
        return vec![records.into_iter().chain(repos).collect()];
    }
    std::iter::once(records).chain(repos.into_iter().map(|r| vec![r])).collect()
}

fn has_child_ref(names: &[&str], prefix: &str) -> bool {
    names.iter().any(|n| n.strip_prefix(prefix).is_some_and(|rest| rest.starts_with('/')))
}

/// Adds `paths` to `watcher` in one batch (`update_paths`, so macOS starts its FSEvents stream
/// once, where adding each stops it and starts it again with every path so far). When one path fails, counts it and keeps adding `remaining` so one unreadable or
/// vanished folder doesn't leave the rest unwatched; returns the backend error if starting the
/// watcher itself fails (`origin: None`).
fn watch_paths<W: Watcher>(watcher: &mut W, paths: Vec<(PathBuf, RecursiveMode)>) -> (usize, Option<notify::Error>) {
    let mut ops: Vec<notify::PathOp> = paths
        .into_iter()
        .map(|(p, mode)| match mode {
            RecursiveMode::Recursive => notify::PathOp::watch_recursive(p),
            RecursiveMode::NonRecursive => notify::PathOp::watch_non_recursive(p),
        })
        .collect();
    let mut failed = 0;
    while !ops.is_empty() {
        match watcher.update_paths(ops) {
            Ok(()) => return (failed, None),
            Err(e) if e.origin.is_some() => {
                failed += 1;
                ops = e.remaining;
            }
            Err(e) => return (failed + e.remaining.len(), Some(e.source)),
        }
    }
    (failed, None)
}

/// Paths that never matter, dropped before they reach the engine: databases and logs that
/// apps write constantly, dependency folders, git's object store.
pub(super) fn is_noise(p: &Path) -> bool {
    let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    // A harness's database runs in WAL mode, so while a session runs only its `-wal` file
    // changes: that change is how Codealong hears of it (`Adapter::databases`).
    if harness::all().flat_map(|a| a.databases()).any(|db| name.strip_suffix("-wal") == Some(*db)) {
        return false;
    }
    if name.ends_with("-wal") || name.ends_with("-shm") || name.ends_with("-journal") || name.ends_with(".sqlite") || name.ends_with(".log") || name.ends_with(".lock") || name == ".DS_Store" {
        return true;
    }
    p.components().any(|c| {
        let c = c.as_os_str();
        c == "node_modules" || c == "objects" || c == "target" || c == ".nx" || c == ".turbo" || c == ".next"
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_harness_database_log_is_heard_and_other_logs_are_not() {
        use super::*;
        assert!(!is_noise(Path::new("/Users/me/.local/share/opencode/opencode.db-wal")));
        assert!(!is_noise(Path::new("/Users/me/.gemini/antigravity-cli/conversation_summaries.db-wal")));
        assert!(is_noise(Path::new("/Users/me/.local/share/opencode/opencode.db-shm")));
        assert!(is_noise(Path::new("/Users/me/projects/app/data/cache.db-wal")));
    }

    /// A batch keeps what it learned of each folder, and still says what the gitignore says of
    /// each path in it, whichever paths came first: rules for files, for folders only, and ones
    /// that take a path back.
    #[test]
    fn a_batch_ignores_what_the_gitignore_ignores() {
        use super::*;
        let dir = crate::fixtures::scratch("batch-ignores");
        let root = dir.join("repo");
        for dir in ["dist/assets", "build", "src/build", "logs/keep", "src/deep/er"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        let mut gi = GitignoreBuilder::new(&root);
        for rule in ["dist", "build/", "*.log", "!keep.log", "logs/*", "!logs/keep", "/src/deep/er/*.tmp"] {
            gi.add_line(None, rule).unwrap();
        }
        let gi = gi.build().unwrap();
        let paths: Vec<PathBuf> = [
            "dist/app.js",
            "dist/assets/a.css",
            "dist",
            "build",
            "build/out.o",
            "src/build",
            "src/build/x",
            "src/main.rs",
            "src/app.log",
            "src/keep.log",
            "logs/today",
            "logs/keep",
            "logs/keep/a.log",
            "logs/keep/keep.log",
            "logs/keep/notes.txt",
            "src/deep/er/x.tmp",
            "src/deep/er/x.rs",
            "src/deep/x.tmp",
        ]
        .iter()
        .map(|p| root.join(p))
        .chain([root.clone()])
        .collect();
        let want: Vec<bool> = paths.iter().map(|p| gi.matched_path_or_any_parents(p, p.is_dir()).is_ignore()).collect();
        for order in [paths.clone(), paths.iter().rev().cloned().collect()] {
            let mut batch = FsBatch::new(&[]);
            let got: HashMap<&PathBuf, bool> = order.iter().map(|p| (p, batch.ignored(&gi, &root, p))).collect();
            for (p, want) in paths.iter().zip(&want) {
                assert_eq!(got[p], *want, "{}", p.display());
            }
        }
        assert!(want.iter().any(|&w| w) && want.iter().any(|&w| !w));
    }

    /// A batch finds each path's lane once per folder, and the lane is the one `best_seed` finds,
    /// worktrees inside worktrees and the worktrees' own folders included.
    #[test]
    fn a_batch_finds_the_lane_best_seed_finds() {
        use super::*;
        let seed = |path: &str, exact: bool| LaneSeed { exact, ..folder_seed(PathBuf::from(path), "P", "repo", false) };
        let seeds = vec![seed("/r/app", false), seed("/r/app/.claude/worktrees/fix", false), seed("/Users/me", true), seed("/r/app/.claude/worktrees/fix", false)];
        let paths = [
            "/r/app/src/a.rs",
            "/r/app/.claude/worktrees/fix",
            "/r/app/.claude/worktrees/fix/src/a.rs",
            "/r/app/.claude/worktrees/fixed/src/a.rs",
            "/r/app/.claude/worktrees",
            "/r/app/src/b.rs",
            "/Users/me",
            "/Users/me/notes.md",
            "/r/apple/x",
            "/",
        ];
        let mut batch = FsBatch::new(&seeds);
        for p in paths.iter().chain(paths.iter().rev()) {
            assert_eq!(batch.lane_of(Path::new(p)), board::best_seed(&seeds, Path::new(p)), "{p}");
        }
    }

    #[test]
    fn a_removed_worktree_rescans_the_repos() {
        use super::*;

        let dir = crate::fixtures::scratch("gone-worktree");
        let root = dir.join("repo");
        let git_dir = root.join(".git");
        let admin = git_dir.join("worktrees/topic");
        let wt = dir.join("repo-topic");
        std::fs::create_dir_all(&admin).unwrap();
        std::fs::create_dir_all(&wt).unwrap();
        let (tx, _rx) = channel();
        let mut engine = Engine::new(Box::new(|_| {}), tx, Arc::default());
        let checkout = repos::Checkout { root: root.clone(), git_dir: git_dir.clone(), name: "repo".into(), identity: None, github: None, github_owners: Vec::new(), remotes: vec![] };
        engine.git.checkouts = vec![("P".into(), checkout)];
        engine.git.gitdir_to_lane.insert(admin.clone(), wt.clone());
        let seed = |path: &Path, origin: Origin| LaneSeed { origin, ..folder_seed(path.to_path_buf(), "P", "repo", false) };
        engine.seeds = vec![seed(&root, Origin::Main), seed(&wt, Origin::Other)];
        let is_lane = |e: RepoEvent, lane: &Path| matches!(e, RepoEvent::Lane(l) | RepoEvent::LaneHead(l, _) | RepoEvent::WorktreeLane { lane: l, .. } if l == lane);

        // While it's there, a change in it or its folder in `.git/worktrees` runs git in it.
        assert!(is_lane(engine.classify_repo_path(&wt.join("src/main.rs"), &mut FsBatch::new(&engine.seeds)), &wt));
        assert!(is_lane(engine.classify_repo_path(&admin.join("HEAD"), &mut FsBatch::new(&engine.seeds)), &wt));
        // `git worktree remove` deletes both.
        std::fs::remove_dir_all(&wt).unwrap();
        assert!(matches!(engine.classify_repo_path(&wt.join("src/main.rs"), &mut FsBatch::new(&engine.seeds)), RepoEvent::Worktrees), "its own files going");
        assert!(matches!(engine.classify_repo_path(&admin.join("HEAD"), &mut FsBatch::new(&engine.seeds)), RepoEvent::Worktrees), "its worktree gone");
        std::fs::create_dir_all(&wt).unwrap();
        std::fs::remove_dir_all(&admin).unwrap();
        assert!(matches!(engine.classify_repo_path(&admin, &mut FsBatch::new(&engine.seeds)), RepoEvent::Worktrees), "its folder in .git gone");
        // The main checkout's own changes are still its own.
        assert!(is_lane(engine.classify_repo_path(&root.join("src/lib.rs"), &mut FsBatch::new(&engine.seeds)), &root));
    }

    /// A ref moving looks at every worktree of the checkout; a fetch's FETCH_HEAD, the checkout's
    /// or a linked worktree's, which a fetch writes whether or not it moved anything, at none.
    #[test]
    fn a_fetch_runs_git_only_for_the_refs_it_moved() {
        use super::*;
        let dir = crate::fixtures::scratch("fetch-head");
        let root = dir.join("repo");
        let git_dir = root.join(".git");
        let admin = git_dir.join("worktrees/topic");
        let wt = dir.join("repo-topic");
        std::fs::create_dir_all(&admin).unwrap();
        std::fs::create_dir_all(&wt).unwrap();
        let (tx, _rx) = channel();
        let mut engine = Engine::new(Box::new(|_| {}), tx, Arc::default());
        let checkout = repos::Checkout { root: root.clone(), git_dir: git_dir.clone(), name: "repo".into(), identity: None, github: None, github_owners: Vec::new(), remotes: vec!["origin".into()] };
        engine.git.checkouts = vec![("P".into(), checkout)];
        engine.git.default_branch.insert(root.clone(), Some("origin/main".into()));
        engine.git.gitdir_to_lane.insert(admin.clone(), wt.clone());
        let seed = |path: &Path, origin: Origin| LaneSeed { origin, ..folder_seed(path.to_path_buf(), "P", "repo", false) };
        engine.seeds = vec![seed(&root, Origin::Main), seed(&wt, Origin::Other)];
        let classify = |p: PathBuf| engine.classify_repo_path(&p, &mut FsBatch::new(&engine.seeds));

        assert!(matches!(classify(git_dir.join("refs/remotes/origin/main")), RepoEvent::Ref(r, RefChange::DefaultBranch) if r == root));
        assert!(matches!(classify(git_dir.join("refs/remotes/origin/HEAD")), RepoEvent::Ref(r, RefChange::DefaultHead) if r == root));
        assert!(matches!(classify(git_dir.join("refs/remotes/origin/feat")), RepoEvent::Ref(r, RefChange::RemoteBranch { ref remote, ref branch, .. }) if r == root && remote == "origin" && branch == "feat"));
        assert!(matches!(classify(git_dir.join("refs/heads/topic")), RepoEvent::Ref(r, RefChange::LocalBranch(ref b)) if r == root && b == "topic"));
        assert!(matches!(classify(git_dir.join("packed-refs")), RepoEvent::Ref(r, RefChange::Snapshot) if r == root));
        assert!(matches!(classify(git_dir.join("packed-refs.new")), RepoEvent::Ignore));
        assert!(matches!(classify(git_dir.join("reftable/tables.list")), RepoEvent::Ref(r, RefChange::Snapshot) if r == root));
        assert!(matches!(classify(git_dir.join("shallow")), RepoEvent::Ref(r, RefChange::Shallow) if r == root));
        assert!(matches!(classify(git_dir.join("refs/tags/v1.0")), RepoEvent::Ignore));
        assert!(matches!(classify(git_dir.join("refs/codealong/pushed/topic")), RepoEvent::Ignore));
        assert!(matches!(classify(git_dir.join("refs/stash")), RepoEvent::Ignore));
        assert!(matches!(classify(git_dir.join("FETCH_HEAD")), RepoEvent::Ignore), "the checkout's FETCH_HEAD");
        assert!(matches!(classify(admin.join("FETCH_HEAD")), RepoEvent::Ignore), "a linked worktree's FETCH_HEAD");
        // What else changes in a linked worktree's folder there is still its own.
        assert!(matches!(classify(admin.join("HEAD")), RepoEvent::WorktreeLane { lane, head: true, .. } if lane == wt));
        assert!(matches!(classify(admin.join("index")), RepoEvent::WorktreeLane { lane, head: false, .. } if lane == wt));
        // Only a FETCH_HEAD is passed over, not a ref of that name.
        assert!(matches!(classify(git_dir.join("refs/heads/FETCH_HEAD")), RepoEvent::Ref(_, RefChange::LocalBranch(ref b)) if b == "FETCH_HEAD"));
        // The checkout's config, which names the forks its branches are pushed to, reads the
        // repos again; the lock git writes it through doesn't.
        assert!(matches!(classify(git_dir.join("config")), RepoEvent::Worktrees));
        assert!(matches!(classify(git_dir.join("config.lock")), RepoEvent::Ignore));
    }

    /// Events the watcher dropped run git where the folder's worktrees are, the checkout's own
    /// outside it too, and no more often than `Drops` allows; a folder that's no repo's is taken
    /// as it always was, and so is a worktree that's gone, which has the repos read again.
    #[test]
    fn dropped_events_run_git_in_the_folders_worktrees_now_and_then() {
        use super::*;
        let (tx, _rx) = channel();
        let mut engine = Engine::new(Box::new(|_| {}), tx, Arc::default());
        // No worker takes the jobs: each run stays running, to be counted.
        let (jobs, _held) = channel::<GitJob>();
        engine.git.jobs = jobs;
        let work = std::env::temp_dir().join(format!("codealong-dropped-{}", std::process::id()));
        let at = |p: &str| work.join(p);
        let (root, nested, linked, other, gone) = (at("app"), at("app/.claude/worktrees/a"), at("app-fix"), at("other"), at("app/.claude/worktrees/b"));
        for p in [&nested, &linked, &other] {
            std::fs::create_dir_all(p).unwrap();
        }
        let repo = |p: &PathBuf, origin: Origin| LaneSeed { origin, ..folder_seed(p.clone(), "P", "repo", false) };
        engine.seeds = vec![repo(&root, Origin::Main), repo(&nested, Origin::ClaudeApp), repo(&gone, Origin::ClaudeApp), repo(&linked, Origin::Main), repo(&other, Origin::Main)];
        for p in [&root, &nested, &gone, &linked] {
            engine.git.lane_checkout.insert(p.clone(), root.clone());
        }
        engine.git.lane_checkout.insert(other.clone(), other.clone());

        // A busy worktree runs git right away on a drop; quiet worktrees defer to `Drops::due`.
        engine.git.drops.on_change(nested.clone(), Instant::now());
        let rest = engine.git.on_dropped(&engine.seeds, &engine.published, vec![root.clone(), PathBuf::from("/records"), root.clone()]);
        assert_eq!(rest, vec![PathBuf::from("/records"), gone.clone()], "a harness's folder and a worktree that's gone are handed back");
        let running: BTreeSet<&PathBuf> = [&root, &nested, &gone, &linked, &other].into_iter().filter(|p| engine.git.queue.request((*p).clone(), Instant::now()) == Verdict::Running).collect();
        assert_eq!(running, [&nested].into(), "only the busy worktree runs immediately");
        assert!(engine.git.drops.next_due().is_some(), "quiet worktrees are scheduled in Drops");

        // A build overflows the watcher again: nothing more yet; busy owes at 30 s, quiet at 10 min.
        engine.git.queue = GitQueue::default();
        assert_eq!(engine.git.on_dropped(&engine.seeds, &engine.published, vec![root.clone()]), vec![gone]);
        assert_eq!(engine.git.queue.running(), 0);
        let due_busy: BTreeSet<PathBuf> = engine.git.drops.due(Instant::now() + throttle::DROPPED_BUSY_EVERY).into_iter().collect();
        assert_eq!(due_busy, [nested].into(), "busy worktree's owed run fires at 30 s");
        let due_quiet: BTreeSet<PathBuf> = engine.git.drops.due(Instant::now() + throttle::DROPPED_QUIET_EVERY).into_iter().collect();
        assert_eq!(due_quiet, [root, linked].into(), "quiet worktrees (including linked outside root, excluding other repo and gone) sweep at 10 min");
        let _ = std::fs::remove_dir_all(&work);
    }

    /// A worktree deleted while the watcher dropped its events leaves the board: the drop hands it
    /// to the batch, which reads the repos again for it.
    #[test]
    fn a_worktree_gone_while_events_were_dropped_has_the_repos_read_again() {
        use super::*;
        let (tx, _rx) = channel();
        let mut engine = Engine::new(Box::new(|_| {}), tx, Arc::default());
        let gone = PathBuf::from("/nowhere/codealong-gone-worktree");
        engine.seeds = vec![LaneSeed { origin: Origin::Main, ..folder_seed(gone.clone(), "P", "repo", false) }];
        let rest = engine.git.on_dropped(&engine.seeds, &engine.published, vec![gone.clone()]);
        assert_eq!(rest, vec![gone.clone()]);
        let mut batch = FsBatch::new(&engine.seeds);
        assert!(matches!(engine.classify_repo_path(&gone, &mut batch), RepoEvent::Worktrees));
    }

    /// Dropping FSEvents on `config::support_dir()` hands the folder path (not individual file
    /// paths) to `apply_fs`. An edit made to `config.toml` while events were dropped must still
    /// reload, while a drop with no change must leave `dirty` untouched.
    #[test]
    fn dropped_events_on_support_dir_reload_changed_config_without_spurious_dirty() {
        use super::*;
        let Some(own) = std::env::var_os("CODEALONG_TEST_HOME") else {
            let home = std::env::temp_dir().join(format!("codealong-drop-support-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&home);
            std::fs::create_dir_all(&home).unwrap();
            let run = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["engine::watch::tests::dropped_events_on_support_dir_reload_changed_config_without_spurious_dirty", "--exact", "--nocapture"])
                .env("HOME", &home)
                .env("USERPROFILE", &home)
                .env("APPDATA", home.join("AppData"))
                .env_remove("XDG_CONFIG_HOME")
                .env("CODEALONG_TEST_HOME", &home)
                .output()
                .unwrap();
            let ran = home.join("ran").exists();
            let _ = std::fs::remove_dir_all(&home);
            assert!(
                run.status.success() && ran,
                "{}{}",
                String::from_utf8_lossy(&run.stdout),
                String::from_utf8_lossy(&run.stderr)
            );
            return;
        };
        assert_eq!(crate::util::home(), PathBuf::from(own), "never the real home folder");
        let support = config::support_dir();
        std::fs::create_dir_all(&support).unwrap();
        std::fs::write(config::config_path(), "[appearance]\nzoom = 100\n").unwrap();

        let (tx, _rx) = channel();
        let mut engine = Engine::new(Box::new(|_| {}), tx, Arc::default());
        engine.load_config();
        assert_eq!(engine.cfg.appearance.zoom, 100);
        engine.dirty = false;

        // Steady-state dropped event on support_dir when nothing changed must not dirty the board.
        let rest = engine.git.on_dropped(&engine.seeds, &engine.published, vec![support.clone()]);
        assert_eq!(rest, vec![support.clone()]);
        engine.apply_fs(rest);
        assert!(!engine.dirty, "unchanged config.toml should not mark engine dirty on dropped events");

        // Edit config.toml while FSEvents drops events -> handing support_dir to apply_fs reloads it.
        std::fs::write(config::config_path(), "[appearance]\nzoom = 125\n").unwrap();
        let rest = engine.git.on_dropped(&engine.seeds, &engine.published, vec![support.clone()]);
        engine.apply_fs(rest);
        assert_eq!(engine.cfg.appearance.zoom, 125);
        assert!(engine.dirty);
        std::fs::write(crate::util::home().join("ran"), "").unwrap();
    }

    /// A build in one repo overflows its own stream on macOS, not the others' nor the records'.
    #[test]
    fn each_repo_has_a_stream_of_its_own_where_one_drops_events_for_all_it_watches() {
        use super::*;
        use crate::os::{as_if, Os};
        let deep = |p: &str| (PathBuf::from(p), RecursiveMode::Recursive);
        let (records, repos) = (vec![deep("/h/.claude/projects"), deep("/h/.codex/sessions")], vec![deep("/p/atlas"), deep("/p/kestrel")]);
        let groups = |os| as_if(os, || streams_for(records.clone(), repos.clone()));
        assert_eq!(groups(Os::MacOs), vec![records.clone(), vec![repos[0].clone()], vec![repos[1].clone()]]);
        assert_eq!(groups(Os::Linux), vec![[records.clone(), repos.clone()].concat()]);
    }

    /// A rescan leaves the streams alone whose folders are as they were, and starts one afresh for
    /// a folder deleted and made again.
    #[test]
    fn a_stream_goes_on_while_its_folders_are_the_ones_it_was_started_for() {
        use super::*;
        use crate::os::{as_if, Os};
        let folder = |p: &str| vec![(PathBuf::from(p), RecursiveMode::Recursive)];
        let at = |s: u64| vec![Some(SystemTime::UNIX_EPOCH + Duration::from_secs(s))];
        let (atlas, kestrel) = (folder("/p/atlas"), folder("/p/kestrel"));
        as_if(Os::MacOs, || {
            assert!(goes_on((&atlas, &at(1)), (&atlas, &at(1))));
            assert!(!goes_on((&atlas, &at(1)), (&kestrel, &at(1))));
            assert!(!goes_on((&atlas, &at(1)), (&atlas, &at(2))), "made again");
            assert!(!goes_on((&atlas, &[None]), (&atlas, &[None])), "not known to be the same");
            assert!(!goes_on((&atlas, &[]), (&atlas, &at(1))), "one that missed a folder");
        });
        assert!(!as_if(Os::Linux, || goes_on((&atlas, &at(1)), (&atlas, &at(1)))));
    }

    #[test]
    fn batch_watch_adds_all_paths_at_once_and_skips_failing_ones() {
        use super::*;
        use notify::{Error, PathOp, UpdatePathsError, WatcherKind};

        struct FakeWatcher {
            calls: usize,
            watched: Vec<(PathBuf, RecursiveMode)>,
            fail_on: Option<PathBuf>,
            fail_start: bool,
        }

        impl Watcher for FakeWatcher {
            fn new<F: notify::EventHandler>(_event_handler: F, _config: notify::Config) -> notify::Result<Self> {
                unreachable!()
            }
            fn watch(&mut self, _path: &Path, _mode: RecursiveMode) -> notify::Result<()> {
                unreachable!()
            }
            fn unwatch(&mut self, _path: &Path) -> notify::Result<()> {
                unreachable!()
            }
            fn update_paths(&mut self, ops: Vec<PathOp>) -> std::result::Result<(), UpdatePathsError> {
                self.calls += 1;
                let mut iter = ops.into_iter();
                while let Some(op) = iter.next() {
                    if let PathOp::Watch(path, cfg) = op {
                        if self.fail_on.as_ref() == Some(&path) {
                            return Err(UpdatePathsError::new(
                                Error::path_not_found(),
                                Some(PathOp::Watch(path, cfg)),
                                iter.collect(),
                            ));
                        }
                        self.watched.push((path, cfg.recursive_mode()));
                    }
                }
                if self.fail_start {
                    return Err(UpdatePathsError::new(Error::generic("stream failed"), None, Vec::new()));
                }
                Ok(())
            }
            fn kind() -> WatcherKind {
                WatcherKind::NullWatcher
            }
        }

        // All paths go in one batch call.
        let mut w = FakeWatcher { calls: 0, watched: Vec::new(), fail_on: None, fail_start: false };
        let paths = vec![
            (PathBuf::from("/a"), RecursiveMode::NonRecursive),
            (PathBuf::from("/b"), RecursiveMode::Recursive),
        ];
        assert_eq!(watch_paths(&mut w, paths).0, 0);
        assert_eq!(w.calls, 1);
        assert_eq!(w.watched, vec![(PathBuf::from("/a"), RecursiveMode::NonRecursive), (PathBuf::from("/b"), RecursiveMode::Recursive)]);

        // A failing path is counted and the remaining paths are still watched.
        let mut w = FakeWatcher { calls: 0, watched: Vec::new(), fail_on: Some(PathBuf::from("/bad")), fail_start: false };
        let paths = vec![
            (PathBuf::from("/a"), RecursiveMode::Recursive),
            (PathBuf::from("/bad"), RecursiveMode::Recursive),
            (PathBuf::from("/c"), RecursiveMode::NonRecursive),
        ];
        let (failed, start_err) = watch_paths(&mut w, paths);
        assert_eq!(failed, 1);
        assert!(start_err.is_none());
        assert_eq!(w.calls, 2);
        assert_eq!(w.watched, vec![(PathBuf::from("/a"), RecursiveMode::Recursive), (PathBuf::from("/c"), RecursiveMode::NonRecursive)]);

        // A backend start failure (origin: None) reports the error instead of looping.
        let mut w = FakeWatcher { calls: 0, watched: Vec::new(), fail_on: None, fail_start: true };
        let (failed, start_err) = watch_paths(&mut w, vec![(PathBuf::from("/a"), RecursiveMode::Recursive)]);
        assert_eq!(failed, 0);
        assert!(start_err.is_some());
        assert_eq!(w.calls, 1);
    }

    mod ref_tests {
        use super::super::*;

        struct RefHarness {
            _dir: crate::fixtures::Scratch,
            engine: Engine,
            msg_rx: Receiver<Msg>,
            jobs_rx: Receiver<GitJob>,
            root: PathBuf,
            git_dir: PathBuf,
            worktrees: Vec<PathBuf>,
        }

        impl RefHarness {
            fn new(name: &str, init_args: &[&str]) -> RefHarness {
                let dir = crate::fixtures::scratch(name);
                let root = dir.join("main");
                std::fs::create_dir_all(&root).unwrap();
                let root = dunce::canonicalize(&root).unwrap_or(root);
                Self::git_in(&root, &["init", "-q", "-b", "main"].into_iter().chain(init_args.iter().copied()).collect::<Vec<_>>());
                Self::git_in(&root, &["remote", "add", "origin", "https://github.com/acme/repo.git"]);
                std::fs::write(root.join("base.txt"), "v1\n").unwrap();
                Self::git_in(&root, &["add", "."]);
                Self::git_in(&root, &["commit", "-qm", "initial"]);
                let head = Self::git_in(&root, &["rev-parse", "HEAD"]);
                Self::git_in(&root, &["update-ref", "refs/remotes/origin/main", &head]);
                Self::git_in(&root, &["symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/main"]);
                Self::git_in(&root, &["branch", "--set-upstream-to=origin/main", "main"]);
                let (tx, msg_rx) = channel();
                let mut engine = Engine::new(Box::new(|_| {}), tx, Arc::default());
                let (jobs_tx, jobs_rx) = channel::<GitJob>();
                engine.git.jobs = jobs_tx;
                let git_dir = root.join(".git");
                RefHarness { _dir: dir, engine, msg_rx, jobs_rx, root, git_dir, worktrees: vec![] }
            }

        fn git_in(dir: &Path, args: &[&str]) -> String {
            let out = std::process::Command::new("git")
                .args(["-c", "user.name=T", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"])
                .args(args)
                .current_dir(dir)
                .output()
                .unwrap();
            assert!(out.status.success(), "git {args:?} in {}: {}", dir.display(), String::from_utf8_lossy(&out.stderr));
            String::from_utf8(out.stdout).unwrap().trim().to_string()
        }

        fn add_worktree(&self, folder: &str, branch: Option<&str>, start_point: &str) -> PathBuf {
            let path = self.root.parent().unwrap().join(folder);
            match branch {
                Some(b) => Self::git_in(&self.root, &["worktree", "add", "-q", "-b", b, path.to_str().unwrap(), start_point]),
                None => Self::git_in(&self.root, &["worktree", "add", "-q", "--detach", path.to_str().unwrap(), start_point]),
            };
            path
        }

        fn load(&mut self) {
            let checkout = repos::load_checkout(&self.root).expect("load checkout");
            let base = repos::default_branch(&checkout);
            let wts = repos::list_worktrees(&checkout);
            self.engine.git.checkouts = vec![("P".into(), checkout.clone())];
            self.engine.git.default_branch.insert(self.root.clone(), base.clone());
            self.engine.seeds.clear();
            self.engine.git.gitdir_to_lane.clear();
            self.engine.git.lane_base.clear();
            self.engine.git.lane_checkout.clear();
            self.worktrees.clear();
            for wt in wts {
                let p = dunce::canonicalize(&wt.path).unwrap_or(wt.path);
                if p != self.root {
                    if let Some(gd) = repos::linked_gitdir(&p) {
                        self.engine.git.gitdir_to_lane.insert(gd, p.clone());
                    }
                }
                self.engine.git.lane_base.insert(p.clone(), base.clone());
                self.engine.git.lane_checkout.insert(p.clone(), self.root.clone());
                self.engine.seeds.push(LaneSeed {
                    origin: if p == self.root { Origin::Main } else { Origin::Other },
                    branch: wt.branch,
                    head: wt.head,
                    default_branch: Some("main".into()),
                    repo_slug: Some("acme/repo".into()),
                    ..folder_seed(p.clone(), "P", "repo", false)
                });
                self.worktrees.push(p);
            }
            let reftables = self.engine.git.checkout_refs.on_repos(&self.engine.git.checkouts, &self.engine.seeds, &self.engine.git.lane_checkout, &self.engine.git.default_branch);
            for root in reftables {
                self.engine.git.request_checkout_git(&self.engine.seeds, root, CheckoutAsk { seed_snapshot: true, ..CheckoutAsk::default() });
            }
            // Run initial git::status in every worktree and drain any startup reftable seed.
            let targets = self.worktrees.clone();
            for wt in targets {
                let info = git::status(&wt, base.as_deref());
                self.engine.on_git(wt, Some(info));
            }
            self.drain();
            // Clear initial team_files state so tests can assert exactly when `on_refs_moved` fires.
            let _ = self.take_team_files_due();
        }

        /// Runs every queued lane/checkout git job synchronously and returns `(lanes_run, checkout_jobs_run)`.
        fn drain(&mut self) -> (BTreeSet<PathBuf>, usize) {
            let mut lanes = BTreeSet::new();
            let mut checkout_jobs = 0;
            // Reset per-worktree spacing so tests don't sleep 1.5 s between steps.
            while let Ok(job) = self.jobs_rx.try_recv() {
                match job {
                    GitJob::Lane(path, base) => {
                        lanes.insert(path.clone());
                        let info = git::status(&path, base.as_deref());
                        self.engine.on_git(path, Some(info));
                    }
                    GitJob::Checkout(cjob) => {
                        checkout_jobs += 1;
                        let root = match &cjob {
                            CheckoutJob::Snapshot { root, .. } | CheckoutJob::DefaultBranch { root, .. } | CheckoutJob::RemoteMatch { root, .. } => root.clone(),
                        };
                        let res = run_checkout_job(cjob);
                        self.engine.on_checkout_git(root, Some(res));
                    }
                }
            }
            // Clear cooldown timestamps so the next assertion can trigger the same worktree immediately.
            self.engine.git.queue = GitQueue::default();
            (lanes, checkout_jobs)
        }

        fn fire(&mut self, paths: Vec<PathBuf>) -> (BTreeSet<PathBuf>, usize) {
            self.engine.apply_fs(paths);
            self.drain()
        }

        fn assert_all_match_fresh(&self) {
            let base = self.engine.git.default_branch.get(&self.root).cloned().flatten();
            for wt in &self.worktrees {
                let fresh = git::status(wt, base.as_deref());
                assert_eq!(self.engine.git.info.get(wt), Some(&fresh), "stale GitInfo for {}", wt.display());
            }
        }

        fn take_team_files_due(&mut self) -> bool {
            let asks = self.engine.team_file_asks();
            let due = !asks.is_empty();
            if due {
                let answers: Vec<teamfile::Answer> = asks.iter().map(teamfile::read).collect();
                self.engine.team_files.on_read(Some(answers));
            }
            due
        }
    }

    #[test]
    fn local_branch_commit_refreshes_only_its_worktree_and_local_trackers() {
        let mut h = RefHarness::new("ref-local-branch", &[]);
        let wt_a = h.add_worktree("wt-a", Some("feat-a"), "main");
        let wt_b = h.add_worktree("wt-b", Some("feat-b"), "main");
        let wt_track = h.add_worktree("wt-track", Some("child"), "feat-a");
        RefHarness::git_in(&wt_track, &["branch", "--set-upstream-to=feat-a", "child"]);
        let wt_det = h.add_worktree("wt-det", None, "main");
        h.load();

        // Commit on feat-a -> refreshes ONLY wt_a and wt_track (which tracks local feat-a),
        // NOT main, wt_b, or wt_det, and does not trigger team_files.
        std::fs::write(wt_a.join("a.txt"), "1\n").unwrap();
        RefHarness::git_in(&wt_a, &["add", "."]);
        RefHarness::git_in(&wt_a, &["commit", "-qm", "a1"]);
        let (lanes, cjobs) = h.fire(vec![h.git_dir.join("refs/heads/feat-a")]);
        assert_eq!(lanes, BTreeSet::from([wt_a.clone(), wt_track.clone()]));
        assert_eq!(cjobs, 0);
        assert!(!h.take_team_files_due(), "local commit must not re-read team files");
        h.assert_all_match_fresh();

        // Duplicate FSEvents delivery for the same commit -> 0 runs, 0 git processes.
        git::reset_test_runs();
        let (lanes, cjobs) = h.fire(vec![h.git_dir.join("refs/heads/feat-a")]);
        assert!(lanes.is_empty() && cjobs == 0 && git::test_runs() == 0, "duplicate loose local ref skipped");

        // Unchecked-out local branch -> 0 runs, 0 git processes.
        RefHarness::git_in(&h.root, &["branch", "unused", "feat-a"]);
        git::reset_test_runs();
        let (lanes, cjobs) = h.fire(vec![h.git_dir.join("refs/heads/unused")]);
        assert!(lanes.is_empty() && cjobs == 0 && git::test_runs() == 0, "unchecked-out local branch refreshes nothing");

        // Branch switch in wt_b (`HEAD` + new ref) updates lane_branch immediately, and a follow-up
        // commit on the new branch refreshes ONLY wt_b.
        RefHarness::git_in(&wt_b, &["checkout", "-qb", "feat-b2"]);
        let admin_b = repos::linked_gitdir(&wt_b).unwrap();
        let (lanes, _) = h.fire(vec![admin_b.join("HEAD"), h.git_dir.join("refs/heads/feat-b2")]);
        assert_eq!(lanes, BTreeSet::from([wt_b.clone()]));

        std::fs::write(wt_b.join("b.txt"), "1\n").unwrap();
        RefHarness::git_in(&wt_b, &["add", "."]);
        RefHarness::git_in(&wt_b, &["commit", "-qm", "b1"]);
        let (lanes, cjobs) = h.fire(vec![h.git_dir.join("refs/heads/feat-b2")]);
        assert_eq!(lanes, BTreeSet::from([wt_b.clone()]));
        assert_eq!(cjobs, 0);
        assert!(!lanes.contains(&h.root) && !lanes.contains(&wt_a) && !lanes.contains(&wt_det));
        h.assert_all_match_fresh();
    }

    #[test]
    fn default_branch_fast_forward_patches_unaffected_and_refreshes_merged_overlapping_or_force_pushed() {
        let mut h = RefHarness::new("ref-default-branch", &[]);
        let wt_pushed = h.add_worktree("wt-pushed", Some("feat-pushed"), "main");
        std::fs::write(wt_pushed.join("p.txt"), "p\n").unwrap();
        RefHarness::git_in(&wt_pushed, &["add", "."]);
        RefHarness::git_in(&wt_pushed, &["commit", "-qm", "p"]);
        let p_oid = RefHarness::git_in(&wt_pushed, &["rev-parse", "HEAD"]);
        RefHarness::git_in(&h.root, &["update-ref", "refs/remotes/origin/feat-pushed", &p_oid]);
        RefHarness::git_in(&wt_pushed, &["branch", "--set-upstream-to=origin/feat-pushed", "feat-pushed"]);

        let wt_disjoint = h.add_worktree("wt-disjoint", Some("feat-disjoint"), "main");
        std::fs::write(wt_disjoint.join("disjoint.txt"), "d\n").unwrap();
        RefHarness::git_in(&wt_disjoint, &["add", "."]);
        RefHarness::git_in(&wt_disjoint, &["commit", "-qm", "d"]);

        let wt_squash = h.add_worktree("wt-squash", Some("feat-squash"), "main");
        std::fs::write(wt_squash.join("squash.txt"), "s\n").unwrap();
        RefHarness::git_in(&wt_squash, &["add", "."]);
        RefHarness::git_in(&wt_squash, &["commit", "-qm", "s"]);

        let wt_merged = h.add_worktree("wt-merged", Some("feat-merged"), "main");
        std::fs::write(wt_merged.join("merged.txt"), "m\n").unwrap();
        RefHarness::git_in(&wt_merged, &["add", "."]);
        RefHarness::git_in(&wt_merged, &["commit", "-qm", "m"]);

        // Two-file unpushed branch: only part1 (`squash.txt`) lands in move 1, part2 lands in move 2.
        let wt_two_file = h.add_worktree("wt-two-file", Some("feat-two-file"), "main");
        std::fs::write(wt_two_file.join("squash.txt"), "s\n").unwrap();
        std::fs::write(wt_two_file.join("part2.txt"), "p2\n").unwrap();
        RefHarness::git_in(&wt_two_file, &["add", "."]);
        RefHarness::git_in(&wt_two_file, &["commit", "-qm", "two-file"]);

        // Detached at base (base_ahead == 0 -> patched in place) vs detached with commits (refreshed).
        let wt_det_base = h.add_worktree("wt-det-base", None, "main");
        let wt_det_ahead = h.add_worktree("wt-det-ahead", None, "main");
        std::fs::write(wt_det_ahead.join("det.txt"), "det\n").unwrap();
        RefHarness::git_in(&wt_det_ahead, &["add", "."]);
        RefHarness::git_in(&wt_det_ahead, &["commit", "-qm", "det-ahead"]);
        h.load();
        assert_eq!(h.engine.git.info[&wt_squash].unpushed, Some(1));
        assert_eq!(h.engine.git.info[&wt_two_file].unpushed, Some(1));
        assert_eq!(h.engine.git.info[&wt_merged].base_ahead, Some(1));

        // Fast-forward origin/main (merges feat-merged + squash-lands squash.txt + other.txt).
        let tmp = h.add_worktree("wt-tmp", Some("advance"), "feat-merged");
        std::fs::write(tmp.join("squash.txt"), "s\n").unwrap();
        std::fs::write(tmp.join("other.txt"), "o\n").unwrap();
        RefHarness::git_in(&tmp, &["add", "."]);
        RefHarness::git_in(&tmp, &["commit", "-qm", "land"]);
        let new_base = RefHarness::git_in(&tmp, &["rev-parse", "HEAD"]);
        RefHarness::git_in(&h.root, &["worktree", "remove", "--force", tmp.to_str().unwrap()]);
        RefHarness::git_in(&h.root, &["branch", "-D", "advance"]);
        RefHarness::git_in(&h.root, &["update-ref", "refs/remotes/origin/main", &new_base]);

        let (lanes, cjobs) = h.fire(vec![h.git_dir.join("refs/remotes/origin/main")]);
        assert_eq!(cjobs, 1, "one checkout-level for-each-ref pass");
        assert!(h.take_team_files_due(), "origin/main move notifies team_files");
        // Unaffected main, wt_pushed, wt_disjoint, wt_det_base, AND wt_two_file (whose part2.txt
        // still differs!) were patched in place (0 per-worktree status runs).
        assert_eq!(lanes, BTreeSet::from([wt_merged.clone(), wt_squash.clone(), wt_det_ahead.clone()]));
        assert_eq!(h.engine.git.info[&h.root].base_behind, Some(2));
        assert_eq!(h.engine.git.info[&h.root].behind, 2, "main tracks origin/main so behind updates too");
        assert_eq!(h.engine.git.info[&wt_pushed].base_behind, Some(2));
        assert_eq!(h.engine.git.info[&wt_disjoint].base_behind, Some(2));
        assert_eq!(h.engine.git.info[&wt_two_file].base_behind, Some(2));
        assert_eq!(h.engine.git.info[&wt_det_base].base_behind, Some(2), "detached at base patched in place");
        assert_eq!(h.engine.git.info[&wt_squash].unpushed, Some(0), "squash-landed worktree refreshed");
        assert_eq!(h.engine.git.info[&wt_merged].base_ahead, Some(0), "merged worktree refreshed");
        h.assert_all_match_fresh();

        // Duplicate FSEvents delivery for unchanged origin/main -> 0 jobs, 0 worktrees.
        let (lanes, cjobs) = h.fire(vec![h.git_dir.join("refs/remotes/origin/main")]);
        assert!(lanes.is_empty() && cjobs == 0, "duplicate origin/main skipped");

        // Move 2: land `part2.txt` on origin/main AND simulate an in-flight git::status on
        // wt_disjoint -> wt_two_file MUST now be refreshed (watch_files emptied across the two
        // moves!) so its `unpushed` drops to 0, and in-flight wt_disjoint must be queued, not patched.
        assert_eq!(h.engine.git.queue.request(wt_disjoint.clone(), Instant::now()), Verdict::Run);
        let tmp = h.add_worktree("wt-tmp2", Some("advance2"), &new_base);
        std::fs::write(tmp.join("part2.txt"), "p2\n").unwrap();
        RefHarness::git_in(&tmp, &["add", "."]);
        RefHarness::git_in(&tmp, &["commit", "-qm", "land2"]);
        let new_base2 = RefHarness::git_in(&tmp, &["rev-parse", "HEAD"]);
        RefHarness::git_in(&h.root, &["worktree", "remove", "--force", tmp.to_str().unwrap()]);
        RefHarness::git_in(&h.root, &["branch", "-D", "advance2"]);
        RefHarness::git_in(&h.root, &["update-ref", "refs/remotes/origin/main", &new_base2]);

        h.engine.apply_fs(vec![h.git_dir.join("refs/remotes/origin/main")]);
        // Drain checkout job first while wt_disjoint is still marked running.
        let cjob = match h.jobs_rx.try_recv().unwrap() {
            GitJob::Checkout(j) => j,
            GitJob::Lane(..) => panic!("expected checkout job"),
        };
        let res = run_checkout_job(cjob);
        h.engine.on_checkout_git(h.root.clone(), Some(res));
        // Finishing the stale in-flight run on wt_disjoint must immediately re-queue wt_disjoint.
        assert!(h.engine.git.queue.done(&wt_disjoint, Instant::now()), "in-flight worktree must be marked pending");
        h.engine.git.queue_git(wt_disjoint.clone());
        for due in h.engine.git.queue.due(Instant::now() + Duration::from_secs(10)) {
            h.engine.git.send_git(due);
        }
        let (lanes, _) = h.drain();
        assert!(lanes.contains(&wt_disjoint), "in-flight worktree re-run after completion");
        assert!(lanes.contains(&wt_two_file), "two-step squash-landed worktree refreshed on move 2");
        assert_eq!(h.engine.git.info[&wt_two_file].unpushed, Some(0), "two-step squash-landed unpushed cleared");
        assert!(!lanes.contains(&wt_det_base) && !lanes.contains(&wt_pushed) && !lanes.contains(&h.root));
        h.assert_all_match_fresh();

        // Force-push origin/main to a diverged commit -> falls back to refreshing all worktrees.
        let tmp = h.add_worktree("wt-div", Some("div"), "main");
        std::fs::write(tmp.join("div.txt"), "div\n").unwrap();
        RefHarness::git_in(&tmp, &["add", "."]);
        RefHarness::git_in(&tmp, &["commit", "-qm", "diverged"]);
        let div_oid = RefHarness::git_in(&tmp, &["rev-parse", "HEAD"]);
        RefHarness::git_in(&h.root, &["worktree", "remove", "--force", tmp.to_str().unwrap()]);
        RefHarness::git_in(&h.root, &["branch", "-D", "div"]);
        RefHarness::git_in(&h.root, &["update-ref", "refs/remotes/origin/main", &div_oid]);

        let (lanes, cjobs) = h.fire(vec![h.git_dir.join("refs/remotes/origin/main")]);
        assert_eq!(cjobs, 1);
        assert_eq!(lanes, h.worktrees.iter().cloned().collect::<BTreeSet<_>>(), "force-push refreshes all worktrees");
        h.assert_all_match_fresh();
    }

    #[test]
    fn non_default_remote_refs_refresh_only_affected_worktrees() {
        let mut h = RefHarness::new("ref-remote-branch", &[]);
        let wt_synced = h.add_worktree("wt-synced", Some("synced"), "main");
        std::fs::write(wt_synced.join("sy.txt"), "1\n").unwrap();
        RefHarness::git_in(&wt_synced, &["add", "."]);
        RefHarness::git_in(&wt_synced, &["commit", "-qm", "sy"]);
        let sy_oid = RefHarness::git_in(&wt_synced, &["rev-parse", "HEAD"]);
        RefHarness::git_in(&h.root, &["update-ref", "refs/remotes/origin/synced", &sy_oid]);
        RefHarness::git_in(&wt_synced, &["branch", "--set-upstream-to=origin/synced", "synced"]);

        let wt_a = h.add_worktree("wt-a", Some("feat-a"), "main");
        std::fs::write(wt_a.join("a.txt"), "1\n").unwrap();
        RefHarness::git_in(&wt_a, &["add", "."]);
        RefHarness::git_in(&wt_a, &["commit", "-qm", "a1"]);
        let a1 = RefHarness::git_in(&wt_a, &["rev-parse", "HEAD"]);
        RefHarness::git_in(&h.root, &["update-ref", "refs/remotes/origin/feat-a", &a1]);
        RefHarness::git_in(&wt_a, &["branch", "--set-upstream-to=origin/feat-a", "feat-a"]);
        std::fs::write(wt_a.join("a.txt"), "2\n").unwrap();
        RefHarness::git_in(&wt_a, &["commit", "-qam", "a2"]);
        let a2 = RefHarness::git_in(&wt_a, &["rev-parse", "HEAD"]);

        let wt_b = h.add_worktree("wt-b", Some("feat-b"), "main");
        std::fs::write(wt_b.join("b.txt"), "1\n").unwrap();
        RefHarness::git_in(&wt_b, &["add", "."]);
        RefHarness::git_in(&wt_b, &["commit", "-qm", "b1"]);
        let b1 = RefHarness::git_in(&wt_b, &["rev-parse", "HEAD"]);

        // Pushed to its own same-named remote (`git push origin HEAD` without `-u`): Group B.
        let wt_pushed_nou = h.add_worktree("wt-pushed-nou", Some("pushed-nou"), "main");
        std::fs::write(wt_pushed_nou.join("nou.txt"), "1\n").unwrap();
        RefHarness::git_in(&wt_pushed_nou, &["add", "."]);
        RefHarness::git_in(&wt_pushed_nou, &["commit", "-qm", "nou"]);
        let nou_oid = RefHarness::git_in(&wt_pushed_nou, &["rev-parse", "HEAD"]);
        RefHarness::git_in(&h.root, &["update-ref", "refs/remotes/origin/pushed-nou", &nou_oid]);

        let wt_alias = h.add_worktree("wt-alias", Some("feat-alias"), "main");
        std::fs::write(wt_alias.join("al.txt"), "1\n").unwrap();
        RefHarness::git_in(&wt_alias, &["add", "."]);
        RefHarness::git_in(&wt_alias, &["commit", "-qm", "al1"]);
        let al1 = RefHarness::git_in(&wt_alias, &["rev-parse", "HEAD"]);
        RefHarness::git_in(&h.root, &["update-ref", "refs/remotes/origin/custom-alias", &al1]);

        h.load();
        assert_eq!(h.engine.git.info[&wt_pushed_nou].unpushed, Some(0), "pushed without -u");
        assert_eq!(h.engine.git.info[&wt_alias].unpushed, Some(0), "covered by origin/custom-alias");

        // Push feat-a -> refreshes wt_a (Group A) and wt_alias (relies on another remote), NOT
        // main, wt_synced, or wt_pushed_nou (Group B), and NOT wt_b (RemoteMatch, disjoint).
        RefHarness::git_in(&h.root, &["update-ref", "refs/remotes/origin/feat-a", &a2]);
        let (lanes, cjobs) = h.fire(vec![h.git_dir.join("refs/remotes/origin/feat-a")]);
        assert_eq!(lanes, BTreeSet::from([wt_a.clone(), wt_alias.clone()]));
        assert_eq!(cjobs, 1, "one RemoteMatch checkout check for wt_b");
        assert!(!h.take_team_files_due(), "feature push does not notify team_files");
        h.assert_all_match_fresh();

        // Duplicate push notification -> 0 runs, 0 checkout jobs.
        let (lanes, cjobs) = h.fire(vec![h.git_dir.join("refs/remotes/origin/feat-a")]);
        assert!(lanes.is_empty() && cjobs == 0);

        // Delete origin/custom-alias -> refreshes wt_alias (unpushed goes 0 -> 1), NOT main,
        // wt_synced, wt_pushed_nou, wt_a, or wt_b, with 0 RemoteMatch checkout jobs.
        RefHarness::git_in(&h.root, &["update-ref", "-d", "refs/remotes/origin/custom-alias"]);
        let (lanes, cjobs) = h.fire(vec![h.git_dir.join("refs/remotes/origin/custom-alias")]);
        assert_eq!(lanes, BTreeSet::from([wt_alias.clone()]));
        assert_eq!(cjobs, 0, "deletion needs no RemoteMatch check");
        assert_eq!(h.engine.git.info[&wt_alias].unpushed, Some(1));
        h.assert_all_match_fresh();

        // Merge queue ref created then deleted (when no worktree relies on an unnamed remote):
        // 0 worktrees refreshed for either!
        let base_oid = RefHarness::git_in(&h.root, &["rev-parse", "origin/main"]);
        RefHarness::git_in(&h.root, &["update-ref", "refs/remotes/origin/gh-readonly-queue/main/pr-42", &base_oid]);
        let (lanes, _) = h.fire(vec![h.git_dir.join("refs/remotes/origin/gh-readonly-queue/main/pr-42")]);
        assert!(lanes.is_empty(), "merge queue ref at base refreshes 0 worktrees");
        RefHarness::git_in(&h.root, &["update-ref", "-d", "refs/remotes/origin/gh-readonly-queue/main/pr-42"]);
        let (lanes, cjobs) = h.fire(vec![h.git_dir.join("refs/remotes/origin/gh-readonly-queue/main/pr-42")]);
        assert!(lanes.is_empty() && cjobs == 0, "deleting merge queue ref does zero work");

        // Cross-branch push (`local feat-b` pushed to `origin/other-name`) -> RemoteMatch finds
        // feat-b and refreshes ONLY wt_b (not main, wt_synced, wt_pushed_nou, wt_a, or wt_alias).
        RefHarness::git_in(&h.root, &["update-ref", "refs/remotes/origin/other-name", &b1]);
        let (lanes, cjobs) = h.fire(vec![h.git_dir.join("refs/remotes/origin/other-name")]);
        assert_eq!(cjobs, 1);
        assert_eq!(lanes, BTreeSet::from([wt_b.clone()]));
        assert_eq!(h.engine.git.info[&wt_b].unpushed, Some(0));
        h.assert_all_match_fresh();

        // Gone (pruned) upstream: `# branch.upstream origin/gone-up` is still printed by git status,
        // but `# branch.ab` is omitted so `ahead == 0`. It must NOT be treated as synced (Group B)
        // or as `all_unpushed` via `ahead == 0` when its commits are pushed/deleted under another
        // remote name.
        let wt_gone = h.add_worktree("wt-gone", Some("gone-up"), "main");
        std::fs::write(wt_gone.join("gone.txt"), "1\n").unwrap();
        RefHarness::git_in(&wt_gone, &["add", "."]);
        RefHarness::git_in(&wt_gone, &["commit", "-qm", "gone1"]);
        let g1 = RefHarness::git_in(&wt_gone, &["rev-parse", "HEAD"]);
        RefHarness::git_in(&h.root, &["update-ref", "refs/remotes/origin/gone-up", &g1]);
        RefHarness::git_in(&wt_gone, &["branch", "--set-upstream-to=origin/gone-up", "gone-up"]);
        RefHarness::git_in(&h.root, &["update-ref", "-d", "refs/remotes/origin/gone-up"]);
        h.load();
        assert_eq!(h.engine.git.info[&wt_gone].upstream.as_deref(), Some("origin/gone-up"));
        assert_eq!(h.engine.git.info[&wt_gone].ahead, 0, "pruned upstream omits # branch.ab");
        assert!(!git::upstream_present(&wt_gone));
        assert_eq!(h.engine.git.info[&wt_gone].unpushed, Some(1));

        // Pushing wt_gone's commit under another remote name must refresh wt_gone (not skip it in
        // Group B as if its pruned upstream held HEAD).
        RefHarness::git_in(&h.root, &["update-ref", "refs/remotes/origin/re-pushed", &g1]);
        let (lanes, _) = h.fire(vec![h.git_dir.join("refs/remotes/origin/re-pushed")]);
        assert!(lanes.contains(&wt_gone), "pruned upstream must not be skipped as synced");
        assert_eq!(h.engine.git.info[&wt_gone].unpushed, Some(0));
        h.assert_all_match_fresh();

        // Deleting `origin/re-pushed` while `wt_gone` has `unpushed == Some(0)` and gone upstream
        // `ahead == 0` must also refresh `wt_gone` (not treat `unpushed == Some(ahead)` as
        // `all_unpushed`).
        RefHarness::git_in(&h.root, &["update-ref", "-d", "refs/remotes/origin/re-pushed"]);
        let (lanes, _) = h.fire(vec![h.git_dir.join("refs/remotes/origin/re-pushed")]);
        assert!(lanes.contains(&wt_gone), "pruned upstream must not satisfy all_unpushed");
        assert_eq!(h.engine.git.info[&wt_gone].unpushed, Some(1));
        h.assert_all_match_fresh();
    }

    #[test]
    fn ignored_refs_packed_refs_shallow_origin_head_reftable_and_team_files() {
        let mut h = RefHarness::new("ref-special-kinds", &[]);
        let wt_a = h.add_worktree("wt-a", Some("feat-a"), "main");
        let wt_b = h.add_worktree("wt-b", Some("feat-b"), "main");
        h.load();

        // Tags, refs/codealong/*, refs/stash, FETCH_HEAD -> 0 worktrees, 0 checkout jobs, 0 team_files.
        RefHarness::git_in(&h.root, &["tag", "v1.0"]);
        RefHarness::git_in(&h.root, &["update-ref", "refs/codealong/pushed/feat-a", "HEAD"]);
        let (lanes, cjobs) = h.fire(vec![
            h.git_dir.join("refs/tags/v1.0"),
            h.git_dir.join("refs/codealong/pushed/feat-a"),
            h.git_dir.join("refs/stash"),
            h.git_dir.join("FETCH_HEAD"),
        ]);
        assert!(lanes.is_empty() && cjobs == 0);
        assert!(!h.take_team_files_due());

        // Open PR base branch on origin notifies team_files.
        let mut pr = board::fixtures::pr(PrState::Open, 0);
        pr.base_ref = Some("release".into());
        h.engine.github.take(
            github::Answer::Repo("acme/repo".into(), Ok(github::RepoPrs { prs: vec![pr], ..Default::default() }), None),
            &h.engine.seeds,
            Now::real(),
        );
        // Clear any initial due for the newly introduced `release` base branch before testing move.
        let _ = h.take_team_files_due();
        let head = RefHarness::git_in(&h.root, &["rev-parse", "HEAD"]);
        RefHarness::git_in(&h.root, &["update-ref", "refs/remotes/origin/release", &head]);
        let _ = h.fire(vec![h.git_dir.join("refs/remotes/origin/release")]);
        assert!(h.take_team_files_due(), "moving an open PR's base branch notifies team_files");

        // `git pack-refs --all`: first pack builds snapshot (refreshes conservatively once);
        // second unchanged pack refreshes 0 worktrees!
        RefHarness::git_in(&h.root, &["pack-refs", "--all"]);
        let (lanes1, cjobs1) = h.fire(vec![h.git_dir.join("packed-refs"), h.git_dir.join("refs/heads/feat-a")]);
        assert_eq!(cjobs1, 1);
        assert_eq!(lanes1, h.worktrees.iter().cloned().collect::<BTreeSet<_>>());
        let _ = h.take_team_files_due();

        RefHarness::git_in(&h.root, &["pack-refs", "--all"]);
        let (lanes2, cjobs2) = h.fire(vec![h.git_dir.join("packed-refs")]);
        assert_eq!(cjobs2, 1);
        assert!(lanes2.is_empty(), "unchanged packed-refs refreshes 0 worktrees");
        assert!(!h.take_team_files_due());

        // Commit on feat-a then pack-refs without a loose event -> snapshot diff refreshes ONLY wt_a.
        std::fs::write(wt_a.join("a.txt"), "packed\n").unwrap();
        RefHarness::git_in(&wt_a, &["add", "."]);
        RefHarness::git_in(&wt_a, &["commit", "-qm", "packed-a"]);
        RefHarness::git_in(&h.root, &["pack-refs", "--all"]);
        let (lanes3, cjobs3) = h.fire(vec![h.git_dir.join("packed-refs")]);
        assert_eq!(cjobs3, 1);
        assert_eq!(lanes3, BTreeSet::from([wt_a.clone()]));
        assert!(!lanes3.contains(&h.root) && !lanes3.contains(&wt_b));
        h.assert_all_match_fresh();

        // `shallow` refreshes every worktree.
        let (lanes, _) = h.fire(vec![h.git_dir.join("shallow")]);
        assert_eq!(lanes, h.worktrees.iter().cloned().collect::<BTreeSet<_>>());
        assert!(h.take_team_files_due());

        // `refs/remotes/origin/HEAD` clears cached default_branch, rescans repos with `git_all` so
        // existing worktrees refresh against the new default branch (not prematurely against the
        // old base).
        RefHarness::git_in(&h.root, &["update-ref", "refs/remotes/origin/develop", &head]);
        RefHarness::git_in(&h.root, &["symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/develop"]);
        h.engine.cfg = Config {
            scan: vec![h.root.parent().unwrap().to_string_lossy().into_owned()],
            projects: vec![config::ProjectCfg {
                name: "P".into(),
                repos: vec!["github.com/acme/*".into()],
                folders: vec![],
                chrome_profile: None,
                default: None,
                decisions: None,
                routing_prompt: None,
                default_bot: None,
                icon: None,
                env: Default::default(), archive: None,
            }],
            ..Config::default()
        };
        let (lanes_before_rescan, _) = h.fire(vec![h.git_dir.join("refs/remotes/origin/HEAD")]);
        assert!(lanes_before_rescan.is_empty(), "waits for rescan to update lane_base before running git");
        assert!(!h.engine.git.default_branch.contains_key(&h.root));
        let (id, scan) = loop {
            match h.msg_rx.recv_timeout(Duration::from_secs(30)).expect("Msg::Repos arrived") {
                Msg::Repos(id, scan) => break (id, scan),
                _ => continue,
            }
        };
        h.engine.on_repos(id, scan);
        let (lanes_after_rescan, _) = h.drain();
        assert_eq!(lanes_after_rescan, h.worktrees.iter().cloned().collect::<BTreeSet<_>>());
        assert_eq!(h.engine.git.default_branch.get(&h.root).and_then(|b| b.as_deref()), Some("origin/develop"));
        for wt in &h.worktrees {
            assert_eq!(h.engine.git.info[wt].base.as_deref(), Some("origin/develop"));
        }

        // Reftable repo (when installed git supports `--ref-format=reftable`): startup seeds
        // snapshot with 0 worktree refreshes; committing in wt_a refreshes ONLY wt_a.
        let probe = std::process::Command::new("git").args(["init", "--help"]).output().ok();
        let has_reftable = probe.is_some_and(|o| String::from_utf8_lossy(&o.stdout).contains("ref-format"));
        if has_reftable {
            let mut rt = RefHarness::new("ref-reftable", &["--ref-format=reftable"]);
            assert!(rt.git_dir.join("reftable/tables.list").exists());
            let r_a = rt.add_worktree("rt-a", Some("feat-a"), "main");
            let r_b = rt.add_worktree("rt-b", Some("feat-b"), "main");
            rt.load();

            std::fs::write(r_a.join("r.txt"), "1\n").unwrap();
            RefHarness::git_in(&r_a, &["add", "."]);
            RefHarness::git_in(&r_a, &["commit", "-qm", "reftable-a"]);
            let (lanes, cjobs) = rt.fire(vec![rt.git_dir.join("reftable/tables.list")]);
            assert_eq!(cjobs, 1);
            assert_eq!(lanes, BTreeSet::from([r_a.clone()]));
            assert!(!lanes.contains(&rt.root) && !lanes.contains(&r_b));
            rt.assert_all_match_fresh();
        }
    }
    }
}
