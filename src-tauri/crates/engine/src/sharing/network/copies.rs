//! Your copies of the bots your team shares (teambots.rs). A copy is a bot of yours like any other,
//! in bots.json, that says which shared bot it's of (`Bot::shared`): it runs here, on your accounts,
//! woken by you and what you set up. What the team has of it is said in the room by its records,
//! and what bots.json has is what they're kept to (`owed`): this computer has a copy, or no longer
//! does, going by this version of the definition, however it came to be so (added, deleted, moved to
//! another of your computers).
//!
//! A definition someone changed waits for you (`settle`); one you change in the bot's settings goes
//! to everyone, and is theirs to accept (`saved`). Once a bot is no longer shared, your copy goes on
//! as a bot of your own, with the instructions it had and what the team knew (`parted`). All of it is
//! your user's to do but `remember`, which is how a copy adds to what every copy knows.

use std::path::Path;

use anyhow::{anyhow, bail, ensure, Result};

use super::super::teambots::{BotTeam, Definition, Edit, Shared, TeamBots, KNOWS_LEN};
use super::*;
use crate::bots::{self, Bot, CopyOf};
use crate::config::Config;

/// A shared bot's id as an answer says which bot it's from (botasks.rs `ANSWER`): the same for
/// everyone's copy.
pub(super) fn answers_as(shared: &str) -> String {
    shared.get(..32).unwrap_or(shared).to_string()
}

/// Whether this computer's copy of `bot` is the one to answer what a person of yours wrote on
/// computer `author`: theirs there, else the same one of your copies whichever computer looks.
pub(super) fn answers_here(r: &Room, bot: &Shared, me: &str, author: &str) -> bool {
    if r.person_id(author) != r.person_id(me) { return false; }
    let mine = || bot.copies.keys().filter(|c| r.person_id(c) == r.person_id(me));
    mine().find(|c| *c == author).or_else(|| mine().next()).is_some_and(|c| c == me)
}

/// What room `r` has yet to be told of this computer's copies, by the bots it has.
fn owed(r: &Room, me: &str, shared: &[Shared], here: &[Bot]) -> Vec<Edit> {
    let mine: Vec<&CopyOf> = here.iter().filter_map(|b| b.shared.as_ref()).filter(|c| c.room == r.id).collect();
    shared.iter().filter_map(|s| {
        let said = s.copies.get(me);
        match mine.iter().find(|c| c.id == s.id) {
            Some(c) if said.is_none_or(|x| x.on != c.version) => Some(Edit::Copy { bot: s.id.clone(), on: c.version.clone() }),
            None if said.is_some() => Some(Edit::Drop { bot: s.id.clone() }),
            _ => None,
        }
    }).collect()
}

/// Team memory as a copy's sessions read it, latest first.
fn memory_file(r: &Room, project: &str, bot: &Shared) -> String {
    let mut out = format!("# What {} knows, across the {project} team\n\nWritten by teammates and their copies, latest first. Codealong keeps this file current: add to it with `codealong bot remember`, not by editing it.\n", bot.now.name);
    for k in bot.memory.iter().rev() {
        let name = r.member(r.person_id(&k.author)).map_or("Someone who left", |m| m.name.as_str());
        let by = if k.by_hand { name.to_string() } else { format!("{name}’s copy") };
        let from = if k.from.is_empty() { String::new() } else { format!(", from {}", k.from) };
        out.push_str(&format!("\n- {} ({by}{from}, {})\n", k.text.replace('\n', "\n  "), &crate::util::iso_utc(k.at)[..10]));
    }
    if bot.memory.is_empty() { out.push_str("\nNothing yet.\n"); }
    out
}

/// Your copy as a bot of your own again: the instructions it went by with what you added, and what
/// the team `knew` kept in its notes (as its file has it where the room is gone), since the file
/// goes with the sharing. The notes first: one whose notes can't be written is still a copy, and
/// tried again.
fn parted(support: &Path, bot: &Bot, knew: Option<String>, cfg: &Config, now: i64) -> Result<Bot> {
    let dir = bots::folder_in(support, &bot.id);
    let memory = dir.join(bots::prompt::TEAM_MEMORY);
    if let Some(knew) = knew.or_else(|| std::fs::read_to_string(&memory).ok()) {
        let notes = dir.join("notes.md");
        let had = match std::fs::read_to_string(&notes) {
            Ok(had) => had,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(e.into()),
        };
        let kept = format!("From when your team shared you:\n\n{knew}");
        // Written by a try that then couldn't save the bot.
        if !had.contains(&kept) {
            std::fs::create_dir_all(&dir)?;
            store::write(&notes, format!("{}\n\n{kept}", had.trim_end()).trim_start().as_bytes())?;
        }
    }
    let own = Bot { prompt: [bot.prompt.trim(), bot.own.trim()].iter().filter(|p| !p.is_empty()).copied().collect::<Vec<_>>().join("\n\n"), own: String::new(), shared: None, ..bot.clone() };
    let saved = bots::save_copy_in(support, own, cfg, now)?;
    match std::fs::remove_file(&memory) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(saved),
    }
}

