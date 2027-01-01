//! Mark as done from the `codealong` command, which an agent may have typed. An agent can't see
//! what you see, so it may finish only what's its own: its own session, or one it started
//! (`codealong start` run from it, `Session::origin`), never one that waits on you or is working,
//! and nothing on another Mac. Anything else is yours to mark done, in Codealong (asked
//! 2026-10-07).
//!
//! A session finishing itself runs the command in the middle of its own turn, so ending it then
//! would cut its reply short. It's held (`Waiting`) until the turn ends, and then ended as Mark as
//! done ends a session (its terminal closes, or its harness exits it), but not marked seen nor
//! archived: its last reply is for you, and stays in Your turn until you mark it done yourself.
//! When you asked it to close (`--archive`), you've no reason to read that reply, so it's marked
//! seen and archived too, as Mark as done does, unless ending it didn't go as asked (actions.rs
//! `end_after_turn`): a terminal left open or a worktree kept is yours to see (asked 2026-11-06).
//! A session it started is marked done at once, as from the windows, and the main window says
//! which session did it, with an Undo. An agent files its helper as soon as it has read its reply,
//! often before you've seen what came of it, so more work for it (your feedback, say) brings it
//! back: that agent's next message takes it out of Done (`comes_back_for`). One you marked done or
//! archived stays where you put it.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};

use crate::actions::From;
use crate::engine::Handle;
use crate::model::{Board, DoneAfterKept, Lane, Need, Origin, OriginHow, Session, Status};
use crate::state::DoneAfterEntry;
use crate::util::{now_ms, words};

/// What a session asking may mark done.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Whose {
    /// Its own session: ended once its turn ends, and left for you to read.
    Own,
    /// A session it started: marked done now.
    Started,
}

/// Whether the session `by` (the one running the command, when the command found it) may mark
/// `s` done, and as which; why not when it may not.
pub fn may(board: &Board, by: Option<&str>, s: &Session) -> Result<Whose, String> {
    let Some(by) = by else {
        return Err("Only a session can mark a session done from the command, its own or one it started, and this command isn't running in one. Mark it done in Codealong.".into());
    };
    if s.key == by {
        return Ok(Whose::Own);
    }
    if !started_by(s, by) {
        let mine = board.session(by).map(|(_, me)| format!("“{}”", me.title)).unwrap_or_else(|| "this session".into());
        return Err(format!("“{}” isn't {mine} or a session it started, so it's its user's to mark done, in Codealong.", s.title));
    }
    if s.status == Status::Working {
        return Err(format!("“{}” is still working: mark it done once its turn ends.", s.title));
    }
    if s.waits_on_its_user() {
        return Err(format!("“{}” is waiting on its user, so it's theirs to mark done.", s.title));
    }
    Ok(Whose::Started)
}

/// Whether `by` started `s`, or is the session it works for now (a bot's next session, for a
/// helper one before it started).
fn started_by(s: &Session, by: &str) -> bool {
    s.origin.as_ref().is_some_and(|o| o.how == OriginHow::Started && o.key == by) || s.helper.as_ref().and_then(|h| h.parent.as_deref()) == Some(by)
}

/// Whether a message from the session `by` brings `s` back from Done at `now`, to go on with what
/// it knows: `by` started it and marked it done itself, and what was made for it is still kept
/// (`board::is_done`). Not one you marked done or archived, nor one that's Archived by now.
pub fn comes_back_for(s: &Session, by: &str, now: i64) -> bool {
    crate::board::is_done(s, now) && s.done.as_ref().is_some_and(|d| d.by_starter) && started_by(s, by)
}

/// Whether the `codealong` command (run by `by`, when inside a session) may archive `s` on
/// `board`, which ends it and cleans up after it as Archive in a window does
/// (`actions::clean_up_archived`): only an idle or stopped session, never interrupting work under
/// way, hiding something waiting on its user, closing a terminal in Codealong that runs something,
/// or orphaning unfinished helpers.
pub fn may_archive_from_command(board: &Board, by: Option<&str>, s: &Session) -> Result<(), String> {
    if by == Some(s.key.as_str()) {
        return Err("Use `codealong session done me` to mark this session done once its turn ends.".into());
    }
    if s.status == Status::Working {
        return Err(format!("“{}” is still working: archive it once its turn ends.", s.title));
    }
    if s.waits_on_its_user() {
        return Err(format!("“{}” is waiting on its user, so it's theirs to archive.", s.title));
    }
    if s.status == Status::Unread {
        return Err(format!("“{}” has an unread reply for its user, so it's theirs to read and archive.", s.title));
    }
    if s.background.is_some() {
        return Err(format!("“{}” is running a command in the background, so it stays open.", s.title));
    }
    if s.running.is_some() {
        return Err(format!("“{}” is waiting on a command in a terminal, so it stays open.", s.title));
    }
    if s.stalled_since.is_some() {
        return Err(format!("“{}” looks stuck mid-turn, so it's its user's to archive.", s.title));
    }
    if s.listening {
        return Err(format!("“{}” is listening to a meeting, so it stays open.", s.title));
    }
    // A talk with its user, which isn't said on the session (`board::apply_listening`).
    if board.listenings.contains_key(&s.key) {
        return Err(format!("“{}” is talking with its user, so it stays open.", s.title));
    }
    if board.terminals.get(&s.key).is_some_and(|ts| ts.iter().any(|t| t.running && !(t.runner && !t.busy))) {
        return Err(format!("“{}” has a running terminal in Codealong, which archiving would close; archive it in Codealong.", s.title));
    }
    if has_unfinished_helper(board, &s.key) {
        return Err(format!("“{}” has a helper still working or waiting on its user, so it stays open.", s.title));
    }
    Ok(())
}

/// Whether `key` has any unarchived descendant helper still working or waiting on its user.
fn has_unfinished_helper(board: &Board, key: &str) -> bool {
    let mut seen = HashSet::from([key.to_string()]);
    let mut stack = vec![key.to_string()];
    while let Some(parent) = stack.pop() {
        for h in crate::board::helpers_of(&board.lanes, &parent) {
            if !seen.insert(h.key.clone()) || h.archived {
                continue;
            }
            if h.status == Status::Working || h.unfinished() || h.waits_on_its_user() {
                return true;
            }
            stack.push(h.key.clone());
        }
    }
    false
}

/// One session archived or unarchived by `codealong session archive`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ArchivedSession {
    pub key: String,
    pub title: String,
    /// Why its harness still lists it, where it's archived in Codealong only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kept_in_harness: Option<String>,
    /// What archiving it cleaned up, or why something stayed: its terminal closed, the worktree
    /// made for it removed or kept (`actions::clean_up_archived`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cleaned_up: Option<String>,
}

/// One session `codealong session archive` left as it was, and why.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct KeptSession {
    pub key: String,
    pub title: String,
    pub why: String,
}

/// What `codealong session archive` changed, left already in that state, or refused to touch.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveOutcome {
    pub archived: bool,
    pub changed: Vec<ArchivedSession>,
    pub already: Vec<ArchivedSession>,
    pub kept: Vec<KeptSession>,
    pub message: String,
}

/// The line a toast shows when an agent archives (or unarchives) `titles`.
pub fn archive_toast_message(by_title: Option<&str>, archived: bool, titles: &[String]) -> String {
    let (verb, cap) = if archived { ("archived", "Archived") } else { ("unarchived", "Unarchived") };
    let what = match titles {
        [one] => format!("“{one}”"),
        many => format!("{} sessions", many.len()),
    };
    match by_title.map(str::trim).filter(|t| !t.is_empty()) {
        Some(by) => format!("“{by}” {verb} {what}."),
        None => format!("{cap} {what}."),
    }
}

/// Archives or unarchives `keys` from the `codealong` command: every qualifying session goes in
/// one batch on the engine so the board publishes once and the main window shows one Undo toast,
/// and each one archived is then ended and cleaned up after as Archive in a window does
/// (`actions::clean_up_archived`). Refuses when nothing changed and nothing was already in the
/// requested state.
pub fn archive_batch(engine: &Handle, from: &From, keys: &[String], archived: bool) -> Result<ArchiveOutcome, String> {
    if keys.is_empty() {
        return Err("Give at least one session key.".into());
    }
    let mut unique = Vec::with_capacity(keys.len());
    let mut seen = HashSet::new();
    for k in keys {
        if seen.insert(k.as_str()) {
            unique.push(k.clone());
        }
    }
    let board = engine.board();
    let by = match from {
        From::Command(by) => by.as_deref(),
        _ => None,
    };
    let by_title = by.and_then(|k| board.session(k)).map(|(_, me)| me.title.clone()).filter(|t| !t.is_empty());
    let mut ready: Vec<(String, Session, Option<crate::dismissed::Leaving>)> = Vec::new();
    let mut already = Vec::new();
    let mut kept = Vec::new();
    for key in unique {
        let Some((_, s)) = engine.find_session(&key) else {
            kept.push(KeptSession { key, title: String::new(), why: "Codealong doesn't list that session.".into() });
            continue;
        };
        if s.archived == archived {
            already.push(ArchivedSession { key, title: s.title.clone(), kept_in_harness: None, cleaned_up: None });
            continue;
        }
        if archived {
            if let Err(why) = may_archive_from_command(&board, by, &s) {
                kept.push(KeptSession { key, title: s.title.clone(), why });
                continue;
            }
        }
        let leaving = if archived { crate::dismissed::leaving(&board, &s, crate::dismissed::What::Archive, from) } else { None };
        ready.push((key, s, leaving));
    }
    if ready.is_empty() && already.is_empty() {
        return Err(refusal_words(&kept));
    }
    let mut changed = Vec::new();
    if !ready.is_empty() {
        let batch_keys: Vec<String> = ready.iter().map(|(k, _, _)| k.clone()).collect();
        let results = engine.archive_batch(&batch_keys, archived);
        let who = crate::stops::who(&board, from);
        for ((key, s, leaving), res) in ready.into_iter().zip(results) {
            let title = s.title.clone();
            match res {
                Ok(kept_in_harness) => {
                    if let Some(l) = leaving {
                        l.note();
                    } else if !archived {
                        crate::dismissed::undone(&key);
                    }
                    // Archived, it's cleaned up as Archive in a window cleans one up.
                    let cleaned_up = if archived { crate::actions::clean_up_archived(engine, &key, &who) } else { None };
                    changed.push(ArchivedSession { key, title, kept_in_harness, cleaned_up });
                }
                Err(e) => kept.push(KeptSession { key, title, why: words(e) }),
            }
        }
        if changed.is_empty() && already.is_empty() {
            return Err(refusal_words(&kept));
        }
    }
    let titles: Vec<String> = changed.iter().map(|s| s.title.clone()).collect();
    let toast_message = (!changed.is_empty()).then(|| archive_toast_message(by_title.as_deref(), archived, &titles));
    let mut message = outcome_message(toast_message.as_deref(), archived, &already, &kept);
    if archived && !changed.is_empty() {
        let changed_keys: Vec<&str> = changed.iter().map(|s| s.key.as_str()).collect();
        if let Some(note) = crate::schedules::targeting_note_many(&board.schedules, &changed_keys, &crate::schedules::rule::Local) {
            message = format!("{message} {note}");
        }
    }
    Ok(ArchiveOutcome { archived, changed, already, kept, message })
}

