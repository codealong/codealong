//! What Codealong lays over a session's status once its harness's builder has made it
//! (sessions.rs), before bays and headlines are worked out. Jev's read of its last reply
//! (`apply_insight`, with how sure Jev must be and where a reply's question is), and what you
//! and agents do to it from Codealong: quiet, the labels you gave it, a mark of seen from its
//! own agent, a mark of unread, a snooze, a move to the top, a side conversation's answer and
//! being set aside for one, the replies suggested for it. With them, the sessions nobody is at:
//! a helper and what it helps, a headless run and who started it, a listening session.
//!
//! Each is a pure function over a session already built. The order they're laid in is
//! `Engine::laid_over`'s (engine/sessions.rs), a stage at a time, where a later one has the last word:
//! Jev's read (`with_insights`), then `quiet_orchestrator` on its own, the suggested replies
//! (`with_suggestions`), and the rest as `with_snoozes` lists them. An overlay's doc says what
//! it comes after and before: a new one says so too, and goes into that order. A rule's test
//! goes in `tests` below.

use super::*;

/* ---- Jev's read (insights.rs) ---- */

/// How sure Jev has to be that a finished turn asks you something before it's Needs you. What keeps
/// a reply that doesn't ask out is how the endings are worded (insights.rs `ENDINGS`): by that
/// wording the replies it gave 0.6 to 0.7 asked as surely as the ones above (2026-12-26).
pub const ASKS_YOU: f64 = 0.6;
/// A quiet command is stuck only when Jev gives it at least this chance of waiting for typing.
pub const WAITS_FOR_INPUT: f64 = 0.3;
/// A background command is stuck when Jev is this sure.
pub const BACKGROUND_STALLED: f64 = 0.7;
/// A background command is a server or watcher left running when Jev is this sure.
pub const BACKGROUND_LEFT_RUNNING: f64 = 0.7;
/// How long a background polling command stays Working with no session activity before it's marked
/// stuck: real polls (CI, a review, a build) finish well within this, while longer waits belong in
/// `codealong pr watch` or a schedule.
pub const BACKGROUND_POLL_STALE_MS: i64 = 2 * 60 * 60 * 1000;
/// How long a turn may run with nothing new before it's stuck, whatever its harness
/// (`apply_stalled_turn`): long enough for a slow build. Claude Code's own reader says so sooner
/// (`claude/session.rs` `CLAUDE_STALL_MS`), since none of its commands may run that long.
pub const TURN_STALL_MS: i64 = 2 * 60 * 60 * 1000;
/// A session counts as finished for its worktree from this sure.
pub const FINISHED: f64 = 0.8;

/// The last sentence of a reply, for a row: where its question is.
pub fn last_sentence(text: &str) -> String {
    truncate(sentences(text).last().copied().unwrap_or(""), 140)
}

/// Where a reply's question is, for a row that says it asks you: its last sentence that ends in
/// a question mark, else its last sentence. A reply often goes on after its question, with what
/// it tested or the sources it read, and the last of that isn't what it asks.
pub fn question_in(text: &str) -> String {
    let asked = sentences(text).into_iter().filter(|s| is_question(s)).last();
    asked.map_or_else(|| last_sentence(text), |q| truncate(q, 140))
}

/// Whether a reply has a question in it, wherever it is and however it's set (`**Keep it?**`),
/// for where there's no read of what it asks to go by.
pub fn has_question(text: &str) -> bool {
    sentences(text).into_iter().any(is_question)
}

fn is_question(sentence: &str) -> bool {
    sentence.trim_end_matches(CLOSERS).ends_with('?')
}

/// What can close a sentence after its stop: Markdown's emphasis, quotes, a bracket.
const CLOSERS: [char; 7] = ['*', '_', '"', '\'', '”', '’', ')'];

/// A reply's sentences, in order.
fn sentences(text: &str) -> Vec<&str> {
    let t = text.trim().trim_start_matches('…').trim();
    // A sentence ends at a stop, and what closes it, followed by a space, so `App.tsx`, `e.g.`
    // and a link's `?q=` don't split one, and `?**` does.
    let chars: Vec<(usize, char)> = t.char_indices().collect();
    let mut starts = vec![0];
    for (i, &(_, c)) in chars.iter().enumerate() {
        if matches!(c, '.' | '!' | '?') {
            let after = chars[i + 1..].iter().find(|(_, c)| !CLOSERS.contains(c));
            if let Some(&(at, _)) = after.filter(|(_, c)| c.is_whitespace()) {
                starts.push(at);
            }
        }
    }
    let ends = starts.iter().skip(1).copied().chain([t.len()]);
    starts.iter().zip(ends).map(|(&a, b)| t[a..b].trim()).collect()
}

/// Applies quiet from Codealong to a session, after its status and Jev's read of it and before a
/// mark of unread or a snooze, before bays and headlines are worked out. A quiet session's turn
/// that ended is idle rather than Your turn, so it's in no queue, on no pill and off the mark:
/// one that loops, or wakes on a schedule, doesn't wait on you each time it stops. What needs you
/// still does: a reply Jev reads as asking you something (Needs you by then), a call to allow, a
/// question, an error. Your own Mark as unread, and a snooze's end, still bring it back, as they
/// come after.
pub fn apply_quiet(s: &mut Session, quiet: bool) {
    if !quiet {
        return;
    }
    s.quiet = true;
    if s.status == Status::Unread {
        s.status = Status::Idle;
    }
}

/// What an orchestrator's row says when its last run found nothing to tell you.
pub const NOTHING_NEW: &str = "Nothing new";

/// An orchestrator's session (`Session::orchestrator`, set before its read is applied) waits on
/// you only for what its harness holds it on: a call to allow, a question it asked with its
/// harness's question tool, an error. Its replies are its digests of what other sessions want of
/// you, which wait on you on their own, so no read of a reply makes it wait on you too
/// (`needs_your_answer`, from an agent's tag or one Jev made before it was one: insights.rs leaves
/// its turns unread). What a read says of its reply goes; what Jev says of a call it waits to have
/// allowed (its risk), or of what it left running, stays. A run that found nothing to tell you
/// ends with a dash (listen.rs `says_nothing`, as skills/codealong/references/orchestrate.md asks),
/// and says so rather than heading its row with the dash.
pub fn quiet_orchestrator(s: &mut Session) {
    if s.orchestrator.is_none() {
        return;
    }
    if s.asks {
        s.asks = false;
        if s.status == Status::Needs {
            s.status = Status::Idle;
        }
        s.excerpt = s.reply_head.clone().or_else(|| s.reply_tail.as_deref().map(last_sentence));
    }
    if matches!(s.status, Status::Idle | Status::Unread) && s.reply_tail.as_deref().is_some_and(crate::listen::says_nothing) {
        s.excerpt = Some(NOTHING_NEW.to_string());
    }
    if let Some(i) = s.insight.as_mut() {
        (i.asks_you, i.ending, i.landing, i.finished, i.waits_until, i.snooze_for, i.snooze_for_p) = (None, None, None, None, None, None, None);
    }
    s.settle_need();
}

/// Puts on a session the labels you gave it (state.rs `labels`), by their ids among the todos'
/// labels, in the order you gave them. One since deleted from the labels shows on none.
pub fn apply_labels(s: &mut Session, ids: &[String], labels: &[Label]) {
    s.labels = ids.iter().filter_map(|id| labels.iter().find(|l| &l.id == id)).cloned().collect();
}

/// Applies a mark of seen from a session's own agent (`codealong session seen me`), after quiet
/// and before what you do to it yourself: a turn whose agent said it needs nothing from you is
/// idle rather than Your turn, and says so (`Session::agent_seen`). Only a turn that ended as
/// Your turn: a reply Jev reads as asking you something is Needs you by then, and a call to
/// allow, a question or an error still wait on you, as does a turn its harness ended short
/// (`Session::cut_short`), which isn't the reply its agent spoke for. The agent marks the turn
/// it's taking, and what came after the mark is past what it spoke for
/// (`agent_seen_spent`). Your Mark as unread, a side conversation's answer and a snooze that ends
/// still bring it back, as they come after (`settle_agent_seen`).
pub fn apply_agent_seen(s: &mut Session, mark: Option<&AgentSeen>) {
    let Some(m) = mark else { return };
    if s.status != Status::Unread || s.cut_short() || agent_seen_spent(s, m.at) {
        return;
    }
    s.status = Status::Idle;
    s.agent_seen = Some(m.clone());
}

/// Whether a session has moved on from the turn its agent marked seen at `at` (`started_after`):
/// something came into it since, a prompt or, where its harness says (`Session::input_at`),
/// another session's message, a background task's report or a scheduled wakeup, which the record
/// keeps after the turn they brought has ended, though Codealong wasn't running to see it; or a
/// turn of its started since, seen as it runs, where its harness says no more. The end of the
/// turn it was marked in (`Session::turn_ended`) doesn't spend it. Spent, the mark is void, and
/// the engine forgets it (`Engine::forget_spent_agent_seen`).
pub fn agent_seen_spent(s: &Session, at: i64) -> bool {
    started_after(s, at, at).is_some()
}

/// Once the rest is applied: a turn its agent marked seen that something after brought back (a
/// mark of unread, a side conversation's answer, a snooze that ended, a move to the top) waits on
/// you as any does, and no longer says its agent saw it.
pub fn settle_agent_seen(s: &mut Session) {
    if s.status != Status::Idle {
        s.agent_seen = None;
    }
}

/// Lays an agent's pending account-move confirmation (`agentmove.rs`) over its session once the
/// turn it asked in has ended: it needs you for that confirmation, unless the session is archived,
/// already running another turn, or moved on since the ask (`agent_seen_spent`).
pub fn apply_move_ask(s: &mut Session, at: i64, ready_at: i64, label: String) {
    if s.archived || s.status == Status::Working || agent_seen_spent(s, at) {
        return;
    }
    s.status = Status::Needs;
    s.status_since = Some(ready_at);
    s.excerpt = Some(label);
    s.stalled_since = None;
    s.asks = false;
}

/// Lays an agent's ask to have something cross a boundary group (`letout.rs`: to read a session
/// the group keeps from it, or send a message out of it) over its session once the turn it asked
/// in has ended, as a move it asks for is (`apply_move_ask`). Which asks still stand is letout's.
pub fn apply_boundary_ask(s: &mut Session, at: i64, label: String) {
    if s.archived || s.status == Status::Working || s.waits_at_a_prompt() {
        return;
    }
    s.status = Status::Needs;
    s.status_since = Some(s.turn_ended.unwrap_or(at).max(at));
    s.excerpt = Some(label);
    s.stalled_since = None;
    s.asks = false;
}

/// Lays another session's held wake-and-send approval (`wakeask.rs`) over its target session: it
/// needs you to approve resuming and delivering the message, unless the session is archived,
/// actively taking a turn, or already waiting on you at a prompt.
pub fn apply_wake_ask(s: &mut Session, at: i64, from: &str) {
    if s.archived || s.status == Status::Working || s.waits_at_a_prompt() {
        return;
    }
    s.status = Status::Needs;
    s.status_since = Some(at);
    s.excerpt = Some(format!("{}{from}", crate::model::HELD_MESSAGE));
    s.stalled_since = None;
    s.asks = false;
}

/// Lays a start that waits on you (`starting.rs`) over the session that asked for it, unless the
/// session is archived, already needs you, failed, or is actively taking a turn.
pub fn apply_start_waits(s: &mut Session, since: i64, excerpt: String) {
    if s.archived || matches!(s.status, Status::Needs | Status::Error | Status::Working) {
        return;
    }
    s.status = Status::Needs;
    s.status_since = Some(since);
    s.excerpt = Some(excerpt);
    s.stalled_since = None;
    s.asks = false;
}

/// A bot's current session waits in the queue from its latest open ask. During a turn
/// (`Session::midturn_wait`), keep its work or the call its harness holds it on intact:
/// the conversation reader needs to know the turn is still going. Between turns the oldest
/// question supplies the headline, with a count when several wait.
pub fn apply_bot_asks(s: &mut Session, asks: &[crate::bots::voice::OpenAsk]) {
    let Some(first) = asks.first() else { return };
    let latest_at = asks.iter().map(|a| a.at).max().unwrap_or(first.at);
    if let Some(bot) = &mut s.bot {
        bot.asked_at = Some(latest_at);
    }
    if crate::automate::in_turn(s) {
        return;
    }
    let since = if s.status == Status::Needs { s.status_since.unwrap_or(0).max(latest_at) } else { latest_at };
    s.status = Status::Needs;
    s.status_since = Some(since);
    let head = crate::util::truncate(first.headline().split_whitespace().collect::<Vec<_>>().join(" ").as_str(), 300);
    let prefix = if asks.len() > 1 {
        format!("Asks you ({} asks) · ", asks.len())
    } else if first.questions.len() > 1 {
        format!("Asks you ({} questions) · ", first.questions.len())
    } else {
        "Asks you · ".into()
    };
    s.excerpt = Some(format!("{prefix}{head}"));
    s.asks = true;
    s.stalled_since = None;
}

/// Lays a held Claude hook approval/question request (`claude/asks.rs`) over its session.
pub fn apply_held_ask(s: &mut Session, at: i64, excerpt: String) {
    let since = if s.status == Status::Needs { s.status_since.unwrap_or(0).max(at) } else { at };
    s.status = Status::Needs;
    s.status_since = Some(since);
    s.excerpt = Some(excerpt);
    s.stalled_since = None;
    s.asks = false;
    s.background = None;
}

/// Lays a held terminal-command approval request (`terminal.rs`) over the session that asked.
pub fn apply_terminal_ask(s: &mut Session, at: i64, excerpt: String) {
    s.status = Status::Needs;
    s.status_since = Some(at);
    s.excerpt = Some(excerpt);
    s.stalled_since = None;
    s.asks = false;
}

/// Lays an agent-awaited terminal run (`terminal.rs::overlay_running`) over its session unless the
/// session is stopped, errored, or waiting on an unanswered non-stuck need.
pub fn apply_terminal_running(s: &mut Session, allowed_at: i64, excerpt: String, running: RunningIn) {
    if matches!(s.status, Status::Stopped | Status::Error) {
        return;
    }
    let answered = s.need() == Some(Need::Reply) && s.status_since.is_none_or(|t| t <= allowed_at);
    if s.status == Status::Needs && s.need() != Some(Need::Stuck) && !answered {
        return;
    }
    if s.status != Status::Working {
        s.status = Status::Working;
        s.status_since = Some(allowed_at);
    }
    s.stalled_since = None;
    s.asks = false;
    s.excerpt = Some(excerpt);
    s.running = Some(running);
}

/// Lays a user-initiated command run (`terminal.rs::overlay_yours`) over a session waiting on the
/// next user prompt or reply. One that something came into since the command was run (`allowed_at`)
/// went on without waiting for it, so what that turn ended with is its own: it keeps its status,
/// its command only said to be running (`Session::running`). That's a prompt of yours, or what moves
/// `input_at` alone, another session's message, a background task's report or a scheduled wakeup
/// (`started_after`). A server you ran for a helper otherwise had it working all night, its next
/// turn's end told to neither you nor its session (2026-12-15).
pub fn apply_terminal_yours(s: &mut Session, allowed_at: i64, excerpt: String, running: RunningIn) {
    let next = s.stalled_since.is_none() && (matches!(s.status, Status::Idle | Status::Unread) || s.need() == Some(Need::Reply));
    if !next {
        return;
    }
    s.running = Some(running);
    if started_after(s, allowed_at, allowed_at).is_some() {
        return;
    }
    s.status = Status::Working;
    s.status_since = Some(allowed_at);
    s.asks = false;
    s.excerpt = Some(excerpt);
}

/// Lays a terminal-input prompt (`terminal.rs::overlay_input`) over a session waiting on a run.
pub fn apply_terminal_input(s: &mut Session, since: i64, excerpt: String) {
    s.status = Status::Needs;
    s.status_since = Some(since);
    s.excerpt = Some(excerpt);
    s.stalled_since = None;
    s.asks = false;
}

/// What a session helps (`Session::helper`): the session whose agent started it as a helper
/// (origins.json, with whether that session is told what it does), while the board has that
/// session, or the PR whose automatic review it is (reviews.json). A helper whose session is gone
/// is one of your own again, so nothing it does is left where nobody looks.
pub fn helper_of(parent: Option<(&str, bool)>, on_board: impl Fn(&str) -> bool, reviews: Option<&str>) -> Option<Helper> {
    let (parent, report) = match parent.filter(|(p, _)| on_board(p)) {
        Some((p, report)) => (Some(p.to_string()), report),
        None => (None, false),
    };
    let pr = reviews.map(String::from);
    (parent.is_some() || pr.is_some()).then_some(Helper { parent, pr, report, yours: false })
}

/// Sessions started in another session's own scratch folder (`Adapter::scratch_owner`: Claude
/// Code's scratchpad, a background job's folder) are that session's helpers, where nothing else
/// says whose they are: its agent ran them there (test chats in tmux, say) and reads them itself,
/// so their ended turns don't wait on you, as a helper's don't. None is told of, since none asked
/// to be (`Helper::report`). Only a session nothing says the origin of: a fork of one, or one
/// started without `--helper`, was made for you. Headless runs have their own rule, and a
/// session you made your own (`own`) stays yours. `owner_of` names a folder's session by its
/// harness and ID.
pub fn scratch_helpers(sessions: &mut [Session], owner_of: impl Fn(&Path) -> Option<(Harness, String)>, own: impl Fn(&str) -> bool) {
    let keys: HashMap<(Harness, String), String> = sessions
        .iter()
        .map(|s| ((s.harness, s.id.clone()), s.moved_to.clone().unwrap_or_else(|| s.key.clone())))
        .collect();
    for s in sessions.iter_mut().filter(|s| s.helper.is_none() && s.origin.is_none() && !s.headless && !own(&s.key)) {
        let Some(parent) = owner_of(Path::new(&s.cwd)).and_then(|o| keys.get(&o)).filter(|k| **k != s.key) else { continue };
        s.helper = Some(Helper { parent: Some(parent.clone()), pr: None, report: false, yours: false });
        s.origin = Some(SessionOrigin { key: parent.clone(), how: OriginHow::Started });
    }
}

/// A session's helpers on the board (`Session::helper`): the sessions its agent started as
/// helpers, each once, from the lane it runs in, the archived ones left out.
pub fn helpers_of<'a>(lanes: &'a [Lane], key: &str) -> Vec<&'a Session> {
    lanes.iter().flat_map(|l| &l.sessions).filter(|s| s.visitor.is_none() && !s.archived && s.helper.as_ref().and_then(|h| h.parent.as_deref()) == Some(key)).collect()
}

/// Applies a helper's rule to it, where quiet is applied (`apply_quiet`): a turn it ends is idle
/// rather than Your turn, as its agent reads what it wrote, not you. One that needs you (a call
/// to allow, a question, an error) still does, and your own Mark as unread still brings it back.
/// One you're talking to (`Helper::yours`) wrote it for you, so its turn is yours.
pub fn apply_helper(s: &mut Session) {
    if s.helps_an_agent() && s.status == Status::Unread {
        s.status = Status::Idle;
    }
}

/// Applies an automatic review's rule while its next round is to come in it
/// (`autoreview::to_come`), with a helper's: a turn cut off partway, whose round made way for
/// commits that came in meanwhile, is idle rather than an error, as one you've seen is, so it
/// doesn't wait on you. The next round picks it up once the branch holds still, handed the
/// commits since, and Carry on would only finish a review of a commit the PR has moved on from.
/// It still says it was cut off (`Session::cut_off`); one you're talking to, a call to allow and
/// any other error still wait on you.
pub fn apply_round_to_come(s: &mut Session, to_come: bool) {
    if to_come && s.helps_an_agent() && s.status == Status::Error && s.cut_off.is_some() && !s.live {
        s.status = Status::Idle;
    }
}

/// Applies a listening session's rule to it (listen.rs), with a helper's: while it hears, a turn
/// it ends is idle rather than Your turn. It ends one every few seconds, each an answer to what
/// was just heard, which the windows show as it comes; none waits on you. Nor does one whose
/// answer reads as a question for you (`apply_insight`): what a coach says is often a question,
/// to put to the meeting, and it's shown where its answers are, not as something to answer. One
/// that needs you at a prompt (a call to allow) or stopped on an error still does, and your own
/// Mark as unread still brings it back. Once hearing has ended its turns are yours again, the one
/// that sums the meeting up first. That it's hearing is said on it (`Session::listening`), for
/// whatever shows it. A talk with you (`Role::Talk`) is no meeting: its turns answer you, so they
/// wait on you as any session's do, and it shows its own status, its chip saying that it hears.
pub fn apply_listening(s: &mut Session, role: Option<crate::listen::Role>) {
    let hearing = role.is_some_and(|r| r != crate::listen::Role::Talk);
    s.listening = hearing;
    if hearing && (s.status == Status::Unread || (s.status == Status::Needs && s.asks)) {
        s.status = Status::Idle;
        s.asks = false;
    }
}

/// Applies a headless run's rule to it (`Session::headless`), with a helper's: a turn it ends is
/// idle, an error too, as what ran it reads how it ended and nobody is at it to go on from
/// there. One waiting to have a call allowed still needs you, and your own Mark as unread still
/// brings it back.
pub fn apply_headless(s: &mut Session) {
    if s.headless && matches!(s.status, Status::Unread | Status::Error) {
        s.status = Status::Idle;
    }
}

/// The session whose agent started a headless run, by the run's process: the nearest of its
/// parents that's a session's own (`by_pid`), as a command an agent runs goes on under it (an
/// eval's `claude -p` under python, under the shell Claude Code's Bash tool opened, under that
/// session's claude). `parent` gives a process's parent, None once it's gone or isn't yours. A
/// run a script in a terminal of yours started climbs to launchd without meeting one.
pub fn started_by<'a>(pid: u32, parent: impl Fn(u32) -> Option<u32>, by_pid: &HashMap<u32, &'a str>) -> Option<&'a str> {
    let mut at = pid;
    // However deep a script nests, a climb this long is a loop in what `parent` said.
    for _ in 0..64 {
        at = parent(at).filter(|p| *p > 1)?;
        if let Some(key) = by_pid.get(&at) {
            return Some(key);
        }
    }
    None
}

/// The session that started a headless run: the nearest running session above its process
/// (`started_by`), else the first named in the environment the run started with (`under`, each a
/// harness and a session ID: `harness::started_under`) of the sessions on the board (`by_id`). A
/// script an agent starts on its own (`start_new_session`, `nohup … &`) is launchd's once its
/// launcher returns, so no session is above it, but it keeps what the agent's tool set: an
/// eval's driver did, and each `claude -p` its judge ran was listed as a session of its own. A
/// script you run in a terminal of yours carries no session's.
pub fn run_started_by<'a>(pid: u32, parent: impl Fn(u32) -> Option<u32>, under: impl Fn(u32) -> Vec<(Harness, String)>, by_pid: &HashMap<u32, &'a str>, by_id: &HashMap<(Harness, &str), &'a str>) -> Option<&'a str> {
    started_by(pid, parent, by_pid).or_else(|| under(pid).iter().find_map(|(harness, id)| by_id.get(&(*harness, id.as_str())).copied()))
}

/// What moved a session on from where it stood when an agent gave its word on it (a tag, replies
/// suggested), so that word no longer answers where it stands. The engine keeps it as it takes
/// the word away (`tags::Store::gone`, `suggestions::Store::gone`), for `codealong changes` to
/// say why a session that had one has none now.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "camelCase", tag = "by")]
pub enum MovedOn {
    /// It was sent a prompt after the agent read it (its `last_prompt_at`), or its user answered
    /// it from Codealong.
    Prompt { at: i64 },
    /// A turn of its started after the word was given, at this time. A message from another
    /// session or from Codealong, a background command's report or a scheduled wakeup can start
    /// one without moving its `last_prompt_at`.
    Turn { at: i64 },
}

impl MovedOn {
    pub fn at(&self) -> i64 {
        match self {
            MovedOn::Prompt { at } | MovedOn::Turn { at } => *at,
        }
    }
}

/// What moved `s` on from a mark given at `at` about the prompt at `prompt_at`, without counting
/// the end of a turn itself: a prompt sent since, another input (`Session::input_at`), or a turn
/// seen running since (excluding compaction with nothing said since an earlier turn's end, and a
/// session waiting on what its turn left running in the background).
fn started_after(s: &Session, prompt_at: i64, at: i64) -> Option<MovedOn> {
    if s.last_prompt_at > prompt_at {
        return Some(MovedOn::Prompt { at: s.last_prompt_at });
    }
    let said_nothing = s.turn_ended.is_some_and(|ended| ended <= at);
    s.status_since
        .filter(|since| s.status == Status::Working && !s.waits_in_background() && *since > at && !said_nothing)
        .or(s.input_at.filter(|came| *came > at))
        .map(|since| MovedOn::Turn { at: since })
}

