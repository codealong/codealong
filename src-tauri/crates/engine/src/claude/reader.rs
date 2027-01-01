//! Claude Code's session reader (`harness::Reader`): live registry, parsed transcripts,
//! subagent logs, background-shell checks, and Claude app archive records.

use super::*;

/* ---- Reading sessions for the board ---- */

/// How often the Claude app's records are read again, for what you archived there.
const APP_RECORDS_EVERY: Duration = Duration::from_secs(30);

/// What a quiet or background-shell session's child shells are running, read once per status change.
#[derive(Clone, Default)]
pub(super) struct ShellCheck {
    command: Option<String>,
    /// Every running child shell came from a subagent that already finished.
    orphaned: bool,
}

/// Claude Code's sessions for the board (`harness::Reader`): each account's live registry and
/// transcripts as last read, and what a look at processes said about the sessions that have
/// gone quiet.
#[derive(Default)]
pub struct Reader {
    pub(super) registry: HashMap<String, Vec<RegistryEntry>>,
    /// What each account's background jobs were forked from, read from their records.
    pub(super) forks: HashMap<String, Forks>,
    /// Which of each account's background jobs its service retired, read from its log.
    pub(super) retired: HashMap<String, Retired>,
    pub(super) transcripts: HashMap<PathBuf, (String, Parsed)>,
    /// How far each subagent log has been handed to the engine to check.
    pub(super) subagent_offsets: HashMap<PathBuf, u64>,
    /// The Claude app's session records, for what you archived there.
    pub(super) app_records: app::Records,
    pub(super) app_records_at: Option<Instant>,
    /// (pid, status time) → what a stuck or background-shell session's shells are running.
    pub(super) stuck: Mutex<HashMap<(u32, i64), ShellCheck>>,
    /// Sessions whose turn left a command running in the background, by pid: when their
    /// processes last did something, from a look at them every minute. The registry's status
    /// time says when the turn left it running.
    pub(super) background: procs::LeftRunning,
}

/// The conversation a session with no transcript of its own yet goes on from: its ID, its key
/// and its transcript.
pub(super) struct Source<'a> {
    pub(super) id: String,
    pub(super) key: String,
    pub(super) transcript: (&'a Path, &'a TranscriptInfo),
}

