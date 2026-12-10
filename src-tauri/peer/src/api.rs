//! What a device asks another for, and what comes back, as types both sides share: the engine
//! answers with them (its actions.rs) and a device that only watches reads them
//! (client.rs). A conversation page is built by the engine's adapters as its `transcript::Page`,
//! with borrowed strings; `Page` here reads one back, and the engine's tests check the two agree.

use serde::{Deserialize, Serialize};

use crate::model::Harness;

/// The requests, by name.
pub const SESSION_PAGE: &str = "session-page";
pub const SESSION_NEWER: &str = "session-newer";
pub const SESSION_PENDING: &str = "session-pending";
pub const SESSION_ANSWER: &str = "session-answer";
pub const SESSION_SEND: &str = "session-send";
pub const SESSION_ARCHIVE: &str = "session-archive";
pub const MARK_SEEN: &str = "mark-seen";
/// Marks sessions unread (`keys`): each is Your turn again, there and everywhere, until it's seen
/// or prompted. Macs before 2026-10-08 refuse it as a request they don't know.
pub const MARK_UNREAD: &str = "mark-unread";
/// Snoozes sessions (`keys`) until `until`, or wakes them with none: each leaves Needs you and
/// Your turn, there and everywhere, until then. Macs before 2026-10-09 refuse it as a request they
/// don't know.
pub const SESSION_SNOOZE: &str = "session-snooze";
/// Sets sessions that need you (`keys`) aside until their side conversations answer: each is out
/// of Needs you, there and everywhere, until its side conversation is done, then needs you again
/// as it did. Macs before 2026-11-10 refuse it as a request they don't know.
pub const SESSION_ASIDE: &str = "session-aside";
/// Quiets sessions (`keys`), or makes them heard again with `quiet` false: a quiet one's turns
/// don't wait on you, there and everywhere, and it waits on you only when it needs you. Macs
/// before 2026-10-09 refuse it as a request they don't know.
pub const SESSION_QUIET: &str = "session-quiet";
/// Puts labels on sessions (`keys`) and takes others off, there and everywhere: `add` by name (a
/// name the device's labels don't have is made one) or id, `remove` by id or name. The labels are
/// the ones todos wear on that device. Macs before 2026-11-09 refuse it as a request they don't
/// know.
pub const SESSION_LABEL: &str = "session-label";
/// Moves sessions (`keys`) to the top of what waits on you, or back to their places with `raised`
/// false: every queue goes to them first, there and everywhere, until you take them up. Macs
/// before 2026-10-29 refuse it as a request they don't know.
pub const SESSION_RAISE: &str = "session-raise";
/// Makes helpers (`keys`, `Session::helper`) sessions of your own: listed, waiting on you and
/// counted as any of yours, there and everywhere, for good. Macs before 2026-10-10 refuse it as a
/// request they don't know.
pub const SESSION_OWN: &str = "session-own";
/// Pins sessions (`keys`) at the top of the pinned ones, or unpins them with `pinned` false, as
/// the Sessions view's Pin does there. Macs before 2026-10-13 refuse it as a request they don't
/// know.
pub const SESSION_PIN: &str = "session-pin";
pub const SEARCH: &str = "search";
/// On-demand cursor-paginated query over archived sessions kept off live peer feeds for peers
/// that advertise `proto::ARCHIVED`. Macs before `proto::ARCHIVED` still include archived rows
/// inline in `FeedMsg::lanes` and refuse this request as unknown.
pub const ARCHIVED_SESSIONS: &str = "archived-sessions";
pub const START_OPTIONS: &str = "start-options";
pub const START: &str = "start";
/// Where `codealong start` run on the device would start a session, and on what
/// (`params::StartPick`), answering the `StartSpec` to send it as `start`: the command on another
/// device asks it first (`codealong start --device`), so the device picks by its own folders,
/// settings and usage. Macs before 2026-10-20 refuse it as a request they don't know.
pub const START_PICK: &str = "start-pick";
/// The reply a session Codealong runs (over ACP) is writing, as it stands.
pub const SESSION_STREAM: &str = "session-stream";
/// The sessions whose replies to send this connection as they're written (`Msg::Stream`), in
/// place of the ones before; `keys` empty stops them.
pub const SESSION_WATCH: &str = "session-watch";
/// Stops the turn a session is taking (one whose feed says `stoppable`), answering what happened
/// in a sentence. Macs before 2026-09-29 stop only sessions Codealong runs, and answer null.
pub const SESSION_CANCEL: &str = "session-cancel";
/// Sends a message its harness holds until the session's turn ends (`id`, one of
/// `Session::queued`) into the turn it's taking now, and takes it out of what's held, as Steer
/// beside a queued message in the Codex app does; answering what happened in a sentence. Macs
/// before 2026-10-20 refuse it as a request they don't know.
pub const SESSION_STEER: &str = "session-steer";
/// Takes a message its harness holds until the session's turn ends (`id`, one of
/// `Session::queued`) out of what's held, so it never goes, as the trash beside a queued message
/// in the Codex app does; answering `Unqueued`. Macs before 2026-10-29 refuse it as a request
/// they don't know.
pub const SESSION_UNQUEUE: &str = "session-unqueue";
/// Discards a message held in Codealong's outbox (`id`, one of `Pending::held`) while a session
/// waits on its user to answer a prompt, so it isn't sent once the prompt is answered.
pub const SESSION_DISCARD_HELD: &str = "session-discard-held";
/// Answers a session's open question (`pending_id`) with a message held in Codealong's outbox
/// (`held_id`, one of `Pending::held`), atomically clearing it from the outbox so it isn't sent
/// a second time once the question resolves.
pub const SESSION_USE_HELD: &str = "session-use-held";
/// Acknowledges that a window saved the listed `Session::returned_queued` message ids to the
/// session's reply box draft, so the server may drop those ids from `Hosted::returned` and
/// `hosted.json`.
pub const SESSION_ACK_RETURNED: &str = "session-ack-returned";
/// The last of what a command a session left running in the background printed (`id`, one of
/// `Session::tasks`), as its machine reads it: the file its harness writes it to, or what its
/// record says the agent read of it; answering a string. Machines before 2026-11-12 refuse it as
/// a request they don't know.
pub const SESSION_TASK_OUTPUT: &str = "session-task-output";
/// Stops a command a session left running in the background (`id`, one of `Session::tasks`):
/// ends its process and what it started, and its harness tells the agent it ended; answering a
/// sentence. Machines before 2026-11-12 refuse it as a request they don't know.
pub const SESSION_TASK_STOP: &str = "session-task-stop";
/// Runs a command for a session (`key`), as `!` in its box or Run on a shell block in its
/// conversation does on its machine (`params::RunCommand`): in a terminal under the session or a
/// tab of your terminal app there, as you, and the session is told what it printed once it ends;
/// answering a sentence. Only you ask for it, at that machine or from your phone, never another
/// machine, where an agent may have asked. Machines before 2026-11-15 refuse it as a request they
/// don't know.
pub const SESSION_RUN: &str = "session-run-command";
/// What a new terminal's shell on the machine takes as a command's first word: the programs on
/// its PATH and the shell's own, answering a list of names. A block in a reply with no language
/// gets Run where each of its lines starts with one. Machines before 2026-11-15 refuse it as a
/// request they don't know.
pub const SHELL_COMMANDS: &str = "shell-commands";
/// Where what you typed goes, as the quick panel suggests it: Jev's answer about this device's
/// board (`Route`). Macs before 2026-09-29 refuse it as a request they don't know.
pub const ROUTE: &str = "route";
/// Names a session (`key`, `name`) where its harness keeps its name. Macs before 2026-09-30
/// refuse it as a request they don't know.
pub const SESSION_RENAME: &str = "session-rename";
/// How a message sent to a session would reach it (`Way`), or null for one Codealong runs itself.
/// Macs before 2026-09-30 refuse it as a request they don't know.
pub const SESSION_WAY: &str = "session-way";
/// Forks a session (`key`) into a copy that goes on without a window, on `prompt` when there's
/// one, answering `Started`. Macs before 2026-09-30 refuse it: their forks open in a terminal,
/// which needs someone at the Mac.
pub const SESSION_FORK: &str = "session-fork";
/// Forks a session (`key`) from before a prompt of yours, your edit of it in its place: a copy of
/// its conversation up to just before the prompt whose item has `cursor` goes on without a window,
/// on `prompt`, answering `Started`. The session itself is left as it is. Its own request, not a
/// field of `session-fork`, which a Mac before 2026-10-20 would take and fork the whole
/// conversation; such a Mac refuses this as a request it doesn't know.
pub const SESSION_EDIT: &str = "session-edit";
/// Goes on with a session that isn't running (`key`) where `resume` says, on `prompt` when
/// there's one, answering how it went as a send does (`Sent`). A `session-send` to one goes on
/// in a terminal. Macs before 2026-10-06 refuse it as a request they don't know.
pub const SESSION_RESUME: &str = "session-resume";
/// Switches a running session (`key`) to another of its account's models (`model`), for that
/// session alone, answering what happened in a sentence. Macs before 2026-10-06 refuse it as a
/// request they don't know.
pub const SESSION_MODEL: &str = "session-model";
/// Switches a running session (`key`) to another of its account's effort levels (`effort`), for
/// that session alone, answering what happened in a sentence. Macs before 2026-10-14 refuse it as
/// a request they don't know.
pub const SESSION_EFFORT: &str = "session-effort";
/// Switches a session its Mac runs itself (`key`) to another of the modes its agent offers
/// (`mode`, one of `Session::modes` by its id), for that session alone, answering `ModeSwitched`;
/// from 2026-10-22, also one in a terminal that Mac presses Shift+Tab in. Macs before 2026-10-14
/// refuse it as a request they don't know.
pub const SESSION_MODE: &str = "session-mode";
/// Done with a session (`key`): it ends as far as its Mac can end it without ending more than it
/// (its terminal tab closes, its background job stops), and is marked seen and archived,
/// answering `Done`. Work under way holds it unless `stop` ends that too. Macs before 2026-10-07
/// refuse it as a request they don't know; the Mac asking then marks it seen and archives it.
pub const SESSION_DONE: &str = "session-done";
/// Suggests replies for a session (`key`): its box shows them, to send with a click, until
/// something is sent to it or a turn of its starts. No `replies` takes them away. They're shown,
/// never sent by themselves, so another device may suggest them as it may name a session. Macs
/// before 2026-10-09 refuse it as a request they don't know.
pub const SESSION_SUGGEST: &str = "session-suggest";
/// Tags a session (`key`) with an agent's read of where it stands (`params::Tag`), which stands
/// over Jev's for the same moment: whether its last reply asks its user something, how far the
/// work got, whether it's finished, how risky what it waits on looks, what a command it left
/// running does. No field takes the tag away. It changes only how the session is listed, so
/// another device may tag it as it may name a session. Macs before 2026-10-12 refuse it as a
/// request they don't know.
pub const SESSION_TAG: &str = "session-tag";
/// A PR's description, reviews, comments and changed files (`repo`, `number`), as the device's
/// `gh` reads them from GitHub, answering `pr::Detail`. Macs before 2026-10-10 refuse it as a
/// request they don't know, as they do the other PR requests.
pub const PR_DETAIL: &str = "pr-detail";
/// What a PR's merge box offers you (`repo`, `number`), answering `pr::MergeBox`.
pub const PR_MERGE_BOX: &str = "pr-merge-box";
/// Reviews a PR as you on GitHub (`repo`, `number`, `verdict`, `body`): approves it, comments on
/// it, or asks for changes, submitting your draft review of it when there's one and it's the one
/// the asking device showed (`draft`), answering `pr::Reviewed`.
pub const PR_REVIEW: &str = "pr-review";
/// Does one thing the merge box does to a PR as you on GitHub (`repo`, `number`, `id`, `op`):
/// merges it, turns auto-merge on or off, queues it, updates its branch, takes it out of draft or
/// deletes its branch, answering `pr::Merged`.
pub const PR_MERGE: &str = "pr-merge";
/// Snoozes your review of PRs (`keys`, `owner/name#number`) until `until`, or wakes it with none:
/// out of what waits on you there and everywhere until then. Kept on the device asked.
pub const PR_SNOOZE: &str = "pr-snooze";
/// Keeps an image you'll send a session or start one with (`name`, `data`: its bytes in base64),
/// as a paste into the Mac's reply box does, answering `Kept`: how a prompt refers to it
/// (`![name](images/<hash>.<ext>)`), which the device asked turns into the agent's way to the
/// image as the prompt goes, whatever the harness. Macs before 2026-10-10 refuse it as a request
/// they don't know.
pub const IMAGE_KEEP: &str = "image-keep";
/// The biggest image `image-keep` takes, and `image-read` answers: in base64, in a request or an
/// answer, it stays well inside a line (`proto::MAX_LINE`).
pub const IMAGE_MAX_BYTES: usize = 20 * 1024 * 1024;
/// An image a prompt refers to (`path`, `images/<hash>.<ext>`), answering `Image`. Only images
/// Codealong kept are read.
pub const IMAGE_READ: &str = "image-read";
/// Removes a worktree (`key`, its lane's id) when nothing in it would be lost (the lane's
/// `cleanup`), through the repo's own teardown when it declares one, answering `Removal`; with
/// `dry_run`, only says whether it can go and what would run; with `discard`, Delete worktree's
/// (cleanup.rs `discard`). It can't be undone, so another device needs remote control. Macs
/// before 2026-10-12 refuse it as a request they don't know.
pub const WORKTREE_REMOVE: &str = "worktree-remove";
/// The skills a session (`key`) could be asked to run by name, for its box's `/` list: its
/// folder's and its account's, as its machine reads them, answering the engine's `skills::Listed`.
/// Machines before 2026-10-23 refuse it as a request they don't know, and their sessions' boxes
/// list none.
pub const SESSION_SKILLS: &str = "session-skills";
/// Asks a session's side conversation (`key`, `text`): a throwaway copy of its conversation
/// answers on its machine, and the session carries on, unaware, answering the `Side` with the
/// question in it. The copy may do what the session may without asking, so another device needs
/// remote control. A device that says it knows `proto::SIDES` is sent each change to a session's
/// side conversations as `Msg::Side` once it has asked about them here (this, `SIDE_GET`,
/// `SIDE_PAST`, `SIDE_CLOSE`), for as long as it stays connected: the answer comes that way.
/// Machines before 2026-10-23 refuse these as requests they don't know.
pub const SIDE_ASK: &str = "side-ask";
/// Closes a session's side conversation (`key`): a copy that's answering answers what it was
/// asked and then ends, and what was said is kept to read (`SIDE_PAST`).
pub const SIDE_CLOSE: &str = "side-close";
/// A session's open side conversation (`key`), answering `Side`, or null for none.
pub const SIDE_GET: &str = "side-get";
/// The side conversations kept for a session (`key`), the latest first, answering a list of
/// `SideKept`: the open one too, as far as it's been answered, and the ones closed and still
/// answering as they are.
pub const SIDE_PAST: &str = "side-past";
/// Forgets one of a session's kept side conversations (`key`, `id`), stopping it if it was closed
/// and is still answering.
pub const SIDE_FORGET: &str = "side-forget";
/// Stops a session's running side conversation turn (`key`, optional `from` for a closed one
/// still answering), draining and returning any queued question texts (`Vec<String>`).
pub const SIDE_STOP: &str = "side-stop";
/// Removes a queued question from a session's side conversation (`key`, `id`), returning its
/// question text (`String`) so the caller can edit or discard it.
pub const SIDE_UNQUEUE: &str = "side-unqueue";
/// Sends a queued question immediately in a session's running side conversation (`key`, `id`),
/// steering or interrupting the active turn and returning the updated `Side`.
pub const SIDE_STEER: &str = "side-steer";
/// Signs one of the device's accounts in (`params::AccountSignIn`) for you at another device: its
/// harness's own sign-in runs there, out of sight, and the answer (`SignInRun`) carries the page it
/// prints for a browser anywhere, where you sign in with the provider. The sign-in is made and kept
/// on the device asked and never leaves it. Asked again for the same account, it starts afresh.
/// It signs an account in as whoever signs in on the page, so another device needs remote
/// control. Machines before 2026-12-04 refuse these as requests they don't know.
pub const ACCOUNT_SIGN_IN: &str = "account-sign-in";
/// Hands a running sign-in (`params::SignInStep`, `id`) the code its page gave you (`code`),
/// answering the `SignInRun` once its harness has taken it or turned it down.
pub const ACCOUNT_SIGN_IN_CODE: &str = "account-sign-in-code";
/// How a running sign-in (`id`) stands, answering its `SignInRun`.
pub const ACCOUNT_SIGN_IN_STATE: &str = "account-sign-in-state";
/// Stops a running sign-in (`id`) that isn't done.
pub const ACCOUNT_SIGN_IN_CANCEL: &str = "account-sign-in-cancel";
/// A page of one of the device's bots' conversations (`params::BotPage`), as its windows read one,
/// answering `bots::BotConversation`. It hands over what the bot's sessions said, so a machine
/// outside a boundary group the bot or its sessions run in is refused it, as it is a session's
/// conversation; your phone isn't. The bots themselves come in the feed (`FeedMsg::bots`), to a
/// device that says `proto::BOTS`. Macs before 2026-12-10 refuse these as requests they don't know.
pub const BOT_CONVERSATION: &str = "bot-conversation";
/// Writes to one of the device's bots (`params::BotSend`), as its box in a window there does:
/// its session gets it once it can, or a session starts for it. It goes as yours, so only your
/// phone asks for it, never another machine, where an agent may have asked. Answers
/// `bots::BotSent`.
pub const BOT_SEND: &str = "bot-send";
/// Answers a bot's open question (`params::BotAnswer`), as its question card in a window there
/// does: your words, one of its choices or your own, go to it as yours, the question with them.
/// Refused when that question has been answered since, or the bot asked another; only your phone
/// asks for it, as `BOT_SEND`. Answers `bots::BotSent`.
pub const BOT_ANSWER: &str = "bot-answer";
/// Pauses one of the device's bots, so the schedules that wake it are skipped, or resumes it
/// (`params::BotPause`), as its menu in a window there does: what you and other sessions write
/// still reaches it. Only your phone asks for it, as `BOT_SEND`. Answers `bots::BotChanged`. A
/// Mac from before it (2026-12-10, after `BOT_SEND`) refuses it as a request it doesn't know.
pub const BOT_PAUSE: &str = "bot-pause";
/// Starts a bot's session afresh (`params::BotFresh`), as Start afresh in a window there does: a
/// new session takes over now, going on from its notes, and the one it had is marked done once
/// the new one has shown; with no session, one starts. Only your phone asks for it, as
/// `BOT_SEND`. Answers `bots::BotChanged`. A Mac from before it refuses it, as `BOT_PAUSE`.
pub const BOT_FRESH: &str = "bot-fresh";

