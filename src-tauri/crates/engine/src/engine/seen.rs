//! state.json (`SeenState`: what you've seen, pinned, archived and snoozed) as the engine holds
//! it: read, saved, and never written over when it doesn't read. And what's done to sessions'
//! marks that takes more than setting one: putting sessions ahead of the rest (`on_raise`), labelling
//! them (`on_label`), and forgetting the marks, tags and suggested replies their sessions have
//! moved past, which `publish` does each time it has composed a board, before that board is
//! compared with the last one: whether or not it then goes out.

use super::*;

impl Engine {
    /// Forgets the tags on sessions that have moved on since: something was sent to them since
    /// they were read, or a turn of theirs started since they were tagged (`tags::moved_on`),
    /// keeping which for `codealong changes` to say.
    pub(super) fn forget_stale_tags(&self, board: &Board) {
        let store = tags::current();
        if store.sessions.is_empty() {
            return;
        }
        let stale: Vec<_> = store.sessions.iter().filter_map(|(key, t)| board.session(key).and_then(|(_, s)| tags::moved_on(s, t)).map(|moved| (key.clone(), t.at, moved))).collect();
        if stale.is_empty() {
            return;
        }
        if let Err(e) = tags::forget(&stale) {
            eprintln!("Couldn't forget the tags on sessions that moved on: {e:#}");
        }
    }

    /// Forgets the marks of seen from sessions' agents whose sessions have moved on since
    /// (`board::agent_seen_spent`), so the turn a later one ends with is never taken for the one
    /// its agent marked, whatever its record keeps of how it started.
    /// Forgets sessions set aside that no longer wait on their side conversation
    /// (`board::aside_holds`): the board shows them as it shows any, and one asked on the side
    /// again later isn't set aside unless you set it aside again.
    pub(super) fn forget_spent_aside(&mut self, board: &Board) {
        let spent: Vec<String> = self.seen.aside.iter().filter(|m| board.session(&m.key).is_some_and(|(_, s)| s.aside.is_none())).map(|m| m.key.clone()).collect();
        if spent.is_empty() {
            return;
        }
        for k in &spent {
            self.seen.forget_aside(k);
        }
        self.save_state();
    }

    /// The bot id that `key` stands for, when `key` is a bot's stand-in (`bot:<id>`) or its
    /// current session (as last published, or in `schedule_runs` before the first publish).
    pub(super) fn bot_id_of(&self, key: &str) -> Option<String> {
        if let Some(id) = crate::bots::id_of_stand_in(key) {
            return self.bots.find(id).map(|b| b.id.clone());
        }
        if let Ok(p) = self.published.read() {
            if let Some(id) = p.board.session(key).and_then(|(_, s)| s.bot.as_ref()).filter(|b| b.current).map(|b| b.id.clone()) {
                return Some(id);
            }
        }
        self.bots
            .bots
            .iter()
            .find(|b| self.schedule_runs.of.get(&b.id).and_then(|t| t.thread.as_deref()) == Some(key))
            .map(|b| b.id.clone())
    }

    /// Marks sessions as seen and takes up any whose status asks for it; for a bot's current
    /// session, also stamps `bot:<id>` so an expired bot snooze stays seen across rotations.
    pub(super) fn on_mark_seen(&mut self, keys: Vec<String>, at: Option<i64>, now: i64) {
        let taken_up: Vec<String> = self.published.read().map(|p| keys.iter().filter(|k| p.board.session(k).is_some_and(|(_, s)| board::seen_takes_up(s))).cloned().collect()).unwrap_or_default();
        for k in keys {
            // As of then, never back from a later mark.
            let at = at.map_or(now, |at| at.max(self.seen.seen.get(&k).copied().unwrap_or(0)));
            self.seen.mark(&k, at);
            if let Some(id) = self.bot_id_of(&k) {
                let bk = crate::bots::stand_in_key(&id);
                let bat = at.max(self.seen.seen.get(&bk).copied().unwrap_or(0));
                self.seen.mark(&bk, bat);
            }
        }
        for k in taken_up {
            self.seen.take_up(&k);
        }
    }

