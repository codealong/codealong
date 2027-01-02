//! Which worktrees are idle, and what git last said of those, kept over a restart of the server.
//!
//! A server starts by running git in every worktree, and it starts often: each new build replaces
//! it, 186 times in two weeks on one Mac with 255 worktrees, a quarter of all its git runs
//! (2027-01-01). Most of those worktrees are idle (`idle_worktrees`), and nothing happened in them
//! in the seconds no server was running. So the server writes down what git said of them
//! (`keep_git`), and the next takes that back where the worktree is at the same commit, on the
//! same branch, against the same default branch (`queue_git_at_launch`), and runs git there an hour
//! after it was last known good (throttle.rs `Drops::known_good`), as it does after the watcher
//! drops events. Everywhere else it runs git at once. The file is a cache: one that's missing or
//! doesn't parse is a launch that runs git everywhere.

use serde::{Deserialize, Serialize};

use super::*;

/// The file's name, in the cache folder.
const FILE: &str = "git-kept.json";
/// How often what's kept is looked at, and how long it's left unwritten while it's the same: how
/// long ago it was known good is the time it was written.
const LOOK_EVERY: Duration = Duration::from_secs(30);
const WRITE_EVERY: Duration = Duration::from_secs(5 * 60);

/// How long no session has been at work in a worktree, and the watcher has brought no change in
/// it, before it's idle.
const IDLE_MS: i64 = throttle::DROPPED_IDLE_EVERY.as_millis() as i64;

/// What git said of one worktree.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
struct Kept {
    /// When it was last known to hold (epoch ms).
    at: i64,
    info: GitInfo,
    memo: git::Memo,
    /// The default branch's commit it was held against.
    base_oid: Option<String>,
}

type File = BTreeMap<PathBuf, Kept>;

#[derive(Default)]
pub(super) struct GitKept {
    /// None for an engine that keeps nothing: a `--snapshot`'s, a test's.
    file: Option<PathBuf>,
    looked: Option<Instant>,
    written: Option<(Instant, File)>,
}

impl GitKept {
    /// Keeps it among the caches, as GitHub's answers are.
    pub(super) fn in_cache() -> GitKept {
        GitKept { file: Some(crate::os::dirs::cache_dir().join(FILE)), ..GitKept::default() }
    }

    fn read(&self) -> File {
        self.file.as_ref().and_then(|f| std::fs::read_to_string(f).ok()).and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
    }
}

/// Whether `new` says what `old` did, whenever each was known good.
fn same(new: &File, old: &File) -> bool {
    new.len() == old.len() && new.iter().zip(old).all(|((a, n), (b, o))| a == b && (&n.info, &n.memo, &n.base_oid) == (&o.info, &o.memo, &o.base_oid))
}

/// The worktrees on the board nobody is at work in: no session runs in them, and none of
/// theirs did anything in the last hour. One that isn't on the board yet isn't known to be.
pub(super) fn idle_worktrees(published: &RwLock<Published>) -> HashSet<PathBuf> {
    let now = now_ms();
    let busy = |s: &Session| s.live || now - s.last_activity < IDLE_MS;
    let Ok(p) = published.read() else { return HashSet::new() };
    // One you archived may be at work still, and one nobody has prompted yet is on no board.
    let mut elsewhere: HashSet<&str> = p.archived.iter().filter(|(_, s)| busy(s)).map(|(l, _)| l.id.as_str()).collect();
    elsewhere.extend(p.archived.unlisted_running().iter().filter(|(_, n)| **n > 0).map(|(id, _)| id.as_str()));
    p.board.lanes.iter().filter(|l| !elsewhere.contains(l.id.as_str()) && !l.sessions.iter().any(busy)).map(|l| PathBuf::from(&l.id)).collect()
}

impl GitRuns {
    fn base_oid_for(&self, path: &Path) -> Option<String> {
        self.lane_checkout.get(path).and_then(|root| self.checkout_refs.base_oid(root)).map(String::from)
    }

