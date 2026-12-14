//! Session and worktree lifecycle: start, fork, move/handoff, close, done, and ending helpers.

use serde::Deserialize;

use super::*;

/// Where each account here can start a session.
pub(super) fn start_options(engine: &Handle, _: &Call) -> Result<Value, String> {
    to_value(crate::start::options_here(&engine.board()).map_err(words)?)
}

/// Where `codealong start` run here would start what the command on another device was given.
pub(super) fn start_pick(engine: &Handle, c: &Call) -> Result<Value, String> {
    let asked: params::StartPick = c.read()?;
    to_value(crate::start::picked(&engine.board(), &*cfg()?, &asked, crate::util::now_ms(), &crate::util::home()).map_err(words)?)
}

/// Starts a session in a worktree here and links it to its todos.
pub(super) fn start(engine: &Handle, c: &Call) -> Result<Value, String> {
    let author = crate::acp::QueueAuthor::from_sender(&sender_of(c.from));
    to_value(crate::start::start_here_as(engine, &asked_by(spec_of(c.params)?, c.from), author, None, None).map_err(words)?)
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
    let prompt = match p.side.as_deref().map(str::trim).filter(|id| !id.is_empty()) {
        Some(id) => crate::side::fork_prompt(key, id, &p.prompt).map_err(words)?,
        None => p.prompt,
    };
    forked(engine, &board, key, crate::start::fork_background(&board, &*cfg()?, key, &prompt).map_err(words)?)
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
    forked(engine, &board, key, crate::start::fork_from(&board, &*cfg()?, key, p.cursor, &p.prompt).map_err(words)?)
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

/// Done with it, from its menu, its key or the strip: it ends as far as Codealong can end it
/// without ending more than it (`idle::ending`), and is marked seen and archived, so it leaves
/// every list but Archived. The worktree made for it stays a few days, to go later where nothing
/// in it would be lost (worktree_sweep.rs), or with `[sessions] keep_done_worktrees = 0` goes now:
/// one its harness made it exits from by its harness's own exit, which cleans that up. Work under way holds it unless `stop` ends that too: then nothing is
/// done, and the answer's `done` is false, with what's under way. Its helpers go with it, but
/// for those whose work isn't over that you didn't choose to end (`finish_helpers`). Says what
/// happened, with the time of the board that shows it, as `archive` does. From the command it
/// goes by what an agent may mark done (`done_for_agent`).
pub(super) fn done(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Done = c.read()?;
    let key = c.session()?;
    if let From::Command(by) = c.from {
        return done_for_agent(engine, c, by.as_deref(), key, p.archive);
    }
    finish(engine, c, key, p.stop, Helpers::Sort(Chosen { end: &p.end_helpers, keep: &p.keep_helpers }), None)
}

/// Mark as done from the command (agentdone.rs): its own session is ended once its turn ends and
/// left for its user to read, or archived too with `archive`, its user having asked it to close;
/// a session it started is marked done now, as from a window but never ending work under way,
/// and saying which session did it.
pub(super) fn done_for_agent(engine: &Handle, c: &Call, by: Option<&str>, key: &str, archive: bool) -> Result<Value, String> {
    use crate::agentdone::{may, wait_for_turn, Whose};
    let cfg = cfg()?;
    let (board, archived_idx) = engine.snapshot();
    let (s, _) = harness::find_with(&board, &archived_idx, &cfg, key).map_err(words)?;
    match may(&board, by, s)? {
        Whose::Own => {
            wait_for_turn(key, archive);
            let message = if archive {
                "This session ends once this turn does: its terminal closes, and it's marked seen and archived, as Mark as done does. If its reply asks its user something, or it doesn't all end (a terminal left open, a worktree kept), it stays in Your turn for them to see."
            } else {
                "This session ends once this turn does: its terminal closes, and its last reply stays in Your turn for its user to read and mark done."
            };
            to_value(api::Done { done: false, message: message.into(), noted: false })
        }
        Whose::Started => {
            let mine = by.and_then(|k| board.session(k).or_else(|| archived_idx.get(k))).map(|(_, me)| me.title.clone()).unwrap_or_else(|| "A session".into());
            finish(engine, c, key, false, Helpers::Sort(Chosen::default()), Some(&mine))
        }
    }
}

/// Ends `key` as far as `idle::ending` says, marks it seen and archives it (`done`), and handles
/// its helpers as `helpers` says (`Helpers::Sort` runs `finish_helpers`, while `Helpers::Leave`
/// keeps them untouched for a bot handoff). `by` names the session that asked for it from the
/// command, which the message says.
pub(super) fn finish(engine: &Handle, c: &Call, key: &str, stop: bool, helpers: Helpers, by: Option<&str>) -> Result<Value, String> {
    let cfg = cfg()?;
    let (board, archived_idx) = engine.snapshot();
    let (s, account) = harness::find_with(&board, &archived_idx, &cfg, key).map_err(words)?;
    // The worktree made for it stays a few days (worktree_sweep.rs), unless config.toml says to
    // remove it as it's done.
    let leaves = cfg.sessions.keep_done_worktrees > 0;
    // Where helpers you chose to keep (or a bot handoff) may work in its worktree, though one
    // finished its turn as you chose, it's left to them.
    let ends = match crate::idle::ending_in(&board, &archived_idx, s, stop) {
        Ok(ends) => hang_up_instead(ends, leaves || helpers.keeps_any()),
        Err(busy) => return to_value(api::Done { done: false, message: busy, noted: false }),
    };
    let (exits, stops_turn) = (matches!(ends, crate::idle::Ending::Exit(_)), matches!(ends, crate::idle::Ending::Turn));
    let who = stops::who(&board, c.from);
    // How it stands now, before anything of it is ended (dismissed.rs): noted once it's archived.
    let leaving = crate::dismissed::leaving(&board, s, crate::dismissed::What::Done, c.from);
    let Ended { what: ended, note, left_worktree } = end(engine, s, &account, ends, &who, true, leaving.clone());
    let left_worktree = left_after(left_worktree, leaves, ended.is_some());
    // Its harness asks first, something Codealong couldn't answer: it stays where you'll see the
    // question, and is archived once it has exited (`end`, `idle::finish_when_ended`). Archived
    // now, a terminal of Codealong's own would close with it (`Handle::archive`), hanging the
    // question up, or the session, where it was called off as Codealong waited. Its helpers'
    // work is done either way.
    if exits && crate::idle::exit_noted(key) {
        let helped = helpers.apply(engine, &cfg, key, &who);
        let message = [note, helped.said].into_iter().flatten().collect::<Vec<_>>().join(" ");
        return to_value(api::Done { done: false, message, noted: true });
    }
    if stops_turn && ended.is_none() {
        return Err(note.unwrap_or_else(|| "Its turn didn't stop.".into()));
    }
    let title = s.title.clone();
    engine.mark_seen(vec![key.to_string()]);
    let archived = engine.archive(key, true).map_err(words)?;
    // Left with work undone, it says how it stood, which a list it has left can't.
    let hint = leaving.as_ref().and_then(|l| {
        l.note();
        l.hint()
    });
    let what = match ended {
        Some(what) => format!("{what} and it's archived."),
        None => "it's archived.".to_string(),
    };
    let mut message = match by {
        Some(by) => format!("“{by}” marked “{title}” done: {what}"),
        None => format!("Done with “{title}”: {what}"),
    };
    if let Some(note) = &note {
        message = format!("{message} {note}");
    }
    // Archived in Codealong only, it's still in its harness's own list, which says why.
    if let Some(kept) = &archived.kept {
        message = format!("{message} {kept}");
    }
    // Only once it's archived: a repo's own teardown can take a minute, and the session would
    // come back to the lists meanwhile. Or it's noted to go in a few days.
    let worktree = worktree_after(engine, &cfg, s, left_worktree);
    if let Some((words, _)) = &worktree {
        message = format!("{message} {words}");
    }
    let helped = helpers.apply(engine, &cfg, key, &who);
    let at = helped.at.or(archived.at);
    if let Some(words) = &helped.said {
        message = format!("{message} {words}");
    }
    if let Some(hint) = hint {
        message = format!("{message} {hint}.");
    }
    // Helpers made yours are worth saying where the session leaving its list says the rest: a
    // window that couldn't ask what becomes of them says it.
    let noted = note.is_some() || hint.is_some() || archived.kept.is_some() || worktree.is_some_and(|(_, noted)| noted) || helped.noted;
    let mut answer = to_value(api::Done { done: true, message, noted })?;
    answer["at"] = shown_at(c, at);
    Ok(answer)
}

/// What became of a session's helpers as it was marked done (`finish_helpers`).
#[derive(Default)]
pub(super) struct Helped {
    /// What to say of them.
    said: Option<String>,
    /// The time of the board that shows the last one archived or made yours.
    at: Option<i64>,
    /// Some were made yours, or are still listed in their harness: worth saying wherever the
    /// session marked done is.
    noted: bool,
}

/// How `finish` treats a session's helpers when retiring or marking it done.
#[derive(Clone, Copy)]
pub(super) enum Helpers<'a> {
    /// Sort helpers as Mark as done does: end finished ones, make unfinished ones yours (with
    /// `end`/`keep` overrides from the UI).
    Sort(Chosen<'a>),
    /// Leave helpers untouched: a bot's session is handing over to a successor, so its helpers
    /// stay attached to the bot and re-parent onto the new session (`schedules::successor`).
    Leave,
}

impl Helpers<'_> {
    fn keeps_any(self) -> bool {
        match self {
            Self::Sort(c) => !c.keep.is_empty(),
            Self::Leave => true,
        }
    }

    fn apply(self, engine: &Handle, cfg: &config::Config, key: &str, who: &str) -> Helped {
        match self {
            Self::Sort(chosen) => finish_helpers(engine, cfg, key, chosen, who),
            Self::Leave => Helped::default(),
        }
    }
}

