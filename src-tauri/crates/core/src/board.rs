//! The board's rules (the engine's board.rs and board/) that need nothing above them, which the
//! engine's board.rs re-exports so its callers write `board::rule` as before: a session's excerpt
//! while it waits on your answer (`asks_you`, of the excerpts in board/sessions.rs), and a hosted
//! (ACP) session's live state laid over its status (`apply_hosted_status`, `went_on_by_itself`, of
//! the overlays in board/overlays.rs). acp.rs lays them on the sessions it runs, and is to go below
//! the engine. And what the board and the harnesses' interface hand each other: how a session's ways
//! to open are said (`Opens`), and what the board asks of a harness (`HarnessHooks`). With them, what
//! the engine's features ask of one session or of the board alone: whether it's in a turn, waits at
//! a prompt, was cut off partway or says its work landed, and which worktree a folder is in.

use std::cmp::Reverse;
use std::path::Path;

use codealong_model::bots::Item;

use crate::model::{Board, Harness, Lane, Need, Session, Status, Target};
use crate::util::one_line;

/// A session's excerpt while it waits on your answers to its questions: the first of them, as
/// the windows know it (`lanes.ts` reads the start).
pub fn asks_you(question: &str) -> String {
    format!("Asks you · {}", one_line(question, 160))
}

/// What a hosted (ACP) session reports about its current turn, for `apply_hosted_status`.
pub struct HostedStatus<'a> {
    pub permission: Option<(i64, &'a str)>,
    pub asks_aside: bool,
    pub running: bool,
    pub since: i64,
    pub tool: Option<&'a str>,
    pub cut_off_at: Option<i64>,
    pub not_cut_off_at: Option<i64>,
    pub cut_off_prompt_ms: i64,
    pub alive: bool,
    pub error: Option<&'a str>,
    pub seen_at: i64,
}

/// Whether a hosted session's records say its agent is taking a turn by itself (a background
/// command's notification woke it) after Codealong's last turn for it ended at `since`: working
/// or stalled, begun or written to since then, while its process lives. A lagging read of
/// Codealong's own turn has nothing after `since`. That turn's error is then behind the session,
/// and `acp.rs` drops it, so the session doesn't show it again once its own turn ends.
pub fn went_on_by_itself(s: &Session, alive: bool, since: i64) -> bool {
    alive && (s.status == Status::Working || s.stalled_since.is_some()) && s.status_since.unwrap_or(0).max(s.last_activity) > since
}

/// Whether a hosted turn's error is the lost connection its harness recorded, by its words. That
/// one reads as a finished turn that says so beside it, as it does in a session of a terminal,
/// rather than as an error for you or the session it helps: Codealong carries it on
/// (reconnect.rs). The record's words are cut to a line (`util::one_line`), so a long one is
/// matched up to where it was cut.
fn says_lost_connection(s: &Session, error: &str) -> bool {
    s.connection_lost.is_some() && s.api_error.as_ref().map(|a| a.said.trim_end_matches('…')).is_some_and(|said| !said.is_empty() && error.contains(said))
}