/// What each request carries, as its makers write it (the engine's windows and command, and a
/// device that only watches, client.rs) and the device asked reads it (the engine's actions.rs).
/// `key` is the session's key as the device asked knows it: a window's own request leaves it
/// out, and the engine adds it when the request goes to another device. Every field reads as
/// empty when it's missing, as the requests of older devices may leave it out. Where makers
/// once wrote a request differently, the shape is the engine's windows', which every Mac has
/// read from other Macs (`answers: null`, `now: false`, which Macs before them ignore).
pub mod params {
    use serde::{Deserialize, Serialize};
    use serde_json::Value;

    use super::{Place, StartSpec};

    /// For a request about a session that carries nothing else: `session-pending`,
    /// `session-way`, `session-stream`, `session-cancel`.
    #[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
    #[serde(default)]
    pub struct Session {
        #[serde(skip_serializing_if = "String::is_empty")]
        pub key: String,
    }

    /// `session-page`: the newest page without `before`, else the one before that cursor.
    #[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
    #[serde(default)]
    pub struct Page {
        #[serde(skip_serializing_if = "String::is_empty")]
        pub key: String,
        pub before: Option<u64>,
    }

    /// `session-newer`: what was said after the cursor `after`.
    #[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
    #[serde(default)]
    pub struct Newer {
        #[serde(skip_serializing_if = "String::is_empty")]
        pub key: String,
        pub after: u64,
    }

    /// `session-answer`: allows or denies the call `id`, or with `answers` answers the
    /// questions it asks (keyed by each question's text). A deny with `message` tells it what to
    /// do instead, as Claude Code's own "No, and tell Claude what to do differently" does: Macs
    /// before 2026-10-05 deny it and drop the words.
    #[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
    #[serde(default)]
    pub struct Answer {
        #[serde(skip_serializing_if = "String::is_empty")]
        pub key: String,
        pub id: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub answer: Option<super::Answer>,
        pub answers: Option<Value>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub message: Option<String>,
    }

    /// `session-send`: a prompt, into the turn the session is taking at once with `now`. `fyi`
    /// marks an agent's message as a one-way notice so the receiver is told not to reply unless
    /// blocked. `side` is the secret the `codealong` command hands on when the copy answering in a
    /// side conversation runs it, there to tell its session something its user asked it to: the Mac
    /// believes it's that copy's only when the secret is the one it gave a copy of that session.
    #[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
    #[serde(default)]
    pub struct Send {
        #[serde(skip_serializing_if = "String::is_empty")]
        pub key: String,
        pub text: String,
        pub now: bool,
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        pub fyi: bool,
        #[serde(skip_serializing_if = "String::is_empty")]
        pub side: String,
    }

    /// `session-steer` and `session-unqueue`: the queued message, by its id in
    /// `Session::queued`.
    #[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
    #[serde(default)]
    pub struct Steer {
        #[serde(skip_serializing_if = "String::is_empty")]
        pub key: String,
        pub id: String,
    }

    /// `session-discard-held`: discards a held outbox message (`id`, one of `Pending::held`).
    #[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
    #[serde(default)]
    pub struct DiscardHeld {
        #[serde(skip_serializing_if = "String::is_empty")]
        pub key: String,
        pub id: String,
    }

