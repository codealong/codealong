//! Session and worktree lifecycle: start, fork, move/handoff and close. Mark as done is done.rs.

use serde::Deserialize;

use super::*;

/// Where each account here can start a session.
pub(super) fn start_options(engine: &Handle, _: &Call) -> Result<Value, String> {
    to_value(crate::start::options_here(&engine.board()).map_err(words)?)
}

/// Where `codealong start` run here would start what the command on another device was given.
pub(super) fn start_pick(engine: &Handle, c: &Call) -> Result<Value, String> {
    let asked: params::StartPick = c.read()?;
    to_value(picked_for_device(&engine.board(), &*cfg()?, &asked, crate::util::now_ms(), &crate::util::home())?)
}

/// `start::picked`, but for a helper in a boundary, which is only ever started from this device: what
/// it's handed and says back stays here.
fn picked_for_device(board: &crate::model::Board, cfg: &crate::config::Config, asked: &params::StartPick, now: i64, home: &std::path::Path) -> Result<crate::start::StartSpec, String> {
    let spec = crate::start::picked(board, cfg, asked, now, home).map_err(words)?;
    if asked.helper && crate::boundary::group_of(cfg, &spec.account).is_some() {
        return Err("A helper in a boundary stays on its own machine.".into());
    }
    Ok(spec)
}

/// Starts a session in a worktree here and links it to its todos.
pub(super) fn start(engine: &Handle, c: &Call) -> Result<Value, String> {
    let author = crate::acp::QueueAuthor::from_sender(&sender_of(c.from));
    to_value(crate::start::start_here_as(engine, &asked_by(spec_of(c.params)?, c.from), author, None).map_err(words)?)
}

/// The start as whoever asked may have it: only the `codealong` command names the session that
/// asked for it (`StartSpec::from`), and only as the session that ran it. Another device's
/// start names none, since an agent there could otherwise start a helper of a session here and
/// have its messages to that session go unheld (send.rs `from_its_helper`).
pub(super) fn asked_by(spec: crate::start::StartSpec, from: &From) -> crate::start::StartSpec {
    let ran = match from {
        From::Command(Some(key)) => spec.from.as_deref() == Some(key.as_str()),
        _ => false,
    };
    if ran { spec } else { crate::start::StartSpec { from: None, helper: false, report: false, ..spec } }
}

pub(super) fn spec_of(params: &Value) -> Result<crate::start::StartSpec, String> {
    params::Start::deserialize(params).map(|p| p.spec).map_err(|_| "The request has no start.".to_string())
}

/// A start in another device's worktree, as that device knows it, with none of the todos: they
/// are this device's, and it has its own list.
pub(super) fn start_there(params: Value, lane: &str) -> Result<Value, String> {
    let spec = crate::start::StartSpec { lane_id: lane.to_string(), todos: Vec::new(), from: None, helper: false, report: false, ..spec_of(&params)? };
    to_value(params::Start { spec })
}

/// The session another device started, by the key it has here.
pub(super) fn started_back(v: Value, device: &str) -> Result<Value, String> {
    let mut started: crate::start::Started = typed(v)?;
    started.key = started.key.map(|k| peerfeed::remote_key(device, &k));
    to_value(started)
}

/// An agent mustn't continue a flagged conversation by copying it first. A user's fork is
/// still theirs to ask for. Remote forks are checked before forwarding, while who asked is known.
pub(crate) fn ensure_fork_not_blocked(board: &crate::model::Board, key: &str, from: &From) -> Result<(), String> {
    if matches!(from, From::Command(_)) && board.automation_blocked(key) {
        return Err("Its provider flagged this session, so automatic forks are blocked in Settings › Automation.".into());
    }
    Ok(())
}

