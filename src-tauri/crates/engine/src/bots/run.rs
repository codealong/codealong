//! How what's sent to a bot reaches its session, as the scheduler runs it (schedules/runner.rs runs
//! each bot as a schedule of its own, `bots::schedule`). A run of a bot (`fire`) takes what was sent
//! to it since its last (`Runs::fired`): it goes to its session, and waits for that session's turn to
//! end while it's at work or waiting on you (`Track::queued`, delivered by `deliver`), goes on with a
//! stopped one out of sight, or starts a new session, which is told what a bot's session is and what
//! came before it (prompt.rs). What a schedule that wakes a bot says goes to it as such a message
//! (`post_from`).
//!
//! The one before a new session is marked done once the new one has shown (runner.rs `retire`), and
//! goes on the bot's list of earlier sessions, with why it was taken over from (`Track::was`).

use std::path::Path;

use crate::config::Config;
use crate::engine::Handle;
use crate::model::{Board, Status};
use crate::schedules::runner::{self, Cause, Done, Step};
use crate::schedules::{self, Ended, Fired, Outcome, Queued, RunRecord, Schedule, Track};
use crate::util::now_ms;

use super::prompt;

/// What was sent to a bot, each whole, in the order it came.
fn messages_of(cause: &Cause) -> Vec<String> {
    cause.found.iter().map(|f| f.text.trim().to_string()).filter(|t| !t.is_empty()).collect()
}

/// A bot's run: what was sent to it goes to its session, waits for it, or starts one.
pub(crate) fn fire(engine: &Handle, board: &Board, cfg: &Config, s: &Schedule, track: &Track, cause: Cause, support: &Path) -> Option<Done> {
    fire_with(engine, board, cfg, s, track, cause, support, asked_to_move)
}

/// `fire`, `asked` saying whether you're asked to move a session (`waits_for_a_move`).
#[allow(clippy::too_many_arguments)]
fn fire_with(engine: &Handle, board: &Board, cfg: &Config, s: &Schedule, track: &Track, cause: Cause, support: &Path, asked: impl Fn(&str) -> bool) -> Option<Done> {
    let now = now_ms();
    let messages = messages_of(&cause);
    // A session that takes over is still starting, you're asked whether to move it to another
    // account (bots/switch.rs), or whether its next session may start outside a boundary group
    // (cross.rs): what's sent waits, rather than resume it where its account is out, or go to a
    // session the question has waiting on you.
    // Started afresh, a bot goes on in a new session, not in the one it has moved to another account:
    // a move that waits, on you or to be made, is let go. While it's being made, the start is asked
    // for again, and taken once it's over (runner.rs `moving_off`).
    if cause.fresh && !runner::target(board, &engine.archived(), s, Some(track)).is_none_or(|key| crate::agentmove::start_instead(engine, &key)) {
        let again = Fired { id: schedules::fired_id(), schedule: s.id.clone(), at: now, title: cause.why.clone(), text: messages.join("\n\n"), by_hand: cause.by_hand, fresh: true, codealong: cause.codealong, ..Fired::default() };
        if let Err(e) = schedules::change_runs_in(support, |r| r.fired.push(again)) {
            return Some(Done { record: Some(runner::record(&cause, Outcome::Failed, format!("Its session was moving to another account, and starting it afresh after couldn't be noted: {e:#}"), None)), fired: cause.fired.clone(), ..Done::default() });
        }
        return Some(Done { fired: cause.fired.clone(), ..Done::default() });
    }
    let archived = engine.archived();
    let moving = waits_for_a_move(board, s, track, asked);
    let crossing = super::cross::read_in(support, &s.id);
    let crossed = super::cross::waiting(&crossing);
    if runner::starting(board, &archived, s, track) || moving || crossed.is_some() {
        if messages.is_empty() {
            return Some(Done { fired: cause.fired.clone(), ..Done::default() });
        }
        let (attached, cleared_next) = carry_attached(board, &s.id, track);
        let mut merged = attached;
        merged.extend(messages);
        let q = waiting(track, &cause, merged, now);
        // A question about a boundary you dismissed is over for the message that came since: once
        // this settles, all of it goes, or asks you again (cross.rs `holds`).
        if super::cross::held(&crossing).is_some_and(|h| h.dismissed) {
            super::cross::went_in(support, &s.id, false, true);
        }
        let said = match crossed {
            Some(held) => held.waits(),
            None if moving && signed_out_unasked(board, s, track) => "Its account is signed out: it gets this once it goes on, on another account of its group or on its own.".to_string(),
            None if moving => "You're asked whether to move its session to another account: it gets this once you've answered.".to_string(),
            None => "Its new session is still starting: it gets this once it has shown.".to_string(),
        };
        return Some(Done { record: Some(runner::record(&cause, Outcome::Queued, said, None)), queued: Some(Some(q)), cleared_next, fired: cause.fired.clone(), ..Done::default() });
    }
    if !cause.fresh && messages.is_empty() && track.queued.is_none() {
        return Some(Done { fired: cause.fired.clone(), ..Done::default() });
    }
    // What waited for its session's turn goes first, then any quiet-attach notices carried into
    // this wake, then what's new.
    let (attached, cleared_next) = carry_attached(board, &s.id, track);
    let all = wake_messages(track, &attached, &messages);
    let mut cause = cause;
    cause.codealong |= track.queued.as_ref().is_some_and(|q| q.codealong);
    let sent = words_for(s, track, &all, support);
    // Started afresh, or on the account you said it may start on across a boundary (cross.rs); a
    // bot on one account goes on where its session was moved while its own is out (switch.rs).
    let on = super::switch::moved_on(board, cfg, s, &archived, now);
    let step = match cause.fresh || super::cross::decided(&crossing).is_some() {
        true => runner::start_step(board, cfg, &super::cross::pinned(&on, &crossing), "", &[], now, &crate::util::home()),
        false => runner::step(board, &archived, cfg, &on, track, &sent, &[], now),
    };
    let step = match step {
        Step::Start { mut spec } => {
            spec.prompt = start_prompt(board, cfg, s, track, &all, support);
            Step::Start { spec }
        }
        // Nothing to say to a session that's there.
        Step::Send { .. } | Step::SendNow { .. } | Step::Resume { .. } if all.is_empty() => return Some(Done { fired: cause.fired.clone(), ..Done::default() }),
        other => other,
    };
    // A start that would take its work out of a boundary group waits for you to say where it goes,
    // as one waits while you're asked to move its session.
    if let Some(held) = super::cross::hold(board, cfg, s, track, &crossing, &step, now, support) {
        let mut merged = attached;
        merged.extend(messages);
        // Its day of waiting counts from when the first of it came, as for a busy session, however
        // often you're asked.
        let q = waiting(track, &cause, merged, now);
        return Some(Done { record: Some(runner::record(&cause, Outcome::Queued, held.waits(), None)), queued: Some(Some(q)), cleared_next, fired: cause.fired.clone(), ..Done::default() });
    }
    let before = runner::target(board, &archived, s, Some(track));
    let (ends, full) = ended(track, before.as_deref(), cause.fresh, before.as_deref().is_some_and(|k| runner::full(board, s, k)));
    let name = runner::run_name(s, &cause);
    let (mut rec, to, queued) = runner::act(engine, board, &archived, cfg, s, track, step, &sent, &[], &cause, name.as_deref(), None, None, support, None);
    if rec.outcome == Outcome::Started {
        (rec.ends, rec.full) = (ends, full);
    }
    // Where you said it may start across a boundary: done with, whether it started or not; a
    // question you dismissed, once what waited has gone (cross.rs `went_in`).
    if super::cross::settles(&crossing) {
        super::cross::went_in(support, &s.id, rec.outcome == Outcome::Started, runner::went(&rec));
    }
    runner::retire(engine, s, before.as_deref(), &mut rec);
    // Waiting, it waits with what waited (act's queue begins from it); gone, what waited went too.
    let consumed = queued.is_some() || runner::went(&rec);
    let queued = match queued {
        Some(mut q) => {
            q.messages.extend(attached);
            q.messages.extend(messages);
            q.codealong |= cause.codealong;
            Some(Some(q))
        }
        None if track.queued.is_some() && runner::went(&rec) => Some(None),
        None => None,
    };
    Some(Done {
        thread: runner::thread_after(s, &to),
        queued,
        record: Some(rec),
        fired: cause.fired.clone(),
        cleared_next: if consumed { cleared_next } else { Vec::new() },
        ..Done::default()
    })
}

