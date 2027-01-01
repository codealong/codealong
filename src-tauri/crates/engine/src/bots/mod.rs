//! Bots: an agent Codealong keeps going for you under a name of its own (`bot:security`), with a
//! standing prompt that says who it is and what it may do, notes it keeps between its sessions,
//! and the schedules that wake it (`To::Bot`). The bot is what lasts; its session doesn't. A bot has
//! one session at a time: the first message to it starts one, the rest go to it (once its turn
//! ends, when it's at work or waiting on you). That session goes on, its harness compacting its
//! conversation as it fills, and is handed its standing prompt again once it has (bots/prompt.rs
//! `compacted`). When its context has grown past `CONTEXT_CAP`, or it's set to go on only so long
//! (`fresh_after`, none for a new bot), or you start it afresh, or it's marked done, the next
//! message starts another, which goes on from the notes and is told of the one before it. The one
//! it took over from is marked done once the new one has shown (runner.rs `retire`), and the bot
//! keeps a list of them (`Track::was`), so its earlier sessions are a click away and never among
//! your sessions.
//!
//! The bots are in bots.json next to the config, written by the Bots' dialog, `codealong bot` and
//! an editor alike (store.rs `change`, under its lock). What happens to each is the scheduler's
//! (schedules/runner.rs): each bot runs there as a schedule of its own that keeps one session going
//! (`schedule`), kept in schedule-runs.json under the bot's id, and what's sent to a bot is a run
//! asked of it (`Runs::fired`): by a schedule that wakes it (`post`), by you or another session
//! (`Op::Send`), by a helper whose session it took over from (helpers.rs). So a bot's messages wait,
//! go together, resume a stopped session or start a new one as a thread schedule's runs do, through
//! the one runner.
//!
//! A bot runs on this machine alone. Its session's agent may do what any agent may, but for what
//! reaches other people or can't be undone (`refused`), and starts and messages sessions only
//! where its bot lets it (`May`).

pub mod archive;
pub mod cross;
pub mod draft;
pub mod handover;
pub mod home;
pub mod make;
pub mod merge;
pub mod owner;
mod transfer;
pub mod prompt;
pub mod tools;
pub mod voice;
pub mod switch;
pub(crate) mod run;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;

use anyhow::{bail, Result};
use codealong_peer::api;
use serde::{Deserialize, Serialize};

use crate::config::{support_dir, Config};
use crate::model::Board;
use crate::schedules::{self, rule::Zone, Fired, Leaving, Runs, Schedule, To, Track, When};
pub use codealong_model::bots::{Bot, CopyOf, Heard, Item, May, PrBot, FRESH_AFTER};

/// How much context, in tokens, a bot's session goes on with: once its harness says the latest call
/// sent more (`Session::context`), the bot's next message starts another session from its notes
/// (runner.rs `full`), never cutting a turn short. On a model with a million-token window a session
/// kept for good otherwise runs near full, and every quiet check it makes pays for all of it; one
/// that compacts sooner never reaches it. The same for every bot, orchestrators too: a bot's
/// settings are in bots.json, not config.toml, and none asked for another.
pub const CONTEXT_CAP: u64 = 300_000;

/// Whether session `s` has grown past the context a bot's session goes on with (`CONTEXT_CAP`), as
/// its harness counts its latest call (`Session::context`). A harness that doesn't say how full a
/// session is leaves it be.
pub fn past_cap(s: &crate::model::Session) -> bool {
    s.context.is_some_and(|c| c.used > CONTEXT_CAP)
}

/// The bot whose session `key` is, the one its next message would find, once that session has
/// grown past the cap (`past_cap`): what's sent to it then goes to the bot instead, whose next run
/// starts another session from its notes with it (runner.rs `full`). None for any other session.
pub fn outgrown<'a>(board: &'a Board, key: &str) -> Option<&'a Item> {
    board.session(key).filter(|(_, s)| past_cap(s))?;
    board.bots.iter().find(|b| b.session.as_deref() == Some(key))
}

/// The bot's live current session when a user message can be sent to it directly (for mid-turn
/// steering and immediate delivery) rather than queued through `Op::Send`. Returns `None` when
/// the bot has no session, its session is stopped, it waits on a harness prompt (`waits_on_you`),
/// or it has grown past `CONTEXT_CAP` (unless `now` steers into a turn already running).
pub(crate) fn live_session<'a>(board: &'a Board, item: &'a Item, now: bool) -> Option<&'a str> {
    let key = item.session.as_deref()?;
    let (_, s) = board.session(key)?;
    let can_steer_outgrown = now && crate::harness::turn_running(s);
    (s.live && !crate::send::waits_on_you(s) && (!past_cap(s) || can_steer_outgrown)).then_some(key)
}
/// What a bot is named by where a session could be: `bot:security`.
pub const PREFIX: &str = "bot:";
const WHAT: &str = "a list of bots";
/// How many of a bot's earlier sessions it lists.
pub const KEEP_PAST: usize = 50;

/// The stand-in key a bot with no live session is listed under (`bots.ts` `standIn`).
pub fn stand_in_key(id: &str) -> String {
    format!("{PREFIX}{id}")
}

/// The bot id a stand-in key names, when it starts with `bot:`.
pub fn id_of_stand_in(key: &str) -> Option<&str> {
    key.strip_prefix(PREFIX)
}

/// The bots, as written.
pub fn path() -> PathBuf {
    support_dir().join("bots.json")
}

/// Where the sessions of a bot in no project start, among Codealong's chats (`chats`): the same
/// folder for each, where any other chat has a new one (start.rs `chat_folder_in`). A harness keeps
/// what you let a session do from then on ("don't ask again") by its folder, so in a new one the
/// bot's next session would ask you all of it again.
pub(crate) fn chat_folder_in(chats: &std::path::Path, id: &str) -> PathBuf {
    chats.join(format!("bot-{}", id.trim_start_matches("b-")))
}

/// A bot's own folder: its notes, and what it keeps between sessions (runbooks, state files,
/// scripts, reports, scratch), which `bot move` carries to its new home with it (transfer.rs),
/// all but Codealong's own files there (`RESERVED`).
pub fn folder(id: &str) -> PathBuf {
    folder_in(&support_dir(), id)
}

pub(crate) fn folder_in(support: &std::path::Path, id: &str) -> PathBuf {
    folders_in(support).join(id)
}

/// The files of a bot's folder that are Codealong's, which the bot leaves be.
pub(crate) use transfer::RESERVED;

/// The folder of the bot a schedule wakes (`To::Bot`), which its shell checks are told as
/// `CODEALONG_BOT_DIR` (runner.rs), so they name it on whichever machine is the bot's home.
/// None for any other schedule, or one whose bot isn't named by an id (`b-…`, as saving it makes).
pub(crate) fn dir_of_wake(support: &std::path::Path, s: &Schedule) -> Option<PathBuf> {
    (s.run.to == To::Bot && transfer::safe_id(&s.run.bot, "b-")).then(|| folder_in(support, &s.run.bot))
}

/// The folder the bots' own folders are in.
pub(crate) fn folders_in(support: &std::path::Path) -> PathBuf {
    support.join("bots")
}

/// A bot's notes, which each of its sessions reads first and adds to.
pub fn notes(id: &str) -> PathBuf {
    folder(id).join("notes.md")
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct File {
    pub bots: Vec<Bot>,
}

impl File {
    /// The bot a name names: its id, `bot:` and its slug, its slug, or its name, whatever its case.
    pub fn find(&self, name: &str) -> Option<&Bot> {
        let name = strip_scheme(name.trim(), "codealong://bot/");
        if name.is_empty() {
            return None;
        }
        let slug = name.strip_prefix(PREFIX).unwrap_or(name);
        self.bots
            .iter()
            .find(|b| b.id == name)
            .or_else(|| self.bots.iter().find(|b| b.slug.eq_ignore_ascii_case(slug)))
            .or_else(|| self.bots.iter().find(|b| b.name.trim().eq_ignore_ascii_case(name)))
    }
}

/// Strips a `codealong://<kind>/` link prefix (case-insensitive) and trailing query/hash/slashes.
fn strip_scheme<'a>(text: &'a str, scheme: &str) -> &'a str {
    match text.get(..scheme.len()) {
        Some(start) if start.eq_ignore_ascii_case(scheme) => text[scheme.len()..].split(['?', '#']).next().unwrap_or_default().trim_end_matches('/'),
        _ => text,
    }
}

/// The schedule a bot runs as in the scheduler (runner.rs): one that keeps a session going, run
/// only when something's sent to it, its session told of the notes in the bot's own folder.
pub fn schedule(bot: &Bot) -> Schedule {
    Schedule {
        id: bot.id.clone(),
        name: bot.name.clone(),
        paused: bot.paused || bot.archived_at.is_some(),
        bot_archived: bot.archived_at.is_some(),
        when: When::Fired,
        run: schedules::Run {
            to: To::Thread,
            folder: bot.folder.clone(),
            account: bot.account.clone(),
            model: bot.model.clone(),
            effort: bot.effort.clone(),
            place: bot.place,
            prompt: prompt::standing(bot, &folder(&bot.id)),
            fresh_after: bot.fresh_after.clone(),
            ..schedules::Run::default()
        },
        // Until its log says a turn spoke to you (voice.rs).
        quiet: true,
        notes: true,
        created_at: bot.created_at,
        updated_at: bot.updated_at,
        // An agent's standing prompt is sent as Codealong's, never as yours (runner.rs `sender_for`);
        // its sessions are still the bot's, not that agent's (`start_step`).
        created_by: bot.created_by.clone(),
        bot: Some(bot.slug.clone()),
        ..Schedule::default()
    }
}

/// The schedules with the bots among them, as the scheduler runs them.
pub fn with_bots(mut file: schedules::File, bots: &File) -> schedules::File {
    let archived: HashSet<_> = bots.bots.iter().filter(|b| b.archived_at.is_some()).map(|b| &b.id).collect();
    for s in file.schedules.iter_mut().filter(|s| s.run.to == To::Bot && archived.contains(&s.run.bot)) {
        s.bot_archived = true;
        s.paused = true;
    }
    file.schedules.extend(bots.bots.iter().map(schedule));
    file
}

/// The bots, or why bots.json doesn't read. No file is no bots.
pub fn load() -> Result<File> {
    load_in(&support_dir())
}

/// Cached read of `bots.json` for background loops that poll every few seconds.
pub(crate) fn load_cached() -> Result<std::sync::Arc<File>> {
    static CACHE: crate::store::Cached<File> = crate::store::Cached::new();
    CACHE.read(&path(), WHAT)
}

pub(crate) fn load_in(support: &std::path::Path) -> Result<File> {
    Ok(crate::store::read(&support.join("bots.json"), WHAT)?.unwrap_or_default())
}

/// Changes the bots under the file's lock: `f` says what it did, or why it didn't.
pub fn change<R>(f: impl FnOnce(&mut File) -> Result<R>) -> Result<R> {
    change_in(&support_dir(), f)
}

pub(crate) fn change_in<R>(support: &std::path::Path, f: impl FnOnce(&mut File) -> Result<R>) -> Result<R> {
    let mut out = None;
    crate::store::change(&support.join("bots.json"), WHAT, |file: &mut File| {
        let r = f(file);
        let changed = r.is_ok();
        out = Some(r);
        changed
    })?;
    out.unwrap_or_else(|| bail!("Couldn't change the bots."))
}

/// A new bot's id.
pub fn new_id() -> String {
    let id = crate::start::new_session_id();
    format!("b-{}", &id[..8])
}

/// A new bot ask's id.
pub fn ask_id() -> String {
    let id = crate::start::new_session_id();
    format!("ask-{}", &id[..8])
}

/// A new bot's id that none of `file`'s bots has, from the ids `next` makes: one given a bot
/// before it's saved, which a bot's id saved over would make an edit of that bot (`save_in`).
pub fn unused_id(file: &File, next: impl FnMut() -> String) -> String {
    std::iter::repeat_with(next).find(|id| !file.bots.iter().any(|b| &b.id == id)).unwrap_or_default()
}

