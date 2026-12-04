//! Unified session handover when a session moves to another account, harness, or worktree
//! (`Msg::HandOver` for synchronous moves and `finish_pending_handover` for async-ID handoffs).
//!
//! Every session-keyed store is transferred in one place so a move never strands state on the
//! archived source: todos (links + primary), `SeenState` (pin slot order, labels, quiet, own,
//! talking, active snooze, archive), side conversations (`sides.json`), Kanban/Canvas cards
//! (`boards.json`), held outbox messages (`held-messages.json`, fenced against permission
//! escalation), Codealong terminals (`terminals.rs`), and schedules (`schedules/runner.rs`).

use super::*;

/// Permission-escalation verdict for moving a session `from -> copy`, used to fence pre-move
/// untrusted agent messages (`By::Agent`) in the outbox.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Escalation {
    /// Confirmed safe: either `from` already skipped permissions or `copy` is confirmed not to.
    Safe,
    /// Confirmed escalation from non-bypass to bypass (or unknown custom ACP launcher).
    Escalates,
    /// Destination's permission mode is not yet known (e.g. `copy` not on the board and launch
    /// config unavailable): defer forwarding untrusted agent mail until it can be established.
    Unknown,
}

impl Escalation {
    pub(crate) fn to_option(self) -> Option<bool> {
        match self {
            Escalation::Safe => Some(false),
            Escalation::Escalates => Some(true),
            Escalation::Unknown => None,
        }
    }

    pub(crate) fn from_option(v: Option<bool>) -> Self {
        match v {
            Some(false) => Escalation::Safe,
            Some(true) => Escalation::Escalates,
            None => Escalation::Unknown,
        }
    }
}

fn session_effective_skips(cfg: &Config, s: &Session) -> Option<bool> {
    let adapter = harness::adapter(s.harness);
    if let Some(acct) = cfg.accounts.iter().find(|a| a.name == s.account) {
        adapter.effective_skips_permissions(&harness::Ctx { account: acct }, s)
    } else {
        // Account removed from `config.toml`: never synthesize a relative/empty home path that
        // could walk the server's working directory; use only session-local evidence.
        adapter.effective_skips_permissions_without_account(s)
    }
}

/// Effective bypass classification of the departing `from` session at handover time, persisted on
/// the move leg so a later move-back to `from` with different permissions cannot invalidate
/// deferred hop classification.
pub(crate) fn source_effective_skips(
    cfg: &Config,
    board: &Board,
    archived: &crate::archived::ArchivedIndex,
    from: &str,
) -> Option<bool> {
    board
        .session(from)
        .or_else(|| archived.get(from))
        .and_then(|(_, s)| session_effective_skips(cfg, s))
}

/// Evaluates whether moving `from -> copy` escalates permissions using each harness's effective
/// permission classification (`Adapter::effective_skips_permissions`) from the published `board`,
/// `archived` sessions, and `cfg`.
pub(crate) fn escalates_permissions(
    cfg: &Config,
    board: &Board,
    archived: &crate::archived::ArchivedIndex,
    from: &str,
    copy: &str,
) -> Escalation {
    escalates_permissions_with_source(cfg, board, archived, from, None, copy)
}

