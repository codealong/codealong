//! Builds a `Session` and background terminal tasks from a Codex `ThreadInfo` using `board`'s
//! neutral `StatusFacts` ladder.

use super::rollout::{format_sleep_duration, SleepCall};
use super::ThreadInfo;
use crate::board::{self, StatusFacts, TASK_ENDED_SHOWN_MS};
use crate::config::AccountCfg;
use crate::model::{BackgroundTask, Blocked, ConnectionLost, ContextUse, Harness, OriginHow, Session, SessionOrigin, Status, Surface};
use crate::util::DAY_MS;

/// A Codex turn with no events for this long is treated as interrupted.
const CODEX_STALE_MS: i64 = 15 * 60 * 1000;

/// What a Codex thread runs in background terminals, for its list (`Session::tasks`): the
/// commands its rollout says still run, while a Codex process has the thread loaded (`held`) and
/// they started since it took the thread up as far as that's known (`since`, codex/reader.rs
/// `terminals_since`), then those that ended in the last few minutes (`TASK_ENDED_SHOWN_MS`),
/// oldest first in each. Terminals go with the process that ran them, which may write no end for
/// them as it goes: one nothing holds runs none, and one another process took up runs none of the
/// earlier one's.
pub fn codex_tasks(th: &ThreadInfo, held: Option<bool>, since: Option<i64>, now: i64) -> Vec<BackgroundTask> {
    let t = &th.terminals;
    let running = t.running.iter().filter(|r| held != Some(false) && since.map_or(true, |since| r.at >= since));
    let ended = t.ended.iter().filter(|e| e.ended.as_ref().is_some_and(|(at, _, _)| now - at < TASK_ENDED_SHOWN_MS));
    running
        .chain(ended)
        .map(|r| BackgroundTask {
            id: r.id.clone(),
            command: r.command.clone(),
            started_at: r.at,
            ended_at: r.ended.as_ref().map(|(at, _, _)| *at),
            status: r.ended.as_ref().map(|(_, status, _)| status.clone()),
            exit_code: r.ended.as_ref().and_then(|(_, _, code)| *code),
            ..BackgroundTask::default()
        })
        .collect()
}

/// A tool call in an open Codex turn that has gone unanswered for longer than its tool takes:
/// the app is almost certainly waiting for you to approve it, and doesn't record that. A day
/// on, the app has likely quit without closing the turn.
fn codex_unanswered(th: &ThreadInfo, now: i64) -> Option<String> {
    let call = th.pending_calls.iter().find(|c| now - c.at > c.limit_ms)?;
    (th.turn_open && now - th.last_ts < DAY_MS).then(|| format!("Waiting for approval? · {}", call.what))
}

/// The excerpt for an open turn currently resting inside `clock.sleep`.
fn resting_excerpt(s: &SleepCall) -> String {
    match s.duration_ms.filter(|&d| d > 0) {
        Some(d) => format!("Resting · {}", format_sleep_duration(d)),
        None => "Resting".to_string(),
    }
}

/// Where a Codex thread came from: a fork of a thread, or made by a thread's agent.
fn codex_origin(account: &AccountCfg, th: &ThreadInfo) -> Option<SessionOrigin> {
    let (id, how) = match (&th.forked_from, &th.started_by) {
        (Some(id), _) => (id, OriginHow::Fork),
        (None, Some(id)) => (id, OriginHow::Started),
        (None, None) => return None,
    };
    (id != &th.id).then(|| SessionOrigin { key: Session::key_for(Harness::from_config(&account.harness), &account.name, id), how })
}

