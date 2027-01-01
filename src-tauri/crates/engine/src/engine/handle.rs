//! `Handle`: what everything else talks to the engine through. It sends the engine's thread a
//! message (`Msg`) and, where a window waits to hear, waits for the time of the board that shows
//! the change (`SHOWN_WAIT`); it reads the board the engine last published; and what needs no
//! engine (saving config.toml, a harness's own archive, the terminal that signs an account in)
//! it does on the caller's thread. A handle over a board read once (`Handle::over`) has no
//! engine behind it, for `--snapshot`'s modes.

use super::*;

/// How long a window's seen or archive waits to hear which board shows it. A window shows the
/// change meanwhile; without an answer it keeps its copy until a board shows the change.
const SHOWN_WAIT: Duration = Duration::from_secs(10);

/// A session archived or taken out of the archive (`Handle::archive`).
pub struct Archived {
    /// The time of the board that shows it, as `mark_seen_shown` returns.
    pub at: Option<i64>,
    /// Why its harness still lists it, where it's archived in Codealong only (`Adapter::archive`).
    pub kept: Option<String>,
}

/// What the UI talks to. Cheap to clone.
#[derive(Clone)]
pub struct Handle {
    pub(super) tx: Sender<Msg>,
    /// Single atomic `(Board, ArchivedIndex)` snapshot updated together on every publish.
    pub(super) published: Arc<RwLock<Published>>,
    /// The app's engine's `Engine::terminal_use`.
    pub(super) terminal_use: Option<Arc<Mutex<crate::stale::Uses>>>,
    /// Your other machines' worktrees and bots as peers.rs last handed them over (`peer_lanes`,
    /// `peer_bots`), cut to what the quick panel's routing could offer (`route::Elsewhere`): read
    /// with the board, and never put into it.
    pub(super) elsewhere: Arc<RwLock<Arc<crate::route::Elsewhere>>>,
    /// In-memory test handle (`for_tests_archiving`): skips disk/config side effects in archive
    /// and hand-over so tests don't depend on this Mac's settings.
    #[cfg(test)]
    pub(super) in_memory: bool,
}

impl Handle {
    /// A handle on an empty board with no engine behind it, for tests of what goes through one.
    #[cfg(test)]
    pub fn for_tests() -> Handle {
        let (tx, _) = channel();
        Handle { tx, published: Arc::default(), terminal_use: None, elsewhere: Arc::default(), in_memory: false }
    }

    /// A handle that keeps the order the engine hears of a review's round and its submission in.
    #[cfg(test)]
    pub fn for_tests_reviews() -> (Handle, Arc<Mutex<Vec<&'static str>>>) {
        let (tx, rx) = channel();
        let heard: Arc<Mutex<Vec<&'static str>>> = Arc::default();
        let log = heard.clone();
        std::thread::spawn(move || {
            for msg in rx {
                let what = match &msg {
                    Msg::Reviewed(_) => "the round",
                    Msg::Approved(..) => "the review",
                    _ => continue,
                };
                // Before the message goes, which answers whoever waits on it.
                log.lock().unwrap().push(what);
            }
        });
        (Handle { tx, published: Arc::default(), terminal_use: None, elsewhere: Arc::default(), in_memory: true }, heard)
    }

    /// A handle on `board` that keeps what puts sessions ahead of the rest as the engine would
    /// (`Msg::Raise`, `Msg::PageWent`), for what pages.
    #[cfg(test)]
    pub fn for_tests_raises(board: Board) -> (Handle, Arc<Mutex<crate::state::SeenState>>) {
        let (tx, rx) = channel();
        let published = Arc::new(RwLock::new(Published { board: Arc::new(board), archived: Arc::default(), done_after: Arc::default() }));
        let seen: Arc<Mutex<crate::state::SeenState>> = Arc::default();
        let kept = seen.clone();
        std::thread::spawn(move || {
            for msg in rx {
                let mut seen = kept.lock().unwrap();
                match msg {
                    Msg::Raise(keys, raised, by, reply) => {
                        for k in &keys {
                            if raised {
                                seen.raise(k, by.clone());
                            } else {
                                seen.unraise(k, &by, 1);
                            }
                        }
                        let _ = reply.send(Ok(1));
                    }
                    Msg::Quiet(keys, quiet, reply) => {
                        for k in &keys {
                            seen.set_quiet(k, quiet);
                        }
                        let _ = reply.send(1);
                    }
                    Msg::PageWent(key, at, went) => seen.page_went(&key, at, went),
                    // Asked last, to know the rest was heard.
                    Msg::SeenAt(_, reply) => drop(reply.send(1)),
                    _ => {}
                }
            }
        });
        (Handle { tx, published, terminal_use: None, elsewhere: Arc::default(), in_memory: true }, seen)
    }

    /// A handle on a published board whose archived sessions have been extracted into
    /// `ArchivedIndex` (matching production `Engine::publish`, unlike `Handle::over`). Handles
    /// `Msg::SetArchived` atomically so archive/unarchive tests observe real extraction.
    #[cfg(test)]
    pub fn for_tests_extracted(mut board: Board) -> Handle {
        let (tx, rx) = channel();
        let archived = Arc::new(crate::archived::ArchivedIndex::extract(&mut board));
        let published = Arc::new(RwLock::new(Published { board: Arc::new(board), archived, done_after: Arc::default() }));
        let p = published.clone();
        std::thread::spawn(move || {
            for msg in rx {
                if let Msg::SetArchived(keys, on, _, reply) = msg {
                    if let Ok(mut guard) = p.write() {
                        let mut full = (*guard.board).clone();
                        for (lane, s) in guard.archived.iter() {
                            if let Some(target) = full.lanes.iter_mut().find(|l| l.id == lane.id) {
                                target.sessions.push(s.clone());
                            } else {
                                let mut added = lane.clone();
                                added.sessions = vec![s.clone()];
                                full.lanes.push(added);
                            }
                        }
                        for lane in &mut full.lanes {
                            for s in &mut lane.sessions {
                                if keys.iter().any(|k| k == &s.key) {
                                    s.archived = on;
                                }
                            }
                        }
                        let next_archived = Arc::new(crate::archived::ArchivedIndex::extract(&mut full));
                        guard.board = Arc::new(full);
                        guard.archived = next_archived;
                    }
                    let _ = reply.send(1);
                } else if let Msg::Own(keys, reply) = msg {
                    if let Ok(mut guard) = p.write() {
                        let mut full = (*guard.board).clone();
                        for lane in &mut full.lanes {
                            for s in &mut lane.sessions {
                                if keys.iter().any(|k| k == &s.key) {
                                    s.helper = None;
                                }
                            }
                        }
                        guard.board = Arc::new(full);
                    }
                    let _ = reply.send(1);
                }
            }
        });
        Handle { tx, published, terminal_use: None, elsewhere: Arc::default(), in_memory: true }
    }

    /// A handle wired to an in-memory `Engine` for tests that inspect how `Handle::went`
    /// transitions appear as notices on the next composed `Board`.
    #[cfg(test)]
    pub fn for_tests_engine() -> (Handle, Box<dyn FnMut() -> Board>) {
        let (tx, rx) = channel();
        let published: Arc<RwLock<Published>> = Arc::default();
        let mut engine = Engine::new(Box::new(|_| {}), tx.clone(), published.clone());
        let handle = Handle { tx, published, terminal_use: None, elsewhere: Arc::default(), in_memory: true };
        let next_board = Box::new(move || {
            while let Ok(msg) = rx.try_recv() {
                match msg {
                    Msg::Went(what, why) => engine.set_trouble(what, why),
                    Msg::AutomationFault(name, why) => engine.set_automation_fault(name, why),
                    _ => {}
                }
            }
            engine.compose()
        });
        (handle, next_board)
    }

