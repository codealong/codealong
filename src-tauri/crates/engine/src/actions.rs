//! What a device does about its sessions and worktrees when asked, in one table (`REQUESTS`):
//! each request's name (what one device asks another: codealong-peer's `api`), what it does on
//! this device, how it crosses to another, and, for those that need someone at the Mac a session
//! or worktree is on, why another device can't ask for it. A window's command goes through
//! `run`, which does it here or asks the device that the session, the worktree or the command
//! names (`On`); a linked device's request goes through `answer`, which does it here; and the
//! `codealong` command's goes through `run_as` (the server's socket, server.rs) or, with no
//! server, `local`. So a request does the same whether a window here, another Mac, a phone or
//! the command asks. Who may ask for it from elsewhere is `api::REQUESTS`'s to say, once, and
//! what the command may not ask for is each request's `command` here.

use std::collections::BTreeMap;
use std::time::Duration;

use codealong_peer::api::{self, Reach};
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{json, Value};

use crate::bots::Heard;
use crate::engine::Handle;
use crate::peers::{NoAnswer, Peers};
use crate::stops::Stop;
use crate::util::{now_ms, words};
use crate::{acp, config, harness, peerfeed, send, stops, transcript};
pub use codealong_core::from::From;
pub use asker::{Asker, Caller};
mod aside;
mod asker;
pub(crate) mod bots;
pub(crate) mod calls;
mod device;
mod done;
mod files;
mod lifecycle;
pub(crate) mod linked;
mod prompts;
mod session;
mod terminals;
mod todos;

pub(crate) use prompts::{is_command_allow, send_live_bot};
pub(crate) use bots::WITHOUT_UPDATES;
pub(crate) use terminals::FROM_A_MAC as TERMINALS_FROM_A_MAC;
use device::*;
use done::*;
use files::*;
use lifecycle::*;
use prompts::*;
use session::*;

pub use device::{fetched_image, image_from, kept_picture, picture_from};
pub(crate) use device::image_to_send;
pub(crate) use linked::{answers_to, send_let_out, LET_OUT};
pub use files::{pull, Present, Pulled, PRESENT};
pub(crate) use files::for_a_teammate;
#[cfg(test)]
pub(crate) use files::pull_to;
pub use done::{clean_up_archived, end_after_turn};
pub(crate) use done::done_after_close;
pub(crate) use lifecycle::{archive_moved, ensure_fork_not_blocked, hand_over, hand_over_leg, labels_follow};
pub(crate) use session::{move_place, routed, ONLY_YOU_MAKE_LOUD};
pub(crate) use prompts::{sender_of, sent_after};
#[cfg(test)]
pub(crate) use prompts::sent_after_with;

/// What only happens on the device a session runs on: another device can't ask for them, so
/// they have names here but none in `api`.
pub const FORK_TERMINAL: &str = "session-fork-terminal";
pub const MOVE: &str = "session-move";
pub const HANDOFF: &str = "session-handoff";
pub const READ_ASK: &str = "session-read-ask";
pub const CLOSE: &str = "session-close";
pub const OPEN: &str = "open-target";
pub const PREVIEW: &str = "worktree-preview";
pub const REUSABLE: &str = "worktree-reusable";
pub const LISTEN: &str = api::SESSION_LISTEN;
pub const HEARING: &str = "hearing";
pub const MEETING: &str = "meeting";
pub const LISTEN_NOW: &str = "listen-now";
pub const CALENDAR: &str = "calendar";
/// A session's own agent marking the turn it's taking seen (`codealong session seen me`), which
/// no other device runs.
pub const AGENT_SEEN: &str = "session-agent-seen";
/// Says a session's work is urgent, or no longer is, by its own agent's word (session.rs
/// `agent_urgent`). Yours is `api::SESSION_URGENT`.
pub const AGENT_URGENT: &str = "session-agent-urgent";
/// Archiving or unarchiving one or more idle sessions from the `codealong` command
/// (`codealong session archive`), on this machine alone, with one Undo toast for the batch.
pub const AGENT_ARCHIVE: &str = "session-agent-archive";
/// Deleting a session for good (actions/done.rs `delete`): from a window on its own machine, once
/// its user has said so, and never from the command.
pub const DELETE: &str = "session-delete";
/// Moves a session to another place (Codealong, terminal, background, app) on this machine.
pub const SWITCH_PLACE: &str = "session-place";

/// What each request carries: those another device can make, as codealong-peer has them, and
/// those that stay on their Mac, as a window writes them.
pub mod params {
    use serde::{Deserialize, Serialize};

    pub use codealong_peer::api::params::*;

    #[derive(Serialize, Deserialize)]
    pub struct LedgerReport {
        pub days: u32,
        pub account: Option<String>,
        pub analytics: bool,
    }

    /// `session-move`: another account (same harness or cross-provider) it goes on under, or the
    /// worktree it goes on in, by its lane's id (Codealong's chats for a new chat).
    #[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
    #[serde(default)]
    pub struct Move {
        pub account: String,
        #[serde(skip_serializing_if = "String::is_empty")]
        pub lane: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub model: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub effort: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub place: Option<crate::start::Place>,
        #[serde(skip_serializing_if = "String::is_empty")]
        pub prompt: String,
        /// Keep the original session running and unarchived (non-destructive handoff copy).
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        pub keep: bool,
    }

    /// `session-handoff`: hand off a session to another account/provider (`handoff.rs`).
    pub use crate::handoff::HandoffParams as Handoff;

    /// `session-read-ask`: whether the session running the command may read the session named,
    /// and with `ask`, its ask to when a boundary group keeps it from it (letout.rs).
    #[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
    #[serde(default)]
    pub struct ReadAsk {
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        pub ask: bool,
    }

    /// `session-place`: the place to move the session to (`start::switch_place`). One that's busy
    /// moves once it's free with `later` (placemove.rs), or with `stop`, now, stopped first.
    #[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
    pub struct Place {
        pub place: crate::start::Place,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pub later: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pub stop: bool,
    }

    /// `open-target`: one of a worktree's open targets, as the board lists them.
    #[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
    #[serde(default)]
    pub struct Open {
        pub target: String,
    }

    /// `session-agent-seen`: what the turn came to, in a sentence, for the user who didn't see it.
    #[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
    #[serde(default)]
    pub struct AgentSeen {
        #[serde(skip_serializing_if = "Option::is_none")]
        pub note: Option<String>,
    }

    /// `session-agent-urgent`: whether the session's work is urgent, and why.
    #[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
    #[serde(default)]
    pub struct AgentUrgent {
        pub urgent: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub note: Option<String>,
    }

    /// `session-agent-archive`: archive (`archived: true`) or unarchive (`false`) sessions by key.
    #[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
    #[serde(default)]
    pub struct AgentArchive {
        pub keys: Vec<String>,
        pub archived: bool,
    }

    impl Default for AgentArchive {
        fn default() -> AgentArchive {
            AgentArchive { keys: Vec::new(), archived: true }
        }
    }

    /// `session-delete`: stops work under way (`stop`) and deletes the session for good, along
    /// with the helpers named in `delete_helpers` (finished, already archived, or unfinished).
    /// Unfinished helpers in `keep_helpers` (and any not named) become sessions of your own;
    /// finished ones not in `delete_helpers` are archived; already-archived ones stay archived.
    #[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
    #[serde(default, rename_all = "camelCase")]
    pub struct Delete {
        pub stop: bool,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        pub delete_helpers: Vec<String>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        pub keep_helpers: Vec<String>,
    }

    /// `worktree-preview`: what changes in its preview, and what stays.
    pub use crate::previews::Change as Preview;

    /// `worktree-reusable`.
    #[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
    #[serde(default)]
    pub struct Reusable {
        pub on: bool,
    }

    /// `session-listen`: has the session listen to what `ask` names (listen.rs), or with `on`
    /// false ends its listening.
    #[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
    #[serde(default)]
    pub struct Listen {
        pub on: bool,
        pub ask: crate::listen::Ask,
        /// The Mac that asked, by its short id, as the connection it asked on says (peers.rs
        /// `answer`): its ear is the one the session hears with (farear.rs). Empty when asked here.
        #[serde(skip_serializing_if = "String::is_empty")]
        pub device: String,
        /// With `on` false, the one listening to end, by its id: a phone ends one it was apart
        /// from, and its session can have begun another since. Empty for whichever it has.
        #[serde(skip_serializing_if = "String::is_empty")]
        pub listening: String,
    }

    /// `ear-start`: hears for listening `listening` of session `key` on the Mac that asks
    /// (`device`, as for `Listen`), with this Mac's ear as it was lent for it (farear.rs), `hints`
    /// the words likely to be said.
    #[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
    #[serde(default)]
    pub struct EarStart {
        pub listening: String,
        pub key: String,
        pub hints: Vec<String>,
        #[serde(skip_serializing_if = "String::is_empty")]
        pub device: String,
    }

    /// `ear-stop`: stops hearing for listening `listening` of the Mac that asks (`device`), and
    /// with `done` forgets the ear was lent for it.
    #[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
    #[serde(default)]
    pub struct EarStop {
        pub listening: String,
        pub done: bool,
        #[serde(skip_serializing_if = "String::is_empty")]
        pub device: String,
    }

    /// `meeting`: takes the meeting on offer (meetings.rs), by its id, with a session that
    /// listens as `role`; or with `take` false passes on it.
    #[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
    #[serde(default)]
    pub struct Meeting {
        pub id: String,
        pub take: bool,
        pub role: crate::listen::Role,
    }

    /// `listen-now`: has Codealong hear a meeting from this moment, with a session started for
    /// it (meetings.rs `now`). `meeting` is the one in your calendar it is, by its id, when one
    /// is going on and you said it's that one; `lane` the worktree its session starts in, or
    /// empty for a chat of its own; `ask` what to hear and make of it, its `prompt` what you
    /// typed.
    #[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
    #[serde(default)]
    pub struct ListenNow {
        pub meeting: Option<String>,
        pub lane: String,
        pub ask: crate::listen::Ask,
    }
}

/// Which device a request goes to.
#[derive(Clone, Copy, Debug)]
pub enum On<'a> {
    /// The one a session's key or a worktree's lane id names: another device's start with its
    /// part (`peerfeed::split_remote`), and that device knows them by the rest.
    Key(&'a str),
    /// A device by its short id, or this one with none, for a request about no one session or
    /// worktree.
    Device(Option<&'a str>),
}

impl<'a> On<'a> {
    /// The other device it goes to (none for this one), and what that device calls the session
    /// or worktree (empty for none).
    fn split(self) -> (Option<&'a str>, &'a str) {
        match self {
            On::Key(key) => match peerfeed::split_remote(key) {
                Some((device, own)) => (Some(device), own),
                None => (None, key),
            },
            On::Device(device) => (device, ""),
        }
    }
}

/// A request as a function gets it: `key` names the session or worktree on this device (empty
/// for a request about none), `params` the rest.
pub struct Call<'a> {
    pub key: &'a str,
    pub params: &'a Value,
    pub from: &'a From,
}

impl Call<'_> {
    /// The session it's about, for a request that must name one.
    fn session(&self) -> Result<&str, String> {
        Some(self.key).filter(|k| !k.is_empty()).ok_or_else(|| "The request names no session.".to_string())
    }

    /// Its params, as the request's type (`params`) reads them: what a maker left out reads as
    /// empty, and so do params left out altogether.
    fn read<T: DeserializeOwned>(&self) -> Result<T, String> {
        let none = json!({});
        let params = if self.params.is_null() { &none } else { self.params };
        T::deserialize(params).map_err(|e| format!("The request doesn't read: {e}"))
    }
}

struct Request {
    name: &'static str,
    /// Why another device can't ask for it; None when one can (`api::reach` says which).
    only_here: Option<&'static str>,
    /// Whether the `codealong` command may ask for it, with these params: why not, when it
    /// may not.
    command: fn(&Value) -> Result<(), String>,
    here: fn(&Handle, &Call) -> Result<Value, String>,
    /// What another device is asked, given the params and what it calls the session or worktree
    /// (empty for a request to a device): the params with that as their `key`, unless the
    /// request says otherwise.
    there: fn(Value, &str) -> Result<Value, String>,
    /// What another device's answer says here, given its short id: what it said, unless the
    /// request says otherwise.
    back: fn(Value, &str) -> Result<Value, String>,
    /// How long another device is given to answer, when not as long as its kind takes (`ask`).
    wait: Option<Duration>,
    /// Where its params carry a prompt, as a JSON pointer into what another device is asked: the
    /// images and files it refers to go there first (`carry_attachments`).
    prompt: Option<&'static str>,
    /// What's done instead when another device doesn't do it, given its short id, what it calls
    /// the session and why: it's from before the request, or doesn't let this device drive its
    /// agents. Its answer stands, unless this fails too.
    instead: Option<fn(&Handle, &Peers, &str, &str, &str) -> Result<Value, String>>,
    /// What another device must say it knows to be asked it with these params (codealong-peer's
    /// `proto::KNOWS`), and why one that doesn't isn't asked: it's from before them, and would do
    /// something else with them.
    knows: fn(&Value) -> Option<(&'static str, &'static str)>,
}

/// How long an image is given to go one way or the other, as a phone gives it (codealong-peer's
/// `client::IMAGE_WAIT`).
const IMAGE_WAIT: Duration = Duration::from_secs(60);

/// How long any other file is: a PDF or a log is often nearer `api::FILE_MAX_BYTES` than a picture is.
const FILE_WAIT: Duration = Duration::from_secs(180);

/// A request any linked device can make and the command too; each line says what differs.
const ANY: Request = Request { name: "", only_here: None, command: |_| Ok(()), here: |_, _| Ok(Value::Null), there: with_key, back: |v, _| Ok(v), wait: None, prompt: None, instead: None, knows: |_| None };

const REQUESTS: &[Request] = &[
    Request { name: api::HELPER_START, here: linked::start, prompt: Some("/spec/prompt"), back: started_back, knows: linked::requires, wait: Some(codealong_peer::client::START_WAIT), ..ANY },
    Request { name: api::AGENT_MESSAGE, here: linked::message, prompt: Some("/text"), knows: linked::requires, ..ANY },
    Request { name: api::SESSION_BOUNDARY, here: linked::boundary_of, ..ANY },
    Request { name: api::HELPER_DONE, here: linked::done, knows: linked::requires, wait: Some(Duration::from_secs(300)), ..ANY },
    Request { name: api::BOT_HOME, here: bot_home, command: bots::bot_is_yours, knows: |p| Some(crate::bots::home::knows(p)), wait: Some(Duration::from_secs(60)), ..ANY },
    Request { name: api::BOT_DESKTOP, here: linked::desktop, command: bots::bot_is_yours, prompt: Some("/text"), knows: linked::requires, wait: Some(Duration::from_secs(300)), ..ANY },
    Request { name: api::SESSION_PAGE, here: page, ..ANY },
    Request { name: api::SESSION_NEWER, here: newer, ..ANY },
    Request { name: api::SESSION_TOOL_OUTPUT, here: tool_output, ..ANY },
    Request { name: api::SESSION_PENDING, here: pending, ..ANY },
    Request { name: api::SESSION_WAY, here: way, ..ANY },
    Request { name: api::SESSION_STREAM, here: stream, ..ANY },
    // What a session's told carries the images it refers to, as what's sent it or started does.
    Request { name: api::SESSION_ANSWER, here: answer_call, command: deny_only, prompt: Some("/message"), knows: answer_knows, ..ANY },
    Request { name: api::SESSION_SEND, here: send_prompt, prompt: Some("/text"), ..ANY },
    Request { name: api::SESSION_CANCEL, here: cancel, ..ANY },
    Request { name: api::SESSION_STEER, here: steer, ..ANY },
    Request { name: api::SESSION_UNQUEUE, here: unqueue, ..ANY },
    Request { name: api::SESSION_DISCARD_HELD, here: discard_held, command: held_is_its_users, ..ANY },
    Request { name: api::SESSION_USE_HELD, here: use_held, command: held_is_its_users, ..ANY },
    Request { name: api::SESSION_ACK_RETURNED, here: ack_returned, ..ANY },
    Request { name: api::SESSION_TASK_OUTPUT, here: task_output, ..ANY },
    Request { name: api::SESSION_TASK_STOP, here: task_stop, ..ANY },
    Request { name: api::SESSION_ARCHIVE, here: archive, ..ANY },
    Request { name: api::SESSION_RENAME, here: rename, ..ANY },
    // An emblem given by hand is kept on the session's Mac, and shows wherever the session does.
    Request { name: api::SESSION_EMBLEM, here: emblem, ..ANY },
    // Drawing one waits for the drawing, a minute or so.
    Request { name: api::SESSION_EMBLEM_DRAW, here: emblem_draw, wait: Some(crate::emblems::DRAW_WAIT.saturating_add(Duration::from_secs(15))), ..ANY },
    Request { name: api::MARK_SEEN, here: mark_seen, ..ANY },
    Request { name: api::MARK_UNREAD, here: mark_unread, ..ANY },
    // A session's agent says its own turn needs nothing from you, from the command on its Mac.
    Request { name: AGENT_SEEN, only_here: Some("A session marks its own turn seen, on the machine it runs on."), here: agent_seen, ..ANY },
    // And that its own work is urgent.
    Request { name: AGENT_URGENT, only_here: Some("A session marks its own work urgent, on the machine it runs on."), here: agent_urgent, ..ANY },
    // Archiving idle sessions from the command, on this Mac alone, with one Undo toast for a batch.
    Request { name: AGENT_ARCHIVE, only_here: Some("Archive sessions on the machine they run on."), here: agent_archive, ..ANY },
    // Deleting one for good, in a window on its own Mac, once its user has said so.
    Request { name: DELETE, only_here: Some("Delete a session in Codealong on the machine it runs on."), command: delete_is_its_users, here: delete, ..ANY },
    // A snooze is kept on the session's Mac, so it's snoozed there and everywhere it shows.
    Request { name: api::SESSION_SNOOZE, here: snooze, ..ANY },
    // So is setting one aside for its side conversation, which runs there too.
    Request { name: api::SESSION_ASIDE, here: aside, ..ANY },
    // So is quiet, which is the session's for as long as it lasts, and a helper made your own.
    Request { name: api::SESSION_QUIET, here: quiet, ..ANY },
    // Labels too, which only say how you sort your sessions, so an agent may put them on through
    // the command (an orchestrator sorting the work for you), as it may tag one.
    Request { name: api::SESSION_LABEL, here: label, ..ANY },
    // A move to the top is kept there too. An agent may ask for one through the command, since it
    // only changes the order you're shown what waits on you in, and says it was the agent's.
    Request { name: api::SESSION_RAISE, here: raise, ..ANY },
    // Your word alone: an agent's goes through AGENT_URGENT, for its own session.
    Request { name: api::SESSION_URGENT, here: urgent, command: |_| Err("A session marks only its own work urgent, with `codealong session urgent me`.".into()), ..ANY },
    // And which sessions are Loud, which no agent says of any (calls.rs `loud_sessions` has your
    // own terminal's).
    Request { name: api::SESSION_LOUD, here: loud, command: |_| Err(ONLY_YOU_MAKE_LOUD.into()), ..ANY },
    Request { name: api::SESSION_OWN, here: make_own, ..ANY },
    // A pin is this Mac's, as it lists its sessions; another device asks for one here.
    Request { name: api::SESSION_PIN, here: pin, ..ANY },
    // Replies suggested for a session are kept on its Mac too, and only shown: nothing reaches the
    // session until someone picks one, so an agent may suggest them through the command.
    Request { name: api::SESSION_SUGGEST, here: suggest, ..ANY },
    // A tag changes how a session is listed, as its read by Jev does, and nothing the agent does.
    Request { name: api::SESSION_TAG, here: tag, ..ANY },
    // A PR is read from GitHub by this device's `gh`, as you: a phone has no GitHub of its own.
    // Reviewing and merging act as you there, so they need remote control (`api::REQUESTS`).
    Request { name: api::PR_DETAIL, here: pr_detail, ..ANY },
    Request { name: api::PR_MERGE_BOX, here: pr_merge_box, ..ANY },
    Request { name: api::PR_REVIEW, here: pr_review, ..ANY },
    // Your answers to what a PR asks go on it in your name, at your tap on your phone or your click in
    // a window here (calls.rs `answer_pr`): not another machine's, nor the command's.
    Request { name: api::PR_ANSWER, here: pr_answer, command: answers_are_yours, ..ANY },
    Request { name: api::PR_QUESTIONS_AWAY, here: pr_questions_away, command: answers_are_yours, ..ANY },
    // The command never merges (`merge_is_the_windows`): another device's merge box still asks it.
    Request { name: api::PR_MERGE, here: pr_merge, command: merge_is_the_windows, ..ANY },
    // A review's snooze is kept here, as a session's is.
    Request { name: api::PR_SNOOZE, here: pr_snooze, ..ANY },
    // An image is megabytes, which a connection through a relay takes a while over.
    Request { name: api::IMAGE_KEEP, here: image_keep, wait: Some(IMAGE_WAIT), ..ANY },
    Request { name: api::FILE_KEEP, here: file_keep, command: files_go_attached, wait: Some(FILE_WAIT), ..ANY },
    Request { name: api::IMAGE_READ, here: image_read, wait: Some(IMAGE_WAIT), ..ANY },
    // So is a part of a file a session handed you.
    Request { name: api::SENT_FILE, here: sent_file, command: unasked, wait: Some(IMAGE_WAIT), knows: sent_file_kind, ..ANY },
    // What a session presented and names is listed and looked up on its Mac. Its whole record is
    // read the first time, which can take a while.
    Request { name: api::SESSION_FILES, here: session_files, wait: Some(IMAGE_WAIT), knows: files_known, ..ANY },
    Request { name: api::SESSION_FILE_STAT, here: file_stat, knows: files_known, ..ANY },
    // A folder macOS protects waits there for its question to be answered.
    Request { name: api::SESSION_FOLDER_LIST, here: folder_list, command: unasked, wait: Some(IMAGE_WAIT), knows: files_known, ..ANY },
    Request { name: api::SESSION_FOLDER_TREE, here: folder_tree, command: unasked, wait: Some(IMAGE_WAIT), knows: tree_known, ..ANY },
    // `codealong present`, from a session on the Mac the files are on.
    Request { name: PRESENT, only_here: Some("Present files on the machine they're on, for a session there."), here: present, ..ANY },
    // A search runs as you type, so a device slow to answer is left out rather than waited for.
    Request { name: api::SEARCH, here: search, back: found_back, wait: Some(Duration::from_secs(4)), ..ANY },
    Request {
        name: api::LEDGER_REPORT, here: ledger_report,
        command: |_| Err("Read linked computers in the Analytics window.".into()),
        knows: |_| Some((codealong_peer::proto::LEDGER_REPORT, "to include it in Analytics.")),
        ..ANY
    },
    // Asked every few seconds while its card is up: a late answer is worth less than the next one.
    Request { name: api::MACHINE_PULSE, here: machine_pulse, command: pulse_is_the_windows, wait: Some(PULSE_WAIT), knows: pulse_known, ..ANY },
    Request { name: api::MACHINE_PULSE_CARD, here: machine_pulse_card, command: pulse_is_the_windows, wait: Some(PULSE_WAIT), knows: pulse_known, ..ANY },
    Request { name: api::ARCHIVED_SESSIONS, here: archived_sessions, wait: Some(Duration::from_secs(4)), ..ANY },
    Request { name: api::ROUTE, here: route, ..ANY },
    Request { name: api::START_OPTIONS, here: start_options, ..ANY },
    Request { name: api::START_PICK, here: start_pick, ..ANY },
    Request { name: api::START, here: start, there: start_there, back: started_back, prompt: Some("/spec/prompt"), wait: Some(codealong_peer::client::START_WAIT), ..ANY },
    // A fork answers as a start does, with the copy by the key it has on its device.
    Request { name: api::SESSION_FORK, here: fork, back: started_back, prompt: Some("/prompt"), knows: fork_with_side, ..ANY },
    Request { name: api::SESSION_EDIT, here: fork_from, back: started_back, prompt: Some("/prompt"), ..ANY },
    Request { name: api::SESSION_RESUME, here: resume, command: resume_is_its_users, prompt: Some("/prompt"), knows: resumes_in_a_mode, ..ANY },
    Request { name: SWITCH_PLACE, only_here: Some("Move where it runs on the machine it runs on."), here: switch_place, command: place_is_its_users, ..ANY },
    Request { name: api::SESSION_MODEL, here: switch_model, ..ANY },
    Request { name: api::SESSION_EFFORT, here: switch_effort, ..ANY },
    Request { name: api::SESSION_MODE, here: switch_mode, command: mode_is_its_users, ..ANY },
    Request { name: api::SESSION_ACCEPT_ALL, here: set_accept_all, command: accept_all_is_its_users, knows: mac_accept_all, ..ANY },
    // A fork into a terminal opens one, and closing one ends it: both need someone at that Mac.
    Request { name: FORK_TERMINAL, only_here: Some("Fork it on the machine it runs on."), here: fork_terminal, ..ANY },
    // A move opens a terminal too, and closes the session's own. Which account a conversation
    // goes on under, and whose usage it spends, is its user's to choose.
    Request { name: MOVE, only_here: Some("Move it on the machine it runs on."), here: move_session, command: move_in_windows, ..ANY },
    // Cross-provider handoff from the CLI (`codealong session handoff`): enforces boundary groups
    // and keeps another session's terminal open unless asked by a person or the session itself.
    Request { name: HANDOFF, only_here: Some("Hand off a session on the machine it runs on."), here: handoff_session, wait: Some(codealong_peer::client::START_WAIT), ..ANY },
    Request { name: CLOSE, only_here: Some("Close it on the machine it runs on."), here: close, ..ANY },
    // Whether the session running the command may read the session named, and when a boundary
    // group keeps it, its ask to (letout.rs): the boundaries are this Mac's.
    Request { name: READ_ASK, only_here: Some("Ask to read it on the machine it runs on."), here: read_ask, ..ANY },
    // Done ends no more than the session, and what it leaves for someone at its Mac (a question
    // about its worktree) it says. It's you who's done with a session, not an agent. A worktree
    // its harness made can take most of a minute to remove (idle.rs `exit`), and a background
    // job's through the repo's own teardown longer (cleanup.rs). A Mac that won't do it still
    // lets it be marked seen and archived.
    // From the command, only a session's own and the ones it started (`done`, agentdone.rs).
    Request { name: api::SESSION_DONE, here: done, wait: Some(Duration::from_secs(300)), instead: Some(done_anyway), ..ANY },
    // Arms or disarms marking a session done once its current turn finishes without follow-up.
    Request { name: api::SESSION_DONE_AFTER, here: done_after, command: done_after_in_windows, ..ANY },
    // A side conversation's copy runs on the session's Mac, and its answer goes to the windows
    // there and to the devices that asked about it (`Msg::Side`). The copy may do what its session
    // may without asking, which isn't the command's to borrow. A question carries its images as a
    // prompt does.
    Request { name: api::SIDE_ASK, here: side_ask, command: side_in_windows, back: side_back, prompt: Some("/text"), knows: side_from, ..ANY },
    Request { name: api::SIDE_CLOSE, here: side_close, command: side_in_windows, ..ANY },
    Request { name: api::SIDE_GET, here: side_get, back: side_back, ..ANY },
    Request { name: api::SIDE_PAST, here: side_past, back: kept_back, ..ANY },
    Request { name: api::SIDE_FORGET, here: side_forget, command: side_in_windows, ..ANY },
    Request { name: api::SIDE_STOP, here: side_stop, command: side_in_windows, knows: side_controls, ..ANY },
    Request { name: api::SIDE_UNQUEUE, here: side_unqueue, command: side_in_windows, knows: side_controls, ..ANY },
    Request { name: api::SIDE_STEER, here: side_steer, command: side_in_windows, back: side_back, knows: side_controls, ..ANY },
    // The skills its box lists are read where the session's folder and account are.
    Request { name: api::SESSION_SKILLS, here: session_skills, ..ANY },
    // What a click opens is on the screen of the device it's on.
    Request { name: OPEN, only_here: Some("That's on another device: it opens there, and its sessions show in their panel here."), here: open, ..ANY },
    // A worktree's preview and reuse mark are kept on its Mac, with its other settings.
    Request { name: PREVIEW, only_here: Some("That worktree is on another device; set its preview there."), here: set_preview, ..ANY },
    Request { name: REUSABLE, only_here: Some("That worktree is on another device; mark it there."), here: set_reusable, ..ANY },
    // A command you ran for a session (led by `!`, or Run on a block in its conversation) runs in a
    // tab of yours on its Mac, as you, and the session is told what it printed. Not the command's:
    // its agent asks with `codealong terminal run`, which you allow. Another Mac's windows may ask
    // once both say `proto::MAC_RUN` (`elsewhere`, `run_command`); a phone's is yours too.
    Request { name: api::SESSION_RUN, here: run_command, command: run_is_yours, knows: mac_run, ..ANY },
    // A session's terminals of Codealong's own, for your phone and your other Macs' windows
    // (actions/terminals.rs, remote_terminals.rs): listed, watched and read as its conversation is,
    // and typed into, opened, sized and closed only by you. Another Mac does those, and reads one's
    // text, only once it says it takes them from a Mac (`proto::MAC_TERMINALS`).
    Request { name: api::SESSION_TERMINALS, here: terminals::session_terminals, ..ANY },
    Request { name: api::TERMINAL_WATCH, here: terminals::terminal_watch, command: terminals::terminal_is_yours, ..ANY },
    Request { name: api::TERMINAL_READ, here: terminals::terminal_read, command: terminals::terminal_is_yours, knows: from_a_mac, ..ANY },
    Request { name: api::TERMINAL_INPUT, here: terminals::terminal_input, command: terminals::terminal_is_yours, knows: from_a_mac, ..ANY },
    Request { name: api::TERMINAL_OPEN, here: terminals::terminal_open, command: terminals::terminal_is_yours, knows: from_a_mac, ..ANY },
    Request { name: api::TERMINAL_RESIZE, here: terminals::terminal_resize, command: terminals::terminal_is_yours, knows: from_a_mac, ..ANY },
    Request { name: api::TERMINAL_CLOSE, here: terminals::terminal_close, command: terminals::terminal_is_yours, knows: from_a_mac, ..ANY },
    // Which blocks with no language get Run, on a device that shows this one's sessions.
    Request { name: api::SHELL_COMMANDS, here: |_, _| to_value(crate::runcode::commands()), ..ANY },
    // A session listens through the microphone and the audio of the Mac it runs on, or of the
    // Mac it's asked from (farear.rs), which are its user's to turn on, at that Mac: the command
    // may end a listening, and start one only on a recording. Starting one waits on macOS asking
    // whether the microphone may be used.
    Request { name: LISTEN, here: listen, command: listening_is_yours, knows: listen_knows, wait: Some(Duration::from_secs(150)), ..ANY },
    // A Mac whose session listens with this Mac's ear asks for it, and has it stop (farear.rs).
    // The windows here lend it for one listening; nothing else does, the command least of all.
    Request { name: api::EAR_START, here: ear_start, command: in_windows_only, knows: ears, wait: Some(Duration::from_secs(150)), ..ANY },
    Request { name: api::EAR_STOP, here: ear_stop, command: in_windows_only, knows: ears, ..ANY },
    // Where a listening stands, for a window at another Mac that shows it.
    Request { name: api::LISTENING_TAIL, here: listening_tail, knows: ears, ..ANY },
    // A call to a session or a bot (call.rs), from a window here, or from your phone or another
    // Mac's window to one here: yours alone to make, on the device whose microphone it turns on,
    // which says first what goes where (actions/calls.rs). How one stands is kept back while
    // nothing changes (`call::standing_for_device`), and answered well within the wait.
    Request { name: api::CALL_PLAN, here: calls::plan, command: calls::never_the_commands, back: calls::there, knows: calls::from_a_mac, ..ANY },
    Request { name: api::CALL_START, here: calls::start, command: calls::never_the_commands, back: calls::there, knows: calls::from_a_mac, wait: Some(Duration::from_secs(45)), ..ANY },
    Request { name: api::CALL_NOW, here: calls::now, command: calls::never_the_commands, back: calls::there, knows: calls::from_a_mac, wait: Some(Duration::from_secs(25)), ..ANY },
    Request { name: api::CALL_QUEUE, here: calls::queue, command: calls::never_the_commands, knows: calls::from_a_mac, ..ANY },
    Request { name: api::CALL_END, here: calls::end, command: calls::never_the_commands, knows: calls::from_a_mac, ..ANY },
    // What this Mac can hear with, about no session: asked of the server, whose hearing it is.
    Request { name: HEARING, only_here: Some("What a Mac can hear with is asked on that Mac."), here: hearing, ..ANY },
    // A meeting in your calendar is taken, or passed on, at this Mac: taking one turns on its
    // microphone and hears what it plays, which are its user's to turn on, so never the
    // command's. Its session takes a while to start.
    Request { name: MEETING, only_here: Some("A meeting is taken on the Mac whose calendar has it."), here: meeting, command: in_windows, wait: Some(Duration::from_secs(90)), ..ANY },
    // Listen now turns this Mac's microphone on and hears what it plays, from the moment it's
    // asked: its user's to start, in the quick panel, never the command's. Its session takes a
    // while to start.
    Request { name: LISTEN_NOW, only_here: Some("A Mac listens to the meeting it's at; have it listen there."), here: listen_now, command: in_windows, wait: Some(Duration::from_secs(90)), ..ANY },
    // macOS is asked for your calendar, which puts its question on your screen: yours to ask
    // for, in Settings. It waits on your answer.
    Request { name: CALENDAR, only_here: Some("A Mac's calendar is asked for on that Mac."), here: calendar, command: in_windows, wait: Some(Duration::from_secs(150)), ..ANY },
    // A worktree goes only when nothing in it would be lost, checked again on its Mac, so an
    // agent may clean one up too. Can't be undone, so another device needs remote control. A
    // repo's own teardown can take a minute or more (cleanup.rs).
    // Delete throws away what no remote has: the windows' alone (`discard_is_yours`).
    Request { name: api::WORKTREE_REMOVE, here: remove_worktree, command: discard_is_yours, wait: Some(Duration::from_secs(300)), ..ANY },
    // Signing an account in for you at another device (signinrun.rs). Whoever signs in on the page
    // is who the account is then, so the command, which an agent may type, can't ask for it.
    Request { name: api::ACCOUNT_SIGN_IN, here: sign_in, command: sign_in_is_yours, wait: Some(SIGN_IN_WAIT), ..ANY },
    Request { name: api::ACCOUNT_SIGN_IN_CODE, here: sign_in_code, command: sign_in_is_yours, wait: Some(SIGN_IN_WAIT), ..ANY },
    Request { name: api::ACCOUNT_SIGN_IN_STATE, here: sign_in_state, command: sign_in_is_yours, ..ANY },
    Request { name: api::ACCOUNT_SIGN_IN_CANCEL, here: sign_in_cancel, command: sign_in_is_yours, ..ANY },
    // A bot runs on its machine alone (bots/mod.rs), and your phone reads and writes to it there
    // (actions/bots.rs). What's written to one goes as yours, so only you write it: here or from
    // your phone, never another machine or the command, which has `codealong bot send`. So it is
    // with pausing one and starting it afresh, which the command has `bot pause` and `bot fresh` for,
    // and dismissing its ask, which it has `bot ask --dismiss` for.
    Request { name: api::BOT_CONVERSATION, here: bots::bot_conversation, ..ANY },
    Request { name: api::TODO_LIST, here: todos::list, command: todos::local_command, ..ANY },
    Request { name: api::TODO_CHANGE, here: todos::change, command: todos::local_command, ..ANY },
    Request { name: api::BOT_SEND, here: bots::bot_send, command: bots::bot_is_yours, ..ANY },
    Request { name: api::BOT_ANSWER, here: bots::bot_answer, command: bots::bot_is_yours, ..ANY },
    Request { name: api::BOT_PAUSE, here: bots::bot_pause, command: bots::bot_run_is_yours, ..ANY },
    Request { name: api::BOT_FRESH, here: bots::bot_fresh, command: bots::bot_run_is_yours, ..ANY },
    Request { name: api::BOT_DISMISS, here: bots::bot_dismiss, command: bots::bot_dismiss_is_yours, ..ANY },
    // And archiving what its ask offers, which another Mac's window asks as `BOT_DESKTOP`.
    Request { name: api::BOT_ASK_ARCHIVE, here: bots::bot_ask_archive, command: bots::bot_is_yours, wait: Some(Duration::from_secs(300)), ..ANY },
    // And merging the PR one offers, as you: your tap on your phone or your click in a window here
    // (calls.rs `bot_merge`), never another machine's nor the command's.
    Request { name: api::BOT_ASK_MERGE, here: bots::bot_ask_merge, command: merge_is_the_windows, ..ANY },
];

