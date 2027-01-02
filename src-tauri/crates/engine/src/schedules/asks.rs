//! The shell commands an agent gives a schedule, which you allow once: a watch's (`--watch`), its
//! check's (`--only-if`) and its own (`--command`). They run by themselves, through your login
//! shell, as you, outside whatever sandbox the agent is in, as a command it asks to run in your
//! terminal does (terminal.rs), so you're asked as you are for one of those: the same card, with
//! the exact commands, when they run and where.
//!
//! Asking. Who saves a schedule decides (`on_save`): an agent's session that adds one with a shell
//! command, changes one's, or has one run somewhere else has it marked as waiting for you
//! (`Schedule::command_ask`), in schedules.json with the rest of it. Your own saves, in a window or
//! from your own terminal, mark nothing. The mark is worked out from who asks and what was saved
//! before, never taken from what's sent, so a save can't say it was allowed. What's compared is each
//! command's text and what it's for (`Use`), and where they run, the folder and whether on your other
//! machines: a rename, another time, prompt or bot to wake leaves it alone. A schedule has one ask,
//! for all its commands, and other commands, or another place, are another ask (`CommandAsk::id`),
//! so an answer to a card that shows the old ones finds nothing to allow. One from before this has
//! no mark, and runs as it did.
//!
//! Waiting. The agent goes on with its turn: the schedule is saved, and the command says it waits
//! (cli/schedule.rs). Nothing of it runs meanwhile, neither its looks nor Run now nor a script's
//! fire (runner.rs `plan_in`, and again as a run or a look begins). A time that comes meanwhile is
//! run late once you allow it, as one that came while Codealong was closed is (`CatchUp`), so a
//! bot's one-time check isn't lost to your being away. Your other machines hold their copies back
//! too, and one that wouldn't is sent none (`proto::SCHEDULES_ASK`).
//!
//! The card. It's on the session that asked once its turn has ended (`overlay`), the session that
//! took over from it or the bot the schedule wakes where that's gone (`shown_on`); where no session
//! is left to show it, a notice says so (`notices`). The schedule's own panel has Allow and Deny
//! whichever it is. The session waits at no prompt, so what's sent to it meanwhile goes in
//! (`board::only_schedule_asks`): a bot's other wakes don't wait for your answer.
//!
//! Answering (`answer`). Allow takes the mark off. Deny keeps the schedule, off, and its agent is
//! told; you can still allow it in its panel, and its times go on from then. Only you allow it: in
//! a window here, from your phone, or in another of your Macs' windows (`proto::MAC_RUN`), never
//! the command, where an agent may have asked.

use std::collections::HashMap;
use std::path::Path;

use anyhow::{anyhow, bail, Result};
use codealong_peer::api;
use serde_json::Value;

use crate::actions::{Call, From};
use crate::engine::Handle;
use crate::model::{Board, Notice, Session, SCHEDULE_ASKS};
use crate::origins::MoveIndex;
use crate::util::{code, now_ms, one_line, tilde};

use super::{change_in, new_id, rule, rule::Zone, runner, shell, timed_at, when_words, CatchUp, CommandAsk, File, Item, Runs, RunsOn, Schedule, To, WatchMode, When};

/// How every ask's id starts (`CommandAsk::id`), so actions/prompts.rs sends its answer here.
const PREFIX: &str = "schedule-ask-";

pub fn is_id(id: &str) -> bool {
    id.starts_with(PREFIX)
}

/// What a schedule's shell command is for, in the order they run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Use {
    Watch,
    Check,
    Run,
}

impl Use {
    /// What the card calls it.
    fn says(self) -> &'static str {
        match self {
            Use::Watch => "Watch",
            Use::Check => "Check before each run",
            Use::Run => "Run",
        }
    }
}

/// The shell commands a schedule runs, each of which asks: a kind added to schedules goes here.
fn commands(s: &Schedule) -> Vec<(Use, &str)> {
    let watch = match &s.when {
        When::Watch { command, .. } => command.trim(),
        _ => "",
    };
    let run = if s.run.to == To::Command { s.run.command.trim() } else { "" };
    [(Use::Watch, watch), (Use::Check, s.only_if.trim()), (Use::Run, run)].into_iter().filter(|(_, c)| !c.is_empty()).collect()
}

/// "its shell command", or "its shell commands" of one with several.
fn its_commands(s: &Schedule) -> &'static str {
    if commands(s).len() > 1 { "its shell commands" } else { "its shell command" }
}

/// The ask a schedule saved as `now` where it was `was` has, by who saves it (`by`, an agent's
/// session; none for you). An agent's new command asks, and so does one it has run somewhere else,
/// where the same words can be another script: in another folder, or on your other machines too. What
/// had been asked, or turned down, stands while any
/// of those commands is left, whoever saves it, as only an answer allows one. An error for a command
/// you couldn't read whole on a card (`terminal::refused`).
pub(super) fn on_save(was: Option<&Schedule>, now: &Schedule, by: Option<&str>, at: i64) -> Result<Option<CommandAsk>> {
    let (had, has) = (was.map(commands).unwrap_or_default(), commands(now));
    let asked = was.and_then(|w| w.command_ask.clone()).filter(|_| has.iter().any(|c| had.contains(c)));
    let Some(by) = by else { return Ok(asked) };
    let moved = was.is_some_and(|w| folder(w) != folder(now) || (now.runs_on.shared() && !w.runs_on.shared()));
    if has.is_empty() || !moved && has.iter().all(|c| had.contains(c)) {
        return Ok(asked);
    }
    if let Some(why) = has.iter().find_map(|(_, c)| crate::terminal::refused(c)) {
        bail!("{why}");
    }
    Ok(Some(CommandAsk { id: format!("{PREFIX}{}", new_id()), session: by.to_string(), at, denied_at: None }))
}