    /// A handle wired to a single-threaded loop whose `emit` runs synchronously on the engine
    /// thread on every `done_after` publication (mirroring `serve.rs`'s `dispatch_supervisor`),
    /// for testing that `agentdone::end_due` reads published state without round-tripping the
    /// engine thread and applies `Forget`/`Keep` mutations via non-blocking messages.
    #[cfg(test)]
    pub(crate) fn for_tests_done_after_loop(board: Board, emit: impl Fn(&Handle, &Arc<Board>) + Send + 'static) -> Handle {
        let (tx, rx) = channel();
        let published = Arc::new(RwLock::new(Published {
            archived: Arc::new(crate::archived::ArchivedIndex::from_board(&board)),
            board: Arc::new(board),
            done_after: Arc::default(),
        }));
        let handle = Handle { tx: tx.clone(), published: published.clone(), terminal_use: None, elsewhere: Arc::default(), in_memory: true };
        let loop_handle = handle.clone();
        std::thread::spawn(move || {
            let mut seen = crate::state::SeenState::default();
            let mut rev = 1u64;
            let publish = |seen: &crate::state::SeenState, rev: &mut u64| {
                *rev += 1;
                let next_board = {
                    let mut guard = published.write().unwrap();
                    let mut b = (*guard.board).clone();
                    b.rev = *rev;
                    for lane in &mut b.lanes {
                        for s in &mut lane.sessions {
                            s.done_after = seen.done_after_of(&s.key).map(crate::state::DoneAfterEntry::wire);
                            s.done_after_kept = seen.done_after_kept_of(&s.key).cloned();
                        }
                    }
                    let next = Arc::new(b);
                    guard.board = Arc::clone(&next);
                    guard.done_after = Arc::new(seen.done_after.clone());
                    next
                };
                emit(&loop_handle, &next_board);
            };
            for msg in rx {
                match msg {
                    Msg::SetDoneAfter(key, entry, reply) => {
                        if seen.set_done_after(&key, entry) {
                            publish(&seen, &mut rev);
                        }
                        if let Some(reply) = reply {
                            let _ = reply.send(rev as i64);
                        }
                    }
                    Msg::SetDoneAfterKept(key, kept) => {
                        if seen.set_done_after_kept(&key, kept) {
                            publish(&seen, &mut rev);
                        }
                    }
                    _ => {}
                }
            }
        });
        handle
    }

    /// A handle on `board` for tests that observe archives: each `Msg::SetArchived` updates
    /// `board` (marking matching sessions archived and dropping archived sessions from
    /// `PrItem::primary`, as `board/prs.rs` `pr_primary` does), records `(key, archived)` in the
    /// returned list, and replies once done. Skips `archive_in_harness` so tests don't read this
    /// Mac's `config.toml`.
    #[cfg(test)]
    pub fn for_tests_archiving(board: Board) -> (Handle, Arc<Mutex<Vec<(String, bool)>>>) {
        let (tx, rx) = channel();
        let published = Arc::new(RwLock::new(Published {
            archived: Arc::new(crate::archived::ArchivedIndex::from_board(&board)),
            board: Arc::new(board),
            done_after: Arc::default(),
        }));
        let archived: Arc<Mutex<Vec<(String, bool)>>> = Arc::new(Mutex::new(Vec::new()));
        let (p, log) = (published.clone(), archived.clone());
        std::thread::spawn(move || {
            for msg in rx {
                match msg {
                    Msg::SetArchived(keys, on, _, reply) => {
                        if let Ok(mut guard) = p.write() {
                            let board = Arc::make_mut(&mut guard.board);
                            for key in &keys {
                                for lane in &mut board.lanes {
                                    for s in &mut lane.sessions {
                                        if s.key == *key {
                                            s.archived = on;
                                        }
                                    }
                                }
                                if on {
                                    for pr in &mut board.prs {
                                        if pr.primary.as_deref() == Some(key.as_str()) {
                                            pr.primary = None;
                                        }
                                    }
                                }
                            }
                            guard.archived = Arc::new(crate::archived::ArchivedIndex::from_board(board));
                        }
                        if let Ok(mut guard) = log.lock() {
                            for key in keys {
                                guard.push((key, on));
                            }
                        }
                        let _ = reply.send(0);
                    }
                    Msg::BeginHandOver { from, reply, .. } => {
                        if let Ok(mut guard) = p.write() {
                            let board = Arc::make_mut(&mut guard.board);
                            for lane in &mut board.lanes {
                                for s in &mut lane.sessions {
                                    if s.key == from {
                                        s.archived = true;
                                    }
                                }
                            }
                            for pr in &mut board.prs {
                                if pr.primary.as_deref() == Some(from.as_str()) {
                                    pr.primary = None;
                                }
                            }
                            guard.archived = Arc::new(crate::archived::ArchivedIndex::from_board(board));
                        }
                        if let Ok(mut guard) = log.lock() {
                            guard.push((from, true));
                        }
                        let _ = reply.send(handover::HandOverStart::Done(0));
                    }
                    _ => {}
                }
            }
        });
        (Handle { tx, published, terminal_use: None, elsewhere: Arc::default(), in_memory: true }, archived)
    }

    /// A handle on a published board whose `Msg::AttachBot` updates a real `SeenState` and
    /// republishes `board.bots[*].attached`, for testing attach/reject/rollback flows.
    #[cfg(test)]
    pub fn for_tests_attaching(board: Board) -> (Handle, Arc<Mutex<crate::state::SeenState>>) {
        let (tx, rx) = channel();
        let published = Arc::new(RwLock::new(Published {
            archived: Arc::new(crate::archived::ArchivedIndex::from_board(&board)),
            board: Arc::new(board),
            done_after: Arc::default(),
        }));
        let seen = Arc::new(Mutex::new(crate::state::SeenState::default()));
        let (p, s) = (published.clone(), seen.clone());
        std::thread::spawn(move || {
            let mut gen = 1_000i64;
            for msg in rx {
                if let Msg::AttachBot(key, op, reply) = msg {
                    let prev = {
                        let mut guard = s.lock().unwrap();
                        let prev = guard.bot_attach_prev(&key);
                        let changed = match op {
                            BotAttachOp::Attach(bot_id) => guard.attach_bot(&key, &bot_id),
                            BotAttachOp::Restore(old) => guard.restore_bot_attach(&key, &old),
                        };
                        if changed {
                            gen += 1;
                            if let Ok(mut pub_guard) = p.write() {
                                let board = Arc::make_mut(&mut pub_guard.board);
                                for item in &mut board.bots {
                                    item.attached = guard.attached_to_bot(&item.bot.id);
                                }
                                board.generated_at = gen;
                            }
                        }
                        prev
                    };
                    let _ = reply.send((gen, prev));
                }
            }
        });
        (Handle { tx, published, terminal_use: None, elsewhere: Arc::default(), in_memory: true }, seen)
    }

    /// A handle on `board` for tests that observe `Msg::Hosted` refreshes (running `on_hosted` to
    /// build the replacement board, then swapping it in) and `Msg::Talking` updates.
    #[cfg(test)]
    pub fn for_tests_refreshing(board: Board, on_hosted: impl Fn() -> Board + Send + 'static) -> (Handle, Arc<Mutex<Vec<(String, bool)>>>) {
        let (tx, rx) = channel();
        let published = Arc::new(RwLock::new(Published {
            archived: Arc::new(crate::archived::ArchivedIndex::from_board(&board)),
            board: Arc::new(board),
            done_after: Arc::default(),
        }));
        let talking: Arc<Mutex<Vec<(String, bool)>>> = Arc::new(Mutex::new(Vec::new()));
        let (p, log) = (published.clone(), talking.clone());
        std::thread::spawn(move || {
            for msg in rx {
                match msg {
                    Msg::Hosted => {
                        let next = on_hosted();
                        let archived = Arc::new(crate::archived::ArchivedIndex::from_board(&next));
                        if let Ok(mut guard) = p.write() {
                            guard.board = Arc::new(next);
                            guard.archived = archived;
                        }
                    }
                    Msg::Talking(key, yours) => {
                        if let Ok(mut guard) = log.lock() {
                            guard.push((key, yours));
                        }
                    }
                    _ => {}
                }
            }
        });
        (Handle { tx, published, terminal_use: None, elsewhere: Arc::default(), in_memory: true }, talking)
    }

    /// A handle on a board read once (`snapshot`, `light_snapshot`), with no engine behind it,
    /// for `--snapshot`'s modes: what goes through a handle does the same over it. A message
    /// for the engine is taken and dropped, so whoever waits for the board that shows a change
    /// hears at once that none will, as a window does from an engine too busy to say.
    pub fn over(board: Board) -> Handle {
        Self::over_with_occupancy(board, std::collections::BTreeMap::new())
    }

