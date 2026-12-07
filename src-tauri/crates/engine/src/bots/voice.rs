//! A bot's voice: what it says to you, kept apart from what its sessions record. Everything that
//! wakes a bot (a schedule, a helper's report, another session) is a prompt in its session, and a
//! turn the agent takes for each; read as a conversation, that's noise. So a bot's conversation is a
//! log of its own, `conversation.jsonl` in the bot's folder, that lasts across its sessions:
//!
//! - what you wrote to it, noted as it's sent (`heard`: from a window's box to its session, or
//!   `bot send` from you), so a turn is yours by what you sent, not by how its prompt reads: an agent's
//!   bot sends even your words with Codealong's line (runner.rs `sender_for`);
//! - its reply to each turn of yours: its last words in that turn, which a window shows as they're
//!   written while the turn goes on;
//! - what it says by itself (`codealong bot say`), which is how a turn you didn't start speaks;
//! - a note of each turn you didn't start, with what woke it and its last words in brief, which a
//!   window folds away unless the turn failed;
//! - where another of its sessions took over.
//!
//! A turn that says nothing to you is no news: its session is quiet (`Voice`, through the engine's
//! quiet), so it's idle rather than Your turn, whatever the bot's own quiet says. A reply, a post or
//! a turn that failed is news: its session isn't, so it's Your turn. Its one-line status
//! (`codealong bot status`) is kept beside the log (`status.json`).
//!
//! The log is only ever added to, a line at a time (a line that doesn't read, half written, is
//! passed over and never rewritten), from the server and the `codealong` command alike.

use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::model::{Board, Status};
use crate::transcript::Item;

/// How many items of a session's record a page of a look reads: the turns since the last look.
const LIMIT: usize = 400;
/// How many pages back a look reads at most, for a turn longer than a page.
const PAGES: usize = 10;
/// How long before its prompt shows in the session's record a message you sent can have been sent
/// and still be the one it answers: a harness writes the prompt as it takes it, a moment on.
const SLACK_MS: i64 = 2_000;
/// How much of its last words a turn's note keeps.
const NOTE_CHARS: usize = 240;

/// What an entry of a bot's conversation is.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "BotEntryKind"))]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    /// What you wrote to it.
    #[default]
    You,
    /// Its answer to a turn of yours: its last words in that turn.
    Reply,
    /// What it said to you by itself (`codealong bot say`).
    Post,
    /// A turn something else started, with what woke it and its last words in brief.
    Turn,
    /// Another of its sessions took over.
    TookOver,
    /// A question it asked you by itself (`codealong bot ask`), with the choices it offers: open,
    /// keeping it in Needs you, until you write to it again (`open_ask`).
    Ask,
}

