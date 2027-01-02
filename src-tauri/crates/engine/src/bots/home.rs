//! An explicit change of home. The sending scheduler stops claiming this bot and its wakes,
//! waits for in-flight work, then records an immutable snapshot before contacting the receiver.
//! Only a durable acknowledgement releases the old home. Lost replies repeat the same ticket.
//! The receiver records a partial install before touching live files and a receipt before running.
//! Neither end holds the journal lock across a network call.
pub(crate) use super::transfer::relative;
use super::{transfer::{self, Bundle, Offer}, Item, Op};
use crate::{actions, config::{self, Config}, engine::Handle, model::Board, peerfeed::split_remote, peers::Peers, schedules::{self, Schedule}, store, util};
use anyhow::{anyhow, bail, ensure, Result};
use codealong_peer::api;
use serde::{Deserialize, Serialize};
use std::{io::{ErrorKind, Read}, path::PathBuf, sync::{Arc, Mutex}, time::SystemTime};
use std::{collections::{BTreeMap, BTreeSet, HashSet}, path::Path, sync::atomic::{AtomicBool, Ordering}};

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "BotHomeChoice"))]
pub struct Choice {
    pub bot: String,
    pub device: String,
    pub account: Option<String>,
    pub folder: Option<String>,
    pub commit: bool,
    #[serde(default)]
    pub reviewed: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "BotHomePlan"))]
pub struct Plan {
    pub name: String,
    pub count: usize,
    pub current: Option<String>,
    pub account: String,
    pub folder: String,
    pub picked: String,
    pub accounts: Vec<String>,
    pub folders: Vec<(String, String)>,
    pub warnings: Vec<String>,
    pub problem: Option<String>,
    pub pending: bool,
    #[serde(default)]
    pub review: String,
    /// The files that move with it from its own folder and its wake schedules' folders, its notes
    /// among them (`transfer::Survey`): how many, how much, and both in a few words. The home
    /// machine says them (`survey`), not the destination.
    #[serde(default)]
    pub files: usize,
    #[serde(default)]
    pub bytes: u64,
    #[serde(default)]
    pub carried: String,
    #[cfg_attr(feature = "ts-bindings", ts(skip))]
    #[serde(default)]
    pub(super) checkout: Option<schedules::Checkout>,
    #[cfg_attr(feature = "ts-bindings", ts(skip))]
    #[serde(default)]
    pub(super) wake_folders: BTreeMap<String, String>,
}

/// A bot's notes as its home has them, for a linked window to read.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "BotNotes"))]
pub struct Notes {
    /// The first `NOTES_MAX` bytes of longer ones, `clipped`.
    pub text: String,
    pub clipped: bool,
    /// When they were last written; none when there are none yet.
    pub at: Option<i64>,
}

/// The most of a bot's notes a linked window is sent: as much of a file as one is shown at home
/// (the app's sentfiles.rs `TEXT_MAX`).
const NOTES_MAX: u64 = 2 << 20;

#[derive(Serialize, Deserialize)]
pub(crate) struct Request {
    device: String,
    action: Action,
}

#[derive(Serialize, Deserialize)]
enum Action {
    Check(Offer, Choice),
    Accept { ticket: String, bundle: Box<Bundle> },
    Cancel { ticket: String },
    Schedules { bot: String, save: Option<Schedule> },
    /// The bot's settings as its home has them, after a guarded edit (`edit_bot`) when `save`
    /// has one. Only a machine that says `proto::BOT_SETTINGS` is asked (actions.rs). `takes` is
    /// carried separately so an older window that doesn't know `Bot::takes` leaves the home's
    /// value intact instead of blanking it, and `heard` for the same reason.
    Settings {
        bot: String,
        save: Option<super::Bot>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        takes: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        heard: Option<super::Heard>,
    },
    /// The bot's notes, to read (`Notes`). Asked only of a machine that says `proto::BOT_NOTES`.
    Notes { bot: String },
    /// Archives the bot, which only its home restores: no other machine is told of an archived one.
    /// Asked, as `Remove` is, only of a machine that says `proto::BOT_PUT_AWAY`.
    Archive { bot: String },
    /// Deletes the bot with the schedules that wake it, `shown` as they were asked about.
    Remove { bot: String, shown: Vec<String> },
}

/// What another machine must say it knows to be asked `params`, a `Request`: a read or an edit of
/// a bot's settings came after moves and wake schedules (actions.rs `Request::knows`).
pub(crate) fn knows(params: &serde_json::Value) -> (&'static str, &'static str) {
    if let Some(settings) = params["action"].get("Settings") {
        // The later of the two first: a machine that knows it knows what a bot takes.
        if settings["heard"].as_str().is_some_and(|h| h != "normal") {
            return (codealong_peer::proto::HEARD, "to make this bot Quiet or Loud from here.");
        }
        if settings["takes"].as_str().is_some_and(|t| !t.trim().is_empty()) {
            return (codealong_peer::proto::BOT_TAKES, "to save what this bot takes in the quick panel.");
        }
        return (codealong_peer::proto::BOT_SETTINGS, "to change this bot from here.");
    }
    if params["action"].get("Notes").is_some() {
        return (codealong_peer::proto::BOT_NOTES, "to read its bots' notes from here.");
    }
    if ["Archive", "Remove"].iter().any(|a| params["action"].get(a).is_some()) {
        return (codealong_peer::proto::BOT_PUT_AWAY, "to archive or delete its bots from here.");
    }
    (codealong_peer::proto::BOT_HOME, "to move bots or edit their schedules.")
}

#[derive(Serialize, Deserialize)]
enum Receipt { Installed, Installing, Refused(String) }

fn ask<T: serde::de::DeserializeOwned>(peers: &Peers, device: &str, action: Action) -> Result<T> {
    let request = Request { device: String::new(), action };
    actions::ask_device(peers, api::BOT_HOME, device, request).and_then(actions::typed).map_err(anyhow::Error::msg)
}

pub(crate) fn answer(engine: &Handle, request: Request) -> Result<serde_json::Value> {
    let dir = config::support_dir();
    let cfg = config::current()?;
    let board = engine.board();
    ensure!(!request.device.is_empty(), "Missing source machine.");
    match request.action {
        Action::Check(offer, choice) => Ok(serde_json::to_value(offer.plan(&dir, &board, &cfg, &choice))?),
        Action::Accept { ticket, bundle } => {
            let reply = accept(&dir, &board, &cfg, &request.device, &ticket, &bundle, |id, face| engine.bot_face(id, face))?;
            Ok(serde_json::to_value(reply)?)
        }
        Action::Cancel { ticket } => Ok(serde_json::to_value(refuse(&dir, &request.device, &ticket)?)?),
        Action::Schedules { bot, save } => {
            let item = board.bots.iter().find(|b| b.bot.id == bot).ok_or_else(|| anyhow!("The bot is no longer here."))?;
            let _guard = lock(&dir)?;
            transfer::visible(&dir, item, &cfg)?;
            let mut wakes = transfer::wakes(&dir, &bot)?;
            if let Some(edit) = save {
                let updated = edit_wake(&mut wakes, edit)?;
                allowed(&read(&dir)?, &updated.id)?;
                schedules::apply_locked(schedules::Op::Save { schedule: updated }, None, Some(&board), &cfg, util::now_ms(), &schedules::rule::Local)?;
                wakes = transfer::wakes(&dir, &bot)?;
            }
            Ok(serde_json::to_value(wakes)?)
        }
        Action::Settings { bot, save, takes, heard } => Ok(serde_json::to_value(settings(&dir, &board, &cfg, &bot, save, Kept { takes, heard }, util::now_ms())?)?),
        Action::Notes { bot } => Ok(serde_json::to_value(notes(&dir, &board, &cfg, &bot)?)?),
        Action::Archive { bot } => put_away(&dir, &board, &cfg, &bot, None, util::now_ms()).map(|_| serde_json::Value::Null),
        Action::Remove { bot, shown } => put_away(&dir, &board, &cfg, &bot, Some(shown), util::now_ms()).map(|_| serde_json::Value::Null),
    }
}

/// Archives a bot for a linked window, or deletes it with the schedules it was shown (`remove`), as
/// a window here would, so the same checks run: not while it's moving, and not with a schedule that
/// has begun to wake it since it was asked about.
fn put_away(dir: &Path, board: &Board, cfg: &Config, bot: &str, remove: Option<Vec<String>>, now: i64) -> Result<super::OpResult> {
    let item = board.bots.iter().find(|b| b.bot.id == bot).ok_or_else(|| anyhow!("The bot is no longer here."))?;
    transfer::visible(dir, item, cfg)?;
    if remove.is_some() {
        // The list it was asked about has only the wakes this version reads (`transfer::wakes`).
        if let Some(u) = schedules::load_in(dir)?.unread.iter().find(|u| u.bot.as_deref() == Some(bot)) {
            bail!("{}, which wakes it, can't be read by this version of Codealong, so you couldn't be asked about it from here: delete the bot on its own machine.", u.called());
        }
    }
    let op = match remove {
        Some(shown) => Op::Remove { id: bot.into(), with_schedules: true, shown: Some(shown) },
        None => Op::Archive { id: bot.into(), archived: true },
    };
    super::apply_op_in(dir, op, None, Some(board), cfg, now)
}

/// What an op that archives or deletes a linked bot asks, and of which machine; none for any other
/// op, or a bot here.
fn put_away_of(op: &Op) -> Option<Result<(&str, Action)>> {
    let (Op::Archive { id, .. } | Op::Remove { id, .. }) = op else { return None };
    let (device, own) = split_remote(id)?;
    Some(match op {
        Op::Remove { shown, .. } => Ok((device, Action::Remove { bot: own.into(), shown: shown.clone().unwrap_or_default() })),
        Op::Archive { archived: false, .. } => Err(anyhow!("Restore it in Codealong on its own machine.")),
        _ => Ok((device, Action::Archive { bot: own.into() })),
    })
}

/// Archives or deletes a linked bot at its home, for an op that names one there (none for any
/// other), once `may` says the caller may: nothing is sent before.
pub(crate) fn remote_put_away(peers: &Peers, op: &Op, may: impl FnOnce() -> std::result::Result<(), String>) -> Option<Result<super::OpResult>> {
    let asked = put_away_of(op)?;
    let (Op::Archive { id, .. } | Op::Remove { id, .. }) = op else { return None };
    Some(may().map_err(anyhow::Error::msg).and(asked).and_then(|(device, action)| {
        ask::<serde_json::Value>(peers, device, action)?;
        Ok(super::OpResult::Removed { removed: id.clone() })
    }))
}

/// What an edit says that an older window doesn't know of, none of which it then leaves as the home
/// has it.
#[derive(Default)]
struct Kept {
    takes: Option<String>,
    heard: Option<super::Heard>,
}

/// A bot's settings for a linked window (`Action::Settings`), after its edit when there's one:
/// made under the journal's lock, so a move can't take the bot meanwhile, and saved as a local
/// edit is, so the home's own checks run.
fn settings(dir: &Path, board: &Board, cfg: &Config, bot: &str, save: Option<super::Bot>, said: Kept, now: i64) -> Result<super::Bot> {
    let gone = || anyhow!("The bot is no longer here.");
    let item = board.bots.iter().find(|b| b.bot.id == bot).ok_or_else(gone)?;
    transfer::visible(dir, item, cfg)?;
    let Some(edit) = save else { return super::load_in(dir)?.bots.into_iter().find(|b| b.id == bot).ok_or_else(gone) };
    let _guard = lock(dir)?;
    allowed(&read(dir)?, bot)?;
    let file = super::load_in(dir)?;
    let updated = edit_bot(file.bots.iter().find(|b| b.id == bot).ok_or_else(gone)?, edit, said, board)?;
    match super::apply_locked(dir, Op::Save { bot: updated }, None, Some(board), cfg, now)? {
        super::OpResult::Bot(saved) => Ok(saved),
        _ => bail!("Couldn't save the bot."),
    }
}

