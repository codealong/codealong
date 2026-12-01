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
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::engine::Handle;
use crate::peers::Peers;
use crate::stops::Stop;
use crate::util::{now_ms, words};
use crate::{acp, config, harness, peerfeed, send, stops, transcript};
mod aside;

/// What only happens on the device a session runs on: another device can't ask for them, so
/// they have names here but none in `api`.
pub const FORK_TERMINAL: &str = "session-fork-terminal";
pub const MOVE: &str = "session-move";
pub const HANDOFF: &str = "session-handoff";
pub const CLOSE: &str = "session-close";
pub const OPEN: &str = "open-target";
pub const PREVIEW: &str = "worktree-preview";
pub const REUSABLE: &str = "worktree-reusable";
pub const LISTEN: &str = "session-listen";
pub const HEARING: &str = "hearing";
pub const MEETING: &str = "meeting";
pub const LISTEN_NOW: &str = "listen-now";
pub const CALENDAR: &str = "calendar";
/// A session's own agent marking the turn it's taking seen (`codealong session seen me`), which
/// no other device runs.
pub const AGENT_SEEN: &str = "session-agent-seen";
/// Archiving or unarchiving one or more idle sessions from the `codealong` command
/// (`codealong session archive`), on this machine alone, with one Undo toast for the batch.
pub const AGENT_ARCHIVE: &str = "session-agent-archive";
/// Moves a session to another place (Codealong, terminal, background, app) on this machine.
pub const SWITCH_PLACE: &str = "session-place";

/// What each request carries: those another device can make, as codealong-peer has them, and
/// those that stay on their Mac, as a window writes them.
pub mod params {
    use serde::{Deserialize, Serialize};

    pub use codealong_peer::api::params::*;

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