impl Reader {
    /// What a session of `account` moved from another account goes on from: the transcript there
    /// that `origin` (Codealong's record of it, origins.rs) names, a fork from another Claude Code
    /// account being a move. Claude Code writes the copy's own transcript at its first prompt.
    pub(super) fn moved_copy(&self, account: &str, origin: Option<SessionOrigin>) -> Option<Source<'_>> {
        let origin = origin.filter(|o| o.how == OriginHow::Fork)?;
        let mut parts = origin.key.splitn(3, ':');
        let (harness, from, id) = (parts.next()?, parts.next()?, parts.next()?);
        if harness != Harness::Claude.config() || from == account {
            return None;
        }
        let newest = self.transcripts.iter().filter(|(_, (acct, (_, t, _)))| acct == from && t.session_id == id).max_by_key(|(_, (_, (_, t, _)))| t.last_ts);
        newest.map(|(path, (_, (_, t, _)))| Source { id: id.to_string(), key: origin.key.clone(), transcript: (path.as_path(), t) })
    }

    /// The key of `id`, the session a job of `account` was forked from. The job's record and
    /// the roster name it by its ID alone, and it's another account's when the job is a copy
    /// moved here from there (start.rs `move_to`): then only that account's transcripts have
    /// it, and only those are looked through.
    pub(super) fn parent_key(&self, account: &str, ours: bool, id: &str) -> String {
        let theirs = || self.transcripts.values().find(|(acct, (_, t, _))| t.session_id == id && acct != account).map(|(acct, _)| acct.as_str());
        let at = if ours { account } else { theirs().unwrap_or(account) };
        Session::key_for(Harness::Claude, at, id)
    }

    /// Copies moved here from another account (start.rs `move_to`) whose process ended before
    /// their first prompt, with `known` the IDs the account's registry and transcripts have.
    /// Claude Code wrote nothing of such a copy, and once its process is gone the registry
    /// doesn't have it either, so Codealong's own note of the move (`origins`) is all there is.
    /// It shows stopped, dated and worded as the conversation it was moved with, and going on
    /// with it makes the copy again from that conversation under its own ID, so a move holds
    /// from the moment it's noted, whatever becomes of the copy's terminal.
    #[cfg(test)]
    pub(super) fn closed_copies(&self, a: &AccountCfg, known: &HashSet<&str>, origins: &crate::origins::Store, look: &Look) -> Vec<Session> {
        let archived = look.seen.archived_lookup(Harness::Claude.config(), &a.name);
        self.closed_copies_with(a, known, origins, look, &archived)
    }

    pub(super) fn closed_copies_with(&self, a: &AccountCfg, known: &HashSet<&str>, origins: &crate::origins::Store, look: &Look, archived: &crate::state::ArchivedLookup<'_>) -> Vec<Session> {
        let prefix = format!("{}:{}:", Harness::Claude.config(), a.name);
        let pinned = look.kept_ids("claude", &a.name);
        let launching = origins.launching_keys();
        let mut out = Vec::new();
        for key in origins.sessions.keys() {
            let Some(id) = key.strip_prefix(&prefix).filter(|id| !known.contains(id)) else { continue };
            if launching.contains(key.as_str()) {
                continue;
            }
            let Some(from) = self.moved_copy(&a.name, origins.origin_of(key)) else { continue };
            let info = TranscriptInfo { session_id: id.to_string(), limit: None, connection_lost: None, api_error: None, signed_out: None, blocked: None, ..from.transcript.1.clone() };
            let seen_at = look.seen.seen_at(&from.key).max(look.seen.seen_at(key));
            let Some(mut s) = session::claude_session(a, None, Some(&info), seen_at, look.now, &session::Quiet::default()) else { continue };
            if s.last_activity < look.since && !pinned.contains(id) {
                continue;
            }
            s.archived = archived.archived_here(key, s.last_activity);
            s.resume_command = Some(format!("{} --resume {}", a.command(), fork_args(&crate::util::sh_quote(&from.transcript.0.to_string_lossy()), id, move_name(&s))));
            s.continues = Some(from.id);
            s.origin = Some(SessionOrigin { key: from.key, how: OriginHow::Fork });
            s.synthetic_copy = true;
            out.push(s);
        }
        out
    }

    pub(super) fn refresh_registry(&mut self, a: &AccountCfg, now: i64) -> bool {
        let home = a.home_path();
        let fresh = read_registry(&home);
        applog::saw(&fresh);
        exiting::saw(&a.name, &fresh);
        let changed = self.registry.get(&a.name) != Some(&fresh);
        self.registry.insert(a.name.clone(), fresh);
        // A new job shows in the registry as it starts, and its record says what it's a fork of.
        let forked = self.forks.entry(a.name.clone()).or_default().refresh(&home, now);
        // The log says a job is being retired before its process leaves the registry.
        let retired = self.retired.entry(a.name.clone()).or_default().refresh(&home);
        changed || forked || retired
    }

    /// Whether the account's background service retired `s`, read from `transcript`, since its
    /// last turn stopped on something Codealong may carry it on from (`Session::retired`). Asked
    /// only of a session that did; an account that's off starts nothing, so nothing resumes one
    /// of its, and one begun in the Claude app, run as a job since, goes on in its app alone once
    /// it isn't running (routes.rs `claude_routes`), with you there.
    fn retired_where_it_stopped(&self, a: &AccountCfg, s: &Session, transcript: Option<&Path>) -> bool {
        if s.live || s.archived || a.disabled || s.surface == crate::model::Surface::App {
            return false;
        }
        let stopped = s.connection_lost.as_ref().map(|l| l.at).or(s.signed_out.as_ref().map(|o| o.at)).or(s.limit.as_ref().map(|l| l.at));
        let (Some(stopped), Some(transcript), Some(retired)) = (stopped, transcript, self.retired.get(&a.name)) else { return false };
        retired.since(&a.home_path(), &s.id, stopped, transcript)
    }

    /// Looks at what the commands sessions left running in the background are doing, once a
    /// minute and only while there are some, in the processes listed after a tick.
    pub(super) fn watch_background(&mut self, look: &Look) {
        if !self.background.due() {
            return;
        }
        // A session moved to another account keeps its ID there.
        let said = |acct: &str, r: &RegistryEntry| self.transcripts.values().filter(|(a, (_, t, _))| a == acct && t.session_id == r.session_id).map(|(_, (_, t, _))| t).max_by_key(|t| t.last_ts);
        let shells: Vec<(u32, i64)> = self
            .registry
            .iter()
            .flat_map(|(acct, entries)| entries.iter().map(move |r| (acct, r)))
            .filter(|(acct, r)| r.status == "shell" || said(acct, r).is_some_and(|t| session::untold_shell(r, t)))
            .map(|(_, r)| (r.pid, r.status_updated_at.unwrap_or(0)))
            .collect();
        self.background.look(&look.ps, &shells, shells::command_trees, look.now, crate::board::BACKGROUND_QUIET_MS);
    }

    /// What a stuck or background-shell session's shells are running, read once per status change.
    pub(super) fn stuck_check(&self, r: &RegistryEntry, tr: Option<(&Path, &TranscriptInfo)>) -> ShellCheck {
        let Ok(mut cache) = self.stuck.lock() else { return ShellCheck::default() };
        cache
            .entry((r.pid, r.status_updated_at.unwrap_or(0)))
            .or_insert_with(|| {
                let running = shells::all_running(r.pid);
                let command = running.first().map(|s| s.command.clone());
                let orphaned = r.status == "shell" && tr.is_some_and(|(path, info)| shells::all_from_finished_subagents(path, &r.session_id, &running, &info.background.shells));
                ShellCheck { command, orphaned }
            })
            .clone()
    }
}

impl crate::harness::Reader for Reader {
    fn harness(&self) -> Harness {
        Harness::Claude
    }

    fn scan(&mut self, accounts: &[AccountCfg], look: &Look) {
        crate::harness::ScanPool::run(crate::harness::scan_threads(), |pool| {
            let _ = self.scan_in(accounts, look, pool);
        });
        crate::providerflags::flush();
    }