/// A bot's notes for a linked window (`Action::Notes`), kept here as the rest of its data is once
/// it has worked inside a boundary. A link in their place isn't followed, as a move doesn't.
fn notes(dir: &Path, board: &Board, cfg: &Config, bot: &str) -> Result<Notes> {
    let item = board.bots.iter().find(|b| b.bot.id == bot).ok_or_else(|| anyhow!("The bot is no longer here."))?;
    transfer::visible(dir, item, cfg)?;
    let path = super::folder_in(dir, bot).join("notes.md");
    let meta = match std::fs::symlink_metadata(&path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Notes::default()),
        meta => meta?,
    };
    ensure!(meta.is_file(), "Its notes aren't a file in its own folder: read them on its home machine.");
    let at = meta.modified().ok().and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok()).map(|d| d.as_millis() as i64);
    let mut bytes = Vec::new();
    crate::os::files::open_no_follow(&path)?.take(NOTES_MAX + 1).read_to_end(&mut bytes)?;
    let clipped = bytes.len() as u64 > NOTES_MAX;
    bytes.truncate(NOTES_MAX as usize);
    let mut text = String::from_utf8_lossy(&bytes).into_owned();
    if clipped {
        // The cut may have gone through a character.
        text.truncate(text.trim_end_matches(char::REPLACEMENT_CHARACTER).len());
    }
    Ok(Notes { text, clipped, at })
}

/// A linked bot's notes, from its home machine.
pub(crate) fn remote_notes(peers: &Peers, bot: &str) -> Result<Notes> {
    let (device, id) = split_remote(bot).ok_or_else(|| anyhow!("Select a linked bot."))?;
    ask(peers, device, Action::Notes { bot: id.into() })
}

// A linked window may change how a bot works: its name and emoji, standing prompt, agent, where
// it starts and runs, how long a session goes on, how much you hear of it, whether it's paused, what it may do
// and where its helpers run. Who it is stays as the home has it (its id, the slug commands name
// it by, who made it and when, its drawn picture), and it starts only in a folder this machine
// has. Whether it asks before it changes anything, whether it drafts your replies to teammates'
// agents, and what you add to a shared bot (`own`), are the home's as well: an older window, which
// knows of none of them, would send them back turned off and empty. The home's own save (`save_in`) then checks the rest, as it does a local edit.
fn edit_bot(current: &super::Bot, edit: super::Bot, said: Kept, board: &Board) -> Result<super::Bot> {
    ensure!(edit.updated_at == current.updated_at, "This bot changed. Reopen it before editing.");
    let here = |folder: &str| board.lanes.iter().any(|l| l.device.is_none() && !l.starts_chats && l.path == folder);
    ensure!(edit.folder.is_empty() || edit.folder == current.folder || here(&edit.folder), "Pick a worktree or checkout on the bot’s home machine.");
    Ok(super::Bot {
        name: edit.name,
        emoji: edit.emoji,
        prompt: edit.prompt,
        takes: said.takes.unwrap_or_else(|| current.takes.clone()),
        folder: edit.folder,
        account: edit.account,
        model: edit.model,
        effort: edit.effort,
        place: edit.place,
        fresh_after: edit.fresh_after,
        helper_device: edit.helper_device,
        heard: said.heard.unwrap_or(current.heard),
        paused: edit.paused,
        may: edit.may,
        team: edit.team,
        ..current.clone()
    })
}

/// A linked bot's settings from its home machine, after applying an optional edit there.
pub(crate) fn remote_settings(peers: &Peers, bot: &str, save: Option<super::Bot>) -> Result<super::Bot> {
    let (device, id) = split_remote(bot).ok_or_else(|| anyhow!("Select a linked bot."))?;
    let (takes, heard) = (save.as_ref().map(|b| b.takes.clone()), save.as_ref().map(|b| b.heard));
    let mut got: super::Bot = ask(peers, device, Action::Settings { bot: id.into(), save, takes, heard })?;
    // Named here as the windows name it, by its home machine.
    got.id = bot.into();
    Ok(got)
}

// A linked window can edit the timing, prompt and limits of an existing wake. Never let a
// client choose a different target, introduce a shell command or rewrite author and history.
fn edit_wake(wakes: &mut [Schedule], edit: Schedule) -> Result<Schedule> {
    let s = wakes.iter_mut().find(|s| s.id == edit.id).ok_or_else(|| anyhow!("This schedule no longer wakes the bot."))?;
    ensure!(edit.updated_at == s.updated_at, "This schedule changed. Reopen it before editing.");
    ensure!(edit.run.to == schedules::To::Bot && edit.run.bot == s.run.bot && !edit.runs_on.shared(), "Keep this schedule on its bot.");
    ensure!(edit.only_if == s.only_if && edit.run.folder == s.run.folder, "Change shell checks and their folders on the home machine.");
    if let schedules::When::Watch { command, .. } = &edit.when {
        ensure!(matches!(&s.when, schedules::When::Watch { command: old, .. } if command == old), "Edit the watch command on the home machine.");
    }
    ensure!(s.orchestrates.is_none() || s.when == edit.when, "Change project watches on the home machine.");
    s.name = edit.name;
    s.when = edit.when;
    s.paused = edit.paused;
    s.run.prompt = edit.run.prompt;
    s.per_day = edit.per_day;
    s.catch_up = edit.catch_up;
    s.once = edit.once;
    s.notes = edit.notes;
    Ok(s.clone())
}

pub(crate) fn remote_schedules(peers: &Peers, bot: &str, save: Option<Schedule>) -> Result<Vec<Schedule>> {
    let (device, id) = split_remote(bot).ok_or_else(|| anyhow!("Select a linked bot."))?;
    ask(peers, device, Action::Schedules { bot: id.into(), save })
}

const FILE: &str = "bot-moves.json";

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Journal {
    out: Option<Outgoing>,
    installing: Option<(String, BTreeSet<String>, Vec<u8>)>,
    received: BTreeSet<String>,
    refused: BTreeMap<String, String>,
    gone: BTreeSet<String>,
    helpers: BTreeMap<String, BTreeMap<String, i64>>,
}

#[derive(Serialize, Deserialize, Clone)]
struct Outgoing {
    ticket: String,
    device: String,
    from: String,
    offer: Offer,
    updated: i64,
    frozen: bool,
    #[serde(default)]
    cancelling: bool,
}

#[derive(Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct PendingMove {
    pub ticket: String,
    pub device: String,
    pub cancelling: bool,
}

pub(crate) fn pending(peers: &Peers, id: &str) -> Result<Option<PendingMove>> {
    let j = read(&config::support_dir())?;
    Ok(j.out.filter(|o| o.offer.bot.id == id).map(|o| PendingMove {
        device: peers.name(&o.device), ticket: o.ticket, cancelling: o.cancelling,
    }))
}

// Before sealing nothing could have left. After that, remember the cancellation even
// across a restart and ask the other machine first. Its receipt decides which home runs.
pub(crate) fn cancel(dir: &Path, bot: &str, ticket: Option<&str>) -> Result<String> {
    let _guard = lock(dir)?;
    let mut j = read(dir)?;
    let out = j.out.as_mut().filter(|o| {
        ticket.is_none_or(|t| t == o.ticket) && (super::File { bots: vec![o.offer.bot.clone()] }).find(bot).is_some()
    }).ok_or_else(|| anyhow!("There’s no matching move in progress here."))?;
    let message = if out.frozen {
        out.cancelling = true;
        "Cancellation requested. Waiting for the other machine to confirm whether it already moved."
    } else {
        j.out = None;
        "Move cancelled. The bot stayed here."
    };
    save(dir, &j)?;
    schedules::runner::poke();
    Ok(message.into())
}

fn refuse(dir: &Path, device: &str, ticket: &str) -> Result<Receipt> {
    let _guard = lock(dir)?;
    let mut j = read(dir)?;
    let key = format!("{device}/{ticket}");
    if j.received.contains(&key) { return Ok(Receipt::Installed) }
    if j.installing.as_ref().is_some_and(|(k, ..)| k == &key) { return Ok(Receipt::Installing) }
    let why = j.refused.entry(key).or_insert_with(|| "Move cancelled.".into()).clone();
    save(dir, &j)?;
    Ok(Receipt::Refused(why))
}

fn read(dir: &Path) -> Result<Journal> {
    Ok(store::read(&dir.join(FILE), "bot moves")?.unwrap_or_default())
}

// Publishing and checking for work happen much more often than a transfer. Keep completed
// receipts for late deliveries, but parse them only once per change on these hot paths.
// All decisions that change state still read directly from disk under the journal lock.
struct Cached {
    path: PathBuf,
    modified: SystemTime,
    size: u64,
    journal: Arc<Journal>,
}

static CACHE: Mutex<Option<Cached>> = Mutex::new(None);

fn snapshot(dir: &Path) -> Option<Arc<Journal>> {
    let path = dir.join(FILE);
    let meta = path.metadata().ok()?;
    let modified = meta.modified().ok()?;
    let size = meta.len();
    let mut slot = CACHE.lock().ok()?;
    if let Some(c) = &*slot {
        if c.path == path && c.modified == modified && c.size == size { return Some(c.journal.clone()) }
    }
    let journal = Arc::new(read(dir).ok()?);
    *slot = Some(Cached { path, modified, size, journal: journal.clone() });
    Some(journal)
}

fn save(dir: &Path, journal: &Journal) -> Result<()> {
    store::write_private_synced(&dir.join(FILE), serde_json::to_vec(journal)?)?;
    if let Ok(mut slot) = CACHE.lock() { *slot = None; }
    Ok(())
}

pub(crate) fn lock(dir: &Path) -> Result<store::Lock> {
    store::lock(&dir.join(FILE))
}

fn allowed(j: &Journal, id: &str) -> Result<()> {
    ensure!(!j.gone.contains(id), "This moved to another machine. Reopen the bot there.");
    ensure!(!moving_in(j, id), "This bot is moving. Try again on its new home.");
    Ok(())
}

fn moving_in(j: &Journal, id: &str) -> bool {
    j.out.as_ref().is_some_and(|o| o.offer.ids().contains(id)) || j.installing.as_ref().is_some_and(|(_, ids, _)| ids.contains(id))
}

pub(crate) fn stationary(dir: &Path, id: &str) -> Result<()> {
    allowed(&read(dir)?, id)
}

/// Whether what a command printed for a session goes to it now (terminal.rs `report_ended`),
/// the bot keeping that session being `kept_by`, and the one it waited on before `waited`. Not
/// while that bot moves, which refuses what's sent to it (`stationary`): it waits, on that bot,
/// and is told here if the bot stays. Never once the bot has gone: its session here is retired,
/// and would take it as a turn of its own after its bot has left (2026-12-18).
pub(crate) fn report_hold(dir: &Path, kept_by: Option<String>, waited: Option<&str>) -> crate::terminal::Hold {
    use crate::terminal::Hold;
    let Some(bot) = waited.map(String::from).or(kept_by) else { return Hold::Tell };
    match read(dir) {
        Ok(j) if moving_in(&j, &bot) => Hold::Wait(bot),
        Ok(j) if j.gone.contains(&bot) => Hold::Drop,
        _ => Hold::Tell,
    }
}