    /// Snoozes or wakes sessions; a bot's current session (or stand-in) keeps its snooze on
    /// `bot:<id>` so it survives session rotation.
    pub(super) fn on_snooze(&mut self, keys: Vec<String>, until: Option<i64>, wake: Option<crate::model::SnoozeWake>, now: i64) {
        for k in keys {
            let bot_id = self.bot_id_of(&k);
            let bot_key = bot_id.as_deref().map(crate::bots::stand_in_key);
            let target = bot_key.as_deref().unwrap_or(&k);
            let session_key = if crate::bots::id_of_stand_in(&k).is_some() {
                bot_id.as_deref().and_then(|id| self.schedule_runs.of.get(id)?.thread.as_deref()).unwrap_or(&k)
            } else {
                &k
            };
            match until {
                // Snoozed, it's no longer first: the two are opposites.
                Some(until) if until > now => {
                    self.seen.snooze_with_wake(target, now, until, wake);
                    if bot_key.is_some() && target != k {
                        self.seen.forget_snooze(&k);
                    }
                    self.seen.lower(session_key, now, true);
                }
                _ => {
                    self.seen.wake(target, now);
                    if bot_key.is_some() && target != k {
                        self.seen.wake(&k, now);
                    }
                }
            }
        }
    }

    /// Takes away the snoozes of sessions a turn of their own has left waiting on you
    /// (`board::snooze_called_back`), which the board already shows awake: for good, so that
    /// once you've answered, the snooze doesn't take the session back off your list, nor bring a
    /// quiet one's next report back as Your turn when its time comes.
    pub(super) fn wake_called_back(&mut self, board: &Board) {
        let now = now_ms();
        let called: Vec<String> = self.seen.snoozed.iter().filter(|z| z.until > now && board::snoozed_session(board, &z.key).is_some_and(|(_, s)| board::snooze_called_back(s, z.at))).map(|z| z.key.clone()).collect();
        if called.is_empty() {
            return;
        }
        for k in &called {
            self.seen.forget_snooze(k);
        }
        self.save_state();
    }

    /// Wakes sessions and PRs snoozed until an event (`board::snoozes_woken`,
    /// `board::review_snoozes_woken`) whose event has happened, as their time coming would. True
    /// when any woke, for the board to be composed again with them back.
    pub(super) fn wake_events(&mut self, board: &Board) -> bool {
        let now = now_ms();
        let sessions = board::snoozes_woken(board, &self.seen.snoozed, now);
        let reviews = board::review_snoozes_woken(&board.prs, &self.seen.review_snoozes, now);
        if sessions.is_empty() && reviews.is_empty() {
            return false;
        }
        for k in &sessions {
            self.seen.wake(k, now);
        }
        for k in &reviews {
            self.seen.wake_review(k, now);
        }
        self.save_state();
        true
    }

    pub(super) fn forget_spent_agent_seen(&mut self, board: &Board) {
        let spent: Vec<String> = self.seen.agent_seen.iter().filter(|m| board.session(&m.key).is_some_and(|(_, s)| board::agent_seen_spent(s, m.seen.at))).map(|m| m.key.clone()).collect();
        if spent.is_empty() {
            return;
        }
        for k in &spent {
            self.seen.forget_agent_seen(k);
        }
        self.save_state();
    }

    /// Latches `sent_prompt_at` for `for_sent` `done_after` entries once the sent prompt lands in
    /// the harness record, tracks mid-turn prompt waits so answering them keeps the session armed,
    /// and drops stale `done_after_kept` notes once a session has moved on.
    pub(super) fn reconcile_done_after(&mut self, board: &Board) {
        if self.seen.done_after.is_empty() && self.seen.done_after_kept.is_empty() {
            return;
        }
        let mut changed = false;
        let to_latch: Vec<(String, i64)> = self
            .seen
            .done_after
            .iter()
            .filter(|(_, e)| e.for_sent && e.sent_prompt_at.is_none())
            .filter_map(|(k, e)| {
                let (_, s) = board.session(k)?;
                (s.last_prompt_at > e.prompt_at).then(|| (k.clone(), s.last_prompt_at))
            })
            .collect();
        for (k, prompt_at) in to_latch {
            changed |= self.seen.latch_done_after_prompt(&k, prompt_at);
        }
        let prompt_waits: Vec<(String, bool, i64)> = self
            .seen
            .done_after
            .keys()
            .filter_map(|k| {
                let (_, s) = board.session(k)?;
                let waits = s.waits_at_a_prompt();
                let resumed = s.input_at.unwrap_or(0).max(s.status_since.unwrap_or(0)).max(s.turn_ended.map_or(0, |t| t + 1));
                Some((k.clone(), waits, resumed))
            })
            .collect();
        for (k, waits, resumed) in prompt_waits {
            changed |= self.seen.note_done_after_prompt_wait(&k, waits, resumed);
        }
        let stale_kept: Vec<String> = self
            .seen
            .done_after_kept
            .iter()
            .filter_map(|(k, kept)| {
                let (_, s) = board.session(k)?;
                let moved = s.archived || s.last_prompt_at > kept.at || (s.status == Status::Working && s.status_since.is_some_and(|st| st > kept.at));
                moved.then(|| k.clone())
            })
            .collect();
        for k in stale_kept {
            changed |= self.seen.set_done_after_kept(&k, None);
        }
        if changed {
            self.save_state();
        }
    }

