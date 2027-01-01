//! Codex's thread reader (`harness::Reader`): each account's thread names, the rollouts read
//! so far, the messages the app holds for its threads, the approvals its hook noted, and which
//! rollouts a Codex process holds.

use super::*;

/* ---- Reading threads for the board ---- */

/// Codex's threads for the board (`harness::Reader`): each account's thread names, the rollouts
/// read so far, the messages the app holds for them, and the terminals that show threads.
#[derive(Default)]
pub struct Reader {
    /// Thread names by account (`session_index.jsonl`).
    pub(super) index: HashMap<String, HashMap<String, (String, i64)>>,
    /// The messages the app holds for each thread until its turn ends, by account
    /// (`queue::read`), and how each account's queue stood when it was read.
    pub(super) queues: HashMap<String, HashMap<String, Vec<QueuedMessage>>>,
    queue_marks: DatabaseMarks,
    /// Each rollout with its account, what it said, and how far it's been read. `None` marks a
    /// thread that's never shown (a guardian review, a subagent), so its constant writes are
    /// ignored.
    pub(super) rollouts: HashMap<PathBuf, (String, Option<(ThreadInfo, u64)>)>,
    /// Codex's terminal UIs: which threads are open in a terminal, and which one.
    terminals: Vec<Terminal>,
    /// When Codex's processes were last looked at, and the rollouts of open turns none of them
    /// held then, by file name (`let_go_now`); None when that couldn't be told.
    pub(super) let_go: Option<(i64, HashSet<OsString>)>,
    /// The processes holding each rollout looked at (`held_rollouts`), each with when it
    /// started, and when that look was, the last at that rollout that could say (a quiet thread
    /// isn't looked at); and when each rollout was last let go of or handed from a process that's
    /// gone to another (`note_holders`): a background terminal that started before either was a
    /// process's gone by (`terminals_since`).
    holders: HashMap<OsString, (Vec<(u32, i64)>, i64)>,
    taken_up: HashMap<OsString, i64>,
    /// How long each open turn's rollout was at that look.
    open_lens: HashMap<PathBuf, u64>,
    /// When the app's processes ended, for the turns stopped (`applog`).
    quits: applog::Quits,
    /// The rollouts whose last turn was stopped as the app quit rather than by you, as of the
    /// last look at the processes (`stopped_by_quit_now`).
    stopped_by_quit: HashSet<PathBuf>,
    /// Whether each account's terminal UIs list Approve for me under `/permissions` by its
    /// config.toml (`approve_for_me_offered`), read again as that changes, and since when that's
    /// held for sure: the file's last change as it was first read (when it was read, where there
    /// was none: when it went can't be told), else when a change was seen to turn it.
    approve_for_me: HashMap<String, (bool, i64)>,
    /// The approvals Codex's hook handed over (asks.rs), and when their folder last changed.
    notes: Vec<asks::Note>,
    notes_mark: Option<std::time::SystemTime>,
    /// Whether each account has `auth.json` (`has_sign_in`), so sign-in and sign-out refresh the
    /// bar's usage chip immediately.
    signed_in: HashMap<String, bool>,
}

impl Reader {
    /// Whether a terminal UI's `/permissions` lists Approve for me, where Codealong can vouch for
    /// what it read as it started, and None where it can't: its command line sets a profile or
    /// the feature (`Terminal::own_features`), the account's config.toml has said otherwise
    /// since it started (or may have: its last change before Codealong read it came after), or
    /// a project's or the system's config may say (`others_may_say`) in the folder it read
    /// config for. That's the folder the thread's rollout says it ran in since the terminal UI
    /// started (`ThreadInfo::said_cwd`), which only it writes then: neither its process's folder
    /// nor its `-C` is, for a resume, whose prompt can pick the thread's own (0.162.1's
    /// `resolve_cwd_for_resume_or_fork`). A resume writes its settings as it starts, and a new
    /// thread has no rollout before its first turn (0.162.1, 2026-10-24), so a terminal UI gets
    /// its list as soon as the board has it.
    fn vouched(&self, account: &AccountCfg, t: &Terminal, th: &ThreadInfo) -> Option<bool> {
        let &(offered, since) = self.approve_for_me.get(&account.name)?;
        let (cwd, _) = th.said_cwd.as_ref().filter(|(_, at)| *at >= t.started_at)?;
        (!t.own_features && t.started_at >= since && !others_may_say(Path::new(cwd), &account.home_path(), t.started_at, &["guardian_approval", "profile"])).then_some(offered)
    }