/// A Codex thread. Threads have no process of their own, so they are never Stopped. `held` is
/// whether a Codex process has its rollout open (`codex/terminals.rs` `held_rollouts`), None
/// when that isn't known, and `quit` whether its last turn was stopped as the app quit
/// (`codex/applog.rs`) rather than by you. `asked` is the approval Codex's hook handed over that
/// its turn waits on (codex/asks.rs `waiting`): what it would do, and when it asked.
pub fn codex_session(account: &AccountCfg, th: &ThreadInfo, name: Option<&str>, terminal: Option<u32>, held: Option<bool>, quit: bool, seen_at: i64, now: i64, asked: Option<(String, i64)>) -> Option<Session> {
    codex_session_for(account, th, name, terminal, held, quit, seen_at, now, asked, false)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn codex_session_for(account: &AccountCfg, th: &ThreadInfo, name: Option<&str>, terminal: Option<u32>, held: Option<bool>, quit: bool, seen_at: i64, now: i64, asked: Option<(String, i64)>, hosted_turn: bool) -> Option<Session> {
    if !th.has_turns() && asked.is_none() && !hosted_turn {
        return None;
    }
    let wakes_at = th.sleeping.as_ref().map(|s| s.duration_ms.map_or(s.at, |d| s.at.saturating_add(d)));
    let sleeping = th.sleeping.as_ref().filter(|_| wakes_at.is_some_and(|at| now - at < CODEX_STALE_MS));
    let fresh = now - th.last_ts < CODEX_STALE_MS || sleeping.is_some();
    // The app runs the threads of `~/.codex` only.
    let app_account = account.home_path() == crate::util::home().join(".codex");
    // A turn left open in a rollout no Codex process holds was cut off: the terminal UI, the app
    // or the agent running it went away partway through, and nothing will close it. So was one
    // the app stopped as it quit (the Mac shutting down or restarting, an update), though Codex
    // closes it as it closes one you stop; a thread a terminal UI has open isn't the app's.
    let by_the_app = quit && app_account && terminal.is_none();
    let cut_off = if th.turn_open && terminal.is_none() && held == Some(false) { Some(th.last_ts) } else { th.interrupted_at.filter(|_| by_the_app) };
    let unanswered = codex_unanswered(th, now).filter(|_| cut_off.is_none());
    let asked = asked.filter(|_| cut_off.is_none());
    // Questions its agent asked without waiting on them (codex/aside.rs): it asks you, whether it
    // works on meanwhile or has ended its turn.
    let aside = th.asked_aside.as_ref().filter(|_| cut_off.is_none()).map(|a| board::asks_you(&a.questions[0].question));
    let failed = th.api_error.as_ref().filter(|_| !th.turn_open && cut_off.is_none());
    let connection_lost = failed.filter(|f| f.no_connection).map(|f| ConnectionLost { at: f.error.at, continues: false });
    let facts = if let Some(at) = cut_off {
        StatusFacts { unseen: at > seen_at, error: true, ..Default::default() }
    } else {
        StatusFacts {
            needs: asked.is_some() || th.pending_approval.is_some() || aside.is_some() || unanswered.is_some(),
            working: th.turn_open && fresh,
            unseen: th.last_complete_at.map(|t| t > seen_at).unwrap_or(false),
            // A lost connection reads as a finished turn, as Claude Code's does: it says so beside it.
            error: th.last_error.is_some() && connection_lost.is_none(),
            ..Default::default()
        }
    };
    let status = board::resolve_status(facts);
    // A thread Codex hasn't named (21 of the 83 Codealong made here, 2026-10-19) goes by its first
    // prompt, as the app shows one and as a Claude Code session without a title goes. Its latest
    // was often a message Codealong sent it.
    let title = name
        .map(String::from)
        .or_else(|| th.first_prompt.clone())
        .or_else(|| th.last_user_message.clone())
        .unwrap_or_else(|| "Codex thread".to_string());
    let excerpt = match status {
        // Known from Codex's hook, else guessed from a call left without its result.
        Status::Needs => asked.as_ref().map(|(what, _)| format!("Waiting for approval · {what}")).or_else(|| th.pending_approval.clone()).or(aside).or(unanswered),
        // What the turn was on, or that it's resting inside `clock.sleep`.
        Status::Working => sleeping.map(resting_excerpt).or_else(|| th.last_user_message.clone()),
        _ if cut_off.is_some() => th.last_user_message.clone(),
        _ => th.last_error.clone().or_else(|| th.last_agent_message.clone()),
    };
    // A thread shows where it's open: its terminal, else where it was made. `codex resume`
    // opens any of them in a terminal.
    let surface = if th.cli || terminal.is_some() { Surface::Cli } else { Surface::App };
    let action = match (surface, terminal) {
        (Surface::App, _) => "codex",
        (Surface::Cli, Some(_)) => "focus",
        (Surface::Cli, None) => "resume",
    };
    let known = Session::new(Harness::from_config(&account.harness), &account.name, &th.id);
    Some(board::settle_blocks(board::finalize_session(
        Session {
            surface,
            live: (th.turn_open && fresh && cut_off.is_none()) || terminal.is_some(),
            pid: terminal,
            cwd: th.cwd.clone(),
            work: th.work.clone(),
            reply_tail: th.last_agent_tail.clone(),
            reply_head: th.last_agent_message.clone(),
            first_prompt: th.first_prompt.clone(),
            last_prompt: th.last_user_message.clone(),
            started_at: th.started_at,
            // Waiting on you since its oldest unanswered call, not since the turn before it ended:
            // Needs you is a queue by that time. Questions asked aside wait from when they were
            // asked: its agent works on meanwhile, so the calls it makes and the rollout's last
            // line move on, and a wait that moved with them was a new one on every board (a
            // helper's session was told of one question 45 times, 2026-12-15).
            status_since: match status {
                _ if cut_off.is_some() => cut_off,
                Status::Working => th.turn_started_at,
                Status::Needs => asked
                    .as_ref()
                    .map(|(_, at)| *at)
                    .or_else(|| th.asked_aside.as_ref().filter(|_| th.pending_approval.is_none()).map(|a| a.at))
                    .or_else(|| th.pending_calls.iter().map(|c| c.at).min())
                    .or(Some(th.last_ts)),
                _ => th.last_complete_at,
            },
            last_prompt_at: th.last_prompt_at.or(th.started_at).unwrap_or(th.last_ts),
            last_activity: th.last_ts,
            input_at: th.input_at,
            excerpt,
            resume_command: Some(format!("{} resume {}", account.command(), th.id)),
            app_account,
            branch: th.branch.clone(),
            origin: codex_origin(account, th),
            flagged: th.flagged,
            blocked: th.blocked.as_ref().filter(|_| !th.turn_open && cut_off.is_none()).map(|e| Blocked { at: e.at, said: e.said.clone(), by: None }),
            model: th.model.clone(),
            effort: th.effort.clone(),
            mode: th.mode.clone(),
            context: th.context.map(|(used, window)| ContextUse { used, window: window.or_else(|| th.model.as_deref().and_then(crate::prices::context_window)) }),
            connection_lost,
            api_error: failed.map(|f| f.error.clone()),
            cut_off,
            turn_open: th.turn_open && cut_off.is_none(),
            turn_started_at: th.turn_started_at,
            alive_at: wakes_at,
            // `codex resume` goes on in the same rollout, which still says `exec`: someone is at it
            // while a terminal has it, and it's headless again once that ends, as Claude's is.
            headless: th.exec && terminal.is_none(),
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
    use crate::board::session_headline;
    use crate::codex::rollout::FailedRequest;
    use crate::codex::{Aside, LeftRunning, PendingCall, SleepCall, Terminals};
    use crate::model::Need;

    const NOW: i64 = 1_790_200_000_000;

    fn acct() -> AccountCfg {
        AccountCfg { name: "codex".into(), harness: "codex".into(), home: "~/.codex".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None }
    }

    #[test]
    fn lists_the_commands_a_codex_thread_left_in_background_terminals() {
        const MIN: i64 = 60_000;
        let terminal = |id: &str, at: i64, ended: Option<i64>| LeftRunning { id: id.into(), at, command: format!("run {id}"), ended: ended.map(|e| (e, "failed".to_string(), Some(2))) };
        let th = ThreadInfo {
            id: "t1".into(),
            last_ts: NOW - MIN,
            terminals: Terminals { running: vec![terminal("19957", NOW - 20 * MIN, None)], ended: vec![terminal("1", NOW - 40 * MIN, Some(NOW - 30 * MIN)), terminal("2", NOW - 9 * MIN, Some(NOW - 5 * MIN))], ..Default::default() },
            ..ThreadInfo::default()
        };
        let listed = |held, since| codex_tasks(&th, held, since, NOW).into_iter().map(|t| (t.id, t.command, t.ended_at, t.exit_code)).collect::<Vec<_>>();
        let running = ("19957".to_string(), "run 19957".to_string(), None, None);
        let ended = ("2".to_string(), "run 2".to_string(), Some(NOW - 5 * MIN), Some(2));
        assert_eq!(listed(Some(true), Some(NOW - 60 * MIN)), [running.clone(), ended.clone()]);
        assert_eq!(listed(None, None), [running, ended.clone()], "a look that failed takes the rollout's word");
        // A thread no Codex process holds runs nothing: its terminals went with what ran them; nor
        // does one a process that started since loaded.
        assert_eq!(listed(Some(false), None), [ended.clone()]);
        assert_eq!(listed(Some(true), Some(NOW - 10 * MIN)), [ended]);
    }

    #[test]
    fn a_codex_thread_asks_what_its_agent_asked_aside() {
        let a = acct();
        let question = codealong_peer::api::Question { question: "Which color?".into(), header: None, options: Vec::new(), multi_select: false, form: None };
        let aside = Aside { id: "call_1".into(), at: NOW - 2_000, questions: vec![question] };
        let mut th = ThreadInfo { id: "01a0c4a6".into(), cwd: "/r".into(), last_ts: NOW - 1_000, turn_open: true, turn_started_at: Some(NOW - 5_000), asked_aside: Some(aside), ..Default::default() };
        let s = codex_session(&a, &th, None, None, None, false, 0, NOW, None).unwrap();
        assert_eq!((s.status, s.excerpt.as_deref(), s.need()), (Status::Needs, Some("Asks you · Which color?"), Some(Need::Question)));
        // It waits from when it asked, however its agent works on meanwhile: what it writes and
        // the commands it runs don't make it a new wait.
        assert_eq!(s.status_since, Some(NOW - 2_000));
        let working_on = ThreadInfo {
            last_ts: NOW - 10,
            pending_calls: vec![PendingCall { call_id: "c".into(), at: NOW - 500, what: "Run · `sleep 60`".into(), limit_ms: 60_000, input: String::new() }],
            ..th.clone()
        };
        let still = codex_session(&a, &working_on, None, None, None, false, 0, NOW, None).unwrap();
        assert_eq!((still.status, still.status_since), (Status::Needs, Some(NOW - 2_000)));
        th.turn_open = false;
        th.last_complete_at = Some(NOW - 1_000);
        assert_eq!(codex_session(&a, &th, None, None, None, false, NOW, NOW, None).unwrap().status, Status::Needs);
        th.pending_approval = Some("Run · `yarn install`".into());
        assert_eq!(codex_session(&a, &th, None, None, None, false, 0, NOW, None).unwrap().excerpt.as_deref(), Some("Run · `yarn install`"));
    }

    /// Its turn is what a block ended: while another runs, or once one was cut off partway, the
    /// session says that instead, and stays flagged.
    #[test]
    fn a_codex_turn_its_provider_blocked_says_so_until_another_starts() {
        let a = acct();
        let ended = ThreadInfo {
            id: "01a0c4a6".into(),
            cwd: "/r".into(),
            last_ts: NOW - 1_000,
            last_complete_at: Some(NOW - 1_000),
            flagged: true,
            blocked: Some(crate::model::ApiError { at: NOW - 1_000, said: "This request was blocked by our cyber policy.".into() }),
            ..Default::default()
        };
        let s = |th: &ThreadInfo| codex_session(&a, th, None, None, None, false, 0, NOW, None).unwrap();
        let said = s(&ended);
        assert_eq!(said.blocked, Some(Blocked { at: NOW - 1_000, said: "This request was blocked by our cyber policy.".into(), by: Some("OpenAI".into()) }));
        assert!(said.flagged && said.api_error.is_none());
        let again = s(&ThreadInfo { turn_open: true, turn_started_at: Some(NOW - 500), last_ts: NOW - 500, ..ended });
        assert_eq!((again.status, again.blocked, again.flagged), (Status::Working, None, true));
    }

    #[test]
    fn maps_codex_statuses() {
        let a = acct();
        let mut th = ThreadInfo { id: "01a0c4a6".into(), cwd: "/r".into(), last_ts: NOW - 1_000, turn_open: true, turn_started_at: Some(NOW - 5_000), ..Default::default() };
        assert_eq!(codex_session(&a, &th, Some("Photo tools"), None, None, false, 0, NOW, None).unwrap().status, Status::Working);
        assert_eq!(codex_session(&a, &th, None, None, None, false, 0, NOW, None).unwrap().open_target, "s|codex:codex:01a0c4a6|codex");
        assert!(!codex_session(&a, &th, None, None, None, false, 0, NOW, None).unwrap().headless);
        assert!(codex_session(&a, &ThreadInfo { exec: true, ..th.clone() }, None, None, None, false, 0, NOW, None).unwrap().headless, "a `codex exec` run");
        assert!(!codex_session(&a, &ThreadInfo { exec: true, ..th.clone() }, None, Some(42), None, false, 0, NOW, None).unwrap().headless, "resumed in a terminal");
        th.last_ts = NOW - CODEX_STALE_MS - 1;
        assert_eq!(codex_session(&a, &th, None, None, None, false, 0, NOW, None).unwrap().status, Status::Idle);
        th.turn_open = false;
        th.last_complete_at = Some(NOW - 1_000);
        assert_eq!(codex_session(&a, &th, None, None, None, false, NOW - 2_000, NOW, None).unwrap().status, Status::Unread);
        assert_eq!(codex_session(&a, &th, None, None, None, false, NOW, NOW, None).unwrap().status, Status::Idle);
        th.pending_approval = Some("Run · `yarn install`".into());
        let asks = codex_session(&a, &th, None, None, None, false, 0, NOW, None).unwrap();
        // It waits from its request, not from the turn before it.
        assert_eq!((asks.status, asks.status_since), (Status::Needs, Some(th.last_ts)));
        // A computer-use call that hasn't answered in a minute is waiting for approval.
        th.pending_approval = None;
        th.turn_open = true;
        th.last_ts = NOW - 30_000;
        th.pending_calls = vec![PendingCall { call_id: "c".into(), at: NOW - 30_000, what: "Inspect the Dock".into(), limit_ms: 60_000, input: String::new() }];
        assert_eq!(codex_session(&a, &th, None, None, None, false, 0, NOW, None).unwrap().status, Status::Working);
        th.pending_calls[0].at = NOW - 61_000;
        let waiting = codex_session(&a, &th, None, None, None, false, 0, NOW, None).unwrap();
        assert_eq!((waiting.status, waiting.status_since), (Status::Needs, Some(NOW - 61_000)));
        assert_eq!(waiting.excerpt.as_deref(), Some("Waiting for approval? · Inspect the Dock"));
        // One Codex's hook handed over waits from the moment it asked, and says so for sure.
        let asked = codex_session(&a, &th, None, None, None, false, 0, NOW, Some(("`touch ~/.northwind`".into(), NOW - 2_000))).unwrap();
        assert_eq!((asked.status, asked.status_since), (Status::Needs, Some(NOW - 2_000)));
        assert_eq!(asked.excerpt.as_deref(), Some("Waiting for approval · `touch ~/.northwind`"));
    }

    #[test]
    fn a_codex_turn_no_process_holds_was_cut_off() {
        let a = acct();
        let th = ThreadInfo {
            id: "01a1315d".into(),
            cwd: "/r".into(),
            last_ts: NOW - 30_000,
            turn_open: true,
            turn_started_at: Some(NOW - 60_000),
            cli: true,
            last_user_message: Some("Run the slow test".into()),
            last_agent_message: Some("Done earlier.".into()),
            pending_calls: vec![PendingCall { call_id: "c".into(), at: NOW - 30_000, what: "Run · `sleep 120`".into(), limit_ms: 1_000, input: String::new() }],
            ..Default::default()
        };
        let cut = codex_session(&a, &th, None, None, Some(false), false, 0, NOW, None).unwrap();
        assert_eq!((cut.cut_off, cut.status, cut.live, cut.status_since), (Some(NOW - 30_000), Status::Error, false, Some(NOW - 30_000)));
        // What it was on, and no guess that it waits for an approval.
        assert_eq!(cut.excerpt.as_deref(), Some("Run the slow test"));
        // Seen since: it stays cut off, as news no longer.
        let seen = codex_session(&a, &th, None, None, Some(false), false, NOW, NOW, None).unwrap();
        assert_eq!((seen.cut_off, seen.status), (Some(NOW - 30_000), Status::Idle));
        // Held open, in a terminal, or not known: it may still be going.
        for (terminal, held) in [(None, Some(true)), (Some(42), Some(false)), (None, None)] {
            assert_eq!(codex_session(&a, &th, None, terminal, held, false, 0, NOW, None).unwrap().cut_off, None, "{terminal:?} {held:?}");
        }
        // A turn that ended isn't cut off, held or not.
        let ended = ThreadInfo { turn_open: false, pending_calls: Vec::new(), ..th };
        assert_eq!(codex_session(&a, &ended, None, None, Some(false), false, 0, NOW, None).unwrap().cut_off, None);
    }

    #[test]
    fn a_codex_turn_the_app_stopped_as_it_quit_was_cut_off() {
        let a = acct();
        // Stopped as the Mac restarted, and written to by the app opening it again after.
        let th = ThreadInfo {
            id: "01a0f3c7".into(),
            cwd: "/r".into(),
            last_ts: NOW - 60_000,
            turn_started_at: Some(NOW - 600_000),
            last_complete_at: Some(NOW - 400_000),
            interrupted_at: Some(NOW - 400_000),
            last_user_message: Some("Export the kestrel report".into()),
            last_agent_message: Some("The export runs now.".into()),
            ..Default::default()
        };
        let cut = codex_session(&a, &th, None, None, Some(true), true, NOW - 500_000, NOW, None).unwrap();
        assert_eq!((cut.cut_off, cut.status, cut.live, cut.status_since), (Some(NOW - 400_000), Status::Error, false, Some(NOW - 400_000)));
        assert_eq!(session_headline(&cut), ("`codex` was cut off · Export the kestrel report".to_string(), Some("Export the kestrel report".to_string())));
        // Seen since it was stopped, though the app wrote to it after: news no longer.
        assert_eq!(codex_session(&a, &th, None, None, Some(true), true, NOW - 200_000, NOW, None).unwrap().status, Status::Idle);
        // Stopped by you, its turn just ended.
        let stopped = codex_session(&a, &th, None, None, Some(true), false, NOW - 500_000, NOW, None).unwrap();
        assert_eq!((stopped.cut_off, stopped.status), (None, Status::Unread));
        // Another account's, which the app doesn't run, or one a terminal UI has open: stopped
        // there as the app happened to quit.
        let other = AccountCfg { name: "codex2".into(), home: "~/.codex2".into(), command: Some("CODEX_HOME=~/.codex2 codex".into()), ..a.clone() };
        assert_eq!(codex_session(&other, &th, None, None, Some(true), true, NOW - 500_000, NOW, None).unwrap().status, Status::Unread);
        assert_eq!(codex_session(&a, &th, None, Some(42), Some(true), true, NOW - 500_000, NOW, None).unwrap().cut_off, None);
        // A turn started since is the thread's news.
        let again = ThreadInfo { turn_open: true, interrupted_at: None, last_ts: NOW - 1_000, ..th };
        assert_eq!(codex_session(&a, &again, None, None, Some(true), true, 0, NOW, None).unwrap().cut_off, None);
    }

    #[test]
    fn an_unnamed_codex_thread_goes_by_its_first_prompt() {
        let a = acct();
        let th = ThreadInfo {
            id: "01a0f2c7".into(),
            cwd: "/r".into(),
            last_ts: NOW - 1_000,
            first_prompt: Some("Tidy the photo uploader".into()),
            last_user_message: Some("On your PR #7: ken approved it.".into()),
            ..Default::default()
        };
        let s = codex_session(&a, &th, None, None, None, false, 0, NOW, None).unwrap();
        assert_eq!((s.title.as_str(), s.first_prompt.as_deref(), s.last_prompt.as_deref()), ("Tidy the photo uploader", Some("Tidy the photo uploader"), Some("On your PR #7: ken approved it.")));
        assert_eq!(codex_session(&a, &th, Some("Photo uploader"), None, None, false, 0, NOW, None).unwrap().title, "Photo uploader");
        // Its first not known (too far from its start), its latest.
        let far = ThreadInfo { first_prompt: None, first_prompt_unread: true, ..th };
        assert_eq!(codex_session(&a, &far, None, None, None, false, 0, NOW, None).unwrap().title, "On your PR #7: ken approved it.");
    }

    #[test]
    fn a_codex_cli_thread_opens_in_its_terminal() {
        let a = AccountCfg { name: "codex2".into(), harness: "codex".into(), home: "~/.codex2".into(), command: Some("CODEX_HOME=~/.codex2 codex".into()), start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let th = ThreadInfo { id: "01a0e375".into(), cwd: "/r".into(), last_ts: NOW - 1_000, cli: true, first_prompt: Some("Check lint".into()), ..Default::default() };
        let open = codex_session(&a, &th, None, Some(42), None, false, 0, NOW, None).unwrap();
        assert_eq!((open.surface, open.live, open.pid, open.open_target.as_str()), (Surface::Cli, true, Some(42), "s|codex:codex2:01a0e375|focus"));
        let closed = codex_session(&a, &th, None, None, None, false, 0, NOW, None).unwrap();
        assert_eq!((closed.surface, closed.live, closed.open_target.as_str()), (Surface::Cli, false, "s|codex:codex2:01a0e375|resume"));
        assert_eq!(closed.resume_command.as_deref(), Some("CODEX_HOME=~/.codex2 codex resume 01a0e375"));
        assert!(!closed.app_account, "the Codex app runs ~/.codex only");
        // An app thread resumed in a terminal shows there while it's open.
        let app = ThreadInfo { cli: false, ..th };
        assert_eq!(codex_session(&a, &app, None, Some(7), None, false, 0, NOW, None).unwrap().surface, Surface::Cli);
        assert_eq!(codex_session(&a, &app, None, None, None, false, 0, NOW, None).unwrap().surface, Surface::App);
    }

    #[test]
    fn zero_turn_codex_threads_stay_off_the_board() {
        let a = acct();
        let empty = ThreadInfo { id: "01a0empty".into(), cwd: "/r/meadow".into(), started_at: Some(NOW - 5_000), last_ts: NOW - 5_000, cli: true, ..Default::default() };
        assert!(codex_session(&a, &empty, Some("Meadow scratch"), Some(42), Some(true), false, 0, NOW, None).is_none());
        let started = ThreadInfo { turn_open: true, turn_started_at: Some(NOW - 1_000), ..empty };
        assert_eq!(codex_session(&a, &started, Some("Meadow scratch"), Some(42), Some(true), false, 0, NOW, None).unwrap().status, Status::Working);
    }

    #[test]
    fn codex_turn_error_marks_session_error_with_excerpt() {
        let a = acct();
        let api = crate::model::ApiError { at: NOW - 1_000, said: "stream disconnected before completion: Transport error".into() };
        let th = ThreadInfo {
            id: "01a2395e".into(),
            cwd: "/r".into(),
            cli: true,
            last_ts: NOW - 1_000,
            last_complete_at: Some(NOW - 1_000),
            first_prompt: Some("Update Codealong".into()),
            last_agent_message: Some("Earlier reply".into()),
            last_error: Some("stream disconnected before completion: Transport error".into()),
            api_error: Some(FailedRequest { error: api.clone(), no_connection: false }),
            ..Default::default()
        };
        let unseen = codex_session(&a, &th, None, Some(42), Some(true), false, NOW - 2_000, NOW, None).unwrap();
        assert_eq!(
            (unseen.status, unseen.status_since, unseen.excerpt.as_deref(), unseen.api_error.as_ref()),
            (Status::Error, Some(NOW - 1_000), Some("stream disconnected before completion: Transport error"), Some(&api))
        );
        // Once seen, the session moves to Idle while retaining api_error for Try again and handoff reason.
        let seen = codex_session(&a, &th, None, Some(42), Some(true), false, NOW, NOW, None).unwrap();
        assert_eq!(
            (seen.status, seen.excerpt.as_deref(), seen.api_error.as_ref()),
            (Status::Idle, Some("stream disconnected before completion: Transport error"), Some(&api))
        );
        // A completed failed turn with an unanswered aside still preserves api_error for handoff.
        let question = codealong_peer::api::Question { question: "Retry on another model?".into(), header: None, options: Vec::new(), multi_select: false, form: None };
        let with_aside = ThreadInfo { asked_aside: Some(Aside { id: "call_1".into(), at: NOW - 1_500, questions: vec![question] }), ..th.clone() };
        let aside_s = codex_session(&a, &with_aside, None, Some(42), Some(true), false, NOW, NOW, None).unwrap();
        assert_eq!((aside_s.status, aside_s.api_error.as_ref()), (Status::Needs, Some(&api)));
        // One for want of a connection reads as a finished turn that says so, for reconnect.rs to
        // carry on (which of them it does, engine/sessions.rs `with_connections` says).
        let lost = ThreadInfo { api_error: Some(FailedRequest { error: api.clone(), no_connection: true }), ..th.clone() };
        let lost_s = codex_session(&a, &lost, None, Some(42), Some(true), false, NOW - 2_000, NOW, None).unwrap();
        assert_eq!((lost_s.status, lost_s.connection_lost, lost_s.api_error.as_ref()), (Status::Unread, Some(ConnectionLost { at: NOW - 1_000, continues: false }), Some(&api)));
        assert_eq!((unseen.connection_lost, seen.connection_lost), (None, None));
        let again = ThreadInfo { turn_open: true, turn_started_at: Some(NOW - 500), ..lost };
        assert_eq!(codex_session(&a, &again, None, Some(42), Some(true), false, NOW, NOW, None).unwrap().connection_lost, None, "a turn is under way again");
        // While a turn is still open (running or stale past 15m), api_error is not surfaced.
        let running = ThreadInfo { turn_open: true, turn_started_at: Some(NOW - 500), ..th.clone() };
        assert!(codex_session(&a, &running, None, Some(42), Some(true), false, NOW, NOW, None).unwrap().api_error.is_none());
        let stale_open = ThreadInfo { turn_open: true, turn_started_at: Some(NOW - CODEX_STALE_MS - 5_000), last_ts: NOW - CODEX_STALE_MS - 1, ..th };
        let stale_s = codex_session(&a, &stale_open, None, Some(42), Some(true), false, NOW, NOW, None).unwrap();
        assert_eq!((stale_s.status, stale_s.api_error), (Status::Idle, None));
    }

    #[test]
    fn a_sleeping_persistent_codex_turn_stays_working_past_the_stale_window() {
        let a = acct();
        let min = 60_000;
        let sleep_at = NOW - 25 * min;
        let th = ThreadInfo {
            id: "01a26sleep".into(),
            cwd: "/r".into(),
            last_ts: sleep_at,
            turn_open: true,
            turn_started_at: Some(NOW - 30 * min),
            last_user_message: Some("Watch the CI build until it passes".into()),
            effort: Some("persistent".into()),
            sleeping: Some(SleepCall { call_id: "call_s1".into(), at: sleep_at, duration_ms: Some(30 * min) }),
            ..Default::default()
        };
        // 25 minutes into a 30-minute sleep (well past CODEX_STALE_MS = 15m): still Working and live.
        let s = codex_session(&a, &th, None, None, Some(true), false, 0, NOW, None).unwrap();
        assert_eq!((s.status, s.live, s.excerpt.as_deref()), (Status::Working, true, Some("Resting · 30m")));
        // Quiet until it wakes by its own choosing: no turn is stuck for a rest, however long
        // (`board::apply_stalled_turn`).
        assert_eq!(s.alive_at, Some(sleep_at + 30 * min));
        // Once >15m past its scheduled wake time with no new events, it falls back to Idle.
        let expired = codex_session(&a, &th, None, None, Some(true), false, 0, sleep_at + 30 * min + CODEX_STALE_MS + 1, None).unwrap();
        assert_eq!((expired.status, expired.live), (Status::Idle, false));
        // If no Codex process holds the rollout open, it's still immediately detected as cut off.
        let cut = codex_session(&a, &th, None, None, Some(false), false, 0, NOW, None).unwrap();
        assert_eq!((cut.status, cut.cut_off, cut.excerpt.as_deref()), (Status::Error, Some(sleep_at), Some("Watch the CI build until it passes")));
        // An unanswered aside question while sleeping still surfaces as Needs you.
        let question = codealong_peer::api::Question { question: "Ship the retry fix?".into(), header: None, options: Vec::new(), multi_select: false, form: None };
        let asking = ThreadInfo { asked_aside: Some(Aside { id: "call_q".into(), at: sleep_at - 1_000, questions: vec![question] }), ..th };
        let needs = codex_session(&a, &asking, None, None, Some(true), false, 0, NOW, None).unwrap();
        assert_eq!((needs.status, needs.excerpt.as_deref()), (Status::Needs, Some("Asks you · Ship the retry fix?")));
    }
}
