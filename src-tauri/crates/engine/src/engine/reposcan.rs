//! The repo scan: the checkouts under the scan roots and their worktrees, as seeds for the
//! board's lanes (`load_repos`), with a lane for every folder a session ran in that no project
//! covers (`stray_seeds`). What it reads in folders it doesn't own goes through held.rs
//! (`RepoReads`), since macOS can hold such a read for a privacy prompt: a read that's held
//! leaves out only its own folder, and the repos are read again once it lands (`rescan_repos`).
//!
//! Startup (`full_scan`) and one-pass snapshots (`pass.rs`) run `load_repos` synchronously because
//! the first board needs its seeds. Every runtime rescan (`rescan_repos`) reads off the engine's
//! thread (`throttle::background`, coordinated by `RepoScanner`) so disk walks and `git worktree
//! list` never hold up the engine thread, and applies the result when `Msg::Repos` lands
//! (`on_repos`).

use super::*;

/// How long it waits for a scan root's walk, which reads many folders (330 ms at that load): one
/// that came in late would leave the board without the root's repos for a moment.
const ROOT_WAIT: Duration = Duration::from_secs(10);

/// Everything the repo scan reads in folders it doesn't own, one kind of read each. macOS can
/// hold any of these reads for a privacy prompt, so each holds up only its own folder (held.rs).
#[derive(Clone)]
pub(super) struct RepoReads {
    /// The checkouts under each scan root.
    roots: Held<Vec<Checkout>>,
    /// The worktree and main checkout each session's folder is in.
    folders: Held<Option<(PathBuf, PathBuf)>>,
    /// Checkouts outside the scan roots that sessions worked in.
    checkouts: Held<Option<Checkout>>,
    /// Each worktree's `.git` file and `.gitignore`.
    worktrees: Held<WorktreeFiles>,
    /// `git worktree list` for one checkout (replaced in tests to avoid spawning git).
    list_worktrees: Arc<dyn Fn(&Checkout) -> Vec<repos::Worktree> + Send + Sync>,
    /// A checkout's default branch ref (replaced in tests to avoid spawning git).
    default_branch: Arc<dyn Fn(&Checkout) -> Option<String> + Send + Sync>,
}

impl RepoReads {
    pub(super) fn new(tx: &Sender<Msg>) -> RepoReads {
        let landed = || {
            let tx = tx.clone();
            move || {
                let _ = tx.send(Msg::Landed);
            }
        };
        RepoReads {
            roots: Held::new("scan root", |root| repos::discover(&[root.to_path_buf()], 3), landed()),
            folders: Held::new("session folder", repos::locate, landed()),
            checkouts: Held::new("checkout", repos::load_checkout, landed()),
            worktrees: Held::new("worktree", read_worktree, landed()),
            list_worktrees: Arc::new(repos::list_worktrees),
            default_branch: Arc::new(repos::default_branch),
        }
    }

    /// The folders whose reads have been out at least `wait`, in order.
    pub(super) fn out_for(&self, wait: Duration) -> Vec<PathBuf> {
        let mut out = self.roots.out_for(wait);
        out.extend(self.folders.out_for(wait));
        out.extend(self.checkouts.out_for(wait));
        out.extend(self.worktrees.out_for(wait));
        out.sort();
        out.dedup();
        out
    }
}

/// Owned snapshot of what a repo scan needs from the engine, so the reading can run on a
/// background thread without touching `Engine`.
struct RepoScanInput {
    home: PathBuf,
    scan: Vec<String>,
    projects: Vec<config::ProjectCfg>,
    cwds: BTreeSet<String>,
    chats: Vec<(PathBuf, &'static str)>,
    own_chats: PathBuf,
    known_bases: HashMap<PathBuf, Option<String>>,
    reads: RepoReads,
}

/// Everything a repo scan read off the engine's thread, handed back in `Msg::Repos` to apply on
/// the engine's thread (`Engine::on_repos`).
pub struct RepoScan {
    codealong_sources: Vec<(PathBuf, Option<String>)>,
    checkouts: Vec<(String, Checkout)>,
    seeds: Vec<LaneSeed>,
    gitdir_to_lane: HashMap<PathBuf, PathBuf>,
    lane_base: HashMap<PathBuf, Option<String>>,
    lane_checkout: HashMap<PathBuf, PathBuf>,
    ignores: HashMap<PathBuf, Gitignore>,
    held_worktrees: HashSet<PathBuf>,
    default_branches: Vec<(PathBuf, Option<String>)>,
    loaded: Duration,
}

/// Extra work owed once a background repo scan lands, beyond updating seeds, queuing git for
/// newly added worktrees, re-watching and refreshing visitors.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct AfterScan {
    /// Queue git in every worktree, not only the new ones (after a config reload or a fall).
    pub(super) git_all: bool,
    /// Poll GitHub in full once the new seeds are in place (after a config reload).
    pub(super) github_poll: bool,
    /// Tell GitHub something changed once the new seeds are in place (after a clone landed).
    pub(super) github_changed: bool,
    /// Search for visitors even if the orphan set didn't change (after a fall).
    pub(super) visitors_again: bool,
    /// Discard a scan already in flight when it lands: config changed under it.
    pub(super) discard_inflight: bool,
}

impl AfterScan {
    fn merge(&mut self, other: AfterScan) {
        self.git_all |= other.git_all;
        self.github_poll |= other.github_poll;
        self.github_changed |= other.github_changed;
        self.visitors_again |= other.visitors_again;
        self.discard_inflight |= other.discard_inflight;
    }
}

/// Minimum and maximum backoff before retrying a failed background repo scan.
const RETRY_BASE: Duration = Duration::from_secs(5);
const RETRY_CAP: Duration = Duration::from_secs(60);

/// Coordinates off-thread repo rescans so at most one scan reads at a time (`Held::read` assumes
/// a single waiting scan) and any number of requests arriving while one is out collapse into at
/// most one follow-up scan once it lands.
#[derive(Default)]
pub(super) struct RepoScanner {
    next_id: u64,
    /// The scan currently reading in the background: its id, what's owed when it lands, and
    /// whether a config reload invalidated its results.
    inflight: Option<(u64, AfterScan, bool)>,
    /// Another rescan was asked for while one was out: whether it must run unconditionally
    /// (`false` when only `place_sessions` asked, which is skipped if the landing scan placed
    /// every session), and the follow-up actions it asked for.
    again: Option<(bool, AfterScan)>,
    /// Follow-up actions from a discarded or failed scan that still must run on the next
    /// successful scan.
    owed: AfterScan,
    /// Linked-worktree admin folders (`.git/worktrees/<name>`) touched while the current scan was
    /// in flight. If the landing scan dropped one that still exists on disk (recreated at the
    /// same path before the scan returned), a follow-up scan picks it up.
    touched_gitdirs: HashSet<PathBuf>,
    /// Consecutive scan failures (worker panic or thread spawn error), for backoff.
    failures: u32,
    /// When the next automatic retry is due after a failed scan.
    retry_at: Option<Instant>,
}

impl RepoScanner {
    /// Asks for a background rescan. Returns `Some(id)` when the engine should start it now, or
    /// `None` when one is already out (the request is noted for when it lands).
    pub(super) fn request(&mut self, after: AfterScan, force: bool) -> Option<u64> {
        if let Some((_, _, discard)) = &mut self.inflight {
            if after.discard_inflight {
                *discard = true;
            }
            let (queued_force, queued_after) = self.again.get_or_insert((false, AfterScan::default()));
            *queued_force |= force;
            queued_after.merge(after);
            return None;
        }
        Some(self.begin(after))
    }

    fn begin(&mut self, mut after: AfterScan) -> u64 {
        after.merge(std::mem::take(&mut self.owed));
        after.discard_inflight = false;
        self.retry_at = None;
        self.touched_gitdirs.clear();
        self.next_id += 1;
        let id = self.next_id;
        self.inflight = Some((id, after, false));
        id
    }

    /// Notes that a linked worktree's admin folder was touched while a scan was in flight.
    pub(super) fn note_gitdir(&mut self, admin: PathBuf) {
        if self.inflight.is_some() {
            self.touched_gitdirs.insert(admin);
        }
    }

    /// Takes the admin folders touched during the scan that just finished.
    pub(super) fn take_touched_gitdirs(&mut self) -> HashSet<PathBuf> {
        std::mem::take(&mut self.touched_gitdirs)
    }

