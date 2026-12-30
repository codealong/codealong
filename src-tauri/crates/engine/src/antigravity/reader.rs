//! Antigravity's conversations for the board (`harness::Reader`): each account's summary tables
//! as last read, the command line's processes and the logs they keep, and whether the app's agent
//! runs. The engine reads them off its thread (off_thread.rs).

use super::*;

/* ---- Reading conversations for the board ---- */

/// Antigravity's conversations for the board: each account's summary tables as last read, newest
/// first, the command line's processes, and whether the app's agent runs. The engine has it
/// through `off_thread::OffThread`, which reads into a copy of it.
#[derive(Default, Clone)]
pub struct Reader {
    pub(super) conversations: HashMap<String, Vec<Conversation>>,
    pub(super) marks: crate::harness::DatabaseMarks,
    pub(super) cache: cache::ConvCache,
    pub(super) processes: Vec<Process>,
    /// The log of each process that has a conversation open, by its pid, as far as it's read.
    pub(super) logs: HashMap<u32, LogRead>,
    pub(super) app_running: bool,
    pub(super) looked_at: Option<Instant>,
    /// The commands conversations' turns left running in the background (`watch_background`).
    pub(super) background: procs::LeftRunning,
    /// Transcript paths (including subagents) and their last-read byte offsets (`records.rs`).
    pub(super) log_tracker: records::LogTracker,
}

/// What a read of an account goes by. Its own, so it can go to another thread: a `Look` borrows
/// what you've seen.
pub(super) struct Asked {
    account: AccountCfg,
    since: i64,
    pinned: HashSet<String>,
}

impl Asked {
    pub(super) fn of(a: &AccountCfg, look: &Look) -> Asked {
        Asked { account: a.clone(), since: look.since, pinned: look.seen.pinned_ids("antigravity", &a.name) }
    }
}

impl Reader {
    /// Reads an account's summary tables again, and for the conversations that changed or that
    /// a process has open, the end of their records. Reports whether a new conversation appeared
    /// and whether the account's conversations or processes changed at all.
    pub(super) fn reread(&mut self, a: &AccountCfg, look: &Look) -> Applied {
        self.reread_at(a, look, SystemTime::now())
    }

    pub(super) fn reread_at(&mut self, a: &AccountCfg, look: &Look, now_sys: SystemTime) -> Applied {
        self.read(&Asked::of(a, look), &look.ps, now_sys)
    }