    /// `session-use-held`: answers the pending question (`pending_id`) with the held outbox
    /// message (`held_id`, one of `Pending::held`).
    #[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
    #[serde(default)]
    #[serde(rename_all = "camelCase")]
    pub struct UseHeld {
        #[serde(skip_serializing_if = "String::is_empty")]
        pub key: String,
        pub pending_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub pending_instance: Option<i64>,
        pub held_id: String,
    }

    /// `session-ack-returned`: the returned queued message ids already saved into the reply box.
    #[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
    #[serde(default)]
    pub struct AckReturned {
        #[serde(skip_serializing_if = "String::is_empty")]
        pub key: String,
        pub ids: Vec<String>,
    }

    /// `session-task-output` and `session-task-stop`: the command, by its id in `Session::tasks`.
    #[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
    #[serde(default)]
    pub struct Task {
        #[serde(skip_serializing_if = "String::is_empty")]
        pub key: String,
        pub id: String,
    }

    /// `session-run-command`: the command, led by `!` as the session's box takes one, or with
    /// `block` a shell block from its conversation, whose own `!` is the shell's and whose
    /// comments are left out. It runs in `folder`, or with none the folder the session works in.
    /// With `fresh`, opens a new runner tab in `folder` instead of reusing an idle runner shell.
    #[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
    #[serde(default)]
    pub struct RunCommand {
        #[serde(skip_serializing_if = "String::is_empty")]
        pub key: String,
        pub text: String,
        #[serde(skip_serializing_if = "String::is_empty")]
        pub folder: String,
        pub block: bool,
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        pub fresh: bool,
    }

    /// `session-model`: the model, as its account's list names it (`opus`, `haiku[1m]`).
    #[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
    #[serde(default)]
    pub struct Model {
        #[serde(skip_serializing_if = "String::is_empty")]
        pub key: String,
        pub model: String,
    }

    /// `session-effort`: the level, as its account's list names it (`high`, `xhigh`).
    #[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
    #[serde(default)]
    pub struct Effort {
        #[serde(skip_serializing_if = "String::is_empty")]
        pub key: String,
        pub effort: String,
    }

    /// `session-mode`: the mode, by its id (`SessionMode::id`: `auto`, `acceptEdits`).
    #[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
    #[serde(default)]
    pub struct Mode {
        #[serde(skip_serializing_if = "String::is_empty")]
        pub key: String,
        pub mode: String,
    }

    /// `session-resume`: where it goes on, and the prompt it goes on with, or none to wait for one.
    #[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
    #[serde(default)]
    pub struct Resume {
        #[serde(skip_serializing_if = "String::is_empty")]
        pub key: String,
        pub resume: super::ResumeIn,
        pub prompt: String,
    }

    /// `session-archive`: archives, or unarchives with `archived` false.
    #[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
    #[serde(default)]
    pub struct Archive {
        #[serde(skip_serializing_if = "String::is_empty")]
        pub key: String,
        pub archived: bool,
    }

    impl Default for Archive {
        fn default() -> Archive {
            Archive { key: String::new(), archived: true }
        }
    }

    /// `session-done`: whether to end work under way too (a turn, or a command its turn left
    /// running in the background), and, for a session the `codealong` command ends once its own
    /// turn has (`session done me --archive`), whether its user asked it to close, so it's
    /// marked seen and archived then too. A window's or another device's Done archives anyway.
    /// `end_helpers` and `keep_helpers`: what you chose for its helpers whose work isn't over
    /// (`Session::unfinished`), by their keys on its device, as you were shown them: those to end
    /// with it, their work stopped, and those to make your own sessions, which they stay though
    /// one finished meanwhile. Of the rest, one whose work isn't over is made yours and one whose
    /// work is over ends, as all do from a request that names none (the command, older builds).
    #[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
    #[serde(default, rename_all = "camelCase")]
    pub struct Done {
        #[serde(skip_serializing_if = "String::is_empty")]
        pub key: String,
        pub stop: bool,
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        pub archive: bool,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        pub end_helpers: Vec<String>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        pub keep_helpers: Vec<String>,
    }

    /// `session-rename`.
    #[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
    #[serde(default)]
    pub struct Rename {
        #[serde(skip_serializing_if = "String::is_empty")]
        pub key: String,
        pub name: String,
    }

    /// `session-suggest`: the replies, in place of any it had; none takes them away. `picks`
    /// are choices of the questions it asks to pick in place of replies, each by its label or as
    /// `<header>: <label>` (suggestions.rs `picked`), and `pending` the id of those questions as
    /// they were read (`Pending::id`): picks for others are turned down. `by` and `by_title` name the session that
    /// suggests them, as its own device knows it, and `prompt_at` is the session's last prompt as
    /// it read it: they're turned down when the session's been sent another since. Macs before
    /// 2026-10-09 ignore it, and Macs before 2026-10-10 take picks without replies for none.
    #[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
    #[serde(default, rename_all = "camelCase")]
    pub struct Suggest {
        #[serde(skip_serializing_if = "String::is_empty")]
        pub key: String,
        pub replies: Vec<String>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        pub picks: Vec<String>,
        /// Why each of `picks`, briefly, in their order: empty for a pick without one, and none
        /// at all for picks without any. Macs before 2026-10-11 ignore them.
        #[serde(skip_serializing_if = "Vec::is_empty")]
        pub why: Vec<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub pending: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub note: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub by: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub by_title: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub prompt_at: Option<i64>,
    }

    /// `session-tag`: an agent's read of a session, each field as `SessionInsight` has it and
    /// left out where the agent didn't say (`asks_you` and `finished` 0 or 1, `risk` 0 to 3,
    /// `landing`, `background` and `ending` by their names), in place of any tag it had; with
    /// every field left out, the tag is taken away. A Mac from before 2026-11-10 doesn't know
    /// `ending` and tags without it, nor one from before 2026-11-11 `waits_until` (when the reply
    /// says the work goes on, in ms since the epoch). `by` and `by_title` name the tagging session as its own
    /// device knows it, `note` is why in a sentence or two, and `prompt_at` is the session's
    /// last prompt as the agent read it: the tag is turned down when the session's been sent
    /// another since, and goes once it is.
    #[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
    #[serde(default, rename_all = "camelCase")]
    pub struct Tag {
        #[serde(skip_serializing_if = "String::is_empty")]
        pub key: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub asks_you: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub landing: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub finished: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub risk: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub background: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub ending: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub waits_until: Option<i64>,
        /// The words `waits_until` was read from (`--waits-until`): the session's Mac reads them
        /// again from when its last reply was written, which only it knows (tags.rs
        /// `waits_until`). A Mac from before 2026-11-18 takes `waits_until` as sent.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub waits_words: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub note: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub by: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub by_title: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub prompt_at: Option<i64>,
    }

    /// `session-fork`: the copy starts on `prompt`, or waits for one when it's empty. Forked from
    /// one of the session's side conversations (`/fork` in its box), `side` is that one's id
    /// (`Side::id`), and the copy is told what was said there first, which the session never
    /// saw: only by a Mac that says `proto::SIDE_FORK`.
    #[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
    #[serde(default)]
    pub struct Fork {
        #[serde(skip_serializing_if = "String::is_empty")]
        pub key: String,
        pub prompt: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub side: Option<String>,
    }

    /// `session-edit`: the copy goes up to just before the prompt whose conversation item has
    /// `cursor` (`Item::cursor`), and starts on `prompt` in its place.
    #[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
    #[serde(default)]
    pub struct Edit {
        #[serde(skip_serializing_if = "String::is_empty")]
        pub key: String,
        pub cursor: u64,
        pub prompt: String,
    }

    /// Sessions by key: `mark-seen`, `mark-unread`, `session-aside`, `session-watch`.
    #[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
    #[serde(default)]
    pub struct Keys {
        pub keys: Vec<String>,
    }

    /// `worktree-remove`: whether only to say what would happen, and whether to throw away what
    /// only it has (Delete worktree), as `seen` (its `Lost::stamp`) says you were shown. A Mac
    /// before 2026-12-07 reads neither, and removes it only where nothing would be lost.
    #[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
    #[serde(default)]
    pub struct Remove {
        #[serde(skip_serializing_if = "String::is_empty")]
        pub key: String,
        pub dry_run: bool,
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        pub discard: bool,
        #[serde(skip_serializing_if = "String::is_empty")]
        pub seen: String,
    }

    /// `image-keep`: the image's name, and its bytes in base64.
    #[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
    #[serde(default)]
    pub struct ImageKeep {
        pub name: String,
        pub data: String,
    }

    /// `image-read`: how a prompt refers to it, `images/<hash>.<ext>`.
    #[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
    #[serde(default)]
    pub struct ImageRead {
        pub path: String,
    }

    /// A PR, by its repo (`owner/name`) and number: `pr-detail`, `pr-merge-box`.
    #[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
    #[serde(default)]
    pub struct Pr {
        pub repo: String,
        pub number: u64,
    }

    /// `pr-review`: what the review says, and what it writes (optional for an approval). `draft`
    /// is the stamp of the draft review the asking device showed (`pr::Draft::stamp`), none for
    /// none shown: a review submits your draft, so the device asked refuses one whose draft isn't
    /// the one shown, rather than publish what nobody read.
    #[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
    pub struct PrReview {
        pub repo: String,
        pub number: u64,
        pub verdict: crate::pr::Verdict,
        #[serde(default)]
        pub body: String,
        #[serde(default)]
        pub draft: Option<String>,
    }

    /// `pr-merge`: the PR's node id, as its merge box gave it, and what to do.
    #[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
    pub struct PrMerge {
        pub repo: String,
        pub number: u64,
        pub id: String,
        pub op: crate::pr::Op,
    }

    /// `session-snooze`: until when (ms since the epoch), or awake with none.
    #[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
    #[serde(default)]
    pub struct Snooze {
        pub keys: Vec<String>,
        pub until: Option<i64>,
        /// Until each one's account has room again, `until` at the latest: it comes back sooner
        /// once the usage limit that stopped it is over. A device of a build before 2026-11-26
        /// snoozes it until `until`.
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        pub room: bool,
        /// Event that wakes the snooze early before `until` (`SnoozeWake`). When `Room`, `room`
        /// is also set so older builds honor it; older callers that set only `room: true` read
        /// as `Some(SnoozeWake::Room)` via `wake_on`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub wake: Option<crate::model::SnoozeWake>,
    }

    impl Snooze {
        /// The early wakeup event requested, whether given as `wake` or the legacy `room` flag.
        pub fn wake_on(&self) -> Option<crate::model::SnoozeWake> {
            self.wake.or(self.room.then_some(crate::model::SnoozeWake::Room))
        }
    }

    /// `session-quiet`: quiet, or heard again.
    #[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
    #[serde(default)]
    pub struct Quiet {
        pub keys: Vec<String>,
        pub quiet: bool,
    }