/// What you chose for a session's helpers as it's marked done, by their keys
/// (`params::Done::end_helpers`, `keep_helpers`).
#[derive(Clone, Copy, Default)]
pub(super) struct Chosen<'a> {
    pub(super) end: &'a [String],
    pub(super) keep: &'a [String],
}

/// Whether the helper `h` ends with its session as that's marked done (`finish_helpers`), else
/// it's made yours: one you chose to keep is, one you chose to end isn't, and of the rest, one
/// whose work isn't over (`Session::unfinished`: at work, or waiting on you) is, rather than be
/// cut off or left working for a session that's gone.
pub(super) fn ends_with_it(h: &crate::model::Session, chosen: Chosen) -> bool {
    !chosen.keep.contains(&h.key) && (chosen.end.contains(&h.key) || !h.unfinished())
}

/// Marks done the helpers of `key`, a session just marked done: the work they did was for it.
/// One that ends with it (`ends_with_it`) ends as Mark as done ends a session, its work stopped,
/// and is archived; then its own helpers are sorted so too, as they worked for it. The rest are
/// made sessions of your own (`Handle::make_own`), in your lists, their turns waiting on you, and
/// so is one you chose to end whose work couldn't be stopped (an app's thread, a job that didn't
/// stop), saying why. The windows ask first, naming what you chose (menus.ts `doneHelpers`).
/// Each is read from the board as it is when its turn comes: ending the one before can take a
/// while, and one may go back to work meanwhile. `who` marked `key` done.
pub(super) fn finish_helpers(engine: &Handle, cfg: &config::Config, key: &str, chosen: Chosen, who: &str) -> Helped {
    let (mut done, mut left, mut at) = (0, 0, None);
    // Kept as yours, and why for those you chose to end that couldn't be.
    let (mut kept, mut why_kept) = (Vec::new(), Vec::new());
    // What's said of those archived in Codealong only, which their harness still lists, and of
    // worktrees of theirs that stayed or didn't all go.
    let (mut still_listed, mut worktrees_kept) = (Vec::new(), Vec::new());
    let mut parents = vec![key.to_string()];
    while let Some(parent) = parents.pop() {
        let helpers: Vec<String> = crate::board::helpers_of(&engine.board().lanes, &parent).iter().map(|h| h.key.clone()).collect();
        for helper in helpers {
            // Still its helper: not archived meanwhile, nor made yours.
            let (board, archived_idx) = engine.snapshot();
            let Some((_, h)) = board.session(&helper).filter(|(_, h)| !h.archived && h.helper.as_ref().and_then(|x| x.parent.as_deref()) == Some(parent.as_str())) else { continue };
            if !ends_with_it(h, chosen) {
                kept.push(helper);
                continue;
            }
            let Some(account) = harness::account_of(cfg, h) else { continue };
            let unfinished = h.unfinished();
            // Its worktree stays a while as its session's does: one it shares with its session
            // most of all, which would go at once with it otherwise.
            let leaves = cfg.sessions.keep_done_worktrees > 0;
            match crate::idle::ending_in(&board, &archived_idx, h, unfinished) {
                Ok(ends) => {
                    let ends = hang_up_instead(ends, leaves);
                    let exits = matches!(ends, crate::idle::Ending::Exit(_));
                    let Ended { what: ended, note, left_worktree } = end(engine, h, &account, ends, who, true, None);
                    let left_worktree = left_after(left_worktree, leaves, ended.is_some());
                    // What didn't go for one whose work was over is left unsaid: it's archived
                    // either way, and its own panel says how it stands. Work that goes on isn't:
                    // an app's thread or a job that didn't stop, and a command you ran for it in
                    // a terminal app of yours, which nothing here closes (one in Codealong's own
                    // closes as it's archived).
                    let goes_on = h.running.as_ref().filter(|r| r.yours && r.terminal != crate::terminal::OWN).map(|r| format!("`{}` goes on in {}", r.command, r.terminal));
                    if let Some(why) = goes_on.or(note.filter(|_| ended.is_none())).filter(|_| unfinished) {
                        why_kept.push(format!("“{}” couldn't be ended ({}), so it's a session of your own now.", h.title, why.trim_end_matches('.')));
                        kept.push(helper);
                        continue;
                    }
                    // Its harness asks first: it's archived once that's answered, as a session is.
                    if exits && crate::idle::exit_noted(&h.key) {
                        left += 1;
                        continue;
                    }
                    // Archived first: one its harness won't archive is said, and made yours
                    // rather than left under a session that's gone.
                    match engine.archive(&helper, true) {
                        Ok(shown) => {
                            engine.mark_seen(vec![helper.clone()]);
                            done += 1;
                            at = shown.at.or(at);
                            if let Some(kept) = shown.kept {
                                still_listed.push(format!("“{}” is archived in Codealong only. {kept}", h.title));
                            }
                            parents.push(helper.clone());
                            // Its worktree goes once it's archived, or is noted to go later, as a
                            // session's is; one that stays, or didn't all go, is said, as it is for
                            // the session.
                            if let Some((words, true)) = worktree_after(engine, cfg, h, left_worktree) {
                                worktrees_kept.push(format!("“{}”: {words}", h.title));
                            }
                        }
                        Err(e) => {
                            why_kept.push(format!("“{}” couldn't be archived ({}), so it's a session of your own now.", h.title, words(e).trim_end_matches('.')));
                            kept.push(helper.clone());
                        }
                    }
                }
                Err(_) => left += 1,
            }
        }
    }
    let made_own = kept.len();
    if made_own > 0 {
        at = engine.make_own(kept).or(at);
    }
    let noted = made_own > 0 || !still_listed.is_empty() || !worktrees_kept.is_empty();
    let said = [helpers_done_words(done, made_own - why_kept.len(), left)].into_iter().flatten().chain(why_kept).chain(still_listed).chain(worktrees_kept).collect::<Vec<_>>().join(" ");
    Helped { said: (!said.is_empty()).then_some(said), at, noted }
}