/// One entry of a bot's conversation.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(optional_fields = nullable, rename = "BotEntry"))]
#[serde(default, rename_all = "camelCase")]
pub struct Entry {
    pub kind: Kind,
    /// When (ms): when it was sent or said, or when the turn it closes ended.
    pub at: i64,
    #[serde(skip_serializing_if = "String::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub text: String,
    /// The session it's of; none for what you wrote before a session was there to take it.
    #[serde(skip_serializing_if = "String::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub session: String,
    /// That session's number among the bot's, the first being 1.
    #[serde(skip_serializing_if = "is_zero")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub n: u32,
    /// When the turn it closes began (`Reply`, `Turn`): where a window shows it in the session.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<i64>,
    /// How far its session's record was read for the turn it closes: the next look reads on from
    /// there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<i64>,
    /// When the last of what you wrote that a reply answers was sent: what you wrote after is
    /// still to be answered.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub heard: Option<i64>,
    /// What woke it, for a turn you didn't start: a schedule's run, a helper's news, another
    /// session's message, in a few words.
    #[serde(skip_serializing_if = "String::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub cause: String,
    /// What a post is about: sessions, todos, PRs and schedules, by key, id or link.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub about: Vec<String>,
    /// The turn it closes ended in an error: shown, never folded away.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub failed: bool,
    /// How many posts the turn it closes made.
    #[serde(skip_serializing_if = "is_zero")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub posts: u32,
    /// The choices an ask offers, besides what you'd write yourself.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub choices: Vec<String>,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

impl Entry {
    /// Whether it's news to you: a reply with something in it, a turn that posted or failed, or a
    /// post.
    pub fn speaks(&self) -> bool {
        match self.kind {
            Kind::Reply => !self.text.trim().is_empty() || self.failed || self.posts > 0,
            Kind::Turn => self.failed || self.posts > 0,
            Kind::Post | Kind::Ask => true,
            Kind::You | Kind::TookOver => false,
        }
    }
}

/// A bot's one-line status (`codealong bot status`), as `status.json` keeps it.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "BotStatusLine"))]
#[serde(default, rename_all = "camelCase")]
pub struct StatusLine {
    pub line: String,
    pub at: i64,
    /// The session that wrote it.
    pub session: String,
}

/// A bot's conversation, where `support` is Codealong's data folder.
/// A bot's conversation and its status line, in its folder.
const LOG: &str = "conversation.jsonl";
const STATUS: &str = "status.json";

pub fn path_in(support: &Path, id: &str) -> PathBuf {
    super::folder_in(support, id).join(LOG)
}

fn status_path_in(support: &Path, id: &str) -> PathBuf {
    super::folder_in(support, id).join(STATUS)
}

/// Whether `path` is a bot's conversation or its status line, which a window shows as they
/// change: the server watches the bots' folders for them (engine/watch.rs), and not for what else
/// a bot keeps there.
pub fn is_said(support: &Path, path: &Path) -> bool {
    matches!(path.file_name().and_then(|n| n.to_str()), Some(LOG | STATUS)) && path.parent().and_then(Path::parent) == Some(super::folders_in(support).as_path())
}

/// One writer at a time in this process; each entry is one write of one line, which another
/// process's appends don't break into.
static WRITING: Mutex<()> = Mutex::new(());

/// Adds entries to a bot's conversation.
pub fn append_in(support: &Path, id: &str, entries: &[Entry]) -> Result<()> {
    if entries.is_empty() {
        return Ok(());
    }
    let path = path_in(support, id);
    let _held = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&path).with_context(|| format!("Couldn't open {}", path.display()))?;
    for e in entries {
        let mut line = serde_json::to_string(e)?;
        line.push('\n');
        f.write_all(line.as_bytes()).with_context(|| format!("Couldn't write to {}", path.display()))?;
    }
    Ok(())
}

/// A bot's conversation, oldest first; none before anything's in it.
pub fn read_in(support: &Path, id: &str) -> Vec<Entry> {
    // A file that can't be read yet has nothing to show; it's never written over.
    let Ok(text) = std::fs::read_to_string(path_in(support, id)) else { return Vec::new() };
    text.lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
}

/// A bot's question to you still open: its last ask, with nothing you wrote after it.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "BotAsk"))]
#[serde(default, rename_all = "camelCase")]
pub struct OpenAsk {
    /// When it asked, which an answer names it by (`Op::Answer`).
    pub at: i64,
    pub question: String,
    pub choices: Vec<String>,
}

/// The question in `entries` still open: the last ask, when nothing you wrote came after it.
pub fn open_ask(entries: &[Entry]) -> Option<OpenAsk> {
    let last = entries.iter().rposition(|e| e.kind == Kind::Ask)?;
    if entries[last..].iter().any(|e| e.kind == Kind::You) {
        return None;
    }
    let e = &entries[last];
    Some(OpenAsk { at: e.at, question: e.text.clone(), choices: e.choices.clone() })
}

/// A page of a bot's conversation, as a window shows it.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "BotConversation"))]
#[serde(default, rename_all = "camelCase")]
pub struct Conversation {
    /// Oldest first.
    pub entries: Vec<Entry>,
    /// Where they start among all of its entries: the page before is asked for from there, and
    /// there's none before 0.
    pub start: u32,
}

