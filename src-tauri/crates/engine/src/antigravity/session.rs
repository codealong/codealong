//! Builds a `Session` from an Antigravity `Conversation` and live process state using `board`'s
//! neutral `StatusFacts` ladder.

use super::{api_error_words, cli_command, cycled_modes, permission_mode, session_mode, Conversation, FailedOn, Process};
use crate::board::{self, StatusFacts, BACKGROUND_QUIET_MS};
use crate::config::AccountCfg;
use crate::model::{ApiError, Blocked, BlockedReplies, ConnectionLost, Harness, Session, SessionLimit, SignedOut, Status, Surface};
use crate::util::one_line;

/// An Antigravity conversation that says it's busy but hasn't changed for this long isn't.
const ANTIGRAVITY_STALE_MS: i64 = 30 * 60 * 1000;

/// An Antigravity conversation, from its summary and the end of its record. `process` is the
/// command line process that has it open, when one does, and `app_running` whether the hub
/// app's agent is up. A turn is under way only while what runs it is there: the command line's
/// conversation in its own process, the app's in the app's agent, which is taken to have gone
/// quiet when nothing has been written for a while. A step whose permission prompt is up needs
/// you. A turn that ended on an error says why, by the note it ended with: a lost connection
/// (which the engine may carry on, `engine::with_connections`), the account's quota, its sign-in
/// turned down (`engine::with_sign_ins` may carry that on), its provider's safety filter, or
/// anything else. The last two show as an error until it's seen.
#[cfg(test)]
pub fn antigravity_session(account: &AccountCfg, c: &Conversation, process: Option<&Process>, app_running: bool, seen_at: i64, now: i64) -> Option<Session> {
    antigravity_session_for(account, c, process, app_running, seen_at, now, false)
}