    /// Notes that scan `id` finished (`ok` is false when it panicked or its thread couldn't
    /// start). Returns `Some(after)` when its `RepoScan` should be applied, or `None` when it
    /// fell over, was superseded by a config reload, or doesn't match the in-flight scan.
    pub(super) fn finish(&mut self, id: u64, ok: bool, now: Instant) -> Option<AfterScan> {
        let (cur, after, discard) = self.inflight?;
        if cur != id {
            return None;
        }
        self.inflight = None;
        if !ok {
            // Preserve the failed scan's actions (and any queued while it ran) for the next
            // successful scan, and back off before retrying automatically.
            self.owed.merge(after);
            if let Some((_, queued)) = self.again.take() {
                self.owed.merge(queued);
            }
            self.owed.discard_inflight = false;
            self.touched_gitdirs.clear();
            self.failures = self.failures.saturating_add(1);
            let shift = (self.failures - 1).min(4);
            let delay = RETRY_BASE.saturating_mul(1u32 << shift).min(RETRY_CAP);
            self.retry_at = Some(now + delay);
            return None;
        }
        if discard {
            self.owed.merge(after);
            self.owed.discard_inflight = false;
            self.touched_gitdirs.clear();
            return None;
        }
        self.failures = 0;
        self.retry_at = None;
        let mut applied = after;
        applied.merge(std::mem::take(&mut self.owed));
        applied.discard_inflight = false;
        Some(applied)
    }

    /// Whether a queued placement-only follow-up scan needs `has_unplaced_sessions()` checked
    /// before starting.
    pub(super) fn needs_unplaced_check(&self) -> bool {
        self.inflight.is_none() && matches!(self.again, Some((false, _)))
    }

    /// Starts the follow-up scan if one was asked for while the last was out (or if `recreated`
    /// says a linked worktree touched during the scan was dropped even though it exists on disk,
    /// or, for a placement-only request, if `still_unplaced` says sessions remain unplaced).
    pub(super) fn take_next(&mut self, still_unplaced: bool, recreated: bool) -> Option<u64> {
        if self.inflight.is_some() {
            return None;
        }
        let queued = self.again.take();
        match queued {
            Some((force, after)) if force || still_unplaced || recreated => Some(self.begin(after)),
            None if recreated => Some(self.begin(AfterScan::default())),
            _ => None,
        }
    }

    /// Starts a backoff retry scan if the last scan failed and its wait has elapsed.
    pub(super) fn due_retry(&mut self, now: Instant) -> Option<u64> {
        if self.inflight.is_some() {
            return None;
        }
        if self.retry_at.is_some_and(|at| now >= at) {
            return Some(self.begin(AfterScan::default()));
        }
        None
    }

    pub(super) fn is_inflight(&self) -> bool {
        self.inflight.is_some()
    }

    pub(super) fn is_failing(&self) -> bool {
        self.failures > 0
    }
}

/// Reads the checkouts, worktrees, `.git` files, `.gitignore`s and stray session folders for a
/// repo scan. Runs synchronously at startup (`load_repos`) and on a background thread during
/// normal operation (`start_rescan`).
fn read_repos(input: RepoScanInput) -> RepoScan {
    let t = Instant::now();
    let h = input.home;
    let roots: Vec<PathBuf> = input.scan.iter().map(|s| expand(s)).collect();
    let mut walked = input.reads.roots.read(roots.clone(), ROOT_WAIT);
    let mut found: Vec<Checkout> = roots.iter().filter_map(|r| walked.remove(r)).flatten().collect();
    found.sort_by(|a, b| a.root.cmp(&b.root));
    found.dedup_by(|a, b| a.root == b.root);
    // Codealong's own source among them, in a project or not (improve.rs): one small file
    // looked for per checkout, each scan, so a clone whose files land after its `.git` is
    // found on the next.
    let codealong_sources = found.iter().filter(|c| crate::improve_model::is_source(&c.root)).map(|c| (c.root.clone(), c.identity.clone())).collect();
    let known: HashSet<PathBuf> = found.iter().map(|c| c.root.clone()).collect();
    // A chat's folder is never one of your repos, and the Codex app keeps its chats in
    // Documents, where a read can wait on a privacy prompt: they aren't looked up.
    let located = input.reads.folders.read(input.cwds.iter().map(PathBuf::from).filter(|p| chat_root(&input.chats, p).is_none()), HELD_WAIT);
    let extra: BTreeSet<PathBuf> = located.values().flatten().map(|(_, main)| main.clone()).filter(|main| !known.contains(main)).collect();
    let mut loaded = input.reads.checkouts.read(extra.iter().cloned(), HELD_WAIT);
    found.extend(extra.iter().filter_map(|r| loaded.remove(r).flatten()));

    let mut checkouts = Vec::new();
    for c in found {
        let Some(identity) = c.identity.clone() else { continue };
        // A project that lists the repo's folder has it, before one its remote matches: a
        // folder added for a new project stays there once its repo has a remote.
        let listed = config::project_with_folder(&input.projects, &c.root);
        if let Some(p) = listed.or_else(|| input.projects.iter().find(|p| p.repos.iter().any(|pat| repos::matches(&identity, pat)))) {
            checkouts.push((p.name.clone(), c));
        }
    }

    // `git worktree list` and the default branch for every checkout, in parallel.
    let known_bases = input.known_bases;
    let list_wt = input.reads.list_worktrees.clone();
    let default_br = input.reads.default_branch.clone();
    let listed: HashMap<PathBuf, (Vec<repos::Worktree>, Option<String>)> = parallel_map(
        checkouts.iter().map(|(_, c)| c.clone()).collect(),
        move |c| {
            let base = known_bases.get(&c.root).cloned().unwrap_or_else(|| default_br(&c));
            Some((c.root.clone(), (list_wt(&c), base)))
        },
    )
    .into_iter()
    .collect();
    // Each worktree's `.git` file and `.gitignore`. One whose files are held shows as `git
    // worktree list` gives it (git only looks its path up) and gets git once they land.
    let paths: Vec<PathBuf> = listed.values().flat_map(|(wts, _)| wts.iter().map(|w| w.path.clone())).collect();
    let mut files = input.reads.worktrees.read(paths.iter().cloned(), HELD_WAIT);
    let held_worktrees: HashSet<PathBuf> = paths.into_iter().filter(|p| !files.contains_key(p)).collect();

    let mut seeds = Vec::new();
    let mut gitdir_to_lane = HashMap::new();
    let mut lane_base = HashMap::new();
    let mut lane_checkout = HashMap::new();
    let mut ignores = HashMap::new();
    let mut default_branches = Vec::new();
    for (project, c) in &checkouts {
        let Some((worktrees, base)) = listed.get(&c.root).cloned() else { continue };
        default_branches.push((c.root.clone(), base.clone()));
        let default_name = base.as_ref().map(|b| b.split_once('/').map(|(_, n)| n.to_string()).unwrap_or_else(|| b.clone()));
        let repo_name = c.github.as_ref().map(|(_, n)| n.clone()).unwrap_or_else(|| c.name.clone());
        for wt in worktrees {
            if let Some(f) = files.remove(&wt.path) {
                if let Some(gitdir) = f.gitdir {
                    gitdir_to_lane.insert(gitdir, wt.path.clone());
                }
                if let Some(gi) = f.ignore {
                    ignores.insert(wt.path.clone(), gi);
                }
            }
            lane_base.insert(wt.path.clone(), base.clone());
            lane_checkout.insert(wt.path.clone(), c.root.clone());
            seeds.push(LaneSeed {
                callsign: repos::callsign(c, &wt.path, wt.branch.as_deref(), &h),
                origin: repos::origin(c, &wt.path, &h),
                path: wt.path,
                project: project.clone(),
                repo: repo_name.clone(),
                repo_slug: c.slug(),
                head_owners: c.github_owners.clone(),
                branch: wt.branch,
                head: wt.head,
                default_branch: default_name.clone(),
                elsewhere: false,
                chats: false,
                starts_chats: false,
                exact: false,
            });
        }
    }
    for p in &input.projects {
        for f in &p.folders {
            let path = expand(f);
            if path.is_dir() && !seeds.iter().any(|s| s.path == path) {
                let name = file_name(&path);
                seeds.push(folder_seed(path, &p.name, &name, false));
            }
        }
    }
    // Elsewhere: every folder a session ran in outside your projects.
    let found = |p: &Path| {
        if !p.is_dir() {
            return Found::Gone;
        }
        match located.get(p) {
            Some(Some((wt, _))) => Found::Repo(wt.clone()),
            Some(None) => Found::Plain,
            // Held: looked at again once it lands.
            None => Found::Held,
        }
    };
    let strays = stray_seeds(&seeds, &input.cwds, &input.chats, &input.own_chats, &h, found);
    seeds.extend(strays);

    RepoScan {
        codealong_sources,
        checkouts,
        seeds,
        gitdir_to_lane,
        lane_base,
        lane_checkout,
        ignores,
        held_worktrees,
        default_branches,
        loaded: t.elapsed(),
    }
}