/// The change draft `bot` of your copy `was` makes to what the team shares of it, over `latest`, its
/// version now. Refused for a draft made before your copy was as it is (a window behind, saving
/// something else of the bot): it would put back for everyone what was taken out since, and what's
/// published can't be taken back.
fn change_of(was: &Bot, bot: &Bot, latest: &str, by: impl FnOnce() -> String) -> Result<Edit> {
    let c = copy_of(was)?;
    ensure!(bot.shared.as_ref().is_some_and(|d| (&d.room, &d.id, &d.version) == (&c.room, &c.id, &c.version)), "{} was shared or changed since this was opened. Open it again, then make your change.", was.name);
    ensure!(c.version == latest, "{} changed the shared instructions. Accept theirs before you change them.", by());
    let to = Definition::of(bot);
    to.check()?;
    Ok(Edit::Change { bot: c.id.clone(), after: c.version.clone(), to })
}

/// Whether what a session on `account` says may go to `project`'s team: not from inside a
/// boundary group unless it allows `project`'s team (`share_teams`).
fn may_tell(cfg: &Config, project: &str, account: Option<&str>) -> Result<()> {
    let account = account.ok_or_else(|| anyhow!("Codealong can't tell which account this session is on."))?;
    ensure!(crate::boundary::allows_team(cfg, account, project), "{account} is in a boundary, which keeps what its sessions say from the team. Tell your user what's worth adding: they can add it under Team memory in your settings.");
    Ok(())
}

/// A change to the bots your teams share, as a window or `codealong bot remember` asks for it.
#[derive(Debug, serde::Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "TeamBotOp"))]
#[serde(tag = "op", rename_all = "kebab-case")]
pub enum Op {
    /// Shares your bot with its project's team, yours its first copy: what everyone's copy is told,
    /// what stays with yours, and what the team's memory starts with. `room` is the team's as you
    /// were shown it: what's published can't be taken back.
    Share { bot: String, room: String, prompt: String, own: String, memory: Vec<String> },
    /// Adds your copy, on this computer, of bot `id` that room `room`'s team shares: `bot` says
    /// where it works, what it runs on and what you add, and `version` the instructions you read.
    Add { room: String, id: String, version: String, bot: Box<Bot> },
    /// Takes the shared instructions as someone changed them, or keeps the ones your copy has.
    Settle { bot: String, version: String, accept: bool },
    /// Stops sharing it for everyone, each copy going on as its person's own.
    Stop { bot: String },
    /// Adds something every copy should know, written by you, or removes an entry for everyone.
    Know { room: String, id: String, text: String },
    Forget { room: String, id: String, entry: String },
    /// Adds what a copy learned, from its session now (`remember`).
    Remember { text: String, ask: Option<String>, session: Option<String> },
}

impl Op {
    /// A copy's own session asks for it, where any other is its user's alone.
    pub fn by_a_copy(&self) -> bool {
        matches!(self, Op::Remember { .. })
    }
}

/// Makes the change, and answers with your bot as it's saved where it changed one. `caller` is the
/// session the call was traced to, if one.
pub fn apply(engine: &Handle, op: Op, caller: Option<&str>) -> Result<Option<Bot>> {
    let cfg = config::current()?;
    match op {
        Op::Share { bot, room, prompt, own, memory } => share(engine, &cfg, &bot, &room, &prompt, &own, memory).map(Some),
        Op::Add { room, id, version, bot } => add(engine, &cfg, &room, &id, &version, *bot).map(Some),
        Op::Settle { bot, version, accept } => settle(engine, &cfg, &bot, &version, accept).map(Some),
        Op::Stop { bot } => stop(engine, &cfg, &bot).map(Some),
        Op::Know { room, id, text } => started(engine)?.write_bot(&room, Edit::Know { bot: id, text, from: String::new(), by_hand: true, thread: String::new() }).map(|_| None),
        Op::Forget { room, id, entry } => started(engine)?.write_bot(&room, Edit::Forget { bot: id, entry }).map(|_| None),
        Op::Remember { text, ask, session } => remember(engine, &cfg, caller, session.as_deref(), &text, ask.as_deref()).map(|_| None),
    }
}