    /// Reads the approvals Codex's hook handed over again when their folder changed (a note
    /// written, or taken away). Whether they're other than before.
    fn read_notes(&mut self, now: i64) -> bool {
        let dir = asks::dir();
        let mark = std::fs::metadata(&dir).and_then(|m| m.modified()).ok();
        if mark.is_some() && mark == self.notes_mark {
            return false;
        }
        self.notes_mark = mark;
        let before: Vec<PathBuf> = self.notes.iter().map(|n| n.file.clone()).collect();
        self.notes = asks::read(&dir, now, std::mem::take(&mut self.notes));
        !self.notes.iter().map(|n| &n.file).eq(&before)
    }

    /// The rollouts of turns left open, or of threads whose rollouts say they left commands running
    /// in background terminals, that no Codex process holds now (`held_rollouts`), as of this
    /// look, and keeps how long each one's rollout is for the next. Codex's processes are looked
    /// at only while some turn is open or some command runs. A thread nothing holds runs no
    /// terminals: they went with the process that ran it, which may have written no end for them
    /// (`board::codex_tasks`).
    pub(super) fn let_go_now(&mut self, look: &Look) -> Option<(i64, HashSet<OsString>)> {
        // Each as long as it was at the last look, else as far as it's been read.
        let open: Vec<(&Path, u64)> = self
            .rollouts
            .iter()
            .filter_map(|(path, (_, parsed))| parsed.as_ref().filter(|(th, _)| th.turn_open || !th.terminals.running.is_empty()).map(|(_, read)| (path.as_path(), self.open_lens.get(path).copied().unwrap_or(*read))))
            .collect();
        let len_now = |p: &Path| std::fs::metadata(p).ok().map(|m| m.len());
        let lens: HashMap<PathBuf, u64> = open.iter().filter_map(|(p, _)| Some((p.to_path_buf(), len_now(p)?))).collect();
        let held = if open.is_empty() { Some(HashMap::new()) } else { held_rollouts(look.ps.all()) };
        let gone = held.as_ref().map(|held| let_go(&open, held, |p| lens.get(p).copied()));
        // As of the processes' listing, which can be older than the look (the engine lists them
        // off its thread): a rollout written since may be a process it didn't list (`held`).
        let at = look.ps.at().unwrap_or(look.now);
        if let Some(held) = held {
            let names: Vec<OsString> = open.iter().filter_map(|(p, _)| p.file_name()).map(OsString::from).collect();
            self.note_holders(&names, held, at);
        }
        self.open_lens = lens;
        Some((at, gone?))
    }

    /// Takes in which processes hold the rollouts looked at (`names`) as of `at`, once for each
    /// change: the background terminals a process ran go with it, whether or not it wrote their
    /// end, and one that takes the thread up after it doesn't have them, even one that was running
    /// already (the app's app-server taking up a thread a terminal UI ran). One let go of is taken
    /// up afresh as of this look, since nothing starts a terminal in a thread nothing holds. One
    /// handed from a process that's gone to another between two looks is as of the last look at
    /// it that saw the one before: the handover came some time after it, and a terminal the new
    /// one started before this look is its own.
    pub(super) fn note_holders(&mut self, names: &[OsString], held: HashMap<OsString, Vec<(u32, i64)>>, at: i64) {
        for name in names {
            let now: Vec<u32> = held.get(name).map(|h| h.iter().map(|(pid, _)| *pid).collect()).unwrap_or_default();
            let taken = match self.holders.get(name) {
                Some((before, _)) if now.is_empty() && !before.is_empty() => Some(at),
                Some((before, seen)) if !now.is_empty() && before.iter().any(|(pid, _)| !now.contains(pid)) => Some(*seen),
                Some(_) => None,
                // The first look at it finds it held by none.
                None => now.is_empty().then_some(at),
            };
            if let Some(taken) = taken {
                self.taken_up.insert(name.clone(), taken);
            }
        }
        for name in names {
            self.holders.insert(name.clone(), (held.get(name).cloned().unwrap_or_default(), at));
        }
    }