    /// `session-label`: labels put on, by name or id, and taken off, by id or name.
    #[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
    #[serde(default)]
    pub struct Label {
        pub keys: Vec<String>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        pub add: Vec<String>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        pub remove: Vec<String>,
    }

    /// `session-raise`: moved to the top, or back to their places. An agent's (`agent`, or one
    /// asked through the command) says who it was and why, and goes after the ones you moved.
    #[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
    #[serde(default, rename_all = "camelCase")]
    pub struct Raise {
        pub keys: Vec<String>,
        pub raised: bool,
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        pub agent: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub by: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub by_title: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub note: Option<String>,
    }

    /// `session-pin`: pinned, or unpinned.
    #[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
    #[serde(default)]
    pub struct Pin {
        pub keys: Vec<String>,
        pub pinned: bool,
    }

    /// `session-own`: the helpers to make sessions of your own.
    #[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
    #[serde(default)]
    pub struct Own {
        pub keys: Vec<String>,
    }

    /// `search`: sessions whose prompts and replies have every word.
    #[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
    #[serde(default)]
    pub struct Search {
        pub words: Vec<String>,
        /// Most sessions to return; omitted uses the quick panel's default (200).
        #[serde(skip_serializing_if = "Option::is_none")]
        pub limit: Option<u32>,
    }

    /// `route`: where `text` goes among `project`'s worktrees (empty for all of them).
    #[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
    #[serde(default)]
    pub struct Route {
        pub project: String,
        pub text: String,
    }

    /// `start`: a session in one of the device's worktrees.
    #[derive(Serialize, Deserialize, Clone, Debug)]
    pub struct Start {
        pub spec: StartSpec,
    }

    /// `start-pick`: what `codealong start` was given, for the device to pick by.
    #[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
    #[serde(default, rename_all = "camelCase")]
    pub struct StartPick {
        /// A folder on the device, `~/` for its home: the worktree it's in. Empty for `repo`'s
        /// main checkout there.
        #[serde(skip_serializing_if = "String::is_empty")]
        pub folder: String,
        /// The repo (`owner/name`) whose main checkout an empty `folder` names.
        #[serde(skip_serializing_if = "String::is_empty")]
        pub repo: String,
        /// In none of its worktrees: a folder of its own among the device's chats.
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        pub chat: bool,
        /// An account, a routing group, or `auto`.
        pub account: String,
        /// None for the account's own first place (its `start` setting's).
        pub place: Option<Place>,
        pub model: Option<String>,
        pub effort: Option<String>,
    }

    /// `side-ask`: the question for its side conversation, and the one it goes on in where a
    /// window showed one as it was asked (`SideKept::id`). A device of a build before `from` asks
    /// the open one, or starts a new one, so it's asked with `from` only when it says it knows
    /// `proto::SIDE_FROM`.
    #[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
    #[serde(default)]
    pub struct Side {
        #[serde(skip_serializing_if = "String::is_empty")]
        pub key: String,
        pub text: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub from: Option<String>,
        /// Marks the session seen as of when the question came, once its copy has it: an answer
        /// is later whenever the mark is taken, so it brings the session back (⌘⏎ in the side
        /// conversation's box). A device of a build before 2026-11-10 leaves it unseen.
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        pub seen: bool,
        /// Sends the question immediately while the copy is answering, steering into or
        /// interrupting the active turn instead of queueing behind it.
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        pub now: bool,
    }

    /// `account-sign-in`: the account, by the name the device asked has it by.
    #[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
    #[serde(default)]
    pub struct AccountSignIn {
        pub account: String,
    }

    /// `account-sign-in-code`, `account-sign-in-state`, `account-sign-in-cancel`: the sign-in, by
    /// its id (`SignInRun::id`), and for `account-sign-in-code` the code its page gave you.
    #[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
    #[serde(default)]
    pub struct SignInStep {
        pub id: String,
        #[serde(skip_serializing_if = "String::is_empty")]
        pub code: String,
    }

    /// `side-forget`: the kept side conversation, by its id (`SideKept::id`).
    #[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
    #[serde(default)]
    pub struct SideForget {
        #[serde(skip_serializing_if = "String::is_empty")]
        pub key: String,
        pub id: String,
    }

    /// `side-stop`: stops the session's running side conversation turn (the open one, or `from`
    /// when viewing a closed one still answering), returning any drained queued question texts.
    #[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
    #[serde(default)]
    pub struct SideStop {
        #[serde(skip_serializing_if = "String::is_empty")]
        pub key: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub from: Option<String>,
    }

    /// `side-unqueue`, `side-steer`: acts on one queued turn (`SideTurn::id`) of a session's
    /// side conversation.
    #[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
    #[serde(default)]
    pub struct SideTurnAct {
        #[serde(skip_serializing_if = "String::is_empty")]
        pub key: String,
        pub id: String,
    }

    /// `bot-conversation`, `bot-send`, `bot-answer`, `bot-pause`, `bot-fresh`: kept with the bots'
    /// other shapes.
    pub use crate::bots::{BotAnswer, BotFresh, BotPage, BotPause, BotSend};
}

/// Who may make a request of a device, as the device asked decides it (the engine's peers.rs).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Reach {
    /// Any linked device: it only reads.
    Read,
    /// Any linked device: it changes how a session is listed there (seen, archived, named), not
    /// what an agent does.
    Organize,
    /// Only with remote control on at the device asked: it drives an agent (a prompt, an answer,
    /// a start, a stop), or acts as you on GitHub through the device's `gh` (a review, a merge).
    /// The device asked records each one in its devices.log.
    Control,
}

/// Every request, with who may make it. A request missing here is one a device doesn't know.
pub const REQUESTS: [(&str, Reach); 70] = [
    (SESSION_PAGE, Reach::Read),
    (SESSION_NEWER, Reach::Read),
    (SESSION_PENDING, Reach::Read),
    (SESSION_WAY, Reach::Read),
    (SESSION_STREAM, Reach::Read),
    (SESSION_WATCH, Reach::Read),
    (SESSION_SKILLS, Reach::Read),
    (SESSION_TASK_OUTPUT, Reach::Read),
    (SIDE_GET, Reach::Read),
    (SIDE_PAST, Reach::Read),
    (SEARCH, Reach::Read),
    (ARCHIVED_SESSIONS, Reach::Read),
    (START_OPTIONS, Reach::Read),
    (START_PICK, Reach::Read),
    (SHELL_COMMANDS, Reach::Read),
    (ROUTE, Reach::Read),
    (PR_DETAIL, Reach::Read),
    (PR_MERGE_BOX, Reach::Read),
    (IMAGE_READ, Reach::Read),
    (BOT_CONVERSATION, Reach::Read),
    (MARK_SEEN, Reach::Organize),
    (MARK_UNREAD, Reach::Organize),
    (SESSION_SNOOZE, Reach::Organize),
    (SESSION_ASIDE, Reach::Organize),
    (SESSION_QUIET, Reach::Organize),
    (SESSION_LABEL, Reach::Organize),
    (SESSION_RAISE, Reach::Organize),
    (SESSION_PIN, Reach::Organize),
    (SESSION_OWN, Reach::Organize),
    (SESSION_ARCHIVE, Reach::Organize),
    (SESSION_RENAME, Reach::Organize),
    (SESSION_SUGGEST, Reach::Organize),
    (SESSION_TAG, Reach::Organize),
    (PR_SNOOZE, Reach::Organize),
    (SESSION_SEND, Reach::Control),
    (SESSION_ANSWER, Reach::Control),
    (SESSION_CANCEL, Reach::Control),
    (SESSION_STEER, Reach::Control),
    (SESSION_UNQUEUE, Reach::Control),
    (SESSION_DISCARD_HELD, Reach::Control),
    (SESSION_USE_HELD, Reach::Control),
    (SESSION_ACK_RETURNED, Reach::Control),
    // It ends a process an agent started, which the agent is then told of.
    (SESSION_TASK_STOP, Reach::Control),
    // It runs what it's given in a shell, as you; the machine asked takes it only from a phone.
    (SESSION_RUN, Reach::Control),
    (START, Reach::Control),
    (SESSION_FORK, Reach::Control),
    (SESSION_EDIT, Reach::Control),
    (SESSION_RESUME, Reach::Control),
    (SESSION_MODEL, Reach::Control),
    (SESSION_EFFORT, Reach::Control),
    (SESSION_MODE, Reach::Control),
    (SESSION_DONE, Reach::Control),
    // A side conversation's copy acts as its session may; closing, stopping or forgetting one acts on its copy.
    (SIDE_ASK, Reach::Control),
    (SIDE_CLOSE, Reach::Control),
    (SIDE_FORGET, Reach::Control),
    (SIDE_STOP, Reach::Control),
    (SIDE_UNQUEUE, Reach::Control),
    (SIDE_STEER, Reach::Control),
    (PR_REVIEW, Reach::Control),
    (PR_MERGE, Reach::Control),
    (IMAGE_KEEP, Reach::Control),
    (WORKTREE_REMOVE, Reach::Control),
    // Whoever signs in on the page is who the account is then, there.
    (ACCOUNT_SIGN_IN, Reach::Control),
    (ACCOUNT_SIGN_IN_CODE, Reach::Control),
    (ACCOUNT_SIGN_IN_STATE, Reach::Control),
    (ACCOUNT_SIGN_IN_CANCEL, Reach::Control),
    // What's written to a bot drives its session, as yours.
    (BOT_SEND, Reach::Control),
    (BOT_ANSWER, Reach::Control),
    // So does pausing one, resuming it or starting it afresh.
    (BOT_PAUSE, Reach::Control),
    (BOT_FRESH, Reach::Control),
];

/// Who may make `method` of a device; None for a request this crate doesn't know.
pub fn reach(method: &str) -> Option<Reach> {
    REQUESTS.iter().find(|(m, _)| *m == method).map(|(_, r)| *r)
}

/// The reply a session is writing, ahead of its record: one Codealong runs, as the Mac's acp.rs
/// has it (what it said since its last tool call, and the tool it's running, both empty once the
/// turn ends), or a Claude Code session's latest message as its plugin hands it over
/// (claude/live.rs), with no tool, until the record has it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Stream {
    pub key: String,
    /// The reply so far since the turn's last tool call; empty when there's none.
    pub text: String,
    /// The tool it's running, as a line.
    pub tool: Option<String>,
}

