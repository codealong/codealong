//! The harnesses' readers as the engine drives them (`harness::Reader`, one for each harness):
//! the scan of each, what each is given to go by as it reads (`look`), the glance at what the
//! watcher never hears of, the tick, and taking in what a read came to (`take`). And the process
//! table they all look at: each tick lists it off this thread (`list_processes`,
//! `on_processes`), and the readers look at the last listing, so that none of them runs `ps`
//! here. The one time a reader lists it itself is a scan before anything has (at launch, or a
//! one-pass engine's): the first reader that needs it lists it then, once, on the thread the
//! scan runs on (`scan_sessions`).

use super::*;

/// How far back sessions are read.
const WINDOW_MS: i64 = 14 * DAY_MS;

impl Engine {
    /// What a reader goes by as it reads (`harness::Look`), with the processes last listed
    /// (`processes`), or none before the first scan has: never a `ps` of its own. Borrows only
    /// what you've seen, so the readers can be changed meanwhile.
    pub(super) fn look<'a>(seen: &'a SeenState, processes: &Option<Arc<procs::Listed>>, keep: &'a HashSet<String>) -> harness::Look<'a> {
        let now = now_ms();
        harness::Look { seen, since: now - WINDOW_MS, now, ps: procs::Listing::of(processes.clone().unwrap_or_default()), keep: (!keep.is_empty()).then_some(keep) }
    }

    /// Refreshes the set of session keys kept past `WINDOW_MS` by unfinished `To::Session`
    /// schedules. Returns true when an unfinished `To::Session` schedule newly configures a
    /// `run.session` key that isn't loaded on the published board or archive yet (so a runtime
    /// edit pointing at a >14-day session rescans once, while `schedule-runs.json` recording a
    /// fresh replacement in `track.thread` never triggers a rescan).
    pub(super) fn refresh_scheduled_targets(&mut self) -> bool {
        self.refresh_scheduled_targets_with(&crate::origins::current(), now_ms())
    }

    pub(super) fn refresh_scheduled_targets_with(&mut self, origins: &crate::origins::Store, now: i64) -> bool {
        let next = crate::schedules::target::active_session_targets(&self.schedules, &self.schedule_runs, origins, now, &crate::schedules::rule::Local);
        let added_unloaded = if self.got_going {
            let configured = crate::schedules::target::configured_session_targets(&self.schedules, &self.schedule_runs, now, &crate::schedules::rule::Local);
            let moves = origins.move_index();
            let newly_configured: Vec<&str> = configured.iter().map(String::as_str).filter(|k| !self.scheduled_targets.contains(*k)).collect();
            !newly_configured.is_empty()
                && self
                    .published
                    .read()
                    .map(|p| {
                        newly_configured.iter().any(|k| {
                            let loaded = |key: &str| p.board.session(key).is_some() || p.archived.contains(key);
                            !loaded(k) && moves.moved_to(k, loaded).is_none()
                        })
                    })
                    .unwrap_or(false)
        } else {
            false
        };
        self.scheduled_targets = next;
        added_unloaded
    }

    /// Reloads schedules/runs/bots and rescans sessions if an unfinished `To::Session` schedule
    /// now points at a session key that isn't loaded yet.
    pub(super) fn reload_schedules(&mut self) {
        if self.load_schedules() {
            self.scan_sessions();
            self.place_sessions();
            self.scan_pr_marks(false);
        }
    }

    /// Takes in what a read came to: the board is to be published again, and the lines sessions
    /// wrote are checked. True when a session appeared, which may need a lane (`place_sessions`).
    pub(super) fn take(&mut self, applied: harness::Applied) -> bool {
        // Its callers name the reads that asked (`asked`), by harness or account.
        self.dirty |= applied.dirty;
        // For the heartbeat's beats while a window shows them (pulse.rs `written`).
        crate::pulse::written(applied.lines.iter().map(|l| l.path.clone()), now_ms());
        for l in applied.lines {
            self.check_new_lines(&l.path, l.from, l.to, &l.key);
        }
        self.read_found_logs(applied.found);
        applied.added
    }

    /// Has each reader ask what only a running service knows (`Reader::poll`).
    pub(super) fn poll_readers(&mut self) {
        for r in &mut self.readers {
            let t = Instant::now();
            r.poll(&harness::accounts_of(&self.cfg, r.harness()));
            perf::took(|| format!("poll {}", r.harness().config()), t.elapsed());
        }
    }

    /// Has each reader look at what the watcher never hears of (`Reader::glance`).
    pub(super) fn glance_readers(&mut self) {
        let look = Self::look(&self.seen, &self.processes, &self.scheduled_targets);
        let mut all = harness::Applied::default();
        let mut asked = Vec::new();
        for r in &mut self.readers {
            let t = Instant::now();
            let applied = r.glance(&harness::accounts_of(&self.cfg, r.harness()), &look);
            perf::took(|| format!("glance {}", r.harness().config()), t.elapsed());
            if applied.dirty && perf::enabled() {
                asked.push(format!("glance {}", r.harness().config()));
            }
            all.and(applied);
        }
        for a in asked {
            self.asked(|| a);
        }
        if self.take(all) {
            self.place_sessions();
        }
    }