fn find(name: &str) -> Option<&'static Request> {
    REQUESTS.iter().find(|r| r.name == name)
}

/// The command may turn down what a session waits on, never let it through: an agent may have
/// typed it, and allowing a call or answering a question is the session's user's to do. It's
/// the rule a message from the command goes by too, which isn't sent to a session waiting on
/// its user (send.rs). Nor does it say what to do instead: the session takes that as its user's
/// words. What asks the server for it and isn't one of Codealong's own windows goes by it too
/// (calls.rs `session_answer`). A message leaving a boundary for another machine it doesn't even
/// turn down (letout/there.rs).
pub(crate) fn deny_only(params: &Value) -> Result<(), String> {
    if params.get("id").and_then(Value::as_str).is_some_and(crate::letout::there::only_yours) {
        return Err(crate::letout::there::ONLY_YOU.into());
    }
    let denies = params.get("answer").and_then(Value::as_str) == Some("deny");
    let answers = params.get("answers").is_some_and(|a| !a.is_null());
    let saying = params.get("message").and_then(Value::as_str).is_some_and(|m| !m.trim().is_empty());
    match (denies && !answers, saying) {
        (true, false) => Ok(()),
        (true, true) => Err("The command can deny it, not say what to do instead: the session would take that as its user's words. Send a message once it's denied.".into()),
        (false, _) => Err("Allowing what a session asks, or answering its questions, is its user's to do, in Codealong or where the session runs. The command can only deny it.".into()),
    }
}

/// The command never resumes a session, on a prompt or on none: an agent may have typed it, and a
/// message from an agent doesn't start a session again (send/wake.rs `NOT_STARTED_AGAIN`), here or on
/// another device.
fn resume_is_its_users(_: &Value) -> Result<(), String> {
    Err(format!("That session {}", send::NOT_STARTED_AGAIN))
}

/// Delete worktree throws away work no remote has, once you've been shown it, so the command,
/// which an agent may type, never asks for it, here or of another device: it cleans up only
/// what loses nothing.
fn discard_is_yours(params: &Value) -> Result<(), String> {
    match params.get("discard").and_then(Value::as_bool) {
        Some(true) => Err("Deleting a worktree with work in it is its user's to do, in Codealong's windows (Delete worktree…). The command removes only one with nothing in it to lose.".into()),
        _ => Ok(()),
    }
}

fn place_is_its_users(_: &Value) -> Result<(), String> {
    Err("Where a session runs is its user's to switch, in Codealong's windows.".into())
}

/// The command never switches a session's mode: an agent may have typed it, and how much a
/// session does without asking is its user's to say, as allowing a call is (`deny_only`).
fn mode_is_its_users(_: &Value) -> Result<(), String> {
    Err("A session's mode is its user's to switch, in Codealong or where the session runs.".into())
}

/// Refusal when something other than Codealong's windows tries to toggle Accept all: shared by
/// `command` (`accept_all_is_its_users`), `elsewhere`, and `calls.rs` `app_only`.
pub(crate) const ACCEPT_ALL_IS_ITS_USERS: &str = "Accept all is its user's to turn on or off, in Codealong's windows.";

/// The command never toggles Codealong's auto-acceptance of permission prompts: an agent may have
/// typed it, and letting a session run without asking is its user's to choose.
fn accept_all_is_its_users(_: &Value) -> Result<(), String> {
    Err(ACCEPT_ALL_IS_ITS_USERS.into())
}

/// The command never turns on the microphone or hears what the Mac plays: an agent may have typed
/// it. It may end a listening, and have a session hear a recording, which is a file like any
/// other it could read.
fn listening_is_yours(params: &Value) -> Result<(), String> {
    let on = params.get("on").and_then(Value::as_bool).unwrap_or(false);
    let recording = params.pointer("/ask/file").is_some_and(|f| !f.is_null());
    if on && !recording {
        return Err("Listening through this Mac's microphone or to what it plays is its user's to start, in Codealong's windows. The command can have a session hear a recording (--file), and end a listening.".into());
    }
    Ok(())
}

/// The command never asks another Mac for its ear, nor has it stop: a listening that hears with
/// it does (farear.rs).
fn in_windows_only(_: &Value) -> Result<(), String> {
    Err("Another Mac's ear is asked for by the listening that hears with it, never by the command: it turns on that Mac's microphone.".into())
}

/// What a Mac must say to be asked about a listening with its ear, or another's
/// (`proto::EARS`): one from before hears only for its own sessions.
fn ears(_: &Value) -> Option<(&'static str, &'static str)> {
    Some((codealong_peer::proto::EARS, "to listen with another Mac's ear."))
}

/// What a Mac must say to be asked for a listening: a talk with one of its sessions needs
/// `proto::LISTEN_TALK`, which one from before can't read; the rest, `ears`.
fn listen_knows(params: &Value) -> Option<(&'static str, &'static str)> {
    match params.pointer("/ask/role").and_then(Value::as_str) {
        Some("talk") => Some((codealong_peer::proto::LISTEN_TALK, "to talk with its sessions from here.")),
        _ => ears(params),
    }
}

fn in_windows(_: &Value) -> Result<(), String> {
    Err("Your calendar is asked for, and a meeting taken or passed on, in Codealong's windows: taking one turns on this Mac's microphone and hears what it plays, which are its user's to start.".into())
}

/// What a Mac must say to be asked for its terminals from here (actions/terminals.rs `TYPED`, and
/// their text): one from before takes them only from a phone.
fn from_a_mac(_: &Value) -> Option<(&'static str, &'static str)> {
    Some((codealong_peer::proto::MAC_TERMINALS, "to use its terminals from here."))
}

/// What a Mac must say to run commands for its sessions from here (`SESSION_RUN`): one from before
/// runs them only at its own windows or from a phone.
fn mac_run(_: &Value) -> Option<(&'static str, &'static str)> {
    Some((codealong_peer::proto::MAC_RUN, "to run commands there from here."))
}

/// What a Mac must say to toggle Accept all for its sessions from here (`SESSION_ACCEPT_ALL`):
/// one from before doesn't know the request and would pass on what an agent there asked.
fn mac_accept_all(_: &Value) -> Option<(&'static str, &'static str)> {
    Some((codealong_peer::proto::MAC_ACCEPT_ALL, "to toggle Accept all there from here."))
}

/// Going on with a session there in a mode picked here needs a Mac that takes one
/// (`ResumeIn::mode`); without one it goes on as ever.
fn resumes_in_a_mode(params: &Value) -> Option<(&'static str, &'static str)> {
    params.pointer("/resume/mode").is_some_and(Value::is_string).then_some((codealong_peer::proto::RESUME_MODE, "to pick the mode a session there goes on in."))
}

/// Allowing a `Run in your terminal` prompt or a schedule's commands on another Mac needs
/// `proto::MAC_RUN`; denying one and answering tool prompts work on older Macs too.
fn answer_knows(params: &Value) -> Option<(&'static str, &'static str)> {
    prompts::is_command_allow(params).then_some((codealong_peer::proto::MAC_RUN, "to allow commands on it from here."))
}

fn run_is_yours(_: &Value) -> Result<(), String> {
    Err("An agent asks its user to run a command in their terminal with `codealong terminal run`, which they allow.".into())
}

fn side_in_windows(_: &Value) -> Result<(), String> {
    Err("A side conversation is asked and closed in Codealong's windows.".into())
}

fn move_in_windows(_: &Value) -> Result<(), String> {
    Err("A session is moved to another account or folder in Codealong's windows.".into())
}

fn done_after_in_windows(_: &Value) -> Result<(), String> {
    Err("Use `codealong session done me` from inside a session, or arm Done after turn in Codealong's windows.".into())
}

fn sign_in_is_yours(_: &Value) -> Result<(), String> {
    Err("An account is signed in by its user, in Settings › Accounts: whoever signs in on its page is who the account is then.".into())
}

/// What the command is told of a held message, and what isn't one of Codealong's windows is told
/// as it asks the server to use one (calls.rs `session_use_held`).
pub(crate) const HELD_IS_ITS_USERS: &str = "Held messages are for the session's user to answer or discard, in Codealong's windows.";

fn held_is_its_users(_: &Value) -> Result<(), String> {
    Err(HELD_IS_ITS_USERS.into())
}

/// Deleting a session throws its conversation away for good, so it's its user's alone, asked in
/// a window: never an agent's, from the command.
/// Codealong merges a PR as you only at your click in its windows (calls.rs `merge_pr` and
/// `bot_merge`, which only the app's own process may ask), in another device's merge box, or on a bot's
/// ask on your phone (`api::BOT_ASK_MERGE`): never
/// for the `codealong` command, run here (`Request::Run`) or asking another device
/// (`Request::DeviceAsk`), whoever runs it.
fn merge_is_the_windows(_: &Value) -> Result<(), String> {
    Err("Codealong merges a PR only at your click in its windows (a PR's merge box, a bot's ask): the `codealong` command doesn't merge.".into())
}

fn delete_is_its_users(_: &Value) -> Result<(), String> {
    Err("Deleting a session is its user's to do, in Codealong's windows: it can't be undone. Archive it (`codealong session archive`) if it's finished with.".into())
}

/// Mark as done's helpers as `device` knows them (`params::Done`'s `end_helpers` and
/// `keep_helpers`, named as this device lists that one's sessions): only that device's, by the
/// keys it knows them by, as the session's own key is sent.
fn helpers_there(name: &str, mut params: Value, device: &str) -> Value {
    if name == api::SESSION_DONE {
        let prefix = peerfeed::remote_key(device, "");
        for field in ["endHelpers", "keepHelpers"] {
            if let Some(Value::Array(keys)) = params.get_mut(field) {
                keys.retain_mut(|k| {
                    let own = k.as_str().and_then(|s| s.strip_prefix(prefix.as_str())).map(str::to_string);
                    match own {
                        Some(own) => {
                            *k = Value::String(own);
                            true
                        }
                        None => false,
                    }
                });
            }
        }
    }
    params
}

/// Does `name` for the session or worktree `key` from a window here: on this device, or, for
/// one on another device, by asking that device (with the key it knows it by).
pub fn run(engine: &Handle, peers: &Peers, name: &str, key: &str, params: impl Serialize) -> Result<Value, String> {
    run_as(engine, peers, &From::Here, name, On::Key(key), params)
}

/// `run` for a request about no one session or worktree, on a device by its short id, or on
/// this one with none.
pub fn run_on(engine: &Handle, peers: &Peers, name: &str, device: Option<&str>, params: impl Serialize) -> Result<Value, String> {
    run_as(engine, peers, &From::Here, name, On::Device(device), params)
}

/// `run`, for whoever asks on this device: a window, or the `codealong` command through the
/// app's socket (server.rs), which may not ask for all a window may.
pub fn run_as(engine: &Handle, peers: &Peers, from: &From, name: &str, on: On, params: impl Serialize) -> Result<Value, String> {
    let params = to_value(params)?;
    let req = asked(from, name, &params)?;
    orchestrator_may(engine, from, name)?;
    if let (Some(device), own) = on.split() {
        // Whatever is there, a session or a bot, is outside an incognito session's group.
        if matches!(from, From::Command(Some(caller)) if crate::incognito::is_in_one(Some(&engine.board()), caller)) {
            return Err(crate::incognito::OUTSIDE.into());
        }
        if matches!(name, api::HELPER_START | api::AGENT_MESSAGE | api::HELPER_DONE) {
            return linked::forward(engine, peers, req, from, device, own, params);
        }
        // A session on another Mac listens with this Mac's ear (farear.rs): lent before that
        // Mac is asked, and taken back if it doesn't listen; ending it, this Mac stops hearing
        // first, whatever that Mac says.
        if name == LISTEN {
            return crate::farear::listen_there(device, own, params, |params| ask_there(peers, req, from, device, own, params));
        }
        // A call to a session on another Mac is run there, and followed here for the window that
        // makes it, whose microphone it has (call/far.rs).
        if name == api::CALL_PLAN {
            crate::call::far::can_call().map_err(words)?;
        }
        if name == api::CALL_START {
            let (all, to) = (peers.clone(), device.to_string());
            let more = move |name: &str, params: Value| ask_device(&all, name, &to, params);
            return crate::call::far::start(peers.name(device), || ask_there(peers, req, from, device, own, params), std::sync::Arc::new(more));
        }
    }
    if on.split().0.is_none() {
        incognito_may(engine, from, on.split().1)?;
        boundary_may(engine, from, name, on.split().1)?;
    }
    if name == api::SESSION_FORK || name == api::SESSION_EDIT || name == FORK_TERMINAL {
        let (device, own) = on.split();
        let key = device.map(|d| peerfeed::remote_key(d, own)).unwrap_or_else(|| own.to_string());
        ensure_fork_not_blocked(&engine.board(), &key, from)?;
    }
    match on.split() {
        (Some(device), own) => ask_there(peers, req, from, device, own, helpers_there(name, params, device)).or_else(|why| match req.instead {
            Some(instead) => instead(engine, peers, device, own, &why).map_err(|_| why),
            None => Err(why),
        }),
        // Until its first scan after a start ends, the board lists no sessions or worktrees, and
        // what the command names would be taken for one Codealong doesn't know. It waits for the
        // scan on this answer, and asks again (cli/client.rs `act_within`).
        (None, key) if matches!(from, From::Command(_)) && !key.is_empty() && engine.read(|b| b.loading) => Err(STILL_READING.to_string()),
        (None, key) => (req.here)(engine, &Call { key, params: &params, from }),
    }
}

/// What the command is told when it asks about a session or worktree before the app has read
/// them after a start.
pub const STILL_READING: &str = "Codealong is still reading its sessions after a start: try again in a moment.";

/// Does `name` for sessions on any device, from a window here: one request a device, with the
/// `keys` each knows its sessions by in `params`. Another device's goes in the background, since
/// the window hears of the change from that device's feed, and one the table keeps on the
/// session's Mac (`only_here`) isn't sent. Returns this device's answer, if any were here.
pub fn run_keys(engine: &Handle, peers: &Peers, name: &str, keys: Vec<String>, params: impl Serialize) -> Option<Value> {
    each_device(engine, peers, name, keys, params).and_then(|(answer, _)| answer?.ok())
}

/// `run_keys`, waiting for the other devices' answers too, for a window that says when one
/// didn't do it: it isn't connected, or its Codealong is from before the request; or why this one
/// didn't (a label to make when todos.json doesn't read).
pub fn run_keys_heard(engine: &Handle, peers: &Peers, name: &str, keys: Vec<String>, params: impl Serialize) -> Result<Option<Value>, String> {
    let (answer, there) = each_device(engine, peers, name, keys, params).ok_or_else(|| format!("Codealong doesn't know how to {name}."))?;
    let answer = answer.transpose()?;
    for (device, asked) in there {
        let why = match asked.join() {
            Ok(Ok(_)) => continue,
            Ok(Err(why)) => why,
            Err(_) => "That stopped partway.".to_string(),
        };
        return Err(if why.contains(UNKNOWN) { format!("Codealong on {} can't do that from here until it's updated.", peers.name(&device)) } else { why });
    }
    Ok(answer)
}

/// What another device was asked by `each_device`, by its short id: its answer, once it comes.
type Asked = (String, std::thread::JoinHandle<Result<Value, String>>);

/// `run_keys`'s requests: this device's answer, and each other device's as it comes.
fn each_device(engine: &Handle, peers: &Peers, name: &str, keys: Vec<String>, params: impl Serialize) -> Option<(Option<Result<Value, String>>, Vec<Asked>)> {
    let req = find(name)?;
    let params = to_value(params).ok()?;
    let mut answer = None;
    let mut there = Vec::new();
    for (device, keys) in by_device(keys) {
        let mut params = params.clone();
        if let Value::Object(m) = &mut params {
            m.insert("keys".into(), json!(keys));
        }
        match device {
            None => answer = Some((req.here)(engine, &Call { key: "", params: &params, from: &From::Here })),
            Some(device) if elsewhere(req, &From::Here).is_ok() => {
                let peers = peers.clone();
                let asking = device.clone();
                there.push((device, std::thread::spawn(move || ask_there(&peers, req, &From::Here, &asking, "", params))));
            }
            Some(_) => {}
        }
    }
    Some((answer, there))
}

/// Sessions' keys by the device each is on (None for this one), as that device knows them.
fn by_device(keys: Vec<String>) -> BTreeMap<Option<String>, Vec<String>> {
    let mut by: BTreeMap<Option<String>, Vec<String>> = BTreeMap::new();
    for key in keys {
        match peerfeed::split_remote(&key) {
            Some((device, own)) => by.entry(Some(device.to_string())).or_default().push(own.to_string()),
            None => by.entry(None).or_default().push(key),
        }
    }
    by
}

/// Has another device do `req`, as `from` asks it here: what it's asked and what its answer says
/// here are the request's to say (`there`, `back`).
fn ask_there(peers: &Peers, req: &Request, from: &From, device: &str, own: &str, params: Value) -> Result<Value, String> {
    ask_there_sure(peers, req, from, device, own, params, &|_, _| Ok(())).map_err(NoAnswer::words)
}

/// `ask_there`, saying of one without an answer whether the device ever had it (`NoAnswer`), and
/// with `may_go`, whether an image or a file its prompt refers to may, by its reference and the
/// very bytes that would: nothing is asked where one may not.
fn ask_there_sure(peers: &Peers, req: &Request, from: &From, device: &str, own: &str, params: Value, may_go: MayGo) -> Result<Value, NoAnswer> {
    elsewhere(req, from).map_err(NoAnswer::Not)?;
    if let Some((_, why)) = (req.knows)(&params).filter(|(word, _)| peers.knows(device, word) == Some(false)) {
        return Err(NoAnswer::Not(format!("Update Codealong on {} {why}", peers.name(device))));
    }
    let mut params = (req.there)(params, own).map_err(NoAnswer::Not)?;
    say_whose(&mut params, req.name, from);
    // Whatever came of an attachment, what refers to it hasn't gone yet.
    carry_attachments(peers, req, device, &mut params, may_go).map_err(NoAnswer::Not)?;
    let said = peers.ask_sure(device, req.name, params, waits(req))?;
    (req.back)(said, device).map_err(NoAnswer::Lost)
}

/// Whether an image or a file may go to another device, by its reference and its bytes: why not.
type MayGo<'a> = &'a dyn Fn(&str, &[u8]) -> Result<(), String>;

/// What a Mac says in a read of another's session that one of its windows asks for (`windows_read`),
/// and in what a window asks about a call it makes to one (`calls::CALLS`):
/// it's you at that Mac, not an agent there, so a boundary group keeps nothing from it, as it keeps
/// nothing from your phone (peers/answer.rs). One that doesn't say it, the command's or a Mac's from
/// before, reads as an agent's may, as does one from a Mac that hasn't said its command never sends
/// this (`proto::MAC_READS`, and `proto::MAC_CALLS` for a call).
const BY_WINDOW: &str = "byWindow";

/// The reads a Mac's windows make of another Mac's sessions and bots as you do there. Not a
/// listening with this Mac's ear, whose notes farear.rs holds to the group itself.
fn windows_read(name: &str) -> bool {
    name == api::BOT_CONVERSATION || terminals::TYPED.contains(&name) || (READS_TEXT.contains(&name) && ![api::SESSION_LISTEN, api::LISTENING_TAIL, HANDOFF].contains(&name))
}

/// What a page of a conversation says to another device it goes to: whether one asked from outside
/// this machine's boundary groups could have it too. Only then does a Mac whose window reads it
/// keep it for when this one's away (peers/kept.rs).
pub(crate) const MAY_KEEP: &str = "mayKeep";

/// `page`, for whoever asks `from`, with whether it `may` be kept there (`MAY_KEEP`) where that's
/// another device.
fn say_may_keep(mut page: Value, from: &From, may: bool) -> Value {
    if let (From::Phone | From::Device, Some(m)) = (from, page.as_object_mut()) {
        m.insert(MAY_KEEP.into(), Value::Bool(may));
    }
    page
}

/// Says in what another Mac is asked whether a window here asks it (`BY_WINDOW`), whatever the
/// params that came with it said.
fn say_whose(params: &mut Value, name: &str, from: &From) {
    let Value::Object(m) = params else { return };
    m.remove(BY_WINDOW);
    if matches!(from, From::Here) && (windows_read(name) || calls::CALLS.contains(&name)) {
        m.insert(BY_WINDOW.into(), Value::Bool(true));
    }
}

/// Whether another Mac's request is a read one of its windows asked for, or about a call one makes
/// (`BY_WINDOW`), given what that Mac's hello says it `knows`.
pub(crate) fn asked_by_window(name: &str, params: &Value, knows: &[String]) -> bool {
    let word = match name {
        _ if calls::CALLS.contains(&name) => codealong_peer::proto::MAC_CALLS,
        _ if windows_read(name) => codealong_peer::proto::MAC_READS,
        _ => return false,
    };
    knows.iter().any(|k| k == word) && params.get(BY_WINDOW).and_then(Value::as_bool) == Some(true)
}

/// Has the images and files a prompt for another device refers to kept there before it goes
/// (`api::IMAGE_KEEP`, `api::FILE_KEEP`), as a phone has its own images: a prompt names one as this
/// device keeps it, `images/<hash>.<ext>` or `files/<hash>/<name>`, and the session there reads it
/// from that device's folder. Each is named by its bytes, so it's kept there under the same name
/// and the prompt goes as it is; one kept there under another name is named so in the prompt.
fn carry_attachments(peers: &Peers, req: &Request, device: &str, params: &mut Value, may_go: MayGo) -> Result<(), String> {
    use crate::attachments;
    let pointer = req
        .prompt
        .filter(|at| params.pointer(at).is_some())
        .or_else(|| (req.name == api::BOT_DESKTOP && params.pointer("/start_helper/spec/prompt").is_some()).then_some("/start_helper/spec/prompt"));
    let Some(text) = pointer.and_then(|at| params.pointer_mut(at)) else { return Ok(()) };
    carry_attachments_in(text, (&attachments::images_dir(), &attachments::files_dir()), &peers.name(device), may_go, |request, asked| {
        ask(peers, find(request).ok_or("Codealong doesn't know how to keep attachments.")?, device, asked)
    })
}