/// One thing said or done in a session, as a conversation page carries it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "PeerItem"))]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub at: i64,
    /// `you`, `agent`, `tool` (a call, with its output when the record has it there), `result`
    /// (a call's output, by `id`), `codealong` (what Codealong sent by itself), `peer` (another
    /// session's message, whole) or `note` (compaction, a message held for you to allow…). A
    /// device that doesn't know a kind shows it as a note; Macs before 2026-10-14 sent another
    /// session's message as a note of its first line.
    pub kind: String,
    /// Prose for you, agent, peer and note; for a tool, a one-line label such as "Bash · `cargo test`".
    pub text: String,
    /// Who sent a `peer` message: the sending session's name, where its record says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// That session's key on the session's Mac, where the message's byline gave it: a device
    /// names the sender as a link to its session. Macs before 2026-11-18 sent none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_key: Option<String>,
    /// The id of the session's side conversation that sent a `peer` message (`Side::id`), where
    /// its byline gave it: a window links the sender to that side conversation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_side: Option<String>,
    /// A `peer` message its sender sent as an FYI (`codealong session send --fyi`), which waits
    /// on no answer: a window marks it so. Macs before 2026-12-04 sent none.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fyi: bool,
    /// What a `codealong` message comes to in a line (`glance`), for its card, which opens to the
    /// whole of it. Macs before 2026-11-18 sent none, and one doesn't come with every message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub glance: Option<crate::glance::Glance>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// A tool's whole input: the command, the file, the arguments.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    #[serde(default)]
    pub failed: bool,
    /// A prompt of yours the session took back before its agent answered, so the agent never
    /// saw it (Claude Code, when a turn is stopped before any reply).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub withdrawn: bool,
    /// A note where the turn was stopped, whose text says who stopped it when the session's Mac
    /// knows. A device from before it shows it as any other note.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stop: bool,
    /// The questions a call asks you (Claude Code's `AskUserQuestion`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub questions: Vec<Question>,
    /// Your answers to them, on the call's result: each question's text to what you picked or
    /// wrote, several where it took more.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub answers: std::collections::BTreeMap<String, Vec<String>>,
    /// What a call made or opened that has a page on the web (a Claude artifact), on the call's
    /// result; on a prompt of yours, the artifact it was about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<Link>,
    /// The files a call handed you to look at (Claude Code's `SendUserFile`), on the call.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent: Option<SentFiles>,
    /// Said in the session this one was copied from, read on back into past where the copy
    /// starts: its `cursor` is a place in that session's record, so a device offers nothing that
    /// goes by its place in this one's (Edit from here, Rewind, putting it back). Macs before
    /// 2026-12-06 sent none.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub earlier: bool,
    /// Where its line starts in the record (or its message number); with `n`, unique in the session.
    pub cursor: u64,
    pub n: u32,
}

/// Files a tool call handed you, which its line in the conversation lists for you to open.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SentFiles {
    /// Each file's full path on the session's Mac, as the call named them.
    pub files: Vec<String>,
    /// What the agent said with them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caption: Option<String>,
}

/// A page on the web that a tool call made or opened, which its line in the conversation links
/// to: an artifact Claude Code published.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Link {
    pub url: String,
    /// What the page is called.
    pub title: String,
    /// What the call did with it, in a word or two: "Published · version 3".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// A page of a session's conversation, oldest first.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "PeerPage"))]
#[serde(rename_all = "camelCase")]
pub struct Page {
    pub items: Vec<Item>,
    /// Where the next page back ends; none at the session's start.
    pub before: Option<u64>,
    /// Where reading on, for what comes next, starts.
    pub after: u64,
}

/// What a session waits on you for, when it's a tool call you can allow or deny.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Pending {
    /// The request's own id: the tool call's (Claude Code) or the permission request's (OpenCode).
    /// An answer names it, so a request that changed meanwhile isn't answered by mistake.
    pub id: String,
    /// The tool call as a line, e.g. "Bash · `rm -rf build`".
    pub label: String,
    /// All of it: the command, the file and the change.
    pub input: Option<String>,
    /// Why Codealong can't answer it here, when it can't; the panel then offers to open it.
    pub cannot: Option<String>,
    /// It can also be allowed from now on (`Answer::Always`), not just this once.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub always: bool,
    /// It can't be allowed just this once: its agent offers no answer that does (an Agent Client
    /// Protocol adapter needn't), so the windows offer no Allow, only Always where `always` says
    /// so. Devices that don't know it offer Allow, and it's refused.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_once: bool,
    /// It's a plan to approve (Claude Code's plan mode): `input` is the plan, in Markdown, to read
    /// as prose rather than as a command.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub plan: bool,
    /// It's another session's message the session holds for you (Claude Code): `input` is the
    /// message, to read as prose; Allow delivers it and Deny drops it, which its sender is told.
    /// Devices that don't know it show it as a call to allow, which comes to the same.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub message: bool,
    /// The session a held message (`message`) is from, by its key, where its byline names one:
    /// the windows name the sender as a link to it. None from Macs before 2026-11-18.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_key: Option<String>,
    /// What `Answer::Always` adds, in a sentence, when Codealong can say: "Allows
    /// `Bash(npm test:*)` in this project, for you."
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub always_rule: Option<String>,
    /// Questions it asks you (Claude Code's `AskUserQuestion`): they're answered with your picks
    /// (the `answers` of `session-answer`), not allowed. Devices that don't know them offer Allow
    /// and Deny, and an Allow is refused.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub questions: Vec<Question>,
    /// It's a command the session's agent asks to run in a terminal of yours (`codealong terminal
    /// run`): `input` is the command, which Allow runs in a new tab there, as you, and Deny
    /// refuses. It's asked every time, so there's no `always`, and only you allow it: at its Mac
    /// or from a phone, not from another Mac. Devices that don't know it show it as a call to
    /// allow, which comes to the same. None from Macs before 2026-10-12.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal: Option<TerminalRun>,
    /// It's its harness asking, as the session exits, whether to keep the worktree it made for
    /// it (Claude Code's "Exiting worktree session", which Mark as done's `/exit` can bring up):
    /// `questions` has the one question, whose choices are all it takes, and Deny calls the exit
    /// off, leaving the session at its prompt. Devices that don't know it show it as questions,
    /// and words of your own for it are refused.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub exiting: bool,
    /// It's a dialog of its harness's own, read off the terminal it runs in (Claude Code's offer
    /// to make auto mode the default, a command's list of choices): `questions` has the one
    /// question, its title and what it says, whose choices are all it takes, picked there as you'd
    /// pick one; Deny presses Escape, which closes it as its own cancel does. Devices that don't
    /// know it show it as questions, and words of your own for it are refused.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dialog: bool,
    /// It's the session's own agent asking to move the session to another account
    /// (`codealong session handoff me --to <account>` or `--mcp <service>`): `input` is its
    /// next-step prompt when given, Allow moves it there, and Deny keeps it on its current
    /// account. Only you allow it: at its Mac or from a phone, not from another Mac. Devices that
    /// don't know it show it as a call to allow, which comes to the same.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub move_to: Option<MoveAsk>,
    /// It's another session's message held because this session isn't running (`wakeask.rs`):
    /// `input` is the message, `from_key` names its sender, Allow resumes the session and sends
    /// it, and Deny drops it and tells its sender. Only you allow it: at its Mac or from a phone,
    /// not from another Mac. Devices that don't know it show it as a held message to deliver
    /// (`message: true`), which comes to the same.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wake: Option<WakeAsk>,
    /// Monotonic instance stamp for hosted ACP permissions/forms (`Permission::asked_at`), so
    /// answering a question card or side reply rejects a replacement form that reused the same
    /// connection-local JSON-RPC id (`form-1`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instance: Option<i64>,
    /// True when this prompt's questions cannot be answered by a free-text message (for example, a
    /// choices-only consent prompt or a structured MCP form with no companion free-text field):
    /// the UI omits "Use as answer" on held messages while keeping Discard.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_message_answer: bool,
    /// Messages from other sessions or this session's side conversation held by Codealong's outbox
    /// while this session waits on you to answer a prompt (`outbox.rs`): shown on the pending card
    /// so you know they're waiting, can discard one, or (on a question) use one as the answer.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub held: Vec<HeldMessage>,
}

/// A message held by Codealong's outbox while its target session waits on its user to answer a
/// prompt (`Pending::held`).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct HeldMessage {
    pub id: String,
    /// Who sent it: `"Side conversation"`, the sending session's title, `"Codealong"`, or
    /// `"Another agent"` when no session was named.
    pub from: String,
    /// The sending session's key on its Mac, when an agent session sent it (`SessionLink`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_key: Option<String>,
    /// The side conversation's record id, when the session's side conversation sent it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_side: Option<String>,
    /// What it says.
    pub text: String,
    /// When it was sent (epoch ms).
    pub at: i64,
}

/// Another session's message waiting for your OK to resume a stopped session (`Pending::wake`).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct WakeAsk {
    /// Where resuming will open it, as a phrase ("in the background", "in Codealong", "in Rex").
    pub place: String,
    /// True when this session skips permission prompts (or may) where the sending session doesn't.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub escalates: bool,
}

/// Where a session's agent asks to move it (`Pending::move_to`).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct MoveAsk {
    /// Target account name in config.toml.
    pub account: String,
    /// Target harness name as shown to people (`"Claude Code"`, `"Codex"`, etc.).
    pub harness: String,
    /// MCP server or connector it asked to move for (`--mcp`), when named.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mcp: Option<String>,
    /// True when the target account skips permission prompts where this session doesn't.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub escalates: bool,
    /// True when the move carries the full conversation natively (Claude → Claude), false for a
    /// handoff brief and full transcript file.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub native: bool,
}

/// Where a command a session asks to run in your terminal would run (`Pending::terminal`).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "PendingTerminalRun"))]
#[serde(rename_all = "camelCase")]
pub struct TerminalRun {
    /// The folder it runs in, as the windows show a path (`~/…`).
    pub cwd: String,
    /// The terminal app its tab opens in (`Ghostty`).
    pub app: String,
}

/// A question an agent asks you, with choices to pick from.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Question {
    /// Its text, which its answer is keyed by.
    pub question: String,
    /// A word or two naming it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub header: Option<String>,
    pub options: Vec<Choice>,
    /// More than one choice can be picked.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub multi_select: bool,
    /// It's a field of a form its agent asks you to fill in (the Agent Client Protocol's form
    /// elicitation, for a session Codealong runs), where what it takes is more than a pick or
    /// words of your own. None for the questions of a harness's own tool. Devices that don't know
    /// it offer a box for words to every question, and an answer the field doesn't take is
    /// refused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub form: Option<FormField>,
}

/// What a form's field takes (`Question::form`).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct FormField {
    /// Its choices are all it takes, with no box for words of your own: a yes or no, or a field
    /// that offers only its choices.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub choices_only: bool,
    /// The form doesn't go without an answer to it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub required: bool,
    /// What words it takes, where it takes some and not any: "A whole number", "An email address".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    /// What's written for it is hidden as it's typed: a key, a password.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub secret: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "QuestionChoice"))]
pub struct Choice {
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Marked by the asking bot/agent as its recommended option (rendered quietly beside the
    /// label, distinct from another session's sparkle suggestion).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub recommended: bool,
}

/// Your answer to a pending request. `Always` is offered only where `Pending::always` says so;
/// devices from before it don't know it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum Answer {
    Allow,
    Deny,
    /// Allow this, and calls like it from now on.
    Always,
}

/// How a `session-mode` went: what happened, in a sentence, and the mode the session is in now,
/// by its id, which isn't always the one asked for (claude-agent-acp puts a session whose model
/// doesn't take Auto in Accept edits instead).
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ModeSwitched {
    pub message: String,
    pub mode: String,
}