fn refusal_words(kept: &[KeptSession]) -> String {
    match kept {
        [one] => one.why.clone(),
        many => many.iter().map(|k| k.why.as_str()).collect::<Vec<_>>().join(" "),
    }
}

fn outcome_message(toast: Option<&str>, archived: bool, already: &[ArchivedSession], kept: &[KeptSession]) -> String {
    let mut notes = Vec::new();
    if !already.is_empty() {
        let state = if archived { "already archived" } else { "not archived" };
        notes.push(format!("{} {state}", already.len()));
    }
    if !kept.is_empty() {
        notes.push(format!("{} kept", kept.len()));
    }
    if let Some(base) = toast {
        return if notes.is_empty() { base.to_string() } else { format!("{} ({}).", base.trim_end_matches('.'), notes.join(", ")) };
    }
    let already_said = match (archived, already) {
        (true, [one]) => format!("“{}” is already archived", one.title),
        (false, [one]) => format!("“{}” isn't archived", one.title),
        (true, many) => format!("{} sessions are already archived", many.len()),
        (false, many) => format!("{} sessions aren't archived", many.len()),
    };
    if kept.is_empty() {
        format!("{already_said}.")
    } else {
        format!("{already_said} ({} kept).", kept.len())
    }
}

/// How long a session's armed done-after-turn waits for its turn to end before it's dropped.
const WAIT_MS: i64 = 4 * 60 * 60 * 1000;

/// How long a finished turn armed with `done_after` (`archive: true`) is held out of Your turn
/// (`Session::reading`) while Jev reads its reply and auto-done runs: short enough that a stalled
/// worker can never hide a session permanently.
pub const HOLD_MS: i64 = 25_000;

/// How long a turn that ended waits for Jev's read before falling back to deterministic checks:
/// a read takes 1–3 seconds, and one that failed never comes.
const READ_WAIT_MS: i64 = 30_000;

/// What a session armed with `done_after` is due on the current board (`decide_entry`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// Still waiting: its turn runs, it waits at a mid-turn prompt/approval/question, it has
    /// background work or queued messages, its sent prompt hasn't started yet, or Jev's read of
    /// the finished reply is still in flight.
    Wait,
    /// Moved on (newer prompt, expired, already archived, or nothing left to close): disarm
    /// silently without showing a bounce-back note.
    Forget,
    /// Turn finished cleanly without follow-up work: end the session and, with `archive`, mark it
    /// seen and Done.
    End { archive: bool },
    /// Follow-up work was detected: disarm `done_after` and leave the session open in Your turn /
    /// Needs you with `why` explaining what stayed open.
    Keep { why: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HelperState {
    None,
    Working,
    Waiting,
}

fn helper_state(board: &Board, key: &str) -> HelperState {
    let mut seen = HashSet::from([key.to_string()]);
    let mut stack = vec![key.to_string()];
    let mut working = false;
    while let Some(parent) = stack.pop() {
        for h in crate::board::helpers_of(&board.lanes, &parent) {
            if !seen.insert(h.key.clone()) || h.archived {
                continue;
            }
            if h.waits_on_its_user() {
                return HelperState::Waiting;
            }
            if h.status == Status::Working || h.unfinished() {
                working = true;
            }
            stack.push(h.key.clone());
        }
    }
    if working { HelperState::Working } else { HelperState::None }
}

fn turn_ended_at(s: &Session) -> i64 {
    s.turn_ended.or(s.status_since).unwrap_or(s.last_activity)
}

/// Earliest turn-end timestamp that counts for `entry`: when armed, or when resumed after a
/// mid-turn prompt (`DoneAfterEntry::resumed_at`).
fn entry_floor(entry: &DoneAfterEntry) -> i64 {
    entry.at.max(entry.resumed_at.unwrap_or(0))
}

/// Whether `s` moved on to a newer prompt or turn after the one `entry` was armed for.
fn moved_on_since(s: &Session, entry: &DoneAfterEntry) -> bool {
    let floor = entry_floor(entry);
    let target_prompt = if entry.for_sent {
        entry.sent_prompt_at.or_else(|| (s.last_prompt_at > entry.prompt_at).then_some(s.last_prompt_at))
    } else {
        Some(entry.prompt_at)
    };
    if let Some(p_at) = target_prompt {
        if s.last_prompt_at > p_at {
            return true;
        }
        if let Some(came) = s.input_at.filter(|&c| c > floor.max(p_at)) {
            // Answering a mid-turn prompt (such as Codex `answers_aside`) or a mid-turn background
            // task finishing advances `input_at` without moving `last_prompt_at`. Only treat
            // `input_at` as moving on when it arrived after a watched turn already ended, or for
            // an agent-issued `session done me` (`!entry.by_user`).
            let after_turn_ended = s.turn_ended.is_some_and(|ended| ended >= floor && came > ended);
            if after_turn_ended || !entry.by_user {
                return true;
            }
        }
    }
    if !entry.for_sent || target_prompt.is_some() {
        if let Some(ended) = s.turn_ended.filter(|&e| e >= floor) {
            if s.status == Status::Working && !s.waits_in_background() && s.status_since.is_some_and(|st| st > ended) {
                return true;
            }
        }
    }
    false
}

/// Whether the turn `entry` watches is still in flight, waiting at a mid-turn prompt (approval,
/// `AskUserQuestion`, plan, held message), waiting on background work/queued prompts, or hasn't
/// appeared on the board yet.
fn still_running(s: &Session, entry: &DoneAfterEntry) -> bool {
    if s.status == Status::Working
        || s.waits_at_a_prompt()
        || s.background.is_some()
        || s.running.is_some()
        || !s.agents.is_empty()
        || s.waiting_helpers.is_some()
        || !s.queued.is_empty()
        || s.queued_at.is_some()
    {
        return true;
    }
    // A `for_sent` entry was armed for a new prompt that must advance `last_prompt_at` past
    // `entry.prompt_at`; an earlier turn ending (`turn_ended >= entry.at`) must never satisfy it.
    if entry.for_sent && entry.sent_prompt_at.is_none() && s.last_prompt_at <= entry.prompt_at {
        return true;
    }
    turn_ended_at(s) < entry_floor(entry)
}

/// Whether `s` should stay held out of Your turn (`Session::reading`) while Jev reads its
/// finished reply and auto-done runs. Returns the turn-end timestamp to hold from, or None.
pub fn holds_while_finishing(s: &Session, entry: &DoneAfterEntry, now: i64) -> Option<i64> {
    if !entry.archive || s.status != Status::Unread || s.archived || s.cut_short() || s.api_error.is_some() || s.blocked.is_some() || moved_on_since(s, entry) || still_running(s, entry) {
        return None;
    }
    let ended = turn_ended_at(s);
    (now - ended < HOLD_MS).then_some(ended)
}

fn need_reason(s: &Session) -> String {
    match s.need() {
        Some(Need::Reply) => "Its last reply asked you something",
        Some(Need::Stuck) => "It looks stuck",
        Some(Need::Input) => "A command is waiting for input",
        Some(Need::Start) => "A session it started is waiting on you",
        _ => "It is waiting on you",
    }
    .into()
}

fn unsaved_worktree(lane: Option<&Lane>) -> bool {
    let Some(lane) = lane else { return false };
    if matches!(lane.origin, Origin::Main | Origin::Folder) || lane.chats {
        return false;
    }
    let own_count = lane.sessions.iter().filter(|x| x.visitor.is_none() && !x.archived && !x.earlier && !x.unattended()).count();
    own_count == 1 && lane.git.as_ref().is_some_and(|g| g.dirty > 0 || g.unpushed.unwrap_or(0) > 0)
}

/// Follow-up work that should keep an armed session open instead of auto-marking it Done:
/// mirrors `board/standing.rs` (`standing_of`), except open PRs are allowed because pushing to an
/// open PR is a common final task and `Done` already wakes on PR news.
pub fn follow_up_reason(lane: Option<&Lane>, s: &Session) -> Option<String> {
    if s.cut_short() {
        return Some("Its turn was cut short".into());
    }
    if s.api_error.is_some() {
        return Some("Its turn ended on an API error".into());
    }
    if s.blocked.is_some() {
        return Some("Its provider’s safety filter ended its turn".into());
    }
    if crate::board::reply_asks(s) {
        return Some("Its last reply asked you something".into());
    }
    let read = s.insight.as_ref();
    match read.and_then(|i| i.ending.as_deref()) {
        Some("handoff") => return Some("Its reply left you a next step".into()),
        Some("waiting") => return Some("Its reply says it is still waiting on something".into()),
        Some("question" | "blocked") => return Some("Its last reply asked you something".into()),
        Some("report" | "offer") | None => {}
        Some(_) => return Some("Its reply left follow-up work".into()),
    }
    if read.is_some_and(|i| i.waits_until.is_some()) {
        return Some("Its reply says the work waits for a later time".into());
    }
    let landing = read.and_then(|i| i.landing.as_deref()).or_else(|| crate::insights::landing_said(s));
    match landing {
        Some("blocked") => return Some("Its reply says it is blocked".into()),
        Some("uncommitted") => return Some("Its reply says its changes aren’t committed".into()),
        Some("committed") => return Some("Its reply says its changes aren’t pushed".into()),
        _ => {}
    }
    if read.and_then(|i| i.finished).is_some_and(|p| p < crate::board::NOT_FINISHED) {
        return Some("Its reply read as not finished".into());
    }
    if unsaved_worktree(lane) {
        return Some("Its worktree has uncommitted or unpushed changes".into());
    }
    None
}

/// Evaluates a persisted `done_after` entry for session `s` (in `lane`, when on the live board)
/// at `now`, with `expects_jev` saying whether a decision model is expected to read this session.
pub fn decide_entry(board: &Board, lane: Option<&Lane>, s: &Session, entry: &DoneAfterEntry, now: i64, expects_jev: bool) -> Decision {
    if now - entry.at > WAIT_MS || (s.archived && (!s.live || entry.archive)) || (!s.live && !entry.archive) || moved_on_since(s, entry) {
        return Decision::Forget;
    }
    if still_running(s, entry) {
        return Decision::Wait;
    }
    match s.status {
        Status::Needs => {
            return if entry.archive { Decision::Keep { why: need_reason(s) } } else { Decision::Forget };
        }
        Status::Error => {
            let why = if s.cut_short() { "Its turn was cut short" } else { "It stopped on an error" };
            return if entry.archive { Decision::Keep { why: why.into() } } else { Decision::Forget };
        }
        Status::Unread | Status::Idle | Status::Stopped => {}
        Status::Working => return Decision::Wait,
    }
    if s.api_error.is_some() {
        return if entry.archive { Decision::Keep { why: "Its turn ended on an API error".into() } } else { Decision::Forget };
    }
    if s.blocked.is_some() {
        return if entry.archive { Decision::Keep { why: "Its provider’s safety filter ended its turn".into() } } else { Decision::Forget };
    }
    if !entry.archive {
        return if s.live { Decision::End { archive: false } } else { Decision::Forget };
    }
    match helper_state(board, &s.key) {
        HelperState::Working => return Decision::Wait,
        HelperState::Waiting => return Decision::Keep { why: "A helper it started is waiting on you".into() },
        HelperState::None => {}
    }
    let read = s.insight.as_ref().is_some_and(|i| i.asks_you.is_some());
    let ended = turn_ended_at(s);
    if expects_jev && !read && now - ended < READ_WAIT_MS && crate::insights::ask(s, now).is_some() {
        return Decision::Wait;
    }
    if let Some(why) = follow_up_reason(lane, s) {
        return Decision::Keep { why };
    }
    Decision::End { archive: true }
}

/// Sessions whose `end_after_turn` is currently running on a background thread, so two boards
/// published back-to-back never end the same session twice.
fn underway() -> &'static Mutex<HashSet<String>> {
    static UNDERWAY: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    UNDERWAY.get_or_init(Default::default)
}

