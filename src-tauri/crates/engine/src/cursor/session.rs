//! Builds a `Session` from a Cursor `Chat` and live process/terminal prompt state using `board`'s
//! neutral `StatusFacts` ladder.

use super::{cli_command, Asked, Chat, Process};
use crate::board::{self, StatusFacts};
use crate::config::AccountCfg;
use crate::model::{Harness, Session, Status, Surface};

/// A Cursor chat the app says is generating but hasn't written for this long isn't: the app
/// writes a running chat's composerData every 30 seconds, so this is long past a slow call.
const CURSOR_STALE_MS: i64 = 10 * 60 * 1000;
/// A Cursor command line that hasn't written its chat this long after it started waits on what
/// it asks first, in its terminal: it writes its chat within a few seconds otherwise.
const CURSOR_STARTING_MS: i64 = 20 * 1000;

/// Whether the turn a command line chat's transcript leaves open is one `p`, the process that has
/// the chat, is taking. One left open before that process began isn't: what ran it ended partway
/// (its terminal closed on it), so its end was never written, and the chat was resumed since,
/// where it waits at its box. Resuming writes the chat's database but not its transcript, and a
/// reviewer resumed so read as working for as long as its tab stayed open (2026-11-10). A turn of
/// the process's own is in the transcript within moments of its prompt, and one it was started
/// on counts until then, for as long as a start takes.
pub fn cursor_turn_under_way(c: &Chat, p: &Process, now: i64) -> bool {
    if !c.tail.turn_open {
        return false;
    }
    match p.started.zip(c.transcript_at) {
        Some((started, written)) => written >= started || (p.prompt.is_some() && now - started < CURSOR_STARTING_MS),
        None => true,
    }
}

