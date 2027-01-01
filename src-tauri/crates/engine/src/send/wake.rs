//! Resuming a session that isn't running for another session's message: whether Codealong may,
//! by your settings and how a start links the two (`wakes`); the claims in `woken.json` that keep
//! it from being resumed twice at once (`claim_wake`, `note_waking`); and the resume itself, with
//! the line that says why (`wake`). An agent never resumes one by itself (`ensure_may_resume`).

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{bail, Result};

use super::{quoted, sent, Message, Route, Sender, Sent, RESUMED_FOR_A_MESSAGE};
use crate::config::Config;
use crate::model::{Board, Session};
use crate::start::Place;

/// Why an agent never starts a session that isn't running again, after the session's name:
/// resumed on its words, the session would take them as its user's own prompt, and spend their
/// usage, with nobody at this Mac having asked. A send never resumes one for an agent
/// (`agent_routes`), nor does a resume (`ensure_may_resume`), and the command can't ask for one
/// (actions.rs). The one way round it is Codealong's own, by a setting of yours (`wakes`), with a
/// first line that says the session was resumed for another session's message.
pub(crate) const NOT_STARTED_AGAIN: &str = "isn't running, and a message from another session doesn't start it again, so nothing was sent. Its user can resume it, or `codealong start` starts a new session.";

/// Whether `sender` may start the session `title` names again where it isn't running (start.rs
/// `resume`): you may, from a window here or another of your devices; an agent never does.
pub(crate) fn ensure_may_resume(sender: &Sender, title: &str) -> Result<()> {
    if sender.agent() {
        bail!("{} {NOT_STARTED_AGAIN}", quoted(title));
    }
    Ok(())
}

/// Which session a start says made another (`origins::Store`), and which session stands for that
/// one now: where it moved (`follow_move`), or the session a bot, an orchestrator or a thread
/// schedule keeps going in its place, which its own start made (`schedules::confirmed_successor`).
/// The board lists the helpers an earlier session of theirs started under the one now, which they
/// report to (engine/sessions.rs `apply_origins`), so that one's messages to them, and theirs to
/// it, go as along their start (`wakes`, send.rs `is_known_helper`). The schedules' runs are read
/// only when that's asked.
pub(crate) struct Starts<'a> {
    pub(super) origins: &'a crate::origins::Store,
    pub(super) runs: std::cell::OnceCell<crate::schedules::Runs>,
}

impl<'a> Starts<'a> {
    pub(super) fn new(origins: &'a crate::origins::Store) -> Self {
        Starts { origins, runs: std::cell::OnceCell::new() }
    }

    /// Whether `to` stands for `starter`, a session a start names: it is that session, where it
    /// moved, or the session its schedule's start made to keep going in its place.
    pub(super) fn stands_for(&self, starter: &str, to: &str, exists: impl Fn(&str) -> bool) -> bool {
        let moved = self.origins.follow_move(starter, exists);
        // A runs file that doesn't read has no successors: such a message goes as before, held
        // for you rather than taken along a link nothing shows.
        let runs = self.runs.get_or_init(|| crate::schedules::load_runs().unwrap_or_default());
        moved == to || crate::schedules::confirmed_successor(runs, &moved, |start, now| self.origins.confirmed_copy(start, now)).as_deref() == Some(to)
    }
}

/// How a start links a session that isn't running to the agent's that sends it a message, which
/// Codealong resumes it for (`wakes`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Link {
    /// It started the agent's session, which reports what it was asked for.
    StartedYours,
    /// The agent's session started it, and hands it more of the work it was started for.
    YoursStarted,
    /// No start links them.
    Neither,
}