    /// `session-place`: the place to move the session to (`start::switch_place`).
    #[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
    pub struct Place {
        pub place: crate::start::Place,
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

/// Who's asking.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum From {
    /// A window on this device: you, at this Mac.
    Here,
    /// A linked device, whose request peers.rs has let through (`api::reach`); or the engine's
    /// `--snapshot`, which like a device isn't you at a window: what it sends claims nothing of
    /// yours, since an agent on another Mac may have asked it, and nothing is left for someone
    /// here to finish.
    Device,
    /// A linked phone or tablet, which only watches (`Linked::watches`): it runs no agents, so
    /// what it sends is yours, as a window's is. Otherwise as a device: nothing is left for
    /// someone here to finish.
    Phone,
    /// The `codealong` command on this device, where an agent may have typed it: with the key
    /// of the session that ran it, when the command found one. It gets what a window has less
    /// what is its user's alone to do (each request's `command`), and what it sends says it's
    /// an agent's.
    Command(Option<String>),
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
    /// images it refers to go there first (`carry_images`).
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

/// A request any linked device can make and the command too; each line says what differs.
const ANY: Request = Request { name: "", only_here: None, command: |_| Ok(()), here: |_, _| Ok(Value::Null), there: with_key, back: |v, _| Ok(v), wait: None, prompt: None, instead: None, knows: |_| None };

const REQUESTS: &[Request] = &[
    Request { name: api::SESSION_PAGE, here: page, ..ANY },
    Request { name: api::SESSION_NEWER, here: newer, ..ANY },
    Request { name: api::SESSION_PENDING, here: pending, ..ANY },
    Request { name: api::SESSION_WAY, here: way, ..ANY },
    Request { name: api::SESSION_STREAM, here: stream, ..ANY },
    // What a session's told carries the images it refers to, as what's sent it or started does.
    Request { name: api::SESSION_ANSWER, here: answer_call, command: deny_only, prompt: Some("/message"), ..ANY },
    Request { name: api::SESSION_SEND, here: send_prompt, prompt: Some("/text"), ..ANY },
    Request { name: api::SESSION_CANCEL, here: cancel, ..ANY },
    Request { name: api::SESSION_STEER, here: steer, ..ANY },
    Request { name: api::SESSION_UNQUEUE, here: unqueue, ..ANY },
    Request { name: api::SESSION_TASK_OUTPUT, here: task_output, ..ANY },
    Request { name: api::SESSION_TASK_STOP, here: task_stop, ..ANY },
    Request { name: api::SESSION_ARCHIVE, here: archive, ..ANY },
    Request { name: api::SESSION_RENAME, here: rename, ..ANY },
    Request { name: api::MARK_SEEN, here: mark_seen, ..ANY },
    Request { name: api::MARK_UNREAD, here: mark_unread, ..ANY },
    // A session's agent says its own turn needs nothing from you, from the command on its Mac.
    Request { name: AGENT_SEEN, only_here: Some("A session marks its own turn seen, on the machine it runs on."), here: agent_seen, ..ANY },
    // Archiving idle sessions from the command, on this Mac alone, with one Undo toast for a batch.
    Request { name: AGENT_ARCHIVE, only_here: Some("Archive sessions on the machine they run on."), here: agent_archive, ..ANY },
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
    Request { name: api::PR_MERGE, here: pr_merge, ..ANY },
    // A review's snooze is kept here, as a session's is.
    Request { name: api::PR_SNOOZE, here: pr_snooze, ..ANY },
    // An image is megabytes, which a connection through a relay takes a while over.
    Request { name: api::IMAGE_KEEP, here: image_keep, wait: Some(IMAGE_WAIT), ..ANY },
    Request { name: api::IMAGE_READ, here: image_read, wait: Some(IMAGE_WAIT), ..ANY },
    // A search runs as you type, so a device slow to answer is left out rather than waited for.
    Request { name: api::SEARCH, here: search, back: found_back, wait: Some(Duration::from_secs(4)), ..ANY },
    Request { name: api::ROUTE, here: route, ..ANY },
    Request { name: api::START_OPTIONS, here: start_options, ..ANY },
    Request { name: api::START_PICK, here: start_pick, ..ANY },
    Request { name: api::START, here: start, there: start_there, back: started_back, prompt: Some("/spec/prompt"), wait: Some(codealong_peer::client::START_WAIT), ..ANY },
    // A fork answers as a start does, with the copy by the key it has on its device.
    Request { name: api::SESSION_FORK, here: fork, back: started_back, prompt: Some("/prompt"), knows: fork_with_side, ..ANY },
    Request { name: api::SESSION_EDIT, here: fork_from, back: started_back, prompt: Some("/prompt"), ..ANY },
    Request { name: api::SESSION_RESUME, here: resume, command: resume_is_its_users, prompt: Some("/prompt"), ..ANY },
    Request { name: SWITCH_PLACE, only_here: Some("Move where it runs on the machine it runs on."), here: switch_place, command: place_is_its_users, ..ANY },
    Request { name: api::SESSION_MODEL, here: switch_model, ..ANY },
    Request { name: api::SESSION_EFFORT, here: switch_effort, ..ANY },
    Request { name: api::SESSION_MODE, here: switch_mode, command: mode_is_its_users, ..ANY },
    // A fork into a terminal opens one, and closing one ends it: both need someone at that Mac.
    Request { name: FORK_TERMINAL, only_here: Some("Fork it on the machine it runs on."), here: fork_terminal, ..ANY },
    // A move opens a terminal too, and closes the session's own. Which account a conversation
    // goes on under, and whose usage it spends, is its user's to choose.
    Request { name: MOVE, only_here: Some("Move it on the machine it runs on."), here: move_session, command: move_in_windows, ..ANY },
    // Cross-provider handoff from the CLI (`codealong session handoff`): enforces boundary groups
    // and keeps another session's terminal open unless asked by a person or the session itself.
    Request { name: HANDOFF, only_here: Some("Hand off a session on the machine it runs on."), here: handoff_session, wait: Some(codealong_peer::client::START_WAIT), ..ANY },
    Request { name: CLOSE, only_here: Some("Close it on the machine it runs on."), here: close, ..ANY },
    // Done ends no more than the session, and what it leaves for someone at its Mac (a question
    // about its worktree) it says. It's you who's done with a session, not an agent. A worktree
    // its harness made can take most of a minute to remove (idle.rs `exit`), and a background
    // job's through the repo's own teardown longer (cleanup.rs). A Mac that won't do it still
    // lets it be marked seen and archived.
    // From the command, only a session's own and the ones it started (`done`, agentdone.rs).
    Request { name: api::SESSION_DONE, here: done, wait: Some(Duration::from_secs(300)), instead: Some(done_anyway), ..ANY },
    // A side conversation's copy runs on the session's Mac, and its answer goes to the windows
    // there and to the devices that asked about it (`Msg::Side`). The copy may do what its session
    // may without asking, which isn't the command's to borrow. A question carries its images as a
    // prompt does.
    Request { name: api::SIDE_ASK, here: side_ask, command: side_in_windows, back: side_back, prompt: Some("/text"), knows: side_from, ..ANY },
    Request { name: api::SIDE_CLOSE, here: side_close, command: side_in_windows, ..ANY },
    Request { name: api::SIDE_GET, here: side_get, back: side_back, ..ANY },
    Request { name: api::SIDE_PAST, here: side_past, back: kept_back, ..ANY },
    Request { name: api::SIDE_FORGET, here: side_forget, command: side_in_windows, ..ANY },
    // The skills its box lists are read where the session's folder and account are.
    Request { name: api::SESSION_SKILLS, here: session_skills, ..ANY },
    // What a click opens is on the screen of the device it's on.
    Request { name: OPEN, only_here: Some("That's on another device: it opens there, and its sessions show in their panel here."), here: open, ..ANY },
    // A worktree's preview and reuse mark are kept on its Mac, with its other settings.
    Request { name: PREVIEW, only_here: Some("That worktree is on another device; set its preview there."), here: set_preview, ..ANY },
    Request { name: REUSABLE, only_here: Some("That worktree is on another device; mark it there."), here: set_reusable, ..ANY },
    // A command you ran for a session (led by `!`, or Run on a block in its conversation) runs in a
    // tab of yours on its Mac, as you, and the session is told what it printed. Not the command's:
    // its agent asks with `codealong terminal run`, which you allow. Nor another Mac's, where an
    // agent may have asked (`elsewhere`, `run_command`); a phone's is yours, as a window's is.
    Request { name: api::SESSION_RUN, here: run_command, command: run_is_yours, ..ANY },
    // Which blocks with no language get Run, on a device that shows this one's sessions.
    Request { name: api::SHELL_COMMANDS, here: |_, _| to_value(crate::runcode::commands()), ..ANY },
    // A session listens through the microphone and the audio of the Mac it runs on, which are
    // its user's to turn on, at that Mac: the command may end a listening, and start one only on
    // a recording.
    Request { name: LISTEN, only_here: Some("A session listens on the Mac it runs on; have it listen there."), here: listen, command: listening_is_yours, ..ANY },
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
    Request { name: api::WORKTREE_REMOVE, here: remove_worktree, wait: Some(Duration::from_secs(300)), ..ANY },
];

fn find(name: &str) -> Option<&'static Request> {
    REQUESTS.iter().find(|r| r.name == name)
}

/// The command may turn down what a session waits on, never let it through: an agent may have
/// typed it, and allowing a call or answering a question is the session's user's to do. It's
/// the rule a message from the command goes by too, which isn't sent to a session waiting on
/// its user (send.rs). Nor does it say what to do instead: the session takes that as its user's
/// words.
fn deny_only(params: &Value) -> Result<(), String> {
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
/// message from an agent doesn't start a session again (send.rs `NOT_STARTED_AGAIN`), here or on
/// another device.
fn resume_is_its_users(_: &Value) -> Result<(), String> {
    Err(format!("That session {}", send::NOT_STARTED_AGAIN))
}

fn place_is_its_users(_: &Value) -> Result<(), String> {
    Err("Where a session runs is its user's to switch, in Codealong's windows.".into())
}

/// The command never switches a session's mode: an agent may have typed it, and how much a
/// session does without asking is its user's to say, as allowing a call is (`deny_only`).
fn mode_is_its_users(_: &Value) -> Result<(), String> {
    Err("A session's mode is its user's to switch, in Codealong or where the session runs.".into())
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

fn in_windows(_: &Value) -> Result<(), String> {
    Err("Your calendar is asked for, and a meeting taken or passed on, in Codealong's windows: taking one turns on this Mac's microphone and hears what it plays, which are its user's to start.".into())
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
    if on.split().0.is_none() {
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
    elsewhere(req, from)?;
    if let Some((_, why)) = (req.knows)(&params).filter(|(word, _)| peers.knows(device, word) == Some(false)) {
        return Err(format!("Update Codealong on {} {why}", peers.name(device)));
    }
    let mut params = (req.there)(params, own)?;
    carry_images(peers, req, device, &mut params)?;
    (req.back)(ask(peers, req, device, params)?, device)
}

/// Has the images a prompt for another device refers to kept there before it goes
/// (`api::IMAGE_KEEP`), as a phone has its own: a prompt names an image as this device keeps it,
/// `images/<hash>.<ext>`, and the session there reads it from that device's folder. An image is
/// named by its bytes, so it's kept there under the same name and the prompt goes as it is; one
/// kept there under another name is named so in the prompt. A prompt with another file kept here
/// isn't sent, since nothing takes one there (`attachments::going_with`).
fn carry_images(peers: &Peers, req: &Request, device: &str, params: &mut Value) -> Result<(), String> {
    use crate::attachments;
    let Some(text) = req.prompt.and_then(|at| params.pointer_mut(at)) else { return Ok(()) };
    let keep = find(api::IMAGE_KEEP).ok_or("Codealong doesn't know how to keep images.")?;
    carry_images_in(text, (&attachments::images_dir(), &attachments::files_dir()), &peers.name(device), |asked| ask(peers, keep, device, asked))
}

/// `carry_images` for a prompt (`text`), with the folders attachments are kept in here, the
/// device's name, and how it's asked to keep an image.
fn carry_images_in(text: &mut Value, (images, files): (&std::path::Path, &std::path::Path), mac: &str, mut keep: impl FnMut(Value) -> Result<Value, String>) -> Result<(), String> {
    let Some(prompt) = text.as_str() else { return Ok(()) };
    let going = crate::attachments::going_with_in(prompt, images, files).map_err(|name| format!("“{name}” is a file kept on this machine, and only images go to {mac} with what you send. Attach it there, or paste what's in it."))?;
    if going.is_empty() {
        return Ok(());
    }
    let mut prompt = prompt.to_string();
    for (reference, file) in going {
        let bytes = kept_image(&file, api::IMAGE_MAX_BYTES)?;
        let name = file.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let asked = to_value(params::ImageKeep { name, data: data_encoding::BASE64.encode(&bytes) })?;
        let kept: api::Kept = typed(keep(asked).map_err(|why| if why.contains(UNKNOWN) { format!("Codealong on {mac} takes images only once it's updated, so nothing was sent.") } else { why })?)?;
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
    // The other Mac runs a command only for you at its windows or your phone (`run_command`).
    if req.name == api::SESSION_RUN {
        return Err("Run it on the machine the session runs on.".into());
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
    if name == api::SESSION_FORK || name == api::SESSION_EDIT {
        return Err("Use `codealong session fork` so the session's automation setting is checked before forwarding.".into());
    }
    // Asked by hand, a start would go as it was written, with this device's todos in it, and
    // its prompt with none of the checks `codealong start` makes first.
    if name == api::START {
        return Err("Use `codealong start --device`, which has the device pick where it starts and on what, as `codealong start` there would.".into());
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
    boundary_may(engine, from, name, key)?;
    (req.here)(engine, &Call { key, params: &params, from })
}

/// The requests that hand over what a session said: its conversation, what it waits on, what it
/// printed, a side conversation about it.
pub(crate) const READS_TEXT: [&str; 9] = [api::SESSION_PAGE, api::SESSION_NEWER, api::SESSION_PENDING, api::SESSION_STREAM, api::SESSION_TASK_OUTPUT, api::SIDE_ASK, api::SIDE_GET, api::SIDE_PAST, HANDOFF];

/// Turns down, from a session outside a boundary group (boundary.rs), a request that would hand
/// it what one of the group's sessions said: asked by the `codealong` command, which says which
/// session ran it, or by another of your Macs, where an agent may have asked and this Mac's
/// boundaries mean nothing. The windows here and your phone are the person's own. (Moving a
/// conversation to another account is the windows' alone, `move_in_windows`.)
fn boundary_may(engine: &Handle, from: &From, name: &str, key: &str) -> Result<(), String> {
    let caller = match from {
        From::Command(Some(caller)) => Some(caller.as_str()),
        From::Device => None,
        _ => return Ok(()),
    };
    if !READS_TEXT.contains(&name) {
        return Ok(());
    }
    let Ok(cfg) = crate::config::current() else { return Ok(()) };
    let account_of = |k: &str| engine.read(|b| b.session(k).map(|(_, s)| (s.account.clone(), s.title.clone())));
    let Some((account, title)) = account_of(key) else { return Ok(()) };
    let Some(group) = crate::boundary::group_of(&cfg, &account) else { return Ok(()) };
    // Another Mac reads as a session outside every boundary; a session the board doesn't list
    // yet goes by the account its key names.
    let reader = match caller {
        None => Some(crate::boundary::Reader { account: String::new(), qualifies: false }),
        Some(caller) => account_of(caller).map(|(a, _)| a).or_else(|| crate::boundary::account_of_key(caller).map(String::from)).map(|a| {
            let qualifies = cfg.accounts.iter().find(|x| x.name == a).is_some_and(|x| crate::signin::current(x, now_ms(), crate::signin::Ask::IfStale).qualifies());
            crate::boundary::Reader { account: a, qualifies }
        }),
    };
    if crate::boundary::may_read(&cfg, reader.as_ref(), &account) {
        return Ok(());
    }
    Err(format!("“{title}” is in the boundary group {}. {}", group.name.trim(), crate::boundary::REFUSED))
}

/// Turns down what an orchestrator's session may not ask for (schedules/orchestrate.rs
/// `refused`), as the `codealong` command it runs asks it: told apart by the session the command
/// found, which the board marks as its orchestrator's (`Session::orchestrator`).
fn orchestrator_may(engine: &Handle, from: &From, name: &str) -> Result<(), String> {
    let From::Command(Some(caller)) = from else { return Ok(()) };
    match engine.read(|b| crate::schedules::orchestrate::refused_to(b, caller, name)) {
        Some(why) => Err(why),
        None => Ok(()),
    }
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
    let kind = if api::reach(req.name) == Some(Reach::Read) { Duration::from_secs(15) } else { Duration::from_secs(40) };
    peers.ask(device, req.name, params, req.wait.unwrap_or(kind))
}

/// A request's answer as the type it is, for a window's command.
pub fn typed<T: DeserializeOwned>(v: Value) -> Result<T, String> {
    serde_json::from_value(v).map_err(|e| e.to_string())
}

/// How a device says it doesn't know a request (`answer`), as every Mac since 2026-09-29 says it.
pub const UNKNOWN: &str = "doesn't know how to";

/// Answers a linked device's request (peers.rs has checked it may make it) as a window's would be.
/// `watching`: the device only watches (a phone), so what it sends is yours.
pub fn answer(engine: &Handle, name: &str, params: Value, watching: bool) -> Result<Value, String> {
    let req = find(name).filter(|r| r.only_here.is_none()).ok_or_else(|| format!("Codealong on this device {UNKNOWN} {name} yet; update it here."))?;
    let key = params.get("key").and_then(Value::as_str).unwrap_or_default().to_string();
    let from = if watching { From::Phone } else { From::Device };
    (req.here)(engine, &Call { key: &key, params: &params, from: &from })
}

fn cfg() -> Result<std::sync::Arc<config::Config>, String> {
    config::current().map_err(words)
}

fn to_value<T: serde::Serialize>(v: T) -> Result<Value, String> {
    serde_json::to_value(v).map_err(|e| e.to_string())
}


/// A page of the conversation, from its own record (transcript.rs): the newest without
/// `before`, else what came before it.
fn page(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Page = c.read()?;
    to_value(transcript::page_with(&engine.board(), &engine.archived(), &*cfg()?, c.session()?, p.before, 60).map_err(words)?)
}

/// What it said and did after `after`, as it goes on.
fn newer(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Newer = c.read()?;
    to_value(transcript::newer_with(&engine.board(), &engine.archived(), &*cfg()?, c.session()?, p.after).map_err(words)?)
}

/// What it waits on you to allow, when Codealong can answer for it (`Adapter::pending`).
fn pending(engine: &Handle, c: &Call) -> Result<Value, String> {
    to_value(pending_of(engine, c.session()?)?)
}

/// What the session `key` waits on you for: a terminal run, a move confirmation, or its harness.
fn pending_of(engine: &Handle, key: &str) -> Result<Option<api::Pending>, String> {
    if let Some(asked) = crate::terminal::of_session(key) {
        let terminal = engine.read(|b| crate::launch::terminal_name(&b.apps.terminal_id));
        return Ok(Some(crate::terminal::pending(&asked, &terminal)));
    }
    if let Some(asked) = crate::agentmove::pending_for(key) { return Ok(Some(asked)); }
    if acp::hosts(key) {
        return aside::hosted_pending(engine, key);
    }
    let (cfg, board) = (cfg()?, engine.board());
    let (s, account) = harness::find(&board, &cfg, key).map_err(words)?;
    Ok(harness::adapter(s.harness).pending(&harness::Ctx { account: &account }, s))
}

/// How a message sent to it would reach it (send.rs `way_in`).
fn way(engine: &Handle, c: &Call) -> Result<Value, String> {
    let key = c.session()?;
    if acp::hosts(key) {
        return Ok(Value::Null);
    }
    to_value(send::way_in(&engine.board(), &*cfg()?, key).map_err(words)?)
}

/// The reply a session is writing that its record doesn't have yet: one Codealong runs, or one
/// whose harness hands it over as it's written (`Adapter::writing`). For a panel that opens
/// mid-turn, and again as the record grows.
fn stream(engine: &Handle, c: &Call) -> Result<Value, String> {
    let key = c.session()?;
    if let Some(s) = acp::stream(key) {
        return to_value(Some(s));
    }
    // Off the board's lock: a harness may look at the session's record.
    let Some(s) = engine.read(|b| b.session(key).map(|(_, s)| s.clone())) else { return Ok(Value::Null) };
    let text = harness::adapter(s.harness).writing(&s);
    to_value(text.map(|text| api::Stream { key: key.to_string(), text, tool: None }))
}

/// How long a deny that couldn't carry your words waits for the session to stop waiting on you
/// before they're sent.
const ANSWERED_WAIT: Duration = Duration::from_secs(10);

/// Allows or denies the tool call `id` it waits on, if it's still the one waiting; or, with
/// `answers`, answers the questions it asks (`Pending::questions`). A deny with a `message`
/// tells it what to do instead: in the same answer where its harness takes words with one
/// (`Adapter::deny_saying`), else sent as a prompt once it no longer waits.
fn answer_call(engine: &Handle, c: &Call) -> Result<Value, String> {
    let said = answer_here(engine, c)?;
    let p: params::Answer = c.read()?;
    // A call you allowed or denied here is counted with your part in the work (turns.rs); an
    // answer to its question is in its record.
    if let (Some(answer), true, true) = (p.answer, matches!(c.from, From::Here | From::Phone), p.answers.as_ref().is_none_or(|a| a.is_null())) {
        let word = match answer {
            api::Answer::Allow => "allow",
            api::Answer::Always => "always",
            api::Answer::Deny => "deny",
        };
        crate::turns::note_answer(c.session()?, word, "");
    }
    // Answering what it waited on (a question, a permission, or words in place of the call)
    // answers what was suggested and tagged on it, as a message does (`send_prompt`).
    forget_suggested(engine, c.from, c.session()?);
    Ok(said)
}

/// Runs a command you ran for the session (led by `!` in its box, or Run on a shell block in its
/// conversation) in a new tab of your terminal, as you, and has the session told what it printed
/// once it ends (terminal.rs `report_ended`): an agent that writes a command for you to run wants
/// what it prints, whatever its harness.
fn run_command(engine: &Handle, c: &Call) -> Result<Value, String> {
    let key = c.session()?;
    if !matches!(c.from, From::Here | From::Phone) {
        return Err("A command runs for a session only when you ask on the machine it runs on or from your phone.".into());
    }
    let p: params::RunCommand = c.read()?;
    let command = command_to_run(&p)?;
    let (apps, lanes, found) = engine.read(|b| (b.apps.clone(), b.lanes.clone(), b.session(key).map(|(l, s)| (s.title.clone(), crate::board::session_folder(&l.path, &s.cwd)))));
    let (title, folder) = found.ok_or("Codealong doesn't list that session.")?;
    // A phone doesn't know the session's folder as this Mac has it, so it leaves it to this Mac.
    let cwd = if p.folder.is_empty() { folder } else { p.folder };
    let (id, at) = crate::terminal::new_id();
    let asked = crate::terminal::Asked { id, ask: crate::terminal::Ask { session: key.to_string(), command, cwd: cwd.into(), ..Default::default() }, at };
    let run = crate::terminal::start_with(&asked, &apps, &lanes, &title, true, p.fresh).map_err(words)?;
    // The session waits on it meanwhile, unless what it prints can't be sent to it.
    let told = cfg().is_ok_and(|cfg| crate::send::takes_unattended(&engine.board(), &cfg, key));
    crate::terminal::report(&run, told);
    engine.hosted_changed();
    Ok(json!(format!("Running it in {}. What it prints goes to the session when it ends.", run.place())))
}

/// What `run_command` runs: a block without its comments (runcode.rs), its `!` the shell's; a
/// command led by `!` as typed, as the box's bash mode runs one.
fn command_to_run(p: &params::RunCommand) -> Result<String, String> {
    if p.block {
        return crate::runcode::command(&p.text).map_err(words);
    }
    let command = crate::send::shell_command_body(&p.text).to_string();
    match crate::terminal::refused(&command) {
        Some(why) => Err(why.into()),
        None => Ok(command),
    }
}

/// Answers a command the session's agent asks to run in your terminal (terminal.rs): Deny refuses
/// it, with your words when you wrote some, and Allow opens its tab. Only you allow it, from a
/// window here or your phone: the command may only deny (`deny_only`), and another Mac's request
/// may come from an agent there. It's asked every time, so there's no Always.
fn answer_run(engine: &Handle, c: &Call, key: &str, id: &str, answer: api::Answer, saying: Option<&str>) -> Result<Value, String> {
    let gone = || "It isn't waiting on that any more: its agent stopped asking.".to_string();
    match answer {
        api::Answer::Deny => crate::terminal::deny(key, id, saying).map(Value::String).ok_or_else(gone),
        api::Answer::Always => Err("A command for your terminal is asked about every time: allow it once, or deny it.".into()),
        api::Answer::Allow if !matches!(c.from, From::Here | From::Phone) => Err("A command runs in your terminal only when you allow it on its machine or from your phone.".into()),
        api::Answer::Allow => {
            let open = |a: &crate::terminal::Asked| {
                let (apps, lanes, title) = engine.read(|b| (b.apps.clone(), b.lanes.clone(), b.session(&a.ask.session).map(|(_, s)| s.title.clone()).unwrap_or_default()));
                crate::terminal::start(a, &apps, &lanes, &title, false)
            };
            let said = crate::terminal::allow(key, id, open).ok_or_else(gone)?.map_err(words)?;
            Ok(Value::String(said))
        }
    }
}

/// The answer itself, as `answer_call` says.
fn answer_here(engine: &Handle, c: &Call) -> Result<Value, String> {
    let key = c.session()?;
    let p: params::Answer = c.read()?;
    let (answer, id) = (p.answer.ok_or("The request has no answer.")?, p.id);
    let answers = p.answers.filter(|a| !a.is_null());
    let saying = p.message.as_deref().map(str::trim).filter(|m| !m.is_empty() && answer == api::Answer::Deny && answers.is_none());
    if crate::terminal::is_id(&id) { return answer_run(engine, c, key, &id, answer, saying); }
    if crate::agentmove::is_id(&id) { return crate::agentmove::answer(engine, c, key, &id, answer, saying); }
    if acp::hosts(key) {
        // What it asks of you there is a form (acp/forms.rs), answered with what you picked and
        // wrote, or questions its agent asked without waiting on them (actions/aside.rs).
        if let Some(said) = aside::answer(engine, c, key, &id, answer, answers.as_ref(), saying)? { return Ok(said) }
        if let Some(a) = &answers {
            return acp::answer_form(key, &id, a).map(Value::String).map_err(words);
        }
        // Questions declined with words: the words answer them, as a hook's deny carries them in
        // a terminal (`Adapter::deny_saying`), where its form takes them.
        if let Some(m) = saying {
            if let Some(said) = acp::answer_saying(key, &id, m).map_err(words)? {
                note_talking(engine, c, key);
                return Ok(Value::String(said));
            }
        }
        // A session Codealong runs takes a message while it waits, after its current turn.
        let said = noting_deny(engine, c, key, answer == api::Answer::Deny, || acp::answer(key, &id, answer)).map_err(words)?;
        return match saying {
            Some(m) => sent_after(engine, c, key, m, &said),
            None => Ok(Value::String(said)),
        };
    }
    let (cfg, board) = (cfg()?, engine.board());
    let (s, account) = harness::find(&board, &cfg, key).map_err(words)?;
    let ctx = harness::Ctx { account: &account };
    let adapter = harness::adapter(s.harness);
    let stops_it = answer == api::Answer::Deny && adapter.deny_stops(&id);
    if let Some(m) = saying {
        if let Some(said) = adapter.deny_saying(&ctx, s, &id, m).map_err(words)? {
            note_talking(engine, c, key);
            return Ok(Value::String(said));
        }
        let said = noting_deny(engine, c, key, stops_it, || adapter.answer(&ctx, s, &id, answer)).map_err(words)?;
        return sent_after(engine, c, key, m, &said);
    }
    match answers {
        Some(a) => adapter.answer_questions(&ctx, s, &id, &a),
        None => noting_deny(engine, c, key, stops_it, || adapter.answer(&ctx, s, &id, answer)),
    }
    .map(Value::String)
    .map_err(words)
}

/// Answers the call of the session `key` as `act` does, and logs it in stops.log as it's made
/// when it's a deny that ends the turn (`stops_it`, `Adapter::deny_stops`), as a prompt's No does.
/// What's sent after it (`sent_after`) isn't part of it. A deny whose words a hook carries
/// (`Adapter::deny_saying`) lets the turn go on, so it isn't logged.
fn noting_deny<E: std::fmt::Display>(engine: &Handle, c: &Call, key: &str, stops_it: bool, act: impl FnOnce() -> Result<String, E>) -> Result<String, E> {
    if !stops_it {
        return act();
    }
    let board = engine.board();
    let title = board.session(key).map(|(_, s)| s.title.clone()).unwrap_or_default();
    stops::noted(Stop::Deny, key, &title, &stops::who(&board, c.from), act)
}

/// Sends `text` to the session `key` after a deny that couldn't carry it (`said` says how that
/// went), once the session no longer waits on you: typed into a prompt that's still up, a
/// Return would answer it (send.rs never types into one).
pub(crate) fn sent_after(engine: &Handle, c: &Call, key: &str, text: &str, said: &str) -> Result<Value, String> {
    sent_after_with(engine, c, key, text, said, cfg, |k, t, s| send::send_here(engine, k, t, s, false).map(|sent| sent.message))
}

pub(crate) fn sent_after_with(
    engine: &Handle,
    c: &Call,
    key: &str,
    text: &str,
    said: &str,
    load_cfg: impl Fn() -> Result<std::sync::Arc<config::Config>, String>,
    deliver: impl FnOnce(&str, &str, send::Sender) -> anyhow::Result<String>,
) -> Result<Value, String> {
    let until = std::time::Instant::now() + ANSWERED_WAIT;
    while !acp::hosts(key) {
        let cfg = load_cfg()?;
        let board = engine.board();
        let (s, _) = harness::find(&board, &cfg, key).map_err(words)?;
        if !send::waits_on_you(s) {
            break;
        }
        if std::time::Instant::now() > until {
            return Err(format!("{said} It still says it's waiting on you, so what you wrote wasn't sent."));
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    let msg = deliver(key, text, sender_of(c.from)).map_err(|e| format!("{said} What you wrote wasn't sent: {}", words(e)))?;
    note_talking(engine, c, key);
    Ok(Value::String(format!("Denied it, then sent what you wrote. {msg}")))
}

/// Notes who sent the session `key` a message, or asked about it on the side, for a helper's
/// turns to be yours while you're talking to it (`Helper::yours`): what you sent from a window or
/// your phone makes it yours, and an agent's message gives it back to its agent. Another
/// device's claims nothing of yours, as an agent there may have sent it, and changes nothing.
fn note_talking(engine: &Handle, c: &Call, key: &str) {
    if let Some(yours) = talks(c.from) {
        engine.talking(key, yours);
    }
}

/// Whether a message from `from` makes a helper yours (true), gives it back to its agent
/// (false), or changes nothing (`note_talking`).
fn talks(from: &From) -> Option<bool> {
    match from {
        From::Here | From::Phone => Some(true),
        From::Command(_) => Some(false),
        From::Device => None,
    }
}

/// Who a message is from, as send.rs tells the session.
fn sender_of(from: &From) -> send::Sender {
    match from {
        // What you type on your phone is yours too: a phone runs no agents that could have typed it.
        From::Here | From::Phone => send::Sender::You,
        From::Device => send::Sender::Elsewhere,
        From::Command(session) => send::Sender::Agent(session.clone()),
    }
}

/// Who a message is from (`sender_of`), unless the command that sent it was run by a copy
/// answering in the session's own side conversation: it found no session running it (a copy is
/// none of the board's) and handed on that copy's secret (`params::Send::side`, side.rs
/// `sent_by_copy`). Then it's the side conversation's, told there to send it. A window is you
/// whatever it says, and a session the command found is that session's agent.
fn sender_for(from: &From, by_its_copy: impl FnOnce() -> Option<String>) -> send::Sender {
    match from {
        From::Command(None) => match by_its_copy() {
            Some(id) => send::Sender::Side(Some(id)),
            None => sender_of(from),
        },
        _ => sender_of(from),
    }
}

/// Sends it a prompt where it runs (send.rs), into its running turn at once with `now`: yours
/// from a window, an agent's from the command, which is held until the session no longer waits
/// on its user to answer a prompt (outbox.rs). From another device, one that would only open
/// with the prompt ready to send is refused: that needs someone here.
fn send_prompt(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Send = c.read()?;
    let key = c.session()?;
    unarchive_to_send(engine, c, key);
    let sender = match sender_for(c.from, || crate::side::sent_by_copy(key, &p.side)) {
        send::Sender::Agent(from) if p.fyi => send::Sender::AgentFyi(from),
        other => other,
    };
    let from_agent = sender.agent_key().map(str::to_string);
    // One of the replies suggested for it, sent as it was written.
    let suggested = matches!(c.from, From::Here | From::Phone) && engine.read(|b| b.session(key).and_then(|(_, s)| s.suggestions.as_ref()).is_some_and(|sg| sg.replies.iter().any(|r| r.trim() == p.text.trim())));
    let mut sent = crate::outbox::send_or_hold(engine, key, &p.text, sender, p.now).map_err(words)?;
    if let Some(from_key) = from_agent.as_deref() {
        if let Some(warning) = crate::chatter::record_and_warn(&engine.board(), from_key, key) {
            sent.message = format!("{}\n\nWarning: {warning}", sent.message);
        }
    }
    note_talking(engine, c, key);
    if matches!(c.from, From::Device | From::Phone) && sent.opened {
        return Err(format!("It needs someone at this device: {}", sent.message));
    }
    // What its user sent answers what was suggested and tagged, in every window at once, rather
    // than once its record shows the prompt. Not what an agent sent, nor what's only on the
    // clipboard for its app to take.
    if !sent.opened {
        forget_suggested(engine, c.from, key);
        if suggested {
            crate::turns::note_answer(key, "suggested", &p.text);
        }
    }
    to_value(sent)
}

/// Takes a session out of the archive as it's sent something, before it's sent: you took it up
/// again, and a harness may not go on with one it archived (Codex resumes no archived thread).
/// Not for an agent's message here, which never resumes a session you archived (send.rs
/// `wakes`), and has one that takes it in active again, which ends an archive in Codealong by
/// itself. A send goes on when this fails, saying nothing of it: the message is what was asked
/// for, and the session still shows archived.
fn unarchive_to_send(engine: &Handle, c: &Call, key: &str) {
    let archived = engine.find_session(key).is_some_and(|(_, s)| s.archived);
    if !unarchives(c.from, archived) {
        return;
    }
    match engine.archive(key, false) {
        Ok(_) => crate::dismissed::undone(key),
        Err(e) => eprintln!("Couldn't take {key} out of the archive to send it a message: {e:#}"),
    }
}

/// Whether a message from `from` takes a session out of the archive (`unarchive_to_send`).
fn unarchives(from: &From, archived: bool) -> bool {
    archived && !matches!(from, From::Command(_))
}

/// Takes away the replies suggested for a session and any tag on it, when it has either, as its
/// user sent it a prompt or answered a question or permission. Not for the command, where an
/// agent may have asked.
fn forget_suggested(engine: &Handle, from: &From, key: &str) {
    if matches!(from, From::Command(_)) {
        return;
    }
    let moved = crate::board::MovedOn::Prompt { at: crate::util::now_ms() };
    let mut changed = false;
    if let Some(at) = crate::suggestions::current().sessions.get(key).map(|g| g.at) {
        match crate::suggestions::forget(&[(key.to_string(), at, moved)]) {
            Ok(true) => changed = true,
            Ok(false) => {}
            Err(e) => eprintln!("Couldn't forget the replies suggested for {key}: {e:#}"),
        }
    }
    if let Some(at) = crate::tags::current().sessions.get(key).map(|t| t.at) {
        match crate::tags::forget(&[(key.to_string(), at, moved)]) {
            Ok(true) => changed = true,
            Ok(false) => {}
            Err(e) => eprintln!("Couldn't forget the tag on {key}: {e:#}"),
        }
    }
    if changed {
        engine.suggested(false);
    }
}

/// Suggests replies for it, or picks choices of the questions it asks, in place of any it had,
/// or with neither takes them away (suggestions.rs). They're the session's until something is
/// sent to it or a turn of its starts. Says what was done, in a sentence.
fn suggest(engine: &Handle, c: &Call) -> Result<Value, String> {
    let key = c.session()?;
    let p: params::Suggest = c.read()?;
    let Some(session) = engine.read(|b| b.session(key).map(|(_, s)| s.clone())) else {
        return Err("Codealong doesn't list that session.".into());
    };
    let replies = crate::suggestions::tidy(p.replies).map_err(words)?;
    let note = crate::suggestions::tidy_note(p.note).map_err(words)?;
    let n = replies.len();
    // Picks go by the questions it asks now. Replies to questions would only decline them, so a
    // session asking some gets picks instead.
    let picking = p.picks.iter().any(|p| !p.trim().is_empty());
    let pending = if picking || (n > 0 && send::waits_on_you(&session)) { pending_of(engine, key)? } else { None };
    // Answered where it runs, it may have gone on to other questions in the same turn since they
    // were read, which picks for those would answer.
    if let (true, Some(read), Some(now)) = (picking, p.pending.as_deref(), pending.as_ref()) {
        if now.id != read {
            return Err("It asks other questions now than the ones you read. Read them again (`codealong session pending`).".into());
        }
    }
    let asked = pending.map(|p| p.questions).unwrap_or_default();
    if n > 0 && !asked.is_empty() {
        return Err("It asks you questions, which a reply would decline: pick among its choices instead (`--pick`; `codealong session pending` lists them).".into());
    }
    let crate::suggestions::Picked { picks, why } = if picking { crate::suggestions::picked(&asked, &p.picks, &p.why).map_err(words)? } else { crate::suggestions::Picked { picks: BTreeMap::new(), why: BTreeMap::new() } };
    // What was read is where they answer from; without it (an older Mac's agent), where it stands.
    let read = p.prompt_at.unwrap_or(session.last_prompt_at);
    let suggesting = n > 0 || !picks.is_empty();
    if suggesting {
        if let Some(why) = crate::board::suggestion_refused(&session, read) {
            return Err(why);
        }
    }
    let filled = |v: Option<String>| v.map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
    let questions = picks.len();
    let suggested = suggesting.then(|| crate::model::Suggestions { replies, picks, why, note, by: filled(p.by), by_title: filled(p.by_title), at: crate::util::now_ms(), prompt_at: Some(read) });
    let changed = crate::suggestions::set(key, suggested).map_err(words)?;
    // Waited for whoever asked, so that what they read next (an agent's `codealong sessions`)
    // has them.
    let at = if changed { engine.suggested(true) } else { None };
    if *c.from == From::Here {
        return Ok(json!(at));
    }
    Ok(json!(match (n, questions) {
        (0, 1) => "Picked a choice for its question. It shows picked in the session's question in Codealong, to answer with a click, until it's answered or a turn of its starts.".to_string(),
        (0, q) if q > 1 => format!("Picked choices for its {q} questions. They show picked in the session's questions in Codealong, to answer with a click, until they're answered or a turn of its starts."),
        (0, _) if changed => "Took its suggested replies away.".to_string(),
        (0, _) => "It had no suggested replies.".to_string(),
        (1, _) => "Suggested a reply. It shows above the session's box in Codealong until something is sent to the session or a turn of its starts.".to_string(),
        (n, _) => format!("Suggested {n} replies. They show above the session's box in Codealong until something is sent to the session or a turn of its starts."),
    }))
}

/// Tags a session with an agent's read of where it stands, in place of any tag it had, or with
/// nothing said takes the tag away (tags.rs). It's the session's until something is sent to it
/// or a turn of its starts. Says what was done, in a sentence.
fn tag(engine: &Handle, c: &Call) -> Result<Value, String> {
    let key = c.session()?;
    let mut p: params::Tag = c.read()?;
    let Some(session) = engine.read(|b| b.session(key).map(|(_, s)| s.clone())) else {
        return Err("Codealong doesn't list that session.".into());
    };
    let now = crate::util::now_ms();
    // The words again, from when its last reply was written, which only this Mac knows: what
    // the command counted them from may have moved since.
    if let Some(said) = p.waits_words.as_deref() {
        p.waits_until = Some(crate::tags::waits_until(said, crate::insights::replied_at(&session), now, &crate::schedules::rule::Local).map_err(words)?);
    }
    let insight = crate::tags::read(&p, now).map_err(words)?;
    // What was read is where the tag speaks from; without it (an older Mac's agent), where it stands.
    let read = p.prompt_at.unwrap_or(session.last_prompt_at);
    if insight.is_some() {
        if let Some(why) = crate::board::read_refused(&session, read, "tag") {
            return Err(why);
        }
    }
    let tagging = insight.is_some();
    let tag = insight.map(|insight| crate::tags::Tag { insight, at: crate::util::now_ms(), prompt_at: read });
    let changed = crate::tags::set(key, tag).map_err(words)?;
    // Waited for whoever asked, so that what they read next (an agent's `codealong sessions`)
    // has it.
    let at = if changed { engine.suggested(true) } else { None };
    if *c.from == From::Here {
        return Ok(json!(at));
    }
    Ok(json!(match (tagging, changed) {
        (true, _) => "Tagged. It shows on the session in Codealong, over Jev's read of it, until something is sent to the session or a turn of its starts.".to_string(),
        (false, true) => "Took its tag away.".to_string(),
        (false, false) => "It had no tag.".to_string(),
    }))
}

/// Goes on with a session that isn't running where it says (`start::resume`), answering how it
/// went as a send does, out of the archive as a send takes it. Where its harness copied it (a
/// background job's), the copy takes its place, as a move's does.
fn resume(engine: &Handle, c: &Call) -> Result<Value, String> {
    let key = c.session()?;
    let p: params::Resume = c.read()?;
    unarchive_to_send(engine, c, key);
    let board = engine.board();
    let resumed = crate::start::resume(&board, &*cfg()?, key, &p.resume, &p.prompt, &sender_of(c.from)).map_err(words)?;
    if !p.prompt.trim().is_empty() {
        note_talking(engine, c, resumed.key.as_deref().unwrap_or(key));
    }
    if let Some(copy) = resumed.key.as_deref().filter(|k| *k != key) {
        hand_over(engine, key, copy);
    }
    if matches!(c.from, From::Device | From::Phone) && resumed.sent.opened {
        return Err(format!("It needs someone at this device: {}", resumed.sent.message));
    }
    to_value(resumed.sent)
}

/// Moves a session to another place (`start::switch_place`), releasing Codealong or closing its
/// terminal first, and handing over to the copy when a background resume makes one.
fn switch_place(engine: &Handle, c: &Call) -> Result<Value, String> {
    let key = c.session()?;
    let p: params::Place = c.read()?;
    unarchive_to_send(engine, c, key);
    let board = engine.board();
    let resumed = crate::start::switch_place(&board, &*cfg()?, key, p.place, &sender_of(c.from)).map_err(words)?;
    engine.hosted_changed();
    if let Some(copy) = resumed.key.as_deref().filter(|k| *k != key) {
        hand_over(engine, key, copy);
    }
    to_value(resumed.sent)
}

/// Switches a running session's model, for it alone (`send::switch_model`). Says what happened.
fn switch_model(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Model = c.read()?;
    to_value(send::switch_model(&engine.board(), &*cfg()?, c.session()?, &p.model).map_err(words)?)
}

/// Switches a running session's effort level, for it alone (`send::switch_effort`). Says what
/// happened.
fn switch_effort(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Effort = c.read()?;
    to_value(send::switch_effort(&engine.board(), &*cfg()?, c.session()?, &p.effort).map_err(words)?)
}

/// Switches a session to another of the modes it offers, for it alone (`send::switch_mode`): one
/// Codealong runs through its agent, one in a terminal by Shift+Tab pressed there. Says what
/// happened, and the mode it's in now.
fn switch_mode(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Mode = c.read()?;
    let switched = send::switch_mode(&engine.board(), &*cfg()?, c.session()?, &p.mode).map_err(words)?;
    // The mode a press in a terminal is expected to have led to shows from the next board.
    engine.hosted_changed();
    to_value(switched)
}

/// Stops the turn it's taking: one Codealong runs, through its agent; any other, through its
/// harness (`Adapter::interrupt`). Says what happened, and logs it (stops.rs).
fn cancel(engine: &Handle, c: &Call) -> Result<Value, String> {
    let key = c.session()?;
    let board = engine.board();
    let who = stops::who(&board, c.from);
    if acp::hosts(key) {
        let title = board.session(key).map(|(_, s)| s.title.clone()).unwrap_or_default();
        return stops::noted(Stop::Stop, key, &title, &who, || acp::cancel(key)).map(|_| json!("Stopped.")).map_err(words);
    }
    let cfg = cfg()?;
    let (s, account) = harness::find(&board, &cfg, key).map_err(words)?;
    if !harness::turn_running(s) {
        return Err("Its turn has already ended.".into());
    }
    stops::noted(Stop::Stop, key, &s.title, &who, || harness::adapter(s.harness).interrupt(&harness::Ctx { account: &account }, s)).map(Value::String).map_err(words)
}

/// Sends a message its harness holds until the turn ends into the turn it's taking now
/// (`Adapter::steer_queued`), holding the session's input box meanwhile as a send does
/// (`send::at_the_box`). Where that stops the step the turn is on, it's logged as a stop
/// (stops.rs). Says what happened.
fn steer(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Steer = c.read()?;
    let key = c.session()?;
    // The session as it is once the box is held: a Remove before it may have taken the message out.
    crate::send::at_the_box(key, || {
        let (cfg, board) = (cfg()?, engine.board());
        let (s, account) = harness::find(&board, &cfg, key).map_err(words)?;
        if !harness::turn_running(s) {
            return Err("Its turn has already ended, so it takes what's held next.".into());
        }
        let adapter = harness::adapter(s.harness);
        let steer = || adapter.steer_queued(&harness::Ctx { account: &account }, s, &p.id);
        let said = if adapter.steer_queued_stops() { stops::noted(Stop::SendNow, &s.key, &s.title, &stops::who(&board, c.from), steer) } else { steer() };
        said.map(Value::String).map_err(words)
    })
}

/// Takes a message its harness holds until the turn ends out of what it holds
/// (`Adapter::remove_queued`), so it never goes, holding the session's input box meanwhile as a
/// send does (`send::at_the_box`). Says what happened, and where the others it held went back in
/// after it, the ids they went under (`api::Unqueued`).
fn unqueue(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Steer = c.read()?;
    let key = c.session()?;
    crate::send::at_the_box(key, || {
        let (cfg, board) = (cfg()?, engine.board());
        let (s, account) = harness::find(&board, &cfg, key).map_err(words)?;
        let removed = harness::adapter(s.harness).remove_queued(&harness::Ctx { account: &account }, s, &p.id).map_err(words)?;
        serde_json::to_value(removed).map_err(words)
    })
}

/// The session `key` and the command it left running in the background that `id` names
/// (`Session::tasks`), with its account, for what its harness does to one.
fn with_task<T>(engine: &Handle, key: &str, id: &str, act: impl FnOnce(&dyn harness::Adapter, &harness::Ctx, &crate::model::Session, &crate::model::BackgroundTask) -> anyhow::Result<T>) -> Result<T, String> {
    let (cfg, board) = (cfg()?, engine.board());
    let (s, account) = harness::find(&board, &cfg, key).map_err(words)?;
    let task = s.tasks.iter().find(|t| t.id == id).ok_or("That command isn't on the session's list any more.")?;
    act(harness::adapter(s.harness), &harness::Ctx { account: &account }, s, task).map_err(words)
}

/// The last of what a command a session left running in the background printed
/// (`Adapter::task_output`).
fn task_output(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Task = c.read()?;
    to_value(with_task(engine, c.session()?, &p.id, |a, ctx, s, t| a.task_output(ctx, s, t))?)
}

/// Stops a command a session left running in the background (`Adapter::stop_task`), saying how
/// it went.
fn task_stop(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Task = c.read()?;
    to_value(with_task(engine, c.session()?, &p.id, |a, ctx, s, t| a.stop_task(ctx, s, t))?)
}

/// The time of this device's board that shows a change, for a window here to know when the
/// engine has caught up (ahead.ts); none for another device, whose boards keep their own time.
fn shown_at(c: &Call, at: Option<i64>) -> Value {
    if *c.from == From::Here { json!(at) } else { Value::Null }
}

/// Archives it, or unarchives it with `archived: false` (Codex threads in Codex itself).
/// From the command, archiving holds to idle/stopped sessions without live work (agentdone.rs).
fn archive(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Archive = c.read()?;
    let key = c.session()?;
    if let From::Command(by) = c.from {
        let board = engine.board();
        let (_, s) = engine.find_session(key).ok_or("Codealong doesn't list that session.")?;
        if p.archived && !s.archived {
            crate::agentdone::may_archive_from_command(&board, by.as_deref(), &s)?;
        }
    }
    // How it stands as it's archived (dismissed.rs), read before it is.
    let leaving = if p.archived { engine.read(|b| b.session(key).and_then(|(_, s)| crate::dismissed::leaving(b, s, crate::dismissed::What::Archive, c.from))) } else { None };
    let at = engine.archive(key, p.archived).map_err(words)?.at;
    match leaving {
        Some(leaving) => leaving.note(),
        None if !p.archived => crate::dismissed::undone(key),
        None => {}
    }
    Ok(shown_at(c, at))
}

/// Archives or unarchives one or more idle sessions from the command (agentdone.rs).
fn agent_archive(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::AgentArchive = c.read()?;
    to_value(crate::agentdone::archive_batch(engine, c.from, &p.keys, p.archived)?)
}

/// Names it where its harness keeps its name, so the harness shows it too.
fn rename(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Rename = c.read()?;
    let at = engine.rename(c.session()?, &p.name).map_err(words)?;
    Ok(shown_at(c, at))
}

/// Marks finished turns seen, several sessions at once (`keys`).
fn mark_seen(engine: &Handle, c: &Call) -> Result<Value, String> {
    let keys = c.read::<params::Keys>()?.keys;
    Ok(match c.from {
        From::Here => json!(engine.mark_seen_shown(keys)),
        From::Device | From::Phone | From::Command(_) => {
            engine.mark_seen(keys);
            Value::Null
        }
    })
}

/// Marks sessions unread, several at once (`keys`): each is Your turn again until it's seen or
/// prompted (`board::apply_unread`).
fn mark_unread(engine: &Handle, c: &Call) -> Result<Value, String> {
    let keys = c.read::<params::Keys>()?.keys;
    Ok(match c.from {
        From::Here => json!(engine.mark_unread_shown(keys)),
        From::Device | From::Phone | From::Command(_) => {
            engine.mark_unread(keys);
            Value::Null
        }
    })
}

/// Marks the turn a session is taking seen, for its own agent alone (`board::apply_agent_seen`):
/// whether a turn holds anything for you is the agent's to say only of its own, so neither
/// another session nor a window asks it (yours is Mark as seen).
fn agent_seen(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::AgentSeen = c.read()?;
    let key = c.session()?;
    let From::Command(Some(by)) = c.from else {
        return Err("Only a session's own agent marks its turn seen, with `codealong session seen me` run in the session.".into());
    };
    if by != key {
        return Err("A session marks only its own turn seen (`codealong session seen me`): whether another's needs its user is theirs to see.".into());
    }
    let note = p.note.map(|n| n.trim().to_string()).filter(|n| !n.is_empty());
    if note.as_ref().is_some_and(|n| n.chars().count() > crate::tags::NOTE_LONGEST) {
        return Err(format!("The note is at most {} characters: a sentence on what the turn came to.", crate::tags::NOTE_LONGEST));
    }
    if !engine.read(|b| b.session(key).is_some()) {
        return Err("Codealong doesn't list that session.".into());
    }
    Ok(shown_at(c, engine.agent_seen(key, note)))
}

/// What was said in this device's sessions.
fn search(_: &Handle, c: &Call) -> Result<Value, String> {
    to_value(crate::search::typed(&c.read::<params::Search>()?.words))
}

/// What another device found, by the keys its sessions have here.
fn found_back(v: Value, device: &str) -> Result<Value, String> {
    let mut found: crate::search::Found = typed(v)?;
    for h in &mut found.hits {
        h.key = peerfeed::remote_key(device, &h.key);
    }
    to_value(found)
}

/// Where typed text goes, as the quick panel suggests it (route.rs).
fn route(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Route = c.read()?;
    let project = Some(p.project.as_str()).filter(|p| !p.is_empty()).unwrap_or(crate::route::ALL_PROJECTS);
    to_value(crate::route::suggest(&engine.board(), project, &p.text).map_err(words)?)
}

/// Where each account here can start a session.
fn start_options(engine: &Handle, _: &Call) -> Result<Value, String> {
    to_value(crate::start::options_here(&engine.board()).map_err(words)?)
}

/// Where `codealong start` run here would start what the command on another device was given.
fn start_pick(engine: &Handle, c: &Call) -> Result<Value, String> {
    let asked: params::StartPick = c.read()?;
    to_value(crate::start::picked(&engine.board(), &*cfg()?, &asked, crate::util::now_ms(), &crate::util::home()).map_err(words)?)
}

/// Starts a session in a worktree here and links it to its todos.
fn start(engine: &Handle, c: &Call) -> Result<Value, String> {
    to_value(crate::start::start_here(engine, &asked_by(spec_of(c.params)?, c.from)).map_err(words)?)
}

/// The start as whoever asked may have it: only the `codealong` command names the session that
/// asked for it (`StartSpec::from`), and only as the session that ran it. Another device's
/// start names none, since an agent there could otherwise start a helper of a session here and
/// have its messages to that session go unheld (send.rs `from_its_helper`).
fn asked_by(spec: crate::start::StartSpec, from: &From) -> crate::start::StartSpec {
    let ran = match from {
        From::Command(Some(key)) => spec.from.as_deref() == Some(key.as_str()),
        _ => false,
    };
    if ran { spec } else { crate::start::StartSpec { from: None, helper: false, report: false, ..spec } }
}

fn spec_of(params: &Value) -> Result<crate::start::StartSpec, String> {
    params::Start::deserialize(params).map(|p| p.spec).map_err(|_| "The request has no start.".to_string())
}

/// A start in another device's worktree, as that device knows it, with none of the todos: they
/// are this device's, and it has its own list.
fn start_there(params: Value, lane: &str) -> Result<Value, String> {
    let spec = crate::start::StartSpec { lane_id: lane.to_string(), todos: Vec::new(), from: None, helper: false, report: false, ..spec_of(&params)? };
    to_value(params::Start { spec })
}

/// The session another device started, by the key it has here.
fn started_back(v: Value, device: &str) -> Result<Value, String> {
    let mut started: crate::start::Started = typed(v)?;
    started.key = started.key.map(|k| peerfeed::remote_key(device, &k));
    to_value(started)
}

/// An agent mustn't continue a flagged conversation by copying it first. A user's fork is
/// still theirs to ask for. Remote forks are checked before forwarding, while who asked is known.
pub(crate) fn ensure_fork_not_blocked(board: &crate::model::Board, key: &str, from: &From) -> Result<(), String> {
    if matches!(from, From::Command(_)) && board.automation_blocked(key) {
        return Err("Its provider flagged this session, so automatic forks are blocked in Settings › Automation.".into());
    }
    Ok(())
}

/// Forks it into a copy that goes on without a window, on `prompt` when there's one
/// (`start::fork_background`). Forked from one of its side conversations, the copy is told what
/// was said there first (`side::fork_prompt`): the side conversation runs on this device, as the
/// session does, so what it said is here.
fn fork(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Fork = c.read()?;
    let board = engine.board();
    let key = c.session()?;
    ensure_fork_not_blocked(&board, key, c.from)?;
    let prompt = match p.side.as_deref().map(str::trim).filter(|id| !id.is_empty()) {
        Some(id) => crate::side::fork_prompt(key, id, &p.prompt).map_err(words)?,
        None => p.prompt,
    };
    forked(engine, &board, key, crate::start::fork_background(&board, &*cfg()?, key, &prompt).map_err(words)?)
}

/// What a fork started, its copy wearing the session's labels, when its harness said which
/// session the copy is at once: it carries on the same work.
fn forked(engine: &Handle, board: &crate::model::Board, key: &str, started: crate::start::Started) -> Result<Value, String> {
    if let Some(copy) = started.key.as_deref().filter(|k| *k != key) {
        labels_follow(engine, board, key, copy);
    }
    to_value(started)
}

/// Puts a session's labels on the copy that goes on with its work (a move's, a fork's), by their
/// ids here.
pub(crate) fn labels_follow(engine: &Handle, board: &crate::model::Board, key: &str, copy: &str) {
    let ids: Vec<String> = board.session(key).map(|(_, s)| s.labels.iter().map(|l| l.id.clone()).collect()).unwrap_or_default();
    if ids.is_empty() {
        return;
    }
    if let Err(e) = engine.label(vec![copy.to_string()], ids, Vec::new()) {
        eprintln!("Couldn't put {key}'s labels on {copy}: {e}");
    }
}

/// Forks it from before a prompt of yours, your edit of it in its place (`start::fork_from`).
fn fork_from(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Edit = c.read()?;
    let board = engine.board();
    let key = c.session()?;
    ensure_fork_not_blocked(&board, key, c.from)?;
    forked(engine, &board, key, crate::start::fork_from(&board, &*cfg()?, key, p.cursor, &p.prompt).map_err(words)?)
}

/// Forks it into a new terminal in its folder (`start::fork`).
fn fork_terminal(engine: &Handle, c: &Call) -> Result<Value, String> {
    let board = engine.board();
    let key = c.session()?;
    ensure_fork_not_blocked(&board, key, c.from)?;
    forked(engine, &board, key, crate::start::fork(&board, &*cfg()?, key).map_err(words)?)
}

/// Moves or hands off a session to another account (same harness or cross-provider,
/// `handoff::run_move`), or with `lane` to that worktree.
fn move_session(engine: &Handle, c: &Call) -> Result<Value, String> {
    to_value(crate::handoff::run_move(engine, &*cfg()?, c.session()?, c.read()?, c.from)?)
}

/// CLI handoff (`codealong session handoff`, `handoff::run_handoff`).
fn handoff_session(engine: &Handle, c: &Call) -> Result<Value, String> {
    crate::handoff::run_handoff(engine, cfg, c.session()?, c.read()?, c.from)
}

/// The copy a session moved into takes its place: the todos it was on, as their primary session
/// where it was theirs, its labels, pin slot, quiet/own/talking/snooze marks, side conversations,
/// Kanban/Canvas cards, held outbox messages, terminals, and schedules. The session itself is
/// archived. Resumes that go on as a copy (schedules, PR nudges, agent wakes, send resumes,
/// automatic reviews) hand over the same way through `Handle::hand_over` (`engine/handover.rs`).
pub(crate) fn hand_over(engine: &Handle, key: &str, copy: &str) {
    if let Err(e) = engine.hand_over(key, copy) {
        eprintln!("Moved {key}, but couldn't hand it over to {copy}: {e:#}");
    }
}

pub(crate) fn archive_moved(engine: &Handle, key: &str) {
    if let Err(e) = engine.archive(key, true) {
        eprintln!("Moved {key}, but couldn't archive it: {e:#}");
    }
}

/// Closes its terminal tab, or stops it when it's a background job (idle.rs). Says what happened.
fn close(engine: &Handle, c: &Call) -> Result<Value, String> {
    crate::idle::close_one(&engine.board(), &*cfg()?, c.session()?).map(Value::String).map_err(words)
}

/// Done with it, from its menu, its key or the strip: it ends as far as Codealong can end it
/// without ending more than it (`idle::ending`), one that holds a worktree its harness made for
/// it by its harness's own exit, which cleans that up, and is marked seen and archived, so it leaves
/// every list but Archived. Work under way holds it unless `stop` ends that too: then nothing is
/// done, and the answer's `done` is false, with what's under way. Its helpers go with it, but
/// for those whose work isn't over that you didn't choose to end (`finish_helpers`). Says what
/// happened, with the time of the board that shows it, as `archive` does. From the command it
/// goes by what an agent may mark done (`done_for_agent`).
fn done(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Done = c.read()?;
    let key = c.session()?;
    if let From::Command(by) = c.from {
        return done_for_agent(engine, c, by.as_deref(), key, p.archive);
    }
    finish(engine, c, key, p.stop, Chosen { end: &p.end_helpers, keep: &p.keep_helpers }, None)
}

/// Mark as done from the command (agentdone.rs): its own session is ended once its turn ends and
/// left for its user to read, or archived too with `archive`, its user having asked it to close;
/// a session it started is marked done now, as from a window but never ending work under way,
/// and saying which session did it.
fn done_for_agent(engine: &Handle, c: &Call, by: Option<&str>, key: &str, archive: bool) -> Result<Value, String> {
    use crate::agentdone::{may, wait_for_turn, Whose};
    let cfg = cfg()?;
    let board = engine.board();
    let (s, _) = harness::find(&board, &cfg, key).map_err(words)?;
    match may(&board, by, s)? {
        Whose::Own => {
            wait_for_turn(key, archive);
            let message = if archive {
                "This session ends once this turn does: its terminal closes, and it's marked seen and archived, as Mark as done does. If its reply asks its user something, or it doesn't all end (a terminal left open, a worktree kept), it stays in Your turn for them to see."
            } else {
                "This session ends once this turn does: its terminal closes, and its last reply stays in Your turn for its user to read and mark done."
            };
            to_value(api::Done { done: false, message: message.into(), noted: false })
        }
        Whose::Started => {
            let mine = by.and_then(|k| board.session(k)).map(|(_, me)| me.title.clone()).unwrap_or_else(|| "A session".into());
            finish(engine, c, key, false, Chosen::default(), Some(&mine))
        }
    }
}

/// Ends `key` as far as `idle::ending` says, marks it seen and archives it (`done`), and its
/// helpers with it as you chose (`finish_helpers`). `by` names the session that asked for it
/// from the command, which the message says.
fn finish(engine: &Handle, c: &Call, key: &str, stop: bool, helpers: Chosen, by: Option<&str>) -> Result<Value, String> {
    let cfg = cfg()?;
    let board = engine.board();
    let (s, account) = harness::find(&board, &cfg, key).map_err(words)?;
    let ends = match crate::idle::ending(&board, s, stop) {
        // Helpers you chose to keep may work in the worktree its harness made for it, which its
        // own exit would remove when clean, though one finished its turn as you chose: it hangs
        // up instead, leaving the worktree.
        Ok(crate::idle::Ending::Exit(pid)) if !helpers.keep.is_empty() => crate::idle::Ending::Terminal(pid),
        Ok(ends) => ends,
        Err(busy) => return to_value(api::Done { done: false, message: busy, noted: false }),
    };
    let (exits, stops_turn) = (matches!(ends, crate::idle::Ending::Exit(_)), matches!(ends, crate::idle::Ending::Turn));
    let who = stops::who(&board, c.from);
    // How it stands now, before anything of it is ended (dismissed.rs): noted once it's archived.
    let leaving = crate::dismissed::leaving(&board, s, crate::dismissed::What::Done, c.from);
    let Ended { what: ended, note, left_worktree } = end(engine, s, &account, ends, &who, true, leaving.clone());
    // Its harness asks first, something Codealong couldn't answer: it stays where you'll see the
    // question, and is archived once it has exited (`end`, `idle::finish_when_ended`). Archived
    // now, a terminal of Codealong's own would close with it (`Handle::archive`), hanging the
    // question up, or the session, where it was called off as Codealong waited. Its helpers'
    // work is done either way.
    if exits && crate::idle::exit_noted(key) {
        let helped = finish_helpers(engine, &cfg, key, helpers, &who);
        let message = [note, helped.said].into_iter().flatten().collect::<Vec<_>>().join(" ");
        return to_value(api::Done { done: false, message, noted: true });
    }
    if stops_turn && ended.is_none() {
        return Err(note.unwrap_or_else(|| "Its turn didn't stop.".into()));
    }
    let title = s.title.clone();
    engine.mark_seen(vec![key.to_string()]);
    let archived = engine.archive(key, true).map_err(words)?;
    // Left with work undone, it says how it stood, which a list it has left can't.
    let hint = leaving.as_ref().and_then(|l| {
        l.note();
        l.hint()
    });
    let what = match ended {
        Some(what) => format!("{what} and it's archived."),
        None => "it's archived.".to_string(),
    };
    let mut message = match by {
        Some(by) => format!("“{by}” marked “{title}” done: {what}"),
        None => format!("Done with “{title}”: {what}"),
    };
    if let Some(note) = &note {
        message = format!("{message} {note}");
    }
    // Archived in Codealong only, it's still in its harness's own list, which says why.
    if let Some(kept) = &archived.kept {
        message = format!("{message} {kept}");
    }
    // Only once it's archived: a repo's own teardown can take a minute, and the session would
    // come back to the lists meanwhile.
    let worktree = own_worktree_after(engine, &cfg, s, left_worktree);
    if let Some((words, _)) = &worktree {
        message = format!("{message} {words}");
    }
    let helped = finish_helpers(engine, &cfg, key, helpers, &who);
    let at = helped.at.or(archived.at);
    if let Some(words) = &helped.said {
        message = format!("{message} {words}");
    }
    if let Some(hint) = hint {
        message = format!("{message} {hint}.");
    }
    // Helpers made yours are worth saying where the session leaving its list says the rest: a
    // window that couldn't ask what becomes of them says it.
    let noted = note.is_some() || hint.is_some() || archived.kept.is_some() || worktree.is_some_and(|(_, noted)| noted) || helped.noted;
    let mut answer = to_value(api::Done { done: true, message, noted })?;
    answer["at"] = shown_at(c, at);
    Ok(answer)
}

/// What became of a session's helpers as it was marked done (`finish_helpers`).
struct Helped {
    /// What to say of them.
    said: Option<String>,
    /// The time of the board that shows the last one archived or made yours.
    at: Option<i64>,
    /// Some were made yours, or are still listed in their harness: worth saying wherever the
    /// session marked done is.
    noted: bool,
}

/// What you chose for a session's helpers as it's marked done, by their keys
/// (`params::Done::end_helpers`, `keep_helpers`).
#[derive(Clone, Copy, Default)]
struct Chosen<'a> {
    end: &'a [String],
    keep: &'a [String],
}

/// Whether the helper `h` ends with its session as that's marked done (`finish_helpers`), else
/// it's made yours: one you chose to keep is, one you chose to end isn't, and of the rest, one
/// whose work isn't over (`Session::unfinished`: at work, or waiting on you) is, rather than be
/// cut off or left working for a session that's gone.
fn ends_with_it(h: &crate::model::Session, chosen: Chosen) -> bool {
    !chosen.keep.contains(&h.key) && (chosen.end.contains(&h.key) || !h.unfinished())
}

/// Marks done the helpers of `key`, a session just marked done: the work they did was for it.
/// One that ends with it (`ends_with_it`) ends as Mark as done ends a session, its work stopped,
/// and is archived; then its own helpers are sorted so too, as they worked for it. The rest are
/// made sessions of your own (`Handle::make_own`), in your lists, their turns waiting on you, and
/// so is one you chose to end whose work couldn't be stopped (an app's thread, a job that didn't
/// stop), saying why. The windows ask first, naming what you chose (menus.ts `doneHelpers`).
/// Each is read from the board as it is when its turn comes: ending the one before can take a
/// while, and one may go back to work meanwhile. `who` marked `key` done.
fn finish_helpers(engine: &Handle, cfg: &config::Config, key: &str, chosen: Chosen, who: &str) -> Helped {
    let (mut done, mut left, mut at) = (0, 0, None);
    // Kept as yours, and why for those you chose to end that couldn't be.
    let (mut kept, mut why_kept) = (Vec::new(), Vec::new());
    // What's said of those archived in Codealong only, which their harness still lists, and of
    // worktrees of theirs that stayed or didn't all go.
    let (mut still_listed, mut worktrees_kept) = (Vec::new(), Vec::new());
    let mut parents = vec![key.to_string()];
    while let Some(parent) = parents.pop() {
        let helpers: Vec<String> = crate::board::helpers_of(&engine.board().lanes, &parent).iter().map(|h| h.key.clone()).collect();
        for helper in helpers {
            // Still its helper: not archived meanwhile, nor made yours.
            let board = engine.board();
            let Some((_, h)) = board.session(&helper).filter(|(_, h)| !h.archived && h.helper.as_ref().and_then(|x| x.parent.as_deref()) == Some(parent.as_str())) else { continue };
            if !ends_with_it(h, chosen) {
                kept.push(helper);
                continue;
            }
            let Some(account) = harness::account_of(cfg, h) else { continue };
            let unfinished = h.unfinished();
            match crate::idle::ending(&board, h, unfinished) {
                Ok(ends) => {
                    let exits = matches!(ends, crate::idle::Ending::Exit(_));
                    let Ended { what: ended, note, left_worktree } = end(engine, h, &account, ends, who, true, None);
                    // What didn't go for one whose work was over is left unsaid: it's archived
                    // either way, and its own panel says how it stands. Work that goes on isn't:
                    // an app's thread or a job that didn't stop, and a command you ran for it in
                    // a terminal app of yours, which nothing here closes (one in Codealong's own
                    // closes as it's archived).
                    let goes_on = h.running.as_ref().filter(|r| r.yours && r.terminal != crate::terminal::OWN).map(|r| format!("`{}` goes on in {}", r.command, r.terminal));
                    if let Some(why) = goes_on.or(note.filter(|_| ended.is_none())).filter(|_| unfinished) {
                        why_kept.push(format!("“{}” couldn't be ended ({}), so it's a session of your own now.", h.title, why.trim_end_matches('.')));
                        kept.push(helper);
                        continue;
                    }
                    // Its harness asks first: it's archived once that's answered, as a session is.
                    if exits && crate::idle::exit_noted(&h.key) {
                        left += 1;
                        continue;
                    }
                    // Archived first: one its harness won't archive is said, and made yours
                    // rather than left under a session that's gone.
                    match engine.archive(&helper, true) {
                        Ok(shown) => {
                            engine.mark_seen(vec![helper.clone()]);
                            done += 1;
                            at = shown.at.or(at);
                            if let Some(kept) = shown.kept {
                                still_listed.push(format!("“{}” is archived in Codealong only. {kept}", h.title));
                            }
                            parents.push(helper.clone());
                            // Its worktree goes once it's archived, as a session's does; one that
                            // stays, or didn't all go, is said, as it is for the session.
                            if let Some((words, true)) = own_worktree_after(engine, cfg, h, left_worktree) {
                                worktrees_kept.push(format!("“{}”: {words}", h.title));
                            }
                        }
                        Err(e) => {
                            why_kept.push(format!("“{}” couldn't be archived ({}), so it's a session of your own now.", h.title, words(e).trim_end_matches('.')));
                            kept.push(helper.clone());
                        }
                    }
                }
                Err(_) => left += 1,
            }
        }
    }
    let made_own = kept.len();
    if made_own > 0 {
        at = engine.make_own(kept).or(at);
    }
    let noted = made_own > 0 || !still_listed.is_empty() || !worktrees_kept.is_empty();
    let said = [helpers_done_words(done, made_own - why_kept.len(), left)].into_iter().flatten().chain(why_kept).chain(still_listed).chain(worktrees_kept).collect::<Vec<_>>().join(" ");
    Helped { said: (!said.is_empty()).then_some(said), at, noted }
}

/// What Mark as done says of a session's helpers: the ones marked done with it, the ones whose
/// work wasn't over made your own, and the ones left to finish (one whose harness asks before it
/// exits, or that went back to work meanwhile).
fn helpers_done_words(done: usize, made_own: usize, left: usize) -> Option<String> {
    let mut said: Vec<String> = Vec::new();
    match done {
        0 => {}
        1 => said.push("Its helper is done too".into()),
        n => said.push(format!("Its {n} helpers are done too")),
    }
    let first = said.is_empty();
    match (made_own, first) {
        (0, _) => {}
        (1, true) => said.push("Its unfinished helper is a session of your own now".into()),
        (n, true) => said.push(format!("Its {n} unfinished helpers are sessions of your own now")),
        (1, false) => said.push("one unfinished is a session of your own now".into()),
        (n, false) => said.push(format!("{n} unfinished are sessions of your own now")),
    }
    let first = said.is_empty();
    match (left, first) {
        (0, _) => {}
        (1, true) => said.push("Its helper is left to finish".into()),
        (n, true) => said.push(format!("Its {n} helpers are left to finish")),
        (1, false) => said.push("one is left to finish".into()),
        (n, false) => said.push(format!("{n} are left to finish")),
    }
    (!said.is_empty()).then(|| format!("{}.", said.join("; ")))
}

/// What ending a session did (`end`).
struct Ended {
    /// What ended, in words.
    what: Option<String>,
    /// What's worth saying besides: why nothing ended, or what didn't go.
    note: Option<String>,
    /// It ended, and the worktree its harness made for it is left for Codealong to remove where
    /// nothing in it would be lost (`own_worktree_after`): its background job stopped, or its
    /// harness exited keeping it, Mark as done having answered Keep (`idle::exit`).
    left_worktree: bool,
}

impl Ended {
    fn said(what: Option<String>, note: Option<String>) -> Ended {
        Ended { what, note, left_worktree: false }
    }
}

/// Ends a session as `ends` says: what ended, and what's worth saying besides (why nothing did,
/// or what didn't go). `who` asked, for stops.log: closing its terminal, stopping its job or
/// stopping its turn while work is under way is a stop (`stopping`). `archive`: what ends it
/// archives it, which an exit its harness asks about first does once its process has ended
/// (`idle::finish_when_ended`), noting then how it stood when it was asked (`leaving`).
fn end(engine: &Handle, s: &crate::model::Session, account: &config::AccountCfg, ends: crate::idle::Ending, who: &str, archive: bool, leaving: Option<crate::dismissed::Leaving>) -> Ended {
    use crate::idle::{Ending, Exited};
    let ctx = harness::Ctx { account };
    let adapter = harness::adapter(s.harness);
    let codealong_tree = s.own_worktree.as_deref().is_some_and(crate::worktree::is_tracked);
    match ends {
        Ending::Terminal(pid) => {
            let close = || match crate::launch::close_session_terminals(&[(pid, std::path::Path::new(&s.cwd))]).pop() {
                Some(Ok(())) => Ok(()),
                Some(Err(e)) => Err(format!("Its terminal didn't close: {}", words(e))),
                None => Err("Its terminal didn't close.".to_string()),
            };
            match stopping(s, who, close) {
                Ok(()) => Ended { what: Some("its terminal is closed".into()), note: None, left_worktree: codealong_tree },
                Err(e) => Ended::said(None, Some(e)),
            }
        }
        Ending::Exit(pid) => {
            let word = adapter.harness().word();
            let worktree = s.own_worktree.as_deref().map(|w| crate::util::file_name(std::path::Path::new(w))).unwrap_or_default();
            match crate::idle::exit(s, account, pid) {
                Ok(Exited::Ended { removed: true, closed: Ok(()) }) => Ended::said(Some(format!("{word} removed its worktree, its terminal is closed")), None),
                Ok(Exited::Ended { removed: true, closed: Err(e) }) => Ended::said(Some(format!("{word} removed its worktree")), Some(format!("Its terminal didn't close: {e}"))),
                // Kept by Codealong's answer: what becomes of the worktree is said once Codealong
                // has tried to remove it.
                Ok(Exited::Kept { closed }) => Ended {
                    what: closed.is_ok().then(|| "it exited and its terminal is closed".to_string()),
                    note: closed.err().map(|e| format!("Its terminal didn't close: {e}")),
                    left_worktree: true,
                },
                // Kept otherwise, answered in its terminal as Codealong waited: that's kept.
                Ok(Exited::Ended { removed: false, closed }) => Ended::said(
                    closed.is_ok().then(|| "it exited and its terminal is closed".to_string()),
                    Some(format!("{word} kept its worktree, {worktree}.{}", closed.err().map(|e| format!(" Its terminal didn't close: {e}")).unwrap_or_default())),
                ),
                Ok(Exited::Asks) => {
                    // However it's answered, here or in its terminal, it's finished once it has
                    // exited, as it would have been had its harness not asked.
                    let (engine, key) = (engine.clone(), s.key.clone());
                    crate::idle::finish_when_ended(s, move |closed| {
                        // One whose tab didn't close stays where you'll see it, as an agent's
                        // `session done me` leaves one (`end_after_turn`); one that wasn't
                        // archived stays in its list, which says as much.
                        if archive && closed.is_ok() {
                            engine.mark_seen(vec![key.clone()]);
                            if let (Ok(_), Some(leaving)) = (engine.archive(&key, true), &leaving) {
                                leaving.note();
                            }
                        }
                    });
                    Ended::said(None, Some(format!("{word} asks something before it exits that Codealong couldn't answer, about its worktree, {worktree}: the session waits on your answer.")))
                }
                Ok(Exited::Removing) => Ended::said(None, Some(format!("{word} is still removing its worktree, {worktree}, so its terminal stays open."))),
                Ok(Exited::Keeping) => Ended::said(None, Some(format!("{word} kept its worktree, {worktree}, but hasn't finished exiting, so its terminal stays open and the worktree with it."))),
                Err(e) => Ended::said(None, Some(format!("{e} It's still open, its worktree with it."))),
            }
        }
        Ending::Job => match stopping(s, who, || adapter.stop(&ctx, s)) {
            Ok(_) => Ended { what: Some("its background job is stopped".into()), note: None, left_worktree: true },
            Err(e) => Ended::said(None, Some(format!("Its background job didn't stop: {}", words(e)))),
        },
        Ending::Hosted => match stopping(s, who, || crate::acp::close(&s.key, s.harness)) {
            Ok(true) => Ended { what: Some("its session is closed".into()), note: None, left_worktree: codealong_tree },
            Ok(false) => Ended { what: None, note: None, left_worktree: codealong_tree },
            Err(e) => Ended::said(None, Some(format!("Its session didn't close: {}", words(e)))),
        },
        Ending::Turn => match stopping(s, who, || if acp::hosts(&s.key) { acp::cancel_and_wait(&s.key).and_then(|()| crate::idle::wait_turn_stopped(engine, &s.key, std::time::Duration::from_secs(10))).map(|()| String::new()) } else { adapter.interrupt(&ctx, s) }) {
            Ok(_) => Ended::said(Some("its turn is stopped".into()), None),
            Err(e) => Ended::said(None, Some(format!("Its turn didn't stop: {}", words(e)))),
        },
        Ending::Nothing(why) => Ended { what: None, note: why.clone(), left_worktree: why.is_none() && !s.live && codealong_tree },
    }
}

/// Does `act`, which ends the session `s`, and logs it as Mark as done's stop in stops.log when
/// it ends work under way: a turn running, one waiting on you to allow a call, or a command or
/// agents its turn left running. `who` asked.
fn stopping<T, E: std::fmt::Display>(s: &crate::model::Session, who: &str, act: impl FnOnce() -> Result<T, E>) -> Result<T, E> {
    if s.live && (harness::turn_running(s) || send::waits_on_you(s) || s.left_running()) {
        stops::noted(Stop::Done, &s.key, &s.title, who, act)
    } else {
        act()
    }
}

/// Ends a session that asked from the command to be ended once its turn ended (agentdone.rs), as
/// Mark as done ends one, but leaves it unseen and unarchived: its last reply is its user's to
/// read. With `archive` (its user asked it to close, and agentdone.rs found its reply asks them
/// nothing) it's then archived and marked seen, its helpers with it, as `finish` does, unless
/// ending it didn't go as asked: a terminal left open, a background job still running, a
/// worktree kept or an archive its harness refused is its user's to see, in Your turn. That it
/// can't be closed at all (an app's session, a terminal another session shows, one no longer
/// running) is no reason to keep it, as for Mark as done. Says what happened, or why nothing did.
pub fn end_after_turn(engine: &Handle, key: &str, archive: bool) -> Result<String, String> {
    let cfg = cfg()?;
    let board = engine.board();
    let (s, account) = harness::find(&board, &cfg, key).map_err(words)?;
    let ends = crate::idle::ending(&board, s, false)?;
    let can_end = !matches!(ends, crate::idle::Ending::Nothing(_));
    // Its own agent asked, and a turn that has ended has nothing to stop.
    let who = "its own agent, with the codealong command";
    let leaving = crate::dismissed::leaving(&board, s, crate::dismissed::What::Done, &From::Command(Some(key.to_string())));
    let Ended { what: ended, note, left_worktree } = end(engine, s, &account, ends, who, archive, leaving.clone());
    let worktree = own_worktree_after(engine, &cfg, s, left_worktree);
    let went_wrong = (can_end && note.is_some()) || worktree.as_ref().is_some_and(|(_, partly)| *partly);
    let mut said: Vec<String> = [ended.map(|e| format!("“{}”: {e}.", s.title)), note, worktree.map(|(words, _)| words)].into_iter().flatten().collect();
    if archive && went_wrong {
        said.push("It stays in Your turn, not archived, for its user to see.".into());
    } else if archive {
        // Archived first: one its harness won't archive stays unread, in Your turn.
        if let Err(e) = engine.archive(key, true) {
            said.push(format!("It wasn't archived, so it stays in Your turn: {}", words(e)));
            return Ok(said.join(" "));
        }
        engine.mark_seen(vec![key.to_string()]);
        if let Some(leaving) = &leaving {
            leaving.note();
        }
        said.push("It's marked seen and archived, as its user asked.".into());
        if let Some(helped) = finish_helpers(engine, &cfg, key, Chosen::default(), who).said {
            said.push(helped);
        }
    }
    Ok(said.join(" "))
}

/// Mark as done on a session that holds the worktree its harness made for it, once it has ended
/// and left it (`left`, `Ended::left_worktree`): a background job stopped, or a terminal session
/// whose harness asked whether to keep it, answered Keep (`idle::exit`). The worktree goes too
/// when nothing in it would be lost, a job's record with it, or stays (cleanup.rs `after_end`):
/// Codealong's own check decides, not what the harness asked about. One that didn't ask goes as
/// its harness exits it (`idle::Ending::Exit`). What to say of it, and whether that's worth
/// saying where the session leaving its list says the rest: it stayed, or not all of it went.
fn own_worktree_after(engine: &Handle, cfg: &config::Config, s: &crate::model::Session, left: bool) -> Option<(String, bool)> {
    if !left {
        return None;
    }
    // The board as it is when its turn comes, not as it was before the session ended.
    Some(match crate::cleanup::after_end(&|| engine.board(), cfg, s) {
        // One the board doesn't list here stays as it is, and is said to, where it's still there.
        None => {
            let own = s.own_worktree.as_deref().map(std::path::Path::new).filter(|w| w.exists())?;
            (format!("Its worktree, {}, stays: it isn't on the board here.", crate::util::file_name(own)), true)
        }
        Some(Ok(gone)) => (gone.said, gone.partly),
        Some(Err(words)) => (words, true),
    })
}

/// Done with a session on another device that won't end it (`why`): Codealong there is from
/// before it could be asked to, or has remote control off. What any linked device may ask still
/// goes: it's marked seen and archived there, and the rest is left as it is. For one that isn't
/// running, that's all Done would have done.
fn done_anyway(engine: &Handle, peers: &Peers, device: &str, own: &str, why: &str) -> Result<Value, String> {
    let ask_for = |name: &str, params: Value| ask(peers, find(name).expect("what any linked device may ask is in the table"), device, params);
    ask_for(api::MARK_SEEN, to_value(params::Keys { keys: vec![own.to_string()] })?)?;
    ask_for(api::SESSION_ARCHIVE, to_value(params::Archive { key: own.to_string(), archived: true })?)?;
    let (title, live, mac) = engine.read(|b| match b.session(&peerfeed::remote_key(device, own)) {
        Some((lane, s)) => (s.title.clone(), s.live, lane.device.as_ref().map(|d| d.name.clone())),
        None => (String::new(), true, None),
    });
    if !live {
        return to_value(api::Done { done: true, message: format!("Done with “{title}”: it's archived."), noted: false });
    }
    let mac = mac.unwrap_or_else(|| "its machine".into());
    let why = if why.contains(UNKNOWN) { format!("Codealong there is from before it could be asked to close it: update it on {mac}.") } else { why.to_string() };
    let message = format!("Done with “{title}”: it's archived, but still open on {mac}. {why}");
    to_value(api::Done { done: true, message, noted: true })
}

/// Asks a throwaway copy of it `text`, on the side (side.rs): the session carries on, unaware.
/// Returns the side conversation with the question in it; the answer goes to the windows. A
/// helper you ask about is one you've taken up, as one you send a message to is (`note_talking`),
/// so it's listed where its side conversation is.
fn side_ask(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Side = c.read()?;
    let key = c.session()?;
    let asked_at = now_ms();
    let side = crate::side::ask(&engine.board(), &*cfg()?, key, &p.text, p.from.as_deref()).map_err(words)?;
    // Seen as of the question, once its copy has it: its answer comes after that, however late
    // the engine takes the mark, and brings the session back (board.rs `apply_side_answer`). One
    // that couldn't be asked isn't marked at all.
    if p.seen {
        engine.mark_seen_at(vec![key.to_string()], asked_at);
    }
    note_talking(engine, c, key);
    to_value(side)
}

/// A fork told what was said in a side conversation needs a Mac that knows to: one from before
/// would fork without it, and the copy would start on what to do with none of what it was about.
fn fork_with_side(params: &Value) -> Option<(&'static str, &'static str)> {
    params.get("side").is_some_and(|s| !s.is_null()).then_some((codealong_peer::proto::SIDE_FORK, "to fork from a side conversation from here: its version would fork without what was said there."))
}

/// A question that goes on in the side conversation a window reads needs a Mac that knows to: one
/// from before would ask the open one, or a new copy that knows none of it.
fn side_from(params: &Value) -> Option<(&'static str, &'static str)> {
    params.get("from").is_some_and(|f| !f.is_null()).then_some((codealong_peer::proto::SIDE_FROM, "to go on with a side conversation from before from here: its version would ask a new copy that knows none of it."))
}

/// Closes its side conversation: a copy that's answering answers what it was asked and then ends,
/// and what was said is kept to read (`side::close`, `side::past`).
fn side_close(_: &Handle, c: &Call) -> Result<Value, String> {
    crate::side::close(c.session()?);
    Ok(Value::Null)
}

/// Its open side conversation, if it has one.
fn side_get(_: &Handle, c: &Call) -> Result<Value, String> {
    to_value(crate::side::get(c.session()?))
}

/// The side conversations kept for it, the latest first.
fn side_past(_: &Handle, c: &Call) -> Result<Value, String> {
    to_value(crate::side::past(c.session()?))
}

/// Forgets one of its kept side conversations, by id.
fn side_forget(_: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::SideForget = c.read()?;
    crate::side::forget(&p.id).map_err(words)?;
    Ok(Value::Null)
}

/// Another device's side conversation, by the key its session has here.
fn side_back(v: Value, device: &str) -> Result<Value, String> {
    let Some(mut side) = typed::<Option<crate::side::Side>>(v)? else { return Ok(Value::Null) };
    side.key = peerfeed::remote_key(device, &side.key);
    to_value(side)
}

/// Another device's kept side conversations, by the key their session has here.
fn kept_back(v: Value, device: &str) -> Result<Value, String> {
    let mut kept: Vec<crate::side::Kept> = typed(v)?;
    for k in &mut kept {
        k.key = peerfeed::remote_key(device, &k.key);
    }
    to_value(kept)
}

/// The skills its box's `/` list offers: its folder's and its account's, as this machine reads them
/// (skills.rs).
fn session_skills(engine: &Handle, c: &Call) -> Result<Value, String> {
    let key = c.session()?;
    let (cwd, account) = engine.read(|b| b.session(key).map(|(_, s)| (s.cwd.clone(), s.account.clone()))).ok_or("That session isn't on the board any more.")?;
    let folders: Vec<String> = Some(cwd).filter(|f| !f.is_empty()).into_iter().collect();
    to_value(crate::skills::list(&folders, &[account], &*cfg()?))
}

/// Opens one of a worktree's targets (`target`), as a click does: a session's terminal, the
/// worktree in an editor (`engine::open_on`).
fn open(engine: &Handle, c: &Call) -> Result<Value, String> {
    engine.open(c.key, &c.read::<params::Open>()?.target).map_err(words)?;
    Ok(Value::Null)
}

/// Snoozes sessions (`keys`) until `until` (ms since the epoch), or wakes them with none.
fn snooze(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Snooze = c.read()?;
    let wake = p.wake_on();
    Ok(shown_at(c, engine.snooze(p.keys, p.until, wake)))
}

/// A PR's description, reviews, comments and changed files, as this device's `gh` reads them.
/// With it, your draft review of it, which a review would submit: the device shows it first.
fn pr_detail(_engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Pr = c.read()?;
    let (detail, yours) = std::thread::scope(|scope| {
        let detail = scope.spawn(|| crate::github::detail(&p.repo, p.number));
        let yours = scope.spawn(|| crate::github::your_review(&p.repo, p.number));
        (detail.join(), yours.join())
    });
    let mut detail = detail.map_err(|_| "GitHub request failed".to_string())?.map_err(words)?.for_devices();
    detail.draft = yours.ok().and_then(Result::ok).and_then(|y| y.draft).map(|d| d.for_devices());
    serde_json::to_value(detail).map_err(words)
}

/// What a PR's merge box offers you: the engine's own box, in the shape codealong-peer's
/// `pr::MergeBox` reads.
fn pr_merge_box(_engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Pr = c.read()?;
    serde_json::to_value(crate::prmerge::merge_box(&p.repo, p.number).map_err(words)?).map_err(words)
}

/// Reviews a PR as you, as the PR card's box does (calls.rs `review_pr`).
fn pr_review(engine: &Handle, c: &Call) -> Result<Value, String> {
    use codealong_peer::pr::Verdict;
    let p: params::PrReview = c.read()?;
    let verdict = match p.verdict {
        Verdict::Approve => crate::github::Verdict::Approve,
        Verdict::Comment => crate::github::Verdict::Comment,
        Verdict::RequestChanges => crate::github::Verdict::RequestChanges,
    };
    // It submits your draft review, comments and all: only the one the asking device showed, as
    // it was read here.
    let found = crate::github::your_review(&p.repo, p.number).map_err(|e| format!("Couldn't look for a draft review of yours on #{}, which a review would submit: {}", p.number, words(e)))?.draft;
    draft_shown(found.as_ref().map(|d| (d.stamp(), d.count as u64, d.comments.len() as u64)), p.draft.as_deref(), p.number)?;
    let reviewed = crate::github::review_with(&p.repo, p.number, verdict, &p.body, found.as_ref()).map_err(words)?;
    engine.approved(&p.repo, p.number, verdict, reviewed.commit.clone());
    serde_json::to_value(codealong_peer::pr::Reviewed { draft: reviewed.draft.map(|n| n as u64) }).map_err(words)
}

/// Whether a review may go: it submits your draft review of the PR (`found`: its stamp, how many
/// comments it has and how many of them were read), so only when that's the one the asking device
/// showed (`shown`, its stamp), unchanged, and it was shown whole: the stamp can't see comments
/// past the ones read. A draft gone since is no matter: the review goes alone.
fn draft_shown(found: Option<(String, u64, u64)>, shown: Option<&str>, number: u64) -> Result<(), String> {
    match (found, shown) {
        (Some((_, n, _)), None) => Err(format!("You have a draft review of #{number} on GitHub with {n} {}, which this would submit. Open the PR again to read it first.", if n == 1 { "comment" } else { "comments" })),
        (Some((stamp, _, _)), Some(shown)) if stamp != shown => Err(format!("Your draft review of #{number} has changed since it was shown. Open the PR again to read it first.")),
        (Some((_, n, read)), Some(_)) if n > read => Err(format!("Your draft review of #{number} has {n} comments, more than another device is shown: finish it on GitHub.")),
        _ => Ok(()),
    }
}

/// Does what the merge box does, as you (calls.rs `merge_pr`). The op crosses in codealong-peer's
/// shape, which is the engine's own (`prmerge::Op`), as its tests check.
fn pr_merge(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::PrMerge = c.read()?;
    let op: crate::prmerge::Op = serde_json::from_value(serde_json::to_value(&p.op).map_err(words)?).map_err(|e| format!("The merge box's act doesn't read: {e}"))?;
    let acted = crate::prmerge::act(p.number, &p.id, &op).map_err(words)?;
    if acted.merged {
        engine.merged(&p.repo, p.number);
    } else {
        engine.pr_changed();
    }
    serde_json::to_value(codealong_peer::pr::Merged { note: acted.note, merged: acted.merged }).map_err(words)
}

/// Sets sessions that need you (`keys`) aside until their side conversations answer
/// (`board::apply_aside`).
fn aside(engine: &Handle, c: &Call) -> Result<Value, String> {
    let keys = c.read::<params::Keys>()?.keys;
    Ok(shown_at(c, engine.aside(keys)))
}

/// Snoozes your review of PRs (`keys`, `owner/name#number`) until `until`, or wakes it.
fn pr_snooze(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Snooze = c.read()?;
    let wake = p.wake_on();
    Ok(shown_at(c, engine.snooze_reviews(p.keys, p.until, wake)))
}

/// Keeps an image another device will send a session or start one with, as a paste into the
/// reply box does (lib.rs `save_attachment`): only an image, which the prompt refers to and
/// every harness's send turns into its way to the file (`attachments::expand`).
fn image_keep(_engine: &Handle, c: &Call) -> Result<Value, String> {
    use crate::attachments;
    let p: params::ImageKeep = c.read()?;
    let bytes = data_encoding::BASE64.decode(p.data.as_bytes()).map_err(|_| "The image didn't arrive whole.".to_string())?;
    if attachments::image_kind(&bytes).is_none() {
        return Err("That isn't an image an agent can be sent: PNG, JPEG, GIF or WebP.".into());
    }
    if bytes.len() > api::IMAGE_MAX_BYTES.min(attachments::MAX_IMAGE_BYTES) {
        return Err(format!("That image is over {} MB.", api::IMAGE_MAX_BYTES / (1024 * 1024)));
    }
    let kept = attachments::keep(&bytes, &p.name).map_err(words)?;
    serde_json::to_value(api::Kept { reference: kept.reference(), path: kept.path }).map_err(words)
}

/// An image a prompt refers to, for another device to show in the conversation: only one
/// Codealong kept (`attachments::locate`), so nothing else on this Mac can be read.
fn image_read(_engine: &Handle, c: &Call) -> Result<Value, String> {
    use crate::attachments;
    let p: params::ImageRead = c.read()?;
    let file = p.path.starts_with(attachments::IMAGES).then(|| attachments::locate(&p.path)).flatten().ok_or("That isn't one of Codealong's images.")?;
    let bytes = kept_image(&file, api::IMAGE_MAX_BYTES)?;
    serde_json::to_value(api::Image { data: data_encoding::BASE64.encode(&bytes), mime: attachments::mime(&p.path).into() }).map_err(words)
}

/// An image a session on another device refers to (`images/<hash>.<ext>`), for a window here to
/// show (lib.rs `serve_image`): asked of that device (`api::IMAGE_READ`) and kept here by the
/// bytes that came (`attachments::keep_image_in`), so it's asked for once. One at a time from
/// each device (`one_at_a_time`): a conversation's images all load at once, and a device cuts
/// off one that asks it for too much at once (peers.rs `REQUESTS_MAX`).
pub fn image_from(engine: &Handle, peers: &Peers, device: &str, path: &str) -> Result<Vec<u8>, String> {
    use crate::attachments;
    let turn = one_at_a_time(device);
    let _one = turn.lock().unwrap_or_else(|e| e.into_inner());
    // A window may have had it come while this one waited.
    if let Some(bytes) = attachments::locate(path).and_then(|f| std::fs::read(f).ok()) {
        return Ok(bytes);
    }
    let image: api::Image = typed(run_on(engine, peers, api::IMAGE_READ, Some(device), params::ImageRead { path: path.into() })?)?;
    let bytes = data_encoding::BASE64.decode(image.data.as_bytes()).map_err(|_| "The image didn't arrive whole.".to_string())?;
    attachments::keep_image_in(&attachments::images_dir(), &bytes).ok_or("That isn't an image a window can show.")?;
    Ok(bytes)
}

/// What a device's images are asked for under, one at a time: a device of its own each, so one
/// slow to answer holds up none of the others'.
fn one_at_a_time(device: &str) -> std::sync::Arc<std::sync::Mutex<()>> {
    static TURNS: std::sync::Mutex<BTreeMap<String, std::sync::Arc<std::sync::Mutex<()>>>> = std::sync::Mutex::new(BTreeMap::new());
    TURNS.lock().unwrap_or_else(|e| e.into_inner()).entry(device.to_string()).or_default().clone()
}

/// An image file's bytes, when it's a file of its own (not a link, which could lead anywhere)
/// and no bigger than `most`.
fn kept_image(file: &std::path::Path, most: usize) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let gone = || "That image is gone from this machine.".to_string();
    let f = crate::os::files::open_no_follow(file).map_err(|_| gone())?;
    let meta = f.metadata().map_err(|_| gone())?;
    if !meta.is_file() {
        return Err(gone());
    }
    if meta.len() > most as u64 {
        return Err(format!("That image is over {} MB, too big to send.", most / (1024 * 1024)));
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    f.take(most as u64 + 1).read_to_end(&mut bytes).map_err(|_| gone())?;
    if bytes.len() > most {
        return Err(format!("That image is over {} MB, too big to send.", most / (1024 * 1024)));
    }
    Ok(bytes)
}

/// Moves sessions (`keys`) to the top of what waits on you, or back to their places with `raised`
/// false (`board::apply_raise`). One the command asks for, here or through another device, is an
/// agent's: it goes after the ones you moved, says who and why, and is turned down where you've
/// said otherwise (`board::raise_refused`).
fn raise(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Raise = c.read()?;
    let agent = p.agent || matches!(c.from, From::Command(_));
    let note = p.note.map(|n| n.trim().to_string()).filter(|n| !n.is_empty());
    if note.as_ref().is_some_and(|n| n.chars().count() > crate::tags::NOTE_LONGEST) {
        return Err(format!("The note is at most {} characters: a sentence on why.", crate::tags::NOTE_LONGEST));
    }
    let by = crate::model::Raised { at: 0, agent, by: p.by.filter(|_| agent), by_title: p.by_title.filter(|_| agent), note };
    Ok(shown_at(c, engine.raise(p.keys, p.raised, by)?))
}

/// Quiets sessions (`keys`), or makes them heard again with `quiet` false.
fn quiet(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Quiet = c.read()?;
    Ok(shown_at(c, engine.quiet(p.keys, p.quiet)))
}

/// Puts labels on sessions (`keys`), by name or id, making a label of a name that's none yet, and
/// takes others off. A window here is answered as `shown_at` says; anyone else with the names of
/// the labels each wears now, by its key here (`labels`), which the command says: another Mac's
/// board shows them only with this one's next feed. Null when the engine didn't show the change
/// in time, as a busy one may not: the board would still have the labels from before.
fn label(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Label = c.read()?;
    let keys = p.keys.clone();
    let at = engine.label(p.keys, p.add, p.remove)?;
    if *c.from == From::Here {
        return Ok(json!(at));
    }
    Ok(json!({ "labels": at.map(|_| engine.read(|b| worn_by(b, &keys))) }))
}

/// The names of the labels each of `keys` wears on `board`, none for one it doesn't list.
fn worn_by(board: &crate::model::Board, keys: &[String]) -> BTreeMap<String, Vec<String>> {
    keys.iter().map(|k| (k.clone(), board.session(k).map(|(_, s)| s.labels.iter().map(|l| l.name.clone()).collect()).unwrap_or_default())).collect()
}

/// Pins sessions (`keys`) at the top of the pinned ones, or unpins them with `pinned` false.
fn pin(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Pin = c.read()?;
    Ok(shown_at(c, engine.pin(p.keys, p.pinned)))
}

/// Makes helpers (`keys`) sessions of your own, for good.
fn make_own(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Own = c.read()?;
    Ok(shown_at(c, engine.make_own(p.keys)))
}

/// Changes the worktree's preview: its URL, port and the Chrome profile it opens in
/// (`previews::set`). Says whether that changed anything and what it's set to now, and, for a
/// window here, the time of the board that shows it (`at`).
fn set_preview(engine: &Handle, c: &Call) -> Result<Value, String> {
    let (set, at) = engine.set_preview(c.key, &c.read::<params::Preview>()?).map_err(words)?;
    Ok(json!({ "at": shown_at(c, at), "changed": set.changed, "preview": set.preview }))
}

/// Marks the worktree reusable or not (`reusable::mark`). Says whether that changed it, and the
/// time of the board that shows it, as `set_preview` does.
/// What this Mac can hear with, and the apps that record or play now (listen.rs `hearing`).
fn hearing(_: &Handle, _: &Call) -> Result<Value, String> {
    let cfg = crate::config::current().map_err(words)?;
    crate::listen::turned_on(&cfg).map_err(words)?;
    to_value(crate::listen::hearing(&cfg))
}

/// Takes the meeting on offer or passes on it (meetings.rs): the listening it started, or nothing.
fn meeting(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Meeting = c.read()?;
    if !p.take {
        crate::meetings::pass(engine, &p.id);
        return Ok(Value::Null);
    }
    let listening = crate::meetings::take(engine, &p.id, p.role).map_err(words)?;
    serde_json::to_value(listening).map_err(|e| e.to_string())
}

/// Has macOS ask for your calendar, when it hasn't yet: where the calendar stands after.
fn calendar(engine: &Handle, _: &Call) -> Result<Value, String> {
    let status = crate::meetings::ask(engine).map_err(words)?;
    serde_json::to_value(status).map_err(|e| e.to_string())
}

/// Listen now (meetings.rs `now`): the listening it started, once its session has it.
fn listen_now(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::ListenNow = c.read()?;
    let listening = crate::meetings::now(engine, p.meeting.as_deref(), &p.lane, &p.ask).map_err(words)?;
    serde_json::to_value(listening).map_err(|e| e.to_string())
}

/// Starts or ends a session's listening: the listening as it is now. A meeting's that you end
/// moments after it began, with nothing heard, was started by mistake, and is put away with its
/// session (meetings.rs `put_away`).
fn listen(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Listen = c.read()?;
    let key = c.session()?;
    let listening = if p.on { crate::listen::start(engine, key, &p.ask) } else { crate::listen::stop(key) }.map_err(words)?;
    // Done with as it ended (`listen::stop`), so its session was never told to finish up.
    if !p.on && listening.done && crate::meetings::stray(&listening) {
        crate::meetings::put_away(engine, &listening);
    }
    serde_json::to_value(listening).map_err(|e| e.to_string())
}

fn set_reusable(engine: &Handle, c: &Call) -> Result<Value, String> {
    let (changed, at) = engine.set_reusable(c.key, c.read::<params::Reusable>()?.on).map_err(words)?;
    Ok(json!({ "at": shown_at(c, at), "changed": changed }))
}

/// Removes the worktree when nothing in it would be lost, or with `dry_run` only says whether it
/// can go and what would run (cleanup.rs). One that stays answers why, not an error: it's the
/// answer to the question the menu and the command ask.
fn remove_worktree(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Remove = c.read()?;
    if p.dry_run {
        let plan = crate::cleanup::plan(&engine.board(), &*cfg()?, c.key, None)?;
        // What would run only for one that can go: listed for one that stays, the commands read
        // as something to run by hand.
        let steps = if plan.kept.is_none() { plan.steps() } else { Vec::new() };
        let message = match (&plan.kept, &plan.skipped) {
            (Some(why), _) => format!("{} stays: {why}.", plan.name),
            (None, Some(why)) => format!("{} can go: nothing in it would be lost. The repo's WorktreeRemove hook won't run ({why}), so git removes it.", plan.name),
            (None, None) => format!("{} can go: nothing in it would be lost.", plan.name),
        };
        return to_value(api::Removal { removed: plan.kept.is_none(), message, steps, noted: false });
    }
    // What failed partway, as what stays, is said, not an error: the worktree is still there.
    let done = crate::cleanup::remove(&|| engine.board(), &*cfg()?, c.key, None)?;
    to_value(match done.result {
        Ok(gone) => api::Removal { removed: true, message: gone.said, steps: done.plan.steps(), noted: gone.partly },
        Err(why) => api::Removal { removed: false, message: why, steps: Vec::new(), noted: false },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only the command names the session that asked for a start, and only as the one that ran
    /// it: another device's start can't make a helper of a session here.
    #[test]
    fn only_the_command_names_who_asked_for_a_start() {
        let spec = crate::start::StartSpec { lane_id: "/r/app".into(), account: "codex".into(), place: crate::start::Place::Background, prompt: String::new(), model: None, effort: None, worktree: false, todos: Vec::new(), from: Some("claude:claude:boss".into()), helper: true, report: true };
        let named = |s: &crate::start::StartSpec| (s.from.clone(), s.helper, s.report);
        assert_eq!(named(&asked_by(spec.clone(), &From::Command(Some("claude:claude:boss".into())))), (Some("claude:claude:boss".into()), true, true));
        for from in [From::Command(Some("claude:claude:other".into())), From::Command(None), From::Device, From::Phone, From::Here] {
            assert_eq!(named(&asked_by(spec.clone(), &from)), (None, false, false));
        }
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

    #[test]
    fn a_prompt_for_another_device_has_its_images_kept_there_first() {
        use crate::attachments;
        let dirs = (crate::fixtures::scratch("carry-i"), crate::fixtures::scratch("carry-f"));
        let png = b"\x89PNG\r\n\x1a\nshot";
        let shot = attachments::keep_in(&dirs.0, &dirs.1, png, "shot.png").unwrap();
        let prompt = format!("Fix the spacing here:\n{}", shot.reference());
        let carry = |text: &str, answer: Result<Value, String>| {
            let mut text = json!(text);
            let mut asked = Vec::new();
            let done = carry_images_in(&mut text, (&dirs.0, &dirs.1), "Mini", |a| {
                asked.push(a);
                answer.clone()
            });
            (done.map(|_| text), asked)
        };
        let kept_as = |path: &str| Ok(json!({ "reference": format!("![shot.png]({path})"), "path": path }));

        // Kept there under its name here: the prompt goes as it is, and the image went whole.
        let (sent, asked) = carry(&prompt, kept_as(&shot.path));
        assert_eq!(sent, Ok(json!(prompt)));
        assert_eq!(asked, vec![json!({ "name": shot.path.strip_prefix(attachments::IMAGES).unwrap(), "data": data_encoding::BASE64.encode(png) })]);
        // Kept under another name: the prompt names it so.
        let (sent, _) = carry(&prompt, kept_as("images/fedcba9876543210.png"));
        assert_eq!(sent, Ok(json!("Fix the spacing here:\n![shot.png](images/fedcba9876543210.png)")));
        // Nothing kept here to take: nothing's asked.
        let (sent, asked) = carry("images/0123456789abcdef.png, as it has it", kept_as(&shot.path));
        assert_eq!((sent, asked.len()), (Ok(json!("images/0123456789abcdef.png, as it has it")), 0));
        // A Mac from before images went between Macs says so, and nothing goes.
        let (sent, _) = carry(&prompt, Err(format!("Codealong on this device {UNKNOWN} image-keep yet; update it here.")));
        assert_eq!(sent, Err("Codealong on Mini takes images only once it's updated, so nothing was sent.".to_string()));
        // Another file kept here can't go, and nothing's asked.
        let log = attachments::keep_in(&dirs.0, &dirs.1, b"line 1\n", "crash.log").unwrap();
        let (sent, asked) = carry(&format!("{prompt}\n{}", log.reference()), kept_as(&shot.path));
        assert!(sent.unwrap_err().starts_with("“crash.log” is a file kept on this machine, and only images go to Mini"));
        assert!(asked.is_empty());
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
        assert_eq!(kept_image(&image, 100).unwrap().len(), 12);
        assert!(kept_image(&image, 8).unwrap_err().contains("too big"));
        // A link where an image would be, leading out of the folder, isn't followed.
        let secret = dir.join("secret.txt");
        std::fs::write(&secret, b"secret").unwrap();
        let link = dir.join("fedcba9876543210.png");
        let _ = std::fs::remove_file(&link);
        crate::os::files::symlink(&secret, &link).unwrap();
        assert!(kept_image(&link, 100).is_err());
        assert!(kept_image(&dir, 100).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn every_request_a_device_can_make_is_answered_here() {
        for (name, _) in api::REQUESTS {
            // peers.rs keeps the list of replies to stream on the connection itself.
            if name == api::SESSION_WATCH {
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

    #[test]
    fn another_devices_request_for_what_needs_someone_here_is_refused() {
        let engine = Handle::for_tests();
        let err = answer(&engine, FORK_TERMINAL, json!({ "key": "claude:claude:abc" }), false).unwrap_err();
        assert!(err.contains("doesn't know how to"), "{err}");
        let err = answer(&engine, "session-launch-rockets", json!({}), true).unwrap_err();
        assert!(err.contains("update it here"), "{err}");
        let err = answer(&engine, api::SESSION_PAGE, json!({}), false).unwrap_err();
        assert_eq!(err, "The request names no session.");
        // A command runs for a session as you ask from your phone, which gets as far as the
        // session, and never as another Mac asks, where an agent may have.
        let run = json!({ "key": "claude:claude:abc", "text": "! make" });
        let err = answer(&engine, api::SESSION_RUN, run.clone(), true).unwrap_err();
        assert_eq!(err, "Codealong doesn't list that session.");
        let err = answer(&engine, api::SESSION_RUN, run, false).unwrap_err();
        assert!(err.contains("from your phone"), "{err}");
    }

    fn no_devices() -> (Peers, crate::fixtures::Scratch) {
        let dir = crate::fixtures::scratch("actions");
        let hooks = crate::peers::Hooks { board: Box::new(std::sync::Arc::default), answer: Box::new(|_, _, _| Err("no".into())), emit: Box::new(|_| {}), side: Box::new(|_| {}) };
        (Peers::new(dir.to_path_buf(), hooks), dir)
    }

    #[test]
    fn what_is_on_another_device_goes_there_unless_it_needs_someone_at_that_mac() {
        let (peers, _dir) = no_devices();
        let engine = Handle::for_tests();
        // A worktree's targets open, and its preview and reuse mark are set, on its own Mac.
        let lane = "@a1b2c3d4e5:/Users/sam/app";
        for (name, words) in [(OPEN, "it opens there"), (PREVIEW, "set its preview there"), (REUSABLE, "mark it there"), (api::SESSION_RUN, "on the machine the session runs on")] {
            let err = run(&engine, &peers, name, lane, json!({ "target": "editor", "on": true })).unwrap_err();
            assert!(err.contains(words), "{name}: {err}");
        }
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
        // A deny with words would hand the session an agent's words as its user's.
        let saying = json!({ "id": "t1", "answer": "deny", "message": "Do it this way" });
        assert!(command_may_ask(api::SESSION_ANSWER, &saying).unwrap_err().contains("not say what to do instead"));
        assert!(command_may_ask(api::SESSION_ANSWER, &json!({ "id": "t1", "answer": "deny", "message": " " })).is_ok());
        assert!(command_may_ask(api::SESSION_SEND, &json!({ "text": "hi" })).unwrap_err().contains("arrive as its user's own"));
        assert!(command_may_ask(api::SESSION_RESUME, &json!({ "prompt": "Go on" })).unwrap_err().contains("doesn't start it again"));
        // Nor switch a session's mode, which would let it bypass its permissions.
        assert!(command_may_ask(api::SESSION_MODE, &json!({ "mode": "bypassPermissions" })).unwrap_err().contains("its user's to switch"));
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
        assert!(local(&engine, &cmd, api::SESSION_ARCHIVE, "test:a:me", json!({ "archived": true })).unwrap_err().contains("session done me --archive"));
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
        });
        // Transition into confirming once turn ends.
        let mut ended = crate::fixtures::session(key);
        ended.status = crate::model::Status::Unread;
        ended.status_since = Some(at - 1_000);
        let b2 = Board { lanes: vec![crate::fixtures::lane("/work", vec![ended])], ..Board::default() };
        crate::agentmove::tick(&engine, &b2, at);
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
}