    /// The earliest a background terminal of the thread whose rollout is `path` can have started
    /// and still run (`board::codex_tasks`): after the earliest process holding it started, and
    /// after it was last let go of or handed on (`note_holders`). None where nothing says. Not
    /// known across a relaunch of Codealong: an older process taking a thread up while Codealong
    /// wasn't running isn't told.
    pub(super) fn terminals_since(&self, path: &Path) -> Option<i64> {
        let name = path.file_name()?;
        let started = self.holders.get(name).and_then(|(h, _)| h.iter().map(|(_, at)| *at).min());
        started.max(self.taken_up.get(name).copied())
    }

    /// The background terminals the board lists running for each thread whose rollout says a
    /// command still runs (`board::codex_tasks`), for whether a look changed them.
    fn terminals_shown(&self, now: i64) -> Vec<(PathBuf, Vec<String>)> {
        let mut all: Vec<(PathBuf, Vec<String>)> = self
            .rollouts
            .iter()
            .filter_map(|(path, (_, parsed))| Some((path, &parsed.as_ref()?.0)))
            .filter(|(_, th)| !th.terminals.running.is_empty())
            .map(|(path, th)| (path.clone(), session::codex_tasks(th, self.held(path, th), self.terminals_since(path), now).into_iter().filter(|t| t.ended_at.is_none()).map(|t| t.id).collect()))
            .collect();
        all.sort();
        all
    }

    /// The rollouts whose last turn was stopped as the app quit (`applog::Quits`), as of this look.
    fn stopped_by_quit_now(&mut self, look: &Look) -> HashSet<PathBuf> {
        self.quits.look(look.ps.all());
        let dir = applog::dir();
        let stopped: Vec<(PathBuf, i64)> = self.rollouts.iter().filter_map(|(path, (_, parsed))| Some((path.clone(), parsed.as_ref()?.0.interrupted_at?))).collect();
        stopped.into_iter().filter(|(_, at)| self.quits.quit_at(&dir, *at)).map(|(path, _)| path).collect()
    }

    /// Whether a Codex process held a thread's rollout when last looked, None when that isn't
    /// known. One written since the look is taken as held: something is running it.
    pub(super) fn held(&self, path: &Path, th: &ThreadInfo) -> Option<bool> {
        held_by(self.let_go.as_ref(), path, th.last_ts)
    }

    /// Whether a new look at the processes says otherwise than the last of any thread
    /// (`held`): it let go of other rollouts, or it's of another time, and a rollout was
    /// written between the two.
    pub(super) fn let_go_differs(&self, next: &Option<(i64, HashSet<OsString>)>) -> bool {
        self.rollouts.iter().filter_map(|(path, (_, parsed))| Some((path, parsed.as_ref()?.0.last_ts))).any(|(path, ts)| held_by(self.let_go.as_ref(), path, ts) != held_by(next.as_ref(), path, ts))
    }

