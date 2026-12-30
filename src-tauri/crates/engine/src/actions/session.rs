//! Session controls: resume, model/effort/mode/place switches, cancel/steer/queue, tasks, archive/seen, search/route, side conversations, snooze/raise/quiet/label/pin.

use super::*;

/// Goes on with a session that isn't running where it says (`start::resume`), answering how it
/// went as a send does, out of the archive as a send takes it. Where its harness copied it (a
/// background job's), the copy takes its place, as a move's does. What you wrote goes in its
/// bot's conversation as a send's does (`ToBot`), and to its bot instead once the session has grown
/// past the context cap (`to_outgrown_bot`) or its bot has gone on from it (`to_bot_gone_on`).
pub(super) fn resume(engine: &Handle, c: &Call) -> Result<Value, String> {
    resume_with(engine, c, &crate::config::support_dir(), |board, key, p, sender| crate::start::resume(board, &*cfg()?, key, &p.resume, &p.prompt, sender).map_err(words))
}

/// `resume`, with Codealong's data folder `support` and how it goes on (`start::resume`), which a
/// test stands in for rather than start an agent.
pub(super) fn resume_with(engine: &Handle, c: &Call, support: &std::path::Path, go_on: impl FnOnce(&crate::model::Board, &str, &params::Resume, &send::Sender) -> Result<crate::start::Resumed, String>) -> Result<Value, String> {
    let key = c.session()?;
    let p: params::Resume = c.read()?;
    if let Some(went) = to_bot_gone_on(engine, c.from, key, &p.prompt, support, cfg).or_else(|| to_outgrown_bot(engine, c.from, key, &p.prompt, support, cfg)) {
        return went.and_then(to_value);
    }
    unarchive_to_send(engine, c, key);
    let to_bot = ToBot::of(engine, c.from, key, &p.prompt);
    let board = engine.board();
    let prompt_at_before = board.session(key).map(|(_, s)| s.last_prompt_at).unwrap_or(0);
    let resumed = go_on(&board, key, &p, &sender_of(c.from))?;
    to_bot.went(support, key, &p.prompt, &resumed.sent);
    let target = resumed.key.as_deref().unwrap_or(key);
    if !p.prompt.trim().is_empty() {
        note_talking(engine, c, target);
    }
    if let Some(copy) = resumed.key.as_deref().filter(|k| *k != key) {
        hand_over(engine, key, copy);
    }
    if !resumed.sent.opened && !matches!(c.from, From::Command(_)) {
        if p.done_after {
            engine.set_done_after(
                target,
                Some(crate::state::DoneAfterEntry {
                    at: crate::util::now_ms(),
                    archive: true,
                    by_user: true,
                    for_sent: true,
                    prompt_at: prompt_at_before,
                    ..Default::default()
                }),
            );
        } else if !p.prompt.trim().is_empty() {
            engine.clear_done_after(target);
            engine.set_done_after_kept(target, None);
        }
    }
    if matches!(c.from, From::Device | From::Phone) && resumed.sent.opened {
        return Err(format!("It needs someone at this device: {}", resumed.sent.message));
    }
    to_value(resumed.sent)
}

/// Moves a session to another place (`start::switch_place`), releasing Codealong or closing its
/// terminal first, and handing over to the copy when a background resume makes one. One that's
/// busy moves once it's free with `later` (placemove.rs), or now with `stop`, its turn stopped or
/// what it waits on you for withdrawn first, as a move to another account does
/// (`handoff::stop_to_move`): told so where it goes on, so it asks again there.
pub(super) fn switch_place(engine: &Handle, c: &Call) -> Result<Value, String> {
    let key = c.session()?;
    let p: params::Place = c.read()?;
    let cfg = cfg()?;
    if p.later {
        return to_value(crate::placemove::ask(engine, &cfg, key, p.place, &sender_of(c.from))?);
    }
    unarchive_to_send(engine, c, key);
    // The automation is kept out while this one moves it, and what it waited to do goes.
    let _moving = crate::placemove::claim(key).ok_or_else(|| "It's moving already.".to_string())?;
    let stopped = if p.stop {
        let board = engine.board();
        // What it can't get past whatever its turn does is said before the turn is stopped.
        crate::start::check_move_later(&board, &cfg, key, p.place).map_err(words)?;
        engine.move_when_free(key, None);
        Some(crate::handoff::stop_to_move(engine, &cfg, key, &stops::who(&board, c.from))?)
    } else {
        None
    };
    let mut sent = move_place(engine, key, p.place, &sender_of(c.from), stopped.as_ref())?;
    let also = match &stopped {
        Some(crate::handoff::Stopped::Turn) => Some("Its turn was stopped first.".to_string()),
        Some(crate::handoff::Stopped::Withdrew(waited)) => Some(format!("It was waiting for you {waited}: that was withdrawn, and it asks again there if it still needs it.")),
        _ => None,
    };
    if let Some(also) = also {
        sent.message = format!("{} {also}", sent.message);
    }
    to_value(sent)
}

/// Moves a session to `place` now (`start::switch_place`), as Runs in does, and lets go of any
/// move it waited to make once free. `stopped`: what stopping it first did, which the session is
/// told where it goes on when that withdrew what it waited on you for.
pub(crate) fn move_place(engine: &Handle, key: &str, place: crate::start::Place, sender: &send::Sender, stopped: Option<&crate::handoff::Stopped>) -> Result<api::Sent, String> {
    let board = engine.board();
    let prompt = stopped.and_then(crate::handoff::Stopped::told).map(|note| send::by_codealong(&note)).unwrap_or_default();
    let resumed = crate::start::switch_place(&board, &*cfg()?, key, place, sender, &prompt, stopped).map_err(words)?;
    engine.hosted_changed();
    if let Some(copy) = resumed.key.as_deref().filter(|k| *k != key) {
        hand_over(engine, key, copy);
    }
    if board.session(key).is_some_and(|(_, s)| s.moving_to.is_some()) {
        engine.move_when_free(key, None);
    }
    Ok(resumed.sent)
}