/// Like `escalates_permissions`, preferring a durably captured departure `from_skips_override`
/// over `from`'s current board mode when present (so a later visit to `from` with bypass
/// permissions cannot retroactively clear an earlier departure).
pub(crate) fn escalates_permissions_with_source(
    cfg: &Config,
    board: &Board,
    archived: &crate::archived::ArchivedIndex,
    from: &str,
    from_skips_override: Option<bool>,
    copy: &str,
) -> Escalation {
    let from_skips = from_skips_override.or_else(|| source_effective_skips(cfg, board, archived, from));
    if from_skips == Some(true) {
        return Escalation::Safe;
    }

    let copy_session = board.session(copy);
    let copy_acct_name = copy_session.map(|(_, s)| s.account.as_str()).or_else(|| copy.split(':').nth(1));
    let copy_acct = copy_acct_name.and_then(|name| cfg.accounts.iter().find(|a| a.name == name));

    let copy_skips: Option<bool> = if let Some((_, s)) = copy_session {
        let custom_acp = s.hosted && copy_acct.is_some_and(|acct| acct.acp.as_deref().is_some_and(|c| !c.trim().is_empty()));
        if custom_acp {
            Some(true)
        } else if let Some(verdict) = session_effective_skips(cfg, s) {
            Some(verdict)
        } else if s.mode.is_some() {
            // Unrecognized `ModeKind::Other`, Codex `Plan` without rollout evidence, or
            // `expected: true`: never guess `Safe`.
            None
        } else if let Some(acct) = copy_acct {
            let place = if s.hosted { crate::start::Place::Codealong } else { crate::start::Place::Terminal };
            if s.cwd.is_empty() {
                None
            } else {
                harness::of(acct).map(|a| a.starts_skipping_permissions(acct, std::path::Path::new(&s.cwd), place))
            }
        } else {
            None
        }
    } else if let Some(dst_acct) = copy_acct {
        // Destination is not yet published on the board, so its actual worktree folder and
        // worktree-level overrides aren't known. Only report `Escalates` for a custom ACP launcher
        // or an unconditional CLI launcher flag (`unconditionally_skips_permissions`) — never read
        // relative config files against server CWD or overridable account defaults.
        let place = if crate::acp::hosts(copy) { crate::start::Place::Codealong } else { crate::start::Place::Terminal };
        if (place == crate::start::Place::Codealong && dst_acct.acp.as_deref().is_some_and(|c| !c.trim().is_empty()))
            || harness::of(dst_acct).is_some_and(|a| a.unconditionally_skips_permissions(dst_acct, place))
        {
            Some(true)
        } else {
            None
        }
    } else {
        None
    };

    match copy_skips {
        Some(false) => Escalation::Safe,
        Some(true) => Escalation::Escalates,
        None => Escalation::Unknown,
    }
}

/// Retry backoff between handover recovery attempts when an ownership store write fails.
const HANDOVER_RETRY_BACKOFF: Duration = Duration::from_secs(5);
/// Retry backoff between attempts to flush `origins::UNPERSISTED_MOVES` to disk.
const UNPERSISTED_FLUSH_BACKOFF: Duration = Duration::from_secs(2);

/// Tracks per-leg retry backoff, in-flight native archive workers (so one `Transferring` leg never
/// spawns duplicate archive workers across consecutive publishes), and `UNPERSISTED_MOVES` flush
/// pacing on a testable clock.
#[derive(Default)]
pub(super) struct HandoverTracker {
    retry_after: HashMap<u64, Instant>,
    archiving: HashSet<u64>,
    next_unpersisted_flush: Option<Instant>,
}

impl HandoverTracker {
    pub(super) fn should_retry(&self, leg_id: u64, now: Instant) -> bool {
        self.retry_after.get(&leg_id).is_none_or(|&at| now >= at)
    }

    pub(super) fn note_pending(&mut self, leg_id: u64, now: Instant) {
        if leg_id != 0 {
            self.retry_after.insert(leg_id, now + HANDOVER_RETRY_BACKOFF);
        }
    }

    pub(super) fn note_completed(&mut self, leg_id: u64) {
        self.retry_after.remove(&leg_id);
        self.archiving.remove(&leg_id);
    }

    pub(super) fn record_outcome(&mut self, leg_id: u64, completed: bool, now: Instant) {
        if completed {
            self.note_completed(leg_id);
        } else {
            self.note_pending(leg_id, now);
        }
    }

    /// Marks `leg_id` as having an active native-archive worker; returns `false` if one is already
    /// in flight so repeated publishes never spawn duplicate workers.
    pub(super) fn try_start_archive(&mut self, leg_id: u64) -> bool {
        leg_id != 0 && self.archiving.insert(leg_id)
    }

    pub(super) fn finish_archive(&mut self, leg_id: u64) {
        self.archiving.remove(&leg_id);
        // Allow immediate completion pass once native archive settles.
        self.retry_after.remove(&leg_id);
    }

    pub(super) fn should_flush_unpersisted(&self, now: Instant) -> bool {
        self.next_unpersisted_flush.is_none_or(|at| now >= at)
    }

    pub(super) fn note_flush_attempt(&mut self, now: Instant, succeeded: bool) {
        self.next_unpersisted_flush = if succeeded { None } else { Some(now + UNPERSISTED_FLUSH_BACKOFF) };
    }
}