/// What Mark as done says of a session's helpers: the ones marked done with it, the ones whose
/// work wasn't over made your own, and the ones left to finish (one whose harness asks before it
/// exits, or that went back to work meanwhile).
pub(super) fn helpers_done_words(done: usize, made_own: usize, left: usize) -> Option<String> {
    let mut said: Vec<String> = Vec::new();
    match done {
        0 => {}
        1 => said.push("Its helper is done too".into()),
        n => said.push(format!("Its {n} helpers are done too")),
    }
    let first = said.is_empty();
    match (made_own, first) {
        (0, _) => {}
        (1, true) => said.push("Its unfinished helper is a session of your own now".into()),
        (n, true) => said.push(format!("Its {n} unfinished helpers are sessions of your own now")),
        (1, false) => said.push("one unfinished is a session of your own now".into()),
        (n, false) => said.push(format!("{n} unfinished are sessions of your own now")),
    }
    let first = said.is_empty();
    match (left, first) {
        (0, _) => {}
        (1, true) => said.push("Its helper is left to finish".into()),
        (n, true) => said.push(format!("Its {n} helpers are left to finish")),
        (1, false) => said.push("one is left to finish".into()),
        (n, false) => said.push(format!("{n} are left to finish")),
    }
    (!said.is_empty()).then(|| format!("{}.", said.join("; ")))
}