/// Switches a running session's model, for it alone (`send::switch_model`). Says what happened.
pub(super) fn switch_model(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Model = c.read()?;
    to_value(send::switch_model(&engine.board(), &*cfg()?, c.session()?, &p.model).map_err(words)?)
}

/// Switches a running session's effort level, for it alone (`send::switch_effort`). Says what
/// happened.
pub(super) fn switch_effort(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Effort = c.read()?;
    to_value(send::switch_effort(&engine.board(), &*cfg()?, c.session()?, &p.effort).map_err(words)?)
}

/// Switches a session to another of the modes it offers, for it alone (`send::switch_mode`): one
/// Codealong runs through its agent, one in a terminal by Shift+Tab pressed there. Says what
/// happened, and the mode it's in now.
pub(super) fn switch_mode(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Mode = c.read()?;
    let switched = send::switch_mode(&engine.board(), &*cfg()?, c.session()?, &p.mode).map_err(words)?;
    // The mode a press in a terminal is expected to have led to shows from the next board.
    engine.hosted_changed();
    to_value(switched)
}

/// Turns Codealong's automatic acceptance of tool-call permission requests on or off for a hosted
/// session (`acp::set_accept_all`). Says what happened.
pub(super) fn set_accept_all(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::AcceptAll = c.read()?;
    let key = c.session()?;
    let board = engine.board();
    let title = board.session(key).map(|(_, s)| format!("“{}”", s.title)).unwrap_or_else(|| "This session".into());
    let res = acp::set_accept_all(key, p.on);
    engine.hosted_changed();
    let allowed = res.map_err(words)?;
    let msg = match (p.on, allowed) {
        (true, n) if n > 0 => format!("Accept all is on for {title}: allowed what it waited on; plans, questions and links still ask."),
        (true, _) => format!("Accept all is on for {title}: Codealong will allow future tool calls automatically (plans, questions and links still ask)."),
        (false, _) => format!("Accept all is off for {title}: future tool calls will ask as its mode says."),
    };
    to_value(msg)
}

/// Stops the turn it's taking: one Codealong runs, through its agent; any other, through its
/// harness (`Adapter::interrupt`). Says what happened, and logs it (stops.rs).
pub(super) fn cancel(engine: &Handle, c: &Call) -> Result<Value, String> {
    let key = c.session()?;
    let board = engine.board();
    let who = stops::who(&board, c.from);
    if acp::hosts(key) {
        let title = board.session(key).map(|(_, s)| s.title.clone()).unwrap_or_default();
        let res = stops::noted(Stop::Stop, key, &title, &who, || acp::cancel(key)).map(|_| json!("Stopped.")).map_err(words);
        if res.is_ok() {
            engine.set_done_after(key, None);
        }
        return res;
    }
    let cfg = cfg()?;
    let (s, account) = harness::find(&board, &cfg, key).map_err(words)?;
    if !harness::turn_running(s) {
        return Err("Its turn has already ended.".into());
    }
    let res = stops::noted(Stop::Stop, key, &s.title, &who, || harness::adapter(s.harness).interrupt(&harness::Ctx::of(&account), s)).map(Value::String).map_err(words);
    if res.is_ok() {
        engine.set_done_after(key, None);
    }
    res
}

/// Sends a message its harness or Codealong holds until the turn ends into the turn it's taking
/// now (`acp::steer_queued` for hosted ACP sessions, `Adapter::steer_queued` otherwise), holding
/// the session's input box meanwhile as a send does (`send::at_the_box`). Where that stops the
/// step the turn is on, it's logged as a stop (stops.rs). Says what happened.
pub(super) fn steer(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Steer = c.read()?;
    let key = c.session()?;
    // The session as it is once the box is held: a Remove before it may have taken the message out.
    crate::send::at_the_box(key, || {
        let (cfg, board) = (cfg()?, engine.board());
        let (s, account) = harness::find(&board, &cfg, key).map_err(words)?;
        let adapter = harness::adapter(s.harness);
        if crate::acp::hosts(key) {
            let fallback = board.session(key).map(|(l, _)| std::path::Path::new(&l.path));
            let steer = || crate::acp::steer_queued(&account, key, &p.id, fallback).map(|r| (r.message, r.interrupted));
            let said = if adapter.steer_queued_stops() {
                stops::noted_if(Stop::SendNow, &s.key, &s.title, &stops::who(&board, c.from), steer)
            } else {
                steer().map(|(msg, _)| msg)
            };
            return said.map(Value::String).map_err(words);
        }
        if !harness::turn_running(s) {
            return Err("Its turn has already ended, so it takes what's held next.".into());
        }
        let steer = || adapter.steer_queued(&harness::Ctx::of(&account), s, &p.id);
        let said = if adapter.steer_queued_stops() { stops::noted(Stop::SendNow, &s.key, &s.title, &stops::who(&board, c.from), steer) } else { steer() };
        let msg = said.map_err(words)?;
        if let Some(bot) = s.bot.as_ref().filter(|b| b.current) {
            crate::bots::voice::take_queued_in(&crate::config::support_dir(), &bot.id, key, &p.id, now_ms());
        }
        Ok(Value::String(msg))
    })
}