/// The `limit` entries of bot `id`'s conversation before its `before`th, or its last ones. An
/// entry keeps its place: the log is only added to, and a line torn at its end is one that's
/// still being written.
pub fn page_in(support: &Path, id: &str, before: Option<u32>, limit: u32) -> Conversation {
    let all = read_in(support, id);
    let end = before.map_or(all.len(), |b| (b as usize).min(all.len()));
    let start = end.saturating_sub(limit as usize);
    Conversation { entries: all[start..end].to_vec(), start: start as u32 }
}

/// Notes what you wrote to a bot, as it's sent: to its session `session` (its `n`th), or to the
/// bot with none there yet.
pub fn heard_in(support: &Path, id: &str, session: &str, n: u32, text: &str, at: i64) -> Result<()> {
    append_in(support, id, &[Entry { kind: Kind::You, at, text: text.trim().to_string(), session: session.to_string(), n, ..Entry::default() }])
}

/// The bot whose session `key` is now, on `board`: what you write to it goes in its conversation
/// (`heard`). Not a session it had before, which nothing reads into its conversation.
pub fn speaks_for(board: &Board, key: &str) -> Option<crate::model::SessionBot> {
    board.session(key).and_then(|(_, s)| s.bot.clone()).filter(|b| b.current)
}

/// `heard_in` for what you wrote to `bot`'s session `key` from a window, sent at `at`: taken as
/// it's sent, since a resume can write its prompt long after. What can't be noted is said on
/// stderr; the message has gone either way.
pub fn heard(bot: &crate::model::SessionBot, key: &str, text: &str, at: i64) {
    if let Err(e) = heard_in(&crate::config::support_dir(), &bot.id, key, bot.n, text, at) {
        eprintln!("codealong: couldn't note what you wrote to {} in its conversation: {e:#}", bot.name);
    }
}

/// A bot's status line, once it has written one.
pub fn status_in(support: &Path, id: &str) -> Option<StatusLine> {
    crate::store::read(&status_path_in(support, id), "a bot's status").ok().flatten()
}

/// Writes a bot's status line.
pub fn set_status_in(support: &Path, id: &str, status: &StatusLine) -> Result<()> {
    let path = status_path_in(support, id);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    crate::store::change(&path, "a bot's status", |s: &mut StatusLine| {
        *s = status.clone();
        true
    })
    .map(|_| ())
}

/// What a look at a bot session's record adds to its conversation. `items` are what it recorded
/// since the last look, oldest first, its turns all ended; `yours` when each of your messages still
/// to be answered was sent; `posts` when it said something by itself in this session. The first
/// turn that could take what you sent (`answers`) whose prompts came once it was sent is yours,
/// closed by its reply; any other is closed by a note of what woke it. `failed` says the last of
/// them ended in an error.
pub fn closing(items: &[Item], yours: &[(i64, String)], posts: &[i64], session: &str, n: u32, failed: bool) -> Vec<Entry> {
    let turns = turns(items);
    let mut unheard = yours.iter().peekable();
    let last = turns.len().saturating_sub(1);
    turns
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let began = t.prompts[0].at;
            let asked = t.prompts.iter().map(|p| p.at).max().unwrap_or(began);
            let ended = t.done.last().map_or(asked, |d| d.at.max(asked));
            let mut heard = None;
            while let Some((y, _)) = unheard.next_if(|(y, text)| takes(t, *y, text)) {
                heard = Some(*y);
            }
            let words = t.done.iter().rev().find(|d| d.kind == "agent").map(|d| d.text.trim().to_string()).unwrap_or_default();
            let made = posts.iter().filter(|&&p| p + SLACK_MS >= began && p <= ended + SLACK_MS).count() as u32;
            let base = Entry { at: ended, session: session.to_string(), n, from: Some(began), to: Some(ended), failed: failed && i == last, posts: made, ..Entry::default() };
            match heard {
                Some(_) => Entry { kind: Kind::Reply, text: words, heard, ..base },
                // A dash in a turn you didn't start says nothing (an orchestrator's run with nothing
                // new answered with one, as it was once asked to: listen.rs `says_nothing`); your
                // reply is what it said, whatever it was.
                None => Entry { kind: Kind::Turn, text: if crate::listen::says_nothing(&words) { String::new() } else { brief(&words) }, cause: woke_by(&t.prompts), ..base },
            }
        })
        .collect()
}

