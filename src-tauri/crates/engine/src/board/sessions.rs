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

/// The board's 90-character cap on a session's title (`session_title`).
pub const SESSION_TITLE_MAX: usize = 90;

/// Formats a session title into plain text truncated to the board's 90-character limit.
pub fn session_title(raw: &str) -> String {
    truncate(&plain(raw), SESSION_TITLE_MAX)
}

/// Strips any trailing ` (fork)`, ` (fork N)`, or ` (fork #N)` marker (case-insensitively) so
/// forking a fork (or numbering a second fork) builds from the underlying title instead of
/// stacking `(fork) (fork)`.
fn strip_fork_suffix(raw: &str) -> &str {
    let mut s = raw.trim();
    loop {
        if s.eq_ignore_ascii_case("(fork)") {
            return "";
        }
        if let Some(at) = s.len().checked_sub(" (fork)".len()).filter(|&i| s.is_char_boundary(i) && s[i..].eq_ignore_ascii_case(" (fork)")) {
            s = s[..at].trim_end();
            continue;
        }
        let Some(inner) = s.strip_suffix(')') else { break };
        let Some((before, paren)) = inner.rsplit_once(" (") else { break };
        let Some(tail) = paren.get(.."fork ".len()).filter(|p| p.eq_ignore_ascii_case("fork ")).map(|_| &paren["fork ".len()..]) else {
            break;
        };
        let digits = tail.strip_prefix('#').unwrap_or(tail);
        if !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()) {
            s = before.trim_end();
            continue;
        }
        break;
    }
    s
}

/// Appends `suffix` to `base`, truncating `base` first when needed so the result stays within
/// `SESSION_TITLE_MAX` and `session_title` never chops off the suffix.
fn with_fork_suffix(base: &str, suffix: &str) -> String {
    let keep = SESSION_TITLE_MAX.saturating_sub(suffix.chars().count());
    format!("{}{suffix}", truncate(base, keep))
}

/// The title for a fork of a session whose title is `title` and short ID is `short_id`, avoiding
/// collisions with active titles in `existing`: `<base> (fork)`, then `<base> (fork 2)`,
/// `<base> (fork 3)`, … Returns `None` when the session has no real title yet (empty or the
/// untitled `Session <short_id>` fallback).
pub fn fork_title_among<'a>(title: &str, short_id: &str, existing: impl IntoIterator<Item = &'a str>) -> Option<String> {
    let trimmed = title.trim();
    if trimmed.is_empty() || trimmed == format!("Session {short_id}") {
        return None;
    }
    let base = strip_fork_suffix(trimmed);
    if base.is_empty() {
        return None;
    }
    let taken: Vec<&str> = existing.into_iter().map(str::trim).filter(|t| !t.is_empty()).collect();
    let is_taken = |cand: &str| taken.iter().any(|t| t.eq_ignore_ascii_case(cand));
    let first = with_fork_suffix(base, " (fork)");
    if !is_taken(&first) {
        return Some(first);
    }
    for n in 2.. {
        let cand = with_fork_suffix(base, &format!(" (fork {n})"));
        if !is_taken(&cand) {
            return Some(cand);
        }
    }
    unreachable!()
}