struct Claim(String);

impl Drop for Claim {
    fn drop(&mut self) {
        if let Ok(mut u) = underway().lock() {
            u.remove(&self.0);
        }
    }
}

fn claim(key: &str) -> Option<Claim> {
    underway().lock().ok()?.insert(key.to_string()).then(|| Claim(key.to_string()))
}

/// A session to end once its turn ends: when it asked, and whether its user asked it to close,
/// so it's archived too (`--archive`). Kept for unit tests and `Waiting` poisoning isolation.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Asked {
    at: i64,
    archive: bool,
}

/// Legacy in-memory waiting set (kept alongside persisted `SeenState::done_after` for unit tests
/// and `serve.rs` supervisor poisoning checks).
#[derive(Debug, Default)]
pub struct Waiting {
    asked: HashMap<String, Asked>,
}

/// A session whose turn has ended, to end now.
#[derive(Debug, Clone, PartialEq)]
pub struct Due {
    pub key: String,
    /// Mark it seen and archive it too, its user having asked it to close.
    pub archive: bool,
}

impl Waiting {
    /// `key` asked at `at` (ms) to be ended once its turn ends, and archived with `archive`.
    #[cfg(test)]
    pub fn ask(&mut self, key: &str, at: i64, archive: bool) {
        self.asked.insert(key.to_string(), Asked { at, archive });
    }

    #[cfg(test)]
    pub fn due(&mut self, board: &Board, now: i64, jev: bool) -> Vec<Due> {
        self.due_with(board, &crate::archived::ArchivedIndex::default(), now, jev)
    }

    /// Evaluates in-memory `Waiting` entries using `decide_entry` so legacy tests and persisted
    /// state follow identical rules.
    pub fn due_with(&mut self, board: &Board, archived: &crate::archived::ArchivedIndex, now: i64, jev: bool) -> Vec<Due> {
        let mut out = Vec::new();
        self.asked.retain(|key, &mut Asked { at, archive }| {
            let found = board.session(key).map(|(l, s)| (Some(l), s)).or_else(|| archived.get(key).map(|(_, s)| (None, s)));
            let Some((lane, s)) = found else { return false };
            let entry = DoneAfterEntry { at, archive, by_user: false, prompt_at: at, ..Default::default() };
            match decide_entry(board, lane, s, &entry, now, jev) {
                Decision::Wait => true,
                Decision::Forget | Decision::Keep { .. } => false,
                Decision::End { archive } => {
                    out.push(Due { key: key.clone(), archive });
                    false
                }
            }
        });
        out.sort_by(|a, b| a.key.cmp(&b.key));
        out
    }
}

fn waiting() -> &'static Mutex<Waiting> {
    static WAITING: OnceLock<Mutex<Waiting>> = OnceLock::new();
    WAITING.get_or_init(Default::default)
}

const POISONED_MSG: &str = "The agentdone automation stopped after an internal error (its state was left inconsistent). Quitting Codealong and its server starts it afresh.";

fn expects_jev_for(board: &Board, lane: Option<&Lane>, s: &Session) -> bool {
    let Ok(cfg) = crate::config::current() else { return false };
    if !cfg.decisions.sessions {
        return false;
    }
    lane.is_some_and(|l| crate::decisions::of_session(&cfg, &board.lanes, l, s).is_some())
}

/// The sessions to end now from the legacy `Waiting` map, as `board` + `archived` show them at `now`.
fn due_on(waiting: &Mutex<Waiting>, board: &Board, archived: &crate::archived::ArchivedIndex, now: i64) -> Result<Vec<Due>, String> {
    let mut w = waiting.lock().map_err(|_| POISONED_MSG.to_string())?;
    if w.asked.is_empty() {
        return Ok(Vec::new());
    }
    let jev = crate::config::current().is_ok_and(|c| c.decisions.sessions);
    Ok(w.due_with(board, archived, now, jev))
}

fn spawn_end(engine: &Handle, key: String, archive: bool, guard: Claim) {
    let engine = engine.clone();
    let label = key.clone();
    crate::throttle::background(
        "codealong-agentdone-end",
        move || {
            let _guard = guard;
            match crate::actions::end_after_turn(&engine, &key, archive) {
                Ok(said) => eprintln!("Ended {key} once its turn did: {said}"),
                Err(e) => eprintln!("Couldn't end {key} once its turn did: {e}"),
            }
        },
        move |went| {
            if went.is_none() {
                eprintln!("Couldn't end {label} once its turn did: worker stopped unexpectedly");
            }
        },
    );
}

/// Disarms a pending `for_sent` `done_after` entry on `key` (one whose sent prompt has not landed
/// on the board yet) when a queued prompt is withdrawn via `unqueue`.
pub(crate) fn disarm_unqueued_done_after(engine: &Handle, key: &str) {
    if engine.done_after_entries().get(key).is_some_and(|e| e.for_sent && e.sent_prompt_at.is_none()) {
        engine.clear_done_after(key);
    }
}

/// Ends the sessions due now, as `board` shows them at `now`: from each board the engine
/// publishes (serve.rs), and on `spawn`'s clock. Each on a thread of its own: closing a terminal
/// takes a moment. Taken off the queue (or claimed in `underway`) so two boards never end one
/// twice. Returns `Err` if the waiting mutex is poisoned so `automate::Supervisor` keeps the
/// outage visible instead of clearing it.
pub fn end_due(engine: &Handle, board: &Board, now: i64) -> Result<(), String> {
    end_due_on(waiting(), engine, board, now)
}

pub(crate) fn end_due_on(waiting: &Mutex<Waiting>, engine: &Handle, board: &Board, now: i64) -> Result<(), String> {
    let (snap_board, snap_archived, entries) = engine.try_done_after_snapshot().map_err(|e| e.to_string())?;
    if snap_board.rev > 0 && snap_board.rev >= board.rev {
        return end_due_with(waiting, engine, &snap_board, &snap_archived, &entries, now.max(snap_board.generated_at));
    }
    let empty = crate::archived::ArchivedIndex::default();
    let archived = if snap_board.rev == board.rev { &*snap_archived } else { &empty };
    end_due_with(waiting, engine, board, archived, &entries, now)
}

pub(crate) fn end_due_with(
    waiting: &Mutex<Waiting>,
    engine: &Handle,
    board: &Board,
    archived: &crate::archived::ArchivedIndex,
    entries: &HashMap<String, DoneAfterEntry>,
    now: i64,
) -> Result<(), String> {
    for Due { key, archive } in due_on(waiting, board, archived, now)? {
        if let Some(guard) = claim(&key) {
            spawn_end(engine, key, archive, guard);
        }
    }
    if entries.is_empty() {
        return Ok(());
    }
    let mut keys: Vec<String> = entries.keys().cloned().collect();
    keys.sort();
    for key in keys {
        let Some(entry) = entries.get(&key) else { continue };
        let found = board.session(&key).map(|(l, s)| (Some(l), s)).or_else(|| archived.get(&key).map(|(_, s)| (None, s)));
        let Some((lane, s)) = found else {
            engine.clear_done_after(&key);
            continue;
        };
        let expects_jev = expects_jev_for(board, lane, s);
        match decide_entry(board, lane, s, entry, now, expects_jev) {
            Decision::Wait => {}
            Decision::Forget => {
                engine.clear_done_after(&key);
            }
            Decision::Keep { why } => {
                engine.set_done_after_kept(&key, Some(DoneAfterKept { at: now, why }));
            }
            Decision::End { archive } => {
                if let Some(guard) = claim(&key) {
                    spawn_end(engine, key, archive, guard);
                }
            }
        }
    }
    Ok(())
}