/// Lays a hosted ACP worker's live state (`acp.rs::overlay`) onto its session's status.
pub fn apply_hosted_status(s: &mut Session, h: HostedStatus<'_>) {
    // Clear a harness-inferred `s.cut_off` (e.g. open Codex rollout) only for a turn started at or
    // before the pause/cancel boundary (`turn_at <= at`), preserving any later turn's cut-off.
    let turn_at = s.turn_started_at.unwrap_or(s.last_prompt_at).max(s.last_prompt_at);
    let stale_cut = !s.live
        && h.cut_off_at.is_none()
        && h.not_cut_off_at.is_some_and(|at| turn_at <= at)
        && s.cut_off.take().is_some();
    if let Some((asked_at, label)) = h.permission {
        s.status = Status::Needs;
        s.status_since = Some(asked_at);
        s.excerpt = Some(label.to_string());
        s.stalled_since = None;
        s.asks = false;
    } else if s.status == Status::Needs && s.need() == Some(Need::Question) && h.asks_aside {
        s.stalled_since = None;
    } else if h.running {
        s.status = Status::Working;
        s.status_since = Some(h.since);
        s.stalled_since = None;
        s.asks = false;
        if let Some(t) = h.tool {
            s.excerpt = Some(format!("`{}`", t.replace('`', "")));
        }
    } else if h.cut_off_at.is_some_and(|at| !s.live && s.last_prompt_at <= at + h.cut_off_prompt_ms) {
        s.cut_off = Some(s.last_activity);
        s.status = if s.last_activity > h.seen_at { Status::Error } else { Status::Idle };
        s.status_since = Some(s.last_activity);
        s.stalled_since = None;
        s.asks = false;
    } else if went_on_by_itself(s, h.alive, h.since) {
        // Turn taken by the agent itself after Codealong's last turn ended; keep its status.
    } else if let Some(e) = h.error.filter(|e| !says_lost_connection(s, e)) {
        s.status = Status::Error;
        s.excerpt = Some(e.to_string());
    } else if (matches!(s.status, Status::Stopped | Status::Working | Status::Needs)
        || (stale_cut && s.status == Status::Error && s.limit.is_none() && s.api_error.is_none() && s.connection_lost.is_none() && s.signed_out.is_none()))
        && !s.waits_in_background()
    {
        let ended = h.since.max(s.last_activity);
        s.status = if ended > h.seen_at { Status::Unread } else { Status::Idle };
        s.status_since = Some(ended);
        s.stalled_since = None;
        // Preserve the harness's own `turn_open` observation while the session is live (whether
        // via ACP or a still-running harness process/registry) so an autonomous turn whose ACP
        // form was just drained or whose adapter exited keeps `wait_turn_stopped` waiting until
        // the harness records its interrupt.
        if !s.live {
            s.turn_open = false;
        }
    }
}

pub fn target(id: String, icon: &str, label: String, detail: Option<String>, kbd: Option<&[&str]>, disabled: bool, group: &str) -> Target {
    Target {
        id,
        icon: icon.to_string(),
        label,
        detail,
        kbd: kbd.map(|k| k.iter().map(|s| s.to_string()).collect()),
        disabled,
        group: group.to_string(),
    }
}

/// What a harness needs from the lane to build a session's open targets (`Adapter::targets`).
pub struct Opens<'a> {
    /// The terminal app's name.
    pub term: &'a str,
    /// Whose it is: its account and title.
    pub who: String,
    /// It leads its lane, whose Return opens it. Only then are its other ways listed.
    pub first: bool,
    /// It waits on you: opening it is answering it.
    pub respond: bool,
}

impl Opens<'_> {
    /// A way to open the session: `action` names what does it, `main` says it's what Return
    /// does when the session leads its lane, and a `disabled` one says why in `detail`.
    pub fn way(&self, s: &Session, action: &str, icon: &str, label: String, detail: String, main: bool, disabled: bool) -> Target {
        let kbd: Option<&[&str]> = if main && self.first { Some(&["⏎"]) } else { None };
        target(format!("s|{}|{action}", s.key), icon, label, Some(detail), kbd, disabled, "session")
    }

    /// The session's terminal: its tab is shown when it has one (`pid`), else a new terminal
    /// resumes it.
    pub fn terminal(&self, s: &Session, detail: String, disabled: bool) -> Target {
        let (verb, action) = match (self.respond, s.pid.is_some()) {
            (true, true) => ("Respond in", "focus"),
            (false, true) => ("Show in", "focus"),
            (_, false) => ("Resume in", "resume"),
        };
        let term = if action == "focus" { self.shown_in(s) } else { self.term };
        self.way(s, action, "terminal", format!("{verb} {term}"), detail, true, disabled)
    }

    /// The terminal a live session's tab is in, for Show in: the app its process runs under
    /// (`Session::terminal`), else the one config.toml names.
    pub fn shown_in<'s>(&'s self, s: &'s Session) -> &'s str {
        s.terminal.as_deref().unwrap_or(self.term)
    }
}