/// Whether you're asked to move the bot's session to another account (bots/switch.rs), as `asked`
/// says of a session: what's sent to it waits for your answer.
pub(crate) fn waits_for_a_move(board: &Board, s: &Schedule, track: &Track, asked: impl Fn(&str) -> bool) -> bool {
    runner::target(board, &crate::archived::ArchivedIndex::default(), s, Some(track)).is_some_and(|key| asked(&key))
}

/// Whether what holds the bot's messages is its account being signed out, with no question up for
/// you: it's about to move itself, or to ask (agentmove.rs `leave_signed_out`).
fn signed_out_unasked(board: &Board, s: &Schedule, track: &Track) -> bool {
    runner::target(board, &crate::archived::ArchivedIndex::default(), s, Some(track)).is_some_and(|key| board.session(&key).is_some_and(|(_, x)| x.signed_out.is_some()) && crate::agentmove::pending_for(&key).is_none())
}

/// Whether a move waits on you for session `key`, or its bot is making it as nobody answered or
/// its account is signed out (agentmove.rs `holds`).
pub(crate) fn asked_to_move(key: &str) -> bool {
    crate::agentmove::holds(key)
}

/// Quietly attached session and quick-panel start notices carried into a bot's next wake
/// (`Track::next_wake`). Attach notices whose session was detached before the wake are skipped and
/// still pruned from `next_wake`; start notices (`always: true`) always carry through.
fn carry_attached(board: &Board, bot_id: &str, track: &Track) -> (Vec<String>, Vec<String>) {
    if track.next_wake.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let item = board.bots.iter().find(|b| b.bot.id == bot_id);
    let mut texts = Vec::new();
    let mut keys = Vec::new();
    for n in &track.next_wake {
        keys.push(n.key.clone());
        if n.always || item.is_some_and(|b| b.attached.contains(&n.key) || b.carried.contains(&n.key)) {
            texts.push(n.text.clone());
        }
    }
    (texts, keys)
}

/// What a bot's session is sent now: what waited for its turn to end, any quiet-attach notices
/// carried into this wake, then what's new.
fn wake_messages(track: &Track, attached: &[String], messages: &[String]) -> Vec<String> {
    track
        .queued
        .iter()
        .flat_map(|q| q.messages.iter().cloned())
        .chain(attached.iter().cloned())
        .chain(messages.iter().cloned())
        .collect()
}

/// What a bot's session that's there is sent: `messages`, and first, to one of yours made a bot's
/// that hasn't been told so (`Track::adopted`), who it is now.
fn words_for(s: &Schedule, track: &Track, messages: &[String], support: &Path) -> String {
    if !track.adopted || messages.is_empty() {
        return prompt::send(messages);
    }
    let notes = super::folder_in(support, &s.id).join("notes.md");
    prompt::adopted(&s.name, s.bot.as_deref().unwrap_or_default(), &s.run.prompt, &notes, track.n.max(1), messages)
}