/// What a name comes to as a slug: lowercase letters, digits and dashes.
pub fn slug_of(name: &str) -> String {
    let mut out = String::new();
    for c in name.trim().to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.trim_end_matches('-').chars().take(40).collect::<String>().trim_end_matches('-').to_string()
}

/// Why a bot can't be saved as it is.
pub fn check(bot: &Bot, cfg: &Config) -> std::result::Result<(), String> {
    if bot.name.trim().is_empty() {
        return Err("Give it a name.".into());
    }
    if bot.slug.is_empty() || bot.slug.len() > 40 || !bot.slug.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') || bot.slug.starts_with('-') {
        return Err(format!("“{}” can't name a bot: use lowercase letters, digits and dashes, as in `security`.", bot.slug));
    }
    if bot.prompt.trim().is_empty() {
        return Err("Say who it is and what it does: its standing prompt.".into());
    }
    let account = bot.account.trim();
    if !account.is_empty() && account != "auto" && !crate::config::valid_reviewer(cfg, account) {
        return Err(format!("{account} isn't one of the accounts or routing groups."));
    }
    if let Some(m) = bot.model.as_deref().filter(|m| !crate::start::valid_model(m)) {
        return Err(format!("{m} isn't a model name Codealong can start a session on."));
    }
    if !bot.fresh_after.trim().is_empty() && schedules::duration_ms(&bot.fresh_after).is_none() {
        return Err(format!("Couldn't read “{}” as how long its session goes on: write “1d” or “12h”.", bot.fresh_after));
    }
    Ok(())
}

/// A change to the bots, as the windows and `codealong bot` ask for it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "BotOp"))]
#[serde(tag = "op", rename_all = "kebab-case")]
pub enum Op {
    /// Adds a bot, or replaces the one with its id.
    Save { bot: Bot },
    /// Makes a new bot of a session of yours, which goes on as the bot's first (`adopt_in`).
    Adopt { bot: Bot, session: String },
    /// Makes a new bot with the schedules that wake it and what it's sent first, all or none
    /// (make.rs): New bot's page, `codealong bot add`.
    Make {
        bot: Bot,
        wakes: Vec<make::Wake>,
        /// Sent as soon as it's made, as yours; empty for nothing.
        first: String,
    },
    /// Removes a bot: its session is marked done once its turn is over (`Runs::leaving`), and its
    /// notes are kept in its folder. The schedules that wake it go with it when `with_schedules` says so (Bot settings' Delete
    /// bot…, `bot remove --with-schedules`); else it isn't removed while any does.
    Remove {
        id: String,
        #[serde(default)]
        #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
        with_schedules: bool,
        /// The schedules you were shown going with it, by id: one that has begun to wake it since
        /// isn't removed unasked, and nothing is.
        #[serde(default)]
        #[cfg_attr(feature = "ts-bindings", ts(optional = nullable))]
        shown: Option<Vec<String>>,
    },
    /// Pauses a bot, so the schedules that wake it are skipped, or lets them wake it again.
    Pause { id: String, paused: bool },
    /// How much you hear of it.
    Hear { id: String, heard: Heard },
    /// Hide the bot after its current turn, refusing new work immediately, or restore it.
    Archive { id: String, archived: bool },
    /// Starts its session afresh: a new one takes over now, from its notes, and the one it had is
    /// marked done once the new one has shown.
    Fresh { id: String },
    /// Sends it a message: to its session, once it can take it, or to a new one.
    Send { id: String, text: String },
    /// Its session says something to you in its conversation (`codealong bot say`, voice.rs), with
    /// what it's about: sessions, todos, PRs and schedules.
    Say {
        text: String,
        #[serde(default)]
        about: Vec<String>,
    },
    /// Its session sets its one-line status (`codealong bot status`).
    Status { line: String },
    /// Its session asks you one or more questions (`codealong bot ask`): it goes on meanwhile,
    /// and the bot is in Needs you until you answer or dismiss them.
    Ask {
        #[serde(default)]
        #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
        title: String,
        #[serde(default)]
        #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
        text: String,
        #[serde(default)]
        #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
        question: String,
        #[serde(default)]
        #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
        choices: Vec<String>,
        #[serde(default)]
        #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
        questions: Vec<api::Question>,
        #[serde(default)]
        #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
        about: Vec<String>,
        /// The PR one of its choices merges when you pick it (merge.rs): as the bot names it, and
        /// once GitHub has been asked (`merge::resolved`), as GitHub has it.
        #[serde(default)]
        #[cfg_attr(feature = "ts-bindings", ts(optional = nullable))]
        merge: Option<codealong_peer::bots::AskMerge>,
        /// The idle sessions one of its choices archives when you pick it (archive.rs).
        #[serde(default)]
        #[cfg_attr(feature = "ts-bindings", ts(optional = nullable))]
        archive: Option<codealong_peer::bots::AskArchive>,
        /// Its helpers it asks for (`bot ask --for`), by key: a question a helper's turn ended on.
        /// Your answer goes to each as yours (actions/bots.rs `pass_on_answer`).
        #[serde(default)]
        #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
        helpers: Vec<String>,
    },
    /// You answer an open ask of bot `id` (named by `ask_id`, or `at` for legacy asks): your picks
    /// go to it as yours, the ask quoted ahead of them.
    Answer {
        id: String,
        #[serde(default)]
        #[cfg_attr(feature = "ts-bindings", ts(optional = nullable))]
        ask_id: Option<String>,
        #[serde(default)]
        at: i64,
        #[serde(default)]
        #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
        answers: BTreeMap<String, Vec<String>>,
        #[serde(default)]
        #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
        text: String,
    },
    /// Hands work to another bot to see through, hands back what another gave, or takes one back
    /// (handover.rs): by a bot's session, or you.
    HandOver { hand: handover::Do },
    /// Dismisses an open ask (by you from a window/CLI, or withdrawn by the bot's own session).
    DismissAsk {
        #[serde(default)]
        #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
        id: String,
        #[serde(default)]
        #[cfg_attr(feature = "ts-bindings", ts(optional = nullable))]
        ask_id: Option<String>,
        #[serde(default)]
        at: i64,
        #[serde(default)]
        #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
        reason: String,
    },
}

/// What `apply_op` came to.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "BotOpResult"))]
#[serde(untagged)]
pub enum OpResult {
    /// `Op::Save`, `Op::Adopt`, `Op::Make` and `Op::Pause`.
    Bot(Bot),
    /// `Op::Remove`.
    Removed { removed: String },
    /// `Op::Fresh` and `Op::Send`: what's asked of it, which goes within a few seconds.
    Sent(Fired),
    /// `Op::Say`: what it said, as its conversation has it; `Op::Answer` to Codealong's question
    /// whether its next session may cross a boundary (cross.rs): your answer, as it has it.
    Said(voice::Entry),
    /// `Op::Status`: its status line.
    Status(voice::StatusLine),
    /// `Op::HandOver`: the hand-over as it now stands.
    HandedOver(handover::HandOver),
}

/// The bot whose session `by` is, now: only a bot's current session speaks for it.
fn speaking<'a>(by: Option<&str>, board: Option<&'a Board>) -> Result<(&'a crate::model::Session, &'a crate::model::SessionBot)> {
    let Some(by) = by else { bail!("Only a bot's session speaks in its conversation, and this command isn't running in one.") };
    let Some((_, s)) = board.and_then(|b| b.session(by)) else { bail!("Codealong doesn't know the session {by}.") };
    match s.bot.as_ref() {
        Some(bot) if bot.current => Ok((s, bot)),
        Some(bot) => bail!("This session isn't {}'s any more: another took over, which speaks for it now.", bot.name),
        None => bail!("This session isn't one of Codealong's bots: only a bot's session speaks in its conversation."),
    }
}

/// Cleans and validates structured questions (or wraps a single-question shorthand into one).
fn normalize_ask_questions(title: &str, question: &str, choices: Vec<String>, raw: Vec<api::Question>) -> Result<Vec<api::Question>> {
    if !raw.is_empty() {
        if raw.len() > 1 && title.is_empty() {
            bail!("Give a multi-question ask a short title.");
        }
        let mut seen = HashSet::new();
        let mut out = Vec::with_capacity(raw.len());
        for q in raw {
            let text = q.question.trim().to_string();
            if text.is_empty() {
                bail!("Say what to ask your user.");
            }
            if !seen.insert(text.clone()) {
                bail!("Each question in an ask must have distinct wording.");
            }
            let header = q.header.map(|h| h.trim().to_string()).filter(|h| !h.is_empty());
            let options = q
                .options
                .into_iter()
                .filter_map(|o| {
                    let label = o.label.trim().to_string();
                    if label.is_empty() {
                        return None;
                    }
                    let description = o.description.map(|d| d.trim().to_string()).filter(|d| !d.is_empty());
                    Some(api::Choice { label, description, recommended: o.recommended, preview: None })
                })
                .collect();
            out.push(api::Question { question: text, header, options, multi_select: q.multi_select, form: q.form });
        }
        return Ok(out);
    }
    let q = question.trim().to_string();
    if q.is_empty() {
        bail!("Say what to ask your user.");
    }
    let options = choices
        .into_iter()
        .map(|c| c.trim().to_string())
        .filter(|c| !c.is_empty())
        .map(|label| api::Choice { label, description: None, recommended: false, preview: None })
        .collect();
    Ok(vec![api::Question { question: q, header: None, options, multi_select: false, form: None }])
}

/// Whether `a` matches the caller's target (`ask_id`, or `at` for legacy callers/asks).
fn matches_ask(a: &voice::OpenAsk, ask_id: Option<&str>, at: i64) -> bool {
    if let Some(aid) = ask_id.map(str::trim).filter(|s| !s.is_empty()) {
        return a.id == aid || a.target_key() == aid;
    }
    at > 0 && a.at == at
}

/// What an ask is about, besides its questions (`Op::Ask`): what it links to, the PR one of its
/// choices merges, the idle sessions one of its choices archives, and the helpers it asks for.
struct Asked {
    about: Vec<String>,
    merge: Option<codealong_peer::bots::AskMerge>,
    archive: Option<codealong_peer::bots::AskArchive>,
    helpers: Vec<String>,
}

/// Whether the session `key` on `board` is a helper of the bot `bot_id`'s, or a helper of one of
/// its helpers: its parent, or theirs, as far up as the board has them, is one of the bot's
/// sessions, its current one or an earlier one, which may be off the board (archived).
pub(crate) fn helps_bot(board: &Board, bot_id: &str, key: &str) -> bool {
    let Some(item) = board.bots.iter().find(|b| b.bot.id == bot_id) else { return false };
    let mine: HashSet<&str> = item.session.iter().chain(item.kept.iter()).map(String::as_str).chain(item.past.iter().map(|p| p.key.as_str())).collect();
    let mut at = key.to_string();
    let mut seen = HashSet::new();
    while seen.insert(at.clone()) {
        let Some((_, s)) = board.session(&at) else { return false };
        let Some(parent) = s.helper.as_ref().and_then(|h| h.parent.clone()) else { return false };
        let ours = mine.contains(parent.as_str()) || board.session(&parent).is_some_and(|(_, p)| p.bot.as_ref().is_some_and(|b| b.id == bot_id));
        if ours {
            return true;
        }
        at = parent;
    }
    false
}