    /// A reader woke the engine (`harness::Wake`): a read it had off this thread is over and is
    /// taken in (`Reader::landed`), or else what its poll found is there to show.
    pub(super) fn on_read(&mut self) {
        let mut landed: Option<harness::Applied> = None;
        for r in &mut self.readers {
            let Some(applied) = r.landed() else { continue };
            if applied.dirty && perf::enabled() {
                self.asked_by.insert(format!("read {}", r.harness().config()));
            }
            landed.get_or_insert_default().and(applied);
        }
        match landed {
            Some(all) => {
                if self.take(all) {
                    self.place_sessions();
                }
            }
            None => self.mark_dirty("a reader's poll"),
        }
    }

    /// Has the readers done with what they were just handed (`Reader::finish`).
    pub(super) fn finish_reads(&mut self) {
        self.read_with_readers("finish", |r, accounts, look| r.finish(accounts, look));
    }

    pub(super) fn scan_sessions(&mut self) {
        self.scan_sessions_with(harness::scan_threads());
    }

    /// Scans every harness's accounts using at most `threads` shared scan workers (plus one
    /// short-lived thread for `ps` when no process listing exists yet and an active reader needs
    /// one). Readers and accounts run concurrently, any panic is isolated, and results fold back
    /// into each reader in deterministic `accounts` order.
    pub(super) fn scan_sessions_with(&mut self, threads: usize) {
        let mut look = Self::look(&self.seen, &self.processes, &self.scheduled_targets);
        // At launch nothing has listed the processes yet: warm one listing in parallel with the
        // readers if any reader with accounts needs it, and keep that listing until the first
        // tick's.
        if self.processes.is_none() {
            look.ps = procs::Listing::default();
        }
        let accounts: Vec<Vec<AccountCfg>> = self.readers.iter().map(|r| harness::accounts_of(&self.cfg, r.harness())).collect();
        let warm_ps = self.processes.is_none() && self.readers.iter().zip(&accounts).any(|(r, a)| !a.is_empty() && r.needs_processes());
        let mut failed: Vec<String> = Vec::new();
        std::thread::scope(|ps_scope| {
            let ps_handle = warm_ps.then(|| {
                let ps = look.ps.clone();
                std::thread::Builder::new().name("codealong-ps".into()).spawn_scoped(ps_scope, move || {
                    crate::os::system::user_initiated_thread();
                    let _ = ps.all();
                })
            });
            let mut active = Vec::new();
            for (r, accts) in self.readers.iter_mut().zip(&accounts) {
                if accts.is_empty() {
                    let harness = r.harness().config();
                    if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| r.scan(accts, &look))).is_err() {
                        eprintln!("codealong: scan for {harness} failed unexpectedly");
                        failed.push(harness.to_string());
                    }
                } else {
                    active.push((r, accts.as_slice()));
                }
            }
            if !active.is_empty() {
                let account_failures: Arc<Mutex<Vec<Vec<String>>>> = Arc::new(Mutex::new(vec![Vec::new(); active.len()]));
                harness::ScanPool::run(threads, |pool| {
                    let names: Vec<&'static str> = active.iter().map(|(r, _)| r.harness().config()).collect();
                    let tasks: Vec<harness::ScanTask<'_>> = active
                        .into_iter()
                        .enumerate()
                        .map(|(idx, (r, accts))| {
                            let look = &look;
                            let account_failures = account_failures.clone();
                            Box::new(move |pool: &harness::ScanPool<'_, '_>| {
                                let bad = r.scan_in(accts, look, pool);
                                if !bad.is_empty() {
                                    account_failures.lock().unwrap_or_else(|e| e.into_inner())[idx] = bad;
                                }
                            }) as harness::ScanTask<'_>
                        })
                        .collect();
                    let ok = pool.run_all(tasks);
                    let per_reader = std::mem::take(&mut *account_failures.lock().unwrap_or_else(|e| e.into_inner()));
                    for ((name, succeeded), bad) in names.into_iter().zip(ok).zip(per_reader) {
                        if !succeeded {
                            eprintln!("codealong: scan for {name} failed unexpectedly");
                            failed.push(name.to_string());
                        } else {
                            for label in bad {
                                eprintln!("codealong: scan for {label} failed unexpectedly");
                                failed.push(label);
                            }
                        }
                    }
                });
            }
            if let Some(Ok(handle)) = ps_handle {
                let _ = handle.join();
            }
        });
        if self.processes.is_none() {
            self.processes = look.ps.made();
        }
        let scan_trouble = (!failed.is_empty()).then(|| format!("Couldn't read sessions for {}. Other accounts are still shown.", failed.join(", ")));
        self.set_trouble(Trouble::Scan, scan_trouble);
        crate::providerflags::flush();
    }

    pub(super) fn session_cwds(&self) -> BTreeSet<String> {
        self.readers.iter().flat_map(|r| r.cwds()).collect()
    }

    /// Every session's record that's a file of lines, with the session's key (`Reader::logs`).
    pub(super) fn session_logs(&self) -> Vec<(PathBuf, String)> {
        self.readers.iter().flat_map(|r| r.logs()).collect()
    }

    /// Lists the processes for the readers' tick on a thread of its own: `ps` takes seconds at a
    /// high load, and the engine's thread would wait for it, and every change behind it. Not
    /// while a listing is on its way.
    pub(super) fn list_processes(&mut self) {
        if self.processes_inflight {
            return;
        }
        self.processes_inflight = true;
        let tx = self.tx.clone();
        // `on_processes` hears that the listing is over however it ends, so the next one can go.
        let work = || {
            let t = Instant::now();
            let listed = procs::list(PS_WAIT);
            perf::took(|| format!("ps for the tick, off the engine's thread ({} processes),", listed.lines.len()), t.elapsed());
            listed
        };
        throttle::background("codealong-ps", work, move |listed| {
            let _ = tx.send(Msg::Processes(listed));
        });
    }

    /// The processes are listed: the readers look at what came or went (`Reader::processes`),
    /// and Close stale terminals at when each tab was used (`stale::Uses`).
    /// One listing that fell over lists none, which says nothing: the readers are left as they
    /// are, and the looks go on with the last that worked.
    pub(super) fn on_processes(&mut self, listed: Option<procs::Listed>) {
        self.processes_inflight = false;
        let Some(listed) = listed.filter(|l| !l.lines.is_empty()) else { return };
        if let Some(Ok(mut uses)) = self.terminal_use.as_ref().map(|u| u.lock()) {
            let now = crate::util::now_ms();
            if uses.on_look(now, &crate::stale::device_times(&listed.lines)) {
                uses.save(now);
            }
        }
        let listed = Arc::new(listed);
        // What each has used of the CPU since the last listing, off this thread. A test's listing is
        // made up, and what's said of the CPU is this process's alone to say.
        if !crate::os::in_tests() {
            if let Ok(p) = self.published.read() {
                crate::cpu::look_at(Arc::clone(&listed), Arc::clone(&p.board), Arc::clone(&p.archived));
            }
        }
        self.processes = Some(listed);
        self.read_with_readers("processes", |r, accounts, look| r.processes(accounts, look));
    }

    /// The readers' tick: what the watcher doesn't say of the files (one its writer holds open).
    pub(super) fn tick_readers(&mut self) {
        self.read_with_readers("tick", |r, accounts, look| r.tick(accounts, look));
    }

    /// Has each reader read something (`what`, for the log), and takes in what it came to.
    fn read_with_readers(&mut self, what: &str, mut read: impl FnMut(&mut Box<dyn harness::Reader>, &[AccountCfg], &harness::Look) -> harness::Applied) {
        let look = Self::look(&self.seen, &self.processes, &self.scheduled_targets);
        let mut all = harness::Applied::default();
        let mut asked = Vec::new();
        for r in &mut self.readers {
            let t = Instant::now();
            let applied = read(r, &harness::accounts_of(&self.cfg, r.harness()), &look);
            perf::took(|| format!("{what} {}", r.harness().config()), t.elapsed());
            if applied.dirty && perf::enabled() {
                asked.push(format!("{what} {}", r.harness().config()));
            }
            all.and(applied);
        }
        for a in asked {
            self.asked(|| a);
        }
        if self.take(all) {
            self.place_sessions();
        }
    }
}