/// Takes a message its harness holds until the turn ends out of what it holds
/// (`Adapter::remove_queued`), so it never goes, holding the session's input box meanwhile as a
/// send does (`send::at_the_box`). Says what happened, and where the others it held went back in
/// after it, the ids they went under (`api::Unqueued`).
pub(super) fn unqueue(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Steer = c.read()?;
    let key = c.session()?;
    crate::send::at_the_box(key, || {
        let out = if crate::acp::hosts(key) {
            serde_json::to_value(crate::acp::unqueue(key, &p.id).map_err(words)?).map_err(words)?
        } else {
            let (cfg, board) = (cfg()?, engine.board());
            let (s, account) = harness::find(&board, &cfg, key).map_err(words)?;
            let removed = harness::adapter(s.harness).remove_queued(&harness::Ctx::of(&account), s, &p.id).map_err(words)?;
            if let Some(bot) = s.bot.as_ref().filter(|b| b.current) {
                crate::bots::voice::drop_queued_in(&crate::config::support_dir(), &bot.id, key, &p.id, &removed.requeued);
            }
            serde_json::to_value(removed).map_err(words)?
        };
        // A `for_sent` entry whose prompt hadn't started yet was armed for a queued prompt:
        // withdrawing that queued prompt disarms it so the earlier turn isn't marked done for it.
        crate::agentdone::disarm_unqueued_done_after(engine, key);
        Ok(out)
    })
}

/// Drops the returned queued message `ids` a window has already restored into the session's reply
/// box draft (`acp::ack_returned`).
pub(super) fn ack_returned(_engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::AckReturned = c.read()?;
    let key = c.session()?;
    crate::acp::ack_returned(key, &p.ids).map_err(words)?;
    Ok(Value::Null)
}

/// The session `key` and the command it left running in the background that `id` names
/// (`Session::tasks`), with its account, for what its harness does to one.
pub(super) fn with_task<T>(engine: &Handle, key: &str, id: &str, act: impl FnOnce(&dyn harness::Adapter, &harness::Ctx, &crate::model::Session, &crate::model::BackgroundTask) -> anyhow::Result<T>) -> Result<T, String> {
    let (cfg, board) = (cfg()?, engine.board());
    let (s, account) = harness::find(&board, &cfg, key).map_err(words)?;
    let task = s.tasks.iter().find(|t| t.id == id).ok_or("That command isn't on the session's list any more.")?;
    act(harness::adapter(s.harness), &harness::Ctx::of(&account), s, task).map_err(words)
}

/// The last of what a command a session left running in the background printed
/// (`Adapter::task_output`).
pub(super) fn task_output(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Task = c.read()?;
    to_value(with_task(engine, c.session()?, &p.id, |a, ctx, s, t| a.task_output(ctx, s, t))?)
}

/// Stops a command a session left running in the background (`Adapter::stop_task`), saying how
/// it went.
pub(super) fn task_stop(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Task = c.read()?;
    to_value(with_task(engine, c.session()?, &p.id, |a, ctx, s, t| a.stop_task(ctx, s, t))?)
}

/// The time of this device's board that shows a change, for a window here to know when the
/// engine has caught up (ahead.ts); none for another device, whose boards keep their own time.
pub(super) fn shown_at(c: &Call, at: Option<i64>) -> Value {
    if *c.from == From::Here { json!(at) } else { Value::Null }
}

/// Archives it, or unarchives it with `archived: false` (Codex threads in Codex itself).
/// From the command, archiving holds to idle/stopped sessions without live work (agentdone.rs).
pub(super) fn archive(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Archive = c.read()?;
    let key = c.session()?;
    if let From::Command(by) = c.from {
        let board = engine.board();
        let (_, s) = engine.find_session(key).ok_or("Codealong doesn't list that session.")?;
        if p.archived && !s.archived {
            crate::agentdone::may_archive_from_command(&board, by.as_deref(), &s)?;
        }
    }
    // How it stands as it's archived (dismissed.rs), read before it is.
    let leaving = if p.archived { engine.read(|b| b.session(key).and_then(|(_, s)| crate::dismissed::leaving(b, s, crate::dismissed::What::Archive, c.from))) } else { None };
    let at = engine.archive(key, p.archived).map_err(words)?.at;
    match leaving {
        Some(leaving) => leaving.note(),
        None if !p.archived => crate::dismissed::undone(key),
        None => {}
    }
    Ok(shown_at(c, at))
}

/// Archives or unarchives one or more idle sessions from the command (agentdone.rs).
pub(super) fn agent_archive(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::AgentArchive = c.read()?;
    to_value(crate::agentdone::archive_batch(engine, c.from, &p.keys, p.archived)?)
}

/// Names it where its harness keeps its name, so the harness shows it too. A bot's session is named
/// by its user with its bot, which every list shows by its own name: the bot first, so one that can't
/// have the name leaves both as they were.
pub(super) fn rename(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Rename = c.read()?;
    let cfg = crate::config::current().map_err(words)?;
    if let Some(bot) = bot_named(&engine.board(), c.session()?, c.from, cfg.devices.remote_control) {
        let name = crate::harness::session_name(&p.name).map_err(words)?;
        // One your team shares is renamed for everyone, as its settings would.
        let shared = crate::bots::load().map_err(words)?.bots.into_iter().find(|b| b.id == bot && b.shared.is_some())
            .and_then(|b| crate::sharing::network::copies::saved(engine, &cfg, &crate::bots::Bot { name: name.to_string(), ..b }));
        match shared {
            Some(saved) => saved.map(|_| ()).map_err(words)?,
            None => crate::bots::rename_in(&crate::config::support_dir(), &bot, &name, &cfg, now_ms()).map(|_| ()).map_err(words)?,
        }
        // The bot has its name, whether its session's harness can keep one now or not.
        return Ok(shown_at(c, engine.rename(c.session()?, &name).unwrap_or(None)));
    }
    let at = engine.rename(c.session()?, &p.name).map_err(words)?;
    Ok(shown_at(c, at))
}

/// The bot a rename of session `key` names too: the one it's the session of now, where you ask, at a
/// window, in your own terminal, or on your phone while remote control is on here, since the name is
/// the bot's settings' and goes in what its sessions are told (`Reach::Control`, where naming a
/// session is `Reach::Organize`). An agent names only the session, and so does
/// another machine, where one may have asked: its window changes the bot in its settings (ahead.ts).
fn bot_named(board: &crate::model::Board, key: &str, from: &From, controlled: bool) -> Option<String> {
    let yours = matches!(from, From::Here | From::Command(None)) || (controlled && matches!(from, From::Phone));
    board.session(key).filter(|_| yours).and_then(|(_, s)| s.bot.as_ref()).filter(|b| b.current).map(|b| b.id.clone())
}