/// What the session `by` asks you for its bot (`Op::Ask`), with one or more structured questions,
/// one of whose choices may merge a PR (`merge`, as GitHub has it once `merge::resolved`): that
/// choice says what it does in Codealong's words. One it asks for its helpers names them
/// (`helpers`), each one of its own (`helps_bot`), and links to them as what it's about too. One
/// about a PR or a todo that's another bot's is turned down.
#[allow(clippy::too_many_arguments)]
fn ask_in(support: &std::path::Path, by: Option<&str>, board: Option<&Board>, cfg: &Config, title: &str, text: &str, question: &str, choices: Vec<String>, questions: Vec<api::Question>, asked: Asked, now: i64) -> Result<voice::Entry> {
    let Asked { about, merge, archive, helpers } = asked;
    let (s, bot) = speaking(by, board)?;
    let helpers = helpers_asked_for(board, &bot.id, helpers)?;
    if merge.is_some() && !helpers.is_empty() {
        bail!("An ask for helpers can't merge a PR: ask about the merge on its own.");
    }
    if archive.is_some() && (!helpers.is_empty() || merge.is_some()) {
        bail!("An archive card goes on its own single-question ask, without a merge or `--for` helpers.");
    }
    let title = title.trim().to_string();
    let text = text.trim().to_string();
    let mut questions = normalize_ask_questions(&title, question, choices, questions)?;
    if let Some(m) = &merge {
        merge::fits(m, &questions, &[]).map_err(anyhow::Error::msg)?;
        for o in questions.iter_mut().flat_map(|q| q.options.iter_mut()).filter(|o| o.label == m.option) {
            o.description = Some(merge::described(m));
        }
    }
    let archive = match archive {
        Some(a) => {
            archive::fits(&a, &questions, &[]).map_err(anyhow::Error::msg)?;
            let Some(board) = board else {
                bail!("Codealong can't verify sessions to archive just now: ask again in a moment.");
            };
            let resolved = archive::resolve(&a, board, cfg, by, now).map_err(anyhow::Error::msg)?;
            for o in questions.iter_mut().flat_map(|q| q.options.iter_mut()).filter(|o| o.label == resolved.option) {
                o.description = Some(archive::described(&resolved));
            }
            Some(resolved)
        }
        None => None,
    };
    let mut about: Vec<String> = about.into_iter().map(|a| a.trim().to_string()).filter(|a| !a.is_empty()).collect();
    for h in &helpers {
        if !about.contains(h) {
            about.push(h.clone());
        }
    }
    // One bot asks you about a PR or a todo: the one it's with (owner.rs).
    let merges = merge.as_ref().map(|m| m.key());
    if let Some(why) = board.and_then(|b| owner::refuses(b, &owner::handed_in(support), &bot.id, about.iter().map(String::as_str).chain(merges.as_deref()))) {
        bail!(why);
    }
    let asked = voice::Entry { kind: voice::Kind::Ask, at: now, id: ask_id(), title, text, session: s.key.clone(), n: bot.n, about, questions, merge, archive, helpers, ..voice::Entry::default() };
    voice::append_in(support, &bot.id, std::slice::from_ref(&asked))?;
    Ok(asked)
}

/// The helpers an ask names (`bot ask --for`), each once, by its key on `board`: each must be a
/// helper of the bot's (`helps_bot`), since your answer goes to it as yours.
fn helpers_asked_for(board: Option<&Board>, bot_id: &str, helpers: Vec<String>) -> Result<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    for h in helpers.iter().map(|h| h.trim()).filter(|h| !h.is_empty()) {
        let Some(board) = board else { bail!("Codealong can't tell whether {h} is a helper of yours just now: ask again in a moment.") };
        let Some((_, s)) = board.session(h) else { bail!("Codealong doesn't know the session {h}: name a helper of yours by its key.") };
        if !helps_bot(board, bot_id, &s.key) {
            bail!("{h} isn't a helper of yours: an ask goes only to the helpers you started (`codealong start --helper`), since your user's answer goes to each as theirs.");
        }
        if !out.contains(&s.key) {
            out.push(s.key.clone());
        }
    }
    Ok(out)
}

/// The open ask of bot `id` that an answer names (`ask_id`, or `at` for a legacy ask), if it's
/// still open: what actions/bots.rs reads ahead of answering it, for the helpers it was for.
pub(crate) fn open_ask_in(support: &std::path::Path, id: &str, ask_id: Option<&str>, at: i64) -> Option<voice::OpenAsk> {
    voice::open_asks(&voice::read_in(support, id)).into_iter().find(|a| matches_ask(a, ask_id, at))
}

/// Your answer to `asked`, as its helpers get it (actions/bots.rs `pass_on_answer`): your picks,
/// cleaned as the bot gets them (`normalize_answers`), under the question they answer.
pub(crate) fn answer_for_helpers(asked: &voice::OpenAsk, handle: &str, answers: BTreeMap<String, Vec<String>>, text: &str) -> Result<String> {
    let answers = normalize_answers(asked, answers, text)?;
    let (_, body) = format_answer(asked, &answers);
    let id_part = if asked.id.is_empty() { String::new() } else { format!(" ({})", asked.id) };
    let what = if asked.questions.len() == 1 { asked.questions[0].question.trim().to_string() } else { asked.headline().to_string() };
    Ok(format!("Your user answered “{what}”{id_part}, which {handle} asked them for you:\n\n{body}"))
}

/// Cleans structured `answers`, falling back to plain `text` for single-question asks when
/// `answers` is empty, and requiring a non-empty answer for every question in a multi-question ask.
fn normalize_answers(asked: &voice::OpenAsk, raw: BTreeMap<String, Vec<String>>, text: &str) -> Result<BTreeMap<String, Vec<String>>> {
    let mut cleaned = BTreeMap::new();
    for (k, vals) in raw {
        let key = k.trim().to_string();
        if key.is_empty() {
            continue;
        }
        let vals: Vec<String> = vals.into_iter().map(|v| v.trim().to_string()).filter(|v| !v.is_empty()).collect();
        if !vals.is_empty() {
            cleaned.insert(key, vals);
        }
    }
    if cleaned.is_empty() {
        let t = text.trim();
        if t.is_empty() {
            bail!("Say what to answer it.");
        }
        if asked.questions.len() > 1 {
            bail!("Answer every question before submitting.");
        }
        let key = asked.questions.first().map(|q| q.question.clone()).unwrap_or_else(|| asked.headline().to_string());
        cleaned.insert(key, vec![t.to_string()]);
        return Ok(cleaned);
    }
    if asked.questions.len() > 1 {
        let missing: Vec<&str> = asked
            .questions
            .iter()
            .filter(|q| !cleaned.contains_key(&q.question))
            .map(|q| q.header.as_deref().unwrap_or(&q.question))
            .collect();
        if !missing.is_empty() {
            bail!("Answer every question before submitting (missing: {}).", missing.join(", "));
        }
    }
    Ok(cleaned)
}

/// Formats the prompt sent to the bot and the matching body stored in `Kind::You` (`voice::holds`).
fn format_answer(asked: &voice::OpenAsk, answers: &BTreeMap<String, Vec<String>>) -> (String, String) {
    let id_part = if asked.id.is_empty() { String::new() } else { format!(" ({})", asked.id) };
    if asked.questions.len() == 1 && answers.len() == 1 {
        if let Some(vals) = answers.get(&asked.questions[0].question) {
            let body = vals.join(", ");
            let prompt = format!("Your user answered your question “{}”{id_part}:\n\n{body}", asked.questions[0].question.trim());
            return (prompt, body);
        }
    }
    let mut lines = Vec::new();
    let mut seen = HashSet::new();
    for q in &asked.questions {
        if let Some(vals) = answers.get(&q.question) {
            let label = q.header.as_deref().unwrap_or(q.question.as_str()).trim();
            lines.push(format!("- {label}: {}", vals.join(", ")));
            seen.insert(q.question.as_str());
        }
    }
    for (k, vals) in answers {
        if !seen.contains(k.as_str()) {
            lines.push(format!("- {k}: {}", vals.join(", ")));
        }
    }
    let body = lines.join("\n");
    let prompt = format!("Your user answered your ask “{}”{id_part}:\n\n{body}", asked.headline());
    (prompt, body)
}

/// Your answer to an open ask of bot `id` (`Op::Answer`): sent to it as yours, the ask quoted
/// ahead of your picks as paragraphs of their own, so `voice::closing` takes its reply as yours.
/// Codealong's own question, whether its next session may start outside a boundary group, goes to
/// the scheduler instead (cross.rs `answer_in`), not to a session.
fn answer_in(support: &std::path::Path, by: Option<&str>, id: &str, ask_id: Option<&str>, at: i64, answers: BTreeMap<String, Vec<String>>, text: &str, now: i64) -> Result<OpResult> {
    if by.is_some() {
        bail!("Only its user answers a bot's question.");
    }
    let Some(bot) = load_in(support)?.find(id).cloned() else { bail!("There's no bot named {id}. `codealong bot list` lists them.") };
    let Some(asked) = voice::open_asks(&voice::read_in(support, &bot.id)).into_iter().find(|a| matches_ask(a, ask_id, at)) else {
        bail!("That question of {}'s isn't open any more: it's been answered or dismissed.", bot.name)
    };
    let answers = normalize_answers(&asked, answers, text)?;
    if let Some(why) = merge::refuses_answer(&bot.id, &asked, &answers).or_else(|| archive::refuses_answer(&bot.id, &asked, &answers)) {
        bail!(why);
    }
    if cross::is_question(&asked.id) {
        return Ok(OpResult::Said(cross::answer_in(support, &bot, &asked, answers, now)?));
    }
    let (mut prompt, body) = format_answer(&asked, &answers);
    if !asked.helpers.is_empty() {
        let links = asked.helpers.iter().map(|h| format!("[{h}](codealong://session/{h})")).collect::<Vec<_>>().join(", ");
        prompt.push_str(&format!("\n\nCodealong passes this answer on to {links} as your user's own words: don't send it to them again."));
    }
    let fired = Fired { id: schedules::fired_id(), schedule: bot.id.clone(), at: now, title: "From you".into(), text: prompt, by_hand: true, codealong: false, ..Fired::default() };
    post_locked(support, fired.clone())?;
    voice::answered_in(support, &bot.id, asked.target_key(), &body, answers, now)?;
    Ok(OpResult::Sent(fired))
}

/// Tells bot `id` something of Codealong's own (`codealong`, not yours), which its next run takes:
/// that your answer to its ask for its helpers didn't reach one (actions/bots.rs `pass_on`).
pub(crate) fn tell_in(support: &std::path::Path, id: &str, title: &str, text: String, now: i64) -> Result<()> {
    let fired = Fired { id: schedules::fired_id(), schedule: id.to_string(), at: now, title: title.into(), text, by_hand: false, codealong: true, ..Fired::default() };
    post_in(support, fired)
}

/// Dismisses an open ask: from you (closing it in the conversation and sending the bot a quiet FYI
/// so it drops it from its notes), or withdrawn by the bot's own current session (no self-wake).
fn dismiss_ask_in(support: &std::path::Path, by: Option<&str>, board: Option<&Board>, id: &str, ask_id: Option<&str>, at: i64, reason: &str, now: i64) -> Result<voice::Entry> {
    let file = load_in(support)?;
    let lookup = |name: &str| file.find(name).cloned().ok_or_else(|| anyhow::anyhow!("There's no bot named {name}. `codealong bot list` lists them."));
    let (bot, session_key, session_n) = match by {
        Some(_) => {
            let (s, sb) = speaking(by, board)?;
            let bot = lookup(&sb.id)?;
            if !id.trim().is_empty() && file.find(id).is_none_or(|b| b.id != bot.id) {
                bail!("A bot's session may only dismiss its own asks.");
            }
            (bot, s.key.as_str(), sb.n)
        }
        None => (lookup(id)?, "", 0),
    };
    let Some(asked) = voice::open_asks(&voice::read_in(support, &bot.id)).into_iter().find(|a| matches_ask(a, ask_id, at)) else {
        bail!("That ask of {}'s isn't open any more: it's already answered or dismissed.", bot.name)
    };
    if merge::under_way(&bot.id, &asked.id) {
        bail!("Codealong is merging a PR from that ask now: it closes once that's done.");
    }
    if archive::under_way(&bot.id, &asked.id) {
        bail!("Codealong is archiving sessions from that ask now: it closes once that's done.");
    }
    // Codealong's question whether its next session may cross a boundary is yours alone, and its
    // dismissal keeps what waited on it waiting, which the bot isn't told of (cross.rs).
    if cross::is_question(&asked.id) {
        if by.is_some() {
            bail!("That question is Codealong's, asking your user where {}'s next session starts: only they answer or dismiss it.", bot.name);
        }
        let entry = voice::dismissed_in(support, &bot.id, "", 0, asked.target_key(), reason, now)?;
        cross::dismissed_in(support, &bot.id, &asked.id, now)?;
        return Ok(entry);
    }
    let entry = voice::dismissed_in(support, &bot.id, session_key, session_n, asked.target_key(), reason, now)?;
    if by.is_none() {
        let id_part = if asked.id.is_empty() { String::new() } else { format!(" ({})", asked.id) };
        let why = if entry.text.is_empty() { String::new() } else { format!(" Reason: {}.", entry.text) };
        let text = format!("Your user dismissed your ask “{}”{id_part}.{why} Drop it from your open decisions; no reply needed.", asked.headline());
        let fired = Fired { id: schedules::fired_id(), schedule: bot.id.clone(), at: now, title: "Ask dismissed".into(), text, by_hand: false, codealong: true, ..Fired::default() };
        post_locked(support, fired)?;
    }
    Ok(entry)
}

