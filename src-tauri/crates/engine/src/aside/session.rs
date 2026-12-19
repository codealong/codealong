//! Builds a `Session` from an Aside `state.db` row and daemon liveness using `board`'s neutral
//! `StatusFacts` ladder.

use crate::aside::db::{SessionRow, SuspensionKind};
use crate::board::{self, StatusFacts};
use crate::config::AccountCfg;
use crate::model::{ContextUse, Harness, Helper, OriginHow, QueuedMessage, Session, SessionOrigin, Status, Surface};

/// An Aside session that says running with no state updates for this long isn't live any more.
const ASIDE_STALE_MS: i64 = 15 * 60 * 1000;

/// An Aside session, from its `state.db` row and latest turn. `daemon_alive` says whether
/// `Aside Daemon` is running: a row left as `running` after Aside quit isn't working. Guard
/// approvals and `ask_user_question` prompts surface as Needs you; finished turns unread in both
/// Codealong and Aside (`read_at`) surface as Your turn.
pub fn aside_session(account: &AccountCfg, row: &SessionRow, daemon_alive: bool, seen_at: i64, now: i64) -> Option<Session> {
    let harness = Harness::from_config(&account.harness);
    let known = Session::new(harness, &account.name, &row.id);
    let running = row.status == "running" && daemon_alive && now - row.updated_at < ASIDE_STALE_MS;
    if !running && !row.has_turns() {
        return None;
    }
    let active_at = row.last_finished_at.or(row.last_aborted_at).unwrap_or(row.updated_at).max(row.updated_at);
    let unseen = !running && active_at > seen_at && row.read_at.map_or(true, |r| r < active_at);
    let failed = matches!(row.status.as_str(), "error" | "failed")
        || (row.last_aborted_at.is_some()
            && row.last_abort_reason.as_deref().is_some_and(|r| !r.eq_ignore_ascii_case("stopped") && !r.eq_ignore_ascii_case("user")));
    let facts = StatusFacts {
        needs: row.suspension.is_some(),
        working: running,
        unseen: unseen && (failed || row.last_finished_at.is_some() || row.last_text.is_some()),
        error: failed,
        ..Default::default()
    };
    let status = board::resolve_status(facts);
    let title = row.title.clone().or_else(|| row.first_prompt.clone()).unwrap_or_else(|| "Aside session".to_string());
    let excerpt = match status {
        Status::Needs => row.suspension.as_ref().map(|s| match s.kind {
            SuspensionKind::Question => board::asks_you(&s.label),
            SuspensionKind::Approval => s.label.clone(),
        }),
        Status::Working => row.last_tool.clone().or_else(|| row.last_prompt.clone()),
        Status::Error => row.last_abort_reason.clone().or_else(|| row.last_text.clone()),
        _ => row.last_text.clone().or_else(|| row.last_prompt.clone()),
    };
    let origin = row
        .parent_id
        .as_deref()
        .map(|pid| SessionOrigin { key: Session::key_for(harness, &account.name, pid), how: OriginHow::Started })
        .or_else(|| row.branched_from.as_deref().map(|bid| SessionOrigin { key: Session::key_for(harness, &account.name, bid), how: OriginHow::Fork }));
    let helper = row
        .parent_id
        .as_deref()
        .map(|pid| Helper { parent: Some(Session::key_for(harness, &account.name, pid)), pr: None, report: false, yours: false });
    let last_prompt_at = row.last_prompt_at.unwrap_or(row.created_at);
    let status_since = match status {
        Status::Working => row.run_started_at.or(row.last_prompt_at).or(Some(row.updated_at)),
        Status::Needs => Some(row.updated_at),
        _ => Some(active_at),
    };
    let queued: Vec<QueuedMessage> = row
        .queued
        .iter()
        .enumerate()
        .map(|(i, text)| QueuedMessage::new(format!("q{i}"), row.updated_at, text.clone()))
        .collect();
    let queued_at = (!queued.is_empty()).then_some(row.updated_at);
    Some(board::finalize_session(
        Session {
            // Aside runs every session in its browser, one its command line started too: none is in
            // a terminal to answer, resume or close.
            surface: Surface::App,
            live: running || row.suspension.is_some(),
            cwd: row.cwd.clone(),
            reply_tail: row.last_text_tail.clone(),
            reply_head: row.last_text.clone(),
            first_prompt: row.first_prompt.clone(),
            last_prompt: row.last_prompt.clone(),
            started_at: Some(row.created_at).filter(|t| *t > 0),
            status_since,
            last_prompt_at,
            last_activity: active_at,
            turn_ended: (!running).then(|| row.last_finished_at.or(row.last_aborted_at)).flatten(),
            excerpt,
            origin,
            helper,
            model: row.model.clone(),
            effort: row.effort.clone(),
            context: row.context.map(|(used, window)| ContextUse { used, window: Some(window) }),
            queued,
            queued_at,
            archived: row.archived_at.is_some(),
            ..known
        },
        facts,
        &title,
        "aside",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aside::db::{Suspension, SuspensionKind};
    use crate::model::Need;

    const NOW: i64 = 1_790_200_000_000;

    fn acct() -> AccountCfg {
        AccountCfg { name: "aside".into(), harness: "aside".into(), home: "~/.aside".into(), command: Some("aside".into()), start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None }
    }

    #[test]
    fn maps_aside_statuses_suspensions_and_lineage() {
        let a = acct();
        let base = SessionRow {
            id: "B8pSr9eKgXpPL3Z4".into(),
            title: Some("Check login".into()),
            status: "idle".into(),
            cwd: "/Users/me/.aside/u/0".into(),
            created_at: NOW - 60_000,
            updated_at: NOW - 10_000,
            last_prompt: Some("Check staging login".into()),
            last_prompt_at: Some(NOW - 20_000),
            last_text: Some("All clear.".into()),
            last_finished_at: Some(NOW - 10_000),
            ..Default::default()
        };
        // Unread when finished and unseen in both Codealong and Aside.
        let unread = aside_session(&a, &base, true, 0, NOW).unwrap();
        assert_eq!((unread.status, unread.open_target.as_str()), (Status::Unread, "s|aside:aside:B8pSr9eKgXpPL3Z4|aside"));
        // One Aside's command line started runs in Aside all the same, not in a terminal.
        let from_cli = aside_session(&a, &SessionRow { trigger_source: Some("cli".into()), ..base.clone() }, true, 0, NOW).unwrap();
        assert_eq!((from_cli.surface, from_cli.terminal.as_deref()), (Surface::App, None));
        // Read in Aside (`read_at >= updated_at`) or seen in Codealong → Idle.
        assert_eq!(aside_session(&a, &SessionRow { read_at: Some(NOW - 5_000), ..base.clone() }, true, 0, NOW).unwrap().status, Status::Idle);
        assert_eq!(aside_session(&a, &base, true, NOW - 5_000, NOW).unwrap().status, Status::Idle);
        // Running needs live daemon and fresh update.
        let running = SessionRow { status: "running".into(), last_tool: Some("repl · `openTab(...)`".into()), ..base.clone() };
        let w = aside_session(&a, &running, true, 0, NOW).unwrap();
        assert_eq!((w.status, w.live, w.excerpt.as_deref()), (Status::Working, true, Some("repl · `openTab(...)`")));
        assert_eq!(aside_session(&a, &running, false, 0, NOW).unwrap().status, Status::Unread, "dead daemon isn't working");
        // Guard approval and ask_user_question suspensions → Needs with proper Need classification.
        let guard = SessionRow { suspension: Some(Suspension { kind: SuspensionKind::Approval, label: "Allow write to ~/Desktop".into() }), ..running.clone() };
        let g = aside_session(&a, &guard, true, 0, NOW).unwrap();
        assert_eq!((g.status, g.need(), g.excerpt.as_deref()), (Status::Needs, Some(Need::Approval), Some("Allow write to ~/Desktop")));
        let question = SessionRow { suspension: Some(Suspension { kind: SuspensionKind::Question, label: "Work or Personal?".into() }), ..running.clone() };
        let q = aside_session(&a, &question, true, 0, NOW).unwrap();
        assert_eq!((q.status, q.need(), q.excerpt.as_deref()), (Status::Needs, Some(Need::Question), Some("Asks you · Work or Personal?")));
        // Parent and branch lineage map to Started (as a helper) / Fork origins.
        let child = aside_session(&a, &SessionRow { parent_id: Some("parent1".into()), ..base.clone() }, true, NOW, NOW).unwrap();
        assert_eq!(child.origin, Some(SessionOrigin { key: "aside:aside:parent1".into(), how: OriginHow::Started }));
        assert_eq!(child.helper, Some(Helper { parent: Some("aside:aside:parent1".into()), pr: None, report: false, yours: false }));
        let fork = aside_session(&a, &SessionRow { branched_from: Some("orig1".into()), ..base }, true, NOW, NOW).unwrap();
        assert_eq!(fork.origin, Some(SessionOrigin { key: "aside:aside:orig1".into(), how: OriginHow::Fork }));
        assert_eq!(fork.helper, None);
    }

    #[test]
    fn zero_turn_aside_sessions_stay_off_the_board_and_out_of_your_turn() {
        let a = acct();
        let empty = SessionRow {
            id: "emptyrepl000001".into(),
            title: Some("Quick REPL".into()),
            status: "idle".into(),
            cwd: "/Users/me/.aside/u/0".into(),
            context: Some((0, 200_000)),
            created_at: NOW - 5_000,
            updated_at: NOW - 3_000,
            ..Default::default()
        };
        assert!(aside_session(&a, &empty, true, 0, NOW).is_none());
        // A running turn before its row is committed still shows as Working.
        let starting = SessionRow { status: "running".into(), ..empty };
        assert_eq!(aside_session(&a, &starting, true, 0, NOW).unwrap().status, Status::Working);
    }
}