#[cfg(test)]
mod tests {
    /// The tick's process table is listed on a thread of its own, and not again while a listing
    /// is out: one that fell over has to be over too. Each that worked goes to the readers as it
    /// lands; between listings they look at the last that worked, and never run `ps`.
    #[test]
    fn a_process_listing_that_falls_over_is_over() {
        use super::*;
        /// A reader that notes the processes it's given.
        struct Noting(Arc<Mutex<Vec<Vec<u32>>>>);
        impl harness::Reader for Noting {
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
            fn processes(&mut self, _: &[AccountCfg], look: &harness::Look) -> harness::Applied {
                self.0.lock().unwrap().push(look.ps.all().iter().map(|p| p.pid).collect());
                harness::Applied::default()
            }
            fn sessions(&self, _: &AccountCfg, _: &harness::Look) -> Vec<Session> {
                vec![]
            }
            fn cwds(&self) -> Vec<String> {
                vec![]
            }
        }
        let (tx, rx) = channel();
        let mut engine = Engine::new(Box::new(|_| {}), tx, Arc::default());
        let noted = Arc::new(Mutex::new(Vec::new()));
        engine.readers = vec![Box::new(Noting(noted.clone()))];
        // Before anything has listed them, a look has none, and lists none itself.
        let look = Engine::look(&engine.seen, &engine.processes, &engine.scheduled_targets);
        assert_eq!((look.ps.at(), look.ps.all().len()), (Some(0), 0));
        engine.processes_inflight = true;
        engine.list_processes();
        assert!(rx.try_recv().is_err(), "one listing at a time");
        engine.on_processes(None);
        assert!(!engine.processes_inflight, "the next listing can go");
        let row = |pid: u32, command: &str| procs::PsLine { pid, ppid: 1, tty: "??".into(), cpu: None, command: command.into() };
        let listed = procs::Listed { at: 1_792_000_000_000, lines: vec![row(7, "codex")] };
        engine.on_processes(Some(procs::Listed { at: 1_792_000_000_000, lines: vec![row(7, "codex")] }));
        engine.on_processes(Some(procs::Listed { at: 1_792_000_010_000, lines: vec![] }));
        assert_eq!(*noted.lock().unwrap(), [vec![7]], "the readers hear of the one that worked, as it lands");
        let look = Engine::look(&engine.seen, &engine.processes, &engine.scheduled_targets);
        assert_eq!((look.ps.at(), look.ps.all()), (Some(listed.at), &listed.lines[..]));
    }