/// What the session `by` says to you for its bot (`Op::Say`).
fn say_in(support: &std::path::Path, by: Option<&str>, board: Option<&Board>, text: &str, about: Vec<String>, now: i64) -> Result<voice::Entry> {
    let (s, bot) = speaking(by, board)?;
    if text.trim().is_empty() {
        bail!("Say what to tell your user.");
    }
    let about = about.into_iter().map(|a| a.trim().to_string()).filter(|a| !a.is_empty()).collect();
    let said = voice::Entry { kind: voice::Kind::Post, at: now, text: text.trim().to_string(), session: s.key.clone(), n: bot.n, about, ..voice::Entry::default() };
    voice::append_in(support, &bot.id, std::slice::from_ref(&said))?;
    Ok(said)
}

/// The status line the session `by` sets for its bot (`Op::Status`).
fn status_in(support: &std::path::Path, by: Option<&str>, board: Option<&Board>, line: &str, now: i64) -> Result<voice::StatusLine> {
    let (s, bot) = speaking(by, board)?;
    let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.is_empty() {
        bail!("Give it a line: what it's at, in a few words.");
    }
    let status = voice::StatusLine { line, at: now, session: s.key.clone() };
    voice::set_status_in(support, &bot.id, &status)?;
    Ok(status)
}

/// Makes a change to the bots. `by` is the session whose agent asked, from the command: a bot it
/// adds is its own, and what it sends goes as Codealong's, not as yours.
pub fn apply_op(op: Op, by: Option<&str>, board: Option<&Board>, cfg: &Config, now: i64) -> Result<OpResult> {
    apply_op_in(&support_dir(), op, by, board, cfg, now)
}

pub(crate) fn apply_op_in(support: &std::path::Path, op: Op, by: Option<&str>, board: Option<&Board>, cfg: &Config, now: i64) -> Result<OpResult> {
    // A PR an ask would merge is looked up on GitHub first, outside the lock.
    let op = merge::resolved(op)?;
    let _guard = home::bot_edit(support, &op, by, board)?;
    apply_locked(support, op, by, board, cfg, now)
}

/// An archived bot still owns its name, session and conversation. A stale window or
/// another device must not wake it even when it names that session directly.
pub(crate) fn available(bot: &Bot) -> Result<()> {
    if bot.archived_at.is_some() {
        bail!("{} is archived. Restore it from its conversation first.", bot.name);
    }
    Ok(())
}

/// The caller holds the same home lock as scheduler planning. Keep the session and
/// its history. On restore, rearm wakes from now even if the scheduler slept through
/// the entire archive. Never edit the bot's or an individual schedule's pause switch.
fn archive_in(support: &std::path::Path, id: &str, archived: bool, now: i64) -> Result<Bot> {
    let file = load_in(support)?;
    let Some(bot) = file.find(id) else { bail!("There's no bot named {id}.") };
    if bot.archived_at.is_some() == archived {
        return Ok(bot.clone());
    }
    if !archived {
        let file = schedules::load_in(support)?;
        let wakes: HashSet<_> = file.schedules.iter().filter(|s| s.run.to == To::Bot && s.run.bot == bot.id).map(|s| &s.id).collect();
        schedules::change_runs_in(support, |runs| {
            runs.fired.retain(|f| !wakes.contains(&f.schedule));
            for id in wakes {
                schedules::resumed(runs.of.entry(id.clone()).or_default(), now);
            }
        })?;
    }
    change_in(support, |file| {
        let Some(b) = file.bots.iter_mut().find(|b| b.id == bot.id) else { bail!("The bot is no longer here.") };
        b.archived_at = archived.then_some(now);
        b.updated_at = now;
        Ok(b.clone())
    })
}

/// A deleted bot lets its helpers go. One moved to a different machine still needs them.
fn retire_in(r: &mut Runs, id: &str, now: i64, keep_helpers: bool) {
    // What its sessions kept watch over stays theirs, the bot gone (`watched_of`).
    if let Some(Track { thread, watched, was, runs, .. }) = r.of.remove(id) {
        // Its session goes with it, as its earlier ones went once another took over,
        // and so does one starting for it that its harness didn't name yet (its run's
        // `pending`): the scheduler marks each done once its turn is over (runner.rs
        // `leaving`).
        let kept = thread.iter().map(|k| Leaving { key: k.clone(), at: now, keep_helpers, ..Leaving::default() });
        let starting = runs.into_iter().filter_map(|run| run.pending).map(|p| Leaving { pending: Some(p), at: now, ..Leaving::default() });
        for l in kept.chain(starting) {
            if l.key.is_empty() || !r.leaving.iter().any(|x| x.key == l.key) {
                r.leaving.push(l);
            }
        }
        let own = thread.map(|k| (k, watched));
        for (key, w) in own.into_iter().chain(was.into_iter().map(|p| (p.key, p.watched))).filter(|(_, w)| !w.is_empty()) {
            r.kept_watched.insert(key, w);
        }
    }
    r.fired.retain(|f| f.schedule != id);
}

pub(crate) fn apply_locked(support: &std::path::Path, op: Op, by: Option<&str>, board: Option<&Board>, cfg: &Config, now: i64) -> Result<OpResult> {
    let found = |file: &File, id: &str| -> Result<Bot> {
        match file.find(id) {
            Some(b) => Ok(b.clone()),
            None => bail!("There's no bot named {id}. `codealong bot list` lists them."),
        }
    };
    // One setting of the bot `id` names.
    let set = |id: &str, set: &dyn Fn(&mut Bot)| {
        change_in(support, |file| {
            let bot = found(file, id)?;
            let b = file.bots.iter_mut().find(|b| b.id == bot.id).expect("found");
            set(b);
            b.updated_at = now;
            Ok(b.clone())
        })
    };
    let out = match op {
        Op::Save { bot } => OpResult::Bot(save_in(support, bot, by, cfg, now)?),
        Op::Adopt { bot, session } => OpResult::Bot(adopt_in(support, bot, &session, by, board, cfg, now)?),
        Op::Make { bot, wakes, first } => OpResult::Bot(make::make_in(support, bot, wakes, &first, by, board, cfg, now)?),
        Op::Remove { id, with_schedules, shown } => {
            let bot = found(&load_in(support)?, &id)?;
            let file = schedules::load_in(support)?;
            // Those this version can't read wake it too, and go with it (schedules/unread.rs): one
            // whose id reads is asked about as the others are.
            let unread = file.unread.iter().filter(|u| u.bot.as_deref() == Some(bot.id.as_str()));
            let waking: Vec<(String, String)> = file.schedules.iter().filter(|s| s.run.to == To::Bot && s.run.bot == bot.id).map(|s| (s.id.clone(), format!("“{}”", s.name))).chain(unread.clone().filter_map(|u| Some((u.id.clone()?, u.called())))).collect();
            let unshown: Vec<String> = waking.iter().filter(|(id, _)| shown.as_ref().is_some_and(|ids| !ids.contains(id))).map(|(_, name)| name.clone()).collect();
            if with_schedules && !unshown.is_empty() {
                bail!("Since you were asked, {} began to wake {}: nothing was deleted, so you can be asked again.", unshown.join(", "), bot.name);
            }
            let wakes: Vec<String> = waking.iter().map(|(_, name)| name.clone()).chain(unread.filter(|u| u.id.is_none()).map(|u| u.called())).collect();
            if !wakes.is_empty() && !with_schedules {
                bail!("{} {} it: remove {}, or have {} wake something else, first (or remove it with them: --with-schedules).", wakes.join(", "), if wakes.len() == 1 { "wakes" } else { "wake" }, if wakes.len() == 1 { "it" } else { "them" }, if wakes.len() == 1 { "it" } else { "them" });
            }
            // Its schedules first, so none is left waking a bot that's gone.
            let gone: Vec<String> = waking.into_iter().map(|(id, _)| id).collect();
            if !wakes.is_empty() {
                // By the bot they wake as well as their id: a copy made by hand of one this version
                // can't read may have its id and wake something else.
                let gone = schedules::change_in(support, |file| {
                    file.schedules.retain(|s| !(gone.contains(&s.id) && s.run.to == To::Bot && s.run.bot == bot.id));
                    file.unread.retain(|u| u.bot.as_deref() != Some(bot.id.as_str()));
                    Ok(gone.into_iter().filter(|id| !file.holds(id)).collect::<Vec<_>>())
                })?;
                schedules::change_runs_in(support, |r| {
                    r.of.retain(|id, _| !gone.contains(id));
                    r.fired.retain(|f| !gone.contains(&f.schedule));
                })?;
            }
            change_in(support, |file| {
                file.bots.retain(|b| b.id != bot.id);
                Ok(())
            })?;
            schedules::change_runs_in(support, |r| retire_in(r, &bot.id, now, false))?;
            // It's gone either way: what it had shows as open until someone takes it back.
            if let Err(e) = load_in(support).and_then(|bots| handover::deleted_in(support, &bots, &bot, now)) {
                eprintln!("codealong: couldn't hand back what the deleted bot {} had: {e:#}", bot.name);
            }
            OpResult::Removed { removed: bot.id }
        }
        Op::Archive { id, archived } => OpResult::Bot(archive_in(support, &id, archived, now)?),
        Op::Pause { id, paused } => OpResult::Bot(set(&id, &|b| b.paused = paused)?),
        Op::Hear { id, heard } => OpResult::Bot(set(&id, &|b| b.heard = heard)?),
        Op::Fresh { id } => {
            let bot = found(&load_in(support)?, &id)?;
            available(&bot)?;
            let asked = Fired { id: schedules::fired_id(), schedule: bot.id.clone(), at: now, by_hand: true, fresh: true, ..Fired::default() };
            schedules::change_runs_in(support, |r| r.fired.push(asked.clone()))?;
            OpResult::Sent(asked)
        }
        Op::Send { id, text } => OpResult::Sent(send_locked(support, &found(&load_in(support)?, &id)?, &text, by, board, now)?),
        Op::Say { text, about } => OpResult::Said(say_in(support, by, board, &text, about, now)?),
        Op::HandOver { hand } => OpResult::HandedOver(handover::apply_in(support, hand, by, board, cfg, now)?),
        Op::Status { line } => OpResult::Status(status_in(support, by, board, &line, now)?),
        Op::Ask { title, text, question, choices, questions, about, merge, archive, helpers } => OpResult::Said(ask_in(support, by, board, cfg, &title, &text, &question, choices, questions, Asked { about, merge, archive, helpers }, now)?),
        Op::Answer { id, ask_id, at, answers, text } => answer_in(support, by, &id, ask_id.as_deref(), at, answers, &text, now)?,
        Op::DismissAsk { id, ask_id, at, reason } => OpResult::Said(dismiss_ask_in(support, by, board, &id, ask_id.as_deref(), at, &reason, now)?),
    };
    schedules::runner::poke();
    Ok(out)
}

