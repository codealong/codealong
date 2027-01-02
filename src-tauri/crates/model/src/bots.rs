//! A bot as the board and bots.json have it, and its session's own tools as the session's harness
//! is handed them (`BotTools`): the engine's bots/ keeps them and runs their sessions.

use codealong_peer_types::api::Place;
pub use codealong_peer_types::bots::{Heard, PrBot};
use codealong_peer_types::bots::{BotAsk, BotStatusLine, BotWrote};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::core::Session;
use crate::schedules::{PastSession, Queued, RunRecord};

/// How long a new bot's session goes on before the next message starts another: for good, its
/// harness compacting its conversation as it fills, until its context outgrows `CONTEXT_CAP`. A
/// bot is set to start afresh after a while only when asked.
pub const FRESH_AFTER: &str = "";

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
    /// What work should be sent to this bot from the quick panel, in a sentence or two: read by
    /// the decision model as routing text (shared across linked machines like its name, blanked
    /// when a boundary keeps the bot out).
    #[serde(skip_serializing_if = "String::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub takes: String,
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
    /// How much you hear of its own turns. A turn that says nothing to you is no news whatever this
    /// says (voice.rs).
    #[serde(skip_serializing_if = "Heard::is_normal")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub heard: Heard,
    /// Only you wake it: the schedules that would are skipped, and what anyone else sends it (its
    /// helpers' reports, another session's message, Codealong's news) waits until it's resumed
    /// (`holds_others`).
    pub paused: bool,
    /// The archive blocks every wake independently of the saved pause setting.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub archived_at: Option<i64>,
    /// What its sessions may do past what every agent may.
    pub may: May,
    /// Its sessions start and go on asking before they change anything, whatever its account's
    /// settings start one in: where its harness can't be told to, it doesn't start
    /// (`Starting::asks_first`). Off for a new bot, which goes by its account.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub asks_first: bool,
    /// Its project's team may ask it: anyone on the team can @mention it in a channel, or in a
    /// direct message with you, and it answers in that thread (sharing/network/botasks.rs). Off for
    /// a new bot, since what a teammate writes then steers what it
    /// does on this machine.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub team: bool,
    /// What agents on its project's team ask you about a PR goes to it first, whichever project of
    /// yours the PR is in, and it drafts the reply, which only you post (sharing/network/drafts.rs).
    /// Off for a new bot, since the words of a teammate's agent then start its turns, on your
    /// accounts.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub drafts_replies: bool,
    /// The bot your team shares that this is your copy of (engine sharing/teambots.rs): its name,
    /// emoji and `prompt` are then the team's, as you last accepted them. Set only by sharing it
    /// or adding a copy, never by a save.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shared: Option<CopyOf>,
    /// What you add to a shared bot's instructions, for your copy alone.
    #[serde(skip_serializing_if = "String::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub own: String,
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
            takes: String::new(),
            folder: String::new(),
            account: String::new(),
            model: None,
            effort: None,
            place: None,
            fresh_after: FRESH_AFTER.to_string(),
            helper_device: String::new(),
            heard: Heard::default(),
            paused: false,
            archived_at: None,
            may: May { send: true, start: true, wake: false },
            asks_first: false,
            team: false,
            drafts_replies: false,
            shared: None,
            own: String::new(),
            created_at: 0,
            updated_at: 0,
            created_by: None,
        }
    }
}

/// Which shared bot a copy is of: the team's room and its id there, and the version of its
/// definition the copy goes by.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "BotCopyOf"))]
#[cfg_attr(feature = "ts-bindings", ts(optional_fields = nullable))]
#[serde(default, rename_all = "camelCase")]
pub struct CopyOf {
    pub room: String,
    pub id: String,
    pub version: String,
    /// A later version you looked at and chose not to take, which isn't put to you again.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub passed: Option<String>,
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
    pub face: Option<crate::core::Emblem>,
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
    pub queued: Option<Queued>,
    /// The schedules that wake it, by their ids.
    pub triggers: Vec<String>,
    /// The dashboards it keeps, which it's asked to write again as they go out of date
    /// (dashboards/keepers.rs): the engine's, from the dashboards folder (publish.rs).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub dashboards: Vec<crate::dashboards::Kept>,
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
    pub status: Option<BotStatusLine>,
    /// When its conversation was last added to (voice.rs), which a window showing it reads again
    /// on: the server watches it (engine/watch.rs), whoever writes it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub said: Option<i64>,
    /// How often you write to it (voice.rs `wrote`): the engine's, as it last read its conversation
    /// (publish.rs). None before you have.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub wrote: Option<BotWrote>,
    /// Its questions to you still open, oldest first (voice.rs `open_asks`): the engine's, as it
    /// last read its conversation (publish.rs).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub asks: Vec<BotAsk>,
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

impl Bot {
    /// What's sent to it by anyone but you waits: until it's resumed, or restored where it's
    /// archived, which turns down what you send too.
    pub fn holds_others(&self) -> bool {
        self.paused || self.archived_at.is_some()
    }

    /// Its messages go as yours would (`May::wake`, with `May::send`): send.rs resumes a stopped
    /// session for one, and claims the permission class of the session it's for.
    pub fn wakes(&self) -> bool {
        self.may.send && self.may.wake
    }
}

/// A bot's session's tools: the bot's, by its id, and the session's number among the bot's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BotTools {
    pub bot: String,
    pub n: u32,
    /// The session asks before it changes anything (`Bot::asks_first`).
    pub asks_first: bool,
}

impl BotTools {
    /// The server's name, which its tools go by (`mcp__codealong-bot__say` in Claude Code).
    pub const SERVER: &'static str = "codealong-bot";
    /// Its tools.
    pub const TOOLS: [&'static str; 11] = ["say", "ask", "asks", "dismiss_ask", "status", "hand_over", "hand_back", "hand_overs", "reply", "draft_reply", "remember"];

    /// The tools of a bot's session now (`Session::bot`), as it resumes; none for any other.
    pub fn of(s: &Session) -> Option<BotTools> {
        s.bot.as_ref().filter(|b| b.current).map(|b| BotTools { bot: b.id.clone(), n: b.n.max(1), asks_first: b.asks_first })
    }

    /// The command that runs the server: this binary, as its path reads once links are followed,
    /// which a relaunched Codealong keeps.
    pub fn command(&self) -> (String, Vec<String>) {
        let exe = codealong_sys::procs::this_binary().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|| "codealong".into());
        (exe, vec!["bot".into(), "mcp".into(), self.bot.clone(), "--n".into(), self.n.to_string()])
    }

    /// The server as MCP's clients name one run over stdio (an ACP agent's `mcpServers` entry).
    pub fn stdio_server(&self) -> Value {
        let (command, args) = self.command();
        json!({ "name": Self::SERVER, "command": command, "args": args, "env": [] })
    }
}

/// What a bot is named by where a session could be: `bot:security`.
pub const PREFIX: &str = "bot:";

/// The stand-in key a bot with no live session is listed under (`bots.ts` `standIn`).
pub fn stand_in_key(id: &str) -> String {
    format!("{PREFIX}{id}")
}

/// The bot id a stand-in key names, when it starts with `bot:`.
pub fn id_of_stand_in(key: &str) -> Option<&str> {
    key.strip_prefix(PREFIX)
}

/// The folder the bots' own folders are in.
pub fn folders_in(support: &std::path::Path) -> std::path::PathBuf {
    support.join("bots")
}