impl Engine {
    /// Whether any session ran in a folder no current lane covers yet (excluding folders whose
    /// read is already held by macOS, which will trigger a rescan when it lands).
    fn has_unplaced_sessions(&self) -> bool {
        let chats = chat_roots();
        let index = board::SeedIndex::new(&self.seeds);
        self.session_cwds().into_iter().any(|cwd| {
            let p = Path::new(&cwd);
            index.best(p).is_none() && (chat_root(&chats, p).is_some() || (!self.reads.folders.is_out(p) && p.is_dir()))
        })
    }

    /// A new session may have started somewhere no lane covers yet: a chat, or a folder or repo
    /// outside your projects. Its folder is only looked up here, as reading it could wait on a
    /// privacy prompt; one whose read is held is looked at again once it lands. The repos are
    /// read again when one has.
    ///
    /// When a scan is already in flight, queue a placement check unconditionally before checking
    /// `self.seeds`: the in-flight scan may be removing the lane that currently covers this
    /// session (e.g. a config reload removing a project folder), so placement must be evaluated
    /// against the new seeds once it lands.
    pub(super) fn place_sessions(&mut self) {
        if self.reposcan.is_inflight() {
            self.reposcan.request(AfterScan::default(), false);
            return;
        }
        if self.has_unplaced_sessions() {
            if let Some(id) = self.reposcan.request(AfterScan::default(), false) {
                self.start_rescan(id);
            }
        }
    }

    fn repo_scan_input(&self) -> RepoScanInput {
        RepoScanInput {
            home: home(),
            scan: self.cfg.scan.clone(),
            projects: self.cfg.projects.clone(),
            cwds: self.session_cwds(),
            chats: chat_roots(),
            own_chats: config::chats_dir(),
            known_bases: self.git.default_branch.clone(),
            reads: self.reads.clone(),
        }
    }

    /// Applies the results of a repo scan to the engine's state.
    fn apply_repos(&mut self, scan: RepoScan) {
        self.codealong_sources = scan.codealong_sources;
        self.git.checkouts = scan.checkouts;
        self.git.gitdir_to_lane = scan.gitdir_to_lane;
        self.git.lane_base = scan.lane_base;
        self.git.lane_checkout = scan.lane_checkout;
        self.ignores = scan.ignores;
        self.git.held_worktrees = scan.held_worktrees;
        for (root, base) in scan.default_branches {
            self.git.default_branch.insert(root, base);
        }
        let live: HashSet<&PathBuf> = scan.seeds.iter().map(|s| &s.path).collect();
        self.git.info.retain(|p, _| live.contains(p));
        self.git.drops.retain(|p| live.contains(p));
        self.seeds = scan.seeds;
        let reftables = self.git.checkout_refs.on_repos(&self.git.checkouts, &self.seeds, &self.git.lane_checkout, &self.git.default_branch);
        if !self.passing {
            for root in reftables {
                self.request_checkout_git(root, CheckoutAsk { seed_snapshot: true, ..CheckoutAsk::default() });
            }
        }
        if let Some(w) = &self.servers {
            w.set_roots(self.server_roots());
        }
        // An engine that makes one pass is gone before GitHub would answer.
        if !self.passing {
            self.github.ask_names(&self.seeds, Now::real());
        }
        self.refresh_org_avatars();
    }

    /// The checkouts and their worktrees, as seeds for lanes, read synchronously on this thread.
    /// Used at startup (`full_scan`) and in one-pass snapshots (`pass.rs`), before the event loop
    /// is running.
    pub(super) fn load_repos(&mut self) {
        let scan = read_repos(self.repo_scan_input());
        self.apply_repos(scan);
    }

    /// The worktrees whose servers are looked for: those in projects. A folder outside them can
    /// be your home folder, where every app's own server would be taken for the worktree's.
    pub(super) fn server_roots(&self) -> Vec<PathBuf> {
        let h = home();
        self.seeds.iter().filter(|s| !s.elsewhere && s.path != h).map(|s| s.path.clone()).collect()
    }

    pub(super) fn git_targets(&self) -> Vec<PathBuf> {
        self.seeds.iter().filter(|s| !s.elsewhere && s.origin != Origin::Folder && !self.git.held_worktrees.contains(&s.path)).map(|s| s.path.clone()).collect()
    }

    pub(super) fn base_for(&self, path: &Path) -> Option<String> {
        self.git.lane_base.get(path).cloned().flatten()
    }

    /// Starts a background repo scan off the engine's thread; its result lands as `Msg::Repos`.
    fn start_rescan(&mut self, id: u64) {
        let input = self.repo_scan_input();
        let tx = self.tx.clone();
        let work = move || {
            let scan = read_repos(input);
            perf::took(|| format!("rescan repos, off the engine's thread ({} worktrees),", scan.seeds.len()), scan.loaded);
            Box::new(scan)
        };
        throttle::background("codealong-repos", work, move |scan| {
            let _ = tx.send(Msg::Repos(id, scan));
        });
    }

    /// Reads the repos again off the engine's thread: worktrees came or went, a session started
    /// where no lane covers, or reads macOS held landed. If a scan is already out, one more runs
    /// once it lands rather than piling up.
    pub(super) fn rescan_repos(&mut self) {
        self.rescan_repos_with(AfterScan::default());
    }

    /// `rescan_repos`, with extra follow-up work once the scan lands (e.g. polling GitHub after a
    /// config reload or a clone).
    pub(super) fn rescan_repos_with(&mut self, after: AfterScan) {
        if let Some(id) = self.reposcan.request(after, true) {
            self.start_rescan(id);
        }
    }

    /// Retries a failed background repo scan once its backoff window has elapsed (called on tick).
    pub(super) fn retry_reposcan(&mut self) {
        if let Some(id) = self.reposcan.due_retry(Instant::now()) {
            self.start_rescan(id);
        }
    }

    /// Applies a completed background repo scan (`Msg::Repos`) on the engine's thread: updates
    /// seeds and maps, queues git for new (or all) worktrees, updates the watcher and visitors,
    /// and starts a queued follow-up scan if another request arrived while this one was out.
    pub(super) fn on_repos(&mut self, id: u64, scan: Option<Box<RepoScan>>) {
        let ok = scan.is_some();
        let apply = self.reposcan.finish(id, ok, Instant::now());
        if !ok {
            if self.reposcan.is_failing() {
                self.set_trouble(Trouble::Repos, Some("Reading your repositories stopped partway through. Codealong will try again shortly.".into()));
                self.mark_dirty("rescan repos failed");
            }
            return;
        }
        let mut recreated = false;
        if let (Some(after), Some(scan)) = (apply, scan) {
            let t = Instant::now();
            let before: HashSet<PathBuf> = self.git_targets().into_iter().collect();
            self.apply_repos(*scan);
            if self.trouble(Trouble::Repos).is_some() {
                self.set_trouble(Trouble::Repos, None);
            }
            let touched = self.reposcan.take_touched_gitdirs();
            recreated = touched.iter().any(|admin| !self.git.gitdir_to_lane.contains_key(admin) && admin.exists());
            if after.git_all {
                self.queue_git_all();
            } else {
                let added: Vec<PathBuf> = self.git_targets().into_iter().filter(|p| !before.contains(p)).collect();
                for p in added {
                    self.queue_git(p);
                }
            }
            if after.github_poll {
                self.github.poll(&self.seeds, true, Now::real());
            }
            if after.github_changed {
                self.github.on_changed(&self.seeds, Now::real());
            }
            let w = Instant::now();
            self.watch();
            let watched = w.elapsed();
            self.search_visitors(false, after.visitors_again);
            self.mark_dirty("rescan repos");
            perf::took(|| format!("rescan repos ({} worktrees, watching {} ms), on engine", self.seeds.len(), watched.as_millis()), t.elapsed());
        }
        let still_unplaced = self.reposcan.needs_unplaced_check() && self.has_unplaced_sessions();
        if let Some(next_id) = self.reposcan.take_next(still_unplaced, recreated) {
            self.start_rescan(next_id);
        }
    }
}