/// The sessions on this Mac that made the page a web link is to (`Session.artifacts`), the one
/// that last did something with it first: its account's Chrome profile is where you're signed in
/// to see it (`engine::link_opens`). Callers pass `same_page` (`Adapter::same_page`); most engine
/// callers use `harness::sessions_with_page`. Another device's sessions are its accounts', not
/// this Mac's.
pub fn sessions_with_page_by<'a>(lanes: &'a [Lane], url: &str, same_page: impl Fn(Harness, &str, &str) -> bool) -> Vec<&'a Session> {
    let mut found: Vec<(&Session, i64)> = lanes
        .iter()
        .filter(|l| l.device.is_none())
        .flat_map(|l| &l.sessions)
        .filter_map(|s| s.artifacts.iter().find(|a| same_page(s.harness, &a.url, url)).map(|a| (s, a.at)))
        .collect();
    found.sort_by_key(|(_, at)| Reverse(*at));
    found.into_iter().map(|(s, _)| s).collect()
}

/// Callbacks supplied by the harness layer (`harness::board_hooks`) so `board::compose_with`
/// avoids direct `crate::harness` calls.
#[derive(Clone, Copy)]
pub struct HarnessHooks {
    pub scratch_owner: fn(&Path) -> Option<(Harness, String)>,
    pub session_targets: fn(&Session, &Opens) -> Vec<Target>,
    /// How a session of this harness waits on an approval in its headline
    /// (`Adapter::approval_phrase`).
    pub approval_phrase: fn(Harness) -> &'static str,
}

impl Default for HarnessHooks {
    fn default() -> Self {
        Self { scratch_owner: |_| None, session_targets: |_, _| Vec::new(), approval_phrase: |_| "asks for approval" }
    }
}

/// Whether `s` is actively in a turn: working, or waiting on you to allow a tool call rather than
/// sitting at its prompt (`rerequest`, `agentdone`). Not one whose schedule's commands alone wait
/// for you (`only_schedule_asks`), which are asked about once its turn is over.
pub fn in_turn(s: &Session) -> bool {
    s.status == Status::Working || (s.status == Status::Needs && !s.asks && !only_schedule_asks(s))
}

/// Whether its turn is over: its last reply is what it has to say. One that Needs you only
/// because that reply asks you something (`asks`, from `board::apply_insight`) is at its prompt
/// too: asked about again from the published board, it's the same moment, not an approval. So is
/// one working only on the agents its turn left running (`Session::agents`).
pub fn turn_ended(s: &Session) -> bool {
    matches!(s.status, Status::Unread | Status::Idle | Status::Stopped) || s.asks || (s.status == Status::Working && !s.agents.is_empty())
}

/// How far the work got when the first line of the session's last reply says so, as CLAUDE.md's
/// *Landing work* asks agents to open their last message: its first word `Landed:`, `Pushed:`,
/// `Committed:` or `Not committed:`, after any Markdown marks. Only once its turn is over: while
/// it works, the line is the turn before's. Never for a bot: bots are ongoing keepers, not a
/// single worktree code change, and a report about another session shouldn't tag the bot itself.
pub fn landing_said(s: &Session) -> Option<&'static str> {
    if s.bot.is_some() || (!turn_ended(s) && s.background.is_none()) {
        return None;
    }
    let head = s.reply_head.as_deref()?.trim_start_matches(|c: char| !c.is_alphanumeric());
    let lower: String = head.chars().take(20).collect::<String>().to_lowercase();
    [("landed:", "landed"), ("pushed:", "pushed"), ("committed:", "committed"), ("not committed:", "uncommitted")].into_iter().find(|(w, _)| lower.starts_with(w)).map(|(_, l)| l)
}

/// The model family a limit key (`SessionLimit::meter`) applies to: `Some("Opus")` for
/// `"model:Opus"`, `None` for `"session"`, `"week"`, or unnamed limits (which apply to every
/// model on the account).
pub fn limit_model(meter: Option<&str>) -> Option<&str> {
    meter.and_then(|m| m.strip_prefix("model:")).filter(|m| !m.is_empty())
}

/// A reply that says there's nothing to say: a dash, as a listening session is asked to answer
/// when it has nothing for its user.
pub fn says_nothing(reply: &str) -> bool {
    let reply = reply.trim().trim_matches(|c: char| c == '`' || c == '*' || c == '.').trim();
    reply.is_empty() || matches!(reply, "-" | "–" | "—" | "--")
}

