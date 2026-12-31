//! A Mac's bots as devices share them: each bot as another device lists it (`BotCard`, in the
//! feed as `FeedMsg::bots` for a device that says `proto::BOTS`), and its conversation, as a page
//! of it reads (`BotConversation`, `api::BOT_CONVERSATION`). The engine keeps the conversation
//! (its bots/voice.rs, `conversation.jsonl` in the bot's folder) in these same shapes, which its
//! windows read too, so a device reads what a window does.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::api;
use crate::model::Emblem;
use crate::pr;

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// How many entries a page of a bot's conversation has when it's asked for none
/// (`params::BotPage::limit` 0): the windows' own page (botConversation.ts `BOT_PAGE`).
pub const PAGE: u32 = 120;

/// How many of a bot's earlier sessions its card lists (`BotCard::past`): as many as its Mac's
/// windows offer under Earlier sessions (menus.ts, BotConversation.tsx).
pub const PAST: usize = 12;

/// What an entry of a bot's conversation is. A build before a kind can't read an entry of it, and
/// with it the page it's in: a new kind goes only to a device that says a word of its own in
/// `proto::KNOWS`.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "kebab-case")]
pub enum BotEntryKind {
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
    /// A question (or several) it asked you by itself (`codealong bot ask`): open, keeping it in
    /// Needs you, until you answer or dismiss it (the engine's voice.rs `open_asks`).
    Ask,
    /// Closes an open ask without sending a user chat turn (dismissed by you or withdrawn by the
    /// bot). Sent only to peers advertising `proto::BOT_ASKS`.
    Dismiss,
}

/// One entry of a bot's conversation.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(optional_fields = nullable))]
#[serde(default, rename_all = "camelCase")]
pub struct BotEntry {
    pub kind: BotEntryKind,
    /// When (ms): when it was sent or said, or when the turn it closes ended.
    pub at: i64,
    #[serde(skip_serializing_if = "String::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub text: String,
    /// The session it's of, by its key on the bot's Mac; none for what you wrote before a session
    /// was there to take it.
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
    /// The choices an ask offers, besides what you'd write yourself (legacy single-question asks).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub choices: Vec<String>,
    /// Stable ID for an `Ask` entry (`ask-<hex>`). Empty on legacy pre-multi-ask entries.
    #[serde(skip_serializing_if = "String::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub id: String,
    /// Short title for an `Ask` entry (shown in queued ask rows and the minimized tray).
    #[serde(skip_serializing_if = "String::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub title: String,
    /// Structured questions on an `Ask` entry; empty on legacy asks, which synthesize one from
    /// `text` and `choices`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub questions: Vec<api::Question>,
    /// The `Ask::id` (or `at:<ms>` for a legacy ask) that this `You` answer or `Dismiss` closes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<String>,
    /// Structured picks on a `You` entry answering an ask (question text -> labels or own words).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub answers: BTreeMap<String, Vec<String>>,
    /// The PR one choice of an `Ask` entry merges when you pick it (`AskMerge`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub merge: Option<AskMerge>,
    /// The idle sessions one choice of an `Ask` entry archives when you pick it (`AskArchive`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub archive: Option<AskArchive>,
    /// The bot's helpers an `Ask` entry asks for (`bot ask --for`), by key: a question a helper's
    /// turn ended on, which nothing else shows you. Your answer goes to each as your own words
    /// (the engine's actions/bots.rs `pass_on_answer`), as well as to the bot.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub helpers: Vec<String>,
    /// The command a `You` entry tells its session you ran in a terminal, read back from its
    /// words as a page is cut (the engine's voice.rs `page_of`), never kept in the log. A device
    /// without it shows the words.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ran: Option<api::Ran>,
    /// What a `Reply` said along a turn of yours before its last words, which close it (none on
    /// those): what it answered a message you sent into the turn, or another update on the way.
    /// It isn't a turn's close: it reads nothing on (`to`) and answers nothing (`heard`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub along: Option<BotAlong>,
    /// What it put in front of you before this entry that no entry before it has, oldest first (the
    /// engine's voice.rs `hand_over`): each shows where it was handed over, whatever this entry
    /// folds into. A device without it shows none, and a bot moved to one loses these cards, not
    /// the files: it could only have named them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub handed: Vec<BotHanded>,
}