impl Engine {
    /// Transfers all in-engine state (todos, `SeenState`, archive) from `from` to `copy`. Pure
    /// with respect to global file stores so unit tests can verify handover without touching disk.
    pub(super) fn hand_over_engine_state(&mut self, lanes: &todos::LaneIndex, from: &str, copy: &str, was_pinned: bool, only_here: bool, now: i64) -> (bool, bool) {
        let mut todos_changed = false;
        let matching: Vec<(String, bool)> = self
            .todos
            .todos
            .iter()
            .filter(|t| t.sessions.iter().any(|s| s == from))
            .map(|t| (t.id.clone(), t.primary.as_ref().is_some_and(|p| p.session == from)))
            .collect();
        for (id, is_primary) in matching {
            let op = if is_primary {
                todos::TodoOp::Primary { id, session: Some(copy.to_string()) }
            } else {
                todos::TodoOp::Link { id, worktree: None, session: Some(copy.to_string()), linked: true }
            };
            if self.todos.apply(op, lanes, now).unwrap_or(false) {
                todos_changed = true;
            }
        }
        let _ = self.seen.hand_over(from, copy, was_pinned, now);
        self.seen.set_archived(from, true, now, only_here);
        // Close the old session's ACP worker when idle (or as soon as its turn ends), matching
        // `Handle::set_archived`, so a synchronously moved hosted session doesn't stay live.
        crate::acp::close_when_idle(from);
        (todos_changed, true)
    }