/// How a prompt sent to a session went.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Sent {
    /// One sentence for the panel: where the prompt went, or what to do next.
    pub message: String,
    /// The session or its app was opened for you to send it there, rather than sent.
    pub opened: bool,
    /// It couldn't be typed into the session's terminal, so it went another way, as `message`
    /// says: worth showing where a send usually goes without a word (the floating bar's peek).
    /// Missing from devices that don't know it yet.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub fell_back: bool,
    /// The way in failed after it may have put the prompt in the session (its terminal didn't
    /// confirm the typing, say), so it counts as sent without being sure, and `message` says
    /// where to look: sent again, the session could have it twice. Missing from devices that
    /// don't know it yet.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub uncertain: bool,
    /// The id its harness holds it under until the turn the session is taking ends (the Codex
    /// app's queue), as `Session::queued` lists it: it waits there while that has the id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queued: Option<String>,
}

/// What taking a message out of what a session's harness holds did (`session-unqueue`).
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Unqueued {
    /// One sentence for the thread: what was taken out, and what went back in.
    pub message: String,
    /// The others it held that went back in after it, where its harness gives back everything
    /// it holds at once (Claude Code): each under the id it has now, where that was found, for a
    /// window to go on showing one it sent as held (`Sent::queued`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requeued: Vec<Requeued>,
}

/// A held message that went back in after another was taken out (`Unqueued::requeued`).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct Requeued {
    /// Its id in `Session::queued` before.
    pub was: String,
    /// Its id there now.
    pub now: String,
}

/// An image kept for a prompt (`image-keep`).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct Kept {
    /// How a prompt refers to it: `![name](images/<hash>.<ext>)`, on a line of its own.
    pub reference: String,
    /// `images/<hash>.<ext>`, named by its bytes, so the same image twice is kept once.
    pub path: String,
}

/// An image a prompt refers to (`image-read`).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct Image {
    /// Its bytes, in base64.
    pub data: String,
    /// `image/png`, `image/jpeg`, `image/gif` or `image/webp`.
    pub mime: String,
}

/// What being done with a session came to (`session-done`).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "SessionDone"))]
#[serde(rename_all = "camelCase")]
pub struct Done {
    /// It was marked seen and archived. False when work under way held it, which `message` says,
    /// and nothing was done: asked again with `stop`, that ends too. False too when its harness
    /// asks something as it exits (whether to keep its worktree, `Pending::exiting`): it stays,
    /// and is archived once that's answered; asked again with `stop`, its terminal closes.
    pub done: bool,
    /// One sentence: what ended, or what's under way.
    pub message: String,
    /// Something didn't go as asked (a terminal left open, say), worth saying even where the
    /// session leaving its list says it was done.
    #[serde(default)]
    pub noted: bool,
}

/// A sign-in running on a device for you at another (`account-sign-in`): where it stands, and what
/// to do in a browser for it.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(default, rename_all = "camelCase")]
pub struct SignInRun {
    pub id: String,
    pub account: String,
    pub state: SignInState,
    /// The provider's page to sign in on, in a browser anywhere; empty until the harness prints it.
    pub url: String,
    /// A code to enter on that page (Codex's device code).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub code: Option<String>,
    /// The page gives a code to hand back (`account-sign-in-code`), as Claude Code's does.
    pub paste: bool,
    /// Why it failed, or the harness's last words, in a sentence.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub said: Option<String>,
}

/// Where a sign-in run stands.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "kebab-case")]
pub enum SignInState {
    /// Its harness hasn't printed the page yet.
    #[default]
    Starting,
    /// The page is out: it waits for you to sign in there (and hand back its code).
    Waiting,
    /// The code went in, and the harness is signing in with it.
    SigningIn,
    Done,
    Failed,
}

/// What removing a worktree came to (`worktree-remove`), or with `dry_run` would.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Removal {
    /// It's gone; with `dry_run`, it can go.
    pub removed: bool,
    /// One sentence: what was done, or why it stays.
    pub message: String,
    /// What ran, or would, in order: the repo's teardown or git's commands, then the harness's
    /// for a background job that held it. None for one that stays.
    #[serde(default)]
    pub steps: Vec<String>,
    /// It went, but not all as asked: the rest of the repo's teardown failed, or a job's record
    /// stayed. `message` says what, and it's worth showing where "removed" is said for several.
    #[serde(default)]
    pub noted: bool,
    /// What only it has, which keeps it (a dry run) or Delete threw away; none from older Macs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lost: Option<crate::model::Lost>,
    /// A dry run's: when it was last used, archived sessions and its folder's making counted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used: Option<i64>,
}

/// How a message sent to a session would reach it, for its box to say before you send: the first
/// of its ways in that applies (the engine's send.rs `way_in`). Typing can still find no tab and
/// go another way, as the send then says.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Way {
    /// Typed into its tab or pane in this terminal: Ghostty, iTerm2, Terminal, Rex, tmux.
    Typed { app: String },
    /// Pasted into its background job by Claude Code's background service.
    Background,
    /// A message from Codealong on Claude Code's socket for messages between sessions.
    Message,
    /// It isn't running: a new tab in this terminal resumes it with the prompt.
    Resume { app: String },
    /// A Claude app session that isn't running: the app opens it with the prompt on the clipboard.
    ClaudeApp,
    /// A turn the Codex app starts, or, when it can't, the thread opens with the prompt filled in.
    CodexApp,
    /// Posted to OpenCode's service.
    Opencode,
    /// Nothing takes a prompt from outside: the app comes forward with it on the clipboard.
    Antigravity,
    /// Nothing takes a prompt from outside the Cursor app: it comes forward on the chat with it
    /// on the clipboard. Only a device that knows Cursor (`proto::CURSOR`) sees one of its chats
    /// to ask.
    Cursor,
    /// Sent to Aside Daemon through the `aside` CLI (`resume`, `queue`, or `steer`). Only a
    /// device that knows Aside (`proto::ASIDE`) sees one of its sessions to ask.
    Aside,
}

// ---- side conversations (`side-ask`, `side-get`, `side-past`, `Msg::Side`) ----

pub use crate::side::{Side, SideKept, SideTurn};

// ---- bots (`bot-conversation`, `bot-send`, `bot-answer`, `bot-pause`, `bot-fresh`, `FeedMsg::bots`) ----

pub use crate::bots::{BotAsk, BotCard, BotChanged, BotConversation, BotEnded, BotEntry, BotEntryKind, BotPast, BotSent, BotStatusLine};

// ---- starting a session (`start-options`, `start`) ----

/// Where a new session runs.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "kebab-case")]
pub enum Place {
    /// A new terminal window running the account's command.
    Terminal,
    /// Started without anything coming forward: Claude Code's background service (`--bg`), with
    /// no terminal, where `attach` opens one later; for a harness with no background service of
    /// its own, a terminal opened behind your windows.
    Background,
    /// The Claude app's new-session page, with the folder and prompt filled in.
    ClaudeApp,
    /// A new thread in the Codex app, with the folder and prompt filled in.
    CodexApp,
    /// In Codealong itself, through the account's Agent Client Protocol adapter (acp.rs).
    Codealong,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ModelOption {
    /// What `--model` gets.
    pub id: String,
    pub label: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PlaceOption {
    pub place: Place,
    /// The app's name, the way buttons say it: Ghostty, Claude app, Codex app.
    pub label: String,
    /// For `Background`: the account's harness has no background service of its own, so the
    /// session starts in a terminal opened behind your windows. False where the Mac runs such a
    /// session in tmux with no tab instead, as Linux does.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub behind: bool,
    /// For `Background`: it goes under the harness's own background service (Claude Code's).
    /// Missing from Macs before 2026-10-23.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub service: bool,
    /// The repos' main checkouts on the device's board that a session started here moves out of
    /// into a worktree of its own before it changes anything (Claude Code's background jobs),
    /// so it can start in one that holds other work without joining it. Missing from Macs
    /// before 2026-11-16, whose sessions start where new work goes as for any other place.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub isolates_in: Vec<String>,
}

/// An account as the new-session sheet offers it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct StartAccount {
    pub name: String,
    pub harness: Harness,
    /// Where this account can start a session, the usual place first: the one its `start`
    /// setting names, when it has one.
    pub places: Vec<PlaceOption>,
    /// The place its `start` setting names. A start goes there rather than where the last
    /// one went.
    pub chosen: Option<Place>,
    /// Why there's nowhere, when `places` is empty.
    pub unavailable: Option<String>,
    /// The model a session starts on without `--model`: the account's settings.json `model`.
    pub default_model: Option<String>,
    /// The effort level a start without `--effort` resolves to: the account's own `effort`,
    /// else `[harnesses.<harness>] effort`, else the harness's own config (`settings.json`'s
    /// `effortLevel`, `config.toml`'s `model_reasoning_effort`). Missing from Macs before 2026-12-06.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional = nullable))]
    pub default_effort: Option<String>,
    /// Where `default_effort` comes from: `"account"` (`[[accounts]] effort`), `"harness"`
    /// (`[harnesses.<harness>] effort`), or `"native"` (the harness's own config file).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional = nullable))]
    pub default_effort_from: Option<String>,
    /// Kept for peers of older builds that read `preferred` on `StartAccount`.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub preferred: bool,
    /// The models a start on its command line can ask for, as the harness takes them; none when
    /// it takes none, or from a device that lists only Claude Code's (`claude_models`).
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub models: Vec<ModelOption>,
    /// The effort levels a start on its command line can ask for, lowest first.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub efforts: Vec<ModelOption>,
    /// Its command line makes a new worktree for a session when asked.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub worktree: bool,
    /// Codealong itself can make a new worktree for a session on this device when the harness or
    /// place doesn't (`worktree.rs`). Missing from Macs before 2026-11-20.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub codealong_worktree: bool,
    /// Of `places`, where one of its sessions that isn't running can go on (`ResumeIn`), in the
    /// same order. Missing from devices before 2026-10-06, which resume one only in a terminal.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub resumes: Vec<Place>,
    /// Its running sessions that Codealong types into can be switched to another of `models`
    /// (`session-model`); those Codealong runs can be, whatever their harness. Missing from Macs
    /// before 2026-10-06.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub switches_model: bool,
    /// Its running sessions that Codealong types into can be switched to another of `efforts`
    /// (`session-effort`); those Codealong runs can be where their agent offers the level.
    /// Missing from Macs before 2026-10-14.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub switches_effort: bool,
    /// Its harness takes those switches typed while a turn runs, for the turn's next step, where
    /// others wait for the turn to end (`session-model`, `session-effort`). Missing from Macs
    /// before 2026-11-10, which switch a session only between turns.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub switches_mid_turn: bool,
    /// Its sessions that go on in its app (`Way::CodexApp`) can be switched to another of
    /// `models` and `efforts` there, running or not, from their next turn (`session-model`,
    /// `session-effort`). Missing from Macs before 2026-10-17.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub switches_in_app: bool,
    /// Where Auto and routing groups pass over this account for one with more room (1 to 100
    /// percent); None is 90%. Missing from Macs before 2026-10-14.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage_cap: Option<u8>,
    /// The room (percent) below `usage_cap` that Auto and routing groups leave for the sessions
    /// already running on it (`[routing] buffer`); None is 5. Missing from Macs before 2026-10-19.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub buffer: Option<u8>,
}

/// A model group from `[[routing.groups]]` that starts and reviews can pick in place of one
/// account.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct RoutingGroup {
    pub name: String,
    pub strategy: String,
    pub members: Vec<GroupMember>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct GroupMember {
    pub account: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub model: String,
    /// The effort level its sessions start at; empty for the account's own. Missing from Macs
    /// before 2026-10-19.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub effort: String,
}

/// Where a session that isn't running goes on, and on what: a place its account starts sessions
/// in (`StartAccount::resumes`), with the model and effort where that place takes them, as a
/// start's are (`StartSpec`). None of them is the account's own.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ResumeIn {
    pub place: Place,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
}