/// How often the clock looks while a session waits to be ended.
const LOOK_EVERY: std::time::Duration = std::time::Duration::from_secs(5);

/// Looks at the sessions waiting to be ended on a clock of its own, beside the boards the engine
/// publishes: a turn waiting on Jev's read falls back to deterministic checks once the read is
/// overdue (`READ_WAIT_MS`), and a read that failed changes nothing on the board until something
/// else does.
pub fn spawn(engine: Handle) {
    let started = std::thread::Builder::new().name("codealong-agentdone".into()).spawn(move || loop {
        std::thread::sleep(LOOK_EVERY);
        let has_legacy = match waiting().lock() {
            Ok(w) => !w.asked.is_empty(),
            Err(_) => {
                engine.automation_fault("agentdone", Some(POISONED_MSG.to_string()));
                continue;
            }
        };
        if !has_legacy && engine.done_after_entries().is_empty() {
            continue;
        }
        match engine.try_done_after_snapshot() {
            Ok((board, archived, entries)) => {
                if let Err(why) = end_due_with(waiting(), &engine, &board, &archived, &entries, now_ms()) {
                    engine.automation_fault("agentdone", Some(why));
                }
            }
            Err(e) => engine.automation_fault("agentdone", Some(e.to_string())),
        }
    });
    if let Err(e) = started {
        eprintln!("codealong: a session waiting on Jev's read to be archived waits until the board changes: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::SessionOrigin;

    const NOW: i64 = 1_000_000_000;

    fn session(key: &str, status: Status) -> Session {
        Session { status, status_since: Some(NOW - 60_000), last_activity: NOW - 60_000, ..crate::fixtures::session(key) }
    }

    fn board(sessions: Vec<Session>) -> Board {
        let mut b = Board::default();
        b.lanes = vec![crate::fixtures::lane("/work", sessions)];
        b
    }

    fn origin(by: &str, how: OriginHow) -> Option<SessionOrigin> {
        Some(SessionOrigin { key: by.into(), how })
    }

    /// A bot files a helper once it has read its reply, and its user's feedback comes after: its
    /// next message brings the helper back. Not one its user marked done or archived, another
    /// session's, nor one whose days are up.
    #[test]
    fn a_helper_its_starter_marked_done_comes_back_for_that_one_alone() {
        let done = crate::model::DoneKept { at: NOW - 60_000, until: NOW + 60_000, by_starter: true, ..Default::default() };
        let mut helper = session("helper", Status::Stopped);
        helper.archived = true;
        helper.done = Some(done.clone());
        // One the bot's session before this one started, which works for this one now.
        helper.origin = origin("bot-1", OriginHow::Started);
        helper.helper = Some(crate::model::Helper { parent: Some("bot-2".into()), report: true, ..Default::default() });
        assert!(comes_back_for(&helper, "bot-2", NOW));
        assert!(!comes_back_for(&helper, "someone-else", NOW));

        let by_you = Session { done: Some(crate::model::DoneKept { by_starter: false, ..done.clone() }), ..helper.clone() };
        assert!(!comes_back_for(&by_you, "bot-2", NOW), "its user marked it done");
        assert!(!comes_back_for(&Session { done: None, ..helper.clone() }, "bot-2", NOW), "its user archived it");
        assert!(!comes_back_for(&helper, "bot-2", NOW + 60_000), "its days are up: Archived");
        let held = Session { done: Some(crate::model::DoneKept { waits: true, ..done }), ..helper.clone() };
        assert!(comes_back_for(&held, "bot-2", NOW + 60_000), "its worktree is still there");
        assert!(!comes_back_for(&Session { archived: false, done: None, ..helper }, "bot-2", NOW), "it's back already");
    }

    #[test]
    fn an_agent_marks_done_only_its_own_session_and_the_ones_it_started() {
        let me = session("me", Status::Working);
        let mut started = session("started", Status::Unread);
        started.origin = origin("me", OriginHow::Started);
        let mut forked = session("forked", Status::Idle);
        forked.origin = origin("me", OriginHow::Fork);
        let mut theirs = session("theirs", Status::Idle);
        theirs.origin = origin("other", OriginHow::Started);
        let mut adopted = session("adopted", Status::Idle);
        adopted.origin = origin("old-boss", OriginHow::Started);
        adopted.helper = Some(crate::model::Helper { parent: Some("me".into()), ..Default::default() });
        let b = board(vec![me.clone(), started.clone(), forked.clone(), theirs.clone(), adopted.clone()]);

        assert_eq!(may(&b, Some("me"), &me), Ok(Whose::Own));
        assert_eq!(may(&b, Some("me"), &started), Ok(Whose::Started));
        assert_eq!(may(&b, Some("me"), &adopted), Ok(Whose::Started));
        // A fork of it may be one you made, and another session's is that session's.
        for s in [&forked, &theirs] {
            assert!(may(&b, Some("me"), s).unwrap_err().contains("its user's to mark done"), "{}", s.key);
        }
        assert!(may(&b, None, &started).unwrap_err().contains("isn't running in one"));
        // Never one working or waiting on you, though it started it.
        let mut busy = started.clone();
        busy.status = Status::Working;
        assert!(may(&b, Some("me"), &busy).unwrap_err().contains("still working"));
        for status in [Status::Needs, Status::Error] {
            let mut waits = started.clone();
            waits.status = status;
            assert!(may(&b, Some("me"), &waits).unwrap_err().contains("waiting on its user"), "{status:?}");
        }
        // But a helper its provider's safety filter stopped is, which no answer of yours takes on.
        let mut blocked = adopted.clone();
        blocked.status = Status::Error;
        blocked.blocked = Some(crate::model::Blocked { at: 1, by: Some("Google".into()), said: "Blocked.".into() });
        assert_eq!(may(&b, Some("me"), &blocked), Ok(Whose::Started));
        blocked.helper = None;
        assert!(may(&b, Some("me"), &Session { origin: started.origin.clone(), ..blocked }).unwrap_err().contains("waiting on its user"));
        // Nor one stopped on its account's sign-in, whose turn didn't end.
        let mut signed_out = started.clone();
        signed_out.status = Status::Idle;
        signed_out.signed_out = Some(crate::model::SignedOut { at: 1, said: "OAuth token revoked · Please run /login".into(), continues: true, ..Default::default() });
        assert!(may(&b, Some("me"), &signed_out).unwrap_err().contains("waiting on its user"));
    }

    #[test]
    fn its_own_session_ends_once_its_turn_has() {
        let asked = NOW - 30_000;
        let mut w = Waiting::default();
        let ended = |status: Status, since: i64, asks: bool| {
            let mut s = session("me", status);
            s.status_since = Some(since);
            s.asks = asks;
            board(vec![s])
        };
        w.ask("me", asked, false);
        // Still in its turn, at a call it waits on you to allow too, or the board not caught up.
        assert!(w.due(&ended(Status::Working, NOW - 60_000, false), NOW, false).is_empty());
        assert!(w.due(&ended(Status::Needs, NOW - 10_000, false), NOW, false).is_empty());
        assert!(w.due(&ended(Status::Idle, asked - 1, false), NOW, false).is_empty());
        // Its turn ended: once.
        assert_eq!(w.due(&ended(Status::Unread, NOW - 10_000, false), NOW, false), [Due { key: "me".into(), archive: false }]);
        assert!(w.due(&ended(Status::Unread, NOW - 10_000, false), NOW, false).is_empty());

        // A turn that ended asking you something, or failed, is left as it is, and forgotten.
        for (status, asks) in [(Status::Needs, true), (Status::Error, false)] {
            w.ask("me", asked, false);
            assert!(w.due(&ended(status, NOW - 10_000, asks), NOW, false).is_empty(), "{status:?}");
            assert!(w.due(&ended(Status::Unread, NOW - 5_000, false), NOW, false).is_empty(), "{status:?} is forgotten");
        }
        // As is one that waited too long, or is gone.
        w.ask("me", asked, false);
        assert!(w.due(&ended(Status::Working, NOW, false), asked + WAIT_MS + 1, false).is_empty());
        assert!(w.due(&ended(Status::Unread, NOW, false), NOW, false).is_empty());
        w.ask("me", asked, false);
        assert!(w.due(&board(vec![]), NOW, false).is_empty());
        assert!(w.due(&ended(Status::Unread, NOW, false), NOW, false).is_empty());
    }

    /// A session whose turn ended at NOW - 10 s, replying `reply`, `change`d.
    fn ended_with(status: Status, reply: &str, change: impl FnOnce(&mut Session)) -> Board {
        let mut s = session("me", status);
        s.status_since = Some(NOW - 10_000);
        s.last_activity = NOW - 10_000;
        s.reply_tail = Some(reply.into());
        change(&mut s);
        board(vec![s])
    }

    fn due(key: &str, archive: bool) -> Vec<Due> {
        vec![Due { key: key.into(), archive }]
    }

    #[test]
    fn one_its_user_asked_to_close_is_archived_once_its_turn_ends_unless_it_asks_them_something() {
        let asked = NOW - 30_000;
        let done = "Deleted the branch; this session closes now.";
        let mut w = Waiting::default();
        w.ask("me", asked, true);
        // Still in the turn it asked in.
        assert!(w.due(&ended_with(Status::Working, done, |s| s.status_since = Some(asked - 60_000)), NOW, false).is_empty());
        assert_eq!(w.due(&ended_with(Status::Unread, done, |_| {}), NOW, false), due("me", true));
        // Asked again without it before its turn ends, it's left for its user to read.
        w.ask("me", asked, true);
        w.ask("me", asked, false);
        assert_eq!(w.due(&ended_with(Status::Idle, done, |_| {}), NOW, false), due("me", false));
        // A turn that ended asking its user something, or failed, is neither ended nor archived.
        for (status, asks) in [(Status::Needs, true), (Status::Error, false)] {
            w.ask("me", asked, true);
            assert!(w.due(&ended_with(status, done, |s| s.asks = asks), NOW, false).is_empty(), "{status:?}");
            assert!(w.due(&ended_with(Status::Unread, done, |_| {}), NOW, false).is_empty(), "{status:?} is forgotten");
        }
        // A reply that may ask something, or a turn its harness cut short, stays open (neither
        // ended nor archived) so its user can follow up without reopening the terminal.
        let cut_short: [(&str, &str, fn(&mut Session)); 4] = [
            ("asks", "Want me to remove the worktree too?", |_| {}),
            ("asks in Markdown, with more after", "**Should I keep the worktree?** It has no changes.", |_| {}),
            ("connection lost", done, |s| s.connection_lost = Some(Default::default())),
            ("cut off", done, |s| s.cut_off = Some(NOW - 10_000)),
        ];
        for (what, reply, change) in cut_short {
            w.ask("me", asked, true);
            assert!(w.due(&ended_with(Status::Unread, reply, change), NOW, false).is_empty(), "{what}");
        }
    }

    /// Its user wrote to it once its turn had ended, before Jev's read came, or another turn of
    /// its began: what it asked was about a turn that's over, and the next is theirs.
    #[test]
    fn one_that_moved_on_since_it_asked_is_forgotten() {
        let asked = NOW - 30_000;
        let reply = "Deleted the branch; the worktree is next";
        let moved_on: [(&str, fn(&mut Session)); 3] = [
            ("a prompt", |s| s.last_prompt_at = NOW - 5_000),
            ("another session's message", |s| s.input_at = Some(NOW - 5_000)),
            ("a turn after the one it asked in", |s| {
                s.turn_ended = Some(NOW - 10_000);
                s.status = Status::Working;
                s.status_since = Some(NOW - 5_000);
            }),
        ];
        for (what, change) in moved_on {
            let mut w = Waiting::default();
            w.ask("me", asked, true);
            // Its turn ended, and Jev hasn't read it yet.
            assert!(w.due(&ended_with(Status::Unread, reply, |_| {}), NOW, true).is_empty(), "{what}");
            assert!(w.due(&ended_with(Status::Unread, reply, change), NOW, true).is_empty(), "{what}");
            // The turn that came of it ends, read as asking nothing: it isn't ended for the ask.
            let read = |s: &mut Session| s.insight = Some(crate::model::SessionInsight { asks_you: Some(0.0), ..Default::default() });
            assert!(w.due(&ended_with(Status::Unread, reply, read), NOW + 60_000, true).is_empty(), "{what}");
        }
    }

    #[test]
    fn with_jev_on_it_waits_for_jevs_read_of_the_reply_before_archiving() {
        let asked = NOW - 30_000;
        let reply = "Deleted the branch; the worktree is next";
        let read = |asks_you: f64| move |s: &mut Session| s.insight = Some(crate::model::SessionInsight { asks_you: Some(asks_you), ..Default::default() });
        let mut w = Waiting::default();
        w.ask("me", asked, true);
        // Not read yet: it waits, and goes once Jev says it asks nothing.
        assert!(w.due(&ended_with(Status::Unread, reply, |_| {}), NOW, true).is_empty());
        assert_eq!(w.due(&ended_with(Status::Unread, reply, read(0.05)), NOW, true), due("me", true));
        // Jev's read wins over the question mark both ways, at Close idle sessions' bar.
        w.ask("me", asked, true);
        assert!(w.due(&ended_with(Status::Unread, reply, read(0.4)), NOW, true).is_empty());
        w.ask("me", asked, true);
        assert_eq!(w.due(&ended_with(Status::Unread, "Done. Anything else?", read(0.1)), NOW, true), due("me", true));
        // A read that never comes: the question mark decides once the wait is over.
        w.ask("me", asked, true);
        assert!(w.due(&ended_with(Status::Unread, reply, |_| {}), NOW + READ_WAIT_MS - 10_001, true).is_empty());
        assert_eq!(w.due(&ended_with(Status::Unread, reply, |_| {}), NOW + READ_WAIT_MS, true), due("me", true));
        // Jev doesn't read a helper's reply, so there's nothing to wait for.
        w.ask("me", asked, true);
        let helps = |s: &mut Session| s.helper = Some(crate::model::Helper { parent: Some("other".into()), ..Default::default() });
        assert_eq!(w.due(&ended_with(Status::Unread, reply, helps), NOW, true), due("me", true));
    }

    #[test]
    fn decide_entry_catches_follow_up_signals_and_allows_clean_endings() {
        let asked = NOW - 30_000;
        let entry = DoneAfterEntry { at: asked, archive: true, by_user: true, prompt_at: asked - 60_000, ..Default::default() };
        let clean = |ending: Option<&str>, landing: Option<&str>, finished: Option<f64>| {
            let mut s = session("me", Status::Unread);
            s.status_since = Some(NOW - 10_000);
            s.turn_ended = Some(NOW - 10_000);
            s.last_activity = NOW - 10_000;
            s.last_prompt_at = asked - 60_000;
            s.reply_tail = Some("Merged #1905 and cleaned up.".into());
            s.insight = Some(crate::model::SessionInsight {
                asks_you: Some(0.02),
                ending: ending.map(String::from),
                landing: landing.map(String::from),
                finished,
                ..Default::default()
            });
            s
        };
        let eval = |s: Session, origin: Origin, dirty: u32, unpushed: Option<u32>| {
            let mut lane = crate::fixtures::lane("/work/wt", vec![s.clone()]);
            lane.origin = origin;
            lane.git = Some(crate::model::GitInfo { dirty, unpushed, ..Default::default() });
            let b = Board { lanes: vec![lane.clone()], ..Board::default() };
            decide_entry(&b, Some(&lane), &s, &entry, NOW, true)
        };

        // Report and offer with finished >= 0.5 mark done (pushed to an open PR too).
        assert_eq!(eval(clean(Some("report"), Some("landed"), Some(0.95)), Origin::ClaudeApp, 0, Some(0)), Decision::End { archive: true });
        assert_eq!(eval(clean(Some("offer"), Some("pushed"), Some(0.85)), Origin::ClaudeApp, 0, Some(0)), Decision::End { archive: true });

        // Handoff, waiting, waits_until, not-landed, not-finished, and unsaved isolated worktree all bounce back.
        assert!(matches!(eval(clean(Some("handoff"), Some("landed"), Some(0.9)), Origin::ClaudeApp, 0, Some(0)), Decision::Keep { why } if why.contains("next step")));
        assert!(matches!(eval(clean(Some("waiting"), None, Some(0.9)), Origin::ClaudeApp, 0, Some(0)), Decision::Keep { why } if why.contains("still waiting")));
        let mut deferred = clean(Some("report"), None, Some(0.9));
        deferred.insight.as_mut().unwrap().waits_until = Some(NOW + 86_400_000);
        assert!(matches!(eval(deferred, Origin::ClaudeApp, 0, Some(0)), Decision::Keep { why } if why.contains("later time")));
        assert!(matches!(eval(clean(Some("report"), Some("uncommitted"), Some(0.9)), Origin::ClaudeApp, 0, Some(0)), Decision::Keep { why } if why.contains("committed")));
        assert!(matches!(eval(clean(Some("report"), Some("committed"), Some(0.9)), Origin::ClaudeApp, 0, Some(0)), Decision::Keep { why } if why.contains("pushed")));
        assert!(matches!(eval(clean(Some("report"), Some("blocked"), Some(0.9)), Origin::ClaudeApp, 0, Some(0)), Decision::Keep { why } if why.contains("blocked")));
        assert!(matches!(eval(clean(Some("report"), Some("landed"), Some(0.3)), Origin::ClaudeApp, 0, Some(0)), Decision::Keep { why } if why.contains("not finished")));
        // Isolated worktree with dirty/unpushed changes bounces; main checkout does not.
        assert!(matches!(eval(clean(Some("report"), Some("landed"), Some(0.95)), Origin::ClaudeApp, 2, Some(0)), Decision::Keep { why } if why.contains("worktree")));
        assert!(matches!(eval(clean(Some("report"), Some("landed"), Some(0.95)), Origin::ClaudeApp, 0, Some(1)), Decision::Keep { why } if why.contains("worktree")));
        assert_eq!(eval(clean(Some("report"), Some("landed"), Some(0.95)), Origin::Main, 3, Some(2)), Decision::End { archive: true });

        // Mid-turn tool approval / AskUserQuestion stays armed and waits; post-turn Reply or Stuck
        // bounces back; resuming on the first turn (turn_ended == None) does NOT falsely mark as moved-on.
        let mut approval = session("me", Status::Needs);
        approval.excerpt = Some("Allow Bash".into());
        approval.last_prompt_at = asked - 60_000;
        approval.status_since = Some(NOW - 5_000);
        assert_eq!(eval(approval, Origin::ClaudeApp, 0, Some(0)), Decision::Wait);
        let mut question = session("me", Status::Needs);
        question.excerpt = Some(format!("{}Which branch?", crate::model::ASKS_YOU));
        question.last_prompt_at = asked - 60_000;
        question.status_since = Some(NOW - 5_000);
        assert_eq!(eval(question, Origin::ClaudeApp, 0, Some(0)), Decision::Wait);
        let mut reply_asks = session("me", Status::Needs);
        reply_asks.asks = true;
        reply_asks.last_prompt_at = asked - 60_000;
        reply_asks.status_since = Some(NOW - 5_000);
        assert!(matches!(eval(reply_asks, Origin::ClaudeApp, 0, Some(0)), Decision::Keep { why } if why.contains("asked you")));
        let mut stuck = session("me", Status::Needs);
        stuck.stalled_since = Some(NOW - 120_000);
        stuck.last_prompt_at = asked - 60_000;
        stuck.status_since = Some(NOW - 5_000);
        assert!(matches!(eval(stuck, Origin::ClaudeApp, 0, Some(0)), Decision::Keep { why } if why.contains("stuck")));
        let mut resumed_first_turn = session("me", Status::Working);
        resumed_first_turn.last_prompt_at = asked - 60_000;
        resumed_first_turn.turn_ended = None;
        resumed_first_turn.status_since = Some(NOW - 2_000);
        assert_eq!(eval(resumed_first_turn, Origin::ClaudeApp, 0, Some(0)), Decision::Wait);
    }

    #[test]
    fn for_sent_waits_for_the_sent_prompt_and_holds_while_finishing() {
        let prompt_before = NOW - 120_000;
        let armed_at = NOW - 30_000;
        let mut entry = DoneAfterEntry { at: armed_at, archive: true, by_user: true, for_sent: true, prompt_at: prompt_before, ..Default::default() };

        // Before the sent prompt reaches the harness, the old Unread turn must neither end nor hold.
        let mut old = session("me", Status::Unread);
        old.last_prompt_at = prompt_before;
        old.status_since = Some(NOW - 90_000);
        old.turn_ended = Some(NOW - 90_000);
        old.last_activity = NOW - 90_000;
        let b_old = board(vec![old.clone()]);
        assert_eq!(decide_entry(&b_old, b_old.lanes.first(), &old, &entry, NOW, false), Decision::Wait);
        assert_eq!(holds_while_finishing(&old, &entry, NOW), None);

        // Once the sent prompt lands and finishes, it holds out of Your turn within HOLD_MS and ends cleanly.
        let sent_at = NOW - 25_000;
        entry.sent_prompt_at = Some(sent_at);
        let mut finished = session("me", Status::Unread);
        finished.last_prompt_at = sent_at;
        finished.status_since = Some(NOW - 2_000);
        finished.turn_ended = Some(NOW - 2_000);
        finished.last_activity = NOW - 2_000;
        finished.reply_tail = Some("Merged and cleaned up.".into());
        let b_done = board(vec![finished.clone()]);
        assert_eq!(holds_while_finishing(&finished, &entry, NOW), Some(NOW - 2_000));
        assert_eq!(holds_while_finishing(&finished, &entry, NOW + HOLD_MS), None);
        assert_eq!(decide_entry(&b_done, b_done.lanes.first(), &finished, &entry, NOW, false), Decision::End { archive: true });

        // If the user sends another prompt after that in the terminal, it forgets silently.
        let mut newer = finished;
        newer.last_prompt_at = NOW - 1_000;
        let b_newer = board(vec![newer.clone()]);
        assert_eq!(decide_entry(&b_newer, b_newer.lanes.first(), &newer, &entry, NOW, false), Decision::Forget);
    }

    #[test]
    fn a_turn_a_safety_filter_ended_keeps_its_session_open() {
        let entry = DoneAfterEntry { at: NOW - 30_000, archive: true, by_user: false, prompt_at: NOW - 90_000, ..Default::default() };
        let blocked = Some(crate::model::Blocked { at: NOW - 5_000, by: Some("Anthropic".into()), said: "Opus 5.6 can't help with this.".into() });
        let s = Session { last_prompt_at: NOW - 90_000, status_since: Some(NOW - 5_000), turn_ended: Some(NOW - 5_000), last_activity: NOW - 5_000, blocked, ..session("me", Status::Unread) };
        let b = board(vec![s.clone()]);
        assert_eq!(holds_while_finishing(&s, &entry, NOW), None);
        assert!(matches!(decide_entry(&b, b.lanes.first(), &s, &entry, NOW, false), Decision::Keep { why } if why.contains("safety filter")));
    }

    #[test]
    fn api_error_on_unread_turn_keeps_session_open_without_jev() {
        let asked = NOW - 30_000;
        let entry = DoneAfterEntry { at: asked, archive: true, by_user: false, prompt_at: asked - 60_000, ..Default::default() };
        let mut s = session("me", Status::Unread);
        s.last_prompt_at = asked - 60_000;
        s.status_since = Some(NOW - 5_000);
        s.turn_ended = Some(NOW - 5_000);
        s.last_activity = NOW - 5_000;
        s.reply_tail = Some("API Error: 529 Overloaded".into());
        s.api_error = Some(crate::model::ApiError { at: NOW - 5_000, said: "529 Overloaded".into() });
        let b = board(vec![s.clone()]);

        // Must never be held out of Your turn or archived (with or without Jev enabled).
        assert_eq!(holds_while_finishing(&s, &entry, NOW), None);
        assert!(matches!(decide_entry(&b, b.lanes.first(), &s, &entry, NOW, false), Decision::Keep { why } if why.contains("API error")));
        assert!(matches!(decide_entry(&b, b.lanes.first(), &s, &entry, NOW, true), Decision::Keep { why } if why.contains("API error")));
    }

    #[test]
    fn withdrawn_queued_prompt_never_archives_earlier_turn_and_unqueue_disarms() {
        let prompt_before = NOW - 120_000;
        let armed_at = NOW - 30_000;
        let entry = DoneAfterEntry { at: armed_at, archive: true, by_user: true, for_sent: true, prompt_at: prompt_before, ..Default::default() };

        // Turn 1 finishes AFTER armed_at while the queued prompt was withdrawn so last_prompt_at
        // never advanced: must neither hold nor mark the earlier turn Done.
        let mut earlier = session("me", Status::Unread);
        earlier.last_prompt_at = prompt_before;
        earlier.status_since = Some(NOW - 5_000);
        earlier.turn_ended = Some(NOW - 5_000);
        earlier.last_activity = NOW - 5_000;
        earlier.reply_tail = Some("Finished earlier turn.".into());
        let b = board(vec![earlier.clone()]);
        assert_eq!(holds_while_finishing(&earlier, &entry, NOW), None);
        assert_eq!(decide_entry(&b, b.lanes.first(), &earlier, &entry, NOW, false), Decision::Wait);

        // Disarming on unqueue clears a pending `for_sent` entry, while leaving an already-started
        // entry armed.
        let handle = Handle::for_tests_done_after_loop(b, |_, _| {});
        assert!(handle.set_done_after("me", Some(entry.clone())).is_some());
        assert!(handle.done_after_entries().contains_key("me"));
        disarm_unqueued_done_after(&handle, "me");
        // Wait for the fire-and-forget clear to land by issuing a round-trip on another key.
        let _ = handle.set_done_after("sync", None);
        assert!(!handle.done_after_entries().contains_key("me"));

        let mut started = entry;
        started.sent_prompt_at = Some(NOW - 10_000);
        assert!(handle.set_done_after("me", Some(started)).is_some());
        disarm_unqueued_done_after(&handle, "me");
        let _ = handle.set_done_after("sync", None);
        assert!(handle.done_after_entries().contains_key("me"));
    }

    #[test]
    fn answering_codex_mid_turn_question_with_newer_input_at_stays_armed_and_ends_done() {
        let prompt_at = NOW - 120_000;
        let armed_at = NOW - 60_000;
        let entry = DoneAfterEntry { at: armed_at, archive: true, by_user: true, prompt_at, ..Default::default() };

        // Timeline A: Codex asks a question mid-turn while the turn is open, user answers
        // (advancing `input_at` while keeping `last_prompt_at`), then the turn finishes cleanly.
        let mut asking = session("me", Status::Needs);
        asking.last_prompt_at = prompt_at;
        asking.excerpt = Some(format!("{}Which branch?", crate::model::ASKS_YOU));
        asking.status_since = Some(NOW - 40_000);
        let b_ask = board(vec![asking.clone()]);
        assert_eq!(decide_entry(&b_ask, b_ask.lanes.first(), &asking, &entry, NOW, false), Decision::Wait);

        let mut answered_working = session("me", Status::Working);
        answered_working.last_prompt_at = prompt_at;
        answered_working.input_at = Some(NOW - 20_000);
        answered_working.status_since = Some(NOW - 20_000);
        let b_work = board(vec![answered_working.clone()]);
        assert_eq!(decide_entry(&b_work, b_work.lanes.first(), &answered_working, &entry, NOW, false), Decision::Wait);

        let mut finished = session("me", Status::Unread);
        finished.last_prompt_at = prompt_at;
        finished.input_at = Some(NOW - 20_000);
        finished.turn_ended = Some(NOW - 5_000);
        finished.status_since = Some(NOW - 5_000);
        finished.last_activity = NOW - 5_000;
        finished.reply_tail = Some("Merged and cleaned up.".into());
        let b_done = board(vec![finished.clone()]);
        assert_eq!(decide_entry(&b_done, b_done.lanes.first(), &finished, &entry, NOW, false), Decision::End { archive: true });

        // Timeline B: Codex `asked_aside` where `turn_ended` advanced while the question was open,
        // tracked through `SeenState::note_done_after_prompt_wait`.
        let mut seen = crate::state::SeenState::default();
        assert!(seen.set_done_after("me", Some(entry)));
        assert!(seen.note_done_after_prompt_wait("me", true, 0));
        assert!(seen.note_done_after_prompt_wait("me", false, NOW - 20_000));
        let tracked = seen.done_after_of("me").unwrap().clone();
        let mut resumed_working = session("me", Status::Working);
        resumed_working.last_prompt_at = prompt_at;
        resumed_working.turn_ended = Some(NOW - 40_000);
        resumed_working.input_at = Some(NOW - 20_000);
        resumed_working.status_since = Some(NOW - 20_000);
        let b_resumed = board(vec![resumed_working.clone()]);
        assert_eq!(decide_entry(&b_resumed, b_resumed.lanes.first(), &resumed_working, &tracked, NOW, false), Decision::Wait);
        assert_eq!(decide_entry(&b_done, b_done.lanes.first(), &finished, &tracked, NOW, false), Decision::End { archive: true });

        // An external input arriving *after* the turn already ended still forgets the ask.
        let mut post_turn_msg = finished;
        post_turn_msg.input_at = Some(NOW - 2_000);
        let b_post = board(vec![post_turn_msg.clone()]);
        assert_eq!(decide_entry(&b_post, b_post.lanes.first(), &post_turn_msg, &tracked, NOW, false), Decision::Forget);
    }

    #[test]
    fn end_due_on_runs_on_the_engine_thread_without_deadlocking_and_applies_keep_and_forget() {
        // Mirrors `serve.rs`: `emit` runs synchronously on the engine thread and invokes
        // `end_due_on`. With the old channel round-trip inside `done_after_entries`/`set_done_after`,
        // this deadlocked for SHOWN_WAIT (10s) and saw an empty map.
        let mut bounced = session("bounced", Status::Unread);
        bounced.last_prompt_at = NOW - 120_000;
        bounced.turn_ended = Some(NOW - 5_000);
        bounced.status_since = Some(NOW - 5_000);
        bounced.last_activity = NOW - 5_000;
        bounced.reply_tail = Some("Want me to open the PR?".into());
        bounced.insight = Some(crate::model::SessionInsight { asks_you: Some(0.9), ..Default::default() });

        let mut moved = session("moved", Status::Unread);
        moved.last_prompt_at = NOW - 1_000;
        moved.turn_ended = Some(NOW - 500);
        moved.status_since = Some(NOW - 500);
        moved.last_activity = NOW - 500;
        moved.reply_tail = Some("Done.".into());

        let b = board(vec![bounced, moved]);
        let waiting = Mutex::new(Waiting::default());
        let handle = Handle::for_tests_done_after_loop(b, move |engine, board| {
            end_due_on(&waiting, engine, board, NOW).expect("end_due_on succeeds on engine thread");
        });

        let entry = DoneAfterEntry { at: NOW - 30_000, archive: true, by_user: true, prompt_at: NOW - 120_000, ..Default::default() };
        assert!(handle.set_done_after("bounced", Some(entry.clone())).is_some());
        assert!(handle.set_done_after("moved", Some(entry)).is_some());
        // Flush any queued fire-and-forget mutations emitted during `publish`.
        let _ = handle.set_done_after("flush", None);

        let final_board = handle.board();
        assert!(handle.done_after_entries().is_empty(), "both entries must be cleared by on_board");
        let (_, b_s) = final_board.session("bounced").unwrap();
        assert!(b_s.done_after.is_none());
        assert!(b_s.done_after_kept.as_ref().is_some_and(|k| k.why.contains("asked you")), "{:?}", b_s.done_after_kept);
        let (_, m_s) = final_board.session("moved").unwrap();
        assert!(m_s.done_after.is_none());
        assert!(m_s.done_after_kept.is_none());
    }

    #[test]
    fn one_no_longer_running_is_archived_if_asked_and_otherwise_forgotten() {
        let asked = NOW - 30_000;
        let done = "Deleted the branch; this session closes now.";
        let stopped = |s: &mut Session| s.live = false;
        let mut w = Waiting::default();
        // A Codex app thread runs only while its turn does.
        w.ask("me", asked, true);
        assert_eq!(w.due(&ended_with(Status::Unread, done, stopped), NOW, false), due("me", true));
        // Without --archive there's nothing left to do.
        w.ask("me", asked, false);
        assert!(w.due(&ended_with(Status::Unread, done, stopped), NOW, false).is_empty());
        assert!(w.due(&ended_with(Status::Unread, done, |_| {}), NOW, false).is_empty());
        // Nor when its reply asks something.
        w.ask("me", asked, true);
        assert!(w.due(&ended_with(Status::Unread, "Shall I remove it?", stopped), NOW, false).is_empty());
        assert!(w.due(&ended_with(Status::Unread, done, |_| {}), NOW, false).is_empty());
    }

    #[test]
    fn command_archive_allows_idle_and_stopped_and_refuses_active_or_waiting() {
        let mut me = session("me", Status::Working);
        me.title = "Cleanup review".into();
        let mut idle = session("idle", Status::Idle);
        idle.title = "Old cleanup 1".into();
        let mut stopped = session("stopped", Status::Stopped);
        stopped.title = "Old cleanup 2".into();
        let mut working = session("working", Status::Working);
        working.title = "Still building".into();
        let mut needs = session("needs", Status::Needs);
        needs.title = "Waiting on approve".into();
        let mut errored = session("errored", Status::Error);
        errored.title = "Failed turn".into();
        let mut unread = session("unread", Status::Unread);
        unread.title = "Unread reply".into();
        let mut signed_out = session("signed-out", Status::Idle);
        signed_out.title = "Signed out".into();
        signed_out.signed_out = Some(crate::model::SignedOut { at: 1, said: "Please run /login".into(), continues: true, ..Default::default() });
        let mut bg = session("bg", Status::Idle);
        bg.title = "Running bg".into();
        bg.background = Some("npm run dev".into());
        let mut running = session("running", Status::Idle);
        running.title = "Waiting on terminal".into();
        running.running = Some(crate::model::RunningIn { terminal: "Ghostty".into(), command: "make".into(), yours: false });
        let mut stalled = session("stalled", Status::Idle);
        stalled.title = "Stalled".into();
        stalled.stalled_since = Some(NOW - 5_000);
        let mut listening = session("listening", Status::Idle);
        listening.title = "In meeting".into();
        listening.listening = true;
        let mut with_live_term = session("live-term", Status::Idle);
        with_live_term.title = "Has live shell".into();
        let mut with_exited_term = session("exited-term", Status::Idle);
        with_exited_term.title = "Has exited shell".into();
        let mut parent_busy = session("parent-busy", Status::Idle);
        parent_busy.title = "Parent with busy helper".into();
        let mut busy_helper = session("busy-helper", Status::Working);
        busy_helper.live = true;
        busy_helper.helper = Some(crate::model::Helper { parent: Some("parent-busy".into()), ..Default::default() });
        let mut parent_done = session("parent-done", Status::Idle);
        parent_done.title = "Parent with idle helper".into();
        let mut idle_helper = session("idle-helper", Status::Idle);
        idle_helper.helper = Some(crate::model::Helper { parent: Some("parent-done".into()), ..Default::default() });

        let mut b = board(vec![
            me.clone(),
            idle.clone(),
            stopped.clone(),
            working.clone(),
            needs.clone(),
            errored.clone(),
            unread.clone(),
            signed_out.clone(),
            bg.clone(),
            running.clone(),
            stalled.clone(),
            listening.clone(),
            with_live_term.clone(),
            with_exited_term.clone(),
            parent_busy.clone(),
            busy_helper,
            parent_done.clone(),
            idle_helper,
        ]);
        let glance = |id: &str, key: &str, running: bool| crate::terminals::Glance {
            id: id.into(),
            session: key.into(),
            title: String::new(),
            shell: "zsh".into(),
            command: None,
            folder: "/work".into(),
            started_at: 0,
            running,
            exit: (!running).then_some(0),
            program: None,
            bell_at: None,
            tty: String::new(),
            hosts: false,
            asks: None,
            asks_since: None,
            runner: false,
            busy: false,
            run_at: None,
        };
        b.terminals.insert("live-term".into(), vec![glance("t1", "live-term", true)]);
        b.terminals.insert("exited-term".into(), vec![glance("t2", "exited-term", false)]);
        b.terminals.insert("idle-runner".into(), vec![crate::terminals::Glance { runner: true, ..glance("t3", "idle-runner", true) }]);
        b.terminals.insert("busy-runner".into(), vec![crate::terminals::Glance { runner: true, busy: true, ..glance("t4", "busy-runner", true) }]);

        assert_eq!(may_archive_from_command(&b, Some("me"), &idle), Ok(()));
        assert_eq!(may_archive_from_command(&b, Some("me"), &stopped), Ok(()));
        assert_eq!(may_archive_from_command(&b, None, &idle), Ok(()));
        assert_eq!(may_archive_from_command(&b, Some("me"), &with_exited_term), Ok(()));
        assert_eq!(may_archive_from_command(&b, Some("me"), &session("idle-runner", Status::Idle)), Ok(()));
        assert!(may_archive_from_command(&b, Some("me"), &session("busy-runner", Status::Idle)).unwrap_err().contains("running terminal"));
        assert_eq!(may_archive_from_command(&b, Some("me"), &parent_done), Ok(()));

        assert!(may_archive_from_command(&b, Some("me"), &me).unwrap_err().contains("session done me"));
        assert!(may_archive_from_command(&b, Some("me"), &working).unwrap_err().contains("still working"));
        assert!(may_archive_from_command(&b, Some("me"), &needs).unwrap_err().contains("waiting on its user"));
        assert!(may_archive_from_command(&b, Some("me"), &errored).unwrap_err().contains("waiting on its user"));
        assert!(may_archive_from_command(&b, Some("me"), &signed_out).unwrap_err().contains("waiting on its user"));
        assert!(may_archive_from_command(&b, Some("me"), &unread).unwrap_err().contains("unread reply"));
        assert!(may_archive_from_command(&b, Some("me"), &bg).unwrap_err().contains("background"));
        assert!(may_archive_from_command(&b, Some("me"), &running).unwrap_err().contains("command in a terminal"));
        assert!(may_archive_from_command(&b, Some("me"), &stalled).unwrap_err().contains("stuck mid-turn"));
        assert!(may_archive_from_command(&b, Some("me"), &listening).unwrap_err().contains("listening to a meeting"));
        let talks = Session { listening: false, ..listening.clone() };
        let mut hears = b.clone();
        hears.listenings.insert(talks.key.clone(), crate::listen::Glance { role: crate::listen::Role::Talk, ..Default::default() });
        assert!(may_archive_from_command(&hears, Some("me"), &talks).unwrap_err().contains("talking with its user"));
        assert!(may_archive_from_command(&b, Some("me"), &with_live_term).unwrap_err().contains("running terminal in Codealong"));
        assert!(may_archive_from_command(&b, Some("me"), &parent_busy).unwrap_err().contains("helper still working"));
    }

    #[test]
    fn archive_batch_handles_mixed_batches_idempotency_and_unarchive() {
        let mut me = session("claude:a:me", Status::Working);
        me.title = "Cleanup review".into();
        let mut idle1 = session("claude:a:one", Status::Idle);
        idle1.title = "Old cleanup 1".into();
        let mut idle2 = session("claude:a:two", Status::Stopped);
        idle2.title = "Old cleanup 2".into();
        let mut already = session("claude:a:done", Status::Idle);
        already.title = "Already gone".into();
        already.archived = true;
        let mut busy = session("claude:a:busy", Status::Working);
        busy.title = "Active work".into();

        // Use an accountless harness key ("unknown:a:...") so Handle::over doesn't look up
        // config.toml accounts when archiving in tests.
        let u = |s: Session, key: &str| {
            let mut s = s;
            s.key = key.into();
            s
        };
        let me = u(me, "test:a:me");
        let idle1 = u(idle1, "test:a:one");
        let idle2 = u(idle2, "test:a:two");
        let already = u(already, "test:a:done");
        let busy = u(busy, "test:a:busy");
        let engine = Handle::over(board(vec![me, idle1, idle2, already, busy]));
        let from = From::Command(Some("test:a:me".into()));

        // Empty list is refused.
        assert!(archive_batch(&engine, &from, &[], true).unwrap_err().contains("at least one"));
        // All refused fails with the reason.
        assert!(archive_batch(&engine, &from, &["test:a:busy".into()], true).unwrap_err().contains("still working"));
        // Mixed batch archives qualifying ones, deduplicates keys, notes already-archived and kept.
        let out = archive_batch(&engine, &from, &["test:a:one".into(), "test:a:one".into(), "test:a:two".into(), "test:a:done".into(), "test:a:busy".into()], true).unwrap();
        assert!(out.archived);
        assert_eq!(out.changed.iter().map(|s| s.key.as_str()).collect::<Vec<_>>(), ["test:a:one", "test:a:two"]);
        assert_eq!(out.already.iter().map(|s| s.key.as_str()).collect::<Vec<_>>(), ["test:a:done"]);
        assert_eq!(out.kept.len(), 1);
        assert_eq!(out.kept[0].key, "test:a:busy");
        assert_eq!(out.message, "“Cleanup review” archived 2 sessions (1 already archived, 1 kept).");

        // Already-archived session alone succeeds cleanly without error.
        let same = archive_batch(&engine, &from, &["test:a:done".into()], true).unwrap();
        assert!(same.changed.is_empty());
        assert_eq!(same.already.len(), 1);
        assert_eq!(same.message, "“Already gone” is already archived.");

        // Unarchive restores archived sessions and reports unarchived ones as already.
        let back = archive_batch(&engine, &from, &["test:a:done".into(), "test:a:one".into()], false).unwrap();
        assert!(!back.archived);
        assert_eq!(back.changed.iter().map(|s| s.key.as_str()).collect::<Vec<_>>(), ["test:a:done"]);
        assert_eq!(back.already.iter().map(|s| s.key.as_str()).collect::<Vec<_>>(), ["test:a:one"]);
        assert_eq!(back.message, "“Cleanup review” unarchived “Already gone” (1 not archived).");

        // Toast line formatting with and without a calling session.
        assert_eq!(archive_toast_message(Some("Cleanup review"), true, &["Old cleanup 1".into()]), "“Cleanup review” archived “Old cleanup 1”.");
        assert_eq!(archive_toast_message(Some("Cleanup review"), true, &["a".into(), "b".into()]), "“Cleanup review” archived 2 sessions.");
        assert_eq!(archive_toast_message(None, true, &["Old cleanup 1".into()]), "Archived “Old cleanup 1”.");
        assert_eq!(archive_toast_message(None, false, &["a".into(), "b".into()]), "Unarchived 2 sessions.");
    }

    #[test]
    fn archived_agent_done_request_stays_due_through_turn_end_and_resolves_in_end_after_turn() {
        let mut s = session("claude:claude:arch-done", Status::Working);
        s.archived = true;
        s.live = true;
        s.status_since = Some(1_000);
        s.last_activity = 1_000;
        let mut board_working = board(vec![s.clone()]);
        let archived_working = crate::archived::ArchivedIndex::extract(&mut board_working);
        assert!(board_working.session("claude:claude:arch-done").is_none());

        let mut w = Waiting::default();
        w.ask("claude:claude:arch-done", 1_500, false);
        // While working, the extracted archived session must NOT be dropped from Waiting.
        assert!(w.due_with(&board_working, &archived_working, 1_600, false).is_empty());
        assert!(w.asked.contains_key("claude:claude:arch-done"));

        // Once the turn ends (Idle at 2_000 > ask at 1_500), `due_with` emits it.
        s.status = Status::Idle;
        s.status_since = Some(2_000);
        s.last_activity = 2_000;
        let mut board_idle = board(vec![s.clone()]);
        let archived_idle = crate::archived::ArchivedIndex::extract(&mut board_idle);
        let due = w.due_with(&board_idle, &archived_idle, 2_100, false);
        assert_eq!(due, vec![Due { key: "claude:claude:arch-done".into(), archive: false }]);

        // `end_after_turn` must resolve the extracted archived session via `archived::find_with`
        // and succeed cleanly in an isolated home with a configured `claude` account (never
        // depending on the host machine's config.toml).
        let Some(own) = std::env::var_os("CODEALONG_TEST_HOME") else {
            let home = std::env::temp_dir().join(format!("codealong-agentdone-arch-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&home);
            std::fs::create_dir_all(&home).unwrap();
            let run = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["agentdone::tests::archived_agent_done_request_stays_due_through_turn_end_and_resolves_in_end_after_turn", "--exact", "--nocapture"])
                .env("HOME", &home)
                .env("CODEALONG_TEST_HOME", &home)
                .env_remove("XDG_CONFIG_HOME")
                .env_remove("XDG_DATA_HOME")
                .output()
                .unwrap();
            let ran = home.join("ran").exists();
            std::fs::remove_dir_all(&home).unwrap();
            assert!(run.status.success() && ran, "{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
            return;
        };
        assert_eq!(crate::util::home(), std::path::PathBuf::from(own), "never the real home folder");
        let mut cfg = crate::config::Config::default();
        cfg.accounts.push(crate::config::AccountCfg {
            name: "claude".into(),
            harness: "claude".into(),
            home: crate::util::home().join("claude").to_string_lossy().into_owned(),
            command: None,
            start: None,
            acp: None,
            monthly: None,
            per_token: false,
            usage_cap: None,
            disabled: false,
            chrome_profile: None,
            effort: None,
        });
        crate::config::write(&cfg).unwrap();

        let engine = Handle::for_tests_extracted(board(vec![s]));
        let res = crate::actions::end_after_turn(&engine, "claude:claude:arch-done", false);
        assert!(res.is_ok(), "end_after_turn must resolve archived session with fixture account: {res:?}");
        std::fs::write(crate::util::home().join("ran"), "").unwrap();
    }

    #[test]
    fn end_due_on_does_not_mix_stale_board_with_newer_snapshot_when_session_unarchives() {
        let mut s_arch = session("claude:claude:unarch-race", Status::Working);
        s_arch.archived = true;
        s_arch.live = true;
        s_arch.status_since = Some(1_000);
        s_arch.last_activity = 1_000;
        let mut stale_board = board(vec![s_arch.clone()]);
        stale_board.rev = 1;
        let _ = crate::archived::ArchivedIndex::extract(&mut stale_board);
        assert!(stale_board.session("claude:claude:unarch-race").is_none());

        // Engine has moved to rev 2 where the session unarchived onto the live board and is still Working.
        let mut s_live = s_arch;
        s_live.archived = false;
        let mut newer_board = board(vec![s_live]);
        newer_board.rev = 2;
        let engine = Handle::for_tests_extracted(newer_board);

        let w = Mutex::new(Waiting::default());
        w.lock().unwrap().ask("claude:claude:unarch-race", 1_500, false);

        // Passing stale rev-1 `board` while `engine.snapshot()` is at rev 2 must evaluate against
        // the atomic rev-2 snapshot (keeping the pending entry), not pair rev-1 board with rev-2
        // archive (which would see the session in neither and drop it).
        end_due_on(&w, &engine, &stale_board, 1_600).unwrap();
        assert!(w.lock().unwrap().asked.contains_key("claude:claude:unarch-race"));
    }

    #[test]
    fn end_due_on_retains_waiting_requests_when_published_snapshot_lock_is_poisoned() {
        let mut s = session("claude:claude:poison-keep", Status::Working);
        s.live = true;
        s.status_since = Some(1_000);
        s.last_activity = 1_000;
        let b = board(vec![s]);
        let engine = Handle::for_tests_extracted(b.clone());
        engine.poison_published_for_tests();
        assert!(engine.try_snapshot().is_err());

        let w = Mutex::new(Waiting::default());
        w.lock().unwrap().ask("claude:claude:poison-keep", 1_500, false);
        let err = end_due_on(&w, &engine, &b, 1_600).unwrap_err();
        assert!(err.contains("poisoned"), "{err}");
        assert!(w.lock().unwrap().asked.contains_key("claude:claude:poison-keep"), "poisoned snapshot must not drop waiting entry");
    }

    #[test]
    fn archive_batch_notes_active_schedules_targeting_archived_session() {
        let mut s = session("claude:claude:sched-arch", Status::Idle);
        s.title = "Release check".into();
        let sched = crate::schedules::Item {
            schedule: crate::schedules::Schedule {
                id: "s-check".into(),
                name: "Monday check-in".into(),
                run: crate::schedules::Run { to: crate::schedules::To::Session, session: s.key.clone(), ..Default::default() },
                ..Default::default()
            },
            ..Default::default()
        };
        let mut b = board(vec![s.clone()]);
        b.schedules = vec![sched];
        let engine = Handle::for_tests_extracted(b);
        let outcome = archive_batch(&engine, &From::Here, std::slice::from_ref(&s.key), true).unwrap();
        assert_eq!(outcome.changed.len(), 1);
        assert!(
            outcome.message.contains("The schedule “Monday check-in” still sends to this session and will wake it when it runs."),
            "{}",
            outcome.message
        );
    }
}