/// Where an agent's message resumes the session it's for, which isn't running, and how a start
/// links them: a message from any session, with `[sessions] resume_for_any_session` on, else only
/// one along a start that said which session it made (`origins::Store::known_starter_of`), from
/// or to the session that stands for the one it names (`Starts::stands_for`: a bot's session now,
/// for one its earlier session started), with `[sessions] resume_for_sessions_it_started` on, or
/// one from a bot you let wake sessions
/// (`Message::from_bot`). Agents hand each other work and report on it
/// (`codealong session send`), and Claude Code's background service ends a job left idle at its
/// prompt for an hour, so the session a message is for has often stopped: a session waiting to
/// hear back would never hear, and one handed more of its work could only be replaced by a new one
/// (`codealong start`) that knows none of what it did. Codealong resumes it by itself, by your
/// setting (`wake`), out of sight (`start::resume_out_of_sight`, `out_of_sight`): the session is
/// told it had stopped and whose message it is, and the agent that it was resumed. Never one you
/// archived or marked done, one whose harness doesn't go on by a resume (a Claude app session goes
/// on in its app), nor one that skips permission prompts where the message doesn't claim its
/// permission class (`!msg.bypasses`), or may as far as Codealong can tell (`holds`,
/// `Adapter::would_hold_messages`): running, it would hold the message for you (claude/peer.rs),
/// and as a resume's prompt it would act on it unasked. None for
/// a message from no session, which goes no further than an agent's does (`agent_routes`); an
/// error says why one from a session isn't resumed.
pub(super) fn wakes(cfg: &Config, starts: &Starts, exists: impl Fn(&str) -> bool, msg: &Message, session: &Session, routes: &[Route], holds: impl FnOnce() -> bool, place: impl FnOnce() -> Option<Place>) -> Result<Option<(Place, Link)>> {
    let Some(from) = msg.sender.agent_key() else { return Ok(None) };
    let resumes = routes.iter().any(|r| matches!(r, Route::Resume));
    if session.live || !resumes {
        return Ok(None);
    }
    let started = |child: &str, by: &str| starts.origins.known_starter_of(child).is_some_and(|p| starts.stands_for(p, by, &exists));
    let link = if started(from, &session.key) {
        Link::StartedYours
    } else if started(&session.key, from) {
        Link::YoursStarted
    } else {
        Link::Neither
    };
    let linked_whom = match link {
        Link::StartedYours => Some("one it started"),
        Link::YoursStarted => Some("the one that started it"),
        Link::Neither => None,
    };
    let bot = msg.from_bot.as_ref().map(|(s, w)| (s.as_str(), *w));
    let place = crate::wakeask::check_auto_wake(cfg, session, linked_whom, bot, msg.bypasses, holds, place)?;
    Ok(Some((place, link)))
}

/// The sessions being started or resumed lately (`wake`, `tell_waking`, `start::move_to`,
/// `start::move_to_folder`, `start::resume`), each with when (epoch ms): `woken.json` next to the
/// config, which the app and the `codealong` command share, since with the app closed each
/// command sends by itself. The board goes on saying a session isn't running for a few seconds
/// after it's launched or moved (until the next scan finds it, and `claude::Reader::closed_copies`
/// lists a move's copy stopped as soon as `origins.json` notes it), and an automatic wake then
/// would resume it a second time, beside the first.
fn woken_path() -> std::path::PathBuf {
    crate::config::support_dir().join("woken.json")
}

/// What `woken.json` holds, for the error when it doesn't read as that.
const WOKEN: &str = "a list of sessions resumed for a message";

/// How long after a session was resumed for a message another isn't resumed for: the board has
/// it running well before, or the resume came to nothing and another may try.
const WAKING_MS: i64 = 120_000;

/// Claims a resume of the session `key` for a message `now` in `woken`, which this prunes: not
/// while it was resumed for one less than `WAKING_MS` ago. Says whether it claimed it.
fn claim_wake(woken: &mut BTreeMap<String, i64>, key: &str, now: i64) -> bool {
    woken.retain(|_, at| now - *at < WAKING_MS);
    if woken.contains_key(key) {
        return false;
    }
    woken.insert(key.to_string(), now);
    true
}

/// A claim in `woken.json` held while a session starts or resumes (`note_waking`, `resume_once`).
/// Dropping it releases the claim so a failed launch doesn't block retries for `WAKING_MS`; call
/// `keep` once the launch is under way so the claim stays until the board sees it live.
pub(crate) struct WakeClaim {
    path: std::path::PathBuf,
    key: String,
    at: i64,
    kept: bool,
}