/// `carry_attachments` for a prompt (`text`), with the folders attachments are kept in here, the
/// device's name, and how it's asked to keep one (`api::IMAGE_KEEP` or `api::FILE_KEEP`).
fn carry_attachments_in(text: &mut Value, (images, files): (&std::path::Path, &std::path::Path), mac: &str, may_go: MayGo, mut keep: impl FnMut(&str, Value) -> Result<Value, String>) -> Result<(), String> {
    let Some(prompt) = text.as_str() else { return Ok(()) };
    let going = crate::attachments::going_with_in(prompt, images, files);
    if going.is_empty() {
        return Ok(());
    }
    let mut prompt = prompt.to_string();
    for (reference, file) in going {
        let name = file.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let (request, kinds, what, most) = match reference.starts_with(crate::attachments::IMAGES) {
            true => (api::IMAGE_KEEP, "images", "That image".to_string(), api::IMAGE_MAX_BYTES),
            false => (api::FILE_KEEP, "files", format!("“{name}”"), api::FILE_MAX_BYTES),
        };
        let bytes = kept_bytes(&file, &what, most)?;
        may_go(&reference, &bytes)?;
        let asked = to_value(params::Keep { name, data: data_encoding::BASE64.encode(&bytes) })?;
        let kept: api::Kept = typed(keep(request, asked).map_err(|why| if why.contains(UNKNOWN) { format!("Codealong on {mac} takes {kinds} only once it's updated, so nothing was sent.") } else { why })?)?;
        if kept.path != reference {
            prompt = prompt.replace(&reference, &kept.path);
        }
    }
    *text = Value::String(prompt);
    Ok(())
}

/// `name` from another device, from a window here: for what asks every linked device at once
/// (`Peers::search`), which says which devices.
pub fn ask_device(peers: &Peers, name: &str, device: &str, params: impl Serialize) -> Result<Value, String> {
    let params = to_value(params)?;
    let req = asked(&From::Here, name, &params)?;
    ask_there(peers, req, &From::Here, device, "", params)
}

/// The params another device is asked with, by default: with the key it knows the session or
/// worktree by, when the request is about one. The command may leave out a request's params.
fn with_key(params: Value, own: &str) -> Result<Value, String> {
    let mut params = if params.is_null() { json!({}) } else { params };
    if let (Value::Object(m), false) = (&mut params, own.is_empty()) {
        m.insert("key".into(), json!(own));
    }
    Ok(params)
}

/// Whether `from` may have another device do `req`: not what needs someone at the Mac a session
/// runs on, nor a message from the command into a session's conversation, which the other device
/// would take as its user's own, from another of their devices, with nothing to say an agent sent
/// it. A start's or a fork's prompt begins a session of its own, as `codealong start` run by an
/// agent begins one here, so the command may send those (`codealong start --device`).
fn elsewhere(req: &Request, from: &From) -> Result<(), String> {
    if let Some(why) = req.only_here {
        return Err(why.to_string());
    }
    if req.name == api::SESSION_SEND && matches!(from, From::Command(_)) {
        return Err("That session is on another device, where a message from the command would arrive as its user's own, so nothing was sent.".into());
    }
    // The other Mac runs a command only for this Mac's windows: you (`run_command`, `MAC_RUN`).
    // The command is turned down before this (`run_is_yours`).
    if req.name == api::SESSION_RUN && !matches!(from, From::Here) {
        return Err("Run it in Codealong, or on the machine the session runs on.".into());
    }
    // Accept all is toggled on another Mac only from this Mac's windows: you (`MAC_ACCEPT_ALL`).
    // The command is turned down before this (`accept_all_is_its_users`).
    if req.name == api::SESSION_ACCEPT_ALL && !matches!(from, From::Here) {
        return Err(ACCEPT_ALL_IS_ITS_USERS.into());
    }
    // It types into a terminal of its, opens, sizes or closes one only for this Mac's windows: you
    // (actions/terminals.rs). The command is turned down before this (`terminal_is_yours`).
    if terminals::TYPED.contains(&req.name) && !matches!(from, From::Here) {
        return Err("Type into its terminal in Codealong, or on the machine it runs on.".into());
    }
    // The other device would take it as its user's, and not as an agent's, which may mark done
    // only its own session and those it started (agentdone.rs).
    if req.name == api::SESSION_DONE && matches!(from, From::Command(_)) {
        return Err("That session is on another device, where the command doesn't mark sessions done. Mark it done in Codealong.".into());
    }
    // The other device would take it as its user's, bypassing the command's idle/stopped guards
    // and Undo attribution (agentdone.rs).
    if req.name == api::SESSION_ARCHIVE && matches!(from, From::Command(_)) {
        return Err("That session is on another device, where the command doesn't archive sessions. Archive it in Codealong.".into());
    }
    Ok(())
}

/// Whether the command may ask a linked device for `name` itself (server.rs's `device-ask`, for
/// checking a link by hand): what it may ask for about a session here, and what it may have
/// another device do. A request this table doesn't know is the other device's to refuse.
pub fn command_may_ask(name: &str, params: &Value) -> Result<(), String> {
    if params.get(BY_WINDOW).is_some() {
        return Err(format!("Only Codealong's windows say {BY_WINDOW}: leave it out."));
    }
    if name == api::SESSION_FORK || name == api::SESSION_EDIT {
        return Err("Use `codealong session fork` so the session's automation setting is checked before forwarding.".into());
    }
    // Asked by hand, a start would go as it was written, with this device's todos in it, and
    // its prompt with none of the checks `codealong start` makes first.
    if matches!(name, api::HELPER_START | api::HELPER_DONE | api::AGENT_MESSAGE | api::BOT_DESKTOP | api::BOT_HOME) {
        return Err("Use the session command or the bot’s conversation. This request needs a verified sender.".into());
    }
    if name == api::START {
        return Err("Use `codealong start --device`, which has the device pick where it starts and on what, as `codealong start` there would.".into());
    }
    if name == api::ARCHIVED_SESSIONS {
        return Err("Use `codealong sessions --archived --devices` to query archived sessions across devices.".into());
    }
    let Some(req) = find(name) else { return Ok(()) };
    let from = From::Command(None);
    asked(&from, name, params)?;
    elsewhere(req, &from)
}

/// Does `name` for the session `key` on this device, as `from` asks it, whatever board the
/// handle is over: `--snapshot`'s modes go through it over a board read once (snapshot.rs), and
/// the `codealong` command when the app is closed (cli.rs).
pub fn local(engine: &Handle, from: &From, name: &str, key: &str, params: impl Serialize) -> Result<Value, String> {
    let params = to_value(params)?;
    let req = asked(from, name, &params)?;
    orchestrator_may(engine, from, name)?;
    incognito_may(engine, from, key)?;
    boundary_may(engine, from, name, key)?;
    (req.here)(engine, &Call { key, params: &params, from })
}

/// Turns down whatever a session's agent asks of a session kept apart from it (incognito.rs):
/// reading it, sending to it, marking it done.
fn incognito_may(engine: &Handle, from: &From, key: &str) -> Result<(), String> {
    if key.is_empty() || !matches!(from, From::Command(Some(_))) {
        return Ok(());
    }
    let (board, archived) = engine.snapshot();
    crate::incognito::refused(&board, &archived, from, key).map_or(Ok(()), |why| Err(why.into()))
}

/// Retires a bot's superseded session after another has taken its place: stops and archives it as
/// `SESSION_DONE` does, while leaving its helpers untouched so they remain attached to the bot and
/// re-parent onto its new session (`schedules::successor`) instead of being archived or detached
/// with `make_own`.
pub(crate) fn retire_session(engine: &Handle, key: &str) -> Result<(), String> {
    let params = Value::Null;
    done::finish(engine, &Call { key, params: &params, from: &From::Here }, key, done::Leave::Done, true, done::Helpers::Leave, None).map(|_| ())
}

/// The requests that hand over what a session said: its conversation, what it waits on, what it
/// printed, the files it sent or names, a side conversation about it, its terminals' screens, and a
/// listening's notes and what its session makes of what's heard, which a listening another Mac
/// started shows that Mac (farear.rs).
pub(crate) const READS_TEXT: [&str; 23] = [api::SESSION_FILES, api::SESSION_FILE_STAT, api::SESSION_FOLDER_LIST, api::SESSION_FOLDER_TREE, api::SESSION_LISTEN, api::LISTENING_TAIL, api::SESSION_PAGE, api::SESSION_NEWER, api::SESSION_TOOL_OUTPUT, api::SESSION_PENDING, api::SESSION_STREAM, api::SESSION_TASK_OUTPUT, api::SENT_FILE, api::SIDE_ASK, api::SIDE_GET, api::SIDE_PAST, api::SIDE_STOP, api::SIDE_UNQUEUE, api::SIDE_STEER, HANDOFF, api::SESSION_TERMINALS, api::TERMINAL_WATCH, api::TERMINAL_READ];

/// Turns down, from a session outside a boundary group (boundary.rs), a request that would hand
/// it what one of the group's sessions said: asked by the `codealong` command, which says which
/// session ran it, or by another of your Macs, where an agent may have asked and this Mac's
/// boundaries mean nothing. The windows here, your phone, and another Mac's windows, which say so
/// (`BY_WINDOW`), are the person's own. (Moving a conversation to another account is the windows'
/// alone, `move_in_windows`.)
/// Whether `from` is an untrusted/restricted reader that requires boundary-group checks:
/// another linked Mac (`Device`) or an identified agent command (`Command(Some(_))`).
/// The user's own UI (`Here`), trusted phone (`Phone`), and unidentified user CLI (`Command(None)`)
/// are trusted readers.
pub(super) fn is_restricted(from: &From) -> bool {
    !matches!(from, From::Here | From::Phone | From::Command(None))
}

/// Derives the boundary-group reader for `from` against a consistent `(board, archived)` snapshot.
/// Returns `None` only for explicitly trusted readers (`Here`, `Phone`, `Command(None)`),
/// `Some(outsider)` for another Mac (`Device`) or an identified command whose account cannot be
/// resolved (fail-closed), and `Some(Reader)` for a resolved agent session.
pub(super) fn boundary_reader_for(
    cfg: &crate::config::Config,
    board: &crate::model::Board,
    archived: &crate::archived::ArchivedIndex,
    from: &From,
) -> Option<crate::boundary::Reader> {
    match from {
        From::Here | From::Phone | From::Command(None) => None,
        From::Device => Some(crate::boundary::Reader { account: String::new(), qualifies: false }),
        From::Command(Some(caller)) => {
            let Some(account) = board
                .session(caller)
                .or_else(|| archived.get(caller))
                .map(|(_, s)| s.account.clone())
                .or_else(|| crate::boundary::account_of_key(caller).map(String::from))
            else {
                return Some(crate::boundary::Reader { account: String::new(), qualifies: false });
            };
            let qualifies = cfg.accounts.iter().find(|x| x.name == account).is_some_and(|x| crate::signin::current(x, now_ms(), crate::signin::Ask::IfStale).qualifies());
            Some(crate::boundary::Reader { account, qualifies })
        }
    }
}

/// Checks whether `from` may read text belonging to session `key` against one consistent
/// `(board, archived)` snapshot and `cfg`. Falls back to parsing the account out of `key` when
/// the session is absent from both `board` and `archived` (e.g. `SIDE_PAST` reading `sides.json`),
/// and fails closed if a boundary group exists and the account cannot be established.
pub(crate) fn boundary_may_read_in(
    cfg: &config::Config,
    board: &crate::model::Board,
    archived: &crate::archived::ArchivedIndex,
    from: &From,
    key: &str,
) -> Result<(), String> {
    if let Some(why) = crate::incognito::refused(board, archived, from, key) {
        return Err(why.into());
    }
    match boundary_keeper(cfg, board, archived, from, key)? {
        None => Ok(()),
        Some((title, group)) => Err(boundary_refused(&title, &group)),
    }
}

/// What a session `group` keeps from the one asking is turned down with.
fn boundary_refused(title: &str, group: &str) -> String {
    format!("“{title}” is in the boundary {group}. {}", crate::boundary::REFUSED)
}

/// The session `key`'s title and the boundary group that keeps what it says from `from`, if one
/// does (`boundary_may_read_in`).
fn boundary_keeper(
    cfg: &config::Config,
    board: &crate::model::Board,
    archived: &crate::archived::ArchivedIndex,
    from: &From,
    key: &str,
) -> Result<Option<(String, String)>, String> {
    if !is_restricted(from) {
        return Ok(None);
    }
    if !crate::boundary::any(cfg) {
        return Ok(None);
    }
    let listed = board.session(key).or_else(|| archived.get(key)).map(|(_, s)| s);
    let Some((account, title)) = listed
        .map(|s| (s.account.clone(), s.title.clone()))
        .or_else(|| crate::boundary::account_of_key(key).map(|a| (a.to_string(), key.to_string())))
    else {
        return Err(format!("Couldn't verify the account of “{key}” against this machine's boundaries. {}", crate::boundary::REFUSED));
    };
    // The session that asks, for what you let it read (letout.rs) while it isn't archived, and
    // the bot it currently runs for (when a user allowed that bot to read `key` across a boundary).
    let caller = match from {
        From::Command(Some(caller)) if !(archived.contains(caller) || board.session(caller).is_some_and(|(_, s)| s.archived)) => Some(caller.as_str()),
        _ => None,
    };
    let caller_bot = caller.and_then(|c| crate::bots::active_bot_id(board, c));
    // A copy that hasn't written its own record shows the one it was made from, which can be
    // another account's: that one's to read too, and another group's to let read.
    let shown = listed.and_then(transcript::shows).and_then(|k| crate::boundary::account_of_key(&k).map(String::from));
    for account in std::iter::once(account).chain(shown) {
        let Some(group) = crate::boundary::group_of(cfg, &account) else { continue };
        let group = group.name.trim();
        if caller.is_some_and(|caller| {
            crate::letout::lets_in(caller, key, group)
                || caller_bot.is_some_and(|bot_id| crate::letout::lets_bot_in(bot_id, key, group))
        }) {
            continue;
        }
        let reader = boundary_reader_for(cfg, board, archived, from);
        if !crate::boundary::may_read(cfg, reader.as_ref(), &account) {
            return Ok(Some((title, group.to_string())));
        }
    }
    Ok(None)
}

fn boundary_may(engine: &Handle, from: &From, name: &str, key: &str) -> Result<(), String> {
    if !is_restricted(from) {
        return Ok(());
    }
    if !READS_TEXT.contains(&name) {
        return Ok(());
    }
    let cfg = cfg()?;
    // Look up both target and caller against one consistent `(board, archived)` snapshot so an
    // archived session keeps its account-group restriction for transcript and side-conversation reads.
    let (board, archived) = engine.snapshot();
    boundary_may_read_in(&cfg, &board, &archived, from, key)
}

/// Whether the session running the `codealong` command may read the session `key` (its `lets`),
/// and when a boundary group keeps it from it, with `ask`, its ask to (letout.rs `hold_read`), which
/// `said` says. A window, your phone and your own terminal read anything: nothing to ask.
fn read_ask(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::ReadAsk = c.read()?;
    let cfg = cfg()?;
    read_ask_with(engine, &cfg, c.from, c.session()?, p.ask)
}

/// `read_ask` under the settings `cfg`, which a test's server is given (cli/client.rs).
pub(crate) fn read_ask_with(engine: &Handle, cfg: &config::Config, from: &From, key: &str, ask: bool) -> Result<Value, String> {
    let (board, archived) = engine.snapshot();
    let refused = |said: String| to_value(crate::letout::Reading { lets: false, said: Some(said) });
    // One this Mac's groups can't place stays turned down: there's nothing to name for you.
    let (title, group) = match boundary_keeper(cfg, &board, &archived, from, key) {
        Ok(None) => return to_value(crate::letout::Reading { lets: true, said: None }),
        Ok(Some(kept)) => kept,
        Err(why) => return refused(why),
    };
    let why = boundary_refused(&title, &group);
    // Only the session that ran the command can be asked on; another Mac's boundaries are its own.
    let From::Command(Some(reader)) = from else { return refused(why) };
    if !(ask && board.session(reader).is_some()) {
        return refused(why);
    }
    let said = crate::letout::hold_read(engine, reader, key, &title, &group)?;
    refused(said)
}

/// Turns down what an orchestrator's session may not ask for (schedules/orchestrate.rs
/// `refused`), as the `codealong` command it runs asks it: told apart by the session the command
/// found, which the board marks as its orchestrator's (`Session::orchestrator`).
fn orchestrator_may(engine: &Handle, from: &From, name: &str) -> Result<(), String> {
    let From::Command(Some(caller)) = from else { return Ok(()) };
    let (board, archived) = engine.snapshot();
    match crate::schedules::orchestrate::refused_to_in(&board, &archived, caller, name) {
        Some(why) => Err(why),
        None => Ok(()),
    }
}

/// Whether the `codealong` command may ask for `name` with these params, and the words it's refused
/// in: what a call that isn't one of Codealong's own windows' is held to (calls/who.rs `windows_own`).
pub(crate) fn command_may(name: &str, params: &Value) -> Result<(), String> {
    asked(&From::Command(None), name, params).map(|_| ())
}

/// The request `name`, when `from` may ask for it on this device with these params.
fn asked(from: &From, name: &str, params: &Value) -> Result<&'static Request, String> {
    let req = find(name).ok_or_else(|| format!("Codealong doesn't know how to {name}."))?;
    if matches!(from, From::Command(_)) {
        (req.command)(params)?;
    }
    Ok(req)
}

/// Asks another device for `req`, waiting as long as the request says, else as its kind takes:
/// a read briefly, an action longer (it may start an app, or type into a terminal).
fn ask(peers: &Peers, req: &Request, device: &str, params: Value) -> Result<Value, String> {
    peers.ask(device, req.name, params, waits(req))
}

/// How long another device is given to answer `req`.
fn waits(req: &Request) -> Duration {
    let kind = if api::reach(req.name) == Some(Reach::Read) { Duration::from_secs(15) } else { Duration::from_secs(40) };
    req.wait.unwrap_or(kind)
}

/// A request's answer as the type it is, for a window's command.
pub fn typed<T: DeserializeOwned>(v: Value) -> Result<T, String> {
    serde_json::from_value(v).map_err(|e| e.to_string())
}

/// How a device says it doesn't know a request (`answer`), as every Mac since 2026-09-29 says it.
pub const UNKNOWN: &str = "doesn't know how to";

/// Answers a linked device's request (peers.rs has checked it may make it) as a window's would be.
/// `yours`: the device only watches (a phone), or one of its windows asks (`asked_by_window`), so
/// what it sends is yours.
pub fn answer(engine: &Handle, name: &str, params: Value, yours: bool) -> Result<Value, String> {
    let req = find(name).filter(|r| r.only_here.is_none()).ok_or_else(|| format!("Codealong on this device {UNKNOWN} {name} yet; update it here."))?;
    let key = params.get("key").and_then(Value::as_str).unwrap_or_default().to_string();
    let from = if yours { From::Phone } else { From::Device };
    boundary_may(engine, &from, name, &key)?;
    (req.here)(engine, &Call { key: &key, params: &params, from: &from })
}

fn bot_home(engine: &Handle, c: &Call) -> Result<Value, String> {
    if !matches!(c.from, From::Device) {
        return Err("Only a linked computer can make this request.".into());
    }
    crate::bots::home::answer(engine, c.read()?).map_err(words)
}

fn cfg() -> Result<std::sync::Arc<config::Config>, String> {
    config::current().map_err(words)
}

pub(crate) fn to_value<T: serde::Serialize>(v: T) -> Result<Value, String> {
    serde_json::to_value(v).map_err(|e| e.to_string())
}


#[cfg(test)]
mod tests {
    use super::*;

    /// The command merges nothing, run here or asked of another device, by an agent or by hand;
    /// a window and another device's merge box still may.
    #[test]
    fn the_command_never_merges_a_pr() {
        let merge = serde_json::json!({ "repo": "northwind/web", "number": 12, "id": "PR_12", "op": { "op": "merge", "method": "squash", "head": "1a2b3c4d" } });
        assert!(command_may_ask(api::PR_MERGE, &merge).unwrap_err().contains("the `codealong` command doesn't merge"));
        let engine = Handle::for_tests();
        crate::procs::stand_in::set(Some(Box::new(|program, _, _, _| panic!("{program} was run for the command"))));
        for from in [From::Command(None), From::Command(Some("claude:claude:agent".into()))] {
            assert!(local(&engine, &from, api::PR_MERGE, "", merge.clone()).unwrap_err().contains("the `codealong` command doesn't merge"), "{from:?}");
        }
        crate::procs::stand_in::set(None);
        assert!(asked(&From::Here, api::PR_MERGE, &merge).is_ok() && asked(&From::Device, api::PR_MERGE, &merge).is_ok() && asked(&From::Phone, api::PR_MERGE, &merge).is_ok());
    }

    /// Only the command names the session that asked for a start, and only as the one that ran
    /// it: another device's start can't make a helper of a session here.
    #[test]
    fn only_the_command_names_who_asked_for_a_start() {
        let spec = crate::start::StartSpec { lane_id: "/r/app".into(), account: "codex".into(), place: crate::start::Place::Background, prompt: String::new(), model: None, effort: None, worktree: false, todos: Vec::new(), from: Some("claude:claude:boss".into()), helper: true, report: true, incognito: false , picked_by: None};
        let named = |s: &crate::start::StartSpec| (s.from.clone(), s.helper, s.report);
        assert_eq!(named(&asked_by(spec.clone(), &From::Command(Some("claude:claude:boss".into())))), (Some("claude:claude:boss".into()), true, true));
        for from in [From::Command(Some("claude:claude:other".into())), From::Command(None), From::Device, From::Phone, From::Here] {
            assert_eq!(named(&asked_by(spec.clone(), &from)), (None, false, false));
        }
    }

    /// An emblem given by hand is one thing at a time, an emoji one emoji, a picture one that reads
    /// as a PNG; a bot's session wears its bot's face, which is the bot's to change, though what
    /// it shows may be asked.
    #[test]
    fn an_emblem_given_is_one_thing_and_a_bots_session_wears_its_bots() {
        let bot = crate::model::SessionBot { id: "b-1".into(), slug: "kestrel".into(), name: "Kestrel".into(), n: 1, current: true, ..Default::default() };
        let sessions = vec![crate::fixtures::session("claude:northwind:one"), crate::model::Session { bot: Some(bot), ..crate::fixtures::session("claude:northwind:bot") }];
        let engine = Handle::over(crate::model::Board { lanes: vec![crate::fixtures::lane("/work", sessions)], ..Default::default() });
        let ask = |key: &str, params: Value| session::emblem(&engine, &Call { key, params: &params, from: &From::Command(None) });

        let refused = ask("claude:northwind:bot", json!({ "emoji": "🦜" })).unwrap_err();
        assert!(refused.contains("bot edit kestrel"), "{refused}");
        let draw = session::emblem_draw(&engine, &Call { key: "claude:northwind:bot", params: &json!({ "words": "a heron" }), from: &From::Command(None) }).unwrap_err();
        assert!(draw.contains("bot edit kestrel"), "{draw}");
        let shown: api::EmblemShown = typed(ask("claude:northwind:bot", json!({})).unwrap()).unwrap();
        assert!(!shown.given, "what it shows may be asked");
        assert!(ask("claude:northwind:one", json!({ "emoji": "🦜", "reset": true })).unwrap_err().contains("one of"));
        assert!(ask("claude:northwind:one", json!({ "emoji": "two words" })).unwrap_err().contains("isn't one emoji"));
        assert!(ask("claude:northwind:one", json!({ "picture": "bm90IGEgcGljdHVyZQ==" })).unwrap_err().contains("PNG"));
        assert!(ask("claude:northwind:one", json!({ "picture": "not base64!" })).is_err());
        assert!(ask("claude:northwind:gone", json!({})).is_err());
    }

    /// A message you send takes an archived session out of the archive, from a window, your phone
    /// or another Mac; an agent's message here leaves your archive alone.
    #[test]
    fn a_message_takes_a_session_out_of_the_archive_unless_an_agent_sent_it() {
        for from in [From::Here, From::Phone, From::Device] {
            assert!(unarchives(&from, true), "{from:?}");
            assert!(!unarchives(&from, false), "{from:?}");
        }
        for from in [From::Command(Some("claude:claude:boss".into())), From::Command(None)] {
            assert!(!unarchives(&from, true), "{from:?}");
        }
    }

    /// A message from the session that started a helper and marked it done takes it out of Done
    /// first, as the board a send reads lists nothing archived: it once said the helper "isn't on
    /// the board any more" (2026-12-22). What doesn't go puts it back. One its user put away stays
    /// there, with why.
    #[test]
    fn a_helper_its_starter_marked_done_is_brought_back_for_its_message() {
        use crate::model::{DoneKept, Helper, Session, Status};
        let (boss, key) = ("claude:northwind:boss", "claude:northwind:helper");
        let at = crate::util::now_ms();
        let done = |by_starter: bool| Session {
            archived: true,
            live: false,
            status: Status::Stopped,
            helper: Some(Helper { parent: Some(boss.into()), report: true, ..Default::default() }),
            done: Some(DoneKept { at, until: at + 3 * crate::util::DAY_MS, by_starter, ..Default::default() }),
            ..crate::fixtures::session(key)
        };
        let on = |s: Session| Handle::for_tests_archiving(crate::model::Board { lanes: vec![crate::fixtures::lane("/work", vec![crate::fixtures::session(boss), s])], ..Default::default() });
        let from = From::Command(Some(boss.into()));

        let (engine, moved) = on(done(true));
        assert_eq!(back_for_its_starter(&engine, &from, key), Ok(true));
        assert!(engine.read(|b| b.session(key).is_some_and(|(_, s)| !s.archived)), "listed again, for the send to find");
        assert_eq!(back_for_its_starter(&engine, &from, key), Ok(false), "back already");
        assert_eq!(*moved.lock().unwrap(), [(key.to_string(), false)]);

        // An account no settings have, on any machine, so nothing goes: it's Done again.
        let (engine, moved) = on(Session { account: "no such account".into(), ..done(true) });
        let params = json!({ "text": "Make the logo bigger." });
        let why = send_prompt(&engine, &Call { key, params: &params, from: &from }).unwrap_err();
        assert!(why.contains("no account named no such account"), "{why}");
        assert_eq!(*moved.lock().unwrap(), [(key.to_string(), false), (key.to_string(), true)]);

        for (s, from) in [(done(false), from.clone()), (Session { done: None, ..done(true) }, from.clone()), (done(true), From::Command(Some("claude:northwind:other".into()))), (done(true), From::Command(None))] {
            let (engine, moved) = on(s);
            let why = back_for_its_starter(&engine, &from, key).unwrap_err();
            assert!(why.contains("nothing was sent") && why.contains(&format!("codealong session transcript {key}")), "{why}");
            assert!(moved.lock().unwrap().is_empty());
        }
        // Yours is `unarchive_to_send`'s, and one that moved is the send's, which names its copy.
        assert_eq!(back_for_its_starter(&on(done(false)).0, &From::Here, key), Ok(false));
        let moved_on = Session { moved_to: Some("claude:atlas:copy".into()), ..done(true) };
        assert_eq!(back_for_its_starter(&on(moved_on).0, &from, key), Ok(false));
    }

    /// An agent files its helper as it's told to, though you put it away first: yours stands, so
    /// its message doesn't bring the helper back (found in Codex's review of #1085).
    #[test]
    fn an_agent_marking_done_what_you_put_away_leaves_it_yours() {
        use crate::model::{DoneKept, Helper, Session, Status};
        let (boss, key) = ("claude:northwind:boss", "claude:northwind:helper");
        let from = From::Command(Some(boss.into()));
        let at = crate::util::now_ms();
        for done in [Some(DoneKept { at, until: at + crate::util::DAY_MS, ..Default::default() }), None] {
            let helper = Session { archived: true, live: false, status: Status::Stopped, helper: Some(Helper { parent: Some(boss.into()), report: true, ..Default::default() }), done, ..crate::fixtures::session(key) };
            let (engine, moved) = Handle::for_tests_archiving(crate::model::Board { lanes: vec![crate::fixtures::lane("/work", vec![crate::fixtures::session(boss), helper])], ..Default::default() });
            let said = local(&engine, &from, api::SESSION_DONE, key, json!({ "archive": true })).unwrap();
            assert_eq!(said["done"], false, "nothing to undo: {said}");
            assert!(said["message"].as_str().unwrap().contains("done with already"), "{said}");
            let text = json!({ "text": "Make the logo bigger." });
            assert!(send_prompt(&engine, &Call { key, params: &text, from: &from }).unwrap_err().contains("nothing was sent"));
            assert!(moved.lock().unwrap().is_empty(), "left where you put it");
        }
    }