/// Files a bot put in front of you in one go (`codealong present`, its harness's own way), as its
/// session's record has them on the call. They're asked for by the entry that has them
/// (`api::BOT_SAID`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BotHanded {
    /// When the call was made (ms).
    pub at: i64,
    pub sent: api::SentFiles,
}

/// What a bot said along a turn of yours, before the turn's last words (`BotEntry::along`). A
/// device that doesn't say `proto::BOT_ALONG` gets the answers as replies and no updates.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "kebab-case")]
pub enum BotAlong {
    /// Its first words after a message of yours that came while the turn went on: that
    /// message's answer, shown under it.
    Answer,
    /// Anything else it said on the way, which a window folds.
    Update,
}

/// A PR that one choice of a bot's ask merges when you pick it (`codealong bot ask`, a choice's
/// `merge`): Codealong merges it under your GitHub sign-in at your click, never the bot. What it
/// says of the PR is GitHub's, read as the bot asked, and checked with GitHub again at the click
/// (the engine's bots/merge.rs). Only its own click merges: picking its label as a plain answer
/// (`BotAnswer`, an older device) is refused, so a device that doesn't know it shows the choice
/// with what it does in Codealong's words (its `description`) and can't merge from there.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(default, rename_all = "camelCase")]
pub struct AskMerge {
    /// The choice it rides on, by its label: the bot's words.
    pub option: String,
    /// `owner/name`.
    pub repo: String,
    pub number: u64,
    /// The PR's title, as GitHub had it when the bot asked.
    #[serde(skip_serializing_if = "String::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub title: String,
    /// The head commit the bot judged it at, whole, as GitHub had it then: only that merges.
    pub head: String,
    /// How it merges; none where its base merges through a queue, which picks.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional = nullable))]
    pub method: Option<pr::Method>,
    /// Its base merges through a queue: picking it adds it to the queue.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub queue: bool,
    /// The repo asks no review of it (GitHub's `reviewDecision` was none).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub no_review: bool,
}

impl AskMerge {
    /// `owner/name#number`, as Codealong names a PR.
    pub fn key(&self) -> String {
        format!("{}#{}", self.repo, self.number)
    }
}

/// One idle session offered to archive inside an `AskArchive`.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(default, rename_all = "camelCase")]
pub struct AskArchiveSession {
    /// Full session key on the bot's Mac.
    pub key: String,
    /// The session's title, as the board had it when the bot asked.
    #[serde(skip_serializing_if = "String::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub title: String,
    /// Brief note on why the bot thinks it is ready to archive.
    #[serde(skip_serializing_if = "String::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub reason: String,
    /// The session's `last_activity` when the bot asked: if it has had new activity since,
    /// Codealong leaves it open at your click.
    #[serde(default)]
    pub at: i64,
    /// A worktree was made for it that archiving it removes where nothing in it would be lost, as
    /// the board had it when the bot asked. Not for one in a main checkout, in no repo, in a
    /// worktree made by hand or in a reusable one, whose folder stays whatever is in it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub worktree: bool,
}

/// One or more idle sessions that one choice of a bot's ask archives when you pick it
/// (`codealong bot ask`, a choice's `archive`): Codealong archives them at your click, never the
/// bot. What it says of each session is the board's, read as the bot asked, and checked again at
/// your click (the engine's bots/archive.rs). Only its own click archives: picking its label as a
/// plain answer (`BotAnswer`, an older device) is refused, so a device that doesn't know it shows
/// the choice with what it does in Codealong's words (its `description`) and can't archive from
/// there.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(default, rename_all = "camelCase")]
pub struct AskArchive {
    /// The choice it rides on, by its label: the bot's words.
    pub option: String,
    /// The sessions offered to archive, as the board had them when the bot asked.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sessions: Vec<AskArchiveSession>,
}

impl BotEntry {
    /// Whether it's news to you: a reply with something in it, words or files, a turn that posted
    /// or failed, or a post.
    pub fn speaks(&self) -> bool {
        match self.kind {
            BotEntryKind::Reply => !self.text.trim().is_empty() || self.failed || self.posts > 0 || !self.handed.is_empty(),
            BotEntryKind::Turn => self.failed || self.posts > 0,
            BotEntryKind::Post | BotEntryKind::Ask => true,
            BotEntryKind::You | BotEntryKind::TookOver | BotEntryKind::Dismiss => false,
        }
    }
}