    pub(super) fn read(&mut self, Asked { account: a, since, pinned }: &Asked, ps: &procs::Listing, now_sys: SystemTime) -> Applied {
        let dirs = folders(&a.home_path());
        // A change in the command line's folder is often a process that came or went, which the
        // processes the engine last listed may show (`Look::ps`: as of its last tick).
        let mut procs_changed = false;
        if dirs.iter().any(|f| f.cli) && self.looked_at.map_or(true, |t| t.elapsed() >= Duration::from_secs(2)) {
            procs_changed = self.look_at_processes(ps);
        }
        // A conversation a process has open is read whatever its row's time: one opened and
        // never prompted has none (gorm's zero), and one resumed can be older than `since`.
        // Left out, it would read as one just started (`started`).
        let mut keep = pinned.clone();
        keep.extend(self.processes.iter().flat_map(|p| p.conversations.iter().cloned()));
        let prev = self.conversations.remove(&a.name).unwrap_or_default();
        let before: HashMap<&str, &Conversation> = prev.iter().map(|c| (c.id.as_str(), c)).collect();
        let (all_top, nested) = records::read_split(&dirs, *since, &keep);
        let mut rows = once_each(all_top, |c| keeps_record(&c.dir, &c.id));
        rows.retain(|c| !side::is_hidden(&c.id));
        let listed: HashSet<String> = rows.iter().map(|c| c.id.clone()).collect();
        // A side copy doesn't come back by its process either: one a server started before it
        // became a new build (serve.rs `hand_over`) runs its turn out unknown to `side::runs`.
        // External ACP processes write their summary row once prompted and hold no presence lock.
        rows.extend(self.processes.iter().filter(|p| !p.acp && p.primary_conversation().is_some_and(|id| !listed.contains(id) && !side::is_hidden(id))).filter_map(|p| started(&dirs, p)));
        rows.sort_by(|x, y| y.last_modified.cmp(&x.last_modified));
        let mut added = false;
        for c in &mut rows {
            c.title = rename::annotation_title(&c.dir, &c.id).or(c.title.take());
            let process = process_of(&self.processes, &c.id);
            let held = process.is_some();
            let want_steps_now = c.running() || held;
            c.read_again = held;
            if let Some(log) = process.and_then(|p| self.logs.get_mut(&p.pid)) {
                log.read_on();
                c.said = log.said.clone();
            }
            let old = before.get(c.id.as_str()).copied();
            match old {
                // Not the first read after a process let go of it, which may have written its
                // last steps (a prompt's among them) since the read before, under a row another
                // `agy` wrote back as it was then; nor after a read of its database that was
                // behind.
                Some(old) if !held && !old.read_again && old.last_modified == c.last_modified && old.step_count == c.step_count => {
                    c.tail = old.tail.clone();
                    c.asked = old.asked.clone();
                    c.started_at = old.started_at;
                    c.prompted_at = old.prompted_at;
                    c.latest_step_at = old.latest_step_at;
                    c.mode = old.mode.clone();
                    c.failed = old.failed.clone();
                    c.flagged = old.flagged;
                    c.model = old.model.clone();
                    if want_steps_now {
                        let now = cache::steps_now(&c.dir, &c.id);
                        (c.step_under_way, c.waiting, c.turn_ended) = (now.0, now.1, now.2);
                        c.latest_step_at = c.latest_step_at.max(now.3);
                    }
                }
                old => {
                    added |= old.is_none();
                    self.cache.refresh(c, old, held, want_steps_now, now_sys);
                }
            }
            // When you last prompted it, by the prompt's own step: the summary's copy of that time
            // can be an older row another `agy` wrote back. The terminal UI's log says a prompt
            // went in before its step is written, as `agy` works out the agent's settings between
            // the two (7 to 525 ms later here, 2026-11-20), so the log counts only until the step
            // is there. Counted after, the time would move on by those milliseconds as the step's
            // own came back, with no prompt sent, taking the tags and replies given on it with it
            // (`board::moved_on`). The same goes for a conversation the table doesn't list yet,
            // timed to the second by its transcript (`started`).
            c.last_input = c.last_input.max(c.prompted_at).max(c.unwritten_prompt());
            // A turn that went in the default agent mode ran with what the tool permission asks
            // now, which the process keeps for when it's back in the default after a turn in
            // another mode.
            if c.said.prompted_in_default(&c.id) && c.mode.is_some() {
                c.said.default_turn = c.mode.clone();
                if let Some(log) = process.and_then(|p| self.logs.get_mut(&p.pid)) {
                    log.said.default_turn = c.mode.clone();
                }
            }
            // An idle row after Escape is the UI's own, whatever its time and count.
            c.idled_by_another = held && idled_by_another(before.get(c.id.as_str()).copied(), c) && !c.said.stopped_last();
        }
        let (lines, found) = self.log_tracker.record_and_prune(&a.name, &rows, &nested, &self.conversations);
        let dirty = procs_changed || prev != rows;
        self.conversations.insert(a.name.clone(), rows);
        let live_keys: HashSet<(PathBuf, String)> = self.conversations.values().flatten().map(|c| (c.dir.clone(), c.id.clone())).collect();
        self.cache.retain_keys(&live_keys);
        Applied { dirty, added, lines, found }
    }

    /// Looks at the processes again, and finds the log of each that has a conversation open.
    /// True when they changed.
    pub(super) fn look_at_processes(&mut self, ps: &procs::Listing) -> bool {
        self.looked_at = Some(Instant::now());
        let (processes, app_running) = processes(ps.all());
        let changed = processes != self.processes || app_running != self.app_running;
        self.processes = processes;
        self.app_running = app_running;
        self.track_logs();
        changed
    }