/// The worktree a folder is in: the one it is, else the deepest whose folder holds it.
pub fn lane_at<'a>(board: &'a Board, dir: &Path) -> Option<&'a Lane> {
    board.lanes.iter().find(|l| Path::new(&l.id) == dir).or_else(|| lane_for_path(board, dir))
}

/// The worktree the folder is in: the lane whose path contains it, the deepest one.
pub fn lane_for_path<'a>(board: &'a Board, dir: &Path) -> Option<&'a Lane> {
    let dir = dunce::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    board.lanes.iter().filter(|l| dir.starts_with(&l.path) || dunce::canonicalize(&l.path).is_ok_and(|p| dir.starts_with(p))).max_by_key(|l| l.path.len())
}

/// Archiving a bot only hides its current session. Restore still needs its files.
pub fn archived_bot_keeps(bots: &[Item], s: &Session) -> bool {
    bots.iter().any(|b| b.bot.archived_at.is_some() && (b.kept.as_deref() == Some(s.key.as_str())
        || s.bot.as_ref().is_some_and(|own| own.current && own.id == b.bot.id)))
}

/// Whether it waits on you to answer a prompt (a permission, a question through its harness),
/// not only asking you something in its reply, nor stuck (`Session::stalled_since`). A stuck
/// session is at no prompt: its turn has gone quiet on a command, and Claude Code queues what's
/// typed then as it does while it works, for once the step it's on ends; or its turn ended on a
/// command left running in the background (`Session::background`, which Jev reads as stuck when
/// it waits on a sign-in), which runs detached from the terminal, so the session sits at its
/// prompt (board.rs `claude_busy_since`). Either takes a message in its own terminal, so it
/// takes one from Codealong too (asked 2026-10-18). So does one whose schedule's commands wait for
/// you (`only_schedule_asks`): its turn is over, and its harness asks nothing.
pub fn waits_on_you(session: &Session) -> bool {
    session.waits_at_a_prompt() && !only_schedule_asks(session)
}

/// Whether a schedule's ask (the engine's schedules/asks.rs) is all a session waits on you for. It's
/// laid only over one that waits at no prompt, so what's sent goes in as it would without it.
pub fn only_schedule_asks(s: &Session) -> bool {
    s.need() == Some(Need::Approval) && s.excerpt.as_deref().is_some_and(|e| e.starts_with(crate::model::SCHEDULE_ASKS))
}

/// A session Codealong runs itself whose turn was cut off partway by Codealong quitting or its
/// agent's process ending (acp.rs `overlay`), which Codealong tells to carry on while `[sessions]
/// continue_after_restart` is on: an automatic review by its round (autoreview.rs `Job::CarryOn`),
/// any other by reconnect.rs (`owed`). One cut off in a terminal or another app is left for you:
/// closing its terminal may have been you.
pub fn cut_off_here(s: &Session) -> bool {
    s.moved_to.is_none() && s.hosted && !s.live && s.cut_off.is_some()
}

/// How sure Jev has to be that a finished turn asks you something before it's Needs you. What keeps
/// a reply that doesn't ask out is how the endings are worded (insights.rs `ENDINGS`): by that
/// wording the replies it gave 0.6 to 0.7 asked as surely as the ones above (2026-12-26).
pub const ASKS_YOU: f64 = 0.6;

/// The prompt a session is started on to run as your orchestrator (the plugin's
/// /codealong:orchestrate; its scheduled ticks say `tick` after it, in the same session).
const ORCHESTRATES: &str = "/codealong:orchestrate";

/// Whether a session was started on the orchestrator's prompt, whether or not a schedule marks it
/// as one now (an earlier thread of one).
pub fn started_as_orchestrator(s: &Session) -> bool {
    s.first_prompt.as_deref().is_some_and(|p| p.trim_start().starts_with(ORCHESTRATES))
}

/// Whether a move would end a command or agents the session's turn left running, its process going
/// with it: a move nobody asked for waits until they're done, whatever its row says meanwhile (one
/// Codealong runs can read as stopped at its limit while they go on).
pub fn would_end_work(s: &Session) -> bool {
    s.background.is_some() || !s.agents.is_empty()
}