/// What ending a session did (`end`).
pub(super) struct Ended {
    /// What ended, in words.
    what: Option<String>,
    /// What's worth saying besides: why nothing ended, or what didn't go.
    note: Option<String>,
    /// It ended, and the worktree its harness made for it is left for Codealong to remove where
    /// nothing in it would be lost (`own_worktree_after`): its background job stopped, or its
    /// harness exited keeping it, Mark as done having answered Keep (`idle::exit`).
    left_worktree: bool,
}

impl Ended {
    fn said(what: Option<String>, note: Option<String>) -> Ended {
        Ended { what, note, left_worktree: false }
    }
}

/// Ends a session as `ends` says: what ended, and what's worth saying besides (why nothing did,
/// or what didn't go). `who` asked, for stops.log: closing its terminal, stopping its job or
/// stopping its turn while work is under way is a stop (`stopping`). `archive`: what ends it
/// archives it, which an exit its harness asks about first does once its process has ended
/// (`idle::finish_when_ended`), noting then how it stood when it was asked (`leaving`).
pub(super) fn end(engine: &Handle, s: &crate::model::Session, account: &config::AccountCfg, ends: crate::idle::Ending, who: &str, archive: bool, leaving: Option<crate::dismissed::Leaving>) -> Ended {
    use crate::idle::{Ending, Exited};
    let ctx = harness::Ctx { account };
    let adapter = harness::adapter(s.harness);
    let codealong_tree = s.own_worktree.as_deref().is_some_and(crate::worktree::is_tracked);
    match ends {
        Ending::Terminal(pid) => {
            let close = || match crate::launch::close_session_terminals(&[(pid, std::path::Path::new(&s.cwd))]).pop() {
                Some(Ok(())) => Ok(()),
                Some(Err(e)) => Err(format!("Its terminal didn't close: {}", words(e))),
                None => Err("Its terminal didn't close.".to_string()),
            };
            match stopping(s, who, close) {
                Ok(()) => Ended { what: Some("its terminal is closed".into()), note: None, left_worktree: codealong_tree },
                Err(e) => Ended::said(None, Some(e)),
            }
        }
        Ending::Exit(pid) => {
            let word = adapter.harness().word();
            let worktree = s.own_worktree.as_deref().map(|w| crate::util::file_name(std::path::Path::new(w))).unwrap_or_default();
            match crate::idle::exit(s, account, pid) {
                Ok(Exited::Ended { removed: true, closed: Ok(()) }) => Ended::said(Some(format!("{word} removed its worktree, its terminal is closed")), None),
                Ok(Exited::Ended { removed: true, closed: Err(e) }) => Ended::said(Some(format!("{word} removed its worktree")), Some(format!("Its terminal didn't close: {e}"))),
                // Kept by Codealong's answer: what becomes of the worktree is said once Codealong
                // has tried to remove it.
                Ok(Exited::Kept { closed }) => Ended {
                    what: closed.is_ok().then(|| "it exited and its terminal is closed".to_string()),
                    note: closed.err().map(|e| format!("Its terminal didn't close: {e}")),
                    left_worktree: true,
                },
                // Kept otherwise, answered in its terminal as Codealong waited: that's kept.
                Ok(Exited::Ended { removed: false, closed }) => Ended::said(
                    closed.is_ok().then(|| "it exited and its terminal is closed".to_string()),
                    Some(format!("{word} kept its worktree, {worktree}.{}", closed.err().map(|e| format!(" Its terminal didn't close: {e}")).unwrap_or_default())),
                ),
                Ok(Exited::Asks) => {
                    // However it's answered, here or in its terminal, it's finished once it has
                    // exited, as it would have been had its harness not asked.
                    let (engine, key) = (engine.clone(), s.key.clone());
                    crate::idle::finish_when_ended(s, move |closed| {
                        // One whose tab didn't close stays where you'll see it, as an agent's
                        // `session done me` leaves one (`end_after_turn`); one that wasn't
                        // archived stays in its list, which says as much.
                        if archive && closed.is_ok() {
                            engine.mark_seen(vec![key.clone()]);
                            if let (Ok(_), Some(leaving)) = (engine.archive(&key, true), &leaving) {
                                leaving.note();
                            }
                        }
                    });
                    Ended::said(None, Some(format!("{word} asks something before it exits that Codealong couldn't answer, about its worktree, {worktree}: the session waits on your answer.")))
                }
                Ok(Exited::Removing) => Ended::said(None, Some(format!("{word} is still removing its worktree, {worktree}, so its terminal stays open."))),
                Ok(Exited::Keeping) => Ended::said(None, Some(format!("{word} kept its worktree, {worktree}, but hasn't finished exiting, so its terminal stays open and the worktree with it."))),
                Err(e) => Ended::said(None, Some(format!("{e} It's still open, its worktree with it."))),
            }
        }
        Ending::Job => match stopping(s, who, || adapter.stop(&ctx, s)) {
            Ok(_) => Ended { what: Some("its background job is stopped".into()), note: None, left_worktree: true },
            Err(e) => Ended::said(None, Some(format!("Its background job didn't stop: {}", words(e)))),
        },
        Ending::Hosted => match stopping(s, who, || crate::acp::close(&s.key, s.harness)) {
            Ok(true) => Ended { what: Some("its session is closed".into()), note: None, left_worktree: codealong_tree },
            Ok(false) => Ended { what: None, note: None, left_worktree: codealong_tree },
            Err(e) => Ended::said(None, Some(format!("Its session didn't close: {}", words(e)))),
        },
        Ending::Turn => match stopping(s, who, || if acp::hosts(&s.key) { acp::cancel_and_wait(&s.key).and_then(|()| crate::idle::wait_turn_stopped(engine, &s.key, std::time::Duration::from_secs(10))).map(|()| String::new()) } else { adapter.interrupt(&ctx, s) }) {
            Ok(_) => Ended::said(Some("its turn is stopped".into()), None),
            Err(e) => Ended::said(None, Some(format!("Its turn didn't stop: {}", words(e)))),
        },
        Ending::Nothing(why) => Ended { what: None, note: why.clone(), left_worktree: why.is_none() && !s.live && codealong_tree },
    }
}