    /// Like [`Handle::over`], preserving live zero-turn occupancy counts per lane so one-shot
    /// local actions (`codealong worktree remove` without a server, `--snapshot --remove-worktree`)
    /// keep the live-session guard against deleting an occupied worktree.
    pub fn over_with_occupancy(board: Board, unlisted_running: std::collections::BTreeMap<String, usize>) -> Handle {
        let (tx, rx) = channel();
        std::thread::spawn(move || for _ in rx {});
        let mut archived = crate::archived::ArchivedIndex::from_board(&board);
        archived.set_unlisted_running(unlisted_running);
        let published = Arc::new(RwLock::new(Published { board: Arc::new(board), archived: Arc::new(archived), done_after: Arc::default() }));
        Handle {
            tx,
            published,
            terminal_use: None,
            elsewhere: Arc::default(),
            #[cfg(test)]
            in_memory: false,
        }
    }

    /// Your other machines' worktrees and bots with the sessions the quick panel's routing may
    /// offer (`peer_lanes`, `peer_bots`), each key with `@<short>:` in front.
    pub fn elsewhere(&self) -> Arc<crate::route::Elsewhere> {
        self.elsewhere.read().map(|l| Arc::clone(&l)).unwrap_or_default()
    }

    /// Returns one consistent `(Board, ArchivedIndex)` generation published atomically together.
    pub fn snapshot(&self) -> (Arc<Board>, Arc<crate::archived::ArchivedIndex>) {
        self.published
            .read()
            .map(|p| (Arc::clone(&p.board), Arc::clone(&p.archived)))
            .unwrap_or_default()
    }

    /// Like `snapshot`, but returns `Err` when the published board lock is poisoned instead of
    /// fabricating an empty default board (`loading: false`).
    pub fn try_snapshot(&self) -> Result<(Arc<Board>, Arc<crate::archived::ArchivedIndex>)> {
        self.published
            .read()
            .map(|p| (Arc::clone(&p.board), Arc::clone(&p.archived)))
            .map_err(|_| anyhow!("Codealong's published board lock is poisoned."))
    }

    #[cfg(test)]
    pub(crate) fn poison_published_for_tests(&self) {
        let published = Arc::clone(&self.published);
        let _ = std::thread::spawn(move || {
            let _guard = published.write().unwrap();
            panic!("poison published lock");
        })
        .join();
    }

    pub fn board(&self) -> Arc<Board> {
        self.published.read().map(|p| Arc::clone(&p.board)).unwrap_or_default()
    }

    /// Snapshot of the on-demand archived session index (`archived.rs`).
    pub fn archived(&self) -> Arc<crate::archived::ArchivedIndex> {
        self.published.read().map(|p| Arc::clone(&p.archived)).unwrap_or_default()
    }

    /// Looks up a session on the live board first, falling back to the on-demand archived index
    /// from the same published snapshot generation.
    pub fn find_session(&self, key: &str) -> Option<(Lane, Session)> {
        let (board, archived) = self.snapshot();
        if let Some((l, s)) = board.session(key) {
            return Some((l.clone(), s.clone()));
        }
        archived.get(key).map(|(l, s)| (l.clone(), s.clone()))
    }

    /// When each terminal tab was last used, as the engine's looks saw it, for Close stale
    /// terminals (`stale::Uses`); with no engine behind the handle, as the app last wrote it.
    /// The file is up to a few minutes behind the engine.
    pub fn terminal_use(&self) -> crate::stale::Uses {
        match &self.terminal_use {
            Some(uses) => uses.lock().map(|u| u.clone()).unwrap_or_default(),
            None => crate::stale::Uses::load(),
        }
    }

    /// Reads the board in place, for a caller that needs only a piece of it, without holding the
    /// slot's read lock across the closure.
    pub fn read<T>(&self, f: impl FnOnce(&Board) -> T) -> T {
        let held = self.board();
        f(&held)
    }

    pub fn refresh_github(&self) {
        let _ = self.tx.send(Msg::RefreshGithub);
    }

    /// A PR has just changed on GitHub at your hand (merged, queued, its branch updated): PRs are
    /// read again now, not at the next poll.
    pub fn pr_changed(&self) {
        let _ = self.tx.send(Msg::PrChanged);
    }

    /// What the start made `at` waited on in its terminal was just answered: its terminal is read
    /// again at the next look, for what it shows next.
    pub fn start_answered(&self, at: i64) {
        let _ = self.tx.send(Msg::StartAnswered(at));
    }

    /// A PR you've just merged shows merged now, not at the next poll. Returns the time of the
    /// board that shows it, as `approved` does.
    pub fn merged(&self, slug: &str, number: u64) -> Option<i64> {
        let (tx, rx) = channel();
        self.tx.send(Msg::Merged(slug.to_string(), number, tx)).ok()?;
        rx.recv_timeout(SHOWN_WAIT).ok()
    }

    /// A PR you've just reviewed stops asking for your review now, not at the next poll, and
    /// shows your review: `verdict`, of `commit` where that's a draft's, else of the PR's head.
    /// Returns the time of the board that shows it, as `mark_seen_shown` does.
    pub fn approved(&self, slug: &str, number: u64, verdict: github::Verdict, commit: Option<String>) -> Option<i64> {
        let (tx, rx) = channel();
        self.tx.send(Msg::Approved(slug.to_string(), number, verdict, commit, tx)).ok()?;
        rx.recv_timeout(SHOWN_WAIT).ok()
    }

    pub fn mark_seen(&self, keys: Vec<String>) {
        let _ = self.tx.send(Msg::MarkSeen(keys, None, None));
    }

    /// Marks sessions seen as of `at`, however long the engine takes to get to it: what came
    /// after `at` (a side conversation's answer) still waits on you.
    pub fn mark_seen_at(&self, keys: Vec<String>, at: i64) {
        let _ = self.tx.send(Msg::MarkSeen(keys, Some(at), None));
    }

    /// Marks sessions seen and returns the time of the board that shows it, so a window knows
    /// when its own copy of the change can go; None when the engine is too busy to say.
    pub fn mark_seen_shown(&self, keys: Vec<String>) -> Option<i64> {
        let (tx, rx) = channel();
        self.tx.send(Msg::MarkSeen(keys, None, Some(tx))).ok()?;
        rx.recv_timeout(SHOWN_WAIT).ok()
    }

    pub fn mark_unread(&self, keys: Vec<String>) {
        let _ = self.tx.send(Msg::MarkUnread(keys, None));
    }

    /// Marks sessions unread: each is Your turn again until it's seen or prompted. Returns the
    /// time of the board that shows it, as `mark_seen_shown` does.
    pub fn mark_unread_shown(&self, keys: Vec<String>) -> Option<i64> {
        let (tx, rx) = channel();
        self.tx.send(Msg::MarkUnread(keys, Some(tx))).ok()?;
        rx.recv_timeout(SHOWN_WAIT).ok()
    }

    /// Marks the turn a session is taking seen, as its own agent asked (`board::apply_agent_seen`).
    /// Returns the time of the board that shows it, as `mark_seen_shown` does.
    pub fn agent_seen(&self, key: &str, note: Option<String>) -> Option<i64> {
        let (tx, rx) = channel();
        self.tx.send(Msg::AgentSeen(key.to_string(), AgentSeen { at: 0, note }, tx)).ok()?;
        rx.recv_timeout(SHOWN_WAIT).ok()
    }

    /// Snoozes sessions until `until`, or wakes them with none; with `wake`, wakes early when that
    /// event happens (`state::Snooze::wake`), `until` at the latest. Returns the time of the board
    /// that shows it, as `mark_seen_shown` does.
    pub fn snooze(&self, keys: Vec<String>, until: Option<i64>, wake: Option<crate::model::SnoozeWake>) -> Option<i64> {
        let (tx, rx) = channel();
        self.tx.send(Msg::Snooze(keys, until, wake, tx)).ok()?;
        rx.recv_timeout(SHOWN_WAIT).ok()
    }

    /// Sets sessions that need you aside until their side conversations answer
    /// (`board::apply_aside`). Returns the time of the board that shows it, as `mark_seen_shown`
    /// does.
    pub fn aside(&self, keys: Vec<String>) -> Option<i64> {
        let (tx, rx) = channel();
        self.tx.send(Msg::Aside(keys, tx)).ok()?;
        rx.recv_timeout(SHOWN_WAIT).ok()
    }

