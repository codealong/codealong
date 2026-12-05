//! Neutral session status resolution and shared excerpt/title formatting rules.
//!
//! Each harness gathers its own raw facts in `<harness>/session.rs` and hands neutral
//! `StatusFacts` plus session fields here (`resolve_status` / `finalize_session`), so every
//! harness follows one status ladder and one set of excerpt/title rules without `board` importing
//! any harness module. What Codealong lays over a status afterwards (Jev's read, a snooze,
//! hosted/terminal/starting overlays) lives in `board/overlays.rs`.

use super::*;

/// A command left running in the background that has done nothing for this long is left
/// sitting there: a dev server, a sign-in waiting on a browser, `tail -f`. Its session's turn
/// is over, and it wakes only if the command ends, so it isn't Working. Polls start a process
/// or use CPU well within this; `sleep 600` loops are the rare exception. A build queued for a
/// lock does nothing at all while it waits, so it counts as active while the build ahead of it
/// is (`claude/mod.rs` `watch_background`, `procs.rs` `CommandTree::waits_behind`).
pub const BACKGROUND_QUIET_MS: i64 = 15 * 60 * 1000;

/// How long a command a session ran in the background stays on its list once it ended
/// (`Session::tasks`): long enough to read how it went.
pub const TASK_ENDED_SHOWN_MS: i64 = 10 * 60 * 1000;

/// Whether all a session waits on you for is another session's message it holds for your OK, its
/// last turn over (`Session::turn_ended`): no call to allow or question under the dialog, and no
/// turn going on beneath it, which a held message lets run. A schedule's or a bot's run goes in
/// past it where its harness has a way that leaves the dialog alone (send.rs `past_held_routes`),
/// and the message stays held for you. The engine's alone: other devices aren't sent `turn_ended`.
pub fn holds_only_a_message(s: &Session) -> bool {
    s.need() == Some(Need::Message) && s.turn_ended.is_some()
}

/// Neutral status facts gathered by a harness's session builder and resolved into a `Status` by
/// `resolve_status`.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct StatusFacts {
    /// Session was explicitly killed/dismissed so it stays `Idle` regardless of other signals.
    pub force_idle: bool,
    /// Session has no live process (for harnesses that distinguish `Stopped` from `Idle`).
    pub stopped: bool,
    /// Waiting on user approval, answer, or stalled mid-turn.
    pub needs: bool,
    /// Actively taking a turn or waiting on an active background task/subagent.
    pub working: bool,
    /// Has unread activity since `seen_at` (or an unread cut-off/error).
    pub unseen: bool,
    /// Ended with a failure, usage limit, or cut-off turn (upgrades `unseen` to `Error`).
    pub error: bool,
}

/// The shared status ladder across all harnesses:
/// `force_idle -> Idle`, `needs -> Needs`, `working -> Working`, `unseen && error -> Error`,
/// `unseen -> Unread`, `stopped -> Stopped`, else `Idle`.
pub fn resolve_status(f: StatusFacts) -> Status {
    if f.force_idle {
        Status::Idle
    } else if f.needs {
        Status::Needs
    } else if f.working {
        Status::Working
    } else if f.unseen && f.error {
        Status::Error
    } else if f.unseen {
        Status::Unread
    } else if f.stopped {
        Status::Stopped
    } else {
        Status::Idle
    }
}

/// Formats a session title into plain text truncated to the board's 90-character limit.
pub fn session_title(raw: &str) -> String {
    truncate(&plain(raw), 90)
}

/// Formats a session's `open_target` token (`s|<key>|<action>`).
pub fn session_open_target(key: &str, action: &str) -> String {
    format!("s|{key}|{action}")
}

/// Applies the shared status ladder, normalized title, and `open_target` onto a session built by
/// a harness module.
pub fn finalize_session(mut session: Session, facts: StatusFacts, title: &str, action: &str) -> Session {
    session.status = resolve_status(facts);
    session.title = session_title(title);
    session.open_target = session_open_target(&session.key, action);
    session
}

/// A session's excerpt while it waits on your answers to its questions: the first of them, as
/// the windows know it (`lanes.ts` reads the start).
pub fn asks_you(question: &str) -> String {
    format!("Asks you · {}", one_line(question, 160))
}