pub(super) fn can_post(dir: &Path, id: &str) -> Result<()> {
    let j = read(dir)?;
    if j.out.as_ref().is_some_and(|o| o.offer.bot.id == id && !o.frozen) { return Ok(()) }
    allowed(&j, id)
}

pub(crate) fn bot_edit(dir: &Path, op: &Op, by: Option<&str>, board: Option<&Board>) -> Result<store::Lock> {
    let guard = lock(dir)?;
    let j = read(dir)?;
    let id = match op {
        Op::Save { bot } | Op::Adopt { bot, .. } | Op::Make { bot, .. } => &bot.id,
        Op::Archive { id, .. } | Op::Remove { id, .. } | Op::Pause { id, .. } | Op::Hear { id, .. } | Op::Fresh { id } | Op::Send { id, .. } | Op::Answer { id, .. } | Op::DismissAsk { id, .. } => id,
        _ => by.and_then(|key| board?.session(key)?.1.bot.as_ref()).map_or("", |b| b.id.as_str()),
    };
    let bots = super::load_in(dir)?;
    if let Some(bot) = bots.find(id).filter(|_| matches!(op, Op::Send { .. } | Op::Pause { .. } | Op::Answer { .. } | Op::DismissAsk { .. })) {
        super::available(bot)?;
    }
    let id = bots.find(id).map_or(id, |b| &b.id);
    let draining = j.out.as_ref().is_some_and(|o| !o.frozen && o.offer.bot.id == id);
    if !draining || matches!(op, Op::Archive { .. } | Op::Save { .. } | Op::Remove { .. } | Op::Pause { .. } | Op::Hear { .. } | Op::Fresh { .. }) {
        allowed(&j, id)?;
    }
    Ok(guard)
}

pub(crate) fn schedule_edit(dir: &Path, op: &schedules::Op) -> Result<store::Lock> {
    use schedules::Op::*;
    let guard = lock(dir)?;
    let j = read(dir)?;
    let id = match op {
        Save { schedule } => {
            if schedule.run.to == schedules::To::Bot {
                let bots = super::load_in(dir)?;
                allowed(&j, bots.find(&schedule.run.bot).map_or(&schedule.run.bot, |b| &b.id))?;
            }
            &schedule.id
        }
        Remove { id } | RemoveUnread { id } | Pause { id, .. } | Run { id } | Fresh { id } | Fire { id, .. } | SendWaiting { id } | DropWaiting { id } => id,
        Answer { .. } => return Ok(guard),
        Orchestrate { bot, project, .. } => {
            use schedules::orchestrate::{find, Orchestrates};
            if let Some(name) = bot {
                if let Some(b) = super::load_in(dir)?.find(name) { allowed(&j, &b.id)?; }
            }
            if let Some(watch) = find(&schedules::load_in(dir)?, &Orchestrates::of(project.as_deref())) {
                allowed(&j, &watch.id)?;
            }
            return Ok(guard);
        }
    };
    let file = schedules::load_in(dir)?;
    let schedule = file.find(id);
    if matches!(op, Run { .. } | Fresh { .. } | Fire { .. } | SendWaiting { .. }) {
        if let Some(s) = schedule.filter(|s| s.run.to == schedules::To::Bot) {
            if let Some(bot) = super::load_in(dir)?.find(&s.run.bot) {
                super::available(bot)?;
            }
        }
    }
    allowed(&j, schedule.map_or(id, |s| &s.id))?;
    Ok(guard)
}

/// Whether a machine (`device`, which says `proto::BOT_ALONG` or not: `along`) can take a bot
/// whose conversation is `log`: one that doesn't read what a bot said along a turn of yours would
/// keep it as plain replies, and so write it back once it's moved.
fn keeps_along(log: &[super::voice::Entry], along: bool, device: &str) -> Result<()> {
    ensure!(along || log.iter().all(|e| e.along.is_none()), "Update Codealong on {device} to move this bot: that version would keep what it said along your turns as replies.");
    Ok(())
}

/// Whether a machine (`device`, which says `proto::BOT_TAKES` or not: `supports_takes`) preserves
/// a non-empty `Bot::takes` value across linked edits and bot moves.
fn keeps_takes(takes: &str, supports_takes: bool, device: &str, why: &str) -> Result<()> {
    ensure!(supports_takes || takes.trim().is_empty(), "Update Codealong on {device} {why}");
    Ok(())
}

/// Whether a machine (`device`, which says what `knows` answers for) keeps every setting of `bot`
/// it moves there: one from before a setting would drop it, and the bot here goes once it's moved.
fn keeps_settings(bot: &super::Bot, knows: impl Fn(&str) -> bool, device: &str) -> Result<()> {
    use codealong_peer::proto::{BOT_TAKES, HEARD};
    keeps_takes(&bot.takes, knows(BOT_TAKES), device, "to move this bot: that version would drop what it takes in the quick panel.")?;
    ensure!(knows(HEARD) || bot.heard == super::Heard::Normal, "Update Codealong on {device} to move this bot: that version would drop that it's {}.", if bot.heard == super::Heard::Loud { "Loud" } else { "Quiet" });
    Ok(())
}

/// Whether a machine (`device`, which says `proto::SCHEDULES_ASK` or not: `holds`) keeps back the
/// shell commands of a bot's schedules you haven't allowed: one from before would pass the mark
/// over and run them, as it would of a schedule your machines share (`schedules::for_peer`).
fn keeps_asks(wakes: &[schedules::Schedule], holds: bool, device: &str) -> Result<()> {
    ensure!(holds || wakes.iter().all(|s| s.command_ask.is_none()), "Update Codealong on {device} to move this bot: that version would run shell commands of its schedules that you haven't allowed.");
    Ok(())
}

pub(crate) fn request(engine: &Handle, peers: &Peers, choice: Choice) -> Result<Plan> {
    let dir = config::support_dir();
    let board = engine.board();
    let view = peers.view();
    let item = super::find_item(&board.bots, &choice.bot).ok_or_else(|| anyhow!("Move the bot from its current home machine."))?;
    super::available(&item.bot)?;
    let d = view.devices.iter().find(|d| d.short == choice.device || d.key == choice.device).ok_or_else(|| anyhow!("Choose a linked machine."))?;
    ensure!(d.online && d.remote_control, "Connect {} and enable remote control there.", d.name);
    ensure!(peers.knows(&d.short, codealong_peer::proto::BOT_HOME) == Some(true), "Update Codealong on {} to move bots.", d.name);
    keeps_along(&super::voice::read_in(&dir, &item.bot.id), peers.knows(&d.short, codealong_peer::proto::BOT_ALONG) == Some(true), &d.name)?;
    keeps_settings(&item.bot, |what| peers.knows(&d.short, what) == Some(true), &d.name)?;
    let cfg = config::current()?;
    let offer = Offer::source(&dir, &board, item, &cfg)?;
    keeps_asks(&offer.wakes, peers.knows(&d.short, codealong_peer::proto::SCHEDULES_ASK) == Some(true), &d.name)?;
    let mut plan: Plan = ask(peers, &d.short, Action::Check(offer.clone(), choice.clone()))?;
    // The user confirmed this exact account, checkout and set of schedules. If anything
    // changed while the dialog was open, show the new plan first. The CLI can act directly.
    use sha2::{Digest, Sha256};
    plan.review = data_encoding::HEXLOWER.encode(&Sha256::digest(serde_json::to_vec(&(&offer, &plan))?));
    survey(&dir, &offer, &mut plan);
    if !choice.commit || plan.problem.is_some() || choice.reviewed.as_ref().is_some_and(|old| *old != plan.review) { return Ok(plan) }
    let _guard = lock(&dir)?;
    let mut journal = read(&dir)?;
    ensure!(journal.out.is_none() && journal.installing.is_none(), "Another bot move is underway. Wait for it to finish.");
    ensure!(transfer::wakes(&dir, &offer.bot.id)? == offer.wakes, "Schedules changed during preview. Try again.");
    ensure!(super::load_in(&dir)?.find(&offer.bot.id) == Some(&offer.bot), "Bot settings changed. Try again.");
    let mut mapped = offer.mapped(&plan);
    if mapped.bot.helper_device == d.key { mapped.bot.helper_device.clear(); }
    journal.out = Some(Outgoing { ticket: crate::start::new_session_id(), device: d.short.clone(), from: view.me.short, offer: mapped, updated: offer.bot.updated_at, frozen: false, cancelling: false });
    save(&dir, &journal)?;
    plan.pending = true;
    schedules::runner::poke();
    Ok(plan)
}

/// What the bot's folders hold, said on the plan the destination made. It's left out of what was
/// reviewed, since the bot writes its files while the dialog is open. Files a move can't carry
/// (too many bytes, a link) stop it here, named, rather than once it's packed after the turn.
fn survey(dir: &Path, offer: &Offer, plan: &mut Plan) {
    match transfer::Survey::of(dir, &offer.ids()) {
        Ok(s) => {
            (plan.files, plan.bytes, plan.carried) = (s.files, s.bytes, s.words());
            if let Some(why) = s.too_big(dir) { plan.problem.get_or_insert(why); }
            plan.warnings.extend(s.near(dir));
        }
        Err(e) => { plan.problem.get_or_insert(e.to_string()); }
    }
}

fn accept(dir: &Path, board: &Board, cfg: &Config, device: &str, ticket: &str, bundle: &Bundle, face: impl FnOnce(&str, crate::emblems::DrawnFace)) -> Result<Receipt> {
    let _guard = lock(dir)?;
    let mut j = read(dir)?;
    let key = format!("{device}/{ticket}");
    if j.received.contains(&key) { return Ok(Receipt::Installed) }
    if let Some(why) = j.refused.get(&key) { return Ok(Receipt::Refused(why.clone())) }
    let ids = bundle.offer.ids();
    let id = &bundle.offer.bot.id;
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(serde_json::to_vec(bundle)?).to_vec();
    if let Some((pending, reserved, hash)) = &j.installing {
        ensure!(pending == &key && reserved == &ids && hash == &digest, "Another bot is being installed.");
    } else {
        let checked = if j.out.is_some() { Err(anyhow!("Another bot is moving.")) } else { bundle.check(dir, board, cfg) };
        if let Err(e) = checked {
            j.refused.insert(key, e.to_string());
            save(dir, &j)?;
            return Ok(Receipt::Refused(e.to_string()));
        }
        j.installing = Some((key.clone(), ids.clone(), digest));
        save(dir, &j)?;
    }
    if let Some(picture) = bundle.install(dir)? { face(id, picture); }
    j.received.insert(key);
    j.installing = None;
    j.gone.retain(|i| !ids.contains(i));
    j.helpers.insert(id.clone(), bundle.helpers.clone());
    save(dir, &j)?;
    schedules::runner::poke();
    Ok(Receipt::Installed)
}

/// Called under the scheduler's lock. Hold the journal only through planning, never while
/// waiting for a session to finish or sending bytes. Unrelated schedules keep running.
pub(crate) fn planning(busy: &HashSet<String>) -> Result<(store::Lock, HashSet<String>)> {
    let dir = config::support_dir();
    let guard = lock(&dir)?;
    let j = read(&dir)?;
    let mut held = busy.clone();
    if let Some(o) = &j.out { held.extend(o.offer.ids()); }
    if let Some((_, ids, _)) = j.installing { held.extend(ids); }
    Ok((guard, held))
}