/// Gives a session an emblem by hand (`params::Emblem`), as `codealong session emblem` asks, here
/// or from another device: any one emoji, a picture made small already, read again here before
/// it's kept (`emblems::keep_given`), or with `reset` the one Codealong gives it back; with none,
/// only what it shows. One drawn now is `emblem_draw`. Answers what it shows now
/// (`api::EmblemShown`).
pub(super) fn emblem(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Emblem = c.read()?;
    let key = c.session()?;
    let asked = [p.emoji.is_some(), p.picture.is_some(), p.reset].into_iter().filter(|a| *a).count();
    if asked > 1 {
        return Err("Give one of an emoji, a picture or reset.".into());
    }
    emblem_ours(engine, key, asked > 0)?;
    let change = match (p.emoji, p.picture) {
        (Some(e), _) => {
            let emoji = crate::emblems::one_emoji(&e).map_err(words)?;
            Some(Some(crate::emblems::Given { name: crate::emblems::emoji_name(&emoji), emoji: Some(emoji), ..Default::default() }))
        }
        (_, Some(data)) => {
            let bytes = data_encoding::BASE64.decode(data.as_bytes()).map_err(|_| "The picture didn't arrive whole.".to_string())?;
            let picture = crate::emblems::keep_given(&bytes).map_err(words)?;
            let name = crate::emblems::worded(p.name.as_deref()).map_or_else(|| "picture".to_string(), |n| crate::util::clip(n, 40));
            Some(Some(crate::emblems::Given { picture: Some(picture), name, ..Default::default() }))
        }
        _ => p.reset.then_some(None),
    };
    emblem_shown(engine, key, change)
}

/// Draws a session's emblem now (`params::EmblemDraw`), of the words given or as it would be drawn
/// (engine/emblems.rs `draw_given`), waited for, and gives it the picture. Another device asks it
/// only with remote control on here (`api::SESSION_EMBLEM_DRAW`): it runs this Mac's drawing
/// account. Answers what it shows now (`api::EmblemShown`).
pub(super) fn emblem_draw(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::EmblemDraw = c.read()?;
    let key = c.session()?;
    emblem_ours(engine, key, true)?;
    engine.draw_emblem(key, p.words)?;
    emblem_shown(engine, key, None)
}

/// Whether session `key` may be given an emblem (`changing`), or only asked what it shows: a bot's
/// session wears its bot's face, which is the bot's to change.
fn emblem_ours(engine: &Handle, key: &str, changing: bool) -> Result<(), String> {
    let (_, s) = engine.find_session(key).ok_or("Codealong doesn't list that session.")?;
    match (&s.bot, changing) {
        (Some(bot), true) => Err(format!("“{}” is {}{}'s session, which wears the bot's face: change that with `codealong bot edit {} --emoji …` (or --picture, --draw).", s.title, crate::bots::PREFIX, bot.slug, bot.slug)),
        _ => Ok(()),
    }
}

/// What session `key` shows once `change` is made (`Handle::give_emblem`).
fn emblem_shown(engine: &Handle, key: &str, change: Option<Option<crate::emblems::Given>>) -> Result<Value, String> {
    let given = engine.give_emblem(key, change).is_some_and(|(_, given)| given);
    let emblem = engine.read(|b| b.session(key).and_then(|(_, s)| s.emblem.clone()));
    to_value(api::EmblemShown { emblem, given })
}

/// Marks finished turns seen, several sessions at once (`keys`).
pub(super) fn mark_seen(engine: &Handle, c: &Call) -> Result<Value, String> {
    let keys = c.read::<params::Keys>()?.keys;
    Ok(match c.from {
        From::Here => json!(engine.mark_seen_shown(keys)),
        From::Device | From::Phone | From::Command(_) => {
            engine.mark_seen(keys);
            Value::Null
        }
    })
}

/// Marks sessions unread, several at once (`keys`): each is Your turn again until it's seen or
/// prompted (`board::apply_unread`).
pub(super) fn mark_unread(engine: &Handle, c: &Call) -> Result<Value, String> {
    let keys = c.read::<params::Keys>()?.keys;
    Ok(match c.from {
        From::Here => json!(engine.mark_unread_shown(keys)),
        From::Device | From::Phone | From::Command(_) => {
            engine.mark_unread(keys);
            Value::Null
        }
    })
}

/// Marks the turn a session is taking seen, for its own agent alone (`board::apply_agent_seen`):
/// whether a turn holds anything for you is the agent's to say only of its own, so neither
/// another session nor a window asks it (yours is Mark as seen).
pub(super) fn agent_seen(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::AgentSeen = c.read()?;
    let key = c.session()?;
    let From::Command(Some(by)) = c.from else {
        return Err("Only a session's own agent marks its turn seen, with `codealong session seen me` run in the session.".into());
    };
    if by != key {
        return Err("A session marks only its own turn seen (`codealong session seen me`): whether another's needs its user is theirs to see.".into());
    }
    let note = p.note.map(|n| n.trim().to_string()).filter(|n| !n.is_empty());
    if note.as_ref().is_some_and(|n| n.chars().count() > crate::tags::NOTE_LONGEST) {
        return Err(format!("The note is at most {} characters: a sentence on what the turn came to.", crate::tags::NOTE_LONGEST));
    }
    if !engine.read(|b| b.session(key).is_some()) {
        return Err("Codealong doesn't list that session.".into());
    }
    Ok(shown_at(c, engine.agent_seen(key, note)))
}