    /// Atomically installs any updated `board`, `archived`, and `done_after` into `self.published`.
    pub(super) fn swap_published(
        &self,
        board: Option<Arc<Board>>,
        archived: Option<Arc<crate::archived::ArchivedIndex>>,
        done_after: Option<Arc<HashMap<String, crate::state::DoneAfterEntry>>>,
    ) {
        let mut slot = self.published.write().unwrap_or_else(|e| e.into_inner());
        if let Some(board) = board {
            slot.board = board;
        }
        if let Some(archived) = archived {
            slot.archived = archived;
        }
        if let Some(done_after) = done_after {
            slot.done_after = done_after;
        }
    }

    /// Mirrors `self.seen.done_after` into `self.published` when it differs, so readers on or off
    /// the engine thread always see the current armed map without sending a message to the engine.
    pub(super) fn sync_published_done_after(&self) {
        let same = self.published.read().map(|p| *p.done_after == self.seen.done_after).unwrap_or(false);
        if !same {
            self.swap_published(None, None, Some(Arc::new(self.seen.done_after.clone())));
        }
    }

    /// Forgets the replies suggested for sessions that have moved on since: something was sent to
    /// them since they were read, or a turn of theirs started since they were suggested
    /// (`suggestions::moved_on`), keeping which for `codealong changes` to say. A turn that
    /// started and then ended would hold them again by `board::suggestions_hold` alone, so
    /// they're forgotten as soon as it's seen.
    pub(super) fn forget_stale_suggestions(&self, board: &Board) {
        let store = suggestions::current();
        if store.sessions.is_empty() {
            return;
        }
        let stale: Vec<_> = store.sessions.iter().filter_map(|(key, g)| board.session(key).and_then(|(_, s)| suggestions::moved_on(s, g)).map(|moved| (key.clone(), g.at, moved))).collect();
        if stale.is_empty() {
            return;
        }
        if let Err(e) = suggestions::forget(&stale) {
            eprintln!("Couldn't forget the replies suggested for sessions that moved on: {e:#}");
        }
    }

    /// Puts sessions ahead of the rest (`Msg::Raise`), as `by` says what for: moved to the top,
    /// having paged you, on urgent work, or Loud; or with `raised` false, takes that back. An agent's
    /// move or mark either way is turned down, before any is made, where `board::raise_refused` or
    /// `board::urgent_refused` says; a page is one you allowed (paging.rs), which nothing here turns
    /// down. A move of yours wakes a snooze, and nothing else does. One made Loud is quiet no more.
    /// True when anything changed.
    pub(super) fn on_raise(&mut self, keys: &[String], raised: bool, by: Raised, now: i64) -> Result<bool, String> {
        let urgent = by.kind == RaisedAs::Urgent;
        if by.agent && by.kind != RaisedAs::Paged {
            let p = self.published.read().map_err(|_| "Codealong couldn't read its board.".to_string())?;
            for k in keys {
                let Some((_, s)) = p.board.session(k) else { return Err("Codealong doesn't list that session.".to_string()) };
                let had = self.seen.raises_of(k);
                let refused = if urgent { board::urgent_refused(s, &had, raised, now) } else { board::raise_refused(s, &had, raised) };
                if let Some(why) = refused {
                    return Err(why);
                }
            }
        }
        if !raised {
            return Ok(keys.iter().fold(false, |changed, k| self.seen.unraise(k, &by, now) | changed));
        }
        for k in keys {
            if !by.agent && !by.kind.lasts() {
                self.seen.wake(k, now);
                if let Some(id) = self.bot_id_of(k) {
                    self.seen.wake(&crate::bots::stand_in_key(&id), now);
                }
            }
            if by.kind == RaisedAs::Loud {
                self.seen.set_quiet(k, false);
            }
            // A page is told apart from a later one by when it went (`Msg::PageWent`).
            self.seen.raise(k, Raised { at: if by.kind == RaisedAs::Paged { by.at } else { now }, ..by.clone() });
        }
        Ok(!keys.is_empty())
    }