    /// Single authoritative handover for both synchronous moves (`Handle::hand_over`) and async /
    /// recovered moves (`finish_pending_handover`): moves every session-keyed store from `from`
    /// to `copy`, records or updates the move leg (`existing_leg_id` in place on replay), and
    /// transitions the leg to `MovePhase::Committed` only once EVERY ownership store (`todos`,
    /// `state`, `side`, `boards`, `schedules`) has persisted cleanly and `needs_archive` is false.
    /// Returns `(leg_id, completed)`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn hand_over_session(
        &mut self,
        board: &Board,
        lanes: &todos::LaneIndex,
        existing_leg_id: Option<u64>,
        from: &str,
        copy: &str,
        was_pinned: bool,
        only_here: bool,
        needs_archive: bool,
    ) -> (Option<u64>, bool) {
        if from.is_empty() || copy.is_empty() || from == copy {
            return (existing_leg_id, true);
        }
        let now = now_ms();
        let seen_through = board.session(from).map(|(_, s)| s.last_activity);
        let archived = self.published.read().unwrap_or_else(|e| e.into_inner()).archived.clone();
        let from_skips = source_effective_skips(&self.cfg, board, &archived, from);
        let escalation = escalates_permissions_with_source(&self.cfg, board, &archived, from, from_skips, copy);
        let leg_id = crate::origins::begin_handover_commit(
            existing_leg_id,
            from,
            copy,
            seen_through,
            escalation.to_option(),
            from_skips,
            was_pinned,
            only_here,
            needs_archive,
        );
        let (todos_changed, state_changed) = self.hand_over_engine_state(lanes, from, copy, was_pinned, only_here, now);
        // Retry saves whenever the transfer changed state OR an earlier save failed (`Trouble::Todos`
        // / `Trouble::State`), because on replay the in-memory transfer already ran (`changed == false`).
        if todos_changed || self.trouble(Trouble::Todos).is_some() {
            self.save_todos();
        }
        if state_changed || self.trouble(Trouble::State).is_some() {
            self.save_state();
        }
        // Terminals must follow before any close of `from`.
        crate::terminals::follow(from, copy);
        let side_ok = crate::side::follow(from, copy).is_ok();
        let boards_ok = crate::boards::follow(from, copy).is_ok();
        crate::outbox::reconcile_moves();
        let schedules_ok = match crate::schedules::runner::copy_takes_place(board, from, copy) {
            Ok(()) => true,
            Err(e) => {
                eprintln!("Moved {from}, but couldn't send its schedules' runs to {copy}: {e:#}");
                false
            }
        };
        let todos_ok = !self.todos_unreadable && self.trouble(Trouble::Todos).is_none();
        let state_ok = !self.state_unreadable && self.trouble(Trouble::State).is_none();
        let completed = todos_ok && state_ok && side_ok && boards_ok && schedules_ok && !needs_archive;
        if completed {
            crate::origins::complete_handover(from, copy, leg_id);
        }

        // Refresh archive cache on the source harness if it tracks archives natively.
        let look = Self::look(&self.seen, &self.processes);
        if let Some(h) = from.split(':').next().and_then(harness::named).map(|a| a.harness()) {
            for r in self.readers.iter_mut().filter(|r| r.harness() == h) {
                r.archives_changed(&harness::accounts_of(&self.cfg, r.harness()), &look);
            }
        }
        (leg_id, completed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ModeKind, SessionMode};

    #[test]
    fn hand_over_engine_state_transfers_todos_and_all_seen_marks_and_archives_source() {
        let (tx, _rx) = channel();
        let mut engine = Engine::new(Box::new(|_| {}), tx, Arc::default());
        let from = "claude:claude2:old";
        let copy = "claude:claude:new";
        let now = 1_800_000_000_000;

        // Populate every per-session mark on `from` plus a todo owned by `from`.
        engine.seen.set_pinned(vec!["claude:claude:first".into(), from.into(), "claude:claude:last".into()]);
        engine.seen.label(from, &["l-release".into()], &[]);
        engine.seen.set_quiet(from, true);
        engine.seen.make_own(from);
        engine.seen.set_talking(from, true);
        engine.seen.snooze(from, now - 10_000, now + 60_000);
        let todo: crate::todos::Todo = serde_json::from_value(serde_json::json!({
            "id": "t-1",
            "project": "Northwind",
            "title": "Ship release",
            "sessions": [from],
            "primary": { "session": from, "since": now - 5_000 }
        }))
        .unwrap();
        engine.todos.todos.push(todo);

        let lanes = todos::LaneIndex::of(&[]);
        let (todos_changed, state_changed) = engine.hand_over_engine_state(&lanes, from, copy, false, false, now);
        assert!(todos_changed && state_changed);
        // Pin slot order is preserved in place and `from` is archived.
        assert_eq!(engine.seen.pinned, vec!["claude:claude:first", copy, "claude:claude:last"]);
        assert!(engine.seen.archived_at(from).is_some());
        assert_eq!(engine.seen.labels_of(copy), &["l-release".to_string()]);
        assert!(engine.seen.is_quiet(copy));
        assert!(engine.seen.is_own(copy));
        assert!(engine.seen.is_talking(copy));
        assert!(engine.seen.snoozed.iter().any(|z| z.key == copy && z.until == now + 60_000));
        // Replaying `hand_over_engine_state` (e.g. after a restart before `complete_handover`)
        // must be idempotent without duplicating pins, labels, or todos.
        let (todos_replay, _) = engine.hand_over_engine_state(&lanes, from, copy, false, false, now + 100);
        assert!(!todos_replay);
        assert_eq!(engine.seen.pinned, vec!["claude:claude:first", copy, "claude:claude:last"]);
        assert_eq!(engine.seen.labels_of(copy), &["l-release".to_string()]);
        assert_eq!(engine.todos.todos[0].primary.as_ref().map(|p| p.session.as_str()), Some(copy));

        // Finding 2 (PR #507): Unsaved `Trouble::Todos` or `todos_unreadable` (even with an empty
        // in-memory list where `todos_changed == false`) MUST keep handover incomplete until clear!
        engine.set_trouble(Trouble::Todos, Some("disk full".into()));
        assert!(engine.trouble(Trouble::Todos).is_some());
        let mut unreadable_engine = Engine::new(Box::new(|_| {}), channel().0, Arc::default());
        unreadable_engine.todos_unreadable = true;
        let (empty_changed, _) = unreadable_engine.hand_over_engine_state(&lanes, from, copy, false, false, now + 200);
        assert!(!empty_changed);
        let todos_ok_when_unreadable = !unreadable_engine.todos_unreadable && unreadable_engine.trouble(Trouble::Todos).is_none();
        assert!(!todos_ok_when_unreadable, "unreadable todos.json must never pass handover completion even when todos_changed is false");

        // Finding 4 (PR #507): `HandoverTracker` enforces one-shot archive worker spawning and
        // backoff between retries when another store keeps failing.
        let mut tracker = HandoverTracker::default();
        let t0 = Instant::now();
        assert!(tracker.try_start_archive(42));
        assert!(!tracker.try_start_archive(42), "second publish must not start a second archive worker");
        tracker.note_pending(42, t0);
        assert!(!tracker.should_retry(42, t0 + Duration::from_secs(1)), "must back off before HANDOVER_RETRY_BACKOFF");
        assert!(tracker.should_retry(42, t0 + HANDOVER_RETRY_BACKOFF));
        tracker.finish_archive(42);
        assert!(tracker.should_retry(42, t0 + Duration::from_millis(10)), "finishing archive permits immediate completion pass");
        tracker.note_completed(42);
    }

    #[test]
    fn hand_over_engine_state_closes_source_acp_worker() {
        let (tx, _rx) = channel();
        let mut engine = Engine::new(Box::new(|_| {}), tx, Arc::default());
        let acct = "test-handover-acp-close";
        let from = "claude:test-handover-acp-close:old";
        let copy = "claude:claude2:new";
        let lanes = todos::LaneIndex::of(&[]);
        let closed = crate::acp::with_held_running_for_test(acct, from, || {
            let _ = engine.hand_over_engine_state(&lanes, from, copy, false, false, 1_800_000_000_000);
            true
        });
        assert!(closed, "handing over a hosted session must request ACP close for the moved source");
    }

    #[test]
    fn escalates_permissions_detects_non_bypass_to_bypass_transitions_and_missing_ends() {
        let with_mode = |acct: &str, id: &str, kind: ModeKind| Session {
            mode: Some(SessionMode { kind, label: String::new(), detail: String::new(), id: String::new(), expected: false }),
            ..Session::new(Harness::Claude, acct, id)
        };
        let a = with_mode("safe", "a", ModeKind::Asks);
        let b = with_mode("bypass", "b", ModeKind::Skips);
        let c = with_mode("bypass", "c", ModeKind::Skips);
        let d = with_mode("safe", "d", ModeKind::Edits);
        let board = Board {
            lanes: vec![crate::fixtures::lane("/r", vec![a.clone(), b.clone(), c.clone(), d.clone()])],
            ..Board::default()
        };
        let empty_archived = crate::archived::ArchivedIndex::default();
        let mut cfg = Config::default();
        cfg.accounts.push(crate::config::AccountCfg { name: "safe".into(), harness: "claude".into(), home: "/tmp/no-home-safe".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None });
        cfg.accounts.push(crate::config::AccountCfg { name: "bypass".into(), harness: "claude".into(), home: "/tmp/no-home-bypass".into(), command: Some("claude --dangerously-skip-permissions".into()), start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None });

        assert_eq!(escalates_permissions(&cfg, &board, &empty_archived, &a.key, &b.key), Escalation::Escalates);
        assert_eq!(escalates_permissions(&cfg, &board, &empty_archived, &b.key, &c.key), Escalation::Safe);
        assert_eq!(escalates_permissions(&cfg, &board, &empty_archived, &b.key, &d.key), Escalation::Safe);
        assert_eq!(escalates_permissions(&cfg, &board, &empty_archived, &a.key, &d.key), Escalation::Safe);

        // Missing destination on Claude account even with `--dangerously-skip-permissions` stays
        // `Unknown` until published because `disableBypassPermissionsMode: "disable"` in account,
        // managed, or destination-worktree settings can turn off the CLI bypass flag.
        let unpublished_bypass = "claude:bypass:not-published-yet";
        assert_eq!(escalates_permissions(&cfg, &board, &empty_archived, &a.key, unpublished_bypass), Escalation::Unknown);

        // Unpublished Terminal Codex with `--dangerously-bypass-approvals-and-sandbox` -> Escalates;
        // unpublished Hosted Codex (`codex-acp` ignores terminal `account.command`) -> Unknown!
        cfg.accounts.push(crate::config::AccountCfg {
            name: "cx-yolo".into(),
            harness: "codex".into(),
            home: "/tmp/no-home-cx-yolo".into(),
            command: Some("codex --dangerously-bypass-approvals-and-sandbox".into()),
            start: None,
            acp: None,
            monthly: None,
            per_token: false,
            usage_cap: None,
            disabled: false,
            chrome_profile: None,
        });
        assert_eq!(escalates_permissions(&cfg, &board, &empty_archived, &a.key, "codex:cx-yolo:term-unpub"), Escalation::Escalates);
        let hosted_cx_key = "codex:cx-yolo:hosted-unpub";
        let _ = crate::acp::with_held_running_for_test("cx-yolo", hosted_cx_key, || {
            assert_eq!(
                escalates_permissions(&cfg, &board, &empty_archived, &a.key, hosted_cx_key),
                Escalation::Unknown,
                "hosted codex-acp ignores terminal command bypass flag"
            );
            true
        });

        // Missing destination whose target account is unknown -> Unknown (defers forwarding).
        assert_eq!(escalates_permissions(&cfg, &board, &empty_archived, &a.key, "claude:unknown-acct:new"), Escalation::Unknown);

        // Removed Codex account in `Plan` mode (Finding 9): must stay `Unknown` without walking
        // relative `sessions/` under the server's CWD.
        let removed_acct_plan = Session {
            mode: Some(SessionMode { kind: ModeKind::Plan, label: "Plan".into(), detail: String::new(), id: String::new(), expected: false }),
            ..Session::new(Harness::Codex, "deleted-cx-acct", "plan-no-acct")
        };
        let removed_board = Board { lanes: vec![crate::fixtures::lane("/r", vec![a.clone(), removed_acct_plan.clone()])], ..Board::default() };
        assert_eq!(escalates_permissions(&cfg, &removed_board, &empty_archived, &a.key, &removed_acct_plan.key), Escalation::Unknown);

        // Hosted Antigravity in ACP `default` mode (`ModeKind::Asks`) with `toolPermission:
        // "always-proceed"` auto-allows tool calls, so moving into it MUST classify as Escalates!
        let agy_dir = crate::store::test_dir("handover-agy-default");
        let agy_cli = agy_dir.join(".gemini/antigravity-cli");
        std::fs::create_dir_all(&agy_cli).unwrap();
        std::fs::write(agy_cli.join("settings.json"), r#"{"toolPermission":"always-proceed"}"#).unwrap();
        cfg.accounts.push(crate::config::AccountCfg {
            name: "agy-auto".into(),
            harness: "antigravity".into(),
            home: agy_cli.to_string_lossy().into_owned(),
            command: None,
            start: None,
            acp: None,
            monthly: None,
            per_token: false,
            usage_cap: None,
            disabled: false,
            chrome_profile: None,
        });
        let agy_hosted_default = Session {
            hosted: true,
            mode: Some(SessionMode { kind: ModeKind::Asks, label: "Default".into(), detail: String::new(), id: "default".into(), expected: false }),
            ..Session::new(Harness::Antigravity, "agy-auto", "hosted-default")
        };
        // Finding 6 (PR #504): Hosted Antigravity whose `ModeKind::Asks` came from the session
        // record (missing ACP mode option: `mode.id == ""` and no `"mode"` in `acp` options):
        // `acp::auto_allows` requires `mode == Some("default")`, so it asks; moving FROM it into
        // bypass `b` MUST classify as `Escalates` (NOT `Safe`)!
        let agy_hosted_missing_opt = Session {
            hosted: true,
            mode: Some(SessionMode { kind: ModeKind::Asks, label: "Request review".into(), detail: String::new(), id: String::new(), expected: false }),
            ..Session::new(Harness::Antigravity, "agy-auto", "hosted-no-opt")
        };
        let agy_board = Board {
            lanes: vec![crate::fixtures::lane("/r", vec![a.clone(), b.clone(), agy_hosted_default.clone(), agy_hosted_missing_opt.clone()])],
            ..Board::default()
        };
        assert_eq!(
            escalates_permissions(&cfg, &agy_board, &empty_archived, &a.key, &agy_hosted_default.key),
            Escalation::Escalates,
            "hosted Antigravity default mode with always-proceed must escalate"
        );
        assert_eq!(
            escalates_permissions(&cfg, &agy_board, &empty_archived, &agy_hosted_missing_opt.key, &b.key),
            Escalation::Escalates,
            "hosted Antigravity without confirmed ACP default option asks, so moving to bypass must escalate"
        );
        let _ = crate::acp::with_held_running_for_test("agy-auto", &agy_hosted_default.key, || {
            // Loaded ACP worker with empty `options` (no `"mode"` option): `acp::auto_allows`
            // receives `None` and asks, so moving FROM it to bypass `b` escalates and moving INTO
            // it from asking `a` is Safe.
            assert_eq!(
                escalates_permissions(&cfg, &agy_board, &empty_archived, &agy_hosted_default.key, &b.key),
                Escalation::Escalates,
                "loaded hosted Antigravity with missing ACP mode option asks"
            );
            assert_eq!(
                escalates_permissions(&cfg, &agy_board, &empty_archived, &a.key, &agy_hosted_default.key),
                Escalation::Safe,
                "loaded hosted Antigravity with missing ACP mode option asks instead of auto-allowing"
            );
            true
        });
        // Finding 13 (PR #507): Unloaded hosted session restored from `Remembered` (`loaded: false`,
        // `options: []`) with `toolPermission: "always-proceed"` MUST stay `Unknown` as a
        // destination until its worker resumes and reports its actual mode!
        crate::acp::with_unloaded_hosted_for_test("agy-auto", &agy_hosted_missing_opt.key, || {
            assert_eq!(
                escalates_permissions(&cfg, &agy_board, &empty_archived, &a.key, &agy_hosted_missing_opt.key),
                Escalation::Unknown,
                "unloaded remembered Antigravity session with always-proceed must NOT classify as Safe before load"
            );
        });
        let _ = std::fs::remove_dir_all(&agy_dir);

        // Departure `from_skips` override (Finding 3): even if source `b` now skips permissions on
        // the live board after a round trip, `from_skips_override = Some(false)` keeps `b -> c`
        // classified as `Escalates` instead of falsely declaring it `Safe`!
        assert_eq!(
            escalates_permissions_with_source(&cfg, &board, &empty_archived, &b.key, Some(false), &c.key),
            Escalation::Escalates,
            "departure from_skips=false must prevent returned bypass source from clearing earlier hop"
        );

        // Missing destination on a non-bypass account (e.g. `move_to_folder` to another worktree
        // whose local settings aren't known yet) -> Unknown (never prematurely records Safe!).
        assert_eq!(escalates_permissions(&cfg, &board, &empty_archived, &a.key, "claude:safe:other-worktree"), Escalation::Unknown);

        // Custom ACP `ModeKind::Other` and unconfirmed predicted switches (`expected: true`) must
        // NEVER be treated as affirmative `Safe` (or as confirmed bypass on the source).
        let custom_other = Session {
            hosted: true,
            mode: Some(SessionMode { kind: ModeKind::Other, label: "Custom".into(), detail: String::new(), id: "custom".into(), expected: false }),
            ..Session::new(Harness::Claude, "custom-acp", "other-1")
        };
        let expected_asks = Session {
            mode: Some(SessionMode { kind: ModeKind::Asks, label: "Ask".into(), detail: String::new(), id: "default".into(), expected: true }),
            ..Session::new(Harness::Claude, "safe", "exp-asks")
        };
        let expected_skips_src = Session {
            mode: Some(SessionMode { kind: ModeKind::Skips, label: "Bypass".into(), detail: String::new(), id: "bypass".into(), expected: true }),
            ..Session::new(Harness::Claude, "safe", "exp-skips-src")
        };
        cfg.accounts.push(crate::config::AccountCfg { name: "custom-acp".into(), harness: "claude".into(), home: "/tmp/no-home-custom".into(), command: None, start: None, acp: Some("/usr/local/bin/custom-acp".into()), monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None });
        let custom_board = Board {
            lanes: vec![crate::fixtures::lane("/r", vec![a.clone(), b.clone(), custom_other.clone(), expected_asks.clone(), expected_skips_src.clone()])],
            ..Board::default()
        };
        assert_eq!(escalates_permissions(&cfg, &custom_board, &empty_archived, &a.key, &custom_other.key), Escalation::Escalates, "custom ACP launcher with ModeKind::Other must escalate");
        assert_eq!(escalates_permissions(&cfg, &custom_board, &empty_archived, &a.key, &expected_asks.key), Escalation::Unknown, "unconfirmed predicted mode switch on destination must stay Unknown");
        assert_eq!(escalates_permissions(&cfg, &custom_board, &empty_archived, &expected_skips_src.key, &b.key), Escalation::Escalates, "unconfirmed predicted bypass on source must not make move to bypass Safe");

        // Archived bypass source omitted from live board moving to bypass destination -> Safe (never falsely Escalates!).
        let board_without_b = Board { lanes: vec![crate::fixtures::lane("/r", vec![c.clone()])], ..Board::default() };
        let archived_with_b = crate::archived::ArchivedIndex::from_board(&Board {
            lanes: vec![crate::fixtures::lane("/r", vec![Session { archived: true, ..b.clone() }])],
            ..Board::default()
        });
        assert_eq!(escalates_permissions(&cfg, &board_without_b, &archived_with_b, &b.key, &c.key), Escalation::Safe);

        // Codex effective permissions (Finding 2 & Finding 10):
        // 1. Codex Plan mode over `danger-full-access` rollout -> Escalates (NOT Safe!).
        // 2. Codex `workspace-write` + `never` ("Never ask", displayed as `ModeKind::Other`) -> Safe (NOT Unknown!).
        // 3. Unpublished Codex destination with account-level `sandbox_mode = "danger-full-access"`
        //    in config.toml (overridable by destination worktree) -> Unknown (NOT Escalates!).
        let dir = crate::store::test_dir("handover-codex-perms");
        let codex_home = dir.join("codex-home");
        let sessions_dir = codex_home.join("sessions/2026/12/04");
        std::fs::create_dir_all(&sessions_dir).unwrap();
        std::fs::write(codex_home.join("config.toml"), "sandbox_mode = \"danger-full-access\"\n").unwrap();
        let plan_full_id = "019a0000-0000-7000-8000-000000000001";
        let ws_never_id = "019a0000-0000-7000-8000-000000000002";
        std::fs::write(
            sessions_dir.join(format!("rollout-2026-12-04T00-00-00-{plan_full_id}.jsonl")),
            "{\"type\":\"turn_context\",\"payload\":{\"collaboration_mode\":{\"mode\":\"plan\"},\"sandbox_policy\":{\"type\":\"danger-full-access\"},\"approval_policy\":\"never\"}}\n",
        )
        .unwrap();
        std::fs::write(
            sessions_dir.join(format!("rollout-2026-12-04T00-00-00-{ws_never_id}.jsonl")),
            "{\"type\":\"turn_context\",\"payload\":{\"sandbox_policy\":{\"type\":\"workspace-write\"},\"approval_policy\":\"never\"}}\n",
        )
        .unwrap();
        cfg.accounts.push(crate::config::AccountCfg {
            name: "cx".into(),
            harness: "codex".into(),
            home: codex_home.to_string_lossy().into_owned(),
            command: None,
            start: None,
            acp: None,
            monthly: None,
            per_token: false,
            usage_cap: None,
            disabled: false,
            chrome_profile: None,
        });
        let cx_plan_full = Session {
            mode: Some(SessionMode { kind: ModeKind::Plan, label: "Plan".into(), detail: String::new(), id: String::new(), expected: false }),
            ..Session::new(Harness::Codex, "cx", plan_full_id)
        };
        let cx_ws_never = Session {
            mode: Some(SessionMode { kind: ModeKind::Other, label: "Never ask".into(), detail: String::new(), id: String::new(), expected: false }),
            ..Session::new(Harness::Codex, "cx", ws_never_id)
        };
        // Finding 5 (PR #504): Stale board mode `ModeKind::Edits` (`workspace-write`) with a newer
        // custom-profile rollout record MUST classify as `Unknown` (NOT fall back to stale `Safe`)!
        let custom_id = "019a0000-0000-7000-8000-000000000003";
        std::fs::write(
            sessions_dir.join(format!("rollout-2026-12-04T00-00-00-{custom_id}.jsonl")),
            "{\"type\":\"turn_context\",\"payload\":{\"sandbox_policy\":{\"type\":\"workspace-write\"},\"approval_policy\":\"on-request\"}}\n{\"type\":\"event_msg\",\"payload\":{\"type\":\"thread_settings_applied\",\"thread_settings\":{\"active_permission_profile\":{\"id\":\"corp-custom\"},\"approval_policy\":\"never\"}}}\n",
        )
        .unwrap();
        let cx_stale_edits = Session {
            mode: Some(SessionMode { kind: ModeKind::Edits, label: "Workspace write".into(), detail: String::new(), id: "workspace-write".into(), expected: false }),
            ..Session::new(Harness::Codex, "cx", custom_id)
        };
        let cx_board = Board {
            lanes: vec![crate::fixtures::lane("/r", vec![a.clone(), cx_plan_full.clone(), cx_ws_never.clone(), cx_stale_edits.clone()])],
            ..Board::default()
        };
        assert_eq!(escalates_permissions(&cfg, &cx_board, &empty_archived, &a.key, &cx_plan_full.key), Escalation::Escalates, "Codex Plan over danger-full-access must escalate");
        assert_eq!(escalates_permissions(&cfg, &cx_board, &empty_archived, &a.key, &cx_ws_never.key), Escalation::Safe, "Codex workspace-write + never must classify Safe");
        assert_eq!(
            escalates_permissions(&cfg, &cx_board, &empty_archived, &a.key, &cx_stale_edits.key),
            Escalation::Unknown,
            "authoritative custom-profile rollout must NOT fall back to stale workspace-write board mode"
        );
        assert_eq!(
            escalates_permissions(&cfg, &cx_board, &empty_archived, &a.key, "codex:cx:unpublished-worktree"),
            Escalation::Unknown,
            "unpublished Codex copy with account config.toml default (overridable by worktree) must stay Unknown"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
