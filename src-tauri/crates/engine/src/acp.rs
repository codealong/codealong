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
//! (reconnect.rs, autoreview.rs for a review). One whose own process ends while its agent goes on is
//! picked up again too (`lost.rs`).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

pub(crate) mod adapter;
pub(crate) mod denied;
mod forms;
mod handover;
mod install;
mod lost;
mod modelless;
mod modes;
mod offered;
mod options;
mod permissions;
mod queue;
mod release;
pub(crate) mod slot;
mod remember;
mod start_mode;
mod steer;
mod turn;
pub use forms::{accepts_saying, answer_saying, answer_saying_instance_checked, SayingOutcome};
#[cfg(test)]
pub use forms::answer_saying_instance;
pub use handover::{any_running, hand_over, hand_over_pauses, release_lifelines, spawn_idle_retirer, take_over, take_over_pauses, take_over_recovered_queues, Handed, HandedPause, HandedRecoveredQueue};
pub(crate) use handover::OverlayWakes;
use handover::{retire_all_stale, retire_if_stale, AgentLease};
pub(crate) use install::package_program;
#[cfg(test)]
pub(crate) use install::TEST_INSTALLED;
pub use install::{adapter_command, install_adapters, refresh_adapters};
use install::{install_adapters_if_due, install_dir, installed_package_stamp, package_stamp, packages_current, runs_a_harness_cli_in_tests, runs_a_package, try_background_upgrade, INSTALLING};
use modelless::{no_model, ready_model, NoModel};
#[cfg(test)]
use modelless::lists_no_model;
pub use options::{mode_state, switch, switch_mode, Switched};
use handover::let_go;
pub use offered::resume_modes;
use options::{apply_queued_switch, current_option, offered_option, tune, with_current};
#[cfg(test)]
use options::can_set_model;
pub use permissions::{answer, answer_form, form_instance, pending, set_accept_all};
use permissions::{on_form, on_permission, on_withdrawn, reply_to_instance, Permission};
#[cfg(test)]
use permissions::{offered, pending_of, pick, Offered, PLAN};
pub use queue::{ack_returned, drop_stale_reviews, glance as glance_batched, mark_bot_voice, parse_batch_items as batched, queued_review_refs, unqueue, unread, BotVoiceMark, QueueAuthor};
#[cfg(test)]
pub(crate) use queue::format_batch;
use queue::HeldPrompt;
pub use release::{can_close, can_hibernate, can_release, can_release_later, cancel_close_when_idle, close, close_when_idle, delete_held, is_live, release, send_live_if};
pub(crate) use release::{adapter_pid, live_adapters, KeepWorktree};
#[cfg(test)]
pub(crate) use release::{with_held_running_for_test, with_unloaded_hosted_for_test};
#[cfg(test)]
use remember::{load_remembered_in, note_turn_in, remembered_path};
use remember::{hosted_file_of, load_remembered, lock_turn_sync, note_accept_all, note_cwd, note_queue, note_queue_locked, note_turn, remember, remember_for, remember_in, sync_turn, Remembered, TurnMark, WHAT};
use start_mode::start_mode;
#[cfg(test)]
use turn::run_turn;
use turn::{abandon, abandon_with, begin, finish_turn_fields, resume_turn, run_turn_as, run_turn_loop, TurnStart};
pub use steer::{answered_aside, begun_a_turn, can_steer, note_answered_aside, steer, steer_aside_if, steer_held_queues, steer_into, steer_queued, steer_waited, taking_turn, waited_turns, Waited, LONG_WAIT_MS};
pub(crate) use steer::package_at_least;

use anyhow::{anyhow, bail, Context, Result};
use serde_json::{json, Value};

#[cfg(test)]
use crate::config;
use crate::config::AccountCfg;
#[cfg(test)]
use crate::harness::{Answer, Switch};
use crate::model::{Harness, QueuedMessage, Session};
#[cfg(test)]
use crate::model::{ModeKind, SessionMode, Status};
use crate::rpc::{self, Failure};
#[cfg(test)]
use crate::store;
use crate::util::{now_ms, truncate};

/// Where an agent's capabilities note that it takes `_session/steering` (`agent`, steer.rs).
const STEERS: &str = "_steering";
/// Where an agent's capabilities note that `_session/steering` honors
/// `_meta.steering.idleBehavior = "promptRequired"` (preventing untracked detached turns if the
/// active turn ends before steering arrives: `claude-agent-acp` >= 0.81.2, `codex-acp` >= 2.14.1).
const STEERS_PROMPT_REQUIRED: &str = "_steering_prompt_required";

/// How long a request other than a prompt may take: starting a session loads the agent's
/// tools and MCP servers, which can take a while.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(90);

/// A turn that was cut off (`Hosted::cut_off`) is still the session's last while its record has no
/// prompt from more than this after it began: the turn's own is written once the session is
/// picked up in the process, which can take a while, and a later one means it went on elsewhere.
const CUT_OFF_PROMPT_MS: i64 = 5 * 60_000;

/// What changed, for whoever shows it.
pub enum Change {
    /// A turn, permission or process changed: the board needs composing again.
    Board,
    /// The reply being written, for a panel showing the session.
    Stream(Stream),
    UserSent { key: String, text: String, at: i64 },
}

/// The reply being written; it goes to other devices watching the session too, so it's in
/// codealong-peer.
pub use codealong_peer::api::Stream;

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
    /// Exclusive lifecycle / teardown operation (`Starting`, `Closing`, `Deleting`, `Releasing`).
    teardown: release::TearDown,
    /// Close the session in its ACP adapter once the running turn ends (`close_when_idle`).
    close_after_turn: bool,
    /// Codealong answers this session's tool-call permission requests (`allow_once`) on your
    /// behalf, leaving plans, questions and links for you (`permissions::set_accept_all`).
    accept_all: bool,
    /// In-flight `session/resume` / `session/load` pickup (`Loading` guard; defers `close_when_idle`).
    loading: usize,
    /// Provisional new `adopt` entry not yet picked up by its adapter (`load` promotes it).
    adopting: bool,
    /// In-flight `cancel()` writing permission cancellations and `session/cancel` (`handover.rs`).
    cancelling: usize,
    /// Monotonic counter bumped by every `cancel_begin` so delayed steering fallbacks never
    /// restart a session that was stopped even after its original turn had already finished.
    cancel_gen: u64,
    running: bool,
    /// Whether an out-of-turn / autonomous harness turn is active (observed from non-replay
    /// updates, an answered out-of-turn permission/form, a steered new turn, or harness status in
    /// `overlay_at`), keeping a stale adapter from retiring until the autonomous turn ends.
    autonomous_busy: bool,
    /// Passively waiting on background commands/subagents after a turn ended (`left_running`).
    background_waiting: bool,
    /// Timestamp (`now_ms()`) of the latest ACP activity that marked `autonomous_busy`, so an
    /// older board snapshot scanned before that event cannot clear it prematurely.
    autonomous_at: i64,
    /// The running turn's claim on the prompt it's sending: none between turns.
    turn: Option<Claim>,
    /// Who started the currently running prompt turn (`start_as`, `adopt_as`, `send_as`), cleared
    /// when the turn ends or is steered/superseded. Deliberately not carried across server
    /// hand-over so `cancel_if_authored_turn` fails safe after a relaunch.
    turn_author: Option<QueueAuthor>,
    /// The JSON-RPC id of the in-flight `session/prompt` request once written (`run_turn`), for
    /// server hand-over (`acp/handover.rs`).
    prompt_id: Option<u64>,
    /// When the running turn started, or the last one ended.
    since: i64,
    /// Supersession state while a prompt-based steer (`acp/steer.rs`) is unresolved.
    superseded: Option<steer::SupersededWait>,
    /// Post-handoff recovery record for an active prompt-steered turn, carried across server
    /// handover (`acp/handover.rs`) while the replacement `session/prompt` RPC is still open.
    steer_recovery: Option<(Claim, Arc<Mutex<steer::HandoffRecovery>>)>,
    /// Monotonic `hosted.json` turn-note id (`note_turn`), strictly increasing across `begin`,
    /// queued prompt starts, and `cancel_begin` even within the same millisecond.
    note_seq: i64,
    /// The permission requests waiting for an answer, in the order asked: each waits for its own,
    /// and an agent asks several at once for calls it makes together (claude-agent-acp asks for
    /// each of the parallel reads Claude Code makes). The first is the one shown. Forms to fill
    /// in wait here too (`Permission::form`).
    permissions: Vec<Permission>,
    permission_owners: HashMap<i64, Option<Claim>>,
    /// Prompts sent while a turn ran, sent in order once it ends (`acp/queue.rs`).
    queue: Vec<HeldPrompt>,
    /// Monotonic counter bumped on every `queue` mutation/drain so `enqueue_running` never commits
    /// a stale snapshot over a concurrent Stop or exit drain.
    queue_gen: u64,
    /// Prompts explicitly claimed via Send now after a settling turn returned `promptRequired`,
    /// drained first and alone before `queue` (`acp/queue.rs`, `acp/steer.rs`).
    priority_next: Vec<HeldPrompt>,
    /// Queued prompt currently being steered into a running turn (`acp/steer.rs`), kept in
    /// recoverable hosted state until delivery is accounted for.
    steering: Option<steer::SteerClaim>,
    /// Queued prompt claimed for the next turn while `ready_model` / `start_request_if` runs,
    /// kept recoverable (and on disk in `hosted.json`) until `session/prompt` is written.
    starting_prompt: Option<queue::StartingPrompt>,
    /// Unsent user prompts returned to the reply box when a turn stopped or failed (`acp/queue.rs`).
    returned: Vec<QueuedMessage>,
    /// Model and effort switches requested while a turn ran, applied once it ends, plus per-instance
    /// config owner (`config_owner`, `applied_seq`) and in-flight idle targets (`options.rs`).
    pending_model: Option<options::OrderedSwitch>,
    pending_effort: Option<options::OrderedSwitch>,
    config_owner: options::ConfigOwnerGuard,
    applied_seq: options::SlotSeq,
    idle_switch_target: (Option<(u64, String)>, Option<(u64, String)>),
    /// Idle switches claimed by `Begin::Start` (before prompt), last succeeded per-slot switch
    /// targets retained across multi-batch handovers, queued after-prompt switches, whether a
    /// switch RPC is active, and this session's explicit worker phase.
    inherited_switch: (Option<options::OrderedSwitch>, Option<options::OrderedSwitch>),
    succeeded_switch: (Option<String>, Option<String>),
    after_prompt_switch: Option<options::AfterPromptSwitch>,
    inherited_applying: bool,
    phase: Phase,
    /// Queued-switch failure note for the active turn, carried across server handover.
    turn_switch_err: Option<String>,
    /// Idle recovery dispatch intent surviving successful `hosted.json` writes until claimed/emptied.
    dispatch_idle: bool,
    /// Replaying history into the process (`session/load`): its updates aren't news.
    replaying: bool,
    text: String,
    tool: Option<String>,
    calls: permissions::Calls,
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
    /// Cut-off timestamp last claimed by `carry_on`, and the interrupted turn start it claimed,
    /// so a duplicate Carry on is rejected without blocking a newer cut sharing `last_activity`.
    claimed_cut: Option<i64>,
    claimed_cut_turn: Option<i64>,
    /// Exact board `s.cut_off` (`s.last_activity`) published by `overlay_at` for `cut_off`, so
    /// retries match the current interrupted turn without a fuzzy multi-minute tolerance.
    cut_off_shown: Option<i64>,
    /// Original cut-off turn timestamp (`h.cut_off` before `begin`) while a `carry_on` recovery
    /// turn is pre-dispatch (`load`/`ready_model` before `session/prompt` is sent).
    recovering_cut: Option<i64>,
    /// Pause marker reserved by pre-dispatch Stop when `hosted.json` couldn't be written, kept so
    /// retrying Stop after repair flushes it.
    unflushed_pause: Option<(i64, i64)>,
    /// Set when an early/pre-switch failed-turn persistence to `hosted.json` failed so
    /// `finish_turn_fields` retries persisting the drained queue even when `h.queue` is already empty.
    unflushed_queue: bool,
    /// Set when an acknowledged `carry_on` aborts pre-dispatch (e.g. `commit_turn_start` failure
    /// or adapter exit in `ready_model`), so `reconnect::Continuer` re-schedules a retry.
    carry_on_aborted: bool,
    #[cfg(test)]
    switch_loop_idle_checks: u64,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::acp) enum Phase {
    #[default]
    Idle,
    PromptTurn,
    PostTurnSwitch,
    SwitchWorker,
}
impl Hosted {
    pub(in crate::acp) fn phase(&self) -> Phase {
        if !self.running { Phase::Idle } else if self.phase == Phase::Idle { Phase::PromptTurn } else { self.phase }
    }
    pub(in crate::acp) fn in_prompt_turn(&self) -> bool { self.phase() == Phase::PromptTurn && self.turn.as_ref().is_some_and(Claim::is_active_prompt) }
    pub(in crate::acp) fn sync_prompt_blocked(&self) { if let Some(t) = &self.turn { t.set_blocked(self.autonomous_busy || !self.permissions.is_empty()); } }
    pub(in crate::acp) fn reset_config_owner(&mut self) { self.config_owner = Default::default(); self.applied_seq = Default::default(); self.idle_switch_target = (None, None); }
    #[cfg(test)]
    pub(in crate::acp) fn is_switch_worker(&self) -> bool { self.phase() == Phase::SwitchWorker }
    pub(in crate::acp) fn set_phase(&mut self, phase: Phase) {
        self.phase = phase;
        self.running = phase != Phase::Idle;
    }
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
    /// Held prompt declined atomically at send because an out-of-turn blocker was active.
    const PARKED: u8 = 4;
    /// Orthogonal bits: `HEARD` (the agent has said or done something in the turn), `BLOCKED`
    /// (out-of-turn blocker active while `WAITING`), `SETTLED`, `SETTLED_OK`.
    const HEARD: u8 = 0x10;
    const BLOCKED: u8 = 0x20;
    const SETTLED_OK: u8 = 0x40;
    const SETTLED: u8 = 0x80;
    const FLAGS: u8 = Self::SETTLED | Self::SETTLED_OK | Self::BLOCKED | Self::HEARD;

    /// A claim whose prompt was already sent before a server hand-over.
    fn already_sent() -> Self {
        Self(Arc::new(AtomicU8::new(Self::SENT)))
    }

    /// A claim that was already sent and intentionally cancelled before a server hand-over.
    fn already_cancelled() -> Self {
        Self(Arc::new(AtomicU8::new(Self::CANCELLED)))
    }

    fn cas(&self, f: impl Fn(u8) -> Option<u8>) -> Option<u8> {
        let mut v = self.0.load(Ordering::SeqCst);
        while let Some(n) = f(v) {
            match self.0.compare_exchange_weak(v, n, Ordering::SeqCst, Ordering::SeqCst) { Ok(_) => return Some(n), Err(x) => v = x }
        }
        None
    }
    /// Synchronizes out-of-turn blocker state into `WAITING` claims so `try_send(true)` linearizes atomically.
    fn set_blocked(&self, blocked: bool) {
        self.cas(|v| ((v & !Self::FLAGS) == Self::WAITING).then(|| if blocked { v | Self::BLOCKED } else { v & !Self::BLOCKED }).filter(|&n| n != v));
    }
    /// Takes the claim to write the prompt: false when stopped first or (for `held`) atomically `PARKED`.
    fn try_send(&self, held: bool) -> bool {
        self.cas(|v| ((v & !Self::FLAGS) == Self::WAITING).then(|| if held && (v & Self::BLOCKED) != 0 { Self::PARKED } else { Self::SENT })) == Some(Self::SENT)
    }
    #[cfg(test)]
    fn send(&self) -> bool { self.try_send(false) }
    /// Takes back a prompt its agent refused without running it, to be written again
    /// (`lost::send_again`): false once stopped.
    fn reopen(&self) -> bool { self.cas(|v| ((v & !Self::FLAGS) == Self::SENT).then_some(Self::WAITING)).is_some() }
    fn mark_heard(&self) { self.cas(|v| ((v & !Self::FLAGS) == Self::SENT).then_some(v | Self::HEARD)); }
    fn is_heard(&self) -> bool { (self.0.load(Ordering::SeqCst) & Self::HEARD) != 0 }
    /// Stops the turn before its prompt is written (whether `WAITING` or `PARKED`): false once sent/stopped.
    fn stop(&self) -> bool {
        self.cas(|v| matches!(v & !Self::FLAGS, Self::WAITING | Self::PARKED).then_some(Self::STOPPED)).is_some()
    }
    /// Atomically claims a `PARKED` unwritten prompt for repark so Stop, Detach, and Repark never race.
    fn take_parked(&self) -> bool {
        self.cas(|v| ((v & !Self::FLAGS) == Self::PARKED).then_some(Self::STOPPED)).is_some()
    }

    fn mark_cancelled(&self) { self.cas(|v| (v & !Self::FLAGS == Self::SENT).then_some(Self::CANCELLED | (v & Self::FLAGS))); }
    fn mark_settled(&self) { self.cas(|v| matches!(v & !Self::FLAGS, Self::SENT | Self::CANCELLED).then_some(v | Self::SETTLED)); }
    fn mark_settled_val(&self, v: Option<&Value>) {
        let sr = v.and_then(|v| v.get("stopReason")).and_then(Value::as_str);
        if sr == Some("cancelled") { self.mark_cancelled(); }
        let ok = if v.is_some() && !matches!(sr, Some("refusal" | "max_tokens" | "cancelled")) { Self::SETTLED_OK } else { 0 };
        self.cas(|cur| matches!(cur & !Self::FLAGS, Self::SENT | Self::CANCELLED).then_some(cur | Self::SETTLED | ok));
    }
    pub(super) fn mark_settled_from_answer(&self, ans: &rpc::Answer) { if !matches!(ans, Err(rpc::Failure::Closed(_))) { self.mark_settled_val(ans.as_ref().ok()); } }
    pub(super) fn mark_settled_from_result(&self, r: &Result<Value>, cut: bool) { if !cut { self.mark_settled_val(r.as_ref().ok()); } }
    fn is_sent(&self) -> bool { (self.0.load(Ordering::SeqCst) & !Self::FLAGS) == Self::SENT }
    fn is_active_prompt(&self) -> bool { matches!(self.0.load(Ordering::SeqCst) & !Self::FLAGS, Self::SENT | Self::CANCELLED) && !self.is_settled() }
    fn is_parked(&self) -> bool { (self.0.load(Ordering::SeqCst) & !Self::FLAGS) == Self::PARKED }
    fn is_settled(&self) -> bool { (self.0.load(Ordering::SeqCst) & Self::SETTLED) != 0 }
    fn is_settled_ok(&self) -> bool { (self.0.load(Ordering::SeqCst) & Self::SETTLED_OK) != 0 }
    fn is_cancelled(&self) -> bool { (self.0.load(Ordering::SeqCst) & !Self::FLAGS) == Self::CANCELLED }

    fn stopped(&self) -> bool {
        (self.0.load(Ordering::SeqCst) & !Self::FLAGS) == Self::STOPPED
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
    /// so a server hand-over can retire an outdated npm adapter once its account goes idle.
    packages: Option<String>,
    /// What Codealong told it it takes in `initialize` (`client_capabilities`), preserved across
    /// server hand-overs so a deferred restart survives further hand-overs too.
    told: Option<Value>,
    /// The process, which is killed when this goes.
    client: rpc::Client,
    /// Its `agentCapabilities`.
    caps: Mutex<Value>,
    /// Active multi-RPC / unregistered-session leases (`AgentLease`) held by callers such as
    /// `start`, `fork`, `options`, and `steer` (`acp/handover.rs`).
    leases: AtomicUsize,
}

#[derive(Default)]
struct State {
    agents: HashMap<String, Arc<Agent>>,
    /// By session key.
    sessions: HashMap<String, Hosted>,
    /// The mode each was last switched to, by session key (`modes.rs`).
    modes: HashMap<String, modes::Picked>,
    /// What each account's agent offers, for the sessions it doesn't hold (`offered.rs`).
    offered: offered::ByAccount,
    remembered: bool,
    /// Test-only per-account override simulating target managed packages not yet installed on disk.
    #[cfg(test)]
    packages_unavailable: std::collections::HashSet<String>,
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
        modes::take_in(&mut s, load_remembered(now), now);
        s.offered = offered::load();
    }
    s
}

/// Tells the app how to show changes. Called once, at launch.
pub fn init(notify: impl Fn(Change) + Send + Sync + 'static) {
    crate::procs::set_on_cleanup_settled(handover::on_cleanup_settled);
    if NOTIFY.set(Box::new(notify)).is_ok() { handover::flush_deferred_idle_dispatches(); }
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
            Failure::Refused(e) => lost::Refused(e).into(),
            Failure::Write(e) => e.into(),
        }
    }

    /// Sends a request and waits for its answer; None waits as long as the process lives.
    fn request(&self, method: &str, params: Value, timeout: Option<Duration>) -> Result<Value> {
        self.request_if(method, params, timeout, || true).unwrap_or_else(|| unreachable!("a request that's always wanted is always made"))
    }

    /// As `request`, if `wanted()` says so as it's written (`rpc::Link::request_if`). A session the
    /// agent answers it doesn't hold is marked so (`lost::forget`).
    fn request_if(&self, method: &str, params: Value, timeout: Option<Duration>, wanted: impl FnOnce() -> bool) -> Option<Result<Value>> {
        let id = params.get("sessionId").and_then(Value::as_str).map(String::from);
        let r = self.client.request_if(method, params, timeout, wanted)?.map_err(|e| self.failure(method, e));
        if let (Err(e), Some(id)) = (&r, id) {
            if lost::not_held(e) { lost::forget(self, &id); }
        }
        Some(r)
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
            "steer_prompt_required" => caps.get(STEERS_PROMPT_REQUIRED).and_then(Value::as_bool).unwrap_or(false),
            "steer_prompt" => steer::can_steer_prompt(&caps),
            other => caps.pointer(&format!("/sessionCapabilities/{other}")).is_some(),
        }
    }
}