static SENDING: AtomicBool = AtomicBool::new(false);

pub(crate) fn tick(engine: &Handle, peers: &Peers, busy: &HashSet<String>) {
    let dir = config::support_dir();
    if SENDING.load(Ordering::Relaxed) { return }
    let Some(j) = snapshot(&dir) else { return };
    let ready = j.out.as_ref().filter(|o| !o.offer.ids().iter().any(|id| busy.contains(id))).cloned();
    if ready.is_none() && j.helpers.values().all(BTreeMap::is_empty) { return }
    if SENDING.swap(true, Ordering::AcqRel) { return }
    let (engine, peers) = (engine.clone(), peers.clone());
    crate::throttle::background("codealong-bot-home", move || {
        let result = match ready {
            Some(out) => send(&dir, &engine, &peers, out),
            None => reports(&dir, &engine.board(), &peers.view()),
        };
        engine.automation_fault("bot-home", result.err().map(|e| format!("Moving a bot: {e:#}")));
    }, |_| SENDING.store(false, Ordering::Release));
}

pub(crate) fn carried(dir: &Path, items: &mut [Item]) {
    if items.is_empty() { return }
    let Some(j) = snapshot(dir) else { return };
    for item in items {
        if let Some(keys) = j.helpers.get(&item.bot.id) {
            item.carried.extend(keys.keys().cloned());
        }
    }
}

fn helper_keys(board: &Board, view: &crate::peers::DevicesView, item: &Item, to: &str, previous: Option<&BTreeMap<String, i64>>) -> BTreeMap<String, i64> {
    let from = &view.me.short;
    let mut keys: BTreeMap<_, _> = previous.into_iter().flatten().map(|(k,t)| (transfer::relative(k, from, to), *t)).collect();
    let parent = format!("@{from}:bot:{}", item.bot.id);
    for s in board.lanes.iter().chain(&view.lanes).flat_map(|l| &l.sessions) {
        let Some(h) = s.helper.as_ref().filter(|h| !h.yours && h.report) else { continue };
        let Some(k) = h.parent.as_deref() else { continue };
        if k != parent && Some(k) != item.kept.as_deref() && !item.past.iter().any(|p| p.key == k) && !item.attached.contains(&s.key) { continue }
        let last = if crate::board::reporting_helper_state(s).is_some() { 0 } else { s.last_prompt_at };
        keys.entry(transfer::relative(&s.key, from, to)).or_insert(last);
    }
    keys
}

fn reports(dir: &Path, board: &Board, view: &crate::peers::DevicesView) -> Result<()> {
    let _guard = lock(dir)?;
    let mut j = read(dir)?;
    let mut changed = false;
    let online: HashSet<_> = view.devices.iter().filter(|d| d.online && !d.loading).map(|d| d.short.as_str()).collect();
    let ready = |key: &str| split_remote(key).map_or(!board.loading, |(d, _)| online.contains(d));
    let sessions: BTreeMap<_, _> = board.lanes.iter().chain(&view.lanes).flat_map(|l| &l.sessions)
        .map(|s| (s.key.as_str(), s)).collect();
    for (id, keys) in &mut j.helpers {
        if keys.is_empty() || j.out.as_ref().is_some_and(|o| o.offer.bot.id == *id) { continue }
        if !board.bots.iter().any(|b| b.bot.id == *id) {
            if super::load_in(dir)?.find(id).is_none() { keys.clear(); changed = true; }
            continue
        }
        // An offline or partial feed says nothing about a missing helper. Only forget
        // it when its home can tell us it has gone, was archived or is now the user's.
        let before = keys.len();
        keys.retain(|key, _| !ready(key) || sessions.get(key.as_str()).is_some_and(|s| {
            !s.archived && !s.helper.as_ref().is_some_and(|h| h.yours || !h.report)
        }));
        changed |= keys.len() != before;
        for (key, prompt) in keys {
            if !ready(key) { continue }
            let Some(s) = sessions.get(key.as_str()) else { continue };
            if s.last_prompt_at <= *prompt || crate::board::reporting_helper_state(s).is_some() { continue }
            if !board.automation_blocked(key) && s.visitor.is_none() {
                let note = crate::helpers::Note { helper: key.clone(), title: "Helper".into(), news: crate::helpers::News::Ended };
                let token = format!("moved:{key}:{}", s.last_prompt_at);
                schedules::change_runs_in(dir, |r| {
                    if !r.fired.iter().any(|f| f.schedule == *id && f.key == token) {
                        r.fired.push(schedules::Fired { id: schedules::fired_id(), schedule: id.clone(), key: token, at: util::now_ms(),
                            title: "Its helpers".into(), text: crate::helpers::words(&[note]), by_hand: true, codealong: true, ..Default::default() });
                    }
                })?;
            }
            *prompt = s.last_prompt_at;
            changed = true;
        }
    }
    if changed {
        j.helpers.retain(|_, keys| !keys.is_empty());
        save(dir, &j)?;
    }
    Ok(())
}

const PAYLOAD: &str = "bot-move-payload.json";

fn freeze(dir: &Path, engine: &Handle, cfg: &Config, view: &crate::peers::DevicesView, capable: bool, out: &Outgoing) -> Result<bool> {
    // A destination can disappear during a long turn. Keep accepting posts and allow
    // a local cancellation until the link is back and the payload is ready to go.
    if !capable || !view.devices.iter().any(|d| d.short == out.device && d.online && d.remote_control) { return Ok(false) }
    ensure!(view.me.short == out.from, "This move belongs to another machine.");
    let id = out.offer.bot.id.clone();
    let board = engine.board();
    let Some(item) = board.bots.iter().find(|b| b.bot.id == id) else { bail!("Waiting for the bot to appear.") };
    if item.starting || item.session.as_ref().and_then(|k| board.session(k)).is_some_and(|(_,s)| crate::automate::in_turn(s) || !s.queued.is_empty()) {
        return Ok(false);
    }
    let _guard = lock(dir)?;
    let mut j = read(dir)?;
    // A job can have finished writing its new session before the board caught up.
    let runs = schedules::load_runs_in(dir)?;
    if runs.of.get(&id).is_some_and(|t| t.thread != item.kept || t.runs.iter().any(|r| r.pending.is_some())) {
        return Ok(false);
    }
    if !j.out.as_ref().is_some_and(|o| o.ticket == out.ticket && !o.frozen) { return Ok(false) }
    let mut out = out.clone();
    // No request can leave until both the payload and its frozen marker are durable.
    // The journal lock also covers posts that don't go through a window (helper reports).
    let packed = (|| -> Result<()> {
        ensure!(item.bot.updated_at == out.updated && super::load_in(dir)?.find(&id) == Some(&item.bot), "The bot changed. Preview the move again.");
        // A final scheduled run can have marked a one-off finished during the drain.
        transfer::kept_here(dir, &id)?;
        let latest = transfer::wakes(dir, &id)?;
        ensure!(latest.len() == out.offer.wakes.len(), "The schedules changed. Preview the move again.");
        for wake in &mut out.offer.wakes {
            let current = latest.iter().find(|s| s.id == wake.id).ok_or_else(|| anyhow!("A schedule changed. Preview the move again."))?;
            wake.updated_at = current.updated_at;
            wake.finished_at = current.finished_at;
            // Answered while the bot finished its turn, it isn't asked about again there.
            wake.command_ask = current.command_ask.clone();
        }
        super::voice::before_move(engine, dir, &board, item)?;
        let helpers = helper_keys(&board, view, item, &out.device, j.helpers.get(&id));
        let bundle = Bundle::pack(dir, out.offer.clone(), item, cfg, &out.from, &out.device, helpers)?;
        store::write_private_synced(&dir.join(PAYLOAD), serde_json::to_vec(&bundle)?)?;
        Ok(())
    })();
    if let Err(e) = packed {
        j.out = None;
        save(dir, &j)?;
        return Err(e);
    }
    out.frozen = true;
    j.out = Some(out);
    save(dir, &j)?;
    Ok(true)
}

fn send(dir: &Path, engine: &Handle, peers: &Peers, out: Outgoing) -> Result<()> {
    let view = peers.view();
    let capable = peers.knows(&out.device, codealong_peer::proto::BOT_HOME) == Some(true)
        && keeps_settings(&out.offer.bot, |what| peers.knows(&out.device, what) == Some(true), &out.device).is_ok()
        && keeps_asks(&out.offer.wakes, peers.knows(&out.device, codealong_peer::proto::SCHEDULES_ASK) == Some(true), &out.device).is_ok();
    if !out.frozen && !freeze(dir, engine, config::current()?.as_ref(), &view, capable, &out)? { return Ok(()) }
    ensure!(view.me.short == out.from, "This transfer belongs to another machine.");
    let request = |action| -> Result<Receipt> {
        ask(peers, &out.device, action).map_err(|e| anyhow!("Waiting for {} to confirm the move. Will retry. {e}", peers.name(&out.device)))
    };
    if out.cancelling {
        let receipt = request(Action::Cancel { ticket: out.ticket.clone() })?;
        // A partial install has committed to finishing. Retry the same payload below.
        if !matches!(receipt, Receipt::Installing) { return settle(dir, &out, receipt) }
    }
    let bundle: Bundle = store::read(&dir.join(PAYLOAD), "a bot move")?.ok_or_else(|| anyhow!("Missing the saved transfer."))?;
    ensure!(bundle.offer.bot.id == out.offer.bot.id, "This transfer belongs to another bot.");
    let receipt = request(Action::Accept { ticket: out.ticket.clone(), bundle: Box::new(bundle) })?;
    settle(dir, &out, receipt)
}

fn settle(dir: &Path, out: &Outgoing, receipt: Receipt) -> Result<()> {
    let _guard = lock(dir)?;
    let mut j = read(dir)?;
    let Some(current) = j.out.as_ref().filter(|o| o.ticket == out.ticket && o.frozen) else { return Ok(()) };
    match receipt {
        Receipt::Installed => finish(dir, &mut j, out)?,
        Receipt::Installing => bail!("Waiting for installation to finish."),
        Receipt::Refused(why) => {
            let cancelled = current.cancelling;
            j.out = None;
            save(dir, &j)?;
            std::fs::remove_file(dir.join(PAYLOAD))?;
            schedules::runner::poke();
            if !cancelled { bail!("The bot stayed here. {why}"); }
            return Ok(());
        }
    }
    std::fs::remove_file(dir.join(PAYLOAD))?;
    Ok(())
}