/// Sends `bot` `text` (`Op::Send`), which its next run takes (bots/run.rs): from session `by`
/// when an agent sent it, told as that session's, else yours, which goes in its conversation as
/// you send it.
pub(crate) fn send_in(support: &std::path::Path, bot: &Bot, text: &str, by: Option<&str>, board: Option<&Board>, now: i64) -> Result<Fired> {
    let _guard = home::lock(support)?;
    send_locked(support, bot, text, by, board, now)
}

fn send_locked(support: &std::path::Path, bot: &Bot, text: &str, by: Option<&str>, board: Option<&Board>, now: i64) -> Result<Fired> {
    if text.trim().is_empty() {
        bail!("Say what to send it.");
    }
    // A bot's session goes on from what it's sent, outside every incognito group.
    if by.is_some_and(|k| crate::incognito::is_in_one(board, k)) {
        bail!("{}", crate::incognito::OUTSIDE);
    }
    let from = match by.and_then(|k| board.and_then(|b| b.session(k))) {
        Some((_, s)) => format!("From the session “{}” ({})", s.title, s.key),
        None if by.is_some() => "From another session".to_string(),
        None => "From you".to_string(),
    };
    // Another session's words are told as its, never typed in as yours.
    let text = match by {
        Some(_) => format!("{from}:\n\n{}", text.trim()),
        None => text.trim().to_string(),
    };
    let asked = Fired { id: schedules::fired_id(), schedule: bot.id.clone(), at: now, title: from, text, by_hand: true, codealong: by.is_some(), ..Fired::default() };
    post_locked(support, asked.clone())?;
    // Yours goes in its conversation as you send it, whatever session takes it.
    if by.is_none() {
        voice::heard_in(support, &bot.id, "", 0, &asked.text, now)?;
    }
    Ok(asked)
}

/// Saves a bot: a new one gets an id and a slug from its name, unless it has one.
/// A bot as it's saved: its name, slug, session length and emoji trimmed, its slug made from its
/// name where it has none, and Auto as no account.
fn tidied(mut bot: Bot) -> Bot {
    bot.name = bot.name.trim().to_string();
    bot.slug = match bot.slug.trim() {
        "" => slug_of(&bot.name),
        s => s.trim_start_matches(PREFIX).to_lowercase(),
    };
    bot.fresh_after = bot.fresh_after.trim().to_string();
    bot.emoji = bot.emoji.trim().to_string();
    bot.takes = bot.takes.trim().to_string();
    // The words a picture was drawn as go with it.
    bot.drawn_as = bot.drawn.and(bot.drawn_as.as_deref().map(str::trim).filter(|w| !w.is_empty()).map(str::to_string));
    if bot.account.trim() == "auto" {
        bot.account.clear();
    }
    bot
}

/// Names bot `id` as its session was just named by its user (actions/session.rs `rename`): the bot is
/// what the name is of, its sessions coming and going under it. What it's named by in a command
/// stays (`Bot::slug`).
pub(crate) fn rename_in(support: &std::path::Path, id: &str, name: &str, cfg: &Config, now: i64) -> Result<Bot> {
    let _guard = home::lock(support)?;
    home::stationary(support, id)?;
    let Some(bot) = load_in(support)?.bots.into_iter().find(|b| b.id == id) else { bail!("The bot is no longer here.") };
    save_in(support, Bot { name: name.to_string(), ..bot }, None, cfg, now)
}

/// Why another bot keeps `bot` from being saved: one named alike, or by its slug.
fn named_alike(file: &File, bot: &Bot) -> Option<String> {
    if file.bots.iter().any(|b| b.id != bot.id && b.name.eq_ignore_ascii_case(&bot.name)) {
        return Some(format!("There's a bot named {} already.", bot.name));
    }
    file.bots.iter().any(|b| b.id != bot.id && b.slug == bot.slug).then(|| format!("There's a bot named bot:{} already.", bot.slug))
}

/// Why `bot` wouldn't save as it is (`save_in`), asked before what goes with a save is done: a
/// picture picked for it (calls.rs `bot_op`).
pub fn wont_save(bot: &Bot, cfg: &Config) -> Option<String> {
    wont_save_in(&support_dir(), bot, cfg)
}

pub(crate) fn wont_save_in(support: &std::path::Path, bot: &Bot, cfg: &Config) -> Option<String> {
    let bot = tidied(bot.clone());
    if let Err(why) = check(&bot, cfg) {
        return Some(why);
    }
    match load_in(support) {
        Ok(file) => named_alike(&file, &bot),
        Err(e) => Some(format!("{e:#}")),
    }
}

pub(crate) fn save_in(support: &std::path::Path, bot: Bot, by: Option<&str>, cfg: &Config, now: i64) -> Result<Bot> {
    save_with(support, bot, by, cfg, now, false)
}

/// Saves a bot as your copy of one your team shares, or as no longer one, with the team's name,
/// emoji and instructions (sharing/network/copies.rs), under the lock a move takes.
pub(crate) fn save_copy_in(support: &std::path::Path, bot: Bot, cfg: &Config, now: i64) -> Result<Bot> {
    let _guard = home::lock(support)?;
    if !bot.id.is_empty() {
        home::stationary(support, &bot.id)?;
    }
    save_with(support, bot, None, cfg, now, true)
}

/// `copies` for a save that may change what the team shares of the bot, which any other refuses: it
/// would change your copy and nobody else's, or be lost to the team's next change.
fn save_with(support: &std::path::Path, bot: Bot, by: Option<&str>, cfg: &Config, now: i64, copies: bool) -> Result<Bot> {
    let mut bot = tidied(bot);
    // Only Archive changes this, never an edit from a stale window.
    bot.archived_at = None;
    if let Err(why) = check(&bot, cfg) {
        bail!("{why}");
    }
    change_in(support, |file| {
        let old = file.bots.iter().position(|b| !bot.id.is_empty() && b.id == bot.id);
        if let Some(why) = named_alike(file, &bot) {
            bail!("{why}");
        }
        match old.map(|i| &file.bots[i]) {
            Some(was) => {
                available(was)?;
                bot.created_at = was.created_at;
                bot.created_by = was.created_by.clone();
                if !copies {
                    // From a window behind what it's now a copy of, which has none of what you add.
                    if was.shared.is_some() && bot.shared.as_ref().map(|c| &c.version) != was.shared.as_ref().map(|c| &c.version) {
                        bot.own = was.own.clone();
                    }
                    bot.shared = was.shared.clone();
                    if was.shared.is_some() && !same_definition(was, &bot) {
                        bail!("{} is shared with your team: change its name, emoji or shared instructions in its Bot settings on the computer it runs on, for everyone.", was.name);
                    }
                }
            }
            None => {
                if !copies {
                    bot.shared = None;
                }
                if bot.id.is_empty() {
                    bot.id = new_id();
                }
                bot.created_at = now;
                bot.created_by = by.map(str::to_string);
            }
        }
        bot.updated_at = now;
        match old {
            Some(i) => file.bots[i] = bot.clone(),
            None => file.bots.push(bot.clone()),
        }
        Ok(bot.clone())
    })
}

/// Whether two of a bot's saves have the same of what a team shares of one: its name, emoji and
/// instructions.
pub(crate) fn same_definition(a: &Bot, b: &Bot) -> bool {
    a.name.trim() == b.name.trim() && a.emoji.trim() == b.emoji.trim() && a.prompt.trim() == b.prompt.trim()
}

/// What's sent to a session as it's made a bot, so it's told (prompt.rs `adopted`, which asks for its
/// notes too, whichever message reaches it first).
const ADOPTED: &str = "Nothing else was sent with this: once your notes are written, go on with whatever you were doing, if you were doing something.";

/// Makes `bot`, a new one, of your session `key`: the session goes on as the bot's first, with the
/// conversation it has, where it is, and is told so with the first of what's sent to it
/// (`Track::adopted`), here that it write its notes. Only yours to do, never an agent's: the
/// session then answers to whatever wakes the bot.
fn adopt_in(support: &std::path::Path, bot: Bot, key: &str, by: Option<&str>, board: Option<&Board>, cfg: &Config, now: i64) -> Result<Bot> {
    if by.is_some() {
        bail!("Only your user can make a bot of a session of theirs.");
    }
    let Some(board) = board else { bail!("Codealong's server isn't running: bots run in it.") };
    let sess = check_adopt(board, key).map_err(|e| anyhow::anyhow!(e))?;
    if schedules::keeps_going(&schedules::load_runs_in(support)?, key) {
        bail!("A schedule or a bot keeps “{}” going already.", sess.title);
    }
    if load_in(support)?.bots.iter().any(|b| b.id == bot.id) {
        bail!("{} is a bot already.", bot.name);
    }
    let bot = save_in(support, bot, None, cfg, now)?;
    let taken = schedules::change_runs_in(support, |r| {
        let t = r.of.entry(bot.id.clone()).or_default();
        (t.thread, t.thread_since, t.n, t.adopted) = (Some(key.to_string()), Some(now), 1, true);
        r.fired.push(Fired {
            id: schedules::fired_id(),
            schedule: bot.id.clone(),
            at: now,
            title: format!("Made a bot: {}", sess.title),
            text: ADOPTED.into(),
            by_hand: true,
            codealong: true,
            ..Fired::default()
        });
    });
    if let Err(e) = taken {
        // No bot without the session it was made of.
        change_in(support, |file| {
            file.bots.retain(|b| b.id != bot.id);
            Ok(())
        })?;
        return Err(e);
    }
    // Its conversation begins here (`Known::Read`), not with what the session said as yours.
    let began = voice::Entry { kind: voice::Kind::TookOver, at: now, to: Some(now), session: key.to_string(), n: 1, text: format!("Made of your session “{}”. What was said before is in the session.", sess.title), ..Default::default() };
    if let Err(e) = voice::append_in(support, &bot.id, &[began]) {
        eprintln!("codealong: couldn't note in a bot's conversation the session it was made of: {e:#}");
    }
    schedules::runner::poke();
    Ok(bot)
}

/// Whether your session `key` can be made a bot: one on this machine, open, that goes on in a
/// conversation, and that works for nobody but you.
pub fn check_adopt<'a>(board: &'a Board, key: &str) -> std::result::Result<&'a crate::model::Session, String> {
    let (_, sess) = yours_here(board, key, "become a bot")?;
    if sess.helper.as_ref().is_some_and(|h| h.pr.is_some()) {
        return Err(format!("“{}” reviews a pull request, whose next round goes to it.", sess.title));
    }
    if sess.helps_an_agent() {
        return Err(format!("“{}” works for another session. Make it your own first.", sess.title));
    }
    // Neither takes what's sent to it (send.rs `deliver_with`), so nothing would reach the bot.
    if let Some(app) = &sess.host_app {
        return Err(format!("“{}” runs in {}, where Codealong can't send to it.", sess.title, app.name));
    }
    if sess.moved_to.is_some() {
        return Err(format!("“{}” has moved: make the bot of the session it went on as.", sess.title));
    }
    Ok(sess)
}

/// Your session `key`, where it's one that could be a bot's or go under one: on this machine, not
/// archived, in its own worktree, no headless run, and no bot's already. `what` says what it was
/// asked to do, for why it can't.
fn yours_here<'a>(board: &'a Board, key: &str, what: &str) -> std::result::Result<(&'a crate::model::Lane, &'a crate::model::Session), String> {
    let Some((lane, sess)) = board.session(key) else {
        return Err(format!("Codealong doesn't know the session {key}."));
    };
    if lane.device.is_some() {
        return Err(format!("Only sessions on this Mac can {what}."));
    }
    if sess.archived {
        return Err(format!("Unarchive “{}” first: an archived session can't {what}.", sess.title));
    }
    if sess.visitor.is_some() {
        return Err(format!("Open the session in its own worktree first: a visiting one can't {what}."));
    }
    if sess.headless {
        return Err(format!("A headless run can't {what}."));
    }
    if sess.bot.is_some() || had(board, &sess.key).is_some() {
        return Err(format!("A bot's own session can't {what}."));
    }
    Ok((lane, sess))
}