    /// While a window shows the heartbeat, a record a reader finds written by looking, with no
    /// word from the watcher (a Codex rollout FSEvents held back, an Antigravity log under a
    /// folder watched only at its top), goes to the ledger to be read now; with no window asking,
    /// it waits for the ledger's minute.
    #[test]
    fn what_a_reader_finds_written_by_looking_goes_to_the_ledger_while_the_heartbeat_shows() {
        use super::*;
        /// A reader that finds a record grown each time it looks, as Codex's and Antigravity's do.
        struct Looking(PathBuf);
        impl harness::Reader for Looking {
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
            fn glance(&mut self, _: &[AccountCfg], _: &harness::Look) -> harness::Applied {
                let lines = vec![harness::NewLines { path: self.0.clone(), from: 0, to: 0, key: "codex:kestrel:t".into() }];
                harness::Applied { lines, ..Default::default() }
            }
            fn sessions(&self, _: &AccountCfg, _: &harness::Look) -> Vec<Session> {
                vec![]
            }
            fn cwds(&self) -> Vec<String> {
                vec![]
            }
        }
        let (tx, _rx) = channel();
        let mut engine = Engine::new(Box::new(|_| {}), tx, Arc::default());
        let rollout = PathBuf::from("/Users/me/.codex/sessions/2026/12/14/rollout-2026-12-14T13-26-00-a1.jsonl");
        engine.readers = vec![Box::new(Looking(rollout.clone()))];
        crate::pulse::ask(now_ms());
        assert_eq!(crate::ledger::nudged_while(|| engine.glance_readers()), [rollout]);
        crate::pulse::unask();
        assert_eq!(crate::ledger::nudged_while(|| engine.glance_readers()), Vec::<PathBuf>::new());
    }