/// What moved the session on from an agent's word on it given at `at`, about the reply to the
/// prompt it sent at `prompt_at`: a prompt sent since, a turn started since the word was given,
/// or a turn that ended after it (`Session::turn_ended`). Tags and suggestions are turned down
/// while a session takes a turn (`read_refused`), so a turn ending after one was given must have
/// started or resumed after it, even when `last_prompt_at` didn't move (an answered question or
/// permission) and Codealong didn't see it working. Busy with nothing said since a turn that
/// ended before the word isn't one (Claude Code compacting a conversation left idle), nor is a
/// session still waiting on what its turn left running in the background
/// (`Session::waits_in_background`), which can be tagged while Working. Something that came into
/// it since (`Session::input_at`, where its harness says: a scheduled wakeup, another session's
/// message, a background task's report) started a turn too, one that may have come and gone while
/// Codealong wasn't running to see it. A turn that started after it has moved on from what it
/// answered, even once it ends, so the engine takes the word away once it sees one
/// (`Engine::forget_stale_tags`, `Engine::forget_stale_suggestions`). None while the word holds;
/// a turn the agent read it in started before it.
pub fn moved_on(s: &Session, prompt_at: i64, at: i64) -> Option<MovedOn> {
    started_after(s, prompt_at, at).or_else(|| s.turn_ended.filter(|ended| *ended > at).map(|ended| MovedOn::Turn { at: ended }))
}

/// Whether replies suggested for a session still answer where it stands (`moved_on`): it's been
/// sent nothing since the prompt whose reply the suggester read (`prompt_at`; a prompt of yours,
/// from Codealong or where it runs), and no turn of its has started since they were suggested.
/// Ones from Macs that didn't say what was read go by when they were suggested.
pub fn suggestions_hold(s: &Session, g: &Suggestions) -> bool {
    moved_on(s, g.prompt_at.unwrap_or(g.at), g.at).is_none()
}

/// Marks a session owned by a configured `[apps.session_target]` app: attaches `host_app`, points
/// its open target at that app (`s|<key>|target`), and reflects live state when the app reports
/// an active harness session. Codealong-hosted ACP sessions keep their own ownership.
pub fn apply_host_app(s: &mut Session, app: SessionHostApp, live: bool) {
    if s.hosted {
        return;
    }
    s.open_target = session_open_target(&s.key, "target");
    s.host_app = Some(app);
    if live && !s.live {
        s.live = true;
        if s.status == Status::Stopped {
            s.status = Status::Idle;
        }
    }
}

/// Why replies for a session are turned down, given its last prompt as the suggester read it, or
/// none when they answer where it stands. Read before you replied, they'd answer the turn before
/// yours; suggested while it takes a turn, the reply it's writing isn't what was read; hosted in
/// a configured session-target app, Codealong can't send it a reply without forking it elsewhere.
pub fn suggestion_refused(s: &Session, read_prompt_at: i64) -> Option<String> {
    if let Some(app) = &s.host_app {
        return Some(format!("It runs in {}, so Codealong can't send it a reply.", app.name));
    }
    read_refused(s, read_prompt_at, "suggest")
}

/// Why an agent's word on a session is turned down, given the session's last prompt as the agent
/// read it: `verb` is what the agent does (suggest, tag), for the sentence. None when its word is
/// for where the session stands.
pub fn read_refused(s: &Session, read_prompt_at: i64, verb: &str) -> Option<String> {
    if s.last_prompt_at > read_prompt_at {
        return Some(format!("It's been sent a prompt since you read it (lastPromptAt {} now, {read_prompt_at} as you read it). Read it again (`codealong session transcript`) and {verb} for where it stands.", s.last_prompt_at));
    }
    if s.status == Status::Working && !s.waits_in_background() {
        let verb = format!("{}{}", verb[..1].to_uppercase(), &verb[1..]);
        return Some(format!("It's taking a turn now, so what you read isn't where it stands. {verb} once it waits on its user again."));
    }
    None
}

/// Puts the replies suggested for a session, or the choices picked for questions it asks, on it
/// while they hold (`suggestions_hold`): after its status and Jev's read of it, before a snooze or
/// a mark of unread moves when its status began.
pub fn apply_suggestions(s: &mut Session, suggested: Option<&Suggestions>) {
    if s.host_app.is_some() {
        s.suggestions = None;
        return;
    }
    s.suggestions = suggested.filter(|g| (!g.replies.is_empty() || !g.picks.is_empty()) && suggestions_hold(s, g)).cloned();
}

fn apply_snooze_window(s: &mut Session, z: &Snooze, seen_at: i64, now: i64) {
    if now < z.until {
        let wake = z.wake_on();
        s.snoozed_until = Some(z.until);
        s.snoozed_for_room = wake == Some(SnoozeWake::Room);
        s.snoozed_wake = wake;
    } else if seen_at < z.until && matches!(s.status, Status::Idle | Status::Stopped) {
        s.status = Status::Unread;
        s.status_since = Some(z.until);
    }
}

/// Applies a snooze from Codealong to a session, after its status and Jev's read of it, before
/// bays and headlines are worked out. Until its time the session carries `snoozed_until`, and the
/// floating bar and the mark leave it out of Needs you and Your turn. When the time comes it's
/// back as it is then, and one with nothing to show for itself (its turn seen, or its process
/// gone) is Your turn from then until you've seen it: a snooze always brings its session back. A
/// prompt you sent it after snoozing it ends the snooze without that: you took it up. So does a
/// turn it took by itself since that left it waiting on you (`snooze_called_back`), which the
/// engine then wakes for good. One until its account has room says so (`snoozed_for_room`): the
/// engine wakes it once the room is back (`room_back`).
pub fn apply_snooze(s: &mut Session, snooze: Option<&Snooze>, seen_at: i64, now: i64) {
    let Some(z) = snooze else { return };
    if s.last_prompt_at > z.at || s.archived || snooze_called_back(s, z.at) {
        return;
    }
    apply_snooze_window(s, z, seen_at, now);
}

/// Like `apply_snooze`, for a bot's current session, whose snooze belongs to the bot across
/// session rotations (`bot:<id>`). A bot's own schedules can wake its existing session as
/// `Sender::You`, advancing `last_prompt_at` without your writing to it, so only a message or
/// answer you wrote to the bot in Codealong (`you_at`, from `conversation.jsonl`) ends the snooze
/// here — not a schedule's run or a prompt typed directly into its terminal.
pub fn apply_bot_snooze(s: &mut Session, snooze: Option<&Snooze>, seen_at: i64, you_at: Option<i64>, now: i64) {
    let Some(z) = snooze else { return };
    if you_at.is_some_and(|t| t > z.at) || s.archived || snooze_called_back(s, z.at) {
        return;
    }
    apply_snooze_window(s, z, seen_at, now);
}

/// The live session on `board` that a snooze key (`z.key`) applies to: either the session itself,
/// or for a bot snooze (`bot:<id>`), that bot's current session.
pub fn snoozed_session<'a>(board: &'a Board, key: &str) -> Option<(&'a Lane, &'a Session)> {
    if let Some(id) = crate::bots::id_of_stand_in(key) {
        if let Some(sess) = board.bots.iter().find(|b| b.bot.id == id).and_then(|b| b.session.as_deref()) {
            if let Some(found) = board.session(sess) {
                return Some(found);
            }
        }
        return board.lanes.iter().find_map(|l| l.sessions.iter().find(|s| s.bot.as_ref().is_some_and(|b| b.current && b.id == id)).map(|s| (l, s)));
    }
    board.session(key)
}

/// Whether a session snoozed until its account has room (`Snooze::room`) has it again: the usage
/// limit that stopped it is over. Its own turn went through since (it has no limit now); the
/// limit lifted when it said it would; a turn on its account went through after the refusal
/// (`account`: the account's sessions on this Mac, as `start::refused_accounts` reads them, and
/// for a per-model limit only one on a model that spends it, as `exhausted::check` has it); or
/// its account's usage, read since, says so: the limit it names in the reading and no limit its
/// model spends near full (a reset used, say), or, where its extra usage was refused too, extra
/// usage on again (`Usage::extra_usable`: credits bought, or the spend limit raised). A limit
/// that names no meter is never read from the meters, which can be far from full where a spend
/// limit stopped it.
pub fn room_back(s: &Session, account: &[&Session], usage: Option<&Usage>, now: i64) -> bool {
    let Some(limit) = &s.limit else { return true };
    if limit.resets_at.is_some_and(|r| r <= now) {
        return true;
    }
    let meters = usage.map_or(&[][..], |u| u.meters.as_slice());
    let per_model = crate::exhausted::limit_model(limit.meter.as_deref());
    let through = |o: &&Session| {
        o.limit.is_none()
            && o.status != Status::Working
            && o.last_activity > limit.at
            && (per_model.is_none() || (o.model.is_some() && crate::start::spends(o.model.as_deref(), per_model, meters)))
    };
    if account.iter().any(through) {
        return true;
    }
    let Some(u) = usage.filter(|u| u.as_of.is_some_and(|t| t > limit.at) && !u.needs_sign_in) else { return false };
    let read = limit.meter.as_deref().is_some_and(|k| u.meters.iter().any(|m| m.key == k));
    (read && !crate::start::near_limit(u, limit.model.as_deref(), None)) || (limit.spend_capped && u.extra_usable == Some(true))
}

/// The sessions of `snoozed`, snoozed until their accounts have room and not back yet, whose room
/// is back on `board` (`room_back`), each read against its account's sessions and usage on this
/// Mac: the engine wakes them, as their time coming would.
#[cfg(test)]
pub fn snoozes_with_room(board: &Board, snoozed: &[Snooze], now: i64) -> Vec<String> {
    snoozes_woken(board, snoozed, now).into_iter().filter(|k| snoozed.iter().any(|z| z.key == *k && z.wake_on() == Some(SnoozeWake::Room))).collect()
}

/// Whether `pr` has finished pending checks (no checks still pending, and at least one passed or
/// failed, or the PR is no longer open).
pub fn checks_finished(state: PrState, checks: &Checks) -> bool {
    !state.is_open() || (checks.pending == 0 && (checks.passed > 0 || checks.failed > 0))
}

/// The sessions of `snoozed`, snoozed until an event (`Snooze::wake_on`) and not back yet, whose
/// event has happened on `board`: room back on its account, pending CI checks finished on its PR,
/// new activity on its PR, or its running turn ended. The engine wakes them, as their time coming
/// would.
pub fn snoozes_woken(board: &Board, snoozed: &[Snooze], now: i64) -> Vec<String> {
    let here: Vec<(&Lane, &Session)> = board.lanes.iter().filter(|l| l.device.is_none()).flat_map(|l| l.sessions.iter().map(move |s| (l, s))).collect();
    let woke = |z: &Snooze| -> bool {
        let Some(wake) = z.wake_on() else { return false };
        let Some((lane, s)) = snoozed_session(board, &z.key).filter(|(l, _)| l.device.is_none()) else { return false };
        let pr_info = lane
            .pr
            .as_ref()
            .and_then(|lp| board.prs.iter().find(|p| p.url == lp.url))
            .or_else(|| {
                lane.pr
                    .is_none()
                    .then(|| board.prs.iter().find(|p| p.sessions.iter().any(|ps| ps.key == s.key && !ps.via_helper)))
                    .flatten()
            })
            .map(|p| (p.state, &p.checks, p.updated_at))
            .or_else(|| lane.pr.as_ref().map(|p| (p.state, &p.checks, p.updated_at)));
        match wake {
            SnoozeWake::Room => {
                let account: Vec<&Session> = here.iter().map(|(_, s)| *s).filter(|o| o.account == s.account && o.key != s.key).collect();
                room_back(s, &account, board.usage.iter().find(|u| u.account == s.account), now)
            }
            SnoozeWake::ChecksDone => pr_info.is_some_and(|(state, checks, _)| checks_finished(state, checks)),
            SnoozeWake::PrActivity => pr_info.is_some_and(|(state, _, updated)| !state.is_open() || updated > z.at),
            SnoozeWake::TurnDone => s.status != Status::Working && (s.turn_ended.is_some_and(|t| t > z.at) || s.last_activity > z.at),
        }
    };
    snoozed.iter().filter(|z| z.until > now && woke(z)).map(|z| z.key.clone()).collect()
}

/// Whether a turn a session took without you since it was snoozed at `at` (a scheduled wakeup or
/// check-in, another session's message, a background task's report: `Session::input_at`, where
/// its harness says) has left it waiting on you: its reply asks you something or it's blocked on
/// you, a call it wants to make or a question it put waits for your answer. What you put off has
/// come to you, so the snooze ends, as it does for a prompt of yours. A turn that only reports
/// keeps it snoozed until its time (asked 2026-11-18), as does a turn of its own begun before
/// the snooze, and a wait that began before what came in (a call it waits on, from before the
/// snooze or from the turn it was snoozed in, with a report come in since). It began waiting
/// when a command it runs stalled (`stalled_since`, its status having begun with the turn), else
/// when its status did, or where only its record is read, when its turn ended. For a bot's
/// current session, a new ask posted after `at` (`SessionBot::asked_at`) wakes it too, while
/// asks already open when snoozed stay quiet until its time.
pub fn snooze_called_back(s: &Session, at: i64) -> bool {
    let waits = s.stalled_since.or(s.status_since).or(s.turn_ended);
    let from_turn = s.status == Status::Needs && s.input_at.is_some_and(|came| came > at && waits.is_some_and(|w| w >= came));
    let held_message = s.status == Status::Needs && s.need() == Some(Need::Message) && s.status_since.is_some_and(|w| w > at);
    let bot_ask = s.bot.as_ref().filter(|b| b.current).and_then(|b| b.asked_at).is_some_and(|w| w > at);
    from_turn || held_message || bot_ask
}

/// How long an agent's word that its work is urgent lasts, and how long your clearing it holds
/// against the agent's saying so again (`urgency_over`, `urgent_refused`): a day, so that one
/// nobody ends doesn't stay ahead of newer work for good, and one you cleared isn't back at the
/// next turn.
pub const URGENT_MS: i64 = DAY_MS;

/// Puts a session ahead of the rest of what waits on you (`Session::raised`), after its snooze,
/// before bays and headlines are worked out, for what it has (`Raise`): moved to the top, having
/// paged you (`Session::paged`), its work being urgent (`Session::urgent`), or your having made it
/// Loud (`Session::loud`), the first of them by `raised_order`. Every queue goes by that.
///
/// A move and a page hold until you take the session up: a prompt sent to it since puts it back in
/// its place, and so does marking it seen, which takes them away for good (`seen_takes_up`). So
/// does answering a call or its questions, for a page (`page_answered`). One
/// whose turn was over and seen (idle or stopped) waits on you as Your turn from then, as a mark of
/// unread does, since it was put at the top of what waits. One that's running keeps a move for when
/// its turn ends; a page asks for you now, so it's with what needs you meanwhile
/// (`Session::paged_midturn`), its turn's status left as it is.
///
/// Urgent is the work's, not a turn's: neither a prompt nor a look ends it, and it brings nothing
/// back that you've seen. It only has the session go first each time it waits on you
/// (`urgency_over` says when it ends). So does Loud, which is yours alone and ends when you say. A
/// helper is neither by itself: it goes by the session it works for (`share_ahead`).
///
/// What you took back (`Raise::lowered`) and an archived session's show nothing.
pub fn apply_raise(s: &mut Session, raises: &[&Raise]) {
    if s.archived {
        return;
    }
    let stands = |kind: RaisedAs| raises.iter().map(|r| (&r.raised, r.lowered)).find(|(r, lowered)| r.kind == kind && lowered.is_none()).map(|(r, _)| r);
    let untaken = |kind: RaisedAs| stands(kind).filter(|r| s.last_prompt_at <= r.at).cloned();
    let (moved, paged, urgent) = (untaken(RaisedAs::Move), untaken(RaisedAs::Paged), stands(RaisedAs::Urgent).cloned());
    let loud = made_loud(s, raises).cloned();
    let back = moved.iter().chain(&paged).map(|r| r.at).max();
    if let Some(at) = back.filter(|_| matches!(s.status, Status::Idle | Status::Stopped)) {
        s.status = Status::Unread;
        s.status_since = Some(at);
    }
    s.raised = [&moved, &paged, &urgent, &loud].into_iter().flatten().min_by(|a, b| raised_order(Some(a), Some(b))).cloned();
    s.paged = paged;
    s.urgent = urgent;
    s.loud = loud;
}

/// That you made `s` Loud, where it counts: a helper goes by the session it works for
/// (`share_ahead`).
pub fn made_loud<'a>(s: &Session, raises: &[&'a Raise]) -> Option<&'a Raised> {
    raises.iter().find(|r| !s.helps_an_agent() && r.raised.kind == RaisedAs::Loud).map(|r| &r.raised)
}

/// What has a bot's session ahead (`apply_raise`): what it has as any session's, but Loud, which is
/// its bot's to be, whichever session it keeps going (`SessionBot::heard`).
pub fn bots_raises(s: &Session, raises: &[&Raise]) -> Vec<Raise> {
    let own = raises.iter().filter(|r| r.raised.kind != RaisedAs::Loud).map(|r| (*r).clone());
    let loud = s.bot.as_ref().filter(|b| b.current && b.heard == crate::bots::Heard::Loud).map(|_| Raise { key: s.key.clone(), raised: Raised { kind: RaisedAs::Loud, ..Default::default() }, lowered: None });
    own.chain(loud).collect()
}

/// Gives helpers what the session they work for has ahead of the rest for as long as it lasts, at any
/// depth: that its work is urgent, and that you made it Loud. What a helper asks you is asked for
/// that work, and holds it up. A helper marks no urgency of its own (`urgent_refused`), so its word
/// reaches you through the session that knows what it's for. It says whose work it is (`by`) and not
/// why, which is that session's to say and may be inside a boundary the helper isn't in
/// (boundary.rs). After `apply_raise` has been over them all.
pub fn share_ahead(sessions: &mut [Session]) {
    share(sessions, |s| &mut s.urgent);
    share(sessions, |s| &mut s.loud);
}

/// One kind of it, which `of` finds on a session.
fn share(sessions: &mut [Session], of: fn(&mut Session) -> &mut Option<Raised>) {
    let marked: HashMap<String, Raised> = sessions
        .iter_mut()
        .filter(|s| !s.helps_an_agent())
        .filter_map(|s| {
            let mark = of(s).clone()?;
            Some((s.key.clone(), Raised { by: Some(s.key.clone()), by_title: Some(s.title.clone()), note: None, ..mark }))
        })
        .collect();
    if marked.is_empty() {
        return;
    }
    let parent = |s: &Session| s.helper.as_ref().filter(|_| s.helps_an_agent()).and_then(|h| h.parent.clone());
    let parents: HashMap<String, String> = sessions.iter().filter_map(|s| Some((s.key.clone(), parent(s)?))).collect();
    for s in sessions.iter_mut().filter(|s| s.helps_an_agent() && !s.archived) {
        // As far up as there are helpers, and no further where records go round in a ring.
        let mut above = parents.get(&s.key);
        for _ in 0..parents.len() {
            match above {
                Some(k) if !marked.contains_key(k) => above = parents.get(k),
                _ => break,
            }
        }
        let Some(mark) = above.and_then(|k| marked.get(k)) else { continue };
        *of(s) = Some(mark.clone());
        if raised_order(Some(mark), s.raised.as_ref()).is_lt() {
            s.raised = Some(mark.clone());
        }
    }
}

/// Whether what a session has kept as urgent is over, and is to be forgotten: it's archived; its
/// work is finished (`Session::finished`), by a turn that ended since it was marked; or it's an
/// agent's that nobody has ended or said again for a day (`URGENT_MS`), but for while the session
/// waits on you, when it would leave its place unseen. Yours stays until you clear it or the work
/// is finished. Your clearing is over once it holds no more (`urgent_refused`).
///
/// Most harnesses don't say when a turn ended. There it's when the session came to its status, but
/// no later than it last did anything: a page, a move to the top and Mark as unread all put a new
/// time on the status of a turn that ended before (`apply_raise`, `apply_unread`).
pub fn urgency_over(s: &Session, r: &Raise, now: i64) -> bool {
    if let Some(cleared) = r.lowered {
        return now - cleared >= URGENT_MS;
    }
    let ended = s.turn_ended.unwrap_or_else(|| s.status_since.map_or(s.last_activity, |t| t.min(s.last_activity)));
    let finished = s.finished.is_some() && ended > r.raised.at;
    let waits = matches!(s.status, Status::Needs | Status::Error | Status::Unread);
    s.archived || finished || (r.raised.agent && now - r.raised.at >= URGENT_MS && !waits)
}

/// Whether marking a session seen takes it up, ending a move to the top or a page: its turn is over
/// (Your turn, a reply that asks you something, a turn that was cut off, or one already seen), as
/// the windows' Mark as seen has it (lanes.ts `seenable`), or it paged you while its turn goes on.
/// Opening one that's running marks it seen too, which mustn't take away a move meant for when its
/// turn ends; nor does looking at a call to allow, which waits on an answer.
pub fn seen_takes_up(s: &Session) -> bool {
    s.asks || s.paged_midturn() || (s.status == Status::Error && s.cut_off.is_some()) || matches!(s.status, Status::Unread | Status::Idle | Status::Stopped)
}

/// Whether you've taken up a page by answering what its session came to wait on, a call or its
/// questions, from the board before (`was`) to this one: that's an answer to whoever paged you,
/// wherever you gave it, though it's no prompt. A No that ends the turn doesn't show here, where it
/// could be an agent's as well: one you give in Codealong is told of as you give it
/// (`Handle::page_answered`).
pub fn page_answered(was: &Session, is: &Session) -> bool {
    let page = |s: &Session| s.paged.as_ref().map(|r| r.at);
    page(is).is_some() && page(was) == page(is) && was.waits_at_a_prompt() && is.status == Status::Working
}

/// The order of sessions ahead of the rest (`Session::raised`), the one place it's written: the
/// ones you moved to the top, the latest first; then the ones that paged you, the latest first;
/// then the ones on urgent work, which are equal, so that among them it's what they wait as and
/// for how long, as among the rest; then the ones you made Loud, equal too; then the ones agents
/// moved up, the latest first. Two that are
/// none of these are equal too, and go by their status and wait.
/// lanes.ts `byRaise` says the same for the windows.
pub fn raised_order(a: Option<&Raised>, b: Option<&Raised>) -> std::cmp::Ordering {
    let rank = |r: &Raised| match (r.kind, r.agent) {
        (RaisedAs::Move, false) => (0, Reverse(r.at)),
        (RaisedAs::Paged, _) => (1, Reverse(r.at)),
        (RaisedAs::Urgent, _) => (2, Reverse(0)),
        (RaisedAs::Loud, _) => (3, Reverse(0)),
        (RaisedAs::Move, true) => (4, Reverse(r.at)),
    };
    match (a, b) {
        (Some(a), Some(b)) => rank(a).cmp(&rank(b)),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => std::cmp::Ordering::Equal,
    }
}

/// Why an agent may not move a session to the top, or back to its place (`raised` false), or none
/// when it may: you moved it to the top yourself, which is yours to undo and goes ahead of any
/// agent's; you snoozed it; or you moved it back to its place from where an agent had put it and
/// it hasn't moved on since (no prompt sent to it, and its status hasn't changed).
pub fn raise_refused(s: &Session, raises: &[&Raise], raised: bool) -> Option<String> {
    let moves = || raises.iter().filter(|r| !r.raised.kind.lasts());
    if moves().any(|r| !r.raised.agent && r.lowered.is_none() && s.last_prompt_at <= r.raised.at) {
        return Some("Your user moved it to the top themselves, which is theirs to undo.".to_string());
    }
    if !raised {
        return None;
    }
    if s.snoozed_until.is_some() {
        return Some("Your user snoozed it. Leave it until it's back.".to_string());
    }
    if s.aside.is_some() {
        return Some("Your user set it aside until its side conversation answers. Leave it until then.".to_string());
    }
    let lowered = moves().filter_map(|r| r.lowered).max()?;
    let moved_on = s.last_prompt_at > lowered || s.status_since.is_some_and(|t| t > lowered);
    (!moved_on).then(|| "Your user moved it back to its place after it was moved to the top. Leave it there until it moves on.".to_string())
}

/// Why a session's agent may not mark its work urgent, or say it no longer is (`urgent` false), or
/// none when it may: it works for another session, which speaks for the work; you marked it
/// yourself, which is yours to undo; or you cleared it within the day (`URGENT_MS`), whatever the
/// session has been sent since, as the work is still the work you said isn't.
pub fn urgent_refused(s: &Session, raises: &[&Raise], urgent: bool, now: i64) -> Option<String> {
    let mut marks = raises.iter().filter(|r| r.raised.kind == RaisedAs::Urgent);
    if marks.clone().any(|r| !r.raised.agent && r.lowered.is_none()) {
        return Some(if urgent { "Your user marked it urgent themselves already. It stays so until they clear it or the work is finished." } else { "Your user marked it urgent themselves, which is theirs to undo." }.to_string());
    }
    if !urgent {
        return None;
    }
    if s.helps_an_agent() {
        return Some("You work for another session, which speaks for the work: report to it what's urgent and why. While its work is urgent, what you need your user for goes ahead with it.".to_string());
    }
    let cleared = marks.find_map(|r| r.lowered).is_some_and(|at| now - at < URGENT_MS);
    cleared.then(|| "Your user cleared that this is urgent. Don't mark it again: say in your reply what has changed, and they can mark it themselves.".to_string())
}