/// A folder that's no repo's worktree, called by its name, with nothing said of a branch or a
/// remote. The made-up Mac's seeds start from it too (fixture.rs).
pub(crate) fn folder_seed(path: PathBuf, project: &str, name: &str, elsewhere: bool) -> LaneSeed {
    LaneSeed {
        path,
        project: project.to_string(),
        repo: name.to_string(),
        repo_slug: None,
        head_owners: Vec::new(),
        callsign: name.to_string(),
        origin: if elsewhere { Origin::Other } else { Origin::Folder },
        branch: None,
        head: None,
        default_branch: None,
        elsewhere,
        chats: false,
        starts_chats: false,
        exact: false,
    }
}

/// The folders apps keep their chats in, a folder for each, and the name of the lane that holds
/// them: the Claude app's Code sessions started without a folder, the Codex app's threads that
/// belong to no project, and the sessions Codealong starts in no project (`config::chats_dir`).
fn chat_roots() -> Vec<(PathBuf, &'static str)> {
    let mut roots = harness::chat_roots();
    roots.push((config::chats_dir(), CHATS));
    roots
}

/// The lane of the sessions Codealong starts in no project.
const CHATS: &str = "Chats";

/// Which of `roots` holds `path`.
fn chat_root(roots: &[(PathBuf, &'static str)], path: &Path) -> Option<usize> {
    roots.iter().position(|(root, _)| path.starts_with(root))
}

/// What a folder a session ran in turned out to be, for `stray_seeds`.
enum Found {
    /// In a repo: the root of its worktree.
    Repo(PathBuf),
    Plain,
    /// Its read is waiting on macOS.
    Held,
    Gone,
}

/// Lanes for the folders sessions ran in that no lane covers, so no session goes unlisted: one
/// for all of an app's chats (a chat whose folder the app has removed too), one for each repo
/// outside your projects, and one for each other folder, which takes in only the sessions
/// started there. A folder that's gone, or whose read is held, has none: a removed worktree's
/// sessions go on its repo's main checkout (board.rs `removed_worktree_seed`). Codealong's own chats
/// (`own`, among `chats`) have a lane with no sessions too, to start in.
fn stray_seeds(seeds: &[LaneSeed], cwds: &BTreeSet<String>, chats: &[(PathBuf, &'static str)], own: &Path, home: &Path, found: impl Fn(&Path) -> Found) -> Vec<LaneSeed> {
    let mut roots: BTreeSet<usize> = chats.iter().position(|(root, _)| root == own && !seeds.iter().any(|s| s.path == *root)).into_iter().collect();
    let mut repos = BTreeSet::new();
    let mut folders = BTreeSet::new();
    let index = board::SeedIndex::new(seeds);
    for cwd in cwds {
        let p = Path::new(cwd);
        if index.best(p).is_some() {
            continue;
        }
        if let Some(i) = chat_root(chats, p) {
            roots.insert(i);
            continue;
        }
        match found(p) {
            Found::Repo(wt) => {
                repos.insert(wt);
            }
            Found::Plain => {
                folders.insert(p.to_path_buf());
            }
            Found::Held | Found::Gone => {}
        }
    }
    let name = |p: &Path| if p == home { "home".to_string() } else { file_name(p) };
    let mut out = Vec::new();
    for i in roots {
        let (root, lane) = &chats[i];
        out.push(LaneSeed { origin: Origin::Folder, chats: true, starts_chats: root == own, ..folder_seed(root.clone(), ELSEWHERE, lane, true) });
    }
    for root in repos {
        out.push(folder_seed(root.clone(), ELSEWHERE, &name(&root), true));
    }
    for folder in folders {
        out.push(LaneSeed { origin: Origin::Folder, exact: true, ..folder_seed(folder.clone(), ELSEWHERE, &name(&folder), true) });
    }
    out
}

/// What the repo scan reads inside a worktree.
struct WorktreeFiles {
    /// Its git folder in the main checkout, for telling which worktree a change there is for.
    /// None for a main checkout.
    gitdir: Option<PathBuf>,
    ignore: Option<Gitignore>,
}

fn read_worktree(path: &Path) -> WorktreeFiles {
    // A linked worktree's `.git` is a file that names its git folder; a main checkout's is that folder.
    // Made canonical, as the watcher's paths are, so a change under it is matched to its lane.
    let gitdir = if path.join(".git").is_file() { crate::repos::linked_gitdir(path).map(|d| dunce::canonicalize(&d).unwrap_or(d)) } else { None };
    let mut b = GitignoreBuilder::new(path);
    b.add(path.join(".gitignore"));
    WorktreeFiles { gitdir, ignore: b.build().ok() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_session_folder_that_can_be_shown_gets_a_lane() {
        use super::*;
        let home = PathBuf::from("/Users/me");
        let scratch = "/Users/me/Library/Application Support/Claude/scratch-workspaces";
        let own = PathBuf::from("/Users/me/Library/Application Support/Codealong/chats");
        let chats = vec![(PathBuf::from(scratch), "Claude app chats"), (PathBuf::from("/Users/me/Documents/Codex"), "Codex chats"), (own.clone(), CHATS)];
        let seeds = vec![folder_seed(PathBuf::from("/Users/me/projects/app"), "App", "app", false)];
        let cwds: BTreeSet<String> = [
            "/Users/me/projects/app/src".to_string(),
            format!("{scratch}/a/b/scratch-2026-09-28-045217"),
            format!("{scratch}/a/b/scratch-2026-09-26-c8bd6b"),
            "/Users/me/Documents/Codex/2026-09-27/can-you".to_string(),
            "/Users/me/projects/other/web".to_string(),
            "/Users/me".to_string(),
            "/Users/me/Downloads".to_string(),
            "/Users/me/Documents/held".to_string(),
            "/tmp/gone".to_string(),
        ]
        .into_iter()
        .collect();
        // Chats aren't looked up, so one whose folder the app removed still has its lane.
        let found = |p: &Path| match p.to_str().unwrap() {
            "/Users/me/projects/other/web" => Found::Repo(PathBuf::from("/Users/me/projects/other")),
            "/Users/me" | "/Users/me/Downloads" => Found::Plain,
            "/Users/me/Documents/held" => Found::Held,
            "/tmp/gone" => Found::Gone,
            p => panic!("{p} was looked up"),
        };
        let mut all = seeds.clone();
        all.extend(stray_seeds(&seeds, &cwds, &chats, &own, &home, found));
        let lane = |cwd: &str| board::best_seed(&all, Path::new(cwd)).map(|i| (all[i].callsign.as_str(), all[i].chats, all[i].exact));
        // Codealong's own chats have a lane before any session has started there, to start in.
        let mine: Vec<&LaneSeed> = all.iter().filter(|s| s.starts_chats).collect();
        assert_eq!(mine.len(), 1);
        assert_eq!((mine[0].path.as_path(), mine[0].callsign.as_str(), mine[0].chats, mine[0].elsewhere), (own.as_path(), CHATS, true, true));
        assert_eq!(lane(&format!("{}/2026-10-05-a1b2c3", own.display())), Some((CHATS, true, false)));
        assert_eq!(lane("/Users/me/projects/app/src"), Some(("app", false, false)));
        assert_eq!(lane(&format!("{scratch}/a/b/scratch-2026-09-28-045217")), Some(("Claude app chats", true, false)));
        assert_eq!(lane(&format!("{scratch}/a/b/scratch-2026-09-26-c8bd6b")), Some(("Claude app chats", true, false)));
        assert_eq!(lane("/Users/me/Documents/Codex/2026-09-27/can-you"), Some(("Codex chats", true, false)));
        assert_eq!(lane("/Users/me/projects/other/web"), Some(("other", false, false)));
        assert_eq!(lane("/Users/me"), Some(("home", false, true)));
        assert_eq!(lane("/Users/me/Downloads"), Some(("Downloads", false, true)));
        assert_eq!(lane("/Users/me/Desktop"), None, "your home folder's lane doesn't take in the folders in it");
        assert_eq!((lane("/Users/me/Documents/held"), lane("/tmp/gone")), (None, None));
        assert_eq!(all.len(), 7, "one lane for each app's chats, and Codealong's");
        assert!(all[1..].iter().all(|s| s.elsewhere && s.project == ELSEWHERE));
    }

    /// macOS holds `open()` in a folder it protects until someone answers its privacy prompt,
    /// which on a Mac nobody sits at can be hours. A worktree whose files never read doesn't hold
    /// up the first scan: the board goes out with it as `git worktree list` gives it, git runs
    /// everywhere else, and a worktree whose read lands later is filled in. Runs in a copy of
    /// this test binary with a home of its own, as the scan reads and writes there.
    #[test]
    fn the_first_scan_publishes_while_a_worktree_read_is_held() {
        use super::*;

        let Some(own) = std::env::var_os("CODEALONG_TEST_HOME") else {
            let home = std::env::temp_dir().join(format!("codealong-held-scan-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&home);
            std::fs::create_dir_all(&home).unwrap();
            // As git reports paths: /private/var, not /var.
            let home = dunce::canonicalize(&home).unwrap();
            let run = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["engine::reposcan::tests::the_first_scan_publishes_while_a_worktree_read_is_held", "--exact", "--nocapture"])
                .env("HOME", &home)
                .env("CODEALONG_TEST_HOME", &home)
                .output()
                .unwrap();
            let ran = home.join("ran").exists();
            std::fs::remove_dir_all(&home).unwrap();
            assert!(run.status.success() && ran, "{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
            return;
        };
        assert_eq!(home(), PathBuf::from(own), "never the real home folder");
        // Fails rather than hangs when the scan waits on the read that never returns.
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_secs(60));
            eprintln!("The scan waited on a read that never returns.");
            std::process::exit(1);
        });

        let git = |dir: &Path, args: &[&str]| {
            let out = std::process::Command::new("git").arg("-C").arg(dir).args(["-c", "user.name=t", "-c", "user.email=t@t"]).args(args).output().unwrap();
            assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        };
        let projects = home().join("projects");
        let main = projects.join("repo");
        std::fs::create_dir_all(&main).unwrap();
        git(&main, &["init", "-q", "-b", "main"]);
        git(&main, &["remote", "add", "origin", "git@example.com:team/repo.git"]);
        std::fs::write(main.join(".gitignore"), "build/\n").unwrap();
        git(&main, &["add", "."]);
        git(&main, &["commit", "-qm", "init"]);
        let path = |name: &str| projects.join(format!("repo-{name}"));
        for name in ["stuck", "late", "plain"] {
            git(&main, &["worktree", "add", "-q", &path(name).to_string_lossy(), "-b", name]);
        }
        let project = crate::config::ProjectCfg { name: "Team".into(), repos: vec!["example.com/team/*".into()], folders: vec![], chrome_profile: None, default: None, decisions: None, routing_prompt: None, default_bot: None, icon: None, env: Default::default(), archive: None };
        config::write(&Config { scan: vec!["~/projects".into()], projects: vec![project], ..Config::default() }).unwrap();

        let boards: Arc<Mutex<Vec<Board>>> = Arc::default();
        let emitted = boards.clone();
        let (tx, rx) = channel();
        let mut engine = Engine::new(Box::new(move |b: &Arc<Board>| emitted.lock().unwrap().push((**b).clone())), tx.clone(), Arc::default());
        // The stuck worktree's files never read; the late one's read once it's let go.
        let (release, gate) = channel::<()>();
        let gate = Mutex::new(gate);
        engine.reads.worktrees = Held::new(
            "worktree",
            move |p: &Path| {
                if p.ends_with("repo-stuck") {
                    loop {
                        std::thread::park();
                    }
                }
                if p.ends_with("repo-late") {
                    let _ = gate.lock().unwrap().recv();
                }
                read_worktree(p)
            },
            move || {
                let _ = tx.send(Msg::Landed);
            },
        );
        let started = Instant::now();
        engine.full_scan();
        assert!(started.elapsed() < Duration::from_secs(30), "the scan waited on the held reads");

        let first = boards.lock().unwrap().first().cloned().expect("the first scan published a board");
        assert!(!first.loading);
        let branch = |b: &Board, p: &Path| b.lanes.iter().find(|l| Path::new(&l.path) == p).map(|l| l.branch.clone());
        assert_eq!(branch(&first, &main), Some(Some("main".to_string())));
        for name in ["stuck", "late", "plain"] {
            assert_eq!(branch(&first, &path(name)), Some(Some(name.to_string())), "{name} is on the board as git worktree list gives it");
        }
        let targets = engine.git_targets();
        assert!(targets.contains(&main) && targets.contains(&path("plain")));
        assert!(!targets.contains(&path("stuck")) && !targets.contains(&path("late")), "no git where the files are held");
        assert!(engine.ignores.contains_key(&path("plain")) && !engine.ignores.contains_key(&path("late")));

        // The late read lands while the engine runs as the app's does: the next board has git there.
        std::thread::spawn(move || engine.run(&rx));
        release.send(()).unwrap();
        let has_git = |b: &Board, p: &Path| b.lanes.iter().any(|l| Path::new(&l.path) == p && l.git.is_some());
        let until = Instant::now() + Duration::from_secs(20);
        let filled = loop {
            if let Some(b) = boards.lock().unwrap().iter().find(|b| has_git(b, &path("late"))) {
                break b.clone();
            }
            assert!(Instant::now() < until, "the late worktree never got git");
            std::thread::sleep(Duration::from_millis(50));
        };
        assert!(has_git(&filled, &path("plain")) && !has_git(&filled, &path("stuck")));
        std::fs::write(home().join("ran"), "").unwrap();
    }

    #[test]
    fn repo_scanner_coalesces_requests_and_recovers_after_failure() {
        use super::*;
        let mut s = RepoScanner::default();
        let t0 = Instant::now();
        assert!(!s.is_inflight());
        assert_eq!(s.request(AfterScan::default(), true), Some(1));
        assert!(s.is_inflight());
        // Multiple requests while a scan is out collapse into one follow-up scan.
        assert_eq!(s.request(AfterScan::default(), true), None);
        assert_eq!(s.request(AfterScan::default(), true), None);
        // A mismatched id is ignored and leaves the in-flight scan alone.
        assert_eq!(s.finish(99, true, t0), None);
        assert!(s.is_inflight());
        assert_eq!(s.take_next(true, false), None);

        assert_eq!(s.finish(1, true, t0), Some(AfterScan::default()));
        assert!(!s.is_inflight());
        assert_eq!(s.take_next(false, false), Some(2));
        assert!(s.is_inflight());

        // A scan that panicked or couldn't start clears `inflight`, schedules a backoff retry,
        // and still allows an explicit request to run immediately.
        assert_eq!(s.finish(2, false, t0), None);
        assert!(!s.is_inflight());
        assert!(s.is_failing());
        assert_eq!(s.take_next(true, false), None);
        assert_eq!(s.due_retry(t0 + Duration::from_secs(4)), None);
        assert_eq!(s.due_retry(t0 + Duration::from_secs(5)), Some(3));
        // Second consecutive failure doubles the backoff to 10 s.
        assert_eq!(s.finish(3, false, t0 + Duration::from_secs(5)), None);
        assert_eq!(s.due_retry(t0 + Duration::from_secs(14)), None);
        assert_eq!(s.due_retry(t0 + Duration::from_secs(15)), Some(4));
        assert_eq!(s.finish(4, true, t0 + Duration::from_secs(16)), Some(AfterScan::default()));
        assert!(!s.is_failing());
        assert_eq!(s.due_retry(t0 + Duration::from_secs(100)), None);
    }

    #[test]
    fn repo_scanner_carries_reload_actions_across_failure_into_ordinary_scan() {
        use super::*;
        let mut s = RepoScanner::default();
        let t0 = Instant::now();
        let reload = AfterScan { git_all: true, github_poll: true, visitors_again: true, discard_inflight: true, ..AfterScan::default() };
        assert_eq!(s.request(reload, true), Some(1));
        assert_eq!(s.finish(1, false, t0), None);
        assert!(s.is_failing());

        // An ordinary rescan after the failed reload inherits its owed git_all/github_poll/visitors_again.
        assert_eq!(s.request(AfterScan::default(), true), Some(2));
        assert_eq!(
            s.finish(2, true, t0 + Duration::from_secs(1)),
            Some(AfterScan { git_all: true, github_poll: true, github_changed: false, visitors_again: true, discard_inflight: false })
        );
        assert!(!s.is_failing());
    }

    #[test]
    fn repo_scanner_discards_stale_scan_on_config_reload_and_preserves_follow_ups() {
        use super::*;
        let mut s = RepoScanner::default();
        let t0 = Instant::now();
        assert_eq!(s.request(AfterScan { github_changed: true, ..AfterScan::default() }, true), Some(1));
        assert_eq!(
            s.request(AfterScan { git_all: true, github_poll: true, discard_inflight: true, ..AfterScan::default() }, true),
            None
        );
        // Scan 1 ran against the old config, so its results are discarded while its follow-up is
        // carried into the fresh scan.
        assert_eq!(s.finish(1, true, t0), None);
        assert_eq!(s.take_next(false, false), Some(2));
        assert_eq!(
            s.finish(2, true, t0),
            Some(AfterScan { git_all: true, github_poll: true, github_changed: true, visitors_again: false, discard_inflight: false })
        );
        assert_eq!(s.take_next(true, false), None);
    }

    #[test]
    fn repo_scanner_skips_placement_followup_when_landing_scan_placed_all_sessions() {
        use super::*;
        let mut s = RepoScanner::default();
        let t0 = Instant::now();
        assert_eq!(s.request(AfterScan::default(), true), Some(1));
        assert_eq!(s.request(AfterScan::default(), false), None);
        assert_eq!(s.finish(1, true, t0), Some(AfterScan::default()));
        assert!(s.needs_unplaced_check());
        assert_eq!(s.take_next(false, false), None, "no redundant rescan when the landing scan placed every session");

        assert_eq!(s.request(AfterScan::default(), true), Some(2));
        assert_eq!(s.request(AfterScan::default(), false), None);
        assert_eq!(s.finish(2, true, t0), Some(AfterScan::default()));
        assert!(s.needs_unplaced_check());
        assert_eq!(s.take_next(true, false), Some(3), "follow-up runs when sessions are still unplaced");
        assert_eq!(s.finish(3, true, t0), Some(AfterScan::default()));
        // A recreated worktree triggers a follow-up even when no explicit request was queued.
        assert_eq!(s.take_next(false, true), Some(4));
    }

    /// Minimal reader that reports a mutable list of session folders, for repo-scan tests.
    struct TestCwds(Arc<Mutex<Vec<String>>>);
    impl harness::Reader for TestCwds {
        fn harness(&self) -> Harness {
            Harness::Codex
        }
        fn scan(&mut self, _: &[AccountCfg], _: &harness::Look) {}
        fn watch(&self, _: &AccountCfg) -> Vec<(PathBuf, bool)> {
            vec![]
        }
        fn owns(&self, _: &AccountCfg, _: &Path) -> bool {
            false
        }
        fn apply(&mut self, _: &AccountCfg, _: &[PathBuf], _: &harness::Look) -> harness::Applied {
            harness::Applied::default()
        }
        fn sessions(&self, _: &AccountCfg, _: &harness::Look) -> Vec<Session> {
            vec![]
        }
        fn cwds(&self) -> Vec<String> {
            self.0.lock().unwrap().clone()
        }
    }

    /// A runtime repo rescan reads off the engine's thread: while `list_worktrees` blocks on a
    /// channel (keeping the scan itself blocked until released), the engine thread keeps
    /// answering other messages; requests arriving while it's out collapse into one follow-up
    /// scan after it lands; and the resulting seeds, maps and lanes match the synchronous scan's
    /// for the same inputs (with made-up reads and no real git).
    #[test]
    fn rescan_runs_off_the_engine_thread_and_matches_sync_scan() {
        use super::*;
        use std::sync::atomic::{AtomicUsize, Ordering};

        let Some(own) = std::env::var_os("CODEALONG_TEST_HOME") else {
            let home = std::env::temp_dir().join(format!("codealong-async-reposcan-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&home);
            std::fs::create_dir_all(&home).unwrap();
            let home = dunce::canonicalize(&home).unwrap();
            let run = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["engine::reposcan::tests::rescan_runs_off_the_engine_thread_and_matches_sync_scan", "--exact", "--nocapture"])
                .env("HOME", &home)
                .env("CODEALONG_TEST_HOME", &home)
                .env_remove("XDG_CONFIG_HOME")
                .env_remove("XDG_DATA_HOME")
                .output()
                .unwrap();
            let ran = home.join("ran").exists();
            std::fs::remove_dir_all(&home).unwrap();
            assert!(run.status.success() && ran, "{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
            return;
        };
        assert_eq!(home(), PathBuf::from(own), "never the real home folder");
        // Fails rather than hangs if the engine thread ever blocks on the rescan's reads.
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_secs(60));
            eprintln!("The engine thread blocked on a repo rescan.");
            std::process::exit(1);
        });

        let projects = home().join("projects");
        let main = projects.join("repo");
        let linked = projects.join("repo-feat");
        let gitdir = main.join(".git/worktrees/repo-feat");
        let docs = home().join("docs");
        let stray = home().join("scratch");
        let late_stray = home().join("scratch-late");
        for d in [&main, &linked, &gitdir, &docs, &stray, &late_stray] {
            std::fs::create_dir_all(d).unwrap();
        }
        let cfg = Config {
            scan: vec!["~/projects".into()],
            projects: vec![config::ProjectCfg {
                name: "Team".into(),
                repos: vec!["example.com/team/*".into()],
                folders: vec!["~/docs".into()],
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
        config::write(&cfg).unwrap();

        let checkout = Checkout {
            root: main.clone(),
            git_dir: main.join(".git"),
            name: "repo".into(),
            identity: Some("example.com/team/repo".into()),
            github: None,
            github_owners: vec![],
            remotes: vec![],
        };
        let make_reads = |gate: Option<(Sender<()>, Receiver<()>, Arc<AtomicUsize>)>| {
            let projects_root = projects.clone();
            let c_root = checkout.clone();
            let gate = gate.map(|(entered, release, calls)| (Mutex::new(Some(entered)), Mutex::new(Some(release)), calls));
            let linked_wt = linked.clone();
            let linked_gitdir = gitdir.clone();
            let main_wt = main.clone();
            let linked_for_list = linked.clone();
            RepoReads {
                roots: Held::new(
                    "scan root",
                    move |p: &Path| if p == projects_root { vec![c_root.clone()] } else { vec![] },
                    || {},
                ),
                folders: Held::new("session folder", |_| None, || {}),
                checkouts: Held::new("checkout", |_| None, || {}),
                worktrees: Held::new(
                    "worktree",
                    move |p: &Path| WorktreeFiles {
                        gitdir: (p == linked_wt).then(|| linked_gitdir.clone()),
                        ignore: None,
                    },
                    || {},
                ),
                // Gate `list_worktrees` rather than a `Held` reader so the scan itself stays
                // blocked without `ROOT_WAIT` timing out or `Held` caching a late answer.
                list_worktrees: Arc::new(move |_| {
                    if let Some((entered, release, calls)) = &gate {
                        let n = calls.fetch_add(1, Ordering::SeqCst);
                        if n == 0 {
                            if let Some(tx) = entered.lock().unwrap().take() {
                                let _ = tx.send(());
                            }
                            if let Some(rx) = release.lock().unwrap().take() {
                                let _ = rx.recv();
                            }
                        }
                    }
                    vec![
                        repos::Worktree { path: main_wt.clone(), head: Some("1111111".into()), branch: Some("main".into()) },
                        repos::Worktree { path: linked_for_list.clone(), head: Some("2222222".into()), branch: Some("feat".into()) },
                    ]
                }),
                default_branch: Arc::new(|_| Some("origin/main".into())),
            }
        };

        let (entered_tx, entered_rx) = channel();
        let (release_tx, release_rx) = channel();
        let scan_calls = Arc::new(AtomicUsize::new(0));
        let boards: Arc<Mutex<Vec<Board>>> = Arc::default();
        let emitted = boards.clone();
        let (tx, raw) = channel();
        // The engine's own file watcher reports into this channel from the moment the first scan
        // lands. On a busy Mac (a CI runner running every test at once) the system can report the
        // `.git/worktrees` made above only then, or say it dropped events, and either asks for a
        // scan this test doesn't count; so the engine reads its messages through a relay that
        // leaves out what the file system says.
        let (relay, rx) = channel();
        std::thread::spawn(move || {
            for m in raw {
                if !matches!(m, Msg::Fs(_) | Msg::Dropped(_)) && relay.send(m).is_err() {
                    break;
                }
            }
        });
        let cwds = Arc::new(Mutex::new(vec![stray.to_string_lossy().into_owned()]));
        let mut engine_b = Engine::new(Box::new(move |b: &Arc<Board>| emitted.lock().unwrap().push((**b).clone())), tx.clone(), Arc::default());
        engine_b.cfg = cfg.clone();
        engine_b.loading = false;
        engine_b.readers = vec![Box::new(TestCwds(cwds.clone()))];
        engine_b.reads = make_reads(Some((entered_tx, release_rx, scan_calls.clone())));

        // Start one rescan and queue two more while it's out: the extra two collapse into one.
        engine_b.rescan_repos();
        engine_b.rescan_repos();
        engine_b.rescan_repos();
        std::thread::spawn(move || engine_b.run(&rx));

        entered_rx.recv_timeout(Duration::from_secs(30)).expect("background rescan entered list_worktrees");
        assert_eq!(scan_calls.load(Ordering::SeqCst), 1, "only one rescan runs at a time");

        // While the rescan is blocked inside `list_worktrees`, the engine keeps handling messages.
        let (reply_tx, reply_rx) = channel();
        tx.send(Msg::Suggested(reply_tx)).unwrap();
        reply_rx.recv_timeout(Duration::from_secs(30)).expect("engine handled Msg::Suggested while rescan was blocked");

        // A new session folder arrives while the first rescan is out; the coalesced follow-up
        // scan will pick it up once the first scan lands.
        cwds.lock().unwrap().push(late_stray.to_string_lossy().into_owned());
        release_tx.send(()).unwrap();

        let until = Instant::now() + Duration::from_secs(30);
        let late_str = late_stray.to_string_lossy().into_owned();
        let async_board = loop {
            if let Some(b) = boards.lock().unwrap().iter().rev().find(|b| b.lanes.iter().any(|l| l.path == late_str)) {
                break b.clone();
            }
            assert!(Instant::now() < until, "follow-up rescan never placed the late session folder");
            std::thread::sleep(Duration::from_millis(20));
        };
        // Round-trip once more so any spurious extra scan would have started before we assert.
        let (reply_tx, reply_rx) = channel();
        tx.send(Msg::Suggested(reply_tx)).unwrap();
        reply_rx.recv_timeout(Duration::from_secs(30)).unwrap();

        assert_eq!(scan_calls.load(Ordering::SeqCst), 2, "initial scan plus one coalesced follow-up");

        // Compare against a synchronous `load_repos` on the exact same inputs.
        let (sync_tx, _sync_rx) = channel();
        let mut engine_a = Engine::new(Box::new(|_| {}), sync_tx, Arc::default());
        engine_a.cfg = cfg.clone();
        engine_a.loading = false;
        engine_a.readers = vec![Box::new(TestCwds(cwds.clone()))];
        engine_a.reads = make_reads(None);
        engine_a.load_repos();

        let lane_key = |l: &Lane| (l.id.clone(), l.path.clone(), l.project.clone(), l.repo.clone(), l.callsign.clone(), l.origin, l.branch.clone(), l.hidden);
        let lanes_a: Vec<_> = engine_a.compose().lanes.iter().map(lane_key).collect();
        let lanes_b: Vec<_> = async_board.lanes.iter().map(lane_key).collect();
        assert_eq!(lanes_b, lanes_a);

        // Also check every internal map populated by `on_repos` matches `load_repos`.
        let (async_tx, async_rx) = channel();
        let mut engine_c = Engine::new(Box::new(|_| {}), async_tx, Arc::default());
        engine_c.cfg = cfg;
        engine_c.loading = false;
        engine_c.readers = vec![Box::new(TestCwds(cwds))];
        engine_c.reads = make_reads(None);
        engine_c.rescan_repos();
        let (id, scan) = loop {
            match async_rx.recv_timeout(Duration::from_secs(30)).expect("Msg::Repos arrived") {
                Msg::Repos(id, scan) => break (id, scan),
                _ => continue,
            }
        };
        engine_c.on_repos(id, scan);
        assert!(!engine_c.reposcan.is_inflight());

        let seed_key = |s: &LaneSeed| {
            (s.path.clone(), s.project.clone(), s.repo.clone(), s.callsign.clone(), s.origin, s.branch.clone(), s.head.clone(), s.default_branch.clone(), s.elsewhere, s.chats, s.starts_chats, s.exact)
        };
        let seeds_a: Vec<_> = engine_a.seeds.iter().map(seed_key).collect();
        let seeds_c: Vec<_> = engine_c.seeds.iter().map(seed_key).collect();
        assert_eq!(seeds_c, seeds_a);
        assert_eq!(engine_c.git.checkouts.iter().map(|(p, c)| (p.clone(), c.root.clone())).collect::<Vec<_>>(), engine_a.git.checkouts.iter().map(|(p, c)| (p.clone(), c.root.clone())).collect::<Vec<_>>());
        assert_eq!(engine_c.git.gitdir_to_lane, engine_a.git.gitdir_to_lane);
        assert_eq!(engine_c.git.lane_base, engine_a.git.lane_base);
        assert_eq!(engine_c.git.lane_checkout, engine_a.git.lane_checkout);
        assert_eq!(engine_c.git.default_branch, engine_a.git.default_branch);
        assert_eq!(engine_c.git.held_worktrees, engine_a.git.held_worktrees);

        std::fs::write(home().join("ran"), "").unwrap();
    }

    /// A session starting in a project folder while a config reload removing that folder is in
    /// flight must not lose its lane: `place_sessions` queues a placement check whenever a scan
    /// is out, then evaluates it against the new seeds once that scan lands.
    #[test]
    fn place_sessions_during_scan_that_removes_folder_keeps_its_lane() {
        use super::*;

        let Some(own) = std::env::var_os("CODEALONG_TEST_HOME") else {
            let home = std::env::temp_dir().join(format!("codealong-place-race-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&home);
            std::fs::create_dir_all(&home).unwrap();
            let home = dunce::canonicalize(&home).unwrap();
            let run = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["engine::reposcan::tests::place_sessions_during_scan_that_removes_folder_keeps_its_lane", "--exact", "--nocapture"])
                .env("HOME", &home)
                .env("CODEALONG_TEST_HOME", &home)
                .env_remove("XDG_CONFIG_HOME")
                .env_remove("XDG_DATA_HOME")
                .output()
                .unwrap();
            let ran = home.join("ran").exists();
            std::fs::remove_dir_all(&home).unwrap();
            assert!(run.status.success() && ran, "{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
            return;
        };
        assert_eq!(home(), PathBuf::from(own), "never the real home folder");

        let notes = home().join("notes");
        std::fs::create_dir_all(&notes).unwrap();
        let (tx, rx) = channel();
        let cwds = Arc::new(Mutex::new(Vec::<String>::new()));
        let mut engine = Engine::new(Box::new(|_| {}), tx, Arc::default());
        engine.readers = vec![Box::new(TestCwds(cwds.clone()))];
        engine.reads = RepoReads {
            roots: Held::new("scan root", |_| vec![], || {}),
            folders: Held::new("session folder", |_| None, || {}),
            checkouts: Held::new("checkout", |_| None, || {}),
            worktrees: Held::new("worktree", |_| WorktreeFiles { gitdir: None, ignore: None }, || {}),
            list_worktrees: Arc::new(|_| vec![]),
            default_branch: Arc::new(|_| None),
        };
        // Initial state: `notes` is covered by a project folder lane, and no session runs there yet.
        engine.cfg = Config {
            scan: vec![],
            projects: vec![config::ProjectCfg {
                name: "Team".into(),
                repos: vec![],
                folders: vec![notes.to_string_lossy().into_owned()],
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
        engine.load_repos();
        assert!(engine.seeds.iter().any(|s| s.path == notes && !s.elsewhere));

        // Config removes `notes`, and the reload starts a scan with `cwds` still empty.
        engine.cfg.projects.clear();
        engine.rescan_repos();
        let (id1, scan1) = loop {
            match rx.recv_timeout(Duration::from_secs(30)).unwrap() {
                Msg::Repos(id, scan) => break (id, scan),
                _ => continue,
            }
        };
        // Before `on_repos` applies scan 1, a session starts in `notes` while the old lane still covers it.
        cwds.lock().unwrap().push(notes.to_string_lossy().into_owned());
        engine.place_sessions();

        // Scan 1 drops the project folder lane; `on_repos` evaluates placement against the new
        // seeds and starts a follow-up scan that creates an Elsewhere lane for `notes`.
        engine.on_repos(id1, scan1);
        assert!(engine.reposcan.is_inflight(), "follow-up scan started for now-unplaced session");
        let (id2, scan2) = loop {
            match rx.recv_timeout(Duration::from_secs(30)).unwrap() {
                Msg::Repos(id, scan) => break (id, scan),
                _ => continue,
            }
        };
        engine.on_repos(id2, scan2);
        assert!(!engine.reposcan.is_inflight());
        assert!(engine.seeds.iter().any(|s| s.path == notes && s.elsewhere), "session in removed project folder kept an Elsewhere lane");
        std::fs::write(home().join("ran"), "").unwrap();
    }

    /// If a scan observes a linked worktree removed, and the user recreates it at the same path
    /// before that scan lands, `classify_repo_path` sees the old `gitdir_to_lane` entry and both
    /// folders present, so it queues git status rather than a rescan. Recording the touched admin
    /// folder lets `on_repos` see the dropped-but-existing worktree and queue a follow-up scan.
    #[test]
    fn worktree_recreated_during_removal_scan_triggers_followup() {
        use super::*;
        use std::sync::atomic::{AtomicBool, Ordering};

        let Some(own) = std::env::var_os("CODEALONG_TEST_HOME") else {
            let home = std::env::temp_dir().join(format!("codealong-recreate-race-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&home);
            std::fs::create_dir_all(&home).unwrap();
            let home = dunce::canonicalize(&home).unwrap();
            let run = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["engine::reposcan::tests::worktree_recreated_during_removal_scan_triggers_followup", "--exact", "--nocapture"])
                .env("HOME", &home)
                .env("CODEALONG_TEST_HOME", &home)
                .env_remove("XDG_CONFIG_HOME")
                .env_remove("XDG_DATA_HOME")
                .output()
                .unwrap();
            let ran = home.join("ran").exists();
            std::fs::remove_dir_all(&home).unwrap();
            assert!(run.status.success() && ran, "{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
            return;
        };
        assert_eq!(home(), PathBuf::from(own), "never the real home folder");

        let projects = home().join("projects");
        let main = projects.join("repo");
        let wt = projects.join("repo-feat");
        let admin = main.join(".git/worktrees/repo-feat");
        for d in [&main, &wt, &admin] {
            std::fs::create_dir_all(d).unwrap();
        }
        let checkout = Checkout {
            root: main.clone(),
            git_dir: main.join(".git"),
            name: "repo".into(),
            identity: Some("example.com/team/repo".into()),
            github: None,
            github_owners: vec![],
            remotes: vec![],
        };
        let include_wt = Arc::new(AtomicBool::new(true));
        let (tx, rx) = channel();
        let mut engine = Engine::new(Box::new(|_| {}), tx, Arc::default());
        engine.cfg = Config {
            scan: vec!["~/projects".into()],
            projects: vec![config::ProjectCfg {
                name: "Team".into(),
                repos: vec!["example.com/team/*".into()],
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
        let projects_root = projects.clone();
        let c_root = checkout.clone();
        let wt_for_files = wt.clone();
        let admin_for_files = admin.clone();
        let main_for_list = main.clone();
        let wt_for_list = wt.clone();
        let include_for_list = include_wt.clone();
        engine.reads = RepoReads {
            roots: Held::new("scan root", move |p: &Path| if p == projects_root { vec![c_root.clone()] } else { vec![] }, || {}),
            folders: Held::new("session folder", |_| None, || {}),
            checkouts: Held::new("checkout", |_| None, || {}),
            worktrees: Held::new(
                "worktree",
                move |p: &Path| WorktreeFiles { gitdir: (p == wt_for_files).then(|| admin_for_files.clone()), ignore: None },
                || {},
            ),
            list_worktrees: Arc::new(move |_| {
                let mut out = vec![repos::Worktree { path: main_for_list.clone(), head: Some("111".into()), branch: Some("main".into()) }];
                if include_for_list.load(Ordering::SeqCst) {
                    out.push(repos::Worktree { path: wt_for_list.clone(), head: Some("222".into()), branch: Some("feat".into()) });
                }
                out
            }),
            default_branch: Arc::new(|_| Some("origin/main".into())),
        };
        engine.load_repos();
        assert!(engine.git.gitdir_to_lane.contains_key(&admin));

        // Scan 1 observes `wt` gone.
        include_wt.store(false, Ordering::SeqCst);
        engine.rescan_repos();
        let (id1, scan1) = loop {
            match rx.recv_timeout(Duration::from_secs(30)).unwrap() {
                Msg::Repos(id, scan) => break (id, scan),
                _ => continue,
            }
        };
        // Before scan 1 lands, `wt` is recreated at the same path and its admin dir fires an fs
        // event; `apply_fs` sees old `gitdir_to_lane` + both dirs present, so it doesn't set
        // `reload_repos`, but records `admin`.
        include_wt.store(true, Ordering::SeqCst);
        engine.apply_fs(vec![admin.join("HEAD")]);

        // Applying scan 1 drops `wt`, sees `admin` was touched and exists on disk, and starts
        // follow-up scan 2 which restores `wt`.
        engine.on_repos(id1, scan1);
        assert!(engine.reposcan.is_inflight(), "recreated worktree triggered follow-up scan");
        let (id2, scan2) = loop {
            match rx.recv_timeout(Duration::from_secs(30)).unwrap() {
                Msg::Repos(id, scan) => break (id, scan),
                _ => continue,
            }
        };
        engine.on_repos(id2, scan2);
        assert!(!engine.reposcan.is_inflight());
        assert!(engine.seeds.iter().any(|s| s.path == wt));
        assert!(engine.git.gitdir_to_lane.contains_key(&admin));
        std::fs::write(home().join("ran"), "").unwrap();
    }

    /// A background rescan that panics or couldn't start surfaces a notice and keeps its owed
    /// follow-up actions until a later scan succeeds.
    #[test]
    fn failed_rescan_sets_notice_and_clears_on_next_success() {
        use super::*;

        let Some(own) = std::env::var_os("CODEALONG_TEST_HOME") else {
            let home = std::env::temp_dir().join(format!("codealong-rescan-fail-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&home);
            std::fs::create_dir_all(&home).unwrap();
            let home = dunce::canonicalize(&home).unwrap();
            let run = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["engine::reposcan::tests::failed_rescan_sets_notice_and_clears_on_next_success", "--exact", "--nocapture"])
                .env("HOME", &home)
                .env("CODEALONG_TEST_HOME", &home)
                .env_remove("XDG_CONFIG_HOME")
                .env_remove("XDG_DATA_HOME")
                .output()
                .unwrap();
            let ran = home.join("ran").exists();
            std::fs::remove_dir_all(&home).unwrap();
            assert!(run.status.success() && ran, "{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
            return;
        };
        assert_eq!(home(), PathBuf::from(own), "never the real home folder");

        let (tx, rx) = channel();
        let mut engine = Engine::new(Box::new(|_| {}), tx, Arc::default());
        engine.cfg = Config { scan: vec![], ..Config::default() };
        engine.reads = RepoReads {
            roots: Held::new("scan root", |_| vec![], || {}),
            folders: Held::new("session folder", |_| None, || {}),
            checkouts: Held::new("checkout", |_| None, || {}),
            worktrees: Held::new("worktree", |_| WorktreeFiles { gitdir: None, ignore: None }, || {}),
            list_worktrees: Arc::new(|_| vec![]),
            default_branch: Arc::new(|_| None),
        };

        let id1 = engine.reposcan.request(AfterScan { git_all: true, github_poll: true, ..AfterScan::default() }, true).unwrap();
        engine.on_repos(id1, None);
        assert!(engine.reposcan.is_failing());
        assert!(engine.notices().iter().any(|n| n.key == "repos"), "failed rescan shows a notice");

        // An ordinary scan succeeds and clears the notice.
        engine.rescan_repos();
        let (id2, scan2) = loop {
            match rx.recv_timeout(Duration::from_secs(30)).unwrap() {
                Msg::Repos(id, scan) => break (id, scan),
                _ => continue,
            }
        };
        engine.on_repos(id2, scan2);
        assert!(!engine.reposcan.is_failing());
        assert!(!engine.notices().iter().any(|n| n.key == "repos"), "notice clears once a scan succeeds");
        std::fs::write(home().join("ran"), "").unwrap();
    }
}