    /// Loads the threads archived from Codealong from `archived_sessions`, so its Archived list
    /// can show them, and drops ones that were unarchived or are no longer listed. One unarchived
    /// is read where Codex put it back, under `sessions`, at once: the watcher may not have said
    /// so yet, and a thread quiet since before the look isn't read there by itself
    /// (`rollout_files`), so it would leave the board, and a message sent as it's unarchived
    /// (actions.rs `unarchive_to_send`) wouldn't find it. One archived leaves `sessions`, where
    /// Codex moved it from, at once too: the board the engine publishes as it archives one is
    /// the board a window waits for before it stops hiding the session (`Handle::archive`), and
    /// with its old rollout still read there, the session came back to the lists until the
    /// watcher or the next tick said it had gone.
    fn refresh_archived(&mut self, accounts: &[AccountCfg], look: &Look) {
        for a in accounts {
            let home = a.home_path();
            let dir = home.join("archived_sessions");
            let ids = look.seen.archived_ids("codex", &a.name);
            let back: HashSet<String> = self.rollouts.iter().filter(|(path, (acct, _))| acct == &a.name && path.starts_with(&dir)).filter_map(|(path, _)| thread_id_of(path)).filter(|id| !ids.contains(id)).collect();
            self.rollouts.retain(|path, (acct, _)| acct != &a.name || !path.starts_with(&dir) || (path.exists() && thread_id_of(path).map(|id| ids.contains(&id)).unwrap_or(false)));
            // One Codex wouldn't archive stays where it was, read as archived in Codealong only.
            self.rollouts.retain(|path, (acct, _)| acct != &a.name || path.starts_with(&dir) || path.exists() || !thread_id_of(path).is_some_and(|id| ids.contains(&id)));
            let back = if back.is_empty() { Vec::new() } else { rollout_files(&home, i64::MAX, &back) };
            for (path, m) in archived_rollout_files(&home, &ids).into_iter().chain(back) {
                if !self.rollouts.contains_key(&path) {
                    let parsed = parse_rollout(&path, m, None);
                    self.rollouts.insert(path, (a.name.clone(), parsed));
                }
            }
        }
    }

    /// FSEvents can hold back appends until a writer closes its file. Codex keeps rollouts open
    /// across turns, so their lengths are checked too, and only bytes not yet read are read.
    pub(super) fn poll_rollouts(&mut self, accounts: &[AccountCfg], look: &Look) -> Applied {
        let mut out = Applied::default();
        for a in accounts {
            let home = a.home_path();
            let sessions = home.join("sessions");
            let mut paths: BTreeSet<PathBuf> = read_now(&home, look, &a.name).into_iter().map(|(p, _)| p).collect();
            // Include known files so a removal or truncation is noticed as well.
            paths.extend(self.rollouts.iter().filter(|(p, (acct, _))| acct == &a.name && p.starts_with(&sessions)).map(|(p, _)| p.clone()));
            for p in paths {
                let unread = match self.rollouts.get(&p) {
                    Some((_, Some((_, offset)))) => std::fs::metadata(&p).map(|m| m.len() != *offset).unwrap_or(true),
                    // Guardian reviews and subagents still don't need to be parsed.
                    Some((_, None)) => false,
                    None => true,
                };
                if unread {
                    self.read_rollout(&a.name, &p, &mut out);
                }
            }
            let index = read_index(&home);
            if self.index.get(&a.name) != Some(&index) {
                self.index.insert(a.name.clone(), index);
                out.dirty = true;
            }
        }
        out
    }