    fn scan_in(&mut self, accounts: &[AccountCfg], look: &Look, pool: &crate::harness::ScanPool<'_, '_>) -> Vec<String> {
        self.registry.clear();
        self.transcripts.clear();
        if accounts.is_empty() {
            return Vec::new();
        }
        enum PrepJob {
            AppRecords(app::Records),
            AppLog,
            Account { idx: usize, account: AccountCfg, pinned: HashSet<String>, since: i64, now: i64, forks: Forks },
        }
        enum PrepDone {
            AppRecords(app::Records),
            AppLog,
            Account { idx: usize, entries: Vec<RegistryEntry>, forks: Forks, keep: HashSet<String>, files: Vec<(PathBuf, i64, u64)> },
        }
        let mut jobs = Vec::with_capacity(accounts.len() + 2);
        jobs.push(PrepJob::AppRecords(std::mem::take(&mut self.app_records)));
        jobs.push(PrepJob::AppLog);
        for (idx, a) in accounts.iter().enumerate() {
            let forks = self.forks.remove(&a.name).unwrap_or_default();
            jobs.push(PrepJob::Account { idx, account: a.clone(), pinned: look.kept_ids("claude", &a.name), since: look.since, now: look.now, forks });
        }
        let prepped = pool.map(jobs, |job| match job {
            PrepJob::AppRecords(mut records) => {
                records.refresh(&app::records_dir());
                PrepDone::AppRecords(records)
            }
            PrepJob::AppLog => {
                applog::refresh();
                PrepDone::AppLog
            }
            PrepJob::Account { idx, account, pinned, since, now, mut forks } => {
                let home = account.home_path();
                let entries = read_registry(&home);
                let mut keep = pinned;
                keep.extend(entries.iter().map(|e| e.session_id.clone()));
                keep.extend(entries.iter().filter_map(|e| e.resumes.clone()));
                forks.refresh(&home, now);
                let files = transcript::transcript_files_sized(&home, since, &keep);
                PrepDone::Account { idx, entries, forks, keep, files }
            }
        });
        let mut keeps: Vec<HashSet<String>> = vec![HashSet::new(); accounts.len()];
        let mut all_files: Vec<(usize, PathBuf, i64, u64)> = Vec::new();
        let mut failed = Vec::new();
        for (slot, result) in prepped.into_iter().enumerate() {
            match result {
                Some(PrepDone::AppRecords(records)) => {
                    self.app_records = records;
                    self.app_records_at = Some(Instant::now());
                }
                Some(PrepDone::AppLog) => {}
                Some(PrepDone::Account { idx, entries, forks, keep, files }) => {
                    let a = &accounts[idx];
                    applog::saw(&entries);
                    exiting::saw(&a.name, &entries);
                    self.registry.insert(a.name.clone(), entries);
                    self.forks.insert(a.name.clone(), forks);
                    self.retired.entry(a.name.clone()).or_default().refresh(&a.home_path());
                    keeps[idx] = keep;
                    all_files.extend(files.into_iter().map(|(p, m, len)| (idx, p, m, len)));
                }
                None if slot == 0 => failed.push("claude app records".into()),
                None if slot == 1 => failed.push("claude app log".into()),
                None => failed.push(format!("claude account {}", accounts[slot - 2].name)),
            }
        }
        // Parse the largest transcripts first across the shared worker pool so multi-megabyte
        // files start immediately instead of trailing behind smaller accounts.
        all_files.sort_by(|a, b| b.3.cmp(&a.3));
        let file_accounts: Vec<usize> = all_files.iter().map(|(idx, _, _, _)| *idx).collect();
        let parsed = pool.map(all_files, |(idx, path, mtime, _)| parse_transcript(&path, mtime, None).map(|r| (idx, path, r)));
        let mut by_account: Vec<Vec<(PathBuf, Parsed)>> = vec![Vec::new(); accounts.len()];
        for (acct_idx, result) in file_accounts.into_iter().zip(parsed) {
            let Some(maybe_parsed) = result else {
                let label = format!("claude account {}", accounts[acct_idx].name);
                if !failed.contains(&label) {
                    failed.push(label);
                }
                continue;
            };
            let Some((idx, path, parsed)) = maybe_parsed else {
                continue;
            };
            // File mtime is only a pre-filter: migrations or backups can touch old transcripts
            // without new conversation activity, so drop ones whose last activity is older than
            // the window unless they're live or pinned.
            if parsed.1.active_at() >= look.since || keeps[idx].contains(&parsed.1.session_id) {
                by_account[idx].push((path, parsed));
            }
        }
        for (idx, list) in by_account.into_iter().enumerate() {
            let name = &accounts[idx].name;
            for (path, parsed) in list {
                self.transcripts.insert(path, (name.clone(), parsed));
            }
        }
        failed
    }

    fn watch(&self, account: &AccountCfg) -> Vec<(PathBuf, bool)> {
        let home = account.home_path();
        vec![(home.join("sessions"), false), (home.join("projects"), true)]
    }

    fn owns(&self, account: &AccountCfg, path: &Path) -> bool {
        let home = account.home_path();
        path.starts_with(home.join("sessions")) || path.starts_with(home.join("projects"))
    }

    fn apply(&mut self, account: &AccountCfg, paths: &[PathBuf], look: &Look) -> Applied {
        let home = account.home_path();
        let (sessions, projects) = (home.join("sessions"), home.join("projects"));
        let mut out = Applied::default();
        if paths.iter().any(|p| p.starts_with(&sessions)) && self.refresh_registry(account, look.now) {
            out.dirty = true;
            out.added = true;
        }
        let pinned = look.kept_ids("claude", &account.name);
        for p in paths.iter().filter(|p| p.starts_with(&projects) && p.extension().and_then(|x| x.to_str()) == Some("jsonl")) {
            if p.parent().and_then(Path::parent) == Some(projects.as_path()) {
                let prev = self.transcripts.remove(p).map(|(_, parsed)| parsed);
                let is_new = prev.is_none();
                let from = prev.as_ref().map(|(_, _, st)| st.offset);
                let parsed = mtime_ms(p).and_then(|m| parse_transcript(p, m, prev)).filter(|(_, info, _)| {
                    info.active_at() >= look.since
                        || pinned.contains(&info.session_id)
                        || self.registry.get(&account.name).is_some_and(|es| es.iter().any(|e| e.session_id == info.session_id || e.resumes.as_deref() == Some(info.session_id.as_str())))
                });
                if let Some(parsed) = parsed {
                    let key = Session::key_for(Harness::Claude, &account.name, &parsed.1.session_id);
                    match from {
                        Some(from) => out.lines.push(NewLines { path: p.clone(), from, to: parsed.2.offset, key }),
                        None => {
                            // Its subagents' logs so far go with it: one resumed from before the
                            // window has them, unchanged, wherever its session was as it started
                            // each (`helper_logs`). Only what they write after is handed on.
                            for log in helper_logs(&home, &parsed.1.session_id) {
                                if let Ok(mut f) = std::fs::File::open(&log) {
                                    if let Ok(len) = f.metadata().map(|m| m.len()) {
                                        if let Ok(end) = crate::util::whole_end(&mut f, 0, len) {
                                            self.subagent_offsets.entry(log.clone()).or_insert(end);
                                        }
                                    }
                                }
                                out.found.push((log, key.clone()));
                            }
                            out.found.push((p.clone(), key));
                        }
                    }
                    self.transcripts.insert(p.clone(), (account.name.clone(), parsed));
                    out.added |= is_new;
                    out.dirty = true;
                } else if !is_new {
                    out.dirty = true;
                }
            } else if p.parent().map(file_name).as_deref() == Some("subagents") {
                // `<session>/subagents/agent-*.jsonl`: a subagent's lines count for its session.
                let Some(id) = p.parent().and_then(Path::parent).map(file_name) else { continue };
                let Ok(mut f) = std::fs::File::open(p) else { continue };
                let Ok(len) = f.metadata().map(|m| m.len()) else { continue };
                // A log first seen now is new, or its earlier lines were read by the last full search.
                let from = match self.subagent_offsets.get(p).copied() {
                    Some(prev) if len >= prev => prev,
                    Some(_) => 0,
                    None => len.saturating_sub(1 << 20),
                };
                let Ok(end) = crate::util::whole_end(&mut f, from, len) else { continue };
                if end > from {
                    out.lines.push(NewLines { path: p.clone(), from, to: end, key: Session::key_for(Harness::Claude, &account.name, &id) });
                }
                self.subagent_offsets.insert(p.clone(), end);
            }
        }
        out
    }