    /// Whether the processes changed since the last look. When they did they stay as they were, for
    /// the read that follows to look at (`look_at_processes`): a process that went shows with what
    /// its conversation says once it's gone.
    pub(super) fn processes_moved(&mut self, ps: &procs::Listing) -> bool {
        let (processes, app_running) = processes(ps.all());
        if processes != self.processes || app_running != self.app_running {
            return true;
        }
        self.looked_at = Some(Instant::now());
        self.track_logs();
        false
    }

    /// Keeps the logs of the terminal/print processes that have a conversation open, finding a
    /// new one's own among those it has open once. External ACP processes don't write terminal UI
    /// logs (`cli-*.log`).
    pub(super) fn track_logs(&mut self) {
        let holding: Vec<&Process> = self.processes.iter().filter(|p| !p.acp && !p.conversations.is_empty()).collect();
        self.logs.retain(|pid, _| holding.iter().any(|p| p.pid == *pid));
        for p in holding {
            if !self.logs.contains_key(&p.pid) {
                if let Some(log) = own_log(&p.logs, p.pid).and_then(LogRead::new) {
                    self.logs.insert(p.pid, log);
                }
            }
        }
    }

    /// Reads every account's conversations afresh.
    pub(super) fn scan(&mut self, accounts: &[AccountCfg], look: &Look) {
        crate::harness::ScanPool::run(crate::harness::scan_threads(), |pool| {
            let _ = self.scan_in(accounts, look, pool);
        });
    }

    pub(super) fn scan_in(&mut self, accounts: &[AccountCfg], look: &Look, pool: &crate::harness::ScanPool<'_, '_>) -> Vec<String> {
        self.conversations.clear();
        self.cache.clear();
        self.log_tracker.clear();
        if accounts.is_empty() {
            return Vec::new();
        }
        self.look_at_processes(&look.ps);
        let now_sys = SystemTime::now();
        let base = Reader {
            processes: self.processes.clone(),
            logs: self.logs.clone(),
            app_running: self.app_running,
            looked_at: self.looked_at,
            ..Reader::default()
        };
        let jobs: Vec<_> = accounts.iter().map(|a| (Asked::of(a, look), base.clone(), look.ps.clone())).collect();
        let results = pool.map(jobs, move |(asked, mut reader, ps)| {
            reader.read(&asked, &ps, now_sys);
            reader
        });
        let mut failed = Vec::new();
        for (slot, result) in results.into_iter().enumerate() {
            let Some(reader) = result else {
                failed.push(format!("antigravity account {}", accounts[slot].name));
                continue;
            };
            self.conversations.extend(reader.conversations);
            self.cache.merge(reader.cache);
            self.log_tracker.merge(reader.log_tracker);
            for (pid, log) in reader.logs {
                if self.logs.get(&pid).is_none_or(|cur| log.read_to > cur.read_to || (cur.said.default_turn.is_none() && log.said.default_turn.is_some())) {
                    self.logs.insert(pid, log);
                }
            }
        }
        failed
    }

    /// Whether an account's conversations changed since the last look: its summary tables, the
    /// databases of the conversations under way or open in a process, where steps are written, and
    /// one starts to wait on you, without the summary changing; and the logs of the terminal UIs
    /// (`told`, those that say something new), where a message you type while a turn runs is the
    /// only sign of it.
    pub(super) fn changed(&mut self, a: &AccountCfg, told: &[PathBuf]) -> bool {
        let mut changed = false;
        for f in folders(&a.home_path()) {
            changed |= self.marks.changed(&format!("{}|{}", a.name, f.path.display()), &f.path.join(SUMMARIES));
            changed |= told.iter().any(|log| log.starts_with(&f.path));
        }
        let held = |c: &&Conversation| self.processes.iter().any(|p| p.holds(&c.id));
        let active: Vec<&Conversation> = self.conversations.get(&a.name).into_iter().flatten().filter(|c| c.running() || held(c)).collect();
        changed |= self.log_tracker.changed_for(&a.name, &active);
        for c in &active {
            let db = c.dir.join("conversations").join(format!("{}.db", c.id));
            changed |= self.marks.changed(&db.to_string_lossy(), &db);
        }
        changed
    }

