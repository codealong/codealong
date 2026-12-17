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

pub mod cross;
pub mod home;
pub mod merge;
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
use crate::schedules::{self, rule::Zone, Fired, Leaving, PastSession, RunRecord, Runs, Schedule, To, Track, When};
use crate::start::Place;

/// How long a new bot's session goes on before the next message starts another: for good, its
/// harness compacting its conversation as it fills, until its context outgrows `CONTEXT_CAP`. A
/// bot is set to start afresh after a while only when asked.
pub const FRESH_AFTER: &str = "";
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

/// A bot, as bots.json has it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(optional_fields = nullable))]
#[serde(default, rename_all = "camelCase")]
pub struct Bot {
    pub id: String,
    /// What it's named by in a command or a message: `security`, written `bot:security`.
    pub slug: String,
    pub name: String,
    /// The emoji its sessions show beside their titles, which tells them apart at a glance.
    #[serde(skip_serializing_if = "String::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub emoji: String,
    /// Its face is a picture, which the account that draws emblems (`[emblems]`, emblems.rs) draws
    /// from its name and standing prompt, asked for at this time: a later one asks for another
    /// (Draw again). Its emoji shows until the picture is there. None for its emoji alone.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drawn: Option<i64>,
    /// The words its picture was last drawn as (Bot settings' Draw, `bot edit --draw`), which one
    /// drawn again without new words is drawn as, in place of its name and standing prompt. Read
    /// as its standing prompt is: it says what the bot is for. Gone with its picture (`tidied`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drawn_as: Option<String>,
    /// Who it is and how it goes about things: what each of its sessions starts from, before what
    /// it's sent. What a schedule that wakes it says is only what that schedule wants of it now.
    pub prompt: String,
    /// Where its sessions start: a worktree, or a repo's checkout; empty for a chat of its own.
    pub folder: String,
    /// An account, a routing group, or empty for Auto: picked again at each start.
    pub account: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// Where its sessions run; none for out of sight, as a helper starts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place: Option<Place>,
    /// Once its session started this long ago (`1d`, `12h`), the next message starts another, from
    /// its notes; empty for never.
    pub fresh_after: String,
    /// Helper placement. Empty keeps starts here, "auto" considers linked machines, and a
    /// device key restricts portable starts to that one machine.
    #[serde(skip_serializing_if = "String::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub helper_device: String,
    /// Its sessions are quiet as they start: a turn they end is idle rather than Your turn. Each
    /// turn's end then decides it (voice.rs): idle for one that said nothing to you, Your turn for
    /// a reply, a post or a failure.
    pub quiet: bool,
    /// Nothing wakes it: the schedules that would are skipped. You and other sessions can still
    /// write to it.
    pub paused: bool,
    /// What its sessions may do past what every agent may.
    pub may: May,
    pub created_at: i64,
    pub updated_at: i64,
    /// The session whose agent made it with `codealong bot add`; none when you did.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_by: Option<String>,
}

impl Default for Bot {
    fn default() -> Bot {
        Bot {
            id: String::new(),
            slug: String::new(),
            name: String::new(),
            emoji: String::new(),
            drawn: None,
            drawn_as: None,
            prompt: String::new(),
            folder: String::new(),
            account: String::new(),
            model: None,
            effort: None,
            place: None,
            fresh_after: FRESH_AFTER.to_string(),
            helper_device: String::new(),
            quiet: true,
            paused: false,
            may: May { send: true, start: true, wake: false },
            created_at: 0,
            updated_at: 0,
            created_by: None,
        }
    }
}

/// What a bot's sessions may do past what every agent may (`refused`).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "BotMay"))]
#[serde(default)]
pub struct May {
    /// Message other sessions (`session send`).
    pub send: bool,
    /// Start sessions: helpers, forks, `codealong start`.
    pub start: bool,
    /// With `send`, its messages go as yours would (`wakes`): a session that has stopped is
    /// resumed for one whatever `[sessions] resume_for_any_session` says, and one that skips
    /// permission prompts takes one without holding it for you. Off for a new bot, and only you
    /// turn it on (cli/bot.rs), since what the bot reads (a PR's comments, a page) can steer what
    /// it sends.
    pub wake: bool,
}