/// What was said in this device's sessions. Filters out hits belonging to boundary-protected
/// accounts for restricted readers (`From::Device`, `From::Command(Some(_))`) so transcript
/// snippets never leave the host for an unauthorized Mac or outside agent.
pub(super) fn search(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Search = c.read()?;
    let limit = p.limit.map(|n| n as usize);
    let found = if super::is_restricted(c.from) {
        let cfg = super::cfg()?;
        if crate::boundary::any(&cfg) {
            let (board, archived) = engine.snapshot();
            let reader = super::boundary_reader_for(&cfg, &board, &archived, c.from);
            // Precompute O(1) live session key -> account lookup (home-lane precedence over visitors)
            // so boundary filtering does not scan every lane per search candidate.
            let mut live_accounts: std::collections::HashMap<&str, &str> = std::collections::HashMap::new();
            for s in board.lanes.iter().flat_map(|l| l.sessions.iter()) {
                if s.visitor.is_none() {
                    live_accounts.insert(s.key.as_str(), s.account.as_str());
                }
            }
            for s in board.lanes.iter().flat_map(|l| l.sessions.iter()) {
                live_accounts.entry(s.key.as_str()).or_insert(s.account.as_str());
            }
            crate::search::typed_where(&p.words, limit, |key| {
                let account = live_accounts
                    .get(key)
                    .copied()
                    .or_else(|| archived.get(key).map(|(_, s)| s.account.as_str()))
                    .or_else(|| crate::boundary::account_of_key(key));
                account.is_some_and(|acct| crate::boundary::may_read(&cfg, reader.as_ref(), acct))
            })
        } else {
            crate::search::typed(&p.words, limit)
        }
    } else {
        crate::search::typed(&p.words, limit)
    };
    let (board, archived) = engine.snapshot();
    let hits = found.hits.into_iter().filter(|h| crate::incognito::refused(&board, &archived, c.from, &h.key).is_none()).collect();
    to_value(crate::search::Found { hits, ..found })
}

/// On-demand archived sessions query answered for a linked device (`api::ARCHIVED_SESSIONS`).
/// Fails closed if config cannot be read for a restricted reader.
pub(super) fn archived_sessions(engine: &Handle, c: &Call) -> Result<Value, String> {
    let query: crate::archived::ArchivedQuery = c.read()?;
    let (board, archived) = engine.snapshot();
    let (cfg, reader) = if super::is_restricted(c.from) {
        let cfg = super::cfg()?;
        let reader = super::boundary_reader_for(&cfg, &board, &archived, c.from);
        (Some(cfg), reader)
    } else {
        (None, None)
    };
    let mut page = archived.query_for_reader(&query, cfg.as_deref().filter(|_| reader.is_some()), reader.as_ref());
    page.items = page.items.into_iter().map(|e| crate::peerfeed::shareable_entry(&e, &board.pinned)).collect();
    if super::is_restricted(c.from) {
        page.items.iter_mut().filter(|e| e.session.incognito.is_some()).for_each(|e| crate::boundary::veil(&mut e.session));
    }
    to_value(page)
}

/// What another device found, by the keys its sessions have here.
pub(super) fn found_back(v: Value, device: &str) -> Result<Value, String> {
    let mut found: crate::search::Found = typed(v)?;
    for h in &mut found.hits {
        h.key = peerfeed::remote_key(device, &h.key);
    }
    to_value(found)
}

/// Where typed text goes, as the quick panel suggests it (route.rs): with your other machines'
/// sessions for the panel here, whose keys say which machine (`@<short>:`), and only this
/// machine's for a phone, which asks each machine about its own.
pub(super) fn route(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Route = c.read()?;
    to_value(routed(engine, c.from, &[], &p.project, &p.text)?)
}

/// `route`, with teammates' shared worktrees (`team`) to ask about as well: only the call the panel
/// here makes has them (calls.rs `route_quick`), as they go to no other device of yours and to no
/// agent (sharing/teamlanes.rs).
pub(crate) fn routed(engine: &Handle, from: &From, team: &[crate::model::Lane], project: &str, text: &str) -> Result<crate::route::Route, String> {
    let project = Some(project).filter(|p| !p.is_empty()).unwrap_or(crate::route::ALL_PROJECTS);
    crate::route::suggest(&engine.board(), &elsewhere_for(engine, from), team, project, text).map_err(words)
}

/// Your other machines' worktrees a route offers sessions of (route.rs `kept_elsewhere`), for
/// whoever asks: the panel here, where their keys say which machine. A phone asks each machine
/// about its own, and keys from this machine's view would name nothing there.
fn elsewhere_for(engine: &Handle, from: &From) -> std::sync::Arc<crate::route::Elsewhere> {
    match from {
        From::Here => engine.elsewhere(),
        From::Device | From::Phone | From::Command(_) => Default::default(),
    }
}


/// Asks a throwaway copy of it `text`, on the side (side.rs): the session carries on, unaware.
/// Returns the side conversation with the question in it; the answer goes to the windows. A
/// helper you ask about is one you've taken up, as one you send a message to is (`note_talking`),
/// so it's listed where its side conversation is.
pub(super) fn side_ask(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Side = c.read()?;
    let key = c.session()?;
    let asked_at = now_ms();
    let pending_id = super::prompts::pending_of(engine, key)
        .ok()
        .flatten()
        .filter(super::prompts::is_answerable_question)
        .map(|p| super::prompts::pending_token(key, &p));
    let side = crate::side::ask(&engine.board(), &*cfg()?, key, &p.text, p.from.as_deref(), pending_id, p.now).map_err(words)?;
    // Seen as of the question, once its copy has it: its answer comes after that, however late
    // the engine takes the mark, and brings the session back (board.rs `apply_side_answer`). One
    // that couldn't be asked isn't marked at all.
    if p.seen {
        engine.mark_seen_at(vec![key.to_string()], asked_at);
    }
    note_talking(engine, c, key);
    to_value(side)
}