impl WakeClaim {
    pub(crate) fn keep(mut self) {
        self.kept = true;
    }
}

impl Drop for WakeClaim {
    fn drop(&mut self) {
        if !self.kept {
            release_wake_in(&self.path, &self.key, self.at);
        }
    }
}

/// Claims `key` in `path` at `now` (`claim_wake`), returning a guard that releases the claim on
/// drop unless kept (`WakeClaim::keep`), or `None` when `key` was claimed already.
fn claim_wake_in(path: &Path, key: &str, now: i64) -> Result<Option<WakeClaim>> {
    let mut claimed = false;
    crate::store::change(path, WOKEN, |woken: &mut BTreeMap<String, i64>| {
        let before = woken.clone();
        claimed = claim_wake(woken, key, now);
        *woken != before
    })?;
    Ok(claimed.then(|| WakeClaim { path: path.to_path_buf(), key: key.to_string(), at: now, kept: false }))
}

fn release_wake_in(path: &Path, key: &str, at: i64) {
    // It didn't go on, so the next message may try again. A file that can't be changed now only
    // keeps that one waiting out `WAKING_MS`.
    let _ = crate::store::change(path, WOKEN, |woken: &mut BTreeMap<String, i64>| woken.get(key) == Some(&at) && woken.remove(key).is_some());
}

/// Notes in `woken.json` that `key` is starting or resuming right now (`start::move_to`,
/// `start::move_to_folder`, `start::resume`), so an automatic wake (`resume_once`: a PR nudge or
/// an agent message) doesn't start a second copy while its terminal or background job is booting
/// and the board still shows it stopped. Returns a guard when it placed the claim, or `None` when
/// `key` was claimed already (e.g. by `resume_once`) or the file couldn't be updated.
pub(crate) fn note_waking(key: &str) -> Option<WakeClaim> {
    match claim_wake_in(&woken_path(), key, crate::util::now_ms()) {
        Ok(claim) => claim,
        Err(e) => {
            eprintln!("Couldn't note that {key} is starting: {e:#}");
            None
        }
    }
}

/// Resumes the session `place` on `prompt` as Codealong does by itself, on the account's own
/// model, as a send from its box resumes it unless you pick another. It's claimed first
/// (`claim_wake`), so a message or news sent while another resumes it, or just after, comes again
/// once it runs rather than resuming it twice: None when it was claimed already. The claim is only
/// the file's lock long, so nothing waits on another session's resume.
pub(super) fn resume_once(board: &Board, cfg: &Config, session: &Session, place: Place, prompt: &str) -> Result<Option<crate::start::Resumed>> {
    let key = session.key.as_str();
    let Some(claim) = claim_wake_in(&woken_path(), key, crate::util::now_ms())? else {
        return Ok(None);
    };
    let how = crate::start::ResumeIn { place, model: None, effort: None, mode: None };
    let resumed = crate::start::resume(board, cfg, key, &how, prompt, &Sender::Codealong)?;
    claim.keep();
    Ok(Some(resumed))
}

/// Resumes the session `place` on an agent's message, as `wakes` allows (`resume_once`): as
/// Codealong resumes one by itself, the message led by the line that says it had stopped and was
/// resumed for another session's message, not its user's (`RESUMED_FOR_A_MESSAGE`), then by the
/// agent's byline, which says whose it is and how to answer; the agent is told it wasn't running.
/// What `wakes` found still holds once it's claimed. Where its harness goes on with a copy, a copy
/// resumed for the session that started it carries on that start (`origins::carry_start`), so
/// that session can resume the copy in turn, and `actions::hand_over` archives the old session.
pub(super) fn wake(engine: Option<&crate::engine::Handle>, board: &Board, cfg: &Config, session: &Session, woken: (Place, Link), msg: &Message) -> Result<Sent> {
    let prompt = format!("{RESUMED_FOR_A_MESSAGE}\n\n{}", msg.text.trim());
    wake_with(engine, cfg, session, woken, || resume_once(board, cfg, session, woken.0, &prompt), crate::origins::carry_start)
}