/// What waits for a bot's session: what waited already, and this.
fn waiting(track: &Track, cause: &Cause, messages: Vec<String>, now: i64) -> Queued {
    let mut q = track.queued.clone().unwrap_or(Queued { at: now, ..Queued::default() });
    q.why.push(cause.why.clone());
    q.messages.extend(messages);
    q.codealong |= cause.codealong;
    q
}

/// Sends what waited for a bot's session, now that it can take it: one message for all of it, or
/// a new session with it. A session that's busy again by now gets it back, to wait on; one busy
/// for a day has it dropped, as a schedule's does.
///
/// While you're asked whether to move its session to another account (bots/switch.rs), what's
/// sent to it waits, running or not: a stopped session would otherwise be resumed where its
/// account is out. So it does while you're asked whether its next session may start outside a
/// boundary group (cross.rs), for a day (runner.rs `takes_waiting` doesn't hand it over meanwhile).
pub(crate) fn deliver(engine: &Handle, cfg: &Config, s: &Schedule, track: &Track, q: Queued) -> Option<Done> {
    let back = || Some(Done { queued: Some(Some(q.clone())), ..Done::default() });
    let (board, archived) = engine.snapshot();
    let now = now_ms();
    if runner::starting(&board, &archived, s, track) || waits_for_a_move(&board, s, track, asked_to_move) {
        return back();
    }
    let support = crate::config::support_dir();
    let crossing = super::cross::read_in(&support, &s.id);
    // While you're asked whether its next session may start outside a boundary group (cross.rs),
    // or once you dismissed that question, what waited waits on, and is dropped after a day, as
    // what waits for a busy session is; a dismissal goes with it.
    if let Some(held) = super::cross::held(&crossing) {
        if now - q.at <= crate::util::DAY_MS {
            return back();
        }
        if held.dismissed {
            super::cross::went_in(&support, &s.id, false, true);
        }
        let cause = Cause { why: q.why.first().cloned().unwrap_or_default(), codealong: q.codealong, ..Cause::default() };
        let rec = RunRecord { dropped: true, ..runner::record(&cause, Outcome::Failed, held.dropped(), None) };
        return Some(Done { record: Some(rec), delivered: true, ..Done::default() });
    }
    let (attached, cleared_next) = carry_attached(&board, &s.id, track);
    let mut delivered_msgs = q.messages.clone();
    delivered_msgs.extend(attached);
    let count = delivered_msgs.len().max(q.why.len());
    let cause = Cause { why: if count == 1 { q.why.first().cloned().unwrap_or_default() } else { format!("{count} messages that waited") }, codealong: q.codealong, ..Cause::default() };
    let sent = words_for(s, track, &delivered_msgs, &support);
    // On the account you said it may start on across a boundary, a session of its own (cross.rs);
    // on one account, where its session was moved while its own is out (switch.rs).
    let on = super::switch::moved_on(&board, cfg, s, &archived, now);
    let step = match super::cross::decided(&crossing) {
        Some(_) => runner::start_step(&board, cfg, &super::cross::pinned(&on, &crossing), "", &[], now, &crate::util::home()),
        None => runner::step(&board, &archived, cfg, &on, track, &sent, &[], now),
    };
    // Into its turn when sent now, or dropped after a day, and you're told (schedules/mod.rs
    // `dropped_notices`), as what waits for a schedule's session is (runner.rs `after_waiting`).
    let Some((step, dropped)) = runner::after_waiting(step, &board, &archived, s, track, &q, now) else { return back() };
    let step = match step {
        Step::Start { mut spec } => {
            spec.prompt = start_prompt(&board, cfg, s, track, &delivered_msgs, &support);
            Step::Start { spec }
        }
        other => other,
    };
    // A start that would take its work out of a boundary group asks you first, and what waited
    // waits for your answer, its day still counted from when the first of it came.
    if let Some(held) = super::cross::hold(&board, cfg, s, track, &crossing, &step, now, &support) {
        return Some(Done { record: Some(runner::record(&cause, Outcome::Queued, held.waits(), None)), queued: Some(Some(q)), delivered: true, ..Done::default() });
    }
    let before = runner::target(&board, &archived, s, Some(track));
    let (ends, full) = ended(track, before.as_deref(), false, before.as_deref().is_some_and(|k| runner::full(&board, s, k)));
    let name = runner::run_name(s, &cause);
    let (mut rec, went, _) = runner::act(engine, &board, &archived, cfg, s, track, step, &sent, &[], &cause, name.as_deref(), None, None, &support, None);
    if rec.outcome == Outcome::Started {
        (rec.ends, rec.full) = (ends, full);
    }
    // Where you said it may start across a boundary: done with, whether it started or not; and
    // what waited for that start, taken off its runs to go, is handed back to wait for your next
    // answer, rather than lost with a start that failed.
    let approved = super::cross::decided(&crossing).is_some();
    if super::cross::settles(&crossing) {
        super::cross::went_in(&support, &s.id, rec.outcome == Outcome::Started, runner::went(&rec));
    }
    let handed_back = (approved && !runner::went(&rec)).then(|| Some(q.clone()));
    runner::retire(engine, s, before.as_deref(), &mut rec);
    rec.dropped = dropped;
    Some(Done {
        queued: handed_back,
        record: Some(rec.clone()),
        thread: runner::thread_after(s, &went),
        delivered: true,
        cleared_next: if runner::went(&rec) { cleared_next } else { Vec::new() },
        ..Done::default()
    })
}