/// A session's excerpt while it waits on the agents its turn left running.
pub fn waiting_on_agents(agents: &[String]) -> String {
    match agents {
        [one] if !one.is_empty() => format!("Waiting on a background agent · {one}"),
        [_] => "Waiting on a background agent".to_string(),
        _ => format!("Waiting on {} background agents", agents.len()),
    }
}

/// A session's excerpt while it waits on a background command its turn left running.
pub fn waiting_on_background(cmd: Option<&str>) -> String {
    match cmd {
        Some(cmd) => format!("Waiting on {}", code(&truncate(&one_line(cmd, 200), 80))),
        None => "Waiting on a command in the background".to_string(),
    }
}

/// A session's excerpt when a background command has gone quiet and is treated as left running.
pub fn left_running_excerpt(cmd: Option<&str>) -> String {
    match cmd {
        Some(cmd) => format!("Left running · {}", code(&truncate(&one_line(cmd, 200), 80))),
        None => "Left a command running".to_string(),
    }
}

/// A session's excerpt when a busy turn has been silent past its stall threshold.
pub fn stalled_excerpt(since: i64, cmd: Option<&str>) -> String {
    match cmd {
        Some(cmd) => format!("Stuck on {} for {{for:{since}}}", code(&truncate(&one_line(cmd, 200), 80))),
        None => format!("No activity for {{for:{since}}}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_status_follows_unified_precedence_ladder() {
        assert_eq!(resolve_status(StatusFacts { force_idle: true, needs: true, working: true, unseen: true, error: true, stopped: true }), Status::Idle);
        assert_eq!(resolve_status(StatusFacts { needs: true, working: true, unseen: true, error: true, ..Default::default() }), Status::Needs);
        assert_eq!(resolve_status(StatusFacts { working: true, unseen: true, error: true, ..Default::default() }), Status::Working);
        assert_eq!(resolve_status(StatusFacts { unseen: true, error: true, stopped: true, ..Default::default() }), Status::Error);
        assert_eq!(resolve_status(StatusFacts { unseen: true, stopped: true, ..Default::default() }), Status::Unread);
        assert_eq!(resolve_status(StatusFacts { stopped: true, error: true, ..Default::default() }), Status::Stopped);
        assert_eq!(resolve_status(StatusFacts { error: true, ..Default::default() }), Status::Idle);
        assert_eq!(resolve_status(StatusFacts::default()), Status::Idle);
    }

    #[test]
    fn shared_excerpt_helpers_format_consistently() {
        assert_eq!(asks_you("Keep settings?\n(extra)"), "Asks you · Keep settings?");
        assert_eq!(waiting_on_agents(&["Draft corrections".into()]), "Waiting on a background agent · Draft corrections");
        assert_eq!(waiting_on_agents(&["".into()]), "Waiting on a background agent");
        assert_eq!(waiting_on_agents(&["a".into(), "b".into()]), "Waiting on 2 background agents");
        assert_eq!(waiting_on_background(Some("npm test")), "Waiting on `npm test`");
        assert_eq!(waiting_on_background(None), "Waiting on a command in the background");
        assert_eq!(left_running_excerpt(Some("npm run dev")), "Left running · `npm run dev`");
        assert_eq!(left_running_excerpt(None), "Left a command running");
        assert_eq!(stalled_excerpt(1234, Some("gcloud auth login")), "Stuck on `gcloud auth login` for {for:1234}");
        assert_eq!(stalled_excerpt(1234, None), "No activity for {for:1234}");
    }

    #[test]
    fn a_held_message_is_all_it_waits_on_once_its_turn_is_over() {
        let s = |excerpt: &str, turn_ended: Option<i64>| Session { status: Status::Needs, excerpt: Some(excerpt.into()), turn_ended, ..Session::new(Harness::Claude, "claude", "a") };
        assert!(holds_only_a_message(&s("Held message from “Review 12”", Some(5))));
        // A turn going on under the dialog, or a call it asks to allow, is more than the message.
        assert!(!holds_only_a_message(&s("Held message from “Review 12”", None)));
        assert!(!holds_only_a_message(&s("Bash · `make`", Some(5))));
        assert!(!holds_only_a_message(&s("Asks you · Which color?", Some(5))));
        assert!(!holds_only_a_message(&Session { status: Status::Working, ..s("Held message from “Review 12”", Some(5)) }));
        assert!(!holds_only_a_message(&Session { stalled_since: Some(1), ..s("Held message from “Review 12”", Some(5)) }));
    }
}