/// How often you write to a bot (the engine's voice.rs `wrote`), so the quick panel offers a prompt
/// to the ones you do.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(default, rename_all = "camelCase")]
pub struct BotWrote {
    /// When you last wrote to it or answered it.
    pub at: i64,
    /// How many times you had in the month up to then.
    pub times: u32,
}

/// A bot's one-line status (`codealong bot status`), as its session last set it.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(default, rename_all = "camelCase")]
pub struct BotStatusLine {
    pub line: String,
    pub at: i64,
    /// The session that wrote it, by its key on the bot's Mac.
    pub session: String,
}

/// A bot's ask to you still open: one or more structured questions, optional title/context and
/// `about` links, closed only when you answer or dismiss it (the engine's voice.rs `open_asks`).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(default, rename_all = "camelCase")]
pub struct BotAsk {
    /// Stable ID (`ask-<hex>`) for new asks; empty for legacy asks addressed by `at`.
    #[serde(skip_serializing_if = "String::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub id: String,
    /// When it asked (ms), which legacy answers name it by (`params::BotAnswer::at`).
    pub at: i64,
    #[serde(skip_serializing_if = "String::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub title: String,
    /// Optional brief context above the questions (empty when the single question carries all text).
    #[serde(skip_serializing_if = "String::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub text: String,
    /// Normalized questions (always at least one on newly built asks: legacy asks synthesize one
    /// from `text` + `choices`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub questions: Vec<api::Question>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub about: Vec<String>,
    /// Legacy single-question text, populated alongside `questions` so older peers reading
    /// `BotCard::ask` keep working.
    #[serde(skip_serializing_if = "String::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub question: String,
    /// Legacy single-question choice labels, populated alongside `questions` for older peers.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub choices: Vec<String>,
    /// The session that asked, by its key on the bot's Mac: what a boundary group keeps from a
    /// reader outside it goes by it, after another session has taken over too.
    #[serde(skip_serializing_if = "String::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub session: String,
    /// The PR one of its choices merges when you pick it.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional = nullable))]
    pub merge: Option<AskMerge>,
    /// The idle sessions one of its choices archives when you pick it.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional = nullable))]
    pub archive: Option<AskArchive>,
    /// The bot's helpers it asks for (`BotEntry::helpers`), by key: your answer goes to each as
    /// yours.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub helpers: Vec<String>,
}

/// Synthetic `reply_to` key for a legacy ask that has no `id`.
pub fn legacy_ask_key(at: i64) -> String {
    format!("at:{at}")
}

impl BotAsk {
    /// Normalized `BotAsk` view of a `BotEntryKind::Ask` conversation entry.
    pub fn from_entry(e: &BotEntry) -> Option<Self> {
        if e.kind != BotEntryKind::Ask {
            return None;
        }
        let (questions, text) = if !e.questions.is_empty() {
            (e.questions.clone(), e.text.clone())
        } else {
            let options = e.choices.iter().map(|label| api::Choice { label: label.clone(), description: None, recommended: false, preview: None }).collect();
            (vec![api::Question { question: e.text.clone(), header: None, options, multi_select: false, form: None }], String::new())
        };
        let question = questions
            .first()
            .map(|q| q.question.clone())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| if !e.title.trim().is_empty() { e.title.clone() } else { e.text.clone() });
        let choices = questions
            .first()
            .map(|q| q.options.iter().map(|o| o.label.clone()).collect())
            .unwrap_or_default();
        Some(Self {
            id: e.id.clone(),
            at: e.at,
            title: e.title.clone(),
            text,
            questions,
            about: e.about.clone(),
            question,
            choices,
            session: e.session.clone(),
            merge: e.merge.clone(),
            archive: e.archive.clone(),
            helpers: e.helpers.clone(),
        })
    }

    /// Key used in `reply_to` to target this ask: its stable id, or `at:<ms>` for legacy asks.
    pub fn target_key(&self) -> String {
        if !self.id.is_empty() { self.id.clone() } else { legacy_ask_key(self.at) }
    }

    /// Short display label: its title when given, else its first question, else its context text.
    pub fn headline(&self) -> &str {
        if !self.title.trim().is_empty() {
            return self.title.trim();
        }
        if let Some(q) = self.questions.first().map(|q| q.question.trim()).filter(|s| !s.is_empty()) {
            return q;
        }
        if !self.question.trim().is_empty() {
            return self.question.trim();
        }
        self.text.trim()
    }
}