/// Why the session a bot kept going is taken over from by a new one: none before its first. A new
/// one starts while one is there only once that one's context has grown past the cap (`full`),
/// it has gone on long enough, or it's started afresh (runner.rs `step`); with none there, the one
/// it had was marked done or archived. The first grown past the cap is said beside it, as Stale
/// (`PastSession::full`).
fn ended(track: &Track, before: Option<&str>, fresh: bool, full: bool) -> (Option<Ended>, bool) {
    if track.thread.is_none() {
        return (None, false);
    }
    match (fresh, before) {
        (true, _) => (Some(Ended::Fresh), false),
        (false, Some(_)) => (Some(Ended::Stale), full),
        (false, None) => (Some(Ended::Done), false),
    }
}

/// What a bot's new session is told: its standing prompt, who it is, the session before it, the
/// helpers still at work for it and the hand-overs still open, and what was sent to it.
fn start_prompt(board: &Board, cfg: &Config, s: &Schedule, track: &Track, messages: &[String], support: &Path) -> String {
    let notes = super::folder_in(support, &s.id).join("notes.md");
    let before_key = track.thread.clone().or_else(|| track.was.last().map(|p| p.key.clone()));
    let before = before_key.map(|key| prompt::Before {
        n: if track.thread.is_some() { track.n.max(1) } else { track.was.last().map_or(1, |p| p.n) },
        record: record_of(cfg, &key),
        key,
    });
    let stand_in = super::stand_in_key(&s.id);
    let helpers = reporting(
        board,
        std::iter::once(stand_in.as_str()).chain(before.iter().map(|b| b.key.as_str())).chain(track.was.iter().map(|p| p.key.as_str())).collect(),
    );
    // Started afresh or woken with nothing sent: what it's to do is in its notes.
    let nothing = ["Nothing was sent with this start: go on from your notes.".to_string()];
    let messages = if messages.is_empty() { &nothing[..] } else { messages };
    let under_way = prompt::UnderWay { helpers, handed: super::handover::open_words(support, &s.id) };
    prompt::start(&s.name, s.bot.as_deref().unwrap_or_default(), &s.run.prompt, &notes, schedules::next_n(track), before.as_ref(), &under_way, messages)
}

/// The helpers of a bot's earlier sessions (`theirs`) still at work, which report to the session
/// that takes over: one started without `--report`, or that you've taken over, tells nobody.
fn reporting(board: &Board, theirs: Vec<&str>) -> Vec<prompt::Helper> {
    board
        .lanes
        .iter()
        .flat_map(|l| &l.sessions)
        .filter(|x| x.helper.as_ref().is_some_and(|h| h.report && !h.yours && h.parent.as_deref().is_some_and(|p| theirs.contains(&p))))
        .filter(|x| !x.archived && x.live && matches!(x.status, Status::Working | Status::Needs))
        .map(|x| prompt::Helper { key: x.key.clone(), title: x.title.clone() })
        .collect()
}

/// Where a session's conversation is kept, by its key, while its harness keeps it.
fn record_of(cfg: &Config, key: &str) -> Option<std::path::PathBuf> {
    let mut parts = key.splitn(3, ':');
    let (harness, account, id) = (parts.next()?, parts.next()?, parts.next()?);
    let a = cfg.accounts.iter().find(|a| a.name == account && a.harness == harness)?;
    let session = crate::model::Session::new(crate::model::Harness::from_config(harness), account, id);
    crate::harness::adapter(session.harness).records(a, &session).into_iter().find(|p| p.is_file())
}