/// One turn of a session's record: the prompts that began it, and what the agent did.
struct Turn<'a> {
    prompts: Vec<&'a Item>,
    done: Vec<&'a Item>,
}

fn is_prompt(it: &Item) -> bool {
    matches!(it.kind, "you" | "codealong" | "peer")
}

/// Whether prompt `p` can be what you wrote (`text`): it has your words whole (`holds`: a new
/// session's first prompt has what was sent with it word for word, prompt.rs `start`, and an
/// agent's bot sends yours with Codealong's line), or it goes as yours (a window's box sends so).
/// Not a schedule's run, though one you made goes as yours, nor a session that a schedule or a
/// helper's report started.
fn answers(p: &Item, text: &str) -> bool {
    holds(&p.text, text) || (p.kind == "you" && crate::schedules::runner::glance(&p.text).is_none() && super::prompt::glance(&p.text).is_none())
}

/// Whether turn `t` takes what you sent at `y` (`text`): by one of its prompts that came after it
/// was sent (a moment before, as a harness writes its prompt) and can be it (`answers`), not by an
/// earlier prompt of the turn while what you sent waited for it to end.
fn takes(t: &Turn, y: i64, text: &str) -> bool {
    t.prompts.iter().any(|p| y <= p.at + SLACK_MS && answers(p, text))
}

/// Whether a prompt has `text` as paragraphs of its own, as a send puts what's sent (prompt.rs
/// `send`, `start`): not words of it within another's, such as a bot's own instructions naming
/// `codealong bot status` when what you wrote was "status". Codealong's messages that waited for a
/// turn together go as one, each indented under a heading of its own (acp/queue.rs
/// `format_batch`): what you wrote is one of them, or paragraphs of one.
fn holds(prompt: &str, text: &str) -> bool {
    let (prompt, text) = (prompt.trim(), text.trim());
    let prompt = prompt.strip_prefix(crate::send::RESUMED_TO_TELL).map_or(prompt, str::trim_start);
    if let Some(bodies) = crate::acp::batched(prompt) {
        return bodies.iter().any(|body| holds(body, text));
    }
    !text.is_empty() && (prompt == text || prompt.starts_with(&format!("{text}\n\n")) || prompt.ends_with(&format!("\n\n{text}")) || prompt.contains(&format!("\n\n{text}\n\n")))
}

/// A record's items as turns: prompts in a row begin one (what waited for a turn to end goes in
/// together), and what follows them till the next prompt is its. A prompt the session took in
/// while its turn went on goes into that turn: one its record marks so (`Item::queued`: Claude
/// Code hands a message sent mid-turn, a helper's report with the output of the call that waited
/// on it, to the turn), or one that came while the agent's last call had no words after it. That
/// turn's last words are still its reply. What comes before the first prompt ended a turn read
/// before.
fn turns(items: &[Item]) -> Vec<Turn<'_>> {
    let mut out: Vec<Turn> = Vec::new();
    for it in items {
        let prompt = is_prompt(it);
        match out.last_mut() {
            Some(t) if prompt && (t.done.is_empty() || it.queued || at_work(&t.done)) => t.prompts.push(it),
            Some(t) if !prompt => t.done.push(it),
            _ if prompt => out.push(Turn { prompts: vec![it], done: Vec::new() }),
            _ => {}
        }
    }
    out
}

/// Whether the agent is still at work in a turn that's done `done` so far: its last call, past any
/// note but a stop (a compaction goes on with the turn; a stop ends it), has no words after it.
fn at_work(done: &[&Item]) -> bool {
    done.iter().rev().find(|d| d.kind != "note" || d.stop).is_some_and(|d| matches!(d.kind, "tool" | "result"))
}