    /// Forgets what had sessions ahead of the rest where that's over, for good: urgent work that's
    /// finished or lapsed (`board::urgency_over`), which isn't urgent again with the next thing its
    /// session is asked, and a page you answered since the last board (`board::page_answered`).
    /// True when any was still shown, for the board to be composed again without it.
    pub(super) fn end_raises(&mut self, board: &Board) -> bool {
        if self.seen.raised.is_empty() {
            return false;
        }
        let now = now_ms();
        let was = self.published.read().map(|p| Arc::clone(&p.board)).unwrap_or_default();
        let over = |r: &crate::state::Raise| {
            let Some((_, s)) = board.session(&r.key) else { return false };
            match r.raised.kind {
                RaisedAs::Urgent => board::urgency_over(s, r, now),
                RaisedAs::Paged => was.session(&r.key).is_some_and(|(_, w)| board::page_answered(w, s)),
                RaisedAs::Move | RaisedAs::Loud => false,
            }
        };
        let shown = self.seen.raised.iter().any(|r| r.lowered.is_none() && over(r));
        let had = self.seen.raised.len();
        self.seen.raised.retain(|r| !over(r));
        if self.seen.raised.len() != had {
            self.save_state();
        }
        shown
    }

    /// Puts labels on sessions and takes others off, making a label of each name to put on that's
    /// none yet. True when that changed the labels or what a session wears.
    pub(super) fn on_label(&mut self, keys: &[String], add: &[String], remove: &[String]) -> std::result::Result<bool, String> {
        let mut made = false;
        let add = if add.is_empty() {
            Vec::new()
        } else {
            // Under the lock the command takes too, against the file as it is now, as a todo's
            // change is (`change_todos`).
            let lanes = self.lane_index();
            let _lock = self.lock_todos()?;
            self.reload_todos();
            if self.todos_unreadable {
                return Err(self.trouble(Trouble::Todos).cloned().unwrap_or_default());
            }
            let (labels, ids) = todos::named(&self.todos.labels, add, now_ms());
            if labels != self.todos.labels {
                made = self.todos.apply(TodoOp::Labels { labels }, &lanes, now_ms()).map_err(|e| format!("{e:#}"))?;
                self.save_todos();
            }
            ids
        };
        let remove = todos::named_ids(&self.todos.labels, remove);
        Ok(keys.iter().fold(made, |changed, k| self.seen.label(k, &add, &remove) | changed))
    }

    /// state.json, read again. One that doesn't read is left alone: the engine goes on with what
    /// it has in memory, a first run's state at launch, and says so (`notices`).
    pub(super) fn load_state(&mut self) {
        let read = self.read_or_warn(Trouble::State, SeenState::load());
        self.state_unreadable = read.is_none();
        match read {
            Some(state) => self.seen = state,
            None => {
                if self.seen.first_run == 0 {
                    self.seen = SeenState::fresh();
                }
                if let Some(why) = self.troubles.get_mut(&Trouble::State) {
                    why.push_str(" What you pin, archive, snooze and mark seen meanwhile lasts only until Codealong quits.");
                }
            }
        }
        self.sync_published_done_after();
    }

    pub(super) fn save_state(&mut self) {
        // A file that didn't read is left for you to fix, not replaced with what's in memory.
        if self.state_unreadable {
            return;
        }
        let warning = self.seen.save().err().map(|e| format!("Couldn't save state.json: {e:#}"));
        if warning.as_ref() != self.trouble(Trouble::State) {
            self.set_trouble(Trouble::State, warning);
            self.mark_dirty("state.json trouble");
        }
    }
}