/// Does `act`, which ends the session `s`, and logs it as Mark as done's stop in stops.log when
/// it ends work under way: a turn running, one waiting on you to allow a call, or a command or
/// agents its turn left running. `who` asked.
pub(super) fn stopping<T, E: std::fmt::Display>(s: &crate::model::Session, who: &str, act: impl FnOnce() -> Result<T, E>) -> Result<T, E> {
    if s.live && (harness::turn_running(s) || send::waits_on_you(s) || s.left_running()) {
        stops::noted(Stop::Done, &s.key, &s.title, who, act)
    } else {
        act()
    }
}

/// Ends a session that asked from the command to be ended once its turn ended (agentdone.rs), as
/// Mark as done ends one, but leaves it unseen and unarchived: its last reply is its user's to
/// read. With `archive` (its user asked it to close, and agentdone.rs found its reply asks them
/// nothing) it's then archived and marked seen, its helpers with it, as `finish` does, unless
/// ending it didn't go as asked: a terminal left open, a background job still running, a
/// worktree kept or an archive its harness refused is its user's to see, in Your turn. That it
/// can't be closed at all (an app's session, a terminal another session shows, one no longer
/// running) is no reason to keep it, as for Mark as done. Says what happened, or why nothing did.
pub fn end_after_turn(engine: &Handle, key: &str, archive: bool) -> Result<String, String> {
    let cfg = cfg()?;
    let (board, archived_idx) = engine.snapshot();
    let (s, account) = harness::find_with(&board, &archived_idx, &cfg, key).map_err(words)?;
    // As Mark as done: the worktree made for it stays a few days, which its harness's own exit would
    // remove at once when clean, so it hangs up instead.
    let leaves = cfg.sessions.keep_done_worktrees > 0;
    let ends = hang_up_instead(crate::idle::ending_in(&board, &archived_idx, s, false)?, leaves);
    let can_end = !matches!(ends, crate::idle::Ending::Nothing(_));
    // Its own agent asked, and a turn that has ended has nothing to stop.
    let who = "its own agent, with the codealong command";
    let leaving = crate::dismissed::leaving(&board, s, crate::dismissed::What::Done, &From::Command(Some(key.to_string())));
    let Ended { what: ended, note, left_worktree } = end(engine, s, &account, ends, who, archive, leaving.clone());
    let left_worktree = left_after(left_worktree, leaves, ended.is_some());
    let worktree = worktree_after(engine, &cfg, s, left_worktree);
    let went_wrong = (can_end && note.is_some()) || worktree.as_ref().is_some_and(|(_, partly)| *partly);
    let mut said: Vec<String> = [ended.map(|e| format!("“{}”: {e}.", s.title)), note, worktree.map(|(words, _)| words)].into_iter().flatten().collect();
    if archive && went_wrong {
        said.push("It stays in Your turn, not archived, for its user to see.".into());
    } else if archive {
        // Archived first: one its harness won't archive stays unread, in Your turn.
        if let Err(e) = engine.archive(key, true) {
            said.push(format!("It wasn't archived, so it stays in Your turn: {}", words(e)));
            return Ok(said.join(" "));
        }
        engine.mark_seen(vec![key.to_string()]);
        if let Some(leaving) = &leaving {
            leaving.note();
        }
        said.push("It's marked seen and archived, as its user asked.".into());
        if let Some(helped) = finish_helpers(engine, &cfg, key, Chosen::default(), who).said {
            said.push(helped);
        }
    }
    Ok(said.join(" "))
}

