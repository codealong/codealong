//! Builds a `Session` from an OpenCode `SessionRow` and live service state using `board`'s
//! neutral `StatusFacts` ladder.

use super::{agent_mode, Live, SessionRow};
use crate::board::{self, StatusFacts};
use crate::config::AccountCfg;
use crate::model::{short_id, ContextUse, Harness, OriginHow, Session, SessionOrigin, Status};

/// An OpenCode run with no writes for this long is treated as interrupted, when its service
/// isn't there to say.
const OPENCODE_STALE_MS: i64 = 15 * 60 * 1000;

/// An OpenCode session. `live` is what its background service says, when the service is
/// running; without it, a prompt after the last run ended means a run in progress, until the
/// session goes quiet. `terminal` is the interactive OpenCode showing it, if one is.
#[cfg(test)]
pub fn opencode_session(account: &AccountCfg, row: &SessionRow, live: Option<&Live>, terminal: Option<u32>, seen_at: i64, now: i64) -> Option<Session> {
    opencode_session_for(account, row, live, terminal, seen_at, now, false)
}

pub(crate) fn opencode_session_for(account: &AccountCfg, row: &SessionRow, live: Option<&Live>, terminal: Option<u32>, seen_at: i64, now: i64, hosted_turn: bool) -> Option<Session> {
    let running = match live {
        Some(l) => l.active.contains(&row.id),
        None => row.turn_open() && now - row.last_ts < OPENCODE_STALE_MS,
    };
    let pending = live.and_then(|l| l.pending.get(&row.id)).cloned();
    if !running && pending.is_none() && !row.has_turns() && !hosted_turn {
        return None;
    }
    let asked_since = pending.as_ref().map(|p| p.since);
    // A run's end is news until you open the session here or look at it in OpenCode.
    let unseen = row.idle_at.filter(|_| !running).map(|t| t > seen_at && row.viewed_at.map(|v| v < t).unwrap_or(true)).unwrap_or(false);
    let facts = StatusFacts {
        needs: pending.is_some(),
        working: running,
        unseen,
        error: row.outcome.as_deref() == Some("failed"),
        ..Default::default()
    };
    let status = board::resolve_status(facts);
    let title = row.title.clone().or_else(|| row.last_prompt.clone()).unwrap_or_else(|| "OpenCode session".to_string());
    let excerpt = match status {
        Status::Needs => pending.map(|p| p.ask),
        Status::Working => row.last_tool.clone().or_else(|| row.last_prompt.clone()),
        _ => row.last_text.clone().or_else(|| row.last_prompt.clone()),
    };
    let action = if terminal.is_some() { "focus" } else { "resume" };
    let harness = Harness::from_config(&account.harness);
    let known = Session::new(harness, &account.name, &row.id);
    Some(board::finalize_session(
        Session {
            // Every id starts `ses_`, which says nothing.
            short_id: short_id(row.id.trim_start_matches("ses_")),
            live: running || terminal.is_some(),
            pid: terminal,
            cwd: row.directory.clone(),
            reply_tail: row.last_text_tail.clone(),
            reply_head: row.last_text.clone(),
            last_prompt: row.last_prompt.clone(),
            started_at: Some(row.created_at),
            // Waiting on you since it asked what it asks now (`Asked::since`): each request of a run
            // has a time of its own, so a window that answered one can tell the next from it (ahead.ts).
            status_since: if status == Status::Needs { asked_since } else if running { row.input_at.or(row.last_prompt_at) } else { row.idle_at },
            last_prompt_at: row.last_prompt_at.unwrap_or(row.created_at),
            last_activity: row.last_ts,
            input_at: row.input_at,
            excerpt,
            resume_command: Some(format!("{} --session {}", account.command(), row.id)),
            archived: row.archived_at.is_some(),
            origin: row.fork_of.as_ref().map(|id| SessionOrigin { key: Session::key_for(harness, &account.name, id), how: OriginHow::Fork }),
            context: row.context.as_ref().map(|(used, model)| ContextUse { used: *used, window: model.as_deref().and_then(crate::prices::context_window) }),
            mode: row.agent.as_deref().map(agent_mode),
            model: row.model.clone(),
            effort: row.effort.clone(),
            ..known
        },
        facts,
        &title,
        action,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::session_headline;

    const NOW: i64 = 1_790_200_000_000;

    #[test]
    fn maps_opencode_statuses() {
        let a = AccountCfg { name: "opencode".into(), harness: "opencode".into(), home: "~/.local/share/opencode".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let mut row = SessionRow {
            id: "ses_abc1234567".into(),
            directory: "/r".into(),
            title: Some("Fix the build".into()),
            created_at: NOW - 60_000,
            updated_at: NOW - 1_000,
            last_prompt: Some("Fix the build".into()),
            last_prompt_at: Some(NOW - 50_000),
            last_tool: Some("bash · `npm test`".into()),
            last_text: Some("Done.".into()),
            last_ts: NOW - 1_000,
            ..Default::default()
        };
        // Without the service, a prompt after the last run's end is a run in progress.
        let s = opencode_session(&a, &row, None, None, 0, NOW).unwrap();
        assert_eq!((s.status, s.live, s.excerpt.as_deref()), (Status::Working, true, Some("bash · `npm test`")));
        assert_eq!(s.open_target, "s|opencode:opencode:ses_abc1234567|resume");
        assert_eq!(s.resume_command.as_deref(), Some("opencode --session ses_abc1234567"));
        assert_eq!(s.short_id, "abc1234");
        row.last_ts = NOW - OPENCODE_STALE_MS - 1;
        assert_eq!(opencode_session(&a, &row, None, None, 0, NOW).unwrap().status, Status::Idle);
        // The service knows better either way.
        row.last_ts = NOW - 1_000;
        let quiet = Live::default();
        assert_eq!(opencode_session(&a, &row, Some(&quiet), None, 0, NOW).unwrap().status, Status::Idle);
        let mut busy = Live::default();
        busy.active.insert("ses_abc1234567".into());
        assert_eq!(opencode_session(&a, &row, Some(&busy), Some(42), 0, NOW).unwrap().open_target, "s|opencode:opencode:ses_abc1234567|focus");
        busy.pending.insert("ses_abc1234567".into(), crate::opencode::Asked { id: "per_1".into(), ask: "Bash · `npm install`".into(), since: NOW - 3_000 });
        let s = opencode_session(&a, &row, Some(&busy), None, 0, NOW).unwrap();
        assert_eq!((s.status, s.excerpt.as_deref(), s.status_since), (Status::Needs, Some("Bash · `npm install`"), Some(NOW - 3_000)));
        assert_eq!(session_headline(&s).0, format!("`opencode` asks for approval · {}", s.title));
        // A run that ended is news until seen here or viewed in OpenCode.
        row.idle_at = Some(NOW - 500);
        row.outcome = Some("succeeded".into());
        assert_eq!(opencode_session(&a, &row, Some(&quiet), None, NOW - 2_000, NOW).unwrap().status, Status::Unread);
        assert_eq!(opencode_session(&a, &row, Some(&quiet), None, NOW, NOW).unwrap().status, Status::Idle);
        row.viewed_at = Some(NOW - 100);
        assert_eq!(opencode_session(&a, &row, Some(&quiet), None, NOW - 2_000, NOW).unwrap().status, Status::Idle);
        row.viewed_at = None;
        row.outcome = Some("failed".into());
        assert_eq!(opencode_session(&a, &row, Some(&quiet), None, NOW - 2_000, NOW).unwrap().status, Status::Error);
        row.archived_at = Some(NOW);
        assert!(opencode_session(&a, &row, Some(&quiet), None, NOW - 2_000, NOW).unwrap().archived);
    }

    #[test]
    fn zero_turn_opencode_sessions_stay_off_the_board() {
        let a = AccountCfg { name: "opencode".into(), harness: "opencode".into(), home: "~/.local/share/opencode".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let empty = SessionRow {
            id: "ses_empty00001".into(),
            directory: "/r/meadow".into(),
            title: Some("Meadow scratch".into()),
            created_at: NOW - 5_000,
            updated_at: NOW - 5_000,
            last_ts: NOW - 5_000,
            ..Default::default()
        };
        assert!(opencode_session(&a, &empty, None, Some(42), 0, NOW).is_none());
        let mut active = Live::default();
        active.active.insert(empty.id.clone());
        assert_eq!(opencode_session(&a, &empty, Some(&active), Some(42), 0, NOW).unwrap().status, Status::Working);
    }
}
