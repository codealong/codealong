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
use crate::util::{now_ms, DAY_MS};

use super::prompt;

/// What was sent to a bot, each whole, in the order it came.
fn messages_of(cause: &Cause) -> Vec<String> {
    cause.found.iter().map(|f| f.text.trim().to_string()).filter(|t| !t.is_empty()).collect()
}

/// A bot's run: what was sent to it goes to its session, waits for it, or starts one.
pub(crate) fn fire(engine: &Handle, board: &Board, cfg: &Config, s: &Schedule, track: &Track, cause: Cause, support: &Path) -> Option<Done> {
    let now = now_ms();
    let messages = messages_of(&cause);
    // A session that takes over is still starting: what's sent waits for it to show.
    if runner::starting(board, s, track) {
        if messages.is_empty() {
            return Some(Done { fired: cause.fired.clone(), ..Done::default() });
        }
        let q = waiting(track, &cause, messages, now);
        return Some(Done { record: Some(runner::record(&cause, Outcome::Queued, "Its new session is still starting: it gets this once it has shown.", None)), queued: Some(Some(q)), fired: cause.fired.clone(), ..Done::default() });
    }
    // What waited for its session's turn goes first, with this, where this goes now.
    let all = with_waiting(track, &messages);
    let mut cause = cause;
    cause.codealong |= track.queued.as_ref().is_some_and(|q| q.codealong);
    let sent = prompt::send(&all);
    let step = match cause.fresh {
        true => runner::start_step(board, cfg, s, "", &[], now, &crate::util::home()),
        false => runner::step(board, cfg, s, track, &sent, &[], now),
    };
    let step = match step {
        Step::Start { mut spec } => {
            spec.prompt = start_prompt(board, cfg, s, track, &all, support);
            Step::Start { spec }
        }
        // Nothing to say to a session that's there.
        Step::Send { .. } | Step::Resume { .. } if all.is_empty() => return Some(Done { fired: cause.fired.clone(), ..Done::default() }),
        other => other,
    };
    let before = runner::target(board, s, Some(track));
    let ends = ended(track, before.as_deref(), cause.fresh);
    let (mut rec, to, queued) = runner::act(engine, board, cfg, s, track, step, &sent, &cause, None, None, support, None);
    if rec.outcome == Outcome::Started {
        rec.ends = ends;
    }
    runner::retire(engine, s, before.as_deref(), &mut rec);
    rec.name = runner::run_name(s, &cause).filter(|_| rec.outcome == Outcome::Started);
    // Waiting, it waits with what waited (act's queue begins from it); gone, what waited went too.
    let queued = match queued {
        Some(mut q) => {
            q.messages.extend(messages);
            q.codealong |= cause.codealong;
            Some(Some(q))
        }
        None if track.queued.is_some() && runner::went(&rec) => Some(None),
        None => None,
    };
    Some(Done { thread: runner::thread_after(s, &to), queued, record: Some(rec), fired: cause.fired.clone(), ..Done::default() })
}