/// How Mark as done ends a session when its harness's own exit would remove the worktree it made
/// for it at once, if clean, and that worktree is to stay (`keeps`: a while, or for helpers you
/// kept): it hangs up instead, leaving the worktree.
pub(super) fn hang_up_instead(ends: crate::idle::Ending, keeps: bool) -> crate::idle::Ending {
    match ends {
        crate::idle::Ending::Exit(pid) if keeps => crate::idle::Ending::Terminal(pid),
        ends => ends,
    }
}

/// Whether a session Mark as done ended left the worktree made for it to what comes after:
/// `left` as its ending had it (a background job stopped, say). Where it stays a while
/// (`leaves`), any ending that went leaves it, a hang-up and a terminal closed on one at work
/// too, as nothing else would take it then.
pub(super) fn left_after(left: bool, leaves: bool, ended: bool) -> bool {
    left || (leaves && ended)
}

/// What becomes of the worktree made for `s`, which Mark as done ended (`left`, as `left_after`
/// has it): noted to go in a few days (`[sessions] keep_done_worktrees`), or removed now where
/// that's 0. What to say of it, and whether that's worth saying.
fn worktree_after(engine: &Handle, cfg: &config::Config, s: &crate::model::Session, left: bool) -> Option<(String, bool)> {
    match cfg.sessions.keep_done_worktrees > 0 {
        true => crate::worktree_sweep::leave_after(engine, cfg, s, left),
        false => own_worktree_after(engine, cfg, s, left),
    }
}