    /// Git in every worktree as the server starts, but for the idle ones the server before this
    /// one left word of.
    pub(super) fn queue_git_at_launch(&mut self, seeds: &[LaneSeed], published: &RwLock<Published>) {
        let mut kept = self.kept.read();
        let idle = if kept.is_empty() { HashSet::new() } else { idle_worktrees(published) };
        let (now, at) = (now_ms(), Instant::now());
        let places: HashMap<PathBuf, (Option<String>, Option<String>)> = seeds.iter().map(|s| (s.path.clone(), (s.head.clone(), s.branch.clone()))).collect();
        let (mut ran, mut taken) = (0usize, 0usize);
        for path in self.git_targets_by_activity(seeds, published) {
            let known = kept.remove(&path).filter(|k| {
                let Some((Some(head), branch)) = places.get(&path) else { return false };
                let (base, base_oid) = (self.base_for(&path), self.base_oid_for(&path));
                // A default branch whose commit isn't known may have moved.
                let base_stayed = k.base_oid == base_oid && (base.is_none() || base_oid.is_some());
                idle.contains(&path) && (0..IDLE_MS).contains(&(now - k.at)) && k.memo.is_of(head, branch.as_deref(), base.as_deref()) && base_stayed
            });
            match known {
                Some(k) => {
                    self.drops.known_good(path.clone(), Duration::from_millis((now - k.at) as u64), at);
                    git::take_back(&path, k.memo);
                    self.info.insert(path, k.info);
                    self.dirty = true;
                    taken += 1;
                }
                None => {
                    self.queue_git(path);
                    ran += 1;
                }
            }
        }
        if perf::enabled() {
            perf::log(&format!("git at launch: {ran} worktrees, {taken} as the last server left them"));
        }
    }