/// A Cursor chat, from its record and the end of its messages. `process` is the command line
/// process that has a command line chat open, when one does, and `app_running` whether the app
/// is. The app's chat is under way while the app says it's generating and the app is there to
/// do it: one generating when the app quit says so until the app opens it again. Something to
/// allow or answer needs you; the command line writes nothing down while its prompt is up, so
/// its chats never show so, but one that hasn't written its chat a while after it started waits
/// on what it asks first (`Chat::unwritten`). A turn that ended on an error shows as one until
/// it's seen.
/// `asked`: the permission prompt a command line chat's terminal shows, which nothing else says
/// (`cursor::Asked`).
pub fn cursor_session(account: &AccountCfg, c: &Chat, process: Option<&Process>, asked: Option<&Asked>, app_running: bool, seen_at: i64, now: i64) -> Option<Session> {
    let prompted_unwritten = c.unwritten && process.is_some_and(|p| !p.terminal || p.prompt.is_some());
    let under_way = match (c.cli, process) {
        // Its database comes a few seconds before its transcript has the prompt it was started
        // on, which it's taking a turn on all the same: for as long as a start takes, at most.
        (true, Some(p)) => cursor_turn_under_way(c, p, now) || !p.terminal || prompted_unwritten || (p.prompt.is_some() && c.tail.first_prompt.is_none() && now - c.created_at < CURSOR_STARTING_MS),
        (true, None) => false,
        (false, _) => c.generating() && app_running && now - c.last_updated < CURSOR_STALE_MS,
    };
    let held_up = prompted_unwritten && process.is_some_and(|p| p.terminal) && now - c.created_at >= CURSOR_STARTING_MS;
    let asked = asked.filter(|_| c.cli && under_way);
    let waiting = held_up || asked.is_some() || under_way && !c.cli && (c.blocking || c.tail.open.iter().any(|call| call.waits));
    if !c.has_turns() && !under_way && !waiting {
        return None;
    }
    let news = c.last_updated > seen_at;
    let facts = StatusFacts {
        needs: waiting,
        working: under_way,
        unseen: news && (c.tail.error.is_some() || c.last_updated > c.tail.last_prompt_at.unwrap_or(0)),
        error: c.tail.error.is_some(),
        ..Default::default()
    };
    let status = board::resolve_status(facts);
    let title = c.title.clone().or_else(|| c.tail.first_prompt.clone()).unwrap_or_else(|| "Cursor chat".to_string());
    let excerpt = match status {
        Status::Needs if held_up => Some("Cursor asks something in its terminal before it starts".to_string()),
        Status::Needs if asked.is_some() => asked.map(|a| a.label()),
        Status::Needs => c.tail.open.iter().find(|call| call.waits).or(c.tail.open.first()).map(|call| call.label.clone()).or_else(|| Some("Something waits for you in Cursor".to_string())),
        Status::Working => c.tail.last_tool.clone().or_else(|| c.tail.first_prompt.clone()),
        Status::Error => c.tail.error.clone(),
        _ => c.tail.last_text.clone().or_else(|| c.tail.first_prompt.clone()),
    };
    // Its terminal, when it's the command line's own UI rather than a print run.
    let terminal = process.filter(|p| p.terminal).map(|p| p.pid);
    let action = match (c.cli, terminal) {
        (false, _) => "cursor",
        (true, Some(_)) => "focus",
        (true, None) => "resume",
    };
    let known = Session::new(Harness::from_config(&account.harness), &account.name, &c.id);
    let last_prompt_at = c.tail.last_prompt_at.unwrap_or(c.created_at);
    Some(board::finalize_session(
        Session {
            surface: if c.cli { Surface::Cli } else { Surface::App },
            live: under_way || process.is_some(),
            pid: terminal,
            cwd: c.cwd.clone().unwrap_or_default(),
            work: c.tail.work.clone(),
            reply_tail: c.tail.last_text_tail.clone(),
            reply_head: c.tail.last_text.clone(),
            first_prompt: c.tail.first_prompt.clone(),
            started_at: Some(c.created_at).filter(|t| *t > 0),
            status_since: if under_way { Some(last_prompt_at) } else { Some(c.said_at()) },
            last_prompt_at,
            last_activity: c.last_updated,
            excerpt,
            branch: c.branch.clone(),
            model: c.model.clone(),
            effort: c.effort.clone(),
            archived: c.archived,
            resume_command: (c.cli && !c.unwritten).then(|| format!("{} --resume {}", cli_command(account), c.id)),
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
    use crate::cursor::Call;

    const NOW: i64 = 1_790_200_000_000;

    fn acct() -> AccountCfg {
        AccountCfg { name: "cursor".into(), harness: "cursor".into(), home: "~/.cursor".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None }
    }

    #[test]
    fn maps_cursor_statuses() {
        let a = acct();
        // The app's chat, generating while the app is up.
        let mut c = Chat { id: "c1".into(), title: Some("Fix the build".into()), cwd: Some("/r".into()), status: "generating".into(), created_at: NOW - 9_000, last_updated: NOW - 1_000, model: Some("gpt-5.5".into()), branch: Some("fix".into()), messages: 4, ..Default::default() };
        c.tail.last_tool = Some("Run · `cargo test`".into());
        c.tail.last_text = Some("The tests pass now.".into());
        c.tail.last_prompt_at = Some(NOW - 5_000);
        let s = cursor_session(&a, &c, None, None, true, 0, NOW).unwrap();
        assert_eq!((s.status, s.live, s.surface, s.excerpt.as_deref()), (Status::Working, true, Surface::App, Some("Run · `cargo test`")));
        assert_eq!((s.open_target.as_str(), s.resume_command.as_deref(), s.status_since), ("s|cursor:cursor:c1|cursor", None, Some(NOW - 5_000)));
        assert_eq!((s.model.as_deref(), s.branch.as_deref(), s.cwd.as_str()), (Some("gpt-5.5"), Some("fix"), "/r"));
        // With the app quit, or nothing written for a long while, nothing runs it, whatever the
        // app left saying.
        assert_eq!(cursor_session(&a, &c, None, None, false, 0, NOW).unwrap().status, Status::Unread);
        c.last_updated = NOW - CURSOR_STALE_MS - 1;
        assert!(!cursor_session(&a, &c, None, None, true, 0, NOW).unwrap().live);
        c.last_updated = NOW - 1_000;
        // A call waiting to be allowed needs you, and says what waits.
        c.blocking = true;
        c.tail.open = vec![Call { label: "Run · `rm -rf target`".into(), open: true, waits: true, ..Default::default() }];
        let s = cursor_session(&a, &c, None, None, true, 0, NOW).unwrap();
        assert_eq!((s.status, s.excerpt.as_deref()), (Status::Needs, Some("Run · `rm -rf target`")));
        assert_eq!(session_headline(&s).0, format!("`cursor` asks for approval · {}", s.title));
        // Waiting is only while it runs: an aborted chat often keeps the app's flag.
        c.status = "aborted".into();
        assert_eq!(cursor_session(&a, &c, None, None, true, NOW, NOW).unwrap().status, Status::Idle);
        c.blocking = false;
        c.tail.open.clear();
        // Done: its reply is news until you've seen it; an error says so until then.
        c.status = "completed".into();
        let s = cursor_session(&a, &c, None, None, true, NOW - 2_000, NOW).unwrap();
        assert_eq!((s.status, s.live, s.excerpt.as_deref()), (Status::Unread, false, Some("The tests pass now.")));
        assert_eq!(cursor_session(&a, &c, None, None, true, NOW, NOW).unwrap().status, Status::Idle);
        c.tail.error = Some("Connection failed".into());
        let s = cursor_session(&a, &c, None, None, true, NOW - 2_000, NOW).unwrap();
        assert_eq!((s.status, s.excerpt.as_deref()), (Status::Error, Some("Connection failed")));
        c.archived = true;
        assert!(cursor_session(&a, &c, None, None, true, 0, NOW).unwrap().archived);
    }

    #[test]
    fn a_cursor_command_line_chat_runs_while_its_process_has_it() {
        let a = acct();
        let mut c = Chat { id: "c2".into(), cli: true, title: Some("Fix the build".into()), created_at: NOW - 9_000, last_updated: NOW - 2_000, ..Default::default() };
        c.tail.first_prompt = Some("Fix the build".into());
        c.tail.turn_open = true;
        let ui = Process { pid: 41, chat: Some("c2".into()), terminal: true, prompt: None, started: None };
        let s = cursor_session(&a, &c, Some(&ui), None, false, 0, NOW).unwrap();
        assert_eq!((s.status, s.live, s.surface, s.pid), (Status::Working, true, Surface::Cli, Some(41)));
        assert_eq!((s.open_target.as_str(), s.resume_command.as_deref()), ("s|cursor:cursor:c2|focus", Some("cursor-agent --resume c2")));
        // Its terminal shows a permission prompt, which nothing else says: it waits on you, as an
        // approval and not a question of its reply's.
        let asked = Asked { question: "Allow this web search?".into(), what: "🔍 Web Search: northwind traders".into(), why: None, always: None, tells: false, waiting: 1 };
        let s = cursor_session(&a, &c, Some(&ui), Some(&asked), false, 0, NOW).unwrap();
        assert_eq!((s.status, s.asks, s.excerpt.as_deref()), (Status::Needs, false, Some("Web search · northwind traders")));
        assert_eq!(session_headline(&s).0, "`cursor` asks for approval · Fix the build");
        // At its prompt, its turn over: still running, and yours to read.
        c.tail.turn_open = false;
        let s = cursor_session(&a, &c, Some(&ui), None, false, 0, NOW).unwrap();
        assert_eq!((s.status, s.live), (Status::Unread, true));
        // A print run has no terminal to show, and works until it ends.
        let print = Process { terminal: false, ..ui.clone() };
        let s = cursor_session(&a, &c, Some(&print), None, false, 0, NOW).unwrap();
        assert_eq!((s.status, s.pid, s.open_target.as_str()), (Status::Working, None, "s|cursor:cursor:c2|resume"));
        // Gone: what it left is yours to read, and a new terminal resumes it.
        let s = cursor_session(&a, &c, None, None, true, 0, NOW).unwrap();
        assert_eq!((s.status, s.live, s.open_target.as_str()), (Status::Unread, false, "s|cursor:cursor:c2|resume"));
        // At rest since its transcript's last write: a mode switched later writes only its
        // database, which is activity but no new status.
        let switched = Chat { last_updated: NOW - 1_000, transcript_at: Some(NOW - 2_000), ..c.clone() };
        let s = cursor_session(&a, &switched, None, None, true, 0, NOW).unwrap();
        assert_eq!((s.status_since, s.last_activity), (Some(NOW - 2_000), NOW - 1_000));
        // Started on a prompt, with its chat not written yet: starting, then waiting on what it
        // asks first in its terminal, where it's opened, and with no chat to resume.
        let review = Chat { id: "c3".into(), cli: true, unwritten: true, created_at: NOW - 5_000, last_updated: NOW - 5_000, ..Default::default() };
        let ui = Process { pid: 42, chat: Some("c3".into()), terminal: true, prompt: Some("Review pull request #7".into()), started: None };
        let s = cursor_session(&a, &review, Some(&ui), None, false, 0, NOW).unwrap();
        assert_eq!((s.status, s.live, s.pid, s.resume_command.as_deref()), (Status::Working, true, Some(42), None));
        let s = cursor_session(&a, &review, Some(&ui), None, false, 0, NOW + CURSOR_STARTING_MS).unwrap();
        assert_eq!((s.status, s.excerpt.as_deref(), s.open_target.as_str()), (Status::Needs, Some("Cursor asks something in its terminal before it starts"), "s|cursor:cursor:c3|focus"));
        assert_eq!(session_headline(&s).0, "`cursor` asks for approval · Cursor chat");
        // An interactive terminal started with no prompt stays off the board.
        let unprompted = Process { prompt: None, ..ui.clone() };
        assert!(cursor_session(&a, &review, Some(&unprompted), None, false, 0, NOW).is_none());
        assert!(cursor_session(&a, &review, Some(&unprompted), None, false, 0, NOW + CURSOR_STARTING_MS).is_none());
        // A print run asks nothing: it works until it writes its chat.
        let s = cursor_session(&a, &review, Some(&Process { terminal: false, ..ui.clone() }), None, false, 0, NOW + CURSOR_STARTING_MS).unwrap();
        assert_eq!(s.status, Status::Working);
        // Written, before its transcript has the prompt it was started on: at work on it. Started
        // with none (or once the start window lapses with nothing written), it stays off the board.
        let written = Chat { unwritten: false, ..review.clone() };
        assert_eq!(cursor_session(&a, &written, Some(&ui), None, false, 0, NOW).unwrap().status, Status::Working);
        assert!(cursor_session(&a, &written, Some(&unprompted), None, false, 0, NOW).is_none());
        assert!(cursor_session(&a, &written, Some(&ui), None, false, NOW, NOW + CURSOR_STARTING_MS).is_none());
    }

    /// A reviewer's terminal was closed with its turn under way, so its transcript never got the
    /// turn's end; resumed the next day, the chat sat at its box and read as working for as long
    /// as its tab stayed open (2026-11-10). The turn the transcript leaves open isn't the
    /// process's that resumed it: that one began after the transcript was last written.
    #[test]
    fn a_cursor_chat_resumed_after_its_turn_was_cut_off_waits_at_its_box() {
        let a = acct();
        const HOUR: i64 = 3_600_000;
        // The transcript stopped an hour ago; resuming touched only the chat's database, a minute ago.
        let mut cut = Chat { id: "c4".into(), cli: true, title: Some("Review PR 7".into()), created_at: NOW - 2 * HOUR, last_updated: NOW - 60_000, transcript_at: Some(NOW - HOUR), ..Default::default() };
        cut.tail.turn_open = true;
        cut.tail.last_prompt_at = Some(NOW - HOUR - 60_000);
        let resumed = Process { pid: 43, chat: Some("c4".into()), terminal: true, prompt: None, started: Some(NOW - 61_000) };
        let s = cursor_session(&a, &cut, Some(&resumed), None, false, 0, NOW).unwrap();
        assert_eq!((s.status, s.live, s.pid), (Status::Unread, true, Some(43)));
        assert_eq!(cursor_session(&a, &cut, Some(&resumed), None, false, NOW, NOW).unwrap().status, Status::Idle, "seen");
        // A prompt its terminal showed before isn't its wait now.
        let asked = Asked { question: "Allow this web search?".into(), what: "🔍 Web Search: northwind traders".into(), why: None, always: None, tells: false, waiting: 1 };
        assert_eq!(cursor_session(&a, &cut, Some(&resumed), Some(&asked), false, NOW, NOW).unwrap().status, Status::Idle);
        // Sent a prompt, it writes its transcript within moments: at work on a turn of its own.
        let prompted = Chat { last_updated: NOW - 1_000, transcript_at: Some(NOW - 1_000), ..cut.clone() };
        assert_eq!(cursor_session(&a, &prompted, Some(&resumed), None, false, 0, NOW).unwrap().status, Status::Working);
        // Resumed on a prompt (a review's next round), it's at work from the start, for as long
        // as a start takes without the transcript saying so.
        let on_prompt = Process { prompt: Some("It has new commits".into()), started: Some(NOW - 5_000), ..resumed.clone() };
        assert_eq!(cursor_session(&a, &cut, Some(&on_prompt), None, false, 0, NOW).unwrap().status, Status::Working);
        assert_eq!(cursor_session(&a, &cut, Some(&on_prompt), None, false, NOW + CURSOR_STARTING_MS, NOW + CURSOR_STARTING_MS).unwrap().status, Status::Idle);
        // One that has run since before its transcript's last write is taking that turn, and a
        // process whose start the kernel doesn't say is taken to be.
        let since = Process { started: Some(NOW - 2 * HOUR), ..resumed.clone() };
        assert_eq!(cursor_session(&a, &cut, Some(&since), None, false, 0, NOW).unwrap().status, Status::Working);
        assert_eq!(cursor_session(&a, &cut, Some(&Process { started: None, ..resumed.clone() }), None, false, 0, NOW).unwrap().status, Status::Working);
        // A print run works until it ends, whatever its transcript says.
        assert_eq!(cursor_session(&a, &cut, Some(&Process { terminal: false, ..resumed }), None, false, 0, NOW).unwrap().status, Status::Working);
    }

    #[test]
    fn cursor_cli_visibility_uses_has_conversation_not_transcript_mtime() {
        let a = acct();
        // Zero-byte transcript on disk (`transcript_at: Some`, empty tail) with `hasConversation: false`
        // must not become Unread or appear on the board.
        let zero_byte = Chat {
            id: "c-zero-byte".into(),
            cli: true,
            title: Some("Meadow scratch".into()),
            created_at: NOW - 5_000,
            last_updated: NOW - 2_000,
            has_conversation: Some(false),
            transcript_at: Some(NOW - 2_000),
            ..Default::default()
        };
        assert!(cursor_session(&a, &zero_byte, None, None, false, 0, NOW).is_none());
        // Completed chat on a separate CURSOR_CONFIG_DIR account (`hasConversation: true`, transcript
        // lives under CURSOR_DATA_DIR so not found locally) remains visible.
        let completed = Chat {
            id: "c-remote-data".into(),
            cli: true,
            title: Some("Draft release notes".into()),
            created_at: NOW - 60_000,
            last_updated: NOW - 10_000,
            has_conversation: Some(true),
            transcript_at: None,
            ..Default::default()
        };
        let s = cursor_session(&a, &completed, None, None, false, 0, NOW).unwrap();
        assert_eq!(s.status, Status::Unread);
    }
}