    /// Reads on in the terminal UIs' logs: the ones that say something new.
    pub(super) fn told(&mut self) -> Vec<PathBuf> {
        self.logs.values_mut().filter_map(|l| l.read_on().then(|| l.path.clone())).collect()
    }

    pub(super) fn sessions(&self, account: &AccountCfg, look: &Look) -> Vec<Session> {
        let rows = self.conversations.get(&account.name).map(|v| v.as_slice()).unwrap_or(&[]);
        if rows.is_empty() {
            return Vec::new();
        }
        let archived = look.seen.archived_lookup(Harness::Antigravity.config(), &account.name);
        rows.iter()
            .filter_map(|c| {
                let key = Session::key_for(Harness::Antigravity, &account.name, &c.id);
                let process = process_of(&self.processes, &c.id);
                let left = self.background_of(c, look).map(|b| Conversation { background: Some(b), ..c.clone() });
                let mut s = session::antigravity_session_for(account, left.as_ref().unwrap_or(c), process, self.app_running, look.seen.seen_at(&key), look.now, crate::acp::has_turn(&key))?;
                s.archived = archived.archived_here(&key, s.last_activity);
                Some(s)
            })
            .collect()
    }

    pub(super) fn live_unlisted(&self, account: &AccountCfg, look: &Look) -> Vec<(String, Option<u32>)> {
        let rows = self.conversations.get(&account.name).map(|v| v.as_slice()).unwrap_or(&[]);
        rows.iter()
            .filter_map(|c| {
                let process = process_of(&self.processes, &c.id)?;
                let key = Session::key_for(Harness::Antigravity, &account.name, &c.id);
                let left = self.background_of(c, look).map(|b| Conversation { background: Some(b), ..c.clone() });
                if session::antigravity_session_for(account, left.as_ref().unwrap_or(c), Some(process), self.app_running, look.seen.seen_at(&key), look.now, crate::acp::has_turn(&key)).is_some() {
                    return None;
                }
                let cwd = c.cwd.as_deref().filter(|s| !s.is_empty())?;
                Some((cwd.to_string(), Some(process.pid)))
            })
            .collect()
    }
}

/// The process that currently holds conversation `id`, preferring an interactive terminal UI if
/// both a terminal and a non-terminal process somehow hold the same id.
fn process_of<'a>(processes: &'a [Process], id: &str) -> Option<&'a Process> {
    processes.iter().filter(|p| p.holds(id)).max_by_key(|p| p.terminal)
}

/// The same conversation once, should two folders' tables both claim it: the copy read from the
/// folder that keeps its record (`keeps`), else the first. The hub app's table claims command line
/// conversations as its own once the app is restarted (2.25.0 on 2026-10-22: `app_data_dir` its
/// own, `source` the command line's), while `agy` goes on writing them in its folder; read as the
/// app's, one running in a terminal opened the app, which doesn't show it, with the app's word on
/// whether a turn was under way.
pub(super) fn once_each(rows: Vec<Conversation>, keeps: impl Fn(&Conversation) -> bool) -> Vec<Conversation> {
    let mut out: Vec<Conversation> = Vec::with_capacity(rows.len());
    let mut at: HashMap<String, usize> = HashMap::new();
    for c in rows {
        match at.get(&c.id) {
            Some(&i) => {
                if !keeps(&out[i]) && keeps(&c) {
                    out[i] = c;
                }
            }
            None => {
                at.insert(c.id.clone(), out.len());
                out.push(c);
            }
        }
    }
    out
}