/// Mark as done on a session that holds the worktree its harness made for it, once it has ended
/// and left it (`left`, `Ended::left_worktree`): a background job stopped, or a terminal session
/// whose harness asked whether to keep it, answered Keep (`idle::exit`). The worktree goes too
/// when nothing in it would be lost, a job's record with it, or stays (cleanup.rs `after_end`):
/// Codealong's own check decides, not what the harness asked about. One that didn't ask goes as
/// its harness exits it (`idle::Ending::Exit`). What to say of it, and whether that's worth
/// saying where the session leaving its list says the rest: it stayed, or not all of it went.
pub(super) fn own_worktree_after(engine: &Handle, cfg: &config::Config, s: &crate::model::Session, left: bool) -> Option<(String, bool)> {
    if !left {
        return None;
    }
    // The board as it is when its turn comes, not as it was before the session ended.
    Some(match crate::cleanup::after_end(&|| engine.snapshot(), cfg, s) {
        // One the board doesn't list here stays as it is, and is said to, where it's still there.
        None => {
            let own = s.own_worktree.as_deref().map(std::path::Path::new).filter(|w| w.exists())?;
            (format!("Its worktree, {}, stays: it isn't on the board here.", crate::util::file_name(own)), true)
        }
        Some(Ok(gone)) => (gone.said, gone.partly),
        Some(Err(words)) => (words, true),
    })
}

