//! Moving a session its account's usage limit stopped, when config.toml says to (`[limits]
//! when_hit = "move"`). Every board the engine publishes is looked at for sessions that have just
//! stopped at a limit and have an account to go on in (`SessionLimit::move_to`, from
//! `start::limit_moves`), and each is moved there once, as Move to in its menu moves it
//! (actions.rs `session-move`), on a thread of its own: a move opens a terminal, which can take a
//! minute. Left at `suggest`, nothing here moves anything, and the windows offer the move. A bot's
//! session is never moved here: you're asked, and it moves itself only when nobody answers
//! (bots/switch.rs).

use std::collections::HashSet;

use crate::config::WhenLimited;
use crate::engine::{Handle, Trouble};
use crate::model::{Board, OriginHow};

/// A limit hit longer ago than this was hit before Codealong was watching, or was offered and
/// left as it was: it's offered, not moved.
const FRESH_MS: i64 = 10 * 60_000;

/// What has been moved, so each limit is moved once.
#[derive(Default)]
pub struct Mover {
    /// Each limit moved or tried, as its session and when it was hit: a move that failed isn't
    /// tried again, and a copy stopped at the account it went to is a limit of its own.
    tried: HashSet<(String, i64)>,
}

/// Whether a move would end a command or agents the session's turn left running, its process going
/// with it: a move nobody asked for waits until they're done, whatever its row says meanwhile (one
/// Codealong runs can read as stopped at its limit while they go on).
pub(crate) fn would_end_work(s: &crate::model::Session) -> bool {
    s.background.is_some() || !s.agents.is_empty()
}

impl Mover {
    /// The sessions to move now, with the account each goes to: those running here that a limit
    /// stopped in the last few minutes, with a same-harness account to go to (automatic moves stay
    /// lossless within the same harness; cross-provider handoffs are suggested for one-click
    /// manual confirmation), not moved before. One that was moved here from another account is
    /// only offered a move: each copy is a session of its own, so two accounts that each look to
    /// have room again could pass it back and forth.
    pub fn due(&mut self, board: &Board, now: i64) -> Vec<(String, String)> {
        if board.when_limited != WhenLimited::Move {
            return Vec::new();
        }
        // Told by its origin, a move's fork of the session it left, or where its copy goes on with
        // that session's start instead (origins.rs `carried_start`), by the move that session says
        // it went on in (`Session::moved_to`). Started by a session on another account isn't
        // moved: that one's own move to an account with room takes its start's key along.
        let moved_in: HashSet<&str> = board.lanes.iter().flat_map(|l| &l.sessions).filter_map(|s| s.moved_to.as_deref().filter(|to| crate::origins::is_move(&s.key, to))).collect();
        let moved_here = |s: &crate::model::Session| s.origin.as_ref().is_some_and(|o| o.how == OriginHow::Fork && o.key.split(':').nth(1) != Some(s.account.as_str())) || moved_in.contains(s.key.as_str());
        let mut out = Vec::new();
        for s in board.lanes.iter().flat_map(|l| &l.sessions).filter(|s| s.visitor.is_none() && !s.archived && s.live && !moved_here(s)) {
            if board.automation_blocked(&s.key) { continue; }
            // A bot's goes only once you say so (bots/switch.rs).
            if s.bot.is_some() { continue; }
            if crate::harness::adapter(s.harness).moves_accounts().is_none() { continue; }
            if would_end_work(s) { continue; }
            let Some(limit) = &s.limit else { continue };
            let Some(to) = &limit.move_to else { continue };
            // Cross-provider suggestions stay manual so auto-move never switches providers unattended.
            if board.usage.iter().find(|u| u.account == *to).is_some_and(|u| u.harness != s.harness) {
                continue;
            }
            if now - limit.at <= FRESH_MS && self.tried.insert((s.key.clone(), limit.at)) {
                out.push((s.key.clone(), to.clone()));
            }
        }
        out
    }
}