/// What a bot's session is sent now: what waited for its turn to end, then what's new.
fn with_waiting(track: &Track, messages: &[String]) -> Vec<String> {
    track.queued.iter().flat_map(|q| q.messages.iter().cloned()).chain(messages.iter().cloned()).collect()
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
pub(crate) fn deliver(engine: &Handle, cfg: &Config, s: &Schedule, track: &Track, q: Queued) -> Option<Done> {
    let back = || Some(Done { queued: Some(Some(q.clone())), ..Done::default() });
    let board = engine.board();
    let now = now_ms();
    if runner::starting(&board, s, track) {
        return back();
    }
    let count = q.messages.len().max(q.why.len());
    let cause = Cause { why: if count == 1 { q.why.first().cloned().unwrap_or_default() } else { format!("{count} messages that waited") }, codealong: q.codealong, ..Cause::default() };
    let sent = prompt::send(&q.messages);
    let support = crate::config::support_dir();
    // Dropped after a day, and you're told (schedules/mod.rs `dropped_notices`).
    let mut dropped = false;
    let step = match runner::step(&board, cfg, s, track, &sent, &[], now) {
        // Sent now from under its session's box: into its turn, as Send now on a message of yours.
        Step::Wait { key, .. } if runner::sends_now(&board, s, track, &q) => Step::Send { key },
        Step::Wait { .. } if now - q.at <= DAY_MS => return back(),
        Step::Wait { key, .. } => {
            dropped = true;
            Step::Fail { why: format!("{} was busy for a day, so what waited for it was dropped.", runner::title_of(&board, &key)) }
        }
        Step::Start { mut spec } => {
            spec.prompt = start_prompt(&board, cfg, s, track, &q.messages, &support);
            Step::Start { spec }
        }
        other => other,
    };
    let before = runner::target(&board, s, Some(track));
    let ends = ended(track, before.as_deref(), false);
    let (mut rec, went, _) = runner::act(engine, &board, cfg, s, track, step, &sent, &cause, None, None, &support, None);
    if rec.outcome == Outcome::Started {
        rec.ends = ends;
    }
    runner::retire(engine, s, before.as_deref(), &mut rec);
    rec.name = runner::run_name(s, &cause).filter(|_| rec.outcome == Outcome::Started);
    rec.dropped = dropped;
    Some(Done { record: Some(rec), thread: runner::thread_after(s, &went), delivered: true, ..Done::default() })
}

/// Why the session a bot kept going is taken over from by a new one: none before its first. A new
/// one starts while one is there only once that one has gone on long enough, or it's started
/// afresh (runner.rs `step`); with none there, the one it had was marked done or archived.
fn ended(track: &Track, before: Option<&str>, fresh: bool) -> Option<Ended> {
    track.thread.as_ref()?;
    Some(match (fresh, before) {
        (true, _) => Ended::Fresh,
        (false, Some(_)) => Ended::Stale,
        (false, None) => Ended::Done,
    })
}

/// What a bot's new session is told: its standing prompt, who it is, the session before it and the
/// helpers still at work for it, and what was sent to it.
fn start_prompt(board: &Board, cfg: &Config, s: &Schedule, track: &Track, messages: &[String], support: &Path) -> String {
    let notes = super::folder_in(support, &s.id).join("notes.md");
    let before_key = track.thread.clone().or_else(|| track.was.last().map(|p| p.key.clone()));
    let before = before_key.map(|key| prompt::Before {
        n: if track.thread.is_some() { track.n.max(1) } else { track.was.last().map_or(1, |p| p.n) },
        record: record_of(cfg, &key),
        key,
    });
    let helpers = reporting(board, before.iter().map(|b| b.key.as_str()).chain(track.was.iter().map(|p| p.key.as_str())).collect());
    // Started afresh or woken with nothing sent: what it's to do is in its notes.
    let nothing = ["Nothing was sent with this start: go on from your notes.".to_string()];
    let messages = if messages.is_empty() { &nothing[..] } else { messages };
    prompt::start(&s.name, s.bot.as_deref().unwrap_or_default(), &s.run.prompt, &notes, track.n + 1, before.as_ref(), &helpers, messages)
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
        ..Fired::default()
    };
    let said = match item.session.as_deref().and_then(|k| board.session(k)).map(|(_, x)| x) {
        _ if item.starting => format!("To the bot “{name}”, whose new session is starting: it gets this once that has shown."),
        Some(x) if x.live && matches!(x.status, Status::Working | Status::Needs) => format!("To the bot “{name}”, which is busy: its session gets this once its turn ends."),
        Some(_) => format!("To the bot “{name}”."),
        None => format!("To the bot “{name}”, which starts a session for it."),
    };
    match super::post_in(support, asked) {
        Ok(()) => (runner::record(cause, Outcome::Sent, said, item.session.clone()), None, None),
        Err(e) => (runner::record(cause, Outcome::Failed, crate::util::words(e), None), None, None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    }

    #[test]
    fn what_waited_goes_before_what_is_new() {
        let track = Track { queued: Some(Queued { messages: vec!["first".into(), "second".into()], ..Queued::default() }), ..Track::default() };
        assert_eq!(with_waiting(&track, &["third".into()]), vec!["first", "second", "third"]);
        assert_eq!(with_waiting(&Track::default(), &["only".into()]), vec!["only"]);
    }

    #[test]
    fn a_new_session_takes_over_for_why_the_one_before_ended() {
        let had = Track { thread: Some("k".into()), ..Track::default() };
        assert_eq!(ended(&had, Some("k"), true), Some(Ended::Fresh));
        assert_eq!(ended(&had, Some("k"), false), Some(Ended::Stale));
        assert_eq!(ended(&had, None, false), Some(Ended::Done));
        assert_eq!(ended(&Track::default(), None, false), None, "its first has none before it");
    }
}