/// Why nothing runs a schedule now, where you haven't allowed its shell commands.
pub fn held(s: &Schedule) -> Option<String> {
    let ask = s.command_ask.as_ref()?;
    Some(match ask.denied_at {
        None => format!("It waits for its user to allow {}.", its_commands(s)),
        Some(_) => format!("Its user didn't allow {}.", its_commands(s)),
    })
}

/// Why a schedule's time may be run late: one with shell commands may have waited for you.
pub(super) fn why_late(s: &Schedule) -> &'static str {
    match commands(s).is_empty() {
        true => "the machine was asleep or Codealong was closed",
        false => "the machine was asleep, Codealong was closed or your user hadn't allowed its shell command yet",
    }
}

/// What the command says of a schedule it just saved, or shows, that waits for you: to the agent
/// whose session saved it (`agent`), or to you.
pub fn saved_words(s: &Schedule, agent: bool) -> Option<String> {
    let ask = s.command_ask.as_ref()?;
    let (its, them) = (its_commands(s), if commands(s).len() > 1 { "them" } else { "it" });
    Some(match (ask.denied_at, agent) {
        (None, true) => format!("It doesn't run yet: Codealong asks your user to allow {its}, once, on your session when this turn ends. It runs by itself from then on, and you're told if they don't allow {them}, so don't wait for it or ask again."),
        (None, false) => format!("It doesn't run until you allow {its}, in Codealong."),
        (Some(_), true) => format!("It doesn't run: your user didn't allow {its}. Don't ask again unless they tell you to."),
        (Some(_), false) => format!("It doesn't run: you didn't allow {its}. Its panel in Schedules can."),
    })
}

/// Allows or denies the ask `id`, under `support`: the schedule as it is then. One you had denied
/// can still be allowed, and goes on from now as one resumed does.
fn answer_in(support: &Path, id: &str, allow: bool, now: i64) -> Result<Schedule> {
    change_in(support, |file| {
        let s = file.schedules.iter_mut().find(|s| s.command_ask.as_ref().is_some_and(|a| a.id == id)).ok_or_else(|| anyhow!("It isn't waiting on that any more: the schedule was changed or removed."))?;
        if !allow {
            s.command_ask.iter_mut().for_each(|a| a.denied_at = a.denied_at.or(Some(now)));
        } else if s.command_ask.take().is_some_and(|a| a.denied_at.is_some()) {
            s.resumed_at = Some(now);
        }
        s.updated_at = now;
        Ok(s.clone())
    })
}

/// Whether the one time a schedule had (`once <date>`) passed before you allowed it, too long ago to
/// be run late, or for one that isn't (runner.rs `plan_in`).
fn too_late(s: &Schedule, now: i64, zone: &dyn Zone) -> bool {
    let When::Time { rule } = &s.when else { return false };
    let Ok(r) = rule::parse(rule) else { return false };
    if rule::next_after(&r, now, now, zone).is_some() {
        return false;
    }
    let due = rule::next_after(&r, timed_at(s), timed_at(s), zone);
    s.catch_up == CatchUp::Skip || due.is_none_or(|due| now - due > runner::CATCH_UP_MS)
}

/// What its agent is told of your answer: that you said no, or that its time passed meanwhile. One
/// that runs from now on is what it asked for, and isn't worth a turn of its.
fn told(s: &Schedule, allowed: bool, late: bool) -> Option<String> {
    let (name, its) = (s.name.trim(), its_commands(s));
    match (allowed, late) {
        (false, _) => Some(format!("Your user didn't allow {its} of your schedule “{name}” ({}), so it's kept but doesn't run. Don't ask again unless they tell you to; `codealong schedule remove {}` removes it.", s.id, s.id)),
        (true, true) => Some(format!("Your user allowed {its} of your schedule “{name}” ({}), but its time passed while it waited, so it hasn't run. Give it another with `codealong schedule edit {} --at …`: the same commands don't ask again.", s.id, s.id)),
        (true, false) => None,
    }
}

/// Answers an ask, and tells its agent what it should know of it (`told`), on `key` or the session
/// the ask shows on, where that's still live. What's said to you.
fn settle(engine: &Handle, key: Option<&str>, id: &str, allow: bool) -> Result<(Schedule, String), String> {
    let board = engine.board();
    let to = key.map(str::to_string).or_else(|| board.schedules.iter().find(|i| asks(i, id))?.asks_on.clone());
    let now = now_ms();
    let s = answer_in(&crate::config::support_dir(), id, allow, now).map_err(crate::util::words)?;
    runner::poke();
    let late = allow && too_late(&s, now, &rule::Local);
    if let Some(text) = told(&s, allow, late) {
        crate::wakeask::notify_live_sender(engine, to.as_deref(), text);
    }
    let name = s.name.trim();
    let said = match (allow, late) {
        (true, false) => format!("Allowed: “{name}” runs from now on."),
        (true, true) => format!("Allowed, but the time “{name}” had has passed, so it doesn't run."),
        (false, _) => format!("Denied: “{name}” stays off."),
    };
    Ok((s, said))
}

