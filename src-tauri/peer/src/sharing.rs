//! A project's public view. Never embed a Lane, Session, or transcript Item here. Their local
//! ids include paths and accounts, and their text can include prompts even in a one-line summary.
//! A resource id belongs to one publisher and one project. It conveys no permission by itself.

pub mod replica;
use serde::{Deserialize, Serialize};
use crate::api::{FileAt, FileEntry, FilePart, FolderList, FolderTree, SentFiles, SessionFiles};
use crate::model::{Emblem, PrState, Status};

#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct ProjectFeed {
    pub worktrees: Vec<SharedWorktree>,
    pub todos: Vec<SharedTask>,
    /// The PRs its sessions worked on, as the publisher's own board links them, whatever their
    /// worktrees are on by now. None from a build that doesn't say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub prs: Option<Vec<SharedWork>>,
}

/// A PR in a repo the publisher shares, and those of its shared sessions that worked on it, by their
/// ids in its feed, the one its work goes on in first.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct SharedWork {
    pub repo: String,
    pub number: u64,
    pub sessions: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct SharedWorktree {
    pub id: String,
    pub repo: String,
    pub branch: Option<String>,
    pub pr: Option<SharedPull>,
    pub sessions: Vec<SharedSession>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct SharedPull {
    pub number: u64,
    pub state: PrState,
    pub passed: u32,
    pub failed: u32,
    pub pending: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct SharedSession {
    pub id: String,
    pub title: Option<String>,
    pub status: Status,
    pub at: i64,
    // Both ids belong to the same publisher. Never a local session key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub parent: Option<String>,
    pub conversation: bool,
    /// What it shows beside its title, as its owner's own machines show it. Its picture is asked of
    /// the publisher by the session (`ProjectRequest::Picture`), never by this name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub emblem: Option<Emblem>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct SharedTask {
    pub id: String,
    pub title: String,
    pub done: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct SharedTurn {
    pub id: String,
    pub agent: bool,
    pub text: String,
    pub at: i64,
    /// Its place in the record its publisher reads (an item's `cursor` and `n`), which the pictures
    /// it shows are asked for by (`ProjectRequest::Files`). Only while files are shared too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub place: Option<(u64, u32)>,
}

/// Files an agent handed over in a shared conversation, between its turns. They're named, never by
/// where they are on their computer: a name is all one is asked for by, with its place.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct SharedFiles {
    pub at: i64,
    pub place: (u64, u32),
    pub sent: SentFiles,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct SharedPage {
    pub turns: Vec<SharedTurn>,
    pub before: Option<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub files: Vec<SharedFiles>,
}

/// What's asked about the files of a shared conversation: the ones its agent handed over, and the
/// pictures its turns show, as another of its owner's machines asks (`api::SESSION_FILES` and the
/// rest) but for less. `FileAt::path` is a file's name in `SharedFiles`, or a picture's path as its
/// turn writes it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum FilesAsk {
    /// Every file handed over.
    All,
    Look(Vec<FileAt>),
    Folder(FileAt),
    Tree(FileAt),
    Part { at: FileAt, from: u64 },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum FilesAnswer {
    All(SessionFiles),
    Look(Vec<Option<FileEntry>>),
    Folder(FolderList),
    Tree(FolderTree),
    Part(FilePart),
    /// Why one can't be had, for whoever asked to read.
    No(String),
}

impl ProjectFeed {
    pub fn session(&self, id: &str) -> Option<&SharedSession> {
        self.worktrees.iter().flat_map(|w| &w.sessions).find(|s| s.id == id)
    }
}

/// Each project computer is admitted independently. Its verified iroh key identifies
/// the endpoint. An identity link affects presentation only. Names are labels.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct ProjectMember {
    pub id: String,
    pub name: String,
    pub comment: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct TeamPresence {
    pub looking: Option<TeamTopic>,
    pub typing: bool,
    /// The bots on this computer its team may ask (`SharedBot`), said while it's online, as its
    /// person's presence is: one is asked only while it can answer. A computer before 2026-12-21
    /// says none, and drops these from what it passes on.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub bots: Vec<SharedBot>,
    /// The dashboards this computer shares with the team (`SharedDashboard`), said as its bots are;
    /// each teammate's computer then asks this one for those it hasn't as they are now. None until it
    /// knows, and from a computer before 2026-12-23: a copy kept of one is let go only once its
    /// computer says it isn't among these.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub dashboards: Option<Vec<SharedDashboard>>,
    /// What this computer chose to share with the team, said while it's online as its bots are. None
    /// from a build that doesn't say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub shares: Option<ShareChoices>,
}

/// How much of a category (bots or protected-account sessions) this computer shares with a team.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "kebab-case")]
pub enum ShareLevel {
    #[default]
    Off,
    /// Title, repository, branch, PR and status only; conversations never open.
    Titles,
    /// Full sharing, following the room's other choices (conversations, files, helpers, todos).
    All,
}

/// What a computer shares with the team, as its person chose in Sharing: whether, and never of what.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(default, rename_all = "camelCase")]
pub struct ShareChoices {
    /// Worktrees, PRs and sessions, which the rest goes with.
    pub activity: bool,
    pub titles: bool,
    pub conversations: bool,
    pub files: bool,
    pub helpers: bool,
    /// Legacy flag kept populated for older peers: true when bots or protected accounts share at
    /// least titles.
    /// Retire once every team peer reads `bots` and `protected` instead of `titlesOnly`.
    pub titles_only: bool,
    /// How much of its bots' own sessions and work this computer shares.
    pub bots: ShareLevel,
    /// How much of its protected (boundary) accounts' sessions this computer shares.
    pub protected: ShareLevel,
    pub todos: bool,
}

/// A dashboard a computer shares with the team, for teammates to read: by an id that belongs to one
/// publisher and one project, never the dashboard's own, and the digest of what they'd get of it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct SharedDashboard {
    pub id: String,
    pub hash: String,
}

/// A bot its owner lets the team ask: by its name, written `@Name` in a channel or a direct
/// message with its owner, it answers in that thread. Its id belongs to one publisher and one
/// project, as a shared session's does: never the bot's own id.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct SharedBot {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub emoji: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum TeamTopic {
    Channel { name: String },
    Session { owner: String, id: String },
    Pull { repo: String, number: u64 },
    Direct { to: String },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct TeamPost {
    pub topic: TeamTopic,
    pub body: String,
    pub anchor: Option<String>,
    pub reply: Option<String>,
    pub mention: Vec<String>,
    pub link: Option<TeamTopic>,
    pub action: PostAction,
    /// What it carries for a computer that can show more than its words. One from before
    /// 2026-12-29 drops it, and has the words; only a direct message has any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub carries: Option<Box<Carried>>,
}

/// What a direct message carries (`TeamPost::carries`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct Carried {
    /// An agent's questions about the PR it links to, with answers to pick.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub asks: Option<codealong_peer_types::pr::AskCard>,
    /// The answers to the questions of the message it replies to; empty where they were given in
    /// words of the teammate's own on the PR.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub answers: Option<Vec<codealong_peer_types::pr::AskAnswer>>,
}

/// Suggestions and review decisions are addressed to people. No variant executes a command.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum PostAction {
    Discuss,
    Resolve,
    Suggest,
    Handoff,
    Approve,
    Changes,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct TeamMessage {
    pub id: String,
    pub author: String,
    pub at: i64,
    pub post: TeamPost,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct TeamActivity {
    pub member: String,
    pub presence: TeamPresence,
    pub feed: ProjectFeed,
}

/// Sent over a mutual desktop link only. The keys here identify project
/// endpoints. No personal device key or computer name goes to the project.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum ComputerLink {
    Offer {
        project: String, host: String, room: String, owner: String, replicated: bool,
        admitted: Option<(String, String)>,
    },
    Claim {
        project: String, room: String, proof: crate::replication::Stamp,
        link: Option<(replica::Identity, String)>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Computers {
    pub admission: String,
    pub revision: u64,
    pub devices: Vec<crate::replication::Stamp>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum ComputerResult {
    Applied,
    Stale(u64),
    Full,
    Removed,
}

/// Independent from personal devices' Msg and api::REQUESTS. The host sequences public
/// conversations. A private exchange goes directly to its recipient, including when both are
/// guests. Each publisher answers reads of its own session text directly.
#[derive(Debug, Serialize, Deserialize)]
pub enum ProjectRequest {
    Depart { room: String, stream: String, clear: Box<replica::Activity> },
    Enroll { room: String, secret: String, name: String },
    Exchange { room: String, update: Box<replica::Exchange> },
    Join {
        room: String, secret: String, name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        computers: Option<Computers>,
    },
    Sync {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        people: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        claim: Option<Box<replica::PersonClaim>>,
        room: String,
        presence: TeamPresence,
        feed: Option<ProjectFeed>,
        known: String,
        posts: Vec<TeamMessage>,
        after: usize,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        identity: Option<replica::Identity>,
        // Retire once every project client can read the identity directory.
        #[serde(default)]
        accepts_identities: bool,
    },
    Read { room: String, session: String, before: Option<u64> },
    /// A dashboard its own computer says it shares, by its id in `TeamPresence::dashboards`.
    Dashboard { room: String, id: String },
    /// The picture a session's emblem shows (`SharedSession::emblem`). Only a publisher whose feed
    /// names one is asked, so one from before 2026-12-23, which can't read this, never is.
    Picture { room: String, session: String },
    /// Something about a shared conversation's files. Asked of any publisher, with no word from it
    /// first that it knows this, on purpose: one that doesn't share them refuses, one from before
    /// 2026-12-23 can't read it and drops this one connection, and either way there are none to show.
    Files { room: String, session: String, ask: FilesAsk },
    Deliver { room: String, messages: Vec<TeamMessage> },
    Leave { room: String },
}

#[derive(Debug, Serialize, Deserialize)]
pub enum ProjectReply {
    Computers(ComputerResult),
    Approved(Box<replica::Policy>),
    Exchange(Box<replica::Exchange>),
    Waiting,
    Expired,
    Denied,
    Retry,
    Synced {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        people: Option<Box<replica::People>>,
        members: Vec<ProjectMember>,
        channels: Vec<String>,
        active: Option<Vec<TeamActivity>>,
        version: String,
        messages: Vec<TeamMessage>,
        rejected: Vec<String>,
        need_feed: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        identities: Option<replica::Directory>,
    },
    Page(SharedPage),
    /// The dashboard as its digest was said: the engine's to read (network/dashboards.rs).
    Dashboard(String),
    Picture(crate::api::Image),
    Files(Box<FilesAnswer>),
    Delivered,
}