/// Applies a mark of unread from Codealong to a session: one whose turn is over (idle or
/// stopped) is Your turn again, from when it was marked, until you see it or send it a prompt
/// after that, as a turn that just ended would be. One that's running or waits on you shows that
/// instead, and an archived one stays as it is.
pub fn apply_unread(s: &mut Session, mark: Option<&UnreadMark>, seen_at: i64) {
    let Some(u) = mark else { return };
    if s.archived || seen_at >= u.at || s.last_prompt_at > u.at {
        return;
    }
    if matches!(s.status, Status::Idle | Status::Stopped) {
        s.status = Status::Unread;
        s.status_since = Some(u.at);
    }
}

/// Applies what a session's side conversations answered to it, before a mark of unread and a
/// snooze: finishing what it was asked is a turn ending, so the latest one to answer since you saw
/// the session is `Session::side_answer`, and one whose turn is over (idle or stopped) is Your turn
/// from then, saying so, until you see it or send it a prompt after that. One that's running or
/// waits on you shows that instead and keeps the answer for when you come to it, and an archived
/// one stays as it is.
pub fn apply_side_answer(s: &mut Session, sides: &[crate::side::Glance], seen_at: i64) {
    let Some((at, g)) = sides.iter().filter_map(|g| side_unseen(s, g, seen_at).map(|at| (at, g))).max_by_key(|(at, _)| *at) else { return };
    if matches!(s.status, Status::Idle | Status::Stopped) {
        s.status = Status::Unread;
        s.status_since = Some(at);
        s.excerpt = Some(format!("Answered on the side · {}", g.question));
    }
    s.side_answer = Some(SideAnswer { id: g.id.clone(), open: g.open, at });
}

/// When a side conversation of `s` answered, while you haven't seen that: not since you saw the
/// session or sent it a prompt, nor once it's archived.
fn side_unseen(s: &Session, g: &crate::side::Glance, seen_at: i64) -> Option<i64> {
    g.answered_at.filter(|at| *at > seen_at && *at >= s.last_prompt_at && !s.archived)
}

/// Takes the answers you've seen off a session's side conversations as the board lists them, so
/// each says it has one only until you've seen it, as its session does (`apply_side_answer`): the
/// engine keeps when one answered until it's asked again or closed.
pub fn settle_sides(s: &Session, sides: &mut [crate::side::Glance], seen_at: i64) {
    for g in sides {
        g.answered_at = side_unseen(s, g, seen_at);
    }
}

/// Applies a side conversation you set a session aside for (state.rs `aside`), after what its
/// side conversations answered and before a mark of unread and a snooze. A session that needs you
/// (a call to allow, a question, a held message) set aside while its side conversation answers
/// waits on that first: it carries `Session::aside` and says what it asked on the side, and the
/// windows list it with what's working, out of every queue, off the pills and the mark. Once the
/// side conversation is done (answered, closed or gone) it needs you again as it did, where it
/// waited, with the answer kept for when you come to it (`apply_side_answer`). Only the need it
/// was set aside from, and only until something's sent it (`aside_holds`).
pub fn apply_aside(s: &mut Session, at: Option<i64>, sides: &[crate::side::Glance]) {
    let Some(at) = at.filter(|at| aside_holds(s, *at, sides)) else { return };
    s.aside = Some(at);
    if let Some(g) = sides.iter().find(|g| g.running && g.open) {
        s.excerpt = Some(format!("{ASKING_ON_THE_SIDE}{}", g.question));
    }
}

/// What a session set aside says, before what it asked on the side (`apply_aside`), which its
/// headline leaves below (`session_headline`).
pub(super) const ASKING_ON_THE_SIDE: &str = "Asking on the side · ";

/// Whether a session set aside at `at` still waits on its side conversation: it needs you as it
/// did then (none of its own since: no new need began, nothing was sent it), and its open side
/// conversation is still answering, none having finished since. One you closed lets it go,
/// though its copy answers on: you've done with it. Once it doesn't hold, the
/// engine forgets it (`Engine::forget_spent_aside`), so a side conversation asked later doesn't
/// set it aside again.
pub fn aside_holds(s: &Session, at: i64, sides: &[crate::side::Glance]) -> bool {
    s.status == Status::Needs
        && !s.archived
        && s.status_since.unwrap_or(s.last_activity) <= at
        && s.last_prompt_at <= at
        && sides.iter().any(|g| g.running && g.open)
        && !sides.iter().any(|g| g.answered_at.is_some_and(|t| t > at))
}

/// Applies Jev's read of a session to what the board shows, before bays and headlines are
/// worked out, so they follow it:
/// - a finished turn whose reply asks you something is Needs you, with the question;
/// - a busy session gone quiet on a command that isn't waiting for typing is working on it,
///   not stuck, as is one an agent tagged as polling or running a job (`explains_quiet`);
/// - a command left running in the background says whether it polls or runs a job, is left
///   running when it's a server or watcher and nothing else it started there runs beside it
///   (the turn is over; the engine makes that *Your turn* when you haven't seen it;
///   `waits_beside`), and is stuck when it looks stuck.
pub fn apply_insight(s: &mut Session, i: &SessionInsight) {
    let mut insight = i.clone();
    // Bots are long-lived keepers, not single worktree changes, so code landing never applies.
    if s.bot.is_some() {
        insight.landing = None;
    }
    s.insight = Some(insight.clone());
    let i = &insight;
    if s.status == Status::Unread && i.asks_you.unwrap_or(0.0) >= ASKS_YOU {
        needs_your_answer(s);
    }
    if let Some(since) = s.stalled_since.filter(|_| explains_quiet(i)) {
        s.status = Status::Working;
        s.stalled_since = None;
        s.status_since = Some(s.status_since.unwrap_or(since).min(since));
        s.excerpt = s.excerpt.as_deref().map(|e| e.replacen("Stuck on", "Running", 1));
    }
    if let (Some(cmd), Some(kind)) = (s.background.clone(), i.background.as_deref()) {
        let shown = code(&truncate(&one_line(&cmd, 200), 80));
        match kind {
            // Once its processes have sat still for a while, what the command looks like is moot.
            "polling" | "job" if s.status != Status::Working => {}
            // Its last reply says the task is done (not waiting on this poll) and no Monitor
            // runs beside it: the poll is a leftover, not active work.
            "polling" if i.background_p.unwrap_or(0.0) >= BACKGROUND_LEFT_RUNNING && reply_done_with_background(i) && !has_active_monitor(s) => {
                s.status = Status::Idle;
                s.excerpt = Some(format!("Left running · {shown}"));
            }
            "polling" => {
                let waits = s.reply_tail.as_deref().map(last_sentence).filter(|q| !q.is_empty());
                s.excerpt = Some(format!("Polling in the background · {}", waits.unwrap_or(shown)));
            }
            "job" => s.excerpt = Some(format!("Running in the background · {shown}")),
            "server" if i.background_p.unwrap_or(0.0) >= BACKGROUND_LEFT_RUNNING => match waits_beside(s, &cmd) {
                // The server isn't all its turn left: it still waits on what else runs.
                Some(task) if s.status == Status::Working => {
                    let name = [&task.command, &task.about].into_iter().map(|t| t.trim()).find(|t| !t.is_empty());
                    s.excerpt = Some(match name {
                        Some(name) => format!("Waiting on {}", code(&truncate(&one_line(name, 200), 80))),
                        None => "Waiting on a command in the background".to_string(),
                    });
                }
                _ => {
                    if s.status == Status::Working {
                        s.status = Status::Idle;
                    }
                    s.excerpt = Some(format!("Left running · {shown}"));
                }
            },
            "stalled" if i.background_p.unwrap_or(0.0) >= BACKGROUND_STALLED => {
                s.status = Status::Needs;
                s.stalled_since = Some(s.status_since.unwrap_or(s.last_activity));
                s.excerpt = Some(format!("Stuck on {shown}"));
            }
            _ => {}
        }
    }
}

/// Whether the read of a session's last reply says its turn finished rather than waiting on a
/// background polling shell: what was asked is done (`FINISHED`) or landed, and its ending isn't
/// `waiting`.
fn reply_done_with_background(i: &SessionInsight) -> bool {
    i.ending.as_deref() != Some("waiting") && (i.finished.is_some_and(|p| p >= FINISHED) || i.landing.as_deref() == Some("landed"))
}

/// Whether `s` has a running Monitor tool whose lines wake it.
fn has_active_monitor(s: &Session) -> bool {
    s.tasks.iter().any(|t| t.ended_at.is_none() && t.monitor)
}

/// What a session whose turn left `judged` running in the background (`Session::background`, the
/// one command Jev reads) still waits on beside it, by its harness's list (`Session::tasks`): the
/// newest other command it started there, or a Monitor, whose every line wakes it whatever its
/// command looks like. So Jev's word that the command is a server says the turn is over only when
/// nothing else runs: a Monitor's `tail -f`, read as one, left a session that waited on the
/// relaunch it had started in Your turn (2026-11-14). The process table names a command as the
/// list does (`shells::eval_command` in the Claude adapter), so one the list names otherwise is
/// another, even where the list has lost the judged one (it keeps only so many, and reads only so
/// far back): that it still runs is surer than which of them Jev read.
fn waits_beside<'a>(s: &'a Session, judged: &str) -> Option<&'a BackgroundTask> {
    s.tasks.iter().rev().filter(|t| t.ended_at.is_none()).find(|t| t.monitor || t.command.trim() != judged.trim())
}

/// Makes a session whose turn ended on a reply that asks you something Needs you, with the
/// question.
fn needs_your_answer(s: &mut Session) {
    s.status = Status::Needs;
    s.asks = true;
    let question = s.reply_tail.as_deref().map(question_in).filter(|q| !q.is_empty());
    s.excerpt = Some(match question {
        Some(q) => format!("Asks you · {q}"),
        None => "Asks you something".to_string(),
    });
}

/// Settles a session whose turn left work running in the background (`background` or `agents`)
/// after `apply_insight`, using `seen_at` and `now`:
/// - a turn that left a server or finished poll running (`Idle`, with `background`) is Your turn
///   until you've seen it (`Unread`), and Needs you when its reply asks you something;
/// - one still waiting on background agents or a background shell whose unseen reply asks you
///   something Needs you until you've seen it;
/// - a background polling shell quiet for `BACKGROUND_POLL_STALE_MS` (unless an agent tagged it
///   as polling itself) is stuck, not working.
pub fn settle_background_insight(s: &mut Session, i: &SessionInsight, seen_at: i64, now: i64) {
    let unseen = s.status_since.unwrap_or(0) > seen_at;
    if s.status == Status::Idle && s.background.is_some() && unseen {
        s.status = Status::Unread;
    }
    if s.status == Status::Unread && s.background.is_some() && i.asks_you.unwrap_or(0.0) >= ASKS_YOU {
        needs_your_answer(s);
    }
    if s.status == Status::Working && s.left_running() && unseen && i.asks_you.unwrap_or(0.0) >= ASKS_YOU {
        needs_your_answer(s);
    }
    stale_background_poll(s, i, now);
}

/// Marks a background polling shell stuck once the session has had no activity for
/// `BACKGROUND_POLL_STALE_MS`, so an impossible `until ...; do sleep 5; done` loop doesn't hold a
/// session in Working forever. Respects an explicit agent tag (`i.by.is_some()`).
fn stale_background_poll(s: &mut Session, i: &SessionInsight, now: i64) {
    if s.status != Status::Working || i.by.is_some() {
        return;
    }
    let Some(cmd) = s.background.as_deref().map(str::trim).filter(|c| !c.is_empty()) else { return };
    if i.background.as_deref() != Some("polling") || i.background_p.unwrap_or(0.0) < BACKGROUND_STALLED {
        return;
    }
    let since = s.status_since.unwrap_or(s.last_activity).max(s.last_activity);
    if since > 0 && now - since >= BACKGROUND_POLL_STALE_MS {
        let shown = code(&truncate(&one_line(cmd, 200), 80));
        s.status = Status::Needs;
        s.stalled_since = Some(since);
        s.excerpt = Some(format!("Stuck polling {shown}"));
    }
}

/// Marks a session stuck once the turn it's taking has gone `TURN_STALL_MS` with nothing new, as
/// its record, its turn's start and `Session::alive_at` say (the engine's `with_stalled_turns` has
/// that count from when you last had something of its to answer): a turn waiting on a process that
/// never exits read as working for as long as that ran, a day and more, since only Claude Code's
/// reader had such a rule and a turn Codealong runs is working until its adapter answers
/// (2026-12-15). After Jev's read and what terminal.rs knows the session waits on, so that each
/// wait already explained is let be, and before your own marks, which come over it:
/// - what its turn left running in the background, a Monitor or agents among it
///   (`Session::left_running`), which `stale_background_poll` sees to;
/// - a command it runs in your terminal (`Session::running`);
/// - a command Jev read as one that waits on nobody (a Claude Code session past its own rule);
/// - a poll or a job, by the tag of an agent that looked into it once it was stuck (a tag is
///   turned down while a turn's running: `read_refused`).
///
/// Jev isn't asked about a turn found stuck here: it would say a process that never exits isn't
/// waiting for typing, and have the session working again.
pub fn apply_stalled_turn(s: &mut Session, now: i64) {
    if s.status != Status::Working || s.left_running() || s.running.is_some() || s.insight.as_ref().is_some_and(explains_quiet) {
        return;
    }
    let since = s.last_activity.max(s.status_since.unwrap_or(0)).max(s.alive_at.unwrap_or(0));
    if since <= 0 || now - since < TURN_STALL_MS {
        return;
    }
    s.status = Status::Needs;
    s.stalled_since = Some(since);
    s.excerpt = Some(stalled_excerpt(since, None));
}

/// Whether a read of a session says why it's quiet mid-turn: the command it's on isn't waiting
/// for typing, or an agent tagged it as polling or running a job.
fn explains_quiet(i: &SessionInsight) -> bool {
    i.waits_for_input.is_some_and(|p| p < WAITS_FOR_INPUT) || (i.by.is_some() && matches!(i.background.as_deref(), Some("polling" | "job")))
}

/// Whether a session whose reply Jev is being asked to read waits for that read
/// (`apply_read_wait`): its turn just ended, the board before showing it working (`was`), into
/// Your turn, which the read turns into Needs you when the reply asks you something. Shown at
/// once, such a session went Working, Your turn, then Needs you half a second to a second later,
/// on every reply that asked (2026-12-04). Not one Codealong saw at its turn's end already, which
/// only moves once.
pub fn waits_for_read(s: &Session, was: Option<Status>) -> bool {
    s.status == Status::Unread && was == Some(Status::Working)
}

/// Marks a session waiting for Jev's read of its reply since `asked` (`waits_for_read`), while
/// it's still Your turn: not once you've seen it, set it aside, snoozed or archived it. It's
/// listed with what's working and kept out of what waits on you (`Session::reading`,
/// `held_back`), and its status stays its own: whether it's mid-turn decides where a message
/// goes. The engine keeps the wait only until the read is in, or a few seconds
/// (`insights::ReadHolds`).
pub fn apply_read_wait(s: &mut Session, asked: i64) {
    if s.status == Status::Unread && !s.archived && s.snoozed_until.is_none() && s.aside.is_none() {
        s.reading = Some(asked);
    }
}

/// How an active reporting helper contributes to its parent's `waiting_helpers`:
/// `Some((waiting_on_user, since))` when it is working, waiting on its user (including an idle
/// helper whose sign-in was rejected), or itself waiting on its own reporting children.
pub(crate) fn reporting_helper_state(s: &Session) -> Option<(bool, i64)> {
    if s.status == Status::Working {
        return Some((false, s.status_since.unwrap_or(s.last_activity)));
    }
    if s.waits_on_its_user() {
        return Some((true, s.status_since.unwrap_or(s.last_activity)));
    }
    if s.waiting_on_helpers() {
        let w = s.waiting_helpers.as_ref()?;
        return Some((w.working == 0 && w.waiting > 0, w.since));
    }
    None
}