    /// Snoozes your review of PRs (`owner/name#number`) until `until`, or wakes them with none;
    /// with `wake`, wakes early when that event happens. Returns the time of the board that shows
    /// it, as `mark_seen_shown` does.
    pub fn snooze_reviews(&self, keys: Vec<String>, until: Option<i64>, wake: Option<crate::model::SnoozeWake>) -> Option<i64> {
        let (tx, rx) = channel();
        self.tx.send(Msg::SnoozeReviews(keys, until, wake, tx)).ok()?;
        rx.recv_timeout(SHOWN_WAIT).ok()
    }

    /// Quiets sessions, or makes them heard again (`board::apply_quiet`). Returns the time of the
    /// board that shows it, as `mark_seen_shown` does.
    pub fn quiet(&self, keys: Vec<String>, quiet: bool) -> Option<i64> {
        let (tx, rx) = channel();
        self.tx.send(Msg::Quiet(keys, quiet, tx)).ok()?;
        rx.recv_timeout(SHOWN_WAIT).ok()
    }

    /// When `key` was last seen (`SeenState::seen_at`).
    pub fn seen_at(&self, key: &str) -> Option<i64> {
        let (tx, rx) = channel();
        self.tx.send(Msg::SeenAt(key.to_string(), tx)).ok()?;
        rx.recv_timeout(SHOWN_WAIT).ok()
    }

    /// Puts labels on sessions, by name or id, and takes others off (`board::apply_labels`): a
    /// name that's no label yet is made one, as `todo update --add-label` makes it. Returns the
    /// time of the board that shows it, as `quiet` does, or why it couldn't be done.
    pub fn label(&self, keys: Vec<String>, add: Vec<String>, remove: Vec<String>) -> std::result::Result<Option<i64>, String> {
        let (tx, rx) = channel();
        self.tx.send(Msg::Label(keys, add, remove, tx)).map_err(|_| "Codealong's engine stopped.".to_string())?;
        rx.recv_timeout(SHOWN_WAIT).map_or(Ok(None), |r| r.map(Some))
    }

    /// Puts sessions ahead of the rest of what waits on you, or takes that back with `raised`
    /// false (`board::apply_raise`), as `by` says what for, who and why. Returns the time of the
    /// board that shows it, as `quiet` does, or why an agent may not (`board::raise_refused`,
    /// `board::urgent_refused`).
    pub fn raise(&self, keys: Vec<String>, raised: bool, by: Raised) -> Result<Option<i64>, String> {
        let (tx, rx) = channel();
        if self.tx.send(Msg::Raise(keys, raised, by, tx)).is_err() {
            return Ok(None);
        }
        rx.recv_timeout(SHOWN_WAIT).ok().transpose()
    }

    /// Puts a session that pages you at the top of what waits on you, as `page` says when and why,
    /// until you take it up. How it goes is said later (`page_went`), since asking the service
    /// takes a while.
    pub fn paged(&self, key: &str, page: Raised) {
        // Not waited on past `SHOWN_WAIT`, nor stopped by: the page matters more than its place.
        let _ = self.raise(vec![key.to_string()], true, page);
    }

    /// How the page a session sent at `at` went, or none where it was called off or answered, which
    /// takes the session back to its place (`SeenState::page_went`).
    pub fn page_went(&self, key: &str, at: i64, went: Option<PageWent>) {
        let _ = self.tx.send(Msg::PageWent(key.to_string(), at, went));
    }

    /// Takes up the page a session had out by `by`, when you answered what it waits on or sent it
    /// something. The boards say so too, wherever you do, but not of a No that ends its turn
    /// (`board::page_answered`), and of a message only once its harness has taken it in.
    pub fn page_answered(&self, key: &str, by: i64) {
        let out = self.read(|b| b.session(key).and_then(|(_, s)| s.paged.as_ref().map(|r| r.at)));
        if let Some(at) = out.filter(|at| *at <= by) {
            self.page_went(key, at, None);
        }
    }

    /// Moves a session to `place` once its turn ends and nothing waits on you, or with none, lets
    /// it stay where it runs (placemove.rs, `Session::moving_to`). Returns the time of the board
    /// that shows it, as `quiet` does.
    pub fn move_when_free(&self, key: &str, place: Option<crate::start::Place>) -> Option<i64> {
        let (tx, rx) = channel();
        self.tx.send(Msg::MoveWhenFree(key.to_string(), place, tx)).ok()?;
        rx.recv_timeout(SHOWN_WAIT).ok()
    }

    /// Arms or disarms marking `key` done once its current turn finishes without follow-up work
    /// (agentdone.rs, `Session::done_after`). Returns the time of the board that shows it.
    /// Arms or disarms marking `key` done once its current turn finishes without follow-up work
    /// (agentdone.rs). Returns the time of the board that shows it. Must not be called from the
    /// engine thread (use [`Handle::clear_done_after`] there).
    pub fn set_done_after(&self, key: &str, entry: Option<crate::state::DoneAfterEntry>) -> Option<i64> {
        let (tx, rx) = channel();
        self.tx.send(Msg::SetDoneAfter(key.to_string(), entry, Some(tx))).ok()?;
        rx.recv_timeout(SHOWN_WAIT).ok()
    }

    /// Fire-and-forget disarm of `done_after` on `key`: safe to call from `on_board` on the
    /// engine thread without blocking on a reply.
    pub fn clear_done_after(&self, key: &str) {
        let _ = self.tx.send(Msg::SetDoneAfter(key.to_string(), None, None));
    }

    /// Disarms `done_after` on `key` and records why it stayed open for follow-up, or clears that
    /// note with none.
    pub fn set_done_after_kept(&self, key: &str, kept: Option<crate::model::DoneAfterKept>) {
        let _ = self.tx.send(Msg::SetDoneAfterKept(key.to_string(), kept));
    }

    /// Returns the published `done_after` entries (`SeenState::done_after`) without messaging the
    /// engine thread, so callers running inside `emit` (`AgentDoneAutomation::on_board`) never
    /// deadlock.
    pub fn done_after_entries(&self) -> Arc<HashMap<String, crate::state::DoneAfterEntry>> {
        self.published.read().map(|p| Arc::clone(&p.done_after)).unwrap_or_default()
    }