fn wake_with(
    engine: Option<&crate::engine::Handle>,
    cfg: &Config,
    session: &Session,
    (place, link): (Place, Link),
    resume: impl FnOnce() -> Result<Option<crate::start::Resumed>>,
    carry_start: impl FnOnce(&str, &str),
) -> Result<Sent> {
    let key = session.key.as_str();
    let Some(resumed) = resume()? else {
        bail!("{} is being resumed for another message sent to it just now, so yours wasn't sent: send it again in a minute, once it's running.", quoted(&session.title));
    };
    let copied = resumed.key.as_deref().filter(|k| *k != session.key);
    if let Some(copy) = copied {
        if link == Link::YoursStarted {
            carry_start(copy, key);
        }
        if let Some(engine) = engine {
            crate::actions::hand_over(engine, key, copy);
        }
    }
    let copy = copied.map(|k| format!(" It goes on as {k}: send there from now on.")).unwrap_or_default();
    let why = match link {
        Link::StartedYours => "; it started your session",
        Link::YoursStarted => "; your session started it",
        Link::Neither => "",
    };
    Ok(sent(format!("{} wasn't running{why}, so Codealong resumed it {} with your message and told it it had stopped.{copy}", quoted(&session.title), crate::start::place_words(place, cfg))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::tests::{board_with, starts_in, Stand};
    use super::super::Way;
    use crate::model::{Harness, Status};

    /// A bot you let wake sessions (`--may-wake`) has a stopped session resumed for its message
    /// with resuming for another session's turned off, even one that skips permission prompts,
    /// whose permission class its message claims. One you haven't let is refused, saying how you
    /// would; an earlier session of the bot's goes no further than any agent's.
    #[test]
    fn a_bot_let_wake_sessions_has_a_stopped_one_resumed_for_its_message() {
        let notes = Session { title: "Release notes".into(), live: false, status: Status::Stopped, ..Session::new(Harness::Claude, "claude2", "notes") };
        let (now, before) = ("antigravity:agy:watch-now", "antigravity:agy:watch-before");
        let with_bot = |send: bool, wake: bool| Board {
            bots: vec![crate::bots::Item {
                bot: crate::bots::Bot { id: "b-1".into(), slug: "watch".into(), may: crate::bots::May { send, start: false, wake }, ..crate::bots::Bot::default() },
                session: Some(now.into()),
                kept: Some(now.into()),
                past: vec![crate::schedules::PastSession { key: before.into(), ..Default::default() }],
                ..Default::default()
            }],
            ..board_with(notes.clone())
        };
        let mut cfg = Config::default();
        cfg.sessions.resume_for_any_session = false;
        let origins = crate::origins::Store::default();
        let message = |board: &Board, from: &str, holds: bool| {
            let sender = Sender::Agent(Some(from.into()));
            let msg = Message::new(board, &cfg, "PR #12 merged.", &sender, false);
            let woken = wakes(&cfg, &starts_in(&origins), |k| board.session(k).is_some(), &msg, &notes, &[Route::Resume], || holds, || Some(Place::Background)).map_err(|e| e.to_string());
            (msg.bypasses, woken)
        };
        assert_eq!(message(&with_bot(true, true), now, true), (true, Ok(Some((Place::Background, Link::Neither)))));
        let (bypasses, refused) = message(&with_bot(true, false), now, false);
        assert!(!bypasses);
        assert!(refused.as_ref().unwrap_err().contains("`codealong bot edit watch --may-wake`"), "{refused:?}");
        let (bypasses, refused) = message(&with_bot(false, true), now, false);
        assert!(!bypasses && refused.is_err(), "it may not message sessions at all");
        let (bypasses, refused) = message(&with_bot(true, true), before, false);
        assert!(!bypasses);
        assert!(refused.as_ref().is_err_and(|e| !e.contains("--may-wake")), "{refused:?}");

        // A helper spawned by a waking bot does NOT inherit `--may-wake`: its message needs
        // approval (with `NeedsWakeApproval`) instead of auto-waking or claiming bypass class.
        let helper_key = "claude:claude:ask-you-helper";
        let mut helper_session = Session { key: helper_key.into(), title: "Ask-you helper".into(), live: true, status: Status::Working, ..Session::new(Harness::Claude, "claude", "ask-you") };
        helper_session.helper = Some(crate::model::Helper { parent: Some(now.into()), report: true, yours: false, pr: None });
        let mut board_with_helper = with_bot(true, true);
        board_with_helper.lanes[0].sessions.push(helper_session);
        let sender = Sender::Agent(Some(helper_key.into()));
        let msg = Message::new(&board_with_helper, &cfg, "Rebuild launcher.", &sender, false);
        assert!(!msg.bypasses, "helper of a waking bot must not inherit bypasses");
        let err = wakes(&cfg, &starts_in(&origins), |k| board_with_helper.session(k).is_some(), &msg, &notes, &[Route::Resume], || true, || Some(Place::Background)).unwrap_err();
        let wake = err.downcast_ref::<crate::wakeask::NeedsWakeApproval>().expect("helper wake refusal must carry NeedsWakeApproval");
        assert!(wake.escalates, "target holding messages should mark escalates");
        assert_eq!(wake.bot_slug, None, "helper is not the bot's own session");

        // An archived stopped session never yields NeedsWakeApproval even when the setting is off.
        let archived_notes = Session { archived: true, ..notes.clone() };
        let err = wakes(&cfg, &starts_in(&origins), |k| board_with_helper.session(k).is_some(), &msg, &archived_notes, &[Route::Resume], || false, || Some(Place::Background)).unwrap_err();
        assert!(err.downcast_ref::<crate::wakeask::NeedsWakeApproval>().is_none(), "archived sessions must never be held for Resume & send");
        assert!(err.to_string().contains("archived it or marked it done"));
    }

    /// A session that isn't running is resumed out of sight for any session's message, as the
    /// setting has it; with that off, only for one from a session it started or from the one that
    /// started it, as the other has it. Never where both are off, it's archived, its harness doesn't
    /// go on by a resume, or it would hold the message for its user, nor for a message from no
    /// session.
    #[test]
    fn a_session_that_isnt_running_is_resumed_for_another_sessions_message() {
        use crate::model::OriginHow;
        use crate::origins::{Entry, Store};
        let entry = |from: &str, how: OriginHow, known: bool| Entry { from: from.into(), how, at: 1, helper: false, report: false, known };
        let mut origins = Store::default();
        origins.sessions.insert("claude:claude2:child".into(), entry("claude:claude2:boss", OriginHow::Started, true));
        // Matched to its start afterwards, a fork of it, or another's.
        origins.sessions.insert("codex:codex:matched".into(), entry("claude:claude2:boss", OriginHow::Started, false));
        origins.sessions.insert("claude:claude2:copy".into(), entry("claude:claude2:boss", OriginHow::Fork, true));
        origins.sessions.insert("claude:claude2:other".into(), entry("claude:claude2:else", OriginHow::Started, true));
        origins.sessions.insert("claude:claude2:twin".into(), entry("claude:claude2:boss", OriginHow::Started, true));
        let boss = Session { key: "claude:claude2:boss".into(), title: "Cloud SQL CPU spike".into(), live: false, status: Status::Stopped, ..Session::new(Harness::Claude, "claude2", "boss") };
        let board = board_with(boss.clone());
        let cfg = Config::default();
        let senders = ["claude:claude2:child", "codex:codex:matched", "claude:claude2:copy", "claude:claude2:other"].map(|k| Sender::Agent(Some(k.into())));
        let resumes = [Route::Resume];
        let wakes_for = |cfg: &Config, sender: &Sender, s: &Session, routes: &[Route], bypasses: bool, holds: bool| {
            let mut msg = Message::new(&board, cfg, "PR #1199 is open.", sender, false);
            msg.bypasses = bypasses;
            wakes(cfg, &starts_in(&origins), |k| board.session(k).is_some(), &msg, s, routes, || holds, || Some(Place::Background)).map_err(|e| e.to_string())
        };
        let woken = |link| Ok(Some((Place::Background, link)));
        assert_eq!(wakes_for(&cfg, &senders[0], &boss, &resumes, false, false), woken(Link::StartedYours));
        // Any other session's message too, saying no start links them.
        for sender in &senders[1..] {
            assert_eq!(wakes_for(&cfg, sender, &boss, &resumes, false, false), woken(Link::Neither), "{sender:?}");
        }
        // From no session, to a running one, or to one that goes on in its app: no further than
        // any agent's message goes.
        for sender in [Sender::Agent(None), Sender::You, Sender::Codealong] {
            assert_eq!(wakes_for(&cfg, &sender, &boss, &resumes, false, false), Ok(None), "{sender:?}");
        }
        let running = Session { live: true, status: Status::Idle, ..boss.clone() };
        assert_eq!(wakes_for(&cfg, &senders[3], &running, &resumes, false, false), Ok(None));
        assert_eq!(wakes_for(&cfg, &senders[3], &boss, &[Stand(Way::ClaudeApp).into()], false, false), Ok(None));
        // Each of the rest says why not.
        let archived = Session { archived: true, ..boss.clone() };
        assert!(wakes_for(&cfg, &senders[3], &archived, &resumes, false, false).unwrap_err().contains("archived it or marked it done"));
        let held = wakes_for(&cfg, &senders[3], &boss, &resumes, false, true).unwrap_err();
        assert!(held.starts_with("“Cloud SQL CPU spike” isn't running, and it skips permission prompts (or may: Codealong can't tell) where your session doesn't"), "{held}");
        // One that skips them too is no hold.
        assert_eq!(wakes_for(&cfg, &senders[3], &boss, &resumes, true, true), woken(Link::Neither));
        let mut msg = Message::new(&board, &cfg, "hi", &senders[3], false);
        msg.bypasses = true;
        assert!(wakes(&cfg, &starts_in(&origins), |k| board.session(k).is_some(), &msg, &boss, &resumes, || false, || None).unwrap_err().to_string().contains("can't resume it out of sight"));

        // With any session's turned off, only along a start, either way.
        let mut starts = Config::default();
        starts.sessions.resume_for_any_session = false;
        assert_eq!(wakes_for(&starts, &senders[0], &boss, &resumes, false, false), woken(Link::StartedYours));
        for sender in &senders[1..] {
            assert!(wakes_for(&starts, sender, &boss, &resumes, false, false).unwrap_err().contains("turned off resuming a session for another session's message"), "{sender:?}");
        }
        let child = Session { key: "claude:claude2:child".into(), title: "Prescient follow-ups".into(), live: false, status: Status::Stopped, ..Session::new(Harness::Claude, "claude2", "child") };
        let from_boss = Sender::Agent(Some("claude:claude2:boss".into()));
        assert_eq!(wakes_for(&starts, &from_boss, &child, &resumes, false, false), woken(Link::YoursStarted));
        assert_eq!(wakes_for(&cfg, &from_boss, &child, &resumes, false, false), woken(Link::YoursStarted));
        // If boss moved to another account, the moved copy keeps the start link in both directions.
        let mut moved_origins = origins.clone();
        moved_origins.sessions.insert("claude:claude:boss2".into(), entry("claude:claude2:boss", OriginHow::Fork, true));
        let boss2 = Session { key: "claude:claude:boss2".into(), account: "claude".into(), ..boss.clone() };
        let moved_board = Board { lanes: vec![crate::fixtures::lane("/w", vec![Session { archived: true, ..boss.clone() }, boss2.clone(), child.clone()])], ..Board::default() };
        let wakes_moved = |sender: &Sender, s: &Session| {
            let msg = Message::new(&moved_board, &starts, "Update.", sender, false);
            wakes(&starts, &starts_in(&moved_origins), |k| moved_board.session(k).is_some(), &msg, s, &resumes, || false, || Some(Place::Background)).map_err(|e| e.to_string())
        };
        assert_eq!(wakes_moved(&senders[0], &boss2), woken(Link::StartedYours));
        assert_eq!(wakes_moved(&Sender::Agent(Some("claude:claude:boss2".into())), &child), woken(Link::YoursStarted));
        assert!(wakes_moved(&from_boss, &child).is_err(), "archived original no longer holds the start link");
        // Not one only matched to its start afterwards, a fork of it, one another started, nor
        // another session the same one started.
        for key in ["codex:codex:matched", "claude:claude2:copy", "claude:claude2:other"] {
            let s = Session { key: key.into(), ..child.clone() };
            assert!(wakes_for(&starts, &from_boss, &s, &resumes, false, false).is_err(), "{key}");
        }
        assert!(wakes_for(&starts, &Sender::Agent(Some("claude:claude2:twin".into())), &child, &resumes, false, false).is_err());
        // With both off, none; with any session's on, the other is part of it.
        let mut off = starts.clone();
        off.sessions.resume_for_sessions_it_started = false;
        assert!(wakes_for(&off, &senders[0], &boss, &resumes, false, false).unwrap_err().contains("turned off resuming a session for one it started, or for any session"));
        assert!(wakes_for(&off, &from_boss, &child, &resumes, false, false).unwrap_err().contains("turned off resuming a session for the one that started it"));
        let any = Config { sessions: crate::config::SessionsCfg { resume_for_sessions_it_started: false, ..Config::default().sessions }, ..Config::default() };
        assert_eq!(wakes_for(&any, &senders[0], &boss, &resumes, false, false), woken(Link::StartedYours));
        assert!(wakes_for(&starts, &from_boss, &Session { archived: true, ..child.clone() }, &resumes, false, false).unwrap_err().contains("archived it or marked it done"));
        assert!(wakes_for(&starts, &from_boss, &child, &resumes, false, true).unwrap_err().contains("where your session doesn't"));
    }

    /// A session resumed for a message isn't resumed again for another until the board has had
    /// time to find it running, and then may be, should that resume have come to nothing.
    #[test]
    fn a_session_resumed_for_a_message_isnt_resumed_again_at_once() {
        let mut woken = BTreeMap::new();
        assert!(claim_wake(&mut woken, "claude:claude2:boss", 1_000));
        assert!(!claim_wake(&mut woken, "claude:claude2:boss", 6_000));
        assert!(claim_wake(&mut woken, "codex:codex:other", 6_000));
        assert_eq!(woken.len(), 2);
        assert!(claim_wake(&mut woken, "claude:claude2:boss", 1_000 + WAKING_MS));
        assert_eq!(woken, BTreeMap::from([("claude:claude2:boss".to_string(), 1_000 + WAKING_MS), ("codex:codex:other".to_string(), 6_000)]));
        // Claimed through the file, as the app and the command each do.
        let path = crate::store::test_dir("woken").join("woken.json");
        let claim = |at: i64| {
            let mut claimed = false;
            crate::store::change(&path, WOKEN, |w: &mut BTreeMap<String, i64>| {
                claimed = claim_wake(w, "claude:claude2:boss", at);
                claimed
            })
            .unwrap();
            claimed
        };
        assert!(claim(1_000) && !claim(2_000) && claim(1_000 + WAKING_MS));
    }

    /// A kept wake claim (placed when a move or resume launches) blocks a second automatic wake
    /// until `WAKING_MS` passes; a dropped claim (a launch that failed before starting) releases
    /// immediately; and a nested attempt while claimed returns `None` without releasing the outer
    /// claim.
    #[test]
    fn wake_claim_blocks_double_launch_and_releases_on_drop() {
        let path = crate::store::test_dir("woken-claim").join("woken.json");
        let copy = "claude:claude:copy-1";
        // Dropped without `keep`: launch failed, so the next wake claims it right away.
        let failed = claim_wake_in(&path, copy, 1_000).unwrap().expect("fresh claim");
        assert!(claim_wake_in(&path, copy, 1_500).unwrap().is_none(), "blocked while launch is in flight");
        drop(failed);
        // Kept: launch succeeded, so an automatic wake (PR nudge, agent message) while the
        // terminal boots is blocked until `WAKING_MS` has passed.
        let kept = claim_wake_in(&path, copy, 2_000).unwrap().expect("released on drop");
        assert!(claim_wake_in(&path, copy, 2_500).unwrap().is_none(), "nested claim is None");
        kept.keep();
        assert!(claim_wake_in(&path, copy, 3_000).unwrap().is_none(), "kept claim stays after scope");
        // After `WAKING_MS`, it expires and can be claimed again.
        let later = claim_wake_in(&path, copy, 2_000 + WAKING_MS).unwrap().expect("expired");
        later.keep();
    }

    /// Waking a stopped session for another agent's message hands over to its copy (carrying the
    /// start origin first when the sender started it, then archiving the old session). A resume
    /// that stays on the same key, returns no key, or has no engine handle archives nothing.
    #[test]
    fn waking_a_session_as_a_copy_carries_start_then_archives_the_old_session() {
        use crate::engine::Handle;
        use crate::start::Resumed;
        const OLD: &str = "claude:northwind:kestrel-old";
        const COPY: &str = "claude:northwind:kestrel-copy";
        let stopped = Session { key: OLD.into(), title: "Kestrel sync".into(), live: false, status: Status::Stopped, ..Session::new(Harness::Claude, "northwind", "kestrel-old") };
        let cfg = Config::default();

        // Copy with Link::YoursStarted: carry_start runs before hand_over archives OLD.
        let (engine, archived) = Handle::for_tests_archiving(board_with(stopped.clone()));
        let mut carried = Vec::new();
        let out = wake_with(
            Some(&engine),
            &cfg,
            &stopped,
            (Place::Background, Link::YoursStarted),
            || Ok(Some(Resumed { key: Some(COPY.into()), sent: super::sent("Resumed.".into()) })),
            |copy, key| {
                assert!(archived.lock().unwrap().is_empty(), "hand_over archived before carry_start ran");
                carried.push((copy.to_string(), key.to_string()));
            },
        )
        .unwrap();
        assert!(out.message.contains(COPY), "{}", out.message);
        assert_eq!(carried, vec![(COPY.to_string(), OLD.to_string())]);
        assert_eq!(*archived.lock().unwrap(), vec![(OLD.to_string(), true)]);
        assert!(engine.read(|b| b.session(OLD).is_some_and(|(_, s)| s.archived)));

        // Copy with another link: still archives OLD without calling carry_start.
        let (engine, archived) = Handle::for_tests_archiving(board_with(stopped.clone()));
        let mut carried = false;
        wake_with(
            Some(&engine),
            &cfg,
            &stopped,
            (Place::Background, Link::Neither),
            || Ok(Some(Resumed { key: Some(COPY.into()), sent: super::sent("Resumed.".into()) })),
            |_, _| carried = true,
        )
        .unwrap();
        assert!(!carried);
        assert_eq!(*archived.lock().unwrap(), vec![(OLD.to_string(), true)]);

        // Same key or None: neither carry_start nor archive runs.
        for returned in [Some(OLD.to_string()), None] {
            let (engine, archived) = Handle::for_tests_archiving(board_with(stopped.clone()));
            let mut carried = false;
            wake_with(
                Some(&engine),
                &cfg,
                &stopped,
                (Place::Background, Link::YoursStarted),
                || Ok(Some(Resumed { key: returned.clone(), sent: super::sent("Resumed.".into()) })),
                |_, _| carried = true,
            )
            .unwrap();
            assert!(!carried, "must not carry_start for {returned:?}");
            assert!(archived.lock().unwrap().is_empty(), "must archive nothing for {returned:?}");
        }

        // Without an engine handle (`send::send`), a copy doesn't fail or archive.
        let mut carried = false;
        let out = wake_with(
            None,
            &cfg,
            &stopped,
            (Place::Background, Link::YoursStarted),
            || Ok(Some(Resumed { key: Some(COPY.into()), sent: super::sent("Resumed.".into()) })),
            |_, _| carried = true,
        )
        .unwrap();
        assert!(carried && out.message.contains(COPY));
    }
}
