//! Sessions Codealong runs itself, over the Agent Client Protocol (agentclientprotocol.com):
//! an adapter process per account speaks JSON-RPC on its stdin and stdout, one message a line,
//! and runs any number of sessions. Codex (`codex-acp`) and Claude Code (`claude-agent-acp`)
//! need an adapter, which `codealong install` puts in Codealong's folder; OpenCode (`opencode acp`)
//! and Antigravity (`agy acp`) have one built in. An account's `acp` setting in config.toml runs
//! another command.
//!
//! The adapters keep sessions where their harness always does, under the harness's own id: a
//! Claude Code transcript, a Codex rollout, a row in OpenCode's database. So a hosted session
//! is on the board like any other, read from those records; what this module adds is what only
//! the process knows: that a turn is running, the permission request it waits on, the reply as
//! it streams, and the way to send it a prompt. The engine lays that over the board
//! (`overlay`), and the panel sends and answers through here.
//!
//! The processes are children of Codealong's server (serve.rs), so they end with it, and not with
//! the app, which is only a view of it: quitting the app, or a relaunch that changed only the
//! windows, leaves them running. The sessions Codealong started are remembered (`hosted.json`);
//! sending to one after the server restarts resumes it in a new process. A turn running as the
//! server or its process ends is cut off partway, its agent's own record
//! ending it as stopped: hosted.json notes each turn while it runs (`note_turn`), so a session
//! whose turn is still noted at launch, or whose process ended under it, shows as cut off
//! (`Session::cut_off`) rather than as one stopped on purpose, and is told to carry on
//! (reconnect.rs, autoreview.rs for a review).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

mod forms;
mod handover;
mod install;
mod modelless;
mod options;
mod queue;
mod release;
mod remember;
mod start_mode;
mod steer;
pub use forms::answer_saying;
pub use handover::{any_running, hand_over, take_over, Handed};
pub(crate) use install::package_program;
#[cfg(test)]
pub(crate) use install::TEST_INSTALLED;
pub use install::{adapter_command, install_adapters, refresh_adapters};
use install::{package_stamp, runs_a_package, INSTALLING};
use modelless::{no_model, ready_model, NoModel};
#[cfg(test)]
use modelless::lists_no_model;
pub use options::{switch, switch_mode, Switched};
use options::{active_model, apply_queued_switch, current_option, modes_offered, offered_option, set_config, set_model, tune, with_current};
#[cfg(test)]
use options::can_set_model;
pub use queue::{ack_returned, glance as glance_batched, unqueue, QueueAuthor};
use queue::{flush_queued, HeldPrompt};
pub use release::{can_close, can_hibernate, can_release, cancel_close_when_idle, close, close_when_idle, delete_held, release};
#[cfg(test)]
pub(crate) use release::with_held_running_for_test;
#[cfg(test)]
use remember::{load_remembered_in, note_turn_in, remember_in, remembered_path};
use remember::{hosted_file_of, load_remembered, lock_turn_sync, note_cwd, note_queue, note_queue_locked, note_turn, note_turn_locked, remember, remember_for, sync_turn, Remembered, TurnMark, WHAT};
use start_mode::start_mode;
pub use steer::{can_steer, steer, steer_queued};

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[cfg(test)]
use crate::config;
use crate::config::AccountCfg;
use crate::harness::{Answer, Pending};
#[cfg(test)]
use crate::harness::Switch;
use crate::model::{Harness, QueuedMessage, Session};
#[cfg(test)]
use crate::model::{ModeKind, SessionMode, Status};
use crate::rpc::{self, Failure};
#[cfg(test)]
use crate::store;
use crate::util::{now_ms, truncate};

/// Where an agent's capabilities note that it takes `_session/steering` (`agent`, steer.rs).
const STEERS: &str = "_steering";

/// How long a request other than a prompt may take: starting a session loads the agent's
/// tools and MCP servers, which can take a while.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(90);

/// A turn that was cut off (`Hosted::cut_off`) is still the session's last while its record has no
/// prompt from more than this after it began: the turn's own is written once the session is
/// picked up in the process, which can take a while, and a later one means it went on elsewhere.
const CUT_OFF_PROMPT_MS: i64 = 5 * 60_000;

/// How long a hosted session's harness must stay idle (with no ACP updates) after a running turn's
/// `session/prompt` was written before Codealong concludes the adapter orphaned it and settles it.
const HARNESS_IDLE_GRACE_MS: i64 = 15_000;

/// Managed npm adapter identity affected by the folded autonomous-turn prompt hang (fixed upstream
/// in `0.114.0` via `answersPendingPrompt`). Checked against `initialize`'s `agentInfo` on a
/// managed launch and carried in `Agent::caps` (`FOLDED_PROMPT_CAP`) across server hand-overs.
const FOLDED_PROMPT_AGENT_NAME: &str = "@agentclientprotocol/claude-agent-acp";
const FOLDED_PROMPT_AGENT_VERSION: &str = "0.81.2";
const FOLDED_PROMPT_CAP: &str = "_codealongFoldedPromptRecovery";

/// Brief pause before sending a queued follow-up after reconciling an orphaned prompt via
/// `session/cancel`, so `claude-agent-acp`'s post-resolve `query.interrupt()` finishes first.
const RECONCILE_NEXT_DELAY: Duration = Duration::from_millis(150);

/// What changed, for whoever shows it.
pub enum Change {
    /// A turn started or ended, a permission request came or went, a process started or
    /// ended: the board needs composing again.
    Board,
    /// The reply being written, for a panel showing the session.
    Stream(Stream),
}

/// The reply being written; it goes to other devices watching the session too, so it's in
/// codealong-peer.
pub use codealong_peer::api::Stream;

/// A permission request waiting for an answer, or a form to fill in (`form`), which waits the
/// same way.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Permission {
    /// The JSON-RPC id to answer.
    rpc: Value,
    tool_call: String,
    label: String,
    input: Option<String>,
    /// As offered, in order.
    options: Vec<Offered>,
    /// It's a plan to approve (`is_plan`): `input` is the plan.
    plan: bool,
    /// An answer to it is being written: a second isn't sent with it.
    #[serde(skip)]
    answering: bool,
    /// When it was asked: the session waits on you from then, not from when its turn began, so
    /// a window that answered the call before can tell the next one from it (ahead.ts). Each is
    /// later than the one asked before it, which shows first.
    asked_at: i64,
    /// It's a form its agent asks you to fill in (forms.rs), with no `options`: answered with
    /// your answers to its questions, or declined. `tool_call` is its id (`forms::id_of`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    form: Option<forms::Form>,
}

impl Permission {
    /// Its answer when it's called off, by a Stop or by its agent withdrawing it.
    fn called_off(&self) -> Value {
        match self.form {
            Some(_) => json!({ "action": "cancel" }),
            None => json!({ "outcome": { "outcome": "cancelled" } }),
        }
    }
}

/// One of the answers an agent offers to a permission request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Offered {
    id: String,
    /// ACP's `allow_once`, `allow_always`, `reject_once` or `reject_always`.
    kind: String,
    /// Its words, e.g. "Yes, and use auto mode".
    name: String,
}

/// How a plan to approve reads, as Claude Code's own does in a terminal (`claude::transcript::PLAN`).
const PLAN: &str = "Plan";

/// In-flight or sent recovery for an orphaned `session/prompt`: once `sent` is true, live updates
/// during cancel cleanup and server hand-overs preserve the claim until `prompt_id` settles so
/// Codealong never sends a duplicate `session/cancel` for the same prompt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ReconcileState {
    prompt_id: u64,
    ended_at: i64,
    sent: bool,
}

/// A session Codealong runs, as the process last said.
#[derive(Clone, Debug, Default)]
struct Hosted {
    account: String,
    id: String,
    cwd: String,
    /// Loaded in the account's current process.
    loaded: bool,
    /// Picked up in the account's current process since it started, so its harness may hold it
    /// there even once it isn't `loaded`: after a delete that failed part way, its next goes
    /// there too (`delete_held`).
    held: bool,
    /// Being deleted or closed there (`delete_held`, `release`, `close`): nothing goes to it until
    /// that's over.
    deleting: bool,
    /// Close the session in its ACP adapter once the running turn ends (`close_when_idle`),
    /// freeing its per-session worker while keeping it in `hosted.json`. Cleared on send or
    /// unarchive.
    close_after_turn: bool,
    /// In-flight `session/resume` / `session/load` pickup (`Loading` guard; defers `close_when_idle`).
    loading: usize,
    /// Provisional new `adopt` entry not yet picked up by its adapter (`load` promotes it).
    adopting: bool,
    /// In-flight `cancel()` writing permission cancellations and `session/cancel` (`handover.rs`).
    cancelling: usize,
    running: bool,
    /// The running turn's claim on the prompt it's sending: none between turns.
    turn: Option<Claim>,
    /// The JSON-RPC id of the in-flight `session/prompt` request once written (`run_turn`), for
    /// server hand-over (`acp/handover.rs`).
    prompt_id: Option<u64>,
    /// When the in-flight `session/prompt` RPC was written (`run_turn`), cleared as soon as its
    /// response arrives so delayed pickup and post-turn switches are excluded from recovery.
    prompt_sent_at: Option<i64>,
    /// When the running turn started, or the last one ended.
    since: i64,
    /// When the running turn began or last saw ACP update/permission activity (`reconcile_ended`).
    last_update_at: i64,
    /// Pending or sent recovery for an orphaned `session/prompt` whose harness already ended.
    reconciling: Option<ReconcileState>,
    /// Monotonic `hosted.json` turn-note id (`note_turn`), strictly increasing across `begin`,
    /// queued prompt starts, and `cancel_begin` even within the same millisecond.
    note_seq: i64,
    /// The permission requests waiting for an answer, in the order asked: each waits for its own,
    /// and an agent asks several at once for calls it makes together (claude-agent-acp asks for
    /// each of the parallel reads Claude Code makes). The first is the one shown. Forms to fill
    /// in wait here too (`Permission::form`).
    permissions: Vec<Permission>,
    /// Prompts sent while a turn ran, sent in order once it ends (`acp/queue.rs`).
    queue: Vec<HeldPrompt>,
    /// Monotonic counter bumped on every `queue` mutation/drain so `enqueue_running` never commits
    /// a stale snapshot over a concurrent Stop or exit drain.
    queue_gen: u64,
    /// Queued prompt claimed for the next turn while `ready_model` / `start_request_if` runs,
    /// kept recoverable (and on disk in `hosted.json`) until `session/prompt` is written.
    starting_prompt: Option<queue::StartingPrompt>,
    /// Unsent user prompts returned to the reply box when a turn stopped or failed (`acp/queue.rs`).
    returned: Vec<QueuedMessage>,
    /// Model and effort switches requested while a turn ran, applied once it ends (before any
    /// queued prompt starts its turn). Always None while `running` is false.
    pending_model: Option<String>,
    pending_effort: Option<String>,
    /// Replaying history into the process (`session/load`): its updates aren't news.
    replaying: bool,
    text: String,
    tool: Option<String>,
    /// Why the last turn failed, when it did.
    error: Option<String>,
    /// Its config options as the agent last listed them (`configOptions`), for switching its model.
    options: Value,
    /// Its agent has it on no model, and what to put it on once it can (`modelless.rs`).
    no_model: Option<NoModel>,
    /// It's in hosted.json, which notes its turn while it runs (`note_turn`).
    remembered: bool,
    /// Test-only override for `hosted.json` so unit tests can exercise `note_turn` / `sync_turn`
    /// without touching this Mac's real `hosted.json`.
    #[cfg(test)]
    remembered_file: Option<PathBuf>,
    /// When the turn that was cut off partway began: its process ended while it ran, or the app
    /// did (its turn still noted in hosted.json at launch). None once another begins.
    cut_off: Option<i64>,
    /// When a turn that paused on a permission/form or was intentionally cancelled began: if its
    /// process ends leaving its harness's record open (e.g. a Codex rollout), `overlay` clears
    /// only that turn's inferred `cut_off`, preserving any later genuine cut-off.
    not_cut_off: Option<i64>,
}

/// A turn's claim on its prompt, from when the turn begins (`begin`), or takes the next prompt
/// queued, to when that prompt is written. A Stop before then ends the turn with nothing sent,
/// however long the session takes to be picked up in the process; a Stop after goes to the
/// agent, after the prompt (`rpc::Link::request_if`), and marks the claim cancelled so an adapter
/// exiting before answering `session/prompt` isn't mistaken for an unexpected cut-off.
#[derive(Clone, Debug, Default)]
struct Claim(Arc<AtomicU8>);

impl Claim {
    const WAITING: u8 = 0;
    const SENT: u8 = 1;
    const STOPPED: u8 = 2;
    const CANCELLED: u8 = 3;

    /// A claim whose prompt was already sent before a server hand-over.
    fn already_sent() -> Self {
        Self(Arc::new(AtomicU8::new(Self::SENT)))
    }

    /// A claim that was already sent and intentionally cancelled before a server hand-over.
    fn already_cancelled() -> Self {
        Self(Arc::new(AtomicU8::new(Self::CANCELLED)))
    }

    fn from_waiting(&self, to: u8) -> bool {
        self.0.compare_exchange(Self::WAITING, to, Ordering::SeqCst, Ordering::SeqCst).is_ok()
    }

    /// Takes the claim to write the prompt: false when the turn was stopped first.
    fn send(&self) -> bool {
        self.from_waiting(Self::SENT)
    }

    /// Stops the turn before its prompt is written: false when it has been, or the turn was
    /// stopped already.
    fn stop(&self) -> bool {
        self.from_waiting(Self::STOPPED)
    }

    /// Marks an already-sent turn as intentionally cancelled by the user.
    fn mark_cancelled(&self) {
        let _ = self.0.compare_exchange(Self::SENT, Self::CANCELLED, Ordering::SeqCst, Ordering::SeqCst);
    }

    fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst) == Self::CANCELLED
    }

    fn stopped(&self) -> bool {
        self.0.load(Ordering::SeqCst) == Self::STOPPED
    }

    fn is(&self, other: &Claim) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// One adapter process.
struct Agent {
    account: String,
    /// Its harness and home folder, when known (`agent`), for harness-specific permission rules.
    who: Option<(Harness, PathBuf)>,
    /// Package version stamp when started from Codealong's managed npm adapters (`package_stamp`),
    /// so a server hand-over doesn't keep an outdated npm adapter package across upgrades.
    packages: Option<String>,
    /// The process, which is killed when this goes.
    client: rpc::Client,
    /// Its `agentCapabilities`.
    caps: Mutex<Value>,
}

#[derive(Default)]
struct State {
    agents: HashMap<String, Arc<Agent>>,
    /// By session key.
    sessions: HashMap<String, Hosted>,
    remembered: bool,
}

static STATE: OnceLock<Mutex<State>> = OnceLock::new();
static NOTIFY: OnceLock<Box<dyn Fn(Change) + Send + Sync>> = OnceLock::new();
/// Set while `hand_over()` freezes adapter processes ahead of `exec` (`serve.rs`).
static HANDING_OVER: AtomicBool = AtomicBool::new(false);

fn state() -> std::sync::MutexGuard<'static, State> {
    let m = STATE.get_or_init(|| Mutex::new(State::default()));
    let mut s = m.lock().unwrap_or_else(|e| e.into_inner());
    if !s.remembered {
        s.remembered = true;
        let now = now_ms();
        for r in load_remembered(now) {
            let key = key_of(r.harness, &r.account, &r.id);
            s.sessions.entry(key).or_insert_with(|| r.into_hosted(now));
        }
    }
    s
}

/// Tells the app how to show changes. Called once, at launch.
pub fn init(notify: impl Fn(Change) + Send + Sync + 'static) {
    let _ = NOTIFY.set(Box::new(notify));
}

fn check_not_handing_over() -> Result<()> {
    if HANDING_OVER.load(Ordering::SeqCst) {
        bail!("Codealong is updating its server.");
    }
    Ok(())
}

/// The processes are the server's children: a `codealong` command reading the files, with no
/// server, would take them with it when it exits.
fn in_app() -> Result<()> {
    check_not_handing_over()?;
    if NOTIFY.get().is_none() {
        bail!("Sessions Codealong runs need its server, which isn't running: `codealong server start` starts it.");
    }
    Ok(())
}

fn notify(c: Change) {
    if let Some(f) = NOTIFY.get() {
        f(c);
    }
}

fn key_of(h: Harness, account: &str, id: &str) -> String {
    Session::key_for(h, account, id)
}

// ---- the adapters ----

impl Agent {
    fn failure(&self, method: &str, e: Failure) -> anyhow::Error {
        match e {
            Failure::Timeout => anyhow!("{} didn't answer {method} in time.", self.account),
            Failure::Closed(_) => anyhow!("{}'s agent stopped.", self.account),
            Failure::Refused(e) => anyhow!("{}", e.get("message").and_then(Value::as_str).unwrap_or("error")),
            Failure::Write(e) => e.into(),
        }
    }

    /// Sends a request and waits for its answer; None waits as long as the process lives.
    fn request(&self, method: &str, params: Value, timeout: Option<Duration>) -> Result<Value> {
        self.request_if(method, params, timeout, || true).unwrap_or_else(|| unreachable!("a request that's always wanted is always made"))
    }

    /// As `request`, if `wanted()` says so as it's written (`rpc::Link::request_if`).
    fn request_if(&self, method: &str, params: Value, timeout: Option<Duration>, wanted: impl FnOnce() -> bool) -> Option<Result<Value>> {
        Some(self.client.request_if(method, params, timeout, wanted)?.map_err(|e| self.failure(method, e)))
    }

    /// The protocol's handshake: who's asking and what Codealong lends the agent. It answers
    /// with what it can do.
    fn initialize(&self) -> Result<Value> {
        self.request("initialize", json!({ "protocolVersion": 1, "clientInfo": rpc::client_info(), "clientCapabilities": client_capabilities() }), Some(REQUEST_TIMEOUT))
    }

    fn can(&self, what: &str) -> bool {
        let caps = self.caps.lock().unwrap_or_else(|e| e.into_inner());
        match what {
            "load" => caps.get("loadSession").and_then(Value::as_bool).unwrap_or(false),
            "image" => caps.pointer("/promptCapabilities/image").and_then(Value::as_bool).unwrap_or(false),
            "steer" => caps.get(STEERS).and_then(Value::as_bool).unwrap_or(false),
            "folded_prompt_recovery" => caps.get(FOLDED_PROMPT_CAP).and_then(Value::as_bool).unwrap_or(false),
            other => caps.pointer(&format!("/sessionCapabilities/{other}")).is_some(),
        }
    }

    fn needs_folded_prompt_recovery(&self) -> bool {
        self.packages.is_some() && self.can("folded_prompt_recovery")
    }
}

/// Extracts `agentCapabilities` from an `initialize` answer and records synthetic flags carried
/// with them across server hand-overs (`STEERS`, `FOLDED_PROMPT_CAP`). Any incoming
/// `FOLDED_PROMPT_CAP` key from the adapter is overwritten/removed from the computed identity check.
fn init_caps(init: &Value, managed: bool) -> Value {
    let mut caps = init.get("agentCapabilities").cloned().unwrap_or(Value::Null);
    let steers = init.pointer("/_meta/steering/supported").and_then(Value::as_bool) == Some(true);
    let folded_prompt = managed
        && init.pointer("/agentInfo/name").and_then(Value::as_str) == Some(FOLDED_PROMPT_AGENT_NAME)
        && init.pointer("/agentInfo/version").and_then(Value::as_str) == Some(FOLDED_PROMPT_AGENT_VERSION);
    if !folded_prompt {
        if let Some(c) = caps.as_object_mut() {
            c.remove(FOLDED_PROMPT_CAP);
        }
    }
    if steers || folded_prompt {
        if !caps.is_object() {
            caps = json!({});
        }
        if let Some(c) = caps.as_object_mut() {
            if steers {
                c.insert(STEERS.into(), Value::Bool(true));
            }
            if folded_prompt {
                c.insert(FOLDED_PROMPT_CAP.into(), Value::Bool(true));
            }
        }
    }
    caps
}

/// What Codealong tells an adapter it takes. The agents read and write files and run commands
/// with their own tools. Forms show as questions to answer (forms.rs), which is how the adapters
/// ask their harness's own: without them, claude-agent-acp leaves `AskUserQuestion` out. An
/// adapter goes by what it was told while it runs, so one told otherwise isn't taken over
/// (handover.rs `take_over`).
fn client_capabilities() -> Value {
    json!({ "fs": { "readTextFile": false, "writeTextFile": false }, "terminal": false, "elicitation": { "form": {} } })
}

/// The account's adapter process, started when there isn't one running.
fn agent(a: &AccountCfg) -> Result<Arc<Agent>> {
    if let Some(ag) = running(&a.name) {
        return Ok(ag);
    }
    a.ensure_on()?;
    // An install under way (`refresh_adapters` at launch) finishes before one of the packages
    // is looked for, since npm may not have written it yet, and none starts until it has answered.
    let managed = runs_a_package(a);
    let _installing = managed.then(|| INSTALLING.read().unwrap_or_else(|e| e.into_inner()));
    let (command, env) = adapter_command(a).map_err(|e| anyhow!(e))?;
    // Through a shell, so an account's command may set variables the way it does in a terminal.
    let mut cmd = Command::new(crate::procs::sh()?);
    cmd.args(["-c", &format!("exec {command}")]).envs(env).env("PATH", adapter_path()).current_dir(crate::util::home());
    let ag = connect_as(&a.name, Some((Harness::from_config(&a.harness), a.home_path())), managed.then(package_stamp), cmd, log_file(&a.name)).with_context(|| format!("Couldn't start {}'s agent ({command}).", a.name))?;
    let init = match ag.initialize() {
        Ok(v) => v,
        // Its process is killed as `ag` goes, here and below.
        Err(e) => bail!("{}'s agent didn't start ({e:#}). Its log: {}", a.name, crate::util::tilde(&log_path(&a.name))),
    };
    *ag.caps.lock().unwrap_or_else(|e| e.into_inner()) = init_caps(&init, managed);
    keep_agent(&a.name, ag).map_err(|e| anyhow!("{e} Its log: {}", crate::util::tilde(&log_path(&a.name))))
}

/// The account's process, if it has one that's still running. One whose output has ended is
/// let go here, if its end hasn't been heard yet (`stopped`), so the next use starts another.
fn running(account: &str) -> Option<Arc<Agent>> {
    let changed = {
        let mut st = state();
        match st.agents.get(account) {
            Some(ag) if !ag.client.is_closed() => return Some(ag.clone()),
            Some(_) => let_go(&mut st, account),
            None => return None,
        }
    };
    for key in changed { note_queue(&key); }
    notify(Change::Board);
    None
}

/// Whether the account has a process that's running.
fn alive(st: &State, account: &str) -> bool {
    st.agents.get(account).is_some_and(|a| !a.client.is_closed())
}

/// Makes `ag` the account's process, and returns the account's process: another start may have
/// beaten this one to it, and the first one in stays while it runs. One that stopped as it started
/// isn't kept, or the account's sessions would be sent to a process that's gone until the app
/// restarts. Whichever way, its end is heard as the account's (`stopped`) only once it's kept:
/// it's checked under the lock that end takes.
fn keep_agent(account: &str, ag: Arc<Agent>) -> Result<Arc<Agent>> {
    let (kept, ended, changed) = {
        let mut st = state();
        let (ended, changed) = match st.agents.get(account) {
            Some(existing) if !existing.client.is_closed() => return Ok(existing.clone()),
            Some(_) => (true, let_go(&mut st, account)),
            None => (false, Vec::new()),
        };
        if ag.client.is_closed() {
            (Err(anyhow!("{account}'s agent stopped as it started.")), ended, changed)
        } else {
            st.agents.insert(account.to_string(), ag.clone());
            (Ok(ag), ended, changed)
        }
    };
    for key in changed { note_queue(&key); }
    if ended {
        notify(Change::Board);
    }
    kept
}

/// Starts an account's adapter process, with its stderr in `log`. What it writes that isn't an
/// answer is heard on its client's thread (`hear`), and so is its end (`stopped`).
#[cfg(test)]
fn connect(account: &str, cmd: Command, log: std::fs::File) -> std::io::Result<Arc<Agent>> {
    connect_as(account, None, None, cmd, log)
}

fn connect_as(account: &str, who: Option<(Harness, PathBuf)>, packages: Option<String>, cmd: Command, log: std::fs::File) -> std::io::Result<Arc<Agent>> {
    let of = account.to_string();
    let client = rpc::Client::spawn(cmd, rpc::Stderr::Log(log), rpc::Wire::JsonRpc2, move |link, heard| match heard {
        rpc::Heard::Line(msg) => hear(&of, link, msg),
        rpc::Heard::Closed(_) => stopped(&of, link),
    })?;
    Ok(Arc::new(Agent { account: account.to_string(), who, packages, client, caps: Mutex::new(Value::Null) }))
}

/// The login shell's PATH, and where OpenCode's installer puts it, which only an interactive
/// shell adds.
fn adapter_path() -> String {
    // Joined as the OS joins a PATH: with `;` on Windows, which Git Bash turns into its own.
    let mut dirs: Vec<PathBuf> = std::env::split_paths(crate::procs::user_path()).collect();
    dirs.push(crate::util::home().join(".opencode").join("bin"));
    std::env::join_paths(dirs).map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| crate::procs::user_path().to_string())
}

/// An account's adapter log. Tests start agents for made-up accounts, and each left an empty
/// `acp-<account>.log` in your logs folder (2026-12-01): theirs go in a folder of their own.
fn log_path(account: &str) -> PathBuf {
    let dir = if crate::os::in_tests() { std::env::temp_dir().join(format!("codealong-acp-logs-{}", std::process::id())) } else { crate::config::logs_dir() };
    dir.join(format!("acp-{account}.log"))
}

fn log_file(account: &str) -> std::fs::File {
    let path = log_path(account);
    let _ = std::fs::create_dir_all(path.parent().unwrap_or(Path::new("/tmp")));
    std::fs::OpenOptions::new().create(true).append(true).open(&path).or_else(|_| std::fs::File::create("/dev/null")).expect("/dev/null opens")
}

/// A message from an account's process that isn't the answer to a request of Codealong's.
fn hear(account: &str, link: &rpc::Link, msg: &Value) {
    let method = msg.get("method").and_then(Value::as_str);
    match (method, msg.get("id")) {
        (Some("session/update"), _) => on_update(account, link, msg.get("params").unwrap_or(&Value::Null)),
        (Some("session/request_permission"), Some(id)) => on_permission(account, link, id.clone(), msg.get("params").unwrap_or(&Value::Null)),
        (Some("elicitation/create"), Some(id)) => on_form(account, link, id.clone(), msg.get("params").unwrap_or(&Value::Null)),
        (Some("$/cancel_request"), None) => on_withdrawn(account, link, msg.pointer("/params/requestId").unwrap_or(&Value::Null)),
        (Some(_), Some(id)) => {
            // Files and terminals are the agents' own; nothing else was offered.
            let _ = link.refuse(id, -32601, "Codealong doesn't offer that.");
        }
        _ => {}
    }
}

/// Whether `link` is the account's process. One that another start beat to it (`agent`) is let
/// go, and nothing it says or does as it goes is about the sessions of the one that stayed.
fn current(st: &State, account: &str, link: &rpc::Link) -> bool {
    st.agents.get(account).is_some_and(|a| std::ptr::eq::<rpc::Link>(&*a.client, link))
}

/// An account's process ended. Its requests have failed (the client fails them first), and its
/// sessions stop until they're sent to again.
fn stopped(account: &str, link: &rpc::Link) {
    let changed = {
        let mut st = state();
        if !current(&st, account, link) {
            return;
        }
        let_go(&mut st, account)
    };
    for key in changed { note_queue(&key); }
    notify(Change::Board);
}

/// Forgets the account's process, which has ended, and stops what its sessions were doing in it.
/// Returns the keys whose queued/returned prompts changed so callers can persist them off-lock.
fn let_go(st: &mut State, account: &str) -> Vec<String> {
    st.agents.remove(account);
    let mut changed = Vec::new();
    for (key, h) in st.sessions.iter_mut().filter(|(_, h)| h.account == account && (h.loaded || h.held)) {
        h.loaded = false;
        h.held = false;
        h.close_after_turn = false;
        let waiting = !h.permissions.is_empty();
        let mut stopped_before_send = false;
        if h.running {
            let now = now_ms();
            if let Some(turn) = h.turn.take() {
                if turn.stop() {
                    stopped_before_send = true;
                } else if !waiting && !turn.is_cancelled() {
                    (h.cut_off, h.not_cut_off) = (Some(h.since), None);
                } else {
                    h.not_cut_off = Some(h.not_cut_off.map_or(now, |was| was.max(now)));
                }
            }
            h.prompt_id = None;
            h.prompt_sent_at = None;
            h.reconciling = None;
            h.running = false;
            h.since = now;
            h.error = Some("Its agent stopped.".into());
        }
        h.permissions.clear();
        let queue_changed = if stopped_before_send {
            queue::return_all(h).0
        } else {
            // `turn.stop()` failed so `run_turn_loop` already passed `Claim::send()`: leave a
            // claim-owned `starting_prompt` for `resolve_starting_sent` / `resolve_starting_failed`
            // so write failure still recovers it and write success clears `in_flight` on disk.
            if h.starting_prompt.as_ref().is_some_and(|sp| sp.claim.is_none()) {
                h.starting_prompt = None;
            }
            queue::return_waiting(h).0
        };
        if queue_changed {
            changed.push(key.clone());
        }
        h.pending_model = None;
        h.pending_effort = None;
    }
    changed
}

/// The key of the session a message from the account's process `link` is about; none from a
/// process that isn't the account's (`current`).
fn session_key(account: &str, link: &rpc::Link, params: &Value) -> Option<String> {
    let id = params.get("sessionId").and_then(Value::as_str)?;
    let st = state();
    if !current(&st, account, link) {
        return None;
    }
    st.sessions.iter().find(|(_, h)| h.account == account && h.id == id).map(|(k, _)| k.clone())
}

fn on_update(account: &str, link: &rpc::Link, params: &Value) {
    let Some(key) = session_key(account, link, params) else { return };
    let u = params.get("update").unwrap_or(&Value::Null);
    let kind = u.get("sessionUpdate").and_then(Value::as_str).unwrap_or("");
    let stream = {
        let mut st = state();
        let Some(h) = st.sessions.get_mut(&key) else { return };
        if h.replaying {
            return;
        }
        h.last_update_at = now_ms();
        if matches!(kind, "agent_message_chunk" | "agent_thought_chunk" | "tool_call" | "tool_call_update" | "plan")
            && h.reconciling.is_some_and(|r| !r.sent)
        {
            h.reconciling = None;
        }
        // Its options as the agent changes them itself: claude-agent-acp switches the mode as a
        // plan is approved ("Yes, and use auto mode"), or from auto when the model doesn't take it.
        let options = match kind {
            "config_option_update" => u.get("configOptions").cloned(),
            "current_mode_update" => u.get("currentModeId").and_then(Value::as_str).and_then(|m| with_current(&h.options, "mode", m)),
            _ => None,
        };
        if let Some(options) = options {
            h.options = options;
            drop(st);
            notify(Change::Board);
            return;
        }
        match kind {
            "agent_message_chunk" => {
                if let Some(t) = u.pointer("/content/text").and_then(Value::as_str) {
                    h.text.push_str(t);
                }
            }
            "tool_call" | "tool_call_update" => {
                h.text.clear();
                let status = u.get("status").and_then(Value::as_str);
                if matches!(status, Some("completed") | Some("failed")) {
                    h.tool = None;
                } else if let Some(title) = u.get("title").and_then(Value::as_str) {
                    h.tool = Some(truncate(&one_line(title), 120));
                }
            }
            _ => return,
        }
        Stream { key: key.clone(), text: h.text.clone(), tool: h.tool.clone() }
    };
    notify(Change::Stream(stream));
}

/// A tool call's title on one line, all of it and as it's written: `util::one_line` keeps only
/// a text's first line, and takes Markdown's links and bold out of it.
fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn on_permission(account: &str, link: &rpc::Link, rpc: Value, params: &Value) {
    let Some(key) = session_key(account, link, params) else {
        let _ = link.respond(&rpc, json!({ "outcome": { "outcome": "cancelled" } }));
        return;
    };
    let call = params.get("toolCall").unwrap_or(&Value::Null);
    let title = call.get("title").and_then(Value::as_str).unwrap_or("A tool call");
    let name = call.get("name").and_then(Value::as_str).or_else(|| call.pointer("/_meta/claudeCode/toolName").and_then(Value::as_str));
    let raw = call.get("rawInput").filter(|v| !v.is_null() && v.as_object().map_or(true, |o| !o.is_empty()));
    let input = raw.map(|v| match v.get("command").or_else(|| v.get("CommandLine")).and_then(Value::as_str) {
        Some(cmd) => cmd.to_string(),
        None => serde_json::to_string_pretty(v).unwrap_or_default(),
    });
    let label = match name {
        Some(n) if n != title => format!("{n} · `{}`", truncate(&one_line(title), 100)),
        _ => truncate(&one_line(title), 110),
    };
    let options = offered(params);
    let tool_call = call.get("toolCallId").and_then(Value::as_str).unwrap_or("").to_string();
    // A plan reads as itself, all of it, as a terminal session's does: it's what you approve.
    let plan = is_plan(call);
    if !plan {
        if let Some(opt) = options.iter().find(|o| o.kind == "allow_once") {
            let check = {
                let st = state();
                match (st.agents.get(account), st.sessions.get(&key)) {
                    (Some(ag), Some(h)) if std::ptr::eq::<rpc::Link>(&*ag.client, link) => {
                        ag.who.clone().map(|(harness, home)| (harness, home, current_option(&h.options, "mode")))
                    }
                    _ => None,
                }
            };
            if let Some((harness, home, mode)) = check {
                if crate::harness::adapter(harness).acp_auto_allows(&home, mode.as_deref(), call) {
                    let _ = link.respond(&rpc, json!({ "outcome": { "outcome": "selected", "optionId": opt.id } }));
                    return;
                }
            }
        }
    }
    let (label, input) = match raw.and_then(|v| v.get("plan")).and_then(Value::as_str).filter(|p| plan && !p.trim().is_empty()) {
        Some(text) => (PLAN.to_string(), Some(text.to_string())),
        None if plan => (PLAN.to_string(), input.map(|i| crate::transcript::clip_input(&i))),
        None => (label, input.map(|i| crate::transcript::clip_input(&i))),
    };
    let began = {
        let mut st = state();
        let Some(h) = st.sessions.get_mut(&key) else { return };
        // After the one before it, in the same millisecond too: it shows once that's answered.
        let asked_at = h.permissions.last().map_or(0, |p| p.asked_at + 1).max(now_ms());
        h.last_update_at = asked_at;
        if h.reconciling.is_some_and(|r| !r.sent) { h.reconciling = None; }
        h.permissions.push(Permission { rpc, tool_call, label, input, options, plan, answering: false, asked_at, form: None });
        h.running.then_some(h.since)
    };
    if let Some(b) = began {
        sync_turn(&key, b);
    }
    notify(Change::Board);
}

/// A form the agent asks you to fill in (forms.rs), which waits as a permission request does.
/// One Codealong can't show (a link to open, a field of a kind it can't ask for) is cancelled,
/// and its agent goes on without it.
fn on_form(account: &str, link: &rpc::Link, rpc: Value, params: &Value) {
    let cancel = json!({ "action": "cancel" });
    let Some(key) = session_key(account, link, params) else {
        let _ = link.respond(&rpc, cancel);
        return;
    };
    let form = match forms::read(params) {
        Ok(form) => form,
        Err(why) => {
            eprintln!("{account}'s agent asked {key} for a form Codealong can't show: {why}.");
            let _ = link.respond(&rpc, cancel);
            return;
        }
    };
    let began = {
        let mut st = state();
        let Some(h) = st.sessions.get_mut(&key) else { return };
        let asked_at = h.permissions.last().map_or(0, |p| p.asked_at + 1).max(now_ms());
        h.last_update_at = asked_at;
        if h.reconciling.is_some_and(|r| !r.sent) { h.reconciling = None; }
        let (tool_call, label, input) = (forms::id_of(&rpc), form.label(), form.says());
        h.permissions.push(Permission { rpc, tool_call, label, input, options: Vec::new(), plan: false, answering: false, asked_at, form: Some(form) });
        h.running.then_some(h.since)
    };
    if let Some(b) = began {
        sync_turn(&key, b);
    }
    notify(Change::Board);
}

/// The agent withdrew a request of its own (`$/cancel_request`, as the ACP SDK sends it when the
/// call it asked about is aborted): it no longer waits on that answer, so the request goes, and
/// is answered as cancelled, since JSON-RPC answers every request.
fn on_withdrawn(account: &str, link: &rpc::Link, rpc: &Value) {
    let (withdrawn, sync) = {
        let mut st = state();
        if !current(&st, account, link) {
            return;
        }
        let Some((key, h)) = st.sessions.iter_mut().find(|(_, h)| h.account == account && h.permissions.iter().any(|p| &p.rpc == rpc)) else { return };
        let Some(at) = h.permissions.iter().position(|p| &p.rpc == rpc) else { return };
        let withdrawn = h.permissions.remove(at);
        h.last_update_at = now_ms();
        let sync = h.running.then(|| (key.clone(), h.since));
        (withdrawn, sync)
    };
    if let Some((key, b)) = sync {
        sync_turn(&key, b);
    }
    let _ = link.respond(rpc, withdrawn.called_off());
    notify(Change::Board);
}

/// The answers a permission request offers, in order.
fn offered(params: &Value) -> Vec<Offered> {
    let Some(os) = params.get("options").and_then(Value::as_array) else { return Vec::new() };
    os.iter().filter_map(|o| Some(Offered { id: o.get("optionId")?.as_str()?.to_string(), kind: o.get("kind")?.as_str()?.to_string(), name: o.get("name").and_then(Value::as_str).unwrap_or("").to_string() })).collect()
}

/// Whether a permission request is a plan to approve: a call that switches the session's mode
/// (ACP's tool kind `switch_mode`), its plan in `rawInput.plan`. claude-agent-acp asks so for
/// Claude Code's `ExitPlanMode` (0.81.2: title "Approve Plan"), codex-acp for a plan to implement
/// (1.13.1: "Implement this plan?").
fn is_plan(call: &Value) -> bool {
    call.get("kind").and_then(Value::as_str) == Some("switch_mode")
}

/// Whether one of a plan's answers starts the session over from the plan alone, its
/// conversation cleared: claude-agent-acp 0.81.2 offers that first among the answers that allow
/// from now on, `exit-plan-clear-auto`, `-bypass` or `-accept-edits`, "Yes, clear context (12%
/// used) and use auto mode", as Claude Code's terminal does with `showClearContextOnPlanAccept`
/// set. No window says an answer does that, so none of them picks it.
fn clears_context(o: &Offered) -> bool {
    o.id.contains("clear") || o.name.to_lowercase().contains("clear context")
}

/// The answer to give `p` for `answer`, and no other, or why there's none. Allow is the agent's
/// answer that allows the call once and Deny the one that refuses it once, never those that keep
/// for calls like it. Always is the first that allows from now on; for a plan, that's the first
/// that goes on with the session's conversation, in a mode that asks less (claude-agent-acp:
/// auto, or bypassing permissions when the session did before it planned, else accepting
/// edits), while Allow goes on asking ("Yes, manually approve edits") and Deny keeps it planning,
/// ending the turn ("No, keep planning").
fn pick(p: &Permission, answer: Answer) -> std::result::Result<&Offered, &'static str> {
    let kind = match answer {
        Answer::Allow => "allow_once",
        Answer::Always => "allow_always",
        Answer::Deny => "reject_once",
    };
    let offered = |kind: &str| p.options.iter().find(|o| o.kind == kind && !(p.plan && clears_context(o)));
    offered(kind).ok_or(match answer {
        Answer::Allow if offered("allow_always").is_some() => "Its agent offers no way to allow this just once, only from now on: Always does that.",
        Answer::Allow => "Its agent offers no way to allow this.",
        Answer::Always => "Its agent offers no way to allow this from now on.",
        Answer::Deny => "Its agent offers no way to deny this just once.",
    })
}

// ---- what the app does ----

/// The parameters a session starts, resumes, loads or forks with: when the agent takes
/// `additionalDirectories` (claude-agent-acp offers `sessionCapabilities.additionalDirectories`),
/// Codealong's attachments folders go with the session so the agent can read attached files
/// without asking.
fn session_params(ag: &Agent, cwd: &Path, id: Option<&str>) -> Value {
    let mut params = match id {
        Some(id) => json!({ "sessionId": id, "cwd": cwd, "mcpServers": [] }),
        None => json!({ "cwd": cwd, "mcpServers": [] }),
    };
    if ag.can("additionalDirectories") {
        params["additionalDirectories"] = json!([crate::attachments::images_dir(), crate::attachments::files_dir()]);
    }
    params
}

/// The content blocks `session/prompt` sends for `text`: kept images on disk go as ACP `image`
/// blocks when the agent takes them, taken out of the text so the agent doesn't also see their
/// paths, and other attachments stay in the text as paths.
fn prompt_blocks_in(text: &str, can_image: bool, images: &Path, files: &Path) -> Value {
    if !can_image {
        return json!([{ "type": "text", "text": crate::attachments::expand_in(text, images, files, crate::attachments::Style::Path) }]);
    }
    let (prose, read) = crate::attachments::read_images_in(text, images, files, crate::attachments::Style::Path);
    let mut blocks = Vec::new();
    if !prose.is_empty() || read.is_empty() {
        blocks.push(json!({ "type": "text", "text": prose }));
    }
    for (_, mime, data) in read {
        blocks.push(json!({ "type": "image", "mimeType": mime, "data": data }));
    }
    Value::Array(blocks)
}

/// Starts a session in `cwd` on `prompt` and returns its key. The turn runs on; the board shows it.
pub fn start(a: &AccountCfg, cwd: &Path, prompt: &str, model: Option<&str>, effort: Option<&str>) -> Result<String> {
    in_app()?;
    let harness = Harness::from_config(&a.harness);
    let ag = agent(a)?;
    let r = ag.request("session/new", session_params(&ag, cwd, None), Some(REQUEST_TIMEOUT))?;
    let id = r.get("sessionId").and_then(Value::as_str).ok_or_else(|| anyhow!("{}'s agent made no session.", a.name))?.to_string();
    let r = start_mode(&ag, &id, r)?;
    let options = tune(&ag, &id, &r, model, effort)?;
    let key = key_of(harness, &a.name, &id);
    let cwd_s = cwd.to_string_lossy().into_owned();
    remember(Remembered::new(harness, a.name.clone(), id.clone(), cwd_s.clone()));
    let mut hosted = Hosted { account: a.name.clone(), id, cwd: cwd_s, loaded: true, held: true, no_model: no_model(&options, model), options, remembered: true, ..Default::default() };
    let turn = (!prompt.trim().is_empty()).then(|| begin(&mut hosted));
    state().sessions.insert(key.clone(), hosted);
    if let Some(turn) = turn {
        run_turn(ag, key.clone(), prompt.to_string(), turn);
    }
    notify(Change::Board);
    Ok(key)
}

/// Takes on session `id`, which its harness's command line or app ran, and runs it from now on as
/// one Codealong started (`start::resume` in Codealong): loaded in the account's process from its
/// harness's record of it, on `model` and `effort` where the agent offers them, and on `prompt`
/// when there's one. Returns its key, the session's own: the ACP session is the harness's.
pub fn adopt(a: &AccountCfg, id: &str, cwd: &Path, prompt: &str, model: Option<&str>, effort: Option<&str>) -> Result<String> {
    adopt_status(a, id, cwd, prompt, model, effort).map_err(|(e, _)| e)
}

/// Like `adopt`, but on error also reports whether the session was already picked up or claimed by
/// another send (`true`) so callers like `Claude::move_to_codealong` keep the target transcript.
pub(crate) fn adopt_status(a: &AccountCfg, id: &str, cwd: &Path, prompt: &str, model: Option<&str>, effort: Option<&str>) -> std::result::Result<String, (anyhow::Error, bool)> {
    adopt_inner(a, id, cwd, prompt, model, effort, #[cfg(test)] None)
}

fn adopt_inner(
    a: &AccountCfg, id: &str, cwd: &Path, prompt: &str, model: Option<&str>, effort: Option<&str>,
    #[cfg(test)] remembered_file: Option<PathBuf>,
) -> std::result::Result<String, (anyhow::Error, bool)> {
    if let Err(e) = in_app() { return Err((e, false)); }
    let harness = Harness::from_config(&a.harness);
    let key = key_of(harness, &a.name, id);
    let cwd_s = cwd.to_string_lossy().into_owned();
    let prompted = !prompt.trim().is_empty();
    let (had_prior, was, turn) = {
        let mut st = state();
        if let Some(h) = st.sessions.get_mut(&key) {
            if h.deleting { return Err((anyhow!("It's being archived."), true)); }
            if h.running || h.loading > 0 { return Err((anyhow!("It's already starting in Codealong."), true)); }
            let was = (h.since, h.error.clone(), h.cut_off, h.not_cut_off);
            h.loading += 1;
            (true, was, prompted.then(|| begin(h)))
        } else {
            let mut hosted = Hosted {
                account: a.name.clone(), id: id.to_string(), cwd: cwd_s.clone(), loading: 1, adopting: true,
                #[cfg(test)] remembered_file,
                ..Default::default()
            };
            let was = (hosted.since, hosted.error.clone(), hosted.cut_off, hosted.not_cut_off);
            let turn = prompted.then(|| begin(&mut hosted));
            st.sessions.insert(key.clone(), hosted);
            (false, was, turn)
        }
    };
    let _loading = Loading(&key);
    let ag = match agent(a) {
        Ok(ag) => ag,
        Err(e) => { let kept = rollback_adopt(&key, had_prior, turn.as_ref(), was, &e); return Err((e, kept)); }
    };
    if turn.as_ref().is_some_and(Claim::stopped) {
        let e = anyhow!("Stopped before it was sent.");
        let kept = rollback_adopt(&key, had_prior, turn.as_ref(), was, &e);
        return Err((e, kept));
    }
    let loaded = match load(&ag, &key, id, &cwd_s) {
        Ok(r) => r,
        Err(e) => { let kept = rollback_adopt(&key, had_prior, turn.as_ref(), was, &e); return Err((e, kept)); }
    };
    if turn.as_ref().is_some_and(Claim::stopped) { return Err((anyhow!("Stopped before it was sent."), true)); }
    let options = match tune(&ag, id, &loaded, model, effort) {
        Ok(o) => o,
        Err(e) => {
            if let Some(turn) = &turn { abandon(&key, turn, was, &e); }
            return Err((e, true));
        }
    };
    let no_model = no_model(&options, model);
    set(&key, |h| (h.options, h.no_model) = (options, no_model));
    drop(_loading);
    if let Some(turn) = turn { run_turn(ag, key.clone(), prompt.to_string(), turn); }
    notify(Change::Board);
    Ok(key)
}

/// Rolls back an unpicked-up `adopt_inner` only when this adoption still exclusively owns its
/// provisional entry; otherwise abandons this turn (preserving prior state, post-pickup ownership,
/// and any queued-prompt error). Returns whether the entry remains owned/tracked.
fn rollback_adopt(key: &str, had_prior: bool, turn: Option<&Claim>, was: (i64, Option<String>, Option<i64>, Option<i64>), e: &anyhow::Error) -> bool {
    let keep = {
        let mut st = state();
        let Some(h) = st.sessions.get(key) else { return false };
        let mine_only = !had_prior && !h.held && h.adopting && h.loading == 1 && h.permissions.is_empty() && h.queue.is_empty()
            && match (h.turn.as_ref(), turn) { (None, _) => !h.running, (Some(c), Some(m)) => c.is(m), (Some(_), None) => false };
        if mine_only { st.sessions.remove(key); false } else { true }
    };
    if keep { if let Some(turn) = turn { abandon(key, turn, was, e); } } else { notify(Change::Board); }
    keep
}

/// Forks session `id` into a new one Codealong runs (`session/fork`): a copy of its
/// conversation that goes on in `cwd`, on `prompt` when there's one. Returns the copy's key.
/// With `through`, the copy goes only as far as that message of the agent's, and everything after
/// it is left out (`fork_point`).
pub fn fork(a: &AccountCfg, id: &str, cwd: &Path, prompt: &str, through: Option<&str>) -> Result<String> {
    in_app()?;
    let harness = Harness::from_config(&a.harness);
    let ag = agent(a)?;
    if !ag.can("fork") {
        bail!("{}'s agent can't fork a session.", a.name);
    }
    let mut params = session_params(&ag, cwd, Some(id));
    if let Some(message) = through {
        params["_meta"] = fork_point(message);
    }
    let r = ag.request("session/fork", params, Some(REQUEST_TIMEOUT))?;
    let copy = r.get("sessionId").and_then(Value::as_str).ok_or_else(|| anyhow!("{}'s agent made no copy.", a.name))?.to_string();
    let key = key_of(harness, &a.name, &copy);
    let cwd_s = cwd.to_string_lossy().into_owned();
    remember(Remembered::new(harness, a.name.clone(), copy.clone(), cwd_s.clone()));
    // codex-acp lets go of the thread once it's copied (1.13.1), so the first prompt picks it up
    // again as it would a session from before the process started.
    state().sessions.insert(key.clone(), Hosted { account: a.name.clone(), id: copy, cwd: cwd_s, loaded: false, remembered: true, ..Default::default() });
    let text = prompt.trim();
    if !text.is_empty() {
        send(a, &key, text, None)?;
    }
    notify(Change::Board);
    Ok(key)
}

/// The `_meta` that has a `session/fork` copy only as far as `message`. ACP has no word for where
/// a fork ends; both adapters take the one JetBrains' AIR sends (claude-agent-acp 0.81.2's
/// `fork-session.js` `forkPoint`, codex-acp 1.13.1's `readAirForkPoint`). claude-agent-acp
/// finds the assistant message by its API id (`message.id`) and copies the transcript through
/// its last line (the SDK's `forkSession` `upToMessageId`); codex-acp finds the turn holding an
/// item with that id and copies through the turn (`thread/fork` `lastTurnId`). Each refuses an
/// id it doesn't find.
fn fork_point(message: &str) -> Value {
    json!({ "jetbrains": { "air": { "fork": { "version": 1, "messageId": message } } } })
}

/// Whether `pid` is a process one of the adapters started: claude-agent-acp runs a `claude` for
/// each session it holds, which lists itself among the account's sessions (`sessions/<pid>.json`)
/// and runs the account's hooks, Codealong's permission hook among them. What it asks comes
/// through its adapter (`on_permission`), so the hook's copy of a request isn't one to hold.
pub fn runs(pid: u32) -> bool {
    let adapters: Vec<u32> = state().agents.values().map(|a| a.client.pid()).collect();
    started_by_adapter(pid, &adapters, crate::procs::parent_and_name)
}

/// `runs`, with `parent_and_name` the process table. Its parent is the adapter's process: on
/// macOS and Linux the one Codealong started, its shell having become the adapter (`exec`); on
/// Windows one under the Git Bash Codealong started it through (`procs::sh`), its bash alone or
/// that and its launcher. So above the parent only bash comes, the one Codealong started last,
/// and a `claude` started from the shell of a session an adapter runs, or by that session, isn't
/// the adapter's.
fn started_by_adapter(pid: u32, adapters: &[u32], parent_and_name: impl Fn(u32) -> Option<(u32, String)>) -> bool {
    let Some((parent, _)) = parent_and_name(pid) else { return false };
    if adapters.contains(&parent) {
        return true;
    }
    let mut at = parent;
    for _ in 0..2 {
        let Some((up, _)) = parent_and_name(at) else { return false };
        if parent_and_name(up).is_none_or(|(_, name)| name != "bash") {
            return false;
        }
        if adapters.contains(&up) {
            return true;
        }
        at = up;
    }
    false
}

/// Whether Codealong runs this session (or ran it, and can again).
pub fn hosts(key: &str) -> bool {
    state().sessions.contains_key(key)
}

/// Whether a session Codealong runs is in a turn: running one, or waiting on its user to allow a
/// call. The board's status lags behind this, and says a session that waits isn't taking a turn.
pub fn in_turn(key: &str) -> bool {
    state().sessions.get(key).is_some_and(|h| h.running || !h.permissions.is_empty())
}

/// Whether Codealong's ACP host holds authoritative turn state for `key` (an active or finished
/// turn, pending permission/form, queued/returned prompts, streamed output, error, or cut-off),
/// so a harness reader keeps the session on the board even before its own record writes a turn.
pub fn has_turn(key: &str) -> bool {
    state().sessions.get(key).is_some_and(|h| {
        h.running
            || h.since > 0
            || !h.permissions.is_empty()
            || !h.queue.is_empty()
            || h.starting_prompt.is_some()
            || !h.returned.is_empty()
            || !h.text.is_empty()
            || h.tool.is_some()
            || h.error.is_some()
            || h.cut_off.is_some()
    })
}

/// Sends a prompt to a session Codealong runs. Says what happened, and when queued behind a
/// running turn, the id `Session::queued` lists it under.
pub fn send(a: &AccountCfg, key: &str, text: &str, fallback: Option<&Path>) -> Result<crate::send::Sent> {
    send_inner(a, key, text, fallback, None)
}

/// Sends a prompt to a session Codealong runs, recording its known `QueueAuthor` if it queues
/// behind a running turn so user-edited copies of automated prompts keep user authorship.
pub fn send_as(a: &AccountCfg, key: &str, text: &str, fallback: Option<&Path>, author: Option<QueueAuthor>) -> Result<crate::send::Sent> {
    send_inner(a, key, text, fallback, author)
}

/// Checks `handing_over` and live state under `state()` before starting an idle turn or
/// signaling that the caller should enqueue behind the running turn (`Ok(None)`).
fn send_begin_under_lock(
    st: &mut State,
    a: &AccountCfg,
    key: &str,
    handing_over: bool,
) -> Result<Option<(String, String, bool, (i64, Option<String>, Option<i64>, Option<i64>), Claim)>> {
    if handing_over {
        bail!("Codealong is updating its server.");
    }
    let alive = alive(st, &a.name);
    let h = st.sessions.get_mut(key).ok_or_else(|| anyhow!("Codealong doesn't run that session."))?;
    if h.deleting {
        bail!("It's being archived.");
    }
    // One not running in its adapter now is picked up again, which nothing does on an
    // account turned off; a running one still takes what's sent.
    if !(h.loaded && alive) {
        a.ensure_on()?;
    }
    if h.running {
        return Ok(None);
    }
    let was = (h.since, h.error.clone(), h.cut_off, h.not_cut_off);
    let turn = begin(h);
    let already_loaded = h.loaded && alive;
    if !already_loaded {
        h.loading += 1;
    }
    Ok(Some((h.id.clone(), h.cwd.clone(), already_loaded, was, turn)))
}

fn send_inner(a: &AccountCfg, key: &str, text: &str, fallback: Option<&Path>, author: Option<QueueAuthor>) -> Result<crate::send::Sent> {
    in_app()?;
    // Whether a turn is running or this one begins is decided under one lock, before the session
    // is picked up in the process: two sends at once start one turn, the other queued behind it.
    // Queued sends persist to `hosted.json` under `TURN_SYNC` before committing into `h.queue`,
    // so turn completion cannot pop an unpersisted prompt and write failures leave live state intact.
    let (id, cwd, loaded, was, turn) = loop {
        let sync = lock_turn_sync();
        let begun = {
            let mut guard = state();
            send_begin_under_lock(&mut guard, a, key, HANDING_OVER.load(Ordering::SeqCst))?
        };
        if let Some(b) = begun {
            break b;
        }
        if let Some(queued_id) = queue::enqueue_running(&sync, key, text.to_string(), author)? {
            drop(sync);
            notify(Change::Board);
            return Ok(crate::send::Sent { message: "Queued: it goes after the current turn.".into(), queued: Some(queued_id), ..crate::send::sent(String::new()) });
        }
    };
    notify(Change::Board);
    let _loading = (!loaded).then(|| Loading(key));
    let ag = match if loaded { agent(a) } else { resume_cwd(&cwd, fallback).and_then(|c| agent(a).and_then(|ag| load(&ag, key, &id, &c).map(|_| ag))) } {
        Ok(ag) => ag,
        Err(e) => {
            abandon(key, &turn, was, &e);
            return Err(e);
        }
    };
    // Stopped while it was being picked up: the turn has ended, and this never goes. Dropping
    // `_loading` closes the worker if archiving deferred `close_after_turn` while `load` ran.
    if turn.stopped() {
        bail!("Stopped before it was sent.");
    }
    drop(_loading);
    run_turn(ag, key.to_string(), text.to_string(), turn);
    Ok(crate::send::sent("Sent.".into()))
}

/// Folder to resume a hosted session in: its own while on disk, else its lane's (`fallback`).
/// Only missing (`NotFound` / `NotADirectory`) or non-directory paths fall back; other lookup
/// errors surface without redirecting the session or rewriting `hosted.json`.
fn resume_cwd(cwd: &str, fallback: Option<&Path>) -> Result<String> {
    resume_cwd_with(cwd, fallback, |p| std::fs::metadata(p).map(|m| m.is_dir()))
}

fn is_missing_dir_err(e: &std::io::Error) -> bool {
    matches!(e.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory)
}

fn resume_cwd_with(cwd: &str, fallback: Option<&Path>, stat: impl Fn(&Path) -> std::io::Result<bool>) -> Result<String> {
    match stat(Path::new(cwd)) {
        Ok(true) => Ok(cwd.to_string()),
        Err(e) if !is_missing_dir_err(&e) => bail!("Couldn't read {}: {e}", crate::util::tilde(Path::new(cwd))),
        _ => Ok(fallback
            .filter(|p| stat(p).unwrap_or(false))
            .map_or_else(|| cwd.to_string(), |d| d.to_string_lossy().into_owned())),
    }
}

/// Tracks an in-flight `session/resume` / `session/load` pickup so `release::close_when_idle`
/// defers worker teardown until pickup lands instead of returning early while `!h.held`.
struct Loading<'a>(&'a str);

impl Drop for Loading<'_> {
    fn drop(&mut self) {
        let deferred = {
            let mut st = state();
            let should_close = st.sessions.get_mut(self.0).is_some_and(|h| {
                h.loading = h.loading.saturating_sub(1);
                h.loading == 0 && !h.running && h.permissions.is_empty() && std::mem::take(&mut h.close_after_turn)
            });
            if should_close { release::claim_close(&mut st, self.0) } else { None }
        };
        if let Some((ag, id)) = deferred {
            if let Err(e) = release::finish_close(&ag, self.0, &id) {
                eprintln!("codealong: couldn't close {} after pickup: {e:#}", self.0);
            }
        }
    }
}

/// Opens a session in the process: resumed where the agent can, else loaded from its history.
/// Returns the agent's answer, which lists the session's config options.
fn load(ag: &Arc<Agent>, key: &str, id: &str, cwd: &str) -> Result<Value> {
    set(key, |h| h.loading += 1);
    let _loading = Loading(key);
    let params = session_params(ag, Path::new(cwd), Some(id));
    let missing_cwd = |e: anyhow::Error| {
        let missing = std::fs::metadata(cwd).map_or_else(|err| is_missing_dir_err(&err), |m| !m.is_dir());
        if missing && e.to_string().contains("cwd") {
            anyhow!("Its folder ({}) is gone, so it has nowhere to run.", crate::util::tilde(Path::new(cwd)))
        } else {
            e
        }
    };
    let answer = if ag.can("resume") {
        ag.request("session/resume", params, Some(REQUEST_TIMEOUT)).map_err(missing_cwd)?
    } else if ag.can("load") {
        set(key, |h| h.replaying = true);
        let r = ag.request("session/load", params, Some(REQUEST_TIMEOUT));
        set(key, |h| h.replaying = false);
        r.map_err(missing_cwd)?
    } else {
        bail!("{}'s agent can't pick a session up again.", ag.account);
    };
    let options = answer.get("configOptions").cloned().unwrap_or_default();
    let (mut moved, mut persist) = (false, None);
    set(key, |h| {
        if h.cwd != cwd { h.cwd = cwd.to_string(); moved = true; }
        h.held = true;
        if h.adopting {
            (h.adopting, h.remembered) = (false, true);
            persist = release::harness_of(key).map(|harness| Remembered::new(harness, h.account.clone(), h.id.clone(), h.cwd.clone()));
        }
        (h.no_model, h.options) = (h.no_model.take().or_else(|| no_model(&options, None)), options);
    });
    if let Some(r) = persist { remember_for(key, r); } else if moved { note_cwd(key); }
    let answer = start_mode(ag, id, answer)?;
    let options = answer.get("configOptions").cloned().unwrap_or_default();
    set(key, |h| (h.loaded, h.no_model, h.options) = (true, h.no_model.take().or_else(|| no_model(&options, None)), options));
    Ok(answer)
}

fn set(key: &str, f: impl FnOnce(&mut Hosted)) {
    if let Some(h) = state().sessions.get_mut(key) {
        f(h);
    }
}

/// Allocates the next strictly increasing `hosted.json` turn-note id at or after `at`, advancing
/// past both `h.since` and any previously reserved `h.note_seq`.
fn next_note_id(h: &mut Hosted, at: i64) -> i64 {
    let id = at.max(h.since + 1).max(h.note_seq + 1);
    h.note_seq = id;
    id
}

/// Marks the session's turn begun, for whoever runs it (`run_turn`): a send from then on queues
/// behind it, while the session is still being picked up in the process too. Returns the turn's
/// claim on its prompt.
fn begin(h: &mut Hosted) -> Claim {
    let turn = Claim::default();
    h.running = true;
    h.close_after_turn = false;
    h.turn = Some(turn.clone());
    h.prompt_id = None;
    h.prompt_sent_at = None;
    h.reconciling = None;
    // After the last turn's begin, cancel and end, within a millisecond too (`note_turn`).
    h.since = next_note_id(h, now_ms());
    h.last_update_at = h.since;
    h.error = None;
    h.cut_off = None;
    h.not_cut_off = None;
    h.text.clear();
    h.tool = None;
    turn
}

/// A turn `begin` marked that never ran, because the session couldn't be picked up: the session
/// is as it was (`was`: when its last turn ended, how, and whether it was cut off, so a carry-on
/// that couldn't pick it up is tried again, reconnect.rs), and what was sent meanwhile goes too,
/// which its error says. A turn stopped meanwhile has ended already, and is left as Stop left it.
fn abandon(key: &str, turn: &Claim, was: (i64, Option<String>, Option<i64>, Option<i64>), e: &anyhow::Error) {
    if !turn.stop() {
        return;
    }
    let mut queue_changed = false;
    let mut st = state();
    if let Some(h) = st.sessions.get_mut(key) {
        if h.adopting && !h.held && h.loading <= 1 && h.queue.is_empty() && h.permissions.is_empty() {
            st.sessions.remove(key);
        } else {
            (h.running, h.turn, h.prompt_id, h.prompt_sent_at, h.reconciling, h.pending_model, h.pending_effort) = (false, None, None, None, None, None, None);
            (h.since, h.error, h.cut_off, h.not_cut_off) = was;
            let (had, returned) = queue::return_all(h);
            if had {
                queue_changed = true;
                let tail = if returned { "What was sent while it was being picked up wasn't sent and was put back in the reply box." } else { "What was sent while it was being picked up wasn't sent either." };
                h.error = Some(format!("{e:#} {tail}"));
            }
        }
    }
    drop(st);
    if queue_changed { note_queue(key); }
    notify(Change::Board);
}

/// Runs a turn `begin` marked on a thread of its own, then any queued model/effort switches and
/// the next queued prompt, until the queue is empty or a turn fails. Each prompt goes only while
/// its turn's claim holds: a turn stopped first was ended by whoever stopped it, and one ended
/// without it (its process stopped) may have been followed by another, so neither is touched
/// here. Each is noted in hosted.json while it runs (`note_turn`), and one whose process ends
/// under it is cut off, left noted.
fn run_turn(ag: Arc<Agent>, key: String, text: String, turn: Claim) {
    run_turn_loop(ag, key, Some((text, turn)), None);
}

/// Resumes waiting on an in-flight `session/prompt` handed over from the previous server build
/// (`acp/handover.rs`), then runs any queued switches and prompts as `run_turn` does.
fn resume_turn(ag: Arc<Agent>, key: String, turn: Claim, req_id: u64, rx: Receiver<rpc::Answer>, began: i64) {
    run_turn_loop(ag, key, None, Some((turn, req_id, rx, began)));
}

/// Clears per-turn fields on `h` once its `session/prompt` finishes, returning `(cut_mid_work,
/// paused_cut, queue_changed)`.
fn finish_turn_fields(h: &mut Hosted, turn: &Claim, r: &Result<Value>, cut: bool, began: Option<i64>, switch_err: Option<String>, reconciled: bool, now: i64) -> (bool, bool, bool) {
    let (cut_mid_work, paused_cut) = (cut && h.permissions.is_empty() && !turn.is_cancelled(), cut && !(h.permissions.is_empty() && !turn.is_cancelled()));
    if cut_mid_work { (h.cut_off, h.not_cut_off) = (began, None); } else if paused_cut { h.not_cut_off = Some(h.not_cut_off.map_or(now, |was| was.max(now))); }
    if cut { (h.pending_model, h.pending_effort) = (None, None); }
    (h.prompt_id, h.prompt_sent_at, h.reconciling, h.tool) = (None, None, None, None);
    h.permissions.clear();
    h.text.clear();
    h.error = match r {
        Ok(v) => match v.get("stopReason").and_then(Value::as_str) {
            Some("refusal") => Some("The agent refused.".into()),
            Some("max_tokens") => Some("The reply ran out of room.".into()),
            _ => None,
        },
        Err(e) => Some(format!("{e:#}")),
    };
    if let Some(se) = switch_err {
        match h.error.as_mut() {
            Some(e) => { e.push(' '); e.push_str(&se); }
            None => h.error = Some(se),
        }
    }
    let stop_reason = r.as_ref().ok().and_then(|v| v.get("stopReason")).and_then(Value::as_str);
    let failed_outcome = r.is_err() || matches!(stop_reason, Some("refusal" | "max_tokens")) || (stop_reason == Some("cancelled") && !reconciled);
    let queue_changed = failed_outcome && queue::return_on_error(h);
    (cut_mid_work, paused_cut, queue_changed)
}
fn run_turn_loop(ag: Arc<Agent>, key: String, mut first: Option<(String, Claim)>, mut resumed: Option<(Claim, u64, Receiver<rpc::Answer>, i64)>) {
    std::thread::spawn(move || {
        let mut delay_next = false;
        loop {
            let (id, turn, began, r) = if let Some((turn, req_id, rx, began)) = resumed.take() {
                let id = state().sessions.get(&key).map(|h| h.id.clone()).unwrap_or_default();
                let r = ag.client.finish_request(req_id, rx, None).map_err(|e| ag.failure("session/prompt", e));
                (id, turn, Some(began), r)
            } else {
                let Some((text, turn)) = first.take() else { return };
                if std::mem::take(&mut delay_next) {
                    std::thread::sleep(RECONCILE_NEXT_DELAY);
                }
                let (id, began) = {
                    let st = state();
                    let h = st.sessions.get(&key);
                    (h.map(|h| h.id.clone()).unwrap_or_default(), h.filter(|h| h.turn.as_ref().is_some_and(|t| t.is(&turn))).map(|h| h.since))
                };
                ready_model(&ag, &key, &id);
                // Commit `in_flight` (moving any claimed prompt out of persisted FIFO `queue`)
                // and `TurnMark::Active` before writing `session/prompt` to the pipe. If saving
                // `in_flight` to `hosted.json` fails, abort before writing to the adapter so the
                // prompt cannot run now and also re-run from disk after a restart.
                if queue::mark_starting_in_flight(&key, &turn, began).is_err() {
                    return;
                }
                let prompt = prompt_blocks_in(&text, ag.can("image"), &crate::attachments::images_dir(), &crate::attachments::files_dir());
                let started = ag.client.start_request_if("session/prompt", json!({ "sessionId": id, "prompt": prompt }), None, || turn.send());
                let Some(started) = started else {
                    if let Some(b) = began {
                        note_turn(&key, b, TurnMark::Done);
                    }
                    return;
                };
                let r = match started {
                    Ok((req_id, rx)) => {
                        queue::resolve_starting_sent(&key, &turn, req_id, now_ms());
                        ag.client.finish_request(req_id, rx, None).map_err(|e| ag.failure("session/prompt", e))
                    }
                    Err(e) => {
                        queue::resolve_starting_failed(&key, &turn);
                        Err(ag.failure("session/prompt", e))
                    }
                };
                (id, turn, began, r)
            };
            // Its process ended under it, as it does when the app ends: cut off partway.
            let cut = r.is_err() && ag.client.is_closed();
            // Clear `prompt_id` / `prompt_sent_at` as soon as `session/prompt` settles, before any
            // post-turn model/effort switch (which can wait up to `REQUEST_TIMEOUT`) so recovery
            // never treats a settled prompt as still pending during a queued switch.
            let reconciled_end = {
                let mut st = state();
                st.sessions.get_mut(&key).filter(|h| h.turn.as_ref().is_some_and(|t| t.is(&turn))).and_then(|h| {
                    let rec = h.reconciling.take().filter(|rec| rec.sent && !cut && r.is_ok() && Some(rec.prompt_id) == h.prompt_id).map(|rec| rec.ended_at);
                    (h.prompt_id, h.prompt_sent_at) = (None, None);
                    rec
                })
            };
            // If the server is handing adapters over right as this turn's response arrived, finish
            // recording this turn's result and leave any queued switches/prompts for the new server.
            if HANDING_OVER.load(Ordering::SeqCst) {
                let (cut_mid_work, paused_cut, ended_at, queue_changed) = {
                    let mut st = state();
                    let Some(h) = st.sessions.get_mut(&key).filter(|h| h.turn.as_ref().is_some_and(|t| t.is(&turn))) else { return };
                    let now = now_ms();
                    let (cut_mid_work, paused_cut, queue_changed) = finish_turn_fields(h, &turn, &r, cut, began, None, reconciled_end.is_some(), now);
                    (h.running, h.turn, h.since) = (false, None, reconciled_end.unwrap_or(now));
                    (cut_mid_work, paused_cut, now, queue_changed)
                };
                if queue_changed { note_queue(&key); }
                if let (false, Some(b)) = (cut_mid_work, began) {
                    note_turn(&key, b, if paused_cut { TurnMark::Paused(ended_at) } else { TurnMark::Done });
                }
                return;
            }
            // Apply any model/effort switches queued during the turn while `h.running` is still
            // true, before either starting the next queued prompt or returning to idle.
            let mut switch_err: Option<String> = None;
            let (sync, next, deferred_close, cut_mid_work, paused_cut, ended_at, was_reconciled, queue_changed) = loop {
                let pending = if cut {
                    None
                } else {
                    let st = state();
                    let Some(h) = st.sessions.get(&key).filter(|h| h.turn.as_ref().is_some_and(|t| t.is(&turn))) else { return };
                    (h.pending_model.is_some() || h.pending_effort.is_some()).then(|| (h.pending_model.clone(), h.pending_effort.clone(), h.options.clone()))
                };
                if let Some((model, effort, options)) = pending {
                    if let Some(e) = apply_queued_switch(&ag, &key, &id, model, effort, options) {
                        switch_err = Some(e);
                    }
                    continue;
                }
                let sync = lock_turn_sync();
                let mut st = state();
                let Some(h) = st.sessions.get_mut(&key).filter(|h| h.turn.as_ref().is_some_and(|t| t.is(&turn))) else { return };
                if !cut && (h.pending_model.is_some() || h.pending_effort.is_some()) {
                    drop(st);
                    drop(sync);
                    continue;
                }
                let now = now_ms();
                let (cut_mid_work, paused_cut, queue_changed) = finish_turn_fields(h, &turn, &r, cut, began, switch_err.take(), reconciled_end.is_some(), now);
                let next_claim = Claim::default();
                let (next, deferred_close) = if let Some(text) = queue::take_next_for(h, Some(next_claim.clone())) {
                    h.since = next_note_id(h, now);
                    h.last_update_at = h.since;
                    (h.cut_off, h.not_cut_off) = (None, None);
                    h.turn = Some(next_claim.clone());
                    (Some((text, next_claim)), None)
                } else {
                    (h.running, h.turn, h.since) = (false, None, reconciled_end.unwrap_or(now));
                    let should_close = std::mem::take(&mut h.close_after_turn);
                    let close = if should_close { release::claim_close(&mut st, &key) } else { None };
                    (None, close)
                };
                break (sync, next, deferred_close, cut_mid_work, paused_cut, now, reconciled_end.is_some(), queue_changed);
            };
            if queue_changed { note_queue_locked(&sync, &key); }
            // Its end is noted whether or not a queued prompt follows: that one notes its own
            // turn, and a Stop before it begins leaves nothing to.
            if let (false, Some(b)) = (cut_mid_work, began) {
                note_turn_locked(&sync, &key, b, if paused_cut { TurnMark::Paused(ended_at) } else { TurnMark::Done });
            }
            drop(sync);
            notify(Change::Stream(Stream { key: key.clone(), text: String::new(), tool: None }));
            notify(Change::Board);
            match next {
                Some(n) => {
                    delay_next = was_reconciled;
                    first = Some(n);
                }
                None => {
                    if let Some((ag, id)) = deferred_close {
                        if let Err(e) = release::finish_close(&ag, &key, &id) {
                            eprintln!("codealong: couldn't close {key} after turn: {e:#}");
                        }
                    }
                    return;
                }
            }
        }
    });
}

struct CancelAsked { ag: Arc<Agent>, id: String, permissions: Vec<Permission>, cancel_id: i64, at: i64 }

/// Stops the running turn. The agent ends it as cancelled; the permission requests waiting are
/// answered as cancelled first, as the protocol asks. A turn whose prompt hasn't been written
/// yet, its session still being picked up in the process, ends here, and its prompt never goes.
pub fn cancel(key: &str) -> Result<()> {
    let asked = {
        let sync = lock_turn_sync();
        let (asked, queue_changed) = { let mut st = state(); cancel_begin(&mut st, key, HANDING_OVER.load(Ordering::SeqCst))? };
        if queue_changed { note_queue_locked(&sync, key); }
        asked
    };
    cancel_finish(key, asked)
}

fn cancel_finish(key: &str, asked: Option<CancelAsked>) -> Result<()> {
    let Some(asked) = asked else { notify(Change::Board); return Ok(()); };
    struct Cancelling<'a>(&'a str);
    impl Drop for Cancelling<'_> { fn drop(&mut self) { set(self.0, |h| h.cancelling = h.cancelling.saturating_sub(1)); } }
    let _cancelling = Cancelling(key);
    note_turn(key, asked.cancel_id, TurnMark::Paused(asked.at));
    let rpc = asked.permissions.into_iter().try_for_each(|p| asked.ag.client.respond(&p.rpc, p.called_off()))
        .and_then(|()| asked.ag.client.notify("session/cancel", json!({ "sessionId": asked.id })));
    notify(Change::Board);
    rpc.map_err(Into::into)
}

/// Checks `handing_over` and live-adapter ownership under `state()` before mutating session state,
/// reserving a monotonic `hosted.json` note id independent of any in-flight `session/prompt` or
/// same-tick `begin`.
fn cancel_begin(st: &mut State, key: &str, handing_over: bool) -> Result<(Option<CancelAsked>, bool)> {
    if handing_over { bail!("Codealong is updating its server."); }
    let account = st.sessions.get(key).ok_or_else(|| anyhow!("Codealong doesn't run that session."))?.account.clone();
    let live_agent = st.agents.get(&account).filter(|ag| !ag.client.is_closed()).cloned();
    let h = st.sessions.get_mut(key).ok_or_else(|| anyhow!("Codealong doesn't run that session."))?;
    if h.turn.as_ref().is_some_and(Claim::stop) {
        let queue_changed = queue::return_all(h).0;
        (h.running, h.turn, h.prompt_id, h.prompt_sent_at, h.reconciling, h.pending_model, h.pending_effort, h.since) = (false, None, None, None, None, None, None, now_ms());
        return Ok((None, queue_changed));
    }
    let Some(ag) = live_agent.filter(|_| h.running || !h.permissions.is_empty() || h.loaded) else {
        bail!("That session isn't running.");
    };
    // Claim::stop failed above, so `Claim::send()` already ran: leave any `starting_prompt` for
    // `run_turn_loop` to clear on write success or recover on write failure, and return only
    // prompts still waiting in `h.queue`.
    let queue_changed = queue::return_waiting(h).0;
    h.reconciling = None;
    if let Some(turn) = h.turn.as_ref() { turn.mark_cancelled(); }
    let at = now_ms();
    let cancel_id = next_note_id(h, at);
    h.not_cut_off = Some(h.not_cut_off.map_or(at, |was| was.max(at)));
    h.cancelling += 1;
    Ok((Some(CancelAsked { ag, id: h.id.clone(), permissions: std::mem::take(&mut h.permissions), cancel_id, at }), queue_changed))
}

/// Stops a running hosted turn (including an autonomous turn on a loaded adapter or one waiting on
/// a permission/form) and waits briefly for an in-flight `session/prompt` turn to finish
/// cancelling so any interrupt lines its harness writes land before archiving. Returns an error if
/// an in-flight turn is still running after the timeout.
pub fn cancel_and_wait(key: &str) -> Result<()> {
    cancel_and_wait_for(key, Duration::from_secs(5))
}

fn cancel_and_wait_for(key: &str, timeout: Duration) -> Result<()> {
    let (active, wait_running) = {
        let st = state();
        match st.sessions.get(key) {
            Some(h) => (h.running || !h.permissions.is_empty() || (h.loaded && alive(&st, &h.account)), h.running),
            None => (false, false),
        }
    };
    if !active {
        return Ok(());
    }
    cancel(key)?;
    if !wait_running {
        return Ok(());
    }
    let until = std::time::Instant::now() + timeout;
    while std::time::Instant::now() < until {
        if !state().sessions.get(key).is_some_and(|h| h.running) {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    if state().sessions.get(key).is_some_and(|h| h.running) {
        bail!("The agent didn't finish stopping its turn in time.");
    }
    Ok(())
}
/// Whether session `key` currently has an in-flight ACP `session/prompt` turn.
pub fn is_running(key: &str) -> bool {
    state().sessions.get(key).is_some_and(|h| h.running)
}

/// What a hosted session waits on you to allow: the first it asked of those waiting.
pub fn pending(key: &str) -> Option<Pending> {
    let st = state();
    Some(pending_of(st.sessions.get(key)?.permissions.first()?))
}

fn pending_of(p: &Permission) -> Pending {
    if let Some(form) = &p.form {
        return form.pending(&p.tool_call);
    }
    let always = pick(p, Answer::Always).ok();
    // What a plan's Always does is the agent's to say, in its own words.
    let always_rule = always.filter(|_| p.plan).map(|o| format!("Approves the plan and keeps the conversation, as its agent's “{}”.", o.name.trim()));
    Pending { id: p.tool_call.clone(), label: p.label.clone(), input: p.input.clone(), cannot: None, always: always.is_some(), no_once: pick(p, Answer::Allow).is_err(), plan: p.plan, message: false, from_key: None, always_rule, questions: Vec::new(), terminal: None, exiting: false, dialog: false, move_to: None }
}

/// Answers the permission request for tool call `id` with the option its agent offered for that
/// answer (`pick`), and no other; or, for a form, declines it, or sends one that asks nothing.
pub fn answer(key: &str, id: &str, answer: Answer) -> Result<String> {
    let mut plan = None;
    let form = reply_to(key, id, |p| match &p.form {
        Some(form) => form.reply(answer).map_err(|e| anyhow!(e)),
        None => {
            let picked = pick(p, answer).map_err(|e| anyhow!(e))?;
            plan = p.plan.then(|| picked.name.trim().to_string());
            Ok(json!({ "outcome": { "outcome": "selected", "optionId": picked.id } }))
        }
    })?;
    // What a plan's answers do is the agent's to say, so it's said in its words.
    Ok(match (answer, plan) {
        (Answer::Deny, _) if form => "Declined: its agent is told you didn't answer, and goes on.".into(),
        _ if form => "Sent.".into(),
        (Answer::Allow | Answer::Always, Some(name)) => format!("Approved the plan: “{name}”."),
        (Answer::Deny, Some(name)) => format!("Denied the plan: “{name}”."),
        (Answer::Allow, None) => "Allowed.".into(),
        (Answer::Always, None) => "Allowed, and from now on.".into(),
        (Answer::Deny, None) => "Denied.".into(),
    })
}

/// Answers the form `id` waits on with `answers`, by question (forms.rs `Form::answered`).
pub fn answer_form(key: &str, id: &str, answers: &Value) -> Result<String> {
    reply_to(key, id, |p| match &p.form {
        Some(form) => form.answered(answers).map_err(|e| anyhow!(e)),
        None => Err(anyhow!("It asks to make a call, not questions: allow or deny it.")),
    })?;
    Ok("Answered.".into())
}

/// Writes what `reply` makes of the request `id` the session `key` waits on, if it still waits on
/// it, and says whether it was a form. The request stays waiting until the reply is written, so
/// one that couldn't be is answered again.
fn reply_to(key: &str, id: &str, reply: impl FnOnce(&Permission) -> Result<Value>) -> Result<bool> {
    check_not_handing_over()?;
    let (ag, rpc, value, form, began) = {
        let mut guard = state();
        let st = &mut *guard;
        let h = st.sessions.get_mut(key).ok_or_else(|| anyhow!("Codealong doesn't run that session."))?;
        let Some(p) = h.permissions.iter_mut().find(|p| p.tool_call == id) else { bail!("It isn't waiting on that any more.") };
        if p.answering {
            bail!("It's still answering that.");
        }
        let value = reply(p)?;
        let ag = st.agents.get(&h.account).cloned().ok_or_else(|| anyhow!("That session's agent stopped."))?;
        p.answering = true;
        h.last_update_at = now_ms();
        let (rpc, form) = (p.rpc.clone(), p.form.is_some());
        (ag, rpc, value, form, h.running.then_some(h.since))
    };
    if let Some(b) = began {
        sync_turn(key, b);
    }
    let written = ag.client.respond(&rpc, value);
    {
        let mut st = state();
        // What else it asked stays, the next of them shown.
        if let Some(h) = st.sessions.get_mut(key) {
            match &written {
                Ok(()) => h.permissions.retain(|p| p.rpc != rpc),
                Err(_) => h.permissions.iter_mut().filter(|p| p.rpc == rpc).for_each(|p| p.answering = false),
            }
        }
    }
    if let Some(b) = began.filter(|_| written.is_err()) {
        sync_turn(key, b);
    }
    written?;
    notify(Change::Board);
    Ok(form)
}

/// The reply streaming in a session, if it's running.
pub fn stream(key: &str) -> Option<Stream> {
    let st = state();
    let h = st.sessions.get(key).filter(|h| h.running)?;
    Some(Stream { key: key.to_string(), text: h.text.clone(), tool: h.tool.clone() })
}

/// Sends `session/cancel` for an orphaned `session/prompt` whose adapter-owned harness process
/// reported an explicit `"idle"` transition past `HARNESS_IDLE_GRACE_MS` (`overlay_at`),
/// revalidating the exact pending request inside `rpc::Link::notify_if`'s serialized write lock.
/// Waits for the adapter itself to settle `session/prompt` rather than forging a local answer,
/// so queued follow-up prompts stay in `h.queue` until any slow `cancel()` cleanup finishes.
fn settle_ended_turn(ag: Arc<Agent>, key: String, id: String, req_id: u64, ended_at: i64) {
    let claim = ReconcileState { prompt_id: req_id, ended_at, sent: false };
    let committed = ReconcileState { sent: true, ..claim };
    struct ReconcileGuard { key: String, clear_if: ReconcileState, keep: bool }
    impl Drop for ReconcileGuard {
        fn drop(&mut self) {
            set(&self.key, |h| {
                h.cancelling = h.cancelling.saturating_sub(1);
                if !self.keep && h.reconciling == Some(self.clear_if) {
                    h.reconciling = None;
                }
            });
        }
    }
    let mut guard = ReconcileGuard { key: key.clone(), clear_if: claim, keep: false };
    let key_err = key.clone();
    let spawned = std::thread::Builder::new().name("acp-reconcile".into()).spawn(move || {
        // Commit `sent = true` inside `notify_if`'s writer-locked predicate BEFORE the bytes reach
        // the adapter, so an immediate cleanup update or prompt settlement on the reader thread
        // always observes `sent == true`. Roll back on write failure.
        let sent = ag.client.notify_if("session/cancel", json!({ "sessionId": id }), || {
            if HANDING_OVER.load(Ordering::SeqCst) || !ag.client.is_pending(req_id) {
                return false;
            }
            let mut st = state();
            let Some(h) = st.sessions.get_mut(&key) else { return false };
            let ok = h.running
                && h.prompt_id == Some(req_id)
                && h.permissions.is_empty()
                && !h.turn.as_ref().is_some_and(Claim::is_cancelled)
                && h.reconciling == Some(claim);
            if ok {
                h.reconciling = Some(committed);
            }
            ok
        });
        match sent {
            Ok(true) => {
                guard.keep = true;
                eprintln!("codealong: closing hosted turn for {key} (harness idle since {ended_at}, adapter didn't answer prompt {req_id})");
            }
            Err(_) => {
                guard.clear_if = committed;
            }
            Ok(false) => {}
        }
        drop(guard);
    });
    if let Err(e) = spawned {
        eprintln!("codealong: couldn't start reconcile thread for {key_err}: {e}");
    }
}

/// Lays what the process knows over a session read from its records.
#[cfg(test)]
pub fn overlay(s: &mut Session, seen_at: i64) {
    overlay_at(s, seen_at, now_ms());
}

/// `overlay` at clock `now`, also reconciling any orphaned `session/prompt` on a managed adapter
/// whose harness process reported an explicit `"idle"` transition (`Adapter::acp_turn_ended`) past
/// `HARNESS_IDLE_GRACE_MS`.
pub fn overlay_at(s: &mut Session, seen_at: i64, now: i64) {
    overlay_with(s, seen_at, now, HARNESS_IDLE_GRACE_MS);
}

fn overlay_with(s: &mut Session, seen_at: i64, now: i64, grace_ms: i64) {
    let candidate = {
        let st = state();
        let Some(h) = st.sessions.get(&s.key) else { return };
        let alive = h.loaded && alive(&st, &h.account);
        let candidate = (alive
            && h.running
            && !h.deleting
            && h.loading == 0
            && h.cancelling == 0
            && h.permissions.is_empty()
            && !h.turn.as_ref().is_some_and(Claim::is_cancelled)
            && !HANDING_OVER.load(Ordering::SeqCst))
            .then(|| {
                let ag = st.agents.get(&h.account)?;
                if !ag.needs_folded_prompt_recovery() {
                    return None;
                }
                let (req_id, sent_at) = h.prompt_id.zip(h.prompt_sent_at)?;
                if now - sent_at < grace_ms || now - h.last_update_at < grace_ms || h.reconciling.map(|r| r.prompt_id) == Some(req_id) {
                    return None;
                }
                let (_, home) = ag.who.as_ref()?;
                Some((ag.clone(), home.clone(), req_id, sent_at))
            })
            .flatten();
        if candidate.is_none() {
            apply_hosted_overlay(s, h, alive, seen_at);
            return;
        }
        candidate
    };
    let confirmed = candidate.and_then(|(ag, home, req_id, sent_at)| {
        if !ag.client.is_pending(req_id) {
            return None;
        }
        let ended_at = crate::harness::adapter(s.harness).acp_turn_ended(s, &home, ag.client.pid(), sent_at)?;
        (now - ended_at >= grace_ms).then_some((ag, req_id, sent_at, ended_at))
    });
    let settle = {
        let mut st = state();
        let Some(alive) = st.sessions.get(&s.key).map(|h| h.loaded && alive(&st, &h.account)) else { return };
        let settle = confirmed.and_then(|(ag, req_id, sent_at, ended_at)| {
            let h = st.sessions.get_mut(&s.key)?;
            let still_ok = alive
                && h.running
                && !h.deleting
                && h.loading == 0
                && h.cancelling == 0
                && h.permissions.is_empty()
                && !h.turn.as_ref().is_some_and(Claim::is_cancelled)
                && !HANDING_OVER.load(Ordering::SeqCst)
                && h.prompt_id == Some(req_id)
                && h.prompt_sent_at == Some(sent_at)
                && now - h.last_update_at >= grace_ms
                && h.reconciling.map(|r| r.prompt_id) != Some(req_id)
                && ag.client.is_pending(req_id);
            if !still_ok {
                return None;
            }
            h.reconciling = Some(ReconcileState { prompt_id: req_id, ended_at, sent: false });
            h.cancelling += 1;
            Some((ag, s.key.clone(), h.id.clone(), req_id, ended_at))
        });
        let h = &st.sessions[&s.key];
        apply_hosted_overlay(s, h, alive, seen_at);
        settle
    };
    if let Some((ag, key, id, req_id, ended_at)) = settle {
        settle_ended_turn(ag, key, id, req_id, ended_at);
    }
}

fn apply_hosted_overlay(s: &mut Session, h: &Hosted, alive: bool, seen_at: i64) {
        s.hosted = true;
        // You're at it here, whatever started it: one taken on from a `claude -p` run included.
        s.headless = false;
        // Live, but with no pid of its own: the adapter's process serves all the account's hosted
        // sessions, and a session's pid is taken for its own (closing idle terminals, finding the
        // session a command runs in, which goes by the ID its harness gave the command instead:
        // cli/whoami.rs `hosted_above`).
        if alive {
            s.live = true;
            s.pid = None;
        }
        s.open_target = format!("s|{}|hosted", s.key);
        // Its agent says the model and effort it's on as soon as they're switched (and a switch
        // queued mid-turn shows right away for the next turn); its record says so only once the next
        // turn starts. A harness with no separate effort picker (`efforts` empty, like Antigravity)
        // embeds the thinking level in its model id (`gemini-4-neon-high`), where its ACP server
        // splits them across `model` and `thought_level`. For Claude/Codex, `default` is the
        // account's own level, which only a reply names.
        if let Some(m) = h.pending_model.clone().or_else(|| active_model(&h.options, s.harness)) {
            s.model = Some(m);
        }
        if !crate::harness::adapter(s.harness).efforts().is_empty() {
            let effort = h
                .pending_effort
                .as_deref()
                .filter(|e| *e != "default")
                .map(str::to_string)
                .or_else(|| current_option(&h.options, "thought_level").filter(|e| e != "default"));
            if let Some(e) = effort {
                s.effort = Some(e);
            }
        }
        // Its mode the same way, and the modes its agent offers, which it can be switched to here.
        s.modes = modes_offered(&h.options, s.harness);
        if let Some(m) = current_option(&h.options, "mode").and_then(|m| s.modes.iter().find(|o| o.id == m)) {
            s.mode = Some(m.clone());
        }
        queue::overlay(h, s);
        crate::board::apply_hosted_status(
            s,
            crate::board::HostedStatus {
                permission: h.permissions.first().map(|p| (p.asked_at, p.label.as_str())),
                asks_aside: crate::harness::adapter(s.harness).asks_aside(),
                running: h.running,
                since: h.since,
                tool: h.tool.as_deref(),
                cut_off_at: h.cut_off,
                not_cut_off_at: h.not_cut_off,
                cut_off_prompt_ms: CUT_OFF_PROMPT_MS,
                alive,
                error: h.error.as_deref(),
                seen_at,
            },
        );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wait_until(what: &str, secs: u64, f: impl Fn() -> bool) {
        let end = std::time::Instant::now() + Duration::from_secs(secs);
        while !f() {
            assert!(std::time::Instant::now() < end, "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    /// A test's made-up account logs outside your logs folder.
    #[test]
    fn tests_keep_their_adapter_logs_out_of_your_logs_folder() {
        let path = log_path("test-log-apart");
        assert!(!path.starts_with(crate::config::logs_dir()), "{}", path.display());
        drop(log_file("test-log-apart"));
        assert!(path.exists(), "{}", path.display());
    }

    /// A session waits on you from when its agent asked the call, so each call of a turn has a
    /// time of its own.
    #[test]
    fn a_hosted_session_needs_you_from_when_the_call_was_asked() {
        let key = key_of(Harness::Codex, "test-needs-since", "s1");
        let asked = |at: i64| Permission { rpc: json!(1), tool_call: "t".into(), label: "Run ls".into(), input: None, options: Vec::new(), plan: false, answering: false, asked_at: at, form: None };
        state().sessions.insert(key.clone(), Hosted { account: "test-needs-since".into(), id: "s1".into(), cwd: "/w".into(), running: true, since: 1_000, permissions: vec![asked(5_000)], ..Default::default() });
        let mut s = crate::fixtures::session(&key);
        overlay(&mut s, 0);
        assert_eq!((s.status, s.status_since, s.excerpt.as_deref()), (Status::Needs, Some(5_000), Some("Run ls")));
        // Another call of the same turn, asked before the first is answered, shows once it is.
        state().sessions.get_mut(&key).unwrap().permissions.push(asked(9_000));
        overlay(&mut s, 0);
        assert_eq!(s.status_since, Some(5_000));
        state().sessions.get_mut(&key).unwrap().permissions.remove(0);
        overlay(&mut s, 0);
        assert_eq!(s.status_since, Some(9_000));
        // Answered, it's working on the turn it was taking.
        state().sessions.get_mut(&key).unwrap().permissions.clear();
        overlay(&mut s, 0);
        assert_eq!((s.status, s.status_since), (Status::Working, Some(1_000)));
        state().sessions.remove(&key);
    }

    /// The effort its agent is set to is the one it's on before a reply says so, but for the
    /// account's own, which only a reply names.
    #[test]
    fn a_hosted_session_is_on_the_effort_its_agent_is_set_to() {
        let key = key_of(Harness::Claude, "test-effort", "s1");
        let effort = |current: &str| json!([{ "id": "effort", "category": "thought_level", "type": "select", "currentValue": current, "options": [{ "value": "default" }, { "value": "high" }] }]);
        state().sessions.insert(key.clone(), Hosted { account: "test-effort".into(), id: "s1".into(), cwd: "/w".into(), options: effort("high"), ..Default::default() });
        let mut s = crate::fixtures::session(&key);
        s.effort = Some("xhigh".into());
        overlay(&mut s, 0);
        assert_eq!(s.effort.as_deref(), Some("high"));
        state().sessions.get_mut(&key).unwrap().options = effort("default");
        s.effort = Some("xhigh".into());
        overlay(&mut s, 0);
        assert_eq!(s.effort.as_deref(), Some("xhigh"));
        state().sessions.remove(&key);
    }

    /// The modes claude-agent-acp 0.81.2 offers a session (`buildAvailableModes`, bypass allowed),
    /// as its `mode` config option lists them, the one it's in `current`.
    fn claude_modes(current: &str) -> Value {
        json!([{ "id": "mode", "name": "Mode", "category": "mode", "type": "select", "currentValue": current, "options": [
            { "value": "default", "name": "Manual", "description": "Always ask before making changes" },
            { "value": "acceptEdits", "name": "Accept edits", "description": "Automatically accept all file edits" },
            { "value": "plan", "name": "Plan", "description": "Create a plan before making changes" },
            { "value": "auto", "name": "Auto", "description": "Claude handles permission decisions" },
            { "value": "bypassPermissions", "name": "Bypass permissions", "description": "Accepts all permissions" },
        ] }])
    }

    /// A hosted session is in the mode its agent says, named as its harness names its modes, and
    /// can be switched to the others its agent offers; a harness that doesn't know a mode leaves it
    /// in its agent's words.
    #[test]
    fn a_hosted_session_is_in_the_mode_its_agent_says() {
        let key = key_of(Harness::Claude, "test-modes", "s1");
        state().sessions.insert(key.clone(), Hosted { account: "test-modes".into(), id: "s1".into(), cwd: "/w".into(), options: claude_modes("auto"), ..Default::default() });
        let mut s = crate::fixtures::session(&key);
        s.mode = crate::claude::session_mode("default");
        overlay(&mut s, 0);
        let said = |m: &SessionMode| (m.id.clone(), m.label.clone(), m.kind);
        assert_eq!(s.mode.as_ref().map(said), Some(("auto".into(), "Auto".into(), ModeKind::Auto)));
        assert_eq!(s.modes.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["default", "acceptEdits", "plan", "auto", "bypassPermissions"]);
        assert_eq!(said(&s.modes[0]), ("default".into(), "Manual".into(), ModeKind::Asks));
        state().sessions.remove(&key);

        let key = key_of(Harness::Codex, "test-modes", "s2");
        let options = json!([{ "id": "mode", "category": "mode", "currentValue": "read-only", "options": [{ "value": "read-only", "name": "Read Only", "description": "Reads, and asks before it changes anything" }] }]);
        state().sessions.insert(key.clone(), Hosted { account: "test-modes".into(), id: "s2".into(), cwd: "/w".into(), options, ..Default::default() });
        let mut s = crate::fixtures::session(&key);
        overlay(&mut s, 0);
        assert_eq!(s.mode, Some(SessionMode::new(ModeKind::Other, "Read Only", "Reads, and asks before it changes anything").with_id("read-only")));
        state().sessions.remove(&key);
    }

    /// A switch sets the agent's `mode` option and shows what it answers, which says the mode it
    /// put the session in: not always the one asked for. A mode it switches to by itself (a plan
    /// approved, a model that doesn't take auto) shows as it says so.
    #[test]
    fn a_mode_switch_and_the_agents_own_reach_the_board() {
        init(|_| {});
        let dir = store::test_dir("acp-mode");
        let answer = serde_json::to_string(&claude_modes("auto")).unwrap();
        let script = [
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{"id":\([0-9]*\),.*/\1/p'); case "$line" in"#.to_string(),
            format!(r#"*'"method":"session/set_config_option"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":$(cat '{}')}}}}";; esac; done"#, dir.join("answer").display()),
        ]
        .join(" ");
        std::fs::write(dir.join("answer"), answer).unwrap();
        let account = "test-adapter-mode";
        let key = key_of(Harness::Claude, account, "s1");
        state().sessions.insert(key.clone(), Hosted { account: account.into(), id: "s1".into(), cwd: "/w".into(), loaded: true, options: claude_modes("default"), ..Default::default() });
        let _ag = stand_in(account, &script, &dir);
        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "claude", "home": "/h" })).unwrap();
        let mode = || {
            let mut s = crate::fixtures::session(&key);
            overlay(&mut s, 0);
            s.mode.map(|m| m.id)
        };
        assert!(switch_mode(&a, &key, "dontAsk", None).unwrap_err().to_string().contains("doesn't offer dontAsk"));
        assert_eq!(switch_mode(&a, &key, "auto", None).unwrap(), "auto");
        assert!(heard(&dir)[0].contains(r#""configId":"mode","sessionId":"s1","value":"auto""#), "{:?}", heard(&dir));
        assert_eq!(mode().as_deref(), Some("auto"));
        let link = state().agents[account].client.link();
        let says = |update: Value| hear(account, &link, &json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": "s1", "update": update } }));
        says(json!({ "sessionUpdate": "current_mode_update", "currentModeId": "plan" }));
        assert_eq!(mode().as_deref(), Some("plan"));
        says(json!({ "sessionUpdate": "config_option_update", "configOptions": claude_modes("acceptEdits") }));
        assert_eq!(mode().as_deref(), Some("acceptEdits"));
        // Auto for a model that doesn't take it: claude-agent-acp leaves it accepting edits.
        std::fs::write(dir.join("answer"), serde_json::to_string(&claude_modes("acceptEdits")).unwrap()).unwrap();
        assert_eq!(switch_mode(&a, &key, "auto", None).unwrap(), "acceptEdits");
        assert_eq!(mode().as_deref(), Some("acceptEdits"));
        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reads_the_model_a_session_is_set_to() {
        let options = json!([
            { "id": "mode", "category": "mode", "type": "select", "currentValue": "default", "options": [] },
            { "id": "model", "category": "model", "type": "select", "currentValue": "sonnet", "options": [{ "value": "sonnet", "name": "Sonnet" }, { "value": "haiku", "name": "Haiku" }] },
        ]);
        assert_eq!(current_option(&options, "model").as_deref(), Some("sonnet"));
        assert_eq!(offered_option(&options, "model", "haiku").as_deref(), Some("model"));
        assert_eq!(offered_option(&options, "model", "opus"), None);
        assert_eq!(current_option(&Value::Null, "model"), None);
    }

    #[test]
    fn a_hosted_file_that_does_not_read_is_never_written_over() {
        let dir = store::test_dir("hosted-unreadable");
        let path = dir.join("hosted.json");
        let r = |id: &str| Remembered::new(Harness::Codex, "codex".into(), id.into(), "/r/app".into());
        remember_in(&path, r("t1")).unwrap();
        remember_in(&path, r("t2")).unwrap();
        // One already there isn't written again.
        let before = std::fs::read_to_string(&path).unwrap();
        remember_in(&path, r("t1")).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
        assert_eq!(store::read_or_default::<Vec<Remembered>>(&path), [r("t1"), r("t2")]);

        // A newer build's harness, and a write cut short.
        for bytes in [r#"[{"harness":"hal","account":"hal","id":"t0","cwd":"/r/app"}]"#, r#"[{"harness":"codex","#] {
            std::fs::write(&path, bytes).unwrap();
            let e = remember_in(&path, r("t3")).unwrap_err().to_string();
            assert!(e.starts_with("hosted.json doesn't read as a list of the sessions Codealong runs"), "{e}");
            assert_eq!(std::fs::read_to_string(&path).unwrap(), bytes);
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// hosted.json notes a turn while it runs: a later turn's note replaces it, and only the end
    /// of the turn noted takes it off, so a turn still noted at launch is one the app's end cut
    /// off. A file from before turns were noted reads as it was.
    #[test]
    fn a_turn_is_noted_while_it_runs() {
        let dir = store::test_dir("hosted-turns");
        let path = dir.join("hosted.json");
        let r = |id: &str| Remembered::new(Harness::Codex, "codex".into(), id.into(), "/r/app".into());
        remember_in(&path, r("t1")).unwrap();
        remember_in(&path, r("t2")).unwrap();
        let turns = || store::read_or_default::<Vec<Remembered>>(&path).into_iter().map(|r| (r.turn, r.paused_turn, r.paused_at)).collect::<Vec<_>>();
        note_turn_in(&path, "codex", "t1", 1_000, TurnMark::Active).unwrap();
        assert_eq!(turns(), [(Some(1_000), None, None), (None, None, None)]);
        note_turn_in(&path, "codex", "t1", 2_000, TurnMark::Active).unwrap();
        note_turn_in(&path, "codex", "t1", 1_000, TurnMark::Active).unwrap();
        assert_eq!(turns(), [(Some(2_000), None, None), (None, None, None)], "the turn before, heard late, leaves the next noted");
        note_turn_in(&path, "codex", "t1", 1_000, TurnMark::Done).unwrap();
        assert_eq!(turns(), [(Some(2_000), None, None), (None, None, None)], "and so does its end");
        // A late `Active(A)` after a newer `Paused(B)` must never set both `turn` and `paused_turn`.
        note_turn_in(&path, "codex", "t1", 2_000, TurnMark::Paused(2_500)).unwrap();
        assert_eq!(turns(), [(None, Some(2_000), Some(2_500)), (None, None, None)]);
        note_turn_in(&path, "codex", "t1", 1_000, TurnMark::Active).unwrap();
        note_turn_in(&path, "codex", "t1", 1_000, TurnMark::Paused(1_500)).unwrap();
        assert_eq!(turns(), [(None, Some(2_000), Some(2_500)), (None, None, None)], "older active/paused marks are ignored");
        // Resuming the same turn after answering its permission clears `paused_turn`.
        note_turn_in(&path, "codex", "t1", 2_000, TurnMark::Active).unwrap();
        assert_eq!(turns(), [(Some(2_000), None, None), (None, None, None)]);
        note_turn_in(&path, "codex", "t1", 2_000, TurnMark::Done).unwrap();
        assert_eq!(turns(), [(None, None, None), (None, None, None)]);
        note_turn_in(&path, "codex", "t9", 3_000, TurnMark::Active).unwrap();
        assert_eq!(turns(), [(None, None, None), (None, None, None)], "a session it doesn't have");
        assert!(!std::fs::read_to_string(&path).unwrap().contains("turn"));
        std::fs::write(&path, r#"[{"harness":"codex","account":"codex","id":"t1","cwd":"/r/app"}]"#).unwrap();
        assert_eq!(store::read_or_default::<Vec<Remembered>>(&path), [Remembered { tracks_pause: false, ..r("t1") }]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A session whose turn was cut off partway shows so, though its agent's record ended the
    /// turn as stopped: an error until it's seen, quiet after. Not while something else runs it,
    /// nor once its record has a prompt from after, and a turn that begins ends it.
    #[test]
    fn a_turn_cut_off_shows_until_it_goes_on() {
        let key = key_of(Harness::Codex, "test-cut-off", "s1");
        state().sessions.insert(key.clone(), Hosted { account: "test-cut-off".into(), id: "s1".into(), cwd: "/w".into(), cut_off: Some(1_000), ..Default::default() });
        let stopped = Session { live: false, status: Status::Idle, last_prompt_at: 1_500, last_activity: 9_000, ..crate::fixtures::session(&key) };
        let shown = |s: &Session, seen_at: i64| {
            let mut s = s.clone();
            overlay(&mut s, seen_at);
            (s.cut_off, s.status)
        };
        assert_eq!(shown(&stopped, 0), (Some(9_000), Status::Error));
        assert_eq!(shown(&stopped, 9_000), (Some(9_000), Status::Idle));
        assert_eq!(shown(&Session { live: true, ..stopped.clone() }, 0).0, None, "a terminal runs it");
        assert_eq!(shown(&Session { last_prompt_at: 1_000 + CUT_OFF_PROMPT_MS + 1, ..stopped.clone() }, 0), (None, Status::Idle), "it went on elsewhere");
        begin(state().sessions.get_mut(&key).unwrap());
        assert_eq!(state().sessions[&key].cut_off, None);
        // Each turn begins after the last, so its note is its own.
        let later = now_ms() + 60_000;
        state().sessions.get_mut(&key).unwrap().since = later;
        begin(state().sessions.get_mut(&key).unwrap());
        assert_eq!(state().sessions[&key].since, later + 1);
        state().sessions.remove(&key);
    }

    /// A turn its agent takes by itself after Codealong's has ended (a background command's
    /// notification woke it) is working while its records say so, and stuck once it's gone quiet,
    /// as a terminal session's is: one they say began then, or one that went on from Codealong's
    /// with what it wrote after. What they say of the turn Codealong ran, read after it ended,
    /// isn't, nor is a turn no process holds.
    #[test]
    fn a_turn_the_agent_takes_by_itself_is_working() {
        init(|_| {});
        let dir = store::test_dir("acp-own-turn");
        let account = "test-adapter-own-turn";
        let key = key_of(Harness::Claude, account, "s1");
        state().sessions.insert(key.clone(), Hosted { account: account.into(), id: "s1".into(), cwd: "/w".into(), loaded: true, since: 5_000, ..Default::default() });
        let working = Session { status: Status::Working, status_since: Some(6_000), last_activity: 6_500, ..crate::fixtures::session(&key) };
        let shown = |s: &Session| {
            let mut s = s.clone();
            overlay(&mut s, 0);
            (s.status, s.status_since)
        };
        assert_eq!(shown(&working), (Status::Unread, Some(6_500)), "no process holds it");
        stand_in(account, r#"while IFS= read -r line; do :; done"#, &dir);
        assert_eq!(shown(&working), (Status::Working, Some(6_000)));
        assert_eq!(shown(&Session { status: Status::Needs, stalled_since: Some(6_000), ..working.clone() }).0, Status::Needs);
        assert_eq!(shown(&Session { status_since: Some(4_000), ..working.clone() }), (Status::Working, Some(4_000)), "a notification taken in as Codealong's ended");
        assert_eq!(shown(&Session { status_since: Some(4_000), last_activity: 4_500, ..working.clone() }), (Status::Unread, Some(5_000)), "Codealong's own, which ended at 5,000");
        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A cut-off session sent something that can't be picked up again is as it was, still cut
    /// off: a carry-on that failed is tried again (reconnect.rs) rather than lost with the mark.
    #[test]
    fn a_pickup_that_fails_leaves_the_session_cut_off() {
        init(|_| {});
        let dir = store::test_dir("acp-pickup-fails");
        let account = "test-adapter-pickup-fails";
        let key = key_of(Harness::Codex, account, "s1");
        state().sessions.insert(key.clone(), Hosted { account: account.into(), id: "s1".into(), cwd: "/w".into(), since: 500, cut_off: Some(1_000), ..Default::default() });
        // It offers neither resume nor load, so the session can't be picked up in it.
        stand_in(account, r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; done"#, &dir);
        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "codex", "home": "/h" })).unwrap();
        assert!(send(&a, &key, "Carry on", None).is_err());
        let was = {
            let st = state();
            let h = &st.sessions[&key];
            (h.running, h.since, h.cut_off, h.not_cut_off)
        };
        assert_eq!(was, (false, 500, Some(1_000), None));
        // A paused session whose pickup fails also preserves its `not_cut_off` suppression marker.
        state().sessions.insert(key.clone(), Hosted { account: account.into(), id: "s1".into(), cwd: "/w".into(), since: 600, cut_off: None, not_cut_off: Some(2_000), ..Default::default() });
        assert!(send(&a, &key, "Follow up", None).is_err());
        let was_paused = {
            let st = state();
            let h = &st.sessions[&key];
            (h.running, h.since, h.cut_off, h.not_cut_off)
        };
        assert_eq!(was_paused, (false, 600, None, Some(2_000)));
        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A process that ends while a turn's prompt is with it cuts the turn off; one whose prompt
    /// hadn't gone yet just didn't go.
    #[test]
    fn a_process_that_ends_under_a_turn_cuts_it_off() {
        let account = "test-adapter-cut-under";
        let (went, waiting) = (key_of(Harness::Codex, account, "s1"), key_of(Harness::Codex, account, "s2"));
        let sent = Claim::default();
        assert!(sent.send());
        let hosted = |id: &str, turn: Claim| Hosted { account: account.into(), id: id.into(), cwd: "/w".into(), loaded: true, running: true, since: 1_000, turn: Some(turn), ..Default::default() };
        state().sessions.insert(went.clone(), hosted("s1", sent));
        state().sessions.insert(waiting.clone(), hosted("s2", Claim::default()));
        let_go(&mut state(), account);
        let cut = |key: &str| state().sessions.remove(key).unwrap().cut_off;
        assert_eq!((cut(&went), cut(&waiting)), (Some(1_000), None));

        // Its process leaves as the prompt comes: the turn is cut off, whichever hears it first.
        init(|_| {});
        let dir = store::test_dir("acp-cut-off");
        let script = r#"while IFS= read -r line; do printf '%s
' "$line" >> "$1"; case "$line" in *'"method":"session/prompt"'*) exit 0;; esac; done"#;
        let key = key_of(Harness::Codex, account, "s3");
        state().sessions.insert(key.clone(), Hosted { account: account.into(), id: "s3".into(), cwd: "/w".into(), loaded: true, ..Default::default() });
        stand_in(account, script, &dir);
        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "codex", "home": "/h" })).unwrap();
        assert_eq!(send(&a, &key, "Review it", None).unwrap().message, "Sent.");
        wait_until("the turn to end", 10, || !state().sessions[&key].running);
        assert!(state().sessions[&key].cut_off.is_some());
        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A hosted turn waiting on the user to answer a permission or form (such as Claude Code's
    /// `AskUserQuestion`) isn't cut off partway if its adapter exits: a restart must not carry it
    /// on and re-ask the question days later.
    #[test]
    fn a_turn_waiting_on_the_user_is_not_cut_off_when_its_process_ends() {
        let account = "test-adapter-wait-not-cut";
        let key = key_of(Harness::Claude, account, "s1");
        let sent = Claim::default();
        assert!(sent.send());
        let perm = Permission { rpc: json!("f1"), tool_call: "call-1".into(), label: "Asks you · Consolidate".into(), input: None, options: Vec::new(), plan: false, answering: false, asked_at: 1_500, form: None };
        state().sessions.insert(key.clone(), Hosted { account: account.into(), id: "s1".into(), cwd: "/w".into(), loaded: true, running: true, since: 1_000, turn: Some(sent), permissions: vec![perm], ..Default::default() });
        let_go(&mut state(), account);
        assert_eq!(state().sessions.remove(&key).unwrap().cut_off, None);

        // Live stand-in adapter: asks a form mid-turn, then exits before any answer arrives.
        init(|_| {});
        let dir = store::test_dir("acp-wait-cut");
        let form = r#"{"jsonrpc":"2.0","id":"f1","method":"elicitation/create","params":{"sessionId":"s2","toolCallId":"toolu_1","mode":"form","message":"Pick one.","requestedSchema":{"type":"object","properties":{"q":{"type":"string","title":"Consolidate","oneOf":[{"const":"Yes","title":"Yes"}]}}}}}"#;
        let script = format!(
            r#"while IFS= read -r line; do
printf '%s\n' "$line" >> "$1"
case "$line" in *'"method":"session/prompt"'*)
  printf '%s\n' '{form}'
  sleep 0.1
  exit 0
;; esac
done"#
        );
        let key2 = key_of(Harness::Claude, account, "s2");
        state().sessions.insert(key2.clone(), Hosted { account: account.into(), id: "s2".into(), cwd: "/w".into(), loaded: true, ..Default::default() });
        stand_in(account, &script, &dir);
        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "claude", "home": "/h" })).unwrap();
        assert_eq!(send(&a, &key2, "Audit schedules", None).unwrap().message, "Sent.");
        wait_until("the form to arrive", 10, || !state().sessions[&key2].permissions.is_empty() || !state().sessions[&key2].running);
        wait_until("the turn to end", 10, || !state().sessions[&key2].running);
        assert_eq!(state().sessions[&key2].cut_off, None, "a turn waiting on a form must not be marked cut off");
        state().sessions.remove(&key2);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `cancel_and_wait` calls off pending forms/permissions, sends `session/cancel`, and waits
    /// until the adapter finishes ending the turn so transcript writes land before archiving.
    #[test]
    fn cancel_and_wait_stops_a_pending_form_and_waits_for_the_turn_to_end() {
        init(|_| {});
        let account = "test-cancel-and-wait";
        let dir = store::test_dir("acp-cancel-wait");
        let form = r#"{"jsonrpc":"2.0","id":"f9","method":"elicitation/create","params":{"sessionId":"s1","toolCallId":"toolu_9","mode":"form","message":"Pick one.","requestedSchema":{"type":"object","properties":{"q":{"type":"string","title":"Consolidate","oneOf":[{"const":"Yes","title":"Yes"}]}}}}}"#;
        let script = format!(
            r#"pid=""
while IFS= read -r line; do
printf '%s\n' "$line" >> "$1"
case "$line" in
  *'"method":"session/prompt"'*)
    pid=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
    printf '%s\n' '{form}'
    ;;
  *'"method":"session/cancel"'*)
    sleep 0.08
    printf '{{"jsonrpc":"2.0","id":%s,"result":{{"stopReason":"cancelled"}}}}\n' "$pid"
    ;;
esac
done"#
        );
        let key = key_of(Harness::Claude, account, "s1");
        state().sessions.insert(key.clone(), Hosted { account: account.into(), id: "s1".into(), cwd: "/w".into(), loaded: true, ..Default::default() });
        stand_in(account, &script, &dir);
        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "claude", "home": "/h" })).unwrap();
        assert_eq!(send(&a, &key, "Audit schedules", None).unwrap().message, "Sent.");
        wait_until("the form to arrive", 10, || !state().sessions[&key].permissions.is_empty());
        cancel_and_wait(&key).unwrap();
        assert!(!state().sessions[&key].running, "cancel_and_wait must wait until the turn ends");
        assert!(state().sessions[&key].permissions.is_empty());
        assert_eq!(state().sessions[&key].cut_off, None);
        // Already idle and unloaded: succeeds as a no-op.
        state().sessions.get_mut(&key).unwrap().loaded = false;
        cancel_and_wait(&key).unwrap();
        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// When a hosted Codex adapter dies while waiting on a form (so `hosted.json` recorded
    /// `paused_turn` instead of `turn`), `board::codex_session` still sees an open rollout and
    /// sets `s.cut_off`; `overlay` clears it for that turn so `reconnect::cut_off_here` doesn't
    /// send "Carry on" after a restart, while preserving genuine later untracked cuts (such as a
    /// steered `startedNewTurn` or a turn cut off after a newer prompt).
    #[test]
    fn overlay_clears_stale_codex_cut_off_when_hosted_session_was_waiting_on_user() {
        let now = 1_800_000_000_000_i64;
        let account = "test-codex-stale-cut";
        let key = key_of(Harness::Codex, account, "c1");
        let began = now - 120_000;
        let paused_at = began + 5_000;
        state().sessions.insert(key.clone(), Hosted { account: account.into(), id: "c1".into(), cwd: "/w".into(), remembered: true, cut_off: None, not_cut_off: Some(paused_at), ..Default::default() });
        let mut s = Session { live: false, status: Status::Error, last_prompt_at: began + 500, turn_started_at: Some(began + 500), last_activity: paused_at, cut_off: Some(paused_at), ..crate::fixtures::session(&key) };
        overlay(&mut s, now - 200_000);
        assert_eq!((s.cut_off, s.status), (None, Status::Unread));
        assert!(!crate::reconnect::cut_off_here(&s));
        let board = crate::model::Board { lanes: vec![crate::fixtures::lane("/w", vec![s])], ..Default::default() };
        assert!(crate::reconnect::Continuer::default().due(&board, now, true).is_empty());

        // A second turn started inside 5 minutes (e.g. resumed in a terminal 1 minute later) keeps
        // its genuine cut-off.
        let mut later = Session { live: false, status: Status::Error, last_prompt_at: paused_at + 60_000, turn_started_at: Some(paused_at + 60_000), last_activity: now - 1_000, cut_off: Some(now - 1_000), ..crate::fixtures::session(&key) };
        overlay(&mut later, now - 200_000);
        assert_eq!((later.cut_off, later.status), (Some(now - 1_000), Status::Error));
        assert!(crate::reconnect::cut_off_here(&later));

        // A Codex `task_started` after the pause that did not advance `last_prompt_at` also keeps
        // its genuine cut-off.
        let mut new_task = Session { live: false, status: Status::Error, last_prompt_at: began + 500, turn_started_at: Some(paused_at + 30_000), last_activity: now - 1_000, cut_off: Some(now - 1_000), ..crate::fixtures::session(&key) };
        overlay(&mut new_task, now - 200_000);
        assert_eq!((new_task.cut_off, new_task.status), (Some(now - 1_000), Status::Error));
        assert!(crate::reconnect::cut_off_here(&new_task));

        // A session whose previous turn ended cleanly (`not_cut_off: None`, e.g. Codex `steer`
        // `startedNewTurn`) keeps its cut-off.
        state().sessions.get_mut(&key).unwrap().not_cut_off = None;
        let mut steered = Session { live: false, status: Status::Error, last_prompt_at: began, turn_started_at: Some(began), last_activity: now - 1_000, cut_off: Some(now - 1_000), ..crate::fixtures::session(&key) };
        overlay(&mut steered, now - 200_000);
        assert_eq!((steered.cut_off, steered.status), (Some(now - 1_000), Status::Error));
        assert!(crate::reconnect::cut_off_here(&steered));
        state().sessions.remove(&key);
    }

    /// Upgrading from a legacy `hosted.json` entry that omitted `turn` (and had no `paused_turn` /
    /// `tracks_pause`) preserves suppression for an existing open Codex rollout from before boot,
    /// while a new turn started after upgrade is still treated as cut off if interrupted.
    #[test]
    fn legacy_hosted_json_without_pause_tracking_suppresses_existing_open_codex_rollout() {
        let dir = store::test_dir("acp-legacy-hosted-migrate");
        let path = dir.join("hosted.json");
        let boot1 = 1_800_000_000_000_i64;
        let account = "test-codex-legacy-hosted";
        let raw = format!(
            r#"[{{"harness":"codex","account":"{account}","id":"legacy1","cwd":"/w"}},{{"harness":"codex","account":"{account}","id":"both_paused","cwd":"/w","turn":1000,"paused_turn":2000}},{{"harness":"codex","account":"{account}","id":"both_active","cwd":"/w","turn":3000,"paused_turn":2000}}]"#
        );
        std::fs::write(&path, &raw).unwrap();
        let loaded1 = load_remembered_in(&path, boot1);
        assert_eq!(loaded1.len(), 3);
        let key = key_of(Harness::Codex, account, "legacy1");
        let key_paused = key_of(Harness::Codex, account, "both_paused");
        let key_active = key_of(Harness::Codex, account, "both_active");
        for r in loaded1 {
            let k = key_of(r.harness, &r.account, &r.id);
            state().sessions.insert(k, r.into_hosted(boot1));
        }
        // Conflicting markers from an older writer resolve by timestamp order on load:
        // older `turn` + newer `paused_turn` suppresses carry-on; newer `turn` keeps `cut_off`.
        {
            let st = state();
            assert_eq!((st.sessions[&key_paused].cut_off, st.sessions[&key_paused].not_cut_off), (None, Some(boot1)));
            assert_eq!((st.sessions[&key_active].cut_off, st.sessions[&key_active].not_cut_off), (Some(3_000), None));
        }

        let acct = AccountCfg { name: account.into(), harness: "codex".into(), home: "/h".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None };
        let open = crate::codex::ThreadInfo { id: "legacy1".into(), cwd: "/w".into(), last_ts: boot1 - 30_000, turn_open: true, turn_started_at: Some(boot1 - 60_000), last_prompt_at: Some(boot1 - 60_000), ..Default::default() };
        let mut s = crate::codex::session::codex_session(&acct, &open, None, None, Some(false), false, boot1 - 120_000, boot1, None).unwrap();
        assert!(s.cut_off.is_some());
        overlay(&mut s, boot1 - 120_000);
        assert_eq!(s.cut_off, None, "legacy paused rollout must not auto-carry-on after upgrade");
        assert!(!crate::reconnect::cut_off_here(&s));

        // Conflicting old entry (`turn: 1000, paused_turn: 2000`) also suppresses carry-on.
        let mut sb = crate::codex::session::codex_session(&acct, &crate::codex::ThreadInfo { id: "both_paused".into(), ..open.clone() }, None, None, Some(false), false, boot1 - 120_000, boot1, None).unwrap();
        overlay(&mut sb, boot1 - 120_000);
        assert_eq!(sb.cut_off, None, "newer paused_turn must beat stale older turn on load");
        assert!(!crate::reconnect::cut_off_here(&sb));

        // A new terminal turn started after boot 1 (`boot1 + 10s`) gets cut off; even after a
        // SECOND server restart (`boot2 = boot1 + 60s`), the persisted migration boundary stays
        // fixed at `boot1`, so the intervening terminal cut-off is still preserved.
        let boot2 = boot1 + 60_000;
        let loaded2 = load_remembered_in(&path, boot2);
        let h2 = loaded2.into_iter().find(|r| r.id == "legacy1").unwrap().into_hosted(boot2);
        assert_eq!(h2.not_cut_off, Some(boot1), "second restart must not advance the legacy boundary");
        state().sessions.insert(key.clone(), h2);
        let newer = crate::codex::ThreadInfo { turn_started_at: Some(boot1 + 10_000), last_prompt_at: Some(boot1 + 10_000), last_ts: boot1 + 20_000, ..open };
        let mut s2 = crate::codex::session::codex_session(&acct, &newer, None, None, Some(false), false, boot1 - 120_000, boot2, None).unwrap();
        overlay(&mut s2, boot1 - 120_000);
        assert!(s2.cut_off.is_some(), "intervening terminal turn cut-off must survive a second restart");
        assert!(crate::reconnect::cut_off_here(&s2));

        state().sessions.remove(&key);
        state().sessions.remove(&key_paused);
        state().sessions.remove(&key_active);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A `send()` blocked in `session/resume` has `h.running == true` while `!s.live`: Mark as done
    /// (`idle::ending`) still routes to `Ending::Turn` -> `cancel_and_wait`, stopping the claim so
    /// no `session/prompt` goes out once `session/resume` finally answers; and archiving during
    /// pickup (`close_when_idle`) defers teardown until pickup completes and sends `session/close`.
    #[test]
    fn blocked_session_resume_is_stopped_by_done_before_prompt_sends() {
        init(|_| {});
        let account = "test-blocked-resume-done";
        let dir = store::test_dir("acp-blocked-resume");
        let gate = dir.join("release");
        let script = format!(
            r#"while IFS= read -r line; do
printf '%s\n' "$line" >> "$1"
case "$line" in
  *'"method":"session/resume"'*)
    id=${{line#*\"id\":}}; id=${{id%%,*}}
    while [ ! -f '{}' ]; do sleep 0.05; done
    printf '{{"jsonrpc":"2.0","id":%s,"result":{{"configOptions":[]}}}}\n' "$id" ;;
  *'"method":"session/close"'*)
    id=${{line#*\"id\":}}; id=${{id%%,*}}
    printf '{{"jsonrpc":"2.0","id":%s,"result":{{}}}}\n' "$id" ;;
esac
done"#,
            gate.display()
        );
        let key = key_of(Harness::Claude, account, "s-resume");
        state().sessions.insert(key.clone(), Hosted { account: account.into(), id: "s-resume".into(), cwd: "/w".into(), loaded: false, ..Default::default() });
        stand_in(account, &script, &dir);
        *state().agents[account].caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {}, "close": {} } });
        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "claude", "home": "/h" })).unwrap();
        let send_key = key.clone();
        let sender = std::thread::spawn(move || send(&a, &send_key, "Never send this", None));
        wait_until("session/resume written", 10, || heard(&dir).iter().any(|l| l.contains("session/resume")));

        let mut s = Session { live: false, status: Status::Idle, ..crate::fixtures::session(&key) };
        overlay(&mut s, 0);
        assert!(!s.live && s.hosted && s.status == Status::Working);
        let b = crate::model::Board { lanes: vec![crate::fixtures::lane("/w", vec![s.clone()])], ..Default::default() };
        assert!(crate::idle::ending(&b, &s, false).is_err());
        assert_eq!(crate::idle::ending(&b, &s, true), Ok(crate::idle::Ending::Turn));
        cancel_and_wait(&key).unwrap();
        // Archiving before the resume finishes must defer `session/close` until pickup lands.
        close_when_idle(&key);

        std::fs::write(&gate, "go").unwrap();
        let err = sender.join().unwrap().unwrap_err().to_string();
        assert!(err.contains("Stopped before it was sent"), "{err}");
        assert!(!heard(&dir).iter().any(|l| l.contains("session/prompt")), "prompt must never be written after Done cancelled pickup");
        wait_until("session/close written after pickup", 10, || heard(&dir).iter().any(|l| l.contains("session/close")));
        assert!(!state().sessions[&key].held, "worker must be closed after blocked resume completes");

        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `acp::adopt` claims its turn before blocking in `session/resume`, while the published board
    /// still shows `hosted == false` and `live == false`. Mark as done against that pre-adoption
    /// board must still detect the claim, stop the prompt, and close the worker once resume returns.
    #[test]
    fn blocked_adoption_is_stopped_by_done_against_pre_adoption_board() {
        init(|_| {});
        let account = "test-blocked-adopt-done";
        let dir = store::test_dir("acp-blocked-adopt");
        let gate = dir.join("release");
        let script = format!(
            r#"while IFS= read -r line; do
printf '%s\n' "$line" >> "$1"
case "$line" in
  *'"method":"session/resume"'*)
    id=${{line#*\"id\":}}; id=${{id%%,*}}
    while [ ! -f '{}' ]; do sleep 0.05; done
    printf '{{"jsonrpc":"2.0","id":%s,"result":{{"configOptions":[]}}}}\n' "$id" ;;
  *'"method":"session/close"'*)
    id=${{line#*\"id\":}}; id=${{id%%,*}}
    printf '{{"jsonrpc":"2.0","id":%s,"result":{{}}}}\n' "$id" ;;
esac
done"#,
            gate.display()
        );
        let key = key_of(Harness::Claude, account, "s-adopt");
        stand_in(account, &script, &dir);
        *state().agents[account].caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {}, "close": {} } });
        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "claude", "home": "/h" })).unwrap();
        let adopter = std::thread::spawn(move || adopt(&a, "s-adopt", Path::new("/w"), "Never send after adopt", None, None));
        wait_until("adopt session/resume written", 10, || heard(&dir).iter().any(|l| l.contains("session/resume")));

        // Board published before adoption has `hosted == false` and `live == false`.
        let pre = Session { hosted: false, live: false, status: Status::Idle, ..crate::fixtures::session(&key) };
        let b = crate::model::Board { lanes: vec![crate::fixtures::lane("/w", vec![pre.clone()])], ..Default::default() };
        assert!(crate::idle::ending(&b, &pre, false).is_err());
        assert_eq!(crate::idle::ending(&b, &pre, true), Ok(crate::idle::Ending::Turn));
        cancel_and_wait(&key).unwrap();
        close_when_idle(&key);

        std::fs::write(&gate, "go").unwrap();
        let err = adopter.join().unwrap().unwrap_err().to_string();
        assert!(err.contains("Stopped before it was sent"), "{err}");
        assert!(!heard(&dir).iter().any(|l| l.contains("session/prompt")), "adopted prompt must not be sent after Done");
        wait_until("session/close written after blocked adopt", 10, || heard(&dir).iter().any(|l| l.contains("session/close")));
        assert!(!state().sessions[&key].held);

        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// On a cold start, `adopt` registers its claim before `agent(a)` runs `initialize`. If Done
    /// runs while `initialize` is blocked, it sees the running claim and stops adoption before
    /// `session/resume` or `session/prompt` ever goes out.
    #[test]
    fn blocked_adoption_during_initialize_is_stopped_by_done() {
        init(|_| {});
        let account = "test-blocked-adopt-init";
        let dir = store::test_dir("acp-blocked-adopt-init");
        let gate = dir.join("release");
        let heard_path = dir.join("heard");
        let script_path = dir.join("adapter.sh");
        let script = format!(
            r#"#!/bin/sh
while IFS= read -r line; do
  printf '%s\n' "$line" >> '{}'
  case "$line" in
    *'"method":"initialize"'*)
      id=${{line#*\"id\":}}; id=${{id%%,*}}
      while [ ! -f '{}' ]; do sleep 0.05; done
      printf '{{"jsonrpc":"2.0","id":%s,"result":{{"protocolVersion":1,"agentCapabilities":{{"sessionCapabilities":{{"resume":{{}},"close":{{}}}}}}}}}}\n' "$id" ;;
  esac
done
"#,
            heard_path.display(),
            gate.display()
        );
        std::fs::write(&script_path, script).unwrap();
        let key = key_of(Harness::Claude, account, "s-adopt-init");
        let a: AccountCfg = serde_json::from_value(json!({
            "name": account,
            "harness": "claude",
            "home": dir.to_string_lossy(),
            "acp": format!("sh '{}'", script_path.display()),
        }))
        .unwrap();
        let adopter = std::thread::spawn(move || adopt(&a, "s-adopt-init", Path::new("/w"), "Never send", None, None));
        wait_until("initialize written", 10, || heard(&dir).iter().any(|l| l.contains("initialize")));

        let pre = Session { hosted: false, live: false, status: Status::Idle, ..crate::fixtures::session(&key) };
        let b = crate::model::Board { lanes: vec![crate::fixtures::lane("/w", vec![pre.clone()])], ..Default::default() };
        assert!(crate::idle::ending(&b, &pre, false).is_err());
        assert_eq!(crate::idle::ending(&b, &pre, true), Ok(crate::idle::Ending::Turn));
        cancel_and_wait(&key).unwrap();
        close_when_idle(&key);

        std::fs::write(&gate, "go").unwrap();
        let err = adopter.join().unwrap().unwrap_err().to_string();
        assert!(err.contains("Stopped before it was sent"), "{err}");
        assert!(!hosts(&key), "cancelled cold-start adoption must roll back its map entry");
        assert!(!heard(&dir).iter().any(|l| l.contains("session/resume") || l.contains("session/prompt")));

        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Stop during cold-start `adopt`'s `initialize` followed immediately by a second `send`
    /// before `initialize` completes: the stopped adoption must NOT erase the follow-up's claim
    /// when rolling back, and the second prompt must reach the session exactly once and persist.
    #[test]
    fn blocked_adoption_during_initialize_stop_then_second_send_reaches_session_once() {
        init(|_| {});
        let account = "test-adopt-init-stop-send";
        let dir = store::test_dir("acp-adopt-init-stop-send");
        let hosted_path = dir.join("hosted.json");
        let gate = dir.join("release");
        let heard_path = dir.join("heard");
        let script_path = dir.join("adapter.sh");
        let script = format!(
            r#"#!/bin/sh
while IFS= read -r line; do
  printf '%s\n' "$line" >> '{}'
  case "$line" in
    *'"method":"initialize"'*)
      id=${{line#*\"id\":}}; id=${{id%%,*}}
      while [ ! -f '{}' ]; do sleep 0.05; done
      printf '{{"jsonrpc":"2.0","id":%s,"result":{{"protocolVersion":1,"agentCapabilities":{{"sessionCapabilities":{{"resume":{{}},"close":{{}}}}}}}}}}\n' "$id" ;;
    *'"method":"session/resume"'*)
      id=${{line#*\"id\":}}; id=${{id%%,*}}
      printf '{{"jsonrpc":"2.0","id":%s,"result":{{"configOptions":[]}}}}\n' "$id" ;;
    *'"method":"session/prompt"'*)
      id=${{line#*\"id\":}}; id=${{id%%,*}}
      printf '{{"jsonrpc":"2.0","id":%s,"result":{{"stopReason":"end_turn"}}}}\n' "$id" ;;
  esac
done
"#,
            heard_path.display(),
            gate.display()
        );
        std::fs::write(&script_path, script).unwrap();
        let key = key_of(Harness::Claude, account, "s-stop-send");
        let a: AccountCfg = serde_json::from_value(json!({
            "name": account,
            "harness": "claude",
            "home": dir.to_string_lossy(),
            "acp": format!("sh '{}'", script_path.display()),
        }))
        .unwrap();
        let a1 = a.clone();
        let path1 = hosted_path.clone();
        let adopter = std::thread::spawn(move || adopt_inner(&a1, "s-stop-send", Path::new("/w"), "First prompt", None, None, Some(path1)));
        wait_until("initialize written", 10, || heard(&dir).iter().any(|l| l.contains("initialize")));

        // Issue Stop and a follow-up `send` BEFORE opening the `initialize` gate.
        cancel_and_wait(&key).unwrap();
        let a2 = a.clone();
        let k2 = key.clone();
        let sender = std::thread::spawn(move || send(&a2, &k2, "Second prompt", None));
        wait_until("follow-up send claimed entry", 10, || state().sessions.get(&key).is_some_and(|h| h.running && h.loading >= 2));

        std::fs::write(&gate, "go").unwrap();
        let adopt_err = adopter.join().unwrap().unwrap_err().0.to_string();
        assert!(adopt_err.contains("Stopped before it was sent"), "{adopt_err}");
        assert_eq!(sender.join().unwrap().unwrap().message, "Sent.");
        wait_until("second prompt completes", 10, || state().sessions.get(&key).is_some_and(|h| !h.running && h.loaded && h.held));

        let prompts: Vec<String> = heard(&dir).into_iter().filter(|l| l.contains(r#""method":"session/prompt""#)).collect();
        assert_eq!(prompts.len(), 1, "second prompt must reach the session exactly once: {prompts:?}");
        assert!(prompts[0].contains("Second prompt") && !prompts[0].contains("First prompt"), "{prompts:?}");
        let reloaded = load_remembered_in(&hosted_path, now_ms());
        assert!(reloaded.iter().any(|r| r.account == account && r.id == "s-stop-send"), "promoted session must be persisted in hosted.json");

        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Startup (`initialize`) failure during `adopt` preserves any previously remembered `Hosted`
    /// entry and surfaces queued-prompt failure in `h.error`, while a brand-new provisional
    /// adoption refuses concurrent queueing so prompts are never silently accepted and discarded.
    #[test]
    fn adopt_initialize_failure_preserves_prior_hosted_state_and_surfaces_queued_prompt_error() {
        init(|_| {});
        let account = "test-adopt-init-reject";
        let dir = store::test_dir("acp-adopt-init-reject");
        let gate = dir.join("release");
        let heard_path = dir.join("heard");
        let script_path = dir.join("adapter.sh");
        let script = format!(
            r#"#!/bin/sh
while IFS= read -r line; do
  printf '%s\n' "$line" >> '{}'
  case "$line" in
    *'"method":"initialize"'*)
      id=${{line#*\"id\":}}; id=${{id%%,*}}
      while [ ! -f '{}' ]; do sleep 0.05; done
      printf '{{"jsonrpc":"2.0","id":%s,"error":{{"code":-32000,"message":"auth failed"}}}}\n' "$id"
      exit 0 ;;
  esac
done
"#,
            heard_path.display(),
            gate.display()
        );
        std::fs::write(&script_path, script).unwrap();
        let a: AccountCfg = serde_json::from_value(json!({
            "name": account,
            "harness": "claude",
            "home": dir.to_string_lossy(),
            "acp": format!("sh '{}'", script_path.display()),
        }))
        .unwrap();

        // Part A: previously remembered unloaded session resumed via `adopt` with a queued send.
        let key_prior = key_of(Harness::Claude, account, "s-prior-fail");
        state().sessions.insert(
            key_prior.clone(),
            Hosted { account: account.into(), id: "s-prior-fail".into(), cwd: "/w".into(), loaded: false, since: 900, cut_off: Some(1_000), remembered: true, ..Default::default() },
        );
        let a1 = a.clone();
        let adopter = std::thread::spawn(move || adopt(&a1, "s-prior-fail", Path::new("/w"), "Carry on", None, None));
        wait_until("initialize written (prior)", 10, || heard(&dir).iter().any(|l| l.contains("initialize")));
        let q = send(&a, &key_prior, "Queued follow-up", None).unwrap();
        assert_eq!(q.message, "Queued: it goes after the current turn.");
        assert!(q.queued.is_some());
        std::fs::write(&gate, "go").unwrap();
        assert!(adopter.join().unwrap().is_err());
        {
            let st = state();
            let h = st.sessions.get(&key_prior).expect("previously remembered session must survive startup failure");
            assert_eq!((h.running, h.loading, h.since, h.cut_off, h.remembered), (false, 0, 900, Some(1_000), true));
            assert!(h.queue.is_empty());
            assert_eq!(h.returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["Queued follow-up"]);
            assert!(h.error.as_deref().is_some_and(|e| e.contains("What was sent while it was being picked up wasn't sent and was put back in the reply box.")), "{:?}", h.error);
        }
        state().sessions.remove(&key_prior);

        // Part B: brand-new provisional adoption refuses queueing while `initialize` is pending
        // and rolls back cleanly on rejection.
        let _ = std::fs::remove_file(&gate);
        let _ = std::fs::remove_file(&heard_path);
        let key_new = key_of(Harness::Claude, account, "s-new-fail");
        let a2 = a.clone();
        let adopter2 = std::thread::spawn(move || adopt(&a2, "s-new-fail", Path::new("/w"), "Initial", None, None));
        wait_until("initialize written (new)", 10, || heard(&dir).iter().any(|l| l.contains("initialize")));
        let q_err = send(&a, &key_new, "Concurrent send", None).unwrap_err().to_string();
        assert!(q_err.contains("still being picked up"), "{q_err}");
        std::fs::write(&gate, "go").unwrap();
        assert!(adopter2.join().unwrap().is_err());
        assert!(!hosts(&key_new), "failed provisional adoption must roll back");

        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// If `load` fails inside `start_mode` (Antigravity `session/set_config_option`) after
    /// `session/resume` already succeeded and Archive deferred `close_when_idle`, ownership
    /// (`h.held`) is already recorded and `Loading::drop` still closes the resumed worker.
    #[test]
    fn adopt_start_mode_error_after_archive_still_closes_worker() {
        init(|_| {});
        let account = "test-adopt-start-mode-err";
        let dir = store::test_dir("acp-adopt-start-mode-err");
        let app_home = dir.join("antigravity");
        let cli_home = dir.join("antigravity-cli");
        std::fs::create_dir_all(&app_home).unwrap();
        std::fs::create_dir_all(&cli_home).unwrap();
        std::fs::write(cli_home.join("settings.json"), r#"{"agentMode":"auto"}"#).unwrap();
        let opts = json!([{ "id": "mode", "category": "mode", "currentValue": "default", "options": [{ "value": "default" }, { "value": "auto" }] }]);
        let opts_path = dir.join("opts");
        std::fs::write(&opts_path, serde_json::to_string(&opts).unwrap()).unwrap();
        let gate = dir.join("release");
        let script = format!(
            r#"while IFS= read -r line; do
printf '%s\n' "$line" >> "$1"
id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
case "$line" in
  *'"method":"session/resume"'*) printf '{{"jsonrpc":"2.0","id":%s,"result":{{"configOptions":%s}}}}\n' "$id" "$(cat '{}')" ;;
  *'"method":"session/set_config_option"'*)
    while [ ! -f '{}' ]; do sleep 0.05; done
    printf '{{"jsonrpc":"2.0","id":%s,"error":{{"code":-32000,"message":"mode rejected"}}}}\n' "$id" ;;
  *'"method":"session/close"'*) printf '{{"jsonrpc":"2.0","id":%s,"result":{{}}}}\n' "$id" ;;
esac
done"#,
            opts_path.display(),
            gate.display()
        );
        let key = key_of(Harness::Antigravity, account, "s-sm-err");
        let mut cmd = Command::new(crate::procs::posix_tool("sh"));
        cmd.args(["-c", &script, "sh"]).arg(dir.join("heard"));
        let ag = connect_as(account, Some((Harness::Antigravity, app_home.clone())), None, cmd, std::fs::File::create(dir.join("log")).unwrap()).unwrap();
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {}, "close": {} } });
        state().agents.insert(account.into(), ag);

        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "antigravity", "home": app_home.to_string_lossy() })).unwrap();
        let adopter = std::thread::spawn(move || adopt_status(&a, "s-sm-err", Path::new("/w"), "Run", None, None));
        wait_until("start_mode set_config_option written", 10, || heard(&dir).iter().any(|l| l.contains("session/set_config_option")));
        assert!(state().sessions[&key].held, "load must record held immediately after session/resume");

        close_when_idle(&key);
        std::fs::write(&gate, "go").unwrap();
        let (err, adopted) = adopter.join().unwrap().unwrap_err();
        assert!(err.to_string().contains("mode rejected"), "{err}");
        assert!(adopted, "start_mode failure happens after pickup succeeded");
        wait_until("session/close sent after start_mode failure", 10, || heard(&dir).iter().any(|l| l.contains("session/close")));
        assert!(!state().sessions[&key].held, "deferred close must tear down the worker after start_mode error");

        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// If `start_mode`'s `session/set_config_option` fails without Archive, `load` records `h.held`
    /// for worker tracking/cleanup but leaves `h.loaded = false`, so the next `send` re-runs pickup
    /// and retries `session/set_config_option` (e.g. `"plan"`) before sending `session/prompt`.
    #[test]
    fn start_mode_failure_leaves_session_unloaded_so_next_send_retries_mode_before_prompt() {
        init(|_| {});
        let account = "test-start-mode-retry";
        let dir = store::test_dir("acp-start-mode-retry");
        let app_home = dir.join("antigravity");
        let cli_home = dir.join("antigravity-cli");
        std::fs::create_dir_all(&app_home).unwrap();
        std::fs::create_dir_all(&cli_home).unwrap();
        std::fs::write(cli_home.join("settings.json"), r#"{"agentMode":"plan"}"#).unwrap();
        let mode_opts = |cur: &str| json!([
            { "id": "mode", "category": "mode", "currentValue": cur, "options": [{ "value": "default" }, { "value": "plan" }] },
            { "id": "model", "category": "model", "currentValue": "gemini", "options": [{ "value": "gemini" }] },
        ]);
        let default_path = dir.join("default");
        let plan_path = dir.join("plan");
        std::fs::write(&default_path, serde_json::to_string(&mode_opts("default")).unwrap()).unwrap();
        std::fs::write(&plan_path, serde_json::to_string(&mode_opts("plan")).unwrap()).unwrap();
        let script = format!(
            r#"mode_attempts=0
while IFS= read -r line; do
printf '%s\n' "$line" >> "$1"
id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
case "$line" in
  *'"method":"session/resume"'*) printf '{{"jsonrpc":"2.0","id":%s,"result":{{"configOptions":%s}}}}\n' "$id" "$(cat '{}')" ;;
  *'"method":"session/set_config_option"'*)
    mode_attempts=$((mode_attempts + 1))
    if [ "$mode_attempts" -eq 1 ]; then
      printf '{{"jsonrpc":"2.0","id":%s,"error":{{"code":-32000,"message":"mode temporarily failed"}}}}\n' "$id"
    else
      printf '{{"jsonrpc":"2.0","id":%s,"result":{{"configOptions":%s}}}}\n' "$id" "$(cat '{}')"
    fi ;;
  *'"method":"session/prompt"'*) printf '{{"jsonrpc":"2.0","id":%s,"result":{{"stopReason":"end_turn"}}}}\n' "$id" ;;
esac
done"#,
            default_path.display(),
            plan_path.display()
        );
        let key = key_of(Harness::Antigravity, account, "s-sm-retry");
        let mut cmd = Command::new(crate::procs::posix_tool("sh"));
        cmd.args(["-c", &script, "sh"]).arg(dir.join("heard"));
        let ag = connect_as(account, Some((Harness::Antigravity, app_home.clone())), None, cmd, std::fs::File::create(dir.join("log")).unwrap()).unwrap();
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {}, "close": {} } });
        state().agents.insert(account.into(), ag);

        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "antigravity", "home": app_home.to_string_lossy() })).unwrap();
        let err = adopt(&a, "s-sm-retry", Path::new("/w"), "First prompt", None, None).unwrap_err().to_string();
        assert!(err.contains("mode temporarily failed"), "{err}");
        {
            let st = state();
            let h = &st.sessions[&key];
            assert!(h.held, "worker ownership must be recorded after session/resume");
            assert!(!h.loaded, "session must remain unloaded when start_mode fails so next send retries mode");
        }
        assert!(!heard(&dir).iter().any(|l| l.contains(r#""method":"session/prompt""#)));

        assert_eq!(send(&a, &key, "Second prompt", None).unwrap().message, "Sent.");
        wait_until("second prompt completes", 10, || state().sessions.get(&key).is_some_and(|h| !h.running && h.loaded));
        assert_eq!(current_option(&state().sessions[&key].options, "mode").as_deref(), Some("plan"));

        let lines = heard(&dir);
        let mode_pos: Vec<usize> = lines.iter().enumerate().filter(|(_, l)| l.contains(r#""method":"session/set_config_option""#) && l.contains(r#""value":"plan""#)).map(|(i, _)| i).collect();
        let prompt_pos: Vec<usize> = lines.iter().enumerate().filter(|(_, l)| l.contains(r#""method":"session/prompt""#)).map(|(i, _)| i).collect();
        assert_eq!(mode_pos.len(), 2, "second send must retry session/set_config_option: {lines:?}");
        assert_eq!(prompt_pos.len(), 1, "{lines:?}");
        assert!(mode_pos[1] < prompt_pos[0], "retried start_mode must run before session/prompt: {lines:?}");

        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `ready_options` takes the `Loading` guard under the `state()` lock that observes an
    /// unloaded session, so `release` / `can_release` refuse it while `switch` is blocked in
    /// cold-start `initialize`.
    #[test]
    fn release_is_refused_while_switch_is_blocked_in_initialize() {
        init(|_| {});
        let account = "test-switch-init-release";
        let dir = store::test_dir("acp-switch-init-release");
        let gate = dir.join("release");
        let heard_path = dir.join("heard");
        let opts = json!([{ "id": "model", "category": "model", "currentValue": "sonnet", "options": [{ "value": "sonnet" }, { "value": "opus" }] }]);
        let opts_after = json!([{ "id": "model", "category": "model", "currentValue": "opus", "options": [{ "value": "sonnet" }, { "value": "opus" }] }]);
        let opts_path = dir.join("opts");
        let opts_after_path = dir.join("opts_after");
        std::fs::write(&opts_path, serde_json::to_string(&opts).unwrap()).unwrap();
        std::fs::write(&opts_after_path, serde_json::to_string(&opts_after).unwrap()).unwrap();
        let script_path = dir.join("adapter.sh");
        let script = format!(
            r#"#!/bin/sh
while IFS= read -r line; do
  printf '%s\n' "$line" >> '{}'
  id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
  case "$line" in
    *'"method":"initialize"'*)
      while [ ! -f '{}' ]; do sleep 0.05; done
      printf '{{"jsonrpc":"2.0","id":%s,"result":{{"protocolVersion":1,"agentCapabilities":{{"sessionCapabilities":{{"resume":{{}},"close":{{}}}}}}}}}}\n' "$id" ;;
    *'"method":"session/resume"'*)
      printf '{{"jsonrpc":"2.0","id":%s,"result":{{"configOptions":%s}}}}\n' "$id" "$(cat '{}')" ;;
    *'"method":"session/set_config_option"'*)
      printf '{{"jsonrpc":"2.0","id":%s,"result":{{"configOptions":%s}}}}\n' "$id" "$(cat '{}')" ;;
  esac
done
"#,
            heard_path.display(),
            gate.display(),
            opts_path.display(),
            opts_after_path.display()
        );
        std::fs::write(&script_path, script).unwrap();
        let key = key_of(Harness::Claude, account, "s-switch-init");
        state().sessions.insert(
            key.clone(),
            Hosted { account: account.into(), id: "s-switch-init".into(), cwd: "/w".into(), loaded: false, remembered: true, ..Default::default() },
        );
        let a: AccountCfg = serde_json::from_value(json!({
            "name": account,
            "harness": "claude",
            "home": dir.to_string_lossy(),
            "acp": format!("sh '{}'", script_path.display()),
        }))
        .unwrap();
        let k_bg = key.clone();
        let switcher = std::thread::spawn(move || switch(&a, &k_bg, Switch::Model("opus"), None));
        wait_until("switch initialize written", 10, || heard(&dir).iter().any(|l| l.contains("initialize")));

        assert!(can_release(&key, Harness::Claude).unwrap_err().to_string().contains("being picked up"));
        assert!(release(&key, Harness::Claude).unwrap_err().to_string().contains("being picked up"));
        assert!(hosts(&key));

        std::fs::write(&gate, "go").unwrap();
        assert_eq!(switcher.join().unwrap().unwrap(), Switched::Now);
        assert_eq!(state().sessions[&key].loading, 0);

        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Adopting and then releasing a fixture-backed session adds it to and removes it from the
    /// fixture `hosted.json` (never touching this Mac's real `hosted.json`).
    #[test]
    fn adopt_and_release_round_trip_uses_fixture_hosted_file() {
        init(|_| {});
        let account = "test-adopt-release-fixture";
        let dir = store::test_dir("acp-adopt-release-fixture");
        let hosted_path = dir.join("hosted.json");
        let script = r#"while IFS= read -r line; do
printf '%s\n' "$line" >> "$1"
id=$(printf '%s' "$line" | sed -n 's/^{"id":\([0-9]*\),.*/\1/p')
case "$line" in
  *'"method":"session/resume"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"configOptions":[]}}\n' "$id" ;;
  *'"method":"session/close"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{}}\n' "$id" ;;
esac
done"#;
        stand_in(account, script, &dir);
        *state().agents[account].caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {}, "close": {} } });
        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "claude", "home": "/h" })).unwrap();
        let key = adopt_inner(&a, "s-rt", Path::new("/w"), "", None, None, Some(hosted_path.clone())).unwrap();
        assert!(load_remembered_in(&hosted_path, now_ms()).iter().any(|r| r.account == account && r.id == "s-rt"));

        assert!(release(&key, Harness::Claude).unwrap());
        assert!(!hosts(&key));
        assert!(heard(&dir).iter().any(|l| l.contains(r#""method":"session/close""#)));
        assert!(load_remembered_in(&hosted_path, now_ms()).is_empty(), "release must unremember from the session's fixture file");

        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Plain Stop (without archiving) during `adopt`'s `session/resume` cancels only the initial
    /// prompt while keeping `hosts(key)` and `hosted.json` consistent for later sends and restarts.
    #[test]
    fn plain_stop_during_adoption_keeps_session_remembered_for_later_send_and_restart() {
        init(|_| {});
        let account = "test-adopt-plain-stop";
        let dir = store::test_dir("acp-adopt-plain-stop");
        let hosted_path = dir.join("hosted.json");
        let gate = dir.join("release");
        let script = format!(
            r#"while IFS= read -r line; do
printf '%s\n' "$line" >> "$1"
case "$line" in
  *'"method":"session/resume"'*)
    id=${{line#*\"id\":}}; id=${{id%%,*}}
    while [ ! -f '{}' ]; do sleep 0.05; done
    printf '{{"jsonrpc":"2.0","id":%s,"result":{{"configOptions":[]}}}}\n' "$id" ;;
  *'"method":"session/prompt"'*)
    id=${{line#*\"id\":}}; id=${{id%%,*}}
    printf '{{"jsonrpc":"2.0","id":%s,"result":{{"stopReason":"end_turn"}}}}\n' "$id" ;;
esac
done"#,
            gate.display()
        );
        let key = key_of(Harness::Claude, account, "s-stop-adopt");
        stand_in(account, &script, &dir);
        *state().agents[account].caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {}, "close": {} } });
        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "claude", "home": "/h" })).unwrap();
        let a_bg = a.clone();
        let path_bg = hosted_path.clone();
        let adopter = std::thread::spawn(move || adopt_inner(&a_bg, "s-stop-adopt", Path::new("/w"), "Initial prompt", None, None, Some(path_bg)));
        wait_until("adopt session/resume written", 10, || heard(&dir).iter().any(|l| l.contains("session/resume")));

        // Plain Stop (no `close_when_idle`).
        cancel_and_wait(&key).unwrap();
        std::fs::write(&gate, "go").unwrap();
        let err = adopter.join().unwrap().unwrap_err().0.to_string();
        assert!(err.contains("Stopped before it was sent"), "{err}");
        assert!(!heard(&dir).iter().any(|l| l.contains("session/prompt")));
        {
            let st = state();
            let h = &st.sessions[&key];
            assert!(h.loaded && h.held && h.remembered, "plain Stop must preserve hosted + remembered state");
        }
        // Later send reuses the loaded worker and completes cleanly, and a restart still finds it.
        assert_eq!(send(&a, &key, "Follow up", None).unwrap().message, "Sent.");
        wait_until("follow-up prompt completes", 10, || !state().sessions[&key].running);
        let reloaded = load_remembered_in(&hosted_path, now_ms());
        assert!(reloaded.iter().any(|r| r.account == account && r.id == "s-stop-adopt"), "cold restart must still remember the adopted session");

        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An already-loaded `send()` must not construct and drop `Loading(key)` eagerly, which would
    /// decrement another in-flight operation's `h.loading` count.
    #[test]
    fn already_loaded_send_does_not_decrement_other_loading_count() {
        init(|_| {});
        let account = "test-loaded-send-loading-count";
        let dir = store::test_dir("acp-loaded-send-loading");
        let script = r#"while IFS= read -r line; do
printf '%s\n' "$line" >> "$1"
case "$line" in
  *'"method":"session/prompt"'*)
    id=${line#*\"id\":}; id=${id%%,*}
    printf '{"jsonrpc":"2.0","id":%s,"result":{"stopReason":"end_turn"}}\n' "$id" ;;
esac
done"#;
        let key = key_of(Harness::Claude, account, "s-loaded");
        state().sessions.insert(key.clone(), Hosted { account: account.into(), id: "s-loaded".into(), cwd: "/w".into(), loaded: true, held: true, loading: 1, ..Default::default() });
        stand_in(account, script, &dir);
        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "claude", "home": "/h" })).unwrap();
        assert_eq!(send(&a, &key, "Hi", None).unwrap().message, "Sent.");
        wait_until("prompt finished", 10, || !state().sessions[&key].running);
        assert_eq!(state().sessions[&key].loading, 1, "already-loaded send must leave another operation's loading count intact");

        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// If Archive (`close_when_idle`) runs while `adopt` is tuning options and the adapter rejects
    /// `session/set_config_option`, `abandon` must preserve `close_after_turn` so `Loading::drop`
    /// still sends `session/close` and frees the held worker.
    #[test]
    fn adopt_tuning_error_after_archive_still_closes_worker() {
        init(|_| {});
        let account = "test-adopt-tune-err-close";
        let dir = store::test_dir("acp-adopt-tune-err");
        let gate = dir.join("release");
        let opts = json!([{ "id": "model", "category": "model", "currentValue": "sonnet", "options": [{ "value": "sonnet" }, { "value": "opus" }] }]);
        let opts_path = dir.join("opts");
        std::fs::write(&opts_path, serde_json::to_string(&opts).unwrap()).unwrap();
        let script = format!(
            r#"while IFS= read -r line; do
printf '%s\n' "$line" >> "$1"
case "$line" in
  *'"method":"session/resume"'*)
    id=${{line#*\"id\":}}; id=${{id%%,*}}
    printf '{{"jsonrpc":"2.0","id":%s,"result":{{"configOptions":%s}}}}\n' "$id" "$(cat '{}')" ;;
  *'"method":"session/set_config_option"'*)
    id=${{line#*\"id\":}}; id=${{id%%,*}}
    while [ ! -f '{}' ]; do sleep 0.05; done
    printf '{{"jsonrpc":"2.0","id":%s,"error":{{"code":-32000,"message":"bad option"}}}}\n' "$id" ;;
  *'"method":"session/close"'*)
    id=${{line#*\"id\":}}; id=${{id%%,*}}
    printf '{{"jsonrpc":"2.0","id":%s,"result":{{}}}}\n' "$id" ;;
esac
done"#,
            opts_path.display(),
            gate.display()
        );
        let key = key_of(Harness::Claude, account, "s-tune-err");
        stand_in(account, &script, &dir);
        *state().agents[account].caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {}, "close": {} } });
        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "claude", "home": "/h" })).unwrap();
        let adopter = std::thread::spawn(move || adopt(&a, "s-tune-err", Path::new("/w"), "Run after tune", Some("opus"), None));
        wait_until("set_config_option written", 10, || heard(&dir).iter().any(|l| l.contains("session/set_config_option")));

        // Archive while `tune` is blocked -> defers `close_after_turn`.
        close_when_idle(&key);
        std::fs::write(&gate, "go").unwrap();
        let err = adopter.join().unwrap().unwrap_err().to_string();
        assert!(err.contains("bad option"), "{err}");
        wait_until("session/close sent after tune failure", 10, || heard(&dir).iter().any(|l| l.contains("session/close")));
        assert!(!state().sessions[&key].held, "worker must be closed after tune error on archived adoption");

        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// After `cancel` drains an autonomous Claude turn's ACP form while the Claude registry still
    /// reports `"waiting"`, the real `overlay` must preserve `s.turn_open` so `wait_turn_stopped`
    /// keeps waiting until the registry becomes `"idle"`.
    #[test]
    fn done_waits_after_form_drain_while_claude_registry_is_still_waiting() {
        init(|_| {});
        let account = "test-waiting-after-form-drain";
        let dir = store::test_dir("acp-waiting-form-drain");
        let script = r#"while IFS= read -r line; do
printf '%s\n' "$line" >> "$1"
case "$line" in
  *'"method":"session/cancel"'*) exit 0 ;;
esac
done"#;
        let key = key_of(Harness::Claude, account, "s-wait");
        let perm = Permission { rpc: json!("f-wait"), tool_call: "t1".into(), label: crate::board::asks_you("Pick"), input: None, options: Vec::new(), plan: false, answering: false, asked_at: 2_500, form: None };
        state().sessions.insert(key.clone(), Hosted { account: account.into(), id: "s-wait".into(), cwd: "/w".into(), loaded: true, running: false, since: 1_000, permissions: vec![perm], ..Default::default() });
        stand_in(account, script, &dir);

        let acct = AccountCfg { name: account.into(), harness: "claude".into(), home: "/h".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None };
        let key_for_compose = key.clone();
        let compose = move |reg_status: &str| {
            let reg = crate::claude::RegistryEntry { pid: 1, session_id: "s-wait".into(), cwd: "/w".into(), started_at: Some(1_000), status: reg_status.into(), status_updated_at: Some(2_000), ..Default::default() };
            let quiet = crate::claude::session::Quiet { hosted_turn: has_turn(&key_for_compose), ..Default::default() };
            let mut s = crate::claude::session::claude_session(&acct, Some(&reg), None, 0, 3_000, &quiet).unwrap();
            overlay(&mut s, 0);
            s
        };
        let pre = compose("waiting");
        assert_eq!((pre.status, pre.stalled_since, pre.turn_open), (Status::Needs, None, true));

        // Cancel drains the pending ACP form and the adapter exits (`!h.alive`), while Claude's
        // live registry entry still reports `"waiting"`: `overlay` must preserve `turn_open` while
        // `s.live` is true so `wait_turn_stopped` waits until the registry transitions to `"idle"`.
        cancel_and_wait(&key).unwrap();
        wait_until("adapter exits on cancel", 10, || !state().sessions.get(&key).is_some_and(|h| h.loaded));
        let after_drain = compose("waiting");
        assert!(after_drain.live && after_drain.turn_open, "overlay must preserve turn_open while live registry is still waiting after adapter exit");

        let is_idle = Arc::new(AtomicBool::new(false));
        let flag = is_idle.clone();
        let (handle, _) = crate::engine::Handle::for_tests_refreshing(
            crate::model::Board { lanes: vec![crate::fixtures::lane("/w", vec![after_drain])], ..Default::default() },
            move || {
                let s = compose(if flag.load(Ordering::SeqCst) { "idle" } else { "waiting" });
                crate::model::Board { lanes: vec![crate::fixtures::lane("/w", vec![s])], ..Default::default() }
            },
        );
        let done = Arc::new(AtomicBool::new(false));
        let done_bg = done.clone();
        let h_bg = handle.clone();
        let k_bg = key.clone();
        let waiter = std::thread::spawn(move || {
            crate::idle::wait_turn_stopped(&h_bg, &k_bg, Duration::from_secs(5)).unwrap();
            done_bg.store(true, Ordering::SeqCst);
        });
        std::thread::sleep(Duration::from_millis(120));
        assert!(!done.load(Ordering::SeqCst), "Done must wait while registry is still waiting");
        is_idle.store(true, Ordering::SeqCst);
        handle.hosted_changed();
        waiter.join().unwrap();
        assert!(done.load(Ordering::SeqCst));

        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `cancel_begin` checks `handing_over` under the `state()` lock before mutating the session,
    /// so a cancel arriving at the handover boundary leaves permissions, queue, and claim intact.
    #[test]
    fn cancel_rejects_under_state_lock_when_handover_begins_without_draining_permissions() {
        let key = key_of(Harness::Claude, "test-cancel-handover-race", "s1");
        let claim = Claim::already_sent();
        let perm = Permission { rpc: json!(1), tool_call: "t1".into(), label: "Run".into(), input: None, options: Vec::new(), plan: false, answering: false, asked_at: 100, form: None };
        let mut st = State::default();
        st.sessions.insert(
            key.clone(),
            Hosted { account: "test-cancel-handover-race".into(), id: "s1".into(), cwd: "/w".into(), loaded: true, running: true, turn: Some(claim.clone()), permissions: vec![perm], queue: vec![queue::make("next".into())], ..Default::default() },
        );
        let err = cancel_begin(&mut st, &key, true).err().expect("handover must reject cancel");
        assert!(err.to_string().contains("updating its server"), "{err}");
        let h = &st.sessions[&key];
        assert_eq!(h.permissions.len(), 1, "permissions must not be drained when handover rejects cancel");
        assert_eq!(h.queue.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["next"]);
        assert_eq!(h.cancelling, 0);
        assert!(!claim.is_cancelled());
    }

    /// Cancelling a harness-observed Codex turn (`h.running == false`, e.g. started by steering's
    /// `startedNewTurn`) records a pause boundary in memory and `hosted.json`, so if the adapter
    /// exits on `session/cancel` before writing `turn_aborted`, neither immediate overlay nor a
    /// server restart triggers automatic "Carry on" — while a later genuine turn still does.
    #[test]
    fn cancelling_a_steered_new_turn_suppresses_cut_off_on_adapter_exit_and_restart() {
        init(|_| {});
        let dir = store::test_dir("acp-cancel-steered-new-turn");
        let hosted_path = dir.join("hosted.json");
        let account = "test-cancel-steered-codex";
        let key = key_of(Harness::Codex, account, "c-steer");
        remember_in(&hosted_path, Remembered::new(Harness::Codex, account.into(), "c-steer".into(), "/w".into())).unwrap();
        let script = r#"while IFS= read -r line; do
printf '%s\n' "$line" >> "$1"
case "$line" in
  *'"method":"session/cancel"'*) exit 0 ;;
esac
done"#;
        let prior_end = now_ms() - 10_000;
        let steered_start = now_ms() - 5_000;
        state().sessions.insert(
            key.clone(),
            Hosted { account: account.into(), id: "c-steer".into(), cwd: "/w".into(), loaded: true, held: true, running: false, since: prior_end, remembered: true, remembered_file: Some(hosted_path.clone()), ..Default::default() },
        );
        stand_in(account, script, &dir);

        cancel_and_wait(&key).unwrap();
        wait_until("adapter to exit on session/cancel", 10, || !state().sessions.get(&key).is_some_and(|h| h.loaded));
        let paused_at = state().sessions[&key].not_cut_off.expect("cancel must record pause boundary for non-running turn");
        assert!(paused_at >= steered_start);

        let acct = AccountCfg { name: account.into(), harness: "codex".into(), home: "/h".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None };
        let open = crate::codex::ThreadInfo { id: "c-steer".into(), cwd: "/w".into(), last_ts: steered_start + 1_000, turn_open: true, turn_started_at: Some(steered_start), last_prompt_at: Some(prior_end - 5_000), ..Default::default() };
        let mut s = crate::codex::session::codex_session(&acct, &open, None, None, Some(false), false, prior_end - 20_000, paused_at + 1_000, None).unwrap();
        assert!(s.cut_off.is_some());
        overlay(&mut s, prior_end - 20_000);
        assert_eq!(s.cut_off, None, "cancelled steered turn must not auto-carry-on after adapter exit");
        assert!(!crate::reconnect::cut_off_here(&s));

        // Simulate a server restart reloading from `hosted.json`.
        let reloaded = load_remembered_in(&hosted_path, paused_at + 2_000).into_iter().find(|r| r.id == "c-steer").unwrap().into_hosted(paused_at + 2_000);
        assert_eq!((reloaded.cut_off, reloaded.not_cut_off), (None, Some(paused_at)));
        state().sessions.insert(key.clone(), reloaded);

        let mut after_restart = crate::codex::session::codex_session(&acct, &open, None, None, Some(false), false, prior_end - 20_000, paused_at + 2_000, None).unwrap();
        overlay(&mut after_restart, prior_end - 20_000);
        assert_eq!(after_restart.cut_off, None, "restart must keep suppressing the cancelled steered turn");
        assert!(!crate::reconnect::cut_off_here(&after_restart));

        // A later genuine turn started after the cancellation keeps its cut-off.
        let later_turn = crate::codex::ThreadInfo { turn_started_at: Some(paused_at + 10_000), last_prompt_at: Some(paused_at + 10_000), last_ts: paused_at + 15_000, ..open };
        let mut later = crate::codex::session::codex_session(&acct, &later_turn, None, None, Some(false), false, prior_end - 20_000, paused_at + 20_000, None).unwrap();
        overlay(&mut later, prior_end - 20_000);
        assert!(later.cut_off.is_some(), "a genuine later turn must preserve its cut-off");
        assert!(crate::reconnect::cut_off_here(&later));

        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// If the adapter exits and `stopped()` / `let_go()` removes it between `cancel_begin` and
    /// `cancel_finish`, `cancel_finish` still persists `TurnMark::Paused` to `hosted.json` using
    /// the captured cancellation rather than bailing on a second agent lookup and leaving an
    /// `Active` marker that would trigger Carry on after a restart.
    #[test]
    fn cancel_persists_pause_when_adapter_exits_between_begin_and_write() {
        init(|_| {});
        let dir = store::test_dir("acp-cancel-exit-race");
        let hosted_path = dir.join("hosted.json");
        let account = "test-cancel-exit-race";
        let key = key_of(Harness::Codex, account, "s-exit-race");
        let began = now_ms() - 5_000;
        remember_in(&hosted_path, Remembered::new(Harness::Codex, account.into(), "s-exit-race".into(), "/w".into())).unwrap();
        note_turn_in(&hosted_path, account, "s-exit-race", began, TurnMark::Active).unwrap();
        let script = r#"while IFS= read -r line; do
printf '%s\n' "$line" >> "$1"
case "$line" in *'"method":"test/exit"'*) exit 0 ;; esac
done"#;
        let ag = stand_in(account, script, &dir);
        state().sessions.insert(
            key.clone(),
            Hosted { account: account.into(), id: "s-exit-race".into(), cwd: "/w".into(), loaded: true, held: true, running: true, turn: Some(Claim::already_sent()), since: began, note_seq: began, remembered: true, remembered_file: Some(hosted_path.clone()), ..Default::default() },
        );

        let asked = {
            let mut st = state();
            cancel_begin(&mut st, &key, false).unwrap().0.expect("cancel_begin must accept live running turn")
        };
        let (cancel_id, at) = (asked.cancel_id, asked.at);
        // Adapter dies and `stopped()` -> `let_go()` clears `st.agents` and takes `h.turn` before
        // `cancel_finish` runs.
        ag.client.notify("test/exit", json!({})).unwrap();
        wait_until("adapter exit to clear state", 10, || {
            let st = state();
            !st.agents.contains_key(account) && st.sessions[&key].turn.is_none() && asked.ag.client.is_closed()
        });

        let _ = cancel_finish(&key, Some(asked));
        {
            let st = state();
            let h = &st.sessions[&key];
            assert_eq!(h.cancelling, 0);
            assert_eq!(h.cut_off, None);
            assert!(h.not_cut_off.is_some());
        }
        let disk: Vec<Remembered> = store::read_or_default(&hosted_path);
        let r = disk.iter().find(|r| r.id == "s-exit-race").unwrap();
        assert_eq!((r.turn, r.paused_turn, r.paused_at), (None, Some(cancel_id), Some(at)));
        let reloaded = load_remembered_in(&hosted_path, at + 1_000).into_iter().find(|r| r.id == "s-exit-race").unwrap().into_hosted(at + 1_000);
        assert_eq!((reloaded.cut_off, reloaded.not_cut_off), (None, Some(at)));

        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Two remembered sessions on one account share its adapter process: cancelling an unloaded
    /// session while another session on that account keeps the adapter alive must fail without
    /// mutating the unloaded session's in-memory or persisted `cut_off` recovery state.
    #[test]
    fn cancel_on_unloaded_session_sharing_live_adapter_preserves_cut_off() {
        init(|_| {});
        let dir = store::test_dir("acp-cancel-shared-acct");
        let hosted_path = dir.join("hosted.json");
        let account = "test-cancel-shared-acct";
        let key_unloaded = key_of(Harness::Codex, account, "s-unloaded");
        let key_loaded = key_of(Harness::Codex, account, "s-loaded");
        remember_in(&hosted_path, Remembered::new(Harness::Codex, account.into(), "s-unloaded".into(), "/w".into())).unwrap();
        remember_in(&hosted_path, Remembered::new(Harness::Codex, account.into(), "s-loaded".into(), "/w".into())).unwrap();
        note_turn_in(&hosted_path, account, "s-unloaded", 1_000, TurnMark::Active).unwrap();
        let script = r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; done"#;
        stand_in(account, script, &dir);
        state().sessions.insert(
            key_unloaded.clone(),
            Hosted { account: account.into(), id: "s-unloaded".into(), cwd: "/w".into(), loaded: false, running: false, cut_off: Some(1_000), note_seq: 1_000, remembered: true, remembered_file: Some(hosted_path.clone()), ..Default::default() },
        );
        state().sessions.insert(
            key_loaded.clone(),
            Hosted { account: account.into(), id: "s-loaded".into(), cwd: "/w".into(), loaded: true, running: false, remembered: true, remembered_file: Some(hosted_path.clone()), ..Default::default() },
        );

        let err = cancel(&key_unloaded).unwrap_err();
        assert!(err.to_string().contains("isn't running"), "{err}");
        {
            let st = state();
            let h = &st.sessions[&key_unloaded];
            assert_eq!((h.cut_off, h.not_cut_off, h.cancelling), (Some(1_000), None, 0));
        }
        let disk: Vec<Remembered> = store::read_or_default(&hosted_path);
        let r = disk.iter().find(|r| r.id == "s-unloaded").unwrap();
        assert_eq!((r.turn, r.paused_turn, r.paused_at), (Some(1_000), None, None), "unloaded session recovery state must survive");

        // The loaded sibling session on the same live adapter still cancels normally.
        cancel(&key_loaded).unwrap();
        wait_until("cancel for loaded session", 10, || heard(&dir).iter().any(|l| l.contains(r#""sessionId":"s-loaded""#)));
        assert!(!heard(&dir).iter().any(|l| l.contains(r#""sessionId":"s-unloaded""#)));

        state().sessions.remove(&key_unloaded);
        state().sessions.remove(&key_loaded);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// When Stop arrives while `h.running` is still true for a prior `session/prompt` (e.g.
    /// `run_turn_loop` applying a queued model switch after the prompt returned while a steered
    /// `startedNewTurn` is running), the prior prompt's successful completion (`TurnMark::Done`)
    /// must not wipe the cancellation's pause boundary in memory or `hosted.json`.
    #[test]
    fn cancel_during_running_prior_prompt_preserves_steered_pause_when_prior_prompt_succeeds() {
        init(|_| {});
        let dir = store::test_dir("acp-cancel-steered-prior-running");
        let hosted_path = dir.join("hosted.json");
        let account = "test-cancel-steered-prior";
        let key = key_of(Harness::Codex, account, "c-steer-prior");
        remember_in(&hosted_path, Remembered::new(Harness::Codex, account.into(), "c-steer-prior".into(), "/w".into())).unwrap();
        let script = r#"prompt_id=""
switch_id=""
while IFS= read -r line; do
printf '%s\n' "$line" >> "$1"
id=$(printf '%s' "$line" | sed -n 's/^{"id":\([0-9]*\),.*/\1/p')
case "$line" in
  *'"method":"session/prompt"'*) prompt_id="$id" ;;
  *'"method":"test/end_prompt"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"stopReason":"end_turn"}}\n' "$prompt_id" ;;
  *'"method":"session/set_config_option"'*) switch_id="$id" ;;
  *'"method":"session/cancel"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"configOptions":[]}}\n' "$switch_id" ;;
  *'"method":"test/exit"'*) exit 0 ;;
esac
done"#;
        let options = json!([{ "id": "model", "category": "model", "type": "select", "currentValue": "gpt-5", "options": [{ "value": "gpt-5" }, { "value": "o3" }] }]);
        state().sessions.insert(
            key.clone(),
            Hosted { account: account.into(), id: "c-steer-prior".into(), cwd: "/w".into(), loaded: true, held: true, options, remembered: true, remembered_file: Some(hosted_path.clone()), ..Default::default() },
        );
        let ag = stand_in(account, script, &dir);
        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "codex", "home": "/h" })).unwrap();
        assert_eq!(send(&a, &key, "First turn", None).unwrap().message, "Sent.");
        wait_until("prompt written", 10, || heard(&dir).iter().any(|l| l.contains(r#""method":"session/prompt""#)));
        // Queue a model switch and finish the prompt so `run_turn_loop` stays `h.running == true`
        // inside `apply_queued_switch` when a steered `startedNewTurn` and Stop arrive.
        set(&key, |h| h.pending_model = Some("o3".into()));
        ag.client.notify("test/end_prompt", json!({})).unwrap();
        wait_until("queued model switch started", 10, || heard(&dir).iter().any(|l| l.contains(r#""method":"session/set_config_option""#)));
        assert!(state().sessions[&key].running, "prior turn must still hold h.running during queued switch");

        let steered_start = now_ms();
        cancel(&key).unwrap();
        wait_until("prior turn to finish ok after cancel", 10, || !state().sessions[&key].running);
        // Adapter exits before writing `turn_aborted` for the steered turn.
        ag.client.notify("test/exit", json!({})).unwrap();
        wait_until("adapter exit", 10, || !state().sessions[&key].loaded);

        let paused_at = state().sessions[&key].not_cut_off.expect("prior prompt Ok completion must keep cancel pause boundary");
        assert!(paused_at >= steered_start);
        assert_eq!(state().sessions[&key].cut_off, None);

        let open = crate::codex::ThreadInfo { id: "c-steer-prior".into(), cwd: "/w".into(), last_ts: steered_start + 1_000, turn_open: true, turn_started_at: Some(steered_start), last_prompt_at: Some(steered_start - 5_000), ..Default::default() };
        let mut s = crate::codex::session::codex_session(&a, &open, None, None, Some(false), false, 0, paused_at + 1_000, None).unwrap();
        assert!(s.cut_off.is_some());
        overlay(&mut s, 0);
        assert_eq!(s.cut_off, None, "steered turn cancelled while prior prompt finished must not Carry on");
        assert!(!crate::reconnect::cut_off_here(&s));

        let reloaded = load_remembered_in(&hosted_path, paused_at + 2_000).into_iter().find(|r| r.id == "c-steer-prior").unwrap().into_hosted(paused_at + 2_000);
        assert_eq!((reloaded.cut_off, reloaded.not_cut_off), (None, Some(paused_at)));

        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A non-running `cancel_begin` reserves a strictly increasing `hosted.json` note id under
    /// `state()` without moving `h.since`, so a `begin()` in the exact same millisecond gets a
    /// strictly greater id and a delayed pause write arriving after the new turn's `Active` write
    /// cannot replace it.
    #[test]
    fn same_tick_cancel_and_begin_reserve_distinct_note_ids_across_reverse_writes() {
        let dir = store::test_dir("acp-same-tick-note-id");
        let hosted_path = dir.join("hosted.json");
        let account = "test-same-tick-note-id";
        let key = key_of(Harness::Codex, account, "s-same-tick");
        remember_in(&hosted_path, Remembered::new(Harness::Codex, account.into(), "s-same-tick".into(), "/w".into())).unwrap();
        let script = r#"while IFS= read -r line; do :; done"#;
        let ag = stand_in(account, script, &dir);
        let prior_end = now_ms() - 10_000;
        let mut st = State::default();
        st.agents.insert(account.into(), ag);
        st.sessions.insert(
            key.clone(),
            Hosted { account: account.into(), id: "s-same-tick".into(), cwd: "/w".into(), loaded: true, running: false, since: prior_end, remembered: true, remembered_file: Some(hosted_path.clone()), ..Default::default() },
        );

        let asked = cancel_begin(&mut st, &key, false).unwrap().0.expect("cancel_begin must accept loaded session");
        let h = st.sessions.get_mut(&key).unwrap();
        assert_eq!(h.since, prior_end, "non-running cancel must not advance h.since");
        let _turn = begin(h);
        let new_began = h.since;
        assert!(new_began > asked.cancel_id, "begin ({new_began}) must be strictly greater than cancel_id ({})", asked.cancel_id);

        // Pin `h.since` ahead of the wall clock so `now_ms()` cannot rescue a missing reservation:
        // `cancel_begin` and `begin` must still allocate strictly distinct ids.
        let pinned = now_ms() + 60_000;
        h.running = false;
        h.turn = None;
        h.since = pinned;
        let asked2 = cancel_begin(&mut st, &key, false).unwrap().0.expect("second cancel_begin must accept loaded session");
        let h = st.sessions.get_mut(&key).unwrap();
        assert_eq!(h.since, pinned, "non-running cancel must leave h.since intact");
        let _turn2 = begin(h);
        let new_began2 = h.since;
        assert!(new_began2 > asked2.cancel_id, "pinned begin ({new_began2}) must be strictly greater than cancel_id ({})", asked2.cancel_id);

        // Reverse-order persistence: new turn's Active lands first, then delayed cancel's Paused.
        note_turn_in(&hosted_path, account, "s-same-tick", new_began2, TurnMark::Active).unwrap();
        note_turn_in(&hosted_path, account, "s-same-tick", asked2.cancel_id, TurnMark::Paused(asked2.at)).unwrap();
        let disk: Vec<Remembered> = store::read_or_default(&hosted_path);
        let r = disk.iter().find(|r| r.id == "s-same-tick").unwrap();
        assert_eq!((r.turn, r.paused_turn, r.paused_at), (Some(new_began2), None, None), "delayed pause write must not overwrite the newer turn's Active marker");

        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An intentional `cancel` on an already-sent turn marks the turn cancelled, so an adapter
    /// that exits on `session/cancel` without returning a `session/prompt` result doesn't get
    /// marked `cut_off`.
    #[test]
    fn cancelling_a_sent_turn_whose_adapter_exits_does_not_mark_cut_off() {
        init(|_| {});
        let account = "test-cancel-exit-no-cut";
        let dir = store::test_dir("acp-cancel-exit");
        let form = r#"{"jsonrpc":"2.0","id":"f2","method":"elicitation/create","params":{"sessionId":"s1","toolCallId":"toolu_2","mode":"form","message":"Pick one.","requestedSchema":{"type":"object","properties":{"q":{"type":"string","title":"Consolidate","oneOf":[{"const":"Yes","title":"Yes"}]}}}}}"#;
        let script = format!(
            r#"while IFS= read -r line; do
printf '%s\n' "$line" >> "$1"
case "$line" in
  *'"method":"session/prompt"'*) printf '%s\n' '{form}' ;;
  *'"method":"session/cancel"'*) exit 0 ;;
esac
done"#
        );
        let key = key_of(Harness::Claude, account, "s1");
        state().sessions.insert(key.clone(), Hosted { account: account.into(), id: "s1".into(), cwd: "/w".into(), loaded: true, ..Default::default() });
        stand_in(account, &script, &dir);
        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "claude", "home": "/h" })).unwrap();
        assert_eq!(send(&a, &key, "Audit schedules", None).unwrap().message, "Sent.");
        wait_until("the form to arrive", 10, || !state().sessions[&key].permissions.is_empty());
        cancel_and_wait(&key).unwrap();
        assert!(!state().sessions[&key].running);
        assert_eq!(state().sessions[&key].cut_off, None, "an intentionally cancelled turn must not be marked cut off");
        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `cancel_and_wait_for` returns an error when an adapter withholds its prompt result past the
    /// deadline, and still sends `session/cancel` for a loaded session taking an autonomous turn
    /// (`h.running == false`).
    #[test]
    fn cancel_and_wait_errors_on_timeout_and_cancels_autonomous_turns() {
        init(|_| {});
        let account = "test-cancel-timeout-auto";
        let dir = store::test_dir("acp-cancel-timeout");
        let script = r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; done"#;
        let key = key_of(Harness::Claude, account, "s1");
        state().sessions.insert(key.clone(), Hosted { account: account.into(), id: "s1".into(), cwd: "/w".into(), loaded: true, ..Default::default() });
        stand_in(account, script, &dir);
        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "claude", "home": "/h" })).unwrap();
        assert_eq!(send(&a, &key, "Keep running", None).unwrap().message, "Sent.");
        wait_until("prompt written", 10, || heard(&dir).iter().any(|l| l.contains("session/prompt")));
        let err = cancel_and_wait_for(&key, Duration::from_millis(120)).unwrap_err();
        assert!(err.to_string().contains("didn't finish stopping"), "{err}");

        // Autonomous turn: `h.running == false`, `h.permissions` empty, but `loaded && alive`.
        let key2 = key_of(Harness::Claude, account, "s2");
        state().sessions.insert(key2.clone(), Hosted { account: account.into(), id: "s2".into(), cwd: "/w".into(), loaded: true, running: false, ..Default::default() });
        cancel_and_wait(&key2).unwrap();
        wait_until("autonomous cancel written", 10, || heard(&dir).iter().any(|l| l.contains("session/cancel") && l.contains(r#""sessionId":"s2""#)));
        state().sessions.remove(&key);
        state().sessions.remove(&key2);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `hosted.json` keeps `turn: None` when a second permission arrives while the first answer is
    /// still being written (`answering: true`), restores `turn: Some(began)` once all pending
    /// permissions are answered, and never restores `turn` if `sync_turn` runs after `cancel`
    /// marked the turn `CANCELLED`.
    #[test]
    fn hosted_turn_marker_stays_clear_when_second_permission_arrives_mid_answer() {
        let dir = store::test_dir("acp-hosted-sync");
        let path = dir.join("hosted.json");
        let account = "test-hosted-sync";
        let key = key_of(Harness::Claude, account, "s1");
        remember_in(&path, Remembered::new(Harness::Claude, account.into(), "s1".into(), "/w".into())).unwrap();
        let disk = || store::read_or_default::<Vec<Remembered>>(&path).into_iter().find(|r| r.account == account && r.id == "s1").map(|r| (r.turn, r.paused_turn));
        let began = 1_796_150_000_000_i64;
        let perm = |id: &str| Permission { rpc: json!(id), tool_call: id.into(), label: "Run".into(), input: None, options: Vec::new(), plan: false, answering: false, asked_at: began + 1, form: None };
        let claim = Claim::already_sent();
        state().sessions.insert(key.clone(), Hosted { account: account.into(), id: "s1".into(), cwd: "/w".into(), loaded: true, running: true, turn: Some(claim.clone()), since: began, remembered: true, remembered_file: Some(path.clone()), ..Default::default() });

        note_turn(&key, began, TurnMark::Active);
        assert_eq!(disk(), Some((Some(began), None)));
        // Permission 1 arrives -> disk clears `turn` and notes `paused_turn`.
        state().sessions.get_mut(&key).unwrap().permissions.push(perm("p1"));
        sync_turn(&key, began);
        assert_eq!(disk(), Some((None, Some(began))));
        // `reply_to` marks p1 `answering: true` and restores `turn`, then p2 arrives BEFORE p1 is
        // removed from `h.permissions`.
        state().sessions.get_mut(&key).unwrap().permissions[0].answering = true;
        sync_turn(&key, began);
        assert_eq!(disk(), Some((Some(began), None)));
        state().sessions.get_mut(&key).unwrap().permissions.push(perm("p2"));
        sync_turn(&key, began);
        assert_eq!(disk(), Some((None, Some(began))), "second permission arriving while first is answering must clear hosted.json");
        // Finishing p1's respond removes p1; p2 is still unanswered so disk stays clear.
        state().sessions.get_mut(&key).unwrap().permissions.retain(|p| p.tool_call != "p1");
        sync_turn(&key, began);
        assert_eq!(disk(), Some((None, Some(began))));
        // Answering p2 restores `turn: Some(began)`.
        state().sessions.get_mut(&key).unwrap().permissions[0].answering = true;
        sync_turn(&key, began);
        assert_eq!(disk(), Some((Some(began), None)));

        // Interleaving with Stop: `cancel` marks claim `CANCELLED`, drains `permissions`, and
        // pauses `hosted.json`; a delayed `sync_turn` from `reply_to` must NOT write `turn` back.
        claim.mark_cancelled();
        state().sessions.get_mut(&key).unwrap().permissions.clear();
        note_turn(&key, began, TurnMark::Paused(began + 10));
        sync_turn(&key, began);
        assert_eq!(disk(), Some((None, Some(began))), "delayed sync_turn must not restore a cancelled turn");

        state().sessions.remove(&key);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Both adapters read where a fork ends from JetBrains' AIR `_meta`, at version 1.
    #[test]
    fn a_fork_ends_where_both_adapters_read_it() {
        assert_eq!(fork_point("msg_1"), json!({ "jetbrains": { "air": { "fork": { "version": 1, "messageId": "msg_1" } } } }));
    }

    /// Seeds `state().sessions` with the single entry matching `key` from `source`, writing a
    /// temporary copy to `temp_hosted` so opt-in resume tests never mutate the real `hosted.json`.
    fn seed_remembered_from(source: &Path, key: &str, temp_hosted: PathBuf) -> String {
        let all: Vec<Remembered> = store::read_or_default(source);
        let entry = all.into_iter().find(|r| key_of(r.harness, &r.account, &r.id) == key).expect("a remembered session");
        remember_in(&temp_hosted, entry.clone()).unwrap();
        let account = entry.account.clone();
        let mut h = entry.into_hosted(now_ms());
        h.remembered_file = Some(temp_hosted);
        state().sessions.insert(key.to_string(), h);
        account
    }

    #[test]
    fn seed_remembered_from_copies_selected_entry_to_temp_file() {
        let dir = store::test_dir("acp-seed-remembered");
        let source = dir.join("real-hosted.json");
        let temp = dir.join("temp-hosted.json");
        let a = Remembered::new(Harness::Claude, "test-seed-acct".into(), "s1".into(), "/w".into());
        let b = Remembered::new(Harness::Codex, "test-seed-acct".into(), "s2".into(), "/w".into());
        remember_in(&source, a).unwrap();
        remember_in(&source, b).unwrap();
        let key = key_of(Harness::Claude, "test-seed-acct", "s1");

        let account = seed_remembered_from(&source, &key, temp.clone());
        assert_eq!(account, "test-seed-acct");
        assert_eq!(state().sessions[&key].remembered_file.as_ref(), Some(&temp));
        let copied = load_remembered_in(&temp, now_ms());
        assert_eq!(copied.len(), 1);
        assert_eq!(copied[0].id, "s1");
        assert_eq!(load_remembered_in(&source, now_ms()).len(), 2, "source hosted.json must stay untouched");

        state().sessions.remove(&key);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Against a real adapter: `CODEALONG_TEST_ACP_RESUME=<key of a session in hosted.json>
    /// cargo test acp_resumes -- --ignored --nocapture`. Sends to a session this process never
    /// started, as after a restart: it's resumed in a new adapter process first.
    #[test]
    #[ignore]
    fn acp_resumes_a_session() {
        let Ok(key) = std::env::var("CODEALONG_TEST_ACP_RESUME") else { return };
        let cfg = config::current().unwrap();
        init(|_| {});
        let dir = store::test_dir("acp-resume-opt-in");
        let account = seed_remembered_from(&remembered_path(), &key, dir.join("hosted.json"));
        let a = cfg.accounts.iter().find(|x| x.name == account).unwrap().clone();
        println!("{}", send(&a, &key, "What was the last thing I asked you? Answer in one short sentence.", None).unwrap().message);
        wait_until("the turn to end", 180, || !state().sessions[&key].running);
        assert!(state().sessions[&key].error.is_none(), "{:?}", state().sessions[&key].error);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Against a real adapter: `CODEALONG_TEST_ACP_FORK=<key of a thread of your own>
    /// CODEALONG_TEST_ACP_DIR=<its folder> cargo test acp_forks -- --ignored --nocapture`. Forks
    /// it as /fork does for a Codex thread, and runs the copy on a question only the conversation
    /// it copied answers; its rollout has the answer. The copy is a real thread, remembered in
    /// hosted.json. `CODEALONG_TEST_ACP_THROUGH=<message id>` has the copy end at that message
    /// (`fork_point`).
    #[test]
    #[ignore]
    fn acp_forks_a_session() {
        let (Ok(key), Ok(dir)) = (std::env::var("CODEALONG_TEST_ACP_FORK"), std::env::var("CODEALONG_TEST_ACP_DIR")) else { return };
        let mut parts = key.splitn(3, ':').skip(1);
        let (account, id) = (parts.next().unwrap(), parts.next().unwrap());
        let cfg = config::current().unwrap();
        let a = cfg.accounts.iter().find(|x| x.name == account).expect("an account by that name").clone();
        init(|_| {});
        let through = std::env::var("CODEALONG_TEST_ACP_THROUGH").ok();
        let copy = fork(&a, id, Path::new(&dir), "Which word did I ask you to remember? Answer with the word alone, in lowercase.", through.as_deref()).unwrap();
        println!("{copy}");
        wait_until("the copy's turn to end", 240, || !state().sessions[&copy].running);
        assert!(state().sessions[&copy].error.is_none(), "{:?}", state().sessions[&copy].error);
    }

    /// Against a real harness: `CODEALONG_TEST_EDIT=<key of a session of your own>
    /// CODEALONG_TEST_EDIT_CURSOR=<a prompt's cursor, from codealong session transcript>
    /// CODEALONG_TEST_ACP_DIR=<its folder> cargo test forks_from_a_prompt -- --ignored
    /// --nocapture`. Does what Edit from here does (`Adapter::fork_from`) on a question only the
    /// conversation before that prompt answers, and waits for a copy Codealong runs to answer.
    /// The copy is a real session: archive it after.
    #[test]
    #[ignore]
    fn forks_from_a_prompt() {
        let (Ok(key), Ok(cursor), Ok(dir)) = (std::env::var("CODEALONG_TEST_EDIT"), std::env::var("CODEALONG_TEST_EDIT_CURSOR"), std::env::var("CODEALONG_TEST_ACP_DIR")) else { return };
        let mut parts = key.splitn(3, ':');
        let (harness, account, id) = (Harness::from_config(parts.next().unwrap()), parts.next().unwrap(), parts.next().unwrap());
        let cfg = config::current().unwrap();
        let a = cfg.accounts.iter().find(|x| x.name == account).expect("an account by that name").clone();
        init(|_| {});
        let s = crate::model::Session::new(harness, account, id);
        let prompt = std::env::var("CODEALONG_TEST_EDIT_PROMPT").unwrap_or_else(|_| "What was the last thing I asked you before this? Answer in one short sentence.".into());
        let copy = crate::harness::adapter(harness).fork_from(&crate::harness::Ctx { account: &a }, &s, Path::new(&dir), cursor.parse().unwrap(), &prompt).unwrap().expect("the copy's key");
        println!("{copy}");
        if hosts(&copy) {
            wait_until("the copy's turn to end", 240, || !state().sessions[&copy].running);
            assert!(state().sessions[&copy].error.is_none(), "{:?}", state().sessions[&copy].error);
        }
    }

    /// Against a real adapter: `CODEALONG_TEST_ACP_ADOPT=<key of a session of your own that isn't
    /// running> CODEALONG_TEST_ACP_DIR=<its folder> cargo test acp_takes_on -- --ignored
    /// --nocapture`. Takes it on as Resume in Codealong does, on Haiku, with a question only its
    /// conversation answers, then switches it to Sonnet and high effort as its box does; its
    /// transcript has the answer and both models. It's remembered in hosted.json from then on:
    /// take it out after.
    #[test]
    #[ignore]
    fn acp_takes_on_a_session() {
        let (Ok(key), Ok(dir)) = (std::env::var("CODEALONG_TEST_ACP_ADOPT"), std::env::var("CODEALONG_TEST_ACP_DIR")) else { return };
        let mut parts = key.splitn(3, ':').skip(1);
        let (account, id) = (parts.next().unwrap(), parts.next().unwrap());
        let cfg = config::current().unwrap();
        let a = cfg.accounts.iter().find(|x| x.name == account).expect("an account by that name").clone();
        init(|_| {});
        let hosted = adopt(&a, id, Path::new(&dir), "Which word did I ask you to remember? Answer with the word alone, in lowercase.", Some("haiku"), None).unwrap();
        assert_eq!(hosted, key);
        wait_until("the turn to end", 180, || !state().sessions[&key].running);
        assert!(state().sessions[&key].error.is_none(), "{:?}", state().sessions[&key].error);
        // Between turns it switches to another of the agent's models, and only one it offers.
        switch(&a, &key, Switch::Model("sonnet"), None).unwrap();
        assert_eq!(current_option(&state().sessions[&key].options, "model").as_deref(), Some("sonnet"));
        assert!(switch(&a, &key, Switch::Model("no-such-model"), None).unwrap_err().to_string().contains("doesn't offer no-such-model"));
        // And to one of the levels Sonnet takes.
        switch(&a, &key, Switch::Effort("high"), None).unwrap();
        assert_eq!(current_option(&state().sessions[&key].options, "thought_level").as_deref(), Some("high"));
    }

    /// Against a real adapter: `CODEALONG_TEST_ACP=<account> CODEALONG_TEST_ACP_DIR=<folder>
    /// cargo test acp_runs -- --ignored --nocapture`. Starts a session, has it ask to run a
    /// command in its manual mode, denies it, then sends it a follow-up. The session stays in
    /// the account's records.
    #[test]
    #[ignore]
    fn acp_runs_a_session() {
        let (Ok(name), Ok(dir)) = (std::env::var("CODEALONG_TEST_ACP"), std::env::var("CODEALONG_TEST_ACP_DIR")) else { return };
        let cfg = config::current().unwrap();
        let a = cfg.accounts.iter().find(|x| x.name == name).expect("an account by that name").clone();
        let streamed = Arc::new(Mutex::new(String::new()));
        let s2 = streamed.clone();
        init(move |c| {
            if let Change::Stream(s) = c {
                if !s.text.is_empty() {
                    *s2.lock().unwrap() = s.text;
                }
            }
        });
        let key = start(&a, Path::new(&dir), "", None, None).unwrap();
        println!("session {key}");
        let ag = state().agents.get(&a.name).cloned().unwrap();
        let id = state().sessions.get(&key).unwrap().id.clone();
        // Claude Code calls its asking mode "default"; Codex asks in "read-only".
        let mode = if a.harness == "codex" { "read-only" } else { "default" };
        println!("mode {mode}: {:?}", ag.request("session/set_mode", json!({ "sessionId": id, "modeId": mode }), Some(REQUEST_TIMEOUT)));
        let _ = std::fs::remove_file(Path::new(&dir).join("acp-denied.txt"));
        send(&a, &key, "Run exactly this shell command and nothing else: touch acp-denied.txt. Then say done.", None).unwrap();
        wait_until("a permission request", 120, || pending(&key).is_some() || !state().sessions[&key].running);
        // Codex's read-only mode refuses the command by itself rather than asking.
        match pending(&key) {
            Some(p) => {
                println!("asked: {} / {:?}", p.label, p.input);
                println!("{}", answer(&key, &p.id, Answer::Deny).unwrap());
            }
            None => println!("it didn't ask"),
        }
        wait_until("the turn to end", 180, || !state().sessions[&key].running);
        println!("file made: {}", Path::new(&dir).join("acp-denied.txt").exists());
        send(&a, &key, "Reply with just the word pong.", None).unwrap();
        wait_until("the second turn to end", 180, || !state().sessions[&key].running);
        println!("streamed: {:?}", streamed.lock().unwrap());
        assert!(state().sessions[&key].error.is_none());
    }

    /// What an adapter is written, line for line, by the handshake, by answering and cancelling
    /// what it asks, and by stopping a turn; and what its end does to its sessions. Against a
    /// stand-in that keeps each line it reads in a file.
    #[test]
    fn an_adapter_is_written_the_protocols_lines() {
        let dir = store::test_dir("acp-lines");
        let heard = dir.join("heard");
        let ask = |id: &str, session: &str| format!(r#"echo '{{"jsonrpc":"2.0","id":"{id}","method":"session/request_permission","params":{{"sessionId":"{session}","toolCall":{{"toolCallId":"call-{id}","title":"Run   ls"}},"options":[{{"optionId":"ok","kind":"allow_once"}},{{"optionId":"no","kind":"reject_once"}}]}}}}'"#);
        let script = [
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; case "$line" in"#.to_string(),
            // Once greeted it asks about a session of the account's, about one that's nobody's,
            // and for something Codealong doesn't lend.
            format!(r#"*'"method":"initialize"'*) echo '{{"jsonrpc":"2.0","id":1,"result":{{"agentCapabilities":{{"loadSession":true}}}}}}'; {}; {}; echo '{{"jsonrpc":"2.0","id":9,"method":"fs/read_text_file","params":{{}}}}';;"#, ask("p1", "s1"), ask("p2", "nobody")),
            // Allowed, it asks again; told to stop, it leaves.
            format!(r#"*'"optionId"'*) {};;"#, ask("p3", "s1")),
            r#"*'"method":"session/cancel"'*) exit 0;; esac; done"#.to_string(),
        ]
        .join(" ");
        let mut cmd = Command::new(crate::procs::posix_tool("sh"));
        cmd.args(["-c", &script, "sh"]).arg(&heard);
        let account = "test-adapter-lines";
        let key = key_of(Harness::Codex, account, "s1");
        state().sessions.insert(key.clone(), Hosted { account: account.into(), id: "s1".into(), cwd: "/w".into(), loaded: true, running: true, ..Default::default() });
        let ag = connect(account, cmd, std::fs::File::create(dir.join("log")).unwrap()).unwrap();
        state().agents.insert(account.into(), ag.clone());
        let wrote = || std::fs::read_to_string(&heard).unwrap_or_default().lines().map(String::from).collect::<Vec<_>>();

        assert_eq!(ag.initialize().unwrap(), json!({ "agentCapabilities": { "loadSession": true } }));
        wait_until("its questions to be heard", 10, || pending(&key).is_some() && wrote().len() == 3);
        let p = pending(&key).unwrap();
        assert_eq!((p.id.as_str(), p.label.as_str(), p.always), ("call-p1", "Run ls", false));
        assert_eq!(answer(&key, "call-p1", Answer::Allow).unwrap(), "Allowed.");
        wait_until("it to ask again", 10, || pending(&key).is_some_and(|p| p.id == "call-p3"));
        cancel(&key).unwrap();
        wait_until("it to leave", 10, || !state().agents.contains_key(account));

        assert_eq!(
            wrote(),
            [
                format!(r#"{{"id":1,"jsonrpc":"2.0","method":"initialize","params":{{"clientCapabilities":{{"elicitation":{{"form":{{}}}},"fs":{{"readTextFile":false,"writeTextFile":false}},"terminal":false}},"clientInfo":{{"name":"codealong","title":"Codealong","version":"{}"}},"protocolVersion":1}}}}"#, crate::APP_VERSION),
                r#"{"id":"p2","jsonrpc":"2.0","result":{"outcome":{"outcome":"cancelled"}}}"#.to_string(),
                r#"{"error":{"code":-32601,"message":"Codealong doesn't offer that."},"id":9,"jsonrpc":"2.0"}"#.to_string(),
                r#"{"id":"p1","jsonrpc":"2.0","result":{"outcome":{"optionId":"ok","outcome":"selected"}}}"#.to_string(),
                r#"{"id":"p3","jsonrpc":"2.0","result":{"outcome":{"outcome":"cancelled"}}}"#.to_string(),
                r#"{"jsonrpc":"2.0","method":"session/cancel","params":{"sessionId":"s1"}}"#.to_string(),
            ]
        );
        // Its turn ended with it, and what's asked of it now says so.
        let h = state().sessions.remove(&key).unwrap();
        assert_eq!((h.loaded, h.running, h.error.as_deref()), (false, false, Some("Its agent stopped.")));
        assert_eq!(ag.request("session/new", json!({}), None).unwrap_err().to_string(), "test-adapter-lines's agent stopped.");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A stand-in adapter, made `account`'s process: `script` runs in sh with the file to keep
    /// each line it reads in as `$1`, `heard` in `dir`.
    fn stand_in(account: &str, script: &str, dir: &Path) -> Arc<Agent> {
        let mut cmd = Command::new(crate::procs::posix_tool("sh"));
        cmd.args(["-c", script, "sh"]).arg(dir.join("heard"));
        let ag = connect(account, cmd, std::fs::File::create(dir.join("log")).unwrap()).unwrap();
        state().agents.insert(account.into(), ag.clone());
        ag
    }

    /// The lines a stand-in has read.
    fn heard(dir: &Path) -> Vec<String> {
        std::fs::read_to_string(dir.join("heard")).unwrap_or_default().lines().map(String::from).collect()
    }

    /// A permission request as a stand-in asks it of session s1, with `options` as JSON.
    fn asks(id: &str, options: &str) -> String {
        format!(r#"echo '{{"jsonrpc":"2.0","id":"{id}","method":"session/request_permission","params":{{"sessionId":"s1","toolCall":{{"toolCallId":"call-{id}","title":"Run ls"}},"options":[{options}]}}}}'"#)
    }

    /// Allow is only ever the agent's answer that allows a call once, and Deny the one that refuses
    /// it once: an agent offering to allow calls like it from now on, and not once, isn't allowed
    /// them for good by an Allow. What can't be answered the way asked waits on, answered by none.
    #[test]
    fn an_allow_is_never_taken_for_good() {
        let dir = store::test_dir("acp-once");
        let script = [
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; case "$line" in"#.to_string(),
            // Once greeted it asks, offering to allow from now on but not once.
            format!(r#"*'"method":"initialize"'*) echo '{{"jsonrpc":"2.0","id":1,"result":{{}}}}'; {};;"#, asks("p1", r#"{"optionId":"always","kind":"allow_always"},{"optionId":"no","kind":"reject_once"}"#)),
            // Answered, it asks again, offering to refuse from now on but not once.
            format!(r#"*'"id":"p1"'*) {};; esac; done"#, asks("p2", r#"{"optionId":"ok","kind":"allow_once"},{"optionId":"never","kind":"reject_always"}"#)),
        ]
        .join(" ");
        let account = "test-adapter-once";
        let key = key_of(Harness::Claude, account, "s1");
        state().sessions.insert(key.clone(), Hosted { account: account.into(), id: "s1".into(), cwd: "/w".into(), loaded: true, running: true, ..Default::default() });
        let ag = stand_in(account, &script, &dir);
        ag.initialize().unwrap();
        wait_until("it to ask", 10, || pending(&key).is_some());
        assert_eq!(pending(&key).map(|p| (p.always, p.no_once)), Some((true, true)));
        let e = answer(&key, "call-p1", Answer::Allow).unwrap_err().to_string();
        assert!(e.contains("no way to allow this just once"), "{e}");
        // Nothing was written, and it can still be answered.
        assert!(pending(&key).is_some_and(|p| p.id == "call-p1"));
        assert_eq!(answer(&key, "call-p1", Answer::Deny).unwrap(), "Denied.");
        wait_until("it to ask again", 10, || pending(&key).is_some_and(|p| p.id == "call-p2"));
        assert_eq!(pending(&key).map(|p| (p.always, p.no_once)), Some((false, false)));
        let e = answer(&key, "call-p2", Answer::Deny).unwrap_err().to_string();
        assert!(e.contains("no way to deny this just once"), "{e}");
        assert_eq!(answer(&key, "call-p2", Answer::Allow).unwrap(), "Allowed.");
        assert!(pending(&key).is_none());
        wait_until("both answers to be read", 10, || heard(&dir).len() == 3);
        assert_eq!(
            heard(&dir)[1..],
            [r#"{"id":"p1","jsonrpc":"2.0","result":{"outcome":{"optionId":"no","outcome":"selected"}}}"#, r#"{"id":"p2","jsonrpc":"2.0","result":{"outcome":{"optionId":"ok","outcome":"selected"}}}"#]
        );
        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Calls an agent asks about together (Claude Code's parallel reads) each wait for their own
    /// answer: they show one after another, in the order asked, and one the agent withdraws goes.
    /// None is left unanswered, or the agent's turn would wait on it for good.
    #[test]
    fn calls_asked_together_each_wait_for_their_answer() {
        let dir = store::test_dir("acp-together");
        let ok = r#"{"optionId":"ok","kind":"allow_once"},{"optionId":"no","kind":"reject_once"}"#;
        let script = [
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; case "$line" in"#.to_string(),
            format!(r#"*'"method":"initialize"'*) echo '{{"jsonrpc":"2.0","id":1,"result":{{}}}}'; {}; {}; {};;"#, asks("p1", ok), asks("p2", ok), asks("p3", ok)),
            // Its first allowed, it gives up on the third.
            r#"*'"id":"p1"'*) echo '{"jsonrpc":"2.0","method":"$/cancel_request","params":{"requestId":"p3"}}';; esac; done"#.to_string(),
        ]
        .join(" ");
        let account = "test-adapter-together";
        let key = key_of(Harness::Claude, account, "s1");
        state().sessions.insert(key.clone(), Hosted { account: account.into(), id: "s1".into(), cwd: "/w".into(), loaded: true, running: true, ..Default::default() });
        let ag = stand_in(account, &script, &dir);
        ag.initialize().unwrap();
        wait_until("all three to be asked", 10, || state().sessions[&key].permissions.len() == 3);
        let asked: Vec<i64> = state().sessions[&key].permissions.iter().map(|p| p.asked_at).collect();
        assert!(asked.windows(2).all(|w| w[0] < w[1]), "{asked:?}");
        assert_eq!(pending(&key).map(|p| p.id), Some("call-p1".into()));
        assert_eq!(answer(&key, "call-p1", Answer::Allow).unwrap(), "Allowed.");
        wait_until("the third to be withdrawn", 10, || state().sessions[&key].permissions.len() == 1);
        assert_eq!(pending(&key).map(|p| p.id), Some("call-p2".into()));
        assert_eq!(answer(&key, "call-p2", Answer::Deny).unwrap(), "Denied.");
        assert!(pending(&key).is_none());
        wait_until("every answer to be read", 10, || heard(&dir).len() == 4);
        assert_eq!(
            heard(&dir)[1..],
            [
                r#"{"id":"p1","jsonrpc":"2.0","result":{"outcome":{"optionId":"ok","outcome":"selected"}}}"#,
                r#"{"id":"p3","jsonrpc":"2.0","result":{"outcome":{"outcome":"cancelled"}}}"#,
                r#"{"id":"p2","jsonrpc":"2.0","result":{"outcome":{"optionId":"no","outcome":"selected"}}}"#,
            ]
        );
        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A form an agent asks (`elicitation/create`) waits as a call to allow does, shown as its
    /// questions: answered with your picks, declined, withdrawn by its agent or called off by a
    /// Stop, each with the answer the protocol has for it. One for a session that isn't the
    /// account's, or a link to open, is cancelled at once.
    #[test]
    fn a_form_is_asked_and_answered_as_questions() {
        let dir = store::test_dir("acp-forms");
        let form = |id: &str, session: &str, mode: &str| {
            let fields = r#""q1":{"type":"string","title":"Which color?","oneOf":[{"const":"1","title":"Red"},{"const":"2","title":"Blue"}]},"q1_other":{"type":"string","title":"Other"}"#;
            format!(r#"echo '{{"jsonrpc":"2.0","id":"{id}","method":"elicitation/create","params":{{"sessionId":"{session}","toolCallId":"call-{id}","mode":"{mode}","message":"The agent has 1 question.","requestedSchema":{{"type":"object","properties":{{{fields}}}}}}}}}'"#)
        };
        let script = [
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; case "$line" in"#.to_string(),
            format!(r#"*'"method":"initialize"'*) echo '{{"jsonrpc":"2.0","id":1,"result":{{}}}}'; {}; {}; {};;"#, form("f2", "nobody", "form"), form("f3", "s1", "url"), form("f1", "s1", "form")),
            // Answered, it asks again and withdraws that; then asks once more, which is declined,
            // and again, which a Stop calls off.
            format!(r#"*'"id":"f1"'*) {}; echo '{{"jsonrpc":"2.0","method":"$/cancel_request","params":{{"requestId":"f4"}}}}'; {};;"#, form("f4", "s1", "form"), form("f5", "s1", "form")),
            format!(r#"*'"id":"f5"'*) {};;"#, form("f6", "s1", "form")),
            r#"*'"method":"session/cancel"'*) exit 0;; esac; done"#.to_string(),
        ]
        .join(" ");
        let account = "test-adapter-forms";
        let key = key_of(Harness::Codex, account, "s1");
        state().sessions.insert(key.clone(), Hosted { account: account.into(), id: "s1".into(), cwd: "/w".into(), loaded: true, ..Default::default() });
        let ag = stand_in(account, &script, &dir);
        ag.initialize().unwrap();
        wait_until("it to ask", 10, || pending(&key).is_some());
        let p = pending(&key).unwrap();
        assert_eq!((p.id.as_str(), p.label.as_str()), ("form-f1", "Asks you · Which color?"));
        assert_eq!(p.questions.iter().map(|q| q.question.as_str()).collect::<Vec<_>>(), ["Which color?"]);
        let mut s = Session { account: account.into(), harness: Harness::Codex, hosted: true, live: true, ..crate::fixtures::session(&key) };
        overlay(&mut s, 0);
        assert_eq!((s.status, s.excerpt.as_deref()), (Status::Needs, Some("Asks you · Which color?")));
        // An Allow from a device that doesn't know questions is refused, and nothing is sent.
        assert!(answer(&key, "form-f1", Answer::Allow).is_err());
        assert_eq!(answer_form(&key, "form-f1", &json!({ "Which color?": ["Blue", "a dark one"] })).unwrap(), "Answered.");
        wait_until("the next to be asked", 10, || pending(&key).is_some_and(|p| p.id == "form-f5"));
        assert_eq!(answer(&key, "form-f5", Answer::Deny).unwrap(), "Declined: its agent is told you didn't answer, and goes on.");
        wait_until("the last to be asked", 10, || pending(&key).is_some_and(|p| p.id == "form-f6"));
        cancel(&key).unwrap();
        wait_until("it to leave", 10, || !state().agents.contains_key(account));
        assert_eq!(
            heard(&dir)[1..],
            [
                r#"{"id":"f2","jsonrpc":"2.0","result":{"action":"cancel"}}"#,
                r#"{"id":"f3","jsonrpc":"2.0","result":{"action":"cancel"}}"#,
                r#"{"id":"f1","jsonrpc":"2.0","result":{"action":"accept","content":{"q1":"2","q1_other":"a dark one"}}}"#,
                r#"{"id":"f4","jsonrpc":"2.0","result":{"action":"cancel"}}"#,
                r#"{"id":"f5","jsonrpc":"2.0","result":{"action":"decline"}}"#,
                r#"{"id":"f6","jsonrpc":"2.0","result":{"action":"cancel"}}"#,
                r#"{"jsonrpc":"2.0","method":"session/cancel","params":{"sessionId":"s1"}}"#,
            ]
        );
        state().sessions.remove(&key);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What you write in the box instead of answering its questions goes as your answer to them,
    /// so the turn they hold goes on with it (claude-agent-acp's decline would tell it only that
    /// you skipped them); a call to allow takes no words that way, and is left waiting for the
    /// caller to deny it and send them after.
    #[test]
    fn words_instead_of_answers_go_as_the_answer() {
        let dir = store::test_dir("acp-form-words");
        let form = r#"echo '{"jsonrpc":"2.0","id":"f1","method":"elicitation/create","params":{"sessionId":"s1","toolCallId":"toolu_1","mode":"form","message":"Please answer the following questions.","requestedSchema":{"type":"object","properties":{"question_0":{"type":"string","title":"Fix where","description":"What should I change?","oneOf":[{"const":"Main repo","title":"Main repo"}]},"question_0_custom":{"type":"string","title":"Other","_meta":{"_askUserQuestionCustomAnswer":{"questionId":"question_0","isCustomAnswer":true}}}}}}}'"#;
        let ok = r#"{"optionId":"ok","kind":"allow_once"},{"optionId":"no","kind":"reject_once"}"#;
        let script = format!(r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; case "$line" in *'"method":"initialize"'*) echo '{{"jsonrpc":"2.0","id":1,"result":{{}}}}'; {}; {form};; esac; done"#, asks("p1", ok));
        let account = "test-adapter-form-words";
        let key = key_of(Harness::Claude, account, "s1");
        state().sessions.insert(key.clone(), Hosted { account: account.into(), id: "s1".into(), cwd: "/w".into(), loaded: true, running: true, ..Default::default() });
        let ag = stand_in(account, &script, &dir);
        ag.initialize().unwrap();
        wait_until("both to be asked", 10, || state().sessions[&key].permissions.len() == 2);
        assert_eq!(answer_saying(&key, "call-p1", "Not that one").unwrap(), None);
        assert_eq!(answer_saying(&key, "form-f1", "Look at the helper triage first").unwrap().as_deref(), Some("Sent what you wrote as its answer."));
        assert_eq!(pending(&key).map(|p| p.id), Some("call-p1".into()));
        assert!(answer_saying(&key, "form-f1", "Again").is_err());
        wait_until("the answer to be read", 10, || heard(&dir).len() == 2);
        assert_eq!(heard(&dir)[1], r#"{"id":"f1","jsonrpc":"2.0","result":{"action":"accept","content":{"question_0_custom":"Look at the helper triage first"}}}"#);
        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The answer to questions its agent asked aside goes into the turn a session is taking where
    /// its agent takes that (steer.rs), and nowhere when it isn't taking one or doesn't: the
    /// caller sends it as the next prompt instead.
    #[test]
    fn an_answer_is_steered_into_the_running_turn() {
        let dir = store::test_dir("acp-steer");
        let script = r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"_session/steering"'*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"outcome\":\"injected\"}}";; esac; done"#;
        let account = "test-adapter-steer";
        let key = key_of(Harness::Codex, account, "t1");
        state().sessions.insert(key.clone(), Hosted { account: account.into(), id: "t1".into(), cwd: "/w".into(), loaded: true, running: true, ..Default::default() });
        let ag = stand_in(account, script, &dir);
        // Without steering among what it says it takes, nothing goes.
        assert_eq!(steer(&key, "Red").unwrap(), None);
        *ag.caps.lock().unwrap() = json!({ STEERS: true });
        assert_eq!(steer(&key, "Red").unwrap().as_deref(), Some("Sent into the turn it's taking."));
        assert_eq!(heard(&dir), [r#"{"id":1,"jsonrpc":"2.0","method":"_session/steering","params":{"_meta":{"steering":{"idleBehavior":"promptRequired"}},"prompt":[{"text":"Red","type":"text"}],"sessionId":"t1"}}"#]);
        set(&key, |h| h.running = false);
        assert_eq!(steer(&key, "Blue").unwrap(), None);
        assert_eq!(heard(&dir).len(), 1);
        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Questions its agent asked aside, open as its record says (codex/aside.rs), stand over the
    /// turn Codealong knows it's taking, or has ended; a harness whose agent doesn't ask that way
    /// shows working as before.
    #[test]
    fn questions_asked_aside_stand_over_the_turn() {
        let account = "test-overlay-aside";
        for (harness, running, kept) in [(Harness::Codex, true, true), (Harness::Codex, false, true), (Harness::Claude, true, false)] {
            let key = key_of(harness, account, "t1");
            state().sessions.insert(key.clone(), Hosted { account: account.into(), id: "t1".into(), cwd: "/w".into(), running, since: 1, ..Default::default() });
            let mut s = Session { account: account.into(), harness, status: Status::Needs, excerpt: Some(crate::board::asks_you("Which color?")), ..crate::fixtures::session(&key) };
            overlay(&mut s, 0);
            assert_eq!(s.status == Status::Needs, kept, "{harness:?}, running {running}: {:?}", s.status);
            state().sessions.remove(&key);
        }
    }

    /// A process an adapter started is one of Codealong's own sessions (claude-agent-acp's
    /// `claude`, which runs the permission hook); any other process isn't.
    #[test]
    #[cfg_attr(windows, ignore = "Git Bash starts a background job by fork and exec, whose Windows parent is gone by then, so nothing climbs to its shell")]
    fn knows_the_processes_its_adapters_started() {
        let dir = store::test_dir("acp-runs");
        let child = dir.join("child");
        let script = format!(r#"sleep 30 & echo {} > '{}'; while IFS= read -r line; do :; done"#, crate::procs::LAST_PID, child.display());
        let account = "test-adapter-runs";
        let _ag = stand_in(account, &script, &dir);
        wait_until("its child to start", 10, || std::fs::read_to_string(&child).is_ok_and(|s| s.ends_with('\n')));
        let pid: u32 = std::fs::read_to_string(&child).unwrap().trim().parse().unwrap();
        // Windows' list of processes is a snapshot up to a quarter of a second old.
        wait_until("its child to be listed", 10, || runs(pid));
        assert!(!runs(std::process::id()));
        state().agents.remove(account);
        let _ = crate::os::procs::signal(pid, crate::os::procs::Signal::Terminate);
        wait_until("its child to be gone", 10, || !runs(pid));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_process_is_an_adapters_only_through_its_own_shell() {
        let table = |rows: &'static [(u32, u32, &'static str)]| move |pid: u32| rows.iter().find(|r| r.0 == pid).map(|r| (r.1, r.2.to_string()));
        // macOS and Linux: the shell Codealong started became the adapter.
        assert!(started_by_adapter(10, &[5], table(&[(10, 5, "claude"), (5, 1, "node")])));
        // Windows: the adapter under Git Bash's bash, under its launcher, which Codealong started;
        // or under bash alone, found on the PATH.
        assert!(started_by_adapter(10, &[3], table(&[(10, 9, "claude"), (9, 4, "node"), (4, 3, "bash"), (3, 1, "bash")])));
        assert!(started_by_adapter(10, &[3], table(&[(10, 9, "claude"), (9, 3, "node"), (3, 1, "bash")])));
        // A claude started from the shell of a session the adapter runs, or by that session itself.
        assert!(!started_by_adapter(20, &[5], table(&[(20, 15, "zsh"), (15, 10, "claude"), (10, 5, "claude"), (5, 1, "node")])));
        assert!(!started_by_adapter(20, &[5], table(&[(20, 10, "claude"), (10, 5, "claude"), (5, 1, "node")])));
        assert!(!started_by_adapter(10, &[5], table(&[])));
    }

    /// The answers claude-agent-acp 0.81.2 offers for Claude Code's `ExitPlanMode`, as its
    /// `buildExitPlanModePermissionOptions` makes them and sorts them by kind: here for a session
    /// that offers auto and bypass modes and wasn't bypassing permissions before it planned.
    const PLAN_OPTIONS: &str = r#"[{"optionId":"exit-plan-default","name":"Yes, manually approve edits","kind":"allow_once"},{"optionId":"exit-plan-clear-auto","name":"Yes, clear context (12% used) and use auto mode","kind":"allow_always"},{"optionId":"exit-plan-auto","name":"Yes, and use auto mode","kind":"allow_always"},{"optionId":"exit-plan-bypass","name":"Yes, and bypass permissions","kind":"allow_always"},{"optionId":"reject","name":"No, keep planning","kind":"reject_once"}]"#;

    /// A plan's request as claude-agent-acp 0.81.2 sends it, its id `id`.
    fn plan_request(id: &str) -> String {
        let plan = r"# Fix the build\n\n1. Pin the toolchain";
        format!(r#"{{"jsonrpc":"2.0","id":"{id}","method":"session/request_permission","params":{{"toolCall":{{"toolCallId":"toolu_{id}","name":"ExitPlanMode","status":"pending","rawInput":{{"plan":"{plan}"}},"title":"Approve Plan","kind":"switch_mode","content":[{{"type":"content","content":{{"type":"text","text":"{plan}"}}}}],"locations":[]}},"_meta":{{"permission":{{"version":1,"title":"Ready to code?"}}}},"options":{PLAN_OPTIONS},"sessionId":"s1"}}}}"#)
    }

    /// Each answer to a plan picks the option that does what the windows say it does, from the
    /// lists claude-agent-acp and codex-acp really send, and never the one that clears the
    /// conversation: Allow approves it and goes on asking, Always goes on asking less, both with
    /// the conversation, and Deny keeps it planning.
    #[test]
    fn a_plans_answers_keep_its_conversation() {
        let permission = |plan: bool, options: &str| Permission { rpc: json!(1), tool_call: "t".into(), label: PLAN.into(), input: None, options: offered(&json!({ "options": serde_json::from_str::<Value>(options).unwrap() })), plan, answering: false, asked_at: 0, form: None };
        let picks = |p: &Permission| [Answer::Allow, Answer::Always, Answer::Deny].map(|a| pick(p, a).map(|o| o.id.clone()).map_err(String::from));
        let ok = |a: &str, b: &str, c: &str| [Ok(a.to_string()), Ok(b.to_string()), Ok(c.to_string())];
        assert_eq!(picks(&permission(true, PLAN_OPTIONS)), ok("exit-plan-default", "exit-plan-auto", "reject"));
        // A session that bypassed permissions before it planned is offered that first.
        let bypassed = r#"[{"optionId":"exit-plan-default","name":"Yes, manually approve edits","kind":"allow_once"},{"optionId":"exit-plan-clear-bypass","name":"Yes, clear context and bypass permissions","kind":"allow_always"},{"optionId":"exit-plan-bypass","name":"Yes, and bypass permissions","kind":"allow_always"},{"optionId":"exit-plan-auto","name":"Yes, and use auto mode","kind":"allow_always"},{"optionId":"reject","name":"No, keep planning","kind":"reject_once"}]"#;
        assert_eq!(picks(&permission(true, bypassed)), ok("exit-plan-default", "exit-plan-bypass", "reject"));
        // One offering neither mode goes on accepting edits.
        let neither = r#"[{"optionId":"exit-plan-default","name":"Yes, manually approve edits","kind":"allow_once"},{"optionId":"exit-plan-clear-accept-edits","name":"Yes, clear context and auto-accept edits","kind":"allow_always"},{"optionId":"exit-plan-accept-edits","name":"Yes, auto-accept edits","kind":"allow_always"},{"optionId":"reject","name":"No, keep planning","kind":"reject_once"}]"#;
        assert_eq!(picks(&permission(true, neither)), ok("exit-plan-default", "exit-plan-accept-edits", "reject"));
        // Only clearing the conversation from now on is no Always at all.
        let p = permission(true, r#"[{"optionId":"exit-plan-default","name":"Yes, manually approve edits","kind":"allow_once"},{"optionId":"exit-plan-clear-auto","name":"Yes, clear context and use auto mode","kind":"allow_always"}]"#);
        assert_eq!(picks(&p)[1], Err("Its agent offers no way to allow this from now on.".to_string()));
        let shown = pending_of(&p);
        assert_eq!((shown.always, shown.always_rule, shown.no_once), (false, None, false));
        // codex-acp's plan to implement.
        let codex = r#"[{"optionId":"implement_plan","name":"Yes, implement this plan","kind":"allow_once"},{"optionId":"revise_plan","name":"No, and tell Codex what to do differently","kind":"reject_once"}]"#;
        assert_eq!(picks(&permission(true, codex)), [Ok("implement_plan".to_string()), Err("Its agent offers no way to allow this from now on.".to_string()), Ok("revise_plan".to_string())]);
        // A call that isn't a plan isn't read for what a plan's answers say.
        let call = r#"[{"optionId":"allow-once","name":"Yes","kind":"allow_once"},{"optionId":"allow-with-updates","name":"Yes, and don't ask again for clear commands","kind":"allow_always"}]"#;
        assert_eq!(picks(&permission(false, call))[1], Ok("allow-with-updates".to_string()));
    }

    /// A plan claude-agent-acp asks to approve reads as a plan, as a terminal session's does, and
    /// each answer writes the option `pick` chose.
    #[test]
    fn a_plan_is_asked_and_answered_as_one() {
        let dir = store::test_dir("acp-plan");
        for id in ["p1", "p2", "p3"] {
            std::fs::write(dir.join(format!("{id}.json")), format!("{}\n", plan_request(id))).unwrap();
        }
        let d = dir.to_string_lossy();
        let script = [
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; case "$line" in"#.to_string(),
            format!(r#"*'"method":"initialize"'*) echo '{{"jsonrpc":"2.0","id":1,"result":{{}}}}'; cat '{d}/p1.json';;"#),
            format!(r#"*'"id":"p1"'*) cat '{d}/p2.json';; *'"id":"p2"'*) cat '{d}/p3.json';; esac; done"#),
        ]
        .join(" ");
        let account = "test-adapter-plan";
        let key = key_of(Harness::Claude, account, "s1");
        state().sessions.insert(key.clone(), Hosted { account: account.into(), id: "s1".into(), cwd: "/w".into(), loaded: true, running: true, ..Default::default() });
        let ag = stand_in(account, &script, &dir);
        ag.initialize().unwrap();
        wait_until("it to ask", 10, || pending(&key).is_some());
        let p = pending(&key).unwrap();
        assert_eq!((p.label.as_str(), p.input.as_deref(), p.plan, p.always, p.no_once), ("Plan", Some("# Fix the build\n\n1. Pin the toolchain"), true, true, false));
        assert_eq!(p.always_rule.as_deref(), Some("Approves the plan and keeps the conversation, as its agent's “Yes, and use auto mode”."));
        assert_eq!(answer(&key, "toolu_p1", Answer::Always).unwrap(), "Approved the plan: “Yes, and use auto mode”.");
        wait_until("it to ask again", 10, || pending(&key).is_some_and(|p| p.id == "toolu_p2"));
        assert_eq!(answer(&key, "toolu_p2", Answer::Allow).unwrap(), "Approved the plan: “Yes, manually approve edits”.");
        wait_until("it to ask a third time", 10, || pending(&key).is_some_and(|p| p.id == "toolu_p3"));
        assert_eq!(answer(&key, "toolu_p3", Answer::Deny).unwrap(), "Denied the plan: “No, keep planning”.");
        wait_until("the answers to be read", 10, || heard(&dir).len() == 4);
        let chosen: Vec<String> = heard(&dir)[1..].iter().map(|l| serde_json::from_str::<Value>(l).unwrap()["result"]["outcome"]["optionId"].as_str().unwrap().to_string()).collect();
        assert_eq!(chosen, ["exit-plan-auto", "exit-plan-default", "reject"]);
        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A move withdraws the call a session waits on you to allow (handoff.rs `stop_to_move`), as
    /// Stop does, and goes on once the turn has ended: left open in the session the move archives,
    /// an Allow there would still run the call, while the copy shows it with nothing to answer.
    #[test]
    fn a_move_withdraws_what_a_session_waits_on_you_to_allow() {
        let dir = store::test_dir("acp-move-withdraws");
        let account = "test-adapter-move-withdraws";
        let key = key_of(Harness::Claude, account, "s1");
        let asked = Permission { rpc: json!("w1"), tool_call: "call-w1".into(), label: "Bash · `make deploy`".into(), input: None, options: vec![Offered { id: "ok".into(), kind: "allow_once".into(), name: "Yes".into() }], plan: false, answering: false, asked_at: 0, form: None };
        state().sessions.insert(key.clone(), Hosted { account: account.into(), id: "s1".into(), cwd: "/w".into(), loaded: true, running: true, permissions: vec![asked], ..Default::default() });
        stand_in(account, r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; done"#, &dir);
        assert!(in_turn(&key));
        // The agent ends the turn once it has read the cancel.
        let ends = {
            let (key, dir) = (key.clone(), dir.clone());
            std::thread::spawn(move || {
                wait_until("the cancel", 30, || heard(&dir).iter().any(|l| l.contains("session/cancel")));
                state().sessions.get_mut(&key).unwrap().running = false;
            })
        };
        let stopped = crate::handoff::stop_to_move(&crate::engine::Handle::for_tests(), &crate::config::Config::default(), &key, "you");
        assert_eq!(stopped, Ok(crate::handoff::Stopped::Withdrew("to allow Bash · `make deploy`".into())));
        assert!(!in_turn(&key), "the move waits for the turn to end");
        ends.join().unwrap();
        assert!(pending(&key).is_none());
        let heard = heard(&dir);
        assert_eq!(heard[0], r#"{"id":"w1","jsonrpc":"2.0","result":{"outcome":{"outcome":"cancelled"}}}"#);
        assert!(heard[1].contains(r#""method":"session/cancel""#), "{}", heard[1]);
        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Two starts at once each start the account a process, and the one that's second is let go
    /// (`agent`): what it says and asks as it goes, and its end, leave the sessions of the one
    /// that stayed as they are; the end of the account's own process is theirs.
    #[test]
    fn a_process_let_go_leaves_the_accounts_sessions_alone() {
        let dir = store::test_dir("acp-let-go");
        let (stayed, let_go) = (dir.join("stayed"), dir.join("let-go"));
        std::fs::create_dir_all(&stayed).unwrap();
        std::fs::create_dir_all(&let_go).unwrap();
        let keeps = r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; done"#;
        let account = "test-adapter-let-go";
        let key = key_of(Harness::Codex, account, "s1");
        let asked = Permission { rpc: json!("w1"), tool_call: "call-w1".into(), label: "Run ls".into(), input: None, options: vec![Offered { id: "ok".into(), kind: "allow_once".into(), name: "Yes".into() }], plan: false, answering: false, asked_at: 0, form: None };
        state().sessions.insert(key.clone(), Hosted { account: account.into(), id: "s1".into(), cwd: "/w".into(), loaded: true, running: true, permissions: vec![asked], queue: vec![queue::make("And then?".into())], text: "Working".into(), ..Default::default() });
        let ag = stand_in(account, keeps, &stayed);
        let mut cmd = Command::new(crate::procs::posix_tool("sh"));
        cmd.args(["-c", keeps, "sh"]).arg(let_go.join("heard"));
        let other = connect(account, cmd, std::fs::File::create(let_go.join("log")).unwrap()).unwrap();

        hear(account, &other.client, &json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": "s1", "update": { "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": " on it" } } } }));
        hear(account, &other.client, &json!({ "jsonrpc": "2.0", "id": "l1", "method": "session/request_permission", "params": { "sessionId": "s1", "toolCall": { "toolCallId": "call-l1", "title": "Run rm" }, "options": [{ "optionId": "ok", "kind": "allow_once" }] } }));
        stopped(account, &other.client);
        let h = state().sessions[&key].clone();
        assert_eq!((h.loaded, h.running, h.text.as_str(), h.queue.len(), h.error), (true, true, "Working", 1, None));
        assert_eq!(h.permissions.iter().map(|p| p.tool_call.as_str()).collect::<Vec<_>>(), ["call-w1"]);
        assert!(state().agents.get(account).is_some_and(|a| Arc::ptr_eq(a, &ag)));
        // What it asked is answered as asked of nobody's session, and only to it.
        wait_until("its question to be answered", 10, || !heard(&let_go).is_empty());
        assert_eq!(heard(&let_go), [r#"{"id":"l1","jsonrpc":"2.0","result":{"outcome":{"outcome":"cancelled"}}}"#]);
        assert!(heard(&stayed).is_empty());

        stopped(account, &ag.client);
        let h = state().sessions.remove(&key).unwrap();
        assert_eq!((h.loaded, h.running, h.queue.len(), h.permissions.is_empty(), h.error.as_deref()), (false, false, 0, true, Some("Its agent stopped.")));
        assert!(!state().agents.contains_key(account));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An account's process that stops between answering the handshake and being kept isn't kept,
    /// and one kept that has stopped, its end not heard yet, is let go at the next use: either way
    /// the account's sessions get a process that runs, rather than one that's gone until the app
    /// restarts.
    #[test]
    fn a_process_that_stops_as_it_starts_isnt_kept() {
        let dir = store::test_dir("acp-stops-starting");
        let account = "test-adapter-stops-starting";
        // It answers the handshake and leaves.
        let mut cmd = Command::new(crate::procs::posix_tool("sh"));
        cmd.args(["-c", r#"read -r line; echo '{"jsonrpc":"2.0","id":1,"result":{}}'"#]);
        let gone = connect(account, cmd, std::fs::File::create(dir.join("log")).unwrap()).unwrap();
        gone.initialize().unwrap();
        wait_until("it to leave", 10, || gone.client.is_closed());
        assert_eq!(keep_agent(account, gone.clone()).err().map(|e| e.to_string()).as_deref(), Some("test-adapter-stops-starting's agent stopped as it started."));
        assert!(running(account).is_none());

        // One that was kept and has stopped since, with a session's turn running in it.
        let key = key_of(Harness::Codex, account, "s1");
        state().sessions.insert(key.clone(), Hosted { account: account.into(), id: "s1".into(), cwd: "/w".into(), loaded: true, running: true, queue: vec![queue::make("And then?".into())], ..Default::default() });
        state().agents.insert(account.into(), gone.clone());
        assert!(running(account).is_none());
        assert!(!state().agents.contains_key(account));
        let h = state().sessions[&key].clone();
        assert_eq!((h.loaded, h.running, h.queue.len(), h.error.as_deref()), (false, false, 0, Some("Its agent stopped.")));
        // The next one is kept, and the old one's end, heard late, leaves it alone.
        state().agents.insert(account.into(), gone.clone());
        let keeps = r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; done"#;
        let mut cmd = Command::new(crate::procs::posix_tool("sh"));
        cmd.args(["-c", keeps, "sh"]).arg(dir.join("heard"));
        let next = connect(account, cmd, std::fs::File::create(dir.join("log2")).unwrap()).unwrap();
        assert!(Arc::ptr_eq(&keep_agent(account, next.clone()).unwrap(), &next));
        stopped(account, &gone.client);
        assert!(running(account).is_some_and(|a| Arc::ptr_eq(&a, &next)));
        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Two sends at once to a session Codealong runs start one turn and queue the other, while
    /// the session is still being picked up in the process too: it's resumed once, then given
    /// the prompts one after the other.
    #[test]
    fn two_sends_at_once_start_one_turn() {
        init(|_| {});
        let dir = store::test_dir("acp-two-sends");
        let script = [
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{"id":\([0-9]*\),.*/\1/p'); case "$line" in"#,
            // Picking a session up takes a while, as it does a long conversation.
            r#"*'"method":"session/resume"'*) sleep 1; echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{}}";;"#,
            r#"*'"method":"session/prompt"'*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"stopReason\":\"end_turn\"}}";; esac; done"#,
        ]
        .join(" ");
        let account = "test-adapter-two-sends";
        let key = key_of(Harness::Claude, account, "s1");
        state().sessions.insert(key.clone(), Hosted { account: account.into(), id: "s1".into(), cwd: "/w".into(), ..Default::default() });
        let ag = stand_in(account, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "claude", "home": "/h" })).unwrap();
        let first = {
            let (a, key) = (a.clone(), key.clone());
            std::thread::spawn(move || send(&a, &key, "First", None))
        };
        wait_until("the session to be picked up", 10, || heard(&dir).iter().any(|l| l.contains(r#""method":"session/resume""#)));
        let asked = std::time::Instant::now();
        assert_eq!(send(&a, &key, "Second", None).unwrap().message, "Queued: it goes after the current turn.");
        assert!(asked.elapsed() < Duration::from_millis(800), "the second send waited on the first's picking up");
        assert_eq!(first.join().unwrap().unwrap().message, "Sent.");
        wait_until("both turns to end", 10, || !state().sessions[&key].running);
        let said: Vec<String> = heard(&dir)
            .iter()
            .map(|l| {
                let v: Value = serde_json::from_str(l).unwrap();
                format!("{} {}", v["method"].as_str().unwrap_or(""), v.pointer("/params/prompt/0/text").and_then(Value::as_str).unwrap_or("")).trim().to_string()
            })
            .collect();
        assert_eq!(said, ["session/resume", "session/prompt First", "session/prompt Second"]);
        assert_eq!(state().sessions[&key].error, None);
        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A session its account's process holds is deleted there, where the agent offers that, and
    /// picked up again if it's sent to after; one the process doesn't hold, or whose agent has no
    /// delete, is left to its harness with nothing sent, and one taking a turn is refused.
    #[test]
    fn a_held_session_is_deleted_by_its_process() {
        init(|_| {});
        let dir = store::test_dir("acp-delete");
        let script = r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/delete"'*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{}}";; esac; done"#;
        let account = "test-adapter-delete";
        let key = key_of(Harness::Codex, account, "s1");
        let ag = stand_in(account, script, &dir);
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "delete": {} } });

        assert!(!delete_held(account, Harness::Codex, "s1").unwrap(), "not Codealong's");
        state().sessions.insert(key.clone(), Hosted { account: account.into(), id: "s1".into(), cwd: "/w".into(), ..Default::default() });
        assert!(!delete_held(account, Harness::Codex, "s1").unwrap(), "not picked up in this process");
        set(&key, |h| (h.loaded, h.held, h.running) = (true, true, true));
        assert_eq!(delete_held(account, Harness::Codex, "s1").unwrap_err().to_string(), "It's taking a turn in Codealong: stop it first.");
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": {} });
        set(&key, |h| h.running = false);
        assert!(!delete_held(account, Harness::Codex, "s1").unwrap(), "its agent has no delete");
        assert!(heard(&dir).is_empty());

        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "delete": {} } });
        assert!(delete_held(account, Harness::Codex, "s1").unwrap());
        assert_eq!(heard(&dir), [r#"{"id":1,"jsonrpc":"2.0","method":"session/delete","params":{"sessionId":"s1"}}"#]);
        assert!(!state().sessions[&key].loaded && !state().sessions[&key].held);
        // Deleted, it's the harness's to archive again.
        assert!(!delete_held(account, Harness::Codex, "s1").unwrap());
        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A send while a session is being deleted in its process is refused, not written to it, as
    /// is a second delete; a delete that fails leaves it to be picked up again, as the adapter may
    /// have closed it, and the next delete goes to the process again, which may still hold it.
    #[test]
    fn a_session_being_deleted_takes_no_send_and_a_failed_delete_lets_it_go() {
        init(|_| {});
        let dir = store::test_dir("acp-delete-send");
        // It takes a while over the delete, then fails it.
        let script = r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/delete"'*) sleep 1; echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{\"code\":-32603,\"message\":\"archive failed\"}}";; esac; done"#;
        let account = "test-adapter-delete-send";
        let key = key_of(Harness::Codex, account, "s1");
        let ag = stand_in(account, script, &dir);
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "delete": {} } });
        state().sessions.insert(key.clone(), Hosted { account: account.into(), id: "s1".into(), cwd: "/w".into(), loaded: true, held: true, ..Default::default() });
        let deleting = std::thread::spawn(move || delete_held(account, Harness::Codex, "s1"));
        wait_until("the delete to be sent", 10, || heard(&dir).len() == 1);
        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "codex", "home": "/h" })).unwrap();
        assert_eq!(send(&a, &key, "Go on", None).unwrap_err().to_string(), "It's being archived.");
        assert_eq!(delete_held(account, Harness::Codex, "s1").unwrap_err().to_string(), "It's being archived.");
        assert!(deleting.join().unwrap().unwrap_err().to_string().contains("archive failed"));
        let h = state().sessions[&key].clone();
        assert_eq!((h.loaded, h.held, h.deleting, h.running), (false, true, false, false));
        assert_eq!(heard(&dir).len(), 1, "nothing but the delete was written");
        // Tried again, it goes to the process, which may still hold the session.
        assert!(delete_held(account, Harness::Codex, "s1").unwrap_err().to_string().contains("archive failed"));
        assert_eq!(heard(&dir).len(), 2);
        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Stop while a session is still being picked up in the process ends the turn there, and
    /// its prompt never goes, nor anything sent meanwhile; the next send goes as usual.
    #[test]
    fn a_stop_while_picking_up_sends_nothing() {
        init(|_| {});
        let dir = store::test_dir("acp-stop-picking-up");
        let script = [
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{"id":\([0-9]*\),.*/\1/p'); case "$line" in"#,
            r#"*'"method":"session/resume"'*) sleep 1; echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{}}";;"#,
            r#"*'"method":"session/prompt"'*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"stopReason\":\"end_turn\"}}";; esac; done"#,
        ]
        .join(" ");
        let account = "test-adapter-stop-picking-up";
        let key = key_of(Harness::Claude, account, "s1");
        state().sessions.insert(key.clone(), Hosted { account: account.into(), id: "s1".into(), cwd: "/w".into(), ..Default::default() });
        let ag = stand_in(account, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "claude", "home": "/h" })).unwrap();
        let first = {
            let (a, key) = (a.clone(), key.clone());
            std::thread::spawn(move || send(&a, &key, "First", None))
        };
        wait_until("the session to be picked up", 10, || heard(&dir).iter().any(|l| l.contains(r#""method":"session/resume""#)));
        assert_eq!(send(&a, &key, "Second", None).unwrap().message, "Queued: it goes after the current turn.");
        cancel(&key).unwrap();
        assert!(!state().sessions[&key].running);
        assert_eq!(first.join().unwrap().unwrap_err().to_string(), "Stopped before it was sent.");
        // Long enough for a prompt to be written, had one gone.
        std::thread::sleep(Duration::from_millis(500));
        let said = |dir: &Path| heard(dir).iter().map(|l| serde_json::from_str::<Value>(l).unwrap()).map(|v| format!("{} {}", v["method"].as_str().unwrap_or(""), v.pointer("/params/prompt/0/text").and_then(Value::as_str).unwrap_or("")).trim().to_string()).collect::<Vec<_>>();
        assert_eq!(said(&dir), ["session/resume"]);
        let h = state().sessions[&key].clone();
        assert_eq!((h.loaded, h.running, h.queue.len(), h.error), (true, false, 0, None));
        assert_eq!(h.returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["Second"]);
        let returned_id = state().sessions[&key].returned[0].id.clone();
        assert_eq!(send(&a, &key, "Again", None).unwrap().message, "Sent.");
        wait_until("its turn to end", 10, || !state().sessions[&key].running);
        assert_eq!(state().sessions[&key].returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["Second"], "background or subsequent send must not erase unacknowledged returned prompts");
        ack_returned(&key, &[returned_id]).unwrap();
        assert!(state().sessions[&key].returned.is_empty());
        assert_eq!(said(&dir), ["session/resume", "session/prompt Again"]);
        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A turn that fails takes what was sent while it ran with it, and its error says so: none of
    /// it goes, then or behind the next send.
    #[test]
    fn a_failed_turn_drops_its_queue_and_says_so() {
        init(|_| {});
        let dir = store::test_dir("acp-failed-turn");
        let script = [
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{"id":\([0-9]*\),.*/\1/p'); case "$line" in"#,
            // The first prompt fails a moment later, as an agent's overloaded API might.
            r#"*'"text":"First"'*) sleep 1; echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{\"code\":-32603,\"message\":\"Overloaded.\"}}";;"#,
            r#"*'"method":"session/prompt"'*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"stopReason\":\"end_turn\"}}";; esac; done"#,
        ]
        .join(" ");
        let account = "test-adapter-failed-turn";
        let key = key_of(Harness::Claude, account, "s1");
        state().sessions.insert(key.clone(), Hosted { account: account.into(), id: "s1".into(), cwd: "/w".into(), loaded: true, ..Default::default() });
        stand_in(account, &script, &dir);
        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "claude", "home": "/h" })).unwrap();
        assert_eq!(send(&a, &key, "First", None).unwrap().message, "Sent.");
        assert_eq!(send(&a, &key, "Second", None).unwrap().message, "Queued: it goes after the current turn.");
        wait_until("the turn to fail", 10, || !state().sessions[&key].running);
        let h = state().sessions[&key].clone();
        assert_eq!(h.error.as_deref(), Some("Overloaded. What was sent while it ran wasn't sent and was put back in the reply box."));
        assert!(h.queue.is_empty());
        assert_eq!(h.returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["Second"]);
        assert_eq!(send(&a, &key, "Third", None).unwrap().message, "Sent.");
        wait_until("the next turn to end", 10, || !state().sessions[&key].running);
        let prompts: Vec<String> = heard(&dir).iter().filter_map(|l| serde_json::from_str::<Value>(l).unwrap().pointer("/params/prompt/0/text").and_then(Value::as_str).map(String::from)).collect();
        assert_eq!(prompts, ["First", "Third"]);
        assert_eq!(state().sessions[&key].error, None);
        assert_eq!(state().sessions[&key].cut_off, None, "a turn that failed wasn't cut off");
        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sets_only_the_options_a_session_offers() {
        // As claude-agent-acp lists them once a model that takes effort is chosen.
        let options = json!([
            { "id": "model", "category": "model", "options": [{ "value": "default" }, { "value": "opus" }] },
            { "id": "effort", "category": "thought_level", "options": [{ "value": "low" }, { "value": "xhigh" }] },
        ]);
        assert_eq!(offered_option(&options, "model", "opus").as_deref(), Some("model"));
        assert_eq!(offered_option(&options, "thought_level", "xhigh").as_deref(), Some("effort"));
        assert_eq!(offered_option(&options, "thought_level", "max"), None);
        assert_eq!(offered_option(&Value::Null, "model", "opus"), None);
    }

    #[test]
    fn keys_read_like_the_boards() {
        assert_eq!(key_of(Harness::Claude, "claude2", "abc"), "claude:claude2:abc");
        assert_eq!(key_of(Harness::Opencode, "opencode", "ses_1"), "opencode:opencode:ses_1");
    }

    #[test]
    fn an_account_setting_picks_the_adapter() {
        let mut a: AccountCfg = serde_json::from_value(json!({ "name": "oc", "harness": "opencode", "home": "~/.local/share/opencode", "command": "XDG_DATA_HOME=/x opencode" })).unwrap();
        assert_eq!(adapter_command(&a).unwrap().0, "XDG_DATA_HOME=/x opencode acp");
        a.acp = Some("my-agent --acp".into());
        assert_eq!(adapter_command(&a).unwrap().0, "my-agent --acp");
        let ag: AccountCfg = serde_json::from_value(json!({ "name": "ag", "harness": "antigravity", "home": "~/.gemini/antigravity" })).unwrap();
        assert!(adapter_command(&ag).unwrap().0.starts_with("agy acp --process-per-session --log-file "));
        let cursor: AccountCfg = serde_json::from_value(json!({ "name": "cursor", "harness": "cursor", "home": "~/.cursor" })).unwrap();
        assert!(adapter_command(&cursor).is_err());
    }

    #[test]
    fn antigravity_overlay_combines_model_and_thought_level_and_names_modes() {
        let key = key_of(Harness::Antigravity, "test-ag-overlay", "s1");
        let ag_options = |model: &str, level: Option<&str>, mode: &str| {
            let mut opts = vec![json!({
                "id": "model", "category": "model", "currentValue": model,
                "options": [{ "value": "gemini-4-neon" }, { "value": "gemini-pro-orchestrator-neon" }, { "value": "gpt-oss-120b-medium" }]
            })];
            if let Some(l) = level {
                opts.push(json!({
                    "id": "thought_level", "category": "thought_level", "currentValue": l,
                    "options": [{ "value": "low" }, { "value": "medium" }, { "value": "high" }, { "value": "xhigh" }]
                }));
            }
            opts.push(json!({
                "id": "mode", "category": "mode", "currentValue": mode,
                "options": [
                    { "value": "default", "name": "Default" },
                    { "value": "accept-edits", "name": "Accept edits" },
                    { "value": "auto", "name": "Auto" },
                    { "value": "plan", "name": "Plan" },
                ]
            }));
            Value::Array(opts)
        };
        state().sessions.insert(key.clone(), Hosted { account: "test-ag-overlay".into(), id: "s1".into(), cwd: "/w".into(), options: ag_options("gemini-4-neon", Some("xhigh"), "auto"), ..Default::default() });
        let mut s = Session { harness: Harness::Antigravity, ..crate::fixtures::session(&key) };
        overlay(&mut s, 0);
        assert_eq!(s.model.as_deref(), Some("gemini-4-neon-xhigh"));
        assert_eq!(s.effort, None);
        assert_eq!(s.mode.as_ref().map(|m| (m.id.as_str(), m.kind)), Some(("auto", ModeKind::Auto)));
        assert_eq!(s.modes.iter().map(|m| (m.id.as_str(), m.kind)).collect::<Vec<_>>(), [("default", ModeKind::Asks), ("accept-edits", ModeKind::Edits), ("auto", ModeKind::Auto), ("plan", ModeKind::Plan)]);

        // A model with no thought_level stays as-is.
        state().sessions.get_mut(&key).unwrap().options = ag_options("gemini-pro-orchestrator-neon", None, "plan");
        let mut s = Session { harness: Harness::Antigravity, ..crate::fixtures::session(&key) };
        overlay(&mut s, 0);
        assert_eq!(s.model.as_deref(), Some("gemini-pro-orchestrator-neon"));
        assert_eq!(s.effort, None);
        assert_eq!(s.mode.as_ref().map(|m| (m.id.as_str(), m.kind)), Some(("plan", ModeKind::Plan)));
        state().sessions.remove(&key);
    }

    #[test]
    fn switching_a_compound_model_sets_model_and_thought_level() {
        init(|_| {});
        let dir = store::test_dir("acp-compound-model");
        let ag_opts = |model: &str, level: Option<&str>, levels: &[&str]| {
            let mut opts = vec![json!({
                "id": "model", "category": "model", "currentValue": model,
                "options": [{ "value": "gemini-4-neon" }, { "value": "gemini-3.8-flash" }, { "value": "gemini-pro-orchestrator-neon" }]
            })];
            if let Some(l) = level {
                opts.push(json!({
                    "id": "thought_level", "category": "thought_level", "currentValue": l,
                    "options": levels.iter().map(|v| json!({ "value": v })).collect::<Vec<_>>()
                }));
            }
            Value::Array(opts)
        };
        let flash_high = serde_json::to_string(&ag_opts("gemini-3.8-flash", Some("high"), &["low", "medium", "high"])).unwrap();
        let flash_low = serde_json::to_string(&ag_opts("gemini-3.8-flash", Some("low"), &["low", "medium", "high"])).unwrap();
        let flash_med = serde_json::to_string(&ag_opts("gemini-3.8-flash", Some("medium"), &["low", "medium", "high"])).unwrap();
        let neon_high = serde_json::to_string(&ag_opts("gemini-4-neon", Some("high"), &["low", "medium", "high", "xhigh"])).unwrap();
        let orch = serde_json::to_string(&ag_opts("gemini-pro-orchestrator-neon", None, &[])).unwrap();
        std::fs::write(dir.join("flash_high"), &flash_high).unwrap();
        std::fs::write(dir.join("flash_low"), &flash_low).unwrap();
        std::fs::write(dir.join("flash_med"), &flash_med).unwrap();
        std::fs::write(dir.join("neon_high"), &neon_high).unwrap();
        std::fs::write(dir.join("orch"), &orch).unwrap();
        let script = format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"configId":"model"'*'"value":"gemini-3.8-flash"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":$(cat '{}')}}}}";; *'"configId":"model"'*'"value":"gemini-4-neon"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":$(cat '{}')}}}}";; *'"configId":"model"'*'"value":"gemini-pro-orchestrator-neon"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":$(cat '{}')}}}}";; *'"configId":"thought_level"'*'"value":"low"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":$(cat '{}')}}}}";; *'"configId":"thought_level"'*'"value":"medium"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":$(cat '{}')}}}}";; esac; done"#,
            dir.join("flash_high").display(),
            dir.join("neon_high").display(),
            dir.join("orch").display(),
            dir.join("flash_low").display(),
            dir.join("flash_med").display(),
        );
        let account = "test-adapter-compound";
        let key = key_of(Harness::Antigravity, account, "s1");
        state().sessions.insert(key.clone(), Hosted { account: account.into(), id: "s1".into(), cwd: "/w".into(), loaded: true, options: ag_opts("gemini-4-neon", Some("high"), &["low", "medium", "high", "xhigh"]), ..Default::default() });
        let _ag = stand_in(account, &script, &dir);
        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "antigravity", "home": "/h" })).unwrap();

        // Switching across model + level sends `model` then `thought_level`.
        switch(&a, &key, Switch::Model("gemini-3.8-flash-low"), None).unwrap();
        let mut s = Session { harness: Harness::Antigravity, ..crate::fixtures::session(&key) };
        overlay(&mut s, 0);
        assert_eq!(s.model.as_deref(), Some("gemini-3.8-flash-low"));
        assert_eq!(heard(&dir).len(), 2);

        // Switching only the level on the current model sends just `thought_level`.
        switch(&a, &key, Switch::Model("gemini-3.8-flash-medium"), None).unwrap();
        assert_eq!(heard(&dir).len(), 3);
        assert!(heard(&dir)[2].contains(r#""configId":"thought_level""#));

        // A model that doesn't take that level is refused without changing the model.
        let err = switch(&a, &key, Switch::Model("gemini-3.8-flash-xhigh"), None).unwrap_err().to_string();
        assert!(err.contains("doesn't offer gemini-3.8-flash-xhigh"), "{err}");
        assert_eq!(heard(&dir).len(), 3, "no RPC when already on that model");

        // A model offered directly (no thought_level) sets `model` alone.
        switch(&a, &key, Switch::Model("gemini-pro-orchestrator-neon"), None).unwrap();
        let mut s = Session { harness: Harness::Antigravity, ..crate::fixtures::session(&key) };
        overlay(&mut s, 0);
        assert_eq!(s.model.as_deref(), Some("gemini-pro-orchestrator-neon"));

        // Switching from orchestrator to a model+level that target doesn't offer restores orchestrator.
        let err = switch(&a, &key, Switch::Model("gemini-3.8-flash-xhigh"), None).unwrap_err().to_string();
        assert!(err.contains("doesn't offer gemini-3.8-flash-xhigh"), "{err}");
        assert!(heard(&dir).last().unwrap().contains(r#""value":"gemini-pro-orchestrator-neon""#), "{:?}", heard(&dir));

        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn switching_model_on_unloaded_hosted_session_loads_it_and_switches() {
        init(|_| {});
        let dir = store::test_dir("acp-unloaded-switch");
        let ag_opts = |model: &str, level: &str| {
            json!([
                { "id": "model", "category": "model", "currentValue": model, "options": [{ "value": "gemini-4-neon" }, { "value": "gemini-3.8-flash" }] },
                { "id": "thought_level", "category": "thought_level", "currentValue": level, "options": [{ "value": "low" }, { "value": "high" }] }
            ])
        };
        let neon_high = serde_json::to_string(&ag_opts("gemini-4-neon", "high")).unwrap();
        let flash_high = serde_json::to_string(&ag_opts("gemini-3.8-flash", "high")).unwrap();
        let flash_low = serde_json::to_string(&ag_opts("gemini-3.8-flash", "low")).unwrap();
        std::fs::write(dir.join("neon_high"), &neon_high).unwrap();
        std::fs::write(dir.join("flash_high"), &flash_high).unwrap();
        std::fs::write(dir.join("flash_low"), &flash_low).unwrap();
        let script = format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":$(cat '{}')}}}}";; *'"configId":"model"'*'"value":"gemini-3.8-flash"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":$(cat '{}')}}}}";; *'"configId":"thought_level"'*'"value":"low"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":$(cat '{}')}}}}";; esac; done"#,
            dir.join("neon_high").display(),
            dir.join("flash_high").display(),
            dir.join("flash_low").display(),
        );
        let account = "test-adapter-unloaded-switch";
        let key = key_of(Harness::Antigravity, account, "s1");
        state().sessions.insert(key.clone(), Hosted { account: account.into(), id: "s1".into(), cwd: "/w".into(), loaded: false, ..Default::default() });
        let ag = stand_in(account, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let disabled: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "antigravity", "home": "/h", "disabled": true })).unwrap();
        assert!(switch(&disabled, &key, Switch::Model("gemini-3.8-flash-low"), None).is_err());

        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "antigravity", "home": "/h" })).unwrap();
        assert_eq!(switch(&a, &key, Switch::Model("gemini-3.8-flash-low"), None).unwrap(), Switched::Now);
        let mut s = Session { harness: Harness::Antigravity, ..crate::fixtures::session(&key) };
        overlay(&mut s, 0);
        assert!(s.live);
        assert_eq!(s.model.as_deref(), Some("gemini-3.8-flash-low"));
        let log = heard(&dir);
        assert_eq!(log.len(), 3, "{log:?}");
        assert!(log[0].contains(r#""method":"session/resume""#), "{log:?}");
        assert!(log[1].contains(r#""configId":"model""#) && log[1].contains(r#""value":"gemini-3.8-flash""#), "{log:?}");
        assert!(log[2].contains(r#""configId":"thought_level""#) && log[2].contains(r#""value":"low""#), "{log:?}");

        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn on_permission_reads_antigravity_command_line_input() {
        let dir = store::test_dir("acp-ag-perm");
        let account = "test-adapter-ag-perm";
        let key = key_of(Harness::Antigravity, account, "s1");
        state().sessions.insert(key.clone(), Hosted { account: account.into(), id: "s1".into(), cwd: "/w".into(), loaded: true, running: true, ..Default::default() });
        let ag = stand_in(account, "while IFS= read -r _; do :; done", &dir);
        let link = ag.client.link();
        hear(
            account,
            &link,
            &json!({
                "jsonrpc": "2.0",
                "id": "1",
                "method": "session/request_permission",
                "params": {
                    "sessionId": "s1",
                    "toolCall": {
                        "toolCallId": "call_1",
                        "name": "run_command",
                        "title": "cargo test",
                        "kind": "execute",
                        "rawInput": { "CommandLine": "cargo test", "WaitMsBeforeAsync": 5000 }
                    },
                    "options": [{ "optionId": "allow", "name": "Allow", "kind": "allow_once" }, { "optionId": "deny", "name": "Deny", "kind": "reject_once" }]
                }
            }),
        );
        let p = pending(&key).expect("pending permission");
        assert_eq!(p.label, "run_command · `cargo test`");
        assert_eq!(p.input.as_deref(), Some("cargo test"));
        assert!(!p.always && !p.no_once);

        // Long commands clip through `transcript::clip_input` (trimmed first) so the approval card's
        // input matches the conversation's line for the same call.
        let long = format!("\n  {}\n", "x".repeat(4100));
        state().sessions.get_mut(&key).unwrap().permissions.clear();
        hear(
            account,
            &link,
            &json!({
                "jsonrpc": "2.0",
                "id": "2",
                "method": "session/request_permission",
                "params": {
                    "sessionId": "s1",
                    "toolCall": {
                        "toolCallId": "call_2",
                        "name": "run_command",
                        "title": "long",
                        "kind": "execute",
                        "rawInput": { "CommandLine": long }
                    },
                    "options": [{ "optionId": "allow", "name": "Allow", "kind": "allow_once" }]
                }
            }),
        );
        assert_eq!(pending(&key).unwrap().input.as_deref(), Some(crate::transcript::clip_input(&long).as_str()));
        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn on_permission_auto_allows_antigravity_always_proceed_in_default_mode_only() {
        let dir = store::test_dir("acp-ag-auto-allow");
        let app_home = dir.join("antigravity");
        let cli_home = dir.join("antigravity-cli");
        std::fs::create_dir_all(&app_home).unwrap();
        std::fs::create_dir_all(&cli_home).unwrap();
        let settings = cli_home.join("settings.json");
        std::fs::write(&settings, json!({ "toolPermission": "always-proceed" }).to_string()).unwrap();

        let account = "test-adapter-ag-auto-allow";
        let key = key_of(Harness::Antigravity, account, "s1");
        let mode_opts = |cur: &str| json!([{ "id": "mode", "category": "mode", "currentValue": cur, "options": [{ "value": "default" }, { "value": "auto" }, { "value": "plan" }] }]);
        state().sessions.insert(key.clone(), Hosted { account: account.into(), id: "s1".into(), cwd: "/w".into(), loaded: true, running: true, options: mode_opts("default"), ..Default::default() });
        let mut cmd = Command::new(crate::procs::posix_tool("sh"));
        cmd.args(["-c", r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; done"#, "sh"]).arg(dir.join("heard"));
        let ag = connect_as(account, Some((Harness::Antigravity, app_home.clone())), None, cmd, std::fs::File::create(dir.join("log")).unwrap()).unwrap();
        state().agents.insert(account.into(), ag.clone());
        let link = ag.client.link();
        let perm = |id: &str, call: Value, options: Value| {
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "method": "session/request_permission",
                "params": { "sessionId": "s1", "toolCall": call, "options": options }
            })
        };
        let run_cmd = json!({ "toolCallId": "call_1", "name": "run_command", "title": "git status", "kind": "execute", "rawInput": { "CommandLine": "git status" } });
        let once_opts = json!([{ "optionId": "allow", "name": "Allow", "kind": "allow_once" }, { "optionId": "deny", "name": "Deny", "kind": "reject_once" }]);

        // Default mode + toolPermission: always-proceed -> auto-answered with allow_once, never pending.
        hear(account, &link, &perm("1", run_cmd.clone(), once_opts.clone()));
        wait_until("auto-allow response written", 10, || !heard(&dir).is_empty());
        assert_eq!(pending(&key), None);
        assert_eq!(heard(&dir), [r#"{"id":"1","jsonrpc":"2.0","result":{"outcome":{"optionId":"allow","outcome":"selected"}}}"#]);

        // Plans are never auto-approved, even under always-proceed.
        let plan_call = json!({ "toolCallId": "call_plan", "name": "ExitPlanMode", "title": "Approve Plan", "kind": "switch_mode", "rawInput": { "plan": "Step 1" } });
        hear(account, &link, &perm("2", plan_call, once_opts.clone()));
        assert_eq!(pending(&key).as_ref().map(|p| p.id.as_str()), Some("call_plan"));
        state().sessions.get_mut(&key).unwrap().permissions.clear();

        // Without an allow_once option, never auto-approves with allow_always.
        let always_only = json!([{ "optionId": "always", "name": "Always", "kind": "allow_always" }, { "optionId": "deny", "name": "Deny", "kind": "reject_once" }]);
        hear(account, &link, &perm("3", run_cmd.clone(), always_only));
        assert_eq!(pending(&key).as_ref().map(|p| p.id.as_str()), Some("call_1"));
        state().sessions.get_mut(&key).unwrap().permissions.clear();

        // Switching to a non-default mode stops auto-approval.
        state().sessions.get_mut(&key).unwrap().options = mode_opts("auto");
        hear(account, &link, &perm("4", run_cmd.clone(), once_opts.clone()));
        assert_eq!(pending(&key).as_ref().map(|p| p.id.as_str()), Some("call_1"));
        state().sessions.get_mut(&key).unwrap().permissions.clear();

        // Changing settings.json away from always-proceed takes effect on the next ask.
        state().sessions.get_mut(&key).unwrap().options = mode_opts("default");
        std::fs::write(&settings, json!({ "toolPermission": "request-review" }).to_string()).unwrap();
        hear(account, &link, &perm("5", run_cmd, once_opts));
        assert_eq!(pending(&key).as_ref().map(|p| p.id.as_str()), Some("call_1"));

        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `agy acp` lists only its modes while it can't reach Google, and a session begun then is on
    /// no model, every prompt ending "plan model not specified" until it's set on one: once the
    /// agent lists its models again, the next prompt goes on the model the session was asked to
    /// start on, though a mode switch has its options list models by then, and a switch asked
    /// meanwhile isn't refused for want of a list.
    #[test]
    fn a_session_begun_while_its_agent_listed_no_models_is_set_on_one_once_it_does() {
        init(|_| {});
        let dir = store::test_dir("acp-no-models");
        let modes = json!({ "id": "mode", "category": "mode", "currentValue": "default", "options": [{ "value": "default" }, { "value": "plan" }] });
        let listed = |level: &str| {
            json!([
                { "id": "model", "category": "model", "currentValue": "gemini-4-neon", "options": [{ "value": "gemini-4-neon" }, { "value": "gemini-4-carbon" }] },
                { "id": "thought_level", "category": "thought_level", "currentValue": level, "options": [{ "value": "high" }, { "value": "xhigh" }] },
                modes,
            ])
        };
        let offline = json!([modes]);
        std::fs::write(dir.join("offline"), offline.to_string()).unwrap();
        std::fs::write(dir.join("high"), listed("high").to_string()).unwrap();
        std::fs::write(dir.join("xhigh"), listed("xhigh").to_string()).unwrap();
        let answer = |file: &str| format!(r#"echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":$(cat '{}')}}}}""#, dir.join(file).display());
        let script = [
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{"id":\([0-9]*\),.*/\1/p'); case "$line" in"#.to_string(),
            // It lists its models once it can reach Google: here, once there's a file saying so.
            format!(r#"*'"configId":"mode"'*) if [ -f '{}' ]; then {}; else {}; fi;;"#, dir.join("online").display(), answer("high"), answer("offline")),
            format!(r#"*'"configId":"thought_level"'*'"value":"xhigh"'*) {};;"#, answer("xhigh")),
            r#"*'"method":"session/prompt"'*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"stopReason\":\"end_turn\"}}";; esac; done"#.to_string(),
        ]
        .join(" ");
        let account = "test-adapter-no-models";
        let key = key_of(Harness::Antigravity, account, "s1");
        let ag = stand_in(account, &script, &dir);
        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "antigravity", "home": "/h" })).unwrap();
        let said = || {
            heard(&dir)
                .iter()
                .map(|l| {
                    let v: Value = serde_json::from_str(l).unwrap();
                    let p = &v["params"];
                    let what = [&p["configId"], &p["value"], &p["prompt"][0]["text"]].iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(" ");
                    format!("{} {what}", v["method"].as_str().unwrap_or(""))
                })
                .collect::<Vec<_>>()
        };

        // Started while it lists none, the session can't be set on the model asked for, as `start`
        // finds before it remembers that model for later.
        let options = tune(&ag, "s1", &json!({ "configOptions": offline }), Some("gemini-4-neon-xhigh"), None).unwrap();
        assert!(lists_no_model(&options));
        assert_eq!(said(), ["session/set_config_option mode default"]);
        assert!(can_set_model(&options, "gemini-4-carbon"), "a switch waits to be tried");
        state().sessions.insert(key.clone(), Hosted { account: account.into(), id: "s1".into(), cwd: "/w".into(), loaded: true, no_model: no_model(&options, Some("gemini-4-neon-xhigh")), options, ..Default::default() });

        // Still listing none, the prompt goes as it is, and its agent says why it can't run.
        assert_eq!(send(&a, &key, "First", None).unwrap().message, "Sent.");
        wait_until("the first turn to end", 10, || !state().sessions[&key].running);
        assert_eq!(said()[1..], ["session/set_config_option mode default", "session/prompt First"]);
        assert_eq!(state().sessions[&key].no_model, Some(NoModel { asked: Some("gemini-4-neon-xhigh".into()) }));

        // Listing them again, it answers a mode switch with them all, the session still on none.
        std::fs::write(dir.join("online"), "").unwrap();
        switch_mode(&a, &key, "plan", None).unwrap();
        assert!(!lists_no_model(&state().sessions[&key].options));
        // The next prompt goes on the model asked for, and the one after as it is.
        assert_eq!(send(&a, &key, "Second", None).unwrap().message, "Sent.");
        wait_until("the second turn to end", 10, || !state().sessions[&key].running);
        assert_eq!(send(&a, &key, "Third", None).unwrap().message, "Sent.");
        wait_until("the third turn to end", 10, || !state().sessions[&key].running);
        assert_eq!(said()[3..], ["session/set_config_option mode plan", "session/set_config_option thought_level xhigh", "session/prompt Second", "session/prompt Third"]);
        let mut s = Session { harness: Harness::Antigravity, ..crate::fixtures::session(&key) };
        overlay(&mut s, 0);
        assert_eq!(s.model.as_deref(), Some("gemini-4-neon-xhigh"));
        assert_eq!(state().sessions[&key].no_model, None);

        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `agy acp` starts each session in `default`, and puts one it picks up back there, whatever
    /// the command line's settings start its terminal UI in; Codealong puts it in that mode as it
    /// starts and as it's picked up, once, and leaves it as its agent starts it when they say none.
    #[test]
    fn a_hosted_antigravity_session_starts_in_the_settings_agent_mode() {
        let dir = store::test_dir("acp-ag-start-mode");
        let app_home = dir.join("antigravity");
        let cli_home = dir.join("antigravity-cli");
        std::fs::create_dir_all(&app_home).unwrap();
        std::fs::create_dir_all(&cli_home).unwrap();
        let settings = cli_home.join("settings.json");
        let mode_opts = |cur: &str| json!([{ "id": "mode", "category": "mode", "currentValue": cur, "options": [{ "value": "default" }, { "value": "accept-edits" }, { "value": "auto" }, { "value": "plan" }] }]);
        std::fs::write(dir.join("default"), mode_opts("default").to_string()).unwrap();
        std::fs::write(dir.join("auto"), mode_opts("auto").to_string()).unwrap();
        let script = format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":$(cat '{}')}}}}";; *'"configId":"mode"'*'"value":"auto"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":$(cat '{}')}}}}";; esac; done"#,
            dir.join("default").display(),
            dir.join("auto").display(),
        );
        let account = "test-adapter-ag-start-mode";
        let key = key_of(Harness::Antigravity, account, "s1");
        let mut cmd = Command::new(crate::procs::posix_tool("sh"));
        cmd.args(["-c", &script, "sh"]).arg(dir.join("heard"));
        let ag = connect_as(account, Some((Harness::Antigravity, app_home.clone())), None, cmd, std::fs::File::create(dir.join("log")).unwrap()).unwrap();
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        state().agents.insert(account.into(), ag.clone());
        let mode_sets = || heard(&dir).iter().filter(|l| l.contains(r#""method":"session/set_config_option""#) && l.contains(r#""configId":"mode""#) && l.contains(r#""value":"auto""#)).count();
        let new_session = || json!({ "sessionId": "s1", "configOptions": mode_opts("default") });

        // No agentMode in the settings: the session stays as its agent starts it.
        std::fs::write(&settings, json!({ "toolPermission": "request-review" }).to_string()).unwrap();
        assert_eq!(current_option(&start_mode(&ag, "s1", new_session()).unwrap()["configOptions"], "mode").as_deref(), Some("default"));
        assert_eq!(mode_sets(), 0);

        // agentMode auto: a new session is switched to it, as `start` takes its answer.
        std::fs::write(&settings, json!({ "agentMode": "auto" }).to_string()).unwrap();
        assert_eq!(current_option(&start_mode(&ag, "s1", new_session()).unwrap()["configOptions"], "mode").as_deref(), Some("auto"));
        assert_eq!(mode_sets(), 1);
        // One its agent says is in it already isn't switched again.
        start_mode(&ag, "s1", json!({ "sessionId": "s1", "configOptions": mode_opts("auto") })).unwrap();
        assert_eq!(mode_sets(), 1);

        // Picked up again (`session/resume` answers in `default`), it goes back to auto.
        state().sessions.insert(key.clone(), Hosted { account: account.into(), id: "s1".into(), cwd: "/w".into(), ..Default::default() });
        load(&ag, &key, "s1", "/w").unwrap();
        assert_eq!(current_option(&state().sessions[&key].options, "mode").as_deref(), Some("auto"));
        assert_eq!(mode_sets(), 2);

        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sends_kept_images_as_acp_image_blocks_and_leaves_files_as_paths() {
        let (images, files) = (crate::fixtures::scratch("acp-img"), crate::fixtures::scratch("acp-files"));
        let png: &[u8] = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00\x00\x01\x00\x00\x00\x01\x08\x06\x00\x00\x00\x1f\x15\xc4\x89";
        let shot = crate::attachments::keep_in(&images, &files, png, "shot.png").unwrap();
        let doc = crate::attachments::keep_in(&images, &files, b"log", "crash.log").unwrap();
        let text = format!("Match this:\n![image]({})\nand [crash.log]({})", shot.path, doc.path);
        let b64 = data_encoding::BASE64.encode(png);
        assert_eq!(
            prompt_blocks_in(&text, true, &images, &files),
            json!([
                { "type": "text", "text": format!("Match this:\nand [crash.log]({}/{})", files.display(), doc.path.strip_prefix("files/").unwrap()) },
                { "type": "image", "mimeType": "image/png", "data": b64 },
            ])
        );
        // An image alone sends only the image block; an agent without image capability gets paths.
        assert_eq!(prompt_blocks_in(&format!("![image]({})", shot.path), true, &images, &files), json!([{ "type": "image", "mimeType": "image/png", "data": b64 }]));
        assert_eq!(
            prompt_blocks_in(&format!("![image]({})", shot.path), false, &images, &files),
            json!([{ "type": "text", "text": format!("![image]({}/{})", images.display(), shot.path.strip_prefix("images/").unwrap()) }])
        );
        let dir = store::test_dir("acp-img-caps");
        let ag = stand_in("test-adapter-img-caps", "while IFS= read -r _; do :; done", &dir);
        assert!(!ag.can("image"));
        *ag.caps.lock().unwrap() = json!({ "promptCapabilities": { "image": false } });
        assert!(!ag.can("image"));
        *ag.caps.lock().unwrap() = json!({ "promptCapabilities": { "image": true } });
        assert!(ag.can("image"));
        state().agents.remove("test-adapter-img-caps");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mid_turn_switches_queue_and_apply_before_the_next_queued_prompt() {
        init(|_| {});
        let dir = store::test_dir("acp-queued-switch");
        let ag_opts = |model: &str, level: Option<&str>, levels: &[&str]| {
            let mut opts = vec![json!({
                "id": "model", "category": "model", "currentValue": model,
                "options": [{ "value": "gemini-4-neon" }, { "value": "gemini-3.8-flash" }]
            })];
            if let Some(l) = level {
                opts.push(json!({
                    "id": "thought_level", "category": "thought_level", "currentValue": l,
                    "options": levels.iter().map(|v| json!({ "value": v })).collect::<Vec<_>>()
                }));
            }
            Value::Array(opts)
        };
        let flash_high = serde_json::to_string(&ag_opts("gemini-3.8-flash", Some("high"), &["low", "medium", "high"])).unwrap();
        let flash_med = serde_json::to_string(&ag_opts("gemini-3.8-flash", Some("medium"), &["low", "medium", "high"])).unwrap();
        std::fs::write(dir.join("flash_high"), &flash_high).unwrap();
        std::fs::write(dir.join("flash_med"), &flash_med).unwrap();
        let release = dir.join("release");
        let script = format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/prompt"'*'"first"'*) while [ ! -f '{}' ]; do sleep 0.05; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; *'"method":"session/prompt"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; *'"configId":"model"'*'"value":"gemini-3.8-flash"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":$(cat '{}')}}}}";; *'"configId":"thought_level"'*'"value":"medium"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":$(cat '{}')}}}}";; esac; done"#,
            release.display(),
            dir.join("flash_high").display(),
            dir.join("flash_med").display(),
        );
        let account = "test-adapter-queued-ag";
        let key = key_of(Harness::Antigravity, account, "s1");
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: account.into(),
                id: "s1".into(),
                cwd: "/w".into(),
                loaded: true,
                options: ag_opts("gemini-4-neon", Some("high"), &["low", "medium", "high", "xhigh"]),
                ..Default::default()
            },
        );
        let _ag = stand_in(account, &script, &dir);
        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "antigravity", "home": "/h" })).unwrap();

        // Start turn 1 and wait until the agent receives it.
        assert_eq!(send(&a, &key, "first", None).unwrap().message, "Sent.");
        wait_until("turn 1 prompt sent", 10, || !heard(&dir).is_empty());

        // Mid-turn switches queue without firing an RPC yet, and overlay shows the pending target.
        assert_eq!(switch(&a, &key, Switch::Model("gemini-3.8-flash-low"), None).unwrap(), Switched::Queued);
        assert_eq!(heard(&dir).len(), 1);
        let mut s = Session { harness: Harness::Antigravity, ..crate::fixtures::session(&key) };
        overlay(&mut s, 0);
        assert_eq!(s.model.as_deref(), Some("gemini-3.8-flash-low"));

        // An unoffered model is still refused immediately without losing the queued pick.
        let err = switch(&a, &key, Switch::Model("no-such-model"), None).unwrap_err().to_string();
        assert!(err.contains("doesn't offer no-such-model"), "{err}");

        // A later switch replaces the earlier queued pick.
        assert_eq!(switch(&a, &key, Switch::Model("gemini-3.8-flash-medium"), None).unwrap(), Switched::Queued);
        let mut s = Session { harness: Harness::Antigravity, ..crate::fixtures::session(&key) };
        overlay(&mut s, 0);
        assert_eq!(s.model.as_deref(), Some("gemini-3.8-flash-medium"));

        // Queue a follow-up prompt behind turn 1: the switch must apply before turn 2 runs.
        assert_eq!(send(&a, &key, "second", None).unwrap().message, "Queued: it goes after the current turn.");
        assert_eq!(heard(&dir).len(), 1);

        // Release turn 1 and wait for turn 2 to complete.
        std::fs::write(&release, "go").unwrap();
        wait_until("both turns done", 10, || state().sessions.get(&key).is_some_and(|h| !h.running));

        let log = heard(&dir);
        assert_eq!(log.len(), 4, "{log:?}");
        assert!(log[0].contains(r#""method":"session/prompt""#) && log[0].contains("first"), "{log:?}");
        assert!(log[1].contains(r#""configId":"model""#) && log[1].contains(r#""value":"gemini-3.8-flash""#), "{log:?}");
        assert!(log[2].contains(r#""configId":"thought_level""#) && log[2].contains(r#""value":"medium""#), "{log:?}");
        assert!(log[3].contains(r#""method":"session/prompt""#) && log[3].contains("second"), "{log:?}");

        let mut s = Session { harness: Harness::Antigravity, ..crate::fixtures::session(&key) };
        overlay(&mut s, 0);
        assert_eq!(s.model.as_deref(), Some("gemini-3.8-flash-medium"));
        assert!(state().sessions.get(&key).unwrap().pending_model.is_none());

        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mid_turn_switch_through_send_queues_model_and_effort_even_while_waiting() {
        init(|_| {});
        let dir = store::test_dir("acp-queued-send");
        let claude_opts = |model: &str, effort: &str| {
            json!([
                { "id": "model", "category": "model", "currentValue": model, "options": [{ "value": "opus" }, { "value": "sonnet" }] },
                { "id": "effort", "category": "thought_level", "currentValue": effort, "options": [{ "value": "low" }, { "value": "medium" }, { "value": "high" }] }
            ])
        };
        let opus_med = serde_json::to_string(&claude_opts("opus", "medium")).unwrap();
        std::fs::write(dir.join("opus_med"), &opus_med).unwrap();
        let release = dir.join("release");
        let script = format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/prompt"'*) while [ ! -f '{}' ]; do sleep 0.05; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; *'"configId":"effort"'*'"value":"medium"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":$(cat '{}')}}}}";; esac; done"#,
            release.display(),
            dir.join("opus_med").display(),
        );
        let account = "test-adapter-queued-claude";
        let key = key_of(Harness::Claude, account, "s1");
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: account.into(),
                id: "s1".into(),
                cwd: "/w".into(),
                loaded: true,
                options: claude_opts("opus", "high"),
                ..Default::default()
            },
        );
        let _ag = stand_in(account, &script, &dir);
        let cfg: crate::config::Config = serde_json::from_value(json!({ "accounts": [{ "name": account, "harness": "claude", "home": "/h" }] })).unwrap();
        let a = &cfg.accounts[0];

        assert_eq!(send(a, &key, "work", None).unwrap().message, "Sent.");
        wait_until("turn started", 10, || !heard(&dir).is_empty());

        // Simulate waiting on a permission during the running turn.
        state().sessions.get_mut(&key).unwrap().permissions.push(Permission {
            rpc: json!(9),
            tool_call: "t1".into(),
            label: "Run ls".into(),
            input: None,
            options: Vec::new(),
            plan: false,
            answering: false,
            asked_at: 1,
            form: None,
        });
        let make_board = |status: Status| {
            let mut s = Session { title: "Fix the build".into(), account: account.into(), harness: Harness::Claude, hosted: true, live: true, status, ..crate::fixtures::session(&key) };
            overlay(&mut s, 0);
            crate::model::Board { lanes: vec![crate::fixtures::lane("p", vec![s])], ..Default::default() }
        };

        // Queue model and effort through send::switch_* while Status::Needs.
        assert_eq!(crate::send::switch_model(&make_board(Status::Needs), &cfg, &key, "sonnet").unwrap(), "“Fix the build” switches to Sonnet after its current turn.");
        assert_eq!(crate::send::switch_effort(&make_board(Status::Needs), &cfg, &key, "medium").unwrap(), "“Fix the build” switches to medium effort after its current turn.");
        let mut s = Session { harness: Harness::Claude, ..crate::fixtures::session(&key) };
        overlay(&mut s, 0);
        assert_eq!((s.model.as_deref(), s.effort.as_deref()), (Some("sonnet"), Some("medium")));

        // Picking back the active model cancels the queued model switch while keeping the effort switch.
        assert_eq!(crate::send::switch_model(&make_board(Status::Working), &cfg, &key, "opus").unwrap(), "“Fix the build” stays on Opus.");
        let mut s = Session { harness: Harness::Claude, ..crate::fixtures::session(&key) };
        overlay(&mut s, 0);
        assert_eq!((s.model.as_deref(), s.effort.as_deref()), (Some("opus"), Some("medium")));

        // Release the turn: only the effort switch runs.
        std::fs::write(&release, "go").unwrap();
        wait_until("turn finished", 10, || state().sessions.get(&key).is_some_and(|h| !h.running));

        let log = heard(&dir);
        assert_eq!(log.len(), 2, "{log:?}");
        assert!(log[1].contains(r#""configId":"effort""#) && log[1].contains(r#""value":"medium""#), "{log:?}");

        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn resume_cwd_falls_back_only_when_original_folder_is_gone() {
        let dir = store::test_dir("acp-resume-cwd");
        let own = dir.join("own");
        let lane = dir.join("lane");
        let gone = dir.join("gone");
        let file = dir.join("not-a-dir");
        std::fs::create_dir_all(&own).unwrap();
        std::fs::create_dir_all(&lane).unwrap();
        std::fs::write(&file, "x").unwrap();

        assert_eq!(resume_cwd(&own.to_string_lossy(), Some(&lane)).unwrap(), own.to_string_lossy());
        assert_eq!(resume_cwd(&gone.to_string_lossy(), Some(&lane)).unwrap(), lane.to_string_lossy());
        assert_eq!(resume_cwd(&file.to_string_lossy(), Some(&lane)).unwrap(), lane.to_string_lossy());
        assert_eq!(resume_cwd(&gone.to_string_lossy(), Some(&dir.join("also-gone"))).unwrap(), gone.to_string_lossy());
        assert_eq!(resume_cwd(&gone.to_string_lossy(), None).unwrap(), gone.to_string_lossy());

        // NotADirectory (e.g. a file where a parent dir used to be) also falls back to the lane.
        let child_of_file = file.join("child");
        assert_eq!(resume_cwd(&child_of_file.to_string_lossy(), Some(&lane)).unwrap(), lane.to_string_lossy());
        assert_eq!(
            resume_cwd_with(&own.to_string_lossy(), Some(&lane), |p| {
                if p == own { Err(std::io::Error::new(std::io::ErrorKind::NotADirectory, "not a directory")) } else { Ok(true) }
            })
            .unwrap(),
            lane.to_string_lossy(),
        );

        // Permission or I/O lookup errors surface instead of silently redirecting to the lane.
        let err = resume_cwd_with(&own.to_string_lossy(), Some(&lane), |p| {
            if p == own { Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "permission denied")) } else { Ok(true) }
        })
        .unwrap_err()
        .to_string();
        assert!(err.contains("Couldn't read") && err.contains("permission denied"), "{err}");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn send_and_switch_fall_back_to_lane_cwd_when_worktree_is_gone() {
        init(|_| {});
        let dir = store::test_dir("acp-cwd-fallback");
        let lane = dir.join("repo");
        let gone = lane.join(".claude/worktrees/kestrel-fix");
        std::fs::create_dir_all(&lane).unwrap();
        let hosted_path = dir.join("hosted.json");
        let account = "test-adapter-cwd-fallback";
        let key = key_of(Harness::Claude, account, "s1");
        remember_in(&hosted_path, Remembered::new(Harness::Claude, account.into(), "s1".into(), gone.to_string_lossy().into_owned())).unwrap();

        let opts = json!([{ "id": "mode", "category": "mode", "currentValue": "default", "options": [{ "value": "default" }, { "value": "plan" }] }]);
        let opts_plan = json!([{ "id": "mode", "category": "mode", "currentValue": "plan", "options": [{ "value": "default" }, { "value": "plan" }] }]);
        std::fs::write(dir.join("opts"), serde_json::to_string(&opts).unwrap()).unwrap();
        std::fs::write(dir.join("opts_plan"), serde_json::to_string(&opts_plan).unwrap()).unwrap();
        let script = format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":$(cat '{}')}}}}";; *'"configId":"mode"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":$(cat '{}')}}}}";; *'"method":"session/prompt"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            dir.join("opts").display(),
            dir.join("opts_plan").display(),
        );
        let ag = stand_in(account, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let cfg: crate::config::Config = serde_json::from_value(json!({ "accounts": [{ "name": account, "harness": "claude", "home": "/h" }] })).unwrap();

        // Switching mode on an unloaded session whose worktree is gone resumes in the lane folder
        // and persists the updated cwd to hosted.json.
        state().sessions.insert(
            key.clone(),
            Hosted { account: account.into(), id: "s1".into(), cwd: gone.to_string_lossy().into_owned(), remembered: true, remembered_file: Some(hosted_path.clone()), ..Default::default() },
        );
        let mut s = Session { title: "Fix the build".into(), account: account.into(), harness: Harness::Claude, hosted: true, cwd: gone.to_string_lossy().into_owned(), ..crate::fixtures::session(&key) };
        overlay(&mut s, 0);
        s.modes = vec![crate::model::SessionMode::new(ModeKind::Asks, "Default", "").with_id("default"), crate::model::SessionMode::new(ModeKind::Plan, "Plan", "").with_id("plan")];
        let board = crate::model::Board { lanes: vec![crate::fixtures::lane(&lane.to_string_lossy(), vec![s])], ..Default::default() };
        assert_eq!(crate::send::switch_mode(&board, &cfg, &key, "plan").unwrap().mode, "plan");

        let lane_s = lane.to_string_lossy().into_owned();
        let resumes = |lines: &[String]| -> Vec<Value> {
            lines.iter().filter_map(|l| serde_json::from_str::<Value>(l).ok()).filter(|v| v["method"] == "session/resume").collect()
        };
        let first = resumes(&heard(&dir));
        assert_eq!(first.len(), 1, "{first:?}");
        assert_eq!(first[0]["params"]["cwd"].as_str(), Some(lane_s.as_str()));
        assert_eq!(state().sessions[&key].cwd, lane_s);
        let saved: Vec<Remembered> = store::read_or_default(&hosted_path);
        assert_eq!(saved[0].cwd, lane_s);

        // Sending through send::send after unloading again with a missing cwd also falls back to
        // the lane folder and updates hosted.json.
        state().sessions.get_mut(&key).unwrap().loaded = false;
        state().sessions.get_mut(&key).unwrap().cwd = gone.to_string_lossy().into_owned();
        note_cwd(&key);
        assert_eq!(crate::send::send(&board, &cfg, &key, "What is left?", crate::send::Sender::You, false).unwrap().message, "Sent.");
        wait_until("turn finished", 10, || state().sessions.get(&key).is_some_and(|h| !h.running));
        let all = resumes(&heard(&dir));
        assert_eq!(all.len(), 2, "{all:?}");
        assert_eq!(all[1]["params"]["cwd"].as_str(), Some(lane_s.as_str()));
        assert_eq!(state().sessions[&key].cwd, lane_s);
        let saved: Vec<Remembered> = store::read_or_default(&hosted_path);
        assert_eq!(saved[0].cwd, lane_s);

        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_rewrites_missing_cwd_error_when_no_fallback_folder_exists() {
        init(|_| {});
        let dir = store::test_dir("acp-cwd-gone-error");
        let gone = dir.join("gone");
        let account = "test-adapter-cwd-gone";
        let key = key_of(Harness::Claude, account, "s1");
        let script = r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{\"code\":-32602,\"message\":\"Invalid params: 'cwd' does not exist on the machine running the agent: /gone\"}}";; esac; done"#;
        let ag = stand_in(account, script, &dir);
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "claude", "home": "/h" })).unwrap();
        state().sessions.insert(key.clone(), Hosted { account: account.into(), id: "s1".into(), cwd: gone.to_string_lossy().into_owned(), ..Default::default() });

        let err = send(&a, &key, "Check status", None).unwrap_err().to_string();
        assert!(err.contains("is gone, so it has nowhere to run."), "{err}");
        assert!(!err.contains("Invalid params"), "{err}");

        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn stand_in_managed_claude(account: &str, script: &str, dir: &Path, home_dir: &Path, packages: Option<String>, init_info: &Value) -> Arc<Agent> {
        let mut cmd = Command::new(crate::procs::posix_tool("sh"));
        cmd.args(["-c", script, "sh"]).arg(dir.join("heard"));
        let managed = packages.is_some();
        let ag = connect_as(account, Some((Harness::Claude, home_dir.to_path_buf())), packages, cmd, std::fs::File::create(dir.join("log")).unwrap()).unwrap();
        *ag.caps.lock().unwrap() = init_caps(init_info, managed);
        state().agents.insert(account.into(), ag.clone());
        ag
    }

    fn claude_0812_init() -> Value {
        json!({ "agentInfo": { "name": FOLDED_PROMPT_AGENT_NAME, "version": FOLDED_PROMPT_AGENT_VERSION } })
    }

    fn write_claude_reg(home_dir: &Path, pid: u32, session_id: &str, status: &str, updated_at: i64) {
        let sessions_dir = home_dir.join("sessions");
        std::fs::create_dir_all(&sessions_dir).unwrap();
        std::fs::write(
            sessions_dir.join(format!("{pid}.json")),
            format!(r#"{{"pid":{pid},"sessionId":"{session_id}","cwd":"/w","status":"{status}","entrypoint":"sdk-ts","statusUpdatedAt":{updated_at}}}"#),
        )
        .unwrap();
    }

    /// A hosted Claude session on managed `claude-agent-acp` 0.81.2 whose adapter absorbed a
    /// `session/prompt` into an autonomous turn and never answered it closes once the
    /// adapter-owned Claude process reports explicit `"idle"` past the grace window (after
    /// `prompt_sent_at`), clearing `hosted.json`'s open turn, preserving the harness's turn-end
    /// timestamp, leaving background shells as Waiting, and running any queued follow-up prompt.
    /// Custom `acp` commands and upgraded adapters are unaffected.
    #[test]
    fn orphaned_prompt_closes_once_harness_is_idle_and_flushes_queue() {
        init(|_| {});
        let dir = store::test_dir("acp-reconcile-cancel");
        let home_dir = dir.join("claude-home");
        let hosted_path = dir.join("hosted.json");
        let account = "test-adapter-reconcile-cancel";
        let key = key_of(Harness::Claude, account, "s1");
        remember_in(&hosted_path, Remembered::new(Harness::Claude, account.into(), "s1".into(), "/w".into())).unwrap();
        // Fake adapter: leaves prompt #1 unanswered until `session/cancel` arrives (like
        // claude-agent-acp 0.81.2's cancel() resolving a stuck queued turn), then answers prompt #2.
        let script = r#"
stuck_id=""
first=1
while IFS= read -r line; do
  printf '%s\n' "$line" >> "$1"
  id=$(printf '%s' "$line" | sed -n 's/^{"id":\([0-9]*\),.*/\1/p')
  case "$line" in
    *'"method":"session/prompt"'*)
      if [ "$first" = "1" ]; then
        first=0
        stuck_id="$id"
      else
        printf '{"jsonrpc":"2.0","id":%s,"result":{"stopReason":"end_turn"}}\n' "$id"
      fi
      ;;
    *'"method":"session/cancel"'*)
      if [ -n "$stuck_id" ]; then
        printf '{"jsonrpc":"2.0","id":%s,"result":{"stopReason":"cancelled"}}\n' "$stuck_id"
        stuck_id=""
      fi
      ;;
  esac
done
"#;
        let ag = stand_in_managed_claude(account, script, &dir, &home_dir, Some(package_stamp()), &claude_0812_init());
        let pid = ag.client.pid();
        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "claude", "home": home_dir })).unwrap();
        state().sessions.insert(
            key.clone(),
            Hosted { account: account.into(), id: "s1".into(), cwd: "/w".into(), loaded: true, held: true, remembered: true, remembered_file: Some(hosted_path.clone()), ..Default::default() },
        );
        assert_eq!(send(&a, &key, "PR checks failed", None).unwrap().message, "Sent.");
        wait_until("prompt written", 10, || state().sessions.get(&key).is_some_and(|h| h.running && h.prompt_id.is_some() && h.prompt_sent_at.is_some()));
        let sent_at = state().sessions[&key].prompt_sent_at.unwrap();
        let ended_at = sent_at + 10_000;
        let now = ended_at + HARNESS_IDLE_GRACE_MS + 1_000;
        let claude_sess = |status: Status, turn_open: bool, since: i64| Session {
            harness: Harness::Claude,
            account: account.into(),
            id: "s1".into(),
            live: true,
            status,
            turn_open,
            status_since: Some(since),
            last_activity: since,
            ..crate::fixtures::session(&key)
        };

        // Delayed prompt write: an earlier autonomous turn went idle after `begin` (`h.since`) but
        // before `prompt_sent_at` — must NOT cancel the newly written prompt.
        state().sessions.get_mut(&key).unwrap().since = sent_at - 20_000;
        write_claude_reg(&home_dir, pid, "s1", "idle", sent_at - 1_000);
        let mut pre_write = claude_sess(Status::Unread, false, sent_at - 1_000);
        overlay_with(&mut pre_write, 0, now, HARNESS_IDLE_GRACE_MS);
        assert!(state().sessions[&key].running && state().sessions[&key].reconciling.is_none());

        // Busy, within grace window, active subagents, or non-0.81.2 package must NOT close the turn.
        write_claude_reg(&home_dir, pid, "s1", "idle", ended_at);
        for (mut s, check_now) in [
            (claude_sess(Status::Working, true, ended_at), now),
            (claude_sess(Status::Unread, false, ended_at), ended_at + HARNESS_IDLE_GRACE_MS - 1),
            (Session { agents: vec!["subagent".into()], ..claude_sess(Status::Working, false, ended_at) }, now),
        ] {
            overlay_with(&mut s, 0, check_now, HARNESS_IDLE_GRACE_MS);
            assert!(state().sessions[&key].running && state().sessions[&key].reconciling.is_none());
        }

        // Verify scoping helper for managed 0.81.2 vs mismatched/spoofed `agentInfo`.
        assert!(ag.needs_folded_prompt_recovery());
        assert_eq!(init_caps(&json!({ "agentInfo": { "name": FOLDED_PROMPT_AGENT_NAME, "version": "0.114.0" }, "agentCapabilities": { FOLDED_PROMPT_CAP: true } }), true).get(FOLDED_PROMPT_CAP), None);
        assert_eq!(init_caps(&json!({ "agentInfo": { "name": FOLDED_PROMPT_AGENT_NAME, "version": FOLDED_PROMPT_AGENT_VERSION }, "agentCapabilities": { FOLDED_PROMPT_CAP: true } }), false).get(FOLDED_PROMPT_CAP), None);

        // Recent ACP streaming update resets the grace window and must hold off reconciliation.
        state().sessions.get_mut(&key).unwrap().last_update_at = now - 1_000;
        let mut recent_update = claude_sess(Status::Unread, false, ended_at);
        overlay_with(&mut recent_update, 0, now, HARNESS_IDLE_GRACE_MS);
        assert!(state().sessions[&key].running && state().sessions[&key].reconciling.is_none());

        // Past both grace windows with adapter-owned Claude idle: settles cleanly via `session/cancel`.
        state().sessions.get_mut(&key).unwrap().last_update_at = sent_at;
        let mut idle = claude_sess(Status::Unread, false, ended_at);
        overlay_with(&mut idle, 0, now, HARNESS_IDLE_GRACE_MS);
        wait_until("orphaned prompt settled", 10, || state().sessions.get(&key).is_some_and(|h| !h.running));
        {
            let st = state();
            let h = &st.sessions[&key];
            assert_eq!((h.since, h.error.as_deref(), h.cut_off), (ended_at, None, None));
        }
        wait_until("hosted.json open turn cleared", 10, || {
            store::read_or_default::<Vec<Remembered>>(&hosted_path).first().is_some_and(|r| r.turn.is_none())
        });

        // Next overlay shows the harness's ended state at `ended_at` (not `now`), and a background
        // Bash shell shows Waiting on the shell rather than stuck working.
        let mut after = claude_sess(Status::Unread, false, ended_at);
        overlay_with(&mut after, 0, now, HARNESS_IDLE_GRACE_MS);
        assert_eq!((after.status, after.status_since), (Status::Unread, Some(ended_at)));
        let mut seen = claude_sess(Status::Working, false, ended_at);
        overlay_with(&mut seen, ended_at, now, HARNESS_IDLE_GRACE_MS);
        assert_eq!((seen.status, seen.status_since), (Status::Idle, Some(ended_at)));
        let mut bg_shell = Session { background: Some("gh run watch".into()), ..claude_sess(Status::Working, true, ended_at) };
        overlay_with(&mut bg_shell, 0, now, HARNESS_IDLE_GRACE_MS);
        assert_eq!((bg_shell.status, bg_shell.background.as_deref()), (Status::Working, Some("gh run watch")));

        // Follow-up prompt on the same adapter runs and completes normally after reconciliation.
        assert_eq!(send(&a, &key, "Next prompt", None).unwrap().message, "Sent.");
        wait_until("follow-up finished", 10, || state().sessions.get(&key).is_some_and(|h| !h.running));
        assert_eq!(state().sessions[&key].error, None);

        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// When `cancel()` in `claude-agent-acp` 0.81.2 awaits cleanup before walking `turnQueue` and
    /// resolving every queued turn as `"cancelled"`, Codealong must hold queued follow-up prompts
    /// until the adapter confirms settlement of the orphaned prompt — never sending the follow-up
    /// early where the delayed cancel walk would silently discard it, and never sending a second
    /// `session/cancel` if an activity update arrives while cancel cleanup runs past the grace window.
    #[test]
    fn delayed_cancel_keeps_queued_followup_until_adapter_settles() {
        init(|_| {});
        let dir = store::test_dir("acp-reconcile-delayed-cancel");
        let home_dir = dir.join("claude-home");
        let hosted_path = dir.join("hosted.json");
        let account = "test-adapter-reconcile-delayed-cancel";
        let key = key_of(Harness::Claude, account, "s1");
        remember_in(&hosted_path, Remembered::new(Harness::Claude, account.into(), "s1".into(), "/w".into())).unwrap();
        // Fake adapter: buffers prompt #1, signals `cancel_seen` on `session/cancel`, emits a
        // `tool_call_update` during cancel cleanup, waits for `release_cancel`, drains any queued
        // prompts as "cancelled" (recording each prompt's stopReason in `results`), then answers
        // later prompts normally with "end_turn".
        let qfile = dir.join("queue");
        let cancel_seen = dir.join("cancel-seen");
        let release_cancel = dir.join("release-cancel");
        let results_path = dir.join("results");
        struct TouchOnDrop(PathBuf);
        impl Drop for TouchOnDrop { fn drop(&mut self) { let _ = std::fs::write(&self.0, b"unwind"); } }
        let _release_on_unwind = TouchOnDrop(release_cancel.clone());
        let script = format!(
            r#"
q="{qfile}"
cancel_seen="{cancel_seen}"
release_cancel="{release_cancel}"
results="{results}"
: > "$q"
first=1
while IFS= read -r line; do
  printf '%s\n' "$line" >> "$1"
  id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
  case "$line" in
    *'"method":"session/prompt"'*)
      if [ "$first" = "1" ]; then
        first=0
        printf '%s\n' "$id" >> "$q"
      elif [ -s "$q" ]; then
        printf '%s\n' "$id" >> "$q"
      else
        printf '%s:end_turn\n' "$id" >> "$results"
        printf '{{"jsonrpc":"2.0","id":%s,"result":{{"stopReason":"end_turn"}}}}\n' "$id"
      fi
      ;;
    *'"method":"session/cancel"'*)
      : > "$cancel_seen"
      printf '{{"jsonrpc":"2.0","method":"session/update","params":{{"sessionId":"s1","update":{{"sessionUpdate":"tool_call_update","status":"completed"}}}}}}\n'
      (
        while [ ! -f "$release_cancel" ]; do sleep 0.02; done
        while IFS= read -r qid; do
          if [ -n "$qid" ]; then
            printf '%s:cancelled\n' "$qid" >> "$results"
            printf '{{"jsonrpc":"2.0","id":%s,"result":{{"stopReason":"cancelled"}}}}\n' "$qid"
          fi
        done < "$q"
        : > "$q"
      ) &
      ;;
  esac
done
"#,
            qfile = qfile.display(),
            cancel_seen = cancel_seen.display(),
            release_cancel = release_cancel.display(),
            results = results_path.display()
        );
        let ag = stand_in_managed_claude(account, &script, &dir, &home_dir, Some(package_stamp()), &claude_0812_init());
        let pid = ag.client.pid();
        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "claude", "home": home_dir })).unwrap();
        state().sessions.insert(
            key.clone(),
            Hosted { account: account.into(), id: "s1".into(), cwd: "/w".into(), loaded: true, held: true, remembered: true, remembered_file: Some(hosted_path.clone()), ..Default::default() },
        );
        assert_eq!(send(&a, &key, "First prompt", None).unwrap().message, "Sent.");
        wait_until("prompt written", 10, || state().sessions.get(&key).is_some_and(|h| h.running && h.prompt_id.is_some() && h.prompt_sent_at.is_some()));
        assert_eq!(send(&a, &key, "Queued follow-up", None).unwrap().message, "Queued: it goes after the current turn.");
        let sent_at = state().sessions[&key].prompt_sent_at.unwrap();
        let ended_at = sent_at + 10_000;
        let now = ended_at + HARNESS_IDLE_GRACE_MS + 1_000;
        write_claude_reg(&home_dir, pid, "s1", "idle", ended_at);

        let idle_sess = || Session {
            harness: Harness::Claude,
            account: account.into(),
            id: "s1".into(),
            live: true,
            status: Status::Unread,
            turn_open: false,
            status_since: Some(ended_at),
            last_activity: ended_at,
            ..crate::fixtures::session(&key)
        };
        let mut idle = idle_sess();
        overlay_with(&mut idle, 0, now, HARNESS_IDLE_GRACE_MS);
        wait_until("adapter received session/cancel", 10, || cancel_seen.exists());
        wait_until("reconcile marked sent", 10, || state().sessions.get(&key).is_some_and(|h| h.cancelling == 0 && h.reconciling.is_some_and(|r| r.sent)));
        // Even after the `tool_call_update` during cancel cleanup and another scan well past the
        // grace window, `reconciling.sent` stays latched and no duplicate `session/cancel` is sent.
        let mut later = idle_sess();
        overlay_with(&mut later, 0, now + 60_000, HARNESS_IDLE_GRACE_MS);
        assert!(state().sessions[&key].reconciling.is_some_and(|r| r.sent));
        assert_eq!(state().sessions[&key].queue.len(), 1, "queued follow-up must wait until adapter settles cancel");

        // Release cancel settlement -> prompt #1 settles as `cancelled`, then prompt #2 runs and
        // completes with `end_turn` (not discarded by the delayed cancel walk).
        std::fs::write(&release_cancel, b"go").unwrap();
        wait_until("orphaned prompt and queued follow-up settled", 10, || state().sessions.get(&key).is_some_and(|h| !h.running && h.queue.is_empty()));
        assert_eq!(state().sessions[&key].error, None);
        wait_until("hosted.json open turn cleared", 10, || {
            store::read_or_default::<Vec<Remembered>>(&hosted_path).first().is_some_and(|r| r.turn.is_none())
        });
        let seen = heard(&dir);
        let prompts: Vec<_> = seen.iter().filter(|l| l.contains(r#""method":"session/prompt""#)).collect();
        let cancels: Vec<_> = seen.iter().filter(|l| l.contains(r#""method":"session/cancel""#)).collect();
        assert_eq!(prompts.len(), 2, "follow-up prompt must be sent after adapter settles turn #1: {prompts:?}");
        assert_eq!(cancels.len(), 1, "must not send a duplicate session/cancel during slow cleanup: {cancels:?}");
        let results: Vec<String> = std::fs::read_to_string(&results_path).unwrap_or_default().lines().map(String::from).collect();
        assert_eq!(results.len(), 2, "expected cancelled + end_turn results: {results:?}");
        assert!(results[0].ends_with(":cancelled"), "prompt #1 must be cancelled: {results:?}");
        assert!(results[1].ends_with(":end_turn"), "prompt #2 must complete with end_turn: {results:?}");

        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Custom `acp` commands (`packages: None`) and managed launches whose `initialize` `agentInfo`
    /// reports another adapter name or version (e.g. `0.114.0` even if `package_stamp()` says 0.81.2)
    /// must not trigger the 0.81.2 folded-prompt recovery workaround.
    #[test]
    fn custom_and_upgraded_adapters_skip_folded_prompt_recovery() {
        init(|_| {});
        for (label, packages, init_info) in [
            ("custom", None, claude_0812_init()),
            ("upgraded-version", Some(package_stamp()), json!({ "agentInfo": { "name": FOLDED_PROMPT_AGENT_NAME, "version": "0.114.0" } })),
            ("other-agent", Some(package_stamp()), json!({ "agentInfo": { "name": "other-acp", "version": FOLDED_PROMPT_AGENT_VERSION } })),
        ] {
            let dir = store::test_dir(&format!("acp-reconcile-skip-{label}"));
            let home_dir = dir.join("claude-home");
            let account = format!("test-adapter-reconcile-skip-{label}");
            let key = key_of(Harness::Claude, &account, "s1");
            let script = r#"
while IFS= read -r line; do
  printf '%s\n' "$line" >> "$1"
  case "$line" in
    *'"method":"test/exit"'*) exit 0 ;;
  esac
done
"#;
            let ag = stand_in_managed_claude(&account, script, &dir, &home_dir, packages, &init_info);
            let pid = ag.client.pid();
            let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "claude", "home": home_dir })).unwrap();
            state().sessions.insert(key.clone(), Hosted { account: account.clone(), id: "s1".into(), cwd: "/w".into(), loaded: true, held: true, ..Default::default() });
            assert_eq!(send(&a, &key, "Prompt", None).unwrap().message, "Sent.");
            wait_until("prompt written", 10, || state().sessions.get(&key).is_some_and(|h| h.running && h.prompt_id.is_some() && h.prompt_sent_at.is_some()));
            let sent_at = state().sessions[&key].prompt_sent_at.unwrap();
            let ended_at = sent_at + 10_000;
            write_claude_reg(&home_dir, pid, "s1", "idle", ended_at);
            let mut idle = Session {
                harness: Harness::Claude,
                account: account.clone(),
                id: "s1".into(),
                live: true,
                status: Status::Unread,
                turn_open: false,
                status_since: Some(ended_at),
                last_activity: ended_at,
                ..crate::fixtures::session(&key)
            };
            overlay_with(&mut idle, 0, ended_at + HARNESS_IDLE_GRACE_MS + 1_000, HARNESS_IDLE_GRACE_MS);
            assert!(state().sessions[&key].running && state().sessions[&key].reconciling.is_none(), "{label} adapter must not reconcile");
            // Tear down the fake adapter cleanly so `run_turn_loop` exits and no shell leaks.
            let _ = ag.client.notify("test/exit", json!({}));
            wait_until("turn stopped on teardown", 10, || state().sessions.get(&key).is_some_and(|h| !h.running));
            state().sessions.remove(&key);
            state().agents.remove(&account);
            drop(ag);
            wait_until("adapter exited", 10, || !crate::procs::pid_alive(pid));
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// Inferred-idle reconciliation must never send `session/cancel` for a turn that has really
    /// started, during a delayed post-turn model switch, or across the writer-lock boundary once
    /// the original prompt has settled.
    #[test]
    fn inferred_idle_never_cancels_a_newly_started_turn() {
        init(|_| {});
        let dir = store::test_dir("acp-reconcile-no-false-cancel");
        let home_dir = dir.join("claude-home");
        let hosted_path = dir.join("hosted.json");
        let gate = dir.join("finish-first");
        let switch_gate = dir.join("finish-switch");
        let cancel_gate = dir.join("finish-third");
        struct TouchOnDrop(PathBuf);
        impl Drop for TouchOnDrop { fn drop(&mut self) { let _ = std::fs::write(&self.0, b"unwind"); } }
        let _touch_gates = (TouchOnDrop(gate.clone()), TouchOnDrop(switch_gate.clone()), TouchOnDrop(cancel_gate.clone()));
        let account = "test-adapter-reconcile-no-false-cancel";
        let key = key_of(Harness::Claude, account, "s1");
        remember_in(&hosted_path, Remembered::new(Harness::Claude, account.into(), "s1".into(), "/w".into())).unwrap();
        // Fake adapter: emits an autonomous `agent_thought_chunk`, answers prompt #1 once `gate`
        // exists, holds `session/set_config_option` behind `switch_gate`, answers prompt #2
        // immediately, and holds prompt #3 behind `cancel_gate` so a real user Stop can stay pending.
        let script = format!(
            r#"
gate="{gate}"
switch_gate="{switch_gate}"
cancel_gate="{cancel_gate}"
prompt_n=0
while IFS= read -r line; do
  printf '%s\n' "$line" >> "$1"
  id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
  case "$line" in
    *'"method":"session/prompt"'*)
      prompt_n=$((prompt_n + 1))
      if [ "$prompt_n" = "1" ]; then
        pid1="$id"
        (
          while [ ! -f "$gate" ]; do sleep 0.02; done
          printf '{{"jsonrpc":"2.0","id":%s,"result":{{"stopReason":"end_turn"}}}}\n' "$pid1"
        ) &
      elif [ "$prompt_n" = "2" ]; then
        printf '{{"jsonrpc":"2.0","id":%s,"result":{{"stopReason":"end_turn"}}}}\n' "$id"
      else
        pid3="$id"
        (
          while [ ! -f "$cancel_gate" ]; do sleep 0.02; done
          printf '{{"jsonrpc":"2.0","id":%s,"result":{{"stopReason":"cancelled"}}}}\n' "$pid3"
        ) &
      fi
      ;;
    *'"method":"session/set_config_option"'*)
      (
        while [ ! -f "$switch_gate" ]; do sleep 0.02; done
        printf '{{"jsonrpc":"2.0","id":%s,"result":{{"configOptions":[]}}}}\n' "$id"
      ) &
      ;;
    *'"method":"test/autonomous_update"'*)
      printf '{{"jsonrpc":"2.0","method":"session/update","params":{{"sessionId":"s1","update":{{"sessionUpdate":"agent_thought_chunk","content":{{"type":"text","text":"waking"}}}}}}}}\n'
      ;;
  esac
done
"#,
            gate = gate.display(),
            switch_gate = switch_gate.display(),
            cancel_gate = cancel_gate.display()
        );
        let ag = stand_in_managed_claude(account, &script, &dir, &home_dir, Some(package_stamp()), &claude_0812_init());
        let pid = ag.client.pid();
        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "claude", "home": home_dir })).unwrap();
        let options = json!([{ "id": "model", "category": "model", "currentValue": "sonnet", "options": [{ "value": "sonnet" }, { "value": "opus" }] }]);
        state().sessions.insert(
            key.clone(),
            Hosted { account: account.into(), id: "s1".into(), cwd: "/w".into(), loaded: true, held: true, options, remembered: true, remembered_file: Some(hosted_path.clone()), ..Default::default() },
        );
        assert_eq!(send(&a, &key, "First prompt", None).unwrap().message, "Sent.");
        wait_until("first prompt in flight", 10, || state().sessions.get(&key).is_some_and(|h| h.running && h.prompt_id.is_some() && h.prompt_sent_at.is_some()));
        // Backdate `since`/`prompt_sent_at` into the past so `ended_at` is also in the past,
        // letting real `now_ms()` updates advance `last_update_at` cleanly past `ended_at`.
        let (sent_at, first_req_id) = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            let back = now_ms() - 60_000;
            h.since = back;
            h.prompt_sent_at = Some(back);
            h.last_update_at = back;
            (back, h.prompt_id.unwrap())
        };
        let ended_at = sent_at + 1_000;
        write_claude_reg(&home_dir, pid, "s1", "idle", ended_at);
        let idle_sess = || Session {
            harness: Harness::Claude,
            account: account.into(),
            id: "s1".into(),
            live: true,
            status: Status::Unread,
            turn_open: false,
            status_since: Some(ended_at),
            last_activity: ended_at,
            ..crate::fixtures::session(&key)
        };

        // 1. Within the 15s grace window, a newly started autonomous turn emits an ACP update.
        let stale_update = ended_at;
        state().sessions.get_mut(&key).unwrap().last_update_at = stale_update;
        ag.client.notify("test/autonomous_update", json!({})).unwrap();
        wait_until("autonomous update advanced last_update_at", 10, || state().sessions.get(&key).is_some_and(|h| h.last_update_at > stale_update));
        let check_now = state().sessions[&key].last_update_at + HARNESS_IDLE_GRACE_MS - 1;
        let mut s = idle_sess();
        overlay_with(&mut s, 0, check_now, HARNESS_IDLE_GRACE_MS);
        assert!(state().sessions[&key].running && state().sessions[&key].reconciling.is_none());

        // 2. If an active-work update arrives right after `reconciling` was armed (before the
        // settle thread writes `session/cancel`), `on_update` clears `reconciling` and `notify_if`
        // aborts without writing `session/cancel`.
        {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            h.reconciling = Some(ReconcileState { prompt_id: first_req_id, ended_at, sent: false });
            h.cancelling += 1;
        }
        ag.client.notify("test/autonomous_update", json!({})).unwrap();
        wait_until("activity update cleared reconciling", 10, || state().sessions.get(&key).is_some_and(|h| h.reconciling.is_none()));
        settle_ended_turn(Arc::clone(&ag), key.clone(), "s1".into(), first_req_id, ended_at);
        wait_until("aborted settle decremented cancelling", 10, || state().sessions.get(&key).is_some_and(|h| h.cancelling == 0));

        // 3. Queue both a model switch and a follow-up prompt in the grace window, then let prompt #1
        // finish on its own so the post-turn model switch blocks behind `switch_gate`. While the
        // post-turn switch waits with Claude idle past 15s, `prompt_id` is already cleared and
        // `is_pending(first_req_id)` is false -> `overlay_with` and a late `settle_ended_turn`
        // for `first_req_id` must NOT send `session/cancel`.
        assert_eq!(switch(&a, &key, Switch::Model("opus"), None).unwrap(), Switched::Queued);
        assert_eq!(send(&a, &key, "Follow-up in grace window", None).unwrap().message, "Queued: it goes after the current turn.");
        std::fs::write(&gate, b"go").unwrap();
        wait_until("post-turn model switch in flight", 10, || {
            heard(&dir).iter().any(|l| l.contains(r#""method":"session/set_config_option""#))
        });
        assert_eq!(state().sessions[&key].prompt_id, None, "prompt_id must clear before post-turn switches");
        assert!(!ag.client.is_pending(first_req_id));
        let mut s_switch = idle_sess();
        overlay_with(&mut s_switch, 0, ended_at + HARNESS_IDLE_GRACE_MS + 60_000, HARNESS_IDLE_GRACE_MS);
        assert!(state().sessions[&key].reconciling.is_none());
        // Simulate a stale settle thread racing past prompt #1's completion: `notify_if` revalidates
        // `is_pending(first_req_id)` under the writer lock and refuses to write `session/cancel`.
        {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            h.reconciling = Some(ReconcileState { prompt_id: first_req_id, ended_at, sent: false });
            h.cancelling += 1;
        }
        settle_ended_turn(Arc::clone(&ag), key.clone(), "s1".into(), first_req_id, ended_at);
        wait_until("stale settle aborted cleanly", 10, || state().sessions.get(&key).is_some_and(|h| h.cancelling == 0 && h.reconciling.is_none()));

        // Let the post-turn model switch finish -> queued follow-up runs and completes cleanly.
        std::fs::write(&switch_gate, b"go").unwrap();
        wait_until("both turns finished cleanly", 10, || state().sessions.get(&key).is_some_and(|h| !h.running && h.queue.is_empty()));
        assert_eq!(state().sessions[&key].error, None);
        let seen = heard(&dir);
        let prompts: Vec<_> = seen.iter().filter(|l| l.contains(r#""method":"session/prompt""#)).collect();
        let cancels: Vec<_> = seen.iter().filter(|l| l.contains(r#""method":"session/cancel""#)).collect();
        assert_eq!(prompts.len(), 2, "both prompts must have run: {prompts:?}");
        assert!(cancels.is_empty(), "inferred-idle must not send session/cancel for an active, switching, or newly started turn: {cancels:?}");

        // 4. A real pending prompt stopped by the user (`cancel()`) whose adapter holds the reply
        // past the idle grace window must NOT trigger a second `session/cancel` from recovery.
        assert_eq!(send(&a, &key, "Third prompt to stop", None).unwrap().message, "Sent.");
        wait_until("third prompt in flight", 10, || state().sessions.get(&key).is_some_and(|h| h.running && h.prompt_id.is_some() && h.prompt_sent_at.is_some()));
        let third_req_id = state().sessions[&key].prompt_id.unwrap();
        assert!(ag.client.is_pending(third_req_id));
        cancel(&key).unwrap();
        wait_until("user stop cancel delivered", 10, || {
            heard(&dir).iter().filter(|l| l.contains(r#""method":"session/cancel""#)).count() == 1
        });
        assert!(ag.client.is_pending(third_req_id), "third prompt must still be pending on rpc::Link");
        {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            h.prompt_sent_at = Some(sent_at);
            h.last_update_at = sent_at;
        }
        let mut s_cancelled = idle_sess();
        overlay_with(&mut s_cancelled, 0, ended_at + HARNESS_IDLE_GRACE_MS + 60_000, HARNESS_IDLE_GRACE_MS);
        assert!(state().sessions[&key].reconciling.is_none() && state().sessions[&key].cancelling == 0);
        // Also verify `settle_ended_turn`'s writer-locked predicate rejects a cancelled real prompt.
        {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            h.reconciling = Some(ReconcileState { prompt_id: third_req_id, ended_at, sent: false });
            h.cancelling += 1;
        }
        settle_ended_turn(Arc::clone(&ag), key.clone(), "s1".into(), third_req_id, ended_at);
        wait_until("cancelled-turn settle aborted cleanly", 10, || state().sessions.get(&key).is_some_and(|h| h.cancelling == 0 && h.reconciling.is_none()));
        std::fs::write(&cancel_gate, b"go").unwrap();
        wait_until("stopped third prompt settled", 10, || state().sessions.get(&key).is_some_and(|h| !h.running));
        let final_cancels: Vec<_> = heard(&dir).into_iter().filter(|l| l.contains(r#""method":"session/cancel""#)).collect();
        assert_eq!(final_cancels.len(), 1, "recovery must not send a second session/cancel after user Stop: {final_cancels:?}");

        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Mid-turn sends return queued ids, surface on `overlay`, persist to `hosted.json`, support
    /// selective `unqueue`, and on Stop move remaining user prompts into `returned_queued`.
    #[test]
    fn queued_prompts_expose_unqueue_persist_and_return_on_stop() {
        init(|_| {});
        let dir = store::test_dir("acp-queue-lifecycle");
        let hosted_path = dir.join("hosted.json");
        let gate = dir.join("gate");
        let script = format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/prompt"'*'"first"'*) while [ ! -f '{}' ]; do sleep 0.05; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; *'"method":"session/prompt"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            gate.display()
        );
        let account = "test-adapter-queue-lifecycle";
        let key = key_of(Harness::Antigravity, account, "s1");
        remember_in(&hosted_path, Remembered::new(Harness::Antigravity, account.into(), "s1".into(), "/w".into())).unwrap();
        state().sessions.insert(
            key.clone(),
            Hosted { account: account.into(), id: "s1".into(), cwd: "/w".into(), loaded: true, remembered: true, remembered_file: Some(hosted_path.clone()), ..Default::default() },
        );
        stand_in(account, &script, &dir);
        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "antigravity", "home": "/h" })).unwrap();

        let s1 = send(&a, &key, "first", None).unwrap();
        assert_eq!((s1.message.as_str(), s1.queued), ("Sent.", None));
        let q1 = send(&a, &key, "drop me", None).unwrap();
        let q2 = send(&a, &key, "keep me", None).unwrap();
        let q1_id = q1.queued.clone().expect("queued send returns id");
        let q2_id = q2.queued.clone().expect("second queued send returns id");

        // Overlay and hosted.json both list both queued prompts in order.
        let mut sess = Session::new(Harness::Antigravity, account, "s1");
        overlay(&mut sess, now_ms());
        assert_eq!(sess.queued.iter().map(|m| (m.id.as_str(), m.text.as_str())).collect::<Vec<_>>(), vec![(q1_id.as_str(), "drop me"), (q2_id.as_str(), "keep me")]);
        assert!(sess.queued_at.is_some());
        let saved: Vec<Remembered> = store::read_or_default(&hosted_path);
        assert_eq!(saved[0].queue.len(), 2);

        // Removing q1 takes only q1 out, updates hosted.json, and rejects a second removal.
        let removed = unqueue(&key, &q1_id).unwrap();
        assert!(removed.message.contains("won't be sent"), "{}", removed.message);
        assert!(unqueue(&key, &q1_id).is_err());
        let saved: Vec<Remembered> = store::read_or_default(&hosted_path);
        assert_eq!(saved[0].queue.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["keep me"]);

        // Letting the first turn finish runs q2 and clears hosted.json's queue.
        std::fs::write(&gate, "go").unwrap();
        wait_until("queued prompt to finish", 10, || !state().sessions[&key].running);
        let prompts: Vec<String> = heard(&dir).iter().filter_map(|l| serde_json::from_str::<Value>(l).unwrap().pointer("/params/prompt/0/text").and_then(Value::as_str).map(String::from)).collect();
        assert_eq!(prompts, ["first", "keep me"]);
        let saved: Vec<Remembered> = store::read_or_default(&hosted_path);
        assert!(saved[0].queue.is_empty());

        // Stopping a turn returns queued user prompts via overlay and hosted.json, cleared on next send.
        let _ = std::fs::remove_file(&gate);
        send(&a, &key, "first", None).unwrap();
        let q3 = send(&a, &key, "save for box", None).unwrap();
        let q3_id = q3.queued.expect("queued id");
        cancel(&key).unwrap();
        let mut after_stop = Session::new(Harness::Antigravity, account, "s1");
        overlay(&mut after_stop, now_ms());
        assert!(after_stop.queued.is_empty());
        assert_eq!(after_stop.returned_queued.iter().map(|m| (m.id.as_str(), m.text.as_str())).collect::<Vec<_>>(), vec![(q3_id.as_str(), "save for box")]);
        let saved: Vec<Remembered> = store::read_or_default(&hosted_path);
        assert!(saved[0].queue.is_empty());
        assert_eq!(saved[0].returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["save for box"]);

        std::fs::write(&gate, "go").unwrap();
        wait_until("cancelled turn to settle", 10, || !state().sessions[&key].running);
        // A background send (e.g. reconnect Carry on) before any composer opens must not erase returned prompts.
        send(&a, &key, "fresh turn", None).unwrap();
        wait_until("fresh turn to finish", 10, || !state().sessions[&key].running);
        let saved: Vec<Remembered> = store::read_or_default(&hosted_path);
        assert_eq!(saved[0].returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["save for box"]);

        // Once a window saves the draft and acknowledges the returned id, both memory and hosted.json clear it.
        ack_returned(&key, &[q3_id]).unwrap();
        assert!(state().sessions[&key].returned.is_empty());
        let saved: Vec<Remembered> = store::read_or_default(&hosted_path);
        assert!(saved[0].returned.is_empty());

        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A queued prompt claimed for the next turn stays in `starting_prompt` (and `hosted.json`)
    /// until `session/prompt` is actually written: a Stop during `ready_model` cancels the waiting
    /// claim without writing the prompt and recovers it into `returned`.
    #[test]
    fn stop_during_ready_model_recovers_claimed_queued_prompt() {
        init(|_| {});
        let dir = store::test_dir("acp-stop-ready-model");
        let hosted_path = dir.join("hosted.json");
        let gate_first = dir.join("gate-first");
        let gate_model = dir.join("gate-model");
        let script = format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/prompt"'*'"first"'*) while [ ! -f '{}' ]; do sleep 0.05; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; *'"method":"session/set_config_option"'*) while [ ! -f '{}' ]; do sleep 0.05; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":[{{\"id\":\"model\",\"category\":\"model\",\"currentValue\":\"gemini-4-neon\",\"options\":[{{\"value\":\"gemini-4-neon\"}}]}}]}}}}";; *'"method":"session/prompt"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            gate_first.display(),
            gate_model.display()
        );
        let account = "test-adapter-stop-ready-model";
        let key = key_of(Harness::Antigravity, account, "s1");
        remember_in(&hosted_path, Remembered::new(Harness::Antigravity, account.into(), "s1".into(), "/w".into())).unwrap();
        state().sessions.insert(
            key.clone(),
            Hosted { account: account.into(), id: "s1".into(), cwd: "/w".into(), loaded: true, remembered: true, remembered_file: Some(hosted_path.clone()), ..Default::default() },
        );
        stand_in(account, &script, &dir);
        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "antigravity", "home": "/h" })).unwrap();

        send(&a, &key, "first", None).unwrap();
        wait_until("first prompt sent", 10, || heard(&dir).iter().any(|l| l.contains(r#""first""#)));
        let q = send(&a, &key, "recover me during model setup", None).unwrap();
        let q_id = q.queued.expect("queued id");
        // Mark the session modelless with mode-only options before the first turn finishes so the queued turn blocks in `ready_model`.
        {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            h.options = json!([{ "id": "mode", "category": "mode", "currentValue": "default", "options": [{ "value": "default" }] }]);
            h.no_model = Some(NoModel { asked: Some("gemini-4-neon".into()) });
        }
        std::fs::write(&gate_first, "go").unwrap();
        wait_until("ready_model set_config_option sent", 10, || heard(&dir).iter().any(|l| l.contains(r#""method":"session/set_config_option""#)));
        // While blocked in `ready_model`, hosted.json still holds the claimed prompt so a crash won't lose it.
        let disk: Vec<Remembered> = store::read_or_default(&hosted_path);
        assert_eq!(disk[0].queue.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![q_id.as_str()]);

        // Stop during `ready_model` cancels the waiting claim and moves the claimed prompt into `returned`.
        cancel(&key).unwrap();
        std::fs::write(&gate_model, "go").unwrap();
        wait_until("turn worker exited", 10, || Arc::strong_count(&state().agents[account]) == 1);
        let prompts: Vec<String> = heard(&dir).iter().filter_map(|l| serde_json::from_str::<Value>(l).unwrap().pointer("/params/prompt/0/text").and_then(Value::as_str).map(String::from)).collect();
        assert_eq!(prompts, ["first"], "stopped queued prompt must never be written to the adapter");
        assert_eq!(state().sessions[&key].returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["recover me during model setup"]);
        let disk: Vec<Remembered> = store::read_or_default(&hosted_path);
        assert!(disk[0].queue.is_empty());
        assert_eq!(disk[0].returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["recover me during model setup"]);

        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `refusal`, `max_tokens`, and genuine adapter `cancelled` arrive as successful JSON-RPC
    /// responses (`Ok`), yet stopped or failed the turn: queued follow-up prompts must not start
    /// against unfinished work and must return to the reply box.
    #[test]
    fn refusal_and_max_tokens_stop_reasons_return_queued_prompts_instead_of_running_them() {
        init(|_| {});
        for reason in ["refusal", "max_tokens", "cancelled"] {
            let dir = store::test_dir(&format!("acp-stop-reason-{reason}"));
            let gate = dir.join("gate");
            let script = format!(
                r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"text":"First"'*) while [ ! -f '{}' ]; do sleep 0.05; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"{reason}\"}}}}";; *'"method":"session/prompt"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
                gate.display()
            );
            let account = format!("test-adapter-reason-{reason}");
            let key = key_of(Harness::Antigravity, &account, "s1");
            state().sessions.insert(key.clone(), Hosted { account: account.clone(), id: "s1".into(), cwd: "/w".into(), loaded: true, ..Default::default() });
            stand_in(&account, &script, &dir);
            let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "antigravity", "home": "/h" })).unwrap();

            send(&a, &key, "First", None).unwrap();
            send(&a, &key, "Queued after error", None).unwrap();
            std::fs::write(&gate, "go").unwrap();
            wait_until("turn to end with stop reason", 10, || !state().sessions[&key].running);

            let h = state().sessions[&key].clone();
            assert!(h.queue.is_empty(), "{reason}: queue must not remain pending");
            assert_eq!(h.returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["Queued after error"], "{reason}: must return queued prompt");
            if reason == "cancelled" {
                assert_eq!(h.error, None, "genuine cancelled turn must not fabricate an error banner");
            } else {
                assert!(h.error.as_deref().is_some_and(|e| e.contains("put back in the reply box")), "{reason}: {:?}", h.error);
            }
            let prompts: Vec<String> = heard(&dir).iter().filter_map(|l| serde_json::from_str::<Value>(l).unwrap().pointer("/params/prompt/0/text").and_then(Value::as_str).map(String::from)).collect();
            assert_eq!(prompts, ["First"], "{reason}: queued prompt must not have been sent");

            state().sessions.remove(&key);
            state().agents.remove(&account);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// When `cancel_begin` or `let_go` races between `Claim::send()` and `write_within` returning,
    /// `starting_prompt` must resolve strictly from the pipe write result: write failure recovers
    /// it into `returned` (and `hosted.json`) in chronological order, while write success clears
    /// `in_flight` on disk without duplicating it into `returned`.
    #[test]
    fn starting_prompt_resolves_from_write_result_across_cancel_and_let_go() {
        init(|_| {});
        for (mode, write_ok) in [("cancel", false), ("cancel", true), ("let_go", false), ("let_go", true)] {
            let dir = store::test_dir(&format!("acp-starting-race-{mode}-{write_ok}"));
            let hosted_path = dir.join("hosted.json");
            let account = format!("test-starting-race-{mode}-{write_ok}");
            let key = key_of(Harness::Antigravity, &account, "s1");
            remember_in(&hosted_path, Remembered::new(Harness::Antigravity, account.clone(), "s1".into(), "/w".into())).unwrap();
            stand_in(&account, r#"while IFS= read -r line; do :; done"#, &dir);

            let turn = Claim::default();
            // Equal millisecond timestamps exercise FIFO preservation without relying on `at`.
            let starting = HeldPrompt { id: "acp-q-1".into(), at: 100, text: "First queued".into(), author: Some(QueueAuthor::User) };
            let later = HeldPrompt { id: "acp-q-2".into(), at: 100, text: "Second queued".into(), author: Some(QueueAuthor::User) };
            state().sessions.insert(
                key.clone(),
                Hosted {
                    account: account.clone(),
                    id: "s1".into(),
                    cwd: "/w".into(),
                    loaded: true,
                    held: true,
                    running: true,
                    turn: Some(turn.clone()),
                    starting_prompt: Some(queue::StartingPrompt { msg: starting.clone(), claim: Some(turn.clone()), in_flight: false, deferred_returned: Vec::new() }),
                    queue: if write_ok { Vec::new() } else { vec![later.clone()] },
                    remembered: true,
                    remembered_file: Some(hosted_path.clone()),
                    ..Default::default()
                },
            );

            // Atomically commit both the queue transition and `TurnMark::Active` right before `Claim::send()`.
            queue::mark_starting_in_flight(&key, &turn, Some(1000)).unwrap();
            assert!(turn.send());
            let disk: Vec<Remembered> = store::read_or_default(&hosted_path);
            assert_eq!(disk[0].turn, Some(1000), "turn start must atomically commit TurnMark::Active");
            assert_eq!(disk[0].in_flight, None, "disk persists uncertain prompt once in returned");
            assert_eq!(disk[0].returned, vec![starting.to_wire()]);

            // Now `cancel_begin` or `let_go` races before `write_within` returns.
            if mode == "cancel" {
                let (_, queue_changed) = {
                    let mut st = state();
                    cancel_begin(&mut st, &key, false).unwrap()
                };
                if queue_changed { note_queue(&key); }
            } else {
                let changed = {
                    let mut st = state();
                    let_go(&mut st, &account)
                };
                for k in changed { note_queue(&k); }
            }

            if !write_ok {
                // While `starting` is still unresolved, `later` must stay deferred so a window
                // cannot observe or acknowledge it ahead of `starting`.
                let mut mid = Session::new(Harness::Antigravity, &account, "s1");
                overlay(&mut mid, now_ms());
                assert!(mid.returned_queued.is_empty(), "{mode}: later prompt must not surface before unresolved write finishes");
                ack_returned(&key, &[later.id.clone()]).unwrap();
                let disk_mid: Vec<Remembered> = store::read_or_default(&hosted_path);
                assert_eq!(disk_mid[0].returned, vec![starting.to_wire(), later.to_wire()], "{mode}: disk keeps FIFO order during unresolved write");
            }

            // Now the pipe write resolves.
            if write_ok {
                queue::resolve_starting_sent(&key, &turn, 42, 1500);
                let h = state().sessions[&key].clone();
                assert!(h.starting_prompt.is_none());
                assert!(h.returned.is_empty(), "{mode}/ok: sent prompt must not duplicate into returned");
                let disk: Vec<Remembered> = store::read_or_default(&hosted_path);
                assert_eq!(disk[0].in_flight, None, "{mode}/ok: disk in_flight must clear even when last item");
                assert!(disk[0].queue.is_empty());
                assert!(disk[0].returned.is_empty(), "{mode}/ok: rollback copy in disk returned must clear on send");
            } else {
                queue::resolve_starting_failed(&key, &turn);
                let h = state().sessions[&key].clone();
                assert!(h.starting_prompt.is_none());
                assert_eq!(h.returned, vec![starting.to_wire(), later.to_wire()], "{mode}/err: failed write must recover starting_prompt before later queued items");
                let disk: Vec<Remembered> = store::read_or_default(&hosted_path);
                assert_eq!(disk[0].in_flight, None);
                assert_eq!(disk[0].returned, vec![starting.to_wire(), later.to_wire()]);
            }

            state().sessions.remove(&key);
            state().agents.remove(&account);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// When `hosted.json` cannot be written (e.g. corrupt JSON):
    /// 1. User-initiated enqueue and unqueue fail without mutating `Hosted::queue`; once `hosted.json`
    ///    is healthy again, turn completion still drains the kept queued prompt.
    /// 2. If `hosted.json` remains unwritable when turn completion tries to dispatch a queued prompt,
    ///    `mark_starting_in_flight` aborts before writing `session/prompt` to the adapter so the
    ///    prompt cannot execute now and also re-run from disk after a restart.
    #[test]
    fn unwritable_hosted_json_rolls_back_enqueue_and_unqueue() {
        init(|_| {});
        for restore_before_dispatch in [true, false] {
            let dir = store::test_dir(&format!("acp-unwritable-queue-{restore_before_dispatch}"));
            let hosted_path = dir.join("hosted.json");
            let gate = dir.join("gate");
            let script = format!(
                r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"text":"first"'*) while [ ! -f '{}' ]; do sleep 0.05; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; *'"method":"session/prompt"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; *'"method":"session/close"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{}}}}";; esac; done"#,
                gate.display()
            );
            let account = format!("test-adapter-unwritable-queue-{restore_before_dispatch}");
            let key = key_of(Harness::Antigravity, &account, "s1");
            remember_in(&hosted_path, Remembered::new(Harness::Antigravity, account.clone(), "s1".into(), "/w".into())).unwrap();
            state().sessions.insert(
                key.clone(),
                Hosted { account: account.clone(), id: "s1".into(), cwd: "/w".into(), loaded: true, held: true, remembered: true, remembered_file: Some(hosted_path.clone()), ..Default::default() },
            );
            stand_in(&account, &script, &dir);
            *state().agents[&account].caps.lock().unwrap() = json!({ "sessionCapabilities": { "close": {} } });
            let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "antigravity", "home": "/h" })).unwrap();

            send(&a, &key, "first", None).unwrap();
            wait_until("first prompt sent", 10, || heard(&dir).iter().any(|l| l.contains(r#""first""#)));
            let q1 = send(&a, &key, "already queued", None).unwrap();
            let q1_id = q1.queued.expect("queued id");
            let good_bytes = std::fs::read(&hosted_path).unwrap();

            // Corrupt hosted.json so subsequent user queue writes fail.
            std::fs::write(&hosted_path, "{corrupt json").unwrap();
            assert!(send(&a, &key, "new prompt", None).is_err());
            assert_eq!(state().sessions[&key].queue.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![q1_id.as_str()]);
            assert!(unqueue(&key, &q1_id).is_err());
            assert_eq!(state().sessions[&key].queue.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![q1_id.as_str()]);

            if restore_before_dispatch {
                std::fs::write(&hosted_path, &good_bytes).unwrap();
            } else {
                // Schedule a deferred archive close while running: the failed pre-dispatch commit
                // must still consume `close_after_turn` and send `session/close`.
                state().sessions.get_mut(&key).unwrap().close_after_turn = true;
            }
            std::fs::write(&gate, "go").unwrap();
            wait_until("turn finishes", 10, || !state().sessions[&key].running);
            let prompts: Vec<String> = heard(&dir).iter().filter_map(|l| serde_json::from_str::<Value>(l).unwrap().pointer("/params/prompt/0/text").and_then(Value::as_str).map(String::from)).collect();
            if restore_before_dispatch {
                assert_eq!(prompts, ["first", "already queued"]);
                assert!(state().sessions[&key].queue.is_empty());
            } else {
                wait_until("deferred close finishes", 10, || !state().sessions[&key].held && !state().sessions[&key].deleting);
                assert_eq!(prompts, ["first"], "must not dispatch queued prompt while hosted.json is unwritable");
                assert_eq!(state().sessions[&key].returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["already queued"]);
                assert!(state().sessions[&key].error.as_deref().is_some_and(|e| e.contains("Couldn't save queue state")));
                assert!(!state().sessions[&key].close_after_turn);
                assert!(heard(&dir).iter().any(|l| l.contains(r#""method":"session/close""#)));
            }

            state().sessions.remove(&key);
            state().agents.remove(&account);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// `cancel_begin` on a sent turn leaves `running` and `since` unchanged while bumping
    /// `queue_gen`, so a concurrent enqueue snapshot cannot resurrect drained items; and an idle
    /// send checks `HANDING_OVER` under `state()` before calling `begin`.
    #[test]
    fn stop_bumps_queue_gen_and_idle_send_rejects_handover_under_state_lock() {
        let dir = store::test_dir("acp-stop-gen-idle-handover");
        let account = "test-stop-gen-idle-handover";
        let key = key_of(Harness::Antigravity, account, "s1");
        stand_in(account, r#"while IFS= read -r line; do :; done"#, &dir);
        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "antigravity", "home": "/h" })).unwrap();

        // 1. Idle send under `state()` rejects when `handing_over` is true without mutating `Hosted`.
        {
            let mut st = State::default();
            st.sessions.insert(key.clone(), Hosted { account: account.into(), id: "s1".into(), cwd: "/w".into(), loaded: true, ..Default::default() });
            let err = send_begin_under_lock(&mut st, &a, &key, true).unwrap_err().to_string();
            assert!(err.contains("updating its server"), "{err}");
            assert!(!st.sessions[&key].running);
            assert!(st.sessions[&key].turn.is_none());
        }

        // 2. Sent-turn Stop drains `h.queue` and bumps `queue_gen` even though `running` and `since`
        //    stay identical, preventing a pre-Stop `prepare_enqueue` snapshot from committing.
        let mut h = Hosted { account: account.into(), id: "s1".into(), cwd: "/w".into(), loaded: true, held: true, running: true, since: 1000, turn: Some(Claim::already_sent()), ..Default::default() };
        let q = queue::enqueue(&mut h, "queued before stop".into(), Some(QueueAuthor::User));
        state().sessions.insert(key.clone(), h);
        let (turn_id, gen_before, _, _, _) = {
            let st = state();
            queue::prepare_enqueue(&st, &key, "arriving during stop".into(), Some(QueueAuthor::User), false).unwrap()
        };
        {
            let mut st = state();
            cancel_begin(&mut st, &key, false).unwrap();
        }
        {
            let st = state();
            let h = &st.sessions[&key];
            assert!(h.running && h.since == turn_id, "sent-turn cancel keeps running/since until adapter answers");
            assert_ne!(h.queue_gen, gen_before, "Stop drain must advance queue_gen so stale enqueue cannot resurrect drained items");
            assert!(h.queue.is_empty());
            assert_eq!(h.returned, vec![q]);
        }

        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Authoritative ACP turn state (a pending permission or a first-prompt failure before the
    /// harness writes a turn) keeps a zero-transcript session visible so `overlay` can surface it,
    /// while an untouched empty hosted entry stays hidden.
    #[test]
    fn hosted_turn_state_keeps_permission_or_error_visible_without_transcript() {
        let account = "test-acp-zero-turn-visibility";
        let key = key_of(Harness::Claude, account, "s-early");
        let acct = AccountCfg { name: account.into(), harness: "claude".into(), home: "/h".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None };
        let reg = crate::claude::RegistryEntry { pid: 1, session_id: "s-early".into(), cwd: "/w".into(), started_at: Some(1_000), status: "idle".into(), status_updated_at: Some(2_000), ..Default::default() };

        // Untouched hosted entry with no turn state yet stays hidden.
        state().sessions.insert(key.clone(), Hosted { account: account.into(), id: "s-early".into(), cwd: "/w".into(), loaded: true, ..Default::default() });
        assert!(!has_turn(&key));
        assert!(crate::claude::session::claude_session(&acct, Some(&reg), None, 0, 3_000, &crate::claude::session::Quiet { hosted_turn: has_turn(&key), ..Default::default() }).is_none());

        // A pending permission before the harness writes a turn surfaces as Needs.
        let perm = Permission { rpc: json!("p1"), tool_call: "t1".into(), label: "Run · `ls`".into(), input: None, options: Vec::new(), plan: false, answering: false, asked_at: 2_500, form: None };
        state().sessions.get_mut(&key).unwrap().permissions.push(perm);
        assert!(has_turn(&key));
        let mut s = crate::claude::session::claude_session(&acct, Some(&reg), None, 0, 3_000, &crate::claude::session::Quiet { hosted_turn: has_turn(&key), ..Default::default() }).unwrap();
        overlay(&mut s, 0);
        assert_eq!((s.status, s.excerpt.as_deref()), (Status::Needs, Some("Run · `ls`")));

        // A first-prompt failure before any transcript line surfaces as Error.
        {
            let mut s = state();
            let h = s.sessions.get_mut(&key).unwrap();
            h.permissions.clear();
            h.error = Some("Quota exceeded".into());
        }
        assert!(has_turn(&key));
        let mut failed = crate::claude::session::claude_session(&acct, Some(&reg), None, 0, 3_000, &crate::claude::session::Quiet { hosted_turn: has_turn(&key), ..Default::default() }).unwrap();
        overlay(&mut failed, 0);
        assert_eq!((failed.status, failed.excerpt.as_deref()), (Status::Error, Some("Quota exceeded")));

        state().sessions.remove(&key);
    }
}