/// Forks it into a copy that goes on without a window, on `prompt` when there's one
/// (`start::fork_background`). Forked from one of its side conversations, the copy is told what
/// was said there first (`side::fork_prompt`): the side conversation runs on this device, as the
/// session does, so what it said is here.
pub(super) fn fork(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Fork = c.read()?;
    let board = engine.board();
    let key = c.session()?;
    ensure_fork_not_blocked(&board, key, c.from)?;
    if let Some(point) = p.point {
        let first = matches!(point, api::ForkPoint::First { .. });
        let has_prompt = !p.prompt.trim().is_empty();
        if p.side.is_some() || first != has_prompt {
            return Err("Only a fork at the first message starts on a prompt.".into());
        }
        let started = crate::start::fork_from(&board, &*cfg()?, key, point, &p.prompt).map_err(words)?;
        if let Some(copy) = started.key.as_deref().filter(|_| opens_on_yours(point, c.from)) {
            crate::origins::began_afresh(copy);
        }
        return forked(engine, &board, key, started);
    }
    let prompt = match p.side.as_deref().map(str::trim).filter(|id| !id.is_empty()) {
        Some(id) => crate::side::fork_prompt(key, id, &p.prompt).map_err(words)?,
        None => p.prompt,
    };
    forked(engine, &board, key, crate::start::fork_background(&board, &*cfg()?, key, &prompt).map_err(words)?)
}

/// Whether a fork opens on words of yours, with nothing copied before them: one at the first
/// message, asked for where what's sent is yours (`sender_of`), not by the command or a device,
/// where an agent may have written it.
fn opens_on_yours(point: api::ForkPoint, from: &From) -> bool {
    matches!(point, api::ForkPoint::First { .. }) && sender_of(from) == crate::send::Sender::You
}

/// What a fork started, its copy wearing the session's labels, when its harness said which
/// session the copy is at once: it carries on the same work.
pub(super) fn forked(engine: &Handle, board: &crate::model::Board, key: &str, started: crate::start::Started) -> Result<Value, String> {
    if let Some(copy) = started.key.as_deref().filter(|k| *k != key) {
        labels_follow(engine, board, key, copy);
    }
    to_value(started)
}

/// Puts a session's labels on the copy that goes on with its work (a move's, a fork's), by their
/// ids here.
pub(crate) fn labels_follow(engine: &Handle, board: &crate::model::Board, key: &str, copy: &str) {
    let ids: Vec<String> = board.session(key).map(|(_, s)| s.labels.iter().map(|l| l.id.clone()).collect()).unwrap_or_default();
    if ids.is_empty() {
        return;
    }
    if let Err(e) = engine.label(vec![copy.to_string()], ids, Vec::new()) {
        eprintln!("Couldn't put {key}'s labels on {copy}: {e}");
    }
}

/// Forks it from before a prompt of yours, your edit of it in its place (`start::fork_from`).
pub(super) fn fork_from(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Edit = c.read()?;
    let board = engine.board();
    let key = c.session()?;
    ensure_fork_not_blocked(&board, key, c.from)?;
    if p.prompt.trim().is_empty() {
        return Err("Write what the copy should start on.".into());
    }
    let point = api::ForkPoint::Before { cursor: p.cursor };
    forked(engine, &board, key, crate::start::fork_from(&board, &*cfg()?, key, point, &p.prompt).map_err(words)?)
}

/// Forks it into a new terminal in its folder (`start::fork`).
pub(super) fn fork_terminal(engine: &Handle, c: &Call) -> Result<Value, String> {
    let board = engine.board();
    let key = c.session()?;
    ensure_fork_not_blocked(&board, key, c.from)?;
    forked(engine, &board, key, crate::start::fork(&board, &*cfg()?, key).map_err(words)?)
}

/// Moves or hands off a session to another account (same harness or cross-provider,
/// `handoff::run_move`), or with `lane` to that worktree.
pub(super) fn move_session(engine: &Handle, c: &Call) -> Result<Value, String> {
    to_value(crate::handoff::run_move(engine, &*cfg()?, c.session()?, c.read()?, c.from)?)
}

/// CLI handoff (`codealong session handoff`, `handoff::run_handoff`).
pub(super) fn handoff_session(engine: &Handle, c: &Call) -> Result<Value, String> {
    crate::handoff::run_handoff(engine, cfg, c.session()?, c.read()?, c.from)
}