/// The project of the worktree a start goes in (`lane_at`), for the group Auto starts from there
/// (`config::auto_group`).
pub fn project_at<'a>(board: &'a Board, lane_id: &str) -> Option<&'a str> {
    lane_at(board, Path::new(lane_id)).map(|l| l.project.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_is_its_first_line_after_asks_you() {
        assert_eq!(asks_you("Keep settings?\n(extra)"), "Asks you · Keep settings?");
    }

    #[test]
    fn a_hosted_sessions_live_state_lays_over_its_status() {
        // Hosted status: permission -> Needs, running -> Working, ended after seen -> Unread, error -> Error.
        let mut h = crate::fixtures::session("h");
        h.last_activity = 500;
        apply_hosted_status(
            &mut h,
            HostedStatus { permission: Some((510, "Allow Read")), asks_aside: false, running: true, since: 500, tool: Some("Read"), cut_off_at: None, not_cut_off_at: None, cut_off_prompt_ms: 0, alive: true, error: None, seen_at: 400 },
        );
        assert_eq!(h.status, Status::Needs);
        assert_eq!(h.excerpt.as_deref(), Some("Allow Read"));
        apply_hosted_status(
            &mut h,
            HostedStatus { permission: None, asks_aside: false, running: true, since: 520, tool: Some("Bash"), cut_off_at: None, not_cut_off_at: None, cut_off_prompt_ms: 0, alive: true, error: None, seen_at: 400 },
        );
        assert_eq!(h.status, Status::Working);
        assert_eq!(h.excerpt.as_deref(), Some("`Bash`"));
        apply_hosted_status(
            &mut h,
            HostedStatus { permission: None, asks_aside: false, running: false, since: 530, tool: None, cut_off_at: None, not_cut_off_at: None, cut_off_prompt_ms: 0, alive: false, error: None, seen_at: 400 },
        );
        assert_eq!(h.status, Status::Unread);
        assert_eq!(h.status_since, Some(530));
        // Ended worker with an error over a Working session must land in Status::Error (not Unread/Idle).
        h.status = Status::Working;
        apply_hosted_status(
            &mut h,
            HostedStatus { permission: None, asks_aside: false, running: false, since: 540, tool: None, cut_off_at: None, not_cut_off_at: None, cut_off_prompt_ms: 0, alive: false, error: Some("Its agent stopped."), seen_at: 400 },
        );
        assert_eq!(h.status, Status::Error);
        assert_eq!(h.excerpt.as_deref(), Some("Its agent stopped."));
    }

    /// A turn a lost connection ended, which its harness recorded and its adapter reports too, is
    /// told of once and left to be carried on; any other error of the adapter's still shows.
    #[test]
    fn a_hosted_turn_a_lost_connection_ended_reads_as_finished() {
        let ended = |said: &str, error: &str| {
            let mut s = crate::fixtures::session("h");
            s.status = Status::Unread;
            s.connection_lost = Some(crate::model::ConnectionLost { at: 500, continues: false });
            s.api_error = Some(crate::model::ApiError { at: 500, said: said.into() });
            let h = HostedStatus { permission: None, asks_aside: false, running: false, since: 510, tool: None, cut_off_at: None, not_cut_off_at: None, cut_off_prompt_ms: 0, alive: true, error: Some(error), seen_at: 400 };
            apply_hosted_status(&mut s, h);
            s.status
        };
        let failed = "workspace routing discovery failed";
        assert_eq!(ended(failed, failed), Status::Unread);
        assert_eq!(ended(failed, "Internal error: workspace routing discovery failed"), Status::Unread);
        assert_eq!(ended(failed, "Its agent stopped."), Status::Error);
        let long = format!("error sending request for url ({})", "x".repeat(300));
        assert_eq!(ended(&crate::util::one_line(&long, 200), &long), Status::Unread, "the record's words cut short");
        assert_eq!(ended("", "Its agent stopped."), Status::Error, "a record with no words says nothing of the adapter's");
    }
}