    fn tick(&mut self, accounts: &[AccountCfg], look: &Look) -> Applied {
        let mut out = Applied::default();
        for a in accounts {
            out.dirty |= self.refresh_registry(a, look.now);
        }
        if !accounts.is_empty() && self.app_records_at.map_or(true, |t| t.elapsed() >= APP_RECORDS_EVERY) {
            self.app_records_at = Some(Instant::now());
            out.dirty |= self.app_records.refresh(&app::records_dir());
        }
        // An approval the app asks for itself shows only in its log.
        if !accounts.is_empty() {
            out.dirty |= applog::refresh();
        }
        out
    }

    fn processes(&mut self, _accounts: &[AccountCfg], look: &Look) -> Applied {
        self.watch_background(look);
        Applied::default()
    }

    fn sessions(&self, account: &AccountCfg, look: &Look) -> Vec<Session> {
        let (a, now) = (account, look.now);
        let mut out = Vec::new();
        let app_archived = self.app_records.archived();
        let app_origins = self.app_records.origins();
        let app_modes = self.app_records.modes();
        let mut by_id: HashMap<&str, (Option<&RegistryEntry>, Option<(&Path, &TranscriptInfo)>)> = HashMap::new();
        for r in self.registry.get(&a.name).map(|v| v.as_slice()).unwrap_or(&[]) {
            by_id.entry(r.session_id.as_str()).or_default().0 = Some(r);
        }
        for (path, (acct, (_, t, _))) in &self.transcripts {
            if acct == &a.name {
                let slot = by_id.entry(t.session_id.as_str()).or_default();
                if slot.1.map(|(_, old)| old.last_ts < t.last_ts).unwrap_or(true) {
                    slot.1 = Some((path.as_path(), t));
                }
            }
        }
        let archived = look.seen.archived_lookup(Harness::Claude.config(), &a.name);
        let pinned = look.kept_ids("claude", &a.name);
        let live: HashSet<&str> = by_id.iter().filter(|(_, (r, _))| r.is_some()).map(|(id, _)| *id).collect();
        let said: HashMap<&str, &TranscriptInfo> = by_id.iter().filter_map(|(id, (_, t))| t.map(|(_, t)| (*id, t))).collect();
        let moves = session::claude_moves(&live, &said);
        for (&id, &(reg, tr)) in &by_id {
            // Its conversation went on in a job, which shows it.
            if moves.moved.contains_key(id) {
                continue;
            }
            let key = Session::key_for(Harness::Claude, &a.name, id);
            let copied_from = tr.and_then(|(_, t)| t.copied_from.as_deref());
            // A job that hasn't written its own transcript yet shows the one it goes on
            // from: a window's conversation it took over, or one it's a fork of.
            let resumes = reg.and_then(|r| r.resumes.as_ref()).filter(|_| tr.is_none());
            let from = moves.from.get(id).or(resumes).and_then(|f| Some((f, by_id.get(f.as_str())?.1?)));
            let from = from.map(|(f, t)| Source { id: f.clone(), key: Session::key_for(Harness::Claude, &a.name, f), transcript: t });
            // And a copy moved from another account (start.rs `move_to`), until it writes its
            // own, the one it goes on from there.
            let from = from.or_else(|| if tr.is_none() && reg.is_some() { self.moved_copy(&a.name, crate::origins::current().origin_of(&key)) } else { None });
            let tr = tr.or(from.as_ref().map(|f| f.transcript));
            let moved = reg.zip(from.as_ref()).map(|(r, f)| session::moved_registry(r, f.transcript.1));
            let reg = moved.as_ref().or(reg);
            let seen_at = from.as_ref().map(|f| look.seen.seen_at(&f.key)).unwrap_or(0).max(look.seen.seen_at(&key));
            let info = tr.map(|(_, t)| t);
            let borrowed = from.as_ref().and(info).and_then(|t| borrowed_transcript_info(t, reg));
            let info = borrowed.as_ref().or(info);
            // Only a busy session that's gone quiet costs a look outside its transcript,
            // and one whose turn left a command running in the background (read once
            // per status change). One whose registry doesn't say so is looked for in each
            // tick's processes, since whether the command still runs is what decides it,
            // once they were listed after its shells started (`ps` hasn't failed); until
            // then, as the others are.
            let background = reg.filter(|r| r.status == "shell" || info.is_some_and(|t| session::untold_shell(r, t)));
            let listed = |t: &TranscriptInfo| !look.ps.all().is_empty() && session::listed_after_shells(look.ps.at(), t);
            let (subagent_at, running, background_orphaned) = match session::claude_busy_since(reg, info) {
                _ if background.is_some_and(|r| r.status != "shell") && info.is_some_and(listed) => (None, background.and_then(|r| shells::running_in(look.ps.all(), r.pid)), false),
                _ if background.is_some() => {
                    let check = background.map(|r| self.stuck_check(r, tr)).unwrap_or_default();
                    (None, check.command, check.orphaned)
                }
                Some(since) if now - since > session::CLAUDE_STALL_MS => {
                    let sub = tr.and_then(|(p, _)| subagent_activity(p, id));
                    let quiet = now - since.max(sub.unwrap_or(0)) > session::CLAUDE_STALL_MS;
                    (sub, if quiet { reg.and_then(|r| self.stuck_check(r, None).command) } else { None }, false)
                }
                _ => (None, None, false),
            };
            let background_active_at = background.and_then(|r| self.background.active_at(r.pid, r.status_updated_at?));
            let app_ask = reg.and_then(applog::up_for);
            let quiet = session::Quiet { app_ask: app_ask.as_ref(), subagent_at, running: running.as_deref(), background_active_at, background_orphaned, hosted_turn: crate::acp::has_turn(&key) };
            if let Some(mut s) = session::claude_session(a, reg, info, seen_at, now, &quiet) {
                if !s.live && s.last_activity < look.since && !pinned.contains(id) {
                    continue;
                }
                // Archived here until it's active again, or archived in the Claude app.
                s.archived = archived.archived_here(&key, s.last_activity) || app_archived.contains(id);
                s.retired = self.retired_where_it_stopped(a, &s, tr.map(|(path, _)| path));
                // The app keeps the mode you pick for a session it runs (`permission_mode`).
                if reg.is_some_and(|r| r.host_session.is_some()) {
                    s.mode = app_modes.get(id).and_then(|m| session_mode(m)).or(s.mode);
                } else if let Some(recorded) = info.and_then(|t| t.permission_mode.as_deref()).map(mode::mode_id).filter(|_| s.live && s.surface == crate::model::Surface::Cli && reg.is_some_and(|r| r.kind.as_deref() != Some("bg") || daemon_socket(&a.home_path()).is_some())) {
                    // The modes Shift+Tab steps its terminal through, which Codealong presses
                    // there where it can (cycle.rs), counting from the mode its record says: in
                    // its tab, or a background job's through its account's service
                    // (`press_in_job`). A job's process is a spare's, so what it was started with
                    // is the roster's.
                    let args: Vec<&str> = match reg.filter(|r| r.kind.as_deref() == Some("bg")) {
                        Some(job) => job.launched_with.iter().flatten().map(String::as_str).collect(),
                        None => s.pid.and_then(|pid| look.ps.all().iter().find(|p| p.pid == pid)).map(|p| mode::words(&p.command)).unwrap_or_default(),
                    };
                    s.modes = mode::cycled_modes(&a.home_path(), Path::new(&s.cwd), Some(recorded), &args);
                    s.mode = s.mode.map(|m| m.with_id(recorded));
                }
                s.continues = from.map(|f| f.id);
                // A job's record says what it's a fork of; the roster says for a
                // running one whose record hasn't been read yet. The Claude app's record says
                // what it forked one of its sessions from, or whose agent started it, and a fork
                // it made starts with the lines it copied.
                let job = self.forks.get(&a.name).and_then(|f| f.parent_of(id)).or(reg.and_then(|r| r.resumes.as_deref()));
                let app = app_origins.get(id).map(|(p, how)| (p.as_str(), *how));
                let parent = job.map(|p| (p, OriginHow::Fork)).or(app).or(copied_from.map(|p| (p, OriginHow::Fork)));
                s.origin = parent.filter(|(p, _)| *p != id).map(|(p, how)| SessionOrigin { key: self.parent_key(&a.name, by_id.contains_key(p), p), how });
                out.push(s);
            }
        }
        out.extend(self.closed_copies_with(a, &by_id.keys().copied().collect(), &crate::origins::current(), look, &archived));
        out
    }