/// A bot's save (calls.rs `bot_op`) that changes what its team shares of it, by its user's hand
/// alone (`user`); none for any other.
pub fn shared_save(engine: &Handle, cfg: &Config, op: &bots::Op, user: impl FnOnce() -> Result<(), String>) -> Option<Result<bots::OpResult, String>> {
    let bots::Op::Save { bot } = op else { return None };
    if !mine(&bot.id).is_ok_and(|was| was.shared.is_some() && !bots::same_definition(&was, bot)) { return None; }
    if let Err(why) = user() { return Some(Err(why)); }
    saved(engine, cfg, bot).map(|r| r.map(bots::OpResult::Bot).map_err(crate::util::words))
}

impl Service {
    /// Keeps the rooms to the copies this computer has, and the copies to their rooms: each tick.
    pub(super) fn keep_copies(&self) {
        let support = config::support_dir();
        let mut files = vec![];
        let mut over = vec![];
        {
            let mut state = self.lock();
            // Read with the rooms held: a copy is saved before its room is told of it, so one the
            // room has been told of is here. A bots.json that doesn't read says nothing of what is.
            let Ok(here) = bots::load_cached() else { return };
            let me = state.local.me.clone();
            let mut tell: Vec<(String, Vec<Edit>)> = vec![];
            for (project, r) in state.local.rooms.iter().filter(|(_, r)| !r.revoked && r.waiting.is_none()) {
                let shared = r.shared_bots();
                for b in here.bots.iter().filter(|b| b.shared.as_ref().is_some_and(|c| c.room == r.id)) {
                    let id = &b.shared.as_ref().unwrap().id;
                    match shared.iter().find(|s| s.id == *id) {
                        Some(s) => files.push((b.id.clone(), memory_file(r, project, s))),
                        // One this computer hasn't been told of yet, its history still coming, waits.
                        None => if let Some(was) = r.stopped_sharing(id) { over.push((b.clone(), Some(memory_file(r, project, &was)))); },
                    }
                }
                let edits = owed(r, &me, &shared, &here.bots);
                if !edits.is_empty() { tell.push((project.clone(), edits)); }
            }
            // A team you've left shares nothing with you.
            let known: BTreeSet<&str> = state.local.rooms.values().filter(|r| !r.revoked).map(|r| r.id.as_str()).collect();
            over.extend(here.bots.iter().filter(|b| b.shared.as_ref().is_some_and(|c| !known.contains(c.room.as_str()))).map(|b| (b.clone(), None)));
            // Copied only when there's something to write: a room holds its whole history.
            if !tell.is_empty() {
                let mut next = state.local.clone();
                let mut told = vec![];
                for (project, edits) in tell {
                    let Some(r) = next.rooms.get_mut(&project) else { continue };
                    for edit in edits {
                        if let Err(e) = r.write_bot(&me, &self.secret, edit, now_ms()) { eprintln!("Shared bots: {e:#}"); }
                    }
                    told.push(r.id.clone());
                }
                if let Err(e) = next.save(&self.path) { eprintln!("Shared bots: {e:#}"); return; }
                state.local = next;
                for room in told { state.live.entry(room).or_default().synced.clear(); }
            }
        }
        for (bot, text) in files {
            let path = bots::folder_in(&support, &bot).join(bots::prompt::TEAM_MEMORY);
            if std::fs::read_to_string(&path).is_ok_and(|was| was == text) { continue; }
            let wrote = path.parent().map_or(Ok(()), std::fs::create_dir_all).map_err(anyhow::Error::from).and_then(|_| store::write(&path, text.as_bytes()));
            if let Err(e) = wrote { eprintln!("Shared bots: {e:#}"); }
        }
        if over.is_empty() { return; }
        let Ok(cfg) = config::current() else { return };
        for (b, knew) in over {
            if let Err(e) = parted(&support, &b, knew, &cfg, now_ms()) { eprintln!("Shared bots: {e:#}"); }
        }
    }