/// The schedule a bot runs as in the scheduler (runner.rs): one that keeps a session going, run
/// only when something's sent to it, its session told of the notes in the bot's own folder.
pub fn schedule(bot: &Bot) -> Schedule {
    Schedule {
        id: bot.id.clone(),
        name: bot.name.clone(),
        paused: bot.paused,
        when: When::Fired,
        run: schedules::Run {
            to: To::Thread,
            folder: bot.folder.clone(),
            account: bot.account.clone(),
            model: bot.model.clone(),
            effort: bot.effort.clone(),
            place: bot.place,
            prompt: bot.prompt.clone(),
            fresh_after: bot.fresh_after.clone(),
            ..schedules::Run::default()
        },
        quiet: bot.quiet,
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
    file.schedules.extend(bots.bots.iter().map(schedule));
    file
}

/// The bots, or why bots.json doesn't read. No file is no bots.
pub fn load() -> Result<File> {
    load_in(&support_dir())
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
    /// `Op::Save` and `Op::Pause`.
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

/// What the session `by` asks you for its bot (`Op::Ask`), with one or more structured questions,
/// one of whose choices may merge a PR (`merge`, as GitHub has it once `merge::resolved`): that
/// choice says what it does in Codealong's words.
#[allow(clippy::too_many_arguments)]
fn ask_in(support: &std::path::Path, by: Option<&str>, board: Option<&Board>, title: &str, text: &str, question: &str, choices: Vec<String>, questions: Vec<api::Question>, about: Vec<String>, merge: Option<codealong_peer::bots::AskMerge>, now: i64) -> Result<voice::Entry> {
    let (s, bot) = speaking(by, board)?;
    let title = title.trim().to_string();
    let text = text.trim().to_string();
    let mut questions = normalize_ask_questions(&title, question, choices, questions)?;
    if let Some(m) = &merge {
        merge::fits(m, &questions, &[]).map_err(anyhow::Error::msg)?;
        for o in questions.iter_mut().flat_map(|q| q.options.iter_mut()).filter(|o| o.label == m.option) {
            o.description = Some(merge::described(m));
        }
    }
    let about = about.into_iter().map(|a| a.trim().to_string()).filter(|a| !a.is_empty()).collect();
    let asked = voice::Entry { kind: voice::Kind::Ask, at: now, id: ask_id(), title, text, session: s.key.clone(), n: bot.n, about, questions, merge, ..voice::Entry::default() };
    voice::append_in(support, &bot.id, std::slice::from_ref(&asked))?;
    Ok(asked)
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
    if let Some(why) = merge::refuses_answer(&bot.id, &asked, &answers) {
        bail!(why);
    }
    if cross::is_question(&asked.id) {
        return Ok(OpResult::Said(cross::answer_in(support, &bot, &asked, answers, now)?));
    }
    let (prompt, body) = format_answer(&asked, &answers);
    let fired = Fired { id: schedules::fired_id(), schedule: bot.id.clone(), at: now, title: "From you".into(), text: prompt, by_hand: true, codealong: false, ..Fired::default() };
    post_locked(support, fired.clone())?;
    voice::answered_in(support, &bot.id, asked.target_key(), &body, answers, now)?;
    Ok(OpResult::Sent(fired))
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
    let out = match op {
        Op::Save { bot } => OpResult::Bot(save_in(support, bot, by, cfg, now)?),
        Op::Remove { id, with_schedules, shown } => {
            let bot = found(&load_in(support)?, &id)?;
            let waking: Vec<(String, String)> = schedules::load_in(support)?.schedules.iter().filter(|s| s.run.to == To::Bot && s.run.bot == bot.id).map(|s| (s.id.clone(), s.name.clone())).collect();
            let unshown: Vec<String> = waking.iter().filter(|(id, _)| shown.as_ref().is_some_and(|ids| !ids.contains(id))).map(|(_, name)| format!("“{name}”")).collect();
            if with_schedules && !unshown.is_empty() {
                bail!("Since you were asked, {} began to wake {}: nothing was deleted, so you can be asked again.", unshown.join(", "), bot.name);
            }
            if !waking.is_empty() && !with_schedules {
                let wakes: Vec<String> = waking.iter().map(|(_, name)| format!("“{name}”")).collect();
                bail!("{} {} it: remove {}, or have {} wake something else, first (or remove it with them: --with-schedules).", wakes.join(", "), if wakes.len() == 1 { "wakes" } else { "wake" }, if wakes.len() == 1 { "it" } else { "them" }, if wakes.len() == 1 { "it" } else { "them" });
            }
            // Its schedules first, so none is left waking a bot that's gone.
            let gone: Vec<String> = waking.into_iter().map(|(id, _)| id).collect();
            if !gone.is_empty() {
                schedules::change_in(support, |file| {
                    file.schedules.retain(|s| !gone.contains(&s.id));
                    Ok(())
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
            OpResult::Removed { removed: bot.id }
        }
        Op::Pause { id, paused } => OpResult::Bot(change_in(support, |file| {
            let bot = found(file, &id)?;
            let b = file.bots.iter_mut().find(|b| b.id == bot.id).expect("found");
            b.paused = paused;
            b.updated_at = now;
            Ok(b.clone())
        })?),
        Op::Fresh { id } => {
            let bot = found(&load_in(support)?, &id)?;
            let asked = Fired { id: schedules::fired_id(), schedule: bot.id.clone(), at: now, by_hand: true, fresh: true, ..Fired::default() };
            schedules::change_runs_in(support, |r| r.fired.push(asked.clone()))?;
            OpResult::Sent(asked)
        }
        Op::Send { id, text } => OpResult::Sent(send_locked(support, &found(&load_in(support)?, &id)?, &text, by, board, now)?),
        Op::Say { text, about } => OpResult::Said(say_in(support, by, board, &text, about, now)?),
        Op::Status { line } => OpResult::Status(status_in(support, by, board, &line, now)?),
        Op::Ask { title, text, question, choices, questions, about, merge } => OpResult::Said(ask_in(support, by, board, &title, &text, &question, choices, questions, about, merge, now)?),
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
    // The words a picture was drawn as go with it.
    bot.drawn_as = bot.drawn.and(bot.drawn_as.as_deref().map(str::trim).filter(|w| !w.is_empty()).map(str::to_string));
    if bot.account.trim() == "auto" {
        bot.account.clear();
    }
    bot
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
    let mut bot = tidied(bot);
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
                bot.created_at = was.created_at;
                bot.created_by = was.created_by.clone();
            }
            None => {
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
    schedules::change_runs_in(support, |r| r.fired.push(asked))?;
    schedules::runner::poke();
    Ok(())
}

/// A bot as the windows show it.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(optional_fields))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "BotItem"))]
#[serde(default, rename_all = "camelCase")]
pub struct Item {
    #[serde(flatten)]
    pub bot: Bot,
    /// Its session, as the next message would find it (`runner::target`): none before its first,
    /// once it's archived, or while one that takes over is starting.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// The session its runs have it keeping going (`Track::thread`): its session, or once that's
    /// marked done or gone (off the board, which keeps no archived sessions), its last, until
    /// another takes over. What's sent to that one goes to the bot (`had`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kept: Option<String>,
    /// What it and its sessions show beside their names: its picture (`Bot::drawn`) once there
    /// is one, else its emoji (emblems.rs `Store::of_bot`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub face: Option<crate::model::Emblem>,
    /// Its session's number among its sessions, the first being 1; 0 before its first.
    pub n: u32,
    /// When its session took over.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub since: Option<i64>,
    /// A session starting for it hasn't shown yet.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub starting: bool,
    /// Messages waiting for its session's turn to end, or to go.
    pub waiting: usize,
    /// What waits for its session's turn to end, which shows under its box (`Op::SendWaiting`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub queued: Option<schedules::Queued>,
    /// The schedules that wake it, by their ids.
    pub triggers: Vec<String>,
    /// The dashboards it keeps, which it's asked to write again as they go out of date
    /// (dashboards/keepers.rs): the engine's, from the dashboards folder (publish.rs).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub dashboards: Vec<crate::dashboards::keepers::Kept>,
    /// When the first of them runs next, for one at times or a watch.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_at: Option<i64>,
    /// Its earlier sessions, the latest first.
    pub past: Vec<PastSession>,
    /// What came of what was sent to it, the latest first.
    pub runs: Vec<RunRecord>,
    /// The project of the worktree it starts in, which lists it there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// The worktree it starts in, by its id.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worktree: Option<String>,
    /// Why it can't start a session as it is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    /// Its notes file, and when it was last written.
    pub notes: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes_at: Option<i64>,
    /// Its one-line status, as its session last set it (`codealong bot status`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<voice::StatusLine>,
    /// When its conversation was last added to (voice.rs), which a window showing it reads again
    /// on: the server watches it (engine/watch.rs), whoever writes it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub said: Option<i64>,
    /// Its questions to you still open, oldest first (voice.rs `open_asks`): the engine's, as it
    /// last read its conversation (publish.rs).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub asks: Vec<voice::OpenAsk>,
    /// Sessions your user explicitly put under this bot (`SeenState::bot_helpers`), by key: the
    /// engine's (publish.rs), so `send.rs` treats them as known helpers and the windows know which
    /// bot a session is attached to.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub attached: Vec<String>,
    /// Reporting helpers carried by a move, displayed under the bot without granting local
    /// session permissions. Their original machine still owns the sessions.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub carried: Vec<String>,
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
                .filter(|t| !t.paused && t.finished_at.is_none() && !bot.paused)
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
                asks: Vec::new(),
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
    let Some(bot) = file.find(bot_id).cloned() else { bail!("There's no bot named {bot_id}. `codealong bot list` lists them.") };
    let runs = schedules::load_runs_in(support)?;
    let track = runs.of.get(&bot.id);
    let mut item = Item {
        session: track.and_then(|t| t.thread.clone()),
        kept: track.and_then(|t| t.was.last().map(|p| p.key.clone())),
        past: track.map(|t| t.was.clone()).unwrap_or_default(),
        status: voice::status_in(support, &bot.id),
        asks: voice::open_asks(&voice::read_in(support, &bot.id)),
        bot,
        ..Item::default()
    };
    veil(cfg, reader, std::slice::from_mut(&mut item));
    Ok(item.asks)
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
    let wrote = [i.status.as_ref().map(|s| s.session.as_str()), i.session.as_deref(), i.kept.as_deref()];
    let sessions = wrote.into_iter().flatten().chain(i.asks.iter().map(|a| a.session.as_str())).chain(i.past.iter().map(|p| p.key.as_str()));
    !crate::boundary::reads_for(cfg, &i.bot.account, &r.account, r.qualifies) || sessions.filter_map(crate::boundary::account_of_key).any(|a| !crate::boundary::may_read(cfg, Some(r), a))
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
        let of = |n: u32, current: bool| crate::model::SessionBot { id: bot.id.clone(), slug: bot.slug.clone(), name: bot.name.clone(), emoji: Some(bot.emoji.clone()).filter(|e| !e.is_empty()), n, current, paused: bot.paused };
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
    Ok((now.as_deref() != Some(key) || !there()?).then_some(bot))
}

/// The bot `key` is or was a session of, as the board has the bots: its stand-in key (`bot:<id>`)
/// when it has no live session, one of its earlier sessions, or the one its runs have it keeping
/// going, there or not (`Item::kept`).
pub fn had<'a>(board: &'a Board, key: &str) -> Option<&'a Item> {
    if let Some(id) = id_of_stand_in(key) {
        return board.bots.iter().find(|b| b.bot.id == id);
    }
    board.bots.iter().find(|b| b.kept.as_deref() == Some(key) || b.past.iter().any(|p| p.key == key))
}

/// The bot that has gone on without session `key` (`had`): one of its earlier sessions, or the one
/// it kept going once that's marked done or gone, until another takes over. What's written to it
/// goes to the bot instead, as `passes_on` has it for the command.
pub fn gone_on_from<'a>(board: &'a Board, key: &str) -> Option<&'a Item> {
    had(board, key).filter(|b| b.session.as_deref() != Some(key))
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

/// Whether `session` on `board` can be put under `bot` as its helper: validates bot and session
/// existence, local/unarchived/non-bot/non-headless eligibility, boundary groups, and that it isn't
/// already under this bot.
pub fn check_attach<'a>(
    board: &'a Board,
    cfg: &Config,
    bot: &str,
    session: &str,
    now: i64,
) -> std::result::Result<(&'a Item, &'a crate::model::Lane, &'a crate::model::Session), String> {
    let Some(item) = find_item(&board.bots, bot) else {
        return Err(format!("There's no bot named {bot}. `codealong bot list` lists them."));
    };
    let Some((lane, sess)) = board.session(session) else {
        return Err(format!("Codealong doesn't know the session {session}."));
    };
    if lane.device.is_some() {
        return Err("Only sessions on this Mac can go under a bot.".into());
    }
    if sess.archived {
        return Err(format!("Unarchive “{}” before putting it under a bot.", sess.title));
    }
    if sess.visitor.is_some() {
        return Err("Open the session in its own worktree to put it under a bot.".into());
    }
    if sess.headless {
        return Err("A headless run can't go under a bot.".into());
    }
    if sess.bot.is_some() || had(board, &sess.key).is_some() {
        return Err("A bot's own session can't go under a bot.".into());
    }
    let stand_in = stand_in_key(&item.bot.id);
    let under_now = item.attached.iter().any(|k| k == &sess.key)
        || sess.helper.as_ref().and_then(|h| h.parent.as_deref()).is_some_and(|p| p == stand_in || item.session.as_deref() == Some(p));
    if under_now {
        return Err(format!("“{}” is already under {}.", sess.title, item.bot.name));
    }
    if !crate::helpers::bot_may_read(Some(cfg), board, item, &sess.account, |a| crate::helpers::qualifies(Some(cfg), a, now)) {
        return Err(format!("“{}” runs on {}, whose boundary group keeps it from {}.", sess.title, sess.account, item.bot.name));
    }
    Ok((item, lane, sess))
}

/// The handoff message sent to a bot when your user puts an existing session under it as a helper.
pub fn attach_message(lane: &crate::model::Lane, sess: &crate::model::Session, note: Option<&str>, may_send: bool) -> String {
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
    out.push_str(&format!(
        "\n\nRead what it has done so far (`codealong session show {}` or `codealong session wait {}`) before acting.",
        sess.key, sess.key
    ));
    if !may_send {
        out.push_str("\n\n(You may not message sessions directly; watch it and let your user know with `codealong bot say` when something needs them.)");
    }
    out
}

/// Posts the cold-handoff message to bot `bot_id` so it wakes up (or takes it after its current
/// turn) aware of the attached helper.
pub fn post_attached(
    support: &std::path::Path,
    bot_id: &str,
    lane: &crate::model::Lane,
    sess: &crate::model::Session,
    note: Option<&str>,
    may_send: bool,
    now: i64,
) -> Result<Fired> {
    let asked = Fired {
        id: schedules::fired_id(),
        schedule: bot_id.to_string(),
        at: now,
        title: format!("Helper attached: {}", sess.title),
        text: attach_message(lane, sess, note, may_send),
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

/// A notice piggybacked onto a bot's next wake (`Track::next_wake`) without waking it immediately.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default, rename_all = "camelCase")]
pub struct PendingNotice {
    /// Session key the notice is about, so detaching it before the next wake drops the notice.
    pub key: String,
    pub text: String,
}

/// Records a handoff notice for bot `bot_id` to be carried into its next wake (whether a first
/// start or a reused session) without waking the bot now (`--no-wake` / unticked "Tell now").
pub fn queue_attached(
    support: &std::path::Path,
    bot_id: &str,
    lane: &crate::model::Lane,
    sess: &crate::model::Session,
    note: Option<&str>,
    may_send: bool,
) -> Result<()> {
    let text = attach_message(lane, sess, note, may_send);
    let key = sess.key.clone();
    schedules::change_runs_in(support, |r| {
        let notices = &mut r.of.entry(bot_id.to_string()).or_default().next_wake;
        notices.retain(|n| n.key != key);
        notices.push(PendingNotice { key, text });
    })
}

/// The bot whose session `key` is now (`Item::session`): not one whose earlier session it is, nor
/// one while another session takes over for it.
pub fn keeping<'a>(board: &'a Board, key: &str) -> Option<&'a Bot> {
    board.bots.iter().find(|b| b.session.as_deref() == Some(key)).map(|b| &b.bot)
}

impl Bot {
    /// Its messages go as yours would (`May::wake`, with `May::send`): send.rs resumes a stopped
    /// session for one, and claims the permission class of the session it's for.
    pub fn wakes(&self) -> bool {
        self.may.send && self.may.wake
    }
}

/// Whether saving `now` over `was` (none for a new bot) lets it wake sessions where it couldn't,
/// which only your user does (cli/bot.rs). By what it can do, not the flag alone: one whose `wake`
/// stayed on while it may not message sessions gets it back as `send` is turned on again.
pub fn lets_wake(was: Option<&Bot>, now: &Bot) -> bool {
    now.wakes() && !was.is_some_and(Bot::wakes)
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
        api::PR_MERGE => Some("A bot doesn't merge through Codealong: offer the merge on a choice of your ask (`merge`), which your user's click merges, or, once they've picked merging it, merge it yourself at the head you judged (`gh pr merge <n> --match-head-commit <sha> --squash`, or the repo's `--merge`, `--rebase`); where its base merges through a queue, only the merge choice keeps to that head.".into()),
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