    fn live_unlisted(&self, account: &AccountCfg, _look: &Look) -> Vec<(String, Option<u32>)> {
        let Some(entries) = self.registry.get(&account.name).filter(|e| !e.is_empty()) else { return Vec::new() };
        let mut live_by_id: HashMap<&str, &RegistryEntry> = HashMap::with_capacity(entries.len());
        for r in entries {
            live_by_id.insert(r.session_id.as_str(), r);
        }
        let mut listed: HashSet<&str> = HashSet::with_capacity(live_by_id.len());
        let mut unchecked: Vec<(&str, &RegistryEntry)> = Vec::new();
        for (&id, &r) in &live_by_id {
            if session::reg_has_turn(r) || crate::acp::has_turn(&Session::key_for(Harness::Claude, &account.name, id)) {
                listed.insert(id);
            } else {
                unchecked.push((id, r));
            }
        }
        if !unchecked.is_empty() {
            // Select the newest transcript per session ID first, matching `sessions()`, so a
            // stale duplicate transcript's `continued_in` cannot shadow a live zero-turn entry.
            let mut newest: HashMap<&str, &TranscriptInfo> = HashMap::new();
            for (_, (acct, (_, t, _))) in &self.transcripts {
                if acct == &account.name {
                    let e = newest.entry(t.session_id.as_str()).or_insert(t);
                    if e.last_ts < t.last_ts {
                        *e = t;
                    }
                }
            }
            let need: HashSet<&str> = unchecked.iter().map(|(id, _)| *id).collect();
            let mut cont_from: HashMap<&str, &TranscriptInfo> = HashMap::new();
            for t in newest.values() {
                if let Some(to) = t.continued_in.as_deref().filter(|to| need.contains(to) && !newest.contains_key(to)) {
                    cont_from.insert(to, *t);
                }
            }
            let origins = unchecked
                .iter()
                .any(|(id, r)| !newest.contains_key(id) && !cont_from.contains_key(id) && !r.resumes.as_deref().is_some_and(|res| newest.contains_key(res)))
                .then(crate::origins::current);
            for (id, r) in unchecked {
                let own = newest.get(id).copied();
                let from = if own.is_none() {
                    cont_from
                        .get(id)
                        .copied()
                        .or_else(|| r.resumes.as_deref().and_then(|res| newest.get(res).copied()))
                        .or_else(|| {
                            let key = Session::key_for(Harness::Claude, &account.name, id);
                            self.moved_copy(&account.name, origins.as_ref()?.origin_of(&key)).map(|s| s.transcript.1)
                        })
                } else {
                    None
                };
                let moved = from.map(|f| session::moved_registry(r, f));
                let reg = moved.as_ref().unwrap_or(r);
                let borrowed = from.and_then(|f| borrowed_transcript_info(f, Some(reg)));
                let info = borrowed.as_ref().or(own).or(from);
                if info.is_some_and(TranscriptInfo::has_turns) {
                    listed.insert(id);
                }
            }
        }
        entries.iter().filter(|r| !listed.contains(r.session_id.as_str()) && !r.cwd.is_empty()).map(|r| (r.cwd.clone(), Some(r.pid))).collect()
    }