/// Moves one session, as Move to does from a window, and tells the engine how it went, which
/// says so in a notice when it didn't.
pub fn move_now(engine: &Handle, key: &str, to: &str) {
    if engine.read(|b| b.automation_blocked(key)) { return; }
    // Double-check against config.toml that auto-move stays on the same harness.
    if let Ok(cfg) = crate::config::current() {
        let same = engine.read(|b| {
            let Some((_, s)) = b.session(key) else { return false };
            crate::harness::adapter(s.harness).moves_accounts().is_some()
                && cfg.accounts.iter().find(|a| a.name == to).and_then(crate::harness::of).is_some_and(|a| a.harness() == s.harness)
        });
        if !same {
            return;
        }
    }
    let moved = crate::actions::local(engine, &crate::actions::From::Here, crate::actions::MOVE, key, serde_json::json!({ "account": to }));
    let title = engine.read(|b| b.session(key).map(|(_, s)| s.title.clone())).unwrap_or_else(|| key.to_string());
    engine.went(Trouble::Limits, moved.map(|_| ()).map_err(|e| format!("“{title}” stopped at its usage limit, and moving it to {to} didn't work: {e}")));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::SessionLimit;

    const NOW: i64 = 1_000_000_000;

    fn board(when: WhenLimited, sessions: Vec<crate::model::Session>) -> Board {
        Board { when_limited: when, lanes: vec![crate::fixtures::lane("/work", sessions)], ..Board::default() }
    }

    fn limited(key: &str, at: i64, to: Option<&str>) -> crate::model::Session {
        let limit = SessionLimit { at, move_to: to.map(str::to_string), ..SessionLimit::default() };
        crate::model::Session { live: true, limit: Some(limit), ..crate::fixtures::session(key) }
    }

    #[test]
    fn provider_flags_block_automatic_account_moves() {
        let mut s = limited("claude:claude:a", NOW - 1_000, Some("claude2"));
        s.flagged = true;
        let mut b = board(WhenLimited::Move, vec![s]);
        let mut mover = Mover::default();
        assert!(mover.due(&b, NOW).is_empty());
        b.sessions.block_flagged_sessions = false;
        assert_eq!(mover.due(&b, NOW).len(), 1);
    }

    #[test]
    fn moves_a_session_just_stopped_once_and_only_when_asked_to() {
        let sessions = vec![limited("claude:claude:a", NOW - 60_000, Some("claude2")), limited("claude:claude:b", NOW - 60_000, None)];
        assert!(Mover::default().due(&board(WhenLimited::Suggest, sessions.clone()), NOW).is_empty());
        let mut mover = Mover::default();
        let b = board(WhenLimited::Move, sessions);
        // b has nowhere to go.
        assert_eq!(mover.due(&b, NOW), vec![("claude:claude:a".to_string(), "claude2".to_string())]);
        assert!(mover.due(&b, NOW).is_empty(), "moved once");
        // Stopped again later, it's a new limit.
        let again = board(WhenLimited::Move, vec![limited("claude:claude:a", NOW, Some("claude2"))]);
        assert_eq!(mover.due(&again, NOW).len(), 1);
        // A bot's session is asked about each time instead (bots/switch.rs).
        let bots = crate::model::Session { bot: Some(crate::model::SessionBot { id: "b-1".into(), current: true, ..Default::default() }), ..limited("claude:claude:c", NOW, Some("claude2")) };
        assert!(Mover::default().due(&board(WhenLimited::Move, vec![bots]), NOW).is_empty());
    }

    #[test]
    fn leaves_a_limit_from_before_and_a_session_that_isnt_running() {
        let mut mover = Mover::default();
        let old = limited("claude:claude:a", NOW - FRESH_MS - 1, Some("claude2"));
        let closed = crate::model::Session { live: false, ..limited("claude:claude:b", NOW, Some("claude2")) };
        let archived = crate::model::Session { archived: true, ..limited("claude:claude:c", NOW, Some("claude2")) };
        assert!(mover.due(&board(WhenLimited::Move, vec![old, closed, archived]), NOW).is_empty());
        // Nor one whose turn left a command running, which a move would end, until it's done.
        let waits = crate::model::Session { status: crate::model::Status::Working, background: Some("npm run build".into()), ..limited("claude:claude:d", NOW, Some("claude2")) };
        assert!(mover.due(&board(WhenLimited::Move, vec![waits.clone()]), NOW).is_empty());
        let shown_stopped = crate::model::Session { status: crate::model::Status::Error, ..waits.clone() };
        assert!(mover.due(&board(WhenLimited::Move, vec![shown_stopped]), NOW).is_empty());
        let done = crate::model::Session { status: crate::model::Status::Error, background: None, ..waits };
        assert_eq!(mover.due(&board(WhenLimited::Move, vec![done]), NOW).len(), 1);
    }

    #[test]
    fn a_copy_moved_here_is_offered_a_move_not_moved_again() {
        use crate::model::{OriginHow, SessionOrigin};
        let copy = |from: &str| crate::model::Session { origin: Some(SessionOrigin { key: from.into(), how: OriginHow::Fork }), ..limited("claude:claude:copy", NOW, Some("claude2")) };
        assert!(Mover::default().due(&board(WhenLimited::Move, vec![copy("claude:claude2:orig")]), NOW).is_empty());
        // A fork on its own account is no move.
        assert_eq!(Mover::default().due(&board(WhenLimited::Move, vec![copy("claude:claude:orig")]), NOW).len(), 1);
        // A copy that goes on with the start of the session it left, by an agent of its new
        // account, is told by the move that session went on in; a move to another folder of the
        // same account isn't one.
        let carried = crate::model::Session { origin: Some(SessionOrigin { key: "claude:claude:boss".into(), how: OriginHow::Started }), ..limited("claude:claude:copy", NOW, Some("claude2")) };
        let left = |from: &str| crate::model::Session { archived: true, moved_to: Some("claude:claude:copy".into()), ..crate::fixtures::session(from) };
        assert!(Mover::default().due(&board(WhenLimited::Move, vec![left("claude:claude2:orig"), carried.clone()]), NOW).is_empty());
        assert_eq!(Mover::default().due(&board(WhenLimited::Move, vec![left("claude:claude:orig"), carried]), NOW).len(), 1);
        // One its starter's agent started from another account, or that one's copy moved there to
        // an account with room, is moved as any other.
        let started = crate::model::Session { origin: Some(SessionOrigin { key: "claude:claude2:boss".into(), how: OriginHow::Started }), ..limited("claude:claude:child", NOW, Some("claude2")) };
        assert_eq!(Mover::default().due(&board(WhenLimited::Move, vec![started]), NOW), vec![("claude:claude:child".to_string(), "claude2".to_string())]);
    }

    #[test]
    fn auto_move_skips_cross_provider_suggestions_and_non_native_harnesses() {
        use crate::model::{Harness, Usage};
        let codex_usage = Usage { account: "codex".into(), harness: Harness::Codex, plan: None, meters: Vec::new(), as_of: None, error: None, needs_sign_in: false, loading: false, no_limits: false, preferred: false, rate_limited: false, extra_usable: None, signed_in_as: None };
        let claude_usage = Usage { account: "claude2".into(), harness: Harness::Claude, ..codex_usage.clone() };
        // Claude session whose only suggestion is codex: offered manually, never auto-moved.
        let mut b = board(WhenLimited::Move, vec![limited("claude:claude:a", NOW - 1_000, Some("codex"))]);
        b.usage = vec![codex_usage.clone(), claude_usage.clone()];
        assert!(Mover::default().due(&b, NOW).is_empty(), "cross-provider limit suggestion stays manual");
        // Antigravity session whose suggestion is claude2: non-native harness never auto-moves.
        let mut ag = limited("antigravity:antigravity:a", NOW - 1_000, Some("claude2"));
        ag.harness = Harness::Antigravity;
        ag.account = "antigravity".into();
        let mut b2 = board(WhenLimited::Move, vec![ag]);
        b2.usage = vec![codex_usage, claude_usage];
        assert!(Mover::default().due(&b2, NOW).is_empty(), "non-native harness stays manual");
    }
}