    /// Reads on in a rollout that changed, or for the first time in a new one.
    pub(super) fn read_rollout(&mut self, account: &str, p: &Path, out: &mut Applied) {
        let prev = match self.rollouts.get(p) {
            // A thread that's never shown: skip its writes.
            Some((_, None)) => return,
            Some((_, Some(parsed))) => Some(parsed.clone()),
            None => None,
        };
        let is_new = prev.is_none();
        let from = prev.as_ref().map(|(_, off)| *off);
        match mtime_ms(p) {
            Some(m) => {
                let parsed = parse_rollout(p, m, prev);
                // A new rollout without its session meta yet says nothing of its thread, nor does
                // one whose meta was written since the parse: it's read again as it's written to,
                // and by the poll, not taken for one that never shows.
                if is_new && parsed.is_none() && !never_shown(p) {
                    return;
                }
                out.added |= is_new && parsed.is_some();
                if let (Some(from), Some((th, to))) = (from, parsed.as_ref()) {
                    out.lines.push(NewLines { path: p.to_path_buf(), from, to: *to, key: Session::key_for(Harness::Codex, account, &th.id) });
                }
                self.rollouts.insert(p.to_path_buf(), (account.to_string(), parsed));
            }
            None => {
                self.rollouts.remove(p);
            }
        }
        out.dirty = true;
    }
    pub(super) fn scan_in_hook(&mut self, accounts: &[AccountCfg], look: &Look, pool: &crate::harness::ScanPool<'_, '_>, after_queue_read: impl Fn(&AccountCfg) + Send + Sync + 'static) -> Vec<String> {
        self.index.clear();
        self.rollouts.clear();
        self.queues.clear();
        self.signed_in.clear();
        let mut failed = Vec::new();
        if !accounts.is_empty() {
            // Stamp each account's queue DB before reading it on a worker so a write that lands
            // between `queue::read` and folding results is still noticed by the next `glance`.
            for a in accounts {
                self.queue_marks.changed(&a.name, &a.home_path().join(queue::DB));
            }
            let jobs: Vec<_> = accounts
                .iter()
                .enumerate()
                .map(|(idx, a)| {
                    let kept = look.kept_ids("codex", &a.name);
                    let mut archived_ids = look.seen.archived_ids("codex", &a.name);
                    archived_ids.extend(kept.iter().cloned());
                    (idx, a.clone(), look.since, look.now, kept, look.seen.archived_only_here_at("codex", &a.name), archived_ids)
                })
                .collect();
            let prepped = pool.map(jobs, move |(idx, a, since, now, pinned, shelved, archived_ids)| {
                let home = a.home_path();
                let (signed_in, index) = (has_sign_in(&home), read_index(&home));
                let approve_for_me = (approve_for_me_offered(&home), mtime_ms(&home.join("config.toml")).unwrap_or(now));
                let queues = queue::read(&home);
                after_queue_read(&a);
                let sized = |files: Vec<(PathBuf, i64)>| -> Vec<(PathBuf, i64, u64)> {
                    files.into_iter().map(|(p, m)| (p.clone(), m, std::fs::metadata(&p).map(|meta| meta.len()).unwrap_or(0))).collect()
                };
                let active_files = sized(read_now_with(&home, since, &pinned, &shelved));
                let archived_files = sized(archived_rollout_files(&home, &archived_ids));
                (idx, signed_in, index, approve_for_me, queues, active_files, archived_files)
            });
            let mut all_files: Vec<(usize, bool, PathBuf, i64, u64)> = Vec::new();
            for (slot, result) in prepped.into_iter().enumerate() {
                let Some((idx, signed_in, index, approve_for_me, queues, active_files, archived_files)) = result else {
                    failed.push(format!("codex account {}", accounts[slot].name));
                    continue;
                };
                let a = &accounts[idx];
                self.signed_in.insert(a.name.clone(), signed_in);
                self.index.insert(a.name.clone(), index);
                self.approve_for_me.insert(a.name.clone(), approve_for_me);
                self.queues.insert(a.name.clone(), queues);
                all_files.extend(active_files.into_iter().map(|(p, m, len)| (idx, false, p, m, len)));
                all_files.extend(archived_files.into_iter().map(|(p, m, len)| (idx, true, p, m, len)));
            }
            // Schedule largest rollouts first across the shared worker pool so multi-hundred-MB
            // active or archived rollouts start immediately alongside the rest.
            all_files.sort_by(|a, b| b.4.cmp(&a.4));
            let file_accounts: Vec<usize> = all_files.iter().map(|(idx, _, _, _, _)| *idx).collect();
            let parsed = pool.map(all_files, |(idx, archived, path, mtime, _)| {
                let parsed = parse_rollout(&path, mtime, None);
                // Active rollouts made a moment ago may have no session meta yet: the poll reads
                // them once they do. Archived rollouts keep their entry even when unshown.
                (archived || parsed.is_some() || never_shown(&path)).then_some((idx, archived, path, parsed))
            });
            let mut active_by_acct: Vec<Vec<(PathBuf, Option<(ThreadInfo, u64)>)>> = vec![Vec::new(); accounts.len()];
            let mut archived_by_acct: Vec<Vec<(PathBuf, Option<(ThreadInfo, u64)>)>> = vec![Vec::new(); accounts.len()];
            for (acct_idx, result) in file_accounts.into_iter().zip(parsed) {
                let Some(maybe_parsed) = result else {
                    let label = format!("codex account {}", accounts[acct_idx].name);
                    if !failed.contains(&label) { failed.push(label); }
                    continue;
                };
                let Some((idx, archived, path, parsed)) = maybe_parsed else { continue };
                if archived { archived_by_acct[idx].push((path, parsed)); } else { active_by_acct[idx].push((path, parsed)); }
            }
            for (idx, list) in active_by_acct.into_iter().enumerate() {
                let name = &accounts[idx].name;
                for (path, parsed) in list { self.rollouts.insert(path, (name.clone(), parsed)); }
            }
            self.terminals = terminals(look.ps.all());
            self.let_go = self.let_go_now(look);
            self.stopped_by_quit = self.stopped_by_quit_now(look);
            for (idx, list) in archived_by_acct.into_iter().enumerate() {
                let a = &accounts[idx];
                let dir = a.home_path().join("archived_sessions");
                let ids = look.seen.archived_ids("codex", &a.name);
                self.rollouts.retain(|path, (acct, _)| acct != &a.name || path.starts_with(&dir) || path.exists() || !thread_id_of(path).is_some_and(|id| ids.contains(&id)));
                for (path, parsed) in list {
                    self.rollouts.entry(path).or_insert_with(|| (a.name.clone(), parsed));
                }
            }
        }
        self.notes_mark = None;
        self.read_notes(look.now);
        failed
    }
}