    fn cwds(&self) -> Vec<String> {
        let live = self.registry.values().flatten().map(|e| e.cwd.clone());
        live.chain(self.transcripts.values().map(|(_, (_, t, _))| t.cwd.clone())).collect()
    }

    fn logs(&self) -> Vec<(PathBuf, String)> {
        let mut files = Vec::new();
        // Each session's key by its projects folder and ID, for its subagents' logs.
        let mut keys: HashMap<(&Path, &str), String> = HashMap::new();
        for (p, (a, (_, info, _))) in &self.transcripts {
            let key = Session::key_for(Harness::Claude, a, &info.session_id);
            if let Some(projects) = p.parent().and_then(Path::parent) {
                keys.insert((projects, info.session_id.as_str()), key.clone());
            }
            files.push((p.clone(), key));
        }
        // A subagent works where its session sent it, so its log counts for the session. It's
        // under the project of the folder the session was in as it started the subagent, which
        // needn't be its transcript's (`helper_logs`), so each projects folder is looked through
        // once rather than beside each transcript.
        let folders: HashSet<&Path> = keys.keys().map(|(projects, _)| *projects).collect();
        for projects in folders {
            for (id, log) in subagent_logs_under(projects) {
                if let Some(key) = keys.get(&(projects, id.as_str())) {
                    files.push((log, key.clone()));
                }
            }
        }
        files
    }
}

/// Every subagent log in an account's projects folder (`<project>/<session>/subagents/*.jsonl`),
/// with its session's ID. A transcript isn't a folder, so it's passed over without a look inside.
pub(super) fn subagent_logs_under(projects: &Path) -> Vec<(String, PathBuf)> {
    let Ok(dirs) = std::fs::read_dir(projects) else { return Vec::new() };
    let mut out = Vec::new();
    for project in dirs.flatten() {
        let Ok(entries) = std::fs::read_dir(project.path()) else { continue };
        for e in entries.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())) {
            let Ok(logs) = std::fs::read_dir(e.path().join("subagents")) else { continue };
            let id = e.file_name().to_string_lossy().into_owned();
            out.extend(logs.flatten().map(|l| l.path()).filter(|p| p.extension().and_then(|x| x.to_str()) == Some("jsonl")).map(|p| (id.clone(), p)));
        }
    }
    out
}

/// The newest write to a session's subagent logs (`<transcript dir>/<id>/subagents`).
pub(super) fn subagent_activity(transcript: &Path, session_id: &str) -> Option<i64> {
    let dir = transcript.parent()?.join(session_id).join("subagents");
    std::fs::read_dir(dir).ok()?.flatten().filter_map(|e| mtime_ms(&e.path())).max()
}

/// Adjusts a parent transcript borrowed by a job that hasn't written its own yet: a limit, API
/// error or sign-in in the original stopped that session's turn (this one hasn't taken one yet),
/// and a job given a user/peer name of its own (e.g. a fork's `--name`) goes by that instead of
/// the parent transcript's `custom-title` / `agent-name`.
pub(super) fn borrowed_transcript_info(t: &TranscriptInfo, reg: Option<&RegistryEntry>) -> Option<TranscriptInfo> {
    let own_name = reg.is_some_and(|r| matches!(r.name_source.as_deref(), Some("user") | Some("peer")) && r.name.is_some());
    let clear_error = t.limit.is_some() || t.connection_lost.is_some() || t.api_error.is_some() || t.signed_out.is_some() || t.blocked.is_some();
    let clear_title = own_name && (t.title.is_some() || t.agent_name.is_some());
    if !clear_error && !clear_title {
        return None;
    }
    Some(TranscriptInfo {
        limit: None,
        connection_lost: None,
        api_error: None,
        signed_out: None,
        blocked: None,
        title: if own_name { None } else { t.title.clone() },
        agent_name: if own_name { None } else { t.agent_name.clone() },
        ..t.clone()
    })
}

/// A session's subagent logs.
pub(super) fn subagent_logs(transcript: &Path, session_id: &str) -> Vec<PathBuf> {
    let Some(dir) = transcript.parent().map(|d| d.join(session_id).join("subagents")) else { return vec![] };
    let Ok(entries) = std::fs::read_dir(dir) else { return vec![] };
    entries.flatten().map(|e| e.path()).filter(|p| p.extension().and_then(|x| x.to_str()) == Some("jsonl")).collect()
}

/// The inputs of the calls at the end of a transcript with no result yet: Claude Code writes a
/// call there before running it.
pub(super) fn open_calls(path: &Path) -> Vec<String> {
    let Ok(page) = crate::transcript::file_page(path, conversation_items, None, 20) else { return Vec::new() };
    crate::transcript::open_tools(&page.items).into_iter().filter_map(|i| i.input.clone()).collect()
}

/// A session's transcripts: in its account's folder by its ID, or, while it has none of its own,
/// by the one it goes on from (`Session::continues`). A copy moved from another account
/// (start.rs `move_to`) goes on from that account's, in that account's folder, which `home_of`
/// finds by the account's name.
pub(super) fn records_in(account: &AccountCfg, s: &Session, home_of: impl Fn(&str) -> Option<PathBuf>) -> Vec<PathBuf> {
    let id = s.continues.as_deref().unwrap_or(&s.id);
    let own = transcripts_named(&account.home_path(), id);
    if !own.is_empty() || s.continues.is_none() {
        return own;
    }
    let from = s.origin.as_ref().filter(|o| o.how == OriginHow::Fork).and_then(|o| o.key.strip_prefix("claude:")?.split(':').next());
    from.filter(|from| *from != account.name).and_then(home_of).map(|home| transcripts_named(&home, id)).unwrap_or_default()
}