/// A page of a bot's conversation, as a window shows it.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(default, rename_all = "camelCase")]
pub struct BotConversation {
    /// Oldest first.
    pub entries: Vec<BotEntry>,
    /// Where they start among all of its entries: the page before is asked for from there
    /// (`params::BotPage::before`), and there's none before 0.
    pub start: u32,
}

/// The bot a PR is with (the engine's bots/owner.rs), as the windows, `codealong pr show` and your
/// other devices (`pr::PrCard::bot`) have it.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(optional_fields = nullable))]
#[serde(default, rename_all = "camelCase")]
pub struct PrBot {
    pub id: String,
    /// What a command names it by (`Bot::slug`).
    pub slug: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub face: Option<Emblem>,
    /// The open hand-over it has it by; none where the PR is the bot's own work.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hand_over: Option<String>,
    /// The bot that handed it over, by name; none when you did.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
}

/// How much you hear of a bot's own turns, whichever of its sessions takes them (`SessionBot::heard`).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum Heard {
    /// Only what needs you: what it says to you is in its conversation, for when you look.
    Quiet,
    /// It's ahead of the rest each time it waits on you, as a Loud session is (`Session::loud`).
    Loud,
    /// What it says to you is Your turn. Also what a later build's reads as.
    #[default]
    #[serde(other)]
    Normal,
}

impl Heard {
    pub fn is_normal(&self) -> bool {
        *self == Heard::Normal
    }
}

/// A bot as another device lists it: who it is, what it's at, what it asks you, and whether its
/// conversation has more since it was read (`said`). Cut from the engine's `BotItem`, which has
/// what only its Mac's windows show (its settings, its schedules, its runs). Every field reads as
/// empty when it's missing, so builds before and after a field read each other.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct BotCard {
    /// Its id, which a request about it names it by (`params::BotPage::bot`).
    pub id: String,
    /// What it's named by: `security`, written `bot:security`.
    pub slug: String,
    pub name: String,
    /// What work should be sent to this bot from the quick panel (`Bot::takes`), when set; blanked
    /// when a boundary keeps the bot out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub takes: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub emoji: Option<String>,
    /// What it shows beside its name: its picture once there is one (which a device reads with
    /// `api::IMAGE_READ`, as `images/<picture>`, as it does a session's emblem), with its emoji for
    /// a device that can't load it, else its emoji. Only to a device that says
    /// `proto::EMBLEM_PICTURES`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub face: Option<Emblem>,
    /// Its one-line status, as its session last set it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<BotStatusLine>,
    /// Its oldest open ask, kept populated alongside `asks` so older devices reading only
    /// `BotCard::ask` keep working.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ask: Option<BotAsk>,
    /// All asks still open, oldest first, for devices reading `proto::BOT_ASKS`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub asks: Vec<BotAsk>,
    /// Nothing wakes it: the schedules that would are skipped. What you write still reaches it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub paused: bool,
    /// A session starting for it hasn't shown yet.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub starting: bool,
    /// Messages waiting for its session's turn to end, or to go.
    #[serde(skip_serializing_if = "is_zero")]
    pub waiting: u32,
    /// When the first of the schedules that wake it runs next.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_at: Option<i64>,
    /// How many schedules wake it: with none, writing to it is what starts its next session (bots.ts
    /// `noSessionWords`).
    #[serde(skip_serializing_if = "is_zero")]
    pub schedules: u32,
    /// Its session, by its key on its Mac, as the next message would find it: none before its
    /// first, once it's archived, or while one that takes over is starting.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// The session it keeps going, by its key on its Mac: its session, or once that's marked done
    /// or gone, its last, until another takes over.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kept: Option<String>,
    /// Its session's number among its sessions, the first being 1; 0 before its first.
    #[serde(skip_serializing_if = "is_zero")]
    pub n: u32,
    /// When its session took over.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub since: Option<i64>,
    /// Its earlier sessions, the latest first, the first `PAST` of them: each is a session on its
    /// Mac, opened by its key as any archived session is. Another machine gets none of a bot a
    /// boundary group keeps from it, as it gets no status line.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub past: Vec<BotPast>,
    /// Sessions on earlier machines that still report to this bot after a move.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub carried: Vec<String>,
    /// Why it can't start a session as it is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    /// When its conversation was last added to: a device showing it reads it again once this
    /// moves on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub said: Option<i64>,
    /// How often you write to it; none before you have.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wrote: Option<BotWrote>,
    /// The project of the worktree it starts in, which lists it there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// Id of the worktree for a bot without a current session, relative to its home device.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worktree: Option<String>,
}