/// What woke a turn, in a few words: each distinct prompt's, joined.
fn woke_by(prompts: &[&Item]) -> String {
    let mut seen: Vec<String> = Vec::new();
    for p in prompts {
        let w = woke_by_one(p);
        if !w.is_empty() && !seen.contains(&w) {
            seen.push(w);
        }
    }
    seen.join(" · ")
}

fn woke_by_one(it: &Item) -> String {
    match it.kind {
        "codealong" => it.glance.as_ref().map_or_else(|| crate::glance::of(&it.text).words(), |g| g.words()),
        "peer" => format!("A message from {}", it.from.as_deref().unwrap_or("another session")),
        // A schedule you made goes as yours, its line saying which (runner.rs `prompt_of`).
        _ => crate::schedules::runner::glance(&it.text).or_else(|| super::prompt::glance(&it.text)).map_or_else(|| crate::glance::first_sentence(&it.text).to_string(), |g| g.words()),
    }
}

/// Its last words in brief: their first paragraph, cut short.
fn brief(text: &str) -> String {
    let first = text.trim().split("\n\n").next().unwrap_or_default().trim();
    if first.chars().count() <= NOTE_CHARS {
        return first.to_string();
    }
    let cut: String = first.chars().take(NOTE_CHARS).collect();
    format!("{}…", cut.trim_end())
}

/// What a bot's log knows of one of its sessions, for a look at it seen for the first time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Known {
    /// Read through this time.
    Read(i64),
    /// Nothing of it, but of the bot's other sessions: a new session, read from its start.
    New,
    /// Nothing of the bot at all: its conversation starts now, not from what came before.
    Nothing,
}

/// What a bot's log knows of session `key`: how far it read it, or that it's new to a bot whose
/// log has begun (another session's entries, or a message of yours it's still to answer).
pub fn known(entries: &[Entry], key: &str, n: u32) -> Known {
    let answered = entries.iter().filter_map(|e| e.heard).max().unwrap_or(i64::MIN);
    match entries.iter().filter(|e| same_session(e, key, n)).filter_map(|e| e.to).max() {
        Some(to) => Known::Read(to),
        None if entries.iter().any(|e| !e.session.is_empty()) => Known::New,
        // What you wrote to a bot with no session yet started this one: its first reply is yours,
        // whenever it's first seen.
        None if entries.iter().any(|e| e.kind == Kind::You && e.at > answered) => Known::New,
        None => Known::Nothing,
    }
}

/// Whether an entry is of session `key`, the bot's `n`th: a copy a stopped session was resumed as
/// (runner.rs `follow_copy`) has a key of its own and keeps its number, and its record reads on
/// back into its original's, so it's the same session going on.
fn same_session(e: &Entry, key: &str, n: u32) -> bool {
    e.session == key || (n > 0 && e.n == n && !e.session.is_empty())
}

/// The session a bot's log names last, with its number: the one it had when last looked at.
pub fn last_session(entries: &[Entry]) -> Option<(String, u32)> {
    entries.iter().rev().find(|e| !e.session.is_empty()).map(|e| (e.session.clone(), e.n))
}

/// What's to do for bots' conversations, as a board shows their sessions.
#[derive(Debug, Clone, PartialEq)]
pub enum Job {
    /// A turn began: its session is quiet till it's said something.
    Hush { key: String },
    /// Its turns since `from` ended: read them into its conversation. `last` is its last activity
    /// as the board had it, which a read reads through, though its record's last item can be
    /// earlier (a line that makes no item: Codex's `task_complete`).
    Read { bot: String, key: String, n: u32, from: i64, last: i64, failed: bool },
    /// Session `key` took over for the bot.
    TookOver { bot: String, key: String, n: u32, at: i64 },
}

/// Where each bot's session stood at the last look: the engine's side of their conversations.
#[derive(Default)]
pub struct Voice {
    /// Bot sessions in a turn on the last board.
    working: HashSet<String>,
    /// Each bot's session on the last board, with its number, by the bot's id.
    current: HashMap<String, (String, u32)>,
    /// How far each bot session's record has been read (ms), by its key.
    read: HashMap<String, i64>,
    /// Sessions being read now.
    reading: HashSet<String>,
}