    /// A read a reader had off the engine's thread is taken in as it wakes the engine: what it
    /// found has the board composed again, the lines it found are gone through, and one that found
    /// nothing costs no board. A wake with no read to take in is a poll's, which has something to
    /// show. And what a caller waits for is finished with before its board goes out.
    #[test]
    fn a_read_off_the_engines_thread_is_taken_in_as_it_wakes_it() {
        use super::*;
        /// A reader with reads to take in, one a wake.
        struct Landing(Vec<harness::Applied>, Arc<std::sync::atomic::AtomicUsize>);
        impl harness::Reader for Landing {
            fn harness(&self) -> Harness {
                Harness::Antigravity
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
            fn landed(&mut self) -> Option<harness::Applied> {
                self.0.pop()
            }
            fn finish(&mut self, _: &[AccountCfg], _: &harness::Look) -> harness::Applied {
                self.1.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                harness::Applied { dirty: true, ..Default::default() }
            }
            fn sessions(&self, _: &AccountCfg, _: &harness::Look) -> Vec<Session> {
                vec![]
            }
            fn cwds(&self) -> Vec<String> {
                vec![]
            }
        }
        let (tx, _rx) = channel();
        let mut engine = Engine::new(Box::new(|_| {}), tx, Arc::default());
        let log = PathBuf::from("/Users/me/.gemini/antigravity-cli/brain/c1/.system_generated/logs/transcript_full.jsonl");
        let lines = vec![harness::NewLines { path: log.clone(), from: 0, to: 0, key: "antigravity:antigravity:c1".into() }];
        let finished = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        engine.readers = vec![Box::new(Landing(vec![harness::Applied::default(), harness::Applied { dirty: true, lines, ..Default::default() }], finished.clone()))];
        let mut woken = || {
            engine.dirty = false;
            crate::pulse::ask(now_ms());
            let read = crate::ledger::nudged_while(|| engine.on_read());
            crate::pulse::unask();
            (engine.dirty, read)
        };
        assert_eq!(woken(), (true, vec![log]));
        assert_eq!(woken(), (false, vec![]), "a read that found nothing");
        assert_eq!(woken(), (true, vec![]), "a poll's wake");
        engine.dirty = false;
        engine.finish_reads();
        assert!(engine.dirty && finished.load(std::sync::atomic::Ordering::SeqCst) == 1);
    }

    /// A parallel scan across multiple harnesses and multiple accounts per harness must produce
    /// the exact same board, sessions, cwds and logs as a single-threaded sequential scan,
    /// including archived Codex rollouts and an account whose folder is missing.
    #[test]
    fn parallel_scan_matches_sequential_board_on_made_up_homes() {
        use super::*;
        use rusqlite::Connection;

        let root = crate::fixtures::scratch("parallel-scan-parity");
        let now = now_ms();
        let activity = now - 5_000;
        let ts = crate::util::iso_utc(activity);
        let (y, m, d) = crate::util::civil_from_days(activity.div_euclid(DAY_MS));
        let day_path = format!("sessions/{y:04}/{m:02}/{d:02}");
        let file_stamp = format!("{y:04}-{m:02}-{d:02}T00-00-00");
        let acct = |name: &str, harness: &str, home: &Path| AccountCfg {
            name: name.into(),
            harness: harness.into(),
            home: home.to_string_lossy().into_owned(),
            command: None,
            start: None,
            acp: None,
            monthly: None,
            per_token: false,
            usage_cap: None,
            disabled: false,
            chrome_profile: None,
            effort: None,
        };

        // Two Claude accounts (plus a third pointing at a missing folder).
        let claude_a = root.join("claude-a");
        let claude_b = root.join("claude-b");
        let claude_missing = root.join("claude-missing");
        for (home, id, prompt, cwd) in [
            (&claude_a, "11111111-1111-4111-8111-111111111111", "Fix parser bug", "/tmp/work/alpha"),
            (&claude_b, "22222222-2222-4222-8222-222222222222", "Add unit tests", "/tmp/work/beta"),
        ] {
            let proj = home.join("projects/-tmp-work");
            std::fs::create_dir_all(&proj).unwrap();
            let line1 = serde_json::json!({"type":"user","sessionId":id,"cwd":cwd,"timestamp":ts,"message":{"role":"user","content":prompt}});
            let line2 = serde_json::json!({"type":"assistant","sessionId":id,"cwd":cwd,"timestamp":ts,"message":{"role":"assistant","content":[{"type":"text","text":"Done."}]}});
            std::fs::write(proj.join(format!("{id}.jsonl")), format!("{line1}\n{line2}\n")).unwrap();
        }

        // Two Codex accounts, each with one active rollout and one archived rollout.
        let codex_a = root.join("codex-a");
        let codex_b = root.join("codex-b");
        let mut seen = SeenState::default();
        for (name, home, active_id, arch_id, cwd) in [
            ("codex-a", &codex_a, "33333333-3333-4333-8333-333333333333", "44444444-4444-4444-8444-444444444444", "/tmp/work/gamma"),
            ("codex-b", &codex_b, "55555555-5555-4555-8555-555555555555", "66666666-6666-4666-8666-666666666666", "/tmp/work/delta"),
        ] {
            let sess_dir = home.join(&day_path);
            let arch_dir = home.join("archived_sessions");
            std::fs::create_dir_all(&sess_dir).unwrap();
            std::fs::create_dir_all(&arch_dir).unwrap();
            let write_rollout = |path: PathBuf, id: &str, prompt: &str| {
                let meta = serde_json::json!({"timestamp":&ts,"type":"session_meta","payload":{"id":id,"timestamp":&ts,"cwd":cwd,"originator":"codex_cli_rs"}});
                let msg = serde_json::json!({"timestamp":&ts,"type":"event_msg","payload":{"type":"user_message","message":prompt}});
                let done = serde_json::json!({"timestamp":&ts,"type":"event_msg","payload":{"type":"agent_message","message":"Finished"}});
                std::fs::write(path, format!("{meta}\n{msg}\n{done}\n")).unwrap();
            };
            write_rollout(sess_dir.join(format!("rollout-{file_stamp}-{active_id}.jsonl")), active_id, "Active codex task");
            write_rollout(arch_dir.join(format!("rollout-{file_stamp}-{arch_id}.jsonl")), arch_id, "Archived codex task");
            seen.archived.push(crate::state::ArchivedSession { key: Session::key_for(Harness::Codex, name, arch_id), at: now, only_here: false, done: false, by_starter: false });
        }

        // Two OpenCode accounts.
        let oc_a = root.join("opencode-a");
        let oc_b = root.join("opencode-b");
        for (home, id, title, cwd) in [
            (&oc_a, "ses_oc_a", "OpenCode A", "/tmp/work/epsilon"),
            (&oc_b, "ses_oc_b", "OpenCode B", "/tmp/work/zeta"),
        ] {
            std::fs::create_dir_all(home).unwrap();
            let db = Connection::open(home.join("opencode.db")).unwrap();
            db.execute_batch(
                "CREATE TABLE session_v2 (id TEXT PRIMARY KEY, project_id TEXT NOT NULL DEFAULT 'p', parent_id TEXT, directory TEXT NOT NULL, title TEXT,
                     time_created INTEGER NOT NULL, time_updated INTEGER NOT NULL, time_idle INTEGER, idle_outcome TEXT, time_archived INTEGER, time_viewed INTEGER);
                 CREATE TABLE session_message (id TEXT PRIMARY KEY, session_id TEXT NOT NULL, type TEXT NOT NULL, seq INTEGER NOT NULL,
                     time_created INTEGER NOT NULL, time_updated INTEGER NOT NULL, data TEXT NOT NULL);",
            ).unwrap();
            db.execute(
                "INSERT INTO session_v2 (id, directory, title, time_created, time_updated) VALUES (?1, ?2, ?3, ?4, ?4)",
                rusqlite::params![id, cwd, title, now - 5_000],
            ).unwrap();
            db.execute(
                "INSERT INTO session_message VALUES ('m1', ?1, 'user', 1, ?2, ?2, '{\"text\":\"hello\"}')",
                rusqlite::params![id, now - 4_000],
            ).unwrap();
        }

        // Two Antigravity accounts.
        let agy_a = root.join("agy-a");
        let agy_b = root.join("agy-b");
        for (home, id, title, cwd) in [
            (&agy_a, "agy-c1", "Antigravity A", "/tmp/work/eta"),
            (&agy_b, "agy-c2", "Antigravity B", "/tmp/work/theta"),
        ] {
            std::fs::create_dir_all(home.join("conversations")).unwrap();
            let db = Connection::open(home.join("conversation_summaries.db")).unwrap();
            db.execute_batch(
                "CREATE TABLE conversation_summaries (conversation_id TEXT, title TEXT, preview TEXT, step_count INTEGER, last_modified_time INTEGER, workspace_uris TEXT, status TEXT, source TEXT,
                     parent_conversation_id TEXT, nesting_depth INTEGER, not_fully_idle INTEGER, killed INTEGER, last_user_input_time INTEGER);",
            ).unwrap();
            let secs = (now - 5_000) / 1000;
            db.execute(
                "INSERT INTO conversation_summaries VALUES (?1, ?2, '', 2, ?3, ?4, 'CASCADE_RUN_STATUS_IDLE', '', '', 0, 0, 0, ?3)",
                rusqlite::params![id, title, secs, format!("[\"file://{cwd}\"]")],
            ).unwrap();
        }