/// A schedule that wakes a bot (`To::Bot`) passes it what it says: a message from the schedule,
/// which goes to the bot's session once it can take it, or starts one. What the run came to says
/// where the bot is at.
pub(crate) fn post_from(board: &Board, s: &Schedule, bot: &str, prompt: &str, cause: &Cause, support: &Path) -> (RunRecord, Option<String>, Option<Queued>) {
    let Some(item) = board.bots.iter().find(|b| b.bot.id == bot) else {
        return (runner::record(cause, Outcome::Failed, "The bot it wakes is gone.", None), None, None);
    };
    let name = &item.bot.name;
    let asked = Fired {
        id: schedules::fired_id(),
        schedule: item.bot.id.clone(),
        at: now_ms(),
        title: format!("{}: {}", s.name.trim(), cause.why),
        text: prompt.to_string(),
        by_hand: cause.by_hand,
        codealong: runner::sender_for(s, cause.codealong) == crate::send::Sender::Codealong,
        scheduled: true,
        ..Fired::default()
    };
    let said = match item.session.as_deref().and_then(|k| board.session(k)).map(|(_, x)| x) {
        _ if item.starting => format!("To the bot “{name}”, whose new session is starting: it gets this once that has shown."),
        Some(x) if x.live && matches!(x.status, Status::Working | Status::Needs) => format!("To the bot “{name}”, which is busy: its session gets this once its turn ends."),
        Some(_) => format!("To the bot “{name}”."),
        None => format!("To the bot “{name}”, which starts a session for it."),
    };
    match super::post_in(support, asked) {
        Ok(()) => {
            // A watch's look: what it's about stays under that project's word in the session it
            // reaches (schedules/mod.rs `watched`). Not noted, it's still sent.
            if let Some(scope) = &s.orchestrates {
                let _ = schedules::change_runs_in(support, |r| schedules::watched(r, &item.bot.id, scope));
            }
            (runner::record(cause, Outcome::Sent, said, item.session.clone()), None, None)
        }
        Err(e) => (runner::record(cause, Outcome::Failed, crate::util::words(e), None), None, None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A watch's look that reaches a bot notes the project on the session it reaches, or the one
    /// it starts while it has none, so its words stay under that project's word however the watch
    /// moves after (decisions.rs `projects_of`).
    #[test]
    fn a_watchs_look_reaching_a_bot_notes_what_it_is_about() {
        let dir = crate::fixtures::scratch("bot-post-watched");
        let bot = crate::bots::Bot { id: "b-1".into(), slug: "ops".into(), name: "Ops".into(), ..Default::default() };
        let board = Board { bots: vec![crate::bots::Item { bot: bot.clone(), ..Default::default() }], ..Board::default() };
        let watch = Schedule { orchestrates: Some(crate::schedules::orchestrate::Orchestrates::of(Some("Web"))), ..crate::schedules::orchestrate::schedule(crate::schedules::orchestrate::Orchestrates::of(Some("Web")), "b-1") };
        let (rec, _, _) = post_from(&board, &watch, "b-1", "Run a tick.", &Cause::default(), &dir);
        assert_eq!(rec.outcome, Outcome::Sent);
        assert_eq!(schedules::load_runs_in(&dir).unwrap().of["b-1"].watched, vec![Some("Web".to_string())]);
        // Another schedule's run notes nothing.
        let plain = Schedule { orchestrates: None, ..watch.clone() };
        post_from(&board, &plain, "b-1", "Hello.", &Cause::default(), &dir);
        assert_eq!(schedules::load_runs_in(&dir).unwrap().of["b-1"].watched.len(), 1);
    }

    /// What's sent to a bot waits while you're asked to move its session, running or stopped: a
    /// stopped one would otherwise be resumed where its account is out.
    #[test]
    fn a_bots_messages_wait_while_a_move_is_asked() {
        let key = "claude:claude2:s";
        let stopped = crate::model::Session { status: crate::model::Status::Needs, live: false, ..crate::model::Session::new(crate::model::Harness::Claude, "claude2", "s") };
        let board = Board { lanes: vec![crate::fixtures::lane("/r", vec![stopped])], ..Board::default() };
        let bot = super::super::Bot { id: "b-1".into(), slug: "ops".into(), name: "Ops".into(), ..Default::default() };
        let s = super::super::schedule(&bot);
        let track = Track { thread: Some(key.into()), ..Track::default() };
        assert!(waits_for_a_move(&board, &s, &track, |k| k == key));
        assert!(!waits_for_a_move(&board, &s, &track, |_| false));
        assert!(!waits_for_a_move(&board, &s, &Track::default(), |_| true), "no session of its yet: nothing to move");
        // What's said of it: you're asked, but for one whose account is signed out, with no question
        // up for you.
        assert!(!signed_out_unasked(&board, &s, &track));
        let mut out = board.clone();
        out.lanes[0].sessions[0].signed_out = Some(Default::default());
        assert!(signed_out_unasked(&out, &s, &track));
    }

    #[test]
    fn a_new_session_is_told_only_of_the_helpers_reporting_to_its_bot() {
        let helper = |key: &str, report: bool, yours: bool| crate::model::Session {
            live: true,
            status: Status::Working,
            title: key.to_string(),
            helper: Some(crate::model::Helper { parent: Some("old".into()), pr: None, report, yours }),
            ..crate::fixtures::session(key)
        };
        let archived = crate::model::Session { archived: true, ..helper("archived", true, false) };
        let idle = crate::model::Session { status: Status::Idle, ..helper("idle", true, false) };
        let elsewhere = crate::model::Session { helper: Some(crate::model::Helper { parent: Some("another".into()), pr: None, report: true, yours: false }), ..helper("elsewhere", true, false) };
        let sessions = vec![helper("reports", true, false), helper("unreported", false, false), helper("yours", true, true), archived, idle, elsewhere];
        let board = Board { lanes: vec![crate::fixtures::lane("/r", sessions)], ..Board::default() };
        let told: Vec<String> = reporting(&board, vec!["old"]).into_iter().map(|h| h.key).collect();
        assert_eq!(told, vec!["reports"]);
        // Attached helpers under the bot's stand-in key are told to the bot's first session too.
        let attached = crate::model::Session {
            helper: Some(crate::model::Helper { parent: Some(super::super::stand_in_key("b-1")), pr: None, report: true, yours: false }),
            ..helper("attached", true, false)
        };
        let first_board = Board { lanes: vec![crate::fixtures::lane("/r", vec![attached])], ..Board::default() };
        let stand_in = super::super::stand_in_key("b-1");
        assert_eq!(reporting(&first_board, vec![stand_in.as_str()]).into_iter().map(|h| h.key).collect::<Vec<_>>(), vec!["attached"]);
    }

    #[test]
    fn what_waited_goes_before_what_is_new() {
        let track = Track { queued: Some(Queued { messages: vec!["first".into(), "second".into()], ..Queued::default() }), ..Track::default() };
        assert_eq!(wake_messages(&track, &[], &["third".into()]), vec!["first", "second", "third"]);
        assert_eq!(wake_messages(&Track::default(), &[], &["only".into()]), vec!["only"]);
    }

    /// Quietly attaching an idle session leaves the bot asleep (no fired wake) and carries the
    /// handoff notice into the bot's next scheduled wake on BOTH paths: first start (`start_prompt`)
    /// and reusing an existing session (`prompt::send`). Detaching before the wake drops it.
    #[test]
    fn quiet_attached_idle_session_stays_asleep_and_carries_into_next_wake_both_paths() {
        let dir = crate::fixtures::scratch("bot-quiet-attach");
        let bot = super::super::Bot { id: "b-1".into(), slug: "sec".into(), name: "Security".into(), prompt: "Watch CI.".into(), ..Default::default() };
        let s = super::super::schedule(&bot);
        let idle = crate::model::Session { status: Status::Idle, live: true, title: "Fix flaky build".into(), ..crate::fixtures::session("claude:claude:idle1") };
        let lane = crate::fixtures::lane("/r/app", vec![idle.clone()]);
        super::super::queue_attached(&dir, "b-1", &lane, &idle, Some("Check on Monday"), true, &[], false).unwrap();

        let runs = schedules::load_runs_in(&dir).unwrap();
        assert!(runs.fired.is_empty(), "quiet attach must not wake the bot immediately");
        let track = runs.of.get("b-1").expect("track holds next_wake notice").clone();
        assert_eq!(track.next_wake.len(), 1);

        let board = Board {
            lanes: vec![lane.clone()],
            bots: vec![super::super::Item { bot: bot.clone(), attached: vec![idle.key.clone()], ..Default::default() }],
            ..Board::default()
        };
        let (attached, cleared) = carry_attached(&board, "b-1", &track);
        assert_eq!(cleared, vec![idle.key.clone()]);
        assert_eq!(attached.len(), 1);
        assert!(attached[0].contains("Fix flaky build") && attached[0].contains("Check on Monday"), "{attached:?}");

        // Path 1: First start (start_prompt) carries the idle attached helper alongside the wake message.
        let wake_msgs = wake_messages(&track, &attached, &["Monday scheduled check.".into()]);
        let first_prompt = start_prompt(&board, &Config::default(), &s, &track, &wake_msgs, &dir);
        assert!(first_prompt.contains("Fix flaky build") && first_prompt.contains("Check on Monday"), "{first_prompt}");
        assert!(first_prompt.contains("Monday scheduled check."), "{first_prompt}");

        // Path 2: Reusing an existing session (prompt::send) carries the notice alongside the wake message.
        let reused_msg = prompt::send(&wake_msgs);
        assert!(reused_msg.contains("Fix flaky build") && reused_msg.contains("Check on Monday"), "{reused_msg}");
        assert!(reused_msg.contains("Monday scheduled check."), "{reused_msg}");

        // Detaching the session before the next wake drops its stale notice while still pruning it.
        let detached_board = Board { bots: vec![super::super::Item { bot, attached: vec![], ..Default::default() }], ..board };
        let (skipped, pruned) = carry_attached(&detached_board, "b-1", &track);
        assert!(skipped.is_empty(), "detached session notice must not be delivered");
        assert_eq!(pruned, vec![idle.key]);
    }

    /// Quick-panel start notices (both local session keys and linked `ticket:<id>` keys) carry
    /// through `carry_attached` on the bot's next wake even though they are not in `Item::attached`
    /// or `Item::carried`, while detached quiet-attach notices continue to be dropped.
    #[test]
    fn started_under_notices_carry_into_next_wake_while_detached_attach_is_dropped() {
        let dir = crate::fixtures::scratch("bot-started-under-carry");
        let bot = super::super::Bot { id: "b-1".into(), slug: "sec".into(), name: "Security".into(), prompt: "Watch CI.".into(), ..Default::default() };
        let idle = crate::model::Session { status: Status::Idle, live: true, title: "Detached one".into(), ..crate::fixtures::session("claude:claude:detached") };
        let lane = crate::fixtures::lane("/r/app", vec![idle.clone()]);
        super::super::queue_attached(&dir, "b-1", &lane, &idle, None, true, &[], false).unwrap();
        super::super::queue_started_under(&dir, "b-1", "claude:claude:local-h1", "api (main)", Some("claude:claude:local-h1"), None, &[], false).unwrap();
        super::super::queue_started_under(&dir, "b-1", "ticket:abcd-1", "api", None, Some("book"), &[], false).unwrap();

        let runs = schedules::load_runs_in(&dir).unwrap();
        let track = runs.of.get("b-1").expect("track holds notices").clone();
        let board = Board {
            lanes: vec![lane],
            bots: vec![super::super::Item { bot, attached: vec![], carried: vec![], ..Default::default() }],
            ..Board::default()
        };
        let (texts, cleared) = carry_attached(&board, "b-1", &track);
        assert_eq!(cleared, vec!["claude:claude:detached", "claude:claude:local-h1", "ticket:abcd-1"]);
        assert_eq!(texts.len(), 2, "detached attach dropped; both local and linked start notices kept: {texts:?}");
        assert!(texts[0].contains("claude:claude:local-h1") && texts[0].contains("api (main)"), "{texts:?}");
        assert!(texts[1].contains("in api on book"), "{texts:?}");
    }

    /// A message that comes while you're asked to move a bot's session, after you dismissed its
    /// question about a boundary, ends the dismissal: once the move settles, it and what waited
    /// go together, rather than wait for another message and be dropped a day on.
    #[test]
    fn a_message_while_a_move_is_asked_ends_a_dismissed_question() {
        use super::super::cross::{self, Crossing, On, State};
        let dir = crate::fixtures::scratch("bot-dismissed-move");
        let key = "claude:kestrel:s";
        let bot = super::super::Bot { id: "b-1".into(), slug: "ops".into(), name: "Ops".into(), ..Default::default() };
        let s = super::super::schedule(&bot);
        let path = super::super::folder_in(&dir, "b-1").join("crossing.json");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let dismissed = State { crossing: Some(Crossing { ask: "cross-1".into(), at: 1, groups: vec!["Northwind".into()], outside: On { account: "kestrel".into(), ..On::default() }, dismissed: true, ..Crossing::default() }), let_out: vec![] };
        std::fs::write(&path, serde_json::to_string(&dismissed).unwrap()).unwrap();
        let idle = crate::model::Session { status: Status::Idle, live: true, account: "kestrel".into(), ..crate::fixtures::session(key) };
        let board = Board { lanes: vec![crate::fixtures::lane("/r", vec![idle])], ..Board::default() };
        let at = now_ms() - 23 * 3_600_000;
        let track = Track { armed_at: 1, thread: Some(key.into()), n: 1, queued: Some(Queued { at, why: vec!["From you".into()], messages: vec!["Check the vault.".into()], ..Queued::default() }), ..Track::default() };
        let cause = Cause { why: "From you".into(), found: vec![schedules::Found { title: "From you".into(), text: "And the keys.".into(), ..Default::default() }], fired: vec!["f1".into()], ..Cause::default() };
        let done = fire_with(&Handle::for_tests(), &board, &Config::default(), &s, &track, cause, &dir, |k| k == key).expect("held");
        let Some(Some(q)) = done.queued else { panic!("{done:?}") };
        assert_eq!((q.messages.as_slice(), q.at), (&["Check the vault.".to_string(), "And the keys.".into()][..], at), "both wait, the day still counted from the first");
        assert!(!cross::holds(&cross::read_in(&dir, "b-1")), "the dismissal is over");
        // Once the move settles, the scheduler hands both over.
        let runs = schedules::Runs { of: [("b-1".to_string(), Track { queued: Some(q.clone()), ..track })].into(), ..Default::default() };
        let file = schedules::File { schedules: vec![s], ..Default::default() };
        let cfg = Config::default();
        let cx = runner::Cx { archived: &Default::default(), cfg: &cfg, noticed: &Default::default(), woke_at: 0, moving: |_| false, leaving: |_| false, crossing: |_| false, team: &[] };
        let (jobs, _, _) = runner::plan_in(&file, &runs, &board, &Default::default(), &cx, now_ms(), &crate::schedules::rule::Local);
        assert!(matches!(jobs.as_slice(), [runner::Job::Deliver { queued, .. }] if queued.messages.len() == 2), "{jobs:?}");
    }

    /// Started afresh while a move of its session waits (you're asked at a usage limit, or it's about
    /// to leave a signed-out account), a bot starts its new session at once and the move is let go;
    /// while the move is being made, the start is asked for again, whole, and nothing starts beside
    /// it. It went with neither before: the request was taken, and nothing came of it.
    #[test]
    fn a_bot_started_afresh_while_its_session_is_to_move_isnt_lost() {
        let dir = crate::fixtures::scratch("bot-fresh-moving");
        let s = super::super::schedule(&super::super::Bot { id: "b-1".into(), slug: "ops".into(), name: "Ops".into(), ..Default::default() });
        let fresh = |key: &str, text: &str| {
            let board = Board { lanes: vec![crate::fixtures::lane("/r", vec![crate::fixtures::session(key)])], ..Board::default() };
            let track = Track { armed_at: 1, thread: Some(key.into()), n: 1, ..Track::default() };
            let found = (!text.is_empty()).then(|| schedules::Found { text: text.into(), ..Default::default() }).into_iter().collect();
            let cause = Cause { why: "Started afresh".into(), found, fired: vec!["f1".into()], by_hand: true, fresh: true, ..Cause::default() };
            // With no account in the settings, a start is tried and says so, rather than made.
            let done = fire_with(&Handle::for_tests(), &board, &Config::default(), &s, &track, cause, &dir, asked_to_move).expect("taken");
            assert_eq!(done.fired, ["f1"]);
            (done.record.map(|r| (r.outcome, r.said)), schedules::change_runs_in(&dir, |r| std::mem::take(&mut r.fired)).unwrap())
        };
        for signed_out in [true, false] {
            let waits = format!("claude:claude:fresh-waits-{signed_out}");
            crate::agentmove::moving_for_tests(&waits, signed_out, false);
            let (record, again) = fresh(&waits, "");
            assert!(matches!(&record, Some((Outcome::Failed, said)) if said.contains("account")), "signed out {signed_out}: it went to start one: {record:?}");
            assert!(again.is_empty() && !crate::agentmove::holds(&waits), "signed out {signed_out}: and the move is let go");
            let going = format!("claude:claude:fresh-going-{signed_out}");
            crate::agentmove::moving_for_tests(&going, signed_out, true);
            for text in ["", "Look at #12 first."] {
                let (record, again) = fresh(&going, text);
                assert_eq!(record, None, "signed out {signed_out}: no session beside the move");
                let [f] = again.as_slice() else { panic!("signed out {signed_out}: {again:?}") };
                assert_eq!((f.schedule.as_str(), f.fresh, f.by_hand, f.text.as_str()), ("b-1", true, true, text));
            }
            assert!(crate::agentmove::leaving(&going), "signed out {signed_out}: what's asked of the bot waits for it");
        }
    }

    /// A session of yours made a bot is told what it is with the first of what's sent to it, which
    /// it's told until something has gone, and never again.
    #[test]
    fn a_session_made_a_bot_is_told_so_once() {
        let dir = crate::fixtures::scratch("bot-adopted");
        let bot = super::super::Bot { id: "b-1".into(), slug: "kestrel".into(), name: "Kestrel".into(), prompt: "Watch the deploys.".into(), ..Default::default() };
        let s = super::super::schedule(&bot);
        let mut runs = schedules::Runs::default();
        runs.of.insert("b-1".into(), Track { thread: Some("claude:atlas:k".into()), n: 1, adopted: true, ..Track::default() });
        let sent = |runs: &schedules::Runs| words_for(&s, &runs.of["b-1"], &["Is staging up?".into()], &dir);
        let done = |outcome: Outcome| Done { record: Some(runner::record(&Cause::default(), outcome, "", Some("claude:atlas:k".into()))), ..Done::default() };
        let text = sent(&runs);
        assert!(text.starts_with("Your user has made this session a bot.") && text.contains("Watch the deploys.") && text.contains("in its session 1.") && text.contains("write what you know of this work into your notes") && text.ends_with("Is staging up?"), "{text}");
        assert!(prompt::glance(&text).is_some(), "it shows as Codealong's own, on a card");
        // Waiting for its turn, or failing, tells it nothing: whatever reaches it first has it all.
        for outcome in [Outcome::Queued, Outcome::Failed] {
            runner::apply_done(&mut runs, "b-1", done(outcome));
            assert!(sent(&runs) == text, "{outcome:?}");
        }
        runner::apply_done(&mut runs, "b-1", done(Outcome::Sent));
        assert_eq!(sent(&runs), "Is staging up?");
    }

    /// A session grown past the context cap hands over as one started afresh does: the next is told
    /// of the one before, of the helpers still at work for it, and what waited and what's new, in
    /// that order, with its notes to read first; the one before goes on the bot's list as having
    /// grown past the cap; what a helper says to it after goes to the new one; and a question it
    /// asked you stays open, the bot's conversation being one across its sessions.
    #[test]
    fn a_session_grown_past_the_cap_hands_over_what_it_had() {
        use super::super::voice::{self, Entry, Kind};
        let dir = crate::fixtures::scratch("bot-full-handover");
        let bot = super::super::Bot { id: "b-1".into(), slug: "kestrel".into(), name: "Kestrel".into(), prompt: "Watch the deploys.".into(), ..Default::default() };
        let s = super::super::schedule(&bot);
        let (old, new) = ("claude:atlas:old", "claude:atlas:new");
        let grown = crate::model::Session { status: Status::Idle, context: Some(crate::model::ContextUse { used: super::super::CONTEXT_CAP + 50_000, window: Some(1_000_000) }), ..crate::fixtures::session(old) };
        let helper = crate::model::Session {
            status: Status::Working,
            title: "Audit the keys".into(),
            helper: Some(crate::model::Helper { parent: Some(old.into()), pr: None, report: true, yours: false }),
            ..crate::fixtures::session("claude:atlas:h")
        };
        let board = Board { lanes: vec![crate::fixtures::lane("/r", vec![grown, helper])], ..Board::default() };
        let track = Track { thread: Some(old.into()), thread_since: Some(1), n: 1, queued: Some(Queued { at: 1, why: vec!["From you".into()], messages: vec!["Check the vault.".into()], ..Queued::default() }), ..Track::default() };
        assert!(runner::full(&board, &s, old));
        assert_eq!(ended(&track, Some(old), false, runner::full(&board, &s, old)), (Some(Ended::Stale), true));

        let text = start_prompt(&board, &Config::default(), &s, &track, &wake_messages(&track, &[], &["And the keys.".into()]), &dir);
        assert!(text.starts_with("Watch the deploys."), "{text}");
        assert!(text.contains(&format!("your notes, {}:", super::super::folder_in(&dir, "b-1").join("notes.md").display())), "{text}");
        assert!(text.contains("in its session 2.") && text.contains(&format!("Session 1 came before you ({old})")), "{text}");
        assert!(text.contains("Still at work for you, and reporting to you: “Audit the keys” (claude:atlas:h)."), "{text}");
        assert!(text.ends_with("Check the vault.\n\nAnd the keys."), "what waited, then what's new: {text}");

        // Once the new one shows (runner.rs `apply`), the old one is its bot's earlier session.
        let mut t = track.clone();
        schedules::took_over(&mut t, new, Some(Ended::Stale), true, 2);
        t.thread = Some(new.into());
        assert_eq!((t.n, t.was.len(), t.was[0].key.as_str(), t.was[0].ended, t.was[0].full), (2, 1, old, Ended::Stale, true));
        let runs = schedules::Runs { of: [("b-1".to_string(), t)].into(), ..Default::default() };
        let bots = super::super::File { bots: vec![bot] };
        assert_eq!(super::super::successor(&bots, &runs, old).as_deref(), Some(new), "a helper's report to the old one goes to the new");
        assert!(super::super::sessions(&bots, &runs)[new].current && !super::super::sessions(&bots, &runs)[old].current);

        // What it asked you before it was taken over from is still open.
        let ask = Entry { kind: Kind::Ask, id: "ask-1".into(), at: 10, session: old.into(), n: 1, text: "Roll back the deploy?".into(), choices: vec!["Yes".into(), "No".into()], ..Entry::default() };
        let took = Entry { kind: Kind::TookOver, at: 20, session: new.into(), n: 2, text: "Session 2 took over: session 1 had grown past 300k tokens of context".into(), ..Entry::default() };
        voice::append_in(&dir, "b-1", &[ask, took]).unwrap();
        assert_eq!(voice::open_asks(&voice::read_in(&dir, "b-1")).iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), ["ask-1"]);
    }

    #[test]
    fn a_new_session_takes_over_for_why_the_one_before_ended() {
        let had = Track { thread: Some("k".into()), ..Track::default() };
        assert_eq!(ended(&had, Some("k"), true, false), (Some(Ended::Fresh), false));
        assert_eq!(ended(&had, Some("k"), true, true), (Some(Ended::Fresh), false), "started afresh by hand, whatever its size");
        assert_eq!(ended(&had, Some("k"), false, false), (Some(Ended::Stale), false));
        assert_eq!(ended(&had, Some("k"), false, true), (Some(Ended::Stale), true));
        assert_eq!(ended(&had, None, false, false), (Some(Ended::Done), false));
        assert_eq!(ended(&had, None, false, true), (Some(Ended::Done), false), "marked done: no session there to have grown");
        assert_eq!(ended(&Track::default(), None, false, false), (None, false), "its first has none before it");
    }
}