/// Your answer in a schedule's own panel (calls.rs `schedule_op`), which only Codealong's windows
/// give.
pub(crate) fn answer_in_panel(engine: &Handle, id: &str, allow: bool) -> Result<Schedule, String> {
    settle(engine, None, id, allow).map(|(s, _)| s)
}

/// Answers the ask `id` of the session `key`, on its card (actions/prompts.rs `answer_here`), with
/// what to do instead when you wrote some with a Deny (`saying`).
pub(crate) fn answer(engine: &Handle, c: &Call, key: &str, id: &str, answer: api::Answer, saying: Option<&str>) -> Result<Value, String> {
    let allow = match answer {
        api::Answer::Always => return Err("A schedule's commands are asked about once: allow them or deny them.".into()),
        api::Answer::Allow if matches!(c.from, From::Command(_)) => return Err("A schedule's commands run only when you allow them in Codealong or from your phone.".into()),
        api::Answer::Allow => true,
        api::Answer::Deny => false,
    };
    if !pending_for(&engine.board(), key).is_some_and(|p| p.id == id) {
        return Err("It isn't waiting on that any more.".into());
    }
    let (_, said) = settle(engine, Some(key), id, allow)?;
    match saying {
        Some(words) => crate::actions::sent_after(engine, c, key, words, &said),
        None => Ok(Value::String(said)),
    }
}

/// The session a schedule's ask shows on while it waits for you, of those here (`here`, neither
/// archived nor another machine's): the one that asked, followed to where it moved and to the one
/// that took over from it; else the session of the bot it wakes.
fn shown_on(s: &Schedule, runs: &Runs, moves: &MoveIndex<'_>, here: impl Fn(&str) -> bool) -> Option<String> {
    let ask = s.command_ask.as_ref().filter(|a| a.denied_at.is_none())?;
    let bots = || runs.of.get(&s.run.bot).filter(|_| s.run.to == To::Bot)?.thread.clone();
    [Some(ask.session.clone()), bots()].into_iter().flatten().map(|k| crate::engine::resolve_helper_parent(&k, moves, runs, &here)).find(|k| here(k))
}

/// The session on `board` a schedule's ask shows on (`Item::asks_on`).
pub(super) fn asks_on(s: &Schedule, runs: &Runs, moves: &MoveIndex<'_>, board: &Board) -> Option<String> {
    shown_on(s, runs, moves, |k| board.session(k).is_some_and(|(l, x)| l.device.is_none() && !x.archived))
}

/// Lays each schedule's ask over the one of this machine's `sessions` it shows on, once the turn it
/// asked in has ended (`board::apply_boundary_ask`): the oldest where a session has several.
pub fn overlay(sessions: &mut [Session], file: &File, runs: &Runs) {
    let mut waiting: Vec<(&Schedule, i64)> = file.schedules.iter().filter_map(|s| Some((s, s.command_ask.as_ref().filter(|a| a.denied_at.is_none())?.at))).collect();
    if waiting.is_empty() {
        return;
    }
    waiting.sort_by_key(|(_, at)| *at);
    let origins = crate::origins::current();
    let moves = origins.move_index();
    let here: HashMap<String, usize> = sessions.iter().enumerate().filter(|(_, s)| !s.archived).map(|(i, s)| (s.key.clone(), i)).collect();
    for (s, at) in waiting {
        let Some(key) = shown_on(s, runs, &moves, |k| here.contains_key(k)) else { continue };
        // One laid already leaves it waiting on you, so a later ask changes nothing.
        crate::board::apply_boundary_ask(&mut sessions[here[&key]], at, label(s, &folder(s)));
    }
}

/// The folder a schedule's commands run in as it was saved, home where it says none; the card has it
/// as this machine does (`shell::shell_cwd`).
fn folder(s: &Schedule) -> String {
    match s.run.folder.trim() {
        "" => "~".into(),
        folder => tilde(&crate::util::expand(folder)),
    }
}

fn asks(i: &Item, id: &str) -> bool {
    i.schedule.command_ask.as_ref().is_some_and(|a| a.id == id)
}

/// The card for the schedule the session `key` has waiting for you, the oldest where it has several.
/// What's answered since `board` was made isn't asked again.
pub fn pending_for(board: &Board, key: &str) -> Option<api::Pending> {
    let mut of_it: Vec<(&Schedule, &CommandAsk)> = board.schedules.iter().filter(|i| i.asks_on.as_deref() == Some(key)).filter_map(|i| Some((&i.schedule, i.schedule.command_ask.as_ref()?))).collect();
    if of_it.is_empty() {
        return None;
    }
    of_it.sort_by_key(|(_, a)| a.at);
    let now = super::load().ok()?;
    let stands = |id: &str| now.schedules.iter().find(|s| s.command_ask.as_ref().is_some_and(|a| a.id == id && a.denied_at.is_none()));
    of_it.into_iter().find_map(|(_, a)| stands(&a.id)).map(|s| pending(s, board))
}