pub(crate) fn antigravity_session_for(account: &AccountCfg, c: &Conversation, process: Option<&Process>, app_running: bool, seen_at: i64, now: i64, hosted_turn: bool) -> Option<Session> {
    if !c.has_turns() && !hosted_turn {
        return None;
    }
    // Its latest step can be later than its summary says: another `agy` writes back older copies
    // of the row. The note a failed turn ended with is its latest step, read whether or not a
    // process has it.
    let written = [c.latest_step_at, c.failed.as_ref().map(|f| f.at)].into_iter().flatten().fold(c.last_modified, i64::max);
    let fresh = now - written < ANTIGRAVITY_STALE_MS;
    // Your prompt counts too: its terminal UI's log says it went in before a step or the row has
    // a time. One opened in a terminal and never prompted has neither (its row's time is gorm's
    // zero): there's nothing in it to read, and it has been there since its process began.
    let active = match written.max(c.last_input.unwrap_or(0)) {
        0 => process.and_then(|p| p.started).unwrap_or(0),
        at => at,
    };
    // While its process has the conversation, its summary is the process's word, unless another
    // `agy` that started since marked it idle; a step that runs or waits says so too, and a
    // terminal UI's log. A print run writes its summary only as it ends, so its record says
    // whether a turn is under way; an external ACP worker stays alive across idle/canceled/failed
    // turns, so it relies on its summary and steps rather than `tail.turn_open`.
    let under_way = match (c.cli, process) {
        (true, Some(p)) => c.running() || c.idled_by_another || c.step_under_way || (p.is_print() && c.tail.turn_open) || c.ui_turn_open(),
        (true, None) => false,
        (false, _) => c.running() && app_running,
    };
    // A command its turn left running in the background, whose result starts the agent again:
    // it waits on it, as a Claude session waits on its shell, until the command has done nothing
    // for `BACKGROUND_QUIET_MS`. Then it's left sitting there, and the turn is over.
    let background = c.background.as_ref().filter(|_| process.is_some());
    let left_running = background.is_some_and(|b| b.active_at.is_some_and(|t| now - t >= BACKGROUND_QUIET_MS));
    let news = written > seen_at;
    let base_facts = StatusFacts {
        force_idle: c.killed,
        needs: under_way && c.waiting,
        working: under_way && !left_running && (c.cli || fresh),
        unseen: news && written > c.last_input.unwrap_or(0),
        ..Default::default()
    };
    let active_turn = !base_facts.force_idle && (base_facts.needs || base_facts.working);
    let failed = c.failed.as_ref().filter(|_| !active_turn);
    let limit = failed.and_then(|f| match f.on {
        FailedOn::Quota { resets_at } => Some(SessionLimit { at: f.at, resets_at, ..SessionLimit::default() }),
        _ => None,
    });
    let connection_lost = failed.filter(|f| f.on == FailedOn::Connection).map(|f| ConnectionLost { at: f.at, continues: false });
    let signed_out = failed.filter(|f| f.on == FailedOn::SignIn).map(|f| SignedOut { at: f.at, said: f.said.clone(), continues: false, read_out: None });
    let blocked = failed.filter(|f| f.on == FailedOn::Blocked).map(|f| Blocked { at: f.at, said: f.said.clone(), by: None });
    // What went wrong, but for a quota's refusal, which is its limit, a sign-in's and a safety
    // filter's.
    let api_error = failed.filter(|f| !matches!(f.on, FailedOn::Quota { .. } | FailedOn::SignIn | FailedOn::Blocked)).map(|f| ApiError { at: f.at, said: api_error_words(&f.said).to_string() });
    // A lost connection or a sign-in turned down reads as a finished turn, as Claude Code's does: it
    // says so beside it.
    let facts = StatusFacts { error: failed.is_some_and(|f| !matches!(f.on, FailedOn::Connection | FailedOn::SignIn)), ..base_facts };
    let status = board::resolve_status(facts);
    let title = c.title.clone().or_else(|| c.preview.clone()).unwrap_or_else(|| "Antigravity conversation".to_string());
    let excerpt = match status {
        Status::Needs => c.tail.open.first().map(|call| call.asked()).or_else(|| Some("A step waits for you to allow it".to_string())),
        Status::Idle | Status::Unread if left_running => background.map(|b| board::left_running_excerpt(Some(&b.command))),
        Status::Working if background.is_some() => background.map(|b| board::waiting_on_background(Some(&b.command))),
        Status::Working => c.tail.last_tool.clone().or_else(|| c.preview.clone()),
        // What went wrong, where the reply before it would read as the turn's end.
        _ => failed.map(|f| one_line(&f.said, 140)).or_else(|| c.tail.last_text.clone()).or_else(|| c.preview.clone()),
    };
    // Its terminal, when it's the command line's own UI rather than a print run.
    let terminal = process.filter(|p| p.terminal).map(|p| p.pid);
    let action = match (c.cli, terminal) {
        (false, _) => "antigravity",
        (true, Some(_)) => "focus",
        (true, None) => "resume",
    };
    // The agent mode its terminal UI says it's in, where one has it open, or in the default one
    // what the tool permission asks: as the latest turn that went in that mode ran with it, else
    // as that UI started with it. And the modes Shift+Tab steps that UI through, which Codealong
    // can press there (cycle.rs). Otherwise the permissions its latest turn ran with, which the
    // agent mode it ran in went into.
    let agent = process.and(c.said.agent_mode.as_deref());
    let default = match agent {
        Some(_) if c.said.prompted_in_default(&c.id) && c.mode.is_some() => c.mode.clone(),
        Some(_) => c.said.default_turn.clone().or_else(|| c.said.tool_permission.as_deref().and_then(permission_mode)),
        None => c.mode.clone(),
    };
    let modes = match (terminal, agent) {
        (Some(_), Some(_)) => cycled_modes(default.as_ref()),
        _ => Vec::new(),
    };
    let mode = session_mode(default.as_ref(), agent).map(|m| match agent {
        Some(id) if !modes.is_empty() => m.with_id(id),
        _ => m,
    });
    let known = Session::new(Harness::from_config(&account.harness), &account.name, &c.id);
    Some(board::settle_blocks(board::finalize_session(
        Session {
            surface: if c.cli { Surface::Cli } else { Surface::App },
            live: matches!(status, Status::Working | Status::Needs) || process.is_some(),
            pid: terminal,
            cwd: c.cwd.clone().unwrap_or_default(),
            work: c.tail.work.clone(),
            reply_tail: c.tail.last_text_tail.clone(),
            reply_head: c.tail.last_text.clone(),
            // From its record: the preview is the conversation's title from agy 1.4 on.
            first_prompt: c.asked.clone().or_else(|| c.preview.clone()),
            started_at: c.started_at,
            // Waiting on what its turn left running since that turn ended.
            status_since: if status == Status::Working && background.is_none() { c.last_input } else { Some(active) },
            last_prompt_at: c.last_input.unwrap_or(active),
            last_activity: active,
            excerpt,
            background: background.map(|b| b.command.clone()),
            resume_command: c.cli.then(|| format!("{} --conversation {}", cli_command(account), c.id)),
            mode,
            modes,
            // Its level is part of the model's name, as `--model` takes it.
            model: c.model.clone(),
            queued_at: process.and_then(|_| c.said.queued.last().copied()),
            limit,
            connection_lost,
            signed_out,
            api_error,
            flagged: c.flagged,
            blocked,
            blocked_replies: Some(BlockedReplies { times: c.tail.blocked, ..Default::default() }),
            ..known
        },
        facts,
        &title,
        action,
    ), crate::harness::provider_of))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::antigravity::{Background, Call, Failed};
    use crate::board::session_headline;

    const NOW: i64 = 1_790_200_000_000;

    fn acct() -> AccountCfg {
        AccountCfg { name: "antigravity".into(), harness: "antigravity".into(), home: "~/.gemini/antigravity".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None }
    }

    #[test]
    fn maps_antigravity_statuses() {
        let a = acct();
        // The app's conversation, with a turn under way while the app's agent is up.
        let mut c = Conversation {
            id: "c1".into(),
            title: Some("Photo tools".into()),
            preview: Some("Tighten the photo tools".into()),
            cwd: Some("/r".into()),
            status: "cascade_run_status_running".into(),
            not_fully_idle: true,
            last_modified: NOW - 1_000,
            last_input: Some(NOW - 5_000),
            started_at: Some(NOW - 10_000),
            ..Default::default()
        };
        c.tail.last_tool = Some("Run command · `npm test`".into());
        c.tail.last_text = Some("The tests pass now.".into());
        let s = antigravity_session(&a, &c, None, true, 0, NOW).unwrap();
        assert_eq!((s.status, s.live, s.surface, s.started_at, s.excerpt.as_deref()), (Status::Working, true, Surface::App, Some(NOW - 10_000), Some("Run command · `npm test`")));
        assert_eq!(s.open_target, "s|antigravity:antigravity:c1|antigravity");
        assert_eq!((s.cwd.as_str(), s.resume_command.as_deref()), ("/r", None));
        // With the app quit nothing runs it, whatever its summary was left saying, and it goes
        // quiet when nothing has been written for a while.
        assert_eq!(antigravity_session(&a, &c, None, false, NOW, NOW).unwrap().status, Status::Idle);
        c.last_modified = NOW - ANTIGRAVITY_STALE_MS - 1;
        assert_eq!(antigravity_session(&a, &c, None, true, 0, NOW).unwrap().status, Status::Idle);
        c.last_modified = NOW - 1_000;
        // A step whose permission prompt is up needs you, and says what waits.
        c.waiting = true;
        c.tail.open = vec![Call { label: "Run command · `rm -rf build`".into(), ..Default::default() }];
        let s = antigravity_session(&a, &c, None, true, 0, NOW).unwrap();
        assert_eq!((s.status, s.excerpt.as_deref()), (Status::Needs, Some("Run command · `rm -rf build`")));
        assert_eq!(session_headline(&s).0, format!("`antigravity` asks for approval · {}", s.title));
        c.waiting = false;
        // Done: its reply is news until you've seen it, and nothing new since you wrote isn't
        // your turn.
        c.status = "cascade_run_status_idle".into();
        c.not_fully_idle = false;
        let s = antigravity_session(&a, &c, None, true, NOW - 2_000, NOW).unwrap();
        assert_eq!((s.status, s.live, s.excerpt.as_deref()), (Status::Unread, false, Some("The tests pass now.")));
        assert_eq!(antigravity_session(&a, &c, None, true, NOW, NOW).unwrap().status, Status::Idle);
        c.last_input = Some(NOW - 500);
        assert_eq!(antigravity_session(&a, &c, None, true, 0, NOW).unwrap().status, Status::Idle);
        c.killed = true;
        assert_eq!(antigravity_session(&a, &c, None, true, 0, NOW).unwrap().status, Status::Idle);
    }

    #[test]
    fn a_command_line_conversation_runs_while_its_process_has_it() {
        let a = acct();
        let c = Conversation { id: "c2".into(), cli: true, preview: Some("Fix the build".into()), status: "cascade_run_status_running".into(), not_fully_idle: true, last_modified: NOW - 2 * ANTIGRAVITY_STALE_MS, last_input: Some(NOW - 3 * ANTIGRAVITY_STALE_MS), ..Default::default() };
        // In its terminal UI: it works however long it's been quiet, and its tab is where it opens.
        let ui = Process { pid: 41, conversations: vec!["c2".into()], terminal: true, ..Process::default() };
        let s = antigravity_session(&a, &c, Some(&ui), false, 0, NOW).unwrap();
        assert_eq!((s.status, s.live, s.surface, s.pid), (Status::Working, true, Surface::Cli, Some(41)));
        assert_eq!((s.open_target.as_str(), s.resume_command.as_deref()), ("s|antigravity:antigravity:c2|focus", Some("agy --conversation c2")));
        // Another `agy` that starts marks its summary idle while the terminal UI goes on with the
        // turn: it still works, and a step that waits on you needs you. Once the turn is over
        // and no step runs, what it left is yours to read.
        let mut idled = Conversation { status: "cascade_run_status_idle".into(), not_fully_idle: false, idled_by_another: true, ..c.clone() };
        assert_eq!(antigravity_session(&a, &idled, Some(&ui), false, 0, NOW).unwrap().status, Status::Working);
        idled = Conversation { idled_by_another: false, step_under_way: true, waiting: true, ..idled };
        assert_eq!(antigravity_session(&a, &idled, Some(&ui), false, 0, NOW).unwrap().status, Status::Needs);
        idled.waiting = false;
        assert_eq!(antigravity_session(&a, &idled, Some(&ui), false, 0, NOW).unwrap().status, Status::Working);
        idled.step_under_way = false;
        assert_eq!(antigravity_session(&a, &idled, Some(&ui), false, 0, NOW).unwrap().status, Status::Unread);
        // Its terminal UI's log says it started a turn that no step has ended: it works while the
        // model thinks before its next step. A message typed meanwhile waits in the UI's queue.
        let mut told = idled.clone();
        told.said.prompted = Some(("c2".into(), NOW - 9_000));
        assert_eq!(antigravity_session(&a, &told, Some(&ui), false, 0, NOW).unwrap().status, Status::Working);
        told.said.queued = vec![NOW - 6_000, NOW - 4_000];
        let s = antigravity_session(&a, &told, Some(&ui), false, 0, NOW).unwrap();
        assert_eq!((s.status, s.queued_at), (Status::Working, Some(NOW - 4_000)));
        assert_eq!(antigravity_session(&a, &told, None, false, 0, NOW).unwrap().queued_at, None);
        // A step ended the turn, or Escape stopped it: what it left is yours to read, even when the
        // summary is an older copy from before your prompt, by when its latest step began.
        told.said.queued.clear();
        told.last_input = Some(NOW - 9_000);
        let ended = Conversation { turn_ended: true, latest_step_at: Some(NOW - 3_000), ..told.clone() };
        let s = antigravity_session(&a, &ended, Some(&ui), false, 0, NOW).unwrap();
        assert_eq!((s.status, s.status_since, s.last_activity), (Status::Unread, Some(NOW - 3_000), NOW - 3_000));
        assert_eq!(antigravity_session(&a, &Conversation { latest_step_at: None, ..ended.clone() }, Some(&ui), false, 0, NOW).unwrap().status, Status::Idle);
        assert_eq!(antigravity_session(&a, &ended, Some(&ui), false, NOW - 2_000, NOW).unwrap().status, Status::Idle);
        told.said.stopped = Some(NOW - 1_000);
        told.latest_step_at = Some(NOW - 3_000);
        assert_eq!(antigravity_session(&a, &told, Some(&ui), false, 0, NOW).unwrap().status, Status::Unread);
        // A print run has no terminal to show.
        let print = Process { terminal: false, ..ui.clone() };
        let s = antigravity_session(&a, &c, Some(&print), false, 0, NOW).unwrap();
        assert_eq!((s.status, s.live, s.pid, s.open_target.as_str()), (Status::Working, true, None, "s|antigravity:antigravity:c2|resume"));
        // A print run that goes on with an old conversation leaves its summary as it was until
        // it ends: its record says a turn is under way, and that it's over.
        let mut resumed = Conversation { status: "cascade_run_status_idle".into(), not_fully_idle: false, ..c.clone() };
        resumed.tail.turn_open = true;
        assert_eq!(antigravity_session(&a, &resumed, Some(&print), false, 0, NOW).unwrap().status, Status::Working);
        resumed.tail.turn_open = false;
        assert_eq!(antigravity_session(&a, &resumed, Some(&print), false, NOW, NOW).unwrap().status, Status::Idle);
        // Its process gone mid-turn (killed, a closed tab), its summary still says running: it
        // isn't, and what it left is yours to read.
        let s = antigravity_session(&a, &c, None, true, 0, NOW).unwrap();
        assert_eq!((s.status, s.live), (Status::Unread, false));
        // An account with a command of its own resumes with it.
        let own = AccountCfg { command: Some("agy --sandbox".into()), ..a.clone() };
        assert_eq!(antigravity_session(&own, &c, None, false, 0, NOW).unwrap().resume_command.as_deref(), Some("agy --sandbox --conversation c2"));
    }

    #[test]
    fn a_command_line_conversation_waits_on_what_its_turn_left_running_until_it_sits_still() {
        const MIN: i64 = 60_000;
        let a = acct();
        let ui = Process { pid: 41, conversations: vec!["c6".into()], terminal: true, ..Process::default() };
        let ended = NOW - 20 * MIN;
        let mut c = Conversation { id: "c6".into(), cli: true, status: "cascade_run_status_idle".into(), not_fully_idle: true, turn_ended: true, step_under_way: true, latest_step_at: Some(ended), last_modified: ended, last_input: Some(NOW - 21 * MIN), ..Default::default() };
        c.tail.last_tool = Some("Run command · `npm test && scripts/land.sh`".into());
        c.tail.last_text = Some("Committed, and landing it. Waiting for CI.".into());
        let build = |active_at| Background { command: "npm test && scripts/land.sh".into(), active_at };
        // While the command does something, or before it's been looked at, the session waits on
        // it, since its turn ended.
        for active_at in [Some(NOW - 2 * MIN), None] {
            let s = antigravity_session(&a, &Conversation { background: Some(build(active_at)), ..c.clone() }, Some(&ui), false, 0, NOW).unwrap();
            assert_eq!((s.status, s.excerpt.as_deref(), s.background.as_deref()), (Status::Working, Some("Waiting on `npm test && scripts/land.sh`"), Some("npm test && scripts/land.sh")));
            assert_eq!(s.status_since, Some(ended));
            assert!(s.left_running() && !crate::harness::turn_running(&s), "no turn to stop");
        }
        // Still for `BACKGROUND_QUIET_MS`, it's left sitting there: the turn's reply is yours to
        // read, and then it's idle, still with the command.
        c.background = Some(build(Some(NOW - BACKGROUND_QUIET_MS)));
        let s = antigravity_session(&a, &c, Some(&ui), false, 0, NOW).unwrap();
        assert_eq!((s.status, s.excerpt.as_deref(), s.background.as_deref(), s.live), (Status::Unread, Some("Left running · `npm test && scripts/land.sh`"), Some("npm test && scripts/land.sh"), true));
        let s = antigravity_session(&a, &c, Some(&ui), false, NOW - MIN, NOW).unwrap();
        assert_eq!((s.status, s.excerpt.as_deref()), (Status::Idle, Some("Left running · `npm test && scripts/land.sh`")));
        // With its process gone, so is the command.
        let s = antigravity_session(&a, &c, None, false, NOW - MIN, NOW).unwrap();
        assert_eq!((s.status, s.background), (Status::Idle, None));
        // Without one, a step running on with the turn over is working, as it was.
        let s = antigravity_session(&a, &Conversation { background: None, ..c.clone() }, Some(&ui), false, 0, NOW).unwrap();
        assert_eq!((s.status, s.excerpt.as_deref(), s.background), (Status::Working, Some("Run command · `npm test && scripts/land.sh`"), None));
    }

    #[test]
    fn a_command_line_conversation_never_prompted_stays_off_the_board_until_prompted() {
        const HOUR: i64 = 3_600_000;
        let a = acct();
        let c = Conversation { id: "c5".into(), cli: true, title: Some("Meadow scratch".into()), status: "cascade_run_status_idle".into(), ..Default::default() };
        let ui = Process { pid: 41, conversations: vec!["c5".into()], terminal: true, started: Some(NOW - 16 * HOUR), ..Process::default() };
        assert!(antigravity_session(&a, &c, Some(&ui), false, 0, NOW).is_none());
        // `/rename` writes the new title into both `title` and `preview`; with zero steps that
        // still has no turn evidence.
        let renamed = Conversation { preview: Some("Meadow scratch".into()), ..c.clone() };
        assert!(antigravity_session(&a, &renamed, Some(&ui), false, 0, NOW).is_none());
        // A prompt goes in, as its log says, before a step or the row has a time: it appears and
        // works from then.
        let mut told = c.clone();
        (told.said.prompted, told.last_input) = (Some(("c5".into(), NOW - 1_000)), Some(NOW - 1_000));
        let s = antigravity_session(&a, &told, Some(&ui), false, 0, NOW).unwrap();
        assert_eq!((s.status, s.last_activity, s.last_prompt_at), (Status::Working, NOW - 1_000, NOW - 1_000));
    }

    #[test]
    fn an_antigravity_turn_that_failed_says_why() {
        let a = acct();
        let ui = Process { pid: 41, conversations: vec!["c3".into()], terminal: true, ..Process::default() };
        let mut c = Conversation { id: "c3".into(), cli: true, status: "cascade_run_status_idle".into(), last_modified: NOW - 1_000, last_input: Some(NOW - 60_000), ..Default::default() };
        c.tail.last_text = Some("Running the browser checks now; I'll proceed once they finish.".into());
        let failed = |on: FailedOn, said: &str| Some(Failed { on, at: NOW - 1_000, said: said.into() });

        // A lost connection: a finished turn, which the engine may carry on, saying what failed.
        c.failed = failed(FailedOn::Connection, "Its request to the API failed: broken pipe");
        let s = antigravity_session(&a, &c, Some(&ui), false, 0, NOW).unwrap();
        assert_eq!((s.status, s.connection_lost, s.limit.is_some()), (Status::Unread, Some(ConnectionLost { at: NOW - 1_000, continues: false }), false));
        assert_eq!((s.live, s.excerpt.as_deref()), (true, Some("Its request to the API failed: broken pipe")));
        // The quota: stopped at its limit until it lifts, which waits on you.
        c.failed = failed(FailedOn::Quota { resets_at: Some(NOW + 8_000_000) }, "Individual quota reached.");
        let s = antigravity_session(&a, &c, Some(&ui), false, 0, NOW).unwrap();
        assert_eq!((s.status, s.connection_lost.is_some()), (Status::Error, false));
        assert_eq!(s.limit, Some(SessionLimit { at: NOW - 1_000, resets_at: Some(NOW + 8_000_000), ..SessionLimit::default() }));
        assert_eq!(session_headline(&s).0, format!("`antigravity` hit its usage limit · {}", s.title));
        // Its sign-in turned down: a finished turn that says so, which the engine may carry on once
        // the account reads signed in, rather than an error left for you.
        c.failed = failed(FailedOn::SignIn, "UNAUTHENTICATED (code 401): Request is missing required authentication credential");
        let s = antigravity_session(&a, &c, Some(&ui), false, 0, NOW).unwrap();
        assert_eq!((s.status, s.api_error.is_some(), s.connection_lost.is_some()), (Status::Unread, false, false));
        assert_eq!(s.signed_out, Some(SignedOut { at: NOW - 1_000, said: "UNAUTHENTICATED (code 401): Request is missing required authentication credential".into(), continues: false, read_out: None }));
        // Anything else is an error until it's seen, in its own words.
        c.failed = failed(FailedOn::Other, "NOT_FOUND (code 404): models/barium-b-agy is not found");
        let s = antigravity_session(&a, &c, Some(&ui), false, 0, NOW).unwrap();
        assert_eq!((s.status, s.limit.is_none(), s.excerpt.as_deref()), (Status::Error, true, Some("NOT_FOUND (code 404): models/barium-b-agy is not found")));
        assert_eq!(antigravity_session(&a, &c, Some(&ui), false, NOW, NOW).unwrap().status, Status::Idle);
        // Its provider's safety filter: an error that says whose, which flags it and isn't one to try
        // again at a click.
        let other = c.failed.replace(Failed { on: FailedOn::Blocked, at: NOW - 1_000, said: "This request was blocked by Gemini's filters.".into() });
        (c.flagged, c.tail.blocked) = (true, 4);
        c.model = Some("gemini-4-neon-xhigh".into());
        let s = antigravity_session(&a, &c, Some(&ui), false, 0, NOW).unwrap();
        assert_eq!((s.status, s.flagged, s.api_error.is_some(), s.blocked_replies.is_some()), (Status::Error, true, false, false));
        assert_eq!(s.blocked, Some(Blocked { at: NOW - 1_000, by: Some("Google".into()), said: "This request was blocked by Gemini's filters.".into() }));
        // Four blocked that it went on from flag nothing.
        (c.failed, c.flagged) = (None, false);
        let s = antigravity_session(&a, &c, Some(&ui), false, 0, NOW).unwrap();
        assert_eq!((s.flagged, s.blocked.is_some(), s.blocked_replies), (false, false, Some(BlockedReplies { by: Some("Google".into()), times: 4, switched_to: None })));
        (c.failed, c.tail.blocked) = (other, 0);
        // Its terminal closed, and another `agy` put back an older copy of its row: the note says
        // when it failed, which you haven't seen.
        let restored = Conversation { last_modified: NOW - 30_000, ..c.clone() };
        let s = antigravity_session(&a, &restored, None, false, NOW - 20_000, NOW).unwrap();
        assert_eq!((s.status, s.last_activity), (Status::Error, NOW - 1_000));
        // Sent something since, it works again, and the failure is behind it.
        c.status = "cascade_run_status_running".into();
        let s = antigravity_session(&a, &c, Some(&ui), false, 0, NOW).unwrap();
        assert_eq!((s.status, s.limit, s.connection_lost, s.signed_out), (Status::Working, None, None, None));
    }

    #[test]
    fn an_external_acp_worker_tracks_live_and_waiting_without_sticking_on_canceled_turns() {
        let a = acct();
        let acp = Process { pid: 80_485, conversations: vec!["c7".into()], terminal: false, acp: true, ..Process::default() };
        let mut c = Conversation {
            id: "c7".into(),
            cli: true,
            title: Some("Agent Thread Tools Layout".into()),
            status: "cascade_run_status_running".into(),
            not_fully_idle: true,
            step_under_way: true,
            waiting: true,
            last_modified: NOW - 1_000,
            last_input: Some(NOW - 5_000),
            ..Default::default()
        };
        c.tail.open = vec![Call { label: "Run command · `find apps/server/src`".into(), ..Default::default() }];
        c.tail.turn_open = true;

        // Waiting on approval in an external ACP host: Needs you, live, no terminal pid.
        let s = antigravity_session(&a, &c, Some(&acp), false, 0, NOW).unwrap();
        assert_eq!((s.status, s.live, s.pid, s.open_target.as_str()), (Status::Needs, true, None, "s|antigravity:antigravity:c7|resume"));
        assert_eq!(s.excerpt.as_deref(), Some("Run command · `find apps/server/src`"));

        // Running (no step waiting): Working, live.
        c.waiting = false;
        assert_eq!(antigravity_session(&a, &c, Some(&acp), false, 0, NOW).unwrap().status, Status::Working);

        // Canceled or failed while the ACP worker stays alive: `transcript_full.jsonl` never gets
        // the canceled/error step so `tail.turn_open` stays true, yet the session must not stick
        // in Working once summary is idle and `step_under_way` is false.
        c.status = "cascade_run_status_idle".into();
        c.not_fully_idle = false;
        c.step_under_way = false;
        c.turn_ended = true;
        let s = antigravity_session(&a, &c, Some(&acp), false, 0, NOW).unwrap();
        assert_eq!((s.status, s.live), (Status::Unread, true));
        c.failed = Some(Failed { on: FailedOn::Other, at: NOW - 500, said: "API error".into() });
        let s = antigravity_session(&a, &c, Some(&acp), false, 0, NOW).unwrap();
        assert_eq!((s.status, s.live), (Status::Error, true));

        // Worker exits: no longer live.
        c.failed = None;
        let s = antigravity_session(&a, &c, None, false, NOW, NOW).unwrap();
        assert_eq!((s.status, s.live), (Status::Idle, false));
    }
}