/// Done with a session on another device that won't end it (`why`): Codealong there is from
/// before it could be asked to, or has remote control off. What any linked device may ask still
/// goes: it's marked seen and archived there, and the rest is left as it is. For one that isn't
/// running, that's all Done would have done.
pub(super) fn done_anyway(engine: &Handle, peers: &Peers, device: &str, own: &str, why: &str) -> Result<Value, String> {
    let unknown_done = why == format!("Codealong on this device {UNKNOWN} {} yet; update it here.", api::SESSION_DONE);
    if !unknown_done && !why.starts_with(crate::peers::REMOTE_CONTROL_OFF) {
        return Err(why.to_string());
    }
    let ask_for = |name: &str, params: Value| ask(peers, find(name).expect("what any linked device may ask is in the table"), device, params);
    ask_for(api::MARK_SEEN, to_value(params::Keys { keys: vec![own.to_string()] })?)?;
    ask_for(api::SESSION_ARCHIVE, to_value(params::Archive { key: own.to_string(), archived: true })?)?;
    let (title, live, mac) = engine.read(|b| match b.session(&peerfeed::remote_key(device, own)) {
        Some((lane, s)) => (s.title.clone(), s.live, lane.device.as_ref().map(|d| d.name.clone())),
        None => (String::new(), true, None),
    });
    if !live {
        return to_value(api::Done { done: true, message: format!("Done with “{title}”: it's archived."), noted: false });
    }
    let mac = mac.unwrap_or_else(|| "its machine".into());
    let why = if unknown_done { format!("Codealong there is from before it could be asked to close it: update it on {mac}.") } else { why.to_string() };
    let message = format!("Done with “{title}”: it's archived, but still open on {mac}. {why}");
    to_value(api::Done { done: true, message, noted: true })
}