impl Voice {
    /// What's due on `board` (at `now`): `known(bot, key, n)` says what a bot's log knows of a
    /// session, and `last(bot)` the session its log names last, with its number, each asked once
    /// for a session or a bot. A copy that takes its session's place (the same number) goes on
    /// from where its original was read, and isn't a session taking over.
    pub fn due(&mut self, board: &Board, known: impl Fn(&str, &str, u32) -> Known, last: impl Fn(&str) -> Option<(String, u32)>) -> Vec<Job> {
        let mut jobs = Vec::new();
        for lane in board.lanes.iter().filter(|l| l.device.is_none()) {
            for s in lane.sessions.iter().filter(|s| s.visitor.is_none() && !s.archived) {
                let Some(bot) = s.bot.as_ref().filter(|b| b.current) else { continue };
                let before = match self.current.get(&bot.id) {
                    Some(k) => Some(k.clone()),
                    None => last(&bot.id),
                };
                match &before {
                    Some((k, n)) if *k != s.key && *n == bot.n => {
                        if let Some(&read) = self.read.get(k) {
                            self.read.entry(s.key.clone()).or_insert(read);
                        }
                    }
                    Some((k, _)) if *k != s.key => jobs.push(Job::TookOver { bot: bot.id.clone(), key: s.key.clone(), n: bot.n, at: s.started_at.unwrap_or(s.last_activity) }),
                    _ => {}
                }
                self.current.insert(bot.id.clone(), (s.key.clone(), bot.n));
                let in_turn = crate::automate::in_turn(s);
                // Read from where its log left off; a new session from its start; and a bot whose
                // conversation begins now from this turn, or from now if it's not in one.
                let read = *self.read.entry(s.key.clone()).or_insert_with(|| match known(&bot.id, &s.key, bot.n) {
                    Known::Read(to) => to,
                    Known::New => 0,
                    Known::Nothing if in_turn => s.status_since.unwrap_or(s.last_activity) - 1,
                    Known::Nothing => s.last_activity,
                });
                if in_turn {
                    if self.working.insert(s.key.clone()) {
                        jobs.push(Job::Hush { key: s.key.clone() });
                    }
                    continue;
                }
                self.working.remove(&s.key);
                if s.last_activity <= read || !self.reading.insert(s.key.clone()) {
                    continue;
                }
                jobs.push(Job::Read { bot: bot.id.clone(), key: s.key.clone(), n: bot.n, from: read, last: s.last_activity, failed: s.status == Status::Error });
            }
        }
        jobs
    }

    /// A look at `key` is over, its record read through `to` (none for one that couldn't be read,
    /// which the next board looks at again).
    pub fn looked(&mut self, key: &str, to: Option<i64>) {
        self.reading.remove(key);
        if let Some(to) = to {
            let read = self.read.entry(key.to_string()).or_default();
            *read = (*read).max(to);
        }
    }
}

/// Does `jobs`, from a worker: reads what each session recorded into its bot's conversation, and
/// makes a session quiet or not by whether its turns said something to you.
pub fn run(engine: &crate::engine::Handle, voice: &Mutex<Voice>, jobs: Vec<Job>) {
    let support = crate::config::support_dir();
    for job in jobs {
        match job {
            Job::Hush { key } => {
                engine.quiet(vec![key], true);
            }
            Job::TookOver { bot, key, n, at } => {
                let entry = Entry { kind: Kind::TookOver, at, session: key, n, text: format!("Session {n} took over"), ..Entry::default() };
                if let Err(e) = append_in(&support, &bot, &[entry]) {
                    eprintln!("codealong: couldn't note a bot's new session in its conversation: {e:#}");
                }
            }
            Job::Read { bot, key, n, from, last, failed } => {
                let to = look(engine, &support, &bot, &key, n, from, failed).map(|to| to.max(last));
                voice.lock().unwrap_or_else(|e| e.into_inner()).looked(&key, to);
            }
        }
    }
}