    /// Writes one change to room `room`'s shared bots, and syncs it.
    fn write_bot(&self, room: &str, edit: Edit) -> Result<String> {
        let mut state = self.lock();
        let mut next = state.local.clone();
        let me = next.me.clone();
        let r = next.rooms.values_mut().find(|r| r.id == room).ok_or_else(|| anyhow!("This computer has left that team."))?;
        let id = r.write_bot(&me, &self.secret, edit, now_ms())?;
        next.save(&self.path)?;
        state.local = next;
        state.live.entry(room.into()).or_default().synced.clear();
        drop(state);
        self.prompt();
        Ok(id)
    }

    fn shared(&self, room: &str, id: &str) -> Result<Shared> {
        self.lock().local.rooms.values().find(|r| r.id == room && !r.revoked).and_then(|r| r.shared_bots().into_iter().find(|b| b.id == id))
            .ok_or_else(|| anyhow!("The team no longer shares that bot."))
    }
}

fn mine(bot: &str) -> Result<Bot> {
    bots::load()?.bots.into_iter().find(|b| b.id == bot).ok_or_else(|| anyhow!("The bot is no longer here."))
}

fn copy_of(bot: &Bot) -> Result<&CopyOf> {
    bot.shared.as_ref().ok_or_else(|| anyhow!("{} isn’t shared with a team.", bot.name))
}

/// The bots your teams share, by project and then as they were shared.
pub fn list(engine: &Handle) -> Result<TeamBots> {
    let Some(s) = service(engine, false)? else { return Ok(TeamBots::default()) };
    let here = bots::load()?;
    let state = s.lock();
    let me = &state.local.me;
    let teams = state.local.rooms.iter().filter(|(_, r)| !r.revoked && r.waiting.is_none())
        .filter_map(|(project, r)| Some(BotTeam { project: project.clone(), room: r.id.clone(), you: r.member(r.person_id(me)).ok()?.name.clone() })).collect();
    let bots = state.local.rooms.iter().filter(|(_, r)| !r.revoked).flat_map(|(project, r)| r.team_bots(project, me, |id| {
        here.bots.iter().find(|b| b.shared.as_ref().is_some_and(|c| c.room == r.id && c.id == id)).map(|b| b.id.clone())
    })).collect();
    Ok(TeamBots { teams, bots })
}

/// The room of `project`'s team, while it's the one you were `shown`.
fn room_shown<'a>(local: &'a Local, project: &str, shown: &str) -> Result<&'a Room> {
    let r = local.rooms.get(project).filter(|r| !r.revoked && r.waiting.is_none()).ok_or_else(|| anyhow!("{project} has no team to share it with."))?;
    ensure!(r.id == shown, "This bot’s project or its team changed since this was opened. Open its Team tab again, then share it.");
    Ok(r)
}

/// Shares your bot `bot` with its project's team: `prompt` is what everyone's copy is told, `own`
/// what stays with yours, and `memory` what the team's memory starts with. Yours is its first copy.
fn share(engine: &Handle, cfg: &Config, bot: &str, shown: &str, prompt: &str, own: &str, memory: Vec<String>) -> Result<Bot> {
    let project = engine.board().bots.iter().find(|b| b.bot.id == bot).and_then(|b| b.project.clone())
        .ok_or_else(|| anyhow!("Have it start in one of the project’s worktrees first: a bot is shared with its project’s team."))?;
    let was = mine(bot)?;
    ensure!(was.shared.is_none(), "{} is shared already.", was.name);
    ensure!(was.archived_at.is_none(), "{} is archived. Restore it first.", was.name);
    let mut to = Bot { prompt: prompt.trim().into(), own: own.trim().into(), team: false, ..was };
    let what = Definition::of(&to);
    what.check()?;
    if let Some(why) = bots::wont_save(&to, cfg) { bail!(why); }
    if memory.iter().any(|m| m.trim().chars().count() > KNOWS_LEN) { bail!("Keep each entry of team memory under {KNOWS_LEN} characters."); }
    let s = started(engine)?;
    let room = {
        let state = s.lock();
        let r = room_shown(&state.local, &project, shown)?;
        ensure!(r.shared_bots().iter().all(|b| !b.now.name.eq_ignore_ascii_case(&what.name)), "The team shares a bot named {} already.", what.name);
        r.id.clone()
    };
    let id = s.write_bot(&room, Edit::Share(what))?;
    to.shared = Some(CopyOf { room: room.clone(), id: id.clone(), version: id.clone(), passed: None });
    let saved = match bots::save_copy_in(&config::support_dir(), to, cfg, now_ms()) {
        Ok(saved) => saved,
        Err(e) => {
            // Not shared without your own copy of it.
            s.write_bot(&room, Edit::Stop { bot: id })?;
            return Err(e);
        }
    };
    s.write_bot(&room, Edit::Copy { bot: id.clone(), on: id.clone() })?;
    for text in memory.into_iter().filter(|m| !m.trim().is_empty()) {
        s.write_bot(&room, Edit::Know { bot: id.clone(), text, from: String::new(), by_hand: true, thread: String::new() })?;
    }
    Ok(saved)
}