/// A fork told what was said in a side conversation needs a Mac that knows to: one from before
/// would fork without it, and the copy would start on what to do with none of what it was about.
pub(super) fn fork_with_side(params: &Value) -> Option<(&'static str, &'static str)> {
    if let Some(point) = params.get("point").filter(|p| !p.is_null()) {
        let why = if point["kind"] == "latest" { "to open the copy in Codealong." } else { "to fork here. Its version would copy the whole conversation." };
        return Some((codealong_peer::proto::FORK_POINT, why));
    }
    params.get("side").is_some_and(|s| !s.is_null()).then_some((codealong_peer::proto::SIDE_FORK, "to fork from a side conversation from here: its version would fork without what was said there."))
}

/// A question that goes on in the side conversation a window reads, or sends immediately (`now`),
/// needs a Mac that knows to.
pub(super) fn side_from(params: &Value) -> Option<(&'static str, &'static str)> {
    if params.get("now").and_then(Value::as_bool) == Some(true) {
        return Some((codealong_peer::proto::SIDE_CONTROLS, "to send immediately to a side conversation from here: its version would queue it instead."));
    }
    params.get("from").is_some_and(|f| !f.is_null()).then_some((codealong_peer::proto::SIDE_FROM, "to go on with a side conversation from before from here: its version would ask a new copy that knows none of it."))
}

/// Stopping, unqueueing or steering a side conversation needs a Mac that knows `SIDE_CONTROLS`.
pub(super) fn side_controls(_: &Value) -> Option<(&'static str, &'static str)> {
    Some((codealong_peer::proto::SIDE_CONTROLS, "to stop or manage queued questions in a side conversation from here."))
}

/// Stops its running side conversation turn, draining and returning any queued question texts.
pub(super) fn side_stop(_: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::SideStop = c.read()?;
    to_value(crate::side::stop(c.session()?, p.from.as_deref()).map_err(words)?)
}

/// Removes one queued question from its side conversation, returning its question text.
pub(super) fn side_unqueue(_: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::SideTurnAct = c.read()?;
    to_value(crate::side::unqueue(c.session()?, &p.id).map_err(words)?)
}

/// Sends one queued question immediately in its running side conversation, returning the `Side`.
pub(super) fn side_steer(_: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::SideTurnAct = c.read()?;
    to_value(crate::side::steer_queued(c.session()?, &p.id).map_err(words)?)
}

/// Closes its side conversation: a copy that's answering answers what it was asked and then ends,
/// and what was said is kept to read (`side::close`, `side::past`).
pub(super) fn side_close(_: &Handle, c: &Call) -> Result<Value, String> {
    crate::side::close(c.session()?);
    Ok(Value::Null)
}

/// Its open side conversation, if it has one.
pub(super) fn side_get(_: &Handle, c: &Call) -> Result<Value, String> {
    to_value(crate::side::get(c.session()?))
}

/// The side conversations kept for it, the latest first.
pub(super) fn side_past(_: &Handle, c: &Call) -> Result<Value, String> {
    to_value(crate::side::past(c.session()?))
}

/// Forgets one of its kept side conversations, by id (scoped to its owning session key).
pub(super) fn side_forget(_: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::SideForget = c.read()?;
    crate::side::forget(c.session()?, &p.id).map_err(words)?;
    Ok(Value::Null)
}

/// Another device's side conversation, by the key its session has here.
pub(super) fn side_back(v: Value, device: &str) -> Result<Value, String> {
    let Some(mut side) = typed::<Option<crate::side::Side>>(v)? else { return Ok(Value::Null) };
    side.key = peerfeed::remote_key(device, &side.key);
    to_value(side)
}

/// Another device's kept side conversations, by the key their session has here.
pub(super) fn kept_back(v: Value, device: &str) -> Result<Value, String> {
    let mut kept: Vec<crate::side::Kept> = typed(v)?;
    for k in &mut kept {
        k.key = peerfeed::remote_key(device, &k.key);
    }
    to_value(kept)
}

/// The skills its box's `/` list offers: its folder's and its account's, as this machine reads them
/// (skills.rs).
pub(super) fn session_skills(engine: &Handle, c: &Call) -> Result<Value, String> {
    let key = c.session()?;
    let (cwd, account) = engine.read(|b| b.session(key).map(|(_, s)| (s.cwd.clone(), s.account.clone()))).ok_or("That session isn't on the board any more.")?;
    let folders: Vec<String> = Some(cwd).filter(|f| !f.is_empty()).into_iter().collect();
    to_value(crate::skills::list(&folders, &[account], &*cfg()?))
}

/// Opens one of a worktree's targets (`target`), as a click does: a session's terminal, the
/// worktree in an editor (`engine::open_on`).
pub(super) fn open(engine: &Handle, c: &Call) -> Result<Value, String> {
    engine.open(c.key, &c.read::<params::Open>()?.target).map_err(words)?;
    Ok(Value::Null)
}

/// Snoozes sessions (`keys`) until `until` (ms since the epoch), or wakes them with none.
pub(super) fn snooze(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Snooze = c.read()?;
    let wake = p.wake_on();
    Ok(shown_at(c, engine.snooze(p.keys, p.until, wake)))
}


/// Moves sessions (`keys`) to the top of what waits on you, or back to their places with `raised`
/// false (`board::apply_raise`). One the command asks for, here or through another device, is an
/// agent's: it goes after the ones you moved, says who and why, and is turned down where you've
/// said otherwise (`board::raise_refused`).
pub(super) fn raise(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Raise = c.read()?;
    let agent = p.agent || matches!(c.from, From::Command(_));
    let note = p.note.map(|n| n.trim().to_string()).filter(|n| !n.is_empty());
    if note.as_ref().is_some_and(|n| n.chars().count() > crate::tags::NOTE_LONGEST) {
        return Err(format!("The note is at most {} characters: a sentence on why.", crate::tags::NOTE_LONGEST));
    }
    let by = crate::model::Raised { at: 0, agent, by: p.by.filter(|_| agent), by_title: p.by_title.filter(|_| agent), note, ..Default::default() };
    Ok(shown_at(c, engine.raise(p.keys, p.raised, by)?))
}