/// One of a bot's earlier sessions, as its card lists it (`BotCard::past`).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct BotPast {
    /// The session, by its key on the bot's Mac.
    pub key: String,
    /// Its number among the bot's sessions, the first being 1.
    pub n: u32,
    /// When it took over, and when another took over from it (ms).
    pub from: i64,
    pub to: i64,
    pub ended: BotEnded,
}

/// Why one of a bot's sessions was taken over from (the engine's `schedules::Ended`).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum BotEnded {
    /// It had gone on as long as the bot lets one before the next takes over from its notes.
    Stale,
    /// It was started afresh (`api::BOT_FRESH`, or at its Mac).
    Fresh,
    /// It was marked done, or archived.
    Done,
    /// It left the board; and a reason a later Mac gives that this build doesn't know, so a card
    /// still reads.
    #[default]
    #[serde(other)]
    Gone,
}

/// `api::BOT_CONVERSATION`'s params (`api::params::BotPage`): the bot, by its id (`BotCard::id`;
/// its slug or name reads too), and its last `limit` entries, or with `before` those before that
/// entry (`BotConversation::start` of the page after). A `limit` of 0 is the windows' page
/// (`PAGE`); more than 1,000 is 1,000. A bot is named by `bot`, never `key`, which names a
/// session wherever a device reads it.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct BotPage {
    pub bot: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before: Option<u32>,
    pub limit: u32,
}

/// `api::BOT_SEND`'s params (`api::params::BotSend`): the bot, by its id, and what you write to it.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct BotSend {
    pub bot: String,
    pub text: String,
}

/// `api::BOT_ANSWER`'s params (`api::params::BotAnswer`): the bot, by its id; its ask, by `ask_id`
/// (or `at` for legacy asks / older callers); and your structured `answers` or single-question `text`.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct BotAnswer {
    pub bot: String,
    pub at: i64,
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ask_id: Option<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub answers: BTreeMap<String, Vec<String>>,
}

/// `api::BOT_PAUSE`'s params (`api::params::BotPause`): the bot, by its id, and whether its
/// schedules are to be skipped (true) or wake it again (false).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct BotPause {
    pub bot: String,
    pub paused: bool,
}

/// `api::BOT_FRESH`'s params (`api::params::BotFresh`): the bot, by its id.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct BotFresh {
    pub bot: String,
}

/// `api::BOT_DISMISS`'s params (`api::params::BotDismiss`): the bot, by its id; its open ask, by
/// `ask_id` (`BotAsk::id`), or by `at` for one from before asks had ids, as `BotAnswer` names it;
/// and why, if you say (`reason`), which its conversation shows under the ask and the bot is told.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct BotDismiss {
    pub bot: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ask_id: Option<String>,
    pub at: i64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub reason: String,
}

/// `api::BOT_ASK_ARCHIVE`'s params (`api::params::BotAskArchive`): the bot, by its id; its open ask, by
/// `ask_id` (`BotAsk::id`); and the sessions to archive of those it offers, by their keys there.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct BotAskArchive {
    pub bot: String,
    pub ask_id: String,
    pub keys: Vec<String>,
}

/// `api::BOT_ASK_MERGE`'s params (`api::params::BotAskMerge`): the bot, by its id; its open ask, by
/// `ask_id` (`BotAsk::id`); and the head commit it was shown at (`AskMerge::head`), whole.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct BotAskMerge {
    pub bot: String,
    pub ask_id: String,
    pub head: String,
}

/// What pausing a bot, resuming it, starting it afresh, dismissing its ask, or archiving or merging what
/// an ask offers came to (`api::BOT_PAUSE`, `api::BOT_FRESH`, `api::BOT_DISMISS`, `api::BOT_ASK_ARCHIVE`,
/// `api::BOT_ASK_MERGE`). The card shows the rest once the feed
/// brings it (`BotCard::paused`, `starting`, `session`, `asks`).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct BotChanged {
    /// One sentence to show, as its Mac's windows say it.
    pub message: String,
}