    /// What you write to a bot's session goes in its conversation as yours, as a send and a resume
    /// on it both note it (`ToBot`): a resume once didn't, and the turn it began showed as one you
    /// didn't start, folded away, with nothing of what you wrote. From a window or your phone, as
    /// of before it went; not an agent's message or another device's, nothing written, a session
    /// the bot had before, or what only opened its app to paste.
    #[test]
    fn what_you_write_to_a_bots_session_goes_in_its_conversation_as_yours() {
        let dir = crate::fixtures::scratch("bot-heard");
        let bot = |n: u32, current: bool| crate::model::SessionBot { id: "b-1".into(), slug: "atlas".into(), name: "Atlas".into(), n, current, ..Default::default() };
        let (now, before) = ("claude:northwind:bot-2", "claude:northwind:bot-1");
        let sessions = vec![crate::model::Session { bot: Some(bot(2, true)), ..crate::fixtures::session(now) }, crate::model::Session { bot: Some(bot(1, false)), ..crate::fixtures::session(before) }];
        let engine = Handle::over(crate::model::Board { lanes: vec![crate::fixtures::lane("/work", sessions)], ..Default::default() });
        let went = crate::send::sent("Sent.".into());
        let tell = |from: &From, key: &str, text: &str, sent: &crate::send::Sent| ToBot::of(&engine, from, key, text).went(&dir, key, text, sent);
        let heard = || crate::bots::voice::read_in(&dir, "b-1").into_iter().map(|e| (e.kind, e.text, e.session, e.n)).collect::<Vec<_>>();

        let asked = crate::util::now_ms();
        tell(&From::Here, now, " Did we sort the folder? ", &went);
        tell(&From::Phone, now, "And the readme?", &went);
        let you = |text: &str| (crate::bots::voice::Kind::You, text.to_string(), now.to_string(), 2);
        assert_eq!(heard(), [you("Did we sort the folder?"), you("And the readme?")]);
        assert!(crate::bots::voice::read_in(&dir, "b-1").iter().all(|e| e.at >= asked && e.at <= crate::util::now_ms()));

        for from in [From::Command(Some("claude:northwind:boss".into())), From::Command(None), From::Device] {
            tell(&from, now, "From an agent", &went);
        }
        tell(&From::Here, now, "  ", &went);
        tell(&From::Here, before, "To the one it had before", &went);
        tell(&From::Here, now, "Only on the clipboard", &crate::send::opened("Open in its app.".into()));
        tell(&From::Here, now, "Queued while busy", &crate::send::Sent { queued: Some("q-held-1".into()), ..crate::send::sent("Queued.".into()) });
        crate::bots::voice::drop_queued_in(&dir, "b-1", now, "q-held-1", &[]);
        assert_eq!(heard().len(), 2, "{:?}", heard());
    }

    /// A message that resumes a bot's stopped session from a window (its box, when the session
    /// isn't running) goes in its conversation as yours, once, as a send's does: it once didn't.
    #[test]
    fn a_message_that_resumes_a_bots_session_goes_in_its_conversation_as_yours() {
        let dir = crate::fixtures::scratch("bot-resume-heard");
        let key = "claude:northwind:bot-2";
        let bot = crate::model::SessionBot { id: "b-1".into(), slug: "atlas".into(), name: "Atlas".into(), n: 2, current: true, ..Default::default() };
        let stopped = crate::model::Session { live: false, status: crate::model::Status::Idle, bot: Some(bot), ..crate::fixtures::session(key) };
        let engine = Handle::over(crate::model::Board { lanes: vec![crate::fixtures::lane("/work", vec![stopped])], ..Default::default() });
        let params = json!({ "resume": { "place": "terminal" }, "prompt": "Did we sort the folder?" });
        let mut asked = None;
        let resumed = resume_with(&engine, &Call { key, params: &params, from: &From::Here }, &dir, |_, k, p, _| {
            asked = Some((k.to_string(), p.prompt.clone()));
            Ok(crate::start::Resumed { key: None, sent: crate::send::sent("Resumed it in a terminal.".into()) })
        });
        assert!(resumed.is_ok(), "{resumed:?}");
        assert_eq!(asked, Some((key.to_string(), "Did we sort the folder?".to_string())));
        let said = crate::bots::voice::read_in(&dir, "b-1");
        assert_eq!(said.iter().map(|e| (e.kind, e.text.as_str(), e.session.as_str(), e.n)).collect::<Vec<_>>(), [(crate::bots::voice::Kind::You, "Did we sort the folder?", key, 2)]);
    }

    /// What's written to a bot's session grown past the context cap, once its turn is over, goes
    /// to the bot, whose next run starts another session from its notes with it: sent from its box
    /// or resuming it from there, yours noted in its conversation as yours and an agent's told as
    /// that session's. Into a turn going on, under the cap, from another device or with nothing
    /// written, it goes where it was sent.
    #[test]
    fn what_is_written_to_a_bots_session_grown_past_the_cap_goes_to_the_bot() {
        use crate::model::{ContextUse, Session, SessionBot, Status};
        let dir = crate::fixtures::scratch("bot-outgrown");
        let key = "claude:northwind:bot-2";
        let bot = crate::bots::Bot { id: "b-1".into(), slug: "atlas".into(), name: "Atlas".into(), ..Default::default() };
        let item = crate::bots::Item { bot: bot.clone(), session: Some(key.into()), kept: Some(key.into()), n: 2, ..Default::default() };
        let mark = SessionBot { id: "b-1".into(), slug: "atlas".into(), name: "Atlas".into(), n: 2, current: true, ..Default::default() };
        let session = |status: Status, used: u64| Session { status, context: Some(ContextUse { used, window: Some(1_000_000) }), bot: Some(mark.clone()), ..crate::fixtures::session(key) };
        let on = |s: Session| Handle::over(crate::model::Board { lanes: vec![crate::fixtures::lane("/work", vec![s])], bots: vec![item.clone()], ..Default::default() });
        let over = crate::bots::CONTEXT_CAP + 1;
        let fired = || crate::schedules::load_runs_in(&dir).unwrap().fired.into_iter().map(|f| (f.schedule, f.text, f.codealong)).collect::<Vec<_>>();
        // Settings are read for an agent's message alone, to see where its boundary group lets it go.
        fn unread() -> Result<std::sync::Arc<config::Config>, String> {
            panic!("read the settings for a message that isn't an agent's")
        }
        let heard = || crate::bots::voice::read_in(&dir, "b-1").into_iter().map(|e| (e.kind, e.text, e.session)).collect::<Vec<_>>();

        let went = to_outgrown_bot(&on(session(Status::Idle, over)), &From::Here, key, " Did we sort the folder? ", &dir, unread).expect("to the bot").unwrap();
        assert!(!went.opened && went.to_bot && went.message.contains("past 300k tokens") && went.message.contains("Atlas"), "{went:?}");
        assert_eq!(fired(), [("b-1".to_string(), "Did we sort the folder?".to_string(), false)]);
        assert_eq!(heard(), [(crate::bots::voice::Kind::You, "Did we sort the folder?".to_string(), String::new())]);
        // An agent's goes to the bot too, told as from another session, not noted as yours.
        assert!(to_outgrown_bot(&on(session(Status::Unread, over)), &From::Command(None), key, "The build is green.", &dir, unread).is_some_and(|w| w.is_ok()));
        assert_eq!(fired()[1], ("b-1".to_string(), "From another session:\n\nThe build is green.".to_string(), true));
        assert_eq!(heard().len(), 1);

        // Resuming it, stopped, from its box: to the bot, and it isn't resumed.
        let stopped = on(Session { live: false, ..session(Status::Idle, over) });
        let params = json!({ "resume": { "place": "terminal" }, "prompt": "And the readme?" });
        let resumed = resume_with(&stopped, &Call { key, params: &params, from: &From::Here }, &dir, |_, _, _, _| panic!("resumed the session grown past the cap"));
        assert!(resumed.is_ok(), "{resumed:?}");
        assert_eq!(fired().last().map(|f| f.1.as_str()), Some("And the readme?"));
        assert_eq!(heard().last().map(|h| h.1.as_str()), Some("And the readme?"));

        // Where it goes as before.
        assert!(to_outgrown_bot(&on(session(Status::Working, over)), &From::Here, key, "Also the tests", &dir, unread).is_none(), "into its turn");
        assert!(to_outgrown_bot(&on(session(Status::Idle, crate::bots::CONTEXT_CAP)), &From::Here, key, "Hello", &dir, unread).is_none(), "at the cap");
        assert!(to_outgrown_bot(&on(session(Status::Idle, over)), &From::Device, key, "Hello", &dir, unread).is_none(), "another device's");
        assert!(to_outgrown_bot(&on(session(Status::Idle, over)), &From::Here, key, "  ", &dir, unread).is_none(), "nothing written");
        let not_its = Handle::over(crate::model::Board { lanes: vec![crate::fixtures::lane("/work", vec![session(Status::Idle, over)])], ..Default::default() });
        assert!(to_outgrown_bot(&not_its, &From::Here, key, "Hello", &dir, unread).is_none(), "no bot keeps it");
        // A command of yours for its shell runs there or is refused, never words for the next session.
        assert!(to_outgrown_bot(&on(session(Status::Idle, over)), &From::Here, key, " !ls", &dir, unread).is_none(), "a command for its shell");
        let mut ran = None;
        let shell = json!({ "resume": { "place": "terminal" }, "prompt": "!ls" });
        let resumed = resume_with(&stopped, &Call { key, params: &shell, from: &From::Here }, &dir, |_, _, p, _| {
            ran = Some(p.prompt.clone());
            Ok(crate::start::Resumed { key: None, sent: crate::send::sent("Resumed it in a terminal.".into()) })
        });
        assert!(resumed.is_ok() && ran.as_deref() == Some("!ls"), "resumed with its command: {resumed:?}");
        // An agent whose boundary group keeps what it says in is refused as before, not passed on.
        let mut walled = config::Config::default();
        walled.boundaries.push(config::BoundaryCfg {
            name: "Work".into(),
            accounts: vec!["work".into()],
            ..config::BoundaryCfg::default()
        });
        let agent = Session { account: "work".into(), ..crate::fixtures::session("claude:work:agent") };
        let with_agent = |agent: Session| Handle::over(crate::model::Board { lanes: vec![crate::fixtures::lane("/work", vec![session(Status::Idle, over), agent])], bots: vec![item.clone()], ..Default::default() });
        let walled_cfg = || Ok(std::sync::Arc::new(walled.clone()));
        assert!(to_outgrown_bot(&with_agent(agent.clone()), &From::Command(Some(agent.key.clone())), key, "The keys are in the vault.", &dir, walled_cfg).is_none(), "out of its boundary");
        let open = Session { account: "atlas".into(), ..crate::fixtures::session("claude:atlas:agent") };
        assert!(to_outgrown_bot(&with_agent(open.clone()), &From::Command(Some(open.key.clone())), key, "The build is green.", &dir, walled_cfg).is_some_and(|w| w.is_ok()), "in no group");
        assert_eq!(fired().len(), 4);
        assert_eq!(fired()[3].1, format!("From the session “Title {}” ({}):\n\nThe build is green.", open.key, open.key));
    }

    /// What's written to a session its bot has gone on from (an earlier one, archived as another
    /// took its place) goes to the bot, and the session is left done: neither taken out of the
    /// archive nor resumed, where it would be a session of yours that no longer speaks for its bot.
    /// One that came back and is at work takes it into its turn; the bot's own session, another
    /// device's message and a command for its shell go where they were sent.
    #[test]
    fn what_is_written_to_a_session_its_bot_has_gone_on_from_goes_to_the_bot() {
        use crate::model::{Session, SessionBot, Status};
        let dir = crate::fixtures::scratch("bot-gone-on");
        let (earlier, now) = ("claude:northwind:bot-1", "claude:northwind:bot-2");
        let bot = crate::bots::Bot { id: "b-1".into(), slug: "atlas".into(), name: "Atlas".into(), ..Default::default() };
        let past = vec![crate::schedules::PastSession { key: earlier.into(), n: 1, ..Default::default() }];
        let item = crate::bots::Item { bot, session: Some(now.into()), kept: Some(now.into()), n: 2, past, ..Default::default() };
        let mark = |n, current| SessionBot { id: "b-1".into(), slug: "atlas".into(), name: "Atlas".into(), n, current, ..Default::default() };
        let done = Session { live: false, archived: true, status: Status::Idle, bot: Some(mark(1, false)), ..crate::fixtures::session(earlier) };
        let its_own = Session { status: Status::Idle, bot: Some(mark(2, true)), ..crate::fixtures::session(now) };
        let on = |s: Session| Handle::for_tests_extracted(crate::model::Board { lanes: vec![crate::fixtures::lane("/work", vec![s, its_own.clone()])], bots: vec![item.clone()], ..Default::default() });
        fn unread() -> Result<std::sync::Arc<config::Config>, String> {
            panic!("read the settings for a message that isn't an agent's")
        }
        let fired = || crate::schedules::load_runs_in(&dir).unwrap().fired.into_iter().map(|f| (f.schedule, f.text)).collect::<Vec<_>>();

        // Resumed from its box with what you wrote, archived and off the board as the bot went on.
        let engine = on(done.clone());
        assert!(engine.board().session(earlier).is_none(), "archived, off the board");
        let params = json!({ "resume": { "place": "terminal" }, "prompt": "Can you check the service health?" });
        let resumed = resume_with(&engine, &Call { key: earlier, params: &params, from: &From::Here }, &dir, |_, _, _, _| panic!("resumed a session its bot went on from"));
        let sent = resumed.expect("to the bot");
        assert!(sent["toBot"] == true && sent["message"].as_str().is_some_and(|m| m.contains("Atlas")), "{sent}");
        assert_eq!(fired(), [("b-1".to_string(), "Can you check the service health?".to_string())]);
        assert_eq!(crate::bots::voice::read_in(&dir, "b-1").last().map(|e| (e.kind, e.text.clone())), Some((crate::bots::voice::Kind::You, "Can you check the service health?".to_string())));
        assert!(engine.board().session(earlier).is_none() && engine.archived().contains(earlier), "left in the archive");

        // One that came back as a session of yours: to the bot once its turn is over, into its turn while it works.
        let back = Session { live: true, archived: false, status: Status::Unread, ..done.clone() };
        assert!(to_bot_gone_on(&on(back.clone()), &From::Here, earlier, "And the disk?", &dir, unread).is_some_and(|w| w.is_ok()));
        assert_eq!(fired().last().map(|f| f.1.as_str()), Some("And the disk?"));
        assert!(to_bot_gone_on(&on(Session { status: Status::Working, ..back }), &From::Here, earlier, "Stop", &dir, unread).is_none(), "into its turn");

        // Where it goes as before.
        assert!(to_bot_gone_on(&on(done.clone()), &From::Here, now, "Hello", &dir, unread).is_none(), "the bot's own session");
        assert!(to_bot_gone_on(&on(done.clone()), &From::Device, earlier, "Hello", &dir, unread).is_none(), "another device's");
        assert!(to_bot_gone_on(&on(done.clone()), &From::Here, earlier, "!ls", &dir, unread).is_none(), "a command for its shell");
        let no_bot = Handle::for_tests_extracted(crate::model::Board { lanes: vec![crate::fixtures::lane("/work", vec![done])], ..Default::default() });
        assert!(to_bot_gone_on(&no_bot, &From::Here, earlier, "Hello", &dir, unread).is_none(), "no bot had it");
        assert_eq!(fired().len(), 2);
    }

    /// Another session's message to the session of a bot you paused goes to the bot, where it waits
    /// until you resume it, even into a turn of its; yours goes where you sent it, as does anyone's
    /// once the bot is resumed.
    #[test]
    fn another_sessions_message_to_a_paused_bots_session_waits_with_the_bot() {
        use crate::model::{Session, SessionBot, Status};
        use crate::send::Sender;
        let dir = crate::fixtures::scratch("bot-paused");
        let key = "claude:northwind:bot-2";
        let on = |paused: bool, status: Status| {
            let bot = crate::bots::Bot { id: "b-1".into(), slug: "atlas".into(), name: "Atlas".into(), paused, ..Default::default() };
            let mark = SessionBot { id: "b-1".into(), slug: "atlas".into(), name: "Atlas".into(), n: 2, current: true, paused, ..Default::default() };
            let s = Session { status, bot: Some(mark), ..crate::fixtures::session(key) };
            let item = crate::bots::Item { bot, session: Some(key.into()), kept: Some(key.into()), n: 2, ..Default::default() };
            Handle::over(crate::model::Board { lanes: vec![crate::fixtures::lane("/work", vec![s])], bots: vec![item], ..Default::default() })
        };
        let cfg = || Ok(std::sync::Arc::new(config::Config::default()));
        let fired = || crate::schedules::load_runs_in(&dir).unwrap().fired.into_iter().map(|f| (f.text.clone(), f.waits_out_a_pause())).collect::<Vec<_>>();
        for sender in [Sender::Agent(None), Sender::AgentFyi(None), Sender::LinkedHelper { from: "@mini:codex:c:h".into(), parent: key.into(), fyi: false }] {
            let went = to_paused_bot(&on(true, Status::Working), &sender, key, "The build is green.", &dir, cfg).expect("to the bot").unwrap();
            assert!(went.to_bot && went.message == "Atlas is paused, so this waits until its user resumes it.", "{went:?}");
            assert_eq!(fired().last(), Some(&("From another session:\n\nThe build is green.".to_string(), true)));
        }
        assert_eq!(fired().len(), 3);
        for sender in [Sender::You, Sender::Elsewhere, Sender::OutLoud, Sender::Side(None)] {
            assert!(to_paused_bot(&on(true, Status::Idle), &sender, key, "Hello", &dir, cfg).is_none(), "{sender:?}");
        }
        assert!(to_paused_bot(&on(false, Status::Idle), &Sender::Agent(None), key, "Hello", &dir, cfg).is_none(), "resumed");
        assert_eq!(fired().len(), 3);
    }

    /// What you send a helper from a window or your phone makes it yours; an agent's message
    /// gives it back; another Mac's, which an agent there may have sent, changes nothing.
    #[test]
    fn a_message_you_send_a_helper_makes_it_yours_and_an_agents_gives_it_back() {
        assert_eq!((talks(&From::Here), talks(&From::Phone)), (Some(true), Some(true)));
        assert_eq!((talks(&From::Command(Some("claude:claude:boss".into()))), talks(&From::Command(None))), (Some(false), Some(false)));
        assert_eq!(talks(&From::Device), None);
    }

    #[test]
    fn a_review_from_another_device_submits_only_the_draft_it_showed() {
        let found = |stamp: &str, n: u64| Some((stamp.to_string(), n, n));
        assert!(draft_shown(None, None, 7).is_ok());
        assert!(draft_shown(found("ab", 3), Some("ab"), 7).is_ok());
        // Gone since it was shown: the review goes alone.
        assert!(draft_shown(None, Some("ab"), 7).is_ok());
        assert!(draft_shown(found("ab", 1), None, 7).unwrap_err().contains("with 1 comment,"));
        // Edited since, as many comments as before.
        assert!(draft_shown(found("cd", 3), Some("ab"), 7).unwrap_err().contains("changed since it was shown"));
        // More comments than were read: one past them could have changed unseen.
        assert!(draft_shown(Some(("ab".into(), 101, 100)), Some("ab"), 7).unwrap_err().contains("101 comments, more than"));
    }

    /// A picture a reply on another device shows is asked for by its path only of a Mac that
    /// reads one, comes a part at a time, and none bigger than a window shows.
    #[test]
    fn a_picture_from_another_device_comes_a_part_at_a_time() {
        let sent = find(api::SENT_FILE).unwrap();
        assert_eq!((sent.knows)(&json!({ "cursor": 4, "n": 1, "file": 0, "from": 0 })), None);
        assert_eq!((sent.knows)(&json!({ "cursor": 4, "n": 1, "file": u32::MAX, "from": 0, "path": "/tmp/a.png" })).map(|(word, _)| word), Some(codealong_peer::proto::SENT_PICTURES));

        assert_eq!((sent.knows)(&json!({ "file": 0, "asset": "cuts/a.mp4" })).map(|(word, _)| word), Some(codealong_peer::proto::HTML_ASSETS));

        let picture: Vec<u8> = (0..2500u32).map(|i| i as u8).collect();
        let answer = |whole: &[u8], changed: i64, from: u64| {
            let at = (from as usize).min(whole.len());
            let part = &whole[at..(at + 1000).min(whole.len())];
            api::FilePart { data: data_encoding::BASE64.encode(part), size: whole.len() as u64, changed }
        };
        let mut asked = Vec::new();
        let got = whole_picture("/tmp/kestrel/after.png", |from| {
            asked.push(from);
            Ok(answer(&picture, 1, from))
        });
        assert_eq!(got.unwrap(), picture);
        assert_eq!(asked, vec![0, 1000, 2000]);

        // Changed while it came, smaller or the same size: read again from the start, all of the
        // version it is now.
        let redrawn: Vec<u8> = picture.iter().map(|b| b.wrapping_add(1)).collect();
        let smaller = picture[..1500].to_vec();
        for now in [redrawn, smaller] {
            let mut asked = Vec::new();
            let got = whole_picture("/tmp/kestrel/after.png", |from| {
                asked.push(from);
                Ok(if asked.len() == 1 { answer(&picture, 1, from) } else { answer(&now, 2, from) })
            });
            assert_eq!(got.unwrap(), now);
            assert_eq!(asked[..3], [0, 1000, 0]);
        }
        // One that changes on every read isn't kept half of one and half of another.
        let mut version = 0;
        let changing = whole_picture("/tmp/kestrel/after.png", |from| {
            version += 1;
            Ok(answer(&picture, version, from))
        });
        assert_eq!(changing.unwrap_err(), "after.png kept changing while it came: try again once it's done.");
        // Nor one that ends short of the size it said.
        let short = whole_picture("/tmp/kestrel/after.png", |from| Ok(if from < 2000 { answer(&picture, 1, from) } else { api::FilePart { data: String::new(), size: 2500, changed: 1 } }));
        assert_eq!(short.unwrap_err(), "after.png didn't arrive whole.");

        let big = whole_picture("/tmp/kestrel/poster.png", |_| Ok(api::FilePart { data: String::new(), size: 21 * 1024 * 1024, changed: 1 }));
        assert_eq!(big.unwrap_err(), "poster.png is over 20 MB, too big to show here.");
        let away = whole_picture("/tmp/kestrel/after.png", |_| Err("Atlas mini isn't connected.".to_string()));
        assert_eq!(away.unwrap_err(), "Atlas mini isn't connected.");
    }

    /// One of your machines' or a teammate's: whoever has it is asked once.
    #[test]
    fn an_image_from_another_machine_is_asked_for_once_and_kept() {
        let images = crate::fixtures::scratch("fetched-i");
        let bytes = b"\x89PNG\r\n\x1a\nspool";
        // Its name is its bytes', wherever it's kept.
        let path = crate::attachments::keep_image_in(&crate::fixtures::scratch("fetched-there"), bytes).unwrap();
        let mut asked = 0;
        for _ in 0..2 {
            fetched_into(&images, "maya", &path, || { asked += 1; Ok(api::Image { data: data_encoding::BASE64.encode(bytes), mime: "image/png".into() }) }).unwrap();
        }
        assert_eq!((asked, std::fs::read(images.join(path.trim_start_matches("images/"))).unwrap()), (1, bytes.to_vec()));
        let away = fetched_into(&images, "maya", "images/0123456789abcdef.png", || Err("Their computer is offline.".into()));
        assert_eq!(away.unwrap_err(), "Their computer is offline.");
        let words = fetched_into(&images, "maya", "images/0123456789abcdef.png", || Ok(api::Image { data: data_encoding::BASE64.encode(b"words"), mime: "image/png".into() }));
        assert_eq!(words.unwrap_err(), "That isn't an image a window can show.");
    }

    #[test]
    fn a_prompt_for_another_device_has_its_images_and_files_kept_there_first() {
        use crate::attachments;
        let dirs = (crate::fixtures::scratch("carry-i"), crate::fixtures::scratch("carry-f"));
        let png = b"\x89PNG\r\n\x1a\nshot";
        let shot = attachments::keep_in(&dirs.0, &dirs.1, png, "shot.png").unwrap();
        let prompt = format!("Fix the spacing here:\n{}", shot.reference());
        let carry = |text: &str, answer: Result<Value, String>| {
            let mut text = json!(text);
            let mut asked = Vec::new();
            let done = carry_attachments_in(&mut text, (&dirs.0, &dirs.1), "Mini", &|_, _| Ok(()), |request, a| {
                asked.push((request.to_string(), a));
                answer.clone()
            });
            (done.map(|_| text), asked)
        };
        let kept_as = |path: &str| Ok(json!({ "reference": format!("![shot.png]({path})"), "path": path }));

        // Kept there under its name here: the prompt goes as it is, and the image went whole.
        let (sent, asked) = carry(&prompt, kept_as(&shot.path));
        assert_eq!(sent, Ok(json!(prompt)));
        assert_eq!(asked, vec![(api::IMAGE_KEEP.to_string(), json!({ "name": shot.path.strip_prefix(attachments::IMAGES).unwrap(), "data": data_encoding::BASE64.encode(png) }))]);
        // Kept under another name: the prompt names it so.
        let (sent, _) = carry(&prompt, kept_as("images/fedcba9876543210.png"));
        assert_eq!(sent, Ok(json!("Fix the spacing here:\n![shot.png](images/fedcba9876543210.png)")));
        // Nothing kept here to take: nothing's asked.
        let (sent, asked) = carry("images/0123456789abcdef.png, as it has it", kept_as(&shot.path));
        assert_eq!((sent, asked.len()), (Ok(json!("images/0123456789abcdef.png, as it has it")), 0));
        // A Mac from before images went between Macs says so, and nothing goes.
        let (sent, _) = carry(&prompt, Err(format!("Codealong on this device {UNKNOWN} image-keep yet; update it here.")));
        assert_eq!(sent, Err("Codealong on Mini takes images only once it's updated, so nothing was sent.".to_string()));
        // Any other file goes as a file, kept there as that machine keeps one of its own.
        let log = attachments::keep_in(&dirs.0, &dirs.1, b"line 1\n", "Crash report.log").unwrap();
        let prompt = format!("Why does it stop?\n{}", log.reference());
        let (sent, asked) = carry(&prompt, kept_as(&log.path));
        assert_eq!(sent, Ok(json!(prompt)));
        let (request, params) = asked.into_iter().next().unwrap();
        assert_eq!((request.as_str(), &params), (api::FILE_KEEP, &json!({ "name": "Crash-report.log", "data": data_encoding::BASE64.encode(b"line 1\n") })));
        let there = (crate::fixtures::scratch("carried-i"), crate::fixtures::scratch("carried-f"));
        let kept: api::Kept = typed(file_keep_in(&Call { key: "", params: &params, from: &From::Device }, &there.0, &there.1).unwrap()).unwrap();
        assert_eq!(kept.path, log.path);
        assert_eq!(std::fs::read(attachments::locate_in(&there.0, &there.1, &kept.path).unwrap()).unwrap(), b"line 1\n");
        let (sent, _) = carry(&prompt, Err(format!("Codealong on this device {UNKNOWN} file-keep yet; update it here.")));
        assert_eq!(sent, Err("Codealong on Mini takes files only once it's updated, so nothing was sent.".to_string()));
        // One too big for a request is said by its name, before anything's asked.
        let big = attachments::keep_in(&dirs.0, &dirs.1, &vec![b'x'; api::FILE_MAX_BYTES + 1], "export.csv").unwrap();
        let (sent, asked) = carry(&big.reference(), kept_as(&big.path));
        assert_eq!((sent, asked.len()), (Err("“export.csv” is over 20 MB, too big to send.".to_string()), 0));
        // By hand, the command has none kept there: it goes with the message that's checked.
        assert!(command_may_ask(api::FILE_KEEP, &params).is_err());
    }

    #[test]
    fn a_device_slow_with_its_images_holds_up_no_other_devices() {
        let mini = one_at_a_time("mini-turns");
        let _held = mini.lock().unwrap();
        // Another device's images go on meanwhile; the same device's wait their turn.
        assert!(one_at_a_time("studio-turns").try_lock().is_ok());
        assert!(one_at_a_time("mini-turns").try_lock().is_err());
    }