/// Says the work of sessions (`keys`) is urgent, or clears it with `urgent` false, by your word,
/// from a window here or on another device (`board::apply_raise`): an agent says so of its own
/// session alone (`agent_urgent`). Codealong's own windows only clear it, your own mark being Loud
/// (`loud`); an iPhone from before Loud still marks one. Marking goes with the last of those.
pub(super) fn urgent(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Urgent = c.read()?;
    let by = crate::model::Raised { kind: crate::model::RaisedAs::Urgent, ..Default::default() };
    Ok(shown_at(c, engine.raise(p.keys, p.urgent, by)?))
}

/// What an agent that would make a session Loud is told.
pub(crate) const ONLY_YOU_MAKE_LOUD: &str = "Only your user makes a session Loud: in its menu in Codealong, or with `codealong session loud` in their own terminal.";

/// Makes sessions (`keys`) Loud, or takes that off with `loud` false, by your word
/// (`board::apply_raise`): a bot's is said of the bot (`hear_bots`). Not a helper, which goes by the
/// session it works for.
pub(super) fn loud(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Loud = c.read()?;
    let board = engine.board();
    if let Some((_, s)) = p.keys.iter().filter_map(|k| board.session(k)).find(|(_, s)| p.loud && s.helps_an_agent()) {
        return Err(format!("“{}” is a helper: it goes ahead with the session it works for, once that one is Loud.", s.title));
    }
    let (keys, bots) = hear_bots(&crate::config::support_dir(), &board, p.keys, Heard::Loud, p.loud)?;
    let at = engine.raise(keys, p.loud, made_loud())?;
    Ok(shown_at(c, at.filter(|_| !bots)))
}

/// What puts a session ahead for being Loud.
fn made_loud() -> crate::model::Raised {
    crate::model::Raised { kind: crate::model::RaisedAs::Loud, ..Default::default() }
}

/// Says of each bot whose session now is among `keys` (or its stand-in, with none) that you hear it
/// as `heard`, or with `on` false, no longer: the bot goes on from one session to the next, so it's
/// the bot you hear from. Gives the rest of `keys`, and whether a bot was changed, which no board
/// shows till the engine has read bots.json again: a window that asked is given no time for one
/// (`shown_at`), so that it waits for a board that does (ahead.ts `settled`).
fn hear_bots(support: &std::path::Path, board: &crate::model::Board, keys: Vec<String>, heard: Heard, on: bool) -> Result<(Vec<String>, bool), String> {
    let (mut rest, mut changed) = (Vec::new(), false);
    for key in keys {
        let id = crate::bots::id_of_stand_in(&key).or_else(|| board.session(&key).and_then(|(_, s)| s.bot.as_ref()).filter(|b| b.current).map(|b| b.id.as_str()));
        let Some(bot) = id.and_then(|id| board.bots.iter().find(|i| i.bot.id == id)).map(|i| &i.bot) else {
            rest.push(key);
            continue;
        };
        if (bot.heard == heard) != on {
            let heard = if on { heard } else { Heard::Normal };
            crate::bots::apply_op_in(support, crate::bots::Op::Hear { id: bot.id.clone(), heard }, None, Some(board), &*cfg()?, now_ms()).map_err(words)?;
            changed = true;
        }
    }
    Ok((rest, changed))
}

/// Says the work a session is on is urgent, or no longer is, by its own agent's word: whether
/// another's work is urgent is that session's to say, or its user's. It says why, since that's
/// what its user decides by, and is turned down where `board::urgent_refused` says.
pub(super) fn agent_urgent(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::AgentUrgent = c.read()?;
    let key = c.session()?;
    match c.from {
        From::Command(Some(by)) if by == key => {}
        From::Command(Some(_)) => return Err("A session marks only its own work urgent (`codealong session urgent me`): whether another's is that session's to say.".into()),
        _ => return Err("Only a session's own agent marks its work urgent, with `codealong session urgent me` run in the session.".into()),
    }
    let note = p.note.map(|n| crate::util::one_line(&n, usize::MAX)).filter(|n| !n.is_empty());
    if p.urgent && note.is_none() {
        return Err("Say why it's urgent in --note, in a few words: that's what your user decides by.".into());
    }
    if note.as_ref().is_some_and(|n| n.chars().count() > URGENT_WHY_LONGEST) {
        return Err(format!("The note is at most {URGENT_WHY_LONGEST} characters: it shows on the session, so say what's at stake in a few words."));
    }
    let by = crate::model::Raised { kind: crate::model::RaisedAs::Urgent, agent: true, note, ..Default::default() };
    Ok(shown_at(c, engine.raise(vec![key.to_string()], p.urgent, by)?))
}

/// The most an agent says of why its work is urgent: it's read on a chip, at a glance.
const URGENT_WHY_LONGEST: usize = 160;

/// Quiets sessions (`keys`), or makes them heard again with `quiet` false. By your word, one that
/// was Loud no longer is, and a bot's is said of the bot (`hear_bots`).
pub(super) fn quiet(engine: &Handle, c: &Call) -> Result<Value, String> {
    let mut p: params::Quiet = c.read()?;
    let mut bots = false;
    if !matches!(c.from, From::Command(_)) {
        (p.keys, bots) = hear_bots(&crate::config::support_dir(), &engine.board(), p.keys, Heard::Quiet, p.quiet)?;
        if p.quiet {
            engine.raise(p.keys.clone(), false, made_loud())?;
        }
    }
    Ok(shown_at(c, engine.quiet(p.keys, p.quiet).filter(|_| !bots)))
}

/// Puts labels on sessions (`keys`), by name or id, making a label of a name that's none yet, and
/// takes others off. A window here is answered as `shown_at` says; anyone else with the names of
/// the labels each wears now, by its key here (`labels`), which the command says: another Mac's
/// board shows them only with this one's next feed. Null when the engine didn't show the change
/// in time, as a busy one may not: the board would still have the labels from before.
pub(super) fn label(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Label = c.read()?;
    let keys = p.keys.clone();
    let at = engine.label(p.keys, p.add, p.remove)?;
    if *c.from == From::Here {
        return Ok(json!(at));
    }
    Ok(json!({ "labels": at.map(|_| engine.read(|b| worn_by(b, &keys))) }))
}