/// The title for a fork of `session` on `board`, adding `(fork)` (or `(fork 2)`, … when an active
/// session already has that title) so the copy stands apart from the original.
pub fn fork_title(session: &Session, board: &Board) -> Option<String> {
    let active = board.lanes.iter().flat_map(|l| &l.sessions).filter(|s| !s.archived).map(|s| s.title.as_str());
    fork_title_among(&session.title, &session.short_id, active)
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

/// A session with whose safety filter blocked what its reader found blocked (`Session::blocked`,
/// `blocked_replies`), as `provider` (the harnesses' `provider_of`) says by its harness and model. A
/// turn that ended on a block flags the session (`Session::flagged`), which then says that rather
/// than the replies it went on after.
pub fn settle_blocks(mut s: Session, provider: impl Fn(Harness, Option<&str>) -> Option<&'static str>) -> Session {
    let by = |s: &Session| provider(s.harness, s.model.as_deref()).map(String::from);
    if let Some(b) = s.blocked.take() {
        s.blocked = Some(Blocked { by: by(&s), ..b });
        s.blocked_replies = None;
        s.flagged = true;
    } else if let Some(r) = s.blocked_replies.take().filter(|r| r.times > 0) {
        s.blocked_replies = Some(BlockedReplies { by: by(&s), ..r });
    }
    s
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

/// A session's excerpt for an agent or a terminal, which show it once as it stands: the live time in
/// it (`{for:<ms>}`, which the windows count up themselves, format.ts `withTimes`) as it is at `now`.
pub fn excerpt_at(excerpt: &str, now: i64) -> String {
    let Some((before, rest)) = excerpt.split_once("{for:") else { return excerpt.to_string() };
    match rest.split_once('}').and_then(|(ms, after)| Some((ms.parse::<i64>().ok()?, after))) {
        Some((since, after)) => format!("{before}{}{after}", crate::exhausted::in_words(now - since)),
        None => excerpt.to_string(),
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
    fn a_block_that_ended_the_turn_flags_the_session_and_one_it_went_on_after_doesnt() {
        let google = |h: Harness, model: Option<&str>| (h == Harness::Antigravity && model == Some("gemini-4-neon")).then_some("Google");
        let settled = |blocked: bool, times: u32| {
            let s = Session {
                model: Some("gemini-4-neon".into()),
                blocked: blocked.then(|| Blocked { at: 50, said: "Blocked by Gemini's filters.".into(), by: None }),
                blocked_replies: Some(BlockedReplies { times, ..Default::default() }),
                ..Session::new(Harness::Antigravity, "antigravity", "a1")
            };
            settle_blocks(s, google)
        };
        let ended = settled(true, 5);
        assert_eq!((ended.flagged, ended.blocked_replies), (true, None));
        assert_eq!(ended.blocked, Some(Blocked { at: 50, said: "Blocked by Gemini's filters.".into(), by: Some("Google".into()) }));
        let went_on = settled(false, 2);
        assert_eq!((went_on.flagged, went_on.blocked), (false, None));
        assert_eq!(went_on.blocked_replies, Some(BlockedReplies { times: 2, by: Some("Google".into()), switched_to: None }));
        assert_eq!(settled(false, 0).blocked_replies, None);
        // Flagged by a turn before its last, it stays so.
        assert!(settle_blocks(Session { flagged: true, ..went_on }, google).flagged);
    }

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
    fn an_excerpts_live_time_goes_to_an_agent_in_words() {
        let now = 10 * 3_600_000;
        assert_eq!(excerpt_at(&stalled_excerpt(now - 131 * 60_000, None), now), "No activity for 2h 11m");
        assert_eq!(excerpt_at(&stalled_excerpt(now - 12 * 60_000, Some("atlas login")), now), "Stuck on `atlas login` for 12m");
        for said in ["Bash · `npm test`", "Edits `{for:x}`", "Reads {for:"] {
            assert_eq!(excerpt_at(said, now), said);
        }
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

    #[test]
    fn fork_title_adds_suffix_avoids_collisions_and_keeps_length_within_cap() {
        let sess = |id: &str, title: &str, archived: bool| Session {
            title: title.into(),
            archived,
            ..Session::new(Harness::Claude, "claude", id)
        };
        let board_of = |sessions: Vec<Session>| Board { lanes: vec![crate::fixtures::lane("/x", sessions)], ..Default::default() };

        // Normal title gets " (fork)".
        let orig = sess("aaaa1111", "Qdrant image 1.20.4 on Debian", false);
        assert_eq!(fork_title(&orig, &board_of(vec![orig.clone()])).as_deref(), Some("Qdrant image 1.20.4 on Debian (fork)"));

        // Second fork of the same session numbers past an active "(fork)" (case-insensitively).
        let first = sess("bbbb2222", "Qdrant image 1.20.4 on Debian (FORK)", false);
        assert_eq!(fork_title(&orig, &board_of(vec![orig.clone(), first.clone()])).as_deref(), Some("Qdrant image 1.20.4 on Debian (fork 2)"));

        // Forking a fork strips the existing "(fork)" / "(fork N)" / "(fork #N)" instead of stacking.
        let second = sess("cccc3333", "Qdrant image 1.20.4 on Debian (fork 2)", false);
        assert_eq!(fork_title(&first, &board_of(vec![orig.clone(), first.clone(), second.clone()])).as_deref(), Some("Qdrant image 1.20.4 on Debian (fork 3)"));
        assert_eq!(fork_title_among("Alpha (fork #1)", "aaaa1111", ["Alpha (fork #1)"]).as_deref(), Some("Alpha (fork)"));
        assert_eq!(fork_title_among("Alpha (fork) (fork)", "aaaa1111", ["Alpha (fork)"]).as_deref(), Some("Alpha (fork 2)"));

        // An archived fork does not block reusing "(fork)".
        let archived = sess("dddd4444", "Qdrant image 1.20.4 on Debian (fork)", true);
        assert_eq!(fork_title(&orig, &board_of(vec![orig.clone(), archived])).as_deref(), Some("Qdrant image 1.20.4 on Debian (fork)"));

        // "(fork)" in the middle of a title is left alone.
        assert_eq!(fork_title_among("Add (fork) support", "aaaa1111", []).as_deref(), Some("Add (fork) support (fork)"));

        // Untitled fallbacks and empty/marker-only titles return None.
        assert_eq!(fork_title_among("", "aaaa1111", []), None);
        assert_eq!(fork_title_among("   ", "aaaa1111", []), None);
        assert_eq!(fork_title_among("Session aaaa1111", "aaaa1111", []), None);
        assert_eq!(fork_title_among("(fork)", "aaaa1111", []), None);

        // Long titles are truncated so the "(fork)" suffix stays inside SESSION_TITLE_MAX and
        // survives session_title() intact.
        let long = "x".repeat(SESSION_TITLE_MAX);
        let forked = fork_title_among(&long, "aaaa1111", []).unwrap();
        assert_eq!(forked.chars().count(), SESSION_TITLE_MAX);
        assert!(forked.ends_with("… (fork)"), "{forked}");
        assert_eq!(session_title(&forked), forked);
    }
}
