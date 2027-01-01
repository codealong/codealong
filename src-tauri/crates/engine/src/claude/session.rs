//! Builds a `Session` and background tasks from a Claude Code registry entry and transcript using
//! `board`'s neutral `StatusFacts` ladder.

use std::collections::{HashMap, HashSet};

use super::applog::Ask;
use super::registry::{INPUT_NEEDED, PERMISSION_PROMPT};
use super::{session_mode, RegistryEntry, Shell, TranscriptInfo};
use crate::board::{self, StatusFacts, BACKGROUND_QUIET_MS, HELD_MESSAGE, TASK_ENDED_SHOWN_MS};
use crate::config::AccountCfg;
use crate::model::{short_id, BackgroundTask, Blocked, BlockedReplies, ConnectionLost, ContextUse, Harness, Session, SignedOut, Status, Surface};
use crate::util::DAY_MS;

/// A Bash call can't run past 10 minutes, so a Claude session that has said busy this long with
/// nothing new in its transcript is stuck, not working: typically a command waiting on input
/// no one will give it, like a browser sign-in inside a background job.
pub const CLAUDE_STALL_MS: i64 = 30 * 60 * 1000;
/// How long a Claude session whose process has ended stays Your turn for a turn you haven't
/// seen: long enough to come back to after a restart or a weekend away, short enough that tabs
/// you read in the terminal and closed don't pile up (asked 2026-10-06).
const CLAUDE_UNSEEN_STOPPED_MS: i64 = 3 * DAY_MS;

/// When a busy Claude session last showed signs of life in its transcript or status; None when
/// it isn't busy.
///
/// Only `busy` counts. `shell` is a turn that ended with a command left running in the
/// background: it runs detached from the terminal, so it can't be waiting for your typing, and
/// Claude Code wakes the session when it finishes. Polls for a review or CI run for hours.
pub fn claude_busy_since(reg: Option<&RegistryEntry>, tr: Option<&TranscriptInfo>) -> Option<i64> {
    let r = reg.filter(|r| r.status == "busy")?;
    Some([tr.map(|t| t.last_ts), r.status_updated_at].into_iter().flatten().max().unwrap_or(0))
}

/// What the engine found outside the transcript for a busy session that has gone quiet, or
/// waits on the Claude app.
#[derive(Default)]
pub struct Quiet<'a> {
    /// An approval the Claude app asks for itself (claude/applog.rs), which Claude Code's
    /// registry doesn't know of: it says busy while the call the app asks about runs.
    pub app_ask: Option<&'a Ask>,
    /// The newest write to the session's subagent logs.
    pub subagent_at: Option<i64>,
    /// The command its shell is running, from the process table: for a quiet busy session, and
    /// for one whose turn left a command running in the background.
    pub running: Option<&'a str>,
    /// The last time the processes of a command left running in the background were seen doing
    /// something (starting processes, using CPU); None when nobody has looked.
    pub background_active_at: Option<i64>,
    /// Every running background shell came from a subagent that already finished, and none belongs
    /// to the main session's own open tasks (`claude/shells.rs` `all_from_finished_subagents`).
    pub background_orphaned: bool,
    /// Codealong's ACP host holds authoritative turn state for this session (`acp::has_turn`),
    /// even before Claude Code writes a transcript line.
    pub hosted_turn: bool,
}

/// Claude Code sessions whose conversation moved to the background, and the jobs it moved to.
///
/// Moving a conversation to the background starts a job with a session of its own that goes on
/// from it, and the old transcript says where it went (`TranscriptInfo::continued_in`). The job
/// writes nothing until its next prompt, and then starts its transcript with a copy of the
/// conversation; the window it left shows Claude Code's list of agents meanwhile and runs no
/// session (`claude::read_registry`). So the conversation shows once, as the job, which reads
/// the old transcript until it has one of its own.
#[derive(Debug, Default, PartialEq)]
pub struct ClaudeMoves {
    /// A job with no transcript of its own yet, and the session it goes on from.
    pub from: HashMap<String, String>,
    /// A session left behind, and the one it went on in: it doesn't show.
    pub moved: HashMap<String, String>,
}

/// `live` has the sessions a process runs, and `transcripts` the ones whose transcript says
/// something, by id.
pub fn claude_moves(live: &HashSet<&str>, transcripts: &HashMap<&str, &TranscriptInfo>) -> ClaudeMoves {
    let mut out = ClaudeMoves::default();
    for (&id, t) in transcripts {
        let Some(to) = t.continued_in.as_deref() else { continue };
        let talked = transcripts.contains_key(to);
        if !talked {
            out.from.insert(to.to_string(), id.to_string());
        }
        // Taken back to its window it's its own again, and a job that went before a word was
        // said to it leaves the conversation here.
        if !live.contains(id) && (talked || live.contains(to)) {
            out.moved.insert(id.to_string(), to.to_string());
        }
    }
    out
}

/// A job going on from another session's conversation, or a process that came up on its own
/// and hasn't taken a turn yet, dated as that conversation: started when it did, and at rest
/// since its last word, so moving or restarting it doesn't make it new or unread.
pub fn moved_registry(r: &RegistryEntry, from: &TranscriptInfo) -> RegistryEntry {
    let mut r = r.clone();
    r.started_at = from.started_at.or(r.started_at);
    if r.status == "idle" {
        r.status_updated_at = Some(from.active_at());
    }
    r
}

/// Whether a Claude session that says it's idle may have left a command running in the
/// background, which wakes it as it ends. Claude Code says so (`shell`) only from its terminal
/// UI: the Claude app's sessions, the ones Codealong runs over ACP and headless runs say `idle`
/// (2.1.312's code maps their states to busy, waiting and idle alone). Theirs is a shell its
/// transcript says it started since its process did and hasn't heard the end of
/// (`Background::shells`); whether one still runs is the process table's to say
/// (`Quiet::running`).
pub fn untold_shell(r: &RegistryEntry, t: &TranscriptInfo) -> bool {
    r.status == "idle" && r.entrypoint.as_deref() != Some("cli") && t.background.shells.iter().any(|b| r.started_at.map_or(true, |s| b.at >= s))
}

/// What a Claude session its registry says is busy left running in the background with its turn
/// over: the subagents and workflows its transcript says it started since its process did and
/// hasn't heard the end of, what each is for. Claude Code says busy while any of them runs,
/// whether or not a turn does (2.1.322's `delegatedActive`), so only a transcript whose last turn
/// has ended (`TranscriptInfo::ended_at`) says it's them it's busy with. Read as a turn, such a
/// session showed working for as long as its agents ran, its last command for an excerpt, and a
/// reply that asked you something never reached Needs you (2026-11-10). Empty otherwise.
pub fn agents_left_running(r: &RegistryEntry, t: &TranscriptInfo) -> Vec<String> {
    if r.status != "busy" || t.ended_at.is_none() {
        return Vec::new();
    }
    t.background.agents.iter().filter(|a| r.started_at.map_or(true, |s| a.at >= s)).map(|a| a.about.clone()).collect()
}

/// What a live Claude session runs in the background, for its list (`Session::tasks`): the
/// shells its transcript says it started since its process did, the running ones first, then
/// those that ended in the last few minutes (`TASK_ENDED_SHOWN_MS`), oldest first in each. One
/// whose process is gone runs none: Claude Code stops them as it exits.
pub fn claude_tasks(r: &RegistryEntry, t: &TranscriptInfo, now: i64) -> Vec<BackgroundTask> {
    let since = |s: &&Shell| r.started_at.map_or(true, |at| s.at >= at);
    let bg = &t.background;
    let running = bg.shells.iter().filter(since).filter(|s| s.ended.is_none());
    let mut ended: Vec<&Shell> = bg.shells.iter().chain(&bg.ended).filter(since).filter(|s| s.ended.as_ref().is_some_and(|e| now - e.at < TASK_ENDED_SHOWN_MS)).collect();
    ended.sort_by_key(|s| s.ended.as_ref().map(|e| e.at));
    running
        .chain(ended)
        .map(|s| BackgroundTask {
            id: s.id.clone(),
            command: s.command.clone(),
            about: s.about.clone(),
            monitor: s.monitor,
            started_at: s.at,
            ended_at: s.ended.as_ref().map(|e| e.at),
            status: s.ended.as_ref().map(|e| e.status.clone()),
            exit_code: s.ended.as_ref().and_then(|e| e.exit_code),
            output: s.output.clone(),
        })
        .collect()
}

/// Whether processes listed at `listed_at` can say a session's background shells have gone
/// (`untold_shell`): the engine lists them every few seconds off its thread, and one listed
/// before a shell started doesn't have it yet.
pub fn listed_after_shells(listed_at: Option<i64>, t: &TranscriptInfo) -> bool {
    listed_at.is_some_and(|at| t.background.shells.iter().all(|b| b.at <= at))
}