    /// Reads `(board, archived, done_after)` atomically from the same published generation.
    pub(crate) fn try_done_after_snapshot(&self) -> Result<(Arc<Board>, Arc<crate::archived::ArchivedIndex>, Arc<HashMap<String, crate::state::DoneAfterEntry>>), &'static str> {
        self.published
            .read()
            .map(|p| (Arc::clone(&p.board), Arc::clone(&p.archived), Arc::clone(&p.done_after)))
            .map_err(|_| "The published board lock was poisoned after an internal error. Quitting Codealong and its server starts it afresh.")
    }

    /// Pins sessions at the top of the pinned ones, or unpins them (`SeenState::pin`). Returns the
    /// time of the board that shows it, as `quiet` does.
    pub fn pin(&self, keys: Vec<String>, pinned: bool) -> Option<i64> {
        let (tx, rx) = channel();
        self.tx.send(Msg::Pin(keys, pinned, tx)).ok()?;
        rx.recv_timeout(SHOWN_WAIT).ok()
    }

    /// Makes helpers sessions of your own, for good (`SeenState::own`). Returns the time of the
    /// board that shows it, as `quiet` does.
    pub fn make_own(&self, keys: Vec<String>) -> Option<i64> {
        let (tx, rx) = channel();
        self.tx.send(Msg::Own(keys, tx)).ok()?;
        rx.recv_timeout(SHOWN_WAIT).ok()
    }

    /// Puts an existing session under a bot as its helper (`SeenState::bot_helpers`). Returns the
    /// time of the board that shows it and the session's prior ownership marks so a failed handoff
    /// write can roll back atomically.
    pub fn attach_bot(&self, key: String, bot_id: String) -> Option<(i64, crate::state::BotAttachPrev)> {
        let (tx, rx) = channel();
        self.tx.send(Msg::AttachBot(key, BotAttachOp::Attach(bot_id), tx)).ok()?;
        rx.recv_timeout(SHOWN_WAIT).ok()
    }

    /// Restores a session's ownership marks saved before a failed `attach_bot` handoff write.
    pub fn restore_bot_attach(&self, key: String, prev: crate::state::BotAttachPrev) -> Option<i64> {
        let (tx, rx) = channel();
        self.tx.send(Msg::AttachBot(key, BotAttachOp::Restore(prev), tx)).ok()?;
        rx.recv_timeout(SHOWN_WAIT).ok().map(|(at, _)| at)
    }

    /// Notes that you sent the session `key` a message (`yours`), or that an agent or a review's
    /// next round did: a helper you're talking to is yours until then (`Helper::yours`). Any
    /// session is noted, as one is a helper only by what the board reads of it.
    pub fn talking(&self, key: &str, yours: bool) {
        let _ = self.tx.send(Msg::Talking(key.to_string(), yours));
    }

    /// The setup wizard was finished or skipped: it shows again only when asked for. Whether it
    /// shows by itself is read from state.json (`setup::needed`).
    pub fn finish_setup(&self) {
        let _ = self.tx.send(Msg::SetupDone);
    }

    /// suggestions.json or tags.json was just changed here (suggestions.rs, tags.rs): the board
    /// shows it now rather than with the next change it hears of. Returns the time of the board
    /// that shows it, as `mark_seen_shown` does, waiting for it only with `wait`.
    pub fn suggested(&self, wait: bool) -> Option<i64> {
        let (tx, rx) = channel();
        self.tx.send(Msg::Suggested(tx)).ok()?;
        if !wait {
            return None;
        }
        rx.recv_timeout(SHOWN_WAIT).ok()
    }

    /// A session Codealong runs started or ended a turn, or asked or stopped asking something;
    /// or a Claude Code session's hook handed the app a permission request, or took it back
    /// (claude/asks.rs); or a session was switched to another mode (cycle.rs); or a session began
    /// waiting on a command in a terminal (terminal.rs).
    pub fn hosted_changed(&self) {
        let _ = self.tx.send(Msg::Hosted);
    }

    /// A picture picked for bot `id` in its settings is its face (`Store::chosen`). Sent before the
    /// bot is saved, so the bots read back never ask for another to be drawn.
    pub fn bot_face(&self, id: &str, face: crate::emblems::DrawnFace) {
        let _ = self.tx.send(Msg::BotFace(id.to_string(), face));
    }

    /// Gives a session an emblem by hand, or with `Some(None)` puts back the one Codealong gives
    /// it (emblems.rs `Store::give`), or with None changes nothing. Returns the time of the board
    /// that shows it, as `quiet` does, and whether its emblem is one given by hand.
    pub fn give_emblem(&self, key: &str, change: Option<Option<crate::emblems::Given>>) -> Option<(i64, bool)> {
        let (tx, rx) = channel();
        self.tx.send(Msg::GiveEmblem(key.to_string(), change, tx)).ok()?;
        rx.recv_timeout(SHOWN_WAIT).ok()
    }

    /// Draws a session's emblem now, of `words` or with none as it would be drawn (engine/emblems.rs
    /// `draw_given`), and gives it the picture: the time of the board that shows it, or why it
    /// wasn't drawn. Waits as long as a drawing may take, on a thread of the caller's; the engine
    /// goes on meanwhile.
    pub fn draw_emblem(&self, key: &str, words: Option<String>) -> std::result::Result<i64, String> {
        let (tx, rx) = channel();
        self.tx.send(Msg::DrawGiven(key.to_string(), words, tx)).map_err(|_| "Codealong's engine stopped.".to_string())?;
        match rx.recv_timeout(crate::emblems::DRAW_WAIT) {
            Ok(answer) => answer,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Err("The drawing took too long: it shows if it's done after all.".into()),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => Err("The drawing stopped partway.".into()),
        }
    }

    /// What the board lists of the side conversations may have changed (side.rs `init`).
    pub fn sides_changed(&self) {
        let _ = self.tx.send(Msg::Sides);
    }

    /// What the board lists of Codealong's own terminals may have changed (terminals.rs `init`).
    pub fn terminals_changed(&self) {
        let _ = self.tx.send(Msg::Terminals);
    }

    /// What you're asked about PRs changed: by teammates' agents (sharing/network/requests.rs), or by
    /// the PRs themselves (pranswers.rs).
    pub fn asks_changed(&self) {
        let _ = self.tx.send(Msg::TeamAsks);
    }

    /// What the board lists of the listenings may have changed (listen.rs).
    pub fn listenings_changed(&self) {
        let _ = self.tx.send(Msg::Listenings);
    }

    pub fn refresh_usage(&self) {
        let _ = self.tx.send(Msg::RefreshUsage);
    }

    /// How something Codealong does by itself in the background went (`Trouble` lists them, with
    /// what does each): a failure is a notice until a later one works.
    pub fn went(&self, what: Trouble, result: std::result::Result<(), String>) {
        let _ = self.tx.send(Msg::Went(what, result.err()));
    }

    /// Records or clears an internal supervisor/mutex fault for a named background automation
    /// (`automate::Supervisor`, `serve.rs`), kept apart from operational `Trouble` notices so
    /// recovery never clears a worker's delivery failure.
    pub fn automation_fault(&self, name: impl Into<String>, fault: Option<String>) {
        let _ = self.tx.send(Msg::AutomationFault(name.into(), fault));
    }

    /// What your other devices run, as their latest boards say (peers.rs): the PRs a session runs
    /// on there, which a PR's primary session here isn't resumed beside (nudges.rs
    /// `stopped_primaries`), and the PRs a session is actively working on there (board/prs.rs
    /// `working_elsewhere`), which stay out of `waits_to_merge`.
    /// The sessions there the quick panel's routing may offer are kept on the handle itself
    /// (`elsewhere`), so a route reads them as it reads the board, without waiting on the engine.
    pub fn peer_lanes(&self, lanes: &[Lane], pr_sessions: &std::collections::BTreeMap<String, Vec<crate::model::PrSession>>) {
        if let Ok(mut kept) = self.elsewhere.write() {
            *kept = Arc::new(crate::route::Elsewhere { lanes: crate::route::kept_elsewhere(lanes, crate::util::now_ms()), bots: kept.bots.clone() });
        }
        let _ = self.tx.send(Msg::RunningElsewhere(crate::nudges::running_elsewhere(lanes), crate::board::working_elsewhere(lanes, pr_sessions)));
    }

    /// Updates the online linked bots kept beside `elsewhere` lanes for quick-panel routing.
    pub fn peer_bots(&self, bots: &[crate::bots::Item], online_shorts: &std::collections::HashSet<&str>) {
        if let Ok(mut kept) = self.elsewhere.write() {
            *kept = Arc::new(crate::route::Elsewhere { lanes: kept.lanes.clone(), bots: crate::route::kept_elsewhere_bots(bots, online_shorts) });
        }
    }

    pub(crate) fn linked_helpers(&self, active: Vec<(String, bool, i64)>) {
        let _ = self.tx.send(Msg::LinkedHelpers(active));
    }

    /// Your machines that share automations, as their feeds say (peers.rs `machines`): which of
    /// them reviews each PR that asks for yours (autoreview.rs `reviewer_of`).
    pub fn peer_machines(&self, machines: crate::shared::Machines) {
        let _ = self.tx.send(Msg::Machines(machines));
    }

    /// How a job of the automatic reviews went (autoreview.rs): a failure is a notice until a
    /// later job goes through, and the PRs' cards follow reviews.json at once.
    pub fn reviewed(&self, result: std::result::Result<(), autoreview::Said>) {
        let _ = self.tx.send(Msg::Reviewed(result.err()));
    }

    /// pr-links.json was just changed here (a PR's nudge turned on or off): the board follows
    /// at once, where the file's watcher would take a moment.
    pub fn pr_links_changed(&self) {
        let _ = self.tx.send(Msg::PrLinksChanged);
    }

    /// The pages a session's `codealong browser mcp` drove (devtools.rs), from `instance`.
    pub fn browser_pages(&self, key: String, instance: String, pages: Vec<crate::devtools::Page>) {
        let _ = self.tx.send(Msg::BrowserPages(key, instance, pages));
    }

    pub fn set_pinned(&self, keys: Vec<String>) {
        let _ = self.tx.send(Msg::SetPinned(keys));
    }

    pub fn set_pinned_worktrees(&self, ids: Vec<String>) {
        let _ = self.tx.send(Msg::SetPinnedWorktrees(ids));
    }

    pub fn set_pinned_prs(&self, keys: Vec<String>) {
        let _ = self.tx.send(Msg::SetPinnedPrs(keys));
    }

    /// A change to a todo or the labels. Returns once a board that shows it has gone out, with
    /// that board's time, so a window knows when its own copy of the change can go.
    pub fn todo(&self, op: TodoOp) -> std::result::Result<i64, String> {
        self.todo_within(op, Duration::from_secs(20))
    }

    /// `todo`, waiting as long as the caller can: the socket (server.rs) waits longer than a
    /// window, since a command has nothing else to show meanwhile and the engine answers late
    /// while it scans at launch.
    pub fn todo_within(&self, op: TodoOp, wait: Duration) -> std::result::Result<i64, String> {
        self.todo_at(op, None, wait)
    }

    pub(crate) fn todo_at(&self, op: TodoOp, expected: Option<todos::Expected>, wait: Duration) -> std::result::Result<i64, String> {
        let (tx, rx) = channel();
        self.tx.send(Msg::Todo(op, expected, tx)).map_err(|_| "Codealong's engine stopped.".to_string())?;
        rx.recv_timeout(wait).map_err(|_| "Codealong is busy; the change will show when it catches up.".to_string())?
    }

    /// Changes a worktree's preview (`previews::set`): its URL, which of its servers is the app
    /// when more than one serves a page, and the Chrome profile it opens in over its project's.
    /// Returns what changed, and the time of the board that shows it, as `mark_seen_shown` does.
    pub fn set_preview(&self, lane_id: &str, change: &previews::Change) -> Result<(previews::Set, Option<i64>)> {
        if !self.read(|b| b.lanes.iter().any(|l| l.id == lane_id && l.device.is_none())) {
            bail!("That worktree just changed. Try again.");
        }
        let set = previews::set(lane_id, change)?;
        let (tx, rx) = channel();
        if self.tx.send(Msg::Previews(tx)).is_err() {
            bail!("Codealong's engine stopped.");
        }
        Ok((set, rx.recv_timeout(SHOWN_WAIT).ok()))
    }

    /// Marks a worktree reusable or not (`reusable::mark`). Returns whether that changed it, and
    /// the time of the board that shows it, as `set_preview` does.
    pub fn set_reusable(&self, lane_id: &str, on: bool) -> Result<(bool, Option<i64>)> {
        let lane = self.read(|b| b.lanes.iter().find(|l| l.id == lane_id && l.device.is_none()).cloned()).ok_or_else(|| anyhow!("That worktree just changed. Try again."))?;
        let changed = reusable::mark(&lane, on)?;
        let (tx, rx) = channel();
        if self.tx.send(Msg::Reusable(tx)).is_err() {
            bail!("Codealong's engine stopped.");
        }
        Ok((changed, rx.recv_timeout(SHOWN_WAIT).ok()))
    }

    /// "Looks done" was wrong for this todo, for now.
    pub fn dismiss_todo_hint(&self, id: String) {
        let _ = self.tx.send(Msg::DismissTodoHint(id));
    }

    /// Links a session started from todos to each of them, or waits for it to show up.
    pub fn todo_started(&self, ids: Vec<String>, lane: Option<String>, session: Option<String>, pending: Option<todos::PendingStart>) {
        let _ = self.tx.send(Msg::TodoStarted { ids, lane, session, pending });
    }

    /// Hands a moved session over to `copy` without a pre-registered move leg (e.g. wake/resume).
    pub fn hand_over(&self, from: &str, copy: &str) -> Result<Option<i64>> {
        self.hand_over_leg(from, copy, None)
    }

    /// Hands a moved session over to `copy`, carrying the durable `leg_id` allocated at launch
    /// when present so delayed delivery after a round trip never creates a phantom move, and
    /// running native-harness archiving through the per-key serializer (`archive_leg_serialized`).
    pub fn hand_over_leg(&self, from: &str, copy: &str, leg_id: Option<u64>) -> Result<Option<i64>> {
        let (ctx, crx) = channel();
        if self.tx.send(Msg::BeginHandOver { from: from.to_string(), copy: copy.to_string(), leg_id, was_pinned: false, reply: ctx }).is_err() {
            bail!("Codealong's engine stopped.");
        }
        let Ok(start) = crx.recv_timeout(SHOWN_WAIT) else {
            return Ok(None);
        };
        match start {
            handover::HandOverStart::Done(at) => Ok(Some(at)),
            handover::HandOverStart::RunOp { key, intent } => {
                struct ReleaseOnAbort<'a>(&'a Sender<Msg>, String, u64, bool);
                impl Drop for ReleaseOnAbort<'_> {
                    fn drop(&mut self) {
                        if self.3 {
                            let _ = self.0.send(Msg::ReleaseArchiveOp { key: self.1.clone(), op_id: self.2 });
                        }
                    }
                }
                let mut abort_guard = ReleaseOnAbort(&self.tx, key.clone(), intent.op_id, true);
                let mut reply_at = None;
                let mut send_err = None;
                handover::ARCHIVE_LOCKS.run_archive_op(
                    &key,
                    &intent,
                    &|k, op_id| {
                        let (vtx, vrx) = channel();
                        self.tx.send(Msg::VerifyArchiveOp { key: k.to_string(), op_id, reply: vtx }).is_ok()
                            && vrx.recv_timeout(SHOWN_WAIT).unwrap_or(false)
                    },
                    &|id| crate::origins::current_checked().map(|s| s.leg_retires_source(id)),
                    &|k, archived| self.archive_in_harness_unlocked(k, archived),
                    |outcome| {
                        let (tx, rx) = channel();
                        if self.tx.send(Msg::FinishArchiveOp { key: key.clone(), op_id: intent.op_id, outcome, publish_now: true, reply: Some(tx) }).is_err() {
                            send_err = Some(anyhow!("Codealong's engine stopped."));
                        } else {
                            abort_guard.3 = false;
                            reply_at = rx.recv_timeout(SHOWN_WAIT).ok();
                        }
                    },
                );
                if let Some(err) = send_err {
                    return Err(err);
                }
                Ok(reply_at)
            }
        }
    }

    /// Archives or unarchives a session: in its harness where that has an archive another
    /// program can reach (`Adapter::archive`: Codex, so the Codex app shows it too), and in
    /// Codealong, where a session of any other harness, or one its harness wouldn't archive just
    /// now, stays archived until it's active again. Says when the board shows it and what its
    /// harness kept.
    pub fn archive(&self, key: &str, archived: bool) -> Result<Archived> {
        handover::ARCHIVE_LOCKS.with_key_lock(key, || {
            let kept = self.archive_in_harness_unlocked(key, archived)?;
            let only_here = kept.iter().map(|_| key.to_string()).collect();
            Ok(Archived { at: self.set_archived(vec![key.to_string()], archived, only_here)?, kept })
        })
    }

    /// Archives several sessions as `archive` does each, shown on one board: each key's result,
    /// in order. One its harness refused isn't archived in Codealong either.
    pub fn archive_all(&self, keys: &[String]) -> Vec<Result<()>> {
        self.archive_batch(keys, true).into_iter().map(|r| r.map(|_| ())).collect()
    }

    /// Archives or unarchives several sessions as `archive` does each, shown on one board: each
    /// key's result (with why its harness kept it, if any), in order. One its harness refused
    /// isn't changed in Codealong either.
    pub fn archive_batch(&self, keys: &[String], archived: bool) -> Vec<Result<Option<String>>> {
        handover::ARCHIVE_LOCKS.with_keys_locked(keys, || {
            let mut results: Vec<Result<Option<String>>> = keys.iter().map(|k| self.archive_in_harness_unlocked(k, archived)).collect();
            let only_here = keys.iter().zip(&results).filter(|(_, r)| matches!(r, Ok(Some(_)))).map(|(k, _)| k.clone()).collect();
            let done: Vec<String> = keys.iter().zip(&results).filter(|(_, r)| r.is_ok()).map(|(k, _)| k.clone()).collect();
            if !done.is_empty() {
                if let Err(e) = self.set_archived(done, archived, only_here) {
                    let e = crate::util::words(e);
                    for r in results.iter_mut().filter(|r| r.is_ok()) {
                        *r = Err(anyhow!("{e}"));
                    }
                }
            }
            results
        })
    }

    /// Marks sessions just archived as done (`Msg::MarkDone`): what was made for them is kept a
    /// while, and they're Done until it's gone (board/done.rs). `by_starter` when the session that
    /// started them did it, not you (`DoneKept::by_starter`). The time of the board that shows it;
    /// None when the engine is too busy to say.
    pub fn mark_done(&self, keys: Vec<String>, by_starter: bool) -> Option<i64> {
        let (tx, rx) = channel();
        self.tx.send(Msg::MarkDone(keys, by_starter, tx)).ok()?;
        rx.recv_timeout(SHOWN_WAIT).ok()
    }

    /// Tells the engine which done sessions' worktrees the sweep hasn't removed yet, and why it
    /// keeps them (`worktree_sweep::Waiting`).
    pub fn done_waiting(&self, waiting: crate::worktree_sweep::Waiting) {
        let _ = self.tx.send(Msg::DoneWaiting(waiting));
    }

    /// Tells the engine a session of `h` was deleted for good (`Msg::Deleted`), so its reader
    /// drops it now rather than at its next full read.
    pub fn deleted(&self, h: crate::model::Harness) {
        let _ = self.tx.send(Msg::Deleted(h));
    }

    fn archive_in_harness_unlocked(&self, key: &str, archived: bool) -> Result<Option<String>> {
        #[cfg(test)]
        if self.in_memory {
            return Ok(None);
        }
        archive_in_harness(key, archived)
    }

    fn set_archived(&self, keys: Vec<String>, archived: bool, only_here: HashSet<String>) -> Result<Option<i64>> {
        // A session's terminals of Codealong's own and its per-session ACP worker go with it,
        // however it's archived (Archive, Mark as done, Close idle sessions, a helper's or a moved
        // session's archiving), as the terminal it ran in does.
        if archived {
            for key in &keys {
                crate::terminals::close_session(key);
                crate::acp::close_when_idle(key);
            }
        } else {
            for key in &keys {
                crate::acp::cancel_close_when_idle(key);
            }
        }
        let (tx, rx) = channel();
        if self.tx.send(Msg::SetArchived(keys, archived, only_here, tx)).is_err() {
            bail!("Codealong's engine stopped.");
        }
        Ok(rx.recv_timeout(SHOWN_WAIT).ok())
    }

    /// Names a session where its harness keeps its name (`Adapter::rename`), so the harness
    /// shows it too, and reads what that changed at once. Returns the time of the board that
    /// shows it, as `mark_seen_shown` does.
    pub fn rename(&self, key: &str, name: &str) -> Result<Option<i64>> {
        let name = harness::session_name(name)?;
        let cfg = config::current()?;
        let (board, archived) = self.snapshot();
        let (session, account) = crate::archived::find_with(&board, &archived, &cfg, key).map(|(s, a)| (s.clone(), a.into_owned()))?;
        let changed = harness::adapter(session.harness).rename(&harness::Ctx::of(&account), &session, &name)?;
        let (tx, rx) = channel();
        if self.tx.send(Msg::Reread(changed, tx)).is_err() {
            bail!("Codealong's engine stopped.");
        }
        Ok(rx.recv_timeout(SHOWN_WAIT).ok())
    }

    /// A PR the board doesn't list, for a link to it in a conversation: GitHub's facts, with the
    /// worktrees and sessions here that worked on it. The GitHub request runs on the caller's
    /// thread; the engine only matches it. When the engine is too busy to, it comes with none.
    pub fn pr_card(&self, slug: &str, number: u64) -> Result<PrItem> {
        let (raw, login) = github::one(slug, number)?;
        let (tx, rx) = channel();
        if self.tx.send(Msg::PrCard(slug.to_string(), raw.clone(), login.clone(), tx)).is_ok() {
            if let Ok(item) = rx.recv_timeout(Duration::from_secs(3)) {
                return Ok(item);
            }
        }
        Ok(board::pr_card(&[], &[], slug, &HashMap::new(), &raw, login.as_deref(), &board::PrLinks::default(), &std::collections::BTreeSet::new()))
    }

    /// The accounts in config.toml, each with whether it's signed in.
    pub fn accounts(&self) -> Result<Vec<AccountInfo>> {
        // Settings reads them again as it comes forward, after an agent installed a command line, say.
        crate::detect::forget_shell();
        self.accounts_as_kept()
    }

    /// The accounts as `accounts` gives them, with what your shell said of their command lines
    /// kept for its ten minutes (`detect::shell_finds`): for `codealong accounts`, which agents
    /// run often, and which would otherwise start a login shell each time for a command line the
    /// PATH misses.
    pub fn accounts_as_kept(&self) -> Result<Vec<AccountInfo>> {
        let cfg = config::current()?;
        let ran: Vec<String> = self
            .published
            .read()
            .map(|p| p.board.lanes.iter().flat_map(|l| &l.sessions).filter_map(|s| s.model.clone()).collect())
            .unwrap_or_default();
        let refs: Vec<&str> = ran.iter().map(String::as_str).collect();
        let mut list = usage::describe_all(&cfg.accounts);
        crate::account_defaults::attach(&cfg, &mut list, &crate::util::home(), &refs);
        Ok(list)
    }

    /// Saves one default setting (mode, model, effort, or start place) for `name`, updates the
    /// cached defaults on the board immediately, and returns the refreshed reading plus where it
    /// was saved.
    pub fn set_account_default(&self, name: &str, change: crate::model::AccountDefaultChange) -> Result<crate::model::AccountDefaultSaved> {
        let cfg = config::current()?;
        let account = cfg.accounts.iter().find(|a| a.name == name).ok_or_else(|| anyhow!("There's no account named {name}."))?.clone();
        let ran: Vec<String> = self
            .published
            .read()
            .map(|p| p.board.lanes.iter().flat_map(|l| &l.sessions).filter_map(|s| s.model.clone()).collect())
            .unwrap_or_default();
        let refs: Vec<&str> = ran.iter().map(String::as_str).collect();
        let saved = crate::account_defaults::apply(&cfg, name, change, &crate::util::home(), &refs)?;
        let _ = self.tx.send(Msg::AccountDefaultsOne(crate::accountpoll::identity(&account), saved.defaults.clone()));
        Ok(saved)
    }

    /// Saves the account list to config.toml. The watcher sees the change and reloads.
    pub fn save_accounts(&self, accounts: Vec<AccountCfg>) -> Result<()> {
        config::save_accounts_with(&accounts, |a| crate::settings::check_accounts_with(a, crate::harness::efforts_of))?;
        if !crate::os::in_tests() {
            harness::schedule_chrome_profile_sync(accounts);
        }
        Ok(())
    }

    /// Saves every setting to config.toml, in place. The watcher sees the change and reloads;
    /// the theme is published at once, as the theme buttons do.
    pub fn save_config(&self, cfg: &config::Config) -> Result<()> {
        config::save_with(cfg, crate::settings::check_config)?;
        let _ = self.tx.send(Msg::SetTheme(cfg.appearance.theme));
        Ok(())
    }

    /// Saves config.toml as typed in Settings, once it parses.
    pub fn save_config_text(&self, text: &str) -> Result<()> {
        config::save_text_with(text, crate::settings::check_config)?;
        if let Ok(cfg) = crate::settings::parse_config(text) {
            let _ = self.tx.send(Msg::SetTheme(cfg.appearance.theme));
        }
        Ok(())
    }

    /// Saves the theme to config.toml and publishes it at once, rather than when the watcher
    /// notices the file.
    pub fn set_theme(&self, theme: Theme) -> Result<()> {
        config::save_theme(theme)?;
        let _ = self.tx.send(Msg::SetTheme(theme));
        Ok(())
    }

    /// Steps the board windows' zoom in config.toml and publishes it at once, as the theme is;
    /// answers the zoom it's at.
    pub fn zoom(&self, step: crate::zoom_scale::Step) -> Result<u32> {
        let zoom = config::step_zoom(step)?;
        let _ = self.tx.send(Msg::SetZoom(zoom));
        Ok(zoom)
    }

    /// Opens a terminal window that signs the account in.
    pub fn sign_in(&self, name: &str) -> Result<()> {
        let cfg = config::current()?;
        let a = cfg.accounts.iter().find(|a| a.name == name).ok_or_else(|| anyhow!("There's no account named {name}."))?;
        let place = launch::Placement { new_terminal: cfg.apps.new_terminal, near: &crate::board::ALONE, behind: false, label: None };
        launch::terminal_open(&cfg.apps.terminal, place, &home(), Some(&format!("{}\n", usage::sign_in_command(a))))
    }

    /// Turns training off for an account at its provider, and answers where it stands after:
    /// read again, which goes on the board at once. Blocks for the calls.
    pub fn stop_training(&self, name: &str) -> Result<training::Training> {
        let cfg = config::current()?;
        let a = cfg.accounts.iter().find(|a| a.name == name).ok_or_else(|| anyhow!("There's no account named {name}."))?;
        let after = training::stop(a)?;
        let _ = self.tx.send(Msg::TrainingOne(crate::accountpoll::identity(a), after.clone()));
        let stop_unverified = after.state == training::State::Unknown;
        let mut composed = training::compose_with_local(after, a, &cfg, training::read_local_one(a));
        composed.stop_unverified = stop_unverified;
        Ok(composed)
    }

    /// Fixes every fixable privacy setting required by `name`'s effective privacy level (cloud
    /// training when on/unset, plus local harness settings), always updating the board with any
    /// step that succeeded even if the other step returned an error.
    pub fn fix_privacy(&self, name: &str) -> Result<training::Training> {
        let cfg = config::current()?;
        let a = cfg.accounts.iter().find(|a| a.name == name).ok_or_else(|| anyhow!("There's no account named {name}."))?;
        let cached = self.published.read().ok().and_then(|p| p.board.training.iter().find(|t| t.account == name).cloned());
        let outcome = training::fix(a, &cfg, cached.as_ref())?;
        let id = crate::accountpoll::identity(a);
        if let Some(cloud) = outcome.updated_cloud {
            let _ = self.tx.send(Msg::TrainingOne(id.clone(), cloud));
        }
        let _ = self.tx.send(Msg::LocalPrivacyOne(id, training::LocalPrivacy { account: a.name.clone(), checks: outcome.local_checks }));
        if !outcome.errors.is_empty() {
            anyhow::bail!("{}", outcome.errors.join(" "));
        }
        Ok(outcome.composed)
    }

    /// Saves `[privacy] level` in config.toml and publishes it at once.
    pub fn set_privacy_level(&self, level: config::PrivacyLevel) -> Result<()> {
        config::save_privacy_level(level)?;
        let _ = self.tx.send(Msg::SetPrivacyLevel(level));
        Ok(())
    }

    /// Runs a one-click Chrome browser setup action for `name` (opening an extension listing,
    /// opening Chrome remote debugging, or adding/re-enabling `chrome-devtools-mcp` in its config).
    /// When MCP config actually changed, queues a bounded reread through the engine's `AccountPoll`.
    pub fn setup_chrome(&self, name: &str, kind: crate::model::ChromeSetupKind) -> Result<String> {
        let cfg = config::current()?;
        let a = cfg.accounts.iter().find(|a| a.name == name).ok_or_else(|| anyhow!("There's no account named {name}."))?.clone();
        let ad = harness::of(&a).ok_or_else(|| anyhow!("Codealong doesn't know {name}'s harness."))?;
        let (note, changed) = ad.setup_chrome(&a, kind)?;
        if changed {
            let _ = self.tx.send(Msg::RereadMcp(name.to_string()));
        }
        Ok(note)
    }

    /// Uses one of an account's limit resets, `credit`, else the first to expire, and answers how
    /// it went: what the account holds after goes on the board at once, read again even when the
    /// use failed, as one that wasn't answered may have gone through. Blocks for the calls.
    pub fn use_reset(&self, name: &str, credit: Option<&str>) -> Result<crate::resets::ResetUsed> {
        let cfg = config::current()?;
        let a = cfg.accounts.iter().find(|a| a.name == name).ok_or_else(|| anyhow!("There's no account named {name}."))?;
        let credit = match credit.filter(|c| !c.is_empty()) {
            Some(c) => c.to_string(),
            None => crate::resets::first_to_expire(a)?,
        };
        let asked_as = crate::accountpoll::identity(a);
        crate::resets::use_one(a, &credit, |after| {
            let _ = self.tx.send(Msg::ResetsOne(asked_as, after));
        })
    }

    /// Says whether to let account `name`'s reset `credit` expire unused, or for Codealong to use it
    /// before then after all (expiring.rs).
    pub fn let_reset_expire(&self, name: &str, credit: &str, on: bool) -> Result<()> {
        let expires = self.read(|b| b.resets.iter().find(|r| r.account == name).and_then(|r| r.credits.iter().find(|c| c.id == credit)).map(|c| c.expires_at));
        let expires = expires.ok_or_else(|| anyhow!("{name} doesn't hold that reset any more."))?;
        crate::expiring::let_go(credit, expires, on)?;
        self.expiring_changed();
        Ok(())
    }

    /// Has the board said again with what's to become of the resets about to expire.
    pub(crate) fn expiring_changed(&self) {
        let _ = self.tx.send(Msg::ExpiringChanged);
    }

    /// Brings an account's command line up to date, and says how that went. Each account of its
    /// harness is read again after, which goes on the board at once. Blocks for the download.
    pub fn update_cli(&self, name: &str) -> Result<String> {
        let cfg = config::current()?;
        let a = cfg.accounts.iter().find(|a| a.name == name).ok_or_else(|| anyhow!("There's no account named {name}."))?;
        crate::cliversion::update(a, &cfg.accounts, |a, v| {
            let _ = self.tx.send(Msg::CliVersionOne(crate::accountpoll::identity(a), v));
        })
    }

    /// Takes what repo `slug`'s team suggests in its file on `branch` and you don't have yet (the
    /// file's `offers` on the board), writing it into your table for that repo in config.toml, and
    /// lets this computer's agents ask teammates where it offers that (`offers_asking`).
    pub fn take_team_settings(&self, slug: &str, branch: &str) -> Result<()> {
        let offers = self.read(|b| b.team_files.iter().find(|f| f.repo == slug && f.branch == branch).map(|f| (f.offers.clone(), f.offers_asking)));
        let (offers, asking) = offers.ok_or_else(|| anyhow!("{slug} has no team settings on {branch} to take."))?;
        if !offers.is_empty() {
            config::take_suggestions(slug, &offers)?;
        }
        if asking {
            crate::sharing::network::requests::let_ask(self, slug)?;
        }
        Ok(())
    }

    /// Opens a lane's target where it lives (`open_here_with_restore`), unarchiving resumed
    /// archived sessions through the server-owned `Handle::archive` operation and marking the
    /// session seen.
    pub fn open(&self, lane_id: &str, target_id: &str) -> Result<()> {
        let (board, archived) = self.snapshot();
        if let Some(key) = open_here_with_restore(&board, Some(&archived), lane_id, target_id, |_, s| {
            self.archive(&s.key, false)?;
            crate::dismissed::undone(&s.key);
            Ok(())
        })? {
            self.mark_seen(vec![key]);
        }
        Ok(())
    }

    /// Tells the engine that `[apps.session_target]`'s server-owned hosted map changed (e.g. a
    /// launch handoff returned a `sessionId`), so the board republishes before the next poll.
    pub fn target_hosted_changed(&self) {
        let _ = self.tx.send(Msg::Hosted);
    }
}

/// Archives a session in its harness, or takes it out of its archive, where the harness has one
/// another program can reach (`Adapter::archive`). Says why the harness kept it, where it would
/// only be archived in Codealong.
pub(super) fn archive_in_harness(key: &str, archived: bool) -> Result<Option<String>> {
    let mut parts = key.splitn(3, ':');
    let (Some(harness), Some(account), Some(id)) = (parts.next(), parts.next(), parts.next()) else {
        bail!("That isn't a session.");
    };
    if let Some(adapter) = harness::named(harness) {
        let cfg = config::current()?;
        let accounts = harness::accounts_of(&cfg, adapter.harness());
        let a = accounts.iter().find(|a| a.name == account).ok_or_else(|| anyhow!("There's no account named {account}."))?;
        return adapter.archive(a, id, archived);
    }
    Ok(None)
}