/// The names of the labels each of `keys` wears on `board`, none for one it doesn't list.
pub(super) fn worn_by(board: &crate::model::Board, keys: &[String]) -> BTreeMap<String, Vec<String>> {
    keys.iter().map(|k| (k.clone(), board.session(k).map(|(_, s)| s.labels.iter().map(|l| l.name.clone()).collect()).unwrap_or_default())).collect()
}

/// Pins sessions (`keys`) at the top of the pinned ones, or unpins them with `pinned` false.
pub(super) fn pin(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Pin = c.read()?;
    Ok(shown_at(c, engine.pin(p.keys, p.pinned)))
}

/// Makes helpers (`keys`) sessions of your own, for good.
pub(super) fn make_own(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Own = c.read()?;
    Ok(shown_at(c, engine.make_own(p.keys)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A bot goes on from one session to the next, so it's the bot that's Loud or Quiet, by its
    /// session now or with none, and not one of the sessions it had.
    #[test]
    fn how_much_you_hear_of_a_bots_session_is_said_of_the_bot() {
        use crate::bots::{Bot, Item};
        use crate::model::{Board, Session, SessionBot};
        let dir = crate::fixtures::scratch("hear-bots");
        let bot = Bot { id: "b-1".into(), slug: "night".into(), name: "Night".into(), prompt: "Keep watch.".into(), ..Bot::default() };
        crate::bots::change_in(&dir, |f| Ok(f.bots.push(bot.clone()))).unwrap();
        let of = |key: &str, current: bool| Session { bot: Some(SessionBot { id: "b-1".into(), current, ..Default::default() }), ..crate::fixtures::session(key) };
        let bots_heard = || crate::bots::load_in(&dir).unwrap().bots.remove(0).heard;
        let hear = |keys: &[&str], heard: Heard, on: bool| {
            let bot = crate::bots::load_in(&dir).unwrap().bots.remove(0);
            let board = Board { lanes: vec![crate::fixtures::lane("/r", vec![of("claude:claude:now", true), of("claude:claude:before", false), crate::fixtures::session("claude:claude:mine")])], bots: vec![Item { bot, ..Item::default() }], ..Board::default() };
            let was = bots_heard();
            let (rest, changed) = hear_bots(&dir, &board, keys.iter().map(|k| k.to_string()).collect(), heard, on).unwrap();
            assert_eq!(changed, bots_heard() != was, "a window waits for the board that shows it only when there's one to come");
            (rest, bots_heard())
        };
        assert_eq!(hear(&["claude:claude:mine", "claude:claude:now"], Heard::Loud, true), (vec!["claude:claude:mine".to_string()], Heard::Loud));
        // Saying it isn't Quiet leaves it Loud, and Quiet takes Loud's place.
        assert_eq!(hear(&["claude:claude:now"], Heard::Quiet, false).1, Heard::Loud);
        assert_eq!(hear(&["bot:b-1"], Heard::Quiet, true), (vec![], Heard::Quiet));
        assert_eq!(hear(&["bot:b-1"], Heard::Quiet, false).1, Heard::Normal);
        assert_eq!(hear(&["claude:claude:before"], Heard::Loud, true), (vec!["claude:claude:before".to_string()], Heard::Normal));
    }

    #[test]
    fn a_bot_is_named_with_its_session_by_you_and_never_by_an_agent() {
        let of = |current| crate::model::SessionBot { id: "b-1".into(), slug: "patrol".into(), name: "Patrol".into(), n: 1, current, ..Default::default() };
        let now = crate::model::Session { bot: Some(of(true)), ..crate::fixtures::session("claude:a:now") };
        let was = crate::model::Session { bot: Some(of(false)), ..crate::fixtures::session("claude:a:was") };
        let board = crate::model::Board { lanes: vec![crate::fixtures::lane("/a", vec![now, was, crate::fixtures::session("claude:a:mine")])], ..crate::model::Board::default() };
        for from in [From::Here, From::Phone, From::Command(None)] {
            assert_eq!(bot_named(&board, "claude:a:now", &from, true).as_deref(), Some("b-1"), "{from:?}");
        }
        for from in [From::Device, From::Command(Some("claude:a:now".into()))] {
            assert_eq!(bot_named(&board, "claude:a:now", &from, true), None, "{from:?}");
        }
        assert_eq!(bot_named(&board, "claude:a:now", &From::Phone, false), None, "a phone changes no bot with remote control off");
        assert_eq!(bot_named(&board, "claude:a:now", &From::Here, false).as_deref(), Some("b-1"));
        assert_eq!(bot_named(&board, "claude:a:was", &From::Here, true), None, "one another took over from is itself");
        assert_eq!(bot_named(&board, "claude:a:mine", &From::Here, true), None);
    }

    #[test]
    fn a_route_offers_your_other_machines_sessions_only_to_the_panel_here() {
        let engine = Handle::for_tests();
        let tag = crate::model::DeviceTag { name: "Mac mini".into(), short: "abc".into(), color: "teal".into(), online: true, last_seen: None };
        let live = crate::model::Session { live: true, ..crate::fixtures::session("@abc:s1") };
        engine.peer_lanes(&[crate::model::Lane { device: Some(tag), ..crate::fixtures::lane("@abc:/a", vec![live]) }], &Default::default());
        let keys = |from: &From| elsewhere_for(&engine, from).lanes.iter().flat_map(|l| l.sessions.iter().map(|s| s.key.clone())).collect::<Vec<_>>();
        assert_eq!(keys(&From::Here), vec!["@abc:s1"]);
        for from in [From::Phone, From::Device, From::Command(None)] {
            assert!(keys(&from).is_empty(), "{from:?}");
        }
    }
}
