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

fn confirmed_mode(s: &Session) -> Option<ModeKind> {
    s.mode.as_ref().filter(|m| !m.expected).map(|m| m.kind)
}

fn is_confirmed_non_skipping(kind: ModeKind) -> bool {
    matches!(kind, ModeKind::Plan | ModeKind::ReadOnly | ModeKind::Asks | ModeKind::Edits | ModeKind::Auto)
}

/// Evaluates whether moving `from -> copy` escalates permissions using affirmative confirmed
/// evidence from the published `board`, `archived` sessions, and `cfg`. Unrecognized custom ACP
/// modes (`ModeKind::Other`), unconfirmed predicted mode switches (`SessionMode::expected`), and
/// unpublished destinations whose worktree settings aren't yet known return `Escalation::Unknown`
/// rather than guessing `Safe`.
pub(crate) fn escalates_permissions(
    cfg: &Config,
    board: &Board,
    archived: &crate::archived::ArchivedIndex,
    from: &str,
    copy: &str,
) -> Escalation {
    let from_session = board.session(from).or_else(|| archived.get(from));
    let from_acct = from_session.and_then(|(_, s)| cfg.accounts.iter().find(|a| a.name == s.account));
    let from_skips = from_session.map(|(_, s)| {
        confirmed_mode(s) == Some(ModeKind::Skips)
            || from_acct.is_some_and(|acct| harness::adapter(s.harness).skips_permission_prompts(&harness::Ctx { account: acct }, s))
    });
    if from_skips == Some(true) {
        return Escalation::Safe;
    }

    let copy_session = board.session(copy);
    let copy_acct_name = copy_session.map(|(_, s)| s.account.as_str()).or_else(|| copy.split(':').nth(1));
    let copy_acct = copy_acct_name.and_then(|name| cfg.accounts.iter().find(|a| a.name == name));

    let copy_skips: Option<bool> = if let Some((_, s)) = copy_session {
        let custom_acp = s.hosted && copy_acct.is_some_and(|acct| acct.acp.as_deref().is_some_and(|c| !c.trim().is_empty()));
        if confirmed_mode(s) == Some(ModeKind::Skips)
            || custom_acp
            || copy_acct.is_some_and(|acct| harness::adapter(s.harness).skips_permission_prompts(&harness::Ctx { account: acct }, s))
        {
            Some(true)
        } else if confirmed_mode(s).is_some_and(is_confirmed_non_skipping) {
            Some(false)
        } else if s.mode.is_some() {
            // Either `ModeKind::Other` (unknown custom ACP mode) or `expected: true` (unconfirmed
            // predicted switch): never record `Safe` without affirmative confirmation.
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
        // Destination is not yet published on the board, so we don't have its actual worktree
        // folder (`move_to_folder` can launch in a different worktree with its own permission
        // settings). Only report `Escalates` when the account itself skips unconditionally
        // (custom ACP launcher or account-level bypass flags); otherwise keep `Unknown` until the
        // destination appears on the board.
        let place = if crate::acp::hosts(copy) { crate::start::Place::Codealong } else { crate::start::Place::Terminal };
        if (place == crate::start::Place::Codealong && dst_acct.acp.as_deref().is_some_and(|c| !c.trim().is_empty()))
            || harness::of(dst_acct).is_some_and(|a| a.starts_skipping_permissions(dst_acct, std::path::Path::new(""), place))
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

    /// Single authoritative handover for both synchronous moves (`Handle::hand_over`) and async
    /// resolved handoffs (`finish_pending_handover`): moves every session-keyed store from `from`
    /// to `copy`, records the move leg in `origins.json`, and archives `from`.
    pub(super) fn hand_over_session(&mut self, board: &Board, lanes: &todos::LaneIndex, from: &str, copy: &str, was_pinned: bool, only_here: bool) {
        if from.is_empty() || copy.is_empty() || from == copy {
            return;
        }
        let now = now_ms();
        let seen_through = board.session(from).map(|(_, s)| s.last_activity);
        let archived = self.published.read().unwrap_or_else(|e| e.into_inner()).archived.clone();
        let escalation = escalates_permissions(&self.cfg, board, &archived, from, copy);
        crate::origins::record_move_with_escalation(from, copy, seen_through, escalation.to_option());
        let (todos_changed, state_changed) = self.hand_over_engine_state(lanes, from, copy, was_pinned, only_here, now);
        if todos_changed {
            self.save_todos();
        }
        if state_changed {
            self.save_state();
        }
        // Terminals must follow before any close of `from`.
        crate::terminals::follow(from, copy);
        crate::side::follow(from, copy);
        crate::boards::follow(from, copy);
        crate::outbox::reconcile_moves();
        if let Err(e) = crate::schedules::runner::copy_takes_place(board, from, copy) {
            eprintln!("Moved {from}, but couldn't send its schedules' runs to {copy}: {e:#}");
        }

        // Refresh archive cache on the source harness if it tracks archives natively.
        let look = Self::look(&self.seen, &self.processes);
        if let Some(h) = from.split(':').next().and_then(harness::named).map(|a| a.harness()) {
            for r in self.readers.iter_mut().filter(|r| r.harness() == h) {
                r.archives_changed(&harness::accounts_of(&self.cfg, r.harness()), &look);
            }
        }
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
        // Todo primary ownership transferred to `copy`, keeping `from` in history.
        let t = &engine.todos.todos[0];
        assert_eq!(t.primary.as_ref().map(|p| p.session.as_str()), Some(copy));
        assert!(t.sessions.iter().any(|s| s == copy) && t.sessions.iter().any(|s| s == from));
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

        // Missing destination on board whose target account launches skipping permissions -> Escalates (never Safe!).
        let unpublished_bypass = "claude:bypass:not-published-yet";
        assert_eq!(escalates_permissions(&cfg, &board, &empty_archived, &a.key, unpublished_bypass), Escalation::Escalates);

        // Missing destination whose target account is unknown -> Unknown (defers forwarding).
        assert_eq!(escalates_permissions(&cfg, &board, &empty_archived, &a.key, "claude:unknown-acct:new"), Escalation::Unknown);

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
    }
}