        // One Cursor account with both a desktop app chat (`state.vscdb`) and a CLI chat
        // (`store.db` + `meta.json` + JSONL transcript).
        let cursor_parent = root.join("cursor-a");
        let cursor_a = cursor_parent.join(".cursor");
        let cursor_db_path = crate::os::dirs::app_data(&cursor_parent, "Cursor", "Cursor", "Roaming/Cursor").join("User/globalStorage/state.vscdb");
        std::fs::create_dir_all(cursor_db_path.parent().unwrap()).unwrap();
        {
            let db = Connection::open(&cursor_db_path).unwrap();
            db.execute_batch(
                "CREATE TABLE ItemTable (key TEXT UNIQUE ON CONFLICT REPLACE, value BLOB);
                 CREATE TABLE cursorDiskKV (key TEXT UNIQUE ON CONFLICT REPLACE, value BLOB);
                 CREATE TABLE composerHeaders (composerId TEXT PRIMARY KEY, workspaceId TEXT, createdAt INTEGER, lastUpdatedAt INTEGER, isArchived INTEGER, isSubagent INTEGER, recency INTEGER, checkpointAt INTEGER, value TEXT, subagentTypeName TEXT);",
            ).unwrap();
            let header = serde_json::json!({
                "type": "head",
                "name": "Cursor app task",
                "workspaceIdentifier": { "id": "w", "uri": { "fsPath": "/tmp/work/cursor-app" } }
            });
            db.execute(
                "INSERT INTO composerHeaders (composerId, workspaceId, createdAt, lastUpdatedAt, isArchived, isSubagent, value) VALUES ('cursor-app-1', 'w', ?1, ?1, 0, 0, ?2)",
                rusqlite::params![activity, header.to_string()],
            ).unwrap();
            let models = serde_json::json!({
                "availableDefaultModels2": [{ "name": "default", "clientDisplayName": "Auto", "defaultOn": true }]
            });
            db.execute(
                "INSERT INTO ItemTable (key, value) VALUES ('src.vs.platform.reactivestorage.browser.reactiveStorageServiceImpl.persistentStorage.applicationUser', ?1)",
                [models.to_string()],
            ).unwrap();
            let composer = serde_json::json!({
                "status": "completed",
                "lastUpdatedAt": activity,
                "modelConfig": { "modelName": "default" },
                "fullConversationHeadersOnly": [{ "bubbleId": "u1", "type": 1 }, { "bubbleId": "a1", "type": 2 }]
            });
            db.execute("INSERT INTO cursorDiskKV (key, value) VALUES ('composerData:cursor-app-1', ?1)", [composer.to_string()]).unwrap();
            let u1 = serde_json::json!({ "type": 1, "bubbleId": "u1", "text": "Fix the cursor app task", "createdAt": &ts });
            let a1 = serde_json::json!({ "type": 2, "bubbleId": "a1", "text": "Done.", "createdAt": &ts });
            db.execute("INSERT INTO cursorDiskKV (key, value) VALUES ('bubbleId:cursor-app-1:u1', ?1)", [u1.to_string()]).unwrap();
            db.execute("INSERT INTO cursorDiskKV (key, value) VALUES ('bubbleId:cursor-app-1:a1', ?1)", [a1.to_string()]).unwrap();
        }
        let cursor_cli_dir = cursor_a.join("chats/d16e/cursor-cli-1");
        std::fs::create_dir_all(&cursor_cli_dir).unwrap();
        Connection::open(cursor_cli_dir.join("store.db"))
            .unwrap()
            .execute_batch("CREATE TABLE meta (key TEXT, value TEXT); INSERT INTO meta VALUES ('0', '{\"name\":\"Cursor cli task\"}');")
            .unwrap();
        let cursor_sidecar = serde_json::json!({
            "schemaVersion": 1,
            "createdAtMs": activity,
            "hasConversation": true,
            "title": "Cursor cli task",
            "cwd": "/tmp/work/cursor-cli"
        });
        std::fs::write(cursor_cli_dir.join("meta.json"), cursor_sidecar.to_string()).unwrap();
        let cursor_tx_dir = cursor_a.join("projects/tmp-work-cursor-cli/agent-transcripts/cursor-cli-1");
        std::fs::create_dir_all(&cursor_tx_dir).unwrap();
        let cursor_tx = format!(
            "{}\n{}\n{}\n",
            serde_json::json!({ "role": "user", "message": { "content": [{ "type": "text", "text": "<user_query>\nCheck cli task\n</user_query>" }] } }),
            serde_json::json!({ "role": "assistant", "message": { "content": [{ "type": "text", "text": "All set." }] } }),
            serde_json::json!({ "type": "turn_ended", "status": "success" }),
        );
        std::fs::write(cursor_tx_dir.join("cursor-cli-1.jsonl"), cursor_tx).unwrap();