/// A session's transcripts by its id. An id can come from what a transcript says (`copied_from`),
/// so one that isn't a plain file name finds none rather than a file outside the account's.
pub(super) fn transcripts_named(home: &Path, id: &str) -> Vec<PathBuf> {
    if !crate::util::is_file_name(id) {
        return Vec::new();
    }
    let Ok(dirs) = std::fs::read_dir(home.join("projects")) else { return Vec::new() };
    dirs.flatten().map(|d| d.path().join(format!("{id}.jsonl"))).filter(|p| p.is_file()).collect()
}

#[cfg(test)]
mod tests {
    use super::transcript::{HeadInfo, TailState};
    use super::*;
    use crate::harness::Reader as _;

    #[test]
    fn live_unlisted_matches_sessions_without_building_every_session() {
        let acct: AccountCfg = serde_json::from_value(serde_json::json!({ "name": "kestrel", "harness": "claude", "home": "/tmp/claude-kestrel" })).unwrap();
        let now = 1_800_000_000_000i64;
        let reg = |id: &str, pid: u32, cwd: &str, status: &str, resumes: Option<&str>| RegistryEntry {
            pid,
            session_id: id.into(),
            cwd: cwd.into(),
            status: status.into(),
            started_at: Some(now - 5_000),
            status_updated_at: Some(now - 1_000),
            resumes: resumes.map(str::to_string),
            ..Default::default()
        };
        let tr = |id: &str, cwd: &str, prompt: Option<&str>, continued_in: Option<&str>, limit: bool, last_ts: i64| {
            (
                HeadInfo::default(),
                TranscriptInfo {
                    session_id: id.into(),
                    cwd: cwd.into(),
                    first_prompt: prompt.map(str::to_string),
                    last_ts,
                    continued_in: continued_in.map(str::to_string),
                    limit: limit.then(|| crate::model::SessionLimit { at: last_ts, ..Default::default() }),
                    ..Default::default()
                },
                TailState::default(),
            )
        };
        let mut reader = Reader::default();
        reader.registry.insert(
            acct.name.clone(),
            vec![
                reg("zero-turn", 101, "/work/a", "idle", None),
                reg("busy-no-tr", 102, "/work/b", "busy", None),
                reg("has-own-tr", 103, "/work/c", "idle", None),
                reg("resumes-turn", 104, "/work/d", "idle", Some("src-turn")),
                reg("continued-turn", 105, "/work/e", "idle", None),
                reg("resumes-limit-only", 106, "/work/f", "idle", Some("src-limit")),
                reg("stale-continued", 108, "/work/g", "idle", None),
                reg("empty-cwd", 107, "", "idle", None),
            ],
        );
        reader.transcripts.insert(PathBuf::from("/tmp/p/has-own-tr.jsonl"), (acct.name.clone(), tr("has-own-tr", "/work/c", Some("hi"), None, false, now - 2_000)));
        reader.transcripts.insert(PathBuf::from("/tmp/p/src-turn.jsonl"), (acct.name.clone(), tr("src-turn", "/work/d", Some("hi"), None, false, now - 2_000)));
        reader.transcripts.insert(PathBuf::from("/tmp/p/src-cont.jsonl"), (acct.name.clone(), tr("src-cont", "/work/e", Some("hi"), Some("continued-turn"), false, now - 2_000)));
        reader.transcripts.insert(PathBuf::from("/tmp/p/src-limit.jsonl"), (acct.name.clone(), tr("src-limit", "/work/f", None, None, true, now - 2_000)));
        // Older duplicate transcript points to `stale-continued`, while the newer transcript for
        // the same session ID does not: both `sessions()` and `live_unlisted()` must treat
        // `stale-continued` as unlisted so worktree cleanup still sees its live process.
        reader.transcripts.insert(PathBuf::from("/tmp/p/dup-old.jsonl"), (acct.name.clone(), tr("src-dup", "/work/g", Some("hi"), Some("stale-continued"), false, now - 5_000)));
        reader.transcripts.insert(PathBuf::from("/tmp/p/dup-new.jsonl"), (acct.name.clone(), tr("src-dup", "/work/g", Some("hi"), None, false, now - 1_000)));
        reader.transcripts.insert(PathBuf::from("/tmp/p/old-archived.jsonl"), (acct.name.clone(), tr("old-archived", "/work/old", Some("old"), None, false, now - 2_000)));

        let seen = crate::state::SeenState::default();
        let look = Look { seen: &seen, since: now - 14 * crate::util::DAY_MS, now, ps: crate::procs::Listing::default(), keep: None };

        let got = reader.live_unlisted(&acct, &look);
        let listed: HashSet<String> = reader.sessions(&acct, &look).into_iter().filter(|s| s.live).map(|s| s.id).collect();
        let expected: Vec<(String, Option<u32>)> = reader.registry[&acct.name]
            .iter()
            .filter(|r| !listed.contains(&r.session_id) && !r.cwd.is_empty())
            .map(|r| (r.cwd.clone(), Some(r.pid)))
            .collect();
        assert_eq!(got, expected);
        assert_eq!(got, vec![("/work/a".to_string(), Some(101)), ("/work/f".to_string(), Some(106)), ("/work/g".to_string(), Some(108))]);
    }