impl Default for ResumeIn {
    /// A new terminal, on the account's own model: how a session went on before there was a choice.
    fn default() -> ResumeIn {
        ResumeIn { place: Place::Terminal, model: None, effort: None }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct StartOptions {
    /// In config order.
    pub accounts: Vec<StartAccount>,
    /// Folders the Codex app has as projects. A thread started anywhere else adds one.
    pub codex_projects: Vec<String>,
    /// The models a Claude Code start in the terminal can ask for.
    pub claude_models: Vec<ModelOption>,
    /// The effort levels a Claude Code start can ask for, as `--effort` takes them. Missing from
    /// devices that don't know `effort` yet, which start on the account's own.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub claude_efforts: Vec<ModelOption>,
    /// Model groups (`[[routing.groups]]` in config.toml) that starts and reviews can pick.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<RoutingGroup>,
    /// The group Auto starts from (`[routing] auto`), when one is set.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub auto_group: String,
    /// The group Auto starts from in a project, by the project's name, over `auto_group` there
    /// (`[[projects]] default`). Missing from devices that don't know it, whose Auto goes by
    /// `auto_group` everywhere.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub project_defaults: std::collections::BTreeMap<String, String>,
}

/// What the sheet asks for.
#[derive(Serialize, Deserialize, Clone, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct StartSpec {
    pub lane_id: String,
    pub account: String,
    pub place: Place,
    #[serde(default)]
    pub prompt: String,
    /// `--model` for a terminal start; None starts on the account's default.
    #[serde(default)]
    pub model: Option<String>,
    /// `--effort` for a Claude Code start; None starts on the account's own (settings.json's
    /// `effortLevel`, or the model's).
    #[serde(default)]
    pub effort: Option<String>,
    /// A terminal start in a new worktree Claude Code makes (`--worktree`). The apps have
    /// their own worktree choice on their new-session pages.
    #[serde(default)]
    pub worktree: bool,
    /// The todos this session is for, which it's linked to once it starts: one, or several
    /// started together on one prompt. Older windows and commands send one as `todo`.
    #[serde(default, alias = "todo", deserialize_with = "one_or_more")]
    pub todos: Vec<String>,
    /// The session that asked for it, by key: `codealong start` run by an agent. The new session
    /// is marked as started by it (`Session::origin`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// It's a helper of `from` (`codealong start --helper`): it works for that session's agent,
    /// not for you (`Session::helper`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub helper: bool,
    /// A helper whose `from` is told when its turn ends or it waits on its user
    /// (`codealong start --helper --report`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub report: bool,
}

/// A list of todo ids, or the one id (or null) that `todo` held.
fn one_or_more<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Ids {
        One(String),
        More(Vec<String>),
    }
    Ok(match Option::<Ids>::deserialize(d)? {
        None => Vec::new(),
        Some(Ids::One(id)) => vec![id],
        Some(Ids::More(ids)) => ids,
    })
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Started {
    /// The new session's key when Codealong chose its ID, so the board can select it as soon
    /// as it shows.
    pub key: Option<String>,
    /// What to do next, when the app is waiting on you.
    pub message: Option<String>,
}

impl Place {
    pub const ALL: [Place; 5] = [Place::Terminal, Place::Background, Place::ClaudeApp, Place::CodexApp, Place::Codealong];

    /// As config.toml and the command line write it.
    pub fn word(self) -> &'static str {
        match self {
            Place::Terminal => "terminal",
            Place::Background => "background",
            Place::ClaudeApp => "claude-app",
            Place::CodexApp => "codex-app",
            Place::Codealong => "codealong",
        }
    }