/// Whether what an ask is about (`OpenAsk::about`) names PR `key` (`prlinks::pr_key`).
pub(crate) fn is_about(about: &[String], key: &str) -> bool {
    about.iter().filter_map(|a| handover::named(a).ok()).any(|a| crate::prlinks::pr_key(&a) == key)
}

/// Asks a bot to take a message, as a run asked of the schedule it runs as: it goes once its
/// session can take it, or starts one (runner.rs).
pub fn post(asked: Fired) -> Result<()> {
    post_in(&support_dir(), asked)
}

pub(crate) fn post_in(support: &std::path::Path, asked: Fired) -> Result<()> {
    let _guard = home::lock(support)?;
    post_locked(support, asked)
}

fn post_locked(support: &std::path::Path, asked: Fired) -> Result<()> {
    home::can_post(support, &asked.schedule)?;
    if let Some(bot) = load_in(support)?.find(&asked.schedule) {
        available(bot)?;
    }
    schedules::change_runs_in(support, |r| r.fired.push(asked))?;
    schedules::runner::poke();
    Ok(())
}

/// The bots as the windows show them.
pub fn items(bots: &File, file: &schedules::File, runs: &Runs, board: &Board, cfg: &Config, now: i64, zone: &dyn Zone) -> Vec<Item> {
    let origins = crate::origins::current();
    let moves = origins.move_index();
    bots.bots
        .iter()
        .map(|bot| {
            let s = schedule(bot);
            let track = runs.of.get(&bot.id);
            let lane = schedules::place(&s, board);
            let triggers: Vec<&Schedule> = file.schedules.iter().filter(|t| t.run.to == To::Bot && t.run.bot == bot.id).collect();
            let next_at = triggers
                .iter()
                .filter(|t| !t.paused && t.finished_at.is_none() && !bot.paused && bot.archived_at.is_none())
                .filter_map(|t| match &t.when {
                    When::Time { .. } => schedules::next_due(t, runs.of.get(&t.id), now, zone),
                    When::Watch { every, .. } => schedules::next_check(every, runs.of.get(&t.id)),
                    _ => None,
                })
                .min();
            let notes = notes(&bot.id);
            let problem = check(bot, cfg).err().or_else(|| (!bot.folder.trim().is_empty() && lane.is_none()).then(|| format!("{} isn't a worktree Codealong knows.", bot.folder.trim())));
            Item {
                session: schedules::runner::target_in_index(board, &s, track, &moves),
                kept: track.and_then(|t| t.thread.clone()),
                // The engine's, from the emblems it keeps (publish.rs).
                face: None,
                n: track.map_or(0, |t| t.n),
                since: track.and_then(|t| t.thread_since),
                starting: track.is_some_and(|t| t.runs.iter().any(|r| r.pending.is_some())),
                waiting: runs.fired.iter().filter(|f| f.schedule == bot.id && !f.fresh).count() + track.and_then(|t| t.queued.as_ref()).map_or(0, |q| q.messages.len().max(q.why.len())),
                queued: track.and_then(|t| t.queued.clone()),
                triggers: triggers.iter().map(|t| t.id.clone()).collect(),
                // The engine's, from the dashboards folder (publish.rs).
                dashboards: Vec::new(),
                next_at,
                past: track.map(|t| t.was.iter().rev().cloned().collect()).unwrap_or_default(),
                runs: track.map(|t| t.runs.iter().rev().take(20).cloned().collect()).unwrap_or_default(),
                project: lane.map(|l| l.project.clone()).filter(|p| !p.is_empty()),
                worktree: lane.map(|l| l.id.clone()),
                problem,
                notes_at: crate::util::mtime_ms(&notes),
                notes: notes.to_string_lossy().into_owned(),
                status: voice::status_in(&support_dir(), &bot.id),
                said: crate::util::mtime_ms(&voice::path_in(&support_dir(), &bot.id)),
                // The engine's (publish.rs).
                wrote: None,
                asks: Vec::new(),
                asked_about: Default::default(),
                attached: Vec::new(),
                carried: Vec::new(),
                bot: bot.clone(),
            }
        })
        .collect()
}

/// A bot's session says its bot's status line (`codealong bot status`) as what it's doing, on its
/// row in every window and on your other devices, unless it waits on you, when what it waits for
/// says more.
pub fn mark_status(lanes: &mut [crate::model::Lane], bots: &[Item]) {
    for item in bots {
        let (Some(key), Some(status)) = (item.session.as_ref(), item.status.as_ref()) else { continue };
        if status.line.trim().is_empty() {
            continue;
        }
        for s in lanes.iter_mut().flat_map(|l| l.sessions.iter_mut()).filter(|s| &s.key == key && s.visitor.is_none()) {
            if !matches!(s.status, crate::model::Status::Needs | crate::model::Status::Error) {
                s.detail = Some(status.line.clone());
            }
        }
    }
}

/// Open asks of bot `bot_id` that `reader` is allowed to see (`veil`): builds the bot's status,
/// session and open asks from `support` and clears them whenever the bot or its sessions sit
/// inside a boundary group that excludes `reader`.
pub fn visible_asks_in(support: &std::path::Path, cfg: &Config, reader: Option<&crate::boundary::Reader>, bot_id: &str) -> Result<Vec<voice::OpenAsk>> {
    let file = load_in(support)?;
    let Some(bot) = file.find(bot_id) else { bail!("There's no bot named {bot_id}. `codealong bot list` lists them.") };
    let mut item = saved_item(support, bot, &schedules::load_runs_in(support)?, &voice::read_in(support, &bot.id));
    veil(cfg, reader, std::slice::from_mut(&mut item));
    Ok(item.asks)
}

/// Whether `reader`, whose session is `me`, may have what bot `bot` keeps between its sessions (its
/// notes, and the rest of its folder): its sessions write there what they read and said, so a
/// boundary group one of them ran in keeps it in (`says_kept_out`). The bot's session now has it
/// wherever it runs, since it goes on from it: you were asked before one started across a boundary
/// (cross.rs).
pub fn may_read_folder_in(support: &std::path::Path, cfg: &Config, reader: Option<&crate::boundary::Reader>, me: Option<&str>, bot: &Bot) -> Result<bool> {
    let Some(r) = reader else { return Ok(true) };
    let log = voice::read_in(support, &bot.id);
    let item = saved_item(support, bot, &schedules::load_runs_in(support)?, &log);
    Ok(!says_kept_out(cfg, r, &item, &log) || me.is_some_and(|me| item.session.as_deref() == Some(me)))
}

/// `bot` as its files alone have it, with what says who may read what it's at (`kept_out`): its
/// sessions, status line and open asks. `log` is its conversation.
fn saved_item(support: &std::path::Path, bot: &Bot, runs: &Runs, log: &[voice::Entry]) -> Item {
    let track = runs.of.get(&bot.id);
    Item {
        session: track.and_then(|t| t.thread.clone()),
        kept: track.and_then(|t| t.was.last().map(|p| p.key.clone())),
        past: track.map(|t| t.was.clone()).unwrap_or_default(),
        status: voice::status_in(support, &bot.id),
        asks: voice::open_asks(log),
        bot: bot.clone(),
        ..Item::default()
    }
}

/// The bots as a reader its account's boundary group keeps out has them (`boundary::reads_for`):
/// what was sent to each, waiting for its session (`Item::queued`'s messages, which can carry what
/// a helper inside the group said), its status line and its open question, which say what it's
/// at, cleared; how many wait, and why each came, kept. Nothing changes for a person's own
/// terminal (no reader).
pub fn veil(cfg: &Config, reader: Option<&crate::boundary::Reader>, items: &mut [Item]) {
    let Some(r) = reader else { return };
    for i in items.iter_mut() {
        if kept_out(cfg, r, i) {
            if let Some(q) = i.queued.as_mut() {
                q.messages.clear();
            }
            i.status = None;
            i.asks.clear();
            i.carried.clear();
            i.attached.clear();
            i.bot.takes.clear();
        } else {
            i.attached.retain(|k| crate::boundary::account_of_key(k).is_none_or(|a| crate::boundary::may_read(cfg, Some(r), a)));
        }
    }
}

/// Whether a boundary group keeps what bot `i` is at from reader `r` (`veil`), by where it starts
/// and by where its sessions ran: an Auto bot (no account named) runs on whichever account Auto
/// picks, which can be a boundary group's, as can the session that set its status, asked its open
/// question or that it keeps going, whose messages those are; and any session it had before,
/// whose question can still be open and whose notes its later sessions go on from.
pub fn kept_out(cfg: &Config, r: &crate::boundary::Reader, i: &Item) -> bool {
    !crate::boundary::reads_for(cfg, &i.bot.account, &r.account, r.qualifies) || ran_on(i).any(|a| !crate::boundary::may_read(cfg, Some(r), a))
}

/// `kept_out`, for all a bot has said and written: any session of its that said something in `log`,
/// its whole conversation, counts too. Only that still names one it had before the last `KEEP_PAST`,
/// or one you moved to another account, whose copy took its place.
pub fn says_kept_out(cfg: &Config, r: &crate::boundary::Reader, i: &Item, log: &[voice::Entry]) -> bool {
    kept_out(cfg, r, i) || log.iter().filter_map(|e| crate::boundary::account_of_key(&e.session)).any(|a| !crate::boundary::may_read(cfg, Some(r), a))
}

/// The accounts bot `i`'s sessions ran on, as far back as it's kept.
fn ran_on(i: &Item) -> impl Iterator<Item = &str> {
    let wrote = [i.status.as_ref().map(|s| s.session.as_str()), i.session.as_deref(), i.kept.as_deref()];
    let sessions = wrote.into_iter().flatten().chain(i.asks.iter().map(|a| a.session.as_str())).chain(i.past.iter().map(|p| p.key.as_str()));
    sessions.filter_map(crate::boundary::account_of_key)
}

/// The boundary all of bot `i` is in: it can't start outside it, nor has a session of its run
/// there. None for one that may, as an Auto bot may, whatever it ran on last.
pub(crate) fn boundary_of<'a>(cfg: &'a Config, i: &Item) -> Option<&'a crate::config::BoundaryCfg> {
    let first = crate::boundary::target_members(cfg, &i.bot.account)?.into_iter().next()?;
    crate::boundary::group_of(cfg, first).filter(|b| crate::boundary::stays_inside(cfg, b, &i.bot.account) && ran_on(i).all(|a| crate::boundary::lists(b, a)))
}

/// Whether an alert may link to bot `i`'s session: every boundary it has been in, by where it
/// starts and where its sessions ran as `kept_out` goes, lets one (`boundary::may_link`).
pub fn may_link(cfg: &Config, i: &Item) -> bool {
    let starts = crate::boundary::target_members(cfg, &i.bot.account).unwrap_or_default();
    starts.into_iter().chain(ran_on(i)).all(|a| crate::boundary::may_link(cfg, a))
}

/// The session bot `i` had last: the one it keeps going, as the next message would find it, or its
/// latest before, which a new session is pointed to (run.rs `start_prompt`).
pub(crate) fn last_session(i: &Item) -> Option<&str> {
    i.kept.as_deref().or(i.session.as_deref()).or_else(|| i.past.first().map(|p| p.key.as_str()))
}