    /// Writes down what git said of the idle worktrees, when it's due and says something new, or
    /// has gone long enough unwritten. Off the engine's thread: a disk can stall.
    pub(super) fn keep_git(&mut self, published: &RwLock<Published>) {
        let Some(file) = self.kept.file.clone() else { return };
        let (now, at) = (Instant::now(), now_ms());
        if self.kept.looked.is_some_and(|t| now.saturating_duration_since(t) < LOOK_EVERY) {
            return;
        }
        self.kept.looked = Some(now);
        let idle = idle_worktrees(published);
        let fresh: File = idle
            .into_iter()
            .filter(|p| !self.queue.is_running(p))
            .filter_map(|p| {
                let (info, memo) = (self.info.get(&p)?.clone(), git::memo_of(&p)?);
                let good = self.drops.doubted_since(&p).map_or(at, |since| at - now.saturating_duration_since(since).as_millis() as i64);
                let base_oid = self.base_oid_for(&p);
                Some((p, Kept { at: good, info, memo, base_oid }))
            })
            .collect();
        if self.kept.written.as_ref().is_some_and(|(t, old)| now.saturating_duration_since(*t) < WRITE_EVERY && same(&fresh, old)) {
            return;
        }
        self.kept.written = Some((now, fresh.clone()));
        // Readable only by you: it names branches and commits. One that fails is a launch that runs
        // git everywhere, as before there was a file.
        throttle::background("codealong-git-kept", move || crate::store::write_private(&file, serde_json::to_vec(&fresh)?), |_| {});
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An engine over one repo's worktrees at `head`, no git worker taking its jobs: each it asks
    /// for stays running, to be counted.
    fn engine(file: &Path, paths: &[PathBuf], sessions: impl Fn(&Path) -> Vec<Session>) -> (Engine, Receiver<GitJob>) {
        let (tx, _rx) = channel();
        let mut e = Engine::new(Box::new(|_| {}), tx, Arc::default());
        let (jobs, held) = channel();
        e.git.jobs = jobs;
        e.git.kept.file = Some(file.to_path_buf());
        e.seeds = paths.iter().map(|p| LaneSeed { origin: Origin::Main, head: Some("c1".into()), branch: Some("fix".into()), ..folder_seed(p.clone(), "P", "app", false) }).collect();
        let lanes = paths.iter().map(|p| crate::fixtures::lane(&p.to_string_lossy(), sessions(p))).collect();
        e.published.write().unwrap().board = Arc::new(Board { lanes, ..Board::default() });
        for p in paths {
            e.git.lane_checkout.insert(p.clone(), file.to_path_buf());
            e.git.lane_base.insert(p.clone(), Some("origin/main".into()));
        }
        e.git.checkout_refs.set_base_oid(file, "origin/main", "m1".into());
        (e, held)
    }

    fn running(e: &Engine, paths: &[PathBuf]) -> Vec<bool> {
        paths.iter().map(|p| e.git.queue.is_running(p)).collect()
    }

    #[test]
    fn a_new_server_runs_git_only_where_the_last_one_left_no_word_or_something_goes_on() {
        let dir = crate::fixtures::scratch("git-kept");
        let paths: Vec<PathBuf> = ["idle", "moved", "busy"].iter().map(|n| dir.join(n)).collect();
        let file = dir.join("git-kept.json");
        let kept = |at: i64| -> File {
            let memo: git::Memo = serde_json::from_value(serde_json::json!({
                "key": { "head": "c1", "base": "origin/main" }, "branch": "fix", "upstream_present": false, "last_commit": null,
                "base_counts": null, "stat": null, "stat_clean": false, "unpushed": 2, "unpushed_origin": null,
            }))
            .unwrap();
            paths.iter().map(|p| (p.clone(), Kept { at, info: GitInfo { dirty: 3, unpushed: Some(2), ..GitInfo::default() }, memo: memo.clone(), base_oid: Some("m1".into()) })).collect()
        };
        let live = |p: &Path| if p.ends_with("busy") { vec![Session { live: true, ..crate::fixtures::session("claude:claude:a") }] } else { Vec::new() };

        // Nothing kept: git runs everywhere.
        let (mut first, _jobs) = engine(&file, &paths, live);
        first.git.queue_git_at_launch(&first.seeds, &first.published);
        assert_eq!(running(&first, &paths), [true, true, true]);

        let twenty_minutes = 20 * 60_000;
        crate::store::save(&file, &kept(now_ms() - twenty_minutes)).unwrap();
        let (mut next, _jobs) = engine(&file, &paths, live);
        next.seeds[1].head = Some("c2".into());
        next.git.queue_git_at_launch(&next.seeds, &next.published);
        assert_eq!(running(&next, &paths), [false, true, true], "only the idle one that's where it was waits");
        assert_eq!(next.git.info.get(&paths[0]).map(|g| g.dirty), Some(3), "and shows what was known of it");
        let due = next.git.drops.next_due().expect("git runs there in its turn").saturating_duration_since(Instant::now());
        assert!(due <= Duration::from_secs(40 * 60), "an hour after it was known good, {due:?} from now");

        // The default branch has moved since: how far each is from it is another answer.
        let (mut moved, _jobs) = engine(&file, &paths, live);
        moved.git.checkout_refs.set_base_oid(&file, "origin/main", "m2".into());
        moved.git.queue_git_at_launch(&moved.seeds, &moved.published);
        assert_eq!(running(&moved, &paths), [true, true, true]);

        // Nor does either server know where it was.
        let unknown: File = kept(now_ms()).into_iter().map(|(p, k)| (p, Kept { base_oid: None, ..k })).collect();
        crate::store::save(&file, &unknown).unwrap();
        let (mut blind, _jobs) = engine(&file, &paths, live);
        blind.git.checkout_refs.clear_base(&file);
        blind.git.queue_git_at_launch(&blind.seeds, &blind.published);
        assert_eq!(running(&blind, &paths), [true, true, true]);

        // Known good too long ago: git runs.
        crate::store::save(&file, &kept(now_ms() - IDLE_MS)).unwrap();
        let (mut late, _jobs) = engine(&file, &paths, live);
        late.git.queue_git_at_launch(&late.seeds, &late.published);
        assert_eq!(running(&late, &paths), [true, true, true]);
    }

    /// What the next server reads is what this one's git said, and of the idle worktrees alone.
    #[test]
    fn what_git_said_of_an_idle_worktree_is_kept_for_the_next_server() {
        let dir = crate::fixtures::scratch("git-kept-written");
        let paths: Vec<PathBuf> = ["idle", "busy"].iter().map(|n| dir.join(n)).collect();
        let file = dir.join("git-kept.json");
        for p in &paths {
            std::fs::create_dir_all(p).unwrap();
            for args in [&["init", "-q", "-b", "fix"][..], &["-c", "user.name=a", "-c", "user.email=a@example.com", "-c", "commit.gpgsign=false", "commit", "-q", "--allow-empty", "-m", "one"]] {
                assert!(std::process::Command::new("git").arg("-C").arg(p).args(args).status().unwrap().success());
            }
        }
        let live = |p: &Path| if p.ends_with("busy") { vec![Session { last_activity: now_ms(), ..crate::fixtures::session("claude:claude:a") }] } else { Vec::new() };
        let (mut e, _jobs) = engine(&file, &paths, live);
        for p in &paths {
            e.git.lane_base.insert(p.clone(), None);
            let info = git::status(p, None);
            e.git.info.insert(p.clone(), info);
        }
        e.git.keep_git(&e.published);
        let start = Instant::now();
        while e.git.kept.read().is_empty() && start.elapsed() < Duration::from_secs(60) {
            std::thread::sleep(Duration::from_millis(10));
        }
        let kept = e.git.kept.read();
        assert_eq!(kept.keys().collect::<Vec<_>>(), [&paths[0]]);
        // It names branches and commits: yours alone to read.
        if !crate::os::is_windows() {
            assert_eq!(crate::os::files::mode_of(&std::fs::metadata(&file).unwrap()) & 0o777, 0o600);
        }
        let k = &kept[&paths[0]];
        assert_eq!(k.info, e.git.info[&paths[0]]);
        assert!(k.memo.is_of(&git::last_head(&paths[0]).unwrap(), Some("fix"), None));
        assert!(!k.memo.is_of("another", Some("fix"), None) && !k.memo.is_of(&git::last_head(&paths[0]).unwrap(), None, None));
    }

    /// A worktree whose session you archived while it works, or that runs one nobody has prompted
    /// yet, isn't idle.
    #[test]
    fn a_worktree_is_not_idle_while_a_session_off_the_board_runs_in_it() {
        let paths: Vec<PathBuf> = ["/w/idle", "/w/archived", "/w/unprompted"].iter().map(PathBuf::from).collect();
        let (e, _jobs) = engine(Path::new("/w"), &paths, |_| Vec::new());
        assert_eq!(idle_worktrees(&e.published).len(), 3);
        let at_work = Session { archived: true, live: true, ..crate::fixtures::session("claude:claude:a") };
        let mut board = Board { lanes: vec![crate::fixtures::lane("/w/archived", vec![at_work])], ..Board::default() };
        let mut archived = crate::archived::ArchivedIndex::extract(&mut board);
        archived.set_unlisted_running([("/w/unprompted".to_string(), 1)].into());
        e.published.write().unwrap().archived = Arc::new(archived);
        assert_eq!(idle_worktrees(&e.published), [paths[0].clone()].into());
    }

    /// A detached HEAD is written down as one, not as a branch nobody knows.
    #[test]
    fn a_detached_worktree_is_known_for_one_by_the_next_server() {
        let memo = |branch: serde_json::Value| -> git::Memo {
            serde_json::from_value(serde_json::json!({
                "key": { "head": "c1", "base": "origin/main" }, "branch": branch, "upstream_present": false, "last_commit": null,
                "base_counts": [1, 2], "stat": [3, 4], "stat_clean": true, "unpushed": 1,
                "unpushed_origin": { "Local": { "landed": false, "watch_files": ["src/a.rs"] } },
            }))
            .unwrap()
        };
        let detached = memo("".into());
        let again: git::Memo = serde_json::from_str(&serde_json::to_string(&detached).unwrap()).unwrap();
        assert_eq!(again, detached);
        assert!(again.is_of("c1", None, Some("origin/main")));
        assert!(!memo(serde_json::Value::Null).is_of("c1", None, Some("origin/main")), "not known");
    }
}