/// Adds your copy, on this computer, of a bot your team shares: `bot` says where it works, what it
/// runs on and what you add; who it is comes from the team.
fn add(engine: &Handle, cfg: &Config, room: &str, id: &str, version: &str, bot: Bot) -> Result<Bot> {
    let s = started(engine)?;
    let shared = s.shared(room, id)?;
    ensure!(shared.version == version, "Its instructions changed while this was open. Cancel, then add it again to read them as they are now.");
    let file = bots::load()?;
    ensure!(!file.bots.iter().any(|b| b.shared.as_ref().is_some_and(|c| c.room == room && c.id == id)), "You have a copy of {} here already.", shared.now.name);
    let slug = bots::slug_of(&shared.now.name);
    let free = std::iter::once(slug.clone()).chain((2..).map(|n| format!("{}-{n}", slug.chars().take(36).collect::<String>()))).find(|x| file.bots.iter().all(|b| b.slug != *x)).unwrap_or_default();
    let copy = Bot {
        id: String::new(), slug: free, name: shared.now.name, emoji: shared.now.emoji, prompt: shared.now.prompt, drawn: None, drawn_as: None, team: false, created_by: None,
        shared: Some(CopyOf { room: room.into(), id: id.into(), version: shared.version.clone(), passed: None }), ..bot
    };
    let saved = bots::save_copy_in(&config::support_dir(), copy, cfg, now_ms())?;
    s.write_bot(room, Edit::Copy { bot: id.into(), on: shared.version })?;
    Ok(saved)
}

/// Your word on a definition someone changed, as you were shown it (`version`): your copy goes by it
/// from its next session, or keeps the one it has, and isn't asked about that one again.
fn settle(engine: &Handle, cfg: &Config, bot: &str, version: &str, accept: bool) -> Result<Bot> {
    let b = mine(bot)?;
    let c = copy_of(&b)?.clone();
    let s = started(engine)?;
    let shared = s.shared(&c.room, &c.id)?;
    ensure!(shared.version == version, "It has changed again since. Look at the latest.");
    let to = match accept {
        true => Bot { name: shared.now.name, emoji: shared.now.emoji, prompt: shared.now.prompt, shared: Some(CopyOf { version: version.into(), passed: None, ..c.clone() }), ..b },
        false => Bot { shared: Some(CopyOf { passed: Some(version.into()), ..c.clone() }), ..b },
    };
    let saved = bots::save_copy_in(&config::support_dir(), to, cfg, now_ms())?;
    if accept { s.write_bot(&c.room, Edit::Copy { bot: c.id, on: version.into() })?; }
    Ok(saved)
}

/// Saves your copy where the save changes what the team shares of it, for everyone, each of whom
/// accepts it; none for any other save, which is an ordinary one's to make (`bots::apply_op`).
pub fn saved(engine: &Handle, cfg: &Config, bot: &Bot) -> Option<Result<Bot>> {
    let was = mine(&bot.id).ok()?;
    let c = was.shared.clone()?;
    if bots::same_definition(&was, bot) { return None; }
    let save = || {
        let to = Bot { archived_at: was.archived_at, ..bot.clone() };
        ensure!(was.archived_at.is_none(), "{} is archived. Restore it first.", was.name);
        let s = started(engine)?;
        let shared = s.shared(&c.room, &c.id)?;
        let change = change_of(&was, &to, &shared.version, || s.lock().name_of(&c.room, &shared.changed_by))?;
        if let Some(why) = bots::wont_save(&to, cfg) { bail!(why); }
        let version = s.write_bot(&c.room, change)?;
        let saved = bots::save_copy_in(&config::support_dir(), Bot { shared: Some(CopyOf { version: version.clone(), passed: None, ..c.clone() }), ..to }, cfg, now_ms())?;
        s.write_bot(&c.room, Edit::Copy { bot: c.id.clone(), on: version })?;
        Ok(saved)
    };
    Some(save())
}