/// The sessions of bot `i` inside a boundary group that a session on `account` (`qualifies`: its
/// sign-in qualifying now) would be outside, latest first: its last, whose conversation its next
/// session is pointed to (`last_session`), and the ones that set its status line and asked its open
/// questions, which that session takes over (`mark_status`, engine/sessions.rs `with_bot_asks`).
pub fn crossing(cfg: &Config, i: &Item, account: &str, qualifies: bool) -> Vec<String> {
    let wrote = [last_session(i), i.session.as_deref(), i.status.as_ref().map(|s| s.session.as_str())];
    let mut out: Vec<String> = Vec::new();
    for key in wrote.into_iter().flatten().chain(i.asks.iter().map(|a| a.session.as_str())) {
        let inside = crate::boundary::account_of_key(key).is_some_and(|a| !crate::boundary::may_send(cfg, a, account, qualifies));
        if inside && !out.iter().any(|k| k == key) {
            out.push(key.to_string());
        }
    }
    out
}

/// Whether bot `i`'s next session, on `account`, would take its work out of a boundary group
/// (`crossing`): it waits for you to say where it starts (cross.rs).
pub fn crosses(cfg: &Config, i: &Item, account: &str, qualifies: bool) -> bool {
    !crossing(cfg, i, account, qualifies).is_empty()
}

/// Each bot's sessions by their keys, as its runs have them: the one it keeps going and those it
/// had before, for the engine to mark them its own (engine/sessions.rs `with_bots`).
pub fn sessions(bots: &File, runs: &Runs) -> HashMap<String, crate::model::SessionBot> {
    let mut out = HashMap::new();
    for bot in &bots.bots {
        let Some(t) = runs.of.get(&bot.id) else { continue };
        let of = |n: u32, current: bool| crate::model::SessionBot { id: bot.id.clone(), slug: bot.slug.clone(), name: bot.name.clone(), emoji: Some(bot.emoji.clone()).filter(|e| !e.is_empty()), n, current, asked_at: None, paused: bot.paused, asks_first: bot.asks_first, heard: bot.heard };
        for past in &t.was {
            out.insert(past.key.clone(), of(past.n, false));
        }
        if let Some(key) = &t.thread {
            out.insert(key.clone(), of(t.n.max(1), true));
        }
    }
    out
}

/// What each session has kept watch over for a bot, by key (`Session::watched`): the one a bot
/// keeps going and those it had (`Track::watched`, `PastSession::watched`), and those of bots
/// since deleted (`Runs::kept_watched`).
pub fn watched_of(runs: &Runs) -> HashMap<String, Vec<Option<String>>> {
    let mut out: HashMap<String, Vec<Option<String>>> = runs.kept_watched.iter().map(|(k, w)| (k.clone(), w.clone())).collect();
    for t in runs.of.values() {
        let own = t.thread.iter().map(|k| (k, &t.watched));
        for (key, w) in own.chain(t.was.iter().map(|p| (&p.key, &p.watched))).filter(|(_, w)| !w.is_empty()) {
            out.insert(key.clone(), w.clone());
        }
    }
    out
}

/// The bot `key` is a session of, now or before, and the session it keeps going now: where what's
/// sent to an earlier session of a bot (a helper's report, `--to me` from before) goes instead.
pub fn of_session<'a>(bots: &'a File, runs: &Runs, key: &str) -> Option<(&'a Bot, Option<String>)> {
    bots.bots.iter().find_map(|bot| {
        let t = runs.of.get(&bot.id)?;
        (t.thread.as_deref() == Some(key) || t.was.iter().any(|p| p.key == key)).then(|| (bot, t.thread.clone()))
    })
}

/// The session a bot keeps going now in place of `key`, an earlier one of its sessions: where what
/// that one's helpers say goes, and its follow-ups. None for a session that's no bot's earlier
/// one, or while the bot has none.
pub fn successor(bots: &File, runs: &Runs, key: &str) -> Option<String> {
    of_session(bots, runs, key)?;
    schedules::successor(runs, key)
}

/// Whether what's sent to `key`, a session of a bot's now or before, goes to its bot instead: one
/// it had before, or the one it kept going until that was marked done or left the board, which its
/// next message replaces. `there` says whether `key` is on the board and not archived, asked only
/// for the one its runs have.
pub fn passes_on<'a>(bots: &'a File, runs: &Runs, key: &str, there: impl FnOnce() -> Result<bool>) -> Result<Option<&'a Bot>> {
    let Some((bot, now)) = of_session(bots, runs, key) else { return Ok(None) };
    available(bot)?;
    Ok((now.as_deref() != Some(key) || !there()?).then_some(bot))
}

/// Archiving a bot only hides its current session. Restore still needs its files.
pub(crate) fn archived_bot_keeps(bots: &[Item], s: &crate::model::Session) -> bool {
    bots.iter().any(|b| b.bot.archived_at.is_some() && (b.kept.as_deref() == Some(s.key.as_str())
        || s.bot.as_ref().is_some_and(|own| own.current && own.id == b.bot.id)))
}

/// The bot `key` is or was a session of, as the board has the bots: its stand-in key (`bot:<id>`)
/// when it has no live session, one of its earlier sessions, the one its runs have it keeping
/// going, there or not (`Item::kept`), or a moved copy on the board tagged with `Session::bot`.
pub fn had<'a>(board: &'a Board, key: &str) -> Option<&'a Item> {
    if let Some(id) = id_of_stand_in(key) {
        return board.bots.iter().find(|b| b.bot.id == id);
    }
    board
        .bots
        .iter()
        .find(|b| b.kept.as_deref() == Some(key) || b.past.iter().any(|p| p.key == key))
        .or_else(|| {
            let id = board.session(key)?.1.bot.as_ref()?.id.as_str();
            board.bots.iter().find(|b| b.bot.id == id)
        })
}

/// Like `had`, also checking `archived` for a moved copy of a past bot session tagged with
/// `Session::bot` that was extracted off the live board.
pub(crate) fn had_in<'a>(board: &'a Board, archived: &crate::archived::ArchivedIndex, key: &str) -> Option<&'a Item> {
    had(board, key).or_else(|| {
        let id = archived.get(key)?.1.bot.as_ref()?.id.as_str();
        board.bots.iter().find(|b| b.bot.id == id)
    })
}

/// Whether `key` is still bot `b`'s live session: explicitly named as `Item::session`, or
/// unarchived on `board` as `Item::kept` when `Item::session` wasn't populated separately.
fn is_kept_live(board: &Board, b: &Item, key: &str) -> bool {
    b.session.as_deref() == Some(key)
        || (b.session.is_none()
            && b.kept.as_deref() == Some(key)
            && board.session(key).is_some_and(|(_, s)| !s.archived && !s.bot.as_ref().is_some_and(|sb| !sb.current)))
}

/// The bot that has gone on without session `key` (`had`): one of its earlier sessions, or the one
/// it kept going once that's marked done or gone, until another takes over. What's written to it
/// goes to the bot instead, as `passes_on` has it for the command.
pub fn gone_on_from<'a>(board: &'a Board, key: &str) -> Option<&'a Item> {
    had(board, key).filter(|b| !is_kept_live(board, b, key))
}

/// Like `gone_on_from`, also checking `archived` (`had_in`).
pub(crate) fn gone_on_from_in<'a>(board: &'a Board, archived: &crate::archived::ArchivedIndex, key: &str) -> Option<&'a Item> {
    had_in(board, archived, key).filter(|b| !is_kept_live(board, b, key))
}

/// The bot that takes what's written to session `key` in its place, having gone on from it
/// (`gone_on_from_in`): not while that session is at work, which takes it into its turn. One shown
/// working only on a command you ran for it (`RunningIn::yours`) has no turn to take it into.
pub(crate) fn takes_instead_of<'a>(board: &'a Board, archived: &crate::archived::ArchivedIndex, key: &str) -> Option<&'a Item> {
    let yours = |s: &crate::model::Session| s.running.as_ref().is_some_and(|r| r.yours);
    let at_work = board.session(key).or_else(|| archived.get(key)).is_some_and(|(_, s)| s.live && crate::automate::in_turn(s) && !yours(s));
    gone_on_from_in(board, archived, key).filter(|_| !at_work)
}

/// Whether `helper` was explicitly put under the bot whose current session is `parent`.
pub fn is_attached_to(board: &Board, helper: &str, parent: &str) -> bool {
    board.bots.iter().any(|b| b.session.as_deref() == Some(parent) && b.attached.iter().any(|k| k == helper))
}

/// The bot item `name` names: its id, `bot:` and its slug, its slug, or its name, whatever its case.
pub fn find_item<'a>(items: &'a [Item], name: &str) -> Option<&'a Item> {
    let name = strip_scheme(name.trim(), "codealong://bot/");
    if name.is_empty() {
        return None;
    }
    let slug = name.strip_prefix(PREFIX).unwrap_or(name);
    items
        .iter()
        .find(|i| i.bot.id == name)
        .or_else(|| items.iter().find(|i| i.bot.slug.eq_ignore_ascii_case(slug)))
        .or_else(|| items.iter().find(|i| i.bot.name.trim().eq_ignore_ascii_case(name)))
}

/// Boundary groups keeping a session or new helper account from a bot (`calls::bot_boundary_check`).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BotBoundaryCheck {
    /// Boundary groups keeping the session/account's words from the bot, in config order.
    #[serde(default)]
    pub boundaries: Vec<String>,
}

/// The boundary groups keeping a session on `account` (and, when given, its shown origin record
/// before a copy writes its own) from bot `item`, in config order. Empty when the bot may read it
/// directly (`helpers::bot_may_read`).
pub fn attach_boundary_groups(
    cfg: &Config,
    board: &Board,
    item: &Item,
    account: &str,
    shown_account: Option<&str>,
    now: i64,
) -> Vec<String> {
    let qualifies = |a: &str| crate::helpers::qualifies(Some(cfg), a, now);
    let mut groups = Vec::new();
    for acct in std::iter::once(account).chain(shown_account) {
        if crate::helpers::bot_may_read(Some(cfg), board, item, acct, qualifies) {
            continue;
        }
        for b in cfg.boundaries.iter().filter(|b| crate::boundary::lists(b, acct)) {
            let name = b.name.trim().to_string();
            if !name.is_empty() && !groups.contains(&name) {
                groups.push(name);
            }
        }
    }
    groups
}

/// "the boundary Work", or "the boundaries Work and Client".
pub(crate) fn named_boundaries(groups: &[String]) -> String {
    match groups {
        [] => String::new(),
        [one] => format!("the boundary {one}"),
        [rest @ .., last] => format!("the boundaries {} and {last}", rest.join(", ")),
    }
}

/// Whether `session` on `board` can be put under `bot` as its helper: validates bot and session
/// existence, local/unarchived/non-bot/non-headless eligibility, and that it isn't already under
/// this bot. Returns any boundary groups keeping the session from the bot so the caller can keep
/// the boundary intact or record a user-approved bot-scoped override (`letout.rs`).
pub fn check_attach<'a>(
    board: &'a Board,
    cfg: &Config,
    bot: &str,
    session: &str,
    now: i64,
) -> std::result::Result<(&'a Item, &'a crate::model::Lane, &'a crate::model::Session, Vec<String>), String> {
    let Some(item) = find_item(&board.bots, bot) else {
        return Err(format!("There's no bot named {bot}. `codealong bot list` lists them."));
    };
    available(&item.bot).map_err(crate::util::words)?;
    let (lane, sess) = yours_here(board, session, "go under a bot")?;
    let stand_in = stand_in_key(&item.bot.id);
    let under_now = item.attached.iter().any(|k| k == &sess.key)
        || sess.helper.as_ref().and_then(|h| h.parent.as_deref()).is_some_and(|p| p == stand_in || item.session.as_deref() == Some(p));
    if under_now {
        return Err(format!("“{}” is already under {}.", sess.title, item.bot.name));
    }
    let shown = crate::transcript::shows(sess).and_then(|k| crate::boundary::account_of_key(&k).map(String::from));
    let boundaries = attach_boundary_groups(cfg, board, item, &sess.account, shown.as_deref(), now);
    Ok((item, lane, sess, boundaries))
}