impl crate::harness::Reader for Reader {
    fn harness(&self) -> Harness {
        Harness::Codex
    }

    fn scan(&mut self, accounts: &[AccountCfg], look: &Look) {
        crate::harness::ScanPool::run(crate::harness::scan_threads(), |pool| {
            let _ = self.scan_in(accounts, look, pool);
        });
        crate::providerflags::flush();
    }

    fn scan_in(&mut self, accounts: &[AccountCfg], look: &Look, pool: &crate::harness::ScanPool<'_, '_>) -> Vec<String> {
        self.scan_in_hook(accounts, look, pool, |_| {})
    }

    fn needs_processes(&self) -> bool {
        true
    }

    fn watch(&self, account: &AccountCfg) -> Vec<(PathBuf, bool)> {
        let home = account.home_path();
        vec![(home.clone(), false), (home.join("sessions"), true)]
    }

    fn owns(&self, account: &AccountCfg, path: &Path) -> bool {
        path.starts_with(account.home_path())
    }

    fn apply(&mut self, account: &AccountCfg, paths: &[PathBuf], look: &Look) -> Applied {
        let home = account.home_path();
        let (index, sessions) = (home.join("session_index.jsonl"), home.join("sessions"));
        let mut out = Applied::default();
        if paths.contains(&index) {
            self.index.insert(account.name.clone(), read_index(&home));
            out.dirty = true;
        }
        if paths.contains(&home.join("auth.json")) {
            let now_in = has_sign_in(&home);
            if self.signed_in.insert(account.name.clone(), now_in) != Some(now_in) {
                out.dirty = true;
            }
        }
        if paths.contains(&home.join("config.toml")) {
            let offered = approve_for_me_offered(&home);
            if self.approve_for_me.get(&account.name).is_none_or(|(before, _)| *before != offered) {
                self.approve_for_me.insert(account.name.clone(), (offered, look.now));
                out.dirty = true;
            }
        }
        for p in paths.iter().filter(|p| p.starts_with(&sessions) && p.extension().and_then(|x| x.to_str()) == Some("jsonl")) {
            self.read_rollout(&account.name, p, &mut out);
        }
        out
    }

    fn tick(&mut self, accounts: &[AccountCfg], look: &Look) -> Applied {
        self.poll_rollouts(accounts, look)
    }