/// Counts each parent session's active reporting helpers (`codealong start --helper --report`) and
/// pending reporting starts (`pending`: `(parent_key, stuck, started_at)`), laying
/// `Session::waiting_helpers` over non-archived parents. Leaves `Session::status` untouched so
/// mid-turn rules (`Voice::due`, stop/steer, message queueing) still go by the session's own turn.
pub fn apply_waiting_helpers(sessions: &mut [Session], pending: &[(String, bool, i64)]) {
    for s in sessions.iter_mut() {
        s.waiting_helpers = None;
    }
    for _ in 0..sessions.len().max(1) {
        let mut counts: HashMap<String, WaitingHelpers> = HashMap::new();
        let mut bump = |parent: &str, waiting: bool, at: i64| {
            let entry = counts.entry(parent.to_string()).or_insert(WaitingHelpers { working: 0, waiting: 0, since: at });
            if waiting {
                entry.waiting += 1;
            } else {
                entry.working += 1;
            }
            if at > 0 && (entry.since == 0 || at < entry.since) {
                entry.since = at;
            }
        };
        for s in sessions.iter().filter(|s| !s.archived && s.visitor.is_none()) {
            let Some(parent) = s.helper.as_ref().filter(|h| h.report && !h.yours).and_then(|h| h.parent.as_deref()) else { continue };
            if let Some((waiting, at)) = reporting_helper_state(s) {
                bump(parent, waiting, at);
            }
        }
        for (parent, stuck, at) in pending {
            bump(parent, *stuck, *at);
        }
        let mut changed = false;
        for s in sessions.iter_mut() {
            let next = if s.archived { None } else { counts.get(&s.key).cloned() };
            if s.waiting_helpers != next {
                s.waiting_helpers = next;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::fixtures::{acct, insight, reg, seed, tr, NOW};
    use crate::claude::session::{claude_session, Quiet};
    use crate::claude::{RegistryEntry, TranscriptInfo};

    /// The queue can show a bot's open questions during a turn. Between turns the
    /// questions also supply the session's status and excerpt.
    #[test]
    fn a_bots_question_to_you_puts_its_session_in_needs_you() {
        let one = |at: i64, title: &str, qs: &[&str]| crate::bots::voice::OpenAsk {
            id: format!("ask-{at}"),
            at,
            title: title.into(),
            questions: qs.iter().map(|q| codealong_peer::api::Question { question: (*q).into(), header: None, options: vec![], multi_select: false, form: None }).collect(),
            ..Default::default()
        };
        let bot = crate::model::SessionBot { current: true, ..Default::default() };
        let mut working = Session { bot: Some(bot), status: Status::Working, status_since: Some(5), ..crate::fixtures::session("claude:claude:bot") };
        apply_bot_asks(&mut working, &[one(10, "Low disk", &["Clear?"]), one(25, "Log triage", &["Cap?"])]);
        assert_eq!((working.status, working.status_since, working.asks, working.midturn_wait()), (Status::Working, Some(5), false, Some(25)));
        let mut s = Session { status: Status::Unread, status_since: Some(5), ..crate::fixtures::session("claude:claude:bot") };
        apply_bot_asks(&mut s, &[one(10, "", &["Upgrade to v5 now,\n or pin v4?"])]);
        assert_eq!((s.status, s.status_since, s.asks, s.excerpt.as_deref()), (Status::Needs, Some(10), true, Some("Asks you · Upgrade to v5 now, or pin v4?")));
        let mut multi_q = Session { status: Status::Idle, ..crate::fixtures::session("claude:claude:bot") };
        apply_bot_asks(&mut multi_q, &[one(12, "Log triage", &["Cap?", "Cache PR?"])]);
        assert_eq!(multi_q.excerpt.as_deref(), Some("Asks you (2 questions) · Log triage"));
        let mut multi_a = Session { status: Status::Idle, ..crate::fixtures::session("claude:claude:bot") };
        apply_bot_asks(&mut multi_a, &[one(10, "Low disk", &["Clear?"]), one(25, "Log triage", &["Cap?", "Cache PR?"])]);
        assert_eq!((multi_a.status_since, multi_a.excerpt.as_deref()), (Some(25), Some("Asks you (2 asks) · Low disk")));
        let mut waiting = Session { status: Status::Needs, asks: true, status_since: Some(40), ..crate::fixtures::session("claude:claude:bot") };
        apply_bot_asks(&mut waiting, &[one(10, "", &["Upgrade?"])]);
        assert_eq!(waiting.status_since, Some(40));
    }

    #[test]
    fn an_orchestrators_reply_never_makes_it_wait_on_you_but_its_harness_still_does() {
        let o = Some(crate::model::Orchestrator { schedule: "orch".into(), ..Default::default() });
        // Its digest read as asking you: it's quiet again, with its reply's first line, and the
        // read of its reply goes.
        let read_as_asking = SessionInsight { asks_you: Some(0.9), ending: Some("question".into()), ..SessionInsight::default() };
        let mut read = Session { status: Status::Needs, asks: true, reply_head: Some("Two sessions wait on you.".into()), excerpt: Some("Asks you something".into()), insight: Some(read_as_asking), orchestrator: o.clone(), ..Session::new(Harness::Claude, "claude", "o") };
        quiet_orchestrator(&mut read);
        assert_eq!((read.status, read.asks, read.need), (Status::Idle, false, None));
        assert_eq!(read.excerpt.as_deref(), Some("Two sessions wait on you."));
        assert!(read.insight.as_ref().is_some_and(|i| i.asks_you.is_none() && i.ending.is_none()));
        // A call to allow, held by its harness, still waits on you, with Jev's read of its risk.
        let risky = SessionInsight { risk: Some(0.8), ..SessionInsight::default() };
        let mut held = Session { status: Status::Needs, excerpt: Some("Bash: rm -rf build".into()), insight: Some(risky), orchestrator: o.clone(), ..Session::new(Harness::Claude, "claude", "o") };
        quiet_orchestrator(&mut held);
        assert_eq!(held.status, Status::Needs);
        assert_eq!(held.need, Some(crate::model::Need::Approval));
        assert_eq!(held.insight.and_then(|i| i.risk), Some(0.8));
        // A run that found nothing new, its reply a dash, says so.
        let mut nothing = Session { status: Status::Idle, reply_tail: Some("—".into()), excerpt: Some("—".into()), orchestrator: o, ..Session::new(Harness::Claude, "claude", "o") };
        quiet_orchestrator(&mut nothing);
        assert_eq!(nothing.excerpt.as_deref(), Some(NOTHING_NEW));
        // Which its row says, as another idle session's says what it last said.
        assert_eq!(session_headline(&nothing).1.as_deref(), Some(NOTHING_NEW));
        // Any other session is left as it is.
        let mut other = Session { status: Status::Needs, asks: true, ..Session::new(Harness::Claude, "claude", "x") };
        quiet_orchestrator(&mut other);
        assert!(other.asks && other.status == Status::Needs);
    }

    #[test]
    fn a_listening_sessions_finished_turns_arent_yours_while_it_hears() {
        use crate::listen::Role;
        let of = |status: Status, hearing: bool| {
            let mut s = Session { status, ..crate::fixtures::session("k") };
            apply_listening(&mut s, hearing.then_some(Role::Coach));
            s.status
        };
        assert_eq!(of(Status::Unread, true), Status::Idle);
        // An answer that reads as a question for you is a cue, shown as its answers are.
        let mut asks = Session { status: Status::Needs, asks: true, ..crate::fixtures::session("k") };
        apply_listening(&mut asks, Some(Role::Coach));
        assert_eq!((asks.status, asks.asks), (Status::Idle, false));
        // What needs you at a prompt still does, and a turn under way still shows as one.
        for status in [Status::Needs, Status::Error, Status::Working, Status::Idle] {
            assert_eq!(of(status, true), status);
        }
        // Once hearing has ended, its turns are yours again.
        assert_eq!(of(Status::Unread, false), Status::Unread);
        // That it's hearing is said on it, and no longer once it isn't; sent only when it is.
        let mut s = crate::fixtures::session("k");
        assert!(!serde_json::to_value(&s).unwrap().as_object().unwrap().contains_key("listening"));
        apply_listening(&mut s, Some(Role::Notes));
        assert_eq!(serde_json::to_value(&s).unwrap()["listening"], true);
        apply_listening(&mut s, None);
        assert!(!s.listening);
        // Talking with you, its turns are yours, a question among them, as any session's are.
        for (status, asks) in [(Status::Unread, false), (Status::Needs, true), (Status::Working, false), (Status::Idle, false)] {
            let mut talk = Session { status, asks, ..crate::fixtures::session("k") };
            apply_listening(&mut talk, Some(Role::Talk));
            assert_eq!((talk.status, talk.asks, talk.listening), (status, asks, false));
        }
    }

    #[test]
    fn finds_the_last_sentence() {
        assert_eq!(last_sentence("…tests pass in App.tsx. Should I also migrate the old table?"), "Should I also migrate the old table?");
        assert_eq!(last_sentence("One line only"), "One line only");
        assert_eq!(last_sentence("Done! Next up: the docs."), "Next up: the docs.");
        assert_eq!(last_sentence(""), "");
    }

    /// A reply that asks often goes on after its question; the row shows the question.
    #[test]
    fn finds_the_question_a_reply_asks() {
        assert_eq!(question_in("…would go against that choice. Do you want me to make that change? To test, I trusted a folder. I removed it after."), "Do you want me to make that change?");
        assert_eq!(question_in("**Do you want these as main addresses, or is forwarding enough?** Sources: - [Google](https://support.google.com/mail/answer/22370?hl=en)"), "**Do you want these as main addresses, or is forwarding enough?**");
        assert_eq!(question_in("Should I merge it? Or should I wait for Wes?"), "Or should I wait for Wes?", "the last of several");
        assert_eq!(question_in("I'm still waiting on your `aws sso login` to rerun the plan."), "I'm still waiting on your `aws sso login` to rerun the plan.", "no question mark: the last sentence");
        assert_eq!(question_in("See claude.ai/settings/usage?from=cli for more. Then tell me."), "Then tell me.", "a question mark inside a link isn't a question");
    }

    #[test]
    fn tells_a_reply_with_a_question_in_it() {
        assert!(has_question("Deleted the branch. **Should I keep the worktree?**"), "set in Markdown");
        assert!(has_question("Do you want me to make that change? To test, I trusted a folder."), "with more after it");
        assert!(has_question("Pushed it. Merge it now?\n"));
        assert!(!has_question("Deleted the branch; this session closes now."));
        assert!(!has_question("See claude.ai/settings/usage?from=cli for more. Then tell me."), "a question mark inside a link isn't a question");
    }

    #[test]
    fn a_finished_turn_that_asks_you_something_needs_you() {
        let a = acct("claude2");
        let mut s = claude_session(&a, Some(&reg("idle", NOW - 10)), Some(&tr()), NOW - 100, NOW, &Quiet::default()).unwrap();
        s.reply_tail = Some("…all green. Want me to open the PR, or keep it local?".into());
        assert_eq!(s.status, Status::Unread);
        let mut unsure = s.clone();
        apply_insight(&mut unsure, &insight(|i| i.asks_you = Some(0.5)));
        assert_eq!(unsure.status, Status::Unread);
        assert!(unsure.insight.is_some() && !unsure.asks);
        apply_insight(&mut s, &insight(|i| i.asks_you = Some(0.9)));
        assert_eq!(s.status, Status::Needs);
        // It sits at its prompt, so a reply is its answer.
        assert!(s.asks);
        assert_eq!(s.excerpt.as_deref(), Some("Asks you · Want me to open the PR, or keep it local?"));
        // Seen already, it's yours to answer when you like: no change.
        let mut idle = claude_session(&a, Some(&reg("idle", NOW - 100)), Some(&tr()), NOW - 10, NOW, &Quiet::default()).unwrap();
        apply_insight(&mut idle, &insight(|i| i.asks_you = Some(0.9)));
        assert_eq!(idle.status, Status::Idle);
        assert!(!idle.asks);
        // Waiting on a permission prompt is never a question to type an answer to.
        let mut prompt = claude_session(&a, Some(&reg("waiting", NOW - 10)), Some(&tr()), NOW - 100, NOW, &Quiet::default()).unwrap();
        apply_insight(&mut prompt, &insight(|i| i.asks_you = Some(0.9)));
        assert_eq!((prompt.status, prompt.asks), (Status::Needs, false));
    }

    #[test]
    fn a_bots_insight_never_carries_code_landing() {
        let mut bot = crate::fixtures::session("claude:claude:bot");
        bot.status = Status::Idle;
        bot.bot = Some(crate::model::SessionBot { id: "b-1".into(), slug: "security".into(), name: "Security Watch".into(), n: 2, current: true, ..Default::default() });
        apply_insight(&mut bot, &insight(|i| {
            i.landing = Some("uncommitted".into());
            i.ending = Some("report".into());
            i.finished = Some(0.3);
        }));
        let got = bot.insight.as_ref().unwrap();
        assert_eq!(got.landing, None);
        assert_eq!(got.ending.as_deref(), Some("report"));
        assert_eq!(got.finished, Some(0.3));

        let mut regular = crate::fixtures::session("claude:claude:regular");
        regular.status = Status::Idle;
        apply_insight(&mut regular, &insight(|i| i.landing = Some("uncommitted".into())));
        assert_eq!(regular.insight.as_ref().and_then(|i| i.landing.as_deref()), Some("uncommitted"));
    }

    #[test]
    fn a_snooze_keeps_a_session_off_until_its_time_then_brings_it_back() {
        const MIN: i64 = 60_000;
        let a = acct("claude2");
        let z = Snooze { key: "k".into(), at: NOW - 10 * MIN, until: NOW + 50 * MIN, room: false , wake: None};
        let unread = claude_session(&a, Some(&reg("idle", NOW - 20 * MIN)), Some(&tr()), NOW - 30 * MIN, NOW, &Quiet::default()).unwrap();
        assert_eq!(unread.status, Status::Unread);
        assert!(unread.last_prompt_at < z.at);
        let snoozed = |s: &Session, seen: i64, now: i64| {
            let mut s = s.clone();
            apply_snooze(&mut s, Some(&z), seen, now);
            (s.status, s.snoozed_until, s.status_since)
        };
        // Until its time it keeps its status and says when it's back.
        assert_eq!(snoozed(&unread, NOW - 30 * MIN, NOW), (Status::Unread, Some(z.until), unread.status_since));
        // Then it's back as it is.
        assert_eq!(snoozed(&unread, NOW - 30 * MIN, z.until), (Status::Unread, None, unread.status_since));
        // One with nothing to show for itself is Your turn from its time until you've seen it.
        let idle = Session { status: Status::Idle, ..unread.clone() };
        assert_eq!(snoozed(&idle, NOW - 5 * MIN, z.until + MIN), (Status::Unread, None, Some(z.until)));
        let stopped = Session { status: Status::Stopped, live: false, ..unread.clone() };
        assert_eq!(snoozed(&stopped, NOW - 5 * MIN, z.until + MIN).0, Status::Unread);
        assert_eq!(snoozed(&idle, z.until + MIN, z.until + 2 * MIN).0, Status::Idle, "seen since");
        let working = Session { status: Status::Working, ..unread.clone() };
        assert_eq!(snoozed(&working, NOW - 5 * MIN, z.until + MIN).0, Status::Working);
        // A prompt sent since snoozing ends it.
        let prompted = Session { status: Status::Idle, last_prompt_at: NOW - 5 * MIN, ..unread.clone() };
        assert_eq!(snoozed(&prompted, NOW - 30 * MIN, NOW), (Status::Idle, None, prompted.status_since));
        assert_eq!(snoozed(&prompted, NOW - 30 * MIN, z.until + MIN).0, Status::Idle);
        let archived = Session { archived: true, ..idle.clone() };
        assert_eq!(snoozed(&archived, NOW - 30 * MIN, z.until + MIN).0, Status::Idle);
        // A turn it took by itself since (a scheduled check-in) that left it waiting on you ends
        // it; one that only reports, or one begun before the snooze, doesn't.
        let woke = |status: Status, input: i64| Session { status, status_since: Some(NOW - MIN), input_at: Some(input), ..unread.clone() };
        assert_eq!(snoozed(&woke(Status::Needs, NOW - 5 * MIN), NOW - 30 * MIN, NOW), (Status::Needs, None, Some(NOW - MIN)));
        assert!(snooze_called_back(&woke(Status::Needs, NOW - 5 * MIN), z.at));
        assert_eq!(snoozed(&woke(Status::Unread, NOW - 5 * MIN), NOW - 30 * MIN, NOW).1, Some(z.until), "a report");
        assert_eq!(snoozed(&woke(Status::Needs, NOW - 15 * MIN), NOW - 30 * MIN, NOW).1, Some(z.until), "a turn from before the snooze");
        assert_eq!(snoozed(&Session { input_at: None, ..woke(Status::Needs, 0) }, NOW - 30 * MIN, NOW).1, Some(z.until), "a harness that doesn't say");
        let waited = Session { status_since: Some(NOW - 20 * MIN), ..woke(Status::Needs, NOW - 5 * MIN) };
        assert_eq!(snoozed(&waited, NOW - 30 * MIN, NOW).1, Some(z.until), "a call it was snoozed waiting on, a report come in since");
        let asked_mid_turn = Session { status_since: Some(NOW - 4 * MIN), ..woke(Status::Needs, NOW - 2 * MIN) };
        assert!(!snooze_called_back(&asked_mid_turn, z.at), "a call the turn it was snoozed in asked for, a report come in since");
        // Read from its record alone (its process gone), it began waiting as its turn ended.
        let recorded = Session { status_since: None, turn_ended: Some(NOW - MIN), ..woke(Status::Needs, NOW - 5 * MIN) };
        assert!(snooze_called_back(&recorded, z.at));
        // A command that stalled on you in the turn a wakeup started, its status begun with the turn.
        let stalled = Session { status_since: Some(NOW - 6 * MIN), stalled_since: Some(NOW - 2 * MIN), ..woke(Status::Needs, NOW - 5 * MIN) };
        assert!(snooze_called_back(&stalled, z.at));
        let mut untouched = idle.clone();
        apply_snooze(&mut untouched, None, 0, NOW);
        assert_eq!((untouched.status, untouched.snoozed_until), (Status::Idle, None));
    }

    #[test]
    fn a_move_to_the_top_holds_until_its_session_is_taken_up() {
        const MIN: i64 = 60_000;
        let at = NOW - 10 * MIN;
        let raise = |agent: bool| Raise { key: "k".into(), raised: Raised { at, agent, ..Default::default() }, lowered: None };
        let unread = Session { status: Status::Unread, status_since: Some(NOW - 30 * MIN), last_prompt_at: NOW - 40 * MIN, ..crate::fixtures::session("k") };
        let raised = |s: &Session, r: Option<&Raise>| {
            let mut s = s.clone();
            apply_raise(&mut s, r.as_slice());
            (s.status, s.status_since, s.raised.map(|r| r.at))
        };
        // Waiting on you, it keeps its status and its wait, and says it's first.
        assert_eq!(raised(&unread, Some(&raise(false))), (Status::Unread, unread.status_since, Some(at)));
        let needs = Session { status: Status::Needs, ..unread.clone() };
        assert_eq!(raised(&needs, Some(&raise(true))).2, Some(at));
        // One that's running keeps it, for when its turn ends.
        let working = Session { status: Status::Working, ..unread.clone() };
        assert_eq!(raised(&working, Some(&raise(false))), (Status::Working, unread.status_since, Some(at)));
        // One whose turn is over and seen waits on you again, from when it was moved.
        let idle = Session { status: Status::Idle, ..unread.clone() };
        assert_eq!(raised(&idle, Some(&raise(false))), (Status::Unread, Some(at), Some(at)));
        let stopped = Session { status: Status::Stopped, live: false, ..unread.clone() };
        assert_eq!(raised(&stopped, Some(&raise(false))).0, Status::Unread);
        // A prompt sent to it since takes it up.
        let prompted = Session { status: Status::Idle, last_prompt_at: at + MIN, ..unread.clone() };
        assert_eq!(raised(&prompted, Some(&raise(false))), (Status::Idle, unread.status_since, None));
        // Moved back to its place, archived, or never moved, it shows nothing.
        let lowered = Raise { lowered: Some(NOW), ..raise(true) };
        assert_eq!(raised(&unread, Some(&lowered)).2, None);
        assert_eq!(raised(&Session { archived: true, ..idle.clone() }, Some(&raise(false))), (Status::Idle, unread.status_since, None));
        assert_eq!(raised(&idle, None), (Status::Idle, unread.status_since, None));
        // Seeing it takes it up once its turn is over, not while it runs or waits on a call.
        assert!(seen_takes_up(&unread) && seen_takes_up(&idle) && seen_takes_up(&Session { asks: true, ..needs.clone() }));
        assert!(seen_takes_up(&Session { status: Status::Error, cut_off: Some(NOW), ..unread.clone() }), "a turn cut off");
        assert!(!seen_takes_up(&working) && !seen_takes_up(&needs) && !seen_takes_up(&Session { status: Status::Error, ..unread.clone() }));
    }

    #[test]
    fn loud_stays_through_replies_and_is_yours_and_the_sessions_own() {
        let loud = ahead(RaisedAs::Loud, NOW - HOUR, false);
        for status in [Status::Working, Status::Needs, Status::Unread, Status::Idle, Status::Stopped] {
            let mut s = Session { status, status_since: Some(NOW - 10), last_prompt_at: NOW, ..crate::fixtures::session("k") };
            apply_raise(&mut s, &[&loud]);
            assert_eq!((s.status, s.status_since), (status, Some(NOW - 10)), "it brings nothing back");
            assert!(s.is_loud() && s.raised == s.loud && s.urgent.is_none(), "{status:?}");
        }
        let mut archived = Session { archived: true, ..crate::fixtures::session("k") };
        apply_raise(&mut archived, &[&loud]);
        assert!(!archived.is_loud());
        // It neither stands in an agent's way nor is an agent's to take off.
        assert_eq!(raise_refused(&crate::fixtures::session("k"), &[&loud], true), None);
        assert_eq!(urgent_refused(&crate::fixtures::session("k"), &[&loud], true, NOW), None);
        // What asks you for a Loud session's work goes ahead with it, and isn't Loud itself: not
        // even one that was made so before it helped.
        let helper = Session { helper: Some(crate::model::Helper { parent: Some("boss".into()), ..Default::default() }), ..crate::fixtures::session("h") };
        let mut boss = Session { title: "Offline maps".into(), ..crate::fixtures::session("boss") };
        apply_raise(&mut boss, &[&loud]);
        let mut all = vec![helper, boss];
        apply_raise(&mut all[0], &[&loud]);
        share_ahead(&mut all);
        assert!(!all[0].is_loud() && all[1].is_loud());
        assert_eq!(all[0].raised.as_ref().map(|r| (r.kind, r.by.as_deref(), r.by_title.as_deref())), Some((RaisedAs::Loud, Some("boss"), Some("Offline maps"))));
        // Both kinds go to a helper, the first of them leading.
        apply_raise(&mut all[1], &[&loud, &ahead(RaisedAs::Urgent, NOW, true)]);
        share_ahead(&mut all);
        assert!(all[0].urgent.is_some() && all[0].loud.is_some() && all[0].raised.as_ref().is_some_and(|r| r.kind == RaisedAs::Urgent));
    }

    #[test]
    fn moved_to_the_top_goes_first_yours_before_agents_the_latest_first() {
        use std::cmp::Ordering::{Greater, Less};
        let r = |at: i64, agent: bool| Raised { at, agent, ..Default::default() };
        assert_eq!(raised_order(Some(&r(1, true)), None), Less);
        assert_eq!(raised_order(None, Some(&r(1, false))), Greater);
        assert_eq!(raised_order(Some(&r(2, false)), Some(&r(1, false))), Less, "the latest first");
        assert_eq!(raised_order(Some(&r(1, false)), Some(&r(9, true))), Less, "yours before an agent's");
        assert!(raised_order(None, None).is_eq());
        // In a lane, first among its kind: never ahead of a more urgent status.
        let s = |key: &str, status: Status, raised: Option<Raised>| Session { status, status_since: Some(NOW), raised, ..crate::fixtures::session(key) };
        let mut sessions = vec![s("a", Status::Unread, None), s("b", Status::Unread, Some(r(NOW, true))), s("c", Status::Needs, None)];
        sort_sessions(&mut sessions);
        assert_eq!(sessions.iter().map(|s| s.key.as_str()).collect::<Vec<_>>(), ["c", "b", "a"]);
    }

    #[test]
    fn an_agent_may_not_move_up_what_you_snoozed_or_moved_back() {
        let s = Session { status: Status::Unread, status_since: Some(NOW - 1_000), last_prompt_at: NOW - 2_000, ..crate::fixtures::session("k") };
        let lowered = |at: i64| Raise { key: "k".into(), raised: Raised { at: NOW - 5_000, agent: true, ..Default::default() }, lowered: Some(at) };
        assert_eq!(raise_refused(&s, &[], true), None);
        assert!(raise_refused(&Session { snoozed_until: Some(NOW + 1), ..s.clone() }, &[], true).is_some_and(|w| w.contains("snoozed")));
        assert!(raise_refused(&s, &[&lowered(NOW)], true).is_some_and(|w| w.contains("back to its place")));
        // Once it's moved on since, it may.
        assert_eq!(raise_refused(&s, &[&lowered(NOW - 1_500)], true), None, "its status changed since");
        assert_eq!(raise_refused(&Session { last_prompt_at: NOW + 1, ..s.clone() }, &[&lowered(NOW)], true), None, "sent a prompt since");
        // What you moved up is yours: an agent neither moves it again nor puts it back, though it
        // may put back its own.
        let moved = |agent: bool| Raise { key: "k".into(), raised: Raised { at: NOW, agent, ..Default::default() }, lowered: None };
        assert!(raise_refused(&s, &[&moved(false)], true).is_some_and(|w| w.contains("theirs to undo")));
        assert!(raise_refused(&s, &[&moved(false)], false).is_some_and(|w| w.contains("theirs to undo")));
        assert_eq!(raise_refused(&s, &[&moved(true)], false), None);
        // That its work is urgent is another matter, yours or not.
        let urgent = Raise { raised: Raised { kind: RaisedAs::Urgent, ..moved(false).raised }, ..moved(false) };
        assert_eq!(raise_refused(&s, &[&urgent], true), None);
    }

    const HOUR: i64 = 60 * 60_000;

    /// What a session has been put ahead for, as state.json keeps it.
    fn ahead(kind: RaisedAs, at: i64, agent: bool) -> Raise {
        Raise { key: "k".into(), raised: Raised { at, kind, agent, note: Some("why".into()), ..Default::default() }, lowered: None }
    }

    #[test]
    fn everything_ahead_of_the_rest_goes_in_one_order() {
        let s = |key: &str, waited: i64, raises: &[Raise]| {
            let mut s = Session { status: Status::Needs, status_since: Some(NOW - waited), last_prompt_at: NOW - 9 * HOUR, ..crate::fixtures::session(key) };
            apply_raise(&mut s, &raises.iter().collect::<Vec<_>>());
            s
        };
        let (yours, agents) = (|at| ahead(RaisedAs::Move, NOW - at, false), |at| ahead(RaisedAs::Move, NOW - at, true));
        let (paged, urgent) = (|at| ahead(RaisedAs::Paged, NOW - at, true), |at, agent| ahead(RaisedAs::Urgent, NOW - at, agent));
        let loud = |at| ahead(RaisedAs::Loud, NOW - at, false);
        let mut sessions = vec![
            s("rest-new", 1, &[]),
            s("rest-old", 9_000, &[]),
            s("moved-by-agent-old", 8_000, &[agents(70)]),
            s("moved-by-agent", 10, &[agents(5)]),
            // Urgent ones are equal, whoever said so and whenever: the longest wait first.
            s("urgent-new", 20, &[urgent(HOUR, true)]),
            s("urgent-old", 7_000, &[urgent(5, false)]),
            // So are Loud ones, whenever you made them so.
            s("loud-new", 25, &[loud(HOUR)]),
            s("loud-old", 6_500, &[loud(5)]),
            s("loud-urgent", 60, &[loud(1), urgent(9, true)]),
            s("paged-old", 6_000, &[paged(300)]),
            s("paged", 30, &[paged(100)]),
            s("yours-old", 5_000, &[yours(400)]),
            s("yours", 40, &[yours(200)]),
            // One that's several goes by the first of them.
            s("yours-paged-urgent", 50, &[urgent(1, true), paged(2), yours(300)]),
        ];
        sessions.reverse();
        sort_sessions(&mut sessions);
        let order: Vec<&str> = sessions.iter().map(|s| s.key.as_str()).collect();
        assert_eq!(order, ["yours", "yours-paged-urgent", "yours-old", "paged", "paged-old", "urgent-old", "loud-urgent", "urgent-new", "loud-old", "loud-new", "moved-by-agent", "moved-by-agent-old", "rest-old", "rest-new"]);
        // And it says all it is.
        let all = sessions.iter().find(|s| s.key == "yours-paged-urgent").unwrap();
        assert!(all.raised.as_ref().is_some_and(|r| r.kind == RaisedAs::Move) && all.paged.is_some() && all.urgent.is_some());
    }

    #[test]
    fn a_page_asks_for_you_while_its_turn_goes_on() {
        let page = ahead(RaisedAs::Paged, NOW - 1_000, true);
        let laid = |status: Status, prompted: i64, r: &Raise| {
            let mut s = Session { status, status_since: Some(NOW - HOUR), last_prompt_at: prompted, ..crate::fixtures::session("k") };
            apply_raise(&mut s, &[r]);
            s
        };
        // Its turn is as it was, so it can be steered and stopped, and it's with what needs you.
        let working = laid(Status::Working, NOW - HOUR, &page);
        assert!(working.status == Status::Working && working.paged_midturn() && seen_takes_up(&working));
        assert_eq!(waiting_since(&working), Some(NOW - 1_000), "since it paged you");
        assert_eq!(bay_of(std::slice::from_ref(&working), None), (Bay::Needs, Status::Needs));
        assert_eq!(logo_status([&crate::fixtures::lane("/r", vec![working.clone()])], &[]), LogoStatus::Needs);
        let plain = Session { status: Status::Working, ..crate::fixtures::session("a") };
        let mut both = vec![plain, working];
        sort_sessions(&mut both);
        assert_eq!(both[0].key, "k");
        // A helper nobody else would see is seen for as long.
        assert!(!Session { headless: true, ..both.remove(0) }.unattended());
        // Its turn over, seen or not, it waits on you; what you send it takes it up.
        assert_eq!(laid(Status::Idle, NOW - HOUR, &page).status, Status::Unread);
        let answered = laid(Status::Working, NOW, &page);
        assert!(answered.paged.is_none() && answered.raised.is_none() && !answered.paged_midturn());
        assert!(laid(Status::Unread, NOW - HOUR, &Raise { lowered: Some(NOW), ..page }).paged.is_none(), "back in line");
    }

    #[test]
    fn answering_what_a_session_that_paged_you_waits_on_takes_its_page_up() {
        let s = |status: Status, paged: Option<i64>| Session { status, paged: paged.map(|at| Raised { at, kind: RaisedAs::Paged, ..Default::default() }), ..crate::fixtures::session("k") };
        assert!(page_answered(&s(Status::Needs, Some(5)), &s(Status::Working, Some(5))));
        // Still waiting, never waiting, a reply that asks, or a page it sent once it went on.
        assert!(!page_answered(&s(Status::Needs, Some(5)), &s(Status::Needs, Some(5))));
        assert!(!page_answered(&s(Status::Working, Some(5)), &s(Status::Working, Some(5))));
        assert!(!page_answered(&Session { asks: true, ..s(Status::Needs, Some(5)) }, &s(Status::Working, Some(5))));
        assert!(!page_answered(&s(Status::Needs, None), &s(Status::Working, Some(9))) && !page_answered(&s(Status::Needs, Some(5)), &s(Status::Working, Some(9))));
        assert!(!page_answered(&s(Status::Needs, None), &s(Status::Working, None)));
    }

    #[test]
    fn urgent_stays_through_replies_and_brings_nothing_back_you_have_seen() {
        let urgent = ahead(RaisedAs::Urgent, NOW - HOUR, true);
        for status in [Status::Working, Status::Needs, Status::Unread, Status::Idle, Status::Stopped] {
            // Prompted since it was marked, and marked seen since: it's still urgent, as it stood.
            let mut s = Session { status, status_since: Some(NOW - 10), last_prompt_at: NOW, ..crate::fixtures::session("k") };
            apply_raise(&mut s, &[&urgent]);
            assert_eq!((s.status, s.status_since), (status, Some(NOW - 10)));
            assert!(s.urgent.is_some() && s.raised == s.urgent && s.paged.is_none(), "{status:?}");
        }
        let mut archived = Session { archived: true, ..crate::fixtures::session("k") };
        apply_raise(&mut archived, &[&urgent]);
        assert!(archived.urgent.is_none());
    }

    #[test]
    fn urgent_ends_when_the_work_does_or_nobody_says_it_again() {
        use crate::model::Finished;
        let s = |status: Status| Session { status, turn_ended: Some(NOW), ..crate::fixtures::session("k") };
        let its = |ago: i64| ahead(RaisedAs::Urgent, NOW - ago, true);
        let yours = |ago: i64| ahead(RaisedAs::Urgent, NOW - ago, false);
        assert!(!urgency_over(&s(Status::Working), &its(HOUR), NOW));
        // Its work finished, by a turn since: over, whoever said so. One marked after that turn is
        // for what comes next.
        let done = Session { finished: Some(Finished::default()), ..s(Status::Unread) };
        assert!(urgency_over(&done, &its(HOUR), NOW) && urgency_over(&done, &yours(HOUR), NOW));
        assert!(!urgency_over(&done, &yours(-1), NOW));
        assert!(urgency_over(&Session { archived: true, ..s(Status::Idle) }, &yours(1), NOW));
        // Nobody ended it: an agent's lapses in a day, but not from under you while it waits.
        assert!(urgency_over(&s(Status::Working), &its(URGENT_MS), NOW) && urgency_over(&s(Status::Idle), &its(URGENT_MS), NOW));
        for waits in [Status::Needs, Status::Error, Status::Unread] {
            assert!(!urgency_over(&s(waits), &its(9 * URGENT_MS), NOW));
        }
        assert!(!urgency_over(&s(Status::Idle), &yours(9 * URGENT_MS), NOW), "yours is yours to clear");
    }

    #[test]
    fn urgent_ends_with_the_work_where_the_harness_doesnt_say_when_a_turn_ended() {
        use crate::model::Finished;
        // Its turn ended an hour ago, as its status and its record say.
        let ended = NOW - HOUR;
        let s = Session { status: Status::Unread, turn_ended: None, finished: Some(Finished::default()), status_since: Some(ended), last_activity: ended, ..crate::fixtures::session("k") };
        let marked = |at: i64| ahead(RaisedAs::Urgent, at, false);
        assert!(urgency_over(&s, &marked(ended - 1), NOW), "marked before it ended");
        assert!(!urgency_over(&s, &marked(ended + 1), NOW), "marked since, for what comes next");
        // A page, a move or Mark as unread puts a later time on the status, and ends no turn.
        let mut moved = Session { status: Status::Idle, ..s.clone() };
        apply_raise(&mut moved, &[&ahead(RaisedAs::Move, NOW, false)]);
        assert_eq!(moved.status_since, Some(NOW));
        assert!(!urgency_over(&moved, &marked(ended + 1), NOW));
        assert!(urgency_over(&moved, &marked(ended - 1), NOW));
    }

    #[test]
    fn your_clearing_urgent_holds_for_a_day_whatever_is_sent() {
        let s = Session { status: Status::Working, last_prompt_at: NOW, status_since: Some(NOW), ..crate::fixtures::session("k") };
        let cleared = Raise { lowered: Some(NOW - HOUR), ..ahead(RaisedAs::Urgent, NOW - 2 * HOUR, true) };
        assert!(urgent_refused(&s, &[&cleared], true, NOW).is_some_and(|w| w.contains("cleared")));
        assert!(!urgency_over(&s, &cleared, NOW), "kept while it holds");
        assert_eq!(urgent_refused(&s, &[&cleared], true, NOW + URGENT_MS), None);
        assert!(urgency_over(&s, &cleared, NOW + URGENT_MS));
        // Yours is yours to undo; its own is its to say again, and to end.
        let yours = ahead(RaisedAs::Urgent, NOW, false);
        assert!(urgent_refused(&s, &[&yours], true, NOW).is_some() && urgent_refused(&s, &[&yours], false, NOW).is_some());
        let its = ahead(RaisedAs::Urgent, NOW, true);
        assert!(urgent_refused(&s, &[&its], true, NOW).is_none() && urgent_refused(&s, &[&its], false, NOW).is_none());
        // Moved to the top by you, it may still say so.
        assert_eq!(urgent_refused(&s, &[&ahead(RaisedAs::Move, NOW, false)], true, NOW), None);
    }

    #[test]
    fn a_helper_goes_by_the_urgency_of_the_work_it_helps_with() {
        use crate::model::Helper;
        let helper = |key: &str, of: &str, yours: bool| Session { helper: Some(Helper { parent: Some(of.into()), yours, ..Default::default() }), ..crate::fixtures::session(key) };
        let mut boss = Session { title: "Fix the checkout".into(), ..crate::fixtures::session("boss") };
        apply_raise(&mut boss, &[&ahead(RaisedAs::Urgent, NOW, true)]);
        let moved = Session { raised: Some(Raised { at: NOW, ..Default::default() }), ..helper("moved", "boss", false) };
        let mut all = vec![helper("deep", "near", false), helper("near", "boss", false), helper("yours", "boss", true), helper("other", "none", false), helper("a", "b", false), helper("b", "a", false), moved, boss];
        share_ahead(&mut all);
        let of = |key: &str| all.iter().find(|s| s.key == key).unwrap();
        for key in ["near", "deep"] {
            let u = of(key).urgent.as_ref().unwrap_or_else(|| panic!("{key}"));
            assert_eq!((u.by.as_deref(), u.by_title.as_deref(), u.note.as_deref()), (Some("boss"), Some("Fix the checkout"), None), "whose, and not why");
            assert_eq!(of(key).raised, of(key).urgent);
        }
        assert!(of("yours").urgent.is_none() && of("other").urgent.is_none() && of("a").urgent.is_none());
        assert!(of("moved").urgent.is_some() && of("moved").raised.as_ref().is_some_and(|r| r.kind == RaisedAs::Move), "your own move still leads");
        assert!(of("boss").urgent.as_ref().is_some_and(|u| u.by.is_none() && u.note.is_some()));
        // It can't say so of itself.
        assert!(urgent_refused(of("near"), &[], true, NOW).is_some_and(|w| w.contains("report to it")));
        assert_eq!(urgent_refused(of("yours"), &[], true, NOW), None, "one you talk to is on work of yours");
    }

    #[test]
    fn a_session_wears_the_labels_it_was_given_that_still_are() {
        let label = |id: &str, name: &str| Label { id: id.into(), name: name.into(), color: "blue".into() };
        let labels = vec![label("l1", "Release"), label("l2", "Bug")];
        let mut s = crate::fixtures::session("claude:claude:a");
        apply_labels(&mut s, &["l2".into(), "l-gone".into(), "l1".into()], &labels);
        assert_eq!(s.labels, vec![label("l2", "Bug"), label("l1", "Release")], "in the order given, a deleted one left out");
        apply_labels(&mut s, &[], &labels);
        assert!(s.labels.is_empty());
    }

    #[test]
    fn a_quiet_session_waits_on_you_only_when_it_needs_you() {
        const MIN: i64 = 60_000;
        let a = acct("claude2");
        let ended = claude_session(&a, Some(&reg("idle", NOW - 20 * MIN)), Some(&tr()), NOW - 30 * MIN, NOW, &Quiet::default()).unwrap();
        assert_eq!(ended.status, Status::Unread);
        let quiet = |s: &Session| {
            let mut s = s.clone();
            apply_quiet(&mut s, true);
            s
        };
        // A turn that ended is idle, so it's not Your turn: not its lane's bay, and not the mark.
        let q = quiet(&ended);
        assert_eq!((q.status, q.quiet, q.status_since), (Status::Idle, true, ended.status_since));
        assert_eq!(bay_of(std::slice::from_ref(&q), None).0, Bay::Idle);
        // A reply that asks you something is Needs you by then, and stays so.
        let mut asks = ended.clone();
        apply_insight(&mut asks, &insight(|i| i.asks_you = Some(0.9)));
        assert_eq!(quiet(&asks).status, Status::Needs);
        // A call to allow or a question, an error, and work under way show as they are.
        let waiting = claude_session(&a, Some(&reg("waiting", NOW - MIN)), Some(&tr()), NOW - 30 * MIN, NOW, &Quiet::default()).unwrap();
        assert_eq!(quiet(&waiting).status, Status::Needs);
        for st in [Status::Error, Status::Working, Status::Stopped] {
            assert_eq!(quiet(&Session { status: st, ..ended.clone() }).status, st);
        }
        // Not quiet, it's as it was.
        let mut heard = ended.clone();
        apply_quiet(&mut heard, false);
        assert_eq!((heard.status, heard.quiet), (Status::Unread, false));
        // Your own mark of unread, and a snooze's end, come after and bring it back.
        let mut marked = quiet(&ended);
        apply_unread(&mut marked, Some(&UnreadMark { key: ended.key.clone(), at: NOW - 5 * MIN }), NOW - 30 * MIN);
        assert_eq!(marked.status, Status::Unread);
        let mut woke = quiet(&ended);
        apply_snooze(&mut woke, Some(&Snooze { key: ended.key.clone(), at: NOW - 15 * MIN, until: NOW - MIN, room: false , wake: None}), NOW - 30 * MIN, NOW);
        assert_eq!(woke.status, Status::Unread);
    }

    #[test]
    fn suggested_replies_hold_until_the_session_moves_on() {
        const MIN: i64 = 60_000;
        let a = acct("claude2");
        // Its turn ended 20 minutes ago, on a prompt sent 30 minutes ago; replies were suggested 10
        // minutes ago.
        let ended = claude_session(&a, Some(&reg("idle", NOW - 20 * MIN)), Some(&tr()), NOW - 30 * MIN, NOW, &Quiet::default()).unwrap();
        let ended = Session { last_prompt_at: NOW - 30 * MIN, ..ended };
        // It was read with its prompt of 30 minutes ago the last.
        let suggested = Suggestions { replies: vec!["Yes, push it".into(), "Run the tests first".into()], picks: Default::default(), why: Default::default(), note: Some("It asks whether to push".into()), by: Some("claude:claude:sup".into()), by_title: Some("Supervisor".into()), at: NOW - 10 * MIN, prompt_at: Some(NOW - 30 * MIN) };
        let with = |s: &Session, g: Option<&Suggestions>| {
            let mut s = s.clone();
            apply_suggestions(&mut s, g);
            s.suggestions
        };
        assert_eq!(with(&ended, Some(&suggested)), Some(suggested.clone()));
        // Waiting on you, or still at the turn they were suggested in, they hold.
        assert!(with(&Session { status: Status::Needs, ..ended.clone() }, Some(&suggested)).is_some());
        assert!(with(&Session { status: Status::Working, status_since: Some(NOW - 20 * MIN), ..ended.clone() }, Some(&suggested)).is_some());
        // A prompt sent since, from anywhere, answered them.
        assert_eq!(with(&Session { last_prompt_at: NOW - 5 * MIN, ..ended.clone() }, Some(&suggested)), None);
        // A prompt sent after it was read and before they were suggested answered the turn they
        // were written for: they're for the turn before.
        assert_eq!(with(&Session { last_prompt_at: NOW - 15 * MIN, ..ended.clone() }, Some(&suggested)), None);
        // Ones from a Mac that didn't say what was read go by when they were suggested.
        let undated = Suggestions { prompt_at: None, ..suggested.clone() };
        assert!(with(&Session { last_prompt_at: NOW - 15 * MIN, ..ended.clone() }, Some(&undated)).is_some());
        // A turn started since (a background task woke it) has moved on from them.
        assert!(!suggestions_hold(&Session { status: Status::Working, status_since: Some(NOW - 5 * MIN), ..ended.clone() }, &suggested));
        // None, or none left, puts none on it, and takes away what it had.
        assert_eq!(with(&Session { suggestions: Some(suggested.clone()), ..ended.clone() }, None), None);
        assert_eq!(with(&ended, Some(&Suggestions { replies: vec![], ..suggested.clone() })), None);
        // Choices picked for the questions it asks hold as replies do.
        let picked = Suggestions { replies: vec![], picks: [("Push it?".to_string(), vec!["Yes".to_string()])].into(), ..suggested.clone() };
        assert_eq!(with(&Session { status: Status::Needs, ..ended.clone() }, Some(&picked)), Some(picked.clone()));
        assert_eq!(with(&Session { status: Status::Working, status_since: Some(NOW - 5 * MIN), ..ended.clone() }, Some(&picked)), None);
    }

    #[test]
    fn what_moved_a_session_on_says_when() {
        const MIN: i64 = 60_000;
        let a = acct("claude2");
        let ended = claude_session(&a, Some(&reg("idle", NOW - 20 * MIN)), Some(&tr()), NOW - 30 * MIN, NOW, &Quiet::default()).unwrap();
        let ended = Session { last_prompt_at: NOW - 30 * MIN, ..ended };
        // Read with its prompt of 30 minutes ago the last, tagged 10 minutes ago.
        let (read, at) = (NOW - 30 * MIN, NOW - 10 * MIN);
        assert_eq!(moved_on(&ended, read, at), None);
        assert_eq!(moved_on(&Session { last_prompt_at: NOW - 5 * MIN, ..ended.clone() }, read, at), Some(MovedOn::Prompt { at: NOW - 5 * MIN }));
        // A turn its user's prompt didn't start (a scheduled wakeup, another session's message).
        let woke = Session { status: Status::Working, status_since: Some(NOW - 2 * MIN), ..ended.clone() };
        assert_eq!(moved_on(&woke, read, at), Some(MovedOn::Turn { at: NOW - 2 * MIN }));
        // The turn it was read in is where it stands.
        assert_eq!(moved_on(&Session { status_since: Some(NOW - 20 * MIN), ..woke.clone() }, read, at), None);
        // A prompt says so over the turn it started.
        assert_eq!(moved_on(&Session { last_prompt_at: NOW - 2 * MIN, ..woke }, read, at), Some(MovedOn::Prompt { at: NOW - 2 * MIN }));
    }

    #[test]
    fn a_turn_that_ended_after_a_word_moves_it_on_while_background_waits_hold() {
        const MIN: i64 = 60_000;
        let (read, at) = (NOW - 30 * MIN, NOW - 10 * MIN);
        let tag = crate::tags::Tag { insight: SessionInsight { asks_you: Some(1.0), ending: Some("question".into()), ..Default::default() }, at, prompt_at: read };
        let suggested = Suggestions { replies: vec!["Go ahead".into()], picks: Default::default(), why: Default::default(), note: None, by: None, by_title: None, at, prompt_at: Some(read) };
        let base = Session { status: Status::Unread, last_prompt_at: read, status_since: Some(NOW - 20 * MIN), ..Session::new(Harness::Claude, "northwind", "atlas") };

        // A turn that ended at or before the word holds.
        let before = Session { turn_ended: Some(NOW - 20 * MIN), ..base.clone() };
        assert_eq!(moved_on(&before, read, at), None);
        assert_eq!(moved_on(&Session { turn_ended: Some(at), ..base.clone() }, read, at), None);

        // An answered question or permission finishes the turn without moving `last_prompt_at` or
        // setting `input_at`: `turn_ended > at` moves the session past both tag and suggestions.
        let answered = Session { status: Status::Unread, status_since: Some(NOW - 2 * MIN), turn_ended: Some(NOW - 2 * MIN), ..base.clone() };
        assert_eq!(moved_on(&answered, read, at), Some(MovedOn::Turn { at: NOW - 2 * MIN }));
        assert!(!crate::tags::holds(&answered, &tag));
        assert!(!suggestions_hold(&answered, &suggested));

        // Waiting on a background shell or subagents can be tagged while Working (`read_refused`),
        // and keeps holding until a new turn actually starts or ends.
        let waiting_shell = Session { status: Status::Working, background: Some("cargo test -p northwind".into()), turn_ended: Some(NOW - 20 * MIN), status_since: Some(NOW - 20 * MIN), ..base.clone() };
        assert!(waiting_shell.waits_in_background());
        assert_eq!(read_refused(&waiting_shell, read, "tag"), None);
        assert_eq!(moved_on(&waiting_shell, read, at), None);
        assert!(crate::tags::holds(&waiting_shell, &tag) && suggestions_hold(&waiting_shell, &suggested));

        // Even without `turn_ended` (a harness that doesn't record it), advancing `status_since`
        // while still waiting in the background does not drop the tag.
        let waiting_no_end = Session { turn_ended: None, status_since: Some(NOW - 5 * MIN), ..waiting_shell.clone() };
        assert!(waiting_no_end.waits_in_background());
        assert_eq!(moved_on(&waiting_no_end, read, at), None);

        let waiting_agents = Session { status: Status::Working, agents: vec!["kestrel review".into()], turn_ended: Some(NOW - 20 * MIN), status_since: Some(NOW - 20 * MIN), ..base.clone() };
        assert!(waiting_agents.waits_in_background());
        assert_eq!(moved_on(&waiting_agents, read, at), None);

        // Once the background work wakes it and a new turn ends after `at`, the old tag is gone,
        // even if that new turn also left something running in the background.
        let next_waiting = Session { turn_ended: Some(NOW - 2 * MIN), status_since: Some(NOW - 2 * MIN), ..waiting_shell };
        assert!(next_waiting.waits_in_background());
        assert_eq!(moved_on(&next_waiting, read, at), Some(MovedOn::Turn { at: NOW - 2 * MIN }));
        assert!(!crate::tags::holds(&next_waiting, &tag));
    }

    #[test]
    fn a_compaction_is_no_turn_for_tags_and_suggested_replies() {
        const MIN: i64 = 60_000;
        let a = acct("claude");
        // Its turn ended an hour ago, on a prompt sent before it; an agent read it then and both
        // tagged it and suggested replies 50 minutes ago.
        let (read, at) = (NOW - 70 * MIN, NOW - 50 * MIN);
        let ended = TranscriptInfo { last_prompt_at: Some(read), ended_at: Some(NOW - 60 * MIN), last_ts: NOW - 60 * MIN, ..tr() };
        let tag = crate::tags::Tag { insight: SessionInsight { asks_you: Some(1.0), ..Default::default() }, at, prompt_at: read };
        let suggested = Suggestions { replies: vec!["Yes, push it".into()], picks: Default::default(), why: Default::default(), note: None, by: None, by_title: None, at, prompt_at: Some(read) };
        let holds = |s: &Session| (crate::tags::moved_on(s, &tag), suggestions_hold(s, &suggested));
        // Claude Code compacts it, going busy for a minute and writing nothing it says.
        let compacting = claude_session(&a, Some(&reg("busy", NOW - MIN)), Some(&ended), NOW - 55 * MIN, NOW, &Quiet::default()).unwrap();
        assert_eq!((compacting.status, compacting.status_since), (Status::Working, Some(NOW - MIN)));
        assert_eq!(holds(&compacting), (None, true));
        // Once it's done, it's where it was.
        let compacted = TranscriptInfo { compacted: Some(NOW - 60 * MIN), last_ts: NOW - 10_000, ..ended.clone() };
        assert_eq!(holds(&claude_session(&a, Some(&reg("idle", NOW - 9_000)), Some(&compacted), NOW - 55 * MIN, NOW, &Quiet::default()).unwrap()), (None, true));
        // A turn another session's message started has said it, and takes both away.
        let messaged = TranscriptInfo { ended_at: None, last_ts: NOW - MIN, ..ended.clone() };
        let woke = claude_session(&a, Some(&reg("busy", NOW - MIN)), Some(&messaged), NOW - 55 * MIN, NOW, &Quiet::default()).unwrap();
        assert_eq!(holds(&woke), (Some(MovedOn::Turn { at: NOW - MIN }), false));
        // So does a turn that ended since they were given, though nothing's been said after it.
        let again = TranscriptInfo { ended_at: Some(NOW - 5 * MIN), ..ended.clone() };
        assert_eq!(holds(&claude_session(&a, Some(&reg("busy", NOW - MIN)), Some(&again), NOW - 55 * MIN, NOW, &Quiet::default()).unwrap()), (Some(MovedOn::Turn { at: NOW - MIN }), false));
        // A turn they were given in, gone on after you allowed its call, has moved on too.
        let allowed = TranscriptInfo { ended_at: None, unfinished: Some(NOW - 52 * MIN), ..ended };
        assert_eq!(holds(&claude_session(&a, Some(&reg("busy", NOW - MIN)), Some(&allowed), NOW - 55 * MIN, NOW, &Quiet::default()).unwrap()).1, false);
    }

    #[test]
    fn replies_are_turned_down_for_a_session_that_moved_on_since_it_was_read() {
        const MIN: i64 = 60_000;
        let a = acct("claude2");
        let ended = claude_session(&a, Some(&reg("idle", NOW - 20 * MIN)), Some(&tr()), NOW - 30 * MIN, NOW, &Quiet::default()).unwrap();
        let ended = Session { last_prompt_at: NOW - 30 * MIN, ..ended };
        // As it was read, they're taken.
        assert_eq!(suggestion_refused(&ended, NOW - 30 * MIN), None);
        assert_eq!(suggestion_refused(&Session { status: Status::Needs, ..ended.clone() }, NOW - 30 * MIN), None);
        // You replied after it was read: the turn they'd answer is gone.
        let replied = Session { last_prompt_at: NOW - MIN, ..ended.clone() };
        assert!(suggestion_refused(&replied, NOW - 30 * MIN).unwrap().contains("Read it again"));
        // Taking a turn, a prompt or not, it's moving on from what was read; a turn that left a
        // command waiting in the background is over.
        let working = Session { status: Status::Working, status_since: Some(NOW - MIN), ..ended.clone() };
        assert!(suggestion_refused(&working, NOW - 30 * MIN).unwrap().contains("taking a turn"));
        assert_eq!(suggestion_refused(&Session { background: Some("npm run dev".into()), ..working }, NOW - 30 * MIN), None);
        // A session owned by a configured session-target app hides and refuses suggested replies,
        // since Codealong cannot send to it without resuming it elsewhere.
        let mut external = ended.clone();
        apply_host_app(&mut external, SessionHostApp { name: "Atlas Desktop".into(), openable: true }, false);
        assert_eq!(external.open_target, format!("s|{}|target", external.key));
        assert!(suggestion_refused(&external, NOW - 30 * MIN).unwrap().contains("Atlas Desktop"));
        let suggested = Suggestions { replies: vec!["Try again.".into()], picks: BTreeMap::new(), why: BTreeMap::new(), note: None, by: None, by_title: None, at: NOW - 10 * MIN, prompt_at: Some(NOW - 30 * MIN) };
        apply_suggestions(&mut external, Some(&suggested));
        assert_eq!(external.suggestions, None);
    }

    #[test]
    fn apply_host_app_marks_live_stopped_session_and_leaves_codealong_hosted_alone() {
        let mut stopped = Session { status: Status::Stopped, live: false, ..Session::new(Harness::Antigravity, "antigravity", "s1") };
        apply_host_app(&mut stopped, SessionHostApp { name: "Atlas Desktop".into(), openable: true }, true);
        assert!(stopped.live);
        assert_eq!(stopped.status, Status::Idle);
        assert_eq!(stopped.open_target, "s|antigravity:antigravity:s1|target");
        assert_eq!(stopped.host_app, Some(SessionHostApp { name: "Atlas Desktop".into(), openable: true }));

        let mut own = Session { hosted: true, open_target: "s|claude:work:s2|hosted".into(), ..Session::new(Harness::Claude, "work", "s2") };
        apply_host_app(&mut own, SessionHostApp { name: "Atlas Desktop".into(), openable: true }, true);
        assert_eq!(own.host_app, None);
        assert_eq!(own.open_target, "s|claude:work:s2|hosted");
    }

    #[test]
    fn a_turn_its_agent_marked_seen_is_idle_until_it_needs_you() {
        const MIN: i64 = 60_000;
        let a = acct("claude2");
        let session = claude_session(&a, Some(&reg("idle", NOW - 20 * MIN)), Some(&tr()), NOW - 30 * MIN, NOW, &Quiet::default()).unwrap();
        let ended = Session { last_prompt_at: NOW - 25 * MIN, ..session };
        assert_eq!(ended.status, Status::Unread);
        let mark = AgentSeen { at: NOW - 21 * MIN, note: Some("Nothing new on the deploy".into()) };
        let marked = |s: &Session| {
            let mut s = s.clone();
            apply_agent_seen(&mut s, Some(&mark));
            s
        };
        // The turn it was marked in ended: idle, not its lane's bay, saying its agent saw it.
        // Its own `turn_ended` is after the mid-turn mark and must not spend it.
        let m = marked(&Session { turn_ended: Some(NOW - 20 * MIN), ..ended.clone() });
        assert_eq!((m.status, m.agent_seen.as_ref(), m.status_since), (Status::Idle, Some(&mark), ended.status_since));
        assert_eq!(bay_of(std::slice::from_ref(&m), None).0, Bay::Idle);
        // A prompt sent after the mark: the turn answering it is Your turn.
        let prompted = Session { last_prompt_at: NOW - 20 * MIN, ..ended.clone() };
        assert_eq!((marked(&prompted).status, marked(&prompted).agent_seen), (Status::Unread, None));
        // A reply that asks you something is Needs you by then, and stays so.
        let mut asks = ended.clone();
        apply_insight(&mut asks, &insight(|i| i.asks_you = Some(0.9)));
        assert_eq!(marked(&asks).status, Status::Needs);
        // A call to allow, an error, work under way and a turn you'd seen show as they are.
        for st in [Status::Needs, Status::Error, Status::Working, Status::Stopped, Status::Idle] {
            let s = marked(&Session { status: st, ..ended.clone() });
            assert_eq!((s.status, s.agent_seen), (st, None));
        }
        let mut untouched = ended.clone();
        apply_agent_seen(&mut untouched, None);
        assert_eq!(untouched.status, Status::Unread);
        // A turn its harness ended isn't the reply its agent spoke for.
        let lost = Session { connection_lost: Some(ConnectionLost { at: NOW - 19 * MIN, ..Default::default() }), ..ended.clone() };
        assert_eq!(marked(&lost).status, Status::Unread);
        let cut = Session { cut_off: Some(NOW - 19 * MIN), ..ended.clone() };
        assert_eq!(marked(&cut).status, Status::Unread);
        // Another session's message or a background task's report taken in after the mark, or a
        // later turn a scheduled wakeup started and ended while Codealong was closed: its record
        // says something came in after it, though no prompt did.
        let came = Session { input_at: Some(NOW - 20 * MIN), ..ended.clone() };
        assert!(agent_seen_spent(&came, mark.at));
        assert_eq!((marked(&came).status, marked(&came).agent_seen), (Status::Unread, None));
        let before = Session { input_at: Some(NOW - 25 * MIN), ..ended.clone() };
        assert_eq!(marked(&before).status, Status::Idle, "what started the turn it was marked in");
        // Where its harness says no more than its prompts, a turn started after the mark is seen
        // as it runs, and the engine forgets the mark then.
        let woke = Session { status: Status::Working, status_since: Some(NOW - 10 * MIN), ..ended.clone() };
        assert!(agent_seen_spent(&woke, mark.at));
        let taking = Session { status: Status::Working, status_since: Some(NOW - 24 * MIN), ..ended.clone() };
        assert!(!agent_seen_spent(&taking, mark.at), "the turn it was marked in");
        // Quiet already has it idle: nothing more to say.
        let mut quiet = ended.clone();
        apply_quiet(&mut quiet, true);
        apply_agent_seen(&mut quiet, Some(&mark));
        assert_eq!((quiet.status, quiet.agent_seen), (Status::Idle, None));
        // Your own mark of unread comes after and brings it back, no longer saying its agent saw it.
        let mut brought = marked(&ended);
        apply_unread(&mut brought, Some(&UnreadMark { key: ended.key.clone(), at: NOW - 5 * MIN }), NOW - 30 * MIN);
        settle_agent_seen(&mut brought);
        assert_eq!((brought.status, brought.agent_seen), (Status::Unread, None));
        let mut kept = marked(&ended);
        settle_agent_seen(&mut kept);
        assert_eq!(kept.agent_seen, Some(mark.clone()));
    }

    #[test]
    fn a_session_marked_unread_is_your_turn_until_seen_or_prompted() {
        const MIN: i64 = 60_000;
        let a = acct("claude2");
        let seen = claude_session(&a, Some(&reg("idle", NOW - 20 * MIN)), Some(&tr()), NOW - 30 * MIN, NOW, &Quiet::default()).unwrap();
        let idle = Session { status: Status::Idle, ..seen };
        let mark = UnreadMark { key: idle.key.clone(), at: NOW - 5 * MIN };
        let marked = |s: &Session, seen_at: i64| {
            let mut s = s.clone();
            apply_unread(&mut s, Some(&mark), seen_at);
            (s.status, s.status_since)
        };
        // Its turn over and seen before the mark: Your turn again, from the mark.
        assert_eq!(marked(&idle, NOW - 10 * MIN), (Status::Unread, Some(mark.at)));
        let stopped = Session { status: Status::Stopped, live: false, ..idle.clone() };
        assert_eq!(marked(&stopped, NOW - 10 * MIN).0, Status::Unread);
        // Seen since, or prompted since, it's as it was.
        assert_eq!(marked(&idle, NOW - MIN).0, Status::Idle);
        let prompted = Session { last_prompt_at: NOW - MIN, ..idle.clone() };
        assert_eq!(marked(&prompted, NOW - 10 * MIN).0, Status::Idle);
        // Running or waiting on you, it shows that; archived, it stays as it is.
        let working = Session { status: Status::Working, ..idle.clone() };
        assert_eq!(marked(&working, NOW - 10 * MIN).0, Status::Working);
        let needs = Session { status: Status::Needs, ..idle.clone() };
        assert_eq!(marked(&needs, NOW - 10 * MIN).0, Status::Needs);
        let archived = Session { archived: true, ..idle.clone() };
        assert_eq!(marked(&archived, NOW - 10 * MIN).0, Status::Idle);
        let mut untouched = idle.clone();
        apply_unread(&mut untouched, None, 0);
        assert_eq!(untouched.status, Status::Idle);
    }

    #[test]
    fn a_side_conversations_answer_is_your_turn_until_seen_or_prompted() {
        const MIN: i64 = 60_000;
        let a = acct("claude2");
        let seen = claude_session(&a, Some(&reg("idle", NOW - 20 * MIN)), Some(&tr()), NOW - 30 * MIN, NOW, &Quiet::default()).unwrap();
        let idle = Session { status: Status::Idle, last_prompt_at: NOW - 40 * MIN, ..seen };
        let side = |id: &str, open: bool, answered_at: Option<i64>| crate::side::Glance { id: id.into(), question: "Why a queue?".into(), open, answered_at, ..Default::default() };
        let answered = NOW - 5 * MIN;
        let applied = |s: &Session, sides: &[crate::side::Glance], seen_at: i64| {
            let mut s = s.clone();
            apply_side_answer(&mut s, sides, seen_at);
            s
        };
        let one = [side("a", true, Some(answered))];

        // Its turn over and seen before the answer: Your turn, from the answer, saying what for.
        let s = applied(&idle, &one, NOW - 10 * MIN);
        assert_eq!((s.status, s.status_since, s.excerpt.as_deref()), (Status::Unread, Some(answered), Some("Answered on the side · Why a queue?")));
        assert_eq!(s.side_answer, Some(SideAnswer { id: "a".into(), open: true, at: answered }));
        let stopped = Session { status: Status::Stopped, live: false, ..idle.clone() };
        assert_eq!(applied(&stopped, &one, NOW - 10 * MIN).status, Status::Unread);

        // Seen since, or prompted since, it's as it was, and nothing's left to show.
        let s = applied(&idle, &one, NOW - MIN);
        assert_eq!((s.status, s.side_answer), (Status::Idle, None));
        let prompted = Session { last_prompt_at: NOW - MIN, ..idle.clone() };
        assert_eq!(applied(&prompted, &one, NOW - 10 * MIN).status, Status::Idle);

        // Running or waiting on you, it shows that, and has the answer for when you come to it.
        for status in [Status::Working, Status::Needs, Status::Error] {
            let s = applied(&Session { status, excerpt: Some("Reading".into()), ..idle.clone() }, &one, NOW - 10 * MIN);
            assert_eq!((s.status, s.excerpt.as_deref(), s.side_answer.is_some()), (status, Some("Reading"), true));
        }
        // A turn of its own that ended stays what it waits for, since when it did.
        let turn = Session { status: Status::Unread, status_since: Some(NOW - 20 * MIN), excerpt: Some("Done.".into()), ..idle.clone() };
        let s = applied(&turn, &one, NOW - 30 * MIN);
        assert_eq!((s.status_since, s.excerpt.as_deref(), s.side_answer.is_some()), (Some(NOW - 20 * MIN), Some("Done."), true));

        // Archived, it stays as it is.
        let s = applied(&Session { archived: true, ..idle.clone() }, &one, NOW - 10 * MIN);
        assert_eq!((s.status, s.side_answer), (Status::Idle, None));
        // What's kept from before answers have times, or one still answering, waits on nothing.
        let s = applied(&idle, &[side("old", false, None)], NOW - 10 * MIN);
        assert_eq!((s.status, s.side_answer), (Status::Idle, None));
        // Of several, the latest shows.
        let s = applied(&idle, &[side("first", false, Some(answered - MIN)), side("last", false, Some(answered)), side("seen", false, Some(NOW - 20 * MIN))], NOW - 10 * MIN);
        assert_eq!(s.side_answer, Some(SideAnswer { id: "last".into(), open: false, at: answered }));
    }

    #[test]
    fn a_side_conversation_says_it_answered_only_until_you_see_it() {
        const MIN: i64 = 60_000;
        let a = acct("claude2");
        let seen = claude_session(&a, Some(&reg("idle", NOW - 20 * MIN)), Some(&tr()), NOW - 30 * MIN, NOW, &Quiet::default()).unwrap();
        let idle = Session { status: Status::Idle, last_prompt_at: NOW - 40 * MIN, ..seen };
        let side = |id: &str, answered_at: Option<i64>| crate::side::Glance { id: id.into(), answered_at, ..Default::default() };
        let settled = |s: &Session, seen_at: i64| {
            let mut sides = [side("new", Some(NOW - 5 * MIN)), side("mid", Some(NOW - 8 * MIN)), side("old", Some(NOW - 20 * MIN)), side("answering", None)];
            settle_sides(s, &mut sides, seen_at);
            sides.iter().filter(|g| g.answered_at.is_some()).map(|g| g.id.clone()).collect::<Vec<_>>()
        };
        // Every one since you saw the session, not only the latest, which it waits on you for.
        assert_eq!(settled(&idle, NOW - 10 * MIN), ["new", "mid"]);
        // Seen since, prompted since or archived, none does.
        assert!(settled(&idle, NOW - MIN).is_empty());
        assert!(settled(&Session { last_prompt_at: NOW - MIN, ..idle.clone() }, NOW - 10 * MIN).is_empty());
        assert!(settled(&Session { archived: true, ..idle }, NOW - 10 * MIN).is_empty());
    }

    #[test]
    fn a_session_set_aside_waits_on_its_side_conversation_then_needs_you_again() {
        const MIN: i64 = 60_000;
        let a = acct("claude2");
        let base = claude_session(&a, Some(&reg("waiting", NOW - 20 * MIN)), Some(&tr()), NOW - 30 * MIN, NOW, &Quiet::default()).unwrap();
        let asked = NOW - 20 * MIN;
        let needs = Session { status: Status::Needs, need: Some(Need::Question), status_since: Some(asked), last_prompt_at: NOW - 40 * MIN, excerpt: Some("Restore test?".into()), ..base };
        let side = |running: bool, answered_at: Option<i64>| crate::side::Glance { id: "a".into(), question: "Are we restoring for real?".into(), running, open: true, answered_at, ..Default::default() };
        let set = NOW - 5 * MIN;
        let applied = |s: &Session, at: Option<i64>, sides: &[crate::side::Glance]| {
            let mut s = s.clone();
            apply_aside(&mut s, at, sides);
            s
        };

        // Set aside while its side conversation answers: still needing you underneath, but set
        // aside since then, saying what it asked on the side, and out of the lane's wait.
        let s = applied(&needs, Some(set), &[side(true, None)]);
        assert_eq!((s.status, s.aside, s.excerpt.as_deref()), (Status::Needs, Some(set), Some("Asking on the side · Are we restoring for real?")));
        assert!(s.held_back());
        assert_eq!(lane_waiting_since(std::slice::from_ref(&s)), None);
        assert!(raise_refused(&s, &[], true).is_some());

        // Once it has answered, or nothing answers any more, or you closed it as it answered, it
        // needs you again as it did.
        let closed = crate::side::Glance { open: false, ..side(true, None) };
        for sides in [vec![side(false, Some(NOW - MIN))], vec![side(false, None)], vec![], vec![side(true, Some(NOW - MIN))], vec![closed]] {
            let s = applied(&needs, Some(set), &sides);
            assert_eq!((s.status, s.aside, s.excerpt.as_deref()), (Status::Needs, None, Some("Restore test?")), "{sides:?}");
        }
        // An answer from before it was set aside doesn't end it.
        assert_eq!(applied(&needs, Some(set), &[side(true, Some(set - MIN))]).aside, Some(set));

        // Only the need it was set aside from, and only until something's sent it.
        let later = Session { status_since: Some(set + MIN), ..needs.clone() };
        assert_eq!(applied(&later, Some(set), &[side(true, None)]).aside, None);
        let prompted = Session { last_prompt_at: set + MIN, ..needs.clone() };
        assert_eq!(applied(&prompted, Some(set), &[side(true, None)]).aside, None);
        // Not needing you, or archived, there's nothing to set aside; nor without a mark.
        for status in [Status::Working, Status::Unread, Status::Idle, Status::Error] {
            assert_eq!(applied(&Session { status, ..needs.clone() }, Some(set), &[side(true, None)]).aside, None, "{status:?}");
        }
        assert_eq!(applied(&Session { archived: true, ..needs.clone() }, Some(set), &[side(true, None)]).aside, None);
        assert_eq!(applied(&needs, None, &[side(true, None)]).aside, None);
    }

    #[test]
    fn a_quiet_command_that_isnt_waiting_for_typing_is_working() {
        let a = acct("claude2");
        let mut t = tr();
        t.last_ts = NOW - 3 * DAY_MS;
        let quiet = Quiet { subagent_at: None, running: Some("cargo build --release"), ..Default::default() };
        let mut s = claude_session(&a, Some(&reg("busy", NOW - 3 * DAY_MS)), Some(&t), 0, NOW, &quiet).unwrap();
        let mut login = s.clone();
        apply_insight(&mut login, &insight(|i| i.waits_for_input = Some(0.8)));
        assert_eq!(login.status, Status::Needs);
        apply_insight(&mut s, &insight(|i| i.waits_for_input = Some(0.1)));
        assert_eq!((s.status, s.stalled_since), (Status::Working, None));
        assert!(s.excerpt.as_deref().unwrap().starts_with("Running `cargo build --release` for {for:"));
    }

    #[test]
    fn a_background_command_polls_runs_or_is_stuck() {
        let a = acct("claude2");
        let quiet = Quiet { subagent_at: None, running: Some("while true; do sleep 60; gh pr view 1054; done"), ..Default::default() };
        let mut s = claude_session(&a, Some(&reg("shell", NOW - DAY_MS)), Some(&tr()), 0, NOW, &quiet).unwrap();
        s.reply_tail = Some("I'll keep checking. Waiting for the reviewer to approve #1054.".into());
        let mut poll = s.clone();
        apply_insight(&mut poll, &insight(|i| (i.background, i.background_p) = (Some("polling".into()), Some(0.9))));
        assert_eq!((poll.status, poll.excerpt.as_deref()), (Status::Working, Some("Polling in the background · Waiting for the reviewer to approve #1054.")));
        let mut job = s.clone();
        apply_insight(&mut job, &insight(|i| (i.background, i.background_p) = (Some("job".into()), Some(0.9))));
        assert!(job.excerpt.as_deref().unwrap().starts_with("Running in the background · `while true"));
        let mut maybe = s.clone();
        apply_insight(&mut maybe, &insight(|i| (i.background, i.background_p) = (Some("stalled".into()), Some(0.5))));
        assert_eq!(maybe.status, Status::Working);
        apply_insight(&mut s, &insight(|i| (i.background, i.background_p) = (Some("stalled".into()), Some(0.8))));
        assert_eq!(s.status, Status::Needs);
        assert!(s.stalled_since.is_some());
        assert_eq!(session_headline(&s).0, "`claude2` is stuck · Portal daily log + photo sync");
        // It needs you, but its turn is over: what you send it is a prompt, not an answer.
        assert!(!crate::send::waits_on_you(&s));
    }

    #[test]
    fn jev_takes_a_server_out_of_working() {
        let a = acct("claude2");
        let quiet = Quiet { subagent_at: None, running: Some("npm run dev"), ..Default::default() };
        let s = claude_session(&a, Some(&reg("shell", NOW - 60_000)), Some(&tr()), 0, NOW, &quiet).unwrap();
        assert_eq!(s.status, Status::Working);
        let mut server = s.clone();
        apply_insight(&mut server, &insight(|i| (i.background, i.background_p) = (Some("server".into()), Some(0.9))));
        assert_eq!((server.status, server.excerpt.as_deref()), (Status::Idle, Some("Left running · `npm run dev`")));
        let mut unsure = s.clone();
        apply_insight(&mut unsure, &insight(|i| (i.background, i.background_p) = (Some("server".into()), Some(0.5))));
        assert_eq!(unsure.status, Status::Working);
    }

    #[test]
    fn a_server_read_leaves_working_a_session_that_waits_on_more() {
        const MIN: i64 = 60_000;
        let a = acct("claude2");
        let watch = "tail -n +1 -f ~/vm/test.log | grep --line-buffered -E \"^error|test result\"";
        let task = |id: &str, command: &str, monitor: bool, started_at: i64| BackgroundTask { id: id.into(), command: command.into(), monitor, started_at, ..Default::default() };
        let read = |s: &Session| {
            let mut s = s.clone();
            apply_insight(&mut s, &insight(|i| (i.background, i.background_p) = (Some("server".into()), Some(0.97))));
            (s.status, s.excerpt)
        };
        let quiet = Quiet { running: Some(watch), ..Default::default() };
        let s = claude_session(&a, Some(&reg("shell", NOW - 60_000)), Some(&tr()), 0, NOW, &quiet).unwrap();
        // The process table's oldest shell is a Monitor's `tail -f`, which Jev reads as a server,
        // while the relaunch it started after runs on: it waits on the relaunch (2026-11-14).
        let relaunch = "scripts/relaunch.sh 2>&1 | tail -5";
        let both = Session { tasks: vec![task("b1", watch, true, NOW - 25 * MIN), task("b2", relaunch, false, NOW - MIN)], ..s.clone() };
        assert_eq!(read(&both), (Status::Working, Some("Waiting on `scripts/relaunch.sh 2>&1 | tail -5`".into())));
        // A Monitor alone wakes it with each line, so it waits on that.
        let alone = Session { tasks: vec![task("b1", watch, true, NOW - 25 * MIN)], ..s.clone() };
        assert_eq!(read(&alone).0, Status::Working);
        // A dev server beside a build: the build. One that ended doesn't count, nor does an
        // empty list, as before.
        let server = Session { background: Some("npm run dev".into()), ..s.clone() };
        let build = task("b4", "", false, NOW - MIN);
        let beside = Session { tasks: vec![task("b3", "npm run dev", false, NOW - 9 * MIN), BackgroundTask { about: "Build the app".into(), ..build.clone() }], ..server.clone() };
        assert_eq!(read(&beside), (Status::Working, Some("Waiting on `Build the app`".into())));
        let unnamed = Session { tasks: vec![task("b3", "npm run dev", false, NOW - 9 * MIN), build.clone()], ..server.clone() };
        assert_eq!(read(&unnamed).1.as_deref(), Some("Waiting on a command in the background"));
        let ended = Session { tasks: vec![task("b3", "npm run dev", false, NOW - 9 * MIN), BackgroundTask { ended_at: Some(NOW - MIN), status: Some("completed".into()), ..build }], ..server.clone() };
        for left in [ended, server] {
            assert_eq!(read(&left), (Status::Idle, Some("Left running · `npm run dev`".into())));
        }
        // Where the list has lost the server, what it still names runs beside it.
        let lost = Session { tasks: vec![task("b5", "cargo build", false, NOW - MIN)], background: Some("npm run dev".into()), ..s.clone() };
        assert_eq!(read(&lost), (Status::Working, Some("Waiting on `cargo build`".into())));
        // The same command twice is the one Jev read.
        let twice = Session { tasks: vec![task("b3", "npm run dev", false, NOW - 9 * MIN), task("b6", " npm run dev", false, NOW - MIN)], background: Some("npm run dev".into()), ..s.clone() };
        assert_eq!(read(&twice).0, Status::Idle);
        // Its processes already sat still long enough to be left running: so it stays.
        let still = Session { status: Status::Idle, excerpt: Some("Left running · `npm run dev`".into()), ..beside };
        assert_eq!(read(&still), (Status::Idle, Some("Left running · `npm run dev`".into())));
    }

    #[test]
    fn a_finished_reply_takes_a_leftover_poll_out_of_working() {
        let a = acct("claude2");
        let poll = "until grep -q \"^exit\" /tmp/bu6c3bu2h.output; do sleep 5; done";
        let quiet = Quiet { running: Some(poll), ..Default::default() };
        let base = claude_session(&a, Some(&reg("shell", NOW - 60_000)), Some(&tr()), 0, NOW, &quiet).unwrap();
        let done_poll = insight(|i| {
            i.background = Some("polling".into());
            i.background_p = Some(1.0);
            i.ending = Some("report".into());
            i.finished = Some(0.95);
        });
        // Finished reply + polling shell → left running (Idle when seen, Unread when unseen).
        let mut seen = base.clone();
        apply_insight(&mut seen, &done_poll);
        settle_background_insight(&mut seen, &done_poll, NOW, NOW);
        assert_eq!((seen.status, seen.excerpt.as_deref()), (Status::Idle, Some("Left running · `until grep -q \"^exit\" /tmp/bu6c3bu2h.output; do sleep 5; done`")));
        let mut unseen = base.clone();
        apply_insight(&mut unseen, &done_poll);
        settle_background_insight(&mut unseen, &done_poll, 0, NOW);
        assert_eq!(unseen.status, Status::Unread);
        // A landed status line also marks a non-waiting poll as left running.
        let landed_poll = insight(|i| {
            i.background = Some("polling".into());
            i.background_p = Some(1.0);
            i.ending = Some("report".into());
            i.landing = Some("landed".into());
        });
        let mut landed = base.clone();
        apply_insight(&mut landed, &landed_poll);
        assert_eq!(landed.status, Status::Idle);
        // A reply whose ending is `waiting` stays Working even if `finished` is high.
        let still_waiting = insight(|i| {
            i.background = Some("polling".into());
            i.background_p = Some(1.0);
            i.ending = Some("waiting".into());
            i.finished = Some(0.9);
        });
        let mut waiting = base.clone();
        apply_insight(&mut waiting, &still_waiting);
        assert_eq!(waiting.status, Status::Working);
        // An uncertain polling guess stays Working rather than risking a running job.
        let unsure_poll = insight(|i| {
            i.background = Some("polling".into());
            i.background_p = Some(0.5);
            i.ending = Some("report".into());
            i.finished = Some(0.95);
        });
        let mut unsure = base.clone();
        apply_insight(&mut unsure, &unsure_poll);
        assert_eq!(unsure.status, Status::Working);
        // An active Monitor beside the poll still keeps it Working.
        let mut monitored = Session { tasks: vec![BackgroundTask { id: "b1".into(), command: poll.into(), monitor: true, started_at: NOW - 60_000, ..Default::default() }], ..base };
        apply_insight(&mut monitored, &done_poll);
        assert_eq!(monitored.status, Status::Working);
    }

    #[test]
    fn a_background_shell_whose_reply_asks_you_needs_you_until_seen() {
        let a = acct("claude2");
        let quiet = Quiet { running: Some("cargo test"), ..Default::default() };
        let mut s = claude_session(&a, Some(&reg("shell", NOW - 60_000)), Some(&tr()), 0, NOW, &quiet).unwrap();
        s.reply_tail = Some("Tests are running in the background. Should I also drop the old flag?".into());
        let asks = insight(|i| {
            i.background = Some("job".into());
            i.background_p = Some(0.95);
            i.asks_you = Some(0.92);
            i.ending = Some("question".into());
        });
        let mut unseen = s.clone();
        apply_insight(&mut unseen, &asks);
        settle_background_insight(&mut unseen, &asks, NOW - 120_000, NOW);
        assert_eq!((unseen.status, unseen.asks, unseen.excerpt.as_deref()), (Status::Needs, true, Some("Asks you · Should I also drop the old flag?")));
        let mut seen = s.clone();
        apply_insight(&mut seen, &asks);
        settle_background_insight(&mut seen, &asks, NOW, NOW);
        assert_eq!(seen.status, Status::Working);
        // Same when the background command is a server left running.
        let server_asks = insight(|i| {
            i.background = Some("server".into());
            i.background_p = Some(0.95);
            i.asks_you = Some(0.9);
            i.ending = Some("question".into());
        });
        let mut server = s;
        apply_insight(&mut server, &server_asks);
        settle_background_insight(&mut server, &server_asks, 0, NOW);
        assert_eq!((server.status, server.asks), (Status::Needs, true));
    }

    #[test]
    fn a_long_quiet_polling_shell_becomes_stuck() {
        let a = acct("claude2");
        let poll = "until [ \"$(grep -c '^== ' runner.log)\" -ge 5 ]; do sleep 5; done";
        let quiet = Quiet { running: Some(poll), ..Default::default() };
        let make = |age: i64| {
            let at = NOW - age;
            let t = TranscriptInfo { last_ts: at, ended_at: Some(at), ..tr() };
            let r = RegistryEntry { started_at: Some(at - 60_000), ..reg("shell", at) };
            claude_session(&a, Some(&r), Some(&t), 0, NOW, &quiet).unwrap()
        };
        let polling = insight(|i| {
            i.background = Some("polling".into());
            i.background_p = Some(0.98);
            i.ending = Some("waiting".into());
            i.finished = Some(0.05);
        });
        // Under the stale threshold: stays Working.
        let mut fresh = make(BACKGROUND_POLL_STALE_MS - 60_000);
        apply_insight(&mut fresh, &polling);
        settle_background_insight(&mut fresh, &polling, NOW, NOW);
        assert_eq!((fresh.status, fresh.stalled_since), (Status::Working, None));
        // Past the threshold: marked stuck so it leaves Working and surfaces to you.
        let mut stale = make(BACKGROUND_POLL_STALE_MS + 60_000);
        apply_insight(&mut stale, &polling);
        settle_background_insight(&mut stale, &polling, NOW, NOW);
        assert_eq!(stale.status, Status::Needs);
        assert_eq!(stale.stalled_since, Some(NOW - BACKGROUND_POLL_STALE_MS - 60_000));
        assert!(stale.excerpt.as_deref().unwrap().starts_with("Stuck polling `until"), "{:?}", stale.excerpt);
        // A long-running build/job is not timed out by the polling cap.
        let job = insight(|i| (i.background, i.background_p) = (Some("job".into()), Some(0.98)));
        let mut long_job = make(BACKGROUND_POLL_STALE_MS + 60_000);
        apply_insight(&mut long_job, &job);
        settle_background_insight(&mut long_job, &job, NOW, NOW);
        assert_eq!(long_job.status, Status::Working);
        // An explicit agent tag saying it's still legitimately polling is respected.
        let tagged = insight(|i| {
            i.background = Some("polling".into());
            i.background_p = Some(1.0);
            i.by = Some("claude:claude2:orch".into());
        });
        let mut kept = make(BACKGROUND_POLL_STALE_MS + 60_000);
        apply_insight(&mut kept, &tagged);
        settle_background_insight(&mut kept, &tagged, NOW, NOW);
        assert_eq!(kept.status, Status::Working);
    }

    /// A turn that's gone two hours with nothing new is stuck, in any harness and where Codealong
    /// runs it itself: an Antigravity session waiting on a process that never exited read as
    /// working for a day (2026-12-15).
    #[test]
    fn a_turn_quiet_for_two_hours_is_stuck_in_any_harness() {
        for (harness, hosted) in [(Harness::Antigravity, true), (Harness::Antigravity, false), (Harness::Codex, true), (Harness::Cursor, false), (Harness::Opencode, false), (Harness::Claude, true)] {
            let turn = |quiet: i64| Session { hosted, live: true, status: Status::Working, status_since: Some(NOW - quiet - 60_000), last_activity: NOW - quiet, excerpt: Some("`npm run start`".into()), ..Session::new(harness, "kestrel", "s1") };
            let laid = |s: Session, now: i64| {
                let mut s = s;
                apply_stalled_turn(&mut s, now);
                s
            };
            let building = laid(turn(TURN_STALL_MS - 1), NOW);
            assert_eq!((building.status, building.stalled_since, building.excerpt.as_deref()), (Status::Working, None, Some("`npm run start`")), "{harness:?}");
            let stuck = laid(turn(TURN_STALL_MS - 1), NOW + 1);
            assert_eq!((stuck.status, stuck.stalled_since, stuck.need()), (Status::Needs, Some(NOW - TURN_STALL_MS + 1), Some(Need::Stuck)), "{harness:?}");
            assert_eq!(stuck.excerpt, Some(format!("No activity for {{for:{}}}", NOW - TURN_STALL_MS + 1)));
            assert!(crate::harness::turn_running(&stuck), "its turn can still be stopped");
            // Its turn began later than anything its record has: it's been quiet since then.
            let begun = Session { status_since: Some(NOW - 60_000), ..turn(3 * TURN_STALL_MS) };
            assert_eq!(laid(begun, NOW).status, Status::Working, "{harness:?}");
            // Something new came of it: working again.
            assert_eq!(laid(Session { last_activity: NOW, ..turn(TURN_STALL_MS) }, NOW).status, Status::Working, "{harness:?}");
        }
    }

    /// A wait that's already explained isn't a stuck turn, however long it's quiet.
    #[test]
    fn a_quiet_session_whose_wait_is_known_isnt_stuck() {
        let quiet = Session { live: true, status: Status::Working, status_since: Some(NOW - 5 * TURN_STALL_MS), last_activity: NOW - 4 * TURN_STALL_MS, ..Session::new(Harness::Codex, "kestrel", "s1") };
        let read = |set: &dyn Fn(&mut SessionInsight)| Some(insight(|i| set(i)));
        let after = |s: Session| {
            let mut s = s;
            apply_stalled_turn(&mut s, NOW);
            (s.status, s.stalled_since)
        };
        assert_eq!(after(quiet.clone()), (Status::Needs, Some(NOW - 4 * TURN_STALL_MS)));
        let running = RunningIn { terminal: "Ghostty".into(), command: "npm run deploy".into(), yours: false };
        for (why, s) in [
            ("waits on a command it left running, a Monitor among them", Session { background: Some("gh pr checks 12 --watch".into()), ..quiet.clone() }),
            ("its turn is held for the agents it started", Session { hosted: true, agents: vec!["Review the parser".into()], ..quiet.clone() }),
            ("waits on a command you allowed in your terminal", Session { running: Some(running), ..quiet.clone() }),
            ("a subagent of its wrote lately, or it rests until later", Session { alive_at: Some(NOW - TURN_STALL_MS + 1), ..quiet.clone() }),
            ("Jev read its command as one that waits on nobody", Session { insight: read(&|i| i.waits_for_input = Some(0.1)), ..quiet.clone() }),
            ("an agent tagged it as polling", Session { insight: read(&|i| (i.background, i.by) = (Some("polling".into()), Some("codex:kestrel:boss".into()))), ..quiet.clone() }),
        ] {
            assert_eq!(after(s), (Status::Working, None), "{why}");
        }
        // A turn that's over isn't one to be stuck in, and what waits on you says why already.
        for status in [Status::Idle, Status::Unread, Status::Error, Status::Stopped, Status::Needs] {
            assert_eq!(after(Session { status, ..quiet.clone() }), (status, None));
        }
        // A read that explains nothing about the quiet changes nothing.
        assert_eq!(after(Session { insight: read(&|i| i.waits_for_input = Some(0.9)), ..quiet.clone() }).0, Status::Needs);
        assert_eq!(after(Session { insight: read(&|i| (i.background, i.by) = (Some("server".into()), Some("codex:kestrel:boss".into()))), ..quiet }).0, Status::Needs);
    }

    #[test]
    fn a_helper_is_out_of_its_worktrees_status_until_it_needs_you() {
        const MIN: i64 = 60_000;
        let apps = AppNames::default();
        let seeds = vec![seed("/r/codealong", "main")];
        let (git, prs, visitors) = (HashMap::new(), HashMap::new(), HashMap::new());
        let order = vec!["Spruce".to_string()];
        let a = acct("claude");
        let session = |id: &str, status: &str, seen_at: i64| {
            let mut s = claude_session(&a, Some(&reg(status, NOW - 20 * MIN)), Some(&tr()), seen_at, NOW, &Quiet::default()).unwrap();
            (s.id, s.key, s.cwd) = (id.into(), Session::key_for(Harness::Claude, "claude", id), "/r/codealong".into());
            s
        };
        // You've seen what the session that started it last said.
        let boss = session("boss", "idle", NOW);
        assert_eq!(boss.status, Status::Idle);
        let helper = |status: &str| {
            let mut s = session("rev", status, 0);
            s.helper = helper_of(Some((&boss.key, false)), |k| k == boss.key, None);
            apply_helper(&mut s);
            s
        };
        let board = |h: Session| compose(Inputs { now: NOW, apps: &apps, seeds: &seeds, sessions: vec![h, boss.clone()], visitors: &visitors, git: &git, prs: &prs, requested: &HashMap::new(), made: &HashMap::new(), project_order: &order, notices: vec![], loading: false, github_at: None, pinned: &[], github_login: None, pr_links: &PrLinks::default(), previews: &Previews::default(), reusable: &HashMap::new(), review_snoozes: &[], session_settings: &Default::default(), auto_reviews: (&Default::default(), &Default::default(), &Default::default()), machines: &Default::default(), at_merged: &HashSet::new(), working_elsewhere: &BTreeSet::new(), repo_names: &HashMap::new() });
        // Working, it's its agent's work: the worktree stands as its own sessions do, and the mark
        // doesn't spin for it. It's listed after them.
        let working = board(helper("busy"));
        let lane = &working.lanes[0];
        assert_eq!((lane.bay, lane.sessions.iter().map(|s| s.id.as_str()).collect::<Vec<_>>()), (Bay::Idle, vec!["boss", "rev"]));
        assert_eq!(working.logo_status, LogoStatus::Idle);
        // A turn it ended is its agent's to read, not Your turn.
        let ended = helper("idle");
        assert_eq!(ended.status, Status::Idle);
        assert_eq!(board(ended).lanes[0].bay, Bay::Idle);
        // Waiting on you to allow something, it's in Needs you like any session, saying so.
        let waiting = board(helper("waiting"));
        assert_eq!((waiting.lanes[0].bay, waiting.lanes[0].sessions[0].id.as_str()), (Bay::Needs, "rev"));
        assert_eq!(waiting.logo_status, LogoStatus::Needs);
    }

    #[test]
    fn a_helper_helps_a_session_still_on_the_board_or_a_pr() {
        let here = |k: &str| k == "claude:claude:boss";
        assert_eq!(helper_of(Some(("claude:claude:boss", true)), here, None), Some(Helper { parent: Some("claude:claude:boss".into()), pr: None, report: true, yours: false }));
        // The session that started it is gone: it's yours again.
        assert_eq!(helper_of(Some(("claude:claude:gone", true)), here, None), None);
        assert_eq!(helper_of(None, here, Some("o/r#7")), Some(Helper { parent: None, pr: Some("o/r#7".into()), report: false, yours: false }));
        assert_eq!(helper_of(None, here, None), None);
        // A helper's ended turn is idle; anyone else's, and its other statuses, are as they were.
        let ended = Session { status: Status::Unread, ..Session::new(Harness::Claude, "claude", "rev") };
        let mut theirs = ended.clone();
        apply_helper(&mut theirs);
        assert_eq!(theirs.status, Status::Unread);
        for (st, want) in [(Status::Unread, Status::Idle), (Status::Needs, Status::Needs), (Status::Error, Status::Error), (Status::Working, Status::Working)] {
            let mut h = Session { status: st, helper: helper_of(None, here, Some("o/r#7")), ..ended.clone() };
            apply_helper(&mut h);
            assert_eq!((h.status, h.helping()), (want, !matches!(want, Status::Needs | Status::Error)));
        }
        // One you're talking to wrote its turn for you: it waits on you as yours do, still the
        // PR's review.
        let mut talked = Session { helper: Some(Helper { pr: Some("o/r#7".into()), yours: true, ..Default::default() }), ..ended.clone() };
        apply_helper(&mut talked);
        assert_eq!(talked.status, Status::Unread);
        assert!(!talked.helping() && !talked.unattended() && !talked.helps_an_agent() && talked.helper.is_some());
    }

    /// A review cut off partway whose round made way for new commits sat in Needs you as Cut off
    /// until its next round came, with nothing for you to do there (2026-11-19): while that round
    /// is to come in it, it's idle, still saying it was cut off. Any other error, one you're
    /// talking to and one whose round isn't to come still wait on you.
    #[test]
    fn a_review_cut_off_waits_on_its_next_round_not_on_you() {
        let review = Session { status: Status::Error, live: false, cut_off: Some(NOW), helper: helper_of(None, |_| false, Some("o/r#7")), ..Session::new(Harness::Codex, "codex", "rev") };
        let applied = |s: &Session, to_come: bool| {
            let mut s = s.clone();
            apply_round_to_come(&mut s, to_come);
            s
        };
        let waits = applied(&review, true);
        assert_eq!((waits.status, waits.cut_off), (Status::Idle, Some(NOW)));
        assert!(waits.helping() && waits.unattended());
        assert_eq!(applied(&review, false).status, Status::Error, "no round to come");
        assert_eq!(applied(&Session { cut_off: None, ..review.clone() }, true).status, Status::Error, "another error");
        let talked = Session { helper: Some(Helper { pr: Some("o/r#7".into()), yours: true, ..Default::default() }), ..review.clone() };
        assert_eq!(applied(&talked, true).status, Status::Error, "yours");
        assert_eq!(applied(&Session { status: Status::Needs, ..review.clone() }, true).status, Status::Needs, "a call to allow");
    }

    /// A background job's agent tried effort levels on test chats in tmux, in its own folder, and
    /// each one's ended turn waited on you under the job's name (2026-10-14).
    #[test]
    fn a_session_in_another_sessions_scratch_folder_is_its_helper() {
        const JOB: &str = "/Users/me/.claude/jobs/54a9a7a0";
        let at = |id: &str, cwd: &str| Session { cwd: cwd.into(), status: Status::Unread, ..Session::new(Harness::Claude, "claude", id) };
        let owner_of = |p: &Path| p.starts_with(JOB).then(|| (Harness::Claude, "54a9a7a0-b633".to_string()));
        let mut sessions = vec![
            at("54a9a7a0-b633", "/r/codealong"),
            at("test-chat", &format!("{JOB}/tmp/efftest")),
            // Started there with `codealong start --helper`, it keeps what that said.
            Session { helper: Some(Helper { parent: Some("claude:claude:other".into()), pr: None, report: true, yours: false }), ..at("asked", JOB) },
            Session { headless: true, ..at("run", JOB) },
            at("mine", JOB),
            at("elsewhere", "/r/codealong"),
            // A fork you made of one there, and one its agent started for you without --helper.
            Session { origin: Some(SessionOrigin { key: "claude:claude:mine".into(), how: OriginHow::Fork }), ..at("fork", JOB) },
            Session { origin: Some(SessionOrigin { key: "claude:claude:54a9a7a0-b633".into(), how: OriginHow::Started }), ..at("yours", JOB) },
        ];
        scratch_helpers(&mut sessions, owner_of, |k| k == "claude:claude:mine");
        let boss = "claude:claude:54a9a7a0-b633";
        let helps = |id: &str| sessions.iter().find(|s| s.id == id).and_then(|s| s.helper.as_ref()).map(|h| (h.parent.clone().unwrap_or_default(), h.report));
        assert_eq!(helps("test-chat"), Some((boss.to_string(), false)));
        assert_eq!(sessions[1].origin, Some(SessionOrigin { key: boss.into(), how: OriginHow::Started }));
        assert_eq!(helps("asked"), Some(("claude:claude:other".to_string(), true)));
        assert_eq!((helps("run"), helps("mine"), helps("elsewhere"), helps("54a9a7a0-b633")), (None, None, None, None));
        assert_eq!((helps("fork"), helps("yours")), (None, None));
        // Its ended turn is its agent's to read.
        apply_helper(&mut sessions[1]);
        assert_eq!(sessions[1].status, Status::Idle);
        // A session whose own folder it isn't on the board makes no helper.
        let mut alone = vec![at("test-chat", &format!("{JOB}/tmp/efftest"))];
        scratch_helpers(&mut alone, owner_of, |_| false);
        assert_eq!(alone[0].helper, None);
        // When the scratch owner moved to another session, its scratch helper follows the move.
        let mut moved = vec![
            Session { moved_to: Some("claude:claude2:copy".into()), ..at("54a9a7a0-b633", "/r/codealong") },
            Session::new(Harness::Claude, "claude2", "copy"),
            at("test-chat", &format!("{JOB}/tmp/efftest")),
        ];
        scratch_helpers(&mut moved, owner_of, |_| false);
        assert_eq!(moved[2].helper.as_ref().and_then(|h| h.parent.as_deref()), Some("claude:claude2:copy"));
    }

    #[test]
    fn a_print_run_is_headless_and_never_waits_on_you_for_its_end() {
        let a = acct("claude2");
        let at = |entrypoint: &str| TranscriptInfo { entrypoint: Some(entrypoint.into()), ..tr() };
        let headless = |r: Option<&RegistryEntry>, t: &TranscriptInfo| claude_session(&a, r, Some(t), 0, NOW, &Quiet::default()).unwrap().headless;
        // `claude -p`'s, running or done; not a terminal's, the app's or the Agent SDK's.
        assert!(headless(None, &at("sdk-cli")));
        assert!(headless(Some(&RegistryEntry { entrypoint: Some("sdk-cli".into()), ..reg("busy", NOW) }), &tr()));
        for e in ["cli", "claude-desktop", "sdk-ts"] {
            assert!(!headless(None, &at(e)), "{e}");
        }
        // Resumed in a terminal, it's that while it runs there.
        assert!(!headless(Some(&RegistryEntry { entrypoint: Some("cli".into()), ..reg("idle", NOW) }), &at("sdk-cli")));
        // Its ended turn is idle, an error too; one waiting on a call to allow still needs you.
        for (st, want) in [(Status::Unread, Status::Idle), (Status::Error, Status::Idle), (Status::Needs, Status::Needs), (Status::Working, Status::Working)] {
            let mut s = Session { status: st, headless: true, ..Session::new(Harness::Claude, "claude", "p") };
            apply_headless(&mut s);
            assert_eq!(s.status, want);
        }
        let mut yours = Session { status: Status::Error, ..Session::new(Harness::Claude, "claude", "y") };
        apply_headless(&mut yours);
        assert_eq!(yours.status, Status::Error);
        // Out of what waits on you while it doesn't need you, as a helper is.
        let run = |status| Session { status, headless: true, ..Session::new(Harness::Claude, "claude", "p") };
        assert!(run(Status::Working).unattended() && run(Status::Idle).unattended());
        assert!(!run(Status::Needs).unattended());
        assert!(!Session { status: Status::Working, ..Session::new(Harness::Claude, "claude", "y") }.unattended());
    }

    #[test]
    fn a_headless_run_was_started_by_the_nearest_session_above_its_process() {
        // An eval's judge: claude -p (40) under python (30), under the shell the agent's Bash
        // tool opened (20), under the agent's claude (10), under a background job's host (5).
        let parents = HashMap::from([(40, 30), (30, 20), (20, 10), (10, 5), (5, 1), (77, 1), (90, 91), (91, 90)]);
        let parent = |p: u32| parents.get(&p).copied();
        let by_pid = HashMap::from([(10, "claude:claude2:agent"), (5, "claude:claude2:host")]);
        assert_eq!(started_by(40, parent, &by_pid), Some("claude:claude2:agent"));
        // Run from a script in a terminal of yours, it meets no session's process on the way up.
        assert_eq!(started_by(77, parent, &by_pid), None);
        // Nor once a process on the way is gone, nor round a loop.
        assert_eq!(started_by(41, parent, &by_pid), None);
        assert_eq!(started_by(90, parent, &by_pid), None);
    }

    #[test]
    fn a_headless_run_no_session_is_above_is_the_one_its_environment_names() {
        // The judge's claude -p (40) under a driver the agent started on its own (30), left to
        // launchd; a run beside the agent (50); one from a terminal of yours (77); one whose
        // session isn't on the board (88).
        let parents = HashMap::from([(40, 30), (30, 1), (50, 10), (10, 1), (77, 1), (88, 1)]);
        let under = |p: u32| match p {
            40 | 50 => vec![(Harness::Claude, "agent".to_string())],
            88 => vec![(Harness::Claude, "gone".to_string())],
            _ => vec![],
        };
        let by_pid = HashMap::from([(10, "claude:claude2:beside")]);
        let by_id = HashMap::from([((Harness::Claude, "agent"), "claude:claude2:agent")]);
        let found = |pid| run_started_by(pid, |p: u32| parents.get(&p).copied(), under, &by_pid, &by_id);
        assert_eq!(found(40), Some("claude:claude2:agent"));
        // The session above it is the one that ran it, whatever its environment says.
        assert_eq!(found(50), Some("claude:claude2:beside"));
        assert_eq!(found(77), None);
        assert_eq!(found(88), None);
        // An ID is another harness's session's only under that harness.
        let codex = HashMap::from([((Harness::Codex, "agent"), "codex:codex:agent")]);
        assert_eq!(run_started_by(40, |p: u32| parents.get(&p).copied(), under, &by_pid, &codex), None);
        // A run from a Codex thread's command names the thread and the Claude Code session that
        // started Codex: the one on the board is the run's.
        let both = |_: u32| vec![(Harness::Claude, "gone".to_string()), (Harness::Codex, "agent".to_string())];
        assert_eq!(run_started_by(40, |p: u32| parents.get(&p).copied(), both, &by_pid, &codex), Some("codex:codex:agent"));
    }

    #[test]
    #[cfg_attr(windows, ignore = "Git Bash starts a background job by fork and exec, whose Windows parent is gone by then, so nothing climbs to its shell")]
    fn a_real_process_climbs_to_the_one_that_started_its_shell() {
        // This test as the session, a shell its command opened, and a run the shell started.
        let mut shell = std::process::Command::new(crate::procs::posix_tool("sh")).args(["-c", &format!("sleep 5 & echo {}; wait", crate::procs::LAST_PID)]).stdout(std::process::Stdio::piped()).spawn().unwrap();
        let mut line = String::new();
        std::io::BufRead::read_line(&mut std::io::BufReader::new(shell.stdout.take().unwrap()), &mut line).unwrap();
        let run: u32 = line.trim().parse().unwrap();
        let by_pid = HashMap::from([(std::process::id(), "claude:claude:me")]);
        // Windows' list of processes is a snapshot up to a quarter of a second old.
        let until = std::time::Instant::now() + std::time::Duration::from_secs(2);
        let mut found = started_by(run, crate::procs::parent_pid, &by_pid);
        while found.is_none() && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(20));
            found = started_by(run, crate::procs::parent_pid, &by_pid);
        }
        let _ = crate::os::procs::signal(run, crate::os::procs::Signal::Terminate);
        let _ = shell.wait();
        assert_eq!(found, Some("claude:claude:me"));
    }

    #[test]
    fn a_sessions_helpers_are_the_ones_it_started_as_helpers_each_once() {
        let of = |id: &str, parent: Option<&str>| Session { helper: parent.map(|p| Helper { parent: Some(p.into()), pr: None, report: false, yours: false }), ..Session::new(Harness::Claude, "claude", id) };
        let visiting = Session { visitor: Some("worked here".into()), ..of("a", Some("claude:claude:boss")) };
        let archived = Session { archived: true, ..of("old", Some("claude:claude:boss")) };
        let lanes = [
            Lane { sessions: vec![of("boss", None), of("a", Some("claude:claude:boss")), of("b", Some("claude:claude:other")), archived], ..Lane::new("/r/app", "P", "app") },
            Lane { sessions: vec![visiting, of("c", Some("claude:claude:boss"))], ..Lane::new("/r/app-two", "P", "app") },
        ];
        let ids: Vec<&str> = helpers_of(&lanes, "claude:claude:boss").iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["a", "c"]);
    }

    /// The account `claude`'s usage, read at `as_of`, with these meters and this word of its
    /// extra usage.
    fn usage_read(as_of: i64, meters: Vec<Meter>, extra_usable: Option<bool>) -> Usage {
        Usage { as_of: Some(as_of), meters, loading: false, extra_usable, ..crate::usage::loading(&acct("claude")) }
    }

    fn meter(key: &str, percent: f64) -> Meter {
        let severity = if percent >= 90.0 { Severity::Critical } else { Severity::Normal };
        Meter { key: key.into(), label: key.into(), window: key.into(), percent, resets_at: Some(NOW + 3 * 3_600_000), severity, model: key.strip_prefix("model:").map(str::to_string) }
    }

    #[test]
    fn a_limit_is_over_once_it_lifts_a_turn_on_its_account_goes_through_or_its_usage_has_room() {
        const MIN: i64 = 60_000;
        // Stopped ten minutes ago at its weekly limit, with no extra usage to carry it, until
        // three hours from now.
        let limit = SessionLimit { meter: Some("week".into()), resets_at: Some(NOW + 180 * MIN), spend_capped: true, at: NOW - 10 * MIN, ..SessionLimit::default() };
        let s = Session { status: Status::Error, limit: Some(limit.clone()), ..crate::fixtures::session("a") };
        assert!(!room_back(&s, &[], None, NOW), "nothing says so yet");
        assert!(room_back(&s, &[], None, NOW + 180 * MIN), "it lifted when it said");
        assert!(room_back(&Session { limit: None, ..s.clone() }, &[], None, NOW), "its own turn went through");

        // Another session on the account: one that went through after the refusal says so; one
        // from before it, one still working and one stopped at the limit too don't.
        let other = |last: i64, status: Status, limited: bool| Session { status, last_activity: last, limit: limited.then(|| limit.clone()), ..crate::fixtures::session("b") };
        assert!(room_back(&s, &[&other(NOW - MIN, Status::Unread, false)], None, NOW));
        assert!(!room_back(&s, &[&other(NOW - 20 * MIN, Status::Idle, false)], None, NOW));
        assert!(!room_back(&s, &[&other(NOW - MIN, Status::Working, false)], None, NOW));
        assert!(!room_back(&s, &[&other(NOW - MIN, Status::Error, true)], None, NOW));

        // Its usage: only a reading since the refusal counts, and the limit at full has no room
        // unless extra usage is on again.
        let full = vec![meter("session", 30.0), meter("week", 100.0)];
        assert!(!room_back(&s, &[], Some(&usage_read(NOW - MIN, full.clone(), Some(false))), NOW), "still out of credits");
        assert!(room_back(&s, &[], Some(&usage_read(NOW - MIN, full.clone(), Some(true))), NOW), "credits bought");
        assert!(!room_back(&s, &[], Some(&usage_read(NOW - 20 * MIN, full.clone(), Some(true))), NOW), "read before it was refused");
        let signed_out = Usage { needs_sign_in: true, ..usage_read(NOW - MIN, full.clone(), Some(true)) };
        assert!(!room_back(&s, &[], Some(&signed_out), NOW), "a reading turned away says nothing");
        let reset = vec![meter("session", 0.0), meter("week", 0.0)];
        assert!(room_back(&s, &[], Some(&usage_read(NOW - MIN, reset.clone(), None)), NOW), "a reset used");
        let capped = Session { limit: Some(SessionLimit { spend_capped: false, ..limit.clone() }), ..s.clone() };
        assert!(!room_back(&capped, &[], Some(&usage_read(NOW - MIN, full.clone(), Some(true))), NOW), "extra usage didn't stop it, so it can't free it");

        // A limit that names no meter (Antigravity's quota, a monthly spend limit) isn't read from
        // meters that may be far from full.
        let unnamed = Session { limit: Some(SessionLimit { meter: None, resets_at: None, spend_capped: false, ..limit.clone() }), ..s.clone() };
        assert!(!room_back(&unnamed, &[], Some(&usage_read(NOW - MIN, reset, None)), NOW));
        assert!(room_back(&unnamed, &[&other(NOW - MIN, Status::Idle, false)], None, NOW), "but a turn through on its account still says so");

        // A per-model limit is over only by a turn on a model that spends it.
        let opus = Session { limit: Some(SessionLimit { meter: Some("model:Opus".into()), model: Some("claude-opus-5-5".into()), ..limit.clone() }), ..s.clone() };
        let on = |model: &str| Session { model: Some(model.into()), ..other(NOW - MIN, Status::Unread, false) };
        assert!(!room_back(&opus, &[&on("claude-sonnet-5")], None, NOW));
        assert!(room_back(&opus, &[&on("claude-opus-5-5")], None, NOW));
    }

    #[test]
    fn only_a_snooze_until_room_is_woken_and_only_once_its_room_is_back() {
        const MIN: i64 = 60_000;
        let limit = SessionLimit { meter: Some("week".into()), resets_at: Some(NOW + 180 * MIN), spend_capped: true, at: NOW - 10 * MIN, ..SessionLimit::default() };
        let limited = |key: &str| Session { status: Status::Error, limit: Some(limit.clone()), ..crate::fixtures::session(key) };
        let snooze = |key: &str, room: bool| Snooze { key: key.into(), at: NOW - 5 * MIN, until: NOW + 180 * MIN, room, wake: None };
        let snoozed = [snooze("a", true), snooze("b", false), Snooze { until: NOW - MIN, ..snooze("c", true) }];
        let board = |usage: Vec<Usage>| Board { lanes: vec![crate::fixtures::lane("/r", vec![limited("a"), limited("b"), limited("c")])], usage, ..Board::default() };
        let full = vec![meter("week", 100.0)];
        assert!(snoozes_with_room(&board(vec![usage_read(NOW - MIN, full.clone(), Some(false))]), &snoozed, NOW).is_empty(), "no room yet");
        assert_eq!(snoozes_with_room(&board(vec![usage_read(NOW - MIN, full, Some(true))]), &snoozed, NOW), ["a"], "the one until room, not one until a time nor one back already");

        // While it's snoozed it says it's until room.
        let mut s = limited("a");
        apply_snooze(&mut s, Some(&snoozed[0]), 0, NOW);
        assert_eq!((s.snoozed_until, s.snoozed_for_room), (Some(NOW + 180 * MIN), true));
        let mut timed = limited("b");
        apply_snooze(&mut timed, Some(&snoozed[1]), 0, NOW);
        assert_eq!((timed.snoozed_until, timed.snoozed_for_room), (Some(NOW + 180 * MIN), false));
    }

    #[test]
    fn event_snoozes_wake_on_checks_pr_activity_and_turn_done() {
        const MIN: i64 = 60_000;
        let pr = |pending: u32, passed: u32, updated_at: i64| Pr {
            number: 9, title: "Fix".into(), url: String::new(), state: PrState::Open,
            checks: Checks { passed, failed: 0, pending, skipped: 0, failing: vec![] },
            merge: Merge::Clean, updated_at, merged_at: None, closed_at: None, stale_approval: None,
        };
        let mut s_ci = crate::fixtures::session("ci");
        s_ci.status = Status::Unread;
        let mut s_pr = crate::fixtures::session("pr");
        s_pr.status = Status::Unread;
        let mut s_turn = crate::fixtures::session("turn");
        s_turn.status = Status::Working;
        let mut lane = crate::fixtures::lane("/r", vec![s_ci, s_pr, s_turn]);
        lane.pr = Some(pr(1, 2, NOW - 10 * MIN));
        let snoozed = [
            Snooze { key: "ci".into(), at: NOW - 5 * MIN, until: NOW + 30 * MIN, room: false, wake: Some(SnoozeWake::ChecksDone) },
            Snooze { key: "pr".into(), at: NOW - 5 * MIN, until: NOW + 180 * MIN, room: false, wake: Some(SnoozeWake::PrActivity) },
            Snooze { key: "turn".into(), at: NOW - 5 * MIN, until: NOW + 30 * MIN, room: false, wake: Some(SnoozeWake::TurnDone) },
        ];
        // None has happened yet.
        let b0 = Board { lanes: vec![lane.clone()], ..Board::default() };
        assert!(snoozes_woken(&b0, &snoozed, NOW).is_empty());

        // A newer passing helper PR associated via_helper does not wake a parent whose own lane.pr
        // still has pending checks or no new activity.
        let mut parent_lane = crate::fixtures::lane("/r", vec![crate::fixtures::session("ci")]);
        parent_lane.pr = Some(Pr { url: "https://github.com/o/r/pull/9".into(), ..pr(1, 2, NOW - 10 * MIN) });
        let helper_pr = crate::model::PrItem {
            key: "o/r#20".into(), repo_slug: "o/r".into(), repo: "r".into(), project: "P".into(),
            number: 20, title: "Helper PR".into(), url: "https://github.com/o/r/pull/20".into(),
            state: PrState::Open, author: None, mine: true, review_requested: false,
            requested_by: None, requested_at: None, reviewers_asked: vec![],
            team_asks: Vec::new(),
            asked: None,
            snoozed_until: None, snoozed_wake: None, nudge: false, nudge_by_default: false,
            watched: false, review_first: false, waits_to_merge: false, taken_over: false,
            primary: Some("helper".into()), primary_by: None, head: "h".into(), base: None,
            checks: Checks { passed: 4, failed: 0, pending: 0, skipped: 0, failing: vec![] },
            merge: Merge::Clean, additions: 1, deletions: 0, changed_files: 1,
            created_at: NOW - 10 * MIN, updated_at: NOW - MIN, merged_at: None, closed_at: None,
            lanes: vec!["/h".into()],
            sessions: vec![
                crate::model::PrSession { key: "helper".into(), lane: "/h".into(), pushes: 1, primary: None, via_helper: false },
                crate::model::PrSession { key: "ci".into(), lane: "/r".into(), pushes: 0, primary: None, via_helper: true },
            ],
            head_oid: None, authored_by: None, labels: vec![], auto_review: None,
            last_review: None, stale_approval: None, turn: None, deploy: None, shared_review: Default::default(),
        };
        let own_pr = crate::model::PrItem {
            key: "o/r#9".into(), number: 9, title: "Fix".into(), url: "https://github.com/o/r/pull/9".into(),
            checks: Checks { passed: 2, failed: 0, pending: 1, skipped: 0, failing: vec![] },
            updated_at: NOW - 10 * MIN, lanes: vec!["/r".into()],
            sessions: vec![crate::model::PrSession { key: "ci".into(), lane: "/r".into(), pushes: 1, primary: None, via_helper: false }],
            ..helper_pr.clone()
        };
        // Helper's newer passing PR appears first in `board.prs`.
        let b_both = Board { lanes: vec![parent_lane], prs: vec![helper_pr, own_pr], ..Board::default() };
        assert!(snoozes_woken(&b_both, &snoozed[..1], NOW).is_empty());

        // Checks finish, PR updates, and turn ends.
        lane.pr = Some(pr(0, 3, NOW - MIN));
        lane.sessions[2].status = Status::Unread;
        lane.sessions[2].turn_ended = Some(NOW - MIN);
        let b1 = Board { lanes: vec![lane], ..Board::default() };
        assert_eq!(snoozes_woken(&b1, &snoozed, NOW), ["ci", "pr", "turn"]);
    }

    #[test]
    fn start_held_and_terminal_overlays_follow_board_rules() {
        let mut s = crate::fixtures::session("a");
        s.status = Status::Idle;
        apply_start_waits(&mut s, 100, "Waiting on helper".into());
        assert_eq!(s.status, Status::Needs);
        assert_eq!(s.status_since, Some(100));

        // Working sessions are left alone by start waits.
        let mut w = crate::fixtures::session("w");
        w.status = Status::Working;
        apply_start_waits(&mut w, 100, "Waiting".into());
        assert_eq!(w.status, Status::Working);

        // Held Claude ask advances status_since when already Needs and clears background.
        s.background = Some("sleep 1".into());
        apply_held_ask(&mut s, 200, "Allow Bash".into());
        assert_eq!(s.status, Status::Needs);
        assert_eq!(s.status_since, Some(200));
        assert!(s.background.is_none());

        // Terminal running leaves Stopped/Error alone, overlays Idle -> Working; terminal input overlays Working -> Needs.
        for status in [Status::Stopped, Status::Error] {
            let mut stuck = crate::fixtures::session("t-skip");
            stuck.status = status;
            apply_terminal_running(&mut stuck, 300, "Running in Ghostty · `npm test`".into(), RunningIn { terminal: "Ghostty".into(), command: "npm test".into(), yours: false });
            assert_eq!(stuck.status, status);
            assert!(stuck.running.is_none());
        }
        let mut t = crate::fixtures::session("t");
        t.status = Status::Idle;
        apply_terminal_running(&mut t, 300, "Running in Ghostty · `npm test`".into(), RunningIn { terminal: "Ghostty".into(), command: "npm test".into(), yours: false });
        assert_eq!(t.status, Status::Working);
        assert_eq!(t.status_since, Some(300));
        apply_terminal_input(&mut t, 350, "Needs input: `Continue?`".into());
        assert_eq!(t.status, Status::Needs);
        assert_eq!(t.status_since, Some(350));

        // Terminal yours only overlays Idle/Unread/Reply (not Needs approval).
        apply_terminal_yours(&mut t, 400, "Waiting on your command · `ls`".into(), RunningIn { terminal: "Ghostty".into(), command: "ls".into(), yours: true });
        assert_eq!(t.status, Status::Needs);
        t.status = Status::Idle;
        apply_terminal_yours(&mut t, 400, "Waiting on your command · `ls`".into(), RunningIn { terminal: "Ghostty".into(), command: "ls".into(), yours: true });
        assert_eq!(t.status, Status::Working);
        assert!(t.running.as_ref().is_some_and(|r| r.yours));
        // One sent something after the command was run went on without it, by you or by another
        // session (its `input_at`); one sent it before waits, its turn ending since or not.
        for (sent, came, status) in [(400, None, Status::Working), (401, None, Status::Unread), (300, Some(400), Status::Working), (300, Some(401), Status::Unread)] {
            let mut u = Session { status: Status::Unread, last_prompt_at: sent, input_at: came, turn_ended: Some(450), ..crate::fixtures::session("u") };
            apply_terminal_yours(&mut u, 400, "Waiting on your command · `serve`".into(), RunningIn { terminal: "Ghostty".into(), command: "serve".into(), yours: true });
            assert_eq!(u.status, status);
            assert!(u.running.as_ref().is_some_and(|r| r.yours), "said to be running either way");
        }

    }

    /// A turn that just ended waits for Jev's read, listed with what's working, so it doesn't show
    /// as Your turn and then, the read in, Needs you; one Codealong found ended already moves once.
    #[test]
    fn a_turn_that_just_ended_waits_for_its_read_with_whats_working() {
        let mut ended = crate::fixtures::session("kestrel");
        (ended.status, ended.status_since) = (Status::Unread, Some(NOW - 1_000));
        assert!(waits_for_read(&ended, Some(Status::Working)));
        assert!(!waits_for_read(&ended, Some(Status::Unread)));
        assert!(!waits_for_read(&ended, None));
        assert!(!waits_for_read(&Session { status: Status::Needs, ..ended.clone() }, Some(Status::Working)));

        let mut held = ended.clone();
        apply_read_wait(&mut held, NOW - 900);
        // Its status stays its own, for where a message to it goes; it's only kept out of the queue.
        assert_eq!((held.status, held.status_since, held.reading), (Status::Unread, ended.status_since, Some(NOW - 900)));
        assert!(held.held_back());
        // Not once you've seen it, set it aside, snoozed or archived it.
        for mut s in [
            Session { status: Status::Idle, ..ended.clone() },
            Session { aside: Some(NOW), ..ended.clone() },
            Session { snoozed_until: Some(NOW + 60_000), ..ended.clone() },
            Session { archived: true, ..ended.clone() },
        ] {
            apply_read_wait(&mut s, NOW - 900);
            assert_eq!(s.reading, None);
        }
    }

    /// A held wake-and-send approval puts a stopped session into Needs you as a held message,
    /// wakes a snooze from before it arrived, and yields to a snooze set afterwards, an active
    /// turn, an existing prompt, or archive.
    #[test]
    fn a_held_wake_surfaces_a_stopped_session_and_wakes_an_earlier_snooze() {
        const MIN: i64 = 60_000;
        let mut stopped = crate::fixtures::session("kestrel");
        (stopped.live, stopped.status, stopped.status_since) = (false, Status::Stopped, Some(NOW - 60 * MIN));
        apply_wake_ask(&mut stopped, NOW - 5 * MIN, "“Ask-you helper”");
        assert_eq!(stopped.status, Status::Needs);
        assert_eq!(stopped.status_since, Some(NOW - 5 * MIN));
        assert_eq!(stopped.need(), Some(Need::Message));
        assert_eq!(stopped.excerpt.as_deref(), Some("Held message from “Ask-you helper”"));

        // An earlier snooze is woken when the held wake arrives afterwards; a later snooze stays.
        let earlier = Snooze { key: stopped.key.clone(), at: NOW - 20 * MIN, until: NOW + 60 * MIN, room: false, wake: None };
        let mut s1 = stopped.clone();
        apply_snooze(&mut s1, Some(&earlier), 0, NOW);
        assert_eq!(s1.snoozed_until, None);
        assert!(snooze_called_back(&stopped, earlier.at));

        let later = Snooze { key: stopped.key.clone(), at: NOW - MIN, until: NOW + 60 * MIN, room: false, wake: None };
        let mut s2 = stopped.clone();
        apply_snooze(&mut s2, Some(&later), 0, NOW);
        assert_eq!(s2.snoozed_until, Some(later.until));
        assert!(!snooze_called_back(&stopped, later.at));

        // Never overwrites archived, working, or a session already waiting at a prompt.
        let mut archived = Session { archived: true, live: false, status: Status::Stopped, ..crate::fixtures::session("a") };
        apply_wake_ask(&mut archived, NOW, "“Helper”");
        assert_eq!(archived.status, Status::Stopped);

        let mut working = Session { status: Status::Working, ..crate::fixtures::session("w") };
        apply_wake_ask(&mut working, NOW, "“Helper”");
        assert_eq!(working.status, Status::Working);

        let mut waiting = Session { status: Status::Needs, excerpt: Some("Bash · `ls`".into()), ..crate::fixtures::session("p") };
        apply_wake_ask(&mut waiting, NOW, "“Helper”");
        assert_eq!(waiting.excerpt.as_deref(), Some("Bash · `ls`"));
    }

    /// An agent's ask to have something cross a boundary group waits on you once the turn it asked
    /// in has ended, as an approval.
    #[test]
    fn an_ask_to_cross_a_boundary_waits_on_you_once_its_turn_ends() {
        const MIN: i64 = 60_000;
        let label = || "Read “Astra review” · kept in authorized".to_string();
        let asked = NOW - 5 * MIN;
        let mut working = Session { status: Status::Working, status_since: Some(NOW - 10 * MIN), last_prompt_at: NOW - 10 * MIN, ..crate::fixtures::session("agy") };
        apply_boundary_ask(&mut working, asked, label());
        assert_eq!(working.status, Status::Working, "not while the turn it asked in runs");

        let mut ended = Session { status: Status::Idle, turn_ended: Some(NOW - 4 * MIN), ..working.clone() };
        apply_boundary_ask(&mut ended, asked, label());
        assert_eq!(ended.status, Status::Needs);
        assert_eq!(ended.status_since, Some(NOW - 4 * MIN));
        assert_eq!(ended.need(), Some(Need::Approval));
        assert_eq!(ended.excerpt, Some(label()));

        let mut archived = Session { archived: true, status: Status::Idle, ..crate::fixtures::session("a") };
        apply_boundary_ask(&mut archived, asked, label());
        assert_eq!(archived.status, Status::Idle);

        let mut waiting = Session { status: Status::Needs, excerpt: Some("Bash · `ls`".into()), ..crate::fixtures::session("p") };
        apply_boundary_ask(&mut waiting, asked, label());
        assert_eq!(waiting.excerpt.as_deref(), Some("Bash · `ls`"), "what it asks of you there comes first");
    }

    #[test]
    fn active_reporting_helpers_mark_their_parent_without_changing_its_status() {
        const MIN: i64 = 60_000;
        let parent = Session { status: Status::Idle, status_since: Some(NOW - 10 * MIN), ..crate::fixtures::session("boss") };
        let helper = |id: &str, status: Status, report: bool, yours: bool, archived: bool, since: i64| Session {
            status,
            status_since: Some(since),
            archived,
            helper: Some(Helper { parent: Some(parent.key.clone()), pr: None, report, yours }),
            ..crate::fixtures::session(id)
        };
        let mut sessions = vec![
            parent.clone(),
            helper("h-work", Status::Working, true, false, false, NOW - 4 * MIN),
            helper("h-need", Status::Needs, true, false, false, NOW - 7 * MIN),
            helper("h-idle", Status::Idle, true, false, false, NOW - 20 * MIN),
            // Non-reporting, user-taken-over, and archived helpers don't count.
            helper("h-norep", Status::Working, false, false, false, NOW - 30 * MIN),
            helper("h-yours", Status::Working, true, true, false, NOW - 30 * MIN),
            helper("h-arch", Status::Working, true, false, true, NOW - 30 * MIN),
        ];
        // Pending reporting starts count too (non-stuck as working, stuck as waiting).
        let pending = vec![(parent.key.clone(), false, NOW - 2 * MIN), (parent.key.clone(), true, NOW - 9 * MIN)];
        apply_waiting_helpers(&mut sessions, &pending);
        assert_eq!(sessions[0].status, Status::Idle, "parent status stays its own");
        assert_eq!(sessions[0].waiting_helpers, Some(WaitingHelpers { working: 2, waiting: 2, since: NOW - 9 * MIN }));
        assert!(sessions[0].waiting_on_helpers());

        // Snoozed parents keep waiting_helpers data, but aren't considered waiting_on_helpers for listing.
        sessions[0].snoozed_until = Some(NOW + 60 * MIN);
        assert!(!sessions[0].waiting_on_helpers());

        // Archived parents clear waiting_helpers.
        sessions[0].archived = true;
        apply_waiting_helpers(&mut sessions, &pending);
        assert_eq!(sessions[0].waiting_helpers, None);

        // An idle helper whose sign-in was rejected still waits on its user, so its parent waits.
        let signed_out = Session {
            signed_out: Some(SignedOut { at: NOW - 3 * MIN, said: "Sign in again".into(), ..Default::default() }),
            ..helper("h-auth", Status::Idle, true, false, false, NOW - 3 * MIN)
        };
        let mut auth_case = vec![parent.clone(), signed_out];
        apply_waiting_helpers(&mut auth_case, &[]);
        assert_eq!(auth_case[0].waiting_helpers, Some(WaitingHelpers { working: 0, waiting: 1, since: NOW - 3 * MIN }));

        // Three-level chain: an idle helper waiting on its working reporting child keeps its own
        // parent marked waiting too.
        let mid = helper("mid", Status::Idle, true, false, false, NOW - 8 * MIN);
        let leaf = Session {
            status: Status::Working,
            status_since: Some(NOW - 5 * MIN),
            helper: Some(Helper { parent: Some(mid.key.clone()), pr: None, report: true, yours: false }),
            ..crate::fixtures::session("leaf")
        };
        let mut chain = vec![parent.clone(), mid, leaf];
        apply_waiting_helpers(&mut chain, &[]);
        assert_eq!(chain[1].waiting_helpers, Some(WaitingHelpers { working: 1, waiting: 0, since: NOW - 5 * MIN }));
        assert_eq!(chain[0].waiting_helpers, Some(WaitingHelpers { working: 1, waiting: 0, since: NOW - 5 * MIN }));
    }

    #[test]
    fn a_bot_snooze_survives_rotation_and_wakes_on_your_message_or_a_new_ask() {
        const MIN: i64 = 60_000;
        let z = Snooze { key: "bot:b-1".into(), at: NOW - 10 * MIN, until: NOW + 50 * MIN, room: false, wake: None };
        let bot = |asked_at: Option<i64>| Some(SessionBot { id: "b-1".into(), slug: "spotbot".into(), name: "Spotbot".into(), n: 2, current: true, asked_at, ..Default::default() });
        let base = Session {
            status: Status::Needs,
            status_since: Some(NOW - 30 * MIN),
            started_at: Some(NOW - 60 * MIN),
            last_prompt_at: NOW - 40 * MIN,
            bot: bot(Some(NOW - 30 * MIN)),
            ..crate::fixtures::session("s1")
        };

        // An existing open ask (from before the snooze) stays snoozed.
        let mut s = base.clone();
        apply_bot_snooze(&mut s, Some(&z), 0, Some(NOW - 40 * MIN), NOW);
        assert_eq!(s.snoozed_until, Some(z.until));

        // Rotating to a new session started by a schedule/helper after z.at puts the standing prompt
        // as last_prompt_at > z.at, which must NOT cancel the bot's snooze.
        let mut rotated = Session {
            started_at: Some(NOW - 5 * MIN),
            last_prompt_at: NOW - 5 * MIN,
            ..crate::fixtures::session("s2")
        };
        rotated.status = Status::Needs;
        rotated.status_since = Some(NOW - 30 * MIN);
        rotated.bot = bot(Some(NOW - 30 * MIN));
        apply_bot_snooze(&mut rotated, Some(&z), 0, Some(NOW - 40 * MIN), NOW);
        assert_eq!(rotated.snoozed_until, Some(z.until), "rotated session keeps the bot's snooze");

        // Writing to or answering the bot (you_at > z.at) ends the snooze even on a rotated session.
        let mut answered = rotated.clone();
        answered.snoozed_until = None;
        apply_bot_snooze(&mut answered, Some(&z), 0, Some(NOW - 2 * MIN), NOW);
        assert_eq!(answered.snoozed_until, None);

        // A schedule you own waking the bot's existing session sends as `Sender::You`, advancing
        // `last_prompt_at > z.at` without writing `Kind::You`; the bot must stay snoozed.
        let mut scheduled = Session { last_prompt_at: NOW - 2 * MIN, ..base.clone() };
        apply_bot_snooze(&mut scheduled, Some(&z), 0, Some(NOW - 40 * MIN), NOW);
        assert_eq!(scheduled.snoozed_until, Some(z.until), "schedule wake on same session keeps the bot's snooze");

        // A brand-new ask posted after z.at wakes the snoozed bot, both between turns and mid-turn.
        let mut new_ask = Session { bot: bot(Some(NOW - 2 * MIN)), ..base.clone() };
        assert!(snooze_called_back(&new_ask, z.at));
        apply_bot_snooze(&mut new_ask, Some(&z), 0, Some(NOW - 40 * MIN), NOW);
        assert_eq!(new_ask.snoozed_until, None);

        let mut midturn_new_ask = Session { status: Status::Working, bot: bot(Some(NOW - 2 * MIN)), ..base.clone() };
        assert!(snooze_called_back(&midturn_new_ask, z.at));
        apply_bot_snooze(&mut midturn_new_ask, Some(&z), 0, Some(NOW - 40 * MIN), NOW);
        assert_eq!(midturn_new_ask.snoozed_until, None);

        // Expired bot snooze wakes an idle bot as Unread unless seen since z.until.
        let mut idle = Session { status: Status::Idle, bot: bot(None), ..base.clone() };
        apply_bot_snooze(&mut idle, Some(&z), NOW - 20 * MIN, None, z.until + MIN);
        assert_eq!((idle.status, idle.status_since), (Status::Unread, Some(z.until)));
        let mut already_seen = Session { status: Status::Idle, bot: bot(None), ..base };
        apply_bot_snooze(&mut already_seen, Some(&z), z.until + MIN, None, z.until + 2 * MIN);
        assert_eq!(already_seen.status, Status::Idle);

        // Event-driven wakeups (`snoozes_woken`) resolve `bot:<id>` to the bot's current session.
        let mut done_turn = Session {
            status: Status::Idle,
            turn_ended: Some(NOW - MIN),
            last_activity: NOW - MIN,
            bot: bot(None),
            ..crate::fixtures::session("s1")
        };
        done_turn.key = "claude:claude:s1".into();
        let b = Board { lanes: vec![crate::fixtures::lane("/r", vec![done_turn])], ..Board::default() };
        let z_turn = Snooze { key: "bot:b-1".into(), at: NOW - 10 * MIN, until: NOW + 20 * MIN, room: false, wake: Some(SnoozeWake::TurnDone) };
        assert_eq!(snoozes_woken(&b, &[z_turn], NOW), vec!["bot:b-1".to_string()]);
    }
}