        let cfg = Config {
            scan: vec![],
            aside: config::AsideCfg { enabled: false, ..Default::default() },
            accounts: vec![
                acct("claude-a", "claude", &claude_a),
                acct("claude-b", "claude", &claude_b),
                acct("claude-missing", "claude", &claude_missing),
                acct("codex-a", "codex", &codex_a),
                acct("codex-b", "codex", &codex_b),
                acct("opencode-a", "opencode", &oc_a),
                acct("opencode-b", "opencode", &oc_b),
                acct("agy-a", "antigravity", &agy_a),
                acct("agy-b", "antigravity", &agy_b),
                acct("cursor-a", "cursor", &cursor_a),
            ],
            ..Config::default()
        };

        let listed = Arc::new(procs::Listed { at: now, lines: vec![procs::PsLine { pid: 1, ppid: 0, tty: "??".into(), cpu: None, command: "launchd".into() }] });
        let run_with = |threads: usize| {
            let (tx, _rx) = channel();
            let mut engine = Engine::new(Box::new(|_| {}), tx, Arc::default());
            engine.cfg = cfg.clone();
            engine.seen = seen.clone();
            engine.processes = Some(listed.clone());
            engine.scan_sessions_with(threads);
            let mut sessions = engine.build_sessions(now);
            // `build_sessions` visits each reader's internal HashMap before `compose` sorts them;
            // normalize by key here, and compare the full composed `Board` directly below.
            sessions.sort_by(|a, b| a.key.cmp(&b.key));
            let mut board = engine.compose();
            board.generated_at = 0;
            board.rev = 0;
            // Clear process-global state that unrelated unit tests running in parallel may mutate.
            board.sides.clear();
            board.listenings.clear();
            board.terminals.clear();
            board.meeting = None;
            board.meeting_soon = None;
            let cwds = engine.session_cwds();
            let mut logs = engine.session_logs();
            logs.sort();
            (sessions, board, cwds, logs)
        };

        let (seq_sessions, seq_board, seq_cwds, seq_logs) = run_with(1);
        let (par_sessions, par_board, par_cwds, par_logs) = run_with(6);