    /// The app's follow-up queue changes without a line in any rollout, and the watcher drops a
    /// database's writes: it's looked at here, and read again when it changed. So is the folder
    /// of approvals Codex's hook hands over, which is Codealong's, not an account's.
    fn glance(&mut self, accounts: &[AccountCfg], look: &Look) -> Applied {
        let mut out = Applied::default();
        if !accounts.is_empty() {
            out.dirty |= self.read_notes(look.now);
        }
        for a in accounts {
            let home = a.home_path();
            let now_in = has_sign_in(&home);
            if self.signed_in.insert(a.name.clone(), now_in) != Some(now_in) {
                out.dirty = true;
            }
            if !self.queue_marks.changed(&a.name, &home.join(queue::DB)) && self.queues.contains_key(&a.name) {
                continue;
            }
            let queued = queue::read(&home);
            out.dirty |= self.queues.get(&a.name).map_or(!queued.is_empty(), |before| *before != queued);
            self.queues.insert(a.name.clone(), queued);
        }
        out
    }

    fn processes(&mut self, accounts: &[AccountCfg], look: &Look) -> Applied {
        let mut out = Applied::default();
        if !accounts.is_empty() {
            let fresh = terminals(look.ps.all());
            out.dirty |= fresh != self.terminals;
            self.terminals = fresh;
            let shown = self.terminals_shown(look.now);
            let let_go = self.let_go_now(look);
            out.dirty |= self.let_go_differs(&let_go);
            self.let_go = let_go;
            // A thread taken up by another process lists none of the background terminals the one
            // before ran, whatever else changed.
            out.dirty |= self.terminals_shown(look.now) != shown;
            // The app writes the turns it stops as it quits before it's gone, so they're told from
            // yours once a look finds it gone.
            let stopped = self.stopped_by_quit_now(look);
            out.dirty |= stopped != self.stopped_by_quit;
            self.stopped_by_quit = stopped;
        }
        out
    }

    fn archives_changed(&mut self, accounts: &[AccountCfg], look: &Look) {
        self.refresh_archived(accounts, look);
    }

    fn sessions(&self, account: &AccountCfg, look: &Look) -> Vec<Session> {
        let index = self.index.get(&account.name);
        // Codex decides what's archived: its archived threads live in `archived_sessions`. Where
        // it wouldn't archive one, open elsewhere (`archived_in_codex`), Codealong's archive
        // holds it until it's active again.
        let archived_dir = account.home_path().join("archived_sessions");
        let archived = look.seen.archived_only_here_lookup(Harness::Codex.config(), &account.name);
        let mine = || self.rollouts.iter().filter_map(|(path, (acct, info))| info.as_ref().filter(|_| acct == &account.name).map(|(th, _)| (path, th)));
        let threads: Vec<(&str, &str, i64, i64, bool)> = mine().map(|(_, th)| (th.id.as_str(), th.cwd.as_str(), th.started_at.unwrap_or(0), th.last_ts, th.cli)).collect();
        let terminals = pair_terminals(&self.terminals, &threads);
        mine()
            .filter_map(|(path, th)| {
                let key = Session::key_for(Harness::Codex, &account.name, &th.id);
                let name = index.and_then(|i| i.get(&th.id)).map(|(n, _)| n.as_str());
                let asked = asks::waiting(th, &self.notes).map(|n| (n.what(), n.at));
                let held = self.held(path, th);
                // A question asked aside whose answer Codealong put into the turn it's taking no
                // longer waits on you, though its record asks it until the agent takes the answer.
                let answered;
                let th = match &th.asked_aside {
                    Some(a) if aside::open(Some(a), crate::acp::answered_aside(&key).as_deref()).is_none() => {
                        answered = ThreadInfo { asked_aside: None, ..th.clone() };
                        &answered
                    }
                    _ => th,
                };
                let mut s = session::codex_session_for(account, th, name, terminals.get(&th.id).copied(), held, self.stopped_by_quit.contains(path), look.seen.seen_at(&key), look.now, asked, crate::acp::has_turn(&key))?;
                s.tasks = session::codex_tasks(th, held, self.terminals_since(path), look.now);
                s.archived = path.starts_with(&archived_dir) || archived.archived_only_here(&key, s.last_activity);
                // What its terminal UI's `/permissions` lists, which Codealong picks from there
                // (cycle.rs), where that can be told; `cycle::overlay` keeps them where that tab
                // takes keys.
                if let Some(offered) = s.pid.and_then(|pid| self.terminals.iter().find(|t| t.pid == pid)).and_then(|t| self.vouched(account, t, th)) {
                    s.modes = rollout::picked_modes(offered);
                }
                if let Some(queued) = self.queues.get(&account.name).and_then(|q| q.get(&th.id)) {
                    s.queued_at = queued.iter().map(|m| m.at).max();
                    s.queued = queued.clone();
                }
                Some(s)
            })
            .collect()
    }