    /// As it was found: an account's sign-in ran out overnight, a background job's turn ended on
    /// it, and an hour later the service had retired the job for sitting idle there.
    #[test]
    fn a_job_retired_where_a_sign_in_stopped_it_says_so() {
        let home = crate::fixtures::scratch("retired-session");
        let id = "1a2b3c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d";
        let project = home.join("projects/-Users-me-projects-northwind-app");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::create_dir_all(home.join("jobs/1a2b3c4d")).unwrap();
        std::fs::write(home.join("jobs/1a2b3c4d/state.json"), serde_json::json!({ "state": "blocked", "sessionId": id }).to_string()).unwrap();
        let said = [
            serde_json::json!({ "type": "user", "sessionId": id, "cwd": "/Users/me/projects/northwind-app", "entrypoint": "cli", "timestamp": "2026-12-30T11:40:00.000Z", "origin": { "kind": "human" }, "message": { "role": "user", "content": "Trim the fixtures" } }),
            serde_json::json!({ "type": "assistant", "sessionId": id, "timestamp": "2026-12-30T11:46:00.000Z", "isApiErrorMessage": true, "apiErrorStatus": 401, "error": "authentication_failed", "message": { "role": "assistant", "content": [{ "type": "text", "text": "Login expired · Please run /login" }] } }),
        ];
        let transcript = project.join(format!("{id}.jsonl"));
        std::fs::write(&transcript, said.map(|l| l.to_string() + "\n").concat()).unwrap();
        let ms = |t: &str| crate::util::parse_rfc3339_ms(t).unwrap();
        let written = std::time::UNIX_EPOCH + Duration::from_millis(ms("2026-12-30T12:47:12.300Z") as u64);
        std::fs::File::options().write(true).open(&transcript).unwrap().set_modified(written).unwrap();
        let account = AccountCfg { name: "claude".into(), harness: "claude".into(), home: home.to_string_lossy().into_owned(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let mut seen = crate::state::SeenState::default();
        let now = ms("2026-12-30T13:00:00.000Z");
        let mut reader = Reader::default();
        reader.apply(&account, std::slice::from_ref(&transcript), &Look { seen: &seen, since: 0, now, ps: crate::procs::Listing::default(), keep: None });
        let retired = |reader: &Reader, account: &AccountCfg, seen: &crate::state::SeenState| {
            let found = reader.sessions(account, &Look { seen, since: 0, now, ps: crate::procs::Listing::default(), keep: None });
            assert_eq!((found.len(), found[0].live, found[0].signed_out.is_some()), (1, false, true));
            found[0].retired
        };
        let mut log = std::fs::File::create(home.join("daemon.log")).unwrap();
        let mut says = |lines: &str| std::io::Write::write_all(&mut log, lines.as_bytes()).unwrap();
        says("[2026-12-30T11:46:30.000Z] [bg] bg settled 1a2b3c4d (killed)\n");
        reader.refresh_registry(&account, now);
        assert!(!retired(&reader, &account, &seen), "you stopped it");
        says("[2026-12-30T11:46:40.000Z] [bg] bg claimed-spare 1a2b3c4d (fleet)\n[2026-12-30T12:47:12.000Z] [bg] bg retire 1a2b3c4d: idle-prompt, idle 61m\n[2026-12-30T12:47:12.500Z] [bg] bg settled 1a2b3c4d (done)\n");
        assert!(reader.refresh_registry(&account, now), "the board is composed again for it");
        assert!(retired(&reader, &account, &seen));
        assert!(!retired(&reader, &AccountCfg { disabled: true, ..account.clone() }, &seen), "an account that's off starts nothing");
        reader.transcripts.get_mut(&transcript).unwrap().1 .1.entrypoint = Some("claude-desktop".into());
        assert!(!retired(&reader, &account, &seen), "begun in the Claude app, it goes on there");
        reader.transcripts.get_mut(&transcript).unwrap().1 .1.entrypoint = Some("cli".into());
        assert!(retired(&reader, &account, &seen));
        seen.set_archived(&Session::key_for(Harness::Claude, "claude", id), true, now, false);
        assert!(!retired(&reader, &account, &seen), "archived");
    }

    #[test]
    fn old_unpinned_session_stays_loaded_when_kept_by_an_active_schedule() {
        let home = crate::fixtures::scratch("claude-keep-scheduled");
        let id = "2b3c4d5e-6f7a-4b8c-9d0e-1f2a3b4c5d6e";
        let project = home.join("projects/-Users-me-projects-northwind-app");
        std::fs::create_dir_all(&project).unwrap();
        let said = [
            serde_json::json!({ "type": "user", "sessionId": id, "cwd": "/Users/me/projects/northwind-app", "entrypoint": "cli", "timestamp": "2026-12-01T10:00:00.000Z", "origin": { "kind": "human" }, "message": { "role": "user", "content": "Follow up next month" } }),
            serde_json::json!({ "type": "assistant", "sessionId": id, "timestamp": "2026-12-01T10:05:00.000Z", "message": { "role": "assistant", "content": [{ "type": "text", "text": "Ready." }] } }),
        ];
        let transcript = project.join(format!("{id}.jsonl"));
        std::fs::write(&transcript, said.map(|l| l.to_string() + "\n").concat()).unwrap();
        let old_ms = crate::util::parse_rfc3339_ms("2026-12-01T10:05:00.000Z").unwrap();
        let written = std::time::UNIX_EPOCH + Duration::from_millis(old_ms as u64);
        std::fs::File::options().write(true).open(&transcript).unwrap().set_modified(written).unwrap();
        let account = AccountCfg { name: "claude".into(), harness: "claude".into(), home: home.to_string_lossy().into_owned(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let seen = crate::state::SeenState::default();
        // 25 days later: past the 14-day window (`since`), and unpinned.
        let now = old_ms + 25 * crate::util::DAY_MS;
        let since = now - 14 * crate::util::DAY_MS;

        let mut reader = Reader::default();
        let plain = Look { seen: &seen, since, now, ps: crate::procs::Listing::default(), keep: None };
        reader.scan(std::slice::from_ref(&account), &plain);
        assert!(reader.sessions(&account, &plain).is_empty(), "unpinned >14d session drops without schedule keep");

        let keep = HashSet::from([Session::key_for(Harness::Claude, "claude", id)]);
        let kept = Look { seen: &seen, since, now, ps: crate::procs::Listing::default(), keep: Some(&keep) };
        reader.scan(std::slice::from_ref(&account), &kept);
        let found = reader.sessions(&account, &kept);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, id);
    }
}