/// Stops sharing your copy `bot`'s bot for everyone: each copy goes on as its person's own.
fn stop(engine: &Handle, cfg: &Config, bot: &str) -> Result<Bot> {
    let b = mine(bot)?;
    let c = copy_of(&b)?;
    let s = started(engine)?;
    s.write_bot(&c.room, Edit::Stop { bot: c.id.clone() })?;
    let knew = s.lock().local.rooms.iter().find(|(_, r)| r.id == c.room).and_then(|(project, r)| Some(memory_file(r, project, &r.stopped_sharing(&c.id)?)));
    parted(&config::support_dir(), &b, knew, cfg, now_ms())
}

/// Adds what a copy learned, from its session now (`caller`, or the one its own tools were started
/// for, as botasks.rs `answering` takes them). `ask` is the ask it learned it in, whose thread the
/// entry says it's from.
fn remember(engine: &Handle, cfg: &Config, caller: Option<&str>, claimed: Option<&str>, text: &str, ask: Option<&str>) -> Result<String> {
    ensure!(caller.is_none() || claimed.is_none_or(|k| Some(k) == caller), "A session speaks only for itself.");
    let owned = bots::sessions(&bots::load()?, &crate::schedules::load_runs()?);
    let key = caller.or(claimed);
    let speaks = key.and_then(|k| owned.get(k)).filter(|b| b.current).ok_or_else(|| anyhow!("Only a shared bot’s session now adds to its team’s memory: write in it yourself in the bot’s settings in Codealong."))?;
    let b = mine(&speaks.id)?;
    let c = copy_of(&b)?;
    let s = started(engine)?;
    let project = s.lock().local.rooms.iter().find_map(|(p, r)| (r.id == c.room).then(|| p.clone())).unwrap_or_default();
    may_tell(cfg, &project, key.and_then(crate::boundary::account_of_key))?;
    let (from, thread) = match ask {
        Some(ask) => s.asked_where(ask, &b.id)?,
        None => Default::default(),
    };
    s.write_bot(&c.room, Edit::Know { bot: c.id.clone(), text: text.into(), from, by_hand: false, thread })
}