/// The handoff message sent to a bot when your user puts an existing session under it as a helper.
pub fn attach_message(
    lane: &crate::model::Lane,
    sess: &crate::model::Session,
    note: Option<&str>,
    may_send: bool,
    boundaries: &[String],
    boundary_allowed: bool,
) -> String {
    let mut details = vec![sess.key.clone()];
    if !lane.starts_chats && !lane.callsign.trim().is_empty() {
        details.push(format!("in {}", lane.callsign.trim()));
    }
    if let Some(branch) = sess.branch.as_deref().or(lane.branch.as_deref()).filter(|b| !b.trim().is_empty()) {
        details.push(format!("branch {}", branch.trim()));
    }
    if let Some(pr) = lane.pr.as_ref() {
        details.push(format!("PR #{}", pr.number));
    }
    let mut out = format!(
        "Your user put the session “{}” ({}) under you as a helper: its turns report to you as they finish.",
        sess.title,
        details.join(", "),
    );
    if let Some(note) = note.map(str::trim).filter(|n| !n.is_empty()) {
        out.push_str(&format!("\n\nWhat they asked of you:\n{note}"));
    }
    if boundaries.is_empty() {
        out.push_str(&format!(
            "\n\nRead what it has done so far (`codealong session show {}` or `codealong session wait {}`) before acting.",
            sess.key, sess.key
        ));
    } else if boundary_allowed {
        out.push_str(&format!(
            "\n\nYour user let you read this session across {}. Read what it has done so far (`codealong session transcript {}` or `codealong session wait {}`) before acting.",
            named_boundaries(boundaries), sess.key, sess.key
        ));
    } else {
        out.push_str(&format!(
            "\n\nThis session runs inside {}, so its words stay there unless your user lets you read them (`codealong session transcript {}` asks them). Its turns still report to you as they finish, and `codealong session show {}` shows its metadata.",
            named_boundaries(boundaries), sess.key, sess.key
        ));
    }
    if !may_send {
        out.push_str("\n\n(You may not message sessions directly; watch it and let your user know with `codealong bot say` when something needs them.)");
    }
    out
}

/// Posts the cold-handoff message to bot `bot_id` so it wakes up (or takes it after its current
/// turn) aware of the attached helper.
#[allow(clippy::too_many_arguments)]
pub fn post_attached(
    support: &std::path::Path,
    bot_id: &str,
    lane: &crate::model::Lane,
    sess: &crate::model::Session,
    note: Option<&str>,
    may_send: bool,
    boundaries: &[String],
    boundary_allowed: bool,
    now: i64,
) -> Result<Fired> {
    let asked = Fired {
        id: schedules::fired_id(),
        schedule: bot_id.to_string(),
        at: now,
        title: format!("Helper attached: {}", sess.title),
        text: attach_message(lane, sess, note, may_send, boundaries, boundary_allowed),
        by_hand: true,
        codealong: true,
        ..Fired::default()
    };
    let key = sess.key.clone();
    schedules::change_runs_in(support, |r| {
        if let Some(t) = r.of.get_mut(bot_id) {
            t.next_wake.retain(|n| n.key != key);
        }
        r.fired.push(asked.clone());
    })?;
    schedules::runner::poke();
    Ok(asked)
}

fn is_false(v: &bool) -> bool {
    !*v
}

/// A notice piggybacked onto a bot's next wake (`Track::next_wake`) without waking it immediately.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default, rename_all = "camelCase")]
pub struct PendingNotice {
    /// Session key the notice is about, so detaching it before the next wake drops the notice.
    pub key: String,
    pub text: String,
    /// True when the notice does not depend on `Item::attached`/`Item::carried` (such as a helper
    /// started under the bot from the quick panel), so `carry_attached` always delivers it on the
    /// next wake rather than filtering it out as detached.
    #[serde(default, skip_serializing_if = "is_false")]
    pub always: bool,
}

/// Validates that a new helper session on `account` may start under local bot `bot` (exists and
/// non-archived) and returns any boundary groups keeping that account from the bot.
pub(crate) fn check_start_under<'a>(board: &'a Board, cfg: &Config, bot: &str, account: &str, now: i64) -> std::result::Result<(&'a Item, Vec<String>), String> {
    let Some(item) = find_item(&board.bots, bot) else {
        return Err(format!("There's no bot named {bot}."));
    };
    available(&item.bot).map_err(crate::util::words)?;
    let boundaries = attach_boundary_groups(cfg, board, item, account, None, now);
    Ok((item, boundaries))
}

/// Records a non-waking notice for bot `bot_id` that your user started a helper session under it
/// from the quick panel. Carried into the bot's next turn (`Track::next_wake`) without waking it
/// now; `helpers.rs` / `delegation.rs` reports once the helper's turn finishes.
#[allow(clippy::too_many_arguments)]
pub(crate) fn queue_started_under(
    support: &std::path::Path,
    bot_id: &str,
    notice_key: &str,
    lane_label: &str,
    session_key: Option<&str>,
    remote_device: Option<&str>,
    boundaries: &[String],
    boundary_allowed: bool,
) -> Result<()> {
    let place = match (lane_label.trim(), remote_device) {
        ("", Some(d)) => format!(" on {d}"),
        ("", None) => String::new(),
        (l, Some(d)) => format!(" in {l} on {d}"),
        (l, None) => format!(" in {l}"),
    };
    let text = match (session_key, boundaries.is_empty(), boundary_allowed) {
        (Some(key), true, _) => format!(
            "Your user started a helper under you ([{key}](codealong://session/{key}){place}): it will report to you when its turn ends."
        ),
        (None, true, _) => format!(
            "Your user started a helper under you{place}: it will report to you when its turn ends."
        ),
        (Some(key), false, true) => format!(
            "Your user started a helper under you ([{key}](codealong://session/{key}){place}) and let you read it across {}: it will report to you when its turn ends (`codealong session transcript {key}` or `codealong session wait {key}` reads it).",
            named_boundaries(boundaries)
        ),
        (Some(key), false, false) => format!(
            "Your user started a helper under you ([{key}](codealong://session/{key}){place}). It runs inside {}, so its words stay there unless your user lets you read them (`codealong session transcript {key}` asks them); its turns still report to you when they finish.",
            named_boundaries(boundaries)
        ),
        (None, false, _) => format!(
            "Your user started a helper under you{place}. It runs inside {}, so its words stay there unless your user lets you read them; its turns still report to you when they finish.",
            named_boundaries(boundaries)
        ),
    };
    schedules::change_runs_in(support, |r| {
        let notices = &mut r.of.entry(bot_id.to_string()).or_default().next_wake;
        notices.retain(|n| n.key != notice_key);
        notices.push(PendingNotice { key: notice_key.to_string(), text, always: true });
    })
}

/// Records a handoff notice for bot `bot_id` to be carried into its next wake (whether a first
/// start or a reused session) without waking the bot now (`--no-wake` / unticked "Tell now").
#[allow(clippy::too_many_arguments)]
pub fn queue_attached(
    support: &std::path::Path,
    bot_id: &str,
    lane: &crate::model::Lane,
    sess: &crate::model::Session,
    note: Option<&str>,
    may_send: bool,
    boundaries: &[String],
    boundary_allowed: bool,
) -> Result<()> {
    let text = attach_message(lane, sess, note, may_send, boundaries, boundary_allowed);
    let key = sess.key.clone();
    schedules::change_runs_in(support, |r| {
        let notices = &mut r.of.entry(bot_id.to_string()).or_default().next_wake;
        notices.retain(|n| n.key != key);
        notices.push(PendingNotice { key, text, always: false });
    })
}

/// The bot whose session `key` is now (`Item::session`): not one whose earlier session it is, nor
/// one while another session takes over for it.
pub fn keeping<'a>(board: &'a Board, key: &str) -> Option<&'a Bot> {
    board.bots.iter().find(|b| b.session.as_deref() == Some(key)).map(|b| &b.bot)
}

/// The id of the bot whose current session is `key` (live or kept without a replacement yet).
///
/// Unlike paging grants (`Track::confirmed_start` / `paging::grant_for`), bot-scoped boundary
/// overrides go by `is_kept_live` without requiring a launcher-confirmed session ID: any matched
/// session already runs on the bot's own account and acts as the bot everywhere else, and
/// requiring confirmation would turn overrides off for bots started in terminal harnesses whose
/// launcher returns no session key.
pub(crate) fn active_bot_id<'a>(board: &'a Board, key: &str) -> Option<&'a str> {
    board.bots.iter().find(|b| is_kept_live(board, b, key)).map(|b| b.bot.id.as_str())
}

/// Whether saving `now` over `was` (none for a new bot) lets it wake sessions where it couldn't,
/// which only your user does (cli/bot.rs). By what it can do, not the flag alone: one whose `wake`
/// stayed on while it may not message sessions gets it back as `send` is turned on again.
pub fn lets_wake(was: Option<&Bot>, now: &Bot) -> bool {
    now.wakes() && !was.is_some_and(Bot::wakes)
}

/// Whether saving `now` over `was` (none for a new bot) makes it Loud, or no longer, which only your
/// user says (cli/bot.rs), as of a session.
pub fn changes_loud(was: Option<&Bot>, now: &Bot) -> bool {
    was.is_some_and(|w| w.heard == Heard::Loud) != (now.heard == Heard::Loud)
}

/// Whether saving `now` over `was` (none for a new bot) stops its sessions asking before they change
/// anything, which only your user does (cli/bot.rs): the bot's own session could otherwise.
pub fn lets_unasked(was: Option<&Bot>, now: &Bot) -> bool {
    was.is_some_and(|w| w.asks_first) && !now.asks_first
}

/// Why a bot's session may not ask for a request (actions.rs, as the `codealong` command it runs
/// asks it), past what any agent may not: reviewing or approving a PR, removing a worktree and
/// archiving sessions are never a bot's to do, since they reach other people or can't be undone,
/// and Codealong has no merge for it to ask: a bot merges a PR only on its user's pick, by the
/// ask's merge choice (merge.rs) or its own `gh` at the head it judged, which Codealong can't see.
/// Messaging and starting sessions are only where its bot lets it (`May`).
pub fn refused(request: &str, name: &str, slug: &str, may: May) -> Option<String> {
    use codealong_peer::api;
    let let_it = |what: &str, flag: &str| format!("The bot {name} may not {what}: its user can let it in the bot's settings, or with `codealong bot edit {slug} {flag}`.");
    match request {
        api::PR_MERGE => Some(format!("A bot can't request a merge through Codealong. {}", merge::GUIDANCE)),
        api::PR_REVIEW => Some("A bot never reviews or approves a PR: that's its user's to do.".into()),
        api::WORKTREE_REMOVE => Some("A bot never removes a worktree: a schedule of its user's can (`codealong schedule add`).".into()),
        api::SESSION_ARCHIVE | crate::actions::AGENT_ARCHIVE => Some("A bot never archives sessions: archiving is for its user. Mark a helper done with `codealong session done` instead.".into()),
        api::AGENT_MESSAGE | api::SESSION_SEND | api::SESSION_STEER | api::SESSION_RESUME if !may.send => Some(let_it("message sessions", "--may-send")),
        api::HELPER_START | api::START | api::SESSION_FORK | api::SESSION_EDIT if !may.start => Some(let_it("start sessions", "--may-start")),
        _ => None,
    }
}

/// `refused` for a session that's a bot's, by what its bot as written lets it. A bot that's gone,
/// or a file that doesn't read, lets it only what it may without leave.
pub fn refused_for_session(s: &crate::model::Session, request: &str) -> Option<String> {
    let of = s.bot.as_ref()?;
    let may = load().ok().and_then(|f| f.bots.into_iter().find(|b| b.id == of.id)).map(|b| b.may).unwrap_or_default();
    refused(request, &of.name, &of.slug, may)
}

#[cfg(test)]
mod tests;