fn finish(dir: &Path, j: &mut Journal, out: &Outgoing) -> Result<()> {
    let id = &out.offer.bot.id;
    let ids = out.offer.ids();
    // Replaying any prefix of the removal is safe. Leave a retirement record that keeps
    // existing helpers working for the bot even after the old session has been archived.
    schedules::change_in(dir, |f| { f.schedules.retain(|s| !ids.contains(&s.id)); Ok(()) })?;
    schedules::change_runs_in(dir, |r| {
        super::retire_in(r, id, util::now_ms(), true);
        schedules::drop_runs(r, &ids);
    })?;
    super::change_in(dir, |f| { f.bots.retain(|b| &b.id != id); Ok(()) })?;
    transfer::archive(dir, &ids, &out.ticket)?;
    j.gone.extend(ids);
    j.helpers.remove(id);
    j.out = None;
    save(dir, j)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bot_whose_conversation_has_what_it_said_along_your_turns_moves_only_to_a_machine_that_reads_it() {
        use super::super::voice::{Along, Entry, Kind};
        let reply = Entry { kind: Kind::Reply, at: 2, text: "Done.".into(), heard: Some(1), ..Entry::default() };
        let answer = Entry { kind: Kind::Reply, at: 1, text: "Two minutes.".into(), along: Some(Along::Answer), ..Entry::default() };
        assert!(keeps_along(&[reply.clone()], false, "Studio").is_ok());
        assert!(keeps_along(&[answer.clone(), reply.clone()], true, "Studio").is_ok());
        assert!(keeps_along(&[answer, reply], false, "Studio").unwrap_err().to_string().starts_with("Update Codealong on Studio"));
    }
    use crate::{bots::{self, voice, Bot}, fixtures::scratch, schedules::{Fired, To, When}};

    fn example(dir: &Path, cfg: &Config) -> (Board, Bundle) {
        let bot = Bot { id: "b-1".into(), name: "Patrol".into(), slug: "patrol".into(), account: "atlas".into(), prompt: "Keep watch.".into(), ..Default::default() };
        let mut wake = Schedule { id: "s-1".into(), name: "Look".into(), when: When::Fired, ..Default::default() };
        wake.run.to = To::Bot;
        wake.run.bot = bot.id.clone();
        wake.run.prompt = "Look now.".into();
        bots::change_in(dir, |f| { f.bots.push(bot.clone()); Ok(()) }).unwrap();
        schedules::change_in(dir, |f| { f.schedules.push(wake); Ok(()) }).unwrap();
        let key = "claude:atlas:old".to_string();
        schedules::change_runs_in(dir, |r| {
            let t = r.of.entry("b-1".into()).or_default();
            t.thread = Some(key.clone());
            t.n = 4;
            t.thread_since = Some(1);
            let t = r.of.entry("s-1".into()).or_default();
            t.last_due = Some(77);
            t.seen.push("advisory".into());
            r.fired.push(Fired { id: "msg".into(), schedule: "b-1".into(), text: "Also check this.".into(), ..Default::default() });
        }).unwrap();
        store::write_private(&dir.join("bots/b-1/notes.md"), b"day one").unwrap();
        store::write_private(&dir.join("schedules/s-1/sub/state"), b"seen").unwrap();
        voice::append_in(dir, "b-1", &[voice::Entry { session: key.clone(), n: 4, kind: voice::Kind::Ask, text: "What next?".into(), id: "ask-1".into(), ..Default::default() }]).unwrap();
        let item = Item { bot, kept: Some(key), ..Default::default() };
        let board = Board { bots: vec![item.clone()], ..Default::default() };
        let offer = Offer::source(dir, &board, &item, cfg).unwrap();
        let bundle = Bundle::pack(dir, offer, &item, cfg, "book", "mini", BTreeMap::new()).unwrap();
        (board, bundle)
    }

    fn draining(dir: &Path, bundle: &Bundle) -> (Outgoing, crate::peers::DevicesView) {
        let out = Outgoing { ticket: "move".into(), device: "mini".into(), from: "book".into(),
            offer: bundle.offer.clone(), updated: bundle.offer.bot.updated_at, frozen: false, cancelling: false };
        save(dir, &Journal { out: Some(out.clone()), ..Default::default() }).unwrap();
        let mut view = crate::peers::DevicesView::default();
        view.me.short = "book".into();
        view.devices.push(crate::peers::DeviceView { short: "mini".into(), online: true, remote_control: true, ..Default::default() });
        (out, view)
    }

    #[test]
    fn a_move_drains_only_its_own_work_and_can_be_cancelled_locally_before_it_leaves() {
        let dir = scratch("move-drain");
        let cfg = bots::tests::atlas();
        let (mut board, bundle) = example(&dir, &cfg);
        let (out, mut view) = draining(&dir, &bundle);
        let watch = |bot| schedules::Op::Orchestrate { bot, project: None, account: String::new(), model: None, start: None, send: None };
        assert!(schedule_edit(&dir, &watch(None)).is_ok());
        assert!(schedule_edit(&dir, &watch(Some("patrol".into()))).is_err());
        let engine = Handle::over(board.clone());
        board.bots[0].starting = true;
        assert!(!freeze(&dir, &Handle::over(board), &cfg, &view, true, &out).unwrap());
        assert!(!freeze(&dir, &engine, &cfg, &view, false, &out).unwrap());
        view.devices[0].remote_control = false;
        assert!(!freeze(&dir, &engine, &cfg, &view, true, &out).unwrap());
        view.devices[0].remote_control = true;
        view.devices[0].online = false;
        assert!(!freeze(&dir, &engine, &cfg, &view, true, &out).unwrap());
        assert!(can_post(&dir, "b-1").is_ok());
        assert!(cancel(&dir, "another", None).is_err());
        assert!(cancel(&dir, "patrol", Some("old")).is_err());
        cancel(&dir, "bot:patrol", None).unwrap();
        assert!(read(&dir).unwrap().out.is_none());
        view.devices[0].online = true;
        assert!(!freeze(&dir, &engine, &cfg, &view, true, &out).unwrap());
        assert!(!dir.join(PAYLOAD).exists());
        assert!(schedule_edit(&dir, &watch(Some("patrol".into()))).is_ok());
    }

    #[test]
    fn cancelling_a_sealed_move_requires_a_receipt_and_a_late_delivery_cannot_undo_it() {
        let (a, b) = (scratch("move-cancel"), scratch("move-cancel-to"));
        let cfg = bots::tests::atlas();
        let (board, bundle) = example(&a, &cfg);
        let (out, view) = draining(&a, &bundle);
        assert!(freeze(&a, &Handle::over(board), &cfg, &view, true, &out).unwrap());
        let payload: Bundle = store::read(&a.join(PAYLOAD), "bundle").unwrap().unwrap();
        cancel(&a, "b-1", Some("move")).unwrap();
        assert!(read(&a).unwrap().out.unwrap().cancelling);
        assert!(can_post(&a, "b-1").is_err());
        let reply = refuse(&b, "book", "move").unwrap();
        assert!(matches!(refuse(&b, "book", "move").unwrap(), Receipt::Refused(_)));
        settle(&a, &out, reply).unwrap();
        assert!(!a.join(PAYLOAD).exists());
        assert!(read(&a).unwrap().out.is_none());
        assert!(can_post(&a, "b-1").is_ok());
        let late = accept(&b, &Board::default(), &cfg, "book", "move", &payload, |_,_| {}).unwrap();
        assert!(matches!(late, Receipt::Refused(_)));
        assert!(bots::load_in(&b).unwrap().bots.is_empty());
    }

    #[test]
    fn cancelling_after_a_lost_receipt_finishes_the_move_instead_of_resuming_two_copies() {
        let (a, b) = (scratch("move-cancel-late"), scratch("move-already-installed"));
        let cfg = bots::tests::atlas();
        let (board, bundle) = example(&a, &cfg);
        let (out, view) = draining(&a, &bundle);
        assert!(freeze(&a, &Handle::over(board), &cfg, &view, true, &out).unwrap());
        let payload: Bundle = store::read(&a.join(PAYLOAD), "bundle").unwrap().unwrap();
        let receipt = accept(&b, &Board::default(), &cfg, "book", "move", &payload, |_,_| {}).unwrap();
        assert!(matches!(receipt, Receipt::Installed));
        cancel(&a, "patrol", None).unwrap();
        settle(&a, &out, refuse(&b, "book", "move").unwrap()).unwrap();
        assert!(bots::load_in(&a).unwrap().bots.is_empty());
        assert_eq!(bots::load_in(&b).unwrap().bots.len(), 1);
        assert!(!a.join(PAYLOAD).exists());
    }

    /// What a command printed for a bot's session waits while the bot moves, on that bot even
    /// once the board no longer has it; it goes to the session if the move is cancelled, and
    /// never once the bot has moved away. A session no bot keeps is told as ever.
    #[test]
    fn what_a_command_printed_for_a_moving_bots_session_waits_for_the_move_to_end() {
        use crate::terminal::Hold;
        let dir = scratch("move-report-hold");
        let cfg = bots::tests::atlas();
        let (_, bundle) = example(&dir, &cfg);
        assert_eq!(report_hold(&dir, Some("b-1".into()), None), Hold::Tell, "not moving");
        assert_eq!(report_hold(&dir, None, None), Hold::Tell, "no bot's");
        let (out, _) = draining(&dir, &bundle);
        assert_eq!(report_hold(&dir, Some("b-1".into()), None), Hold::Wait("b-1".into()));
        assert_eq!(report_hold(&dir, None, Some("b-1")), Hold::Wait("b-1".into()), "the board no longer says");
        cancel(&dir, "b-1", None).unwrap();
        assert_eq!(report_hold(&dir, Some("b-1".into()), Some("b-1")), Hold::Tell, "it stayed");
        let mut j = read(&dir).unwrap();
        j.out = Some(out.clone());
        finish(&dir, &mut j, &out).unwrap();
        assert_eq!(report_hold(&dir, None, Some("b-1")), Hold::Drop, "it moved away");
    }

    /// A wake that kept a session going itself before it was its bot's can have that session
    /// noted still: it stays here, and the new home takes the bot rather than refusing it as one
    /// with a session running (2026-12-18).
    #[test]
    fn a_wakes_own_old_session_stays_behind_when_its_bot_moves() {
        let (a, b) = (scratch("move-wake-thread"), scratch("move-wake-thread-to"));
        let cfg = bots::tests::atlas();
        let (board, _) = example(&a, &cfg);
        schedules::change_runs_in(&a, |r| {
            let t = r.of.entry("s-1".into()).or_default();
            (t.thread, t.thread_since) = (Some("claude:atlas:its-own".into()), Some(5));
        }).unwrap();
        let item = &board.bots[0];
        let bundle = Bundle::pack(&a, Offer::source(&a, &board, item, &cfg).unwrap(), item, &cfg, "book", "mini", BTreeMap::new()).unwrap();
        assert_eq!(bundle.runs.of["s-1"].thread, None);
        assert_eq!(bundle.runs.of["s-1"].last_due, Some(77), "what it ran goes with it");
        match accept(&b, &Board::default(), &cfg, "book", "move", &bundle, |_,_| {}).unwrap() {
            Receipt::Installed => {}
            Receipt::Refused(why) => panic!("the new home refused it: {why}"),
            Receipt::Installing => panic!("the new home is still installing it"),
        }
    }

    #[test]
    fn a_pack_error_or_a_destination_refusal_releases_the_sender() {
        let a = scratch("move-unpackable");
        let cfg = bots::tests::atlas();
        let (board, bundle) = example(&a, &cfg);
        let engine = Handle::over(board);
        let (out, view) = draining(&a, &bundle);
        let status = a.join("bots/b-1/status.json");
        store::write_private(&status, b"broken").unwrap();
        assert!(freeze(&a, &engine, &cfg, &view, true, &out).is_err());
        assert!(read(&a).unwrap().out.is_none());
        assert!(can_post(&a, "b-1").is_ok());
        assert!(!a.join(PAYLOAD).exists());
        std::fs::remove_file(status).unwrap();
        let (out, view) = draining(&a, &bundle);
        assert!(freeze(&a, &engine, &cfg, &view, true, &out).unwrap());
        assert!(settle(&a, &out, Receipt::Refused("Conflict".into())).is_err());
        assert!(read(&a).unwrap().out.is_none());
        assert!(can_post(&a, "b-1").is_ok());
        assert!(!a.join(PAYLOAD).exists());
    }

    #[test]
    fn move_keeps_watch_cursors_questions_and_queue_and_replays_a_lost_receipt_only_once() {
        let (a, b) = (scratch("move-from"), scratch("move-to"));
        let cfg = bots::tests::atlas();
        let (_, bundle) = example(&a, &cfg);
        let mut j = read(&a).unwrap();
        let out = Outgoing { ticket: "move".into(), device: "mini".into(), from: "book".into(), offer: bundle.offer.clone(), updated: 0, frozen: false, cancelling: false };
        j.out = Some(out.clone());
        save(&a, &j).unwrap();
        assert!(can_post(&a, "b-1").is_ok());
        assert!(schedule_edit(&a, &schedules::Op::Run { id: "Look".into() }).is_err());
        j.out.as_mut().unwrap().frozen = true;
        save(&a, &j).unwrap();
        assert!(can_post(&a, "b-1").is_err());
        let install = || accept(&b, &Board::default(), &cfg, "book", "move", &bundle, |_,_| {}).unwrap();
        assert!(matches!(install(), Receipt::Installed));
        let runs = schedules::load_runs_in(&b).unwrap();
        assert_eq!(runs.of["s-1"].seen, ["advisory"]);
        assert_eq!(runs.of["s-1"].last_due, Some(77));
        assert_eq!(runs.of["b-1"].thread, None);
        let old = &runs.of["b-1"].was[0];
        assert_eq!((old.key.as_str(), old.n), ("@book:claude:atlas:old", 4));
        assert_eq!(transfer::relative(&old.key, "mini", "book"), "claude:atlas:old");
        assert_eq!(runs.fired.iter().filter(|f| f.fresh).count(), 1);
        assert_eq!(runs.fired[0].text, "Also check this.");
        let log = voice::read_in(&b, "b-1");
        assert_eq!(voice::open_asks(&log)[0].id, "ask-1");
        assert_eq!(log[0].session, old.key);
        let notes = b.join("bots/b-1/notes.md");
        assert_eq!(std::fs::read(&notes).unwrap(), b"day one");
        assert_eq!(std::fs::read(b.join("schedules/s-1/sub/state")).unwrap(), b"seen");
        store::write_private(&notes, b"day two").unwrap();
        assert!(matches!(install(), Receipt::Installed));
        assert_eq!(std::fs::read(&notes).unwrap(), b"day two");
        finish(&a, &mut j, &out).unwrap();
        assert!(schedules::load_runs_in(&a).unwrap().leaving[0].keep_helpers);
        assert!(read(&a).unwrap().out.is_none());
        assert!(bots::load_in(&a).unwrap().bots.is_empty());
        assert!(schedules::load_in(&a).unwrap().schedules.is_empty());
        assert!(schedules::load_runs_in(&a).unwrap().of.is_empty());
        assert!(a.join("moved-bots/move/bots/b-1/notes.md").exists());
        assert!(bot_edit(&a, &Op::Save { bot: bundle.offer.bot.clone() }, None, None).is_err());

        // An explicit move back is allowed. It restores links relative to their original
        // home, takes the latest notes, and an old transfer retry cannot resurrect a copy.
        let item = Item { bot: bundle.offer.bot.clone(), ..Default::default() };
        let back = Offer::source(&b, &Board::default(), &item, &cfg).unwrap();
        let back = Bundle::pack(&b, back, &item, &cfg, "mini", "book", BTreeMap::new()).unwrap();
        assert!(matches!(accept(&a, &Board::default(), &cfg, "mini", "return", &back, |_,_| {}).unwrap(), Receipt::Installed));
        assert!(can_post(&a, "b-1").is_ok());
        assert_eq!(std::fs::read(a.join("bots/b-1/notes.md")).unwrap(), b"day two");
        assert_eq!(voice::read_in(&a, "b-1")[0].session, "claude:atlas:old");
        let mut returning = read(&b).unwrap();
        let out = Outgoing { ticket: "return".into(), offer: back.offer, ..out };
        finish(&b, &mut returning, &out).unwrap();
        assert!(matches!(install(), Receipt::Installed));
        assert!(bots::load_in(&b).unwrap().bots.is_empty());
    }

    #[test]
    fn a_move_carries_the_bots_whole_folder_with_its_scripts_still_runnable_but_never_the_finders_files() {
        let (a, b, c) = (scratch("move-folder"), scratch("move-folder-to"), scratch("move-folder-old"));
        let cfg = bots::tests::atlas();
        let home = a.join("bots/b-1");
        store::write_private(&home.join("runbooks/deploy.md"), b"1. Look.").unwrap();
        store::write_private(&home.join("duties/ci/state.json"), b"{\"seen\":3}").unwrap();
        store::write_private(&home.join("bin/check.sh"), b"#!/bin/sh\necho ok\n").unwrap();
        crate::os::files::set_mode(&home.join("bin/check.sh"), 0o755).unwrap();
        store::write_private(&home.join(".DS_Store"), b"finder").unwrap();
        store::write_private(&home.join("scratch/.DS_Store"), b"finder").unwrap();
        let (_, bundle) = example(&a, &cfg);
        assert!(!serde_json::to_string(&bundle).unwrap().contains(".DS_Store"));
        assert!(matches!(accept(&b, &Board::default(), &cfg, "book", "move", &bundle, |_,_| {}).unwrap(), Receipt::Installed));
        let there = b.join("bots/b-1");
        assert_eq!(std::fs::read(there.join("runbooks/deploy.md")).unwrap(), b"1. Look.");
        assert_eq!(std::fs::read(there.join("duties/ci/state.json")).unwrap(), b"{\"seen\":3}");
        assert_eq!(std::fs::read(there.join("notes.md")).unwrap(), b"day one");
        assert!(!there.join(".DS_Store").exists() && !there.join("scratch").exists(), "a folder with only the Finder's file in it doesn't come");
        let runs = |p: &Path| crate::os::files::mode_of(&std::fs::metadata(p).unwrap()) & 0o777;
        // Windows keeps no bit to run a file by.
        if crate::os::NATIVE != crate::os::Os::Windows {
            assert_eq!(runs(&there.join("bin/check.sh")), 0o700);
            assert_eq!(runs(&there.join("runbooks/deploy.md")), 0o600);
        }
        // One from a machine before scripts kept their bit installs as it did, each file 0600.
        let mut wire = serde_json::to_value(&bundle).unwrap();
        assert!(wire["executable"].as_array().is_some_and(|e| e.len() == 1), "{}", wire["executable"]);
        wire.as_object_mut().unwrap().remove("executable");
        let old: Bundle = serde_json::from_value(wire).unwrap();
        assert!(matches!(accept(&c, &Board::default(), &cfg, "book", "old", &old, |_,_| {}).unwrap(), Receipt::Installed));
        assert_eq!(std::fs::read(c.join("bots/b-1/bin/check.sh")).unwrap(), b"#!/bin/sh\necho ok\n");
        if crate::os::NATIVE != crate::os::Os::Windows { assert_eq!(runs(&c.join("bots/b-1/bin/check.sh")), 0o600); }
        // A bundle without one is the bytes it was, so its digest is too.
        assert!(!serde_json::to_string(&old).unwrap().contains("executable"));
        // A bundle can't mark a file it doesn't carry to run.
        let mut wire = serde_json::to_value(&bundle).unwrap();
        wire["executable"] = serde_json::json!(["bots/b-1/elsewhere.sh"]);
        let forged: Bundle = serde_json::from_value(wire).unwrap();
        assert!(forged.check(&scratch("move-folder-forged"), &Board::default(), &cfg).unwrap_err().to_string().contains("Invalid state path"));
    }

    #[test]
    fn the_preview_says_what_files_move_and_stops_at_a_link_or_too_much() {
        let a = scratch("move-survey");
        let cfg = bots::tests::atlas();
        let (_, bundle) = example(&a, &cfg);
        let mut plan = Plan::default();
        survey(&a, &bundle.offer, &mut plan);
        // Its notes and the watch's state file.
        assert_eq!((plan.files, plan.bytes, plan.carried.as_str(), plan.problem.as_deref()), (2, 11, "2 files, 11 bytes", None));
        let big = a.join("bots/b-1/scratch/dump.json");
        std::fs::create_dir_all(big.parent().unwrap()).unwrap();
        std::fs::File::create(&big).unwrap().set_len(20 * 1024 * 1024).unwrap();
        let mut plan = Plan { problem: None, ..Plan::default() };
        survey(&a, &bundle.offer, &mut plan);
        assert!(plan.problem.as_deref().is_some_and(|p| p.contains("more than the 18 MB a move carries") && p.contains(&util::tilde(&big))), "{plan:?}");
        // Packing after the turn says the same, before it reads a byte of them.
        let item = Item { bot: bundle.offer.bot.clone(), ..Default::default() };
        let packed = Bundle::pack(&a, bundle.offer.clone(), &item, &cfg, "book", "mini", BTreeMap::new()).unwrap_err().to_string();
        assert!(packed.contains("more than the 18 MB") && packed.contains("dump.json"), "{packed}");
        std::fs::remove_file(&big).unwrap();
        crate::os::files::symlink(&a, a.join("bots/b-1/everything")).unwrap();
        let mut plan = Plan { problem: Some("Choose a checkout.".into()), ..Plan::default() };
        survey(&a, &bundle.offer, &mut plan);
        assert_eq!(plan.problem.as_deref(), Some("Choose a checkout."), "what the destination said first stays first");
        let mut plan = Plan::default();
        survey(&a, &bundle.offer, &mut plan);
        assert!(plan.problem.as_deref().is_some_and(|p| p.contains(&util::tilde(&a.join("bots/b-1/everything"))) && p.contains("link")), "{plan:?}");
    }

    #[test]
    fn the_preview_warns_of_this_machines_data_folder_named_in_a_wake_or_the_standing_prompt() {
        let a = scratch("move-paths");
        let cfg = bots::tests::atlas();
        let (mut board, _) = example(&a, &cfg);
        let named = format!("{}/bots/b-1/bin/check.sh", a.display());
        schedules::change_in(&a, |f| { f.schedules[0].only_if = named.clone(); Ok(()) }).unwrap();
        let offer = Offer::source(&a, &board, &board.bots[0], &cfg).unwrap();
        assert!(offer.warnings.iter().any(|w| w.starts_with("“Look” names ") && w.contains("$CODEALONG_BOT_DIR")), "{:?}", offer.warnings);
        assert!(!offer.warnings.iter().any(|w| w.contains("standing prompt")), "{:?}", offer.warnings);
        board.bots[0].bot.prompt = format!("Run {named} each morning.");
        bots::change_in(&a, |f| { f.bots[0] = board.bots[0].bot.clone(); Ok(()) }).unwrap();
        let offer = Offer::source(&a, &board, &board.bots[0], &cfg).unwrap();
        assert!(offer.warnings.iter().any(|w| w.starts_with("The standing prompt names ") && w.contains("“your folder”")), "{:?}", offer.warnings);
    }

    #[test]
    fn a_refusal_is_final_for_this_ticket_and_no_partial_install_is_visible() {
        let (a, b) = (scratch("move-original"), scratch("move-conflict"));
        let cfg = bots::tests::atlas();
        let (_, bundle) = example(&a, &cfg);
        schedules::change_in(&b, |f| { f.schedules.push(bundle.offer.wakes[0].clone()); Ok(()) }).unwrap();
        let install = || accept(&b, &Board::default(), &cfg, "book", "move", &bundle, |_,_| {}).unwrap();
        assert!(matches!(install(), Receipt::Refused(_)));
        schedules::change_in(&b, |f| { f.schedules.clear(); Ok(()) }).unwrap();
        assert!(matches!(install(), Receipt::Refused(_)));
        assert!(bots::load_in(&b).unwrap().bots.is_empty());
        assert!(!b.join("bots/b-1").exists());
        assert!(bots::load_in(&a).unwrap().find("patrol").is_some());
    }

    #[test]
    fn a_paused_bot_stays_quiet_and_existing_files_are_never_merged() {
        let (a, b) = (scratch("move-paused"), scratch("move-existing"));
        let cfg = bots::tests::atlas();
        let (board, mut bundle) = example(&a, &cfg);
        bundle.offer.bot.paused = true;
        schedules::change_runs_in(&a, |r| {
            r.fired.clear();
            r.of.get_mut("b-1").unwrap().next_wake.push(bots::PendingNotice { key: "claude:atlas:child".into(), text: "Attached".into(), ..Default::default() });
        }).unwrap();
        let quiet = Bundle::pack(&a, bundle.offer, &board.bots[0], &cfg, "book", "mini", BTreeMap::new()).unwrap();
        assert!(quiet.runs.fired.is_empty());
        assert_eq!(quiet.runs.of["b-1"].next_wake[0].key, "@book:claude:atlas:child");
        let notes = b.join("bots/b-1/notes.md");
        store::write_private(&notes, b"earlier notes").unwrap();
        assert!(quiet.check(&b, &Board::default(), &cfg).is_err());
        assert_eq!(std::fs::read(notes).unwrap(), b"earlier notes");
    }

    #[test]
    fn an_interrupted_install_accepts_only_the_same_payload_and_does_not_run_early() {
        use sha2::{Digest, Sha256};
        let (a, b) = (scratch("move-interrupt"), scratch("move-retry"));
        let cfg = bots::tests::atlas();
        let (_, mut bundle) = example(&a, &cfg);
        let hash = Sha256::digest(serde_json::to_vec(&bundle).unwrap()).to_vec();
        let j = Journal { installing: Some(("book/part".to_string(), bundle.offer.ids(), hash)), ..Default::default() };
        save(&b, &j).unwrap();
        store::write_private(&b.join("bots/b-1/notes.md"), b"day one").unwrap();
        assert!(can_post(&b, "b-1").is_err());
        assert!(matches!(refuse(&b, "book", "part").unwrap(), Receipt::Installing));
        bundle.offer.bot.paused = true;
        let install = |payload: &Bundle| accept(&b, &Board::default(), &cfg, "book", "part", payload, |_,_| {});
        assert!(install(&bundle).is_err());
        bundle.offer.bot.paused = false;
        let wire = serde_json::to_vec(&bundle).unwrap();
        let again: Bundle = serde_json::from_slice(&wire).unwrap();
        assert!(matches!(install(&again).unwrap(), Receipt::Installed));
        assert!(can_post(&b, "b-1").is_ok());
        assert_eq!(schedules::load_in(&b).unwrap().schedules.len(), 1);
    }

    #[test]
    fn a_helper_finishing_during_the_move_reports_once_to_the_new_home() {
        use crate::{fixtures::{lane, session}, model::{Helper, Status}};
        let dir = scratch("move-helper");
        let (mut board, _) = example(&dir, &bots::tests::atlas());
        let mut child = session("claude:atlas:child");
        child.helper = Some(Helper { parent: board.bots[0].kept.clone(), report: true, ..Default::default() });
        child.status = Status::Working;
        child.last_prompt_at = 10;
        board.lanes = vec![lane("/a", vec![child])];
        let mut view = crate::peers::DevicesView::default();
        view.me.short = "book".into();
        let keys = helper_keys(&board, &view, &board.bots[0], "mini", None);
        assert_eq!(keys["@book:claude:atlas:child"], 0);
        let j = Journal { helpers: BTreeMap::from([("b-1".to_owned(), keys)]), ..Default::default() };
        save(&dir, &j).unwrap();
        let mut linked = board.lanes.pop().unwrap();
        linked.device = Some(crate::model::DeviceTag { short: "book".into(), name: "Book".into(), color: "blue".into(), online: true, last_seen: None });
        linked.sessions[0].key = "@book:claude:atlas:child".into();
        view.devices.push(crate::peers::DeviceView { short: "book".into(), online: true, ..Default::default() });
        view.lanes = vec![linked];
        reports(&dir, &board, &view).unwrap();
        assert_eq!(schedules::load_runs_in(&dir).unwrap().fired.len(), 1);
        view.lanes[0].sessions[0].status = Status::Idle;
        for _ in 0..2 { reports(&dir, &board, &view).unwrap(); }
        let r = schedules::load_runs_in(&dir).unwrap();
        assert_eq!(r.fired.len(), 2);
        assert_eq!(r.fired[1].schedule, "b-1");
        assert!(r.fired[1].text.contains("@book:claude:atlas:child"));
        let mut items = board.bots.clone();
        carried(&dir, &mut items);
        assert_eq!(items[0].carried, ["@book:claude:atlas:child"]);
        view.lanes.clear();
        for (online, loading) in [(false, false), (true, true), (true, false)] {
            view.devices[0].online = online;
            view.devices[0].loading = loading;
            reports(&dir, &board, &view).unwrap();
            items[0].carried.clear();
            carried(&dir, &mut items);
            assert_eq!(items[0].carried.is_empty(), online && !loading);
        }
    }

    #[test]
    fn protected_history_cannot_be_exported_even_after_the_account_changes() {
        let a = scratch("move-boundary");
        let mut cfg = bots::tests::atlas();
        let (board, _) = example(&a, &cfg);
        cfg.boundaries.push(crate::config::BoundaryCfg {
            name: "Private".into(),
            accounts: vec!["private".into()],
            ..Default::default()
        });
        voice::heard_in(&a, "b-1", "claude:private:earlier", 1, "Private message", 1).unwrap();
        assert!(Offer::source(&a, &board, &board.bots[0], &cfg).unwrap_err().to_string().contains("boundary"));
    }

    #[test]
    fn the_preview_requires_an_explicit_choice_for_a_different_branch_and_an_unavailable_account() {
        use crate::fixtures::lane;
        let (a, b) = (scratch("move-plan"), scratch("move-dest"));
        let cfg = bots::tests::atlas();
        let (mut board, _) = example(&a, &cfg);
        let mut repo = lane("/book/repo", vec![]);
        repo.path = "/book/repo".into();
        repo.branch = Some("topic".into());
        repo.repo_slug = Some("team/repo".into());
        board.lanes = vec![repo.clone()];
        let item = &mut board.bots[0];
        item.bot.folder = repo.path.clone();
        item.bot.account = "other".into();
        item.bot.model = Some("custom".into());
        bots::change_in(&a, |f| { f.bots[0] = item.bot.clone(); Ok(()) }).unwrap();
        let offer = Offer::source(&a, &board, &board.bots[0], &cfg).unwrap();
        repo.id = "/mini/repo".into();
        repo.path = repo.id.clone();
        repo.branch = Some("main".into());
        let dest = Board { lanes: vec![repo], ..Default::default() };
        let mut choice = Choice::default();
        let first = offer.plan(&b, &dest, &cfg, &choice);
        assert!(first.problem.is_some() && first.folder.is_empty());
        choice.account = Some("atlas".into());
        assert!(offer.plan(&b, &dest, &cfg, &choice).problem.unwrap().contains("checkout"));
        choice.folder = Some("/mini/repo".into());
        let plan = offer.plan(&b, &dest, &cfg, &choice);
        assert!(plan.problem.is_none(), "{plan:?}");
        assert!(plan.warnings.iter().any(|m| m.contains("topic to main")));
        let mapped = offer.mapped(&plan);
        assert_eq!(mapped.bot.model, None);
        assert_eq!(mapped.bot.folder, "/mini/repo");
    }

    #[test]
    fn a_linked_window_changes_how_a_bot_works_but_never_who_it_is_nor_a_stale_copy() {
        use crate::fixtures::lane;
        let a = scratch("linked-settings");
        let cfg = bots::tests::atlas();
        let (mut board, _) = example(&a, &cfg);
        let mut checkout = lane("/me/projects/northwind-app", vec![]);
        checkout.path = "/me/projects/northwind-app".into();
        board.lanes = vec![checkout];
        bots::change_in(&a, |f| { let b = &mut f.bots[0]; b.drawn = Some(7); b.drawn_as = Some("a lighthouse".into()); b.created_by = Some("claude:atlas:maker".into()); b.updated_at = 40; Ok(()) }).unwrap();
        let read = settings(&a, &board, &cfg, "b-1", None, Kept::default(), 50).unwrap();
        assert_eq!((read.prompt.as_str(), read.updated_at), ("Keep watch.", 40));

        let mut edit = read.clone();
        edit.id = "@kestrel:b-1".into();
        edit.slug = "renamed".into();
        edit.created_at = 99;
        edit.created_by = None;
        edit.drawn = None;
        edit.drawn_as = None;
        edit.name = "Lookout".into();
        edit.emoji = "🔭".into();
        edit.prompt = "Watch the deploys.".into();
        edit.folder = "/me/projects/northwind-app".into();
        edit.fresh_after = "12h".into();
        edit.heard = crate::bots::Heard::Quiet;
        edit.paused = true;
        edit.may.wake = true;
        edit.helper_device = "auto".into();
        let saved = settings(&a, &board, &cfg, "b-1", Some(edit.clone()), Kept { heard: Some(edit.heard), ..Kept::default() }, 60).unwrap();
        let file = bots::load_in(&a).unwrap();
        assert_eq!(file.bots.len(), 1);
        let kept = &file.bots[0];
        assert_eq!(kept, &saved);
        // What it does changed.
        assert_eq!((kept.name.as_str(), kept.emoji.as_str(), kept.prompt.as_str(), kept.folder.as_str()), ("Lookout", "🔭", "Watch the deploys.", "/me/projects/northwind-app"));
        assert_eq!((kept.fresh_after.as_str(), kept.heard, kept.paused, kept.may.wake, kept.helper_device.as_str()), ("12h", crate::bots::Heard::Quiet, true, true, "auto"));
        // Who it is didn't.
        assert_eq!((kept.id.as_str(), kept.slug.as_str(), kept.created_by.as_deref(), kept.drawn, kept.drawn_as.as_deref()), ("b-1", "patrol", Some("claude:atlas:maker"), Some(7), Some("a lighthouse")));
        assert_eq!(kept.updated_at, 60);

        // A copy read before that save is stale, and changes nothing.
        let stale = settings(&a, &board, &cfg, "b-1", Some(Bot { prompt: "Something else.".into(), ..edit.clone() }), Kept::default(), 70).unwrap_err();
        assert_eq!(stale.to_string(), "This bot changed. Reopen it before editing.");
        // Nor does a folder this machine doesn't have, or what its own checks refuse.
        let fresh = Bot { updated_at: 60, ..edit };
        let elsewhere = settings(&a, &board, &cfg, "b-1", Some(Bot { folder: "/Users/me/.ssh".into(), ..fresh.clone() }), Kept::default(), 70).unwrap_err();
        assert!(elsewhere.to_string().contains("home machine"), "{elsewhere}");
        assert!(settings(&a, &board, &cfg, "b-1", Some(Bot { prompt: " ".into(), ..fresh.clone() }), Kept::default(), 70).is_err());
        assert_eq!(bots::load_in(&a).unwrap().bots[0], saved);
        // A chat of its own is always somewhere it can start. A window that knows nothing of how much
        // you hear of a bot leaves that as it is.
        let unaware = Bot { folder: String::new(), heard: crate::bots::Heard::Normal, ..fresh.clone() };
        let saved = settings(&a, &board, &cfg, "b-1", Some(unaware), Kept::default(), 80).unwrap();
        assert_eq!((saved.folder.as_str(), saved.heard), ("", crate::bots::Heard::Quiet));

        // Not while it's moving, nor once it has moved.
        board.bots[0].bot = bots::load_in(&a).unwrap().bots[0].clone();
        let bundle = Bundle::pack(&a, Offer::source(&a, &board, &board.bots[0], &cfg).unwrap(), &board.bots[0], &cfg, "book", "mini", BTreeMap::new()).unwrap();
        draining(&a, &bundle);
        let moving = settings(&a, &board, &cfg, "b-1", Some(Bot { updated_at: 80, ..fresh }), Kept::default(), 90).unwrap_err();
        assert!(moving.to_string().contains("moving"), "{moving}");
        assert_eq!(bots::load_in(&a).unwrap().bots[0].updated_at, 80);
    }

    /// A linked window archives or deletes a bot here as a window here does: never one that's
    /// moving, nor with a schedule it wasn't shown.
    #[test]
    fn a_linked_window_archives_and_deletes_a_bot_at_its_home() {
        let cfg = bots::tests::atlas();
        let a = scratch("put-away-archive");
        let (board, _) = example(&a, &cfg);
        put_away(&a, &board, &cfg, "b-1", None, 60).unwrap();
        assert_eq!(bots::load_in(&a).unwrap().bots[0].archived_at, Some(60));
        assert!(put_away(&a, &board, &cfg, "b-9", None, 60).is_err());

        let b = scratch("put-away-remove");
        let (board, bundle) = example(&b, &cfg);
        let shown: Vec<String> = bundle.offer.wakes.iter().map(|w| w.id.clone()).collect();
        assert!(!shown.is_empty());
        let unasked = put_away(&b, &board, &cfg, "b-1", Some(Vec::new()), 60).unwrap_err();
        assert!(unasked.to_string().contains("Since you were asked"), "{unasked}");
        assert_eq!(bots::load_in(&b).unwrap().bots.len(), 1, "nothing goes with one it wasn't shown");
        put_away(&b, &board, &cfg, "b-1", Some(shown), 70).unwrap();
        assert!(bots::load_in(&b).unwrap().bots.is_empty());

        // One this version can't read isn't in the list you're asked about, so nothing goes from here.
        let d = scratch("put-away-unread");
        let (board, _) = example(&d, &cfg);
        std::fs::write(d.join("schedules.json"), r#"{ "schedules": [{ "id": "s-new", "name": "From later", "when": { "kind": "someday" }, "run": { "to": "bot", "bot": "b-1" } }] }"#).unwrap();
        let unread = put_away(&d, &board, &cfg, "b-1", Some(Vec::new()), 60).unwrap_err();
        assert!(unread.to_string().contains("From later"), "{unread}");
        assert_eq!(bots::load_in(&d).unwrap().bots.len(), 1);

        let c = scratch("put-away-moving");
        let (board, bundle) = example(&c, &cfg);
        draining(&c, &bundle);
        assert!(put_away(&c, &board, &cfg, "b-1", None, 60).is_err());
        assert_eq!(bots::load_in(&c).unwrap().bots[0].archived_at, None);
    }

    /// A bot goes only where its schedules' commands still wait for you, one you said no to among
    /// them, which nothing but its mark keeps off.
    #[test]
    fn a_bot_whose_schedules_wait_for_you_moves_only_where_they_go_on_waiting() {
        let wake = |denied_at: Option<Option<i64>>| schedules::Schedule {
            only_if: "test -f ready".into(),
            command_ask: denied_at.map(|denied_at| schedules::CommandAsk { id: "schedule-ask-1".into(), session: "claude:claude:a".into(), at: 1, denied_at }),
            ..Default::default()
        };
        for asks in [wake(Some(None)), wake(Some(Some(2)))] {
            let wakes = [wake(None), asks];
            assert!(keeps_asks(&wakes, true, "Studio").is_ok());
            assert_eq!(keeps_asks(&wakes, false, "Studio").unwrap_err().to_string(), "Update Codealong on Studio to move this bot: that version would run shell commands of its schedules that you haven't allowed.");
        }
        assert!(keeps_asks(&[wake(None)], false, "Studio").is_ok(), "one you allowed moves as before");
    }

    #[test]
    fn a_linked_window_reads_a_bots_notes_but_never_past_a_link_or_out_of_a_boundary() {
        let cfg = bots::tests::atlas();
        let dir = scratch("linked-notes");
        let (board, _) = example(&dir, &cfg);
        let path = dir.join("bots/b-1/notes.md");
        let read = notes(&dir, &board, &cfg, "b-1").unwrap();
        assert_eq!((read.text.as_str(), read.clipped, read.at), ("day one", false, util::mtime_ms(&path)));
        assert!(read.at.is_some());
        assert!(notes(&dir, &board, &cfg, "b-9").is_err());

        // Longer than a window lays out: what fits, cut between two characters.
        std::fs::write(&path, format!("a{}", "é".repeat(NOTES_MAX as usize / 2))).unwrap();
        let long = notes(&dir, &board, &cfg, "b-1").unwrap();
        assert!(long.clipped && long.text.ends_with('é'));
        assert_eq!(long.text.len() as u64, NOTES_MAX - 1);

        std::fs::remove_file(&path).unwrap();
        assert_eq!(notes(&dir, &board, &cfg, "b-1").unwrap(), Notes::default(), "a bot that has written none yet");
        #[cfg(unix)]
        {
            let elsewhere = dir.join("elsewhere.md");
            std::fs::write(&elsewhere, "not its own").unwrap();
            std::os::unix::fs::symlink(&elsewhere, &path).unwrap();
            assert!(notes(&dir, &board, &cfg, "b-1").unwrap_err().to_string().contains("read them on its home machine"));
            std::fs::remove_file(&path).unwrap();
        }

        // Its account put inside a boundary since: what it wrote there stays there.
        std::fs::write(&path, "day two").unwrap();
        let walled = Config { boundaries: vec![config::BoundaryCfg { name: "Private".into(), accounts: vec!["atlas".into()], ..Default::default() }], ..cfg.clone() };
        let refused = notes(&dir, &board, &walled, "b-1").unwrap_err().to_string();
        assert!(refused.contains("inside a boundary"), "{refused}");
    }

    #[test]
    fn only_a_machine_that_knows_linked_settings_is_asked_for_them() {
        let ask = |action| serde_json::to_value(Request { device: String::new(), action }).unwrap();
        let settings = ask(Action::Settings { bot: "b-1".into(), save: None, takes: None, heard: Some(crate::bots::Heard::Normal) });
        assert_eq!(knows(&settings), (codealong_peer::proto::BOT_SETTINGS, "to change this bot from here."));
        let empty_takes = ask(Action::Settings { bot: "b-1".into(), save: None, takes: Some("  ".into()), heard: None });
        assert_eq!(knows(&empty_takes).0, codealong_peer::proto::BOT_SETTINGS);
        let with_takes = ask(Action::Settings { bot: "b-1".into(), save: None, takes: Some("UI polish".into()), heard: None });
        assert_eq!(knows(&with_takes), (codealong_peer::proto::BOT_TAKES, "to save what this bot takes in the quick panel."));
        let loud = ask(Action::Settings { bot: "b-1".into(), save: None, takes: None, heard: Some(crate::bots::Heard::Loud) });
        assert_eq!(knows(&loud).0, codealong_peer::proto::HEARD);
        // A machine of v0.64.0 knows what a bot takes and nothing of how much you hear of it.
        let both = ask(Action::Settings { bot: "b-1".into(), save: None, takes: Some("UI polish".into()), heard: Some(crate::bots::Heard::Quiet) });
        assert_eq!(knows(&both).0, codealong_peer::proto::HEARD);
        let moves = |heard, takes: &str, known: &[&str]| keeps_settings(&Bot { heard, takes: takes.into(), ..Bot::default() }, |what| known.contains(&what), "Studio").map_err(|e| e.to_string());
        use codealong_peer::proto::{BOT_TAKES, HEARD};
        assert_eq!(moves(crate::bots::Heard::Normal, "UI polish", &[BOT_TAKES]), Ok(()));
        assert_eq!(moves(crate::bots::Heard::Loud, "UI polish", &[BOT_TAKES, HEARD]), Ok(()));
        assert_eq!(moves(crate::bots::Heard::Loud, "", &[BOT_TAKES]).unwrap_err(), "Update Codealong on Studio to move this bot: that version would drop that it's Loud.");
        assert!(moves(crate::bots::Heard::Quiet, "", &[BOT_TAKES]).is_err() && moves(crate::bots::Heard::Normal, "UI polish", &[]).is_err());
        // Peers without BOT_TAKES allow empty takes (edits and moves) and refuse non-empty takes.
        assert!(keeps_takes("", false, "Studio", "to move this bot.").is_ok());
        assert!(keeps_takes("   ", false, "Studio", "to save takes.").is_ok());
        assert!(keeps_takes("UI polish", true, "Studio", "to move this bot.").is_ok());
        assert!(keeps_takes("UI polish", false, "Studio", "to move this bot.").unwrap_err().to_string().starts_with("Update Codealong on Studio"));
        assert_eq!(knows(&ask(Action::Schedules { bot: "b-1".into(), save: None })).0, codealong_peer::proto::BOT_HOME);
        assert_eq!(knows(&ask(Action::Cancel { ticket: "t".into() })).0, codealong_peer::proto::BOT_HOME);
        for action in [Action::Archive { bot: "b-1".into() }, Action::Remove { bot: "b-1".into(), shown: Vec::new() }] {
            assert_eq!(knows(&ask(action)).0, codealong_peer::proto::BOT_PUT_AWAY);
        }
        assert_eq!(knows(&ask(Action::Notes { bot: "b-1".into() })), (codealong_peer::proto::BOT_NOTES, "to read its bots' notes from here."));
    }

    #[test]
    fn linked_edits_cannot_change_the_target_shell_or_stale_settings() {
        let a = scratch("move-edits");
        let (_, bundle) = example(&a, &bots::tests::atlas());
        let old = &bundle.offer.wakes[0];
        let edit = |s| edit_wake(&mut [old.clone()], s);
        let mut s = old.clone();
        s.run.bot = "b-2".into();
        assert!(edit(s).is_err());
        assert!(edit(Schedule { updated_at: 90, ..old.clone() }).is_err());
        assert!(edit(Schedule { only_if: "false".into(), ..old.clone() }).is_err());
        assert!(edit(Schedule { paused: true, ..old.clone() }).unwrap().paused);
        // An older window that doesn't send `takes` leaves the home's value intact; a newer one updates it.
        let current = bots::Bot { id: "b-1".into(), name: "Atlas".into(), takes: "Small tweaks".into(), updated_at: 10, ..bots::Bot::default() };
        let board = Board::default();
        let kept = edit_bot(&current, bots::Bot { name: "Atlas".into(), updated_at: 10, ..bots::Bot::default() }, Kept::default(), &board).unwrap();
        assert_eq!(kept.takes, "Small tweaks");
        let updated = edit_bot(&current, bots::Bot { name: "Atlas".into(), updated_at: 10, ..bots::Bot::default() }, Kept { takes: Some("UI polish".into()), ..Kept::default() }, &board).unwrap();
        assert_eq!(updated.takes, "UI polish");
    }
}