/// Extracts `agentCapabilities` from an `initialize` answer and records synthetic flags carried
/// with them across server hand-overs (`STEERS`, `STEERS_PROMPT_REQUIRED`, `STEER_PROMPT`).
fn init_caps(init: &Value) -> Value {
    let mut caps = init.get("agentCapabilities").cloned().unwrap_or(Value::Null);
    steer::apply_init_caps(init, &mut caps);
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

/// The account's adapter process, started when there isn't one running, returned under a lease so
/// a stale adapter cannot be detached while the caller registers a session or runs control RPCs.
fn agent(a: &AccountCfg) -> Result<AgentLease> {
    if let Some(ag) = running(&a.name)? {
        return Ok(ag);
    }
    a.ensure_on()?;
    // An install under way (`refresh_adapters` at launch) finishes before one of the packages
    // is looked for, since npm may not have written it yet, and none starts until it has answered.
    // If a request beats `refresh_adapters` on an upgrade relaunch, attempt the install once under
    // the write lock (rate-limited after a failure so an outage doesn't stall every turn) so we
    // never start the previous version tagged with the new build's stamp.
    let managed = runs_a_package(a);
    let mut installing = managed.then(|| INSTALLING.read().unwrap_or_else(|e| e.into_inner()));
    if managed && !crate::os::in_tests() && !packages_current(&install_dir()) {
        drop(installing);
        if let Some(Err(e)) = install_adapters_if_due() {
            eprintln!("Couldn't install the ACP adapters: {e:#}");
        }
        installing = Some(INSTALLING.read().unwrap_or_else(|e| e.into_inner()));
    }
    let stamp = managed.then(|| {
        if crate::os::in_tests() { package_stamp() } else { installed_package_stamp(&install_dir()) }
    });
    let (command, env) = adapter_command(a).map_err(|e| anyhow!(e))?;
    if runs_a_harness_cli_in_tests(a, managed) { bail!("A test doesn't start {}'s own command line ({command}): give its account a stand-in.", a.name); }
    // Through a shell, so an account's command may set variables the way it does in a terminal.
    let mut cmd = Command::new(crate::procs::sh()?);
    cmd.args(["-c", &format!("exec {command}")]).envs(env).env("PATH", adapter_path()).current_dir(crate::util::home());
    let ag = connect_as(&a.name, Some((Harness::from_config(&a.harness), a.home_path())), stamp, cmd, log_file(&a.name)).with_context(|| format!("Couldn't start {}'s agent ({command}).", a.name))?;
    let init = match ag.initialize() {
        Ok(v) => v,
        // Its process is killed as `ag` goes, here and below.
        Err(e) => bail!("{}'s agent didn't start ({e:#}). Its log: {}", a.name, crate::util::tilde(&log_path(&a.name))),
    };
    drop(installing);
    *ag.caps.lock().unwrap_or_else(|e| e.into_inner()) = init_caps(&init);
    keep_agent(&a.name, ag).map_err(|e| anyhow!("{e} Its log: {}", crate::util::tilde(&log_path(&a.name))))
}

/// The account's process, if running and writable, leased atomically under `state()`.
fn running(account: &str) -> Result<Option<AgentLease>> {
    retire_if_stale(account);
    loop {
        let (lease, stale_fallback, to_abort, changed) = {
            let mut st = state();
            if handover::is_handing_over_account(account) { bail!("Codealong is updating its server."); }
            match st.agents.get(account) {
                Some(ag) if ag.client.is_writable() => (Some(ag.lease()), ag.packages_stale(), None, Vec::new()),
                Some(ag) if !ag.client.is_terminated() => (None, false, Some(ag.clone()), Vec::new()),
                Some(_) => (None, false, None, let_go(&mut st, account)),
                None => (None, false, None, Vec::new()),
            }
        };
        if let Some(dead) = to_abort { if !dead.client.abort() { watch_stopped(account, &dead); bail!("{account}'s previous agent is still running; couldn't stop it yet."); } continue; }
        if let Some(lease) = lease { if stale_fallback { try_background_upgrade(); } return Ok(Some(lease)); }
        if !changed.is_empty() { remember::persist_let_go(changed); notify(Change::Board); }
        return Ok(None);
    }
}

/// Whether the account has a process that's running and accepting requests.
fn alive(st: &State, account: &str) -> bool { st.agents.get(account).is_some_and(|a| a.client.is_writable()) }

/// Makes `ag` the account's process, leased atomically under `state()`; any unwritable existing
/// adapter is aborted off-lock and rechecked before detaching so no old process keeps working.
fn keep_agent(account: &str, ag: Arc<Agent>) -> Result<AgentLease> {
    loop {
        let (kept, ended, changed) = {
            let mut st = state();
            if handover::is_handing_over_account(account) { bail!("Codealong is updating its server."); }
            let (ended, changed) = match st.agents.get(account) {
                Some(existing) if existing.client.is_writable() => return Ok(existing.lease()),
                Some(existing) if !existing.client.is_terminated() => { let dead = existing.clone(); drop(st); if !dead.client.abort() { watch_stopped(account, &dead); bail!("{account}'s previous agent is still running; couldn't stop it yet."); } continue; }
                Some(_) => (true, let_go(&mut st, account)),
                None => (false, Vec::new()),
            };
            if !ag.client.is_writable() {
                (Err(anyhow!("{account}'s agent stopped as it started.")), ended, changed)
            } else {
                let lease = ag.lease();
                st.agents.insert(account.to_string(), ag);
                (Ok(lease), ended, changed)
            }
        };
        remember::persist_let_go(changed);
        if ended { notify(Change::Board); }
        return kept;
    }
}

/// Starts an account's adapter process, with its stderr in `log`. What it writes that isn't an
/// answer is heard on its client's thread (`hear`), and so is its end (`stopped`).
#[cfg(test)]
fn connect(account: &str, cmd: Command, log: std::fs::File) -> std::io::Result<Arc<Agent>> {
    connect_as(account, None, None, cmd, log)
}

fn connect_as(account: &str, who: Option<(Harness, PathBuf)>, packages: Option<String>, cmd: Command, log: std::fs::File) -> std::io::Result<Arc<Agent>> {
    let of = account.to_string();
    let client = rpc::Client::spawn_grouped(cmd, rpc::Stderr::Log(log), rpc::Wire::JsonRpc2, move |link, heard| match heard {
        rpc::Heard::Line(msg) => hear(&of, link, msg),
        rpc::Heard::Closed(_) => stopped(&of, link),
    })?;
    let launched = packages.is_some();
    Ok(Arc::new(Agent { told: Some(start_mode::told_for(who.as_ref().map(|(h, _)| *h), launched)), account: account.to_string(), who, packages, client, caps: Mutex::new(Value::Null), leases: AtomicUsize::new(0) }))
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

/// How big an account's `acp-<account>.log` grows before moving to `.1` on the next adapter start.
const ACP_LOG_MAX: u64 = 2 << 20;

fn open_log_file(path: &Path, max_bytes: u64) -> std::fs::File {
    let _ = std::fs::create_dir_all(path.parent().unwrap_or(Path::new("/tmp")));
    crate::store::rotate_log(path, max_bytes);
    std::fs::OpenOptions::new().create(true).append(true).open(path).or_else(|_| std::fs::File::create("/dev/null")).expect("/dev/null opens")
}

fn log_file(account: &str) -> std::fs::File {
    open_log_file(&log_path(account), ACP_LOG_MAX)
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

/// Hands off completing termination after an `abort()` timeout to one background reaper, then runs
/// the identity-checked `complete_stopped` path once the process and its tree exit.
fn watch_stopped(account: &str, ag: &Arc<Agent>) {
    let (acct, done) = (account.to_string(), ag.clone());
    ag.client.ensure_reaper(ag.client.link(), move || complete_stopped(&acct, &done.client));
}
fn complete_stopped(account: &str, link: &rpc::Link) {
    let detached = { let mut st = state(); if handover::is_handing_over_account(account) || !current(&st, account, link) { return; } let_go(&mut st, account) };
    remember::persist_let_go(detached);
    notify(Change::Board);
}
/// An account's process ended. Its requests fail first, and its sessions stop until sent to again.
fn stopped(account: &str, link: &rpc::Link) {
    let Some(ag) = state().agents.get(account).filter(|a| std::ptr::eq::<rpc::Link>(&*a.client, link)).cloned() else { return };
    if !ag.client.is_terminated() && !ag.client.abort() { watch_stopped(account, &ag); return; }
    complete_stopped(account, link);
}
/// Marks `h` as actively running an autonomous / out-of-turn harness turn at `now_ms()`.
fn mark_autonomous(h: &mut Hosted) { (h.autonomous_busy, h.autonomous_at) = (true, now_ms()); h.sync_prompt_blocked(); }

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
        let mode = current_option(&h.options, "mode");
        if options::on_options_notification(h, kind, u) {
            let switched = modes::said(&mut st, &key, mode.as_deref());
            drop(st);
            if switched { modes::write_soon(&key); }
            notify(Change::Board);
            return;
        }
        if matches!(kind, "agent_message_chunk" | "agent_thought_chunk" | "tool_call" | "tool_call_update") {
            if h.in_prompt_turn() { h.turn.iter().for_each(Claim::mark_heard); } else { mark_autonomous(h); }
        }
        match kind {
            "agent_message_chunk" => {
                if let Some(t) = u.pointer("/content/text").and_then(Value::as_str) {
                    h.text.push_str(t);
                }
            }
            "tool_call" | "tool_call_update" => {
                h.text.clear();
                if h.calls.on_update(u) {
                    h.tool = None;
                    denied::on_call_over(&key, u);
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

// ---- what the app does ----

/// The parameters a session starts, resumes, loads or forks with, a bot's with its tools (a load
/// finds them by its key, bots/tools.rs `tools_for`). When the agent takes
/// `additionalDirectories` (claude-agent-acp offers `sessionCapabilities.additionalDirectories`),
/// Codealong's attachments folders go with the session so the agent can read attached files
/// without asking.
fn session_params(ag: &Agent, cwd: &Path, id: Option<&str>, tools: Option<&codealong_model::bots::BotTools>) -> Value {
    let servers: Vec<Value> = tools.map(codealong_model::bots::BotTools::stdio_server).into_iter().collect();
    let mut params = match id {
        Some(id) => json!({ "sessionId": id, "cwd": cwd, "mcpServers": servers }),
        None => json!({ "cwd": cwd, "mcpServers": servers }),
    };
    if ag.can("additionalDirectories") {
        params["additionalDirectories"] = json!([crate::attachments::images_dir(), crate::attachments::files_dir()]);
    }
    start_mode::with_session_meta(ag, params)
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
#[cfg(test)]
pub fn start(a: &AccountCfg, cwd: &Path, prompt: &str, model: Option<&str>, effort: Option<&str>) -> Result<String> {
    start_as(a, cwd, prompt, model, effort, None, None, None).map(|(key, _)| key)
}

/// Like `start`, recording the initial prompt's known `QueueAuthor` so automated starts (reviews,
/// schedules, handoffs) don't leak into the user's reply box and user prompts keep user authorship.
/// `tools`: a bot's session's own (bots/tools.rs); `name`, its title from its start where its agent takes one (`start_mode::entitle`), which the answer says it took.
pub fn start_as(a: &AccountCfg, cwd: &Path, prompt: &str, model: Option<&str>, effort: Option<&str>, author: Option<QueueAuthor>, tools: Option<&codealong_model::bots::BotTools>, name: Option<&str>) -> Result<(String, bool)> {
    start_inner_with_timeout(a, cwd, prompt, model, effort, author, tools, name, REQUEST_TIMEOUT, #[cfg(test)] None)
}

/// Sends `session/new` under a single deadline (`keep_worktree == false` only on zero-byte write or refusal).
fn request_new_session_with(ag: &Agent, account: &str, cwd: &Path, tools: Option<&codealong_model::bots::BotTools>, timeout: Duration) -> std::result::Result<(String, Value), (anyhow::Error, bool)> {
    request_new_session_via(ag, account, cwd, tools, timeout, |m, p, d| ag.client.try_start_request_if(m, p, Some(d), || true).unwrap(), |id, rx, d| ag.client.finish_request(id, rx, Some(d)))
}
fn request_new_session_via(
    ag: &Agent, account: &str, cwd: &Path, tools: Option<&codealong_model::bots::BotTools>, timeout: Duration,
    start: impl FnOnce(&str, Value, std::time::Instant) -> std::result::Result<(u64, Receiver<rpc::Answer>), (Failure, bool)>,
    finish: impl FnOnce(u64, Receiver<rpc::Answer>, std::time::Instant) -> rpc::Answer,
) -> std::result::Result<(String, Value), (anyhow::Error, bool)> {
    let deadline = std::time::Instant::now() + timeout;
    let (req_id, rx) = start("session/new", session_params(ag, cwd, None, tools), deadline).map_err(|(f, w)| (ag.failure("session/new", f), w))?;
    let r = match finish(req_id, rx, deadline) {
        Ok(v) => v,
        Err(f @ rpc::Failure::Refused(_)) => return Err((ag.failure("session/new", f), false)),
        Err(f) => return Err((ag.failure("session/new", f), true)),
    };
    let id = r.get("sessionId").and_then(Value::as_str).ok_or_else(|| (anyhow!("{account}'s agent made no session."), true))?.to_string();
    offered::heard(ag, &r);
    Ok((id, r))
}

#[cfg(test)]
fn start_inner(
    a: &AccountCfg, cwd: &Path, prompt: &str, model: Option<&str>, effort: Option<&str>, author: Option<QueueAuthor>,
    #[cfg(test)] remembered_file: Option<PathBuf>,
) -> Result<String> {
    start_inner_with_timeout(a, cwd, prompt, model, effort, author, None, None, REQUEST_TIMEOUT, #[cfg(test)] remembered_file).map(|(key, _)| key)
}

fn start_inner_with_timeout(
    a: &AccountCfg, cwd: &Path, prompt: &str, model: Option<&str>, effort: Option<&str>, author: Option<QueueAuthor>, tools: Option<&codealong_model::bots::BotTools>, name: Option<&str>,
    reply_timeout: Duration,
    #[cfg(test)] remembered_file: Option<PathBuf>,
) -> Result<(String, bool)> {
    in_app()?;
    let harness = Harness::from_config(&a.harness);
    let own = start_mode::start_model(a, model);
    let model = own.as_deref();
    let ag = agent(a)?;
    let cwd_s = cwd.to_string_lossy().into_owned();
    let (id, r) = match request_new_session_with(&ag, &a.name, cwd, tools, reply_timeout) {
        Ok(v) => v,
        Err((e, keep)) => { drop(ag); retire_if_stale(&a.name); return Err(if keep { KeepWorktree::uncertain(e, &cwd_s) } else { e }); }
    };
    let key = key_of(harness, &a.name, &id);
    if !release::reserve_fresh(harness, &a.name, &id, &cwd_s) {
        drop(ag);
        retire_if_stale(&a.name);
        return Err(KeepWorktree::retained(anyhow!("Session {key} is already tracked."), &key, &cwd_s));
    }
    let (options, named) = match start_mode(&ag, &id, r, tools.is_some_and(|t| t.asks_first)).and_then(|r| tune(&ag, &id, &r, model, effort)).map(|o| (o, start_mode::entitle(&ag, &id, name))) {
        Ok(v) => v,
        Err(e) => {
            let torn = release::teardown_fresh(&ag, harness, &a.name, &id, &cwd_s, Value::Null, model, &e, true, #[cfg(test)] remembered_file);
            drop(ag);
            retire_if_stale(&a.name);
            return Err(if torn { e } else { KeepWorktree::retained(e, &key, &cwd_s) });
        }
    };
    let mut hosted = Hosted {
        account: a.name.clone(), id: id.clone(), cwd: cwd_s.clone(), loaded: true, held: true, no_model: no_model(&options, model), options: options.clone(), remembered: true,
        #[cfg(test)] remembered_file: remembered_file.clone(),
        ..Default::default()
    };
    let turn_and_sp = (!prompt.trim().is_empty()).then(|| {
        let turn = begin(&mut hosted);
        hosted.turn_author = author;
        let sp = queue::StartingPrompt::new(queue::make_as(prompt.to_string(), author), Some(turn.clone()));
        (turn, sp)
    });
    // Persist the new row (and initial prompt, if any) under `TURN_SYNC` before replacing our
    // `reserve_fresh` tombstone so no concurrent adopt/send/cancel can race with setup or rollback.
    let sync = lock_turn_sync();
    let persisted = match &turn_and_sp {
        Some((_, sp)) => remember::write_queue_opt(&sync, &key, remember::queue_write_with_starting(&key, &hosted, Some(&sp.msg), false).as_ref()),
        None => hosted_file_of(&hosted).map_or(Ok(()), |p| crate::store::noted(&p, remember_in(&p, Remembered::new(harness, a.name.clone(), id.clone(), cwd_s.clone())))),
    };
    if let Err(e) = persisted {
        drop(sync);
        let torn = release::teardown_fresh(&ag, harness, &a.name, &id, &cwd_s, options, model, &e, true, #[cfg(test)] remembered_file);
        drop(ag);
        retire_if_stale(&a.name);
        return Err(if torn { e } else { KeepWorktree::retained(e, &key, &cwd_s) });
    }
    let turn = turn_and_sp.map(|(t, sp)| { hosted.starting_prompt = Some(sp); t });
    let commit = release::commit_fresh(&ag, &key, hosted);
    if matches!(commit, release::CommitFresh::AdapterDied) { note_queue_locked(&sync, &key); }
    drop(sync);
    if !matches!(commit, release::CommitFresh::Committed) {
        drop(ag);
        retire_if_stale(&a.name);
        if matches!(commit, release::CommitFresh::AdapterDied) { notify(Change::Board); }
        return Err(KeepWorktree::retained(anyhow!("Session {key} couldn't finish starting."), &key, &cwd_s));
    }
    if let Some(turn) = turn {
        run_turn_as(ag.into_arc(), key.clone(), prompt.to_string(), author, turn);
    } else {
        drop(ag);
        retire_if_stale(&a.name);
    }
    notify(Change::Board);
    Ok((key, named))
}

/// Takes on session `id`, which its harness's command line or app ran, and runs it from now on as
/// one Codealong started (`start::resume` in Codealong): loaded in the account's process from its
/// harness's record of it, on `model` and `effort` where the agent offers them, and on `prompt`
/// when there's one. Returns its key, the session's own: the ACP session is the harness's.
#[cfg(test)]
pub fn adopt(a: &AccountCfg, id: &str, cwd: &Path, prompt: &str, model: Option<&str>, effort: Option<&str>) -> Result<String> {
    adopt_as(a, id, cwd, prompt, model, effort, None)
}

/// Like `adopt`, recording the prompt's known `QueueAuthor` (e.g. `QueueAuthor::Codealong` for
/// generated `CARRY_ON` text or `QueueAuthor::User` for a user prompt retaining a byline).
#[cfg(test)]
pub fn adopt_as(a: &AccountCfg, id: &str, cwd: &Path, prompt: &str, model: Option<&str>, effort: Option<&str>, author: Option<QueueAuthor>) -> Result<String> {
    adopt_in(a, id, cwd, prompt, model, effort, None, author).map(|(key, _)| key)
}

/// Takes on session `id` as `adopt_in_mode` does, in `mode` where one's asked for, of those its
/// account's agent offers (`resume_modes`): noted before the session is picked up, which puts it in that one before anything is sent (`modes.rs`). One its
/// agent doesn't offer it is an error, with nothing sent. Returns its key and the mode it's in now,
/// which its agent may have picked in place of yours, as for a switch (`options::switch_mode`).
#[allow(clippy::too_many_arguments)]
pub fn adopt_in(a: &AccountCfg, id: &str, cwd: &Path, prompt: &str, model: Option<&str>, effort: Option<&str>, mode: Option<&str>, author: Option<QueueAuthor>) -> Result<(String, Option<String>)> {
    let key = key_of(Harness::from_config(&a.harness), &a.name, id);
    let pick = mode.map(|m| modes::Pick::new(&key, m));
    let key = adopt_in_mode(a, id, cwd, prompt, model, effort, mode, author, #[cfg(test)] None).map_err(|(e, _)| e)?;
    let now = state().sessions.get(&key).and_then(|h| current_option(&h.options, "mode"));
    if let Some(pick) = pick { pick.keep(now.as_deref().or(mode).unwrap_or_default()); }
    Ok((key, now))
}

/// Like `adopt`, but on error also reports whether the session was already picked up or claimed by
/// another send (`true`) so callers like `Claude::move_to_codealong` keep the target transcript.
pub(crate) fn adopt_status(a: &AccountCfg, id: &str, cwd: &Path, prompt: &str, model: Option<&str>, effort: Option<&str>, author: Option<QueueAuthor>) -> std::result::Result<String, (anyhow::Error, bool)> {
    adopt_in_mode(a, id, cwd, prompt, model, effort, None, author, #[cfg(test)] None)
}

#[cfg(test)]
fn adopt_inner(a: &AccountCfg, id: &str, cwd: &Path, prompt: &str, model: Option<&str>, effort: Option<&str>, author: Option<QueueAuthor>, remembered_file: Option<PathBuf>) -> std::result::Result<String, (anyhow::Error, bool)> {
    adopt_in_mode(a, id, cwd, prompt, model, effort, None, author, remembered_file)
}

#[allow(clippy::too_many_arguments)]
fn adopt_in_mode(
    a: &AccountCfg, id: &str, cwd: &Path, prompt: &str, model: Option<&str>, effort: Option<&str>, mode: Option<&str>, author: Option<QueueAuthor>,
    #[cfg(test)] remembered_file: Option<PathBuf>,
) -> std::result::Result<String, (anyhow::Error, bool)> {
    if let Err(e) = in_app() { return Err((e, false)); }
    retire_if_stale(&a.name);
    let harness = Harness::from_config(&a.harness);
    let key = key_of(harness, &a.name, id);
    let cwd_s = cwd.to_string_lossy().into_owned();
    let prompted = !prompt.trim().is_empty();
    let (had_prior, was, turn) = {
        let mut st = state();
        if let Some(h) = st.sessions.get_mut(&key) {
            if h.teardown.is_active() { return Err((anyhow!("It's being archived."), true)); }
            if h.running || h.loading > 0 { return Err((anyhow!("It's already starting in Codealong."), true)); }
            let was = (h.since, h.error.clone(), h.cut_off, h.not_cut_off);
            h.loading += 1;
            let turn = prompted.then(|| {
                let t = begin(h);
                h.turn_author = author;
                t
            });
            (true, was, turn)
        } else {
            let mut hosted = Hosted {
                account: a.name.clone(), id: id.to_string(), cwd: cwd_s.clone(), loading: 1, adopting: true,
                #[cfg(test)] remembered_file,
                ..Default::default()
            };
            let was = (hosted.since, hosted.error.clone(), hosted.cut_off, hosted.not_cut_off);
            let turn = prompted.then(|| {
                let t = begin(&mut hosted);
                hosted.turn_author = author;
                t
            });
            st.sessions.insert(key.clone(), hosted);
            (false, was, turn)
        }
    };
    let _loading = Loading::new(&key);
    let ag = match agent(a) {
        Ok(ag) => ag,
        Err(e) => { let kept = rollback_adopt(&key, had_prior, turn.as_ref(), was, &e); return Err((e, kept)); }
    };
    if turn.as_ref().is_some_and(Claim::stopped) {
        let e = anyhow!("Stopped before it was sent.");
        let kept = rollback_adopt(&key, had_prior, turn.as_ref(), was, &e);
        return Err((e, kept));
    }
    let (_, load_meta) = match load_with_meta(&ag, &key, id, &cwd_s, model) {
        Ok(r) => r,
        Err(e) => { let kept = rollback_adopt(&key, had_prior, turn.as_ref(), was, &e); return Err((e, kept)); }
    };
    if turn.as_ref().is_some_and(Claim::stopped) { return Err((anyhow!("Stopped before it was sent."), true)); }
    let offered = mode.is_none_or(|m| state().sessions.get(&key).is_some_and(|h| offered_option(&h.options, "mode", m).is_some()));
    let tuned = if offered { options::tune_adopted(&ag, &key, id, load_meta, turn.as_ref(), model, effort) } else { Err(anyhow!("{}'s agent doesn't offer {}.", a.name, mode.unwrap_or_default())) };
    if let Err(e) = tuned {
        if let Some(turn) = &turn { abandon(&key, turn, was, &e); }
        return Err((e, true));
    }
    if let Some(turn) = turn {
        match queue::seed_starting_prompt(&key, &turn, prompt, author, true) {
            Ok(true) => {
                drop(_loading);
                run_turn_as(ag.into_arc(), key.clone(), prompt.to_string(), author, turn);
            }
            Ok(false) => {
                drop(ag); drop(_loading); retire_if_stale(&a.name);
                return Err((anyhow!("Stopped before it was sent."), true));
            }
            Err(e) => {
                abandon(&key, &turn, was, &e);
                drop(ag); drop(_loading);
                return Err((e, true));
            }
        }
    } else {
        drop(_loading); drop(ag); retire_if_stale(&a.name);
    }
    notify(Change::Board);
    Ok(key)
}

/// Rolls back an unpicked-up `adopt_in_mode` only when this adoption still exclusively owns its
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

/// Forks session `id` into a new one Codealong runs (`session/fork`), on `prompt` when non-empty.
/// With `through`, leaves out everything after that message (`fork_point`). When `name` is set and
/// the agent lacks or refuses `session/set_title`, `on_unnamed` runs with the copy's ID before `send`.
pub fn fork(a: &AccountCfg, id: &str, cwd: &Path, prompt: &str, through: Option<&str>, name: Option<&str>, on_unnamed: impl FnOnce(&str)) -> Result<String> {
    in_app()?;
    let harness = Harness::from_config(&a.harness);
    let ag = agent(a)?;
    let forked = (|| -> Result<String> {
        if !ag.can("fork") {
            bail!("{}'s agent can't fork a session.", a.name);
        }
        let mut params = session_params(&ag, cwd, Some(id), None);
        if let Some(message) = through {
            start_mode::add_meta(&mut params, fork_point(message));
        }
        let r = ag.request("session/fork", params, Some(REQUEST_TIMEOUT))?;
        Ok(r.get("sessionId").and_then(Value::as_str).ok_or_else(|| anyhow!("{}'s agent made no copy.", a.name))?.to_string())
    })();
    let copy = match forked {
        Ok(c) => c,
        Err(e) => {
            drop(ag);
            retire_if_stale(&a.name);
            return Err(e);
        }
    };
    if name.is_some_and(|n| !n.trim().is_empty()) && !start_mode::entitle(&ag, &copy, name) { on_unnamed(&copy); }
    let (key, cwd_s) = (key_of(harness, &a.name, &copy), cwd.to_string_lossy().into_owned());
    remember(Remembered::new(harness, a.name.clone(), copy.clone(), cwd_s.clone()));
    // codex-acp lets go of the thread once it's copied (1.13.1), so the first prompt picks it up
    // again as it would a session from before the process started.
    state().sessions.insert(key.clone(), Hosted { account: a.name.clone(), id: copy, cwd: cwd_s, loaded: false, remembered: true, ..Default::default() });
    let text = prompt.trim();
    if !text.is_empty() {
        drop(ag);
        send(a, &key, text, None)?;
    } else {
        drop(ag);
        retire_if_stale(&a.name);
    }
    notify(Change::Board);
    Ok(key)
}

/// The `_meta` that has a `session/fork` copy only as far as `message`. ACP has no word for where
/// a fork ends; both adapters take the one JetBrains' AIR sends (claude-agent-acp 0.114.0's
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

/// Whether `pid` is one of Codealong's own ACP adapter processes or a worker it started.
pub fn owns_process(pid: u32) -> bool {
    let adapters: Vec<u32> = state().agents.values().map(|a| a.client.pid()).collect();
    adapters.contains(&pid) || started_by_adapter(pid, &adapters, crate::procs::parent_and_name)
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

pub fn take_carry_on_aborted(key: &str) -> bool { state().sessions.get_mut(key).is_some_and(|h| std::mem::take(&mut h.carry_on_aborted)) }
pub fn has_carry_on_aborted(key: &str) -> bool { state().sessions.get(key).is_some_and(|h| h.carry_on_aborted) }
pub fn cut_off_turn(key: &str) -> Option<i64> { state().sessions.get(key).and_then(|h| h.cut_off) }

/// Whether Codealong's ACP host holds authoritative turn state for `key` (an active or finished
/// turn, pending permission/form, queued/returned prompts, streamed output, error, or cut-off),
/// so a harness reader keeps the session on the board even before its own record writes a turn.
pub fn has_turn(key: &str) -> bool {
    state().sessions.get(key).is_some_and(|h| {
        h.running
            || h.since > 0
            || !h.permissions.is_empty()
            || !h.queue.is_empty()
            || !h.priority_next.is_empty()
            || h.steering.is_some()
            || h.starting_prompt.is_some()
            || !h.returned.is_empty()
            || !h.text.is_empty()
            || h.tool.is_some()
            || h.error.is_some()
            || h.cut_off.is_some()
    })
}

/// Result of claiming and carrying on a cut-off hosted session (`carry_on`).
#[derive(Debug)]
pub enum CarriedOn {
    Sent(crate::send::Sent),
    /// Another caller already started, loaded, or moved past this cut — nothing was queued.
    AlreadyGoing,
}

#[cfg_attr(test, derive(Debug))]
enum Begin {
    Start(String, String, Option<AgentLease>, (i64, Option<String>, Option<i64>, Option<i64>), (Option<i64>, Option<i64>), Option<i64>, Claim),
    Queue,
    AlreadyGoing,
    Superseded,
    Stopped,
}

/// Sends a prompt to a session Codealong runs. Says what happened, and when queued behind a
/// running turn, the id `Session::queued` lists it under.
pub fn send(a: &AccountCfg, key: &str, text: &str, fallback: Option<&Path>) -> Result<crate::send::Sent> {
    send_inner(a, key, text, fallback, None, None)
}

/// Sends a prompt to a session Codealong runs, recording its known `QueueAuthor` if it queues
/// behind a running turn so user-edited copies of automated prompts keep user authorship.
pub fn send_as(a: &AccountCfg, key: &str, text: &str, fallback: Option<&Path>, author: Option<QueueAuthor>) -> Result<crate::send::Sent> {
    send_inner(a, key, text, fallback, author, None)
}

/// Transfers an already-held prompt (`Hosted::steering`) into a new turn when `promptRequired`
/// arrives for a now-idle session, keeping it in `Hosted::starting_prompt` so Stop or write
/// failure before `session/prompt` hits the pipe recovers it automatically.
fn send_held(a: &AccountCfg, key: &str, msg: HeldPrompt, expected_cancel_gen: u64, fallback: Option<&Path>) -> Result<crate::send::Sent> {
    send_held_parts(a, key, msg, Vec::new(), expected_cancel_gen, fallback)
}
fn send_held_parts(a: &AccountCfg, key: &str, msg: HeldPrompt, parts: Vec<HeldPrompt>, expected_cancel_gen: u64, fallback: Option<&Path>) -> Result<crate::send::Sent> {
    let (text, author) = (msg.text.clone(), msg.author);
    send_inner(a, key, &text, fallback, author, Some((msg, parts, expected_cancel_gen)))
}

/// Atomically claims a cut-off turn (`cut_at`) on a hosted session and starts carrying it on,
/// without ever queueing behind an already-running turn.
pub fn carry_on(a: &AccountCfg, key: &str, text: &str, fallback: Option<&Path>, cut_at: i64) -> Result<CarriedOn> {
    Ok(send_or_carry_on(a, key, text, fallback, Some(QueueAuthor::Codealong), None, Some(cut_at), false, None)?.expect("non-live_only carry_on never returns Stopped"))
}

/// Checks `handing_over` and live state under `state()` before starting an idle turn, signaling
/// that the caller should enqueue behind the running turn (`Begin::Queue`), or declining a
/// stale/concurrent Carry on (`Begin::AlreadyGoing`).
#[allow(clippy::too_many_arguments)]
fn send_begin_under_lock(st: &mut State, a: &AccountCfg, key: &str, author: Option<QueueAuthor>, handing_over: bool, held: &mut Option<(HeldPrompt, Vec<HeldPrompt>, u64)>, cut_at: Option<i64>, live_only: bool) -> Result<Begin> {
    handover::check_send_allowed(&a.name, key, handing_over, held.is_some(), cut_at.is_some())?;
    let alive = alive(st, &a.name);
    let leased = alive.then(|| st.agents.get(&a.name).filter(|ag| ag.client.is_writable()).map(Agent::lease)).flatten();
    let Some(h) = st.sessions.get_mut(key) else { return if live_only { Ok(Begin::Stopped) } else { Err(anyhow!("Codealong doesn't run that session.")) }; };
    if h.teardown.is_active() { return if live_only { Ok(Begin::Stopped) } else { Err(anyhow!("It's being archived.")) }; }
    if live_only && !(h.loaded && leased.is_some()) { return Ok(Begin::Stopped); }
    if held.as_ref().is_some_and(|(_, _, cancel_gen)| h.cancel_gen != *cancel_gen) { bail!("Its turn was stopped, so nothing was sent."); }
    if held.is_some() && steer::take_superseded_held(h) { return Ok(Begin::Superseded); }
    if let Some(at) = cut_at {
        // Match the current unrecovered cut by exact identity: either `h.cut_off` (turn start),
        // `h.cut_off_shown` (the `s.last_activity` `overlay_at` published for this cut), or
        // `at >= cut` when `overlay_at` hasn't run yet. Track claim against `(cut, at)` so a new
        // cut with unchanged transcript `last_activity` isn't blocked by the previous cut's claim.
        let matches_current_cut = h.cut_off.is_some_and(|cut| {
            let already_claimed = h.claimed_cut == Some(at) && h.claimed_cut_turn == Some(cut);
            !already_claimed
                && (at == cut || h.cut_off_shown.is_some_and(|shown| at == shown) || (h.cut_off_shown.is_none() && at >= cut))
        });
        if h.running || h.loading > 0 || (h.loaded && alive && !matches_current_cut) || (h.cut_off.is_some() && !matches_current_cut) {
            return Ok(Begin::AlreadyGoing);
        }
        if h.cut_off.is_none() && (h.not_cut_off.is_some_and(|p| p >= at) || h.since > at || h.claimed_cut == Some(at)) {
            return Ok(Begin::AlreadyGoing);
        }
    }
    // One not running in its adapter now is picked up again, which nothing does on an
    // account turned off; a running one still takes what's sent.
    if !(h.loaded && alive) {
        a.ensure_on()?;
    }
    if held.is_none() && author == Some(QueueAuthor::Agent) && !h.permissions.is_empty() {
        return Err(crate::send::WaitsOnItsUser { to: key.to_string(), title: String::new(), agent: true }.into());
    }
    if h.running || h.cancelling > 0 || (held.is_some() && (h.autonomous_busy || !h.permissions.is_empty())) {
        return Ok(Begin::Queue);
    }
    let was = (h.since, h.error.clone(), h.cut_off, h.not_cut_off);
    let was_claimed = (h.claimed_cut, h.claimed_cut_turn);
    let was_shown = h.cut_off_shown;
    let prior_cut = h.cut_off;
    let carried_switch_err = h.turn_switch_err.take();
    (h.inherited_switch, h.inherited_applying, h.dispatch_idle) = ((h.pending_model.take(), h.pending_effort.take()), false, false);
    let turn = begin(h);
    h.turn_author = author;
    h.turn_switch_err = carried_switch_err;
    if let Some((msg, parts, _)) = held.take() {
        let (deferred_returned, priority) = h.steering.take().map(|s| (s.deferred_returned, s.priority)).unwrap_or_default();
        h.starting_prompt = Some(queue::StartingPrompt { deferred_returned, priority, held: true, parts, ..queue::StartingPrompt::new(msg, Some(turn.clone())) });
        h.queue_gen = h.queue_gen.wrapping_add(1);
    }
    if let Some(at) = cut_at {
        h.claimed_cut = Some(at);
        h.claimed_cut_turn = prior_cut;
        h.recovering_cut = prior_cut.or(Some(at));
    }
    let leased = if h.loaded && alive { leased } else { None };
    if leased.is_none() {
        if !alive { (h.loaded, h.held) = (false, false); }
        h.loading += 1;
    }
    Ok(Begin::Start(h.id.clone(), h.cwd.clone(), leased, was, was_claimed, was_shown, turn))
}

fn send_inner(a: &AccountCfg, key: &str, text: &str, fallback: Option<&Path>, author: Option<QueueAuthor>, held: Option<(HeldPrompt, Vec<HeldPrompt>, u64)>) -> Result<crate::send::Sent> {
    match send_or_carry_on(a, key, text, fallback, author, held, None, false, None)? {
        Some(CarriedOn::Sent(s)) => Ok(s),
        _ => unreachable!("normal sends queue instead of returning AlreadyGoing or Stopped"),
    }
}

fn send_or_carry_on(a: &AccountCfg, key: &str, text: &str, fallback: Option<&Path>, author: Option<QueueAuthor>, mut held: Option<(HeldPrompt, Vec<HeldPrompt>, u64)>, cut_at: Option<i64>, live_only: bool, pre_commit: Option<&dyn Fn() -> bool>) -> Result<Option<CarriedOn>> {
    in_app()?;
    if !live_only { retire_if_stale(&a.name); }
    let (id, cwd, leased, was, was_claimed, was_shown, turn) = loop {
        let sync = lock_turn_sync();
        if !pre_commit.is_none_or(|f| f()) { return Ok(None); }
        let begun = {
            let mut guard = state();
            send_begin_under_lock(&mut guard, a, key, author, HANDING_OVER.load(Ordering::SeqCst), &mut held, cut_at, live_only)?
        };
        match begun {
            Begin::Start(id, cwd, leased, was, was_claimed, was_shown, turn) => {
                handover::attach_idle_dispatch_turn(key, &turn);
                note_queue_locked(&sync, key);
                break (id, cwd, leased, was, was_claimed, was_shown, turn);
            }
            Begin::AlreadyGoing => return Ok(Some(CarriedOn::AlreadyGoing)),
            Begin::Stopped => return Ok(None),
            Begin::Superseded => { note_queue_locked(&sync, key); drop(sync); notify(Change::Board); bail!(queue::REPLACED); }
            Begin::Queue if pre_commit.is_some() => return Ok(None),
            Begin::Queue => {}
        }
        if let Some(queued_id) = queue::enqueue_running(&sync, key, text.to_string(), author, held.as_ref().map(|(m, _, _)| m))? {
            drop(sync);
            notify(Change::Board);
            return Ok(Some(CarriedOn::Sent(crate::send::Sent { message: "Queued: it goes after the current turn.".into(), queued: Some(queued_id), ..crate::send::sent(String::new()) })));
        }
    };
    notify(Change::Board);
    let mut _loading = leased.is_none().then(|| Loading::new(key));
    let ag = match match leased {
        Some(ag) => { if ag.packages_stale() { try_background_upgrade(); } Ok(ag) }
        None => resume_cwd(&cwd, fallback).and_then(|c| agent(a).and_then(|ag| load(&ag, key, &id, &c).map(|_| ag))),
    } {
        Ok(ag) => ag,
        Err(e) => {
            if handover::abort_pickup_for_handover(key, &a.name, &turn) {
                if let Some(l) = _loading.as_mut() { l.disarm_dispatch(); }
            } else {
                abandon_with(key, &turn, was, cut_at.map(|_| (was_claimed, was_shown, None)), &e);
            }
            return Err(e);
        }
    };
    match queue::seed_starting_prompt(key, &turn, text, author, cut_at.is_none()) {
        Ok(true) => {}
        Ok(false) => { handover::clear_active_idle_dispatch_for_turn(key, &turn); drop((ag, _loading)); retire_if_stale(&a.name); bail!("Stopped before it was sent."); }
        Err(e) => {
            abandon_with(key, &turn, was, cut_at.map(|at| (was_claimed, was_shown, Some(at))), &e);
            drop((ag, _loading));
            return Err(e);
        }
    }
    options::apply_inherited_before_prompt(&ag, key, &id, &turn);
    drop(_loading);
    run_turn_loop(ag.into_arc(), key.to_string(), Some(TurnStart::Prompt(text.to_string(), author, turn)));
    Ok(Some(CarriedOn::Sent(crate::send::sent("Sent.".into()))))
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

/// Tracks an in-flight `session/resume` / `session/load` pickup so `close_when_idle` defers
/// teardown and the last `Loading` or `Cancelling` guard dispatches any successor queued on Stop.
struct Loading<'a> { key: &'a str, dispatch_on_drop: bool }
impl<'a> Loading<'a> {
    fn new(key: &'a str) -> Self { Self { key, dispatch_on_drop: true } }
    fn disarm_dispatch(&mut self) { self.dispatch_on_drop = false; }
}
impl Drop for Loading<'_> {
    fn drop(&mut self) {
        let (deferred, account, maybe_dispatch) = {
            let mut st = state();
            let account = st.sessions.get(self.key).map(|h| h.account.clone());
            let dispatch_ready = st.sessions.get_mut(self.key).is_some_and(|h| {
                h.loading = h.loading.saturating_sub(1);
                release::idle_dispatch_ready(h)
            });
            let deferred = release::claim_deferred_close(&mut st, self.key, 0);
            let dispatch = deferred.is_none()
                && self.dispatch_on_drop
                && dispatch_ready
                && st.sessions.get(self.key).is_some_and(|h| h.idle_switch_target == (None, None) && handover::has_idle_work(h));
            (deferred, account, dispatch)
        };
        if let Some((ag, id)) = deferred {
            if let Err(e) = release::finish_close(&ag, self.key, &id) { eprintln!("codealong: couldn't close {} after pickup: {e:#}", self.key); }
        } else if !maybe_dispatch || !handover::dispatch_idle_session(self.key, None, None) {
            if let Some(account) = account { retire_if_stale(&account); }
        }
    }
}

/// Opens a session in the process: resumed where the agent can, else loaded from its history.
/// Returns the agent's answer, which lists the session's config options.
fn load(ag: &Agent, key: &str, id: &str, cwd: &str) -> Result<Value> {
    load_with_meta(ag, key, id, cwd, None).map(|(v, _)| v)
}

fn load_with_meta(ag: &Agent, key: &str, id: &str, cwd: &str, asked_model: Option<&str>) -> Result<(Value, Option<(Arc<options::ConfigOwner>, u64)>)> {
    let load_owner = state().sessions.get_mut(key).map(|h| {
        h.loading += 1;
        (Arc::clone(&h.config_owner.0), h.config_owner.0.next_write_seq(), h.config_owner.0.mode_gen())
    });
    let _loading = Loading::new(key);
    let tools = slot::above().bot_tools(key);
    let params = session_params(ag, Path::new(cwd), Some(id), tools.as_ref());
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
    offered::heard(ag, &answer);
    let options = answer.get("configOptions").cloned().unwrap_or_default();
    let base_meta = load_owner.as_ref().map(|(o, s, _)| (Arc::clone(o), *s));
    let (mut moved, mut persist) = (false, None);
    set(key, |h| {
        if h.cwd != cwd { h.cwd = cwd.to_string(); moved = true; }
        h.held = true;
        if h.adopting {
            (h.adopting, h.remembered) = (false, true);
            persist = release::harness_of(key).map(|harness| Remembered::new(harness, h.account.clone(), h.id.clone(), h.cwd.clone()));
        }
        options::publish_load_options(h, base_meta.as_ref(), options, asked_model);
    });
    if let Some(r) = persist { remember_for(key, r); } else if moved { note_cwd(key); }
    let gate = load_owner.as_ref().map_or(options::SwitchGate::None, |(o, _, mg)| options::SwitchGate::StartupMode { owner: o, snap_mode_gen: *mg });
    let (answer, mode_seq) = start_mode::picked_up(ag, key, id, answer, &gate, base_meta, asked_model, tools.is_some_and(|t| t.asks_first))?;
    let final_meta = load_owner.as_ref().map(|(o, s, _)| (Arc::clone(o), mode_seq.unwrap_or(*s)));
    let options = answer.get("configOptions").cloned().unwrap_or_default();
    set(key, |h| { h.loaded = true; options::publish_load_options(h, final_meta.as_ref(), options, asked_model); });
    Ok((answer, final_meta))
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

struct CancelAsked { ag: Arc<Agent>, id: String, permissions: Vec<Permission>, cancel_id: i64, at: i64 }

/// Stops the running turn. The agent ends it as cancelled; the permission requests waiting are
/// answered as cancelled first, as the protocol asks. A turn whose prompt hasn't been written
/// yet, its session still being picked up in the process, ends here, and its prompt never goes.
pub fn cancel(key: &str) -> Result<()> {
    cancel_with(key, None).map(|_| ())
}

/// Stops the running turn of `key` only when it is still the prompt turn started by `author`
/// within `[min_since, max_since]` with no queued or steered follow-up work. Returns `Ok(true)`
/// when it cancelled the turn, `Ok(false)` when the turn already ended or moved on.
pub fn cancel_if_authored_turn(key: &str, author: QueueAuthor, min_since: i64, max_since: i64) -> Result<bool> {
    cancel_with(key, Some((author, min_since, max_since)))
}

fn cancel_with(key: &str, authored: Option<(QueueAuthor, i64, i64)>) -> Result<bool> {
    let (asked, deferred_close, pause_err) = {
        let sync = lock_turn_sync();
        let (asked, queue_changed, stopped_turn, deferred_close) = {
            let mut st = state();
            if let Some((author, min_since, max_since)) = authored {
                let matches = st.sessions.get(key).is_some_and(|h| {
                    h.phase() == Phase::PromptTurn
                        && h.turn_author == Some(author)
                        && h.since >= min_since
                        && h.since <= max_since
                        && h.teardown == release::TearDown::None
                        && h.queue.is_empty()
                        && h.priority_next.is_empty()
                        && h.steering.is_none()
                        && h.superseded.is_none()
                        && h.steer_recovery.is_none()
                });
                if !matches {
                    return Ok(false);
                }
            }
            cancel_begin(&mut st, key, HANDING_OVER.load(Ordering::SeqCst))?
        };
        let mut pause_err = None;
        if let Some((cancel_id, mark, checked)) = stopped_turn {
            if checked {
                match remember::try_note_queue_and_turn_locked(&sync, key, Some((cancel_id, mark))) {
                    Ok(()) => { if let TurnMark::Paused(at) = mark { set(key, |h| if h.unflushed_pause == Some((cancel_id, at)) { h.unflushed_pause = None; }); } }
                    Err(e) => pause_err = Some(e),
                }
            } else {
                remember::note_queue_and_turn_locked(&sync, key, Some((cancel_id, mark)));
            }
        } else if queue_changed {
            note_queue_locked(&sync, key);
        }
        (asked, deferred_close, pause_err)
    };
    let finish = cancel_finish(key, asked, deferred_close);
    match pause_err { Some(e) => Err(e), None => finish.map(|()| true) }
}

fn cancel_finish(key: &str, asked: Option<CancelAsked>, deferred_close: Option<(Arc<Agent>, String)>) -> Result<()> {
    let Some(asked) = asked else {
        notify(Change::Board);
        if let Some((ag, id)) = deferred_close {
            if let Err(e) = release::finish_close(&ag, key, &id) { eprintln!("codealong: couldn't close {key} after stop: {e:#}"); }
        } else if let Some(account) = { let a = state().sessions.get(key).map(|h| h.account.clone()); a } {
            retire_if_stale(&account);
        }
        return Ok(());
    };
    struct Cancelling<'a>(&'a str);
    impl Drop for Cancelling<'_> { fn drop(&mut self) { set(self.0, |h| h.cancelling = h.cancelling.saturating_sub(1)); } }
    let _cancelling = Cancelling(key);
    note_turn(key, asked.cancel_id, TurnMark::Paused(asked.at));
    let account = asked.ag.account.clone();
    let rpc = asked.permissions.into_iter().try_for_each(|p| asked.ag.client.respond(&p.rpc, p.called_off()))
        .and_then(|()| asked.ag.client.notify("session/cancel", json!({ "sessionId": asked.id })));
    drop(_cancelling);
    let (close, maybe_dispatch) = {
        let mut st = state();
        let dispatch_ready = st.sessions.get(key).is_some_and(release::idle_dispatch_ready);
        let close = deferred_close.or_else(|| release::claim_deferred_close(&mut st, key, 0));
        let maybe_dispatch = close.is_none() && dispatch_ready && st.sessions.get(key).is_some_and(handover::has_idle_work);
        (close, maybe_dispatch)
    };
    drop(asked.ag);
    notify(Change::Board);
    if let Some((ag, id)) = close {
        if let Err(e) = release::finish_close(&ag, key, &id) { eprintln!("codealong: couldn't close {key} after stop: {e:#}"); }
    } else if !maybe_dispatch || !handover::dispatch_idle_session(key, None, None) {
        retire_if_stale(&account);
    }
    rpc.map_err(Into::into)
}

/// Checks `handing_over` and live-adapter ownership under `state()` before mutating session state,
/// reserving a monotonic `hosted.json` note id independent of any in-flight `session/prompt` or
/// same-tick `begin`.
#[allow(clippy::type_complexity)]
fn cancel_begin(st: &mut State, key: &str, handing_over: bool) -> Result<(Option<CancelAsked>, bool, Option<(i64, TurnMark, bool)>, Option<(Arc<Agent>, String)>)> {
    if handing_over { bail!("Codealong is updating its server."); }
    let account = st.sessions.get(key).ok_or_else(|| anyhow!("Codealong doesn't run that session."))?.account.clone();
    let live_agent = st.agents.get(&account).filter(|ag| !ag.client.is_closed()).cloned();
    let h = st.sessions.get_mut(key).ok_or_else(|| anyhow!("Codealong doesn't run that session."))?;
    if h.turn.as_ref().is_some_and(Claim::stop) {
        if let Some(t) = h.turn.as_ref() { handover::clear_active_idle_dispatch_for_turn(key, t); }
        let stopped_cut = h.recovering_cut.take();
        let at = now_ms();
        let cancel_id = next_note_id(h, stopped_cut.map_or(at, |old_cut| at.max(old_cut.saturating_add(1))));
        h.cut_off_shown = None;
        h.carry_on_aborted = false;
        h.cancel_gen = h.cancel_gen.wrapping_add(1);
        let queue_changed = queue::dispose_unwritten_prompt_locked(key, h, queue::UnwrittenDisposition::ReturnAll).0;
        h.not_cut_off = Some(h.not_cut_off.map_or(at, |was| was.max(at)));
        if stopped_cut.is_some() { h.unflushed_pause = Some((cancel_id, at)); }
        let asked = live_agent.filter(|_| h.autonomous_busy || !h.permissions.is_empty()).map(|ag| {
            h.cancelling += 1;
            CancelAsked { ag, id: h.id.clone(), permissions: std::mem::take(&mut h.permissions), cancel_id, at }
        });
        h.autonomous_busy = false;
        h.set_phase(Phase::Idle);
        h.turn_author = None;
        (h.turn, h.prompt_id, h.pending_model, h.pending_effort, h.inherited_switch, h.succeeded_switch, h.after_prompt_switch, h.inherited_applying, h.turn_switch_err, h.dispatch_idle, h.since) = (None, None, None, None, (None, None), (None, None), None, false, None, false, at);
        let deferred_close = if asked.is_none() { release::claim_deferred_close(st, key, 0) } else { None };
        return Ok((asked, queue_changed, Some((cancel_id, TurnMark::Paused(at), stopped_cut.is_some())), deferred_close));
    }
    if !h.running && h.permissions.is_empty() {
        if let Some((cancel_id, at)) = h.unflushed_pause {
            return Ok((None, false, Some((cancel_id, TurnMark::Paused(at), true)), None));
        }
    }
    let Some(ag) = live_agent.filter(|_| h.running || !h.permissions.is_empty() || h.loaded) else {
        bail!("That session isn't running.");
    };
    // Claim::stop failed above, so `Claim::send()` already ran: leave any `starting_prompt` for
    // `run_turn_loop` to clear on write success or recover on write failure, and return only
    // prompts still waiting in `h.queue`.
    h.recovering_cut = None;
    h.turn_author = None;
    h.cancel_gen = h.cancel_gen.wrapping_add(1);
    let queue_changed = queue::return_waiting(h, queue::unread::Ended::Stopped).0;
    if let Some(turn) = h.turn.as_ref() { turn.mark_cancelled(); }
    h.autonomous_busy = false;
    let at = now_ms();
    let cancel_id = next_note_id(h, at);
    h.not_cut_off = Some(h.not_cut_off.map_or(at, |was| was.max(at)));
    h.cancelling += 1;
    Ok((Some(CancelAsked { ag, id: h.id.clone(), permissions: std::mem::take(&mut h.permissions), cancel_id, at }), queue_changed, None, None))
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

/// The reply streaming in a session, if it's running.
pub fn stream(key: &str) -> Option<Stream> {
    let st = state();
    let h = st.sessions.get(key).filter(|h| h.running)?;
    Some(Stream { key: key.to_string(), text: h.text.clone(), tool: h.tool.clone() })
}

/// Lays what the process knows over a session read from its records.
#[cfg(test)]
pub fn overlay(s: &mut Session, seen_at: i64) {
    overlay_at(s, seen_at, now_ms());
}

/// Like `overlay`, using the timestamp `scan_started` when the caller began reading harness
/// records so an older Idle snapshot never clears newer ACP autonomous-turn activity.
#[cfg(test)]
pub fn overlay_at(s: &mut Session, seen_at: i64, scan_started: i64) { overlay_at_defer_wake(s, seen_at, scan_started, false, &mut OverlayWakes::default()); }

/// Like `overlay_at`, collecting post-overlay idle wakes in `wakes` for board publish.
/// `asks_first` comes from the engine's in-memory bot/run tables so board builds never read
/// `bots.json` / `schedule-runs.json` from disk under the ACP state lock.
pub(crate) fn overlay_at_defer_wake(s: &mut Session, seen_at: i64, scan_started: i64, asks_first: bool, wakes: &mut OverlayWakes) {
    let bg_waiting = s.left_running();
    let harness_busy = (s.status == crate::model::Status::Working || s.turn_open) && !bg_waiting;
    let retry_cut_adapter_pid = {
        let st = state();
        st.sessions.get(&s.key).filter(|h| h.loaded && h.cut_off.is_some()).and_then(|h| st.agents.get(&h.account).filter(|a| !a.client.is_closed()).map(|a| a.client.pid()))
    };
    let adapter_owned_worker = retry_cut_adapter_pid.is_some_and(|ap| s.pid.is_some_and(|pid| pid == ap || started_by_adapter(pid, &[ap], crate::procs::parent_and_name)));
    let retire_account = {
        let mut st = state();
        let Some(account) = st.sessions.get(&s.key).map(|h| h.account.clone()) else { return };
        let adapter_handed_out = st.agents.get(&account).is_some_and(|a| a.client.is_handed_out());
        let is_alive = st.sessions.get(&s.key).is_some_and(|h| h.loaded && h.cut_off.is_none()) && alive(&st, &account);
        let held_by_adapter = st.sessions.get(&s.key).is_some_and(|h| h.held && h.cut_off.is_none()) && st.agents.get(&account).is_some_and(|a| a.client.is_writable() || a.client.is_handed_out());
        // Not for an archived one: most are, and the board carries them all.
        let unheld = !s.archived && !s.live && st.sessions.get(&s.key).is_some_and(|h| !h.loaded);
        let offered = unheld.then(|| st.offered.get(&account).cloned()).flatten();
        let account_home = st.agents.get(&account).and_then(|a| a.who.as_ref().map(|(_, p)| p.clone())).or_else(|| offered.as_ref().map(|o| o.home.clone()));
        if modes::prompted(&mut st, s) { modes::write_soon(&s.key); }
        let picked = st.modes.get(&s.key).filter(|_| !asks_first).cloned();
        let h = st.sessions.get_mut(&s.key).unwrap();
        let was_bg = h.background_waiting;
        let mut became_idle = false;
        if (is_alive || held_by_adapter) && !h.in_prompt_turn() && h.permissions.is_empty() {
            if !adapter_handed_out { h.background_waiting = h.teardown != release::TearDown::Closing && bg_waiting; }
            if harness_busy {
                (h.autonomous_busy, h.autonomous_at) = (true, h.autonomous_at.max(scan_started));
            } else if !h.running && h.autonomous_busy && h.teardown != release::TearDown::Closing && !adapter_handed_out && scan_started >= h.autonomous_at {
                h.autonomous_busy = false;
                became_idle = true;
            }
        } else if !is_alive && !held_by_adapter {
            h.background_waiting = false;
            if h.autonomous_busy && h.teardown != release::TearDown::Closing { h.autonomous_busy = false; became_idle = true; }
        }
        if crate::board::went_on_by_itself(s, is_alive, h.since) { h.error = None; }
        h.sync_prompt_blocked(); apply_hosted_overlay(s, h, account_home.as_deref(), asks_first, is_alive, adapter_owned_worker && !harness_busy && !bg_waiting, seen_at);
        if let Some(offered) = offered { offered::overlay(&offered, s, asks_first); }
        if let Some(picked) = picked.filter(|_| !h.loaded) { modes::overlay(&picked, s, account_home.as_deref()); }
        if h.cut_off.is_some() { if let Some(shown) = s.cut_off { h.cut_off_shown = Some(shown); } }
        let close_pending = became_idle && h.close_after_turn && release::deferred_close_ready(h, 0);
        (became_idle || (was_bg && !h.background_waiting)).then_some((account, became_idle, close_pending))
    };
    if let Some((account, resume_idle, close_pending)) = retire_account {
        retire_if_stale(&account);
        wakes.record(account, resume_idle, close_pending.then(|| s.key.clone()));
    }
}

fn apply_hosted_overlay(s: &mut Session, h: &Hosted, account_home: Option<&Path>, asks_first: bool, alive: bool, clear_adapter_worker: bool, seen_at: i64) {
        s.hosted = true;
        s.accept_all = h.accept_all && !asks_first;
        // You're at it here, whatever started it: one taken on from a `claude -p` run included.
        s.headless = false;
        // Live, but with no pid of its own: the adapter's process serves all the account's hosted
        // sessions, and a session's pid is taken for its own (closing idle terminals, finding the
        // session a command runs in, which goes by the ID its harness gave the command instead:
        // caller.rs `hosted_above`).
        if alive {
            s.live = true;
            s.pid = None;
        } else if clear_adapter_worker {
            // An idle worker owned by our live adapter after a failed post-load `carry_on` (e.g.
            // Claude's registry entry) must not mask `cut_off` as if a separate terminal ran it.
            s.live = false;
            s.pid = None;
        }
        s.open_target = format!("s|{}|hosted", s.key);
        options::overlay(h, s, (!asks_first).then_some(account_home).flatten());
        queue::overlay(h, s);
        crate::board::apply_hosted_status(
            s,
            crate::board::HostedStatus {
                permission: h.permissions.first().map(|p| (p.asked_at, p.label.as_str())),
                asks_aside: slot::above().asks_aside(s.harness),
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

/// Text as Codealong sends it by itself, after the line that says so, for the tests: as the engine
/// answers it (`slot::Above`), which is how acp heads its own.
#[cfg(test)]
fn by_codealong(text: &str) -> String {
    slot::above().by_codealong(text)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Seeds a live stand-in adapter and hosted session with `autonomous_busy = true`, `queued`
    /// Codealong messages, and a parked idle dispatch so `engine::publish` tests can verify
    /// stale-review eviction runs before deferred idle wakes drain the queue.
    pub(crate) fn seed_parked_queue_for_publish_test(acct: &str, key: &str, id: &str, dir: &Path, log: &Path, queued: Vec<String>) {
        init(|_| {});
        let script = format!(
            r#"while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"method":"session/prompt"'*)
      printf 'PROMPT:%s\n' "$line" >> '{}'
      echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
      ;;
  esac
done"#,
            log.display(),
        );
        let _ag = stand_in(acct, &script, dir);
        let items = queued.into_iter().map(|t| queue::make_as(t, Some(QueueAuthor::Codealong))).collect();
        state().sessions.insert(
            key.to_string(),
            Hosted {
                account: acct.into(),
                id: id.into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                running: false,
                autonomous_busy: true,
                autonomous_at: 1_000,
                dispatch_idle: true,
                queue: items,
                ..Default::default()
            },
        );
        let cfg = test_account(acct, "claude");
        assert!(!handover::dispatch_idle_session(key, Some(true), Some(Box::new(move |_, _| Ok(cfg.clone())))));
        assert!(handover::has_waiting_idle_dispatch(key));
    }

    pub(crate) fn has_waiting_idle_dispatch(key: &str) -> bool {
        handover::has_waiting_idle_dispatch(key)
    }

    /// A bot's session is handed Codealong's own server as it starts or loads (`harness::BotTools`),
    /// which its agent runs for it; any other session, and a fork, none.
    #[test]
    fn a_bots_session_is_handed_its_own_tools_and_no_other_is() {
        let mut cmd = std::process::Command::new(crate::procs::posix_tool("sh"));
        cmd.args(["-c", "cat >/dev/null"]);
        let client = rpc::Client::spawn(cmd, rpc::Stderr::Tail, rpc::Wire::JsonRpc2, |_, _| {}).unwrap();
        let ag = Agent { account: "a".into(), who: None, packages: None, told: Some(client_capabilities()), client, caps: Mutex::new(Value::Null), leases: AtomicUsize::new(0) };
        let tools = codealong_model::bots::BotTools { bot: "b-sec".into(), n: 14, asks_first: false };
        let params = session_params(&ag, Path::new("/w"), None, Some(&tools));
        let server = &params["mcpServers"][0];
        assert_eq!((server["name"].clone(), server["args"].clone(), server["env"].clone()), (json!("codealong-bot"), json!(["bot", "mcp", "b-sec", "--n", "14"]), json!([])));
        assert!(server["command"].as_str().is_some_and(|c| !c.is_empty()));
        assert_eq!(params["mcpServers"].as_array().map(Vec::len), Some(1));
        assert_eq!(session_params(&ag, Path::new("/w"), Some("s1"), None)["mcpServers"], json!([]));
    }

    /// Every Claude Code session Codealong runs is opened so a Stop ends only its turn, leaving
    /// the agents it started in the background running (2026-12-08: a Stop while its turn was
    /// held for one ended it); another harness's sessions are opened as before. An adapter an
    /// earlier build told otherwise is stale, to be restarted once it's idle.
    #[test]
    fn a_claude_session_is_opened_so_a_stop_spares_its_background_agents() {
        let agent_of = |who: Option<Harness>, packages: Option<&str>, told: Option<Value>| {
            let mut cmd = std::process::Command::new(crate::procs::posix_tool("sh"));
            cmd.args(["-c", "cat >/dev/null"]);
            let client = rpc::Client::spawn(cmd, rpc::Stderr::Tail, rpc::Wire::JsonRpc2, |_, _| {}).unwrap();
            Agent { account: "a".into(), who: who.map(|h| (h, PathBuf::from("/h"))), packages: packages.map(String::from), told, client, caps: Mutex::new(Value::Null), leases: AtomicUsize::new(0) }
        };
        let claude = agent_of(Some(Harness::Claude), None, Some(start_mode::told_for(Some(Harness::Claude), false)));
        for params in [session_params(&claude, Path::new("/w"), None, None), session_params(&claude, Path::new("/w"), Some("s1"), None)] {
            assert_eq!(params["_meta"], json!({ "claudeCode": { "options": { "perTaskStopAffordance": true } } }));
        }
        assert!(!claude.caps_stale());
        assert!(agent_of(Some(Harness::Claude), None, Some(client_capabilities())).caps_stale(), "told by a build that opened sessions without it");
        // A fork from a message (`fork`) is opened with them too, beside where it forks.
        let mut fork = session_params(&claude, Path::new("/w"), Some("s1"), None);
        start_mode::add_meta(&mut fork, fork_point("msg_1"));
        assert_eq!((fork["_meta"]["claudeCode"]["options"]["perTaskStopAffordance"].clone(), fork["_meta"]["jetbrains"]["air"]["fork"]["messageId"].clone()), (json!(true), json!("msg_1")));

        let codex = agent_of(Some(Harness::Codex), None, Some(client_capabilities()));
        assert!(session_params(&codex, Path::new("/w"), None, None).get("_meta").is_none());
        let mut fork = session_params(&codex, Path::new("/w"), Some("s1"), None);
        start_mode::add_meta(&mut fork, fork_point("msg_1"));
        assert_eq!(fork["_meta"], fork_point("msg_1"));
        assert!(!codex.caps_stale(), "custom acp command without managed packages keeps plain capabilities");
        let stamp = package_stamp();
        let codex_managed = agent_of(Some(Harness::Codex), Some(&stamp), Some(start_mode::told_for(Some(Harness::Codex), true)));
        assert!(!codex_managed.caps_stale());
        assert!(agent_of(Some(Harness::Codex), Some(&stamp), Some(client_capabilities())).caps_stale(), "managed Codex adapter started without launch stamp is stale");
        assert_eq!(start_mode::told_for(None, false), client_capabilities());
    }

    impl std::fmt::Debug for AgentLease {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "AgentLease({})", self.0.account)
        }
    }

    pub(crate) fn wait_until(what: &str, secs: u64, f: impl Fn() -> bool) {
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
        let asked = |at: i64| Permission { rpc: json!(1), tool_call: "t".into(), label: "Run ls".into(), input: None, options: Vec::new(), plan: false, answering: false, asked_at: at, form: None, link: None };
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
        state().sessions.insert(key.clone(), Hosted { account: "test-modes".into(), id: "s1".into(), cwd: "/w".into(), loaded: true, options: claude_modes("auto"), ..Default::default() });
        let mut s = crate::fixtures::session(&key);
        s.mode = slot::above().mode(Harness::Claude, "default");
        overlay(&mut s, 0);
        let said = |m: &SessionMode| (m.id.clone(), m.label.clone(), m.kind);
        assert_eq!(s.mode.as_ref().map(said), Some(("auto".into(), "Auto".into(), ModeKind::Auto)));
        assert_eq!(s.modes.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["default", "acceptEdits", "plan", "auto", "bypassPermissions"]);
        assert_eq!(said(&s.modes[0]), ("default".into(), "Manual".into(), ModeKind::Asks));
        state().sessions.remove(&key);

        let key = key_of(Harness::Codex, "test-modes", "s2");
        let options = json!([{ "id": "mode", "category": "mode", "currentValue": "read-only", "options": [{ "value": "read-only", "name": "Read Only", "description": "Reads, and asks before it changes anything" }] }]);
        state().sessions.insert(key.clone(), Hosted { account: "test-modes".into(), id: "s2".into(), cwd: "/w".into(), loaded: true, options, ..Default::default() });
        let mut s = crate::model::Session { harness: Harness::Codex, ..crate::fixtures::session(&key) };
        overlay(&mut s, 0);
        assert_eq!(s.mode.as_ref().map(said), Some(("read-only".into(), "Read Only".into(), ModeKind::ReadOnly)));
        state().sessions.remove(&key);

        let key = key_of(Harness::Codex, "test-modes", "s3");
        let options = json!([{ "id": "mode", "category": "mode", "currentValue": "agent", "options": [{ "value": "agent", "name": "Agent", "description": "Edits files here" }] }]);
        state().sessions.insert(key.clone(), Hosted { account: "test-modes".into(), id: "s3".into(), cwd: "/w".into(), loaded: true, options, ..Default::default() });
        let mut s = crate::model::Session { harness: Harness::Codex, ..crate::fixtures::session(&key) };
        overlay(&mut s, 0);
        assert_eq!(s.mode, Some(SessionMode::new(ModeKind::Other, "Agent", "Edits files here").with_id("agent")));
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

    /// A turn of Codealong's that failed (its connection lost) and that the agent then went on
    /// from by itself, its background tasks' notifications carrying the work on, is behind it:
    /// once the agent's own turn ends, the session is where that turn left it, not that error
    /// (2026-12-14, a session that landed its work an hour after the failure showed Error).
    #[test]
    fn a_failed_turn_the_agent_went_on_from_by_itself_is_behind_it() {
        init(|_| {});
        let dir = store::test_dir("acp-went-on");
        let account = "test-adapter-went-on";
        let key = key_of(Harness::Claude, account, "s1");
        let failed = "Internal error: API Error: Can't reach the API server";
        state().sessions.insert(key.clone(), Hosted { account: account.into(), id: "s1".into(), cwd: "/w".into(), loaded: true, since: 5_000, error: Some(failed.into()), ..Default::default() });
        stand_in(account, r#"while IFS= read -r line; do :; done"#, &dir);
        let shown = |s: Session| {
            let mut s = s;
            overlay(&mut s, 0);
            (s.status, s.excerpt)
        };
        let records = |status, at| Session { status, status_since: Some(at), last_activity: at, excerpt: Some("Landed".into()), ..crate::fixtures::session(&key) };
        // What the records said of the failed turn, read after it ended, leaves its error.
        assert_eq!(shown(records(Status::Working, 4_500)), (Status::Error, Some(failed.into())));
        assert_eq!(shown(records(Status::Unread, 4_900)), (Status::Error, Some(failed.into())));
        // The agent's own turn after it, and then its end.
        assert_eq!(shown(records(Status::Working, 6_000)).0, Status::Working);
        assert_eq!(shown(records(Status::Unread, 9_000)), (Status::Unread, Some("Landed".into())));
        assert_eq!(state().sessions[&key].error, None);
        // A turn that left a command running waits on it by its row, whichever of the turn's end
        // and its records' last word came later, the stop it's to be carried on from kept.
        for at in [4_900, 5_100] {
            state().sessions.get_mut(&key).unwrap().error = Some(failed.into());
            let lost = crate::model::ConnectionLost { at: 4_900, continues: true };
            let mut s = Session { background: Some("npm run build".into()), connection_lost: Some(lost.clone()), api_error: Some(crate::model::ApiError { at: 4_900, said: "Can't reach the API server".into() }), ..records(Status::Working, at) };
            overlay(&mut s, 0);
            assert_eq!((s.status, s.connection_lost), (Status::Working, Some(lost)), "{at}");
        }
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
        let perm = Permission { rpc: json!("f1"), tool_call: "call-1".into(), label: "Asks you · Consolidate".into(), input: None, options: Vec::new(), plan: false, answering: false, asked_at: 1_500, form: None, link: None };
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
        assert!(!codealong_core::board::cut_off_here(&s));
        let board = crate::model::Board { lanes: vec![crate::fixtures::lane("/w", vec![s])], ..Default::default() };
        assert!(crate::reconnect::Continuer::default().due(&board, now, true).is_empty());

        // A second turn started inside 5 minutes (e.g. resumed in a terminal 1 minute later) keeps
        // its genuine cut-off.
        let mut later = Session { live: false, status: Status::Error, last_prompt_at: paused_at + 60_000, turn_started_at: Some(paused_at + 60_000), last_activity: now - 1_000, cut_off: Some(now - 1_000), ..crate::fixtures::session(&key) };
        overlay(&mut later, now - 200_000);
        assert_eq!((later.cut_off, later.status), (Some(now - 1_000), Status::Error));
        assert!(codealong_core::board::cut_off_here(&later));

        // A Codex `task_started` after the pause that did not advance `last_prompt_at` also keeps
        // its genuine cut-off.
        let mut new_task = Session { live: false, status: Status::Error, last_prompt_at: began + 500, turn_started_at: Some(paused_at + 30_000), last_activity: now - 1_000, cut_off: Some(now - 1_000), ..crate::fixtures::session(&key) };
        overlay(&mut new_task, now - 200_000);
        assert_eq!((new_task.cut_off, new_task.status), (Some(now - 1_000), Status::Error));
        assert!(codealong_core::board::cut_off_here(&new_task));

        // A session whose previous turn ended cleanly (`not_cut_off: None`, e.g. Codex `steer`
        // `startedNewTurn`) keeps its cut-off.
        state().sessions.get_mut(&key).unwrap().not_cut_off = None;
        let mut steered = Session { live: false, status: Status::Error, last_prompt_at: began, turn_started_at: Some(began), last_activity: now - 1_000, cut_off: Some(now - 1_000), ..crate::fixtures::session(&key) };
        overlay(&mut steered, now - 200_000);
        assert_eq!((steered.cut_off, steered.status), (Some(now - 1_000), Status::Error));
        assert!(codealong_core::board::cut_off_here(&steered));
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

        let acct = AccountCfg { name: account.into(), harness: "codex".into(), home: "/h".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let open = crate::codex::ThreadInfo { id: "legacy1".into(), cwd: "/w".into(), last_ts: boot1 - 30_000, turn_open: true, turn_started_at: Some(boot1 - 60_000), last_prompt_at: Some(boot1 - 60_000), ..Default::default() };
        let mut s = crate::codex::session::codex_session(&acct, &open, None, None, Some(false), false, boot1 - 120_000, boot1, None).unwrap();
        assert!(s.cut_off.is_some());
        overlay(&mut s, boot1 - 120_000);
        assert_eq!(s.cut_off, None, "legacy paused rollout must not auto-carry-on after upgrade");
        assert!(!codealong_core::board::cut_off_here(&s));

        // Conflicting old entry (`turn: 1000, paused_turn: 2000`) also suppresses carry-on.
        let mut sb = crate::codex::session::codex_session(&acct, &crate::codex::ThreadInfo { id: "both_paused".into(), ..open.clone() }, None, None, Some(false), false, boot1 - 120_000, boot1, None).unwrap();
        overlay(&mut sb, boot1 - 120_000);
        assert_eq!(sb.cut_off, None, "newer paused_turn must beat stale older turn on load");
        assert!(!codealong_core::board::cut_off_here(&sb));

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
        assert!(codealong_core::board::cut_off_here(&s2));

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
        let adopter = std::thread::spawn(move || adopt_inner(&a1, "s-stop-send", Path::new("/w"), "First prompt", None, None, None, Some(path1)));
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
        let mut cmd = stand_in_sh(&script);
        cmd.arg(dir.join("heard"));
        let ag = connect_as(account, Some((Harness::Antigravity, app_home.clone())), None, cmd, std::fs::File::create(dir.join("log")).unwrap()).unwrap();
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {}, "close": {} } });
        state().agents.insert(account.into(), ag);

        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "antigravity", "home": app_home.to_string_lossy() })).unwrap();
        let adopter = std::thread::spawn(move || adopt_status(&a, "s-sm-err", Path::new("/w"), "Run", None, None, None));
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
        let mut cmd = stand_in_sh(&script);
        cmd.arg(dir.join("heard"));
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
        let key = adopt_inner(&a, "s-rt", Path::new("/w"), "", None, None, None, Some(hosted_path.clone())).unwrap();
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
        let adopter = std::thread::spawn(move || adopt_inner(&a_bg, "s-stop-adopt", Path::new("/w"), "Initial prompt", None, None, None, Some(path_bg)));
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
        let perm = Permission { rpc: json!("f-wait"), tool_call: "t1".into(), label: crate::board::asks_you("Pick"), input: None, options: Vec::new(), plan: false, answering: false, asked_at: 2_500, form: None, link: None };
        state().sessions.insert(key.clone(), Hosted { account: account.into(), id: "s-wait".into(), cwd: "/w".into(), loaded: true, running: false, since: 1_000, permissions: vec![perm], ..Default::default() });
        stand_in(account, script, &dir);

        let acct = AccountCfg { name: account.into(), harness: "claude".into(), home: "/h".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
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
        let perm = Permission { rpc: json!(1), tool_call: "t1".into(), label: "Run".into(), input: None, options: Vec::new(), plan: false, answering: false, asked_at: 100, form: None, link: None };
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

        let acct = AccountCfg { name: account.into(), harness: "codex".into(), home: "/h".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let open = crate::codex::ThreadInfo { id: "c-steer".into(), cwd: "/w".into(), last_ts: steered_start + 1_000, turn_open: true, turn_started_at: Some(steered_start), last_prompt_at: Some(prior_end - 5_000), ..Default::default() };
        let mut s = crate::codex::session::codex_session(&acct, &open, None, None, Some(false), false, prior_end - 20_000, paused_at + 1_000, None).unwrap();
        assert!(s.cut_off.is_some());
        overlay(&mut s, prior_end - 20_000);
        assert_eq!(s.cut_off, None, "cancelled steered turn must not auto-carry-on after adapter exit");
        assert!(!codealong_core::board::cut_off_here(&s));

        // Simulate a server restart reloading from `hosted.json`.
        let reloaded = load_remembered_in(&hosted_path, paused_at + 2_000).into_iter().find(|r| r.id == "c-steer").unwrap().into_hosted(paused_at + 2_000);
        assert_eq!((reloaded.cut_off, reloaded.not_cut_off), (None, Some(paused_at)));
        state().sessions.insert(key.clone(), reloaded);

        let mut after_restart = crate::codex::session::codex_session(&acct, &open, None, None, Some(false), false, prior_end - 20_000, paused_at + 2_000, None).unwrap();
        overlay(&mut after_restart, prior_end - 20_000);
        assert_eq!(after_restart.cut_off, None, "restart must keep suppressing the cancelled steered turn");
        assert!(!codealong_core::board::cut_off_here(&after_restart));

        // A later genuine turn started after the cancellation keeps its cut-off.
        let later_turn = crate::codex::ThreadInfo { turn_started_at: Some(paused_at + 10_000), last_prompt_at: Some(paused_at + 10_000), last_ts: paused_at + 15_000, ..open };
        let mut later = crate::codex::session::codex_session(&acct, &later_turn, None, None, Some(false), false, prior_end - 20_000, paused_at + 20_000, None).unwrap();
        overlay(&mut later, prior_end - 20_000);
        assert!(later.cut_off.is_some(), "a genuine later turn must preserve its cut-off");
        assert!(codealong_core::board::cut_off_here(&later));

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

        let _ = cancel_finish(&key, Some(asked), None);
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
        assert!(!codealong_core::board::cut_off_here(&s));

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
        let perm = |id: &str| Permission { rpc: json!(id), tool_call: id.into(), label: "Run".into(), input: None, options: Vec::new(), plan: false, answering: false, asked_at: began + 1, form: None, link: None };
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
        super::install::REAL_ADAPTERS.store(true, Ordering::SeqCst);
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
        super::install::REAL_ADAPTERS.store(true, Ordering::SeqCst);
        let mut parts = key.splitn(3, ':').skip(1);
        let (account, id) = (parts.next().unwrap(), parts.next().unwrap());
        let cfg = config::current().unwrap();
        let a = cfg.accounts.iter().find(|x| x.name == account).expect("an account by that name").clone();
        init(|_| {});
        let through = std::env::var("CODEALONG_TEST_ACP_THROUGH").ok();
        let copy = fork(&a, id, Path::new(&dir), "Which word did I ask you to remember? Answer with the word alone, in lowercase.", through.as_deref(), None, |_| {}).unwrap();
        println!("{copy}");
        wait_until("the copy's turn to end", 240, || !state().sessions[&copy].running);
        assert!(state().sessions[&copy].error.is_none(), "{:?}", state().sessions[&copy].error);
    }

    /// Against a real harness: `CODEALONG_TEST_EDIT=<key of a session of your own>
    /// CODEALONG_TEST_EDIT_CURSOR=<a prompt's cursor, from codealong session transcript>
    /// CODEALONG_TEST_ACP_DIR=<its folder> cargo test forks_from_a_prompt -- --ignored
    /// --nocapture`. Does what Fork from here does (`Adapter::fork_from`) on a question only the
    /// conversation before that prompt answers, and waits for a copy Codealong runs to answer.
    /// The copy is a real session: archive it after.
    #[test]
    #[ignore]
    fn forks_from_a_prompt() {
        let (Ok(key), Ok(cursor), Ok(dir)) = (std::env::var("CODEALONG_TEST_EDIT"), std::env::var("CODEALONG_TEST_EDIT_CURSOR"), std::env::var("CODEALONG_TEST_ACP_DIR")) else { return };
        super::install::REAL_ADAPTERS.store(true, Ordering::SeqCst);
        let mut parts = key.splitn(3, ':');
        let (harness, account, id) = (Harness::from_config(parts.next().unwrap()), parts.next().unwrap(), parts.next().unwrap());
        let cfg = config::current().unwrap();
        let a = cfg.accounts.iter().find(|x| x.name == account).expect("an account by that name").clone();
        init(|_| {});
        let s = crate::model::Session::new(harness, account, id);
        let prompt = std::env::var("CODEALONG_TEST_EDIT_PROMPT").unwrap_or_else(|_| "What was the last thing I asked you before this? Answer in one short sentence.".into());
        let copy = crate::harness::adapter(harness).fork_from(&crate::harness::Ctx::of(&a), &s, Path::new(&dir), crate::api::ForkPoint::Before { cursor: cursor.parse().unwrap() }, &prompt, None).unwrap().expect("the copy's key");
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
        super::install::REAL_ADAPTERS.store(true, Ordering::SeqCst);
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
        super::install::REAL_ADAPTERS.store(true, Ordering::SeqCst);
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
        let mut cmd = stand_in_sh(&script);
        cmd.arg(&heard);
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

    /// Minimal `AccountCfg` for ACP tests (with optional custom `acp` shell command).
    pub(super) fn test_account(name: &str, harness: &str) -> AccountCfg {
        serde_json::from_value(json!({ "name": name, "harness": harness, "home": "/h" })).unwrap()
    }

    pub(super) fn test_account_with_acp(name: &str, harness: &str, acp_cmd: &str) -> AccountCfg {
        serde_json::from_value(json!({ "name": name, "harness": harness, "home": "/h", "acp": acp_cmd })).unwrap()
    }

    /// Removes `account`'s adapter and `key`'s session from `state()`, releasing the `state()`
    /// mutex BEFORE calling `client.abort()` so child shutdown never stalls unrelated ACP tests.
    pub(crate) fn cleanup_session(account: &str, key: &str, dir: &Path) {
        let ag = {
            let mut st = state();
            st.sessions.remove(key);
            st.modes.remove(key);
            st.agents.remove(account)
        };
        if let Some(ag) = ag {
            ag.client.abort();
        }
        handover::clear_active_idle_dispatch(key);
        remember::clear_unflushed_queue(key);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// What a stand-in agent hears as a session of `a`'s starts with `model` asked for and no
    /// prompt, for a harness's own test of what its sessions start on (`Acp::start_model`). It
    /// answers `session/new` with `options` and each `session/set_config_option` with `after`.
    /// `dir`, which it keeps what it hears in, is gone after.
    pub(crate) fn heard_as_it_starts(a: &AccountCfg, model: Option<&str>, options: &Value, after: &Value, dir: &Path) -> Vec<String> {
        init(|_| {});
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join("options"), options.to_string()).unwrap();
        std::fs::write(dir.join("after"), after.to_string()).unwrap();
        let script = format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/new"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"sessionId\":\"s-start\",\"configOptions\":$(cat '{}')}}}}";; *'"method":"session/set_config_option"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":$(cat '{}')}}}}";; esac; done"#,
            dir.join("options").display(),
            dir.join("after").display(),
        );
        stand_in(&a.name, &script, dir);
        let key = start_inner(a, dir, "", model, None, None, Some(dir.join("hosted.json"))).unwrap();
        let said = heard(dir);
        cleanup_session(&a.name, &key, dir);
        said
    }

    /// A stand-in adapter made `account`'s, as `stand_in`, with the sessions `keys` loaded on it,
    /// for a test outside acp of what goes by the adapter a session runs in. Its process id.
    /// `cleanup_session` takes each away.
    pub(crate) fn hosting(account: &str, keys: &[&str], script: &str, dir: &Path) -> u32 {
        init(|_| {});
        let ag = stand_in(account, script, dir);
        for key in keys {
            let id = key.rsplit(':').next().unwrap_or(key);
            state().sessions.insert(key.to_string(), Hosted { account: account.into(), id: id.into(), cwd: "/w".into(), loaded: true, held: true, ..Default::default() });
        }
        ag.client.pid()
    }

    /// A stand-in adapter, made `account`'s process: `script` runs in sh with the file to keep
    /// each line it reads in as `$1`, `heard` in `dir`.
    pub(super) fn stand_in(account: &str, script: &str, dir: &Path) -> Arc<Agent> {
        let mut cmd = stand_in_sh(script);
        cmd.arg(dir.join("heard"));
        let ag = connect(account, cmd, std::fs::File::create(dir.join("log")).unwrap()).unwrap();
        state().agents.insert(account.into(), ag.clone());
        ag
    }

    /// `sh -c script sh`, as every stand-in adapter started through `connect` runs (the caller
    /// adds `$1`), ended once the test process is gone (`outlived_by`).
    pub(super) fn stand_in_sh(script: &str) -> Command {
        stand_in_sh_for(script, std::process::id())
    }

    fn stand_in_sh_for(script: &str, test: u32) -> Command {
        let mut cmd = Command::new(crate::procs::posix_tool("sh"));
        cmd.args(["-c", &outlived_by(script, test), "sh"]);
        cmd
    }

    /// `script` with a watchdog that kills the stand-in's process group once the process `test`
    /// has gone. A stand-in waiting on a gate file (`while [ ! -f gate ]; do sleep 0.02; done`)
    /// outlived its test whenever the test panicked, or wrote the gate and removed its folder
    /// before the stand-in looked: nothing drops an agent when the test binary exits. 29 of them
    /// were found still running on 2026-12-03, each starting `sleep` fifty times a second, some
    /// fifteen hours on. A stand-in started through `connect` leads a process group of its own
    /// (`rpc::Client::spawn_grouped`), the watchdog in it, so the group the watchdog kills is
    /// always the stand-in's, never the test's or cargo's. It leaves by itself once the stand-in
    /// has ended and been reaped, keeping the group alive half a second at most past that. On
    /// Windows a stand-in's Job ends with the test, and Git Bash's `kill` doesn't know its pids.
    ///
    /// `script` starts once the watchdog has its trap and is about to wait: `$( )` lasts until
    /// nothing holds its output, which the watchdog lets go of then. macOS's sh (bash 3.2) ignores
    /// a signal for a moment as it sets a trap for it, so the TERM of a stand-in that ended at once
    /// could be lost, and rpc.rs then waited out its whole grace on a group that never emptied (4
    /// of 8,650 ended as they started, and a test on `main`; 2026-12-30). One that comes after the
    /// trap and before the wait is heard only once the `sleep` is over.
    fn outlived_by(script: &str, test: u32) -> String {
        if crate::os::is_windows() {
            return script.to_string();
        }
        format!(
            "_ca_wd=$( ( trap 'kill $_ca_s 2>/dev/null; exit 0' TERM; while sleep 0.5 >/dev/null & _ca_s=$!; exec >/dev/null; wait $_ca_s; kill -0 {test} && kill -0 $$; do :; done; kill -0 {test} 2>/dev/null || kill -KILL -$$ ) </dev/null 2>/dev/null & echo $! )\ntrap 'kill \"$_ca_wd\" 2>/dev/null' EXIT\n{script}"
        )
    }

    /// A stand-in outlives no test: once the test's process has gone, the stand-in it started,
    /// waiting forever on a gate file, goes too, with everything it started.
    #[test]
    fn a_stand_in_ends_with_its_test() {
        if crate::os::is_windows() {
            return;
        }
        let dir = store::test_dir("acp-stand-in-outlived");
        let gate = dir.join("never");
        // Stands in for the test's own process, which a test can't end and go on.
        let mut test = Command::new(crate::procs::posix_tool("sleep")).arg("60").spawn().unwrap();
        let script = format!("( while [ ! -f '{gate}' ]; do sleep 0.02; done ) & while [ ! -f '{gate}' ]; do sleep 0.02; done", gate = gate.display());
        let mut cmd = stand_in_sh_for(&script, test.id());
        crate::os::procs::own_group(&mut cmd);
        // Nothing of the test's own: one left running would hold the output it's read through.
        cmd.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        let stand_in = Mutex::new(cmd.spawn().unwrap());
        let group = stand_in.lock().unwrap().id();
        // Ended whatever the test finds, so a failure doesn't leave one behind itself.
        struct Ends(u32);
        impl Drop for Ends {
            fn drop(&mut self) {
                let _ = crate::os::procs::signal_group(self.0, crate::os::procs::Signal::Kill);
            }
        }
        let _ends = Ends(group);
        let gone = || matches!(stand_in.lock().unwrap().try_wait(), Ok(Some(_))) && !crate::os::procs::group_alive(group);
        std::thread::sleep(Duration::from_secs(1));
        assert!(!gone(), "a stand-in whose test is still there carries on");
        test.kill().unwrap();
        test.wait().unwrap();
        wait_until("the stand-in to end with its test", 30, gone);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A stand-in that ends by itself takes its watchdog with it: nothing is left in its group.
    #[test]
    fn a_stand_in_that_ends_leaves_nothing() {
        if crate::os::is_windows() {
            return;
        }
        let mut cmd = stand_in_sh("read -r line");
        crate::os::procs::own_group(&mut cmd);
        let mut stand_in = cmd.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().unwrap();
        let group = stand_in.id();
        drop(stand_in.stdin.take());
        stand_in.wait().unwrap();
        wait_until("the watchdog to leave", 30, || !crate::os::procs::group_alive(group));
    }

    /// One that ends as soon as it has started leaves nothing either, before it's reaped: rpc.rs
    /// reaps an adapter only once its group is empty, and until then its watchdog finds it there.
    #[test]
    fn a_stand_in_that_ends_at_once_leaves_nothing() {
        if crate::os::is_windows() {
            return;
        }
        // The moment sh ignores a signal as it sets a trap for it (`outlived_by`), made long
        // enough for the stand-in to end in.
        let text = outlived_by("sleep 0.1", std::process::id());
        let slow = text.replacen("trap 'kill $_ca_s", "trap '' TERM; sleep 0.5; trap 'kill $_ca_s", 1);
        assert_ne!(slow, text, "the watchdog sets its trap some other way now");
        let mut cmd = Command::new(crate::procs::posix_tool("sh"));
        cmd.args(["-c", &slow, "sh"]).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        crate::os::procs::own_group(&mut cmd);
        let mut stand_in = crate::os::procs::spawn(&mut cmd).unwrap();
        let group = stand_in.id();
        wait_until("the watchdog to leave", 30, || {
            crate::os::procs::peek_child(group) == crate::os::procs::ChildState::Exited && crate::os::procs::other_group_members(group, &[group]) == Some(false)
        });
        stand_in.wait().unwrap();
    }

    /// Waits for `ag`, whose stand-in closes its stdin and then makes the file `closed`, to take no
    /// more. A write to it fails only once nothing holds the pipe, and other processes do for a
    /// moment after the stand-in has closed its own: its watchdog (`outlived_by`), and whatever
    /// another test is starting just then, each forked with it open. So it's written to until that
    /// fails: written to once, it now and then went on being writable for good (2026-12-16).
    pub(super) fn wait_until_unwritable(ag: &Agent, closed: &Path) {
        wait_until("the stand-in to close its stdin", 30, || closed.exists());
        wait_until("a write to the stand-in to fail", 30, || {
            let _ = ag.client.notify("ping", json!({}));
            !ag.client.is_writable()
        });
    }

    /// A stand-in's closed stdin shows once nothing else holds it, however late that is.
    #[test]
    fn a_closed_stdin_shows_once_nothing_holds_it() {
        if crate::os::is_windows() {
            return;
        }
        let acct = "test-closed-stdin-held-elsewhere";
        let dir = store::test_dir(acct);
        let (closed, gate) = (dir.join("closed"), dir.join("gate"));
        // Another process has the pipe (as 3) until the gate is there.
        let script = format!("exec 3<&0; ( while [ ! -f '{}' ]; do sleep 0.02; done ) & exec 0<&- 3<&-; : > '{}'; sleep 30", gate.display(), closed.display());
        let ag = stand_in(acct, &script, &dir);
        wait_until("the stand-in to close its stdin", 30, || closed.exists());
        let _ = ag.client.notify("ping", json!({}));
        assert!(ag.client.is_writable(), "one write goes in while another process holds the pipe");
        std::fs::write(&gate, "").unwrap();
        wait_until_unwritable(&ag, &closed);
        state().agents.remove(acct);
        drop(ag);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The lines a stand-in has read.
    pub(super) fn heard(dir: &Path) -> Vec<String> {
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
        assert_eq!(heard(&dir), [r#"{"id":1,"jsonrpc":"2.0","method":"_session/steering","params":{"prompt":[{"text":"Red","type":"text"}],"sessionId":"t1"}}"#]);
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
        let permission = |plan: bool, options: &str| Permission { rpc: json!(1), tool_call: "t".into(), label: PLAN.into(), input: None, options: offered(&json!({ "options": serde_json::from_str::<Value>(options).unwrap() })), plan, answering: false, asked_at: 0, form: None, link: None };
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
        let asked = Permission { rpc: json!("w1"), tool_call: "call-w1".into(), label: "Bash · `make deploy`".into(), input: None, options: vec![Offered { id: "ok".into(), kind: "allow_once".into(), name: "Yes".into() }], plan: false, answering: false, asked_at: 0, form: None, link: None };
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
        let asked = Permission { rpc: json!("w1"), tool_call: "call-w1".into(), label: "Run ls".into(), input: None, options: vec![Offered { id: "ok".into(), kind: "allow_once".into(), name: "Yes".into() }], plan: false, answering: false, asked_at: 0, form: None, link: None };
        state().sessions.insert(key.clone(), Hosted { account: account.into(), id: "s1".into(), cwd: "/w".into(), loaded: true, running: true, permissions: vec![asked], queue: vec![queue::make("And then?".into())], text: "Working".into(), ..Default::default() });
        let ag = stand_in(account, keeps, &stayed);
        let mut cmd = stand_in_sh(keeps);
        cmd.arg(let_go.join("heard"));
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
        let cmd = stand_in_sh(r#"read -r line; echo '{"jsonrpc":"2.0","id":1,"result":{}}'"#);
        let gone = connect(account, cmd, std::fs::File::create(dir.join("log")).unwrap()).unwrap();
        gone.initialize().unwrap();
        wait_until("it to leave", 10, || gone.client.is_closed());
        assert_eq!(keep_agent(account, gone.clone()).err().map(|e| e.to_string()).as_deref(), Some("test-adapter-stops-starting's agent stopped as it started."));
        assert!(running(account).unwrap().is_none());

        // One that was kept and has stopped since, with a session's turn running in it.
        let key = key_of(Harness::Codex, account, "s1");
        state().sessions.insert(key.clone(), Hosted { account: account.into(), id: "s1".into(), cwd: "/w".into(), loaded: true, running: true, queue: vec![queue::make("And then?".into())], ..Default::default() });
        state().agents.insert(account.into(), gone.clone());
        assert!(running(account).unwrap().is_none());
        assert!(!state().agents.contains_key(account));
        let h = state().sessions[&key].clone();
        assert_eq!((h.loaded, h.running, h.queue.len(), h.error.as_deref()), (false, false, 0, Some("Its agent stopped.")));
        // The next one is kept, and the old one's end, heard late, leaves it alone.
        state().agents.insert(account.into(), gone.clone());
        let keeps = r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; done"#;
        let mut cmd = stand_in_sh(keeps);
        cmd.arg(dir.join("heard"));
        let next = connect(account, cmd, std::fs::File::create(dir.join("log2")).unwrap()).unwrap();
        assert!(Arc::ptr_eq(&keep_agent(account, next.clone()).unwrap().0, &next));
        stopped(account, &gone.client);
        assert!(running(account).unwrap().is_some_and(|a| Arc::ptr_eq(&a.0, &next)));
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
        assert_eq!((h.loaded, h.held, h.teardown.is_active(), h.running), (false, true, false, false));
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
    fn a_test_never_starts_a_harness_command_line() {
        // A made-up account with no stand-in: on this Mac `agy acp` ran for two (2026-12-03, 12-04).
        let ag: AccountCfg = serde_json::from_value(json!({ "name": "test-no-real-agy", "harness": "antigravity", "home": "/nonexistent-codealong-test/.gemini/antigravity" })).unwrap();
        let e = agent(&ag).err().expect("a test started test-no-real-agy's own agy").to_string();
        assert!(e.contains("A test doesn't start test-no-real-agy's own command line"), "{e}");
        assert!(!state().agents.contains_key("test-no-real-agy"));
        let mut own = ag.clone();
        own.acp = Some("my-agent --acp".into());
        assert!(!runs_a_harness_cli_in_tests(&own, false), "an account's own adapter command is the test's to give");
        assert!(!runs_a_harness_cli_in_tests(&ag, true), "managed packages are gated by TEST_INSTALLED");
        // The opt-in tests that run a real account (`acp_runs_a_session`…) let it start; checked
        // without setting `REAL_ADAPTERS`, which would let every test running alongside through.
        assert!(super::install::refuses_a_harness_cli(&ag, false, false));
        assert!(!super::install::refuses_a_harness_cli(&ag, false, true));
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
        state().sessions.insert(key.clone(), Hosted { account: "test-ag-overlay".into(), id: "s1".into(), cwd: "/w".into(), loaded: true, options: ag_options("gemini-4-neon", Some("xhigh"), "auto"), ..Default::default() });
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

    /// codex-acp 2.14.1 announces an MCP tool's call with its title and arguments, and then asks to
    /// approve it with only the call's id: the card reads what the announcement said, as long as
    /// the call is under way, and what the request says itself comes first.
    #[test]
    fn on_permission_fills_a_call_asked_by_its_id_from_its_announcement() {
        let dir = store::test_dir("acp-mcp-perm");
        let account = "test-adapter-mcp-perm";
        let key = key_of(Harness::Codex, account, "s1");
        state().sessions.insert(key.clone(), Hosted { account: account.into(), id: "s1".into(), cwd: "/w".into(), loaded: true, running: true, ..Default::default() });
        let ag = stand_in(account, "while IFS= read -r _; do :; done", &dir);
        let link = ag.client.link();
        let input = json!({ "server": "kestrel", "tool": "eval", "arguments": { "code": "1 + 1", "title": "Add" } });
        let update = |kind: &str, status: &str| {
            let call = json!({ "sessionUpdate": kind, "toolCallId": "call_mcp", "title": "kestrel: eval", "kind": "execute", "status": status, "rawInput": input });
            json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": "s1", "update": call } })
        };
        let ask = |id: &str, call: Value| {
            let options = json!([{ "optionId": "approved", "name": "Allow", "kind": "allow_once" }, { "optionId": "decline", "name": "Deny", "kind": "reject_once" }]);
            json!({ "jsonrpc": "2.0", "id": id, "method": "session/request_permission", "params": { "sessionId": "s1", "toolCall": call, "options": options } })
        };
        let by_id = json!({ "toolCallId": "call_mcp", "kind": "execute", "status": "pending" });

        hear(account, &link, &update("tool_call", "in_progress"));
        hear(account, &link, &ask("1", by_id.clone()));
        let p = pending(&key).expect("pending permission");
        assert_eq!((p.id.as_str(), p.label.as_str()), ("call_mcp", "kestrel: eval"));
        assert_eq!(p.input, Some(serde_json::to_string_pretty(&input).unwrap()));

        // What the request says of its call itself is what's shown.
        state().sessions.get_mut(&key).unwrap().permissions.clear();
        hear(account, &link, &ask("2", json!({ "toolCallId": "call_mcp", "title": "Run kestrel?", "rawInput": { "command": "eval" } })));
        let p = pending(&key).unwrap();
        assert_eq!((p.label.as_str(), p.input.as_deref()), ("Run kestrel?", Some("eval")));

        // Once the call is over it's let go: a request about it reads as one about a call unknown.
        state().sessions.get_mut(&key).unwrap().permissions.clear();
        hear(account, &link, &update("tool_call_update", "completed"));
        hear(account, &link, &ask("3", by_id));
        let p = pending(&key).unwrap();
        assert_eq!((p.label.as_str(), p.input.as_deref()), ("A tool call", None));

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
        let mut cmd = stand_in_sh(r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; done"#);
        cmd.arg(dir.join("heard"));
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

    /// `agy acp` picks every session up on its default level (2026-12-13: a session on
    /// `gemini-4-neon-xhigh` went on with `-high` once its server's restart had it picked up
    /// again), so a send to one that isn't loaded puts it back on the model and level its latest
    /// turn ran on before the prompt goes. One picked up on that already, or on a model asked for,
    /// is left so, and a switch asked for while it was out comes after.
    #[test]
    fn a_picked_up_antigravity_session_goes_back_on_its_level_before_the_prompt() {
        init(|_| {});
        let account = "test-agy-resumed-level";
        let dir = store::test_dir("acp-agy-resumed-level");
        let app_home = dir.join("antigravity");
        let cli_home = dir.join("antigravity-cli");
        std::fs::create_dir_all(&app_home).unwrap();
        let listed = |level: &str| {
            json!([
                { "id": "model", "category": "model", "currentValue": "gemini-4-neon", "options": [{ "value": "gemini-4-neon" }, { "value": "gemini-pro-orchestrator-neon" }] },
                { "id": "thought_level", "category": "thought_level", "currentValue": level, "options": [{ "value": "high" }, { "value": "xhigh" }] },
                { "id": "mode", "category": "mode", "currentValue": "default", "options": [{ "value": "default" }] },
            ])
        };
        std::fs::write(dir.join("high"), listed("high").to_string()).unwrap();
        std::fs::write(dir.join("xhigh"), listed("xhigh").to_string()).unwrap();
        // A model without levels lists none.
        let levelless = json!([
            { "id": "model", "category": "model", "currentValue": "gemini-pro-orchestrator-neon", "options": [{ "value": "gemini-4-neon" }, { "value": "gemini-pro-orchestrator-neon" }] },
            { "id": "mode", "category": "mode", "currentValue": "default", "options": [{ "value": "default" }] },
        ]);
        std::fs::write(dir.join("levelless"), levelless.to_string()).unwrap();
        let answer = |file: &str| format!(r#"echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":$(cat '{}')}}}}""#, dir.join(file).display());
        // It picks each session up on high, whatever it ran on.
        let script = [
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{"id":\([0-9]*\),.*/\1/p'); case "$line" in"#.to_string(),
            format!(r#"*'"method":"session/resume"'*) {};;"#, answer("high")),
            format!(r#"*'"configId":"thought_level"'*'"value":"xhigh"'*) {};;"#, answer("xhigh")),
            format!(r#"*'"configId":"thought_level"'*'"value":"high"'*) {};;"#, answer("high")),
            format!(r#"*'"configId":"model"'*'"value":"gemini-pro-orchestrator-neon"'*) {};;"#, answer("levelless")),
            r#"*'"method":"session/prompt"'*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"stopReason\":\"end_turn\"}}";; esac; done"#.to_string(),
        ]
        .join(" ");
        let mut cmd = stand_in_sh(&script);
        cmd.arg(dir.join("heard"));
        let ag = connect_as(account, Some((Harness::Antigravity, app_home.clone())), None, cmd, std::fs::File::create(dir.join("log")).unwrap()).unwrap();
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {}, "close": {} } });
        state().agents.insert(account.into(), ag);
        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "antigravity", "home": app_home.to_string_lossy() })).unwrap();
        let cwd = dir.to_string_lossy().into_owned();
        let said = || {
            heard(&dir)
                .iter()
                .map(|l| {
                    let v: Value = serde_json::from_str(l).unwrap();
                    let p = &v["params"];
                    let what = [&p["sessionId"], &p["configId"], &p["value"], &p["prompt"][0]["text"]].iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(" ");
                    format!("{} {what}", v["method"].as_str().unwrap_or(""))
                })
                .collect::<Vec<_>>()
        };
        let model_of = |key: &str| {
            let mut s = Session { harness: Harness::Antigravity, ..crate::fixtures::session(key) };
            overlay(&mut s, 0);
            s.model
        };
        let mut keys = Vec::new();
        let mut out = |id: &str, ran_on: &str| {
            crate::antigravity::record_turn_model(&cli_home, id, ran_on);
            let key = key_of(Harness::Antigravity, account, id);
            state().sessions.insert(key.clone(), Hosted { account: account.into(), id: id.into(), cwd: cwd.clone(), ..Default::default() });
            keys.push(key.clone());
            key
        };

        // Its latest turn ran on xhigh: it goes back on xhigh before the prompt.
        let key = out("s1", "gemini-4-neon-xhigh");
        assert_eq!(send(&a, &key, "First", None).unwrap().message, "Sent.");
        wait_until("the first turn to end", 10, || state().sessions[&key].loaded && !state().sessions[&key].running);
        assert_eq!(said(), ["session/resume s1", "session/set_config_option s1 thought_level xhigh", "session/prompt s1 First"]);
        assert_eq!(model_of(&key).as_deref(), Some("gemini-4-neon-xhigh"));

        // Its latest turn ran on high, which it's picked up on: nothing to set.
        let key = out("s2", "gemini-4-neon-high");
        assert_eq!(send(&a, &key, "Second", None).unwrap().message, "Sent.");
        wait_until("the second turn to end", 10, || state().sessions[&key].loaded && !state().sessions[&key].running);
        assert_eq!(said()[3..], ["session/resume s2", "session/prompt s2 Second"]);

        // A switch to high asked for while it was out comes after it goes back on xhigh.
        let key = out("s3", "gemini-4-neon-xhigh");
        set(&key, |h| h.pending_model = Some("gemini-4-neon-high".into()));
        assert_eq!(send(&a, &key, "Third", None).unwrap().message, "Sent.");
        wait_until("the third turn to end", 10, || state().sessions[&key].loaded && !state().sessions[&key].running);
        assert_eq!(said()[5..], ["session/resume s3", "session/set_config_option s3 thought_level xhigh", "session/set_config_option s3 thought_level high", "session/prompt s3 Third"]);
        assert_eq!(model_of(&key).as_deref(), Some("gemini-4-neon-high"));

        // Back on a model without levels, it's on that alone: the options it was picked up with,
        // older, don't bring their level back.
        let key = out("s5", "gemini-pro-orchestrator-neon");
        assert_eq!(send(&a, &key, "Fourth", None).unwrap().message, "Sent.");
        wait_until("the fourth turn to end", 10, || state().sessions[&key].loaded && !state().sessions[&key].running);
        assert_eq!(said()[9..], ["session/resume s5", "session/set_config_option s5 model gemini-pro-orchestrator-neon", "session/prompt s5 Fourth"]);
        assert_eq!(model_of(&key).as_deref(), Some("gemini-pro-orchestrator-neon"));

        // Taken on with a model asked for, it goes on that one rather than the one it ran on.
        crate::antigravity::record_turn_model(&cli_home, "s4", "gemini-4-neon-xhigh");
        let key = adopt(&a, "s4", &dir, "", Some("gemini-4-neon-high"), None).unwrap();
        keys.push(key.clone());
        assert!(!said()[12..].iter().any(|l| l.contains("xhigh")), "{:?}", said());
        assert_eq!(model_of(&key).as_deref(), Some("gemini-4-neon-high"));

        for key in keys {
            state().sessions.remove(&key);
        }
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
        let mut cmd = stand_in_sh(&script);
        cmd.arg(dir.join("heard"));
        let ag = connect_as(account, Some((Harness::Antigravity, app_home.clone())), None, cmd, std::fs::File::create(dir.join("log")).unwrap()).unwrap();
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        state().agents.insert(account.into(), ag.clone());
        let mode_sets = || heard(&dir).iter().filter(|l| l.contains(r#""method":"session/set_config_option""#) && l.contains(r#""configId":"mode""#) && l.contains(r#""value":"auto""#)).count();
        let new_session = || json!({ "sessionId": "s1", "configOptions": mode_opts("default") });

        // No agentMode in the settings: the session stays as its agent starts it.
        std::fs::write(&settings, json!({ "toolPermission": "request-review" }).to_string()).unwrap();
        assert_eq!(current_option(&start_mode(&ag, "s1", new_session(), false).unwrap()["configOptions"], "mode").as_deref(), Some("default"));
        assert_eq!(mode_sets(), 0);

        // agentMode auto: a new session is switched to it, as `start` takes its answer.
        std::fs::write(&settings, json!({ "agentMode": "auto" }).to_string()).unwrap();
        assert_eq!(current_option(&start_mode(&ag, "s1", new_session(), false).unwrap()["configOptions"], "mode").as_deref(), Some("auto"));
        assert_eq!(mode_sets(), 1);
        // One its agent says is in it already isn't switched again.
        start_mode(&ag, "s1", json!({ "sessionId": "s1", "configOptions": mode_opts("auto") }), false).unwrap();
        assert_eq!(mode_sets(), 1);
        // A bot that asks first stays in the mode that asks, whatever the settings say.
        assert_eq!(current_option(&start_mode(&ag, "s1", new_session(), true).unwrap()["configOptions"], "mode").as_deref(), Some("default"));
        assert_eq!(mode_sets(), 1);
        let none = json!({ "sessionId": "s1", "configOptions": [{ "id": "mode", "category": "mode", "currentValue": "auto", "options": [{ "value": "auto" }] }] });
        assert!(start_mode(&ag, "s1", none, true).unwrap_err().to_string().contains("offers no mode that asks first"));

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
            link: None,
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

    /// A hosted Claude adapter on 0.114.0+ that folds a `session/prompt` sent during an autonomous
    /// turn (e.g. a `<task-notification>` wakeup) into that turn and answers the pending prompt
    /// once the turn finishes (`answersPendingPrompt`) closes Codealong's turn cleanly with no
    /// `session/cancel` sent, clears `hosted.json`'s open turn, and runs any queued follow-up.
    #[test]
    fn folded_prompt_answered_by_adapter_closes_turn_without_cancel() {
        init(|_| {});
        let dir = store::test_dir("acp-folded-prompt-answered");
        let hosted_path = dir.join("hosted.json");
        let gate = dir.join("finish-autonomous");
        struct TouchOnDrop(PathBuf);
        impl Drop for TouchOnDrop { fn drop(&mut self) { let _ = std::fs::write(&self.0, b"unwind"); } }
        let _release = TouchOnDrop(gate.clone());
        let account = "test-adapter-folded-prompt";
        let key = key_of(Harness::Claude, account, "s1");
        remember_in(&hosted_path, Remembered::new(Harness::Claude, account.into(), "s1".into(), "/w".into())).unwrap();
        // Stand-in 0.114.0 adapter: streams an autonomous update, folds prompt #1 into that
        // turn, and resolves prompt #1 with `end_turn` once the autonomous turn finishes (`gate`),
        // then answers queued prompt #2 normally.
        let script = format!(
            r#"
gate="{gate}"
n=0
while IFS= read -r line; do
  printf '%s\n' "$line" >> "$1"
  id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
  case "$line" in
    *'"method":"session/prompt"'*)
      n=$((n + 1))
      if [ "$n" = "1" ]; then
        printf '{{"jsonrpc":"2.0","method":"session/update","params":{{"sessionId":"s1","update":{{"sessionUpdate":"agent_message_chunk","content":{{"type":"text","text":"handling task notification and folded prompt"}}}}}}}}\n'
        pid1="$id"
        (
          while [ ! -f "$gate" ]; do sleep 0.02; done
          printf '{{"jsonrpc":"2.0","id":%s,"result":{{"stopReason":"end_turn"}}}}\n' "$pid1"
        ) &
      else
        printf '{{"jsonrpc":"2.0","id":%s,"result":{{"stopReason":"end_turn"}}}}\n' "$id"
      fi
      ;;
  esac
done
"#,
            gate = gate.display()
        );
        let ag = stand_in(account, &script, &dir);
        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "claude", "home": "/h" })).unwrap();
        state().sessions.insert(
            key.clone(),
            Hosted { account: account.into(), id: "s1".into(), cwd: "/w".into(), loaded: true, held: true, remembered: true, remembered_file: Some(hosted_path.clone()), ..Default::default() },
        );

        assert_eq!(send(&a, &key, "Folded during autonomous turn", None).unwrap().message, "Sent.");
        wait_until("prompt #1 streaming", 10, || state().sessions.get(&key).is_some_and(|h| h.running && !h.text.is_empty()));
        assert_eq!(send(&a, &key, "Queued follow-up", None).unwrap().message, "Queued: it goes after the current turn.");

        // Overlay while the folded prompt is still open shows Working and sends no `session/cancel`.
        let mut s = Session { harness: Harness::Claude, account: account.into(), id: "s1".into(), live: true, status: Status::Unread, ..crate::fixtures::session(&key) };
        overlay(&mut s, 0);
        assert_eq!(s.status, Status::Working);

        // Once the adapter answers the folded prompt (as 0.114.0's `answersPendingPrompt` does),
        // turn #1 closes cleanly and the queued follow-up runs to completion.
        std::fs::write(&gate, b"done").unwrap();
        wait_until("folded prompt and queued follow-up finished", 10, || state().sessions.get(&key).is_some_and(|h| !h.running && h.queue.is_empty()));
        {
            let st = state();
            let h = &st.sessions[&key];
            assert_eq!((h.error.as_deref(), h.cut_off), (None, None));
        }
        wait_until("hosted.json open turn cleared", 10, || {
            store::read_or_default::<Vec<Remembered>>(&hosted_path).first().is_some_and(|r| r.turn.is_none())
        });
        let seen = heard(&dir);
        let prompts: Vec<_> = seen.iter().filter(|l| l.contains(r#""method":"session/prompt""#)).collect();
        let cancels: Vec<_> = seen.iter().filter(|l| l.contains(r#""method":"session/cancel""#)).collect();
        assert_eq!(prompts.len(), 2, "both prompts must run: {prompts:?}");
        assert!(cancels.is_empty(), "must never send session/cancel: {cancels:?}");

        state().sessions.remove(&key);
        state().agents.remove(account);
        drop(ag);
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
        wait_until("first prompt written to adapter", 10, || state().sessions.get(&key).is_some_and(|h| h.prompt_id.is_some()));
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
        wait_until("second first prompt written to adapter", 10, || state().sessions.get(&key).is_some_and(|h| h.prompt_id.is_some()));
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
            let starting = HeldPrompt { id: "acp-q-1".into(), at: 100, text: "First queued".into(), author: Some(QueueAuthor::User), bot_voice: false };
            let later = HeldPrompt { id: "acp-q-2".into(), at: 100, text: "Second queued".into(), author: Some(QueueAuthor::User), bot_voice: false };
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
                    starting_prompt: Some(queue::StartingPrompt::new(starting.clone(), Some(turn.clone()))),
                    queue: if write_ok { Vec::new() } else { vec![later.clone()] },
                    remembered: true,
                    remembered_file: Some(hosted_path.clone()),
                    ..Default::default()
                },
            );

            // Atomically commit both the queue transition and `TurnMark::Active` right before `Claim::send()`.
            queue::mark_starting_in_flight(&key, &turn, Some(1000), None).unwrap();
            assert!(turn.send());
            let disk: Vec<Remembered> = store::read_or_default(&hosted_path);
            assert_eq!(disk[0].turn, Some(1000), "turn start must atomically commit TurnMark::Active");
            assert_eq!(disk[0].in_flight, None, "disk persists uncertain prompt once in returned");
            assert_eq!(disk[0].returned, vec![starting.to_wire()]);

            // Now `cancel_begin` or `let_go` races before `write_within` returns.
            if mode == "cancel" {
                let (_, queue_changed, _, _) = {
                    let mut st = state();
                    cancel_begin(&mut st, &key, false).unwrap()
                };
                if queue_changed { note_queue(&key); }
            } else {
                let changed = {
                    let mut st = state();
                    let_go(&mut st, &account)
                };
                remember::persist_let_go(changed);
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
                queue::resolve_starting_sent(&key, &turn, 42, 0);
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
                wait_until("deferred close finishes", 10, || !state().sessions[&key].held && !state().sessions[&key].teardown.is_active());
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

    /// When a direct send (`send_as` -> `run_turn_as`) waits in `ready_model`, a second prompt B
    /// queues behind it, and `commit_turn_start` fails while leaving the readable `[A, B]`
    /// snapshot on disk, BOTH in-memory `Hosted::returned` AND a cold restart from `hosted.json`
    /// must recover direct prompt A ahead of queued prompt B with matching IDs.
    #[test]
    fn failed_turn_start_commit_preserves_direct_send_ahead_of_queued_prompt() {
        init(|_| {});
        let dir = store::test_dir("acp-direct-send-commit-fail");
        let hosted_path = dir.join("hosted.json");
        let lock_path = dir.join("hosted.json.lock");
        let gate_model = dir.join("gate-model");
        let script = format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/set_config_option"'*) while [ ! -f '{}' ]; do sleep 0.05; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":[{{\"id\":\"model\",\"category\":\"model\",\"currentValue\":\"gemini-4-neon\",\"options\":[{{\"value\":\"gemini-4-neon\"}}]}}]}}}}";; *'"method":"session/prompt"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            gate_model.display()
        );
        let account = "test-direct-send-commit-fail";
        let key = key_of(Harness::Antigravity, account, "s1");
        remember_in(&hosted_path, Remembered::new(Harness::Antigravity, account.into(), "s1".into(), "/w".into())).unwrap();
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: account.into(),
                id: "s1".into(),
                cwd: "/w".into(),
                loaded: true,
                options: json!([{ "id": "mode", "category": "mode", "currentValue": "default", "options": [{ "value": "default" }] }]),
                no_model: Some(NoModel { asked: Some("gemini-4-neon".into()) }),
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        stand_in(account, &script, &dir);
        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "antigravity", "home": "/h" })).unwrap();

        // Direct send A reports "Sent." while its worker blocks in `ready_model`.
        let s_a = send_as(&a, &key, "Direct prompt A", None, Some(QueueAuthor::User)).unwrap();
        assert_eq!((s_a.message.as_str(), s_a.queued), ("Sent.", None));
        wait_until("ready_model set_config_option sent", 10, || heard(&dir).iter().any(|l| l.contains(r#""method":"session/set_config_option""#)));
        // Prompt B queues behind A while `hosted.json` is still writable; the snapshot that
        // acknowledges B must already include A ahead of B so a cold restart never loses A.
        let s_b = send_as(&a, &key, "Queued prompt B", None, Some(QueueAuthor::User)).unwrap();
        let b_id = s_b.queued.expect("B queued id");
        let snap: Vec<Remembered> = store::read_or_default(&hosted_path);
        assert_eq!(snap[0].queue.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["Direct prompt A", "Queued prompt B"], "acknowledging B must persist [A, B] on disk");
        let disk_ids: Vec<String> = snap[0].queue.iter().map(|m| m.id.clone()).collect();
        assert_eq!(disk_ids[1], b_id);

        // Fail the next `store::change` (`commit_turn_start`) without corrupting the readable
        // `[A, B]` snapshot on disk by replacing `hosted.json.lock` with a directory.
        let _ = std::fs::remove_file(&lock_path);
        std::fs::create_dir(&lock_path).unwrap();
        std::fs::write(&gate_model, "go").unwrap();
        wait_until("direct turn aborts cleanly", 10, || !state().sessions[&key].running && Arc::strong_count(&state().agents[account]) == 1);

        let prompts: Vec<String> = heard(&dir).iter().filter_map(|l| serde_json::from_str::<Value>(l).unwrap().pointer("/params/prompt/0/text").and_then(Value::as_str).map(String::from)).collect();
        assert!(prompts.is_empty(), "neither A nor B should reach adapter when turn-start commit fails: {prompts:?}");
        let h = state().sessions[&key].clone();
        assert!(h.queue.is_empty());
        assert_eq!(h.returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["Direct prompt A", "Queued prompt B"], "both direct send A and queued prompt B must be recoverable in FIFO order");
        assert_eq!(h.returned.iter().map(|m| m.id.clone()).collect::<Vec<_>>(), disk_ids, "in-memory returned IDs must match the persisted snapshot IDs");
        assert!(h.error.as_deref().is_some_and(|e| e.contains("put back in the reply box")));

        // Cold restart before any window saves the draft reloads the readable `[A, B]` snapshot
        // into `returned` (no active turn marker on disk) with the exact same IDs.
        let reloaded = store::read_or_default::<Vec<Remembered>>(&hosted_path)[0].clone().into_hosted(now_ms());
        assert_eq!(reloaded.returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["Direct prompt A", "Queued prompt B"], "cold restart must recover both A and B from disk");
        assert_eq!(reloaded.returned.iter().map(|m| m.id.clone()).collect::<Vec<_>>(), disk_ids);

        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// When `steer_queued` falls back to `send_held` (both on the idle path into `ready_model`
    /// and on the busy race path into `enqueue_running`), the prompt's original `HeldPrompt` ID
    /// and timestamp are preserved on disk and in `Hosted::returned` with no duplicate entry, so a
    /// window saving the draft under that receipt ID never appends A a second time after restart.
    #[test]
    fn steer_queued_fallback_preserves_original_id_across_disk_and_failed_commit() {
        init(|_| {});
        let dir = store::test_dir("acp-steer-fallback-orig-id");
        let hosted_path = dir.join("hosted.json");
        let lock_path = dir.join("hosted.json.lock");
        let gate_model = dir.join("gate-model");
        let script = format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/set_config_option"'*) while [ ! -f '{}' ]; do sleep 0.05; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":[{{\"id\":\"model\",\"category\":\"model\",\"currentValue\":\"gemini-4-neon\",\"options\":[{{\"value\":\"gemini-4-neon\"}}]}}]}}}}";; *'"method":"session/prompt"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            gate_model.display()
        );
        let account = "test-steer-fallback-orig-id";
        let key = key_of(Harness::Antigravity, account, "s1");
        remember_in(&hosted_path, Remembered::new(Harness::Antigravity, account.into(), "s1".into(), "/w".into())).unwrap();
        let orig = HeldPrompt { id: "acp-q-orig-steer-1".into(), at: 500, text: "Steered prompt A".into(), author: Some(QueueAuthor::User), bot_voice: false };
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: account.into(),
                id: "s1".into(),
                cwd: "/w".into(),
                loaded: true,
                options: json!([{ "id": "mode", "category": "mode", "currentValue": "default", "options": [{ "value": "default" }] }]),
                no_model: Some(NoModel { asked: Some("gemini-4-neon".into()) }),
                steering: Some(steer::SteerClaim { msg: orig.clone(), written: false, superseded: false, priority: false, before_ids: Vec::new(), deferred_returned: Vec::new(), after_ids: Vec::new() }),
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        note_queue(&key);
        stand_in(account, &script, &dir);
        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "antigravity", "home": "/h" })).unwrap();

        // Part A: idle fallback (`send_held`) keeps `orig.id` through `ready_model`, follow-up B,
        // failed `commit_turn_start`, and cold reload from `hosted.json`.
        let s_a = send_held(&a, &key, orig.clone(), 0, None).unwrap();
        assert_eq!((s_a.message.as_str(), s_a.queued), ("Sent.", None));
        wait_until("ready_model set_config_option sent", 10, || heard(&dir).iter().any(|l| l.contains(r#""method":"session/set_config_option""#)));
        let s_b = send_as(&a, &key, "Follow-up B", None, Some(QueueAuthor::User)).unwrap();
        let b_id = s_b.queued.expect("B queued id");
        let snap: Vec<Remembered> = store::read_or_default(&hosted_path);
        assert_eq!(snap[0].queue.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec!["acp-q-orig-steer-1", b_id.as_str()], "disk must keep original steer id once ahead of B");

        let _ = std::fs::remove_file(&lock_path);
        std::fs::create_dir(&lock_path).unwrap();
        std::fs::write(&gate_model, "go").unwrap();
        wait_until("steered fallback aborts cleanly", 10, || !state().sessions[&key].running && Arc::strong_count(&state().agents[account]) == 1);

        let h = state().sessions[&key].clone();
        assert_eq!(h.returned.iter().map(|m| (m.id.as_str(), m.at, m.text.as_str())).collect::<Vec<_>>(), vec![("acp-q-orig-steer-1", 500, "Steered prompt A"), (b_id.as_str(), snap[0].queue[1].at, "Follow-up B")]);
        let reloaded = store::read_or_default::<Vec<Remembered>>(&hosted_path)[0].clone().into_hosted(now_ms());
        assert_eq!(reloaded.returned.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec!["acp-q-orig-steer-1", b_id.as_str()], "cold restart matches receipt id so window draft dedupes without duplicating A");

        // Part B: busy race fallback (`send_held` when another turn became `running: true`) must
        // re-enqueue under `orig.id`, clear `h.steering`, and never duplicate A on disk.
        let _ = std::fs::remove_dir(&lock_path);
        let deferred = QueuedMessage::new("acp-q-deferred-1", 501, "Earlier returned");
        {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            h.running = true;
            h.since = 900;
            h.returned.clear();
            h.queue.clear();
            h.steering = Some(steer::SteerClaim { msg: orig.clone(), written: false, superseded: false, priority: false, before_ids: Vec::new(), deferred_returned: vec![deferred.clone()], after_ids: Vec::new() });
        }
        let s_busy = send_held(&a, &key, orig.clone(), 0, None).unwrap();
        assert_eq!(s_busy.queued.as_deref(), Some("acp-q-orig-steer-1"));
        let h_busy = state().sessions[&key].clone();
        assert!(h_busy.steering.is_none());
        assert_eq!(h_busy.queue.iter().map(|m| (m.id.as_str(), m.at)).collect::<Vec<_>>(), vec![("acp-q-orig-steer-1", 500)]);
        assert_eq!(h_busy.returned, vec![deferred.clone()]);
        let disk_busy: Vec<Remembered> = store::read_or_default(&hosted_path);
        assert_eq!(disk_busy[0].queue.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec!["acp-q-orig-steer-1"], "busy send_held must persist original steer id once without duplicating unwritten steering");
        assert_eq!(disk_busy[0].returned, vec![deferred]);

        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `adopt_as` threads explicit `QueueAuthor` into `starting_prompt` and `run_turn_as`:
    /// 1. Unbylined `CARRY_ON` (`QueueAuthor::Codealong`) is NOT returned into the user's reply
    ///    box when a user prompt queues behind it and `commit_turn_start` fails.
    /// 2. A user prompt retaining a Codealong byline (`QueueAuthor::User`) IS returned ahead of
    ///    the queued follow-up instead of being discarded by byline inference.
    #[test]
    fn adopt_as_respects_explicit_author_on_failed_turn_start_commit() {
        init(|_| {});
        let bylined_user = by_codealong("Edited review text from user");
        let cases = [
            ("carry-on", "Continue where you left off.", Some(QueueAuthor::Codealong), vec!["User follow-up B"]),
            ("bylined-user", bylined_user.as_str(), Some(QueueAuthor::User), vec![bylined_user.as_str(), "User follow-up B"]),
        ];
        for (label, prompt, author, expected_returned) in cases {
            let dir = store::test_dir(&format!("acp-adopt-author-{label}"));
            let hosted_path = dir.join("hosted.json");
            let lock_path = dir.join("hosted.json.lock");
            let in_ready_model = dir.join("in-ready-model");
            let gate_model = dir.join("gate-model");
            // 1st `session/set_config_option` (during `tune` inside `adopt_inner`) answers
            // immediately with no model; 2nd (inside `ready_model` on the worker thread) writes
            // `in_ready_model` and blocks on `gate_model` so B queues and `hosted.json.lock` is
            // blocked strictly before `commit_turn_start` / `session/prompt`.
            let script = format!(
                r#"mode_calls=0; while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":[{{\"id\":\"mode\",\"category\":\"mode\",\"currentValue\":\"default\",\"options\":[{{\"value\":\"default\"}}]}}]}}}}";; *'"method":"session/set_config_option"'*'"configId":"mode"'*) mode_calls=$((mode_calls + 1)); if [ "$mode_calls" -ge 2 ]; then : > '{}'; while [ ! -f '{}' ]; do sleep 0.05; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":[{{\"id\":\"mode\",\"category\":\"mode\",\"currentValue\":\"default\",\"options\":[{{\"value\":\"default\"}}]}},{{\"id\":\"model\",\"category\":\"model\",\"currentValue\":\"gemini-4-neon\",\"options\":[{{\"value\":\"gemini-4-neon\"}}]}}]}}}}"; else echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":[{{\"id\":\"mode\",\"category\":\"mode\",\"currentValue\":\"default\",\"options\":[{{\"value\":\"default\"}}]}}]}}}}"; fi;; *'"method":"session/set_config_option"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":[{{\"id\":\"model\",\"category\":\"model\",\"currentValue\":\"gemini-4-neon\",\"options\":[{{\"value\":\"gemini-4-neon\"}}]}}]}}}}";; *'"method":"session/prompt"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
                in_ready_model.display(),
                gate_model.display()
            );
            let account = format!("test-adopt-author-{label}");
            let key = key_of(Harness::Antigravity, &account, "s1");
            stand_in(&account, &script, &dir);
            *state().agents[&account].caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
            let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "antigravity", "home": "/h" })).unwrap();

            let adopted_key = adopt_inner(&a, "s1", &dir, prompt, Some("gemini-4-neon"), None, author, Some(hosted_path.clone())).unwrap();
            assert_eq!(adopted_key, key);
            wait_until("worker reached ready_model second mode refresh", 10, || in_ready_model.exists());
            let s_b = send_as(&a, &key, "User follow-up B", None, Some(QueueAuthor::User)).unwrap();
            assert!(s_b.queued.is_some());

            let _ = std::fs::remove_file(&lock_path);
            std::fs::create_dir(&lock_path).unwrap();
            std::fs::write(&gate_model, "go").unwrap();
            wait_until("adopted turn aborts cleanly", 10, || !state().sessions[&key].running && Arc::strong_count(&state().agents[&account]) == 1);

            let prompts: Vec<String> = heard(&dir).iter().filter_map(|l| serde_json::from_str::<Value>(l).unwrap().pointer("/params/prompt/0/text").and_then(Value::as_str).map(String::from)).collect();
            assert!(prompts.is_empty(), "{label}: neither A nor B may reach adapter after forced commit failure: {prompts:?}");
            let h = state().sessions[&key].clone();
            assert_eq!(h.returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), expected_returned, "{label}: wrong returned prompts");

            state().sessions.remove(&key);
            state().agents.remove(&account);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// When direct prompt A blocks in `session/resume` (`load`) and prompt B queues behind it
    /// (writing `[B]` to `hosted.json`), A's `seed_starting_prompt` must persist `[A, B]` under
    /// `TURN_SYNC` BEFORE acknowledging `"Sent."`, so a cold restart before dispatch recovers both.
    #[test]
    fn send_during_gated_resume_persists_direct_prompt_ahead_of_queued_before_dispatch() {
        init(|_| {});
        let dir = store::test_dir("acp-send-resume-persist");
        let hosted_path = dir.join("hosted.json");
        let in_resume = dir.join("in-resume");
        let gate_resume = dir.join("gate-resume");
        let in_ready_model = dir.join("in-ready-model");
        let gate_model = dir.join("gate-model");
        let script = format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) : > '{}'; while [ ! -f '{}' ]; do sleep 0.05; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":[{{\"id\":\"mode\",\"category\":\"mode\",\"currentValue\":\"default\",\"options\":[{{\"value\":\"default\"}}]}}]}}}}";; *'"method":"session/set_config_option"'*) : > '{}'; while [ ! -f '{}' ]; do sleep 0.05; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":[{{\"id\":\"mode\",\"category\":\"mode\",\"currentValue\":\"default\",\"options\":[{{\"value\":\"default\"}}]}},{{\"id\":\"model\",\"category\":\"model\",\"currentValue\":\"gemini-4-neon\",\"options\":[{{\"value\":\"gemini-4-neon\"}}]}}]}}}}";; *'"method":"session/prompt"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            in_resume.display(),
            gate_resume.display(),
            in_ready_model.display(),
            gate_model.display()
        );
        let account = "test-send-resume-persist";
        let key = key_of(Harness::Antigravity, account, "s1");
        remember_in(&hosted_path, Remembered::new(Harness::Antigravity, account.into(), "s1".into(), dir.to_string_lossy().into_owned())).unwrap();
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: account.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: false,
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        stand_in(account, &script, &dir);
        *state().agents[account].caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "antigravity", "home": "/h" })).unwrap();

        let a1 = a.clone();
        let k1 = key.clone();
        let sender_a = std::thread::spawn(move || send_as(&a1, &k1, "Direct prompt A", None, Some(QueueAuthor::User)));
        wait_until("session/resume started", 10, || in_resume.exists());

        // B queues while A is still blocked inside `session/resume`, writing `[B]` to `hosted.json`.
        let s_b = send_as(&a, &key, "Queued prompt B", None, Some(QueueAuthor::User)).unwrap();
        assert!(s_b.queued.is_some());
        let during_load: Vec<Remembered> = store::read_or_default(&hosted_path);
        assert_eq!(during_load[0].queue.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["Queued prompt B"]);

        // Let `session/resume` finish; A must persist `[A, B]` BEFORE returning `"Sent."` and
        // before the worker finishes `ready_model` / dispatches `session/prompt`.
        std::fs::write(&gate_resume, "go").unwrap();
        let s_a = sender_a.join().unwrap().unwrap();
        assert_eq!((s_a.message.as_str(), s_a.queued), ("Sent.", None));
        wait_until("worker blocked in ready_model", 10, || in_ready_model.exists());

        let prompts_before: Vec<String> = heard(&dir).iter().filter_map(|l| serde_json::from_str::<Value>(l).unwrap().pointer("/params/prompt/0/text").and_then(Value::as_str).map(String::from)).collect();
        assert!(prompts_before.is_empty(), "A must not have dispatched yet while gate_model is closed");
        let reloaded = store::read_or_default::<Vec<Remembered>>(&hosted_path)[0].clone().into_hosted(now_ms());
        assert_eq!(reloaded.returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["Direct prompt A", "Queued prompt B"], "cold restart right after Sent. and before dispatch must recover [A, B]");

        std::fs::write(&gate_model, "go").unwrap();
        wait_until("turns finish", 10, || !state().sessions[&key].running && Arc::strong_count(&state().agents[account]) == 1);
        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// When `hosted.json` is corrupt for a lone direct send (empty queue), `send_as` must return
    /// the persistence error synchronously instead of falsely returning `"Sent."`, leave
    /// `Hosted::returned` empty (caller keeps the draft), and write no `session/prompt`.
    #[test]
    fn direct_send_with_corrupt_hosted_json_returns_error_and_sends_nothing() {
        init(|_| {});
        let dir = store::test_dir("acp-direct-corrupt-hosted");
        let hosted_path = dir.join("hosted.json");
        let script = r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/prompt"'*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"stopReason\":\"end_turn\"}}";; esac; done"#;
        let account = "test-direct-corrupt-hosted";
        let key = key_of(Harness::Antigravity, account, "s1");
        std::fs::write(&hosted_path, "{corrupt json").unwrap();
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: account.into(),
                id: "s1".into(),
                cwd: "/w".into(),
                loaded: true,
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        stand_in(account, script, &dir);
        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "antigravity", "home": "/h" })).unwrap();

        let err = send_as(&a, &key, "Lone direct prompt", None, Some(QueueAuthor::User)).unwrap_err().to_string();
        assert!(!err.is_empty());
        let h = state().sessions[&key].clone();
        assert!(!h.running);
        assert!(h.starting_prompt.is_none());
        assert!(h.returned.is_empty(), "caller received Err so prompt stays in box without duplicating into returned");
        let prompts: Vec<String> = heard(&dir).iter().filter_map(|l| serde_json::from_str::<Value>(l).unwrap().pointer("/params/prompt/0/text").and_then(Value::as_str).map(String::from)).collect();
        assert!(prompts.is_empty(), "adapter must receive no session/prompt when send_as returned Err: {prompts:?}");

        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Fresh starts (`start_inner`) and native account moves (`adopt_status`) honor explicit
    /// `QueueAuthor`: stopping before dispatch keeps unbylined automated prompts (e.g. autoreview)
    /// out of `Hosted::returned` while recovering user-authored prompts even if they retain a
    /// Codealong byline.
    #[test]
    fn start_as_and_adopt_status_respect_explicit_author_on_stop_before_dispatch() {
        init(|_| {});
        let bylined_user = by_codealong("User first prompt quoting Codealong");
        for (origin, label, prompt, author, expected_returned) in [
            ("start", "autoreview", "Review pull request #42 and check every file.", Some(QueueAuthor::Codealong), vec![]),
            ("start", "bylined-user", bylined_user.as_str(), Some(QueueAuthor::User), vec![bylined_user.as_str()]),
            ("move", "auto-move", "Continue on the new account.", Some(QueueAuthor::Codealong), vec![]),
            ("move", "user-move", bylined_user.as_str(), Some(QueueAuthor::User), vec![bylined_user.as_str()]),
        ] {
            let dir = store::test_dir(&format!("acp-origin-author-{origin}-{label}"));
            let hosted_path = dir.join("hosted.json");
            let in_ready_model = dir.join("in-ready-model");
            let gate_model = dir.join("gate-model");
            let script = format!(
                r#"mode_calls=0; while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/new"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"sessionId\":\"s1\",\"configOptions\":[{{\"id\":\"mode\",\"category\":\"mode\",\"currentValue\":\"default\",\"options\":[{{\"value\":\"default\"}}]}}]}}}}";; *'"method":"session/resume"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":[{{\"id\":\"mode\",\"category\":\"mode\",\"currentValue\":\"default\",\"options\":[{{\"value\":\"default\"}}]}}]}}}}";; *'"method":"session/set_config_option"'*'"configId":"mode"'*) mode_calls=$((mode_calls + 1)); if [ "$mode_calls" -ge 2 ]; then : > '{}'; while [ ! -f '{}' ]; do sleep 0.05; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":[{{\"id\":\"mode\",\"category\":\"mode\",\"currentValue\":\"default\",\"options\":[{{\"value\":\"default\"}}]}},{{\"id\":\"model\",\"category\":\"model\",\"currentValue\":\"gemini-4-neon\",\"options\":[{{\"value\":\"gemini-4-neon\"}}]}}]}}}}"; else echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":[{{\"id\":\"mode\",\"category\":\"mode\",\"currentValue\":\"default\",\"options\":[{{\"value\":\"default\"}}]}}]}}}}"; fi;; *'"method":"session/set_config_option"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":[{{\"id\":\"model\",\"category\":\"model\",\"currentValue\":\"gemini-4-neon\",\"options\":[{{\"value\":\"gemini-4-neon\"}}]}}]}}}}";; *'"method":"session/prompt"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
                in_ready_model.display(),
                gate_model.display()
            );
            let account = format!("test-origin-author-{origin}-{label}");
            stand_in(&account, &script, &dir);
            *state().agents[&account].caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
            let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "antigravity", "home": "/h" })).unwrap();

            let key = if origin == "start" {
                start_inner(&a, &dir, prompt, Some("gemini-4-neon"), None, author, Some(hosted_path.clone())).unwrap()
            } else {
                adopt_inner(&a, "s1", &dir, prompt, Some("gemini-4-neon"), None, author, Some(hosted_path.clone())).unwrap()
            };
            wait_until("worker blocked in ready_model", 10, || in_ready_model.exists());
            cancel(&key).unwrap();
            std::fs::write(&gate_model, "go").unwrap();
            wait_until("stopped worker exits", 10, || !state().sessions[&key].running && Arc::strong_count(&state().agents[&account]) == 1);

            let prompts: Vec<String> = heard(&dir).iter().filter_map(|l| serde_json::from_str::<Value>(l).unwrap().pointer("/params/prompt/0/text").and_then(Value::as_str).map(String::from)).collect();
            assert!(prompts.is_empty(), "{origin}/{label}: stopped prompt must not reach adapter: {prompts:?}");
            let h = state().sessions[&key].clone();
            assert_eq!(h.returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), expected_returned, "{origin}/{label}: wrong returned prompts");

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
            let err = send_begin_under_lock(&mut st, &a, &key, None, true, &mut None, None, false).unwrap_err().to_string();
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
        let acct = AccountCfg { name: account.into(), harness: "claude".into(), home: "/h".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let reg = crate::claude::RegistryEntry { pid: 1, session_id: "s-early".into(), cwd: "/w".into(), started_at: Some(1_000), status: "idle".into(), status_updated_at: Some(2_000), ..Default::default() };

        // Untouched hosted entry with no turn state yet stays hidden.
        state().sessions.insert(key.clone(), Hosted { account: account.into(), id: "s-early".into(), cwd: "/w".into(), loaded: true, ..Default::default() });
        assert!(!has_turn(&key));
        assert!(crate::claude::session::claude_session(&acct, Some(&reg), None, 0, 3_000, &crate::claude::session::Quiet { hosted_turn: has_turn(&key), ..Default::default() }).is_none());

        // A pending permission before the harness writes a turn surfaces as Needs.
        let perm = Permission { rpc: json!("p1"), tool_call: "t1".into(), label: "Run · `ls`".into(), input: None, options: Vec::new(), plan: false, answering: false, asked_at: 2_500, form: None, link: None };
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

    /// Manual Carry on (`start::resume` for `Place::Codealong`) and automatic restart recovery
    /// (`reconnect::send_now` -> `send::tell_cut_off`) claim the same cut atomically via
    /// `carry_on`: whichever loses while the turn is running (or arrives later with a stale board)
    /// leaves `h.queue` empty instead of queueing a duplicate `CARRY_ON`, and a failed pickup
    /// restores the cut so a retry can still claim it.
    #[test]
    fn carry_on_claims_a_cut_once_across_manual_and_automatic_recovery() {
        init(|_| {});
        let dir = store::test_dir("acp-carry-on-claim");
        let work = dir.join("work");
        std::fs::create_dir_all(&work).unwrap();
        let work_s = work.to_string_lossy().into_owned();
        let account = "test-carry-on-claim";
        let key = key_of(Harness::Antigravity, account, "s-cut");
        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "antigravity", "home": "/h" })).unwrap();
        let cfg = crate::config::Config { accounts: vec![a.clone()], ..Default::default() };
        let cut_at = 5_000;
        let stale_board = || {
            let mut s = crate::fixtures::session(&key);
            s.harness = Harness::Antigravity;
            s.account = account.into();
            s.hosted = true;
            s.live = false;
            s.status = Status::Error;
            s.cut_off = Some(cut_at);
            s.cwd = work_s.clone();
            crate::model::Board { lanes: vec![crate::fixtures::lane(&work_s, vec![s])], ..Default::default() }
        };

        // 1. A failed pickup restores `cut_off` and `claimed_cut`, so a retry still claims the cut.
        state().sessions.insert(key.clone(), Hosted { account: account.into(), id: "s-cut".into(), cwd: work_s.clone(), since: 500, cut_off: Some(cut_at), ..Default::default() });
        stand_in(account, r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; done"#, &dir);
        assert!(carry_on(&a, &key, crate::start::CARRY_ON, Some(&work), cut_at).is_err());
        {
            let st = state();
            let h = &st.sessions[&key];
            assert_eq!((h.running, h.cut_off, h.claimed_cut), (false, Some(cut_at), None));
        }

        // 2. Automatic recovery claims the cut while the prompt stays in flight; a manual
        //    `start::resume` against the stale board snapshot is refused and leaves `h.queue` empty.
        let gate = dir.join("release");
        let script = format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{}}}}";; *'"method":"session/prompt"'*) while [ ! -f "{}" ]; do sleep 0.02; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            gate.display()
        );
        let ag = stand_in(account, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });

        let auto = carry_on(&a, &key, &by_codealong(crate::start::CARRY_ON), Some(&work), cut_at).unwrap();
        assert!(matches!(auto, CarriedOn::Sent(_)));
        wait_until("first carry-on prompt reached adapter", 10, || heard(&dir).iter().any(|m| m.contains("\"method\":\"session/prompt\"")));

        let err = crate::start::resume(
            &stale_board(),
            &cfg,
            &key,
            &crate::start::ResumeIn { place: crate::start::Place::Codealong, model: None, effort: None, mode: None },
            "",
            &crate::send::Sender::You,
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("running already"), "{err}");
        assert!(state().sessions[&key].queue.is_empty(), "stale manual Carry on must not queue behind running recovery");

        // Let the first recovery turn finish, then unload the session: a stale Carry on for the
        // same `cut_at` is STILL declined and never starts a second turn.
        std::fs::write(&gate, "go").unwrap();
        wait_until("first carry-on turn finished", 10, || state().sessions.get(&key).is_some_and(|h| !h.running));
        state().sessions.get_mut(&key).unwrap().loaded = false;
        let late = carry_on(&a, &key, crate::start::CARRY_ON, Some(&work), cut_at).unwrap();
        assert!(matches!(late, CarriedOn::AlreadyGoing));
        let prompts: Vec<_> = heard(&dir).into_iter().filter(|m| m.contains("\"method\":\"session/prompt\"")).collect();
        assert_eq!(prompts.len(), 1, "only the first recovery prompt should reach the adapter: {prompts:?}");

        // 3. Reverse race: a new cut where manual `start::resume` wins first; automatic recovery's
        //    `carry_on` sees it's already going and leaves `h.queue` empty.
        let _ = std::fs::remove_file(&gate);
        let cut_at_2 = cut_at + 10_000;
        {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            h.loaded = false;
            h.cut_off = Some(cut_at_2);
        }
        let mut board2 = stale_board();
        board2.lanes[0].sessions[0].cut_off = Some(cut_at_2);
        let manual = crate::start::resume(
            &board2,
            &cfg,
            &key,
            &crate::start::ResumeIn { place: crate::start::Place::Codealong, model: None, effort: None, mode: None },
            "",
            &crate::send::Sender::You,
        )
        .unwrap();
        assert!(manual.sent.message.contains("Carrying on"), "{}", manual.sent.message);
        let auto2 = carry_on(&a, &key, &by_codealong(crate::start::CARRY_ON), Some(&work), cut_at_2).unwrap();
        assert!(matches!(auto2, CarriedOn::AlreadyGoing));
        assert!(state().sessions[&key].queue.is_empty(), "automatic Carry on must not queue behind manual Carry on");

        std::fs::write(&gate, "go").unwrap();
        wait_until("second carry-on turn finished", 10, || state().sessions.get(&key).is_some_and(|h| !h.running));
        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Shared stand-in adapter script that resumes a session without a model option, blocks on
    /// `gate_model` while `ready_model` refreshes `configOptions` (creating `in_ready_model`),
    /// then accepts subsequent `session/set_config_option` and `session/prompt` calls.
    fn gated_resume_ready_model_script(in_ready_model: &Path, gate_model: &Path) -> String {
        format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":[{{\"id\":\"mode\",\"category\":\"mode\",\"currentValue\":\"default\",\"options\":[{{\"value\":\"default\"}}]}}]}}}}";; *'"method":"session/set_config_option"'*'"configId":"mode"'*) : > '{}'; while [ ! -f '{}' ]; do sleep 0.05; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":[{{\"id\":\"mode\",\"category\":\"mode\",\"currentValue\":\"default\",\"options\":[{{\"value\":\"default\"}}]}},{{\"id\":\"model\",\"category\":\"model\",\"currentValue\":\"gemini-4-neon\",\"options\":[{{\"value\":\"gemini-4-neon\"}}]}}]}}}}";; *'"method":"session/set_config_option"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":[{{\"id\":\"model\",\"category\":\"model\",\"currentValue\":\"gemini-4-neon\",\"options\":[{{\"value\":\"gemini-4-neon\"}}]}}]}}}}";; *'"method":"session/prompt"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            in_ready_model.display(),
            gate_model.display()
        )
    }

    /// Cold-reloading at the `ready_model` gate while `carry_on` is recovering an existing cut
    /// marker must NOT have persisted the generated Carry on prompt as a runnable queue item:
    /// after reload, exactly ONE recovery prompt reaches the adapter (followed by queued user B).
    #[test]
    fn carry_on_cold_reload_at_ready_model_dispatches_recovery_once() {
        init(|_| {});
        let dir = store::test_dir("acp-carry-on-cold-reload");
        let hosted_path = dir.join("hosted.json");
        let in_ready_model = dir.join("in-ready-model");
        let gate_model = dir.join("gate-model");
        let script = gated_resume_ready_model_script(&in_ready_model, &gate_model);
        let account = "test-carry-on-cold-reload";
        let key = key_of(Harness::Antigravity, account, "s1");
        let mut rec = Remembered::new(Harness::Antigravity, account.into(), "s1".into(), dir.to_string_lossy().into_owned());
        rec.turn = Some(1000);
        remember_in(&hosted_path, rec).unwrap();
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: account.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: false,
                cut_off: Some(1000),
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        stand_in(account, &script, &dir);
        *state().agents[account].caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "antigravity", "home": "/h" })).unwrap();

        let res = carry_on(&a, &key, crate::start::CARRY_ON, None, 1000).unwrap();
        assert!(matches!(res, CarriedOn::Sent(_)));
        wait_until("carry_on worker blocked in ready_model", 10, || in_ready_model.exists());
        let s_b = send_as(&a, &key, "User follow-up B", None, Some(QueueAuthor::User)).unwrap();
        assert!(s_b.queued.is_some());

        // Snapshot on disk must keep the prior cut marker (`turn == Some(1000)`) and ONLY B in
        // `queue`, without duplicating the generated Carry on prompt as a runnable queue item.
        let disk: Vec<Remembered> = store::read_or_default(&hosted_path);
        assert_eq!(disk[0].turn, Some(1000));
        assert_eq!(disk[0].queue.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["User follow-up B"]);

        // Simulate a cold restart at the `ready_model` gate: stop the old worker without letting
        // it dispatch, reload from `hosted.json`, and run `carry_on` again on a fresh adapter.
        let _ = state().sessions.get(&key).and_then(|h| h.turn.clone()).map(|t| t.stop());
        std::fs::write(&gate_model, "go").unwrap();
        wait_until("first worker exits without sending", 10, || Arc::strong_count(&state().agents[account]) == 1);
        state().agents.remove(account);
        let pre_prompts: Vec<String> = heard(&dir).iter().filter_map(|l| serde_json::from_str::<Value>(l).unwrap().pointer("/params/prompt/0/text").and_then(Value::as_str).map(String::from)).collect();
        assert!(pre_prompts.is_empty(), "aborted pre-restart worker must not have dispatched: {pre_prompts:?}");

        let mut reloaded = disk[0].clone().into_hosted(now_ms());
        reloaded.remembered_file = Some(hosted_path.clone());
        assert_eq!(reloaded.cut_off, Some(1000));
        assert_eq!(reloaded.queue.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["User follow-up B"]);
        state().sessions.insert(key.clone(), reloaded);
        stand_in(account, &script, &dir);
        *state().agents[account].caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });

        let res2 = carry_on(&a, &key, crate::start::CARRY_ON, None, 1000).unwrap();
        assert!(matches!(res2, CarriedOn::Sent(_)));
        wait_until("reloaded carry_on and B finish", 10, || !state().sessions[&key].running && Arc::strong_count(&state().agents[account]) == 1);
        let prompts: Vec<String> = heard(&dir).iter().filter_map(|l| serde_json::from_str::<Value>(l).unwrap().pointer("/params/prompt/0/text").and_then(Value::as_str).map(String::from)).collect();
        assert_eq!(prompts, vec![crate::start::CARRY_ON, "User follow-up B"], "cold reload must dispatch Carry on exactly once followed by B");

        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// When a fresh `start_inner` fails `seed_starting_prompt` on unwritable `hosted.json`, it
    /// must close the newly created session in the adapter and remove it from `state().sessions`
    /// before returning `Err` so worktree rollback never runs out from under a live session.
    #[test]
    fn fresh_start_with_unwritable_hosted_json_closes_session_and_leaves_none_hosted() {
        init(|_| {});
        let dir = store::test_dir("acp-fresh-start-unwritable");
        let hosted_path = dir.join("hosted.json");
        std::fs::write(&hosted_path, "{corrupt json").unwrap();
        let script = r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/new"'*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"sessionId\":\"s-fresh\",\"configOptions\":[]}}";; *'"method":"session/close"'*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{}}";; *'"method":"session/prompt"'*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"stopReason\":\"end_turn\"}}";; esac; done"#;
        let account = "test-fresh-start-unwritable";
        let key = key_of(Harness::Antigravity, account, "s-fresh");
        stand_in(account, script, &dir);
        *state().agents[account].caps.lock().unwrap() = json!({ "sessionCapabilities": { "close": {} } });
        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "antigravity", "home": "/h" })).unwrap();

        let err = start_inner(&a, &dir, "Initial prompt", None, None, Some(QueueAuthor::User), Some(hosted_path.clone())).unwrap_err();
        assert!(!err.to_string().is_empty());
        assert!(!hosts(&key), "failed fresh start must not leave an orphaned live session in state");
        assert!(heard(&dir).iter().any(|l| l.contains(r#""method":"session/close""#)), "failed fresh start must close the session in the adapter");
        let prompts: Vec<String> = heard(&dir).iter().filter_map(|l| serde_json::from_str::<Value>(l).unwrap().pointer("/params/prompt/0/text").and_then(Value::as_str).map(String::from)).collect();
        assert!(prompts.is_empty(), "failed fresh start must send no session/prompt: {prompts:?}");

        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// When `carry_on` succeeds in `session/resume` (setting `h.loaded = true`) and then fails
    /// `seed_starting_prompt` on a corrupt `hosted.json`, repairing `hosted.json` must allow the
    /// next `carry_on` to retry on the SAME live adapter instead of returning `AlreadyGoing`.
    #[test]
    fn carry_on_retries_on_live_adapter_after_failed_seed_write_and_repair() {
        init(|_| {});
        let dir = store::test_dir("acp-carry-on-retry-after-seed-fail");
        let hosted_path = dir.join("hosted.json");
        let in_resume = dir.join("in-resume");
        let gate_resume = dir.join("gate-resume");
        let script = format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) : > '{}'; while [ ! -f '{}' ]; do sleep 0.05; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":[]}}}}";; *'"method":"session/prompt"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            in_resume.display(),
            gate_resume.display()
        );
        let account = "test-carry-on-retry-seed-fail";
        let key = key_of(Harness::Antigravity, account, "s1");
        let mut rec = Remembered::new(Harness::Antigravity, account.into(), "s1".into(), dir.to_string_lossy().into_owned());
        rec.turn = Some(1000);
        remember_in(&hosted_path, rec.clone()).unwrap();
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: account.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: false,
                cut_off: Some(1000),
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        stand_in(account, &script, &dir);
        *state().agents[account].caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "antigravity", "home": "/h" })).unwrap();

        let a1 = a.clone();
        let k1 = key.clone();
        let first = std::thread::spawn(move || carry_on(&a1, &k1, crate::start::CARRY_ON, None, 1000));
        wait_until("session/resume started", 10, || in_resume.exists());
        // Corrupt `hosted.json` while `session/resume` is blocked so `seed_starting_prompt` fails
        // right after `load` sets `h.loaded = true`.
        std::fs::write(&hosted_path, "{corrupt json").unwrap();
        std::fs::write(&gate_resume, "go").unwrap();
        assert!(first.join().unwrap().is_err());

        {
            let h = state().sessions[&key].clone();
            assert!(h.loaded && !h.running && h.cut_off == Some(1000) && h.claimed_cut.is_none(), "expected loaded retryable cut state: {h:?}");
        }
        let pre_prompts: Vec<String> = heard(&dir).iter().filter_map(|l| serde_json::from_str::<Value>(l).unwrap().pointer("/params/prompt/0/text").and_then(Value::as_str).map(String::from)).collect();
        assert!(pre_prompts.is_empty());

        // On a refreshed board whose `last_activity` (5000) is later than the interrupted turn's
        // start (1000), the failed post-load pickup must stay retryable through BOTH
        // `reconnect::cut_off_here` and `send::carry_on_hosted` (not masked by `s.live = true` or
        // timestamp mismatch).
        let mut s = crate::fixtures::session(&key);
        s.live = false;
        s.harness = Harness::Antigravity;
        s.account = account.into();
        s.last_prompt_at = 1000;
        s.last_activity = 5000;
        overlay(&mut s, 0);
        assert!(!s.live, "failed post-load carry_on must not mark the session live on the board");
        assert_eq!(s.cut_off, Some(5000), "overlaid board must expose s.last_activity as cut_off");
        assert!(codealong_core::board::cut_off_here(&s), "reconnect must still see failed post-load pickup as cut_off_here");

        // Repair `hosted.json` and retry through `send::carry_on_hosted` with the overlaid board
        // (`s.cut_off == Some(5000)` != `h.cut_off == Some(1000)`) on the SAME live adapter.
        let _ = std::fs::remove_file(&hosted_path);
        remember_in(&hosted_path, rec).unwrap();
        let mut board = crate::model::Board::default();
        board.lanes.push(crate::fixtures::lane(&dir.to_string_lossy(), vec![s]));
        let mut cfg = crate::config::Config::default();
        cfg.accounts.push(a.clone());
        let resumed = crate::send::carry_on_hosted(&board, &cfg, &key).unwrap().expect("carry_on_hosted must accept overlaid cut_off");
        assert!(resumed.sent.message.contains("Carrying on"), "{}", resumed.sent.message);
        wait_until("retried carry_on finishes", 10, || !state().sessions[&key].running && Arc::strong_count(&state().agents[account]) == 1);
        let prompts: Vec<String> = heard(&dir).iter().filter_map(|l| serde_json::from_str::<Value>(l).unwrap().pointer("/params/prompt/0/text").and_then(Value::as_str).map(String::from)).collect();
        assert_eq!(prompts, vec![crate::start::CARRY_ON]);
        let resumes = heard(&dir).iter().filter(|l| l.contains(r#""method":"session/resume""#)).count();
        assert_eq!(resumes, 1, "retry must reuse the already-loaded live adapter session");

        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Local CLI `codealong start --helper` (`QueueAuthor::for_start`) marks agent-issued starts
    /// as `QueueAuthor::Agent`, so stopping before dispatch does NOT put unbylined helper text
    /// into `Hosted::returned`, while human CLI starts preserve user authorship.
    #[test]
    fn cli_start_author_marks_agent_helper_and_keeps_unbylined_prompt_out_of_box() {
        init(|_| {});
        let helper_spec = crate::start::StartSpec {
            lane_id: "/w".into(),
            account: "a".into(),
            place: crate::start::Place::Codealong,
            prompt: "Run the test suite and report back.".into(),
            model: None,
            effort: None,
            worktree: false,
            todos: Vec::new(),
            from: Some("claude:work:parent".into()),
            helper: true,
            report: true,
            incognito: false,
            picked_by: None,
        };
        let human_spec = crate::start::StartSpec { from: None, helper: false, report: false, ..helper_spec.clone() };
        assert_eq!(QueueAuthor::for_start(&helper_spec), Some(QueueAuthor::Agent));
        assert_eq!(QueueAuthor::for_start(&human_spec), Some(QueueAuthor::User));

        let bylined_human = by_codealong("Human CLI prompt quoting Codealong");
        for (label, prompt, author, expected_returned) in [
            ("helper", helper_spec.prompt.as_str(), QueueAuthor::for_start(&helper_spec), vec![]),
            ("human", bylined_human.as_str(), QueueAuthor::for_start(&human_spec), vec![bylined_human.as_str()]),
        ] {
            let dir = store::test_dir(&format!("acp-cli-start-author-{label}"));
            let hosted_path = dir.join("hosted.json");
            let in_ready_model = dir.join("in-ready-model");
            let gate_model = dir.join("gate-model");
            let script = format!(
                r#"mode_calls=0; while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/new"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"sessionId\":\"s1\",\"configOptions\":[{{\"id\":\"mode\",\"category\":\"mode\",\"currentValue\":\"default\",\"options\":[{{\"value\":\"default\"}}]}}]}}}}";; *'"method":"session/set_config_option"'*'"configId":"mode"'*) mode_calls=$((mode_calls + 1)); if [ "$mode_calls" -ge 2 ]; then : > '{}'; while [ ! -f '{}' ]; do sleep 0.05; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":[{{\"id\":\"mode\",\"category\":\"mode\",\"currentValue\":\"default\",\"options\":[{{\"value\":\"default\"}}]}},{{\"id\":\"model\",\"category\":\"model\",\"currentValue\":\"gemini-4-neon\",\"options\":[{{\"value\":\"gemini-4-neon\"}}]}}]}}}}"; else echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":[{{\"id\":\"mode\",\"category\":\"mode\",\"currentValue\":\"default\",\"options\":[{{\"value\":\"default\"}}]}}]}}}}"; fi;; *'"method":"session/set_config_option"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":[{{\"id\":\"model\",\"category\":\"model\",\"currentValue\":\"gemini-4-neon\",\"options\":[{{\"value\":\"gemini-4-neon\"}}]}}]}}}}";; *'"method":"session/prompt"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
                in_ready_model.display(),
                gate_model.display()
            );
            let account = format!("test-cli-start-author-{label}");
            stand_in(&account, &script, &dir);
            let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "antigravity", "home": "/h" })).unwrap();

            let key = start_inner(&a, &dir, prompt, Some("gemini-4-neon"), None, author, Some(hosted_path.clone())).unwrap();
            wait_until("worker blocked in ready_model", 10, || in_ready_model.exists());
            cancel(&key).unwrap();
            std::fs::write(&gate_model, "go").unwrap();
            wait_until("stopped worker exits", 10, || !state().sessions[&key].running && Arc::strong_count(&state().agents[&account]) == 1);

            let h = state().sessions[&key].clone();
            assert_eq!(h.returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), expected_returned, "{label}");
            state().sessions.remove(&key);
            state().agents.remove(&account);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// When a session's row is missing in `hosted.json` (empty `[]`, e.g. after a failed
    /// best-effort `remember_for`) and `seed_starting_prompt` creates the row before dispatch,
    /// the seeded row must record `turn: None` so a cold reload before `commit_turn_start` does
    /// not invent a bogus cut-off turn and returns the unsent prompt directly to `returned`.
    #[test]
    fn seed_starting_prompt_into_empty_hosted_json_omits_active_turn_before_dispatch() {
        init(|_| {});
        let dir = store::test_dir("acp-seed-empty-hosted");
        let hosted_path = dir.join("hosted.json");
        std::fs::write(&hosted_path, "[]").unwrap();
        let in_ready_model = dir.join("in-ready-model");
        let gate_model = dir.join("gate-model");
        let script = format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/set_config_option"'*) : > '{}'; while [ ! -f '{}' ]; do sleep 0.05; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":[{{\"id\":\"model\",\"category\":\"model\",\"currentValue\":\"gemini-4-neon\",\"options\":[{{\"value\":\"gemini-4-neon\"}}]}}]}}}}";; *'"method":"session/prompt"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            in_ready_model.display(),
            gate_model.display()
        );
        let account = "test-seed-empty-hosted";
        let key = key_of(Harness::Antigravity, account, "s1");
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: account.into(),
                id: "s1".into(),
                cwd: "/w".into(),
                loaded: true,
                options: json!([{ "id": "mode", "category": "mode", "currentValue": "default", "options": [{ "value": "default" }] }]),
                no_model: Some(NoModel { asked: Some("gemini-4-neon".into()) }),
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        stand_in(account, &script, &dir);
        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "antigravity", "home": "/h" })).unwrap();

        let sent = send_as(&a, &key, "First prompt into empty file", None, Some(QueueAuthor::User)).unwrap();
        assert_eq!((sent.message.as_str(), sent.queued), ("Sent.", None));
        wait_until("worker blocked in ready_model", 10, || in_ready_model.exists());

        let disk: Vec<Remembered> = store::read_or_default(&hosted_path);
        assert_eq!(disk.len(), 1);
        assert_eq!(disk[0].turn, None, "pre-dispatch seed into empty hosted.json must not set an active turn marker");
        assert_eq!(disk[0].queue.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["First prompt into empty file"]);

        let reloaded = disk[0].clone().into_hosted(now_ms());
        assert_eq!(reloaded.cut_off, None, "cold reload before dispatch must not report a bogus cut-off turn");
        assert!(reloaded.queue.is_empty());
        assert_eq!(reloaded.returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["First prompt into empty file"]);

        let _ = state().sessions.get(&key).and_then(|h| h.turn.clone()).map(|t| t.stop());
        std::fs::write(&gate_model, "go").unwrap();
        wait_until("worker exits", 10, || Arc::strong_count(&state().agents[account]) == 1);
        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Stopping a freshly started session immediately after `start_inner` returns and following
    /// with a new `send` must keep the session open and finish the new turn; `teardown_fresh`
    /// must never close or remove a key already owned in `state().sessions`.
    #[test]
    fn fresh_start_stop_followed_by_send_preserves_session_and_teardown_respects_existing_owner() {
        init(|_| {});
        let dir = store::test_dir("acp-fresh-stop-then-send");
        let hosted_path = dir.join("hosted.json");
        let in_ready_model = dir.join("in-ready-model");
        let gate_model = dir.join("gate-model");
        let script = format!(
            r#"mode_calls=0; while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/new"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"sessionId\":\"s1\",\"configOptions\":[{{\"id\":\"mode\",\"category\":\"mode\",\"currentValue\":\"default\",\"options\":[{{\"value\":\"default\"}}]}}]}}}}";; *'"method":"session/set_config_option"'*'"configId":"mode"'*) mode_calls=$((mode_calls + 1)); if [ "$mode_calls" -eq 2 ]; then : > '{}'; while [ ! -f '{}' ]; do sleep 0.05; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":[{{\"id\":\"mode\",\"category\":\"mode\",\"currentValue\":\"default\",\"options\":[{{\"value\":\"default\"}}]}},{{\"id\":\"model\",\"category\":\"model\",\"currentValue\":\"gemini-4-neon\",\"options\":[{{\"value\":\"gemini-4-neon\"}}]}}]}}}}"; else echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":[{{\"id\":\"mode\",\"category\":\"mode\",\"currentValue\":\"default\",\"options\":[{{\"value\":\"default\"}}]}}]}}}}"; fi;; *'"method":"session/set_config_option"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":[{{\"id\":\"model\",\"category\":\"model\",\"currentValue\":\"gemini-4-neon\",\"options\":[{{\"value\":\"gemini-4-neon\"}}]}}]}}}}";; *'"method":"session/close"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{}}}}";; *'"method":"session/prompt"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            in_ready_model.display(),
            gate_model.display()
        );
        let account = "test-fresh-stop-then-send";
        let ag = stand_in(account, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "close": {} } });
        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "antigravity", "home": "/h" })).unwrap();

        let key = start_inner(&a, &dir, "First prompt", Some("gemini-4-neon"), None, Some(QueueAuthor::User), Some(hosted_path.clone())).unwrap();
        wait_until("fresh start blocked in ready_model", 10, || in_ready_model.exists());
        cancel(&key).unwrap();
        let sent2 = send_as(&a, &key, "Follow-up after stop", None, Some(QueueAuthor::User)).unwrap();
        assert_eq!((sent2.message.as_str(), sent2.queued), ("Sent.", None));

        // Guarded `teardown_fresh` must refuse to close or delete a key already owned in state.
        let cause = anyhow!("test error");
        assert!(!release::teardown_fresh(&ag, Harness::Antigravity, account, "s1", &dir.to_string_lossy(), Value::Null, None, &cause, false, Some(hosted_path.clone())));
        assert!(hosts(&key));

        std::fs::write(&gate_model, "go").unwrap();
        wait_until("follow-up turn finishes", 10, || !state().sessions[&key].running && Arc::strong_count(&state().agents[account]) == 2);
        assert!(hosts(&key));
        assert!(!heard(&dir).iter().any(|l| l.contains(r#""method":"session/close""#)), "must not close session after follow-up claimed it");
        let prompts: Vec<String> = heard(&dir).iter().filter_map(|l| serde_json::from_str::<Value>(l).unwrap().pointer("/params/prompt/0/text").and_then(Value::as_str).map(String::from)).collect();
        assert_eq!(prompts, vec!["Follow-up after stop"]);
        let disk: Vec<Remembered> = store::read_or_default(&hosted_path);
        assert_eq!(disk.len(), 1, "persisted row must remain intact");

        drop(ag);
        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// When fresh-start teardown cannot close the session (rejected `session/close`) or the
    /// harness retains its on-disk lock after close (Codex `Acp::holds_lock_after_close`),
    /// `start_inner` must mark the error `KeepWorktree` so `start_at` keeps any new worktree and
    /// preserve retryable ownership in `state().sessions`.
    #[test]
    fn fresh_start_rejected_close_and_lock_retaining_adapter_keep_worktree_and_retryable_ownership() {
        init(|_| {});
        // Case 1: Antigravity adapter rejects the first `session/close`, then accepts retry.
        let dir1 = store::test_dir("acp-fresh-rejected-close");
        let hosted1 = dir1.join("hosted.json");
        std::fs::write(&hosted1, "{corrupt json").unwrap();
        let script1 = r#"closes=0; while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/new"'*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"sessionId\":\"s-rej\",\"configOptions\":[]}}";; *'"method":"session/close"'*) closes=$((closes + 1)); if [ "$closes" -eq 1 ]; then echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{\"code\":-32000,\"message\":\"busy\"}}"; else echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{}}"; fi;; esac; done"#;
        let acct1 = "test-fresh-rejected-close";
        let key1 = key_of(Harness::Antigravity, acct1, "s-rej");
        stand_in(acct1, script1, &dir1);
        *state().agents[acct1].caps.lock().unwrap() = json!({ "sessionCapabilities": { "close": {} } });
        let a1: AccountCfg = serde_json::from_value(json!({ "name": acct1, "harness": "antigravity", "home": "/h" })).unwrap();

        let err1 = start_inner(&a1, &dir1, "Initial prompt", None, None, Some(QueueAuthor::User), Some(hosted1.clone())).unwrap_err();
        assert!(err1.chain().any(|c| c.is::<KeepWorktree>()), "rejected close must mark KeepWorktree: {err1:#}");
        {
            let h = &state().sessions[&key1];
            assert!(h.held && !h.loaded && !h.running, "rejected close must keep retryable held ownership: {h:?}");
        }
        // Repair `hosted.json` and verify `release::release` retries `session/close` and succeeds.
        std::fs::write(&hosted1, "[]").unwrap();
        assert!(release::release(&key1, Harness::Antigravity).unwrap());
        assert!(!hosts(&key1));
        assert_eq!(heard(&dir1).iter().filter(|l| l.contains(r#""method":"session/close""#)).count(), 2);
        state().agents.remove(acct1);
        let _ = std::fs::remove_dir_all(&dir1);

        // Case 2: Codex retains its writer lock after close (`Acp::holds_lock_after_close`).
        let dir2 = store::test_dir("acp-fresh-codex-lock");
        let hosted2 = dir2.join("hosted.json");
        std::fs::write(&hosted2, "{corrupt json").unwrap();
        let script2 = r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/new"'*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"sessionId\":\"s-codex\",\"configOptions\":[]}}";; *'"method":"session/close"'*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{}}";; esac; done"#;
        let acct2 = "test-fresh-codex-lock";
        let key2 = key_of(Harness::Codex, acct2, "s-codex");
        stand_in(acct2, script2, &dir2);
        *state().agents[acct2].caps.lock().unwrap() = json!({ "sessionCapabilities": { "close": {} } });
        let a2: AccountCfg = serde_json::from_value(json!({ "name": acct2, "harness": "codex", "home": "/h" })).unwrap();

        let err2 = start_inner(&a2, &dir2, "Initial prompt", None, None, Some(QueueAuthor::User), Some(hosted2.clone())).unwrap_err();
        assert!(err2.chain().any(|c| c.is::<KeepWorktree>()), "lock-retaining adapter must mark KeepWorktree: {err2:#}");
        assert!(err2.to_string().contains(&key2) && err2.to_string().contains(&*dir2.to_string_lossy()), "error must surface retained session key and folder: {err2:#}");
        assert!(!heard(&dir2).iter().any(|l| l.contains(r#""method":"session/close""#)), "Codex must not rely on session/close to release its lock");
        {
            let h = &state().sessions[&key2];
            assert!(h.held && h.loaded && !h.running && h.since > 0 && h.error.is_some(), "Codex must remain owned, loaded, and visible with error: {h:?}");
        }
        assert!(has_turn(&key2), "retained empty Codex session must report has_turn=true for board visibility");
        let empty_thread = crate::codex::ThreadInfo { id: "s-codex".into(), cwd: dir2.to_string_lossy().into_owned(), last_ts: now_ms(), ..Default::default() };
        let mut shown = crate::codex::session::codex_session_for(&a2, &empty_thread, None, None, Some(true), false, 0, now_ms(), None, has_turn(&key2))
            .expect("Codex board reader must keep retained empty session visible via has_turn");
        overlay(&mut shown, 0);
        assert_eq!(shown.status, Status::Error);
        assert!(shown.excerpt.as_deref().is_some_and(|e| e.contains(&key2)), "board excerpt must surface retained session: {:?}", shown.excerpt);
        state().sessions.remove(&key2);
        state().agents.remove(acct2);
        let _ = std::fs::remove_dir_all(&dir2);
    }

    /// A new session is given the name it's to go by as its title before its first prompt, where
    /// its agent takes titles (codex-acp's `session/set_title`, which keeps it from making one up
    /// from that prompt), and the start says it took it. Where the agent takes none or refuses it,
    /// or there's no name, the session starts all the same and is said not to have it, to be named
    /// once it's had a prompt (schedules/runner.rs).
    #[test]
    fn a_new_session_is_titled_before_its_first_prompt_where_its_agent_takes_titles() {
        init(|_| {});
        let ok = r#"echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{}}""#;
        let refused = r#"echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{\"code\":-32601,\"message\":\"Method not found\"}}""#;
        let titles = json!({ "sessionCapabilities": { "title": {}, "close": {} } });
        let none = json!({ "sessionCapabilities": { "close": {} } });
        for (label, caps, answer, name, named) in [
            ("taken", &titles, ok, Some("Kestrel"), true),
            ("refused", &titles, refused, Some("Kestrel"), false),
            ("untitled", &none, ok, Some("Kestrel"), false),
            ("unnamed", &titles, ok, None, false),
        ] {
            let dir = store::test_dir(&format!("acp-start-title-{label}"));
            let script = format!(
                r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/new"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"sessionId\":\"s-title\"}}}}";; *'"method":"session/set_title"'*) {answer};; *'"method":"session/prompt"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#
            );
            let account = format!("test-start-title-{label}");
            stand_in(&account, &script, &dir);
            *state().agents[&account].caps.lock().unwrap() = caps.clone();
            let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "codex", "home": dir.to_string_lossy() })).unwrap();

            let (key, took) = start_inner_with_timeout(&a, &dir, "Watch the deploys.", None, None, Some(QueueAuthor::Codealong), None, name, REQUEST_TIMEOUT, Some(dir.join("hosted.json"))).unwrap();
            assert_eq!(took, named, "{label}");
            wait_until("its first prompt", 10, || heard(&dir).iter().any(|l| l.contains(r#""method":"session/prompt""#)));
            let lines = heard(&dir);
            let at = |method: &str| lines.iter().position(|l| l.contains(&format!(r#""method":"{method}""#)));
            match at("session/set_title") {
                Some(i) => {
                    assert!(name.is_some() && caps == &titles, "{label}: titled only with a name, by an agent that takes titles");
                    assert!(lines[i].contains(r#""sessionId":"s-title""#) && lines[i].contains(r#""title":"Kestrel""#), "{label}: {}", lines[i]);
                    assert!(i < at("session/prompt").unwrap(), "{label}: titled before its first prompt");
                }
                None => assert!(name.is_none() || caps == &none, "{label}: an agent that takes titles is given the name"),
            }
            wait_until("its turn to end", 10, || state().sessions.get(&key).is_some_and(|h| !h.running));
            state().sessions.remove(&key);
            state().agents.remove(&account);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// A forked ACP session is titled via `session/set_title` right after `session/fork` when its
    /// agent advertises `title` capability. When `name` is set and `session/set_title` is
    /// unavailable or refused, `on_unnamed` runs with the copy's ID before `session/prompt` is sent.
    #[test]
    fn a_forked_session_is_titled_when_its_agent_takes_titles() {
        init(|_| {});
        let ok = r#"echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{}}""#;
        let refused = r#"echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{\"code\":-32601,\"message\":\"Session not found\"}}""#;
        let with_title = json!({ "loadSession": true, "sessionCapabilities": { "fork": {}, "title": {} } });
        let fork_only = json!({ "sessionCapabilities": { "fork": {} } });
        for (label, caps, answer, name, prompt, expect_fallback) in [
            ("taken", &with_title, ok, Some("Qdrant (fork)"), "", false),
            ("refused", &with_title, refused, Some("Qdrant (fork)"), "Go on", true),
            ("untitled", &fork_only, ok, Some("Qdrant (fork)"), "", true),
            ("unnamed", &with_title, ok, None, "", false),
        ] {
            let dir = store::test_dir(&format!("acp-fork-title-{label}"));
            let script = format!(
                r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/fork"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"sessionId\":\"s-fork\"}}}}";; *'"method":"session/set_title"'*) {answer};; *'"method":"session/load"'*|*'"method":"session/resume"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{}}}}";; *'"method":"session/prompt"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#
            );
            let account = format!("test-fork-title-{label}");
            stand_in(&account, &script, &dir);
            *state().agents[&account].caps.lock().unwrap() = caps.clone();
            let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "codex", "home": dir.to_string_lossy() })).unwrap();

            let mut fallback_id = None;
            let mut prompt_already_sent = false;
            let key = fork(&a, "s-orig", &dir, prompt, None, name, |cid| {
                fallback_id = Some(cid.to_string());
                prompt_already_sent = heard(&dir).iter().any(|l| l.contains(r#""method":"session/prompt""#));
            })
            .unwrap();
            assert_eq!(key, format!("codex:{account}:s-fork"), "{label}");
            assert_eq!(fallback_id.as_deref(), expect_fallback.then_some("s-fork"), "{label}");
            assert!(!prompt_already_sent, "{label}: fallback must run before session/prompt is sent");
            if !prompt.is_empty() {
                wait_until("its turn to end", 10, || state().sessions.get(&key).is_some_and(|h| !h.running));
            }
            let lines = heard(&dir);
            let set_title = lines.iter().find(|l| l.contains(r#""method":"session/set_title""#));
            match set_title {
                Some(line) => {
                    assert!(name.is_some() && caps == &with_title, "{label}: titled only with a name, by an agent that takes titles");
                    assert!(line.contains(r#""sessionId":"s-fork""#) && line.contains(r#""title":"Qdrant (fork)""#), "{label}: {line}");
                }
                None => assert!(name.is_none() || caps == &fork_only, "{label}: an agent that takes titles is given the name"),
            }
            state().sessions.remove(&key);
            state().agents.remove(&account);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// When `session/new` succeeds and `tune` (`session/set_config_option`) subsequently fails,
    /// `start_inner` must close the new session in the adapter and allow worktree rollback (not
    /// `KeepWorktree`), leaving nothing hosted.
    #[test]
    fn fresh_start_tune_failure_closes_new_session_and_allows_worktree_rollback() {
        init(|_| {});
        let dir = store::test_dir("acp-fresh-tune-fail");
        let hosted_path = dir.join("hosted.json");
        let script = r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/new"'*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"sessionId\":\"s-tune-fail\",\"configOptions\":[{\"id\":\"model\",\"category\":\"model\",\"currentValue\":\"other\",\"options\":[{\"value\":\"other\"},{\"value\":\"gemini-4-neon\"}]}]}}";; *'"method":"session/set_config_option"'*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{\"code\":-32000,\"message\":\"bad model\"}}";; *'"method":"session/close"'*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{}}";; esac; done"#;
        let account = "test-fresh-tune-fail";
        let key = key_of(Harness::Antigravity, account, "s-tune-fail");
        stand_in(account, script, &dir);
        *state().agents[account].caps.lock().unwrap() = json!({ "sessionCapabilities": { "close": {} } });
        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "antigravity", "home": "/h" })).unwrap();

        let err = start_inner(&a, &dir, "Initial prompt", Some("gemini-4-neon"), None, Some(QueueAuthor::User), Some(hosted_path)).unwrap_err();
        assert!(!err.chain().any(|c| c.is::<KeepWorktree>()), "cleanly closed tune failure should allow worktree rollback: {err:#}");
        assert!(!hosts(&key));
        assert!(heard(&dir).iter().any(|l| l.contains(r#""method":"session/close""#) && l.contains("s-tune-fail")), "tune failure must close the newly created session");

        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Even when `carry_on` has an empty queue (`starting_prompt` omitted), `commit_turn_start`
    /// must succeed before `session/prompt` is sent: if `hosted.json` becomes unwritable after
    /// seeding, no `session/prompt` reaches the adapter and the cut stays retryable.
    #[test]
    fn carry_on_with_empty_queue_aborts_before_prompt_when_commit_turn_start_fails() {
        init(|_| {});
        let dir = store::test_dir("acp-carry-on-empty-commit-fail");
        let hosted_path = dir.join("hosted.json");
        let in_ready_model = dir.join("in-ready-model");
        let gate_model = dir.join("gate-model");
        let script = gated_resume_ready_model_script(&in_ready_model, &gate_model);
        let account = "test-carry-on-empty-commit-fail";
        let key = key_of(Harness::Antigravity, account, "s1");
        let mut rec = Remembered::new(Harness::Antigravity, account.into(), "s1".into(), dir.to_string_lossy().into_owned());
        rec.turn = Some(1000);
        remember_in(&hosted_path, rec.clone()).unwrap();
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: account.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: false,
                cut_off: Some(1000),
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        stand_in(account, &script, &dir);
        *state().agents[account].caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "antigravity", "home": "/h" })).unwrap();

        let make_board = || {
            let mut s = crate::fixtures::session(&key);
            s.live = false;
            s.harness = Harness::Antigravity;
            s.account = account.into();
            s.last_prompt_at = 1000;
            s.last_activity = 5000;
            overlay(&mut s, 0);
            crate::model::Board { lanes: vec![crate::fixtures::lane(&dir.to_string_lossy(), vec![s])], ..Default::default() }
        };
        let mut continuer = crate::reconnect::Continuer::default();
        let t0 = 10_000;
        let due1 = continuer.due(&make_board(), t0, true);
        assert_eq!(due1.jobs.len(), 1);
        let res = carry_on(&a, &key, crate::start::CARRY_ON, None, due1.jobs[0].at).unwrap();
        assert!(matches!(res, CarriedOn::Sent(_)));
        // Reconnect records Went::Sent as soon as `carry_on` returns before worker commit runs.
        continuer.told(&due1.jobs[0], crate::reconnect::Went::Sent, t0);
        wait_until("carry_on blocked at ready_model", 10, || in_ready_model.exists());

        // Corrupt `hosted.json` AFTER seeding succeeded so `commit_turn_start` fails with an empty queue.
        std::fs::write(&hosted_path, "{corrupt json").unwrap();
        std::fs::write(&gate_model, "go").unwrap();
        wait_until("carry_on worker aborts before prompt", 10, || !state().sessions[&key].running && Arc::strong_count(&state().agents[account]) == 1);

        let prompts: Vec<String> = heard(&dir).iter().filter_map(|l| serde_json::from_str::<Value>(l).unwrap().pointer("/params/prompt/0/text").and_then(Value::as_str).map(String::from)).collect();
        assert!(prompts.is_empty(), "failed commit_turn_start must abort before sending session/prompt: {prompts:?}");
        let h = state().sessions[&key].clone();
        assert_eq!(h.cut_off, Some(1000), "aborted carry_on must restore cut_off for retry");
        assert_eq!(h.claimed_cut, None);
        assert!(h.returned.is_empty(), "generated Carry on must not land in user's reply box");

        // `Continuer` must consume the pre-dispatch abort signal, arm a `WakeTimer` deadline, and
        // produce the retry job when `woke` fires on the exact same unchanged board revision.
        let _ = std::fs::remove_file(&hosted_path);
        remember_in(&hosted_path, rec).unwrap();
        let board_after = make_board();
        assert!(continuer.due(&board_after, t0 + 1_000, true).jobs.is_empty(), "first poll after abort arms retry backoff");
        let wake_at = continuer.wake().expect("Continuer must schedule a WakeTimer for the retry deadline");
        assert!(wake_at > t0 + 1_000);
        let (due_retry, _) = continuer.woke(wake_at, &board_after, wake_at, true);
        assert_eq!(due_retry.jobs.len(), 1, "Continuer::woke must re-schedule carry_on on an unchanged board");

        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Calling public `cancel` while `carry_on` is pre-dispatch (`ready_model`) must retire the
    /// old cut marker in `hosted.json` with a pause marker so a cold reload schedules no recovery.
    #[test]
    fn carry_on_cancel_at_ready_model_retires_cut_marker_across_cold_reload() {
        init(|_| {});
        let dir = store::test_dir("acp-carry-on-cancel-retires-cut");
        let hosted_path = dir.join("hosted.json");
        let in_ready_model = dir.join("in-ready-model");
        let gate_model = dir.join("gate-model");
        let script = gated_resume_ready_model_script(&in_ready_model, &gate_model);
        let account = "test-carry-on-cancel-retires";
        let key = key_of(Harness::Antigravity, account, "s1");
        let mut rec = Remembered::new(Harness::Antigravity, account.into(), "s1".into(), dir.to_string_lossy().into_owned());
        rec.turn = Some(1000);
        remember_in(&hosted_path, rec).unwrap();
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: account.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: false,
                cut_off: Some(1000),
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        stand_in(account, &script, &dir);
        *state().agents[account].caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "antigravity", "home": "/h" })).unwrap();

        let res = carry_on(&a, &key, crate::start::CARRY_ON, None, 1000).unwrap();
        assert!(matches!(res, CarriedOn::Sent(_)));
        wait_until("carry_on blocked at ready_model", 10, || in_ready_model.exists());

        cancel(&key).unwrap();
        std::fs::write(&gate_model, "go").unwrap();
        wait_until("cancelled carry_on worker exits", 10, || !state().sessions[&key].running && Arc::strong_count(&state().agents[account]) == 1);

        let prompts: Vec<String> = heard(&dir).iter().filter_map(|l| serde_json::from_str::<Value>(l).unwrap().pointer("/params/prompt/0/text").and_then(Value::as_str).map(String::from)).collect();
        assert!(prompts.is_empty());

        let disk = load_remembered_in(&hosted_path, now_ms());
        assert_eq!(disk.len(), 1);
        assert_eq!(disk[0].turn, None, "Stop during pre-dispatch carry_on must clear old cut marker on disk");
        assert!(disk[0].paused_turn.is_some(), "Stop must persist a pause marker");

        let reloaded = disk[0].clone().into_hosted(now_ms());
        assert_eq!(reloaded.cut_off, None);
        assert!(reloaded.not_cut_off.is_some());
        state().sessions.insert(key.clone(), reloaded);
        state().agents.remove(account);
        let mut s = crate::fixtures::session(&key);
        s.live = false;
        s.harness = Harness::Antigravity;
        s.account = account.into();
        s.last_prompt_at = 1000;
        s.last_activity = 5000;
        overlay(&mut s, 0);
        assert_eq!(s.cut_off, None);
        assert!(!codealong_core::board::cut_off_here(&s), "cold reload after Stop must schedule no recovery");

        state().sessions.remove(&key);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// When a session's row is missing in `hosted.json` during pre-dispatch `carry_on`, seeding
    /// (even with an empty queue, and with queued follow-ups) must reconstruct the row with the
    /// original cut marker so a cold reload before dispatch preserves recovery and queued prompts.
    #[test]
    fn carry_on_with_missing_hosted_row_reconstructs_cut_marker_for_cold_reload() {
        init(|_| {});
        let dir = store::test_dir("acp-carry-on-missing-row");
        let hosted_path = dir.join("hosted.json");
        std::fs::write(&hosted_path, "[]").unwrap();
        let in_ready_model = dir.join("in-ready-model");
        let gate_model = dir.join("gate-model");
        let script = gated_resume_ready_model_script(&in_ready_model, &gate_model);
        let account = "test-carry-on-missing-row";
        let key = key_of(Harness::Antigravity, account, "s1");
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: account.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: false,
                cut_off: Some(1000),
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        stand_in(account, &script, &dir);
        *state().agents[account].caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "antigravity", "home": "/h" })).unwrap();

        let res = carry_on(&a, &key, crate::start::CARRY_ON, None, 5000).unwrap();
        assert!(matches!(res, CarriedOn::Sent(_)));
        wait_until("carry_on blocked at ready_model", 10, || in_ready_model.exists());

        // Even with an empty queue, seeding must have reconstructed the missing row with the original cut.
        let disk_empty: Vec<Remembered> = store::read_or_default(&hosted_path);
        assert_eq!(disk_empty.len(), 1, "missing recovery row must be created even with an empty queue");
        assert_eq!(disk_empty[0].turn, Some(1000));
        assert!(disk_empty[0].queue.is_empty());

        // Wipe `hosted.json` again and queue follow-up B while still pre-dispatch: the reconstructed
        // row must carry BOTH `turn == Some(1000)` and `queue == [B]`, so cold reload keeps recovery
        // and leaves B queued instead of returning B to the composer.
        std::fs::write(&hosted_path, "[]").unwrap();
        let s_b = send_as(&a, &key, "Follow-up B", None, Some(QueueAuthor::User)).unwrap();
        assert!(s_b.queued.is_some());
        let disk_with_b: Vec<Remembered> = store::read_or_default(&hosted_path);
        assert_eq!(disk_with_b.len(), 1);
        assert_eq!(disk_with_b[0].turn, Some(1000));
        assert_eq!(disk_with_b[0].queue.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["Follow-up B"]);

        let reloaded = disk_with_b[0].clone().into_hosted(now_ms());
        assert_eq!(reloaded.cut_off, Some(1000));
        assert_eq!(reloaded.queue.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["Follow-up B"]);
        assert!(reloaded.returned.is_empty());

        let _ = state().sessions.get(&key).and_then(|h| h.turn.clone()).map(|t| t.stop());
        std::fs::write(&gate_model, "go").unwrap();
        wait_until("worker exits", 10, || Arc::strong_count(&state().agents[account]) == 1);
        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Pre-dispatch Stop during `carry_on` must fail when `hosted.json` cannot persist the pause,
    /// and retrying Stop after repairing `hosted.json` (even if the row was missing) must flush
    /// the pause marker + returned queue so cold reload schedules no recovery.
    #[test]
    fn carry_on_cancel_at_ready_model_failed_write_surfaces_error_and_retries_after_repair() {
        init(|_| {});
        let dir = store::test_dir("acp-carry-on-cancel-fail-retry");
        let hosted_path = dir.join("hosted.json");
        let in_ready_model = dir.join("in-ready-model");
        let gate_model = dir.join("gate-model");
        let script = gated_resume_ready_model_script(&in_ready_model, &gate_model);
        let account = "test-carry-on-cancel-fail-retry";
        let key = key_of(Harness::Antigravity, account, "s1");
        let mut rec = Remembered::new(Harness::Antigravity, account.into(), "s1".into(), dir.to_string_lossy().into_owned());
        rec.turn = Some(1000);
        remember_in(&hosted_path, rec).unwrap();
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: account.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: false,
                cut_off: Some(1000),
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        stand_in(account, &script, &dir);
        *state().agents[account].caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "antigravity", "home": "/h" })).unwrap();

        assert!(matches!(carry_on(&a, &key, crate::start::CARRY_ON, None, 1000).unwrap(), CarriedOn::Sent(_)));
        wait_until("blocked at ready_model", 10, || in_ready_model.exists());
        assert!(send_as(&a, &key, "Queued user prompt", None, Some(QueueAuthor::User)).unwrap().queued.is_some());

        // Corrupt `hosted.json`: Stop must report the write failure instead of returning Ok.
        std::fs::write(&hosted_path, "{corrupt json").unwrap();
        assert!(cancel(&key).is_err(), "Stop must fail when pause persistence fails");
        std::fs::write(&gate_model, "go").unwrap();
        wait_until("worker exits without sending", 10, || !state().sessions[&key].running && Arc::strong_count(&state().agents[account]) == 1);

        // A subsequent send that also fails on corrupt `hosted.json` must NOT clear `unflushed_pause`.
        assert!(send_as(&a, &key, "Failed follow-up send", None, Some(QueueAuthor::User)).is_err());
        assert!(state().sessions[&key].unflushed_pause.is_some(), "failed send must retain unflushed_pause");

        // Repair `hosted.json` to an empty array (missing row) and retry Stop: must recreate the
        // row with both `paused_turn` and the returned user prompt.
        std::fs::write(&hosted_path, "[]").unwrap();
        cancel(&key).unwrap();
        let disk = load_remembered_in(&hosted_path, now_ms());
        assert_eq!(disk.len(), 1);
        assert_eq!(disk[0].turn, None);
        assert!(disk[0].paused_turn.is_some());
        assert_eq!(disk[0].returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["Queued user prompt"]);

        let reloaded = disk[0].clone().into_hosted(now_ms());
        assert_eq!(reloaded.cut_off, None);
        assert!(reloaded.not_cut_off.is_some());
        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `session/new` timing out after writing to the pipe, exiting after receiving the request, or
    /// replying without `sessionId` leaves creation uncertain (`KeepWorktree`), while an explicit
    /// JSON-RPC refusal or a proven zero-byte write allows worktree rollback.
    #[test]
    fn fresh_start_session_new_timeout_keeps_worktree_while_refusal_and_closed_allow_rollback() {
        init(|_| {});
        // Case 1: response timeout AFTER `session/new` is written under a single deadline -> KeepWorktree.
        let dir1 = store::test_dir("acp-new-timeout");
        let acct1 = "test-new-timeout";
        let saw_new = dir1.join("saw-new");
        let script1 = format!(r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; : > '{}'; sleep 30; done"#, saw_new.display());
        stand_in(acct1, &script1, &dir1);
        let a1: AccountCfg = serde_json::from_value(json!({ "name": acct1, "harness": "antigravity", "home": "/h" })).unwrap();
        let err1 = start_inner_with_timeout(&a1, &dir1, "hi", None, None, None, None, None, Duration::from_millis(150), None).unwrap_err();
        assert!(err1.chain().any(|c| c.is::<KeepWorktree>()), "timeout after session/new write must KeepWorktree: {err1:#}");
        wait_until("adapter reads session/new", 10, || saw_new.exists());
        assert!(heard(&dir1).iter().any(|l| l.contains(r#""method":"session/new""#)), "request must have reached adapter pipe");
        state().agents.remove(acct1);
        let _ = std::fs::remove_dir_all(&dir1);

        // Case 2: explicit JSON-RPC refusal -> safe to roll back (NOT KeepWorktree).
        let dir2 = store::test_dir("acp-new-refused");
        let acct2 = "test-new-refused";
        let script2 = r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{"id":\([0-9]*\),.*/\1/p'); echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{\"code\":-32000,\"message\":\"denied\"}}"; done"#;
        stand_in(acct2, script2, &dir2);
        let a2: AccountCfg = serde_json::from_value(json!({ "name": acct2, "harness": "antigravity", "home": "/h" })).unwrap();
        let err2 = start_inner_with_timeout(&a2, &dir2, "hi", None, None, None, None, None, Duration::from_secs(5), None).unwrap_err();
        assert!(!err2.chain().any(|c| c.is::<KeepWorktree>()), "explicit refusal must allow worktree rollback: {err2:#}");
        state().agents.remove(acct2);
        let _ = std::fs::remove_dir_all(&dir2);

        // Case 3: dead adapter (proven zero-byte write) -> safe to roll back (`keep_worktree == false`).
        let dir3 = store::test_dir("acp-new-closed");
        let acct3 = "test-new-closed";
        let ag3 = stand_in(acct3, "exit 0", &dir3);
        wait_until("closed adapter exits", 10, || ag3.client.is_closed());
        let (_, keep3) = request_new_session_with(&ag3, acct3, &dir3, None, Duration::from_secs(5)).unwrap_err();
        assert!(!keep3, "zero-byte/closed failure must allow worktree rollback");
        drop(ag3);
        state().agents.remove(acct3);
        let _ = std::fs::remove_dir_all(&dir3);

        // Case 4: adapter records creation and exits before replying -> KeepWorktree.
        let dir4 = store::test_dir("acp-new-exits-mid-call");
        let acct4 = "test-new-exits-mid-call";
        let created_marker = dir4.join("created-before-exit");
        let script4 = format!(r#"read -r line; : > '{}'; exit 1"#, created_marker.display());
        stand_in(acct4, &script4, &dir4);
        let a4: AccountCfg = serde_json::from_value(json!({ "name": acct4, "harness": "antigravity", "home": "/h" })).unwrap();
        let err4 = start_inner_with_timeout(&a4, &dir4, "hi", None, None, None, None, None, Duration::from_secs(5), None).unwrap_err();
        assert!(created_marker.exists(), "adapter received session/new before exiting");
        assert!(err4.chain().any(|c| c.is::<KeepWorktree>()), "exit after receiving session/new must KeepWorktree: {err4:#}");
        state().agents.remove(acct4);
        let _ = std::fs::remove_dir_all(&dir4);

        // Case 5: success reply missing `sessionId` -> KeepWorktree.
        let dir5 = store::test_dir("acp-new-missing-id");
        let acct5 = "test-new-missing-id";
        let script5 = r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{"id":\([0-9]*\),.*/\1/p'); echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{}}"; done"#;
        let ag5 = stand_in(acct5, script5, &dir5);
        let a5: AccountCfg = serde_json::from_value(json!({ "name": acct5, "harness": "antigravity", "home": "/h" })).unwrap();
        let err5 = start_inner_with_timeout(&a5, &dir5, "hi", None, None, None, None, None, Duration::from_secs(5), None).unwrap_err();
        assert!(err5.chain().any(|c| c.is::<KeepWorktree>()), "reply missing sessionId must KeepWorktree: {err5:#}");

        // Case 6: deterministic check that write and reply phases share ONE absolute deadline
        // (advancing the clock during `start` must not give `finish` a fresh budget).
        let (mut write_deadline, mut reply_deadline) = (None, None);
        let (_tx, rx) = std::sync::mpsc::channel();
        let (_, keep6) = request_new_session_via(
            &ag5,
            acct5,
            &dir5,
            None,
            Duration::from_secs(90),
            |_m, _p, d| {
                write_deadline = Some(d);
                std::thread::sleep(Duration::from_millis(5));
                Ok((1, rx))
            },
            |_id, _rx, d| {
                reply_deadline = Some(d);
                Err(rpc::Failure::Timeout)
            },
        )
        .unwrap_err();
        assert!(keep6, "timeout after write must keep worktree");
        assert!(write_deadline.is_some());
        assert_eq!(write_deadline, reply_deadline, "write and reply phases must share one absolute deadline");

        drop(ag5);
        state().agents.remove(acct5);
        let _ = std::fs::remove_dir_all(&dir5);
    }

    /// `start_inner` reserves the new key (`deleting: true`) immediately after `session/new` so a
    /// concurrent `adopt_status` while `session/close` is pending is rejected instead of racing
    /// with teardown.
    #[test]
    fn fresh_start_reserves_key_across_pending_close_blocking_concurrent_adopt() {
        init(|_| {});
        let dir = store::test_dir("acp-fresh-reserve-close");
        let hosted_path = dir.join("hosted.json");
        let in_close = dir.join("in-close");
        let gate_close = dir.join("gate-close");
        let script = format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/new"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"sessionId\":\"s-race\",\"configOptions\":[{{\"id\":\"model\",\"category\":\"model\",\"currentValue\":\"other\",\"options\":[{{\"value\":\"other\"}},{{\"value\":\"gemini-4-neon\"}}]}}]}}}}";; *'"method":"session/set_config_option"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{{\"code\":-32000,\"message\":\"bad\"}}}}";; *'"method":"session/close"'*) : > '{}'; while [ ! -f '{}' ]; do sleep 0.05; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{}}}}";; esac; done"#,
            in_close.display(),
            gate_close.display()
        );
        let account = "test-fresh-reserve-close";
        let key = key_of(Harness::Antigravity, account, "s-race");
        stand_in(account, &script, &dir);
        *state().agents[account].caps.lock().unwrap() = json!({ "sessionCapabilities": { "close": {} } });
        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "antigravity", "home": "/h" })).unwrap();

        let a1 = a.clone();
        let d1 = dir.clone();
        let hp1 = hosted_path.clone();
        let starter = std::thread::spawn(move || start_inner(&a1, &d1, "Prompt", Some("gemini-4-neon"), None, Some(QueueAuthor::User), Some(hp1)));
        wait_until("teardown entered session/close", 10, || in_close.exists());

        // Concurrent adoption during pending `session/close` must see the `deleting` reservation.
        let (adopt_err, claimed) = adopt_status(&a, "s-race", &dir, "Adopted prompt", None, None, Some(QueueAuthor::User)).unwrap_err();
        assert!(claimed && adopt_err.to_string().contains("archived"), "expected deleting reservation: ({claimed}, {adopt_err:#})");

        std::fs::write(&gate_close, "go").unwrap();
        let start_err = starter.join().unwrap().unwrap_err();
        assert!(!start_err.chain().any(|c| c.is::<KeepWorktree>()));
        assert!(!hosts(&key));

        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// For a harness-inferred cut (`h.cut_off == None`), if Stop wins after the seed write fails
    /// and before `abandon_with` runs, `abandon_with` must NOT restore `h.cut_off` or clear
    /// `h.claimed_cut`.
    #[test]
    fn carry_on_harness_inferred_seed_failure_after_stop_does_not_restore_cut() {
        init(|_| {});
        let dir = store::test_dir("acp-carry-on-stop-before-abandon");
        let hosted_path = dir.join("hosted.json");
        let account = "test-carry-on-stop-before-abandon";
        let key = key_of(Harness::Antigravity, account, "s1");
        remember_in(&hosted_path, Remembered::new(Harness::Antigravity, account.into(), "s1".into(), dir.to_string_lossy().into_owned())).unwrap();
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: account.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: false,
                cut_off: None,
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "antigravity", "home": "/h" })).unwrap();
        let (was, was_claimed, was_shown, turn) = {
            let mut st = state();
            let mut held = None;
            match send_begin_under_lock(&mut st, &a, &key, None, false, &mut held, Some(5000), false).unwrap() {
                Begin::Start(_, _, _, was, was_claimed, was_shown, turn) => (was, was_claimed, was_shown, turn),
                other => panic!("expected Begin::Start, got {other:?}"),
            }
        };
        // Simulate `load` completing (`h.loaded = true`), then Stop winning after seed write fails
        // and right before `abandon_with` runs.
        set(&key, |h| { h.loaded = true; h.held = true; h.loading = 0; });
        cancel(&key).unwrap();
        abandon_with(&key, &turn, was, Some((was_claimed, was_shown, Some(5000))), &anyhow!("disk full"));

        let h = state().sessions[&key].clone();
        assert_eq!(h.cut_off, None, "Stop winning before abandon_with must prevent restoring cut_off");
        assert_eq!(h.claimed_cut, Some(5000), "Stop winning before abandon_with must keep claimed_cut intact");
        assert!(h.not_cut_off.is_some());

        // Case 2: If `turn` was already sent and cancelled via the dispatched-turn path,
        // `abandon_with` checking `turn.stop()` under `state()` must not overwrite Stop's pause.
        let (was2, was_claimed2, was_shown2, turn2) = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            h.loaded = false;
            h.since = 0;
            h.not_cut_off = None;
            h.claimed_cut = None;
            h.claimed_cut_turn = None;
            let mut held = None;
            match send_begin_under_lock(&mut st, &a, &key, None, false, &mut held, Some(6000), false).unwrap() {
                Begin::Start(_, _, _, was, was_claimed, was_shown, turn) => (was, was_claimed, was_shown, turn),
                other => panic!("expected Begin::Start, got {other:?}"),
            }
        };
        assert!(turn2.send());
        turn2.mark_cancelled();
        set(&key, |h| h.not_cut_off = Some(6500));
        abandon_with(&key, &turn2, was2, Some((was_claimed2, was_shown2, Some(6000))), &anyhow!("disk full"));
        {
            let h = &state().sessions[&key];
            assert_eq!(h.cut_off, None, "abandon_with must not overwrite a cancelled dispatched turn");
            assert_eq!(h.not_cut_off, Some(6500));
        }

        state().sessions.remove(&key);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// If the adapter exits while `carry_on` is blocked in `ready_model`, `let_go` must restore
    /// `cut_off`, clear `claimed_cut`, and signal `take_carry_on_aborted` so a replacement adapter
    /// in the same server process can retry the original cut.
    #[test]
    fn carry_on_adapter_exit_during_ready_model_restores_cut_for_replacement_adapter() {
        init(|_| {});
        let dir = store::test_dir("acp-carry-on-exit-ready-model");
        let hosted_path = dir.join("hosted.json");
        let in_ready_model = dir.join("in-ready-model");
        let gate_model = dir.join("gate-model");
        let script = gated_resume_ready_model_script(&in_ready_model, &gate_model);
        let account = "test-carry-on-exit-ready-model";
        let key = key_of(Harness::Antigravity, account, "s1");
        let mut rec = Remembered::new(Harness::Antigravity, account.into(), "s1".into(), dir.to_string_lossy().into_owned());
        rec.turn = Some(1000);
        remember_in(&hosted_path, rec).unwrap();
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: account.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: false,
                cut_off: Some(1000),
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        let ag1 = stand_in(account, &script, &dir);
        *ag1.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "antigravity", "home": "/h" })).unwrap();

        assert!(matches!(carry_on(&a, &key, crate::start::CARRY_ON, None, 5000).unwrap(), CarriedOn::Sent(_)));
        wait_until("blocked in ready_model", 10, || in_ready_model.exists());

        // Simulate adapter crash during `ready_model`.
        let _ = crate::os::procs::signal(ag1.client.pid(), crate::os::procs::Signal::Kill);
        wait_until("let_go clears running after adapter exit", 10, || !state().sessions[&key].running);
        drop(ag1);

        {
            let h = state().sessions[&key].clone();
            assert_eq!(h.cut_off, Some(1000), "adapter exit during ready_model must restore cut_off");
            assert_eq!(h.claimed_cut, None, "adapter exit during ready_model must release claimed_cut");
            assert_eq!(h.recovering_cut, None);
        }
        assert!(take_carry_on_aborted(&key));

        // Install a replacement adapter and retry the original cut timestamp in the same process.
        std::fs::write(&gate_model, "go").unwrap();
        let ag2 = stand_in(account, &script, &dir);
        *ag2.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let retry = carry_on(&a, &key, crate::start::CARRY_ON, None, 5000).unwrap();
        assert!(matches!(retry, CarriedOn::Sent(_)), "replacement adapter must retry original cut");
        wait_until("replacement carry_on finishes", 10, || !state().sessions[&key].running && Arc::strong_count(&state().agents[account]) == 2);
        let prompts: Vec<String> = heard(&dir).iter().filter_map(|l| serde_json::from_str::<Value>(l).unwrap().pointer("/params/prompt/0/text").and_then(Value::as_str).map(String::from)).collect();
        assert_eq!(prompts, vec![crate::start::CARRY_ON]);

        drop(ag2);
        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// On a refreshed Claude row that starts `live: true` from its registry entry, `overlay_at`
    /// must clear `live`/`pid` when the idle worker belongs to our live adapter after a failed
    /// post-load `carry_on`, while leaving an independently running terminal session AND an
    /// independently live PID-less session (e.g. Antigravity app) `live: true`.
    #[test]
    #[cfg_attr(windows, ignore = "Git Bash starts a background job by fork and exec, whose Windows parent is gone by then, so nothing climbs to its shell")]
    fn overlay_clears_claude_adapter_owned_idle_worker_on_failed_cut_but_keeps_independent_terminal() {
        init(|_| {});
        let dir = store::test_dir("acp-overlay-claude-worker");
        let child_pid_file = dir.join("child-pid");
        let script = format!("sleep 30 & echo {} > '{}'; while IFS= read -r line; do :; done", crate::procs::LAST_PID, child_pid_file.display());
        let account = "test-overlay-claude-worker";
        let key = key_of(Harness::Claude, account, "s1");
        let ag = stand_in(account, &script, &dir);
        wait_until("stand-in child spawned", 10, || std::fs::read_to_string(&child_pid_file).is_ok_and(|s| s.ends_with('\n')));
        let child_pid: u32 = std::fs::read_to_string(&child_pid_file).unwrap().trim().parse().unwrap();
        wait_until("stand-in child listed", 10, || runs(child_pid));

        state().sessions.insert(
            key.clone(),
            Hosted { account: account.into(), id: "s1".into(), cwd: "/w".into(), loaded: true, held: true, cut_off: Some(1000), ..Default::default() },
        );

        // Case 1: Idle worker owned by our live adapter (Claude registry entry).
        let mut s_worker = crate::fixtures::session(&key);
        s_worker.live = true;
        s_worker.pid = Some(child_pid);
        s_worker.status = Status::Idle;
        s_worker.last_prompt_at = 1000;
        s_worker.last_activity = 5000;
        overlay(&mut s_worker, 0);
        assert!(!s_worker.live, "idle adapter-owned worker must not mask failed post-load cut");
        assert_eq!(s_worker.pid, None);
        assert_eq!(s_worker.cut_off, Some(5000));
        assert!(codealong_core::board::cut_off_here(&s_worker));

        // Case 2: Independently running process (PID 1 is not a child of our adapter).
        let mut s_indep = crate::fixtures::session(&key);
        s_indep.live = true;
        s_indep.pid = Some(1);
        s_indep.status = Status::Idle;
        s_indep.last_prompt_at = 1000;
        s_indep.last_activity = 5000;
        overlay(&mut s_indep, 0);
        assert!(s_indep.live, "independent terminal session must remain live");
        assert_eq!(s_indep.pid, Some(1));
        assert_eq!(s_indep.cut_off, None);
        assert!(!codealong_core::board::cut_off_here(&s_indep));

        // Case 3: Independently live PID-less session (e.g. Antigravity app) must remain live.
        let mut s_pidless = crate::fixtures::session(&key);
        s_pidless.live = true;
        s_pidless.pid = None;
        s_pidless.status = Status::Idle;
        s_pidless.last_prompt_at = 1000;
        s_pidless.last_activity = 5000;
        overlay(&mut s_pidless, 0);
        assert!(s_pidless.live, "independently live PID-less row must remain live");
        assert_eq!(s_pidless.cut_off, None);
        assert!(!codealong_core::board::cut_off_here(&s_pidless));

        let _ = crate::os::procs::signal(child_pid, crate::os::procs::Signal::Terminate);
        drop(ag);
        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// For a harness-inferred cut with an existing unmarked `hosted.json` row (`turn == None`),
    /// queueing follow-ups during pre-dispatch `carry_on` must apply the recovery cut marker to
    /// that existing row while respecting any newer pause marker.
    #[test]
    fn carry_on_existing_unmarked_row_applies_recovery_cut_and_respects_newer_pause() {
        init(|_| {});
        let dir = store::test_dir("acp-carry-on-existing-unmarked");
        let hosted_path = dir.join("hosted.json");
        let in_ready_model = dir.join("in-ready-model");
        let gate_model = dir.join("gate-model");
        let script = gated_resume_ready_model_script(&in_ready_model, &gate_model);
        let account = "test-carry-on-existing-unmarked";
        let key = key_of(Harness::Antigravity, account, "s1");
        remember_in(&hosted_path, Remembered::new(Harness::Antigravity, account.into(), "s1".into(), dir.to_string_lossy().into_owned())).unwrap();
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: account.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: false,
                cut_off: None,
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        stand_in(account, &script, &dir);
        *state().agents[account].caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "antigravity", "home": "/h" })).unwrap();

        assert!(matches!(carry_on(&a, &key, crate::start::CARRY_ON, None, 5000).unwrap(), CarriedOn::Sent(_)));
        wait_until("blocked in ready_model", 10, || in_ready_model.exists());
        assert!(send_as(&a, &key, "User B", None, Some(QueueAuthor::User)).unwrap().queued.is_some());
        assert!(send_as(&a, &key, &by_codealong("Auto C"), None, Some(QueueAuthor::Codealong)).unwrap().queued.is_some());

        let disk: Vec<Remembered> = store::read_or_default(&hosted_path);
        assert_eq!(disk[0].turn, Some(5000), "existing unmarked row must receive recovery cut marker");
        let reloaded = disk[0].clone().into_hosted(now_ms());
        assert_eq!(reloaded.cut_off, Some(5000));
        assert_eq!(reloaded.queue.len(), 2, "cold reload must retain both user and automated follow-ups");
        assert!(reloaded.returned.is_empty());

        // Newer pause on disk (`paused_turn = 9000 > 5000`) must NOT be overwritten by older `recovering_cut`.
        note_turn_in(&hosted_path, account, "s1", 9000, TurnMark::Paused(9000)).unwrap();
        let sync = lock_turn_sync();
        let w = remember::queue_write_for(&key, &state().sessions[&key], None, None).unwrap();
        remember::write_queue(&sync, &key, &w).unwrap();
        drop(sync);
        let after_pause: Vec<Remembered> = store::read_or_default(&hosted_path);
        assert_eq!(after_pause[0].turn, None);
        assert_eq!(after_pause[0].paused_turn, Some(9000));

        let _ = state().sessions.get(&key).and_then(|h| h.turn.clone()).map(|t| t.stop());
        std::fs::write(&gate_model, "go").unwrap();
        wait_until("worker exits", 10, || Arc::strong_count(&state().agents[account]) == 1);
        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An empty-prompt `start_inner` (used before switching mode) must persist `hosted.json` with
    /// checked writes and tear down the adapter session on failure instead of returning `Ok`.
    #[test]
    fn fresh_empty_prompt_start_with_unwritable_hosted_json_fails_and_tears_down() {
        init(|_| {});
        let dir = store::test_dir("acp-fresh-empty-unwritable");
        let hosted_path = dir.join("hosted.json");
        std::fs::write(&hosted_path, "{corrupt json").unwrap();
        let script = r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/new"'*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"sessionId\":\"s-empty\",\"configOptions\":[]}}";; *'"method":"session/close"'*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{}}";; esac; done"#;
        let account = "test-fresh-empty-unwritable";
        let key = key_of(Harness::Antigravity, account, "s-empty");
        stand_in(account, script, &dir);
        *state().agents[account].caps.lock().unwrap() = json!({ "sessionCapabilities": { "close": {} } });
        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "antigravity", "home": "/h" })).unwrap();

        let err = start_inner(&a, &dir, "", None, None, None, Some(hosted_path)).unwrap_err();
        assert!(!err.chain().any(|c| c.is::<KeepWorktree>()));
        assert!(!hosts(&key));
        assert!(heard(&dir).iter().any(|l| l.contains(r#""method":"session/close""#) && l.contains("s-empty")));

        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Two distinct cuts within 5 minutes (`CUT_OFF_PROMPT_MS`): a stale `carry_on` for the first
    /// cut must NOT claim the second cut even when the second cut's failed pickup left the adapter
    /// loaded; only the second cut's timestamp is accepted.
    #[test]
    fn stale_carry_on_within_five_minutes_cannot_claim_newer_cut_off_turn() {
        init(|_| {});
        let dir = store::test_dir("acp-stale-carry-on-two-cuts");
        let hosted_path = dir.join("hosted.json");
        let script = r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/prompt"'*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"stopReason\":\"end_turn\"}}";; esac; done"#;
        let account = "test-stale-carry-on-two-cuts";
        let key = key_of(Harness::Antigravity, account, "s1");
        let cut1_start = 10_000;
        let cut1_shown = 10_500;
        let cut2_start = 190_000; // 3 minutes later (< 5-minute CUT_OFF_PROMPT_MS)
        let cut2_shown = 195_000;
        let mut rec = Remembered::new(Harness::Antigravity, account.into(), "s1".into(), dir.to_string_lossy().into_owned());
        rec.turn = Some(cut2_start);
        remember_in(&hosted_path, rec).unwrap();
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: account.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                cut_off: Some(cut2_start),
                claimed_cut: None,
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        stand_in(account, script, &dir);
        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "antigravity", "home": "/h" })).unwrap();

        // Overlay publishes the second cut's exact `s.last_activity` (`cut2_shown`).
        let mut s = crate::fixtures::session(&key);
        s.live = false;
        s.harness = Harness::Antigravity;
        s.account = account.into();
        s.last_prompt_at = cut2_start;
        s.last_activity = cut2_shown;
        overlay(&mut s, 0);
        assert_eq!(s.cut_off, Some(cut2_shown));
        let _ = cut1_start;

        // Stale Carry on for cut 1 (only 3 minutes earlier) must return AlreadyGoing and send nothing.
        let stale = carry_on(&a, &key, crate::start::CARRY_ON, None, cut1_shown).unwrap();
        assert!(matches!(stale, CarriedOn::AlreadyGoing), "stale cut within 5m must not claim newer cut");
        assert!(heard(&dir).is_empty(), "stale carry_on must send nothing to adapter");

        // Legitimate Carry on for cut 2 succeeds on the live adapter.
        let current = carry_on(&a, &key, crate::start::CARRY_ON, None, cut2_shown).unwrap();
        assert!(matches!(current, CarriedOn::Sent(_)));
        wait_until("cut 2 carry_on finishes", 10, || !state().sessions[&key].running && Arc::strong_count(&state().agents[account]) == 1);
        let prompts: Vec<String> = heard(&dir).iter().filter_map(|l| serde_json::from_str::<Value>(l).unwrap().pointer("/params/prompt/0/text").and_then(Value::as_str).map(String::from)).collect();
        assert_eq!(prompts, vec![crate::start::CARRY_ON]);

        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Two distinct cuts that display the same transcript `s.last_activity` (when the first
    /// recovery turn reaches the adapter and crashes before updating the transcript) must each be
    /// dispatched once by `reconnect::Continuer` and accepted by `carry_on`, while suppressing
    /// repeated scans of either cut.
    #[test]
    fn two_distinct_cuts_sharing_last_activity_both_accept_carry_on() {
        init(|_| {});
        let dir = store::test_dir("acp-two-cuts-same-activity");
        let hosted_path = dir.join("hosted.json");
        let saw_prompt = dir.join("saw-prompt");
        let script1 = format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":[]}}}}";; *'"method":"session/prompt"'*) : > '{}'; sleep 10;; esac; done"#,
            saw_prompt.display()
        );
        let script2 = r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"configOptions\":[]}}";; *'"method":"session/prompt"'*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"stopReason\":\"end_turn\"}}";; esac; done"#;
        let account = "test-two-cuts-same-activity";
        let key = key_of(Harness::Antigravity, account, "s1");
        let base = now_ms();
        let cut1_turn = base - 10_000;
        let shown = base - 5_000;
        let mut rec = Remembered::new(Harness::Antigravity, account.into(), "s1".into(), dir.to_string_lossy().into_owned());
        rec.turn = Some(cut1_turn);
        remember_in(&hosted_path, rec).unwrap();
        state().sessions.insert(
            key.clone(),
            Hosted { account: account.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), cut_off: Some(cut1_turn), remembered: true, remembered_file: Some(hosted_path.clone()), ..Default::default() },
        );
        let ag1 = stand_in(account, &script1, &dir);
        *ag1.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "antigravity", "home": "/h" })).unwrap();

        let make_board = |rev: u64, s: Session| crate::model::Board {
            rev,
            lanes: vec![crate::model::Lane { sessions: vec![s], ..crate::model::Lane::new("p", "r", "/w") }],
            ..crate::model::Board::default()
        };
        let mut continuer = crate::reconnect::Continuer::default();

        // Cut 1 (began = cut1_turn, transcript last_activity = shown).
        let mut s1 = crate::fixtures::session(&key);
        s1.live = false;
        s1.harness = Harness::Antigravity;
        s1.account = account.into();
        s1.last_prompt_at = cut1_turn;
        s1.last_activity = shown;
        overlay(&mut s1, 0);
        assert_eq!(s1.cut_off, Some(shown));
        let b1 = make_board(1, s1);
        let h1 = crate::engine::board_hash(&mut b1.clone());
        let d1 = continuer.due(&b1, base, true);
        assert_eq!(d1.jobs.len(), 1, "Continuer must dispatch Cut 1");
        assert!(continuer.due(&b1, base, true).is_empty(), "repeated scan while Cut 1 is sending must be suppressed");
        assert!(matches!(carry_on(&a, &key, crate::start::CARRY_ON, None, d1.jobs[0].at).unwrap(), CarriedOn::Sent(_)));
        continuer.told(&d1.jobs[0], crate::reconnect::Went::Sent, base);
        assert!(continuer.due(&b1, base + 1, true).is_empty(), "repeated scan of Cut 1 after Sent must be suppressed");
        wait_until("first recovery reached adapter", 10, || saw_prompt.exists());

        // Adapter exits mid-turn without updating the transcript (`last_activity` stays `shown`):
        // its whole group, as an adapter that crashes goes with what it started. Its shell alone
        // would leave the turn's `sleep 10` holding its output open for the ten seconds this
        // waits, and the test passing only when the rest took no longer than a fraction of one.
        let _ = crate::os::procs::signal_group(ag1.client.pid(), crate::os::procs::Signal::Kill);
        wait_until("let_go records second cut", 10, || !state().sessions[&key].running && state().sessions[&key].cut_off.is_some());
        assert_ne!(cut_off_turn(&key), Some(cut1_turn), "Cut 2 must have a distinct interrupted turn identity");
        drop(ag1);

        let mut s2 = crate::fixtures::session(&key);
        s2.live = false;
        s2.harness = Harness::Antigravity;
        s2.account = account.into();
        s2.last_prompt_at = cut1_turn;
        s2.last_activity = shown;
        overlay(&mut s2, 0);
        assert_eq!(s2.cut_off, Some(shown), "displayed cut_off is unchanged");

        // Even with NO intervening published working board (identical displayed `Session` and same
        // `rev`), `board_hash` must change so the engine publishes Cut 2 and wakes `Continuer`.
        let mut b2_same = make_board(1, s2.clone());
        let h2 = crate::engine::board_hash(&mut b2_same);
        assert_ne!(h1, h2, "board_hash must distinguish Cut 2 from Cut 1 with no intervening published working board");
        assert_eq!(h2, crate::engine::board_hash(&mut b2_same.clone()), "board_hash must be stable on repeated scans of Cut 2");

        // Continuer must dispatch Cut 2 once despite identical `s2.cut_off == Some(shown)` and
        // `carry_on_aborted == false`, while suppressing repeated scans of Cut 2.
        let b2 = make_board(2, s2);
        let t2 = now_ms();
        let d2 = continuer.due(&b2, t2, true);
        assert_eq!(d2.jobs.len(), 1, "Continuer must dispatch second distinct cut sharing last_activity");
        assert!(continuer.due(&b2, t2, true).is_empty(), "repeated scan while Cut 2 is sending must be suppressed");
        let ag2 = stand_in(account, script2, &dir);
        *ag2.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let second = carry_on(&a, &key, crate::start::CARRY_ON, None, d2.jobs[0].at).unwrap();
        assert!(matches!(second, CarriedOn::Sent(_)), "second distinct cut sharing last_activity must not return AlreadyGoing");
        continuer.told(&d2.jobs[0], crate::reconnect::Went::Sent, now_ms());
        assert!(continuer.due(&b2, now_ms(), true).is_empty(), "repeated scan of Cut 2 after Sent must be suppressed");
        wait_until("second recovery finishes", 10, || !state().sessions[&key].running && Arc::strong_count(&state().agents[account]) == 2);

        drop(ag2);
        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// If the creating adapter exits while `start_inner` is persisting `hosted.json`, `commit_fresh`
    /// must NOT install `loaded: true, held: true` for the dead adapter, AND must keep live memory
    /// consistent with `hosted.json`: an unloaded, retryable entry with the unsent user prompt
    /// moved to `returned` matching a cold reload.
    #[test]
    fn fresh_start_adapter_exit_during_persistence_does_not_commit_loaded_session() {
        init(|_| {});
        let dir = store::test_dir("acp-fresh-exit-during-persist");
        let hosted_path = dir.join("hosted.json");
        let script = r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/new"'*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"sessionId\":\"s-dead\",\"configOptions\":[]}}";; esac; done"#;
        let account = "test-fresh-exit-during-persist";
        let key = key_of(Harness::Antigravity, account, "s-dead");
        let ag = stand_in(account, script, &dir);
        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "antigravity", "home": "/h" })).unwrap();

        let (in_hook_tx, in_hook_rx) = std::sync::mpsc::channel();
        let (go_hook_tx, go_hook_rx) = std::sync::mpsc::channel();
        remember::set_write_queue_hook(
            hosted_path.clone(),
            Some(Box::new(move || {
                let _ = in_hook_tx.send(());
                let _ = go_hook_rx.recv();
                // Return `None` so `write_queue` actually persists the row and initial prompt to disk.
                None
            })),
        );

        let a1 = a.clone();
        let d1 = dir.clone();
        let hp1 = hosted_path.clone();
        let starter = std::thread::spawn(move || start_inner(&a1, &d1, "Prompt", None, None, Some(QueueAuthor::User), Some(hp1)));
        in_hook_rx.recv_timeout(Duration::from_secs(5)).expect("write_queue hook must fire");

        // Kill creating adapter while `start_inner` is in `write_queue`.
        let _ = crate::os::procs::signal(ag.client.pid(), crate::os::procs::Signal::Kill);
        wait_until("creating adapter exits and let_go clears held", 10, || ag.client.is_closed() && state().sessions.get(&key).is_some_and(|h| !h.held));
        let _ = go_hook_tx.send(());

        let err = starter.join().unwrap().unwrap_err();
        assert!(err.chain().any(|c| c.is::<KeepWorktree>()), "{err:#}");
        assert!(hosts(&key), "persisted session must remain visible and retryable in memory");
        {
            let st = state();
            let h = &st.sessions[&key];
            assert!(!h.loaded && !h.held && !h.running, "dead creating adapter must commit unloaded idle state");
            assert_eq!(h.cut_off, None);
            assert!(h.queue.is_empty());
            assert_eq!(h.returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["Prompt"]);
        }
        // Cold reload from `hosted.json` must match live memory.
        let disk = remember::load_remembered_in(&hosted_path, now_ms());
        assert_eq!(disk.len(), 1);
        assert_eq!(disk[0].turn, None);
        assert!(disk[0].queue.is_empty());
        assert_eq!(disk[0].returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["Prompt"]);
        let reloaded = disk[0].clone().into_hosted(now_ms());
        assert!(!reloaded.loaded && !reloaded.held && !reloaded.running);
        assert_eq!(reloaded.cut_off, None);
        assert!(reloaded.queue.is_empty());
        assert_eq!(reloaded.returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["Prompt"]);

        // A follow-up send on a replacement adapter must send `session/resume` (not skip resume).
        drop(ag);
        let dir2 = store::test_dir("acp-fresh-exit-retry");
        let script2 = r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"configOptions\":[]}}";; *'"method":"session/prompt"'*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"stopReason\":\"end_turn\"}}";; esac; done"#;
        let ag2 = stand_in(account, script2, &dir2);
        *ag2.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        send_as(&a, &key, "Retry prompt", None, Some(QueueAuthor::User)).unwrap();
        wait_until("retry finishes", 10, || !state().sessions[&key].running && Arc::strong_count(&state().agents[account]) == 2);
        assert!(heard(&dir2).iter().any(|l| l.contains(r#""method":"session/resume""#)), "replacement adapter must resume unloaded session");

        drop(ag2);
        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&dir2);
    }

    /// A proven zero-byte `session/prompt` write failure (`wrote_any == false`, e.g. adapter closed
    /// stdin before replying to `session/resume` while keeping stdout open) during `carry_on` must:
    /// 1) restore the original `orig_cut` identity (not `began`) in memory and on disk / cold reload;
    /// 2) signal `take_carry_on_aborted`;
    /// 3) mark the broken-stdin transport unusable so a retry resumes on a replacement adapter even
    ///    while the old adapter's stdout is still open.
    #[test]
    fn carry_on_zero_byte_prompt_write_failure_restores_cut_and_signals_reconnect() {
        init(|_| {});
        let dir = store::test_dir("acp-carry-on-zero-byte-prompt");
        let hosted_path = dir.join("hosted.json");
        // Reads `session/resume`, closes stdin FIRST (`exec <&-`), and ONLY THEN writes the resume
        // reply on stdout so `session/prompt` deterministically hits zero-byte BrokenPipe while
        // stdout stays open (`sleep 30`), with no hook or sleep race.
        let script1 = r#"read -r line; printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{"id":\([0-9]*\),.*/\1/p'); exec <&-; echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"configOptions\":[]}}"; sleep 30"#;
        // Replacement adapter spawned by `agent(&a)` on retry while `ag`'s stdout is still open.
        let heard2 = dir.join("heard-replacement.log");
        let replacement_script = dir.join("replacement.sh");
        std::fs::write(
            &replacement_script,
            format!(
                r#"while IFS= read -r line; do
  printf '%s\n' "$line" >> '{}'
  id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
  case "$line" in
    *'"method":"initialize"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"agentCapabilities\":{{\"sessionCapabilities\":{{\"resume\":{{}}}}}}}}}}" ;;
    *'"method":"session/resume"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":[]}}}}" ;;
    *'"method":"session/prompt"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}" ;;
  esac
done"#,
                heard2.to_string_lossy().replace('\\', "/")
            ),
        )
        .unwrap();
        let account = "test-carry-on-zero-byte-prompt";
        let key = key_of(Harness::Antigravity, account, "s1");
        let orig_cut = 1000;
        let mut rec = Remembered::new(Harness::Antigravity, account.into(), "s1".into(), dir.to_string_lossy().into_owned());
        rec.turn = Some(orig_cut);
        remember_in(&hosted_path, rec).unwrap();
        state().sessions.insert(
            key.clone(),
            Hosted { account: account.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), cut_off: Some(orig_cut), remembered: true, remembered_file: Some(hosted_path.clone()), ..Default::default() },
        );
        let ag = stand_in(account, script1, &dir);
        let old_pid = ag.client.pid();
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let a: AccountCfg = serde_json::from_value(json!({
            "name": account,
            "harness": "antigravity",
            "home": "/h",
            "acp": format!("sh '{}'", replacement_script.to_string_lossy().replace('\\', "/")),
        }))
        .unwrap();

        assert!(matches!(carry_on(&a, &key, crate::start::CARRY_ON, None, 5000).unwrap(), CarriedOn::Sent(_)));
        wait_until("zero-byte prompt write fails and restores cut", 10, || !state().sessions[&key].running && state().sessions[&key].cut_off.is_some());
        assert!(!ag.client.is_closed(), "stdout must still be open to exercise the zero-byte non-exit path");
        assert!(ag.client.is_stdin_closed() && !ag.client.is_writable(), "broken stdin must mark transport unusable");

        // Both memory and cold reload must preserve `orig_cut` (1000), NOT advance to `began` (`now_ms()`).
        assert_eq!(state().sessions[&key].cut_off, Some(orig_cut), "memory must retain orig_cut, not began");
        let disk = remember::load_remembered_in(&hosted_path, now_ms());
        assert_eq!(disk[0].turn, Some(orig_cut), "disk must retain orig_cut, not began");
        let reloaded = disk[0].clone().into_hosted(now_ms());
        assert_eq!(reloaded.cut_off, Some(orig_cut), "cold reload must retain orig_cut");
        // An unrelated later transcript prompt well after `orig_cut + CUT_OFF_PROMPT_MS` must not look cut off.
        let mut later = crate::fixtures::session(&key);
        later.live = false;
        later.last_prompt_at = orig_cut + CUT_OFF_PROMPT_MS + 10_000;
        later.last_activity = later.last_prompt_at;
        overlay(&mut later, 0);
        assert_eq!(later.cut_off, None, "restoring orig_cut must not make a much later prompt eligible for Carry on");

        assert!(take_carry_on_aborted(&key), "zero-byte prompt write failure must signal reconnect retry");
        assert_eq!(state().sessions[&key].claimed_cut, None);

        // Retry while the old adapter's stdout is STILL open AND `ag` (`Arc<Agent>`) is still held:
        // `running()` must abort and confirm termination of `old_pid` instead of letting
        // `retire_if_stale` detach it while alive, then run the retry on the replacement adapter.
        assert!(!ag.client.is_closed(), "old stdout must still be open before retry");
        assert!(matches!(carry_on(&a, &key, crate::start::CARRY_ON, None, 5000).unwrap(), CarriedOn::Sent(_)));
        wait_until("retry finishes on replacement adapter", 10, || !state().sessions[&key].running && state().sessions[&key].cut_off.is_none());
        assert!(ag.client.is_closed() && ag.client.is_terminated(), "broken-stdin adapter must be aborted and terminated before replacement even with Arc<Agent> held");
        assert!(!crate::procs::pid_alive(old_pid), "old adapter process must be dead before replacement retry");
        let log2 = std::fs::read_to_string(&heard2).unwrap_or_default();
        assert!(log2.contains(r#""method":"session/resume""#), "replacement adapter must resume session: {log2}");
        assert!(log2.contains(r#""method":"session/prompt""#), "replacement adapter must receive prompt: {log2}");

        drop(ag);
        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// When two sessions share one adapter whose stdin breaks while stdout stays open and Session A
    /// still has an in-flight `session/prompt`, the next `agent()` call (e.g. Session B's retry)
    /// must explicitly end the unusable adapter and settle Session A's `finish_request` BEFORE
    /// marking Session A recoverable, so the old process cannot keep working concurrently with a
    /// replacement adapter.
    #[test]
    fn broken_stdin_with_second_session_in_flight_aborts_old_adapter_before_replacement() {
        init(|_| {});
        let dir = store::test_dir("acp-broken-stdin-two-sessions");
        let hosted_path = dir.join("hosted.json");
        let saw_prompt_a = dir.join("saw-prompt-a");
        // Adapter serves `s-a` (resumes and accepts `session/prompt`, then keeps it in flight),
        // then on `session/resume` for `s-b` closes stdin (`exec <&-`) before replying on stdout
        // while staying alive with stdout open (`sleep 30`).
        let script1 = format!(
            r#"while IFS= read -r line; do
  printf '%s\n' "$line" >> "$1"
  id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
  case "$line" in
    *'"method":"session/resume"'*'"sessionId":"s-a"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":[]}}}}" ;;
    *'"method":"session/prompt"'*'"sessionId":"s-a"'*) : > '{}' ;;
    *'"method":"session/resume"'*'"sessionId":"s-b"'*) exec <&-; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":[]}}}}"; sleep 30; exit 0 ;;
  esac
done"#,
            saw_prompt_a.to_string_lossy().replace('\\', "/")
        );
        let heard2 = dir.join("heard-replacement.log");
        let replacement_script = dir.join("replacement.sh");
        std::fs::write(
            &replacement_script,
            format!(
                r#"while IFS= read -r line; do
  printf '%s\n' "$line" >> '{}'
  id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
  case "$line" in
    *'"method":"initialize"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"agentCapabilities\":{{\"sessionCapabilities\":{{\"resume\":{{}}}}}}}}}}" ;;
    *'"method":"session/resume"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":[]}}}}" ;;
    *'"method":"session/prompt"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}" ;;
  esac
done"#,
                heard2.to_string_lossy().replace('\\', "/")
            ),
        )
        .unwrap();
        let account = "test-broken-stdin-two-sessions";
        let key_a = key_of(Harness::Antigravity, account, "s-a");
        let key_b = key_of(Harness::Antigravity, account, "s-b");
        remember_in(&hosted_path, Remembered::new(Harness::Antigravity, account.into(), "s-a".into(), dir.to_string_lossy().into_owned())).unwrap();
        let mut rec_b = Remembered::new(Harness::Antigravity, account.into(), "s-b".into(), dir.to_string_lossy().into_owned());
        rec_b.turn = Some(1000);
        remember_in(&hosted_path, rec_b).unwrap();
        state().sessions.insert(
            key_a.clone(),
            Hosted { account: account.into(), id: "s-a".into(), cwd: dir.to_string_lossy().into_owned(), remembered: true, remembered_file: Some(hosted_path.clone()), ..Default::default() },
        );
        state().sessions.insert(
            key_b.clone(),
            Hosted { account: account.into(), id: "s-b".into(), cwd: dir.to_string_lossy().into_owned(), cut_off: Some(1000), remembered: true, remembered_file: Some(hosted_path.clone()), ..Default::default() },
        );
        let ag = stand_in(account, &script1, &dir);
        let old_pid = ag.client.pid();
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let a: AccountCfg = serde_json::from_value(json!({
            "name": account,
            "harness": "antigravity",
            "home": "/h",
            "acp": format!("sh '{}'", replacement_script.to_string_lossy().replace('\\', "/")),
        }))
        .unwrap();

        // 1. Start Session A's turn and wait until its `session/prompt` is in flight on `ag`.
        send_as(&a, &key_a, "Long work", None, Some(QueueAuthor::User)).unwrap();
        wait_until("session A prompt reaches adapter", 10, || saw_prompt_a.exists() && state().sessions[&key_a].running);

        // 2. Session B runs `carry_on`, which closes `ag`'s stdin and hits zero-byte `BrokenPipe`.
        // Because Session A is busy on `ag`, `retire_if_stale` leaves `ag` attached with open stdout.
        assert!(matches!(carry_on(&a, &key_b, crate::start::CARRY_ON, None, 5000).unwrap(), CarriedOn::Sent(_)));
        wait_until("session B zero-byte recovery restores cut", 10, || !state().sessions[&key_b].running && state().sessions[&key_b].cut_off == Some(1000));
        assert!(!ag.client.is_closed() && ag.client.is_stdin_closed(), "old adapter has broken stdin while stdout stays open");
        assert!(state().sessions[&key_a].running, "session A is still waiting on old adapter before replacement");

        // 3. Session B retries `carry_on`: `running()` must explicitly abort `ag` (killing `old_pid`
        // and settling Session A's `finish_request`) before starting the replacement adapter.
        assert!(matches!(carry_on(&a, &key_b, crate::start::CARRY_ON, None, 5000).unwrap(), CarriedOn::Sent(_)));
        wait_until("session B finishes on replacement adapter", 10, || !state().sessions[&key_b].running && state().sessions[&key_b].cut_off.is_none());
        assert!(ag.client.is_closed(), "unusable adapter must be aborted and closed");
        wait_until("old adapter process exits and session A run_turn_loop drops its Arc<Agent>", 10, || {
            !crate::procs::pid_alive(old_pid) && Arc::strong_count(&ag) == 1
        });
        assert!(!state().sessions[&key_a].running && state().sessions[&key_a].cut_off.is_some(), "session A must be cleanly cut off after old adapter aborted");

        // 4. Session A can now safely carry on on the replacement adapter with the old process dead.
        let cut_a = state().sessions[&key_a].cut_off.unwrap();
        assert!(matches!(carry_on(&a, &key_a, crate::start::CARRY_ON, None, cut_a).unwrap(), CarriedOn::Sent(_)));
        wait_until("session A finishes on replacement adapter", 10, || !state().sessions[&key_a].running && state().sessions[&key_a].cut_off.is_none());
        let log2 = std::fs::read_to_string(&heard2).unwrap_or_default();
        assert!(log2.contains(r#""sessionId":"s-b""#), "replacement ran s-b: {log2}");
        assert!(log2.contains(r#""sessionId":"s-a""#), "replacement ran s-a: {log2}");

        drop(ag);
        state().sessions.remove(&key_a);
        state().sessions.remove(&key_b);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `send_begin_under_lock` must preserve `held: true` while the adapter is alive (e.g. after
    /// `session/resume` succeeded and `start_mode` failed) so Archive/Release still closes the
    /// worker on a failed retry, and clear `(loaded, held)` only when `!alive`.
    #[test]
    fn send_begin_preserves_held_while_adapter_is_alive_and_clears_when_dead() {
        let dir = store::test_dir("acp-begin-held-alive");
        let account = "test-begin-held-alive";
        let key = key_of(Harness::Antigravity, account, "s1");
        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "antigravity", "home": "/h" })).unwrap();
        let ag = stand_in(account, "sleep 30", &dir);

        // Live adapter, `loaded: false, held: true`: retry pickup must preserve `held: true`.
        state().sessions.insert(
            key.clone(),
            Hosted { account: account.into(), id: "s1".into(), cwd: "/w".into(), loaded: false, held: true, ..Default::default() },
        );
        let mut none_held = None;
        let begun = send_begin_under_lock(&mut state(), &a, &key, None, false, &mut none_held, None, false).unwrap();
        assert!(matches!(begun, Begin::Start(_, _, None, ..)));
        assert!(state().sessions[&key].held && !state().sessions[&key].loaded, "must keep held: true while adapter is alive");

        // Dead/unwritable adapter (`!alive`): retry pickup must clear `(loaded, held)`.
        ag.client.abort();
        state().sessions.insert(
            key.clone(),
            Hosted { account: account.into(), id: "s1".into(), cwd: "/w".into(), loaded: true, held: true, ..Default::default() },
        );
        let begun2 = send_begin_under_lock(&mut state(), &a, &key, None, false, &mut none_held, None, false).unwrap();
        assert!(matches!(begun2, Begin::Start(_, _, None, ..)));
        assert!(!state().sessions[&key].held && !state().sessions[&key].loaded, "must clear held and loaded when adapter is dead");

        drop(ag);
        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Two callers concurrently aborting the same unwritable adapter must not let the second
    /// caller observe `is_closed()` and install a replacement via `keep_agent` / `running` before
    /// the old child process has actually been killed.
    #[test]
    fn concurrent_abort_kills_old_adapter_before_replacement_is_installed() {
        let dir = store::test_dir("acp-concurrent-abort");
        let account = "test-concurrent-abort";
        let ag1 = stand_in(account, "exec <&-; sleep 30", &dir);
        let old_pid = ag1.client.pid();
        // Trigger zero-byte BrokenPipe so `ag1` is unwritable while stdout stays open (`!is_closed()`).
        wait_until("stdin closes on ag1", 10, || {
            let _ = ag1.client.notify("test/ping", json!({}));
            ag1.client.is_stdin_closed()
        });
        assert!(!ag1.client.is_closed(), "stdout must stay open before concurrent abort");

        let (paused_tx, paused_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let ag1_bg = ag1.clone();
        let first_aborter = std::thread::spawn(move || {
            ag1_bg.client.abort_paused_after_claim(|| {
                let _ = paused_tx.send(());
                let _ = release_rx.recv();
            });
        });
        paused_rx.recv_timeout(Duration::from_secs(5)).expect("first aborter claimed ending and paused");

        // Second caller replaces `ag1` via `keep_agent` while the first aborter is STILL paused
        // right after claiming `ending`: `keep_agent` must kill `old_pid` before returning.
        let dir2 = store::test_dir("acp-concurrent-abort-rep");
        let cmd2 = stand_in_sh("sleep 30");
        let ag2 = connect(account, cmd2, std::fs::File::create(dir2.join("log")).unwrap()).unwrap();
        let _lease = keep_agent(account, ag2.clone()).unwrap();
        assert!(ag1.client.is_closed(), "old adapter must be closed before replacement returns");
        assert!(ag1.client.is_terminated(), "old adapter must be confirmed terminated before replacement returns");
        assert!(!crate::procs::pid_alive(old_pid), "old adapter must be killed and reaped while first aborter is still paused");

        let _ = release_tx.send(());
        first_aborter.join().unwrap();

        drop(_lease);
        drop(ag1);
        drop(ag2);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&dir2);
    }

    /// Even if an adapter closes stdout (transport EOF) while staying alive and while a first
    /// aborter is paused after claiming `ending`, neither `stopped` nor `keep_agent` may detach
    /// the adapter or install a replacement until the old process is actually killed and reaped.
    #[test]
    fn stdout_eof_while_abort_paused_still_kills_old_adapter_before_replacement() {
        let dir = store::test_dir("acp-eof-abort-race");
        let account = "test-eof-abort-race";
        let gate = dir.join("close-stdout");
        let script = format!("while [ ! -f '{}' ]; do sleep 0.02; done; exec >&-; sleep 30", gate.display());
        let ag1 = stand_in(account, &script, &dir);
        let old_pid = ag1.client.pid();
        assert!(!ag1.client.is_closed());
        assert!(!ag1.client.is_terminated());

        let (paused_tx, paused_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let ag1_bg = ag1.clone();
        let first_aborter = std::thread::spawn(move || {
            ag1_bg.client.abort_paused_after_claim(|| {
                let _ = paused_tx.send(());
                let _ = release_rx.recv();
            });
        });
        paused_rx.recv_timeout(Duration::from_secs(5)).expect("first aborter claimed ending and paused");

        // Trigger stdout EOF while the old process keeps sleeping and `first_aborter` stays paused.
        std::fs::write(&gate, "go").unwrap();
        wait_until("stdout EOF marks transport closed", 10, || ag1.client.is_closed());

        let dir2 = store::test_dir("acp-eof-abort-race-rep");
        let cmd2 = stand_in_sh("sleep 30");
        let ag2 = connect(account, cmd2, std::fs::File::create(dir2.join("log")).unwrap()).unwrap();
        let _lease = keep_agent(account, ag2.clone()).unwrap();
        assert!(ag1.client.is_terminated(), "old adapter must be confirmed terminated before replacement installs");
        assert!(!crate::procs::pid_alive(old_pid), "old adapter must be dead and reaped while first aborter is still paused");

        let _ = release_tx.send(());
        first_aborter.join().unwrap();

        drop(_lease);
        drop(ag1);
        drop(ag2);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&dir2);
    }

    /// When `Heard::Closed` fires and `stopped()`'s `abort()` times out (already setting `ending`),
    /// the single background completion reaper must finish killing/reaping the adapter and run the
    /// identity-checked `let_go` + persistence path automatically without any further request.
    #[test]
    fn stopped_after_abort_timeout_completes_cleanup_without_another_request() {
        let dir = store::test_dir("acp-stopped-timeout-reaper");
        let account = "test-stopped-timeout-reaper";
        let key = key_of(Harness::Antigravity, account, "s-reap");
        let gate = dir.join("close-stdout");
        let script = format!("while [ ! -f '{}' ]; do sleep 0.02; done; exec >&-; sleep 30", gate.display());
        let ag = stand_in(account, &script, &dir);
        let pid = ag.client.pid();
        {
            let mut st = state();
            let mut h = Hosted { account: account.into(), id: "s-reap".into(), cwd: "/w".into(), loaded: true, held: true, since: 1000, ..Default::default() };
            let claim = begin(&mut h);
            assert!(claim.send());
            st.sessions.insert(key.clone(), h);
        }

        // Force the initial `abort()` inside `stopped()` to time out (with `ending = true` and the
        // child still alive), then close stdout so `Heard::Closed` fires once.
        ag.client.fail_next_abort();
        std::fs::write(&gate, "go").unwrap();

        // Without making any other request to `acp`, the background reaper must finish termination
        // and run `complete_stopped` -> `let_go`, detaching the agent and marking the session cut off.
        wait_until("background reaper detaches agent and stops session", 10, || {
            let st = state();
            !st.agents.contains_key(account) && st.sessions.get(&key).is_some_and(|h| !h.running && h.cut_off.is_some())
        });
        assert!(ag.client.is_terminated());
        assert!(!crate::procs::pid_alive(pid), "reaper must kill and reap the lingering adapter");

        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Even before the published board reflects a newly-arrived ACP permission/form, live state
    /// under `state()` must reject agent/side sends with `WaitsOnItsUser` instead of enqueueing
    /// them behind the blocked turn, while human/Codealong sends still queue as before.
    #[test]
    fn send_begin_rejects_agent_messages_when_live_permission_is_open() {
        let account = "test-live-perm-agent-wait";
        let key = key_of(Harness::Claude, account, "s-perm");
        let a = AccountCfg { name: account.into(), harness: "claude".into(), home: "/tmp".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let perm = Permission {
            rpc: json!(1),
            tool_call: "form-1".into(),
            label: "Asks you · Deploy window?".into(),
            input: None,
            options: Vec::new(),
            plan: false,
            form: None,
            answering: false,
            asked_at: 5_000,
            link: None,
        };
        let mut st = State::default();
        st.sessions.insert(key.clone(), Hosted { account: account.into(), id: "s-perm".into(), cwd: "/w".into(), loaded: true, running: true, since: 1_000, permissions: vec![perm], ..Default::default() });
        let err = send_begin_under_lock(&mut st, &a, &key, Some(QueueAuthor::Agent), false, &mut None, None, false).unwrap_err();
        let waits = err.downcast_ref::<crate::send::WaitsOnItsUser>().expect("agent send must get WaitsOnItsUser while live permission is open");
        assert_eq!(waits.to, key);
        assert!(waits.agent);
        // Human and Codealong sends still queue behind the running turn.
        assert!(matches!(send_begin_under_lock(&mut st, &a, &key, Some(QueueAuthor::User), false, &mut None, None, false).unwrap(), Begin::Queue));
        assert!(matches!(send_begin_under_lock(&mut st, &a, &key, Some(QueueAuthor::Codealong), false, &mut None, None, false).unwrap(), Begin::Queue));
    }

    #[test]
    fn successive_acp_connections_reusing_form_rpc_id_get_distinct_instances() {
        init(|_| {});
        let dir1 = store::test_dir("acp-form-reuse-1");
        let dir2 = store::test_dir("acp-form-reuse-2");
        let script = |question: &str| {
            let fields = format!(
                r#""q1":{{"type":"string","title":"{question}","oneOf":[{{"const":"1","title":"Yes"}}]}},"q1_other":{{"type":"string","title":"Other"}}"#
            );
            format!(
                r#"while IFS= read -r line; do case "$line" in *'"method":"initialize"'*) echo '{{"jsonrpc":"2.0","id":1,"result":{{}}}}'; echo '{{"jsonrpc":"2.0","id":1,"method":"elicitation/create","params":{{"sessionId":"s-reuse","toolCallId":"call-1","mode":"form","message":"The agent has 1 question.","requestedSchema":{{"type":"object","properties":{{{fields}}}}}}}}}';; *'"method":"session/cancel"'*) exit 0;; esac; done"#
            )
        };
        let account = "test-form-instance-reuse";
        let key = key_of(Harness::Codex, account, "s-reuse");
        state().sessions.insert(key.clone(), Hosted { account: account.into(), id: "s-reuse".into(), cwd: "/w".into(), loaded: true, ..Default::default() });

        // Connection 1 sends JSON-RPC id 1 -> `form-1`.
        let ag1 = stand_in(account, &script("First rollout question?"), &dir1);
        ag1.initialize().unwrap();
        wait_until("first form-1", 10, || pending(&key).is_some_and(|p| p.id == "form-1"));
        let inst1 = form_instance(&key, "form-1").expect("first form instance");
        assert!(is_live(&key));
        cancel(&key).unwrap();
        wait_until("first adapter exit", 10, || !state().agents.contains_key(account));
        assert!(!is_live(&key));

        // Connection 2 replaces connection 1 and also sends JSON-RPC id 1 -> `form-1`.
        state().sessions.get_mut(&key).unwrap().loaded = true;
        let ag2 = stand_in(account, &script("Second rollout question?"), &dir2);
        ag2.initialize().unwrap();
        wait_until("second form-1", 10, || pending(&key).is_some_and(|p| p.id == "form-1"));
        let inst2 = form_instance(&key, "form-1").expect("second form instance");
        assert_ne!(inst1, inst2, "reused JSON-RPC id across connections must yield a distinct instance");

        // Answering with the stale instance `inst1` under the reply lock must return `Stale` and
        // leave the second `form-1` (`inst2`) untouched.
        assert_eq!(answer_saying_instance(&key, "form-1", Some(inst1), "Old answer for Q1").unwrap(), SayingOutcome::Stale);
        assert_eq!(form_instance(&key, "form-1"), Some(inst2), "second form-1 must remain open after stale reply");
        // Failing the exact-move check under the reply lock rejects with `SessionMoved` and leaves
        // `form-1` (`inst2`) open and unanswered.
        let moved_err = answer_saying_instance_checked(&key, "form-1", Some(inst2), "Pre-round-trip held msg", || {
            Err(codealong_core::sent::SessionMoved {
                from: key.clone(),
                to: "codex:bypass:copy".into(),
                message: "moved".into(),
                escalates: Some(true),
            }
            .into())
        })
        .unwrap_err();
        assert!(moved_err.is::<codealong_core::sent::SessionMoved>(), "exact-move check must reject under reply lock: {moved_err:#}");
        assert_eq!(form_instance(&key, "form-1"), Some(inst2), "rejected move check must leave form-1 open");
        // Answering with the matching instance `inst2` succeeds.
        assert!(matches!(answer_saying_instance(&key, "form-1", Some(inst2), "Answer for Q2").unwrap(), SayingOutcome::Answered(_)));

        cancel(&key).unwrap();
        wait_until("second adapter exit", 10, || !state().agents.contains_key(account));
        // After the adapter exits, `send_live` returns `Ok(None)` without spawning/reloading.
        let a = AccountCfg { name: account.into(), harness: "codex".into(), home: "/tmp".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        assert!(send_live_if(&a, &key, "Late aside reply", Some(QueueAuthor::Agent), &|| true).unwrap().is_none());
        assert!(!state().agents.contains_key(account));
        state().sessions.remove(&key);
        let _ = std::fs::remove_dir_all(&dir1);
        let _ = std::fs::remove_dir_all(&dir2);
    }

    #[test]
    fn cancel_if_authored_turn_stops_only_matching_codealong_turn_and_keeps_session_reusable() {
        init(|_| {});
        let dir = store::test_dir("acp-cancel-authored-review");
        let log = dir.join("events.log");
        let script = format!(
            r#"while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"method":"initialize"'*)
      echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"_meta\":{{\"steering\":{{\"supported\":true,\"promptRequired\":true}}}}}}}}"
      ;;
    *'"method":"session/new"'*)
      echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"sessionId\":\"s-rev\"}}}}"
      ;;
    *'"method":"_session/steering"'*)
      printf 'STEERED\n' >> '{}'
      echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"outcome\":\"injected\"}}}}"
      ;;
    *'"method":"session/prompt"'*)
      if printf '%s' "$line" | grep -q 'NEXT_ROUND'; then
        printf 'NEXT\n' >> '{}'
        echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
      else
        printf 'FIRST:%s\n' "$id" >> '{}'
        pending_id="$id"
      fi
      ;;
    *'"method":"session/cancel"'*)
      printf 'CANCELLED\n' >> '{}'
      if [ -n "$pending_id" ]; then
        echo "{{\"jsonrpc\":\"2.0\",\"id\":$pending_id,\"result\":{{\"stopReason\":\"cancelled\"}}}}"
        pending_id=""
      fi
      ;;
  esac
done"#,
            log.display(),
            log.display(),
            log.display(),
            log.display(),
        );
        let account = "test-cancel-authored-review";
        let ag = stand_in(account, &script, &dir);
        let init = ag.initialize().unwrap();
        *ag.caps.lock().unwrap() = init_caps(&init);
        let a = AccountCfg { name: account.into(), harness: "codex".into(), home: dir.to_string_lossy().into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };

        let asked_at = now_ms();
        let (key, _) = start_as(&a, &dir, "Review pull request #7 in northwind/app", None, None, Some(QueueAuthor::Codealong), None, None).unwrap();
        let max_since = now_ms() + 1_000;
        wait_until("first review prompt written", 10, || std::fs::read_to_string(&log).unwrap_or_default().contains("FIRST:"));

        // Wrong author or wrong timestamp window does not cancel.
        assert!(!cancel_if_authored_turn(&key, QueueAuthor::User, asked_at, max_since).unwrap());
        assert!(!cancel_if_authored_turn(&key, QueueAuthor::Codealong, max_since + 10_000, max_since + 20_000).unwrap());
        assert!(is_running(&key), "mismatched cancel must leave turn running");

        // A queued prompt protects the running turn from cancellation.
        let queued = send_as(&a, &key, "User follow-up", None, Some(QueueAuthor::User)).unwrap();
        let qid = queued.queued.expect("queued while running");
        assert!(!cancel_if_authored_turn(&key, QueueAuthor::Codealong, asked_at, max_since).unwrap());
        assert!(is_running(&key));
        unqueue(&key, &qid).unwrap();

        // Matching Codealong turn with empty queue cancels cleanly, leaves no error, and keeps the
        // session usable for the PR's next round.
        assert!(cancel_if_authored_turn(&key, QueueAuthor::Codealong, asked_at, max_since).unwrap());
        wait_until("cancelled turn settles idle", 10, || !is_running(&key));
        {
            let st = state();
            let h = st.sessions.get(&key).expect("session stays hosted");
            assert_eq!(h.error, None, "cancelled review turn must not leave an error");
            assert!(h.not_cut_off.is_some() && h.cut_off.is_none());
            assert!(h.loaded);
        }
        assert!(std::fs::read_to_string(&log).unwrap_or_default().contains("CANCELLED"));

        // Follow-up round on the same session runs to completion.
        send_as(&a, &key, "NEXT_ROUND", None, Some(QueueAuthor::Codealong)).unwrap();
        wait_until("next round completes", 10, || std::fs::read_to_string(&log).unwrap_or_default().contains("NEXT") && !is_running(&key));

        // A User-authored turn is never cancelled by Codealong's cancel_if_authored_turn.
        let u_asked = now_ms();
        send_as(&a, &key, "User prompt in same session", None, Some(QueueAuthor::User)).unwrap();
        let u_max = now_ms() + 1_000;
        wait_until("user turn running", 10, || is_running(&key));
        assert!(!cancel_if_authored_turn(&key, QueueAuthor::Codealong, u_asked, u_max).unwrap());
        assert!(is_running(&key), "user-authored turn must never be cancelled");

        cancel(&key).unwrap();
        wait_until("user turn settled", 10, || !is_running(&key));

        // A Codealong turn that has a message steered in via `_session/steering` (`injected`)
        // clears `turn_author`, so `cancel_if_authored_turn` refuses to stop it.
        let s_asked = now_ms();
        send_as(&a, &key, "Review follow-up turn", None, Some(QueueAuthor::Codealong)).unwrap();
        let s_max = now_ms() + 1_000;
        wait_until("steered target prompt written", 10, || state().sessions.get(&key).is_some_and(|h| h.prompt_id.is_some()));
        let steered = steer::steer_now(&key, "Also check this edge case", Some(QueueAuthor::User)).unwrap();
        assert!(steered.is_some(), "extension steer should inject into the running turn");
        assert!(std::fs::read_to_string(&log).unwrap_or_default().contains("STEERED"));
        assert!(!cancel_if_authored_turn(&key, QueueAuthor::Codealong, s_asked, s_max).unwrap(), "steered turn must not be cancelled");
        assert!(is_running(&key));

        cancel(&key).unwrap();
        wait_until("steered turn settled", 10, || !is_running(&key));
        {
            let mut st = state();
            st.sessions.remove(&key);
            st.agents.remove(account);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn adapter_log_rotates_once_it_reaches_its_limit() {
        let dir = crate::fixtures::scratch("acp-log-rotate");
        let path = dir.join("acp-demo.log");
        {
            let mut f = open_log_file(&path, 10);
            std::io::Write::write_all(&mut f, b"0123456789").unwrap();
        }
        assert!(!dir.join("acp-demo.log.1").exists());
        {
            let mut f = open_log_file(&path, 10);
            std::io::Write::write_all(&mut f, b"next").unwrap();
        }
        assert_eq!(std::fs::read_to_string(dir.join("acp-demo.log.1")).unwrap(), "0123456789");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "next");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