fn pending(s: &Schedule, board: &Board) -> api::Pending {
    let card = card(s, board);
    api::Pending {
        id: s.command_ask.as_ref().map(|a| a.id.clone()).unwrap_or_default(),
        label: label(s, &card.cwd),
        input: Some(match card.commands.as_slice() {
            [one] => one.command.clone(),
            several => several.iter().map(|c| format!("{}:\n{}", c.says, c.command)).collect::<Vec<_>>().join("\n\n"),
        }),
        schedule: Some(card),
        ..api::Pending::default()
    }
}

/// The line it shows as, which is all a device that doesn't know `Pending::schedule` has, with the
/// commands: what it runs, when and where (`cwd`).
fn label(s: &Schedule, cwd: &str) -> String {
    let found = commands(s);
    let first = found.first().map(|(_, c)| code(&one_line(c, 120))).unwrap_or_default();
    let more = match found.len() {
        0 | 1 => String::new(),
        n => format!(" and {} more", n - 1),
    };
    let machines = machines(s).map(|m| format!(" {m}")).unwrap_or_default();
    format!("{SCHEDULE_ASKS}{first}{more} · {}, in {cwd}{machines}", when(s))
}

/// Which machines run its commands, where that's more than the one it was made on.
fn machines(s: &Schedule) -> Option<&'static str> {
    match s.runs_on {
        RunsOn::This => None,
        RunsOn::One { .. } => Some("on one of your machines at a time"),
        RunsOn::Every => Some("on each of your machines"),
    }
}

/// What a schedule's panel shows of its ask, answered with no or not at all (`Item::asks`).
pub(super) fn shown(s: &Schedule, board: &Board) -> Option<api::ScheduleAsk> {
    s.command_ask.as_ref().map(|_| card(s, board))
}

fn card(s: &Schedule, board: &Board) -> api::ScheduleAsk {
    let home = crate::util::home();
    let cwd = shell::shell_cwd(s, board, &home).map_or_else(|_| folder(s), |dir| tilde(&dir));
    let does = match s.run.to {
        To::Command => None,
        _ => Some(super::does_words(s, board)),
    };
    api::ScheduleAsk { id: s.id.clone(), name: s.name.trim().to_string(), when: when(s), does, cwd, machines: machines(s).map(Into::into), commands: commands(s).into_iter().map(|(what, c)| api::ScheduleCommand { says: what.says().into(), command: c.to_string() }).collect() }
}

/// When a schedule runs, for its card, which has a watch's command under it.
fn when(s: &Schedule) -> String {
    let when = match &s.when {
        When::Watch { every, mode, .. } => format!("Looks every {} for {}", every.trim(), if *mode == WatchMode::Value { "a change" } else { "something new" }),
        when => when_words(when),
    };
    let once_at = matches!(&s.when, When::Time { .. }) && when.starts_with("Once");
    if s.once && !once_at { format!("{when}, until its first run") } else { when }
}