/// The copy a session moved into takes its place: the todos it was on, as their primary session
/// where it was theirs, its labels, pin slot, quiet/own/talking/snooze marks, side conversations,
/// Kanban/Canvas cards, held outbox messages, terminals, and schedules. The session itself is
/// archived. Resumes that go on as a copy (schedules, PR nudges, agent wakes, send resumes,
/// automatic reviews) hand over the same way through `Handle::hand_over` (`engine/handover.rs`).
pub(crate) fn hand_over(engine: &Handle, key: &str, copy: &str) {
    hand_over_leg(engine, key, copy, None);
}

/// Like `hand_over`, carrying the durable `origins::MoveLeg::id` allocated when the move was
/// registered at launch so delayed handover never creates a phantom move after a round trip.
pub(crate) fn hand_over_leg(engine: &Handle, key: &str, copy: &str, leg_id: Option<u64>) {
    if let Err(e) = engine.hand_over_leg(key, copy, leg_id) {
        eprintln!("Moved {key}, but couldn't hand it over to {copy}: {e:#}");
    }
}

pub(crate) fn archive_moved(engine: &Handle, key: &str) {
    if let Err(e) = engine.archive(key, true) {
        eprintln!("Moved {key}, but couldn't archive it: {e:#}");
    }
}

/// Closes its terminal tab, or stops it when it's a background job (idle.rs). Says what happened.
pub(super) fn close(engine: &Handle, c: &Call) -> Result<Value, String> {
    let (board, archived) = engine.snapshot();
    crate::idle::close_one_in(&board, &archived, &*cfg()?, c.session()?).map(Value::String).map_err(words)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A repo's project may default to a boundary's account: its helper starts here, and nowhere else.
    #[test]
    fn a_helper_in_a_boundary_is_picked_here_and_refused_to_another_device() {
        use crate::config::{AccountCfg, BoundaryCfg, Config};
        let home = std::path::Path::new("/Users/sam");
        let board = crate::model::Board { lanes: vec![crate::fixtures::lane("/Users/sam/northwind", Vec::new())], ..Default::default() };
        let work = AccountCfg { name: "work".into(), harness: "codex".into(), home: "/Users/sam/.codex".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let mut cfg = Config { accounts: vec![work], ..Config::default() };
        let helper = params::StartPick { folder: "~/northwind".into(), account: "work".into(), helper: true, ..Default::default() };
        let there = |cfg: &Config, asked: &params::StartPick| picked_for_device(&board, cfg, asked, 0, home).map(|s| s.account);
        assert_eq!(there(&cfg, &helper).as_deref(), Ok("work"));
        cfg.boundaries.push(BoundaryCfg { name: "Work".into(), accounts: vec!["work".into()], ..Default::default() });
        assert_eq!(crate::start::picked(&board, &cfg, &helper, 0, home).unwrap().account, "work");
        assert_eq!(there(&cfg, &helper).unwrap_err(), "A helper in a boundary stays on its own machine.");
        // A session of your own started there from another of your machines isn't a helper.
        assert_eq!(there(&cfg, &params::StartPick { helper: false, ..helper }).as_deref(), Ok("work"));
    }

    /// A fork opens on your words only where it copied nothing and you wrote its first message
    /// yourself, at a window or on your phone.
    #[test]
    fn a_fork_opens_on_yours_only_at_a_first_message_you_wrote() {
        let first = api::ForkPoint::First { cursor: 4 };
        assert!(opens_on_yours(first, &From::Here) && opens_on_yours(first, &From::Phone));
        for from in [From::Device, From::Command(None), From::Command(Some("claude:claude:boss".into()))] {
            assert!(!opens_on_yours(first, &from), "{from:?}");
        }
        for copies in [api::ForkPoint::Latest, api::ForkPoint::Before { cursor: 4 }, api::ForkPoint::Through { cursor: 4 }] {
            assert!(!opens_on_yours(copies, &From::Here), "{copies:?}");
        }
    }
}