/// What a session recorded after `from`, oldest first: its pages back, from the newest, till one
/// reaches `from` or its start, so a turn whose prompt is pages back is read whole (`PAGES` at
/// most: a turn longer than that is read from where they reach). `read` reads the page before a
/// place, the newest with none.
fn since(mut read: impl FnMut(Option<u64>) -> Result<crate::transcript::Page>, from: i64) -> Result<Vec<Item>> {
    let mut items: Vec<Item> = Vec::new();
    let mut before = None;
    for _ in 0..PAGES {
        let page = read(before)?;
        let reached = page.items.first().is_none_or(|i| i.at <= from);
        let mut newer = std::mem::take(&mut items);
        items = page.items.into_iter().filter(|i| i.at > from).collect();
        items.append(&mut newer);
        match page.before {
            Some(b) if !reached => before = Some(b),
            _ => break,
        }
    }
    Ok(items)
}

/// Reads session `key`'s turns since `from` into bot `bot`'s conversation: how far it read, none
/// when it couldn't.
fn look(engine: &crate::engine::Handle, support: &Path, bot: &str, key: &str, n: u32, from: i64, failed: bool) -> Option<i64> {
    let cfg = crate::config::current().ok()?;
    let archived = engine.archived();
    let (to, speaks) = take_in(support, bot, key, n, from, failed, pages(|f| engine.read(f), &archived, &cfg, key))?;
    if let Some(speaks) = speaks {
        engine.quiet(vec![key.to_string()], !speaks);
    }
    Some(to)
}

/// Session `key`'s pages as its bot reads them, `on` reading by the board: back past a copy's
/// start into the session it was copied from (`page_with`), since a copy goes on from where its
/// original was read (`Voice::due`), and the original's record can hold the prompt of a turn the
/// copy ended.
fn pages<'a>(on: impl Fn(&dyn Fn(&Board) -> Result<crate::transcript::Page>) -> Result<crate::transcript::Page> + 'a, archived: &'a crate::archived::ArchivedIndex, cfg: &'a crate::config::Config, key: &'a str) -> impl FnMut(Option<u64>) -> Result<crate::transcript::Page> + 'a {
    move |before| on(&|b: &Board| crate::transcript::page_with(b, archived, cfg, key, before, LIMIT, |_| Ok(())))
}

/// Reads session `key`'s turns since `from`, `read` reading its pages, into bot `bot`'s
/// conversation: how far it read, and whether what it added speaks to you (none when it added
/// nothing). None when it couldn't.
fn take_in(support: &Path, bot: &str, key: &str, n: u32, from: i64, failed: bool, read: impl FnMut(Option<u64>) -> Result<crate::transcript::Page>) -> Option<(i64, Option<bool>)> {
    let items = match since(read, from) {
        Ok(items) => items,
        Err(e) => {
            eprintln!("codealong: couldn't read a bot's session for its conversation: {e:#}");
            return None;
        }
    };
    let log = read_in(support, bot);
    let answered = log.iter().filter_map(|e| e.heard).max().unwrap_or(i64::MIN);
    let yours: Vec<(i64, String)> = log.iter().filter(|e| e.kind == Kind::You && e.at > answered).map(|e| (e.at, e.text.clone())).collect();
    let posts: Vec<i64> = log.iter().filter(|e| matches!(e.kind, Kind::Post | Kind::Ask) && same_session(e, key, n)).map(|e| e.at).collect();
    let entries = closing(&items, &yours, &posts, key, n, failed);
    if let Err(e) = append_in(support, bot, &entries) {
        eprintln!("codealong: couldn't write a bot's conversation: {e:#}");
        return None;
    }
    let speaks = (!entries.is_empty()).then(|| entries.iter().any(Entry::speaks));
    Some((items.iter().map(|i| i.at).max().unwrap_or(from).max(from), speaks))
}

#[cfg(test)]
mod tests;