    #[test]
    fn an_image_is_read_only_from_a_file_of_its_own_and_not_too_big() {
        let dir = std::env::temp_dir().join(format!("codealong-kept-image-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let image = dir.join("0123456789abcdef.png");
        std::fs::write(&image, b"\x89PNG\r\n\x1a\n1234").unwrap();
        assert_eq!(kept_bytes(&image, "That image", 100).unwrap().len(), 12);
        assert!(kept_bytes(&image, "That image", 8).unwrap_err().contains("too big"));
        // A link where an image would be, leading out of the folder, isn't followed.
        let secret = dir.join("secret.txt");
        std::fs::write(&secret, b"secret").unwrap();
        let link = dir.join("fedcba9876543210.png");
        let _ = std::fs::remove_file(&link);
        crate::os::files::symlink(&secret, &link).unwrap();
        assert!(kept_bytes(&link, "That image", 100).is_err());
        assert!(kept_bytes(&dir, "That image", 100).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn every_request_a_device_can_make_is_answered_here() {
        for (name, _) in api::REQUESTS {
            // peers.rs keeps the list of replies to stream on the connection itself, and where a
            // phone takes notifications with its link.
            if name == api::SESSION_WATCH || name == api::NOTIFY_ME {
                continue;
            }
            assert!(find(name).is_some_and(|r| r.only_here.is_none()), "nothing answers {name}");
        }
        // And what only happens here is no request another device can make.
        for r in REQUESTS.iter().filter(|r| r.only_here.is_some()) {
            assert_eq!(api::reach(r.name), None, "{} is only here, but api lists it", r.name);
        }
        for r in REQUESTS.iter().filter(|r| r.only_here.is_none()) {
            assert!(api::reach(r.name).is_some(), "{} can be asked for, but api doesn't list who may", r.name);
        }
    }

    /// In a home of its own, on settings made up here with no boundary groups: a Mac that has
    /// them turns down another device's read before it finds the request names no session.
    #[test]
    fn another_devices_request_for_what_needs_someone_here_is_refused() {
        let Some(own) = std::env::var_os("CODEALONG_TEST_HOME") else {
            let home = std::env::temp_dir().join(format!("codealong-needs-here-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&home);
            std::fs::create_dir_all(&home).unwrap();
            let run = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["actions::tests::another_devices_request_for_what_needs_someone_here_is_refused", "--exact", "--nocapture"])
                .env("HOME", &home)
                .env("USERPROFILE", &home)
                .env("CODEALONG_TEST_HOME", &home)
                .output()
                .unwrap();
            let ran = home.join("ran").exists();
            std::fs::remove_dir_all(&home).unwrap();
            assert!(run.status.success() && ran, "{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
            return;
        };
        assert_eq!(crate::util::home(), std::path::PathBuf::from(own), "never the real home folder");
        config::write(&config::Config::default()).unwrap();

        let engine = Handle::for_tests();
        let report = json!({ "days": 7, "account": "atlas", "analytics": false });
        assert_eq!(api::reach(api::LEDGER_REPORT), Some(Reach::Read));
        assert!(command_may_ask(api::LEDGER_REPORT, &report).is_err());
        assert!(answer(&engine, api::LEDGER_REPORT, report.clone(), true).is_err());
        assert!(answer(&engine, api::LEDGER_REPORT, json!({ "days": 366, "analytics": true }), false).is_err());
        let shared: crate::analytics::DeviceReport = typed(answer(&engine, api::LEDGER_REPORT, report, false).unwrap()).unwrap();
        assert_eq!(shared.cost.days.len(), 7);
        assert!(shared.analytics.is_none());
        // Its heartbeat is read as its report is: by your other machines' windows, never the command.
        for name in [api::MACHINE_PULSE, api::MACHINE_PULSE_CARD] {
            assert_eq!(api::reach(name), Some(Reach::Read));
            assert!(command_may_ask(name, &json!({})).is_err());
            assert!(answer(&engine, name, json!({}), true).is_err());
        }
        let beats: crate::pulse::Pulse = typed(answer(&engine, api::MACHINE_PULSE, json!({}), false).unwrap()).unwrap();
        assert!(beats.beats.is_empty());
        let card: crate::pulse::Card = typed(answer(&engine, api::MACHINE_PULSE_CARD, json!({}), false).unwrap()).unwrap();
        assert_eq!(card, crate::pulse::Card::default());
        let err = answer(&engine, FORK_TERMINAL, json!({ "key": "claude:claude:abc" }), false).unwrap_err();
        assert!(err.contains("doesn't know how to"), "{err}");
        let err = answer(&engine, "session-launch-rockets", json!({}), true).unwrap_err();
        assert!(err.contains("update it here"), "{err}");
        let err = answer(&engine, api::SESSION_PAGE, json!({}), false).unwrap_err();
        assert_eq!(err, "The request names no session.");
        // A command runs for a session as you ask from your phone or another Mac's window
        // (gated by `proto::MAC_RUN` in peers/answer.rs), getting as far as the session; the
        // command itself is still refused.
        let run = json!({ "key": "claude:claude:abc", "text": "! make" });
        for watching in [true, false] {
            let err = answer(&engine, api::SESSION_RUN, run.clone(), watching).unwrap_err();
            assert_eq!(err, "Codealong doesn't list that session.");
        }
        // Allowing a `Run in your terminal` prompt also passes the caller check for both phone and
        // linked Mac (`From::Device`), reaching the pending-ask check rather than refusing the Mac;
        // `From::Command` is refused.
        let allow_run = json!({ "key": "claude:claude:abc", "id": "run-123", "answer": "allow" });
        for watching in [true, false] {
            let err = answer(&engine, api::SESSION_ANSWER, allow_run.clone(), watching).unwrap_err();
            assert!(err.contains("isn't waiting on that any more"), "{watching}: {err}");
        }
        let err = prompts::answer_run(&engine, &Call { key: "claude:claude:abc", params: &allow_run, from: &From::Command(None) }, "claude:claude:abc", "run-123", api::Answer::Allow, None).unwrap_err();
        assert!(err.contains("only when you allow it in Codealong or from your phone"), "{err}");
        // `knows` requires `MAC_RUN` for `SESSION_RUN` and terminal-run `allow`, not for `deny` or
        // normal tool approvals.
        assert_eq!((find(api::SESSION_RUN).unwrap().knows)(&run).map(|(k, _)| k), Some(codealong_peer::proto::MAC_RUN));
        assert_eq!((find(api::SESSION_ACCEPT_ALL).unwrap().knows)(&json!({ "on": true })).map(|(k, _)| k), Some(codealong_peer::proto::MAC_ACCEPT_ALL));
        // One from before would go on with a session in another mode than the one picked.
        let goes_on = find(api::SESSION_RESUME).unwrap().knows;
        assert_eq!(goes_on(&json!({ "resume": { "place": "terminal", "mode": "plan" } })).map(|(k, _)| k), Some(codealong_peer::proto::RESUME_MODE));
        assert_eq!(goes_on(&json!({ "resume": { "place": "terminal" } })), None);
        assert_eq!((find(api::SESSION_ANSWER).unwrap().knows)(&allow_run).map(|(k, _)| k), Some(codealong_peer::proto::MAC_RUN));
        assert_eq!((find(api::SESSION_ANSWER).unwrap().knows)(&json!({ "id": "run-123", "answer": "deny" })), None);
        assert_eq!((find(api::SESSION_ANSWER).unwrap().knows)(&json!({ "id": "tool-1", "answer": "allow" })), None);
        // A talk is asked only of a Mac that can read one; a meeting's listening, and Stop, of one
        // with ears, as before.
        let listen = find(LISTEN).unwrap();
        assert_eq!((listen.knows)(&json!({ "on": true, "ask": { "mic": true, "role": "talk" } })).map(|(k, _)| k), Some(codealong_peer::proto::LISTEN_TALK));
        assert_eq!((listen.knows)(&json!({ "on": true, "ask": { "mic": true, "system": true, "role": "notes" } })).map(|(k, _)| k), Some(codealong_peer::proto::EARS));
        assert_eq!((listen.knows)(&json!({ "on": false })).map(|(k, _)| k), Some(codealong_peer::proto::EARS));

        std::fs::write(crate::util::home().join("ran"), "").unwrap();
    }

    fn no_devices() -> (Peers, crate::fixtures::Scratch) {
        let dir = crate::fixtures::scratch("actions");
        let hooks = crate::peers::Hooks { snapshot: Box::new(Default::default), answer: Box::new(|_, _, _| Err("no".into())), emit: Box::new(|_| {}), side: Box::new(|_| {}) };
        (Peers::new(dir.to_path_buf(), hooks), dir)
    }

    #[test]
    fn what_is_on_another_device_goes_there_unless_it_needs_someone_at_that_mac() {
        let (peers, _dir) = no_devices();
        let engine = Handle::for_tests();
        // A worktree's targets open, and its preview and reuse mark are set, on its own Mac.
        let lane = "@a1b2c3d4e5:/Users/sam/app";
        for (name, words) in [(OPEN, "it opens there"), (PREVIEW, "set its preview there"), (REUSABLE, "mark it there")] {
            let err = run(&engine, &peers, name, lane, json!({ "target": "editor", "on": true })).unwrap_err();
            assert!(err.contains(words), "{name}: {err}");
        }
        // Running a command from a window forwards to the session's Mac (not from the command).
        assert!(run(&engine, &peers, api::SESSION_RUN, "@a1b2c3d4e5:claude:claude:abc", json!({ "text": "! make", "folder": "/tmp" })).unwrap_err().contains("isn't linked"));
        assert!(elsewhere(find(api::SESSION_RUN).unwrap(), &From::Command(None)).unwrap_err().contains("in Codealong, or on the machine"));
        // What another device can do is asked of it: this one has none linked, so the asking fails.
        let spec = json!({ "spec": { "laneId": lane, "account": "claude", "place": "terminal", "prompt": "", "worktree": false, "todos": [] } });
        assert!(run(&engine, &peers, api::START, lane, spec).unwrap_err().contains("isn't linked"));
        assert!(run_on(&engine, &peers, api::START_OPTIONS, Some("a1b2c3d4e5"), json!({})).unwrap_err().contains("isn't linked"));
        // A session's side conversation and its skills are its machine's too.
        for (name, params) in [(api::SIDE_ASK, json!({ "text": "Why a queue?" })), (api::SIDE_GET, json!({})), (api::SESSION_SKILLS, json!({}))] {
            assert!(run(&engine, &peers, name, "@a1b2c3d4e5:claude:claude:abc", params).unwrap_err().contains("isn't linked"), "{name}");
        }
        // Another device's sessions are snoozed there: with none linked, the window hears why it
        // wasn't, and this device's own still answer.
        let snooze = |keys: &[&str]| run_keys_heard(&engine, &peers, api::SESSION_SNOOZE, keys.iter().map(|k| k.to_string()).collect(), json!({ "until": 1 }));
        assert!(snooze(&["@a1b2c3d4e5:claude:claude:abc"]).unwrap_err().contains("isn't linked"));
        assert_eq!(snooze(&["claude:claude:def"]), Ok(Some(Value::Null)));
        // And why this device's own weren't, as a label that couldn't be made.
        let label = run_keys_heard(&engine, &peers, api::SESSION_LABEL, vec!["claude:claude:def".into()], json!({ "add": ["Bug"] }));
        assert_eq!(label, Err("Codealong's engine stopped.".to_string()));
    }

    #[test]
    fn a_sessions_agent_marks_only_its_own_work_urgent_and_says_why() {
        const KEY: &str = "claude:claude:k";
        use crate::model::{Board, Session};
        let s = Session { id: "k".into(), ..crate::fixtures::session(KEY) };
        let (engine, seen) = Handle::for_tests_raises(Board { lanes: vec![crate::fixtures::lane("/r", vec![s])], ..Board::default() });
        let peers = crate::peers::Peers::for_tests();
        let ask = |from: From, name: &str, params: Value| run_as(&engine, &peers, &from, name, On::Key(KEY), params).map(|_| ());
        let me = || From::Command(Some(KEY.into()));
        let why = json!({ "urgent": true, "note": "Customers are\nbeing charged twice" });
        assert!(ask(From::Command(Some("claude:claude:other".into())), AGENT_URGENT, why.clone()).unwrap_err().contains("only its own work"));
        for from in [From::Command(None), From::Here, From::Device] {
            assert!(ask(from, AGENT_URGENT, why.clone()).is_err());
        }
        assert!(ask(me(), AGENT_URGENT, json!({ "urgent": true })).unwrap_err().contains("--note"));
        assert!(ask(me(), AGENT_URGENT, json!({ "urgent": true, "note": " " })).is_err());
        assert!(ask(me(), AGENT_URGENT, json!({ "urgent": true, "note": "x".repeat(161) })).unwrap_err().contains("at most 160"));
        // Nor through the request a window makes, which is its user's word.
        assert!(command_may_ask(api::SESSION_URGENT, &json!({ "keys": [KEY], "urgent": true })).is_err());
        assert!(seen.lock().unwrap().raises_of(KEY).is_empty(), "nothing so far");
        ask(me(), AGENT_URGENT, why).unwrap();
        let kept = seen.lock().unwrap().raises_of(KEY)[0].raised.clone();
        assert_eq!((kept.kind, kept.agent, kept.note.as_deref()), (crate::model::RaisedAs::Urgent, true, Some("Customers are")));
    }

    #[test]
    fn you_alone_make_a_session_of_your_own_loud_and_quieting_it_takes_that_off() {
        use crate::model::{Board, Helper, RaisedAs, Session};
        const YOURS: &str = "claude:claude:k";
        const HELPER: &str = "claude:claude:h";
        let sessions = vec![
            crate::fixtures::session(YOURS),
            Session { helper: Some(Helper { parent: Some(YOURS.into()), ..Default::default() }), ..crate::fixtures::session(HELPER) },
        ];
        let (engine, seen) = Handle::for_tests_raises(Board { lanes: vec![crate::fixtures::lane("/r", sessions)], ..Board::default() });
        let peers = crate::peers::Peers::for_tests();
        let ask = |from: From, name: &str, params: Value| run_as(&engine, &peers, &from, name, On::Device(None), params).map(|_| ());
        let is_loud = |key: &str| seen.lock().unwrap().raises_of(key).iter().any(|r| r.raised.kind == RaisedAs::Loud && !r.raised.agent);
        let loud = |key: &str, loud: bool| json!({ "keys": [key], "loud": loud });
        // No agent's word makes one so, its own session or another's.
        assert!(command_may_ask(api::SESSION_LOUD, &loud(YOURS, true)).unwrap_err().contains("Only your user"));
        for from in [From::Here, From::Device] {
            ask(from.clone(), api::SESSION_LOUD, loud(YOURS, true)).unwrap();
            assert!(is_loud(YOURS));
            // Quieting it is as good as saying it isn't, but for an agent's.
            ask(From::Command(Some("claude:claude:other".into())), api::SESSION_QUIET, json!({ "keys": [YOURS], "quiet": true })).unwrap();
            ask(from.clone(), api::SESSION_QUIET, json!({ "keys": [YOURS], "quiet": false })).unwrap();
            assert!(is_loud(YOURS));
            ask(from, api::SESSION_QUIET, json!({ "keys": [YOURS], "quiet": true })).unwrap();
            assert!(!is_loud(YOURS));
        }
        // A helper goes by its session: it isn't made so, and can have it taken off.
        assert!(ask(From::Here, api::SESSION_LOUD, loud(HELPER, true)).unwrap_err().contains("is a helper"));
        ask(From::Here, api::SESSION_LOUD, loud(HELPER, false)).unwrap();
        assert!(!is_loud(HELPER));
    }

    #[test]
    fn your_answer_or_message_takes_a_page_up_at_once_and_an_agents_doesnt() {
        use crate::model::{Board, Raised, RaisedAs, Session, Status};
        const KEY: &str = "claude:claude:k";
        // Whether its page still stands once `from` answered at `at` what it paged about at 10, or
        // sent it `sent`. No board shows that it went on, as none does when a No ends the turn or
        // while a message waits in its queue.
        let after = |from: From, sent: Option<send::Sent>, at: i64| {
            let page = Raised { at: 10, kind: RaisedAs::Paged, agent: true, ..Default::default() };
            let s = Session { status: Status::Needs, paged: Some(page.clone()), ..crate::fixtures::session(KEY) };
            let (engine, seen) = Handle::for_tests_raises(Board { lanes: vec![crate::fixtures::lane("/r", vec![s])], ..Board::default() });
            engine.paged(KEY, page);
            prompts::page_taken_up(&engine, &Call { key: KEY, params: &Value::Null, from: &from }, KEY, sent.as_ref(), at);
            engine.seen_at(KEY);
            let left = seen.lock().unwrap().raises_of(KEY).len();
            left == 1
        };
        let stands = |from: From, at: i64| after(from, None, at);
        assert!(!stands(From::Here, 20) && !stands(From::Phone, 20));
        assert!(stands(From::Command(Some("claude:claude:other".into())), 20) && stands(From::Command(None), 20) && stands(From::Device, 20));
        assert!(stands(From::Here, 5), "a page it sent after you answered");
        let queued = || Some(send::Sent { queued: Some("q1".into()), ..send::sent("Queued.".into()) });
        assert!(!after(From::Here, queued(), 20) && !after(From::Phone, queued(), 20));
        assert!(after(From::Here, queued(), 5), "a page it sent after your message");
        assert!(after(From::Command(Some("claude:claude:other".into())), queued(), 20));
        assert!(after(From::Here, Some(send::opened("Ready to paste.".into())), 20), "it's only on the clipboard");
    }

    #[test]
    fn a_label_answers_the_command_with_the_labels_a_session_wears_once_shown() {
        let mut s = crate::fixtures::session("claude:claude:a");
        s.labels = vec![crate::model::Label { id: "l1".into(), name: "Bug".into(), color: "red".into() }, crate::model::Label { id: "l2".into(), name: "Release".into(), color: "blue".into() }];
        let board = crate::model::Board { lanes: vec![crate::fixtures::lane("/r/a", vec![s])], ..Default::default() };
        let keys = ["claude:claude:a".to_string(), "claude:claude:gone".to_string()];
        assert_eq!(json!(worn_by(&board, &keys)), json!({ "claude:claude:a": ["Bug", "Release"], "claude:claude:gone": [] }));
        // An engine that doesn't show the change in time (this handle's never does) says no labels,
        // rather than the board's from before; a window is answered the time it waits for.
        let engine = Handle::over(board);
        let params = json!({ "keys": keys, "add": ["UI"] });
        let ask = |from: &From| label(&engine, &Call { key: "", params: &params, from });
        assert_eq!(ask(&From::Command(None)), Ok(json!({ "labels": null })));
        assert_eq!(ask(&From::Device), ask(&From::Command(None)), "another Mac's command is answered the same, through this one");
        assert_eq!(ask(&From::Here), Ok(Value::Null));
    }

    #[test]
    fn sessions_are_asked_for_on_the_device_each_is_on() {
        let by = by_device(vec!["claude:claude:a".into(), "@a1b2c3d4e5:codex:codex:b".into(), "@f6e5d4c3b2:claude:claude:c".into(), "@a1b2c3d4e5:claude:claude:d".into()]);
        let by: Vec<(Option<&str>, Vec<&str>)> = by.iter().map(|(d, k)| (d.as_deref(), k.iter().map(String::as_str).collect())).collect();
        assert_eq!(by, vec![(None, vec!["claude:claude:a"]), (Some("a1b2c3d4e5"), vec!["codex:codex:b", "claude:claude:d"]), (Some("f6e5d4c3b2"), vec!["claude:claude:c"])]);
    }

    #[test]
    fn another_device_is_asked_what_it_always_was() {
        // A session's request carries the key that device knows it by; a device's, none.
        let page = find(api::SESSION_PAGE).unwrap();
        assert_eq!((page.there)(json!({ "before": 7 }), "claude:claude:abc").unwrap(), json!({ "before": 7, "key": "claude:claude:abc" }));
        assert_eq!((page.there)(Value::Null, "claude:claude:abc").unwrap(), json!({ "key": "claude:claude:abc" }));
        let seen = find(api::MARK_SEEN).unwrap();
        assert_eq!((seen.there)(json!({ "keys": ["claude:claude:abc"] }), "").unwrap(), json!({ "keys": ["claude:claude:abc"] }));
        let unread = find(api::MARK_UNREAD).unwrap();
        assert_eq!((unread.there)(json!({ "keys": ["claude:claude:abc"] }), "").unwrap(), json!({ "keys": ["claude:claude:abc"] }));
        let snooze = find(api::SESSION_SNOOZE).unwrap();
        assert_eq!((snooze.there)(json!({ "keys": ["claude:claude:abc"], "until": 1 }), "").unwrap(), json!({ "keys": ["claude:claude:abc"], "until": 1 }));
        let quiet = find(api::SESSION_QUIET).unwrap();
        assert_eq!((quiet.there)(json!({ "keys": ["claude:claude:abc"], "quiet": true }), "").unwrap(), json!({ "keys": ["claude:claude:abc"], "quiet": true }));
        let urgent = find(api::SESSION_URGENT).unwrap();
        assert_eq!((urgent.there)(json!({ "keys": ["claude:claude:abc"], "urgent": true }), "").unwrap(), json!({ "keys": ["claude:claude:abc"], "urgent": true }));
        let pin = find(api::SESSION_PIN).unwrap();
        assert_eq!((pin.there)(json!({ "keys": ["claude:claude:abc"], "pinned": true }), "").unwrap(), json!({ "keys": ["claude:claude:abc"], "pinned": true }));
        // Suggested replies go with the session's key there, and the suggester as its own device
        // knows it.
        let suggest = find(api::SESSION_SUGGEST).unwrap();
        let asked = json!({ "replies": ["Yes"], "by": "claude:claude:sup", "byTitle": "Supervisor" });
        assert_eq!((suggest.there)(asked, "claude:claude:abc").unwrap(), json!({ "replies": ["Yes"], "by": "claude:claude:sup", "byTitle": "Supervisor", "key": "claude:claude:abc" }));
        // A start goes with the worktree as that device knows it and none of this device's todos,
        // and the session it started comes back by the key it has here.
        let start = find(api::START).unwrap();
        let spec = json!({ "laneId": "@a1b2c3d4e5:/Users/sam/app", "account": "claude", "place": "background", "prompt": "Fix the build", "model": null, "effort": null, "worktree": false, "todos": ["t-1"], "from": "claude:claude:me" });
        let there = (start.there)(json!({ "spec": spec }), "/Users/sam/app").unwrap();
        assert_eq!(there, json!({ "spec": { "laneId": "/Users/sam/app", "account": "claude", "place": "background", "prompt": "Fix the build", "model": null, "effort": null, "worktree": false, "todos": [] } }));
        let back = (start.back)(json!({ "key": "claude:claude:new", "message": "Started." }), "a1b2c3d4e5").unwrap();
        assert_eq!(back["key"], "@a1b2c3d4e5:claude:claude:new");
        // So does the copy a fork there made, for what's asked of it next to go there too; one
        // whose key isn't known yet comes back without one.
        let fork = find(api::SESSION_FORK).unwrap();
        assert_eq!((fork.there)(json!({ "prompt": "Try it the other way" }), "claude:claude:abc").unwrap(), json!({ "key": "claude:claude:abc", "prompt": "Try it the other way" }));
        let back = (fork.back)(json!({ "key": "claude:claude:copy", "message": "Forked in the background." }), "a1b2c3d4e5").unwrap();
        assert_eq!(back, json!({ "key": "@a1b2c3d4e5:claude:claude:copy", "message": "Forked in the background." }));
        assert_eq!(peerfeed::split_remote(back["key"].as_str().unwrap()), Some(("a1b2c3d4e5", "claude:claude:copy")));
        assert_eq!((fork.back)(json!({ "key": null, "message": null }), "a1b2c3d4e5").unwrap(), json!({ "key": null, "message": null }));
        // Only a Mac that knows to tell the copy what was said on the side is asked to fork from there.
        assert_eq!((fork.knows)(&json!({ "prompt": "Do it", "side": "7-1" })).map(|(word, _)| word), Some(codealong_peer::proto::SIDE_FORK));
        assert_eq!((fork.knows)(&json!({ "prompt": "Do it" })), None);
        assert_eq!((fork.knows)(&json!({ "point": { "kind": "before", "cursor": 100 } })).unwrap().0, codealong_peer::proto::FORK_POINT);
        let latest = (fork.knows)(&json!({ "point": { "kind": "latest" } })).unwrap();
        assert_eq!(latest, (codealong_peer::proto::FORK_POINT, "to open the copy in Codealong."));
        // What a search found there is named by the keys its sessions have here, and a device
        // slow to answer is left out after a few seconds.
        let search = find(api::SEARCH).unwrap();
        let found = json!({ "hits": [{ "key": "claude:claude:s1", "snippet": "the webhook", "you": false, "at": 1 }], "building": false, "off": false });
        let back = (search.back)(found, "a1b2c3d4e5").unwrap();
        assert_eq!(back["hits"][0]["key"], "@a1b2c3d4e5:claude:claude:s1");
        assert_eq!(search.wait, Some(Duration::from_secs(4)));
        // A side conversation there is the session's here, asked or read, open or kept; none is
        // none. Its question goes with its images, as a prompt does.
        let ask = find(api::SIDE_ASK).unwrap();
        assert_eq!((ask.there)(json!({ "text": "Why a queue?" }), "claude:claude:abc").unwrap(), json!({ "key": "claude:claude:abc", "text": "Why a queue?" }));
        // Asked seen (⌘⏎ on a finished turn), the Mac it's on marks the session seen as of then.
        assert_eq!((ask.there)(json!({ "text": "Why a queue?", "seen": true }), "claude:claude:abc").unwrap(), json!({ "key": "claude:claude:abc", "text": "Why a queue?", "seen": true }));
        let unseen: params::Side = serde_json::from_value(json!({ "text": "Why a queue?" })).unwrap();
        assert!(!unseen.seen);
        assert_eq!(serde_json::to_value(&unseen).unwrap(), json!({ "text": "Why a queue?" }));
        assert_eq!(ask.prompt, Some("/text"));
        // Only a Mac that knows to go on in the one a window reads is asked to.
        assert_eq!((ask.knows)(&json!({ "text": "And then?", "from": "7-1" })).map(|(word, _)| word), Some(codealong_peer::proto::SIDE_FROM));
        assert_eq!((ask.knows)(&json!({ "text": "Why a queue?" })), None);
        assert_eq!((ask.knows)(&json!({ "text": "Why a queue?", "from": null })), None);
        let side = json!({ "id": "7-1", "key": "claude:claude:abc", "turns": [{ "question": "Why a queue?", "answer": "", "done": false, "at": 1 }], "running": true, "ended": false });
        assert_eq!((ask.back)(side.clone(), "a1b2c3d4e5").unwrap()["key"], "@a1b2c3d4e5:claude:claude:abc");
        let get = find(api::SIDE_GET).unwrap();
        assert_eq!((get.back)(side, "a1b2c3d4e5").unwrap()["key"], "@a1b2c3d4e5:claude:claude:abc");
        assert_eq!((get.back)(Value::Null, "a1b2c3d4e5").unwrap(), Value::Null);
        let past = find(api::SIDE_PAST).unwrap();
        let kept = json!([{ "id": "6-1", "key": "claude:claude:abc", "title": "Fix the build", "startedAt": 1, "lastAt": 2, "turns": [] }]);
        assert_eq!((past.back)(kept, "a1b2c3d4e5").unwrap()[0]["key"], "@a1b2c3d4e5:claude:claude:abc");
    }

    /// An app just started lists no sessions until its first scan ends. The command is told that,
    /// not that the session isn't listed, which an agent would take for a wrong key and drop; it
    /// waits for the scan and asks again (cli/client.rs `act_within`). A window, which shows
    /// nothing to ask about until then, is answered as before.
    #[test]
    fn the_command_hears_the_app_is_still_reading_rather_than_of_no_session() {
        use crate::model::Board;
        let (peers, _dir) = no_devices();
        let command = From::Command(Some("claude:claude:me".into()));
        let ask = |board: &Board, from: &From, name: &str| run_as(&Handle::over(board.clone()), &peers, from, name, On::Key("claude:claude:kestrel"), json!({ "text": "hi" })).unwrap_err();
        let loading = Board { loading: true, ..Board::default() };
        for name in [api::SESSION_TAG, api::SESSION_SUGGEST, api::SESSION_PENDING, api::SESSION_SEND] {
            assert_eq!(ask(&loading, &command, name), STILL_READING, "{name}");
            assert_ne!(ask(&Board::default(), &command, name), STILL_READING, "{name}");
        }
        assert_eq!(ask(&Board::default(), &command, api::SESSION_TAG), "Codealong doesn't list that session.");
        assert_eq!(ask(&loading, &From::Here, api::SESSION_TAG), "Codealong doesn't list that session.");
    }

    #[test]
    fn a_menu_fork_sends_only_a_first_prompt_and_never_a_side_conversation() {
        let engine = Handle::for_tests();
        let key = "claude:claude:atlas";
        for params in [
            json!({ "point": { "kind": "first", "cursor": 10 }, "prompt": " " }),
            json!({ "point": { "kind": "before", "cursor": 20 }, "prompt": "Run it" }),
            json!({ "point": { "kind": "through", "cursor": 30 }, "side": "7-1" }),
        ] {
            let err = local(&engine, &From::Here, api::SESSION_FORK, key, params).unwrap_err();
            assert_eq!(err, "Only a fork at the first message starts on a prompt.");
        }
        let edit = json!({ "cursor": 20, "prompt": "" });
        assert_eq!(local(&engine, &From::Here, api::SESSION_EDIT, key, edit).unwrap_err(), "Write what the copy should start on.");
    }

    /// Whatever is on another machine, a bot or a session, is outside an incognito session's
    /// group: its agent is turned down here, before that machine is asked.
    #[test]
    fn an_incognito_session_asks_nothing_of_another_device() {
        use crate::fixtures;
        use crate::model::{Board, Session};
        let (root, other) = ("claude:atlas:root", "claude:atlas:other");
        let board = Board { lanes: vec![fixtures::lane("/atlas", vec![Session { incognito: Some(root.into()), ..fixtures::session(root) }, fixtures::session(other)])], ..Board::default() };
        let (engine, (peers, _dir)) = (Handle::over(board), no_devices());
        for own in ["bot:b-1", "claude:atlas:there"] {
            let there = peerfeed::remote_key("a1b2c3d4e5", own);
            let ask = |by: &str| run_as(&engine, &peers, &From::Command(Some(by.into())), api::AGENT_MESSAGE, On::Key(&there), json!({ "text": "hi" })).unwrap_err();
            assert_eq!(ask(root), crate::incognito::OUTSIDE);
            assert_ne!(ask(other), crate::incognito::OUTSIDE);
        }
    }

    #[test]
    fn an_agent_cannot_fork_a_flagged_conversation_here_or_on_another_device() {
        use crate::model::{Board, Session};
        use crate::fixtures;
        let key = "claude:claude:atlas";
        let there = peerfeed::remote_key("a1b2c3d4e5", key);
        let mut board = Board { lanes: vec![fixtures::lane("/atlas", vec![
            Session { flagged: true, ..fixtures::session(key) },
            Session { flagged: true, ..fixtures::session(&there) },
        ])], ..Board::default() };
        let command = From::Command(None);
        for from in [From::Here, From::Device, From::Phone] {
            assert!(ensure_fork_not_blocked(&board, key, &from).is_ok());
        }
        let engine = Handle::over(board.clone());
        for name in [api::SESSION_FORK, FORK_TERMINAL] {
            assert!(local(&engine, &command, name, key, json!({})).unwrap_err().contains("automatic forks are blocked"));
        }
        let (peers, _dir) = no_devices();
        assert!(run_as(&engine, &peers, &command, api::SESSION_FORK, On::Key(&there), json!({})).unwrap_err().contains("automatic forks are blocked"));
        assert!(command_may_ask(api::SESSION_FORK, &json!({ "key": key })).unwrap_err().contains("`codealong session fork`"));
        board.sessions.block_flagged_sessions = false;
        assert!(ensure_fork_not_blocked(&board, key, &command).is_ok());
        let engine = Handle::over(board);
        assert!(run_as(&engine, &peers, &command, api::SESSION_FORK, On::Key(&there), json!({})).unwrap_err().contains("isn't linked"));
    }

    #[test]
    fn the_command_gets_what_a_window_has_less_what_is_its_users_to_do() {
        let engine = Handle::for_tests();
        let command = From::Command(Some("claude:claude:me".into()));
        let ask = |name: &str, params: Value| local(&engine, &command, name, "claude:claude:abc", params);
        // Letting a call through, for good or once, and answering a question are refused before
        // anything is looked at; a denial gets as far as looking for the session.
        for params in [json!({ "id": "t1", "answer": "allow" }), json!({ "id": "t1", "answer": "always" }), json!({ "id": "t1", "answer": "deny", "answers": { "Which?": "This" } }), json!({ "id": "t1" })] {
            let err = ask(api::SESSION_ANSWER, params.clone()).unwrap_err();
            assert!(err.contains("can only deny"), "{params}: {err}");
        }
        let err = ask(api::SESSION_ANSWER, json!({ "id": "t1", "answer": "deny", "answers": null })).unwrap_err();
        assert!(err.contains("isn't on the board"), "{err}");
        // A side conversation's copy acts with its session's permissions, and a move chooses
        // whose usage the conversation spends.
        for name in [api::SIDE_ASK, api::SIDE_CLOSE, api::SIDE_FORGET, MOVE] {
            assert!(ask(name, json!({ "text": "what changed?", "account": "claude2" })).unwrap_err().contains("in Codealong's windows"), "{name}");
        }
        // Turning on the microphone, or hearing what the Mac plays, is its user's to do at a
        // window: the command may have a session hear a recording, and end a listening, which
        // get as far as looking (voice is off here, and says so).
        for ask_for in [json!({ "mic": true }), json!({ "system": true }), json!({ "apps": ["us.example.meet"] })] {
            let err = ask(LISTEN, json!({ "on": true, "ask": ask_for })).unwrap_err();
            assert!(err.contains("is its user's to start, in Codealong's windows"), "{ask_for}: {err}");
        }
        for params in [json!({ "on": true, "ask": { "file": "/tmp/call.m4a" } }), json!({ "on": false })] {
            let err = ask(LISTEN, params.clone()).unwrap_err();
            assert!(!err.contains("its user's to start"), "{params}: {err}");
        }
        // A command led by `!` runs in a terminal of its user's only as they ran it: an agent asks
        // with `codealong terminal run`, which they allow.
        assert!(ask(api::SESSION_RUN, json!({ "text": "! make", "folder": "/tmp" })).unwrap_err().contains("`codealong terminal run`"));
        // The rest is the command's as it is a window's: these get as far as the session. Mark as
        // done goes by what an agent may mark done once it has the session (agentdone.rs).
        for name in [api::SESSION_PENDING, api::SESSION_CANCEL, api::SESSION_RENAME, api::SESSION_FORK, api::SESSION_SEND, CLOSE, api::SESSION_DONE] {
            let err = ask(name, json!({ "name": "A name", "text": "hi" })).unwrap_err();
            assert!(err.contains("isn't on the board"), "{name}: {err}");
        }
        // Nor does it resume a session, on a prompt or on none, as a message from it doesn't.
        for params in [json!({ "prompt": "Go on" }), json!({ "resume": { "place": "background" }, "prompt": "" })] {
            let err = ask(api::SESSION_RESUME, params).unwrap_err();
            assert_eq!(err, "That session isn't running, and a message from another session doesn't start it again, so nothing was sent. Its user can resume it, or `codealong start` starts a new session.");
        }
        // A window may, and so may a device: both get as far as the session.
        for from in [From::Here, From::Device] {
            let err = local(&engine, &from, api::SESSION_RESUME, "claude:claude:abc", json!({ "prompt": "Go on" })).unwrap_err();
            assert!(err.contains("isn't on the board"), "{from:?}: {err}");
        }
        // Nor may it have another device do any of that, or send a prompt there, where it would
        // arrive as the user's own.
        let deny = json!({ "id": "t1", "answer": "deny" });
        assert!(command_may_ask(api::SESSION_ANSWER, &deny).is_ok() && command_may_ask(api::SESSION_PAGE, &json!({})).is_ok());
        assert!(command_may_ask(api::SESSION_ANSWER, &json!({ "id": "t1", "answer": "allow" })).unwrap_err().contains("can only deny"));
        // There, Mark as done and Archive would be its user's, not an agent's.
        assert!(command_may_ask(api::SESSION_DONE, &json!({})).unwrap_err().contains("where the command doesn't mark sessions done"));
        assert!(command_may_ask(api::SESSION_ARCHIVE, &json!({ "archived": true })).unwrap_err().contains("where the command doesn't archive sessions"));
        assert!(elsewhere(find(AGENT_ARCHIVE).unwrap(), &command).unwrap_err().contains("on the machine they run on"));
        // Delete is its user's alone, in a window on the session's own Mac: never the command's,
        // nor another device's.
        assert!((find(DELETE).unwrap().command)(&json!({ "stop": true })).unwrap_err().contains("its user's to do"));
        assert!(elsewhere(find(DELETE).unwrap(), &From::Here).unwrap_err().contains("on the machine it runs on"));
        // A deny with words would hand the session an agent's words as its user's.
        let saying = json!({ "id": "t1", "answer": "deny", "message": "Do it this way" });
        assert!(command_may_ask(api::SESSION_ANSWER, &saying).unwrap_err().contains("not say what to do instead"));
        assert!(command_may_ask(api::SESSION_ANSWER, &json!({ "id": "t1", "answer": "deny", "message": " " })).is_ok());
        assert!(command_may_ask(api::SESSION_SEND, &json!({ "text": "hi" })).unwrap_err().contains("arrive as its user's own"));
        assert!(command_may_ask(api::SESSION_RESUME, &json!({ "prompt": "Go on" })).unwrap_err().contains("doesn't start it again"));
        // Nor switch a session's mode, which would let it bypass its permissions.
        assert!(command_may_ask(api::SESSION_MODE, &json!({ "mode": "bypassPermissions" })).unwrap_err().contains("its user's to switch"));
        assert!(command_may_ask(api::SESSION_ACCEPT_ALL, &json!({ "on": true })).unwrap_err().contains("its user's to turn on or off"));
        // Another device's session isn't resumed for it, where a window's request goes there (and
        // finds it isn't linked).
        let (peers, _dir) = no_devices();
        let there = "@a1b2c3d4e5:claude:claude:abc";
        let err = run_as(&engine, &peers, &command, api::SESSION_RESUME, On::Key(there), json!({ "prompt": "Go on" })).unwrap_err();
        assert!(err.contains("doesn't start it again"), "{err}");
        assert!(run_as(&engine, &peers, &From::Here, api::SESSION_RESUME, On::Key(there), json!({ "prompt": "Go on" })).unwrap_err().contains("isn't linked"));
        let send = find(api::SESSION_SEND).unwrap();
        assert!(elsewhere(send, &command).is_err() && elsewhere(send, &From::Here).is_ok());
        // A start begins a session of its own, so the command may have another device start one,
        // which it does through `codealong start --device`, not as written by hand.
        assert!(elsewhere(find(api::START).unwrap(), &command).is_ok());
        let spec = json!({ "spec": { "laneId": "/r/app", "account": "claude", "place": "background", "prompt": "Fix it", "todos": ["t-1"] } });
        assert!(command_may_ask(api::START, &spec).unwrap_err().contains("codealong start --device"));
        assert!(command_may_ask(api::START_PICK, &json!({ "account": "auto" })).is_ok());
        // Clean up, yes; Delete, which throws work away, no.
        assert!(command_may_ask(api::WORKTREE_REMOVE, &json!({ "dryRun": true })).is_ok());
        assert!(command_may_ask(api::WORKTREE_REMOVE, &json!({ "discard": true, "seen": "abc" })).unwrap_err().contains("Delete worktree…"));
        let lane = "@a1b2c3d4e5:/r/app";
        assert!(run_as(&engine, &peers, &command, api::START, On::Key(lane), spec).unwrap_err().contains("isn't linked"));
        assert!(elsewhere(find(FORK_TERMINAL).unwrap(), &From::Here).unwrap_err().contains("on the machine it runs on"));
        // A window may allow, and so may a device, which peers.rs lets through only with remote
        // control on: both get as far as the session.
        for from in [From::Here, From::Device, From::Phone] {
            let err = local(&engine, &from, api::SESSION_ANSWER, "claude:claude:abc", json!({ "id": "t1", "answer": "allow" })).unwrap_err();
            assert!(err.contains("isn't on the board"), "{from:?}: {err}");
        }
    }

    /// What you write on your phone is yours, as what you write in a window here is: a phone runs
    /// no agents. Another Mac's request may have come from an agent there, and claims nothing.
    #[test]
    fn a_phones_messages_are_its_users_own() {
        assert_eq!(sender_of(&From::Here), send::Sender::You);
        assert_eq!(sender_of(&From::Phone), send::Sender::You);
        assert_eq!(sender_of(&From::Device), send::Sender::Elsewhere);
        assert_eq!(sender_of(&From::Command(None)), send::Sender::Agent(None));
    }

    /// A side conversation's copy tells its session something as the side conversation, with the
    /// secret it was given; without it the message is no more than any other agent's, and another
    /// session's agent is that session's, whatever it hands on.
    #[test]
    fn a_side_conversations_message_is_its_copys_alone() {
        let copy = From::Command(None);
        assert_eq!(sender_for(&copy, || Some("1790-1".into())), send::Sender::Side(Some("1790-1".into())));
        assert_eq!(sender_for(&copy, || None), send::Sender::Agent(None));
        let other = From::Command(Some("claude:c:other".into()));
        assert_eq!(sender_for(&other, || panic!("another session's agent is never the copy")), send::Sender::Agent(Some("claude:c:other".into())));
        assert_eq!(sender_for(&From::Here, || panic!("a window is you")), send::Sender::You);
        assert_eq!(sender_for(&From::Device, || panic!("another device's request is no copy's")), send::Sender::Elsewhere);
    }

    #[test]
    fn mark_as_done_ends_helpers_whose_work_is_over_and_makes_the_rest_yours_unless_told() {
        use crate::model::{RunningIn, Session, Status};
        let at = |key: &str, status: Status, live: bool| Session { status, live, ..crate::fixtures::session(key) };
        let none = Chosen::default();
        let ends = |s: &Session, chosen: Chosen| ends_with_it(s, chosen);
        // At work, waiting on you, failed, or with a command left running: kept as yours.
        for s in [at("w", Status::Working, true), at("n", Status::Needs, false), at("e", Status::Error, true), Session { background: Some("npm test".into()), ..at("b", Status::Idle, true) }] {
            assert!(!ends(&s, none), "{}", s.key);
        }
        // A command you ran for it still running, though its own process doesn't (an app's
        // thread between turns), is work not over.
        let ran = Session { running: Some(RunningIn { terminal: "Codealong".into(), command: "npm test".into(), yours: true }), ..at("r", Status::Working, false) };
        assert!(!ends(&ran, none));
        // Done, or a turn that ended with its process, whatever it was last seen doing: ends.
        assert!(ends(&at("d", Status::Idle, true), none));
        assert!(ends(&at("g", Status::Working, false), none));
        // What you chose stands: one you chose to end ends, and one you chose to keep is kept,
        // though it finished meanwhile.
        let end = ["w".to_string()];
        assert!(ends(&at("w", Status::Working, true), Chosen { end: &end, keep: &[] }));
        let keep = ["d".to_string()];
        assert!(!ends(&at("d", Status::Idle, true), Chosen { end: &[], keep: &keep }));
    }

    #[test]
    fn mark_as_done_names_another_devices_helpers_by_its_own_keys() {
        let params = json!({ "key": "claude:claude:s2", "stop": false, "endHelpers": ["@a1b2c3d4e5:codex:codex:h1", "codex:codex:here", "@f0e1d2c3b4:codex:codex:h2"], "keepHelpers": ["@a1b2c3d4e5:codex:codex:h3"] });
        assert_eq!(helpers_there(api::SESSION_DONE, params.clone(), "a1b2c3d4e5"), json!({ "key": "claude:claude:s2", "stop": false, "endHelpers": ["codex:codex:h1"], "keepHelpers": ["codex:codex:h3"] }));
        // Another request's go as they are.
        assert_eq!(helpers_there(api::SESSION_RENAME, params.clone(), "a1b2c3d4e5"), params);
    }

    #[test]
    fn mark_as_done_says_what_became_of_its_helpers() {
        assert_eq!(helpers_done_words(0, 0, 0), None);
        assert_eq!(helpers_done_words(1, 0, 0).as_deref(), Some("Its helper is done too."));
        assert_eq!(helpers_done_words(3, 0, 0).as_deref(), Some("Its 3 helpers are done too."));
        assert_eq!(helpers_done_words(2, 0, 1).as_deref(), Some("Its 2 helpers are done too; one is left to finish."));
        assert_eq!(helpers_done_words(0, 0, 2).as_deref(), Some("Its 2 helpers are left to finish."));
        // Those whose work wasn't over, kept as yours.
        assert_eq!(helpers_done_words(0, 1, 0).as_deref(), Some("Its unfinished helper is a session of your own now."));
        assert_eq!(helpers_done_words(0, 2, 1).as_deref(), Some("Its 2 unfinished helpers are sessions of your own now; one is left to finish."));
        assert_eq!(helpers_done_words(1, 3, 0).as_deref(), Some("Its helper is done too; 3 unfinished are sessions of your own now."));
    }

    #[test]
    fn a_command_led_by_bang_runs_as_typed_and_a_block_without_its_comments() {
        let run = |text: &str, block: bool| command_to_run(&params::RunCommand { text: text.into(), folder: "/tmp".into(), block, ..Default::default() });
        // The box's, or a `!` block's: the session's `!` comes off and the rest runs as typed, a
        // `#` in quotes inside `$(…)` included, which the comment scanner would cut.
        assert_eq!(run(r#"! printf '%s\n' "$(printf "%s" "a # b")""#, false).unwrap(), r#"printf '%s\n' "$(printf "%s" "a # b")""#);
        assert_eq!(run("  !npm test", false).unwrap(), "npm test");
        assert_eq!(run("!", false).unwrap_err(), "There's no command to run.");
        // A reply's block, or a command the agent ran: its comments come off, and a `!` that
        // leads it is the shell's.
        assert_eq!(run("# Dry run first\n/w/run_update.sh --dry-run   # changes nothing", true).unwrap(), "/w/run_update.sh --dry-run\n");
        assert_eq!(run("! false && echo expected", true).unwrap(), "! false && echo expected\n");
        assert_eq!(run("# only a note", true).unwrap_err(), "There's no command in it to run.");
    }

    #[test]
    fn session_archive_from_command_enforces_idle_guards_while_windows_still_archive_any() {
        use crate::model::{Board, Session, Status};
        let make = |key: &str, title: &str, status: Status| Session { key: key.into(), title: title.into(), status, ..crate::fixtures::session(key) };
        let board = Board {
            lanes: vec![crate::fixtures::lane(
                "/work",
                vec![
                    make("test:a:me", "Me", Status::Working),
                    make("test:a:idle", "Idle one", Status::Idle),
                    make("test:a:busy", "Busy one", Status::Working),
                    make("test:a:unread", "Unread one", Status::Unread),
                ],
            )],
            ..Board::default()
        };
        let engine = Handle::over(board);
        let cmd = From::Command(Some("test:a:me".into()));

        // Direct SESSION_ARCHIVE from command refuses active/unread/own and allows idle.
        assert!(local(&engine, &cmd, api::SESSION_ARCHIVE, "test:a:busy", json!({ "archived": true })).unwrap_err().contains("still working"));
        assert!(local(&engine, &cmd, api::SESSION_ARCHIVE, "test:a:unread", json!({ "archived": true })).unwrap_err().contains("unread reply"));
        assert!(local(&engine, &cmd, api::SESSION_ARCHIVE, "test:a:me", json!({ "archived": true })).unwrap_err().contains("session done me"));
        assert!(local(&engine, &cmd, api::SESSION_ARCHIVE, "test:a:idle", json!({ "archived": true })).is_ok());

        // Windows can still archive any session, including working ones.
        assert!(local(&engine, &From::Here, api::SESSION_ARCHIVE, "test:a:busy", json!({ "archived": true })).is_ok());

        // AGENT_ARCHIVE archives idle and reports kept working in one batch.
        let got = local(&engine, &cmd, AGENT_ARCHIVE, "test:a:idle", json!({ "keys": ["test:a:idle", "test:a:busy"], "archived": true })).unwrap();
        let out: crate::agentdone::ArchiveOutcome = serde_json::from_value(got).unwrap();
        assert_eq!(out.changed.len(), 1);
        assert_eq!(out.changed[0].key, "test:a:idle");
        assert_eq!(out.kept.len(), 1);
        assert_eq!(out.kept[0].key, "test:a:busy");
    }

    #[test]
    fn handoff_from_command_enforces_keep_and_flagged_guards() {
        use crate::model::{Board, Session};
        let flagged = "claude:claude:atlas";
        let plain = "claude:claude:plain";
        let board = Board {
            lanes: vec![crate::fixtures::lane(
                "/atlas",
                vec![
                    Session { flagged: true, ..crate::fixtures::session(flagged) },
                    crate::fixtures::session(plain),
                ],
            )],
            ..Board::default()
        };
        let engine = Handle::over(board);
        let agent = From::Command(Some("claude:claude:me".into()));
        let err = local(&engine, &agent, HANDOFF, plain, json!({ "account": "codex", "keep": false })).unwrap_err();
        assert!(err.contains("--keep"), "{err}");
        let err = local(&engine, &agent, HANDOFF, flagged, json!({ "account": "codex", "keep": true })).unwrap_err();
        assert!(err.contains("automatic forks are blocked"), "{err}");
        // Dry-run is allowed from an agent without --keep, still blocked on flagged sessions.
        let err = local(&engine, &agent, HANDOFF, flagged, json!({ "account": "codex", "dryRun": true })).unwrap_err();
        assert!(err.contains("automatic forks are blocked"), "{err}");
    }

    #[test]
    fn answer_move_enforces_user_only_allow_and_handles_deny() {
        use crate::model::Board;
        let key = "test:personal:move-confirm-1";
        let board = Board {
            lanes: vec![crate::fixtures::lane("/work", vec![crate::fixtures::session(key)])],
            ..Board::default()
        };
        let engine = Handle::over(board);
        let (id, at) = crate::agentmove::new_id();
        crate::agentmove::enqueue(crate::agentmove::MoveRequest {
            id: id.clone(),
            session: key.into(),
            source_account: "personal".into(),
            target_account: "work".into(),
            target_harness: "Claude Code".into(),
            model: None,
            effort: None,
            place: None,
            prompt: "Check Slack".into(),
            mcp: Some("Slack".into()),
            escalates: true,
            native: true,
            needs_confirm: true,
            at: at - 10_000,
            why: None,
            until: None,
            signed_out: None,
        });
        // Transition into confirming once turn ends.
        let mut ended = crate::fixtures::session(key);
        ended.status = crate::model::Status::Unread;
        ended.status_since = Some(at - 1_000);
        let b2 = Board { lanes: vec![crate::fixtures::lane("/work", vec![ended])], ..Board::default() };
        crate::agentmove::tick(&engine, &b2, at).unwrap();
        assert_eq!(crate::agentmove::pending_for(key).map(|p| p.id), Some(id.clone()));

        // Always is refused, and Allow from another Mac is refused.
        let err = local(&engine, &From::Here, api::SESSION_ANSWER, key, json!({ "id": id, "answer": "always" })).unwrap_err();
        assert!(err.contains("confirmed each time"), "{err}");
        let err = local(&engine, &From::Device, api::SESSION_ANSWER, key, json!({ "id": id, "answer": "allow" })).unwrap_err();
        assert!(err.contains("only from its machine or your phone"), "{err}");

        // Deny removes the pending request cleanly.
        let ok = local(&engine, &From::Here, api::SESSION_ANSWER, key, json!({ "id": id, "answer": "deny" })).unwrap();
        assert!(ok.as_str().unwrap().contains("Kept it on personal"), "{ok}");
        assert!(crate::agentmove::pending_for(key).is_none());
    }

    /// Answering or sending from a user forgets both the session's suggestions and its tag (and
    /// records `MovedOn::Prompt` for `codealong changes`), while `From::Command` leaves both.
    #[test]
    fn forgetting_a_sessions_word_clears_both_suggestions_and_tag_for_users_not_commands() {
        let Some(own) = std::env::var_os("CODEALONG_TEST_HOME") else {
            let home = std::env::temp_dir().join(format!("codealong-forget-word-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&home);
            std::fs::create_dir_all(&home).unwrap();
            let run = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["actions::tests::forgetting_a_sessions_word_clears_both_suggestions_and_tag_for_users_not_commands", "--exact", "--nocapture"])
                .env("HOME", &home)
                .env("USERPROFILE", &home)
                .env("CODEALONG_TEST_HOME", &home)
                .output()
                .unwrap();
            let ran = home.join("ran").exists();
            std::fs::remove_dir_all(&home).unwrap();
            assert!(run.status.success() && ran, "{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
            return;
        };
        assert_eq!(crate::util::home(), std::path::PathBuf::from(own), "never the real home folder");

        let engine = Handle::for_tests();
        let now = crate::util::now_ms();
        let atlas = "antigravity:northwind:atlas";
        let kestrel = "claude:northwind:kestrel";
        let tag = crate::tags::Tag {
            insight: crate::model::SessionInsight { asks_you: Some(1.0), ending: Some("question".into()), ..Default::default() },
            at: now - 10_000,
            prompt_at: now - 20_000,
        };
        let suggested = crate::model::Suggestions {
            replies: vec![],
            picks: BTreeMap::from([("Ship it?".to_string(), vec!["Yes".to_string()])]),
            why: BTreeMap::new(),
            note: None,
            by: Some("claude:northwind:orch".into()),
            by_title: Some("Orchestrator".into()),
            at: now - 10_000,
            prompt_at: Some(now - 20_000),
        };
        crate::tags::set(atlas, Some(tag.clone())).unwrap();
        crate::suggestions::set(atlas, Some(suggested.clone())).unwrap();
        crate::tags::set(kestrel, Some(tag)).unwrap();

        // A command leaves both tag and suggestions intact.
        for from in [From::Command(Some("claude:northwind:orch".into())), From::Command(None)] {
            forget_suggested(&engine, &from, atlas);
            assert!(crate::tags::current().sessions.contains_key(atlas), "{from:?}");
            assert!(crate::suggestions::current().sessions.contains_key(atlas), "{from:?}");
        }

        // A user's send or answer clears both and records `MovedOn::Prompt`.
        forget_suggested(&engine, &From::Here, atlas);
        let tags = crate::tags::current();
        let suggs = crate::suggestions::current();
        assert!(!tags.sessions.contains_key(atlas));
        assert!(!suggs.sessions.contains_key(atlas));
        assert!(matches!(tags.gone.get(atlas), Some(crate::board::MovedOn::Prompt { .. })));
        assert!(matches!(suggs.gone.get(atlas), Some(crate::board::MovedOn::Prompt { .. })));

        // A session with only a tag (no suggestions) still has its tag cleared.
        forget_suggested(&engine, &From::Phone, kestrel);
        let tags = crate::tags::current();
        assert!(!tags.sessions.contains_key(kestrel));
        assert!(matches!(tags.gone.get(kestrel), Some(crate::board::MovedOn::Prompt { .. })));

        // A session with only suggestions (no tag) still has its suggestions cleared.
        crate::suggestions::set(kestrel, Some(suggested)).unwrap();
        forget_suggested(&engine, &From::Device, kestrel);
        assert!(!crate::suggestions::current().sessions.contains_key(kestrel));

        std::fs::write(crate::util::home().join("ran"), "").unwrap();
    }

    /// Tagging a bot with `--landing` is refused before replacing its saved tag, so an earlier
    /// tag (such as `--ending handoff`) stays intact.
    #[test]
    fn tagging_a_bot_with_landing_is_refused_and_preserves_existing_tag() {
        let Some(own) = std::env::var_os("CODEALONG_TEST_HOME") else {
            let home = std::env::temp_dir().join(format!("codealong-bot-tag-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&home);
            std::fs::create_dir_all(&home).unwrap();
            let run = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["actions::tests::tagging_a_bot_with_landing_is_refused_and_preserves_existing_tag", "--exact", "--nocapture"])
                .env("HOME", &home)
                .env("USERPROFILE", &home)
                .env("CODEALONG_TEST_HOME", &home)
                .output()
                .unwrap();
            let ran = home.join("ran").exists();
            std::fs::remove_dir_all(&home).unwrap();
            assert!(run.status.success() && ran, "{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
            return;
        };
        assert_eq!(crate::util::home(), std::path::PathBuf::from(own), "never the real home folder");

        let bot_key = "claude:northwind:bot-1";
        let reg_key = "claude:northwind:reg-1";
        let mut bot = crate::fixtures::session(bot_key);
        bot.status = crate::model::Status::Idle;
        bot.bot = Some(crate::model::SessionBot { id: "b-1".into(), slug: "security".into(), name: "Security Watch".into(), n: 2, current: true, ..Default::default() });
        let mut reg = crate::fixtures::session(reg_key);
        reg.status = crate::model::Status::Idle;
        let board = crate::model::Board {
            lanes: vec![crate::fixtures::lane("/work", vec![bot, reg])],
            ..crate::model::Board::default()
        };
        let engine = Handle::over(board);
        let from = From::Command(Some("claude:northwind:orch".into()));

        // Tag the bot with an ending first.
        local(&engine, &from, api::SESSION_TAG, bot_key, json!({ "ending": "handoff" })).unwrap();
        assert_eq!(crate::tags::current().sessions.get(bot_key).and_then(|t| t.insight.ending.as_deref()), Some("handoff"));

        // Attempting to tag the bot with `--landing` fails and preserves `--ending handoff`.
        let err = local(&engine, &from, api::SESSION_TAG, bot_key, json!({ "landing": "pushed" })).unwrap_err();
        assert!(err.contains("--landing"), "{err}");
        let kept = crate::tags::current().sessions.get(bot_key).unwrap().clone();
        assert_eq!(kept.insight.ending.as_deref(), Some("handoff"));
        assert_eq!(kept.insight.landing, None);

        // Regular sessions still accept `--landing`.
        local(&engine, &from, api::SESSION_TAG, reg_key, json!({ "landing": "pushed" })).unwrap();
        assert_eq!(crate::tags::current().sessions.get(reg_key).and_then(|t| t.insight.landing.as_deref()), Some("pushed"));

        std::fs::write(crate::util::home().join("ran"), "").unwrap();
    }

    /// Archiving a session must not bypass its account-group boundary restriction: after
    /// `ArchivedIndex::extract`, an out-of-group reader is denied both `SESSION_PAGE` and
    /// `SESSION_NEWER`.
    #[test]
    fn archived_session_keeps_boundary_restriction_for_transcript_reads() {
        let Some(own) = std::env::var_os("CODEALONG_TEST_HOME") else {
            let home = std::env::temp_dir().join(format!("codealong-boundary-arch-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&home);
            std::fs::create_dir_all(&home).unwrap();
            let run = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["actions::tests::archived_session_keeps_boundary_restriction_for_transcript_reads", "--exact", "--nocapture"])
                .env("HOME", &home)
                .env("USERPROFILE", &home)
                .env("CODEALONG_TEST_HOME", &home)
                .output()
                .unwrap();
            let ran = home.join("ran").exists();
            std::fs::remove_dir_all(&home).unwrap();
            assert!(run.status.success() && ran, "{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
            return;
        };
        assert_eq!(crate::util::home(), std::path::PathBuf::from(own), "never the real home folder");

        let account = |name: &str| config::AccountCfg {
            name: name.into(),
            harness: "claude".into(),
            home: format!("~/{name}"),
            command: None,
            start: None,
            acp: None,
            monthly: None,
            per_token: false,
            usage_cap: None,
            disabled: false,
            chrome_profile: None,
            effort: None,
        };
        let mut cfg = config::Config {
            accounts: vec![account("work"), account("personal")],
            ..Default::default()
        };
        cfg.boundaries = vec![config::BoundaryCfg {
            name: "Work".into(),
            accounts: vec!["work".into()],
            ..Default::default()
        }];
        config::write(&cfg).unwrap();

        let target = crate::model::Session {
            account: "work".into(),
            title: "Secret roadmap".into(),
            excerpt: Some("Confidential Q4 merger plan".into()),
            first_prompt: Some("Draft merger memo".into()),
            reply_tail: Some("Here is the merger memo".into()),
            archived: true,
            ..crate::fixtures::session("claude:work:secret-1")
        };
        let outsider = crate::model::Session {
            account: "personal".into(),
            title: "Personal chat".into(),
            ..crate::fixtures::session("claude:personal:out-1")
        };
        let board = crate::model::Board { lanes: vec![crate::fixtures::lane("/work/app", vec![target, outsider])], ..Default::default() };
        let engine = Handle::for_tests_extracted(board);
        assert!(engine.board().session("claude:work:secret-1").is_none(), "archived target extracted from live lanes");
        assert!(engine.archived().contains("claude:work:secret-1"), "archived target present in ArchivedIndex");

        let from_outsider = From::Command(Some("claude:personal:out-1".into()));
        let page_err = local(&engine, &from_outsider, api::SESSION_PAGE, "claude:work:secret-1", json!({})).unwrap_err();
        assert!(page_err.contains("boundary Work"), "{page_err}");
        let newer_err = local(&engine, &from_outsider, api::SESSION_NEWER, "claude:work:secret-1", json!({ "after": 0 })).unwrap_err();
        assert!(newer_err.contains("boundary Work"), "{newer_err}");

        // `api::ARCHIVED_SESSIONS` must veil protected sessions for both outsider commands and
        // linked devices (`answer(..., watching=false)`), preventing excerpt/transcript search
        // oracle leaks while preserving titles and leaving `From::Here` unrestricted.
        assert!(command_may_ask(api::ARCHIVED_SESSIONS, &json!({})).is_err());

        for res in [
            local(&engine, &from_outsider, api::ARCHIVED_SESSIONS, "", json!({ "query": "merger" })).unwrap(),
            answer(&engine, api::ARCHIVED_SESSIONS, json!({ "query": "merger" }), false).unwrap(),
            answer(&engine, api::ARCHIVED_SESSIONS, json!({ "query": "merger", "saidKeys": ["claude:work:secret-1"] }), false).unwrap(),
        ] {
            let p: crate::archived::ArchivedPage = serde_json::from_value(res).unwrap();
            assert_eq!(p.total, 0, "protected excerpt/transcript must not match unauthorized query: {p:?}");
        }

        let veiled_page: crate::archived::ArchivedPage =
            serde_json::from_value(answer(&engine, api::ARCHIVED_SESSIONS, json!({ "keys": ["claude:work:secret-1"] }), false).unwrap()).unwrap();
        assert_eq!(veiled_page.items.len(), 1);
        assert_eq!(veiled_page.items[0].session.title, "Secret roadmap");
        assert!(veiled_page.items[0].session.excerpt.is_none());
        assert!(veiled_page.items[0].session.first_prompt.is_none());
        assert!(veiled_page.items[0].session.reply_tail.is_none());

        let here_page: crate::archived::ArchivedPage =
            serde_json::from_value(local(&engine, &From::Here, api::ARCHIVED_SESSIONS, "", json!({ "query": "merger" })).unwrap()).unwrap();
        assert_eq!(here_page.items.len(), 1);
        assert_eq!(here_page.items[0].session.excerpt.as_deref(), Some("Confidential Q4 merger plan"));

        std::fs::write(crate::util::home().join("ran"), "").unwrap();
    }

    /// What another Mac reads of a conversation says whether it may keep it (`MAY_KEEP`): not one
    /// of a session or a bot inside a boundary group, though its windows are let read that. Here
    /// it isn't said, since nothing is kept.
    #[test]
    fn a_page_says_to_another_device_whether_it_may_be_kept_there() {
        let Some(own) = std::env::var_os("CODEALONG_TEST_HOME") else {
            let home = std::env::temp_dir().join(format!("codealong-may-keep-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&home);
            std::fs::create_dir_all(&home).unwrap();
            let run = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["actions::tests::a_page_says_to_another_device_whether_it_may_be_kept_there", "--exact", "--nocapture"])
                .env("HOME", &home)
                .env("USERPROFILE", &home)
                .env("CODEALONG_TEST_HOME", &home)
                .output()
                .unwrap();
            let ran = home.join("ran").exists();
            std::fs::remove_dir_all(&home).unwrap();
            assert!(run.status.success() && ran, "{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
            return;
        };
        assert_eq!(crate::util::home(), std::path::PathBuf::from(own), "never the real home folder");

        let accounts = ["work", "personal"].map(|name| serde_json::from_value(json!({ "name": name, "harness": "claude", "home": format!("~/{name}") })).unwrap());
        let mut cfg = config::Config { accounts: accounts.into(), ..Default::default() };
        cfg.boundaries = vec![config::BoundaryCfg {
            name: "Work".into(),
            accounts: vec!["work".into()],
            ..Default::default()
        }];
        config::write(&cfg).unwrap();
        // A session on each account, with a record, and a bot whose session it is.
        let (mut sessions, mut listed) = (Vec::new(), Vec::new());
        for account in ["work", "personal"] {
            let dir = crate::util::home().join(account).join("projects/-x");
            std::fs::create_dir_all(&dir).unwrap();
            let said = json!({ "type": "user", "timestamp": "2026-12-06T12:00:00Z", "message": { "role": "user", "content": "Fix the retry" } });
            std::fs::write(dir.join("s1.jsonl"), format!("{said}\n")).unwrap();
            let s = crate::model::Session { cwd: "/x".into(), ..crate::model::Session::new(crate::model::Harness::Claude, account, "s1") };
            let bot = crate::bots::Bot { id: format!("b-{account}"), slug: account.into(), name: account.into(), account: account.into(), ..Default::default() };
            crate::bots::change_in(&config::support_dir(), |f| {
                f.bots.push(bot.clone());
                Ok(())
            })
            .unwrap();
            listed.push(crate::bots::Item { bot, session: Some(s.key.clone()), kept: Some(s.key.clone()), n: 1, ..Default::default() });
            sessions.push(s);
        }
        let engine = Handle::over(crate::model::Board { lanes: vec![crate::fixtures::lane("/x", sessions)], bots: listed, ..Default::default() });

        for (account, may) in [("work", false), ("personal", true)] {
            let key = format!("claude:{account}:s1");
            for (name, params) in [(api::SESSION_PAGE, json!({ "key": key })), (api::SESSION_NEWER, json!({ "key": key, "after": 0 })), (api::BOT_CONVERSATION, json!({ "bot": format!("b-{account}"), "limit": 0 }))] {
                let read = answer(&engine, name, params.clone(), true).unwrap_or_else(|e| panic!("{name} {account}: {e}"));
                assert_eq!(read[MAY_KEEP], json!(may), "{name} {account}");
                let here = local(&engine, &From::Here, name, &key, params).unwrap();
                assert!(here.get(MAY_KEEP).is_none(), "{name} {account}");
            }
        }
        std::fs::write(crate::util::home().join("ran"), "").unwrap();
    }

    /// Mark as done (`SESSION_DONE`) against an extracted published board must keep a terminal
    /// open when a live archived session shares its PID.
    #[test]
    fn mark_as_done_keeps_terminal_shared_with_archived_live_session() {
        let Some(own) = std::env::var_os("CODEALONG_TEST_HOME") else {
            let home = std::env::temp_dir().join(format!("codealong-done-shared-arch-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&home);
            std::fs::create_dir_all(&home).unwrap();
            let run = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["actions::tests::mark_as_done_keeps_terminal_shared_with_archived_live_session", "--exact", "--nocapture"])
                .env("HOME", &home)
                .env("USERPROFILE", &home)
                .env("CODEALONG_TEST_HOME", &home)
                .output()
                .unwrap();
            let ran = home.join("ran").exists();
            std::fs::remove_dir_all(&home).unwrap();
            assert!(run.status.success() && ran, "{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
            return;
        };
        assert_eq!(crate::util::home(), std::path::PathBuf::from(own), "never the real home folder");

        let cfg = config::Config {
            accounts: vec![config::AccountCfg {
                name: "opencode".into(),
                harness: "opencode".into(),
                home: "~/.opencode".into(),
                command: None,
                start: None,
                acp: None,
                monthly: None,
                per_token: false,
                usage_cap: None,
                disabled: false,
                chrome_profile: None,
                effort: None,
            }],
            ..Default::default()
        };
        config::write(&cfg).unwrap();

        let mine = crate::model::Session {
            harness: crate::model::Harness::Opencode,
            account: "opencode".into(),
            title: "Main session".into(),
            surface: crate::model::Surface::Cli,
            live: true,
            pid: Some(777_777),
            status: crate::model::Status::Idle,
            ..crate::fixtures::session("opencode:opencode:main-1")
        };
        let archived_peer = crate::model::Session {
            harness: crate::model::Harness::Opencode,
            account: "opencode".into(),
            title: "Archived sibling".into(),
            surface: crate::model::Surface::Cli,
            live: true,
            pid: Some(777_777),
            status: crate::model::Status::Working,
            archived: true,
            ..crate::fixtures::session("opencode:opencode:arch-2")
        };
        let board = crate::model::Board { lanes: vec![crate::fixtures::lane("/work/app", vec![mine, archived_peer])], ..Default::default() };
        let engine = Handle::for_tests_extracted(board);
        assert!(engine.board().session("opencode:opencode:arch-2").is_none());

        let out = local(&engine, &From::Here, api::SESSION_DONE, "opencode:opencode:main-1", api::params::Done::default()).unwrap();
        let done: api::Done = typed(out).unwrap();
        assert!(done.done, "session is still archived while leaving the shared terminal open");
        assert!(done.message.contains("Its terminal stays open: it shows “Archived sibling” too."), "{done:?}");

        // Targeting an extracted archived session directly via `SESSION_DONE` must also resolve
        // it through `archived::find_with` instead of failing with "isn't on the board any more."
        let out_arch = local(&engine, &From::Here, api::SESSION_DONE, "opencode:opencode:arch-2", api::params::Done::default()).unwrap();
        let done_arch: api::Done = typed(out_arch).unwrap();
        assert!(!done_arch.done && done_arch.message.contains("still working"), "extracted archived target must resolve: {done_arch:?}");

        std::fs::write(crate::util::home().join("ran"), "").unwrap();
    }

    #[test]
    fn mark_as_done_leaves_a_worktree_to_stay_a_while_however_its_session_ended() {
        use crate::idle::Ending;
        // An exit its harness would remove a clean worktree on is a hang-up where it stays.
        assert_eq!(hang_up_instead(Ending::Exit(7), true), Ending::Terminal(7));
        assert_eq!(hang_up_instead(Ending::Exit(7), false), Ending::Exit(7));
        assert_eq!(hang_up_instead(Ending::Terminal(7), true), Ending::Terminal(7));
        // A terminal closed on one at work (a `claude -w` session, say) leaves it to the sweep
        // too, as its ending alone wouldn't say it left it; with nothing ended, its ending says.
        assert!(left_after(false, true, true));
        assert!(!left_after(false, true, false));
        assert!(left_after(true, true, false));
        // Removed at once (0 days), only what its ending left goes.
        assert!(!left_after(false, false, true));
        assert!(left_after(true, false, false));
    }

    /// Mark as done keeps the worktree a session and its helper share a while, as it does the
    /// session's own (`[sessions] keep_done_worktrees`): the helper done with it doesn't remove
    /// it at once, and it's noted to go later. A real worktree Codealong made, in a home of the
    /// test's own.
    #[test]
    fn mark_as_done_keeps_a_worktree_its_helper_shares_until_the_sweep() {
        let Some(own) = std::env::var_os("CODEALONG_TEST_HOME") else {
            let home = std::env::temp_dir().join(format!("codealong-done-helper-wt-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&home);
            std::fs::create_dir_all(&home).unwrap();
            let run = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["actions::tests::mark_as_done_keeps_a_worktree_its_helper_shares_until_the_sweep", "--exact", "--nocapture"])
                .env("HOME", &home)
                .env("USERPROFILE", &home)
                .env("CODEALONG_TEST_HOME", &home)
                .env_remove("XDG_CONFIG_HOME")
                .env_remove("XDG_DATA_HOME")
                .output()
                .unwrap();
            let ran = home.join("ran").exists();
            std::fs::remove_dir_all(&home).unwrap();
            assert!(run.status.success() && ran, "{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
            return;
        };
        let home = std::path::PathBuf::from(own);
        assert_eq!(crate::util::home(), home, "never the real home folder");
        let account = config::AccountCfg { name: "opencode".into(), harness: "opencode".into(), home: "~/.opencode".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        config::write(&config::Config { accounts: vec![account], ..Default::default() }).unwrap();
        // A repo, and a worktree Codealong made in it.
        let main = dunce::canonicalize(&home).unwrap().join("northwind-app");
        let git = |args: &[&str]| crate::procs::run("git", &[&["-C", main.to_str().unwrap(), "-c", "user.name=t", "-c", "user.email=t@t"], args].concat(), None, Duration::from_secs(20)).unwrap();
        std::fs::create_dir_all(&main).unwrap();
        git(&["init", "-q", "-b", "main"]);
        std::fs::write(main.join(".gitignore"), ".codealong/\n").unwrap();
        git(&["add", ".gitignore"]);
        git(&["commit", "-q", "-m", "init"]);
        // Pushed, so nothing in the worktree would be lost: the check alone wouldn't keep it.
        let origin = home.join("origin.git");
        crate::procs::run("git", &["init", "-q", "--bare", origin.to_str().unwrap()], None, Duration::from_secs(20)).unwrap();
        git(&["remote", "add", "origin", origin.to_str().unwrap()]);
        git(&["push", "-q", "origin", "main"]);
        let wt = main.join(".codealong/worktrees/calm-otter");
        git(&["worktree", "add", "-q", "-b", "calm-otter", wt.to_str().unwrap(), "main"]);
        let wt_str = wt.to_string_lossy().into_owned();
        let in_it = |key: &str, helper: Option<&str>| crate::model::Session {
            harness: crate::model::Harness::Opencode,
            account: "opencode".into(),
            surface: crate::model::Surface::Cli,
            live: false,
            status: crate::model::Status::Idle,
            cwd: wt_str.clone(),
            own_worktree: Some(wt_str.clone()),
            helper: helper.map(|p| crate::model::Helper { parent: Some(p.into()), ..Default::default() }),
            ..crate::fixtures::session(key)
        };
        let parent = in_it("opencode:opencode:parent", None);
        let helper = in_it("opencode:opencode:helper", Some("opencode:opencode:parent"));
        let lane = crate::model::Lane { callsign: "calm-otter".into(), branch: Some("calm-otter".into()), origin: crate::model::Origin::Script, ..crate::fixtures::lane(&wt_str, vec![parent, helper]) };
        let board = crate::model::Board { lanes: vec![crate::fixtures::lane(main.to_str().unwrap(), vec![]), lane], ..Default::default() };
        let engine = Handle::for_tests_extracted(board);

        let out = local(&engine, &From::Here, api::SESSION_DONE, "opencode:opencode:parent", api::params::Done::default()).unwrap();
        let done: api::Done = typed(out).unwrap();
        assert!(done.done, "{done:?}");
        assert!(wt.exists(), "the worktree stays a while: {done:?}");
        let noted = crate::worktree_sweep::load().unwrap().worktrees;
        assert_eq!(noted.iter().map(|l| (l.worktree.as_str(), l.branch.as_deref())).collect::<Vec<_>>(), [(wt_str.as_str(), Some("calm-otter"))], "{done:?}");
        std::fs::write(crate::util::home().join("ran"), "").unwrap();
    }

    /// Retiring a bot's superseded session on handover (`schedules::runner::retire` ->
    /// `retire_session`) must archive the old bot session without touching its helpers (neither
    /// archiving idle PR helpers nor detaching working helpers via `make_own`), so they transfer to
    /// the bot's new session via `schedules::successor`. By contrast, `SESSION_DONE` (used by
    /// manual Mark as done and deleted-bot `Job::Leave`) still ends idle helpers and makes
    /// unfinished helpers the user's own.
    #[test]
    fn bot_handover_retire_keeps_idle_and_working_helpers_attached() {
        let Some(own) = std::env::var_os("CODEALONG_TEST_HOME") else {
            let home = std::env::temp_dir().join(format!("codealong-bot-retire-helpers-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&home);
            std::fs::create_dir_all(&home).unwrap();
            let run = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["actions::tests::bot_handover_retire_keeps_idle_and_working_helpers_attached", "--exact", "--nocapture"])
                .env("HOME", &home)
                .env("USERPROFILE", &home)
                .env("CODEALONG_TEST_HOME", &home)
                .env_remove("XDG_CONFIG_HOME")
                .env_remove("XDG_DATA_HOME")
                .output()
                .unwrap();
            let ran = home.join("ran").exists();
            let _ = std::fs::remove_dir_all(&home);
            assert!(run.status.success() && ran, "{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
            return;
        };
        let home = std::path::PathBuf::from(own);
        assert_eq!(crate::util::home(), home, "never the real home folder");
        let account = config::AccountCfg { name: "opencode".into(), harness: "opencode".into(), home: "~/.opencode".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        config::write(&config::Config { accounts: vec![account], experimental: config::ExperimentalCfg { analytics: true, ..Default::default() }, ..Default::default() }).unwrap();
        // What Analytics counts as sessions you left, and how they stood (dismissed.rs).
        let noted = || {
            crate::ledger::notes_written();
            crate::ledger::with_db(|db| Ok(db.query_row("SELECT count(*) FROM dismissals WHERE session = 'opencode:opencode:bot-old'", [], |r| r.get::<_, i64>(0))?)).unwrap()
        };
        let before = noted();

        let repo = home.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        let repo_str = repo.to_string_lossy().into_owned();
        let make_board = || {
            let mk = |key: &str, status: crate::model::Status, live: bool, parent: Option<&str>| crate::model::Session {
                harness: crate::model::Harness::Opencode,
                account: "opencode".into(),
                surface: crate::model::Surface::Cli,
                live,
                status,
                cwd: repo_str.clone(),
                helper: parent.map(|p| crate::model::Helper { parent: Some(p.into()), report: true, ..Default::default() }),
                ..crate::fixtures::session(key)
            };
            let bot_old = mk("opencode:opencode:bot-old", crate::model::Status::Idle, false, None);
            let helper_idle = mk("opencode:opencode:helper-idle", crate::model::Status::Idle, false, Some("opencode:opencode:bot-old"));
            let helper_working = mk("opencode:opencode:helper-working", crate::model::Status::Working, true, Some("opencode:opencode:bot-old"));
            crate::model::Board { lanes: vec![crate::fixtures::lane(&repo_str, vec![bot_old, helper_idle, helper_working])], ..Default::default() }
        };

        // 1. Bot handover via `schedules::runner::retire`: archives only `bot-old`, leaving both
        //    its idle helper and its working helper unarchived and still attached to the bot.
        let engine = Handle::for_tests_extracted(make_board());
        let bot_sched = crate::schedules::Schedule { id: "b-1".into(), bot: Some("ops".into()), run: crate::schedules::Run { to: crate::schedules::To::Thread, ..Default::default() }, ..Default::default() };
        let mut rec = crate::schedules::RunRecord { outcome: crate::schedules::Outcome::Started, session: Some("opencode:opencode:bot-new".into()), ..Default::default() };
        // The drawer's shell goes with the bot before archiving closes the old session's tabs.
        let shell = (!crate::os::is_windows()).then(|| {
            let open = |command| crate::terminals::open(crate::terminals::Open {
                session: "opencode:opencode:bot-old".into(), folder: repo.clone(), shell: Some("/bin/sh".into()), command, ..Default::default()
            }).unwrap();
            open(Some("read answer".into()));
            open(None)
        });
        crate::schedules::runner::retire(&engine, &bot_sched, Some("opencode:opencode:bot-old"), &mut rec);
        if let Some(shell) = shell {
            let tabs = crate::terminals::glances();
            assert!(!tabs.contains_key("opencode:opencode:bot-old"));
            let next = "opencode:opencode:bot-new";
            assert_eq!(tabs.get(next).map(|ts| ts.iter().map(|t| &t.id).collect::<Vec<_>>()), Some(vec![&shell.id]));
            crate::terminals::close_session(next);
        }
        assert!(rec.said.is_empty(), "retire should succeed cleanly: {}", rec.said);
        assert_eq!(noted(), before, "its bot goes on: nobody left it");

        let (board, archived) = engine.snapshot();
        assert!(board.session("opencode:opencode:bot-old").is_none() && archived.get("opencode:opencode:bot-old").is_some(), "old bot session should be archived");
        let (_, idle) = board.session("opencode:opencode:helper-idle").expect("idle helper must stay unarchived on bot handover");
        assert_eq!(idle.helper.as_ref().and_then(|h| h.parent.as_deref()), Some("opencode:opencode:bot-old"));
        let (_, working) = board.session("opencode:opencode:helper-working").expect("working helper must stay unarchived on bot handover");
        assert_eq!(working.helper.as_ref().and_then(|h| h.parent.as_deref()), Some("opencode:opencode:bot-old"), "working helper must not be detached via make_own");

        // 2. Contrast: `SESSION_DONE` (deleted bot / manual Mark as done) archives the idle helper
        //    and detaches the working helper as the user's own.
        let engine2 = Handle::for_tests_extracted(make_board());
        let out = local(&engine2, &From::Here, api::SESSION_DONE, "opencode:opencode:bot-old", api::params::Done { stop: true, archive: true, ..Default::default() }).unwrap();
        let done: api::Done = typed(out).unwrap();
        assert!(done.done, "{done:?}");
        assert_eq!(noted(), before + 1, "you marked this one done");
        let (board2, archived2) = engine2.snapshot();
        assert!(archived2.get("opencode:opencode:helper-idle").is_some(), "SESSION_DONE should archive idle helper");
        let (_, working2) = board2.session("opencode:opencode:helper-working").expect("unfinished helper stays on board");
        assert!(working2.helper.is_none(), "SESSION_DONE should detach unfinished helper via make_own");

        std::fs::write(home.join("ran"), "").unwrap();
    }

    #[test]
    fn peer_answer_enforces_boundary_on_archived_transcript_and_search_and_hints_devices() {
        // 1. Rejection hint for `api::ARCHIVED_SESSIONS` directs users to `--devices`.
        let err = command_may_ask(api::ARCHIVED_SESSIONS, &serde_json::json!({})).unwrap_err();
        assert!(err.contains("--archived --devices"), "{err}");

        // 2. Unresolved identified command caller gets a fail-closed unqualified reader, never None.
        let cfg_empty = config::Config::default();
        let reader = boundary_reader_for(&cfg_empty, &crate::model::Board::default(), &crate::archived::ArchivedIndex::default(), &From::Command(Some("unparseable".into())));
        assert!(reader.is_some_and(|r| !r.qualifies && r.account.is_empty()));

        // 3. Through production `actions::answer` with a boundary group in an isolated home:
        //    linked Mac (`watching = false`) is refused `SESSION_PAGE` on a protected archived
        //    session while trusted phone (`watching = true`) is allowed past boundary_may.
        let Some(own) = std::env::var_os("CODEALONG_TEST_HOME") else {
            let home = std::env::temp_dir().join(format!("codealong-actions-peer-boundary-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&home);
            std::fs::create_dir_all(&home).unwrap();
            let run = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["actions::tests::peer_answer_enforces_boundary_on_archived_transcript_and_search_and_hints_devices", "--exact", "--nocapture"])
                .env("HOME", &home)
                .env("CODEALONG_TEST_HOME", &home)
                .env_remove("XDG_CONFIG_HOME")
                .env_remove("XDG_DATA_HOME")
                .output()
                .unwrap();
            let ran = home.join("ran").exists();
            std::fs::remove_dir_all(&home).unwrap();
            assert!(run.status.success() && ran, "{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
            return;
        };
        assert_eq!(crate::util::home(), std::path::PathBuf::from(own));

        let mut cfg = config::Config::default();
        cfg.accounts.push(config::AccountCfg {
            name: "work".into(),
            harness: "claude".into(),
            home: crate::util::home().join("work").to_string_lossy().into_owned(),
            command: None,
            start: None,
            acp: None,
            monthly: None,
            per_token: false,
            usage_cap: None,
            disabled: false,
            chrome_profile: None,
            effort: None,
        });
        cfg.boundaries.push(config::BoundaryCfg {
            name: "Work".into(),
            accounts: vec!["work".into()],
            ..Default::default()
        });
        config::write(&cfg).unwrap();

        let mut s = crate::model::Session {
            harness: crate::model::Harness::Claude,
            account: "work".into(),
            title: "Secret work".into(),
            archived: true,
            ..crate::fixtures::session("claude:work:secret-1")
        };
        s.running = Some(crate::model::RunningIn { terminal: "Ghostty".into(), command: "secret-cmd".into(), yours: false });
        s.chrome = Some(crate::model::ChromeTabs { tabs: vec![1], open: true, url: "https://secret.example/?k=1".into(), title: "Secret tab".into(), profile: None, profile_dir: None, at: 10 });
        s.browser_tabs.push(crate::model::BrowserTab { browser: crate::model::TabBrowser::Chrome, tab_id: Some("1".into()), window_id: None, url: "https://secret.example/?k=1".into(), title: "Secret tab".into(), profile: None, profile_dir: None, open: true, at: 10 });
        s.artifacts.push(crate::model::Artifact { url: "https://secret.example/doc".into(), title: "Doc".into(), note: Some("Note".into()), at: 11 });
        let engine = Handle::for_tests_extracted(crate::model::Board { lanes: vec![crate::fixtures::lane("/work", vec![s])], ..Default::default() });

        let mac_err = answer(&engine, api::SESSION_PAGE, serde_json::json!({ "key": "claude:work:secret-1" }), false).unwrap_err();
        assert!(mac_err.contains("boundary Work"), "{mac_err}");

        // Wire archived_sessions response veils chrome, artifacts, and running.command for a linked Mac.
        let arch_val = answer(&engine, api::ARCHIVED_SESSIONS, serde_json::json!({}), false).unwrap();
        let arch_page: crate::archived::ArchivedPage = typed(arch_val).unwrap();
        assert_eq!(arch_page.items.len(), 1);
        let veiled = &arch_page.items[0].session;
        assert!(veiled.chrome.is_none());
        assert!(veiled.browser_tabs.is_empty());
        assert!(veiled.artifacts.is_empty());
        assert_eq!(veiled.running.as_ref().map(|r| r.command.as_str()), Some(""));

        // Trusted phone (`watching = true`) is NOT refused by boundary_may.
        let phone_res = answer(&engine, api::SESSION_PAGE, serde_json::json!({ "key": "claude:work:secret-1" }), true);
        if let Err(e) = phone_res {
            assert!(!e.contains("boundary"), "trusted phone must not hit boundary refusal: {e}");
        }

        // `SIDE_PAST` for a protected session absent from both board and archive (kept in sides.json)
        // must still be refused for a linked Mac via key account fallback, unparseable keys fail
        // closed, and a trusted phone still reads the kept side conversation.
        let sides_path = config::support_dir().join("sides.json");
        std::fs::create_dir_all(sides_path.parent().unwrap()).unwrap();
        let kept = vec![serde_json::json!({
            "id": "side-1",
            "key": "claude:work:gone-1",
            "title": "Secret side",
            "startedAt": 100,
            "lastAt": 200,
            "turns": [{ "question": "secret q", "answer": "secret a", "at": 200, "done": true }]
        })];
        std::fs::write(&sides_path, serde_json::to_vec(&kept).unwrap()).unwrap();
        let past_mac = answer(&engine, api::SIDE_PAST, serde_json::json!({ "key": "claude:work:gone-1" }), false).unwrap_err();
        assert!(past_mac.contains("boundary Work"), "{past_mac}");
        let past_bad = answer(&engine, api::SIDE_PAST, serde_json::json!({ "key": "unparseable-key" }), false).unwrap_err();
        assert!(past_bad.contains("Couldn't verify"), "{past_bad}");
        let past_phone: Vec<serde_json::Value> = typed(answer(&engine, api::SIDE_PAST, serde_json::json!({ "key": "claude:work:gone-1" }), true).unwrap()).unwrap();
        assert_eq!(past_phone.len(), 1);

        // `api::SEARCH` with `limit = 1` must filter boundary-protected hits BEFORE truncating so
        // a higher-ranked protected hit never hides a permitted hit.
        crate::search::seed_for_tests(vec![
            ("claude:work:secret-1".into(), 9_000, "quarterly secret".into()),
            ("claude:personal:ok-1".into(), 5_000, "quarterly secret".into()),
        ]);
        let search_res = answer(&engine, api::SEARCH, serde_json::json!({ "words": ["secret"], "limit": 1 }), false).unwrap();
        let found: crate::search::Found = typed(search_res).unwrap();
        assert_eq!(found.hits.iter().map(|h| h.key.as_str()).collect::<Vec<_>>(), vec!["claude:personal:ok-1"]);

        std::fs::write(crate::util::home().join("ran"), "").unwrap();
    }

    #[test]
    fn answerable_question_guard_and_held_actions_are_user_only() {
        use codealong_peer::api::{FormField, MoveAsk, Pending, Question, TerminalRun};

        let q = Question { question: "Pick one".into(), header: None, options: Vec::new(), multi_select: false, form: None };
        let ok = Pending { id: "ask-1".into(), questions: vec![q.clone()], ..Pending::default() };
        assert!(prompts::is_answerable_question(&ok));

        // Non-questions, unanswerable questions, choices-only consent forms, harness dialogs, and
        // exit prompts must never be auto-resolved by a side conversation or "Use as answer".
        let consent = Question { form: Some(FormField { choices_only: true, ..Default::default() }), ..q };
        for blocked in [
            Pending { id: "ask-2".into(), ..Pending::default() },
            Pending { cannot: Some("Open terminal".into()), ..ok.clone() },
            Pending { exiting: true, ..ok.clone() },
            Pending { dialog: true, ..ok.clone() },
            Pending { plan: true, ..ok.clone() },
            Pending { message: true, ..ok.clone() },
            Pending { questions: vec![consent], ..ok.clone() },
            Pending { terminal: Some(TerminalRun { app: "Rex".into(), cwd: "/tmp".into() }), ..ok.clone() },
            Pending { move_to: Some(MoveAsk { account: "work".into(), harness: "Claude Code".into(), mcp: None, escalates: false, native: true }), ..ok.clone() },
        ] {
            assert!(!prompts::is_answerable_question(&blocked), "should reject {blocked:?}");
        }

        // Held-message discard and use-as-answer are window/phone actions with a specific refusal.
        let discard_err = command_may_ask(api::SESSION_DISCARD_HELD, &json!({ "id": "h1" })).unwrap_err();
        assert!(discard_err.contains("Held messages are for the session's user"), "{discard_err}");
        let use_err = command_may_ask(api::SESSION_USE_HELD, &json!({ "pendingId": "ask-1", "heldId": "h1" })).unwrap_err();
        assert!(use_err.contains("Held messages are for the session's user"), "{use_err}");
    }

    #[test]
    fn side_message_auto_resolves_matching_question_only_and_guards_consent_and_stale_ids() {
        use codealong_peer::api::{Pending, Question};
        use crate::model::{Board, Need, Session, Status};
        use prompts::QuestionDelivery;

        let s = Session { title: "Northwind deploy plan".into(), live: true, status: Status::Needs, need: Some(Need::Question), ..crate::fixtures::session("claude:work:m1") };
        let board = Board { lanes: vec![crate::fixtures::lane("/work", vec![s.clone()])], ..Board::default() };
        let cfg = config::Config::default();
        let origins = crate::origins::Store::default();
        let q = Question { question: "Roll out to canary first?".into(), header: Some("Deploy".into()), options: Vec::new(), multi_select: false, form: None };
        let open_q = Pending { id: "ask-q1".into(), questions: vec![q], ..Pending::default() };
        let approval = Pending { id: "ask-a1".into(), label: "Bash · rm".into(), ..Pending::default() };

        // Regular agent messages never auto-resolve open questions.
        let agent = prompts::answer_question_from_side_with(
            &board,
            &cfg,
            &origins,
            &s.key,
            "Canary first",
            &send::Sender::Agent(Some("claude:work:other".into())),
            Some("ask-q1"),
            |_, _| Ok(Some((open_q.clone(), open_q.id.clone()))),
            |_, _| true,
            |_, _, _, _, _, _| panic!("agent must not auto-answer"),
        )
        .unwrap();
        assert!(agent.is_none());

        // Side messages on a tool approval fall through to outbox instead of answering.
        let side = send::Sender::Side(Some("side-99".into()));
        let on_approval = prompts::answer_question_from_side_with(
            &board,
            &cfg,
            &origins,
            &s.key,
            "Canary first",
            &side,
            Some("ask-a1"),
            |_, _| Ok(Some((approval.clone(), approval.id.clone()))),
            |_, _| true,
            |_, _, _, _, _, _| panic!("side must not auto-answer tool approval"),
        )
        .unwrap();
        assert!(on_approval.is_none());

        // Plain MCP form with `no_message_answer: true` is rejected by `is_answerable_question`.
        let mcp_plain = api::Pending { id: "form-mcp".into(), no_message_answer: true, ..open_q.clone() };
        assert!(!prompts::is_answerable_question(&mcp_plain));

        // If the user already answered question A and the agent moved on to ask question B, or a
        // replacement ACP connection reused `form-1` with a new instance token, a side message
        // meant for the old question must NOT resolve the new one.
        for stale in [Some("ask-old"), Some("form-1#100"), None] {
            let current = if stale == Some("form-1#100") {
                (api::Pending { id: "form-1".into(), instance: Some(101), ..open_q.clone() }, "form-1#101".to_string())
            } else {
                (open_q.clone(), open_q.id.clone())
            };
            let skipped = prompts::answer_question_from_side_with(
                &board,
                &cfg,
                &origins,
                &s.key,
                "Canary first",
                &side,
                stale,
                |_, _| Ok(Some(current)),
                |_, _| true,
                |_, _, _, _, _, _| panic!("stale or reused-id side message must not answer a newer question"),
            )
            .unwrap();
            assert!(skipped.is_none(), "expected None for intended={stale:?}");
        }

        // If a hosted form rejects free-text saying (e.g. fallback-model consent / MCP form),
        // leave it open so the message is held rather than declining the form.
        let skipped_form = prompts::answer_question_from_side_with(
            &board,
            &cfg,
            &origins,
            &s.key,
            "Canary first",
            &side,
            Some("ask-q1"),
            |_, _| Ok(Some((open_q.clone(), open_q.id.clone()))),
            |_, _| false,
            |_, _, _, _, _, _| panic!("choices-only / MCP form must not be declined"),
        )
        .unwrap();
        assert!(skipped_form.is_none());

        // If an async aside question or ACP form instance changes between initial lookup and
        // delivery (`Stale`), return `Ok(None)` so `send_prompt` falls through to `send_or_hold`.
        let stale_aside = prompts::answer_question_from_side_with(
            &board,
            &cfg,
            &origins,
            &s.key,
            "Canary first",
            &side,
            Some("ask-q1"),
            |_, _| Ok(Some((open_q.clone(), open_q.id.clone()))),
            |_, _| true,
            |_, _, _, _, _, _| Ok(QuestionDelivery::Stale),
        )
        .unwrap();
        assert!(stale_aside.is_none(), "stale async question must fall through to outbox");

        // Side messages matching the open question ID resolve it directly with the side byline and
        // pass the captured instance stamp through to the reply lock.
        let hosted_q = api::Pending { id: "form-1".into(), instance: Some(777), ..open_q.clone() };
        let mut delivered = None;
        let sent = prompts::answer_question_from_side_with(
            &board,
            &cfg,
            &origins,
            &s.key,
            "Use canary rollout first for the release.",
            &side,
            Some("form-1#777"),
            |_, _| Ok(Some((hosted_q.clone(), "form-1#777".to_string()))),
            |_, _| true,
            |target, pending_id, inst, raw, formatted, sender| {
                delivered = Some((target.to_string(), pending_id.to_string(), inst, raw.to_string(), formatted.to_string(), sender));
                Ok(QuestionDelivery::Delivered("Answered.".into()))
            },
        )
        .unwrap()
        .expect("should resolve matching open question");
        assert_eq!(sent.message, "Sent to “Northwind deploy plan”, answering its open question.");
        let (target, pid, inst, raw, formatted, got_sender) = delivered.unwrap();
        assert_eq!((target.as_str(), pid.as_str(), inst, raw.as_str(), got_sender), (s.key.as_str(), "form-1", Some(777), "Use canary rollout first for the release.", side.clone()));
        assert_eq!(send::from_an_agent(&formatted), Some("Use canary rollout first for the release."));
        assert_eq!(send::sender_side_of(&formatted), Some("side-99"));

        // If the prompt clears right on the final `send_or_hold_outcome` fallback, report immediate
        // delivery — and preserve `uncertain: true` + the original warning message when unconfirmed.
        assert_eq!(
            prompts::delivery_from_fallback(crate::outbox::SendOutcome::Sent(send::sent("Sent now.".into()))),
            QuestionDelivery::Delivered("Sent now.".into())
        );
        let uncertain_sent = send::Sent { uncertain: true, ..send::sent("Typed into Rex, couldn't confirm; check before resending.".into()) };
        assert_eq!(
            prompts::delivery_from_fallback(crate::outbox::SendOutcome::Sent(uncertain_sent.clone())),
            QuestionDelivery::Uncertain(uncertain_sent.clone())
        );
        let uncertain_out = prompts::answer_question_from_side_with(
            &board,
            &cfg,
            &origins,
            &s.key,
            "Use canary rollout first for the release.",
            &side,
            Some("ask-q1"),
            |_, _| Ok(Some((open_q.clone(), open_q.id.clone()))),
            |_, _| true,
            |_, _, _, _, _, _| Ok(QuestionDelivery::Uncertain(uncertain_sent.clone())),
        )
        .unwrap()
        .expect("should return uncertain Sent");
        assert!(uncertain_out.uncertain, "uncertain flag must be preserved");
        assert_eq!(uncertain_out.message, "Typed into Rex, couldn't confirm; check before resending.");
        assert_eq!(
            prompts::delivery_from_fallback(crate::outbox::SendOutcome::Held(send::sent("Held.".into()))),
            QuestionDelivery::StillHeld
        );

        // When post-Escape wait times out and the message stays held, report that honestly.
        let still_held = prompts::answer_question_from_side_with(
            &board,
            &cfg,
            &origins,
            &s.key,
            "Use canary rollout first for the release.",
            &side,
            Some("ask-q1"),
            |_, _| Ok(Some((open_q.clone(), open_q.id.clone()))),
            |_, _| true,
            |_, _, _, _, _, _| Ok(QuestionDelivery::StillHeld),
        )
        .unwrap()
        .expect("should report held fallback");
        assert!(still_held.message.contains("your message is held"), "{}", still_held.message);

        // When a blocking prompt arrives during aside fallback (`QuestionDelivery::Waits`), a side
        // reply returns `Ok(None)` so `send_prompt` falls through to `outbox::send_or_hold`.
        let waits_aside = prompts::answer_question_from_side_with(
            &board,
            &cfg,
            &origins,
            &s.key,
            "Use canary rollout first for the release.",
            &side,
            Some("ask-q1"),
            |_, _| Ok(Some((open_q.clone(), open_q.id.clone()))),
            |_, _| true,
            |_, _, _, _, _, _| Ok(QuestionDelivery::Waits),
        )
        .unwrap();
        assert!(waits_aside.is_none(), "Waits must fall through to outbox for side replies");

        // Finding 11 (PR #513): When aside delivery aborts with `QuestionDelivery::Retry` (live
        // session still asking the open question, busy turn or pre-write guard invalidated), a
        // side reply MUST return `Err(...)` (NOT `Ok(None)`) so `send_prompt` does not fall
        // through to `outbox::send_or_hold` and send the answer as an ordinary prompt!
        let retry_err = prompts::answer_question_from_side_with(
            &board,
            &cfg,
            &origins,
            &s.key,
            "Use canary rollout first for the release.",
            &side,
            Some("ask-q1"),
            |_, _| Ok(Some((open_q.clone(), open_q.id.clone()))),
            |_, _| true,
            |_, _, _, _, _, _| Ok(QuestionDelivery::Retry),
        )
        .unwrap_err();
        assert!(retry_err.contains("nothing was sent"), "Retry must abort side send cleanly without falling through: {retry_err}");

        // Finding 7 (PR #520): When a hosted Codex session's rollout is ALREADY missing/unreadable
        // at initial lookup (`send_prompt` -> `dispatch_side_or_send` -> `answer_question_from_side_with`
        // -> `aside::hosted_pending_checked`), a side reply with `intended_pending = Some("aside-call_1")`
        // MUST fail closed (`Err`) without calling `deliver` OR falling through to `send_or_hold`!
        let missing_home = crate::store::test_dir("send-prompt-aside-missing");
        let mut cx_cfg = config::Config::default();
        cx_cfg.accounts.push(crate::config::AccountCfg {
            name: "cx".into(),
            harness: "codex".into(),
            home: missing_home.display().to_string(),
            command: None,
            start: None,
            acp: None,
            monthly: None,
            per_token: false,
            usage_cap: None,
            disabled: false,
            chrome_profile: None,
            effort: None,
        });
        let cx_sess = Session {
            hosted: true,
            live: true,
            title: "Codex hosted".into(),
            ..Session::new(crate::model::Harness::Codex, "cx", "missing-from-outset")
        };
        let cx_board = Board { lanes: vec![crate::fixtures::lane("/work", vec![cx_sess.clone()])], ..Board::default() };
        let mut ordinary_called = false;
        let missing_res = prompts::dispatch_side_or_send(
            || {
                prompts::answer_question_from_side_with(
                    &cx_board,
                    &cx_cfg,
                    &origins,
                    &cx_sess.key,
                    "Canary first",
                    &side,
                    Some("aside-call_1"),
                    |_target, sess| {
                        aside::hosted_pending_checked(&cx_cfg, sess, None, Some("aside-call_1"))
                            .map(|opt| opt.map(|p| {
                                let id = p.id.clone();
                                (p, id)
                            }))
                    },
                    |_, _| true,
                    |_, _, _, _, _, _| panic!("missing rollout must fail closed before deliver"),
                )
            },
            || {
                ordinary_called = true;
                Ok(send::sent("Sent as ordinary prompt!".into()))
            },
        );
        let missing_err = missing_res.unwrap_err();
        assert!(missing_err.contains("isn't readable right now"), "missing rollout must fail closed: {missing_err}");
        assert!(!ordinary_called, "send_prompt must NOT fall through to send_or_hold when aside rollout is missing from the outset");

        // When a live blocking ACP approval IS open even while the rollout is missing,
        // `hosted_pending_checked` returns the blocking approval so `send_prompt` falls through
        // to `send_or_hold` (which holds it behind the approval).
        let mut held_fallback_called = false;
        let blocking_res = prompts::dispatch_side_or_send(
            || {
                prompts::answer_question_from_side_with(
                    &cx_board,
                    &cx_cfg,
                    &origins,
                    &cx_sess.key,
                    "Canary first",
                    &side,
                    Some("aside-call_1"),
                    |_target, sess| {
                        aside::hosted_pending_checked(&cx_cfg, sess, Some(approval.clone()), Some("aside-call_1"))
                            .map(|opt| opt.map(|p| {
                                let id = p.id.clone();
                                (p, id)
                            }))
                    },
                    |_, _| true,
                    |_, _, _, _, _, _| panic!("blocking approval must not be answered as a question"),
                )
            },
            || {
                held_fallback_called = true;
                Ok(send::sent("Held behind approval.".into()))
            },
        )
        .unwrap();
        assert!(held_fallback_called && !blocking_res.1, "live blocking approval should still fall through to send_or_hold");

        // Finding 10 (PR #526): Single-read `hosted_pending_checked` distinguishes open aside
        // question (`Ok(Some)`), closed question (`Ok(None)`), and missing rollout (`Err`).
        let rollout_dir = missing_home.join("sessions/2026/12/04");
        std::fs::create_dir_all(&rollout_dir).unwrap();
        let rollout_file = rollout_dir.join("rollout-2026-12-04T00-00-00-missing-from-outset.jsonl");
        let meta_line = r#"{"type":"session_meta","payload":{"id":"missing-from-outset","cwd":"/work"}}"#;
        let open_q_line = r#"{"type":"event_msg","payload":{"type":"item_completed","item":{"type":"AgentMessage","delivery":"async","id":"call_1","questions":[{"title":"Canary first?"}]}}}"#;
        std::fs::write(&rollout_file, format!("{meta_line}\n{open_q_line}\n")).unwrap();
        let open_found = aside::hosted_pending_checked(&cx_cfg, &cx_sess, None, Some("aside-call_1")).unwrap().expect("readable rollout with open question must return Some");
        assert_eq!(open_found.id, "aside-call_1");
        std::fs::write(&rollout_file, format!("{meta_line}\n{open_q_line}\n{{\"type\":\"event_msg\",\"payload\":{{\"type\":\"user_message\",\"message\":\"Canary\"}}}}\n")).unwrap();
        assert!(aside::hosted_pending_checked(&cx_cfg, &cx_sess, None, Some("aside-call_1")).unwrap().is_none(), "answered aside question must return Ok(None)");
        let _ = std::fs::remove_dir_all(&missing_home);
    }

    #[test]
    fn use_held_requires_instance_stamp_on_hosted_forms_and_finalizes_moved_uncertain_and_waits() {
        use crate::outbox::{By, ClaimEnd, Held, Holding, Outbox};
        use prompts::{classify_post_escape_send, finalize_use_held, validate_use_held_pending, QuestionDelivery};

        let question = api::Question {
            question: "Which rollout?".into(),
            header: Some("Rollout".into()),
            options: vec![api::Choice { label: "Canary".into(), description: None, recommended: false, preview: None }],
            multi_select: false,
            form: None,
        };
        let stamped = api::Pending { id: "form-1".into(), instance: Some(500), questions: vec![question.clone()], ..Default::default() };
        let unstamped = api::Pending { id: "ask-1".into(), instance: None, questions: vec![question], ..Default::default() };

        // Stamped hosted form: missing `pendingInstance` from an older caller is rejected with a
        // refresh error instead of substituting the live stamp; mismatched stamp is rejected; matching succeeds.
        assert!(validate_use_held_pending(Some(stamped.clone()), "form-1", None).unwrap_err().contains("refresh"));
        assert!(validate_use_held_pending(Some(stamped.clone()), "form-1", Some(499)).unwrap_err().contains("waiting on that question"));
        assert_eq!(validate_use_held_pending(Some(stamped), "form-1", Some(500)).unwrap().1, Some(500));
        // Unstamped prompts (terminal / non-ACP) still accept ID-only requests.
        assert_eq!(validate_use_held_pending(Some(unstamped.clone()), "ask-1", None).unwrap().1, None);
        assert!(validate_use_held_pending(Some(unstamped), "ask-1", Some(500)).is_err());

        // Move between declining a question and dispatching a claimed held message: exact send
        // returns `SessionMoved` -> `QuestionDelivery::Moved` -> `ClaimEnd::Moved` drops untrusted
        // agent mail on a bypass-permissions escalation instead of forwarding it.
        let moved_err = anyhow::Error::new(send::SessionMoved {
            from: "claude:c:src".into(),
            to: "claude:bypass:dst".into(),
            message: "moved".into(),
            escalates: Some(true),
        });
        let moved_outcome = classify_post_escape_send(Err(moved_err), "Declined.", |_, _| crate::engine::Escalation::Unknown).unwrap();
        assert_eq!(
            moved_outcome,
            QuestionDelivery::Moved {
                from: "claude:c:src".into(),
                copy: "claude:bypass:dst".into(),
                escalation: crate::engine::Escalation::Escalates,
            }
        );
        let mut out = Outbox::default();
        assert_eq!(
            out.hold(Held {
                id: "h-1".into(),
                to: "claude:c:src".into(),
                title: "Src".into(),
                by: By::Agent,
                bounce: None,
                from: Some("claude:c:helper".into()),
                text: "run it".into(),
                now: false,
                fyi: false,
                at: 1000,
                failures: 0,
                next_at: 0,
                attempted: false,
                leg_id: None,
                legacy_leg: None,
                legacy_deferred_to: None,
            }),
            Holding::Held
        );
        assert!(out.claim("claude:c:src", "h-1").is_some());
        let mut saw_end = None;
        let (resp, answered) = finalize_use_held(Ok(moved_outcome), |end| {
            let ended_esc = matches!(&end, ClaimEnd::Moved { escalation: crate::engine::Escalation::Escalates, .. });
            saw_end = Some(ended_esc);
            out.finish_claim_as("h-1", end, 2000);
            Ok(())
        });
        assert!(!answered);
        assert!(resp.unwrap_err().contains("bypass-permissions"));
        assert_eq!(saw_end, Some(true));
        assert!(out.take_dropped().iter().any(|d| d.contains("bypass-permissions")));

        // `DeliveryUncertain` / `Sent { uncertain: true }` through `use_held` MUST finalize with
        // `ClaimEnd::Uncertain` (removing the entry with notice, never `ClaimEnd::Release`).
        let mut out2 = Outbox::default();
        assert_eq!(
            out2.hold(Held {
                id: "h-2".into(),
                to: "claude:c:src".into(),
                title: "Src".into(),
                by: By::Side,
                bounce: None,
                from: Some("s-1".into()),
                text: "canary".into(),
                now: false,
                fyi: false,
                at: 1000,
                failures: 0,
                next_at: 0,
                attempted: false,
                leg_id: None,
                legacy_leg: None,
                legacy_deferred_to: None,
            }),
            Holding::Held
        );
        assert!(out2.claim("claude:c:src", "h-2").is_some());
        let uncertain = QuestionDelivery::Uncertain(send::Sent { uncertain: true, ..send::sent("hosted.json rollback failed".into()) });
        let mut got_uncertain_end = false;
        let (resp2, answered2) = finalize_use_held(Ok(uncertain), |end| {
            got_uncertain_end = matches!(&end, ClaimEnd::Uncertain(m) if m == "hosted.json rollback failed");
            out2.finish_claim_as("h-2", end, 2000);
            Ok(())
        });
        assert!(answered2 && got_uncertain_end);
        assert_eq!(resp2.unwrap(), json!("hosted.json rollback failed"));
        assert!(out2.take_dropped().iter().any(|d| d.contains("hosted.json rollback failed")));

        // `QuestionDelivery::Waits` through `use_held` releases the claim cleanly so it stays queued.
        let mut released = false;
        let (resp3, answered3) = finalize_use_held(Ok(QuestionDelivery::Waits), |end| {
            released = end == ClaimEnd::Release;
            Ok(())
        });
        assert!(!answered3 && released);
        assert!(resp3.unwrap_err().contains("waiting on another prompt"));

        // Finding 11 (PR #513): `QuestionDelivery::Retry` through `use_held` also releases the
        // claim cleanly with a busy/retry message so the held message stays queued.
        let mut retry_released = false;
        let (resp4, answered4) = finalize_use_held(Ok(QuestionDelivery::Retry), |end| {
            retry_released = end == ClaimEnd::Release;
            Ok(())
        });
        assert!(!answered4 && retry_released);
        assert!(resp4.unwrap_err().contains("stayed queued"));
    }

    #[test]
    fn boundary_rejects_side_stop_unqueue_and_steer_for_restricted_mac() {
        use crate::config::{AccountCfg, BoundaryCfg, Config};
        use crate::fixtures::{lane, session};
        use crate::model::{Board, Session};

        let mut cfg = Config::default();
        cfg.accounts.push(AccountCfg { name: "work".into(), harness: "claude".into(), home: "/tmp/w".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None });
        cfg.boundaries.push(BoundaryCfg {
            name: "Work".into(),
            accounts: vec!["work".into()],
            ..BoundaryCfg::default()
        });

        let s = Session { account: "work".into(), ..session("claude:work:secret-1") };
        let key = s.key.clone();
        let board = Board { lanes: vec![lane("/tmp/w/repo", vec![s])], ..Default::default() };
        let archived = crate::archived::ArchivedIndex::default();

        // All three side mutation/control endpoints must be gated by `READS_TEXT` so `actions::local`
        // rejects restricted remote Macs (`From::Device`) before mutating or returning any side text,
        // and so must the files a session sent.
        // A session's terminals show what its commands print and ask, so listing and watching them
        // is reading it.
        // A listening with another Mac's ear shows that Mac its notes and what its session says
        // (farear.rs), and its tail has both: a Mac kept from reading the session has neither.
        for name in [api::SIDE_STOP, api::SIDE_UNQUEUE, api::SIDE_STEER, api::SENT_FILE, api::SESSION_TERMINALS, api::TERMINAL_WATCH, api::SESSION_LISTEN, api::LISTENING_TAIL] {
            assert!(READS_TEXT.contains(&name), "{name} must be in READS_TEXT");
            let err = boundary_may_read_in(&cfg, &board, &archived, &From::Device, &key).unwrap_err();
            assert!(err.contains("Work"), "{name}: {err}");
        }
        // Trusted local window (`From::Here`) and paired phone (`From::Phone`) are allowed.
        assert!(boundary_may_read_in(&cfg, &board, &archived, &From::Here, &key).is_ok());
        assert!(boundary_may_read_in(&cfg, &board, &archived, &From::Phone, &key).is_ok());
    }

    /// A window here says so in what it reads on another Mac, and nothing else can: not the
    /// command, by itself or by hand (`device-ask`), nor a request that isn't a window's read.
    #[test]
    fn only_a_window_says_a_read_of_another_mac_is_yours() {
        let knows = [codealong_peer::proto::MAC_READS.to_string()];
        let said = |name: &str, from: &From, params: Value| {
            let mut params = params;
            say_whose(&mut params, name, from);
            asked_by_window(name, &params, &knows)
        };
        let agent = From::Command(Some("claude:home:s1".into()));
        for name in [api::SESSION_PAGE, api::SESSION_NEWER, api::SESSION_PENDING, api::SENT_FILE, api::SIDE_ASK, api::SIDE_GET, api::SESSION_TERMINALS, api::TERMINAL_WATCH, api::TERMINAL_INPUT, api::BOT_CONVERSATION] {
            assert!(said(name, &From::Here, json!({ "key": "k" })), "{name}");
            for from in [&agent, &From::Command(None)] {
                assert!(!said(name, from, json!({ "key": "k", BY_WINDOW: true })), "{name} from {from:?}");
            }
            assert!(!asked_by_window(name, &json!({ "key": "k" }), &knows), "{name} from a Mac that doesn't say");
            assert!(!asked_by_window(name, &json!({ "key": "k", BY_WINDOW: true }), &[]), "{name} from a Mac whose command may say it");
            assert!(command_may_ask(name, &json!({ "key": "k", BY_WINDOW: true })).unwrap_err().contains("Only Codealong's windows"), "{name}");
        }
        for name in [api::SEARCH, api::ARCHIVED_SESSIONS, api::SESSION_SEND, api::SESSION_LISTEN, api::LISTENING_TAIL, HANDOFF] {
            assert!(!said(name, &From::Here, json!({})) && !asked_by_window(name, &json!({ BY_WINDOW: true }), &knows), "{name}");
        }
    }

    /// A conversation moved out of a boundary group stays in it while the copy shows the record
    /// it was made from, on the group's account; its own record, once it writes one, is its own
    /// account's.
    #[test]
    fn a_copy_is_in_the_boundary_group_of_the_record_it_shows() {
        use crate::config::{BoundaryCfg, Config};
        use crate::fixtures::{lane, session};
        use crate::model::{Board, OriginHow, Session, SessionOrigin};

        let mut cfg = Config::default();
        cfg.boundaries.push(BoundaryCfg {
            name: "Work".into(),
            accounts: vec!["work".into()],
            ..BoundaryCfg::default()
        });
        let origin = Some(SessionOrigin { key: "claude:work:secret-1".into(), how: OriginHow::Fork });
        let copy = Session { origin, continues: Some("secret-1".into()), ..session("claude:home:copy-1") };
        let key = copy.key.clone();
        let archived = crate::archived::ArchivedIndex::default();
        let read = |copy: &Session, from: &From| boundary_may_read_in(&cfg, &Board { lanes: vec![lane("/tmp/repo", vec![copy.clone()])], ..Default::default() }, &archived, from, &key);

        for from in [From::Device, From::Command(Some("claude:home:asker".into()))] {
            assert!(read(&copy, &from).unwrap_err().contains("Work"));
        }
        for from in [From::Here, From::Phone, From::Command(None)] {
            assert!(read(&copy, &from).is_ok());
        }
        let written = Session { continues: None, ..copy.clone() };
        assert!(read(&written, &From::Device).is_ok());
        // One that goes on from a session of its own account is no more in a group than it is.
        let own = Session { origin: None, ..copy };
        assert!(read(&own, &From::Device).is_ok());
    }
}