/// What tells you of a schedule that waits for you where no session shows its card: the one that
/// asked is done, and it wakes no bot that's there. Not one your machines share, which the machine
/// it was made on may be asking about.
pub fn notices(items: &[Item]) -> Vec<Notice> {
    items
        .iter()
        .filter(|i| i.asks_on.is_none() && !i.schedule.runs_on.shared() && i.schedule.command_ask.as_ref().is_some_and(|a| a.denied_at.is_none()))
        .map(|i| Notice {
            key: format!("asks:{}", i.schedule.id),
            title: "A schedule waits for you".into(),
            text: format!("“{}” doesn't run until you allow {}, which an agent added. Allow or deny it in Schedules.", i.schedule.name.trim(), its_commands(&i.schedule)),
            ..Default::default()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{lane, session};
    use crate::model::Status;
    use crate::schedules::{load_in, save_in, Run, Track};
    use rule::tests::Fake;

    const AGENT: &str = "claude:claude:a1";

    fn dir(name: &str) -> std::path::PathBuf {
        crate::store::test_dir(&format!("schedule-asks-{name}"))
    }

    fn save(dir: &Path, s: Schedule, by: Option<&str>, now: i64) -> Result<Schedule> {
        save_in(dir, s, by, None, &crate::config::Config::default(), now, &Fake::utc())
    }

    fn every() -> When {
        When::Time { rule: "every 2h".into() }
    }

    fn command(text: &str) -> Schedule {
        Schedule { name: "Tidy".into(), when: every(), run: Run { to: To::Command, command: text.into(), ..Run::default() }, ..Schedule::default() }
    }

    fn watch(text: &str) -> Schedule {
        Schedule { name: "Deploys".into(), when: When::Watch { command: text.into(), every: "5m".into(), mode: WatchMode::Lines }, run: Run { prompt: "Look".into(), ..Run::default() }, ..Schedule::default() }
    }

    fn check(text: &str) -> Schedule {
        Schedule { name: "Checks".into(), when: every(), only_if: text.into(), run: Run { prompt: "Look".into(), ..Run::default() }, ..Schedule::default() }
    }

    #[test]
    fn a_shell_command_an_agent_gives_a_schedule_waits_for_you_and_yours_doesnt() {
        let d = dir("who");
        for (i, s) in [command("sh tidy.sh"), watch("./deploys"), check("test -f ready && echo yes")].into_iter().enumerate() {
            let theirs = save(&d, Schedule { name: format!("Theirs {i}"), ..s.clone() }, Some(AGENT), 50).unwrap();
            let ask = theirs.command_ask.clone().expect("it asks");
            assert!(is_id(&ask.id) && ask.session == AGENT && ask.at == 50 && ask.denied_at.is_none(), "{ask:?}");
            assert!(held(&theirs).is_some() && saved_words(&theirs, true).unwrap().contains("doesn't run yet"));
            let yours = save(&d, Schedule { name: format!("Yours {i}"), ..s }, None, 50).unwrap();
            assert!(yours.command_ask.is_none() && held(&yours).is_none() && saved_words(&yours, false).is_none());
        }
        // One with no shell command has nothing to ask.
        let plain = save(&d, Schedule { only_if: "  ".into(), ..check("") }, Some(AGENT), 50).unwrap();
        assert!(plain.command_ask.is_none());
        // One that can't be read whole on a card isn't saved.
        assert!(save(&d, Schedule { name: "Hidden".into(), ..command("echo hi\u{202e}") }, Some(AGENT), 50).is_err());
    }

    #[test]
    fn what_you_allowed_is_the_commands_so_only_others_ask_again() {
        let d = dir("edits");
        let first = save(&d, command("sh tidy.sh"), Some(AGENT), 50).unwrap();
        let id = first.command_ask.clone().unwrap().id;
        let allowed = answer_in(&d, &id, true, 60).unwrap();
        assert!(allowed.command_ask.is_none() && allowed.updated_at == 60);
        assert!(answer_in(&d, &id, true, 61).is_err(), "answered once");

        // Another name, time or prompt leaves it allowed, as does saving it as it is.
        let renamed = save(&d, Schedule { name: "Tidy up".into(), when: When::Time { rule: "daily 9:00".into() }, ..allowed.clone() }, Some(AGENT), 70).unwrap();
        assert!(renamed.command_ask.is_none());
        // So does its folder written another way, but another folder asks, where the same words can
        // be another script.
        let home = save(&d, Schedule { run: Run { folder: "~".into(), ..renamed.run.clone() }, ..renamed.clone() }, Some(AGENT), 71).unwrap();
        assert!(home.command_ask.is_none());
        let in_folder = |s: &Schedule, folder: &str| Schedule { run: Run { folder: folder.into(), ..s.run.clone() }, ..s.clone() };
        let moved = save(&d, in_folder(&home, "/tmp/elsewhere"), Some(AGENT), 72).unwrap();
        answer_in(&d, &moved.command_ask.clone().unwrap().id, true, 73).unwrap();
        // Yours moves it without asking, and one with no shell command has nothing to ask wherever it goes.
        let renamed = save(&d, in_folder(&moved, ""), None, 74).unwrap();
        assert!(renamed.command_ask.is_none());
        let plain = save(&d, Schedule { name: "Plain".into(), ..check("") }, Some(AGENT), 75).unwrap();
        assert!(save(&d, in_folder(&plain, "/tmp/elsewhere"), Some(AGENT), 76).unwrap().command_ask.is_none());
        // On your other machines too is somewhere else, and its card says so; from one of them to
        // each isn't, nor is back to this one.
        let on = |s: &Schedule, runs_on: RunsOn| Schedule { runs_on, ..s.clone() };
        let shared = save(&d, on(&renamed, RunsOn::One { prefer: String::new() }), Some(AGENT), 77).unwrap();
        assert!(shared.command_ask.is_some());
        assert_eq!(card(&shared, &Board::default()).machines.as_deref(), Some("on one of your machines at a time"));
        let allowed = answer_in(&d, &shared.command_ask.unwrap().id, true, 78).unwrap();
        let every = save(&d, on(&allowed, RunsOn::Every), Some(AGENT), 79).unwrap();
        assert!(every.command_ask.is_none() && label(&every, "~").ends_with(", in ~ on each of your machines"));
        let renamed = save(&d, on(&every, RunsOn::This), Some(AGENT), 79).unwrap();
        assert!(renamed.command_ask.is_none() && card(&renamed, &Board::default()).machines.is_none());
        assert!(save(&d, on(&renamed, RunsOn::Every), None, 79).unwrap().command_ask.is_none(), "yours");
        let renamed = save(&d, renamed, None, 79).unwrap();
        // Another command asks, and one more beside the one you allowed.
        let other = save(&d, Schedule { run: Run { command: "sh tidy.sh --all".into(), ..renamed.run.clone() }, ..renamed.clone() }, Some(AGENT), 80).unwrap();
        let asked = other.command_ask.clone().unwrap();
        assert_ne!(asked.id, id);
        answer_in(&d, &asked.id, true, 81).unwrap();
        let more = save(&d, Schedule { only_if: "git status".into(), command_ask: None, ..other.clone() }, Some(AGENT), 90).unwrap();
        assert!(more.command_ask.is_some());
        // Yours asks nothing, in place of the agent's.
        let yours = save(&d, Schedule { only_if: String::new(), run: Run { command: "sh mine.sh".into(), ..more.run.clone() }, ..more }, None, 100).unwrap();
        assert!(yours.command_ask.is_none());
    }

    /// The mark is worked out from what was saved and who saves it: a save that leaves it out, or
    /// says it was allowed, doesn't allow it, yours included while the agent's command is there.
    #[test]
    fn a_save_says_nothing_of_what_you_allowed() {
        let d = dir("mark");
        let waits = save(&d, command("sh tidy.sh"), Some(AGENT), 50).unwrap();
        let ask = waits.command_ask.clone().unwrap();
        for by in [Some(AGENT), None] {
            let again = save(&d, Schedule { name: "Another".into(), command_ask: None, ..waits.clone() }, by, 60).unwrap();
            assert_eq!(again.command_ask.as_ref(), Some(&ask), "{by:?}");
        }
        // Nor does one sent with a mark ask where nothing has to.
        let sent = save(&d, Schedule { name: "Mine".into(), command_ask: Some(ask.clone()), ..command("sh mine.sh") }, None, 60).unwrap();
        assert!(sent.command_ask.is_none());
        // Moved to another folder while it waits, it's asked about there: the old card allows nothing.
        let moved = save(&d, Schedule { run: Run { folder: "/tmp/elsewhere".into(), ..waits.run.clone() }, ..waits.clone() }, Some(AGENT), 70).unwrap();
        assert_ne!(moved.command_ask.as_ref().unwrap().id, ask.id);
        assert!(answer_in(&d, &ask.id, true, 71).is_err());
    }

    #[test]
    fn a_no_keeps_it_off_until_you_allow_it() {
        let d = dir("no");
        let waits = save(&d, command("sh tidy.sh"), Some(AGENT), 50).unwrap();
        let id = waits.command_ask.clone().unwrap().id;
        let no = answer_in(&d, &id, false, 60).unwrap();
        assert_eq!(no.command_ask.as_ref().unwrap().denied_at, Some(60));
        assert!(held(&no).unwrap().contains("didn't allow") && saved_words(&no, true).unwrap().contains("Don't ask again"));
        // Renamed by its agent, it stays off and asks nothing; another command asks.
        let renamed = save(&d, Schedule { name: "Tidy again".into(), ..no.clone() }, Some(AGENT), 70).unwrap();
        assert_eq!(renamed.command_ask, no.command_ask);
        // Another folder is another ask, which you can turn down too.
        let there = save(&d, Schedule { run: Run { folder: "/tmp/elsewhere".into(), ..renamed.run.clone() }, ..renamed }, Some(AGENT), 71).unwrap();
        assert!(there.command_ask.as_ref().is_some_and(|a| a.id != id && a.denied_at.is_none()));
        let id = there.command_ask.unwrap().id;
        answer_in(&d, &id, false, 72).unwrap();
        // You can change your mind: its times go on from then.
        let yes = answer_in(&d, &id, true, 80).unwrap();
        assert_eq!((yes.command_ask, yes.resumed_at), (None, Some(80)));
    }

    #[test]
    fn schedules_from_before_run_without_asking() {
        let d = dir("before");
        std::fs::write(d.join("schedules.json"), r#"{ "schedules": [{ "id": "s-1", "name": "Old", "createdBy": "claude:claude:a1", "when": { "kind": "watch", "command": "./deploys", "every": "5m" }, "onlyIf": "test -f x", "run": { "to": "command", "command": "sh old.sh" } }] }"#).unwrap();
        let old = load_in(&d).unwrap().schedules[0].clone();
        assert!(old.command_ask.is_none() && held(&old).is_none());
        // Its agent can rename it, and it still doesn't ask.
        assert!(save(&d, Schedule { name: "Old one".into(), ..old }, Some(AGENT), 50).unwrap().command_ask.is_none());
    }

    #[test]
    fn a_one_time_check_runs_late_unless_its_too_late() {
        let z = Fake::utc();
        let at = rule::tests::ms(&z, 2026, 10, 21, 9, 0);
        let once = Schedule { created_at: at - 3_600_000, when: When::Time { rule: "once 2026-10-21 9:00".into() }, ..command("sh tidy.sh") };
        assert!(!too_late(&once, at - 60_000, &z), "still to come");
        assert!(!too_late(&once, at + 3_600_000, &z), "run late");
        assert!(too_late(&Schedule { catch_up: CatchUp::Skip, ..once.clone() }, at + 3_600_000, &z));
        assert!(too_late(&once, at + runner::CATCH_UP_MS + 1, &z));
        assert!(!too_late(&command("sh tidy.sh"), at, &z), "it has another time");
        assert!(told(&once, true, false).is_none() && told(&once, true, true).unwrap().contains("its time passed") && told(&once, false, false).unwrap().contains("didn't allow"));
    }

    fn waiting(id: &str, at: i64, s: Schedule) -> Schedule {
        Schedule { id: id.into(), command_ask: Some(CommandAsk { id: format!("{PREFIX}{id}"), session: AGENT.into(), at, denied_at: None }), ..s }
    }

    /// One card for a schedule, with every command it runs, whole.
    #[test]
    fn a_schedule_with_two_commands_is_one_card_showing_both() {
        let two = waiting("s-1", 1, Schedule { only_if: "test -f ready\necho yes".into(), once: true, run: Run { to: To::Bot, bot: "b-1".into(), ..Run::default() }, ..watch("gh pr checks 812") });
        let p = pending(&two, &Board::default());
        let card = p.schedule.unwrap();
        assert_eq!(card.commands.iter().map(|c| (c.says.as_str(), c.command.as_str())).collect::<Vec<_>>(), [("Watch", "gh pr checks 812"), ("Check before each run", "test -f ready\necho yes")]);
        assert_eq!(card.when, "Looks every 5m for something new, until its first run");
        assert_eq!(p.input.unwrap(), "Watch:\ngh pr checks 812\n\nCheck before each run:\ntest -f ready\necho yes");
        assert!(p.label.starts_with("Run on a schedule · `gh pr checks 812` and 1 more · ") && p.label.ends_with(", in ~"), "{}", p.label);
        // One with a command alone is the command.
        let p = pending(&waiting("s-2", 1, command("sh tidy.sh")), &Board::default());
        assert_eq!((p.input.as_deref(), p.schedule.unwrap().does), (Some("sh tidy.sh"), None));
    }

    #[test]
    fn the_ask_shows_on_its_session_once_its_turn_ends_and_holds_nothing_back() {
        let file = File { schedules: vec![waiting("s-2", 20, command("sh later.sh")), waiting("s-1", 10, command("sh tidy.sh"))], ..File::default() };
        let laid = |s: Session, runs: &Runs| {
            let mut all = vec![s];
            overlay(&mut all, &file, runs);
            all.remove(0)
        };
        let of = |key: &str, status: Status| Session { status, live: true, ..session(key) };
        let working = laid(of(AGENT, Status::Working), &Runs::default());
        assert_eq!(working.status, Status::Working, "its turn goes on");
        let asks = laid(of(AGENT, Status::Idle), &Runs::default());
        assert!(asks.status == Status::Needs && asks.excerpt.as_deref().unwrap().contains("`sh tidy.sh`"), "the oldest: {:?}", asks.excerpt);
        // What's sent to it goes in, as do a bot's other wakes: it waits at no prompt.
        assert!(crate::board::only_schedule_asks(&asks) && !crate::send::waits_on_you(&asks) && !crate::automate::in_turn(&asks));
        let board = Board { lanes: vec![lane("/r", vec![asks])], ..Board::default() };
        assert!(!crate::schedules::holds_runs(&board, AGENT, |_| false));
        let call = Session { excerpt: Some("Bash · `make`".into()), ..of("claude:claude:b", Status::Needs) };
        assert!(!crate::board::only_schedule_asks(&call) && crate::send::waits_on_you(&call) && crate::automate::in_turn(&call));
        // Another's session shows nothing of it.
        assert_eq!(laid(of("claude:claude:other", Status::Idle), &Runs::default()).status, Status::Idle);
    }

    /// A bot's ask follows it to the session that took over, and its schedule's ask is its bot's
    /// where the session that asked is gone. With none left to show it, a notice says so.
    #[test]
    fn a_bots_ask_shows_on_the_session_it_has_now() {
        let wake = waiting("s-1", 10, Schedule { run: Run { to: To::Bot, bot: "b-1".into(), ..Run::default() }, ..watch("./deploys") });
        let now = "claude:claude:a2";
        let runs = Runs { of: [("b-1".to_string(), Track { thread: Some(now.into()), was: vec![crate::schedules::PastSession { key: AGENT.into(), ..Default::default() }], ..Track::default() })].into(), ..Runs::default() };
        let of = |key: &str| Board { lanes: vec![lane("/r", vec![session(key)])], ..Board::default() };
        let item = |s: &Schedule, runs: &Runs, board: &Board| crate::schedules::items(&File { schedules: vec![s.clone()], ..File::default() }, runs, board, &crate::config::Config::default(), 20, &Fake::utc()).remove(0);
        assert_eq!(item(&wake, &runs, &of(now)).asks_on.as_deref(), Some(now));
        let bare = Runs { of: [("b-1".to_string(), Track { thread: Some(now.into()), ..Track::default() })].into(), ..Runs::default() };
        assert_eq!(item(&wake, &bare, &of(now)).asks_on.as_deref(), Some(now), "the session that asked is gone");
        let lost = item(&wake, &Runs::default(), &of(now));
        assert_eq!(lost.asks_on, None);
        assert!(lost.asks.is_some() && lost.next_at.is_none() && lost.problem.is_none());
        assert_eq!(notices(std::slice::from_ref(&lost)).len(), 1);
        assert!(notices(&[item(&wake, &runs, &of(now))]).is_empty());
        let mut no = lost;
        no.schedule.command_ask.as_mut().unwrap().denied_at = Some(20);
        assert!(notices(&[no]).is_empty(), "you've answered it");
    }

    /// The whole way, in a home of its own: what a request comes to by who makes it, and who may
    /// answer.
    #[test]
    fn only_you_allow_what_an_agent_asked_for() {
        use crate::actions::local;
        use crate::calls::{Caller, Ctx};
        let call = |c: &Ctx, name: &str, args: Value| crate::calls::call(c, name, args).unwrap();
        let Some(own) = std::env::var_os("CODEALONG_TEST_HOME") else {
            let home = std::env::temp_dir().join(format!("codealong-schedule-asks-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&home);
            std::fs::create_dir_all(&home).unwrap();
            let run = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["schedules::asks::tests::only_you_allow_what_an_agent_asked_for", "--exact", "--nocapture"])
                .env("HOME", &home)
                .env("USERPROFILE", &home)
                .env("CODEALONG_TEST_HOME", &home)
                .output()
                .unwrap();
            let ran = home.join("ran").exists();
            std::fs::remove_dir_all(&home).unwrap();
            assert!(run.status.success() && ran, "{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
            return;
        };
        assert_eq!(crate::util::home(), std::path::PathBuf::from(own), "never the real home folder");
        crate::config::write(&crate::config::Config::default()).unwrap();
        let agent = Session { live: true, pid: Some(std::process::id()), ..session(AGENT) };
        let ctx = |sessions: Vec<Session>, caller: Caller| Ctx { engine: Handle::over(Board { lanes: vec![lane("/r", sessions)], ..Board::default() }), peers: crate::peers::Peers::for_tests(), reviews: Default::default(), caller };
        let asks = |c: &Ctx, s: &Schedule| -> Result<Schedule, String> { call(c, "schedule_op", serde_json::json!({ "op": { "op": "save", "schedule": s } })).map(|v| serde_json::from_value(v).unwrap()) };

        // By the process that asks: an agent's session, or you, in your own terminal.
        let theirs = ctx(vec![agent.clone()], Caller::Pid(std::process::id()));
        let waits = asks(&theirs, &command("sh tidy.sh")).unwrap();
        let id = waits.command_ask.clone().expect("an agent's asks").id;
        let you = ctx(Vec::new(), Caller::Pid(std::process::id()));
        assert!(asks(&you, &Schedule { name: "Yours".into(), ..command("sh yours.sh") }).unwrap().command_ask.is_none());
        assert!(asks(&ctx(Vec::new(), Caller::Unverified), &Schedule { name: "Nobody's".into(), ..command("sh it.sh") }).is_err());
        // Nothing runs it meanwhile, nor does anything but a window answer it in its panel.
        let run = serde_json::json!({ "op": { "op": "run", "id": waits.id } });
        assert!(call(&you, "schedule_op", run.clone()).unwrap_err().contains("waits for its user"));
        let allow = serde_json::json!({ "op": { "op": "answer", "ask": id, "allow": true } });
        for c in [&theirs, &you] {
            assert!(call(c, "schedule_op", allow.clone()).is_err());
        }

        // Its card, on the session that asked.
        let shown = || {
            let (file, runs) = (super::super::load().unwrap(), super::super::load_runs().unwrap());
            let mut board = Board { lanes: vec![lane("/r", vec![Session { live: false, pid: None, ..session(AGENT) }])], ..Board::default() };
            board.schedules = super::super::items(&file, &runs, &board, &crate::config::Config::default(), now_ms(), &rule::Local);
            Handle::over(board)
        };
        let answered = |from: &From, id: &str, answer: &str| local(&shown(), from, api::SESSION_ANSWER, AGENT, &serde_json::json!({ "id": id, "answer": answer }));
        assert_eq!(pending_for(&shown().board(), AGENT).unwrap().id, id);
        assert!(answered(&From::Command(Some(AGENT.into())), &id, "allow").is_err());
        assert!(answered(&From::Here, &id, "always").is_err());
        assert!(super::super::load().unwrap().schedules.iter().any(|s| s.id == waits.id && s.command_ask.is_some()));
        answered(&From::Here, &id, "allow").unwrap();
        assert!(pending_for(&shown().board(), AGENT).is_none());
        call(&you, "schedule_op", run).expect("it runs once allowed");

        // Another command is another ask, which you can turn down from your phone.
        let other = asks(&theirs, &Schedule { run: Run { command: "sh tidy.sh --all".into(), ..waits.run.clone() }, ..waits }).unwrap();
        let second = other.command_ask.unwrap().id;
        assert_ne!(second, id);
        assert!(answered(&From::Here, &id, "allow").is_err(), "the card it replaced");
        answered(&From::Phone, &second, "deny").unwrap();
        assert!(super::super::load().unwrap().schedules.iter().any(|s| s.command_ask.as_ref().is_some_and(|a| a.denied_at.is_some())));
        // And allow in its panel after all, in a window.
        let window = ctx(Vec::new(), Caller::User);
        call(&window, "schedule_op", serde_json::json!({ "op": { "op": "answer", "ask": second, "allow": true } })).unwrap();
        assert!(super::super::load().unwrap().schedules.iter().all(|s| s.command_ask.is_none()));
        std::fs::write(crate::util::home().join("ran"), "").unwrap();
    }
}