#[cfg(test)]
mod tests {
    /// state.json holds what you pinned, archived, snoozed and saw. One that doesn't read, as
    /// when an older build meets a newer one's shape, is never written over: the engine runs on a
    /// first run's state in memory, says so, and takes the file up again once it reads. A save
    /// that fails is said too. Runs in a copy of this test binary with a home of its own, as a
    /// scan reads and writes there.
    #[test]
    #[cfg(unix)]
    fn a_state_file_that_does_not_read_is_never_written_over() {
        use super::*;
        use std::os::unix::fs::PermissionsExt;

        let Some(own) = std::env::var_os("CODEALONG_TEST_HOME") else {
            let home = std::env::temp_dir().join(format!("codealong-state-scan-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&home);
            std::fs::create_dir_all(&home).unwrap();
            let run = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["engine::seen::tests::a_state_file_that_does_not_read_is_never_written_over", "--exact", "--nocapture"])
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

        // No accounts and nothing to scan, so the scan stays in this home.
        config::write(&Config { scan: vec![], ..Config::default() }).unwrap();
        let path = crate::state::path();
        let said = |e: &Engine| e.notices().into_iter().find(|n| n.key == "state").map(|n| n.text);
        let engine = || {
            let (tx, _rx) = channel();
            Engine::new(Box::new(|_| {}), tx, Arc::default())
        };

        // A snooze as a later build might write it.
        let newer = r#"{"firstRun":5,"pinned":["claude:claude:a"],"snoozed":[{"key":"claude:claude:a","at":1,"until":"tomorrow"}]}"#;
        std::fs::write(&path, newer).unwrap();
        let mut e = engine();
        e.full_scan();
        assert!(said(&e).is_some_and(|t| t.starts_with("state.json doesn't read as what you've seen, pinned and snoozed")), "{:?}", said(&e));
        assert!(e.compose().notices.iter().any(|n| n.key == "state" && n.title == "state.json has a problem"));
        assert!(e.seen.first_run > 5 && e.seen.pinned.is_empty(), "a first run's state, in memory");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), newer, "the scan's own save left it alone");
        // What's done meanwhile stays in memory.
        e.seen.set_pinned(vec!["codex:codex:b".into()]);
        e.save_state();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), newer);
        assert_eq!(e.seen.pinned, ["codex:codex:b"]);

        // Fixed by hand: the file is the state again, and is saved to from then on.
        std::fs::write(&path, r#"{"firstRun":5,"pinned":["claude:claude:a"]}"#).unwrap();
        e.apply_fs(vec![path.clone()]);
        assert_eq!(said(&e), None);
        assert_eq!((e.seen.first_run, e.seen.pinned.clone()), (5, vec!["claude:claude:a".to_string()]));
        e.seen.set_pinned_prs(vec!["o/r#12".into()]);
        e.save_state();
        let kept = std::fs::read_to_string(&path).unwrap();
        assert!(kept.contains("claude:claude:a") && kept.contains("o/r#12"), "{kept}");

        // A save that can't land is said, until one does.
        let dir = config::support_dir();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
        e.seen.set_pinned_prs(vec![]);
        e.save_state();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(said(&e).is_some_and(|t| t.starts_with("Couldn't save state.json: Couldn't write ")), "{:?}", said(&e));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), kept);
        e.save_state();
        assert_eq!(said(&e), None);
        assert!(!std::fs::read_to_string(&path).unwrap().contains("o/r#12"));

        // Deleted while it didn't read: what's in memory is the state from then on.
        std::fs::write(&path, "{").unwrap();
        let mut e = engine();
        e.load_config();
        e.load_state();
        assert!(said(&e).is_some());
        e.seen.set_pinned(vec!["codex:codex:c".into()]);
        e.save_state();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{");
        std::fs::remove_file(&path).unwrap();
        e.apply_fs(vec![path.clone()]);
        assert_eq!(said(&e), None);
        assert!(std::fs::read_to_string(&path).unwrap().contains("codex:codex:c"));
        std::fs::write(home().join("ran"), "").unwrap();
    }

    /// A snooze a turn of the session's own called back (`board::snooze_called_back`) is taken
    /// away for good: once you've answered, the session back at work isn't snoozed again.
    #[test]
    fn a_called_back_snooze_is_taken_away() {
        use super::*;

        let Some(own) = std::env::var_os("CODEALONG_TEST_HOME") else {
            let home = std::env::temp_dir().join(format!("codealong-called-back-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&home);
            std::fs::create_dir_all(&home).unwrap();
            let run = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["engine::seen::tests::a_called_back_snooze_is_taken_away", "--exact", "--nocapture"])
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

        config::write(&Config { scan: vec![], ..Config::default() }).unwrap();
        let (tx, _rx) = channel();
        let mut e = Engine::new(Box::new(|_| {}), tx, Arc::default());
        e.load_config();
        const MIN: i64 = 60_000;
        let now = now_ms();
        let key = "claude:claude:a";
        e.seen.snooze(key, now - 10 * MIN, now + 60 * MIN);
        // A scheduled wakeup five minutes ago, its turn ended a minute ago.
        let after_wakeup = |status| Session { status, status_since: Some(now - MIN), input_at: Some(now - 5 * MIN), ..crate::fixtures::session(key) };
        let on_board = |s| Board { lanes: vec![crate::fixtures::lane("/a", vec![s])], ..Board::default() };
        e.wake_called_back(&on_board(after_wakeup(Status::Unread)));
        assert!(e.seen.snooze_of(key).is_some(), "a report keeps it");
        e.wake_called_back(&on_board(after_wakeup(Status::Needs)));
        assert!(e.seen.snooze_of(key).is_none(), "a question takes it away");
        let mut answered = after_wakeup(Status::Working);
        board::apply_snooze(&mut answered, e.seen.snooze_of(key), 0, now);
        assert_eq!(answered.snoozed_until, None, "answered, it isn't snoozed again");
        std::fs::write(home().join("ran"), "").unwrap();
    }

    /// A label put on a session by a name that's none yet is made, with the todos' labels, and one
    /// taken off by its name comes off.
    #[test]
    fn a_session_made_loud_is_quiet_no_more_until_you_say_so() {
        use super::*;
        let (tx, _rx) = channel();
        let mut e = Engine::new(Box::new(|_| {}), tx, Arc::default());
        let key = "claude:claude:a".to_string();
        let keys = std::slice::from_ref(&key);
        let loud = Raised { kind: RaisedAs::Loud, ..Default::default() };
        let now = |e: &Engine| e.with_snoozes(vec![Session { status: Status::Unread, ..crate::fixtures::session(&key) }], &Default::default(), &Default::default(), now_ms()).remove(0);
        e.seen.set_quiet(&key, true);
        assert_eq!(now(&e).status, Status::Idle);
        assert_eq!(e.on_raise(keys, true, loud.clone(), now_ms()), Ok(true));
        assert!(!e.seen.is_quiet(&key));
        // The schedule that keeps it going quiets it again as it runs.
        e.seen.set_quiet(&key, true);
        let s = now(&e);
        assert!(s.is_loud() && !s.quiet && s.status == Status::Unread);
        assert_eq!(e.on_raise(keys, false, loud, now_ms()), Ok(true));
        let s = now(&e);
        assert!(!s.is_loud() && s.quiet && s.status == Status::Idle && s.raised.is_none());
    }

    /// How much you hear of a bot is the bot's, whichever session it keeps going and whatever that was
    /// before it was the bot's. Its turns that say nothing to you are quiet all the same (voice.rs).
    #[test]
    fn a_bots_session_is_as_loud_as_its_bot() {
        use super::*;
        let (tx, _rx) = channel();
        let mut e = Engine::new(Box::new(|_| {}), tx, Arc::default());
        let key = "claude:claude:a".to_string();
        let shown = |e: &Engine, heard: crate::bots::Heard, current: bool| {
            let bot = Some(crate::model::SessionBot { id: "b-1".into(), current, heard, ..Default::default() });
            let s = e.with_snoozes(vec![Session { status: Status::Unread, bot, ..crate::fixtures::session(&key) }], &Default::default(), &Default::default(), now_ms()).remove(0);
            (s.status, s.is_loud(), s.raised.is_some())
        };
        use crate::bots::Heard;
        // Its turn said something to you, with nothing marked or kept of any session, and then with
        // its session made Loud by itself.
        for marked in [false, true] {
            if marked {
                assert_eq!(e.on_raise(std::slice::from_ref(&key), true, Raised { kind: RaisedAs::Loud, ..Default::default() }, now_ms()), Ok(true));
            }
            assert_eq!(shown(&e, Heard::Normal, true), (Status::Unread, false, false), "{marked}");
            assert_eq!(shown(&e, Heard::Loud, true), (Status::Unread, true, true), "{marked}");
            assert_eq!(shown(&e, Heard::Quiet, true), (Status::Idle, false, false), "{marked}");
            assert_eq!(shown(&e, Heard::Loud, false), (Status::Unread, false, false), "one it had before, {marked}");
        }
        // Or nothing.
        e.seen.set_quiet(&key, true);
        assert_eq!(shown(&e, Heard::Loud, true), (Status::Idle, true, true));
    }

    #[test]
    fn a_session_is_labelled_by_name_and_a_new_name_made_a_label() {
        use super::*;

        let Some(own) = std::env::var_os("CODEALONG_TEST_HOME") else {
            let home = std::env::temp_dir().join(format!("codealong-session-labels-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&home);
            std::fs::create_dir_all(&home).unwrap();
            let run = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["engine::seen::tests::a_session_is_labelled_by_name_and_a_new_name_made_a_label", "--exact", "--nocapture"])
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

        config::write(&Config { scan: vec![], ..Config::default() }).unwrap();
        let (tx, _rx) = channel();
        let mut e = Engine::new(Box::new(|_| {}), tx, Arc::default());
        e.load_config();
        e.load_todos();
        e.change_todos(TodoOp::Labels { labels: vec![todos::Label { id: "l1".into(), name: "Bug".into(), color: "red".into() }] }, None).unwrap();
        let key = "claude:claude:a".to_string();
        assert_eq!(e.on_label(std::slice::from_ref(&key), &["bug".into(), "Release".into()], &[]), Ok(true));
        let release = e.todos.labels.iter().find(|l| l.name == "Release").expect("made").id.clone();
        assert_eq!(e.seen.labels_of(&key), ["l1".to_string(), release.clone()].as_slice());
        assert!(std::fs::read_to_string(todos::path()).unwrap().contains("Release"), "kept with the todos' labels");
        assert_eq!(e.on_label(std::slice::from_ref(&key), &["Bug".into()], &[]), Ok(false), "nothing new");
        assert_eq!(e.on_label(std::slice::from_ref(&key), &[], &["BUG".into()]), Ok(true));
        assert_eq!(e.seen.labels_of(&key), [release].as_slice());
        let s = e.with_snoozes(vec![crate::fixtures::session(&key)], &Default::default(), &Default::default(), now_ms());
        assert_eq!(s[0].labels.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["Release"]);
        std::fs::write(home().join("ran"), "").unwrap();
    }

    /// Snoozing a bot's current session keeps the snooze on `bot:<id>` so it carries over across
    /// same-session schedule wakes and session rotations, ends when `load_bot_asks` reads a new
    /// `Kind::You` entry from `conversation.jsonl`, forgets it via `wake_called_back` when a new
    /// bot ask arrives, stays seen after expiry across later rotations, and wakes when moved to
    /// the top.
    #[test]
    fn a_bots_snooze_lives_on_the_bot_across_session_rotations() {
        use super::*;

        let Some(own) = std::env::var_os("CODEALONG_TEST_HOME") else {
            let home = std::env::temp_dir().join(format!("codealong-bot-snooze-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&home);
            std::fs::create_dir_all(&home).unwrap();
            let run = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["engine::seen::tests::a_bots_snooze_lives_on_the_bot_across_session_rotations", "--exact", "--nocapture"])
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

        config::write(&Config { scan: vec![], ..Config::default() }).unwrap();
        const MIN: i64 = 60_000;
        let now = now_ms();
        let (tx, _rx) = channel();
        let mut e = Engine::new(Box::new(|_| {}), tx, Arc::default());
        e.load_config();
        e.bots.bots.push(crate::bots::Bot { id: "b-spot".into(), slug: "spotbot".into(), name: "Spotbot".into(), ..Default::default() });
        e.schedule_runs.of.insert("b-spot".into(), crate::schedules::Track { thread: Some("claude:claude:s1".into()), n: 1, ..Default::default() });
        // A legacy session-key snooze is replaced cleanly when snoozing through on_snooze.
        e.seen.snooze("claude:claude:s1", now - 20 * MIN, now + 10 * MIN);
        e.on_snooze(vec!["claude:claude:s1".into()], Some(now + 60 * MIN), None, now);
        assert!(e.seen.snooze_of("claude:claude:s1").is_none());
        assert_eq!(e.seen.snooze_of("bot:b-spot").map(|z| z.until), Some(now + 60 * MIN));

        let bot_meta = |n: u32, asked_at: Option<i64>| Some(crate::model::SessionBot { id: "b-spot".into(), slug: "spotbot".into(), name: "Spotbot".into(), n, current: true, asked_at, ..Default::default() });

        // A schedule you own waking the existing session (s1) advances last_prompt_at > z.at
        // without adding Kind::You; the snooze must hold.
        let s1_woken = Session {
            status: Status::Needs,
            status_since: Some(now - 30 * MIN),
            started_at: Some(now - 60 * MIN),
            last_prompt_at: now + MIN,
            bot: bot_meta(1, Some(now - 30 * MIN)),
            ..crate::fixtures::session("claude:claude:s1")
        };
        let shown1 = e.with_snoozes(vec![s1_woken], &Default::default(), &Default::default(), now + 2 * MIN).remove(0);
        assert_eq!(shown1.snoozed_until, Some(now + 60 * MIN));

        // Rotating to s2 keeps the bot snoozed even though s2's standing prompt sets last_prompt_at > z.at.
        e.schedule_runs.of.get_mut("b-spot").unwrap().thread = Some("claude:claude:s2".into());
        let s2 = Session {
            status: Status::Needs,
            status_since: Some(now - 30 * MIN),
            started_at: Some(now + MIN),
            last_prompt_at: now + MIN,
            bot: bot_meta(2, Some(now - 30 * MIN)),
            ..crate::fixtures::session("claude:claude:s2")
        };
        let shown2 = e.with_snoozes(vec![s2.clone()], &Default::default(), &Default::default(), now + 2 * MIN).remove(0);
        assert_eq!(shown2.snoozed_until, Some(now + 60 * MIN));

        // Writing to the bot records Kind::You in conversation.jsonl; load_bot_asks picks it up
        // into bot_wrote and ends the snooze.
        let support = config::support_dir();
        crate::bots::voice::heard_in(&support, "b-spot", "claude:claude:s2", 2, "Check this now", now + 3 * MIN).unwrap();
        assert!(e.load_bot_asks(), "new Kind::You marks conversation changed");
        assert!(!e.load_bot_asks(), "unchanged conversation reports false");
        assert_eq!(e.bot_wrote.get("b-spot").map(|w| w.at), Some(now + 3 * MIN));
        let after_msg = e.with_snoozes(vec![s2.clone()], &Default::default(), &Default::default(), now + 4 * MIN).remove(0);
        assert_eq!(after_msg.snoozed_until, None);

        // A brand-new ask posted after snooze calls it back and wake_called_back forgets `bot:b-spot`.
        e.seen.snooze("bot:b-spot", now - 5 * MIN, now + 60 * MIN);
        let asked = Session { bot: bot_meta(2, Some(now - 2 * MIN)), ..s2 };
        let b = Board { lanes: vec![crate::fixtures::lane("/r", vec![asked])], ..Board::default() };
        e.wake_called_back(&b);
        assert!(e.seen.snooze_of("bot:b-spot").is_none());

        // After an expired snooze is marked seen on the bot's session, a later session rotation stays Idle.
        e.bot_wrote.clear();
        e.seen.snooze("bot:b-spot", now - 20 * MIN, now - 10 * MIN);
        e.on_mark_seen(vec!["claude:claude:s2".into()], None, now - 5 * MIN);
        let s3 = Session {
            status: Status::Idle,
            started_at: Some(now - 2 * MIN),
            last_prompt_at: now - 2 * MIN,
            bot: bot_meta(3, None),
            ..crate::fixtures::session("claude:claude:s3")
        };
        let shown3 = e.with_snoozes(vec![s3], &Default::default(), &Default::default(), now).remove(0);
        assert_eq!(shown3.status, Status::Idle);

        // Moving the bot's current session to the top wakes its `bot:<id>` snooze too.
        e.schedule_runs.of.get_mut("b-spot").unwrap().thread = Some("claude:claude:s3".into());
        e.on_snooze(vec!["claude:claude:s3".into()], Some(now + 60 * MIN), None, now);
        assert_eq!(e.seen.snooze_of("bot:b-spot").map(|z| z.until), Some(now + 60 * MIN));
        assert_eq!(e.on_raise(&["claude:claude:s3".into()], true, Raised { kind: RaisedAs::Move, at: now + MIN, ..Default::default() }, now + MIN), Ok(true));
        assert_eq!(e.seen.snooze_of("bot:b-spot").map(|z| z.until), Some(now + MIN));
        std::fs::write(home().join("ran"), "").unwrap();
    }
}