/// Whether a session that counts as `working` is in a turn, not only waiting on the command
/// (`background`) or the `agents` its last one left running: its turn is over once its registry
/// entry and its transcript both say so, since one begun since shows in one or the other first.
fn in_a_turn(working: bool, background: bool, agents: &[String], tr: Option<&TranscriptInfo>) -> bool {
    let left = background || !agents.is_empty();
    working && !(left && tr.is_some_and(|t| t.ended_at.is_some()))
}

/// A Claude Code session from its registry entry (when live) and transcript.
/// Whether a live registry entry alone proves the session has an active turn or mid-turn wait,
/// even before any transcript is on disk. Shared by `claude_session` and `Reader::live_unlisted`.
pub(super) fn reg_has_turn(r: &RegistryEntry) -> bool {
    matches!(r.status.as_str(), "busy" | "shell") || r.asks.is_some() || r.waits_on(PERMISSION_PROMPT) || r.waits_on(INPUT_NEEDED)
}

pub fn claude_session(
    account: &AccountCfg,
    reg: Option<&RegistryEntry>,
    tr: Option<&TranscriptInfo>,
    seen_at: i64,
    now: i64,
    quiet: &Quiet,
) -> Option<Session> {
    let id = reg.map(|r| r.session_id.clone()).or_else(|| tr.map(|t| t.session_id.clone()))?;
    let cwd = reg.map(|r| r.cwd.clone()).or_else(|| tr.map(|t| t.cwd.clone()))?;
    // One with a command still running in the background is as its terminal would say.
    let untold = reg
        .zip(tr)
        .filter(|(r, t)| untold_shell(r, t) && quiet.running.is_some())
        .map(|(r, _)| RegistryEntry { status: "shell".into(), ..r.clone() });
    let reg = untold.as_ref().or(reg);
    // A process that came up after its transcript's last line and has been idle since has said
    // nothing new: Claude Code's background service restarting its jobs on a new version after
    // an update, or a `--resume` nobody has typed into yet. Its fresh registry times aren't a
    // turn that ended.
    let restarted = reg
        .zip(tr)
        .filter(|(r, t)| r.status == "idle" && r.started_at.is_some_and(|s| s > t.last_ts))
        .map(|(r, t)| moved_registry(r, t));
    // Nor has one that has only compacted its conversation since its last turn
    // (`TranscriptInfo::compacted`): it came back as Your turn an hour after you'd seen it.
    let compacted = reg
        .zip(tr)
        .filter(|(r, t)| matches!(r.status.as_str(), "idle" | "shell") && t.compacted.is_some())
        .map(|(r, t)| RegistryEntry { status_updated_at: Some(t.active_at()), ..r.clone() });
    let reg = restarted.as_ref().or(compacted.as_ref()).or(reg);
    // Busy only with the agents its turn left running: it waits on them, as on a shell.
    let agents = reg.zip(tr).map(|(r, t)| agents_left_running(r, t)).unwrap_or_default();
    // An approval up in the Claude app is what a busy session waits on, however long it's quiet.
    let app_ask = quiet.app_ask.filter(|_| reg.is_some_and(|r| r.status == "busy"));
    // A session with no recorded turns yet (an idle terminal tab, a startup dialog before the
    // first prompt, or a metadata-only transcript) stays off the board and out of Your turn until
    // its first turn starts. Real mid-turn waits (`permission prompt`, `input needed`) and
    // authoritative ACP turn state still keep it visible even without a transcript on disk.
    let has_turn = tr.is_some_and(TranscriptInfo::has_turns) || app_ask.is_some() || quiet.hosted_turn || reg.is_some_and(reg_has_turn);
    if !has_turn {
        return None;
    }
    // The registry doesn't refresh while a session is busy; its transcript, status changes and
    // subagent logs do. Stuck mid-turn, it can't go on without you; with its turn over, it isn't
    // mid-turn.
    let stalled_since = claude_busy_since(reg, tr)
        .map(|t| t.max(quiet.subagent_at.unwrap_or(0)))
        .filter(|t| now - t > CLAUDE_STALL_MS && app_ask.is_none() && agents.is_empty());
    let background = reg.is_some_and(|r| r.status == "shell");
    let left_running = background && (quiet.background_orphaned || quiet.background_active_at.is_some_and(|t| now - t >= BACKGROUND_QUIET_MS));
    let (needs, working, unseen) = match reg {
        // Its process ended, closed or with the Mac restarting, but a turn you haven't seen is
        // still yours to read for a while.
        None => (false, false, tr.map(TranscriptInfo::active_at).is_some_and(|t| t > seen_at && now - t < CLAUDE_UNSEEN_STOPPED_MS)),
        Some(_) if stalled_since.is_some() || app_ask.is_some() => (true, false, false),
        Some(r) => match r.status.as_str() {
            "shell" if !left_running => (false, true, false),
            "busy" => (false, true, false),
            "waiting" | "blocked" => (true, false, false),
            "idle" | "shell" if r.status_updated_at.unwrap_or(0) > seen_at => (false, false, true),
            _ => (false, false, false),
        },
    };
    // What its last turn ended on stands while it only waits on what that turn left running, to be
    // carried on from (reconnect.rs).
    let in_turn = in_a_turn(working, background, &agents, tr);
    // A turn the account's limit refused is stopped, not done: what to do about it waits on you.
    let limit = tr.and_then(|t| t.limit.clone()).filter(|_| !in_turn);
    // The same for a turn a lost connection ended; whether Codealong carries it on is the
    // engine's to say (`engine::with_connections`).
    let connection_lost = tr.and_then(|t| t.connection_lost).filter(|_| !in_turn).map(|at| ConnectionLost { at, continues: false });
    // What went wrong, for a window to show and offer to try again.
    let api_error = tr.and_then(|t| t.api_error.clone()).filter(|_| !in_turn);
    // A sign-in turned down, which only a sign-in mends; whether Codealong carries it on once
    // there's one is the engine's to say (`engine::with_sign_ins`).
    let signed_out = tr.and_then(|t| t.signed_out.clone()).filter(|_| !in_turn).map(|e| SignedOut { at: e.at, said: e.said, continues: false, read_out: None });
    // A refusal it ended on; while it's told to go on after one, its turn runs.
    let blocked = tr.and_then(|t| t.blocked.clone()).filter(|_| !in_turn).map(|e| Blocked { at: e.at, said: e.said, by: None });
    // Its process went away partway through a turn: its terminal closed, the Mac restarted, it
    // was killed. Read only for terminal sessions (background jobs too), whose turns were checked
    // to end the ways `transcript::turn_step` knows; the Claude app restarts its own sessions.
    // A conversation that moved to the background goes on there.
    let cut_off = tr
        .filter(|t| reg.is_none() && t.entrypoint.as_deref() == Some("cli") && t.continued_in.is_none())
        .and_then(|t| t.unfinished);
    let facts = StatusFacts {
        stopped: reg.is_none(),
        needs,
        working,
        unseen,
        error: limit.is_some() || cut_off.is_some(),
        ..Default::default()
    };
    let status = board::resolve_status(facts);
    let entrypoint = reg.and_then(|r| r.entrypoint.clone()).or_else(|| tr.and_then(|t| t.entrypoint.clone())).unwrap_or_default();
    let surface = if entrypoint.contains("desktop") { Surface::App } else { Surface::Cli };
    // Claude Code calls a run with no terminal at it `sdk-cli` (`-p`, or its output piped), and
    // leaves those out of its own /resume list with the Agent SDK's (`sdk-ts`, `sdk-py`). The
    // SDK's are often front ends someone types into, as Codealong's own sessions are, so only
    // the command line's print runs are headless. One resumed in a terminal later is headless
    // again once that ends: the transcript says how it began.
    let headless = entrypoint == "sdk-cli";
    let user_named = reg
        .filter(|r| matches!(r.name_source.as_deref(), Some("user") | Some("peer")))
        .and_then(|r| r.name.clone());
    // The order Claude Code titles its terminal tab in, so rows and tabs read the same.
    let title = tr
        .and_then(|t| t.title.clone().or_else(|| t.agent_name.clone()))
        .or(user_named)
        .or_else(|| tr.and_then(|t| t.ai_title.clone()))
        .or_else(|| tr.and_then(|t| t.first_prompt.clone()))
        .or_else(|| reg.and_then(|r| r.name.clone()))
        .unwrap_or_else(|| format!("Session {}", short_id(&id)));
    let last_activity = [
        tr.map(TranscriptInfo::active_at),
        reg.and_then(|r| r.status_updated_at),
        reg.and_then(|r| r.started_at),
    ]
    .into_iter()
    .flatten()
    .max()
    .unwrap_or(0);
    let excerpt = match status {
        _ if stalled_since.is_some() => Some(board::stalled_excerpt(stalled_since.unwrap_or(0), quiet.running)),
        Status::Needs if app_ask.is_some() => app_ask.map(Ask::label),
        // A background job's record says what it asks, which its transcript may not have yet.
        Status::Needs if reg.is_some_and(|r| r.asks.is_some()) => reg.and_then(|r| r.asks.as_deref()).map(board::asks_you),
        // A message held since its last call was made is what it waits on: a turn goes on under
        // its dialog, so the call may be one still running.
        Status::Needs => tr.and_then(|t| match &t.held {
            Some(h) if t.pending_tool_at.map_or(true, |at| at <= h.at) => Some(format!("{HELD_MESSAGE}{}", h.from)),
            _ => t.pending_tool.clone(),
        }),
        _ if left_running => Some(board::left_running_excerpt(quiet.running)),
        Status::Working if !agents.is_empty() => Some(board::waiting_on_agents(&agents)),
        // Its turn is over: it waits on the command (a CI watch, a build) to wake it, which
        // "working" alone hid behind a spinner (asked 2026-10-07).
        Status::Working if background => Some(board::waiting_on_background(quiet.running)),
        // Its latest call, else the prompt it took and hasn't made one for yet: waiting on the
        // model, which said "running" the last turn's finished command for as long as the API
        // took to answer (2026-10-15).
        Status::Working => tr.and_then(|t| t.last_tool.clone().or_else(|| t.last_prompt.clone())),
        // Where it was when it stopped.
        _ if cut_off.is_some() => tr.and_then(|t| t.last_tool.clone().or_else(|| t.last_prompt.clone())),
        _ => tr.and_then(|t| t.last_text.clone().or_else(|| t.last_prompt.clone())),
    };
    let attach_command = reg
        .filter(|r| r.kind.as_deref() == Some("bg"))
        .and_then(|r| r.job_id.clone())
        .map(|job| format!("{} attach {job}", account.command()));
    let action = match (surface, reg.is_some()) {
        (Surface::App, _) => "claude-app",
        (Surface::Cli, true) if attach_command.is_some() => "attach",
        (Surface::Cli, true) => "focus",
        (Surface::Cli, false) => "resume",
    };
    // What Claude Code holds for the turn it's taking, which only a turn that's running has.
    let held = tr.filter(|_| reg.is_some_and(|r| matches!(r.status.as_str(), "busy" | "waiting"))).map(TranscriptInfo::held).unwrap_or_default();
    let turn_open = !left_running && agents.is_empty() && reg.is_some_and(|r| matches!(r.status.as_str(), "busy" | "waiting" | "blocked" | "shell"));
    let known = Session::new(Harness::from_config(&account.harness), &account.name, &id);
    Some(board::settle_blocks(board::finalize_session(
        Session {
            resume_command: Some(format!("{} --resume {}", account.command(), id)),
            surface,
            live: reg.is_some(),
            pid: reg.map(|r| r.pid),
            cwd,
            work: tr.map(|t| t.work.clone()).unwrap_or_default(),
            reply_tail: tr.and_then(|t| t.last_text_tail.clone()),
            reply_head: tr.and_then(|t| t.last_text.clone()),
            first_prompt: tr.and_then(|t| t.first_prompt.clone()),
            last_prompt: tr.and_then(|t| t.last_prompt.clone()),
            name: reg.and_then(|r| r.name.clone()),
            started_at: reg.and_then(|r| r.started_at).or_else(|| tr.and_then(|t| t.started_at)),
            // Waiting on the app since it asked, however long the turn has run; on its agents since
            // its turn ended, which the registry, busy since the turn began, doesn't say.
            status_since: app_ask.map(|a| a.at).or_else(|| tr.and_then(|t| t.ended_at).filter(|_| !agents.is_empty())).or_else(|| reg.and_then(|r| r.status_updated_at)),
            last_prompt_at: tr
                .and_then(|t| t.last_prompt_at)
                .or_else(|| reg.and_then(|r| r.started_at))
                .or_else(|| tr.and_then(|t| t.started_at))
                .unwrap_or(last_activity),
            last_activity,
            turn_ended: tr.and_then(|t| t.ended_at),
            input_at: tr.and_then(|t| t.input_at),
            excerpt,
            branch: tr.and_then(|t| t.git_branch.clone()),
            attach_command,
            remote_control: reg.and_then(|r| r.remote_control.clone()),
            stalled_since,
            alive_at: quiet.subagent_at,
            background: background.then(|| quiet.running.unwrap_or_default().to_string()),
            agents,
            tasks: reg.zip(tr).map(|(r, t)| claude_tasks(r, t, now)).unwrap_or_default(),
            app_account: account.home_path() == crate::util::home().join(".claude"),
            limit,
            connection_lost,
            api_error,
            signed_out,
            cut_off,
            turn_open,
            flagged: tr.is_some_and(|t| t.flagged),
            blocked,
            blocked_replies: tr.map(|t| BlockedReplies { times: t.refusals.times, switched_to: t.refusals.switched_to.clone(), by: None }),
            model: tr.and_then(|t| t.model.clone()),
            effort: tr.and_then(|t| t.effort.clone()),
            mode: tr.and_then(|t| t.permission_mode.as_deref()).and_then(session_mode),
            context: tr.and_then(|t| t.context).map(|used| ContextUse { used, window: tr.and_then(|t| t.window_model.as_deref().or(t.model.as_deref())).and_then(crate::prices::context_window) }),
            // Held only while it runs: the lock and the cleanup at exit are its process's.
            own_worktree: tr.and_then(|t| t.own_worktree.clone()).filter(|_| reg.is_some()),
            color: tr.and_then(|t| t.color.as_deref()).and_then(crate::emblems::harness_color),
            headless,
            queued_at: held.iter().map(|m| m.at).max(),
            queued: held,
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
    use crate::board::{apply_insight, session_headline, settle_background_insight};
    use crate::claude::transcript::parse_lines;
    use crate::claude::{Background, BackgroundAgent, Held, ShellEnd};
    use crate::model::{QueuedMessage, SessionInsight, SessionLimit};

    const NOW: i64 = 1_790_200_000_000;

    fn acct(name: &str) -> AccountCfg {
        AccountCfg { name: name.into(), harness: "claude".into(), home: format!("~/.{name}"), command: Some(name.into()), start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None }
    }

    fn reg(status: &str, updated: i64) -> RegistryEntry {
        RegistryEntry {
            pid: 1,
            session_id: "abc1234567".into(),
            cwd: "/r/spark-portal/apps/server".into(),
            status: status.into(),
            kind: Some("interactive".into()),
            job_id: None,
            parked_job: None,
            spare: false,
            entrypoint: Some("cli".into()),
            name: Some("spark-portal-8f".into()),
            name_source: Some("derived".into()),
            started_at: Some(NOW - 3_600_000),
            status_updated_at: Some(updated),
            ..Default::default()
        }
    }

    fn tr() -> TranscriptInfo {
        TranscriptInfo {
            session_id: "abc1234567".into(),
            cwd: "/r/spark-portal/apps/server".into(),
            title: Some("Portal daily log + photo sync".into()),
            pending_tool: Some("Bash · `yarn mikro-orm migration:up`".into()),
            last_tool: Some("running `yarn test`".into()),
            last_text: Some("Done.".into()),
            last_ts: NOW - 60_000,
            ..Default::default()
        }
    }

    fn insight(f: impl FnOnce(&mut SessionInsight)) -> SessionInsight {
        let mut i = SessionInsight::default();
        f(&mut i);
        i
    }

    #[test]
    fn a_claude_session_lists_what_its_running_turn_holds_of_yours() {
        let held = |id: &str, text: &str| QueuedMessage::new(id, NOW - 5_000, text);
        let queue = vec![held("q1", "Also check the docs"), held("q2", "<task-notification>\n</task-notification>")];
        let t = TranscriptInfo { queue, ..tr() };
        let s = claude_session(&acct("claude"), Some(&reg("busy", NOW)), Some(&t), 0, NOW, &Quiet::default()).unwrap();
        assert_eq!((s.queued.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), s.queued_at), (vec!["q1"], Some(NOW - 5_000)));
        assert_eq!(claude_session(&acct("claude"), Some(&reg("waiting", NOW)), Some(&t), 0, NOW, &Quiet::default()).unwrap().queued.len(), 1);
        for s in [claude_session(&acct("claude"), Some(&reg("idle", NOW)), Some(&t), 0, NOW, &Quiet::default()), claude_session(&acct("claude"), None, Some(&t), 0, NOW, &Quiet::default())] {
            let s = s.unwrap();
            assert_eq!((s.queued.len(), s.queued_at), (0, None));
        }
    }

    #[test]
    fn maps_claude_statuses() {
        let a = acct("claude2");
        let s = |status: &str, updated: i64, seen: i64| claude_session(&a, Some(&reg(status, updated)), Some(&tr()), seen, NOW, &Quiet::default()).unwrap().status;
        assert_eq!(s("busy", NOW, 0), Status::Working);
        assert_eq!(s("shell", NOW, 0), Status::Working);
        assert_eq!(s("waiting", NOW, 0), Status::Needs);
        assert_eq!(s("idle", NOW - 10, NOW - 100), Status::Unread);
        assert_eq!(s("idle", NOW - 100, NOW - 10), Status::Idle);
        let stopped = claude_session(&a, None, Some(&tr()), NOW - 10, NOW, &Quiet::default()).unwrap();
        assert_eq!(stopped.status, Status::Stopped);
        assert!(!stopped.live);
        assert_eq!(stopped.resume_command.as_deref(), Some("claude2 --resume abc1234567"));
        assert_eq!(stopped.open_target, "s|claude:claude2:abc1234567|resume");
        assert_eq!(stopped.title, "Portal daily log + photo sync");
    }

    #[test]
    fn a_name_given_a_session_comes_before_the_ones_claude_code_gives_it() {
        let a = acct("claude2");
        let title = |t: &TranscriptInfo| claude_session(&a, None, Some(t), NOW - 10, NOW, &Quiet::default()).unwrap().title;
        let own = TranscriptInfo { title: None, agent_name: Some("Atlas nightly sync".into()), ai_title: Some("Atlas sync, nightly".into()), ..tr() };
        assert_eq!(title(&own), "Atlas nightly sync");
        assert_eq!(title(&TranscriptInfo { title: Some("Nightly digest".into()), ..own }), "Nightly digest");
    }

    #[test]
    fn a_turn_you_havent_seen_outlives_its_process() {
        let a = acct("claude2");
        let unseen = claude_session(&a, None, Some(&tr()), NOW - 120_000, NOW, &Quiet::default()).unwrap();
        assert_eq!((unseen.status, unseen.live, unseen.excerpt.as_deref()), (Status::Unread, false, Some("Done.")));
        assert_eq!(unseen.open_target, "s|claude:claude2:abc1234567|resume");
        let mut asks = unseen.clone();
        apply_insight(&mut asks, &insight(|i| i.asks_you = Some(0.9)));
        assert_eq!(asks.status, Status::Needs);
        let limited = TranscriptInfo { limit: Some(SessionLimit { at: NOW - 60_000, ..Default::default() }), ..tr() };
        assert_eq!(claude_session(&a, None, Some(&limited), NOW - 120_000, NOW, &Quiet::default()).unwrap().status, Status::Error);
        assert_eq!(claude_session(&a, None, Some(&tr()), NOW - 60_000, NOW, &Quiet::default()).unwrap().status, Status::Stopped);
        let old = TranscriptInfo { last_ts: NOW - 3 * DAY_MS, ..tr() };
        assert_eq!(claude_session(&a, None, Some(&old), 0, NOW, &Quiet::default()).unwrap().status, Status::Stopped);
        let recent = TranscriptInfo { last_ts: NOW - 3 * DAY_MS + 60_000, ..tr() };
        assert_eq!(claude_session(&a, None, Some(&recent), 0, NOW, &Quiet::default()).unwrap().status, Status::Unread);
    }

    #[test]
    fn a_held_message_is_what_it_waits_on() {
        let a = acct("claude2");
        let held = Held { id: "h1".into(), from: "“Review 1021”".into(), count: 1, at: NOW - 30_000, ..Default::default() };
        let s = |t: &TranscriptInfo| claude_session(&a, Some(&reg("waiting", NOW - 30_000)), Some(t), 0, NOW, &Quiet::default()).unwrap();
        let idle = s(&TranscriptInfo { held: Some(held.clone()), pending_tool: None, ..tr() });
        assert_eq!((idle.status, idle.excerpt.as_deref()), (Status::Needs, Some("Held message from “Review 1021”")));
        assert_eq!(session_headline(&idle), ("`claude2` holds a message for you · Portal daily log + photo sync".to_string(), Some("from “Review 1021”".to_string())));
        let busy = s(&TranscriptInfo { held: Some(held.clone()), pending_tool_at: Some(NOW - 40_000), ..tr() });
        assert_eq!(busy.excerpt.as_deref(), Some("Held message from “Review 1021”"));
        let since = s(&TranscriptInfo { held: Some(held), pending_tool_at: Some(NOW - 10_000), ..tr() });
        assert_eq!(since.excerpt.as_deref(), Some("Bash · `yarn mikro-orm migration:up`"));
    }

    /// A message held while its turn is over is all it waits on, and a run's message that goes in
    /// under the dialog is a turn beneath it until that turn ends, the message still held: lines
    /// as 2.1.337 wrote them in tmux (2026-12-05).
    #[test]
    fn a_held_message_is_all_it_waits_on_between_turns() {
        let a = acct("claude2");
        let line = |v: serde_json::Value| v.to_string();
        let ended = [
            line(serde_json::json!({ "type": "user", "timestamp": "2026-12-05T17:58:50.006Z", "origin": { "kind": "human" }, "message": { "role": "user", "content": "Reply with just OK." } })),
            line(serde_json::json!({ "type": "assistant", "timestamp": "2026-12-05T17:58:50.875Z", "message": { "role": "assistant", "stop_reason": "end_turn", "content": [{ "type": "text", "text": "OK" }] } })),
            line(serde_json::json!({ "type": "system", "subtype": "turn_duration", "timestamp": "2026-12-05T17:58:50.905Z" })),
            line(serde_json::json!({ "type": "system", "subtype": "informational", "timestamp": "2026-12-05T17:59:03.681Z", "uuid": "h1", "content": "Held peer message — from an unidentified session [verified pid 88089] (peer claims name: kestrel-review); preview: «Please create HELD.txt.» — not delivered to Claude (1 held). The sender did not attest its permission mode and this session bypasses prompts. Review it below, or set \"crossSessionInbound\" to \"accept\"." })),
        ];
        let run = line(serde_json::json!({ "type": "user", "isMeta": true, "timestamp": "2026-12-05T17:59:11.515Z", "origin": { "kind": "peer", "name": "Codealong", "fromMode": "bypass", "body": "Create RUN.txt." }, "message": { "role": "user", "content": "Another Claude session sent a message:\n<cross-session-message from-name=\"Codealong\" from-mode=\"bypass\">\nCreate RUN.txt.\n</cross-session-message>" } }));
        let replied = [
            line(serde_json::json!({ "type": "assistant", "timestamp": "2026-12-05T17:59:13.986Z", "message": { "role": "assistant", "stop_reason": "end_turn", "content": [{ "type": "text", "text": "DONE" }] } })),
            line(serde_json::json!({ "type": "system", "subtype": "turn_duration", "timestamp": "2026-12-05T17:59:14.000Z" })),
        ];
        let s = |lines: &[String]| {
            let t = crate::claude::transcript::parse_lines("", &(lines.join("\n") + "\n"));
            claude_session(&a, Some(&reg("waiting", NOW - 30_000)), Some(&t), 0, NOW, &Quiet::default()).unwrap()
        };
        let between = s(&ended);
        assert!(board::holds_only_a_message(&between), "{:?} {:?}", between.excerpt, between.turn_ended);
        let under = s(&[&ended[..], &[run.clone()]].concat());
        assert_eq!((under.need(), board::holds_only_a_message(&under)), (Some(crate::model::Need::Message), false));
        assert!(board::holds_only_a_message(&s(&[&ended[..], &[run], &replied[..]].concat())));
    }

    #[test]
    fn a_jobs_question_is_what_it_waits_on() {
        let a = acct("claude");
        let job = RegistryEntry { kind: Some("bg".into()), job_id: Some("1a2b3c4d".into()), asks: Some("Keep its settings?\n(ticks every 15 min)".into()), ..reg("waiting", NOW - 30_000) };
        let s = claude_session(&a, Some(&job), Some(&TranscriptInfo { pending_tool: None, ..tr() }), 0, NOW, &Quiet::default()).unwrap();
        assert_eq!((s.status, s.excerpt.as_deref()), (Status::Needs, Some("Asks you · Keep its settings?")));
        assert_eq!(session_headline(&s), ("`claude` asks you · Portal daily log + photo sync".to_string(), Some("Keep its settings?".to_string())));
    }

    #[test]
    fn a_turn_a_usage_limit_stopped_needs_you_until_seen() {
        let a = acct("claude2");
        let limit = SessionLimit { meter: Some("session".into()), at: NOW - 10, ..Default::default() };
        let t = TranscriptInfo { limit: Some(limit.clone()), last_text: Some("You've hit your session limit · resets 6:10pm".into()), ..tr() };
        let s = |status: &str, seen: i64| claude_session(&a, Some(&reg(status, NOW - 10)), Some(&t), seen, NOW, &Quiet::default()).unwrap();
        let unseen = s("idle", NOW - 100);
        assert_eq!((unseen.status, unseen.limit.as_ref()), (Status::Error, Some(&limit)));
        assert_eq!(session_headline(&unseen), ("`claude2` hit its usage limit · Portal daily log + photo sync".to_string(), Some("You've hit your session limit · resets 6:10pm".to_string())));
        let seen = s("idle", NOW);
        assert_eq!((seen.status, seen.limit.is_some()), (Status::Idle, true));
        let busy = s("busy", NOW - 100);
        assert_eq!((busy.status, busy.limit), (Status::Working, None));
    }

    #[test]
    fn a_turn_a_lost_connection_ended_says_so_until_it_works_again() {
        let a = acct("claude");
        let t = TranscriptInfo { connection_lost: Some(NOW - 10), ..tr() };
        let s = |status: &str| claude_session(&a, Some(&reg(status, NOW - 10)), Some(&t), 0, NOW, &Quiet::default()).unwrap();
        let ended = s("idle");
        assert_eq!((ended.status, ended.connection_lost), (Status::Unread, Some(ConnectionLost { at: NOW - 10, continues: false })));
        let busy = s("busy");
        assert_eq!((busy.status, busy.connection_lost), (Status::Working, None));
    }

    #[test]
    fn a_turn_its_provider_blocked_says_so_and_one_it_went_on_after_says_how_often() {
        let a = acct("claude");
        let s = |t: &TranscriptInfo, status: &str| claude_session(&a, Some(&reg(status, NOW - 10)), Some(t), 0, NOW, &Quiet::default()).unwrap();
        let t = TranscriptInfo { flagged: true, blocked: Some(crate::model::ApiError { at: NOW - 10, said: "Opus 5.6 can't help with this.".into() }), refusals: super::super::refusals::Refusals { times: 2, ..Default::default() }, ..tr() };
        let ended = s(&t, "idle");
        assert_eq!(ended.blocked, Some(Blocked { at: NOW - 10, by: Some("Anthropic".into()), said: "Opus 5.6 can't help with this.".into() }));
        assert_eq!((ended.flagged, ended.blocked_replies.is_some(), ended.api_error.is_some()), (true, false, false));
        // While it's told to go on, its turn runs.
        assert_eq!(s(&t, "busy").blocked, None);
        let went_on = TranscriptInfo { flagged: false, blocked: None, ..t };
        let got_past = s(&went_on, "idle");
        assert_eq!((got_past.flagged, got_past.blocked_replies), (false, Some(BlockedReplies { by: Some("Anthropic".into()), times: 2, switched_to: None })));
        assert_eq!(s(&tr(), "idle").blocked_replies, None);
    }

    /// As it was found (2026-12-27): the network dropped, and a turn that had left a command running
    /// in the background ended on a refused connection. The session waited on the command, so what
    /// its turn ended on went unsaid and nothing told it to carry on: it sat still for the 17
    /// minutes the command had left. A usage limit and a sign-in turned down went unsaid the same
    /// way, and so did each with agents left running. The lines are as Claude Code writes them, cut
    /// to the fields that matter here.
    #[test]
    fn a_turn_that_stopped_says_so_while_what_it_left_running_goes_on() {
        use serde_json::json;
        let at = |s: i64| NOW - 600_000 + s * 1_000;
        let user = |s: i64, id: &str, r: serde_json::Value| json!({"type": "user", "timestamp": crate::util::iso_utc(at(s)), "message": {"content": [{"type": "tool_result", "tool_use_id": id, "content": "Running."}]}, "toolUseResult": r}).to_string();
        let shell = user(1, "t1", json!({"stdout": "", "backgroundTaskId": "bq4n8x2w7"}));
        let agent = user(1, "t1", json!({"status": "async_launched", "agentId": "a1", "description": "Read the changelog"}));
        let stop = |fields: serde_json::Value, text: &str| {
            let mut v = json!({"type": "assistant", "timestamp": crate::util::iso_utc(at(60)), "isApiErrorMessage": true, "message": {"model": "<synthetic>", "stop_reason": "stop_sequence", "content": [{"type": "text", "text": text}]}});
            v.as_object_mut().unwrap().extend(fields.as_object().unwrap().clone());
            v.to_string()
        };
        let lost = stop(json!({"error": "server_error"}), "API Error: Connection refused — a firewall or proxy may be blocking it (ECONNREFUSED)");
        let limit = stop(json!({"error": "rate_limit", "apiErrorStatus": 429, "quotaLimits": {"rateLimitType": "seven_day", "resetsAt": (NOW + 3_600_000) / 1_000}}), "You've hit your weekly limit");
        let out = stop(json!({"error": "authentication_failed", "apiErrorStatus": 401}), "OAuth token revoked · Please run /login");
        let notice = json!({"type": "user", "timestamp": crate::util::iso_utc(at(300)), "origin": {"kind": "task-notification"}, "message": {"content": "<task-notification>\n<task-id>bq4n8x2w7</task-id>\n<status>completed</status>\n</task-notification>"}}).to_string();

        let a = acct("claude");
        let build = "npm run build";
        let app = |status: &str| RegistryEntry { entrypoint: Some("sdk-ts".into()), ..reg(status, at(60)) };
        let row = |r: &RegistryEntry, lines: &[&str]| {
            let t = parse_lines("", &lines.join("\n"));
            claude_session(&a, Some(r), Some(&t), 0, NOW, &Quiet { running: Some(build), ..Quiet::default() }).unwrap()
        };
        let stops = |s: &Session| (s.connection_lost.as_ref().map(|l| l.at), s.limit.as_ref().map(|l| l.at), s.signed_out.as_ref().map(|o| o.at));
        // One Codealong or the Claude app runs, whose registry entry says idle; one in a terminal;
        // and one busy only with the agents its turn left.
        for (r, left, excerpt) in [(app("idle"), &shell, "Waiting on `npm run build`"), (reg("shell", at(60)), &shell, "Waiting on `npm run build`"), (reg("busy", at(0)), &agent, "Waiting on a background agent · Read the changelog")] {
            assert_eq!(stops(&row(&r, &[left, &lost])), (Some(at(60)), None, None), "{} {excerpt}", r.status);
            assert_eq!(stops(&row(&r, &[left, &limit])), (None, Some(at(60)), None), "{} {excerpt}", r.status);
            assert_eq!(stops(&row(&r, &[left, &out])), (None, None, Some(at(60))), "{} {excerpt}", r.status);
            // It goes on waiting on them, by its row.
            let s = row(&r, &[left, &lost]);
            assert_eq!((s.status, s.excerpt.as_deref(), s.waits_in_background()), (Status::Working, Some(excerpt), true));
            assert_eq!(s.api_error.as_ref().map(|e| e.said.starts_with("Connection refused")), Some(true));
        }
        // What it left running ended and began its next turn, which has said nothing yet: it's in
        // a turn, whichever of its registry entry and its transcript says so first.
        for r in [app("busy"), app("idle"), reg("busy", at(300)), reg("shell", at(60))] {
            let other = shell.replace("bq4n8x2w7", "bz1k5t8r3");
            let s = row(&r, &[&shell, &other, &lost, &notice]);
            assert_eq!((s.status, stops(&s)), (Status::Working, (None, None, None)), "{}", r.status);
        }
        assert_eq!(stops(&row(&app("busy"), &[&shell, &lost])), (None, None, None), "its registry entry first");
    }

    #[test]
    fn the_color_it_was_given_is_kept_by_name() {
        let a = acct("claude");
        let s = |color: Option<&str>| claude_session(&a, Some(&reg("idle", NOW)), Some(&TranscriptInfo { color: color.map(String::from), ..tr() }), 0, NOW, &Quiet::default()).unwrap().color;
        assert_eq!((s(Some("Cyan")), s(Some("orange")), s(Some("default")), s(Some("mauve")), s(None)), (Some("cyan".into()), Some("orange".into()), None, None, None));
    }

    #[test]
    fn a_background_job_is_attached_not_focused() {
        let a = acct("claude2");
        let mut r = reg("idle", NOW);
        r.kind = Some("bg".into());
        r.job_id = Some("6e07c149".into());
        let s = claude_session(&a, Some(&r), Some(&tr()), 0, NOW, &Quiet::default()).unwrap();
        assert_eq!(s.attach_command.as_deref(), Some("claude2 attach 6e07c149"));
        assert_eq!(s.open_target, "s|claude:claude2:abc1234567|attach");
    }

    #[test]
    fn a_conversation_moved_to_the_background_shows_once_as_its_job() {
        let mut old = tr();
        old.continued_in = Some("398f3533-73b3".into());
        let moves = |live: &[&str], talked: bool| {
            let job = TranscriptInfo { session_id: "398f3533-73b3".into(), ..tr() };
            let mut transcripts: HashMap<&str, &TranscriptInfo> = HashMap::from([("abc1234567", &old)]);
            if talked {
                transcripts.insert("398f3533-73b3", &job);
            }
            claude_moves(&live.iter().copied().collect(), &transcripts)
        };
        let running = moves(&["398f3533-73b3"], false);
        assert_eq!(running.from, HashMap::from([("398f3533-73b3".to_string(), "abc1234567".to_string())]));
        assert_eq!(running.moved, HashMap::from([("abc1234567".to_string(), "398f3533-73b3".to_string())]));
        let talked = moves(&["398f3533-73b3"], true);
        assert!(talked.from.is_empty());
        assert_eq!(talked.moved.len(), 1);
        assert_eq!(moves(&[], true).moved.len(), 1);
        assert!(moves(&[], false).moved.is_empty());
        assert!(moves(&["abc1234567", "398f3533-73b3"], false).moved.is_empty());
    }

    #[test]
    fn a_moved_conversation_keeps_its_place_and_what_you_saw() {
        let a = acct("claude2");
        let old = TranscriptInfo { started_at: Some(NOW - 5 * 3_600_000), last_prompt_at: Some(NOW - 2 * 3_600_000), last_ts: NOW - 3_600_000, ..tr() };
        let mut job = reg("idle", NOW - 60_000);
        job.session_id = "398f3533-73b3".into();
        job.kind = Some("bg".into());
        job.job_id = Some("398f3533".into());
        job.started_at = Some(NOW - 61_000);
        let moved = moved_registry(&job, &old);
        let s = claude_session(&a, Some(&moved), Some(&old), NOW - 30 * 60_000, NOW, &Quiet::default()).unwrap();
        assert_eq!(s.status, Status::Idle);
        assert_eq!((s.started_at, s.last_prompt_at, s.last_activity), (Some(NOW - 5 * 3_600_000), NOW - 2 * 3_600_000, NOW - 3_600_000));
        assert_eq!(s.excerpt.as_deref(), Some("Done."));
        assert_eq!(s.attach_command.as_deref(), Some("claude2 attach 398f3533"));
        assert_eq!(claude_session(&a, Some(&moved), Some(&old), NOW - 2 * 3_600_000, NOW, &Quiet::default()).unwrap().status, Status::Unread);
        assert_eq!(moved_registry(&reg("busy", NOW - 1_000), &old).status_updated_at, Some(NOW - 1_000));
    }

    #[test]
    fn a_restarted_process_that_has_said_nothing_since_keeps_its_place_and_what_you_saw() {
        let a = acct("claude");
        let said = TranscriptInfo { started_at: Some(NOW - 5 * 3_600_000), last_prompt_at: Some(NOW - 4 * 3_600_000), last_ts: NOW - 3 * 3_600_000, ..tr() };
        let job = |status: &str, updated: i64| RegistryEntry { kind: Some("bg".into()), job_id: Some("b887d77f".into()), started_at: Some(NOW - 60_000), ..reg(status, updated) };
        let s = claude_session(&a, Some(&job("idle", NOW - 58_000)), Some(&said), NOW - 2 * 3_600_000, NOW, &Quiet::default()).unwrap();
        assert_eq!(s.status, Status::Idle);
        assert_eq!((s.started_at, s.status_since, s.last_activity), (Some(NOW - 5 * 3_600_000), Some(NOW - 3 * 3_600_000), NOW - 3 * 3_600_000));
        assert_eq!(s.excerpt.as_deref(), Some("Done."));
        assert_eq!(claude_session(&a, Some(&job("idle", NOW - 58_000)), Some(&said), NOW - 4 * 3_600_000, NOW, &Quiet::default()).unwrap().status, Status::Unread);
        let answered = TranscriptInfo { last_ts: NOW - 10_000, ..said.clone() };
        let s = claude_session(&a, Some(&job("idle", NOW - 9_000)), Some(&answered), NOW - 2 * 3_600_000, NOW, &Quiet::default()).unwrap();
        assert_eq!((s.status, s.started_at, s.last_activity), (Status::Unread, Some(NOW - 60_000), NOW - 9_000));
        let busy = claude_session(&a, Some(&job("busy", NOW - 30_000)), Some(&said), NOW - 2 * 3_600_000, NOW, &Quiet::default()).unwrap();
        assert_eq!((busy.status, busy.started_at), (Status::Working, Some(NOW - 60_000)));
    }

    #[test]
    fn a_conversation_compacted_while_idle_keeps_its_place_and_what_you_saw() {
        let a = acct("claude");
        let compacted = TranscriptInfo { last_ts: NOW - 50_000, compacted: Some(NOW - 3_600_000), ..tr() };
        let seen = NOW - 30 * 60_000;
        let s = claude_session(&a, Some(&reg("idle", NOW - 49_000)), Some(&compacted), seen, NOW, &Quiet::default()).unwrap();
        assert_eq!((s.status, s.status_since, s.last_activity), (Status::Idle, Some(NOW - 3_600_000), NOW - 3_600_000));
        assert_eq!(s.excerpt.as_deref(), Some("Done."));
        assert_eq!(claude_session(&a, Some(&reg("idle", NOW - 49_000)), Some(&compacted), NOW - 2 * 3_600_000, NOW, &Quiet::default()).unwrap().status, Status::Unread);
        assert_eq!(claude_session(&a, None, Some(&compacted), seen, NOW, &Quiet::default()).unwrap().status, Status::Stopped);
        let said = TranscriptInfo { compacted: None, ..compacted.clone() };
        assert_eq!(claude_session(&a, Some(&reg("idle", NOW - 49_000)), Some(&said), seen, NOW, &Quiet::default()).unwrap().status, Status::Unread);
        assert_eq!(claude_session(&a, Some(&reg("busy", NOW - 30_000)), Some(&compacted), seen, NOW, &Quiet::default()).unwrap().status, Status::Working);
    }

    #[test]
    fn a_long_silent_busy_session_is_stuck() {
        let a = acct("claude2");
        let mut t = tr();
        t.last_ts = NOW - 3 * DAY_MS;
        let r = reg("busy", NOW - 3 * DAY_MS);
        let stuck = claude_session(&a, Some(&r), Some(&t), 0, NOW, &Quiet { subagent_at: None, running: Some("gcloud auth login"), ..Default::default() }).unwrap();
        assert_eq!(stuck.status, Status::Needs);
        assert_eq!(stuck.stalled_since, Some(NOW - 3 * DAY_MS));
        assert_eq!(stuck.excerpt.as_deref(), Some(format!("Stuck on `gcloud auth login` for {{for:{}}}", NOW - 3 * DAY_MS).as_str()));
        assert_eq!(session_headline(&stuck).0, "`claude2` is stuck · Portal daily log + photo sync");
        // An agent that looked into it and tagged it as polling or running a job has it working
        // again; its tag of a server says nothing of why the turn is quiet.
        let tagged = |kind: &str| {
            let mut s = stuck.clone();
            crate::board::apply_insight(&mut s, &crate::model::SessionInsight { background: Some(kind.into()), by: Some("codex:kestrel:boss".into()), ..Default::default() });
            (s.status, s.stalled_since)
        };
        for kind in ["polling", "job"] {
            assert_eq!(tagged(kind), (Status::Working, None), "{kind}");
        }
        assert_eq!(tagged("server"), (Status::Needs, stuck.stalled_since));
        let silent = claude_session(&a, Some(&r), Some(&t), 0, NOW, &Quiet::default()).unwrap();
        assert!(silent.excerpt.as_deref().unwrap_or_default().starts_with("No activity for {for:"));
        let sub = claude_session(&a, Some(&r), Some(&t), 0, NOW, &Quiet { subagent_at: Some(NOW - 60_000), running: None, ..Default::default() }).unwrap();
        assert_eq!(sub.status, Status::Working);
        // Its subagents' logs say it's alive where its own transcript doesn't, for the rule that
        // speaks of a session Codealong runs, whatever its reader said (`apply_stalled_turn`).
        assert_eq!(sub.alive_at, Some(NOW - 60_000));
        assert!(sub.last_activity < NOW - 60_000);
        t.last_ts = NOW - 60_000;
        let busy = claude_session(&a, Some(&reg("busy", NOW - 3 * DAY_MS)), Some(&t), 0, NOW, &Quiet::default()).unwrap();
        assert_eq!(busy.status, Status::Working);
        assert_eq!(busy.stalled_since, None);
    }

    #[test]
    fn an_approval_up_in_the_claude_app_needs_you() {
        let a = acct("claude");
        let mut t = tr();
        t.last_ts = NOW - 12 * 3_600_000;
        let r = reg("busy", NOW - DAY_MS);
        let ask = Ask { id: "a1".into(), session: "local_c3".into(), tool: "browser:screenshot".into(), site: Some("https://app.northwind.dev".into()), at: NOW - 12 * 3_600_000 };
        let quiet = Quiet { app_ask: Some(&ask), ..Default::default() };
        let s = claude_session(&a, Some(&r), Some(&t), 0, NOW, &quiet).unwrap();
        assert_eq!((s.status, s.stalled_since), (Status::Needs, None), "waiting on you, not stuck");
        assert_eq!(s.status_since, Some(NOW - 12 * 3_600_000), "since the app asked, not since the turn began");
        assert_eq!(s.excerpt.as_deref(), Some("browser · screenshot · `app.northwind.dev`"));
        t.last_ts = NOW - 5_000;
        assert_eq!(claude_session(&a, Some(&r), Some(&t), 0, NOW, &quiet).unwrap().status, Status::Needs);
        assert_eq!(claude_session(&a, Some(&reg("idle", NOW - 1_000)), Some(&t), 0, NOW, &quiet).unwrap().status, Status::Unread);
    }

    #[test]
    fn a_command_left_running_in_the_background_is_never_stuck() {
        let a = acct("claude2");
        let mut t = tr();
        t.last_ts = NOW - 3 * DAY_MS;
        let r = reg("shell", NOW - 3 * DAY_MS);
        let poll = "while true; do sleep 60; gh pr view 1054 --json reviewDecision; done";
        let s = claude_session(&a, Some(&r), Some(&t), 0, NOW, &Quiet { subagent_at: None, running: Some(poll), ..Default::default() }).unwrap();
        assert_eq!((s.status, s.stalled_since), (Status::Working, None));
        assert!(s.excerpt.as_deref().unwrap().starts_with("Waiting on `while true; do sleep 60;"), "{:?}", s.excerpt);
        assert_eq!(s.background.as_deref(), Some(poll));
        assert_eq!(serde_json::to_value(&s).unwrap()["background"], poll);
        let unknown = claude_session(&a, Some(&r), Some(&t), 0, NOW, &Quiet::default()).unwrap();
        assert_eq!((unknown.status, unknown.excerpt.as_deref()), (Status::Working, Some("Waiting on a command in the background")));
        assert_eq!(serde_json::to_value(&unknown).unwrap()["background"], "", "a command it couldn't read still waits");
        assert_eq!(claude_busy_since(Some(&r), Some(&t)), None);
    }

    #[test]
    fn a_background_command_that_sits_still_is_left_running() {
        let a = acct("claude2");
        let r = reg("shell", NOW - DAY_MS);
        let login = "spruce login --host https://app.spruce.example";
        let at = |active_at| Quiet { running: Some(login), background_active_at: Some(active_at), ..Quiet::default() };
        let busy = claude_session(&a, Some(&r), Some(&tr()), 0, NOW, &at(NOW - 60_000)).unwrap();
        assert_eq!(busy.status, Status::Working);
        let left = claude_session(&a, Some(&r), Some(&tr()), 0, NOW, &at(NOW - BACKGROUND_QUIET_MS)).unwrap();
        assert_eq!((left.status, left.excerpt.as_deref()), (Status::Unread, Some("Left running · `spruce login --host https://app.spruce.example`")));
        assert_eq!(left.background.as_deref(), Some(login));
        let seen = claude_session(&a, Some(&r), Some(&tr()), NOW, NOW, &at(NOW - BACKGROUND_QUIET_MS)).unwrap();
        assert_eq!(seen.status, Status::Idle);
        let mut stuck = left.clone();
        apply_insight(&mut stuck, &insight(|i| (i.background, i.background_p) = (Some("stalled".into()), Some(0.9))));
        assert_eq!(stuck.status, Status::Needs);
        let mut poll = left.clone();
        apply_insight(&mut poll, &insight(|i| (i.background, i.background_p) = (Some("polling".into()), Some(0.9))));
        assert_eq!((poll.status, poll.excerpt), (Status::Unread, left.excerpt.clone()));
        let orphan = Quiet { running: Some("until grep -q exit out; do sleep 5; done"), background_active_at: Some(NOW), background_orphaned: true, ..Quiet::default() };
        let mut orphaned = claude_session(&a, Some(&r), Some(&tr()), 0, NOW, &orphan).unwrap();
        assert_eq!((orphaned.status, orphaned.excerpt.as_deref()), (Status::Unread, Some("Left running · `until grep -q exit out; do sleep 5; done`")));
        apply_insight(&mut orphaned, &insight(|i| (i.background, i.background_p) = (Some("polling".into()), Some(1.0))));
        assert_eq!(orphaned.status, Status::Unread);
        let seen_orphan = claude_session(&a, Some(&r), Some(&tr()), NOW, NOW, &orphan).unwrap();
        assert_eq!(seen_orphan.status, Status::Idle);
    }

    #[test]
    fn a_session_without_a_terminal_waits_on_the_command_it_left_running() {
        let a = acct("claude");
        let r = RegistryEntry { entrypoint: Some("sdk-ts".into()), ..reg("idle", NOW - 60_000) };
        let watch = "until [ -f /tmp/atlas/ready ]; do sleep 3; done";
        let shell = Shell { id: "b7k2m9p4q".into(), at: NOW - 61_000, command: watch.into(), monitor: true, ..Shell::default() };
        let t = TranscriptInfo { background: Background { shells: vec![shell], ..Default::default() }, ..tr() };
        let running = Quiet { running: Some(watch), ..Quiet::default() };
        let s = claude_session(&a, Some(&r), Some(&t), 0, NOW, &running).unwrap();
        assert_eq!((s.status, s.background.as_deref()), (Status::Working, Some(watch)));
        assert!(s.excerpt.as_deref().unwrap().starts_with("Waiting on `until [ -f"), "{:?}", s.excerpt);
        assert!(s.waits_in_background());
        // What's sent to a bot goes in meanwhile, though its record has the turn open.
        let hosted = Session { hosted: true, ..s.clone() };
        let board = crate::model::Board { lanes: vec![crate::fixtures::lane("/r", vec![hosted.clone()])], ..Default::default() };
        assert!(hosted.turn_open && !crate::schedules::holds_runs(&board, &hosted.key, |_| true));
        assert_eq!(s.tasks.iter().map(|t| (t.id.as_str(), t.command.as_str(), t.monitor)).collect::<Vec<_>>(), [("b7k2m9p4q", watch, true)]);
        assert_eq!(crate::insights::ask(&s, NOW).map(|(k, _)| k), Some(crate::insights::Kind::Background));
        let gone = claude_session(&a, Some(&r), Some(&t), 0, NOW, &Quiet::default()).unwrap();
        assert_eq!((gone.status, gone.background), (Status::Unread, None));
        assert!(listed_after_shells(Some(NOW - 61_000), &t) && listed_after_shells(Some(NOW), &t));
        assert!(!listed_after_shells(Some(NOW - 65_000), &t) && !listed_after_shells(None, &t));
        let restarted = RegistryEntry { started_at: Some(NOW - 30_000), ..r.clone() };
        assert_eq!(claude_session(&a, Some(&restarted), Some(&t), 0, NOW, &running).unwrap().status, Status::Unread);
        let terminal = reg("idle", NOW - 60_000);
        assert!(!untold_shell(&terminal, &t));
        assert_eq!(claude_session(&a, Some(&terminal), Some(&t), 0, NOW, &running).unwrap().status, Status::Unread);
    }

    #[test]
    fn lists_what_a_live_session_runs_in_the_background_and_what_just_ended() {
        const MIN: i64 = 60_000;
        let shell = |id: &str, at: i64, ended: Option<(i64, &str, i64)>| Shell { id: id.into(), at, command: format!("run {id}"), ended: ended.map(|(at, status, code)| ShellEnd { at, status: status.into(), exit_code: Some(code) }), ..Shell::default() };
        let r = reg("idle", NOW - 60 * MIN);
        let bg = Background {
            shells: vec![shell("b1", NOW - 50 * MIN, Some((NOW - MIN, "completed", 0))), shell("b2", NOW - 40 * MIN, None)],
            ended: vec![shell("b3", NOW - 45 * MIN, Some((NOW - 30 * MIN, "completed", 0))), shell("b4", NOW - 20 * MIN, Some((NOW - 3 * MIN, "failed", 1))), shell("b0", NOW - 90 * MIN, Some((NOW - 2 * MIN, "stopped", 0)))],
            ..Default::default()
        };
        let t = TranscriptInfo { background: bg, ..tr() };
        let tasks = claude_tasks(&r, &t, NOW);
        let listed: Vec<_> = tasks.iter().map(|t| (t.id.as_str(), t.ended_at, t.status.as_deref(), t.exit_code)).collect();
        assert_eq!(listed, [("b2", None, None, None), ("b4", Some(NOW - 3 * MIN), Some("failed"), Some(1)), ("b1", Some(NOW - MIN), Some("completed"), Some(0))]);
        assert_eq!(tasks[0].command, "run b2");
        let a = acct("claude");
        assert!(claude_session(&a, None, Some(&t), 0, NOW, &Quiet::default()).unwrap().tasks.is_empty());
        assert_eq!(claude_session(&a, Some(&r), Some(&t), 0, NOW, &Quiet::default()).unwrap().tasks, tasks);
    }

    #[test]
    fn a_turn_that_ended_with_agents_running_waits_on_them() {
        const MIN: i64 = 60_000;
        let a = acct("claude");
        let agent = |id: &str, at: i64, about: &str| BackgroundAgent { id: id.into(), at, about: about.into() };
        let r = reg("busy", NOW - 40 * MIN);
        let ended = NOW - 5 * MIN;
        let t = TranscriptInfo {
            ended_at: Some(ended),
            last_ts: ended,
            last_prompt_at: Some(NOW - 40 * MIN),
            last_text_tail: Some("Shall I file it with these dates?".into()),
            background: Background { agents: vec![agent("a1", NOW - 35 * MIN, "Draft the drift corrections"), agent("a2", NOW - 35 * MIN, "")], ..Default::default() },
            ..tr()
        };
        let quiet = Quiet { subagent_at: Some(NOW - 31 * MIN), ..Quiet::default() };
        let s = claude_session(&a, Some(&r), Some(&t), 0, NOW, &quiet).unwrap();
        assert_eq!((s.status, s.excerpt.as_deref(), s.stalled_since), (Status::Working, Some("Waiting on 2 background agents"), None), "not stuck past 30 minutes");
        assert_eq!((s.agents.len(), s.status_since, s.background.as_deref()), (2, Some(ended), None));
        assert!(s.waits_in_background() && s.left_running());
        assert!(!crate::harness::turn_running(&s), "there's no turn to stop");
        assert_eq!(serde_json::to_value(&s).unwrap()["agents"], serde_json::json!(["Draft the drift corrections", ""]));
        let one = TranscriptInfo { background: Background { agents: t.background.agents[..1].to_vec(), ..Default::default() }, ..t.clone() };
        assert_eq!(claude_session(&a, Some(&r), Some(&one), 0, NOW, &quiet).unwrap().excerpt.as_deref(), Some("Waiting on a background agent · Draft the drift corrections"));
        assert_eq!(crate::insights::ask(&s, NOW).map(|(k, _)| k), Some(crate::insights::Kind::Turn));
        let asks = insight(|i| i.asks_you = Some(0.9));
        let mut asked = s.clone();
        apply_insight(&mut asked, &asks);
        settle_background_insight(&mut asked, &asks, NOW - 10 * MIN, NOW);
        assert_eq!((asked.status, asked.asks, asked.excerpt.as_deref()), (Status::Needs, true, Some("Asks you · Shall I file it with these dates?")));
        let mut seen = s.clone();
        settle_background_insight(&mut seen, &asks, NOW, NOW);
        assert_eq!(seen.status, Status::Working);
        let mut waits = s.clone();
        settle_background_insight(&mut waits, &insight(|i| i.asks_you = Some(0.05)), 0, NOW);
        assert_eq!((waits.status, waits.excerpt), (Status::Working, s.excerpt.clone()));
        let turn = TranscriptInfo { ended_at: None, ..t.clone() };
        let working = claude_session(&a, Some(&r), Some(&turn), 0, NOW, &Quiet { subagent_at: Some(NOW), ..Quiet::default() }).unwrap();
        assert_eq!((working.status, working.agents.len(), working.excerpt.as_deref()), (Status::Working, 0, Some("running `yarn test`")));
        assert!(crate::harness::turn_running(&working));
        let restarted = RegistryEntry { started_at: Some(NOW - 30 * MIN), ..r.clone() };
        assert!(agents_left_running(&restarted, &t).is_empty());
        assert!(agents_left_running(&reg("idle", ended), &t).is_empty());
    }

    #[test]
    fn claude_excerpts_follow_status() {
        let a = acct("claude2");
        let needs = claude_session(&a, Some(&reg("waiting", NOW)), Some(&tr()), 0, NOW, &Quiet::default()).unwrap();
        assert_eq!(needs.excerpt.as_deref(), Some("Bash · `yarn mikro-orm migration:up`"));
        let working = claude_session(&a, Some(&reg("busy", NOW)), Some(&tr()), 0, NOW, &Quiet::default()).unwrap();
        assert_eq!(working.excerpt.as_deref(), Some("running `yarn test`"));
        let asked = TranscriptInfo { last_tool: None, last_prompt: Some("how is this going?".into()), ..tr() };
        let waiting = claude_session(&a, Some(&reg("busy", NOW)), Some(&asked), 0, NOW, &Quiet::default()).unwrap();
        assert_eq!(waiting.excerpt.as_deref(), Some("how is this going?"));
    }

    #[test]
    fn a_terminal_session_gone_partway_through_a_turn_was_cut_off() {
        let a = acct("claude2");
        let cut = TranscriptInfo { entrypoint: Some("cli".into()), unfinished: Some(NOW - 60_000), ..tr() };
        let gone = claude_session(&a, None, Some(&cut), 0, NOW, &Quiet::default()).unwrap();
        assert_eq!((gone.cut_off, gone.status, gone.live), (Some(NOW - 60_000), Status::Error, false));
        assert_eq!(gone.excerpt.as_deref(), Some("running `yarn test`"));
        assert_eq!(session_headline(&gone), ("`claude2` was cut off · Portal daily log + photo sync".to_string(), Some("running `yarn test`".to_string())));
        let seen = claude_session(&a, None, Some(&cut), NOW, NOW, &Quiet::default()).unwrap();
        assert_eq!((seen.cut_off, seen.status), (Some(NOW - 60_000), Status::Stopped));
        assert_eq!(claude_session(&a, Some(&reg("busy", NOW)), Some(&cut), 0, NOW, &Quiet::default()).unwrap().cut_off, None);
        for t in [
            TranscriptInfo { entrypoint: Some("claude-desktop".into()), ..cut.clone() },
            TranscriptInfo { entrypoint: Some("sdk-cli".into()), ..cut.clone() },
            TranscriptInfo { continued_in: Some("def".into()), ..cut.clone() },
        ] {
            assert_eq!(claude_session(&a, None, Some(&t), 0, NOW, &Quiet::default()).unwrap().cut_off, None, "{:?}", t.entrypoint);
        }
        let ended = TranscriptInfo { unfinished: None, ..cut };
        let done = claude_session(&a, None, Some(&ended), 0, NOW, &Quiet::default()).unwrap();
        assert_eq!((done.cut_off, done.status), (None, Status::Unread));
    }

    #[test]
    fn zero_turn_claude_sessions_stay_off_the_board_and_out_of_your_turn() {
        let a = acct("claude");
        let fresh = |status: &str, waiting_for: Option<&str>| RegistryEntry {
            name: Some("meadow-scratch".into()),
            waiting_for: waiting_for.map(String::from),
            ..reg(status, NOW - 10)
        };
        // Live idle tab or startup dialog before the first prompt has no turns yet.
        assert!(claude_session(&a, Some(&fresh("idle", None)), None, 0, NOW, &Quiet::default()).is_none());
        assert!(claude_session(&a, Some(&fresh("waiting", Some("dialog open"))), None, 0, NOW, &Quiet::default()).is_none());
        // Real mid-turn waits (`permission prompt` and `input needed`) stay Needs even without a
        // transcript on disk (e.g. when transcript persistence is disabled).
        for wait in [PERMISSION_PROMPT, INPUT_NEEDED] {
            let s = claude_session(&a, Some(&fresh("waiting", Some(wait))), None, 0, NOW, &Quiet::default()).unwrap();
            assert_eq!(s.status, Status::Needs, "{wait}");
        }
        // A metadata-only transcript (including a local `/model` switch with no prompt) stays off.
        let meta_only = TranscriptInfo { session_id: "empty0001".into(), cwd: "/r/meadow".into(), title: Some("meadow-scratch".into()), last_ts: NOW - 10, ..Default::default() };
        assert!(claude_session(&a, None, Some(&meta_only), 0, NOW, &Quiet::default()).is_none());
        assert!(claude_session(&a, Some(&fresh("idle", None)), Some(&meta_only), 0, NOW, &Quiet::default()).is_none());
        let dir = crate::fixtures::scratch("claude-model-only");
        let path = dir.join("empty0002.jsonl");
        let model_switch = serde_json::json!({
            "type": "user",
            "sessionId": "empty0002",
            "cwd": "/r/meadow",
            "timestamp": "2026-10-30T10:00:10.100Z",
            "message": { "role": "user", "content": "<local-command-stdout>Set model to `haiku (claude-haiku-4-5-20251001)`</local-command-stdout>" }
        });
        std::fs::write(&path, format!("{model_switch}\n")).unwrap();
        let (_, parsed, _) = crate::claude::transcript::parse_transcript(&path, NOW - 10, None).unwrap();
        assert_eq!(parsed.model.as_deref(), Some("claude-haiku-4-5-20251001"));
        assert!(!parsed.has_turns(), "a local /model switch alone is not a turn");
        assert!(claude_session(&a, Some(&fresh("idle", None)), Some(&parsed), 0, NOW, &Quiet::default()).is_none());
        // Once the first turn starts (busy), ACP holds turn state, or a prompt is recorded, it appears.
        let starting = claude_session(&a, Some(&fresh("busy", None)), None, 0, NOW, &Quiet::default()).unwrap();
        assert_eq!(starting.status, Status::Working);
        let hosted = claude_session(&a, Some(&fresh("waiting", None)), None, 0, NOW, &Quiet { hosted_turn: true, ..Default::default() }).unwrap();
        assert_eq!(hosted.status, Status::Needs);
        let prompted = TranscriptInfo { first_prompt: Some("Draft release notes".into()), ..meta_only };
        assert!(claude_session(&a, None, Some(&prompted), 0, NOW, &Quiet::default()).is_some());
    }
}