    fn live_unlisted(&self, account: &AccountCfg, look: &Look) -> Vec<(String, Option<u32>)> {
        let index = self.index.get(&account.name);
        let mine = || self.rollouts.iter().filter_map(|(path, (acct, info))| info.as_ref().filter(|_| acct == &account.name).map(|(th, _)| (path, th)));
        let threads: Vec<(&str, &str, i64, i64, bool)> = mine().map(|(_, th)| (th.id.as_str(), th.cwd.as_str(), th.started_at.unwrap_or(0), th.last_ts, th.cli)).collect();
        let terminals = pair_terminals(&self.terminals, &threads);
        mine()
            .filter_map(|(path, th)| {
                let &pid = terminals.get(&th.id)?;
                let key = Session::key_for(Harness::Codex, &account.name, &th.id);
                let name = index.and_then(|i| i.get(&th.id)).map(|(n, _)| n.as_str());
                let asked = asks::waiting(th, &self.notes).map(|n| (n.what(), n.at));
                let held = self.held(path, th);
                if session::codex_session_for(account, th, name, Some(pid), held, self.stopped_by_quit.contains(path), look.seen.seen_at(&key), look.now, asked, crate::acp::has_turn(&key)).is_some() {
                    return None;
                }
                (!th.cwd.is_empty()).then(|| (th.cwd.clone(), Some(pid)))
            })
            .collect()
    }

    fn cwds(&self) -> Vec<String> {
        self.rollouts.values().filter_map(|(_, t)| t.as_ref().map(|(t, _)| t.cwd.clone())).collect()
    }

    fn logs(&self) -> Vec<(PathBuf, String)> {
        self.rollouts.iter().filter_map(|(p, (a, parsed))| parsed.as_ref().map(|(th, _)| (p.clone(), Session::key_for(Harness::Codex, a, &th.id)))).collect()
    }

    /// Codex's limits come with each turn, in the rollouts read anyway, and with each read of
    /// the account's resets (resets.rs `report`), the newest of them winning.
    fn usage(&self, account: &AccountCfg, now: i64) -> Option<Usage> {
        let signed_in = self.signed_in.get(&account.name).copied().unwrap_or_else(|| has_sign_in(&account.home_path()));
        let read = resets::report(account);
        let reports = self.rollouts.values().filter(|(acct, _)| acct == &account.name).filter_map(|(_, p)| p.as_ref().map(|(th, _)| &th.rate_limits));
        Some(usage::codex(account, signed_in, reports.chain(read.as_ref()), now))
    }
}

/// The rollouts of open turns, of `open` (each with how long it was when last looked at, else as
/// far as it's been read), that no Codex process holds (`held`), by file name. One that has grown
/// since is left out: a turn that ends writes `task_complete` and may let go of its rollout
/// between the read and the look at the processes, and it's read again next. A writer killed
/// partway through a line leaves a rollout longer than the lines read for good, which the next
/// look finds the same length.
/// Whether a thread's rollout, last written then, was held as of a look at the processes
/// (`Reader::held`).
fn held_by(let_go: Option<&(i64, HashSet<OsString>)>, path: &Path, last_ts: i64) -> Option<bool> {
    let (at, gone) = let_go?;
    Some(last_ts > *at || !path.file_name().is_some_and(|n| gone.contains(n)))
}

pub(super) fn let_go<V>(open: &[(&Path, u64)], held: &HashMap<OsString, V>, len_now: impl Fn(&Path) -> Option<u64>) -> HashSet<OsString> {
    open.iter()
        .filter(|(path, read)| len_now(path) == Some(*read))
        .filter_map(|(path, _)| path.file_name())
        .filter(|n| !held.contains_key(*n))
        .map(OsString::from)
        .collect()
}