    pub fn from_word(w: &str) -> Option<Place> {
        Place::ALL.into_iter().find(|p| p.word() == w.trim())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_reads_back_what_it_wrote() {
        let page = Page {
            items: vec![
                Item { at: 1, kind: "you".into(), text: "Fix the build".into(), from: None, from_key: None, from_side: None, fyi: false, glance: None, id: None, input: None, output: None, failed: false, withdrawn: false, stop: false, questions: Vec::new(), answers: Default::default(), link: None, sent: None, earlier: false, cursor: 0, n: 0 },
                Item { at: 2, kind: "tool".into(), text: "Bash · `cargo test`".into(), from: None, from_key: None, from_side: None, fyi: false, glance: None, id: Some("t1".into()), input: Some("cargo test".into()), output: Some("ok".into()), failed: false, withdrawn: false, stop: false, questions: vec![Question { question: "Which?".into(), header: None, options: vec![Choice { label: "This".into(), description: None, recommended: false }], multi_select: false, form: None }], answers: [("Which?".to_string(), vec!["This".to_string()])].into(), link: Some(Link { url: "https://claude.ai/artifact/Vuaw".into(), title: "Dashboard".into(), note: None }), sent: Some(SentFiles { files: vec!["/Users/me/app/shot.png".into()], caption: Some("Before and after".into()) }), earlier: true, cursor: 120, n: 1 },
                Item { at: 3, kind: "peer".into(), text: "Which test fails?\n\nThe parser's, I think.".into(), from: Some("Review the parser".into()), from_key: Some("claude:work:parser".into()), from_side: None, fyi: true, glance: None, id: None, input: None, output: None, failed: false, withdrawn: false, stop: false, questions: Vec::new(), answers: Default::default(), link: None, sent: None, earlier: false, cursor: 300, n: 0 },
                Item {
                    at: 5,
                    kind: "codealong".into(),
                    text: "About your helpers:\n- “Check staging” (claude:work:k) ended its turn.".into(),
                    from: None,
                    from_key: None,
                    from_side: None, fyi: false,
                    glance: Some(crate::glance::Glance {
                        about: crate::glance::About::Helper,
                        pr: Some(crate::glance::Pr { number: 7, title: "Add teams".into(), url: Some("https://github.com/acme/web/pull/7".into()) }),
                        parts: vec![crate::glance::Part { session: Some(crate::glance::Named { key: "claude:work:k".into(), title: "Check staging".into() }), line: "ended its turn".into(), ..Default::default() }],
                        ..Default::default()
                    }),
                    id: None,
                    input: None,
                    output: None,
                    failed: false,
                    withdrawn: false,
                    stop: false,
                    questions: Vec::new(),
                    answers: Default::default(),
                    link: None,
                    sent: None,
                    earlier: false,
                    cursor: 380,
                    n: 0,
                },
                Item { at: 4, kind: "note".into(), text: "Stopped from Codealong (your phone)".into(), from: None, from_key: None, from_side: None, fyi: false, glance: None, id: None, input: None, output: None, failed: false, withdrawn: false, stop: true, questions: Vec::new(), answers: Default::default(), link: None, sent: None, earlier: false, cursor: 360, n: 0 },
            ],
            before: Some(0),
            after: 400,
        };
        let back: Page = serde_json::from_value(serde_json::to_value(&page).unwrap()).unwrap();
        assert_eq!(back, page);
        let json = serde_json::to_string(&page).unwrap();
        assert!(json.contains(r#""before":0"#) && !json.contains("\"input\":null") && !json.contains("\"from\":null"), "{json}");
        assert!(json.contains(r#""fromKey":"claude:work:parser""#) && json.contains(r#""about":"helper""#) && !json.contains("\"glance\":null"), "{json}");
        assert!(json.matches(r#""earlier":true"#).count() == 1 && !json.contains(r#""earlier":false"#), "{json}");
        assert_eq!(serde_json::to_value(Answer::Allow).unwrap(), "allow");
    }

    /// Each request's params write what its makers wrote before they were typed, and read what
    /// any device sends, older ones included.
    #[test]
    fn requests_carry_what_they_always_did() {
        use serde_json::json;
        fn v(p: impl Serialize) -> serde_json::Value {
            serde_json::to_value(p).unwrap()
        }
        let key = || "claude:claude:abc".to_string();
        assert_eq!(v(&params::Session::default()), json!({}));
        assert_eq!(v(&params::Session { key: key() }), json!({ "key": "claude:claude:abc" }));
        assert_eq!(v(&params::Page { key: String::new(), before: None }), json!({ "before": null }));
        assert_eq!(v(&params::Page { key: key(), before: Some(120) }), json!({ "key": "claude:claude:abc", "before": 120 }));
        assert_eq!(v(&params::Newer { key: key(), after: 400 }), json!({ "key": "claude:claude:abc", "after": 400 }));
        let answer = params::Answer { key: String::new(), id: "t1".into(), answer: Some(Answer::Deny), answers: None, message: None };
        assert_eq!(v(&answer), json!({ "id": "t1", "answer": "deny", "answers": null }));
        let saying = params::Answer { message: Some("Explain it first".into()), ..answer.clone() };
        assert_eq!(v(&saying), json!({ "id": "t1", "answer": "deny", "answers": null, "message": "Explain it first" }));
        let picks = params::Answer { answers: Some(json!({ "Which?": "This" })), answer: Some(Answer::Allow), ..answer };
        assert_eq!(v(&picks), json!({ "id": "t1", "answer": "allow", "answers": { "Which?": "This" } }));
        assert_eq!(v(&params::Send { key: String::new(), text: "hi".into(), now: false, fyi: false, side: String::new() }), json!({ "text": "hi", "now": false }));
        assert_eq!(v(&params::Send { text: "hi".into(), fyi: true, ..Default::default() }), json!({ "text": "hi", "now": false, "fyi": true }));
        // Only a side conversation's copy hands on a secret; a Mac from before reads it as any send.
        assert_eq!(v(&params::Send { text: "hi".into(), side: "5ec7e7".into(), ..Default::default() }), json!({ "text": "hi", "now": false, "side": "5ec7e7" }));
        assert_eq!(v(&params::Archive { key: key(), archived: false }), json!({ "key": "claude:claude:abc", "archived": false }));
        assert_eq!(v(&params::Rename { key: String::new(), name: "Fix it".into() }), json!({ "name": "Fix it" }));
        assert_eq!(v(&params::Fork { key: String::new(), prompt: String::new(), side: None }), json!({ "prompt": "" }));
        assert_eq!(v(&params::Fork { key: String::new(), prompt: "Do it".into(), side: Some("1793-4".into()) }), json!({ "prompt": "Do it", "side": "1793-4" }));
        assert_eq!(v(&params::Edit { key: key(), cursor: 18342, prompt: "Test it".into() }), json!({ "key": "claude:claude:abc", "cursor": 18342, "prompt": "Test it" }));
        let background = ResumeIn { place: Place::Background, model: Some("opus".into()), effort: None };
        assert_eq!(v(&params::Resume { key: key(), resume: background, prompt: String::new() }), json!({ "key": "claude:claude:abc", "resume": { "place": "background", "model": "opus", "effort": null }, "prompt": "" }));
        assert_eq!(serde_json::from_value::<params::Resume>(json!({ "resume": { "place": "codealong" } })).unwrap().resume, ResumeIn { place: Place::Codealong, model: None, effort: None });
        assert_eq!(v(&params::Model { key: String::new(), model: "haiku".into() }), json!({ "model": "haiku" }));
        assert_eq!(v(&params::Effort { key: String::new(), effort: "high".into() }), json!({ "effort": "high" }));
        // Without a place it goes on in a terminal, as a send to it does.
        assert_eq!(serde_json::from_value::<params::Resume>(json!({ "prompt": "go on" })).unwrap().resume, ResumeIn::default());
        assert_eq!(v(&params::Keys { keys: vec![key()] }), json!({ "keys": ["claude:claude:abc"] }));
        // A window's own question carried no key before a side conversation could be asked from
        // another device.
        assert_eq!(v(&params::Side { key: String::new(), text: "Why a queue?".into(), from: None, seen: false, now: false }), json!({ "text": "Why a queue?" }));
        // A question asked as one is read names it, which a device of a build before leaves alone.
        assert_eq!(v(&params::Side { key: String::new(), text: "And then?".into(), from: Some("7-1".into()), seen: false, now: false }), json!({ "text": "And then?", "from": "7-1" }));
        assert_eq!(v(&params::Side { key: String::new(), text: "Wait".into(), from: None, seen: false, now: true }), json!({ "text": "Wait", "now": true }));
        assert_eq!(v(&params::SideStop { key: key(), from: None }), json!({ "key": "claude:claude:abc" }));
        assert_eq!(v(&params::SideTurnAct { key: key(), id: "t-2".into() }), json!({ "key": "claude:claude:abc", "id": "t-2" }));
        assert_eq!(v(&params::SideForget { key: key(), id: "7-1".into() }), json!({ "key": "claude:claude:abc", "id": "7-1" }));
        assert_eq!(v(&params::Search { words: vec!["webhook".into()], limit: None }), json!({ "words": ["webhook"] }));
        assert_eq!(v(&params::Search { words: vec!["webhook".into()], limit: Some(1000) }), json!({ "words": ["webhook"], "limit": 1000 }));
        assert_eq!(serde_json::from_value::<params::Search>(json!({ "words": ["webhook"] })).unwrap(), params::Search { words: vec!["webhook".into()], limit: None });
        assert_eq!(v(&params::Route { project: "All projects".into(), text: "fix it".into() }), json!({ "project": "All projects", "text": "fix it" }));
        let spec = StartSpec { lane_id: "/r/app".into(), account: "claude".into(), place: Place::Terminal, prompt: String::new(), model: None, effort: None, worktree: false, todos: vec![], from: None, helper: false, report: false };
        assert_eq!(v(&params::Start { spec }), json!({ "spec": { "laneId": "/r/app", "account": "claude", "place": "terminal", "prompt": "", "model": null, "effort": null, "worktree": false, "todos": [] } }));
        let pick = params::StartPick { repo: "acme/app".into(), account: "auto".into(), place: Some(Place::Background), ..Default::default() };
        assert_eq!(v(&pick), json!({ "repo": "acme/app", "account": "auto", "place": "background", "model": null, "effort": null }));
        assert_eq!(serde_json::from_value::<params::StartPick>(json!({ "folder": "~/app", "account": "claude" })).unwrap(), params::StartPick { folder: "~/app".into(), account: "claude".into(), ..Default::default() });
        // What an older device leaves out reads as empty, an archive as one.
        let read = |j: serde_json::Value| (serde_json::from_value::<params::Answer>(j.clone()).unwrap(), serde_json::from_value::<params::Archive>(j).unwrap());
        let (answer, archive) = read(json!({ "key": "claude:claude:abc" }));
        assert_eq!((answer.answer, answer.answers, archive.archived), (None, None, true));
        assert_eq!(serde_json::from_value::<params::Send>(json!({ "key": "k", "text": "hi" })).unwrap().now, false);
        // A bot is named by `bot`, never `key`, which names a session wherever a device reads it.
        assert_eq!(v(&params::BotPage { bot: "b-1".into(), before: None, limit: 120 }), json!({ "bot": "b-1", "limit": 120 }));
        assert_eq!(v(&params::BotPage { bot: "b-1".into(), before: Some(40), limit: 20 }), json!({ "bot": "b-1", "before": 40, "limit": 20 }));
        assert_eq!(serde_json::from_value::<params::BotPage>(json!({ "bot": "security" })).unwrap(), params::BotPage { bot: "security".into(), before: None, limit: 0 });
        assert_eq!(v(&params::BotSend { bot: "b-1".into(), text: "Look at #7".into() }), json!({ "bot": "b-1", "text": "Look at #7" }));
        assert_eq!(v(&params::BotAnswer { bot: "b-1".into(), at: 1_797_000_000_000, text: "Pin v4".into(), ..Default::default() }), json!({ "bot": "b-1", "at": 1_797_000_000_000i64, "text": "Pin v4" }));
        assert_eq!(v(&params::BotPause { bot: "b-1".into(), paused: true }), json!({ "bot": "b-1", "paused": true }));
        assert_eq!(v(&params::BotFresh { bot: "b-1".into() }), json!({ "bot": "b-1" }));
    }

    /// The requests about bots read for any linked device, and write only with remote control on:
    /// what's written to one drives its session, as pausing it and starting it afresh do.
    #[test]
    fn a_bots_conversation_is_read_and_writing_to_it_is_control() {
        assert_eq!(reach(BOT_CONVERSATION), Some(Reach::Read));
        assert_eq!(reach(BOT_SEND), Some(Reach::Control));
        assert_eq!(reach(BOT_ANSWER), Some(Reach::Control));
        assert_eq!(reach(BOT_PAUSE), Some(Reach::Control));
        assert_eq!(reach(BOT_FRESH), Some(Reach::Control));
        let mut names: Vec<&str> = REQUESTS.iter().map(|(m, _)| *m).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), REQUESTS.len(), "a request is listed once");
    }

}

// ---- the quick panel: what was said, and where typed text goes ----

/// A session whose text has every word.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Hit {
    pub key: String,
    /// The message that matched best, cut to a line around the first match.
    pub snippet: String,
    /// You wrote it; otherwise the agent did.
    pub you: bool,
    pub at: i64,
    /// How well that message matched (the engine's `search::match_score`): higher is better.
    /// Devices of earlier builds don't send it.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub score: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Found {
    pub hits: Vec<Hit>,
    /// Still reading sessions for the first time, so more may match soon.
    pub building: bool,
    /// Searching text is turned off (`days = 0`).
    pub off: bool,
}


// Routing, as the Mac's route.rs reads it from Jev.

/// What Jev thinks you want done with what you typed.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "RouteAction"))]
#[serde(rename_all = "lowercase")]
pub enum Action {
    /// Send it to a session that's already going.
    Send,
    /// Start a new session with it.
    Start,
    /// It's a search: for a session to open, or, with `no_session` likelier than any session,
    /// for something else a search finds by its words (a PR, an older session).
    Find,
    /// Keep it as a todo.
    Todo,
}

impl Action {
    pub fn key(self) -> &'static str {
        match self {
            Action::Send => "send",
            Action::Start => "start",
            Action::Find => "find",
            Action::Todo => "todo",
        }
    }
    pub const ALL: [Action; 4] = [Action::Send, Action::Start, Action::Find, Action::Todo];
}

/// One option Jev weighed, with its probability.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Pick {
    pub id: String,
    pub p: f64,
}

/// An account and model Jev suggests starting with (`Route::agents`), with its probability.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AgentPick {
    pub account: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub p: f64,
}

/// A service the work needs that the device's agents reach through an MCP server or connector
/// (Gmail, Slack, Figma…), with the accounts connected to it (`Route::needs`).
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct NeedPick {
    /// As an account's harness names it.
    pub name: String,
    /// The accounts that can start a session and reach it: the one Auto would pick of them
    /// first, then the rest in config order.
    pub accounts: Vec<String>,
    /// The model Auto would start the first on, where its routing group names one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub p: f64,
}

/// A repo's latest starts from the quick panel: how many went into a new worktree, of how many.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct Habit {
    pub new: usize,
    pub of: usize,
}

/// The suggestion, with the runners-up, for the panel to show.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Route {
    pub action: Action,
    /// How likely each action is, most likely first.
    pub actions: Vec<(Action, f64)>,
    /// Session keys, most likely first; those Jev gives any real chance, for ranking the search.
    pub sessions: Vec<Pick>,
    /// How likely it is that no listed session is meant.
    pub no_session: f64,
    /// Worktrees (lane ids), most likely first; the top ones only.
    pub lanes: Vec<Pick>,
    /// How likely it is that the work belongs in none of the worktrees: a question about
    /// nothing in them, for a chat in no project. Macs of earlier builds don't send it.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub no_repo: f64,
    /// Repos, the worktrees' probabilities added up: which repo is clearer than which worktree.
    pub repos: Vec<Pick>,
    /// How likely it is that new work wants a worktree of its own: Jev's answer weighed by how
    /// you've started work in the likeliest repo (the engine's starts.rs).
    pub own_worktree: f64,
    /// Jev's answer before that. Macs of earlier builds don't send it.
    #[serde(default)]
    pub own_worktree_asked: f64,
    /// Your latest starts in that repo.
    #[serde(default)]
    pub habit: Habit,
    /// A live session that may already be doing this work, when Jev thinks one is.
    pub duplicate: Option<Pick>,
    /// The accounts and models Jev suggests starting with, when `[routing] prompt` asks it, most
    /// likely first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub agents: Vec<AgentPick>,
    /// The suggested agents for each offered project with its own `routing_prompt` (an empty list
    /// means that project's rules picked `default`, overriding any global `agents`). Macs of
    /// earlier builds don't send it.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub project_agents: std::collections::BTreeMap<String, Vec<AgentPick>>,
    /// The service the work needs, when Jev is sure enough of one and the accounts don't all
    /// reach the same ones: new work starts on an account that reaches it. Macs of earlier builds
    /// don't send it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub needs: Option<NeedPick>,
    /// The versioned model that answered, such as `jev-1.13.0`.
    pub model: String,
    pub ms: u64,
    pub input_tokens: u64,
}