/// What writing to a bot came to (`api::BOT_SEND`, `api::BOT_ANSWER`).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct BotSent {
    /// One sentence to show: where what you wrote went.
    pub message: String,
    /// What it put in the bot's conversation, as a page of it reads it from then on: what you
    /// wrote, as yours.
    pub entry: BotEntry,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_card_says_only_what_it_has_and_reads_what_any_build_sends() {
        let empty = BotCard { id: "b-1".into(), slug: "security".into(), name: "Security".into(), ..BotCard::default() };
        assert_eq!(serde_json::to_value(&empty).unwrap(), json!({ "id": "b-1", "slug": "security", "name": "Security" }));
        let full = BotCard {
            takes: Some("Small UI tweaks and follow-ups".into()),
            emoji: Some("🛡️".into()),
            face: Some(Emblem { emoji: Some("🛡️".into()), picture: Some("3f2a.png".into()), name: "Security".into() }),
            status: Some(BotStatusLine { line: "2 PRs wait on you".into(), at: 5, session: "claude:atlas:s1".into() }),
            ask: Some(BotAsk { at: 7, question: "Rotate the key now?".into(), choices: vec!["Now".into(), "Tomorrow".into()], session: "claude:atlas:s1".into(), ..BotAsk::default() }),
            paused: true,
            starting: true,
            waiting: 2,
            next_at: Some(9),
            session: Some("claude:atlas:s1".into()),
            kept: Some("claude:atlas:s1".into()),
            n: 3,
            since: Some(6),
            past: vec![BotPast { key: "claude:atlas:s0".into(), n: 2, from: 3, to: 6, ended: BotEnded::Fresh }],
            schedules: 2,
            problem: Some("atlas isn't one of the accounts.".into()),
            said: Some(8),
            project: Some("Northwind".into()),
            ..empty.clone()
        };
        let v = serde_json::to_value(&full).unwrap();
        assert_eq!(v["nextAt"], 9);
        assert_eq!((&v["since"], &v["schedules"]), (&json!(6), &json!(2)));
        assert_eq!(v["past"], json!([{ "key": "claude:atlas:s0", "n": 2, "from": 3, "to": 6, "ended": "fresh" }]));
        assert_eq!(v["ask"], json!({ "at": 7, "question": "Rotate the key now?", "choices": ["Now", "Tomorrow"], "session": "claude:atlas:s1" }));
        // A question kept from before it said who asked reads as asked by none.
        assert_eq!(serde_json::from_value::<BotAsk>(json!({ "at": 7, "question": "Merge it?", "choices": [] })).unwrap().session, "");
        assert_eq!(v["face"]["picture"], "3f2a.png");
        assert_eq!(v["takes"], "Small UI tweaks and follow-ups");
        assert_eq!(serde_json::from_value::<BotCard>(v).unwrap(), full);
        // A build from before a field leaves it out, and one after sends fields this one doesn't know.
        let older: BotCard = serde_json::from_value(json!({ "id": "b-1", "name": "Security" })).unwrap();
        assert_eq!(older, BotCard { id: "b-1".into(), name: "Security".into(), ..BotCard::default() });
        let newer: BotCard = serde_json::from_value(json!({ "id": "b-1", "slug": "security", "name": "Security", "mood": "calm" })).unwrap();
        assert_eq!(newer, empty);
    }

    #[test]
    fn a_bots_earlier_sessions_say_why_each_ended_in_the_engines_words() {
        for (word, ended) in [("stale", BotEnded::Stale), ("fresh", BotEnded::Fresh), ("done", BotEnded::Done), ("gone", BotEnded::Gone)] {
            assert_eq!(serde_json::to_value(ended).unwrap(), json!(word));
            assert_eq!(serde_json::from_value::<BotEnded>(json!(word)).unwrap(), ended);
        }
        // A reason a later Mac gives reads as gone, so the card and the list it's in still read.
        let later: BotCard = serde_json::from_value(json!({ "id": "b-1", "past": [{ "key": "k", "n": 1, "from": 1, "to": 2, "ended": "retired" }] })).unwrap();
        assert_eq!(later.past[0].ended, BotEnded::Gone);
        // One with nothing said reads as empty, and a card from before these fields reads as none.
        assert_eq!(serde_json::from_value::<BotPast>(json!({})).unwrap(), BotPast::default());
        let older: BotCard = serde_json::from_value(json!({ "id": "b-1", "name": "Security", "n": 2 })).unwrap();
        assert_eq!((older.since, older.past.len(), older.schedules), (None, 0, 0));
    }

    #[test]
    fn pausing_a_bot_or_starting_it_afresh_names_it_and_says_what_came_of_it() {
        assert_eq!(serde_json::to_value(BotPause { bot: "b-1".into(), paused: true }).unwrap(), json!({ "bot": "b-1", "paused": true }));
        assert_eq!(serde_json::to_value(BotPause { bot: "b-1".into(), paused: false }).unwrap(), json!({ "bot": "b-1", "paused": false }));
        assert_eq!(serde_json::from_value::<BotPause>(json!({ "bot": "security" })).unwrap(), BotPause { bot: "security".into(), paused: false });
        assert_eq!(serde_json::to_value(BotFresh { bot: "b-1".into() }).unwrap(), json!({ "bot": "b-1" }));
        let changed = BotChanged { message: "Security's schedules wake it again.".into() };
        let v = serde_json::to_value(&changed).unwrap();
        assert_eq!(v, json!({ "message": "Security's schedules wake it again." }));
        assert_eq!(serde_json::from_value::<BotChanged>(v).unwrap(), changed);
    }

    #[test]
    fn dismissing_a_bots_ask_names_it_by_its_id_or_when_it_was_asked() {
        let by_id = BotDismiss { bot: "b-1".into(), ask_id: Some("ask-7".into()), at: 7, reason: "Done by hand".into() };
        let v = serde_json::to_value(&by_id).unwrap();
        assert_eq!(v, json!({ "bot": "b-1", "ask_id": "ask-7", "at": 7, "reason": "Done by hand" }));
        assert_eq!(serde_json::from_value::<BotDismiss>(v).unwrap(), by_id);
        // One from before asks had ids goes by `at`, and no reason is left out.
        let legacy = BotDismiss { bot: "b-1".into(), at: 7, ..BotDismiss::default() };
        assert_eq!(serde_json::to_value(&legacy).unwrap(), json!({ "bot": "b-1", "at": 7 }));
        assert_eq!(serde_json::from_value::<BotDismiss>(json!({ "bot": "b-1", "at": 7 })).unwrap(), legacy);
    }

    #[test]
    fn a_conversation_page_reads_back_what_it_wrote_and_leaves_out_whats_empty() {
        let page = BotConversation {
            entries: vec![
                BotEntry { kind: BotEntryKind::You, at: 1, text: "Look at the deploy".into(), ..BotEntry::default() },
                BotEntry { kind: BotEntryKind::Reply, at: 3, text: "It's green.".into(), session: "claude:atlas:s1".into(), n: 2, from: Some(2), to: Some(3), heard: Some(1), ..BotEntry::default() },
                BotEntry { kind: BotEntryKind::Turn, at: 5, session: "claude:atlas:s1".into(), n: 2, cause: "Weekday sweep".into(), failed: true, posts: 1, ..BotEntry::default() },
                BotEntry { kind: BotEntryKind::Post, at: 6, text: "PR #7 waits on you.".into(), about: vec!["acme/web#7".into()], ..BotEntry::default() },
                BotEntry { kind: BotEntryKind::TookOver, at: 7, text: "Session 3 took over".into(), n: 3, ..BotEntry::default() },
                BotEntry { kind: BotEntryKind::Ask, at: 8, text: "Merge it?".into(), choices: vec!["Yes".into(), "Not yet".into()], ..BotEntry::default() },
            ],
            start: 40,
        };
        let v = serde_json::to_value(&page).unwrap();
        assert_eq!(v["entries"][0], json!({ "kind": "you", "at": 1, "text": "Look at the deploy" }));
        assert_eq!(v["entries"][4]["kind"], "took-over");
        assert_eq!(v["start"], 40);
        assert_eq!(serde_json::from_value::<BotConversation>(v).unwrap(), page);
        assert_eq!(page.entries.iter().map(BotEntry::speaks).collect::<Vec<_>>(), [false, true, true, true, false, true]);
        // An entry of a kind this build doesn't know doesn't read (so a new kind needs a word of its
        // own in `KNOWS`), and a page with nothing in it reads as empty.
        assert!(serde_json::from_value::<BotEntry>(json!({ "kind": "hologram", "at": 1 })).is_err());
        assert_eq!(serde_json::from_value::<BotConversation>(json!({})).unwrap(), BotConversation::default());
    }

    #[test]
    fn an_ask_that_merges_says_which_pr_and_reads_as_a_plain_choice_to_an_older_build() {
        let merge = AskMerge { option: "Merge now".into(), repo: "northwind/web".into(), number: 12, title: "Add teams".into(), head: "1a2b3c4d5e".into(), method: Some(pr::Method::Squash), ..AskMerge::default() };
        let options = ["Merge now", "Wait"].map(|l| api::Choice { label: l.into(), description: None, recommended: false, preview: None }).to_vec();
        let entry = BotEntry {
            kind: BotEntryKind::Ask,
            at: 8,
            id: "ask-1".into(),
            questions: vec![api::Question { question: "Merge #12?".into(), header: None, options, multi_select: false, form: None }],
            merge: Some(merge.clone()),
            ..BotEntry::default()
        };
        let v = serde_json::to_value(&entry).unwrap();
        assert_eq!(v["merge"], json!({ "option": "Merge now", "repo": "northwind/web", "number": 12, "title": "Add teams", "head": "1a2b3c4d5e", "method": "squash" }));
        assert_eq!(serde_json::from_value::<BotEntry>(v.clone()).unwrap(), entry);
        let ask = BotAsk::from_entry(&entry).unwrap();
        assert_eq!((ask.merge.as_ref(), merge.key().as_str()), (Some(&merge), "northwind/web#12"));
        // A build from before it reads the merge's choice as one more choice, by its label, and
        // the rest of the entry as it was.
        assert_eq!(ask.choices, ["Merge now", "Wait"]);
        let mut older = v;
        older.as_object_mut().unwrap().remove("merge");
        assert_eq!(serde_json::from_value::<BotEntry>(older).unwrap(), BotEntry { merge: None, ..entry });
        // One through a queue names no method, and says so.
        let queued = AskMerge { method: None, queue: true, no_review: true, ..merge };
        let v = serde_json::to_value(&queued).unwrap();
        assert_eq!((v.get("method"), &v["queue"], &v["noReview"]), (None, &json!(true), &json!(true)));
        assert_eq!(serde_json::from_value::<AskMerge>(v).unwrap(), queued);
    }

    #[test]
    fn an_ask_that_archives_says_which_sessions_and_reads_as_a_plain_choice_to_an_older_build() {
        let archive = AskArchive {
            option: "Archive ready sessions".into(),
            sessions: vec![
                AskArchiveSession { key: "claude:claude:s1".into(), title: "Disk cleanup".into(), reason: "Build folder moved".into(), at: 100, worktree: true },
                AskArchiveSession { key: "codex:codex:s2".into(), title: "Smoke test".into(), reason: String::new(), at: 200, worktree: false },
            ],
        };
        let options = ["Archive ready sessions", "Keep open"].map(|l| api::Choice { label: l.into(), description: None, recommended: false, preview: None }).to_vec();
        let entry = BotEntry {
            kind: BotEntryKind::Ask,
            at: 9,
            id: "ask-a".into(),
            questions: vec![api::Question { question: "Archive these idle sessions?".into(), header: None, options, multi_select: false, form: None }],
            archive: Some(archive.clone()),
            ..BotEntry::default()
        };
        let v = serde_json::to_value(&entry).unwrap();
        assert_eq!(
            v["archive"],
            json!({
                "option": "Archive ready sessions",
                "sessions": [
                    { "key": "claude:claude:s1", "title": "Disk cleanup", "reason": "Build folder moved", "at": 100, "worktree": true },
                    { "key": "codex:codex:s2", "title": "Smoke test", "at": 200 },
                ]
            })
        );
        assert_eq!(serde_json::from_value::<BotEntry>(v.clone()).unwrap(), entry);
        let ask = BotAsk::from_entry(&entry).unwrap();
        assert_eq!(ask.archive.as_ref(), Some(&archive));
        assert_eq!(ask.choices, ["Archive ready sessions", "Keep open"]);
        let mut older = v;
        older.as_object_mut().unwrap().remove("archive");
        assert_eq!(serde_json::from_value::<BotEntry>(older).unwrap(), BotEntry { archive: None, ..entry });
    }

    #[test]
    fn what_writing_to_a_bot_came_to_carries_its_entry() {
        let sent = BotSent { message: "Sent to Security.".into(), entry: BotEntry { kind: BotEntryKind::You, at: 4, text: "Go on".into(), ..BotEntry::default() } };
        let v = serde_json::to_value(&sent).unwrap();
        assert_eq!(v, json!({ "message": "Sent to Security.", "entry": { "kind": "you", "at": 4, "text": "Go on" } }));
        assert_eq!(serde_json::from_value::<BotSent>(v).unwrap(), sent);
    }
}