        assert_eq!(
            serde_json::to_value(&par_sessions).unwrap(),
            serde_json::to_value(&seq_sessions).unwrap(),
            "parallel scan must produce identical sessions"
        );
        assert_eq!(
            serde_json::to_value(&par_board).unwrap(),
            serde_json::to_value(&seq_board).unwrap(),
            "parallel scan must produce an identical composed board"
        );
        assert_eq!(par_cwds, seq_cwds);
        assert_eq!(par_logs, seq_logs);
        let keys: BTreeSet<String> = par_sessions.into_iter().map(|s| s.key).collect();
        assert_eq!(keys.len(), 12, "expected 2 claude + 4 codex (2 active + 2 archived) + 2 opencode + 2 antigravity + 2 cursor sessions, got {keys:?}");
    }

    /// A reader that panics during `scan_sessions` must not abort the scan or lose sessions from
    /// other readers, and readers finishing out of order still fold in config order.
    #[test]
    fn parallel_scan_isolates_panics_and_preserves_order() {
        use super::*;

        struct DelayingReader {
            harness: Harness,
            delay_ms: u64,
            panic: bool,
            found: Vec<String>,
        }
        impl harness::Reader for DelayingReader {
            fn harness(&self) -> Harness {
                self.harness
            }
            fn scan(&mut self, accounts: &[AccountCfg], _: &harness::Look) {
                if self.delay_ms > 0 {
                    std::thread::sleep(Duration::from_millis(self.delay_ms));
                }
                assert!(!self.panic, "simulated reader panic");
                self.found = accounts.iter().map(|a| a.name.clone()).collect();
            }
            fn watch(&self, _: &AccountCfg) -> Vec<(PathBuf, bool)> { vec![] }
            fn owns(&self, _: &AccountCfg, _: &Path) -> bool { false }
            fn apply(&mut self, _: &AccountCfg, _: &[PathBuf], _: &harness::Look) -> harness::Applied { Default::default() }
            fn sessions(&self, account: &AccountCfg, _look: &harness::Look) -> Vec<Session> {
                self.found
                    .iter()
                    .filter(|n| **n == account.name)
                    .map(|n| Session::new(self.harness, n, "s1"))
                    .collect()
            }
            fn cwds(&self) -> Vec<String> { vec![] }
        }

        let acct = |name: &str, harness: &str| AccountCfg {
            name: name.into(),
            harness: harness.into(),
            home: format!("/tmp/{name}"),
            command: None,
            start: None,
            acp: None,
            monthly: None,
            per_token: false,
            usage_cap: None,
            disabled: false,
            chrome_profile: None,
            effort: None,
        };
        let (tx, _rx) = channel();
        let mut engine = Engine::new(Box::new(|_| {}), tx, Arc::default());
        engine.cfg = Config {
            scan: vec![],
            aside: config::AsideCfg { enabled: false, ..Default::default() },
            accounts: vec![acct("claude-slow", "claude"), acct("codex-boom", "codex"), acct("opencode-fast", "opencode")],
            ..Config::default()
        };
        engine.readers = vec![
            Box::new(DelayingReader { harness: Harness::Claude, delay_ms: 20, panic: false, found: vec![] }),
            Box::new(DelayingReader { harness: Harness::Codex, delay_ms: 5, panic: true, found: vec![] }),
            Box::new(DelayingReader { harness: Harness::Opencode, delay_ms: 0, panic: false, found: vec![] }),
        ];
        engine.scan_sessions_with(4);
        let keys: Vec<String> = engine.build_sessions(now_ms()).into_iter().map(|s| s.key).collect();
        assert_eq!(keys, vec!["claude:claude-slow:s1", "opencode:opencode-fast:s1"]);
        // A panicked reader surfaces a background notice while keeping every other reader's sessions.
        let notice = engine.trouble(Trouble::Scan).expect("panicking reader must raise Trouble::Scan");
        assert!(notice.contains("codex"), "expected failed harness in notice, got {notice:?}");
        assert!(engine.compose().notices.iter().any(|n| n.key == "scan" && n.text.contains("codex")));
        // None of the readers requested processes, so no process listing was materialized.
        assert!(engine.processes.is_none());

        // A subsequent clean scan clears the scan notice.
        engine.readers = vec![
            Box::new(DelayingReader { harness: Harness::Claude, delay_ms: 0, panic: false, found: vec![] }),
            Box::new(DelayingReader { harness: Harness::Codex, delay_ms: 0, panic: false, found: vec![] }),
            Box::new(DelayingReader { harness: Harness::Opencode, delay_ms: 0, panic: false, found: vec![] }),
        ];
        engine.scan_sessions_with(4);
        assert!(engine.trouble(Trouble::Scan).is_none(), "clean scan must clear Trouble::Scan");
    }

    #[test]
    fn refresh_scheduled_targets_rescans_only_on_newly_configured_unloaded_session() {
        use super::*;
        use crate::archived::ArchivedIndex;
        use crate::schedules::{File, Run, Runs, Schedule, To, Track, When};

        let now = 1_800_000_000_000;
        let sched = |id: &str, key: &str| Schedule {
            id: id.into(),
            name: id.into(),
            when: When::Fired,
            run: Run { to: To::Session, session: key.into(), prompt: "Check".into(), ..Run::default() },
            ..Schedule::default()
        };
        let mut board = Board {
            lanes: vec![crate::fixtures::lane(
                "/r",
                vec![
                    crate::fixtures::session("claude:work:live"),
                    crate::fixtures::session("codex:codex:moved-live"),
                    Session { archived: true, ..crate::fixtures::session("claude:work:arch") },
                ],
            )],
            ..Board::default()
        };
        let archived = ArchivedIndex::extract(&mut board);
        let published = Arc::new(RwLock::new(Published { board: Arc::new(board), archived: Arc::new(archived), done_after: Arc::default() }));
        let (tx, _rx) = channel();
        let mut engine = Engine::new(Box::new(|_| {}), tx, published);
        let origins = crate::origins::Store {
            sessions: [
                ("codex:codex:moved-live".into(), crate::origins::Entry { from: "claude:work:orig-live".into(), how: crate::model::OriginHow::Fork, at: now - 5_000, helper: false, report: false, known: true }),
                ("codex:codex:moved-old".into(), crate::origins::Entry { from: "claude:work:orig-old".into(), how: crate::model::OriginHow::Fork, at: now - 5_000, helper: false, report: false, known: true }),
            ]
            .into(),
            ..crate::origins::Store::default()
        };

        // Before `got_going`, initial schedule load populates targets without requesting a rescan.
        engine.schedules = File { schedules: vec![sched("s1", "claude:work:live")], ..File::default() };
        assert!(!engine.refresh_scheduled_targets_with(&origins, now));
        assert!(engine.scheduled_targets.contains("claude:work:live"));

        engine.got_going = true;

        // A replacement/copy recorded in `schedule-runs.json` (`track.thread`) must NOT trigger a
        // full rescan, even before the new session lands on `published.board`, while still entering
        // `scheduled_targets` so future scans keep it past 14 days.
        engine.schedule_runs = Runs {
            of: [("s1".into(), Track { armed_at: 1, follows: Some("claude:work:live".into()), thread: Some("claude:work:fresh-replacement".into()), ..Track::default() })].into(),
            ..Runs::default()
        };
        assert!(!engine.refresh_scheduled_targets_with(&origins, now));
        assert!(engine.scheduled_targets.contains("claude:work:fresh-replacement"));

        // Newly configuring sessions already loaded on the board, in the archive, or via a loaded
        // move destination never triggers a rescan.
        engine.schedules.schedules.push(sched("s-arch", "claude:work:arch"));
        engine.schedules.schedules.push(sched("s-moved-live", "claude:work:orig-live"));
        assert!(!engine.refresh_scheduled_targets_with(&origins, now));

        // Newly configuring an unloaded (>14d) target triggers a rescan once, then settles.
        engine.schedules.schedules.push(sched("s-old", "claude:work:ancient"));
        assert!(engine.refresh_scheduled_targets_with(&origins, now));
        assert!(engine.scheduled_targets.contains("claude:work:ancient"));
        assert!(!engine.refresh_scheduled_targets_with(&origins, now), "already tracked; must not rescan again");

        // Newly configuring an unloaded moved session triggers a rescan and keeps both keys.
        engine.schedules.schedules.push(sched("s-moved-old", "claude:work:orig-old"));
        assert!(engine.refresh_scheduled_targets_with(&origins, now));
        assert!(engine.scheduled_targets.contains("claude:work:orig-old"));
        assert!(engine.scheduled_targets.contains("codex:codex:moved-old"));
    }
}