impl State {
    fn name_of(&self, room: &str, computer: &str) -> String {
        self.local.rooms.values().find(|r| r.id == room).and_then(|r| r.member(r.person_id(computer)).ok()).map_or_else(|| "Someone".into(), |m| m.name.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iroh::SecretKey;

    fn copy(room: &str, id: &str, version: &str) -> Bot {
        Bot { id: "b-1".into(), slug: "deploys".into(), name: "Deploys".into(), prompt: "Look after deploys.".into(), own: "Keep it short.".into(),
            shared: Some(CopyOf { room: room.into(), id: id.into(), version: version.into(), passed: None }), ..Bot::default() }
    }

    fn room() -> (Room, SecretKey, String) {
        let key = SecretKey::generate();
        let me = peerproto::key_hex(&key.public());
        let mut r = Room::create("Northwind", &me, "Alex").unwrap();
        r.history = Some(Default::default());
        r.issue(&key).unwrap();
        (r, key, me)
    }

    fn definition() -> Definition {
        Definition { name: "Deploys".into(), emoji: String::new(), prompt: "Look after deploys.".into() }
    }

    #[test]
    fn a_room_is_told_what_copies_a_computer_has_once_and_when_they_go() {
        let (mut r, key, me) = room();
        let id = r.write_bot(&me, &key, Edit::Share(definition()), 1).unwrap();
        let settle = |r: &mut Room, here: &[Bot]| {
            let edits = owed(r, &me, &r.shared_bots(), here);
            let n = edits.len();
            for e in edits { r.write_bot(&me, &key, e, 2).unwrap(); }
            (n, r.shared_bots()[0].copies.get(&me).map(|c| c.on.clone()))
        };
        assert_eq!(settle(&mut r, &[]), (0, None), "shared, and no copy here");
        let here = [copy(&r.id, &id, &id)];
        assert_eq!(settle(&mut r, &here), (1, Some(id.clone())));
        assert_eq!(settle(&mut r, &here), (0, Some(id.clone())), "told once");
        let later = "e".repeat(64);
        let accepted = [copy(&r.id, &id, &later)];
        assert_eq!(settle(&mut r, &accepted), (1, Some(later.clone())), "one that accepted a change");
        assert_eq!(settle(&mut r, &[copy("another room", &id, &id)]), (1, None), "deleted, or moved away");
    }

    #[test]
    fn a_bot_is_shared_only_with_the_team_its_page_showed() {
        let (r, _, me) = room();
        let id = r.id.clone();
        let mut local = Local { me, ..Default::default() };
        local.add("Northwind", r).unwrap();
        assert_eq!(room_shown(&local, "Northwind", &id).unwrap().id, id);
        assert!(room_shown(&local, "Northwind", "the team it had before").is_err_and(|e| e.to_string().contains("changed since")));
        assert!(room_shown(&local, "Atlas", &id).is_err_and(|e| e.to_string().contains("no team")));
        local.rooms.get_mut("Northwind").unwrap().revoked = true;
        assert!(room_shown(&local, "Northwind", &id).is_err());
    }

    #[test]
    fn one_of_your_copies_answers_you_the_one_where_you_wrote_first() {
        let (mut r, key, me) = room();
        let [mini, sam] = [(), ()].map(|_| peerproto::key_hex(&SecretKey::generate().public()));
        for (id, name) in [(&mini, "Mini"), (&sam, "Sam")] { r.members.push(ProjectMember { id: id.clone(), name: name.into(), comment: true }); }
        r.issue(&key).unwrap();
        for id in [&me, &mini] {
            let claim = r.claim(id, &crate::sharing::account::Keys::new([29; 32])).unwrap();
            r.witness(&key, id, *claim).unwrap();
        }
        assert_eq!(r.person_id(&mini), r.person_id(&me));
        let bot = |copies: &[&String]| Shared {
            id: "d".repeat(64), author: me.clone(), at: 0, now: definition(), version: String::new(), changed_by: me.clone(), changed_at: 0, memory: vec![],
            copies: copies.iter().map(|c| ((*c).clone(), crate::sharing::teambots::Copy { on: String::new(), since: 0 })).collect(),
        };
        assert!(answers_here(&r, &bot(&[&me, &sam]), &me, &me));
        assert!(!answers_here(&r, &bot(&[&me, &sam]), &me, &sam), "Sam’s own copy answers Sam");
        assert!(!answers_here(&r, &bot(&[&sam]), &me, &me), "you have none");
        let both = bot(&[&me, &mini]);
        assert!(answers_here(&r, &both, &mini, &mini) && !answers_here(&r, &both, &me, &mini));
        assert!(answers_here(&r, &bot(&[&mini]), &mini, &me), "written here, its only copy there");
    }

    #[test]
    fn a_copy_no_longer_shared_goes_on_with_its_instructions_and_what_the_team_knew() {
        let support = crate::fixtures::scratch("parted");
        let cfg = Config::default();
        let saved = bots::save_copy_in(&support, Bot { id: String::new(), ..copy("r", "i", "v") }, &cfg, 1).unwrap();
        let dir = bots::folder_in(&support, &saved.id);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("notes.md"), "Mine.\n").unwrap();
        std::fs::write(dir.join(bots::prompt::TEAM_MEMORY), "- Run migrate first.\n").unwrap();
        let own = parted(&support, &saved, None, &cfg, 2).unwrap();
        assert_eq!((own.prompt.as_str(), own.own.as_str(), &own.shared), ("Look after deploys.\n\nKeep it short.", "", &None));
        let notes = std::fs::read_to_string(dir.join("notes.md")).unwrap();
        assert!(notes.starts_with("Mine.\n\n") && notes.contains("Run migrate first."), "{notes}");
        assert!(!dir.join(bots::prompt::TEAM_MEMORY).exists());
    }

    #[test]
    fn one_whose_notes_cant_be_written_stays_a_copy_and_is_tried_again() {
        let support = crate::fixtures::scratch("parted-again");
        let cfg = Config::default();
        let saved = bots::save_copy_in(&support, Bot { id: String::new(), ..copy("r", "i", "v") }, &cfg, 1).unwrap();
        let notes = bots::folder_in(&support, &saved.id).join("notes.md");
        std::fs::create_dir_all(&notes).unwrap();
        assert!(parted(&support, &saved, Some("- Known.\n".into()), &cfg, 2).is_err());
        assert!(bots::load_in(&support).unwrap().bots[0].shared.is_some());
        std::fs::remove_dir(&notes).unwrap();
        for _ in 0..2 { parted(&support, &saved, Some("- Known.\n".into()), &cfg, 3).unwrap(); }
        assert_eq!(std::fs::read_to_string(&notes).unwrap().matches("- Known.").count(), 1);
    }

    #[test]
    fn what_came_with_the_stop_is_in_what_a_copy_is_left_with() {
        let (mut r, key, me) = room();
        let mut write = |edit| r.write_bot(&me, &key, edit, 1).unwrap();
        let know = |bot: &str, text: &str| Edit::Know { bot: bot.into(), text: text.into(), from: String::new(), by_hand: true, thread: String::new() };
        let id = write(Edit::Share(definition()));
        let gone = write(know(&id, "No longer so."));
        write(know(&id, "Added while it slept."));
        write(Edit::Forget { bot: id.clone(), entry: gone });
        write(Edit::Stop { bot: id.clone() });
        let text = memory_file(&r, "Northwind", &r.stopped_sharing(&id).unwrap());
        assert!(r.shared_bots().is_empty() && text.contains("Added while it slept.") && !text.contains("No longer so."), "{text}");
    }

    #[test]
    fn a_draft_from_before_your_copy_was_as_it_is_changes_nothing_for_the_team() {
        let was = copy("r", "i", "v2");
        let change = |draft: Bot, latest: &str| change_of(&was, &draft, latest, || "Sam".into());
        let edited = Bot { prompt: "Look after staging.".into(), ..was.clone() };
        assert!(matches!(change(edited.clone(), "v2"), Ok(Edit::Change { after, to, .. }) if after == "v2" && to.prompt == "Look after staging."));
        assert!(change(Bot { shared: None, prompt: "Mine: ~/keys. Look after deploys.".into(), ..was.clone() }, "v2").is_err(), "opened before it was shared");
        assert!(change(Bot { shared: copy("r", "i", "v1").shared, ..edited.clone() }, "v2").is_err(), "opened before a change was accepted");
        assert!(change(edited, "v3").unwrap_err().to_string().starts_with("Sam changed"));
    }

    #[test]
    fn a_session_inside_a_boundary_group_adds_nothing_to_team_memory() {
        let account = |name: &str| format!("[[accounts]]\nname = \"{name}\"\nharness = \"claude\"\nhome = \"~/.{name}\"\n\n");
        let mut cfg = crate::config::load_text(&format!("{}{}[[routing.groups]]\nname = \"kept\"\nboundary = true\nmembers = [{{ account = \"kept-claude\" }}]\n", account("kept-claude"), account("open-claude"))).unwrap();
        assert!(may_tell(&cfg, "Northwind", Some("kept-claude")).unwrap_err().to_string().contains("boundary"));
        assert!(may_tell(&cfg, "Northwind", Some("open-claude")).is_ok() && may_tell(&cfg, "Northwind", Some("other")).is_ok());
        assert!(may_tell(&cfg, "Northwind", None).is_err());
        cfg.boundaries[0].share_teams = vec!["Northwind".into()];
        assert!(may_tell(&cfg, "Northwind", Some("kept-claude")).is_ok());
        assert!(may_tell(&cfg, "Other", Some("kept-claude")).unwrap_err().to_string().contains("boundary"));
    }

    #[test]
    fn a_copys_file_says_who_knows_each_thing_and_where_from() {
        let (mut r, key, me) = room();
        let id = r.write_bot(&me, &key, Edit::Share(definition()), 1).unwrap();
        assert!(memory_file(&r, "Northwind", &r.shared_bots()[0]).ends_with("Nothing yet.\n"));
        r.write_bot(&me, &key, Edit::Know { bot: id.clone(), text: "Run migrate first.".into(), from: "#general".into(), by_hand: false, thread: String::new() }, 2).unwrap();
        r.write_bot(&me, &key, Edit::Know { bot: id, text: "Fridays need approval.".into(), from: String::new(), by_hand: true, thread: String::new() }, 3).unwrap();
        let text = memory_file(&r, "Northwind", &r.shared_bots()[0]);
        let (approval, migrate) = (text.find("- Fridays need approval. (Alex, ").unwrap(), text.find("- Run migrate first. (Alex’s copy, from #general, ").unwrap());
        assert!(approval < migrate, "{text}");
    }
}
