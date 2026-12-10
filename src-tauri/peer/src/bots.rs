//! A Mac's bots as devices share them: each bot as another device lists it (`BotCard`, in the
//! feed as `FeedMsg::bots` for a device that says `proto::BOTS`), and its conversation, as a page
//! of it reads (`BotConversation`, `api::BOT_CONVERSATION`). The engine keeps the conversation
//! (its bots/voice.rs, `conversation.jsonl` in the bot's folder) in these same shapes, which its
//! windows read too, so a device reads what a window does.

use serde::{Deserialize, Serialize};

use crate::model::Emblem;

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// How many entries a page of a bot's conversation has when it's asked for none
/// (`params::BotPage::limit` 0): the windows' own page (botConversation.ts `BOT_PAGE`).
pub const PAGE: u32 = 120;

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
    /// A question it asked you by itself (`codealong bot ask`), with the choices it offers: open,
    /// keeping it in Needs you, until you write to it again (the engine's voice.rs `open_ask`).
    Ask,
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
    /// The choices an ask offers, besides what you'd write yourself.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub choices: Vec<String>,
}

impl BotEntry {
    /// Whether it's news to you: a reply with something in it, a turn that posted or failed, or a
    /// post.
    pub fn speaks(&self) -> bool {
        match self.kind {
            BotEntryKind::Reply => !self.text.trim().is_empty() || self.failed || self.posts > 0,
            BotEntryKind::Turn => self.failed || self.posts > 0,
            BotEntryKind::Post | BotEntryKind::Ask => true,
            BotEntryKind::You | BotEntryKind::TookOver => false,
        }
    }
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

/// A bot's question to you still open: its last ask, with nothing you wrote after it.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(default, rename_all = "camelCase")]
pub struct BotAsk {
    /// When it asked, which an answer names it by (the engine's `bots::Op::Answer`, another
    /// device's `params::BotAnswer::at`).
    pub at: i64,
    pub question: String,
    pub choices: Vec<String>,
    /// The session that asked, by its key on the bot's Mac: what a boundary group keeps from a
    /// reader outside it goes by it, after another session has taken over too.
    #[serde(skip_serializing_if = "String::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub session: String,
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
    /// Its question to you still open, which `api::BOT_ANSWER` answers with one of its choices or
    /// words of your own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ask: Option<BotAsk>,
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
    /// Why it can't start a session as it is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    /// When its conversation was last added to: a device showing it reads it again once this
    /// moves on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub said: Option<i64>,
    /// The project of the worktree it starts in, which lists it there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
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

/// `api::BOT_ANSWER`'s params (`api::params::BotAnswer`): the bot, by its id; its question, by
/// when it asked (`BotAsk::at`); and your answer, one of its choices or words of your own.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct BotAnswer {
    pub bot: String,
    pub at: i64,
    pub text: String,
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
            emoji: Some("🛡️".into()),
            face: Some(Emblem { emoji: Some("🛡️".into()), picture: Some("3f2a.png".into()), name: "Security".into() }),
            status: Some(BotStatusLine { line: "2 PRs wait on you".into(), at: 5, session: "claude:atlas:s1".into() }),
            ask: Some(BotAsk { at: 7, question: "Rotate the key now?".into(), choices: vec!["Now".into(), "Tomorrow".into()], session: "claude:atlas:s1".into() }),
            paused: true,
            starting: true,
            waiting: 2,
            next_at: Some(9),
            session: Some("claude:atlas:s1".into()),
            kept: Some("claude:atlas:s1".into()),
            n: 3,
            problem: Some("atlas isn't one of the accounts.".into()),
            said: Some(8),
            project: Some("Northwind".into()),
            ..empty.clone()
        };
        let v = serde_json::to_value(&full).unwrap();
        assert_eq!(v["nextAt"], 9);
        assert_eq!(v["ask"], json!({ "at": 7, "question": "Rotate the key now?", "choices": ["Now", "Tomorrow"], "session": "claude:atlas:s1" }));
        // A question kept from before it said who asked reads as asked by none.
        assert_eq!(serde_json::from_value::<BotAsk>(json!({ "at": 7, "question": "Merge it?", "choices": [] })).unwrap().session, "");
        assert_eq!(v["face"]["picture"], "3f2a.png");
        assert_eq!(serde_json::from_value::<BotCard>(v).unwrap(), full);
        // A build from before a field leaves it out, and one after sends fields this one doesn't know.
        let older: BotCard = serde_json::from_value(json!({ "id": "b-1", "name": "Security" })).unwrap();
        assert_eq!(older, BotCard { id: "b-1".into(), name: "Security".into(), ..BotCard::default() });
        let newer: BotCard = serde_json::from_value(json!({ "id": "b-1", "slug": "security", "name": "Security", "mood": "calm" })).unwrap();
        assert_eq!(newer, empty);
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
    fn what_writing_to_a_bot_came_to_carries_its_entry() {
        let sent = BotSent { message: "Sent to Security.".into(), entry: BotEntry { kind: BotEntryKind::You, at: 4, text: "Go on".into(), ..BotEntry::default() } };
        let v = serde_json::to_value(&sent).unwrap();
        assert_eq!(v, json!({ "message": "Sent to Security.", "entry": { "kind": "you", "at": 4, "text": "Go on" } }));
        assert_eq!(serde_json::from_value::<BotSent>(v).unwrap(), sent);
    }
}
