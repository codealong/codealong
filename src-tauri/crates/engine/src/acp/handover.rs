//! Handing live ACP adapter processes and their sessions across a server `exec` (serve.rs
//! `hand_over` / `take_handover`), so an engine relaunch doesn't cut off running hosted agents.
//!
//! Each account runs one adapter process (`Agent`) over stdin/stdout pipes (`rpc::Client`). On
//! `hand_over`, we briefly wait for any short control RPCs (`session/new`, `session/load`,
//! `session/set_config_option`, `session/delete`, permission answers) to finish, then freeze each
//! clean adapter's pipes (`rpc::Client::hand_over`) and serialize its sessions (including in-flight
//! `session/prompt` request IDs, pending permission requests, queued prompts, and queued
//! model/effort switches). Any account that can't be handed over cleanly (still mid-control-RPC)
//! is skipped and falls back to the existing `hosted.json` `cut_off` + `Carry on` path. An
//! adapter whose managed npm package stamp, or what it was told (`start_mode::told_for`), differ from this
//! build restarts at once when it has no active work, or is kept until none of its hosted sessions
//! has an open turn, pending permission/form, or queued work and then retired cleanly without
//! cutting any turn.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
#[cfg(test)]
use std::sync::OnceLock;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;

mod idle;
mod recovered;
pub use idle::spawn_idle_retirer;
pub use recovered::{take_over_recovered_queues, HandedRecoveredQueue};
pub(crate) use recovered::OverlayWakes;
pub(super) use recovered::{
    abort_pickup_for_handover, attach_idle_dispatch_turn, check_send_allowed, clear_active_idle_dispatch, clear_active_idle_dispatch_for_turn, clear_active_idle_dispatch_if, clear_idle_if_empty_locked, defer_blocked_turn_followup, dispatch_idle_session, execute_idle_action, flush_deferred_idle_dispatches, has_active_idle_dispatch, has_idle_work, has_uncommitted_pickup, has_waiting_idle_dispatch, is_idle_dispatch_carried, let_go, on_cleanup_settled, on_close_finished, park_waiting_idle_dispatch_locked, schedule_idle_recheck, IdleAction,
};
#[cfg(test)]
pub(super) use recovered::{
    flush_deferred_idle_dispatches_with, pending_idle_dispatch_keys, resume_unblocked_idle_dispatches, set_after_cold_idle_dequeue_hook, set_after_idle_recheck_eval_hook, take_over_recovered_queues_with,
};

use super::{hear, note_queue, note_turn, notify, package_stamp, queue, resume_turn, state, stopped, sync_turn, Agent, Change, Claim, HeldPrompt, Hosted, Permission, State, TurnMark, HANDING_OVER};
use super::queue::unread::{self, Ended};
use crate::model::{Harness, QueuedMessage};
use crate::os::procs::Fd;
use crate::rpc;

/// How long `hand_over` waits for short control RPCs (`session/load`, `session/set_config_option`,
/// permission answers, etc.) to finish before freezing each adapter.
const CONTROL_WAIT: Duration = Duration::from_secs(2);

/// How long `hand_over` waits for a `run_turn` thread whose `session/prompt` answer arrived right
/// as the reader was stopping to finish recording its turn result in memory.
const TURN_SETTLE_WAIT: Duration = Duration::from_millis(500);

/// How long `hand_over` waits for in-flight steering rollbacks / priority-queue writes to finish
/// persisting `hosted.json` after skipping an account so `exec` never cuts off recovery.
const ROLLBACK_DRAIN_WAIT: Duration = Duration::from_secs(5);

/// How long `hand_over` waits for a skipped adapter's stdout reader to stop before draining
/// steering rollbacks, ensuring no reply can be accepted after the drain check returns.
const READER_QUIESCE_WAIT: Duration = Duration::from_secs(1);

/// One session's in-memory state carried across a server `exec`.
#[derive(Serialize, Deserialize, Debug, Clone)]
struct HandedSession {
    key: String,
    id: String,
    cwd: String,
    loaded: bool,
    held: bool,
    running: bool,
    #[serde(default)]
    autonomous_busy: bool,
    #[serde(default)]
    background_waiting: bool,
    #[serde(default)]
    autonomous_at: i64,
    prompt_id: Option<u64>,
    since: i64,
    #[serde(default)]
    note_seq: i64,
    permissions: Vec<Permission>,
    /// Serialized as bare prompt texts so rolling back to a pre-#331 server build still
    /// deserializes cleanly, while deserializing both bare strings (pre-#331) and structured
    /// `{id, at, text}` objects (#331) on upgrade; new builds also carry structured entries with
    /// authorship in `queued_items`.
    #[serde(default, serialize_with = "serialize_queue_strings", deserialize_with = "deserialize_handed_queue")]
    queue: Vec<HeldPrompt>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    queued_items: Vec<HeldPrompt>,
    /// Legacy field read on upgrade from PR #367/#382 builds; always serialized empty so rolling
    /// back to PR #367 (which reads both `queued_items` and `priority_next` without deduping)
    /// never dispatches a priority prompt twice.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    priority_next: Vec<HeldPrompt>,
    /// IDs within `queued_items` that belong in `Hosted::priority_next`, ignored by older builds
    /// so every previous reader executes each queued prompt exactly once.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    priority_next_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    starting_prompt: Option<HeldPrompt>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    returned: Vec<QueuedMessage>,
    pending_model: Option<String>,
    pending_effort: Option<String>,
    #[serde(default, skip_serializing_if = "super::options::is_zero_pair")]
    pending_switch_order: (u64, u64),
    text: String,
    tool: Option<String>,
    error: Option<String>,
    options: Value,
    /// None from a server before it was written down.
    #[serde(default)]
    no_model: Option<super::NoModel>,
    remembered: bool,
    #[cfg(test)]
    #[serde(skip)]
    remembered_file: Option<PathBuf>,
    cut_off: Option<i64>,
    #[serde(default)]
    not_cut_off: Option<i64>,
    #[serde(default)]
    cancelled: bool,
    /// Post-handoff prompt-steer recovery transferred with an open replacement `session/prompt`
    /// so a delayed `-32603` rejection after server handover still recovers the prompt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    steer_recovery: Option<super::steer::SteerRecoverySnapshot>,
    /// Pre-dispatch Stop pause marker that couldn't be written to `hosted.json` before handover,
    /// retained so retrying Stop after repair flushes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    unflushed_pause: Option<(i64, i64)>,
    /// True when the session had an unflushed `hosted.json` queue write (e.g. an empty list after
    /// clearing a delivered draft) so `take_over` still forces a checked write even when every
    /// carried queue/returned list is empty.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    queue_dirty: bool,
    /// Unflushed turn mark from `UNFLUSHED_QUEUES` (e.g. `TurnMark::Done` after a failed turn-end
    /// write) carried on `HandedSession` so `take_over` / `restore_unreused_sessions` flushes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pending_turn_mark: Option<(i64, TurnMark)>,
    /// Idle recovery dispatch intent carried so unreused-adapter fallback keeps runnable idle work.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    dispatch_idle: bool,
    /// Queued-switch failure note for an active turn, preserved across handover until turn end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    turn_switch_err: Option<String>,
    /// Prompt-bound after-prompt model/effort switch preserved across clean handover.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    after_prompt_switch: Option<super::options::AfterPromptSwitch>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")] out_of_turn_permissions: Vec<i64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")] close_after_turn: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")] accept_all: bool,
}

/// Serializes `HandedSession::queue` as bare strings for rollback compatibility with pre-#331 builds.
fn serialize_queue_strings<S: serde::Serializer>(queue: &[HeldPrompt], s: S) -> std::result::Result<S::Ok, S::Error> {
    use serde::ser::SerializeSeq;
    let mut seq = s.serialize_seq(Some(queue.len()))?;
    for m in queue {
        seq.serialize_element(&m.text)?;
    }
    seq.end()
}

/// Deserializes `HandedSession::queue` from either structured `{id, at, text}` entries (#331) or
/// legacy bare strings (pre-#331), preserving #331's message IDs and timestamps intact.
fn deserialize_handed_queue<'de, D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Vec<HeldPrompt>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Entry {
        Structured(HeldPrompt),
        Legacy(String),
    }
    Ok(Vec::<Entry>::deserialize(d)?
        .into_iter()
        .map(|e| match e {
            Entry::Structured(m) => m,
            Entry::Legacy(text) => queue::make(text),
        })
        .collect())
}

/// One account's running adapter process and its sessions as handed across a server `exec`.
/// `stdin_fd`, `stdout_fd` and `lifeline_fd` travel via `HandOverSocket` (`serve.rs`), not JSON.
#[derive(Serialize, Deserialize, Debug)]
pub struct Handed {
    pub account: String,
    who: Option<(Harness, PathBuf)>,
    packages: Option<String>,
    /// What Codealong told it it takes (`client_capabilities`), which it goes by while it runs
    /// (claude-agent-acp leaves `AskUserQuestion` out of every session for a client that takes
    /// no forms). None from a server before it was written down.
    #[serde(default)]
    told: Option<Value>,
    pub pid: u32,
    /// Whether `pid` leads its own process group (`os::procs::own_group`), so an unreattached
    /// adapter's worker tree can still be terminated and verified even if the parent exits on EOF.
    #[serde(default)]
    own_group: bool,
    /// Escaped descendant `(pid, start_key)` identities captured before a pending cleanup was
    /// handed across `exec`, so the next server still kills them even if the leader is a zombie.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    escaped_procs: Vec<(u32, u64)>,
    /// Whether descendant verification was already incomplete before handover.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    verification_incomplete: bool,
    caps: Value,
    next_id: u64,
    pending_ids: Vec<u64>,
    unread: Vec<u8>,
    sessions: Vec<HandedSession>,
    #[serde(skip)]
    pub stdin_fd: Fd,
    #[serde(skip)]
    pub stdout_fd: Fd,
    /// The watcher in the adapter's group (`os::procs::Lifeline`), this process's child: 0 for none.
    #[serde(default)]
    pub watcher: u32,
    /// A copy of the end of the watcher's pipe, keeping it waiting through the exec (-1 for none).
    #[serde(skip, default = "no_fd")]
    pub lifeline_fd: Fd,
}

fn no_fd() -> Fd { -1 }

/// Tells each adapter's watcher to go, leaving its group be, for a build that takes none on
/// (`Request::HandOver`): the adapters go on unwatched there, as before there were watchers.
pub fn release_lifelines(agents: &mut [Handed]) {
    for h in agents {
        if let Some(mut lifeline) = take_lifeline(h) {
            lifeline.release();
        }
        h.watcher = 0;
    }
}

/// The watcher that came with `h`'s adapter, its pipe's end taken out of `h`.
fn take_lifeline(h: &mut Handed) -> Option<crate::os::procs::Lifeline> {
    let fd = std::mem::replace(&mut h.lifeline_fd, -1);
    // SAFETY: a copy given to `h` alone, taken out of it here; the watcher is this process's child.
    unsafe { crate::os::procs::Lifeline::from_handed(h.watcher, fd) }
}

impl Handed {
    /// Whether its pipes came, and its watcher's where it has one: without it, that's ending it.
    fn arrived_whole(&self) -> bool {
        self.stdin_fd >= 0 && self.stdout_fd >= 0 && (self.watcher <= 1 || self.lifeline_fd >= 0)
    }

    /// Closes what came with the adapter; a watcher whose pipe so closes ends the adapter's group.
    fn close_fds(&mut self) {
        for fd in [&mut self.stdin_fd, &mut self.stdout_fd, &mut self.lifeline_fd] {
            if *fd >= 0 {
                // SAFETY: each non-negative descriptor is uniquely owned by this `Handed`.
                unsafe { crate::os::pty::close(*fd) };
                *fd = -1;
            }
        }
    }
}

/// Pending pre-dispatch Stop pause state carried across a server `exec` independently of whether
/// any live ACP adapter exists for its account, so an unwritable `hosted.json` with an old active
/// row cannot revive a stopped turn across repeated upgrades.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct HandedPause {
    key: String,
    account: String,
    id: String,
    cwd: String,
    since: i64,
    #[serde(default)]
    note_seq: i64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    returned: Vec<QueuedMessage>,
    error: Option<String>,
    options: Value,
    #[serde(default)]
    no_model: Option<super::NoModel>,
    remembered: bool,
    #[cfg(test)]
    #[serde(skip)]
    remembered_file: Option<PathBuf>,
    #[serde(default)]
    not_cut_off: Option<i64>,
    unflushed_pause: (i64, i64),
}

/// Whether any ACP adapter process is currently running and alive, or any session holds an
/// unflushed pre-dispatch Stop pause, unflushed recovered queue, or in-flight/deferred idle
/// dispatch that must survive a server `exec` (`server.rs` `Request::HandOver`).
pub fn any_running() -> bool {
    let st = state();
    st.agents.values().any(|a| !a.client.is_closed() || !a.client.is_terminated())
        || crate::procs::has_pending_orphan_reapers()
        || st.sessions.values().any(|h| {
            h.unflushed_pause.is_some()
                || (!h.running && h.dispatch_idle && h.cut_off.is_none() && has_idle_work(h))
                || has_uncommitted_pickup(h)
                || recovered::has_cut_switches(h)
        })
        || super::remember::has_unflushed_queues()
        || recovered::has_any_active_idle_dispatch()
}

/// Test-only per-account handover gate so parallel unit tests can exercise handover races
/// without mutating process-wide `HANDING_OVER`.
#[cfg(test)]
static HANDING_OVER_ACCOUNTS: OnceLock<Mutex<HashMap<String, usize>>> = OnceLock::new();

#[cfg(test)]
fn handing_over_accounts() -> &'static Mutex<HashMap<String, usize>> {
    HANDING_OVER_ACCOUNTS.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(super) fn is_handing_over_account(account: &str) -> bool {
    #[cfg(test)]
    {
        HANDING_OVER.load(Ordering::SeqCst) || handing_over_accounts().lock().unwrap_or_else(|e| e.into_inner()).contains_key(account)
    }
    #[cfg(not(test))]
    {
        let _ = account;
        HANDING_OVER.load(Ordering::SeqCst)
    }
}

#[cfg(test)]
pub(super) struct HandingOverAccountsGuard(Vec<String>);

#[cfg(test)]
impl HandingOverAccountsGuard {
    fn enter(accounts: Vec<String>) -> Self {
        let mut map = handing_over_accounts().lock().unwrap_or_else(|e| e.into_inner());
        for a in &accounts {
            *map.entry(a.clone()).or_insert(0) += 1;
        }
        Self(accounts)
    }
}

#[cfg(test)]
impl Drop for HandingOverAccountsGuard {
    fn drop(&mut self) {
        let mut map = handing_over_accounts().lock().unwrap_or_else(|e| e.into_inner());
        for a in &self.0 {
            if let Some(n) = map.get_mut(a) {
                *n = n.saturating_sub(1);
                if *n == 0 {
                    map.remove(a);
                }
            }
        }
    }
}

#[cfg(test)]
pub(super) fn enter_handing_over_account_for_test(account: &str) -> HandingOverAccountsGuard {
    HandingOverAccountsGuard::enter(vec![account.to_string()])
}

/// Captures every session with an unflushed Stop pause (`Hosted::unflushed_pause`), independently
/// of whether a live adapter exists for its account, so it survives repeated server handovers.
pub fn hand_over_pauses() -> Vec<HandedPause> {
    let st = state();
    st.sessions
        .iter()
        .filter_map(|(key, h)| {
            let unflushed_pause = h.unflushed_pause?;
            Some(HandedPause {
                key: key.clone(),
                account: h.account.clone(),
                id: h.id.clone(),
                cwd: h.cwd.clone(),
                since: h.since,
                note_seq: h.note_seq,
                returned: h.returned.clone(),
                error: h.error.clone(),
                options: h.options.clone(),
                no_model: h.no_model.clone(),
                remembered: h.remembered,
                #[cfg(test)]
                remembered_file: h.remembered_file.clone(),
                not_cut_off: h.not_cut_off,
                unflushed_pause,
            })
        })
        .collect()
}

/// Whether `account` has any short control RPC or transition in flight that prevents a clean
/// hand-over right now. Long-running `session/prompt` RPCs with a recorded `prompt_id` are fine.
fn has_control_in_flight(st: &State, account: &str, ag: &Agent) -> bool {
    if ag.leases.load(Ordering::SeqCst) > 0 {
        return true;
    }
    let mut prompt_ids: HashSet<u64> = HashSet::new();
    for h in st.sessions.values().filter(|h| h.account == account) {
        if h.teardown.is_active() || h.replaying || h.loading > 0 || h.cancelling > 0 || h.steering.is_some() || h.superseded.is_some() || h.permissions.iter().any(|p| p.answering) {
            return true;
        }
        if h.running {
            match h.prompt_id {
                Some(id) => {
                    prompt_ids.insert(id);
                }
                // `begin` ran, `session/load` or `session/prompt` write hasn't completed yet.
                None => return true,
            }
        }
    }
    ag.client.pending_ids().into_iter().any(|id| !prompt_ids.contains(&id))
}

/// Hands every live ACP adapter process and its loaded/held sessions to the next server build
/// (`serve.rs::hand_over`). Sets `HANDING_OVER` so no new turns or control RPCs begin meanwhile,
/// stops skipped adapters' stdout readers so no new replies can be accepted after the drain check,
/// then drains outstanding steering rollbacks and `TURN_SYNC` before returning. Any timed-out
/// fallback recovery whose `hosted.json` write fails is returned in the second element so
/// `serve.rs` carries it across `exec` in the handover payload.
pub fn hand_over() -> (Vec<Handed>, Vec<HandedRecoveredQueue>) {
    HANDING_OVER.store(true, Ordering::SeqCst);
    hand_over_with(|_| true)
}

pub(super) fn hand_over_with(pick: impl Fn(&str) -> bool) -> (Vec<Handed>, Vec<HandedRecoveredQueue>) {
    #[cfg(test)]
    let _ho_guard = {
        let st = state();
        let mut names: HashSet<String> = st.agents.keys().filter(|n| pick(n)).cloned().collect();
        names.extend(st.sessions.values().filter(|h| pick(&h.account)).map(|h| h.account.clone()));
        HandingOverAccountsGuard::enter(names.into_iter().collect())
    };
    let mut handed = hand_over_matching(&pick);
    let drain_deadline = Instant::now() + ROLLBACK_DRAIN_WAIT;
    let skipped: Vec<Arc<Agent>> = {
        let st = state();
        st.agents.iter().filter(|(name, _)| pick(name)).map(|(_, ag)| ag.clone()).collect()
    };
    let skipped_accounts: HashSet<String> = skipped.iter().map(|ag| ag.account.clone()).collect();
    for ag in &skipped {
        let left = drain_deadline.saturating_duration_since(Instant::now());
        if !ag.client.stop_reader(left.max(READER_QUIESCE_WAIT)) {
            eprintln!("ACP adapter for {} didn't confirm reader stop before rollback drain; armed StopRequested.", ag.account);
        }
    }
    let left = drain_deadline.saturating_duration_since(Instant::now());
    let drained = super::steer::wait_pending_rollbacks(left, &pick);
    let mut handed_live: HashSet<String> = HashSet::new();
    // Snapshot idle queued work / switches for EVERY skipped account BEFORE draining unwritable
    // adapters (`let_go` drains queued non-user prompts and clears pending switches), so an
    // adapter that becomes unwritable after this snapshot is still cleaned up or disarmed without
    // losing its queued idle work; dirty running sessions are snapshotted AFTER `let_go`.
    let pre_detach_idle = {
        let sync = super::remember::lock_turn_sync();
        if !drained || super::steer::has_pending_drain(&pick) {
            super::steer::persist_timed_out_rollbacks(&sync, &pick);
        }
        for h in &mut handed {
            for s in &mut h.sessions {
                if super::remember::is_unflushed_queue_dirty(&s.key) {
                    s.queue_dirty = true;
                }
                if s.pending_turn_mark.is_none() {
                    s.pending_turn_mark = super::remember::pending_turn_mark(&s.key);
                }
                handed_live.insert(s.key.clone());
            }
        }
        recovered::snapshot_skipped_idle(&sync, &skipped_accounts, &handed_live)
    };
    #[cfg(test)]
    run_after_unwritable_snapshot_hook(&skipped_accounts);
    let dispositions = drain_unwritable_and_orphans(&skipped, &pick, &mut handed);
    let sync = super::remember::lock_turn_sync();
    let recovered = recovered::collect_final_recovered(&sync, &pick, &handed_live, &skipped_accounts, pre_detach_idle, &dispositions);
    (handed, recovered)
}

#[cfg(test)]
static AFTER_UNWRITABLE_SNAPSHOT_HOOK: OnceLock<Mutex<HashMap<String, Box<dyn FnOnce() + Send>>>> = OnceLock::new();

#[cfg(test)]
fn run_after_unwritable_snapshot_hook(accounts: &HashSet<String>) {
    let hooks: Vec<Box<dyn FnOnce() + Send>> = {
        let Some(m) = AFTER_UNWRITABLE_SNAPSHOT_HOOK.get() else {
            return;
        };
        let mut map = m.lock().unwrap_or_else(|e| e.into_inner());
        accounts.iter().filter_map(|a| map.remove(a)).collect()
    };
    for hook in hooks {
        hook();
    }
}

#[cfg(test)]
static BEFORE_VALIDATE_HANDED_HOOK: OnceLock<Mutex<HashMap<String, Box<dyn FnOnce() + Send>>>> = OnceLock::new();

#[cfg(test)]
fn run_before_validate_handed_hook(account: &str) {
    let hook = BEFORE_VALIDATE_HANDED_HOOK
        .get()
        .and_then(|m| m.lock().unwrap_or_else(|e| e.into_inner()).remove(account));
    if let Some(h) = hook {
        h();
    }
}

fn cleanup_only_handed(account: String, ag: Option<&Agent>, cleanup: crate::procs::CleanupState) -> Handed {
    Handed {
        account,
        who: ag.and_then(|a| a.who.clone()),
        packages: ag.and_then(|a| a.packages.clone()),
        told: ag.and_then(|a| a.told.clone()),
        pid: cleanup.pid,
        own_group: cleanup.own_group,
        escaped_procs: cleanup.escaped_procs,
        verification_incomplete: cleanup.incomplete,
        caps: ag.map_or(Value::Null, |a| a.caps.lock().unwrap_or_else(|e| e.into_inner()).clone()),
        next_id: 1,
        pending_ids: Vec::new(),
        unread: Vec::new(),
        sessions: Vec::new(),
        stdin_fd: -1,
        stdout_fd: -1,
        watcher: 0,
        lifeline_fd: -1,
    }
}

/// Drains every skipped adapter (its stdout reader is already permanently stopped ahead of `exec`,
/// so it must either finish abort/reap now or disarm and carry owned live PID/group/escaped state
/// across `exec`) and exports all pending `ChildTree` orphan reapers matching `pick` (never
/// suppressing them behind a live adapter on the same account).
#[cfg(test)]
static AFTER_HANDOVER_ABORT_HOOK: OnceLock<Mutex<HashMap<String, Box<dyn FnOnce() + Send>>>> = OnceLock::new();

#[cfg(test)]
fn set_after_handover_abort_hook(account: &str, hook: Box<dyn FnOnce() + Send>) {
    AFTER_HANDOVER_ABORT_HOOK.get_or_init(|| Mutex::new(HashMap::new())).lock().unwrap_or_else(|e| e.into_inner()).insert(account.to_string(), hook);
}

fn drain_unwritable_and_orphans(skipped: &[Arc<Agent>], pick: &impl Fn(&str) -> bool, handed: &mut Vec<Handed>) -> HashMap<String, recovered::DetachDisposition> {
    let mut dispositions = HashMap::new();
    for ag in skipped {
        let was_writable = ag.client.is_writable() || ag.client.rejected_hand_over();
        // Claim adapter and active-turn ownership BEFORE `abort_within` wakes outstanding RPC
        // waiters with `Failure::Closed`, so a sibling's `run_turn_loop` cannot win `state()`
        // first and drain queued prompts/switches ahead of verified-cut preservation.
        let claimed = recovered::claim_for_handover_abort(&ag.account, &ag.client);
        let finished = ag.client.is_terminated() || ag.client.abort_within(Duration::from_secs(1));
        #[cfg(test)]
        if let Some(hook) = AFTER_HANDOVER_ABORT_HOOK.get().and_then(|m| m.lock().unwrap_or_else(|e| e.into_inner()).remove(&ag.account)) {
            hook();
        }
        let cleanup = if finished { None } else { ag.client.disarm_for_handover() };
        let verified = cleanup.is_none() && ag.client.workers_verified();
        if let Some(claimed) = claimed {
            dispositions.extend(recovered::finish_handover_abort(claimed, verified, cleanup.is_none() && was_writable));
        }
        if let Some(cleanup) = cleanup {
            if cleanup.pid > 1 || !cleanup.escaped_procs.is_empty() {
                handed.push(cleanup_only_handed(ag.account.clone(), Some(ag), cleanup));
            } else if cleanup.incomplete {
                eprintln!("ACP adapter for {} exited without verifying every worker exited during hand-over; not keeping the account blocked.", ag.account);
            }
        } else if !verified {
            eprintln!("ACP adapter for {} finished abort without verifying every worker exited during hand-over; not keeping the account blocked.", ag.account);
        }
    }
    for orphan in crate::procs::take_pending_orphan_reapers(pick) {
        if orphan.state.pid > 1 || !orphan.state.escaped_procs.is_empty() {
            handed.push(cleanup_only_handed(orphan.label, None, orphan.state));
        }
    }
    dispositions
}

pub(super) fn hand_over_matching(pick: impl Fn(&str) -> bool) -> Vec<Handed> {
    let candidates: Vec<(String, Arc<Agent>)> = {
        let st = state();
        st.agents.iter().filter(|(name, ag)| pick(name) && ag.client.is_writable()).map(|(name, ag)| (name.clone(), ag.clone())).collect()
    };
    if candidates.is_empty() {
        return Vec::new();
    }
    let until = Instant::now() + CONTROL_WAIT;
    while Instant::now() < until {
        let busy = {
            let st = state();
            candidates.iter().any(|(name, ag)| ag.client.is_writable() && has_control_in_flight(&st, name, ag))
        };
        if !busy {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    let mut out = Vec::new();
    for (account, ag) in candidates {
        let ready = {
            let st = state();
            ag.client.is_writable() && !has_control_in_flight(&st, &account, &ag)
        };
        if !ready {
            eprintln!("ACP adapter for {account} had a control RPC in flight; skipping hand-over.");
            continue;
        }
        let Some(client) = ag.client.hand_over() else { continue };
        let pending_set: HashSet<u64> = client.pending_ids.iter().copied().collect();
        // If a `session/prompt` response arrived right as the stdout reader stopped, wait briefly
        // for `run_turn_loop` to record the turn end and clear `running`/`prompt_id`.
        let settle_until = Instant::now() + TURN_SETTLE_WAIT;
        let settled = loop {
            let settling = {
                let st = state();
                st.sessions.values().any(|h| h.account == account && h.running && h.prompt_id.is_none_or(|id| !pending_set.contains(&id)))
            };
            if !settling {
                break true;
            }
            if Instant::now() >= settle_until {
                break false;
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        let mut handed = Handed {
            account: account.clone(),
            who: ag.who.clone(),
            packages: ag.packages.clone(),
            // Preserve what this adapter was originally told in `initialize` so an adapter kept
            // across a deferred restart stays marked stale across another server hand-over too.
            told: ag.told.clone(),
            pid: client.pid,
            own_group: client.own_group,
            escaped_procs: client.escaped_procs,
            verification_incomplete: client.verification_incomplete,
            caps: ag.caps.lock().unwrap_or_else(|e| e.into_inner()).clone(),
            next_id: client.next_id,
            pending_ids: client.pending_ids,
            unread: client.unread,
            sessions: Vec::new(),
            stdin_fd: client.stdin_fd,
            stdout_fd: client.stdout_fd,
            watcher: client.watcher,
            lifeline_fd: client.lifeline_fd,
        };
        let reject_handed = |ag: &Agent, mut handed: Handed| {
            // Reclaim process-tree ownership BEFORE closing the dup'd pipe fds so live descendants
            // are captured before EOF and subsequent drain/abort/Drop still owns the tree.
            ag.client.reclaim_rejected_hand_over(crate::procs::CleanupState {
                pid: handed.pid,
                own_group: handed.own_group,
                escaped_procs: std::mem::take(&mut handed.escaped_procs),
                incomplete: handed.verification_incomplete,
            });
            ag.client.keep_lifeline(take_lifeline(&mut handed));
            handed.close_fds();
        };
        if !settled {
            eprintln!("ACP adapter for {account} didn't settle in time; skipping hand-over.");
            reject_handed(&ag, handed);
            continue;
        }
        #[cfg(test)]
        run_before_validate_handed_hook(&account);
        let (sessions, valid) = {
            let mut st = state();
            let mut prompt_ids: HashSet<u64> = HashSet::new();
            let mut ok = true;
            let mut list = Vec::new();
            for (key, h) in st.sessions.iter().filter(|(_, h)| h.account == account && (h.loaded || h.held)) {
                if h.teardown.is_active() || h.replaying || h.loading > 0 || h.cancelling > 0 || h.steering.is_some() || h.superseded.is_some() || h.permissions.iter().any(|p| p.answering) {
                    ok = false;
                    break;
                }
                if h.running {
                    match h.prompt_id {
                        Some(id) if pending_set.contains(&id) => {
                            prompt_ids.insert(id);
                        }
                        _ => {
                            ok = false;
                            break;
                        }
                    }
                }
                let mut compat_queue = Vec::with_capacity(h.priority_next.len() + h.queue.len());
                compat_queue.extend(h.priority_next.iter().cloned());
                compat_queue.extend(h.queue.iter().cloned());
                let steer_recovery = h
                    .steer_recovery
                    .as_ref()
                    .and_then(|(claim, rec)| h.turn.as_ref().is_some_and(|t| t.is(claim)).then(|| super::steer::snapshot_recovery(rec)).flatten());
                let mut returned = h.returned.clone();
                if let Some(sp) = &h.starting_prompt {
                    for d in &sp.deferred_returned {
                        if !returned.iter().any(|m| m.id == d.id) {
                            returned.push(d.clone());
                        }
                    }
                }
                list.push(HandedSession {
                    key: key.clone(),
                    id: h.id.clone(),
                    cwd: h.cwd.clone(),
                    loaded: h.loaded,
                    held: h.held,
                    running: h.running,
                    autonomous_busy: h.autonomous_busy,
                    background_waiting: h.background_waiting,
                    autonomous_at: h.autonomous_at,
                    prompt_id: h.prompt_id,
                    since: h.since,
                    note_seq: h.note_seq,
                    permissions: h.permissions.clone(),
                    queue: compat_queue.clone(),
                    queued_items: compat_queue,
                    priority_next: Vec::new(),
                    priority_next_ids: h.priority_next.iter().map(|m| m.id.clone()).collect(),
                    starting_prompt: h.starting_prompt.as_ref().map(|sp| sp.msg.clone()),
                    returned,
                    pending_model: super::options::OrderedSwitch::wire_value(&h.pending_model),
                    pending_effort: super::options::OrderedSwitch::wire_value(&h.pending_effort),
                    pending_switch_order: (super::options::OrderedSwitch::seq_of(&h.pending_model), super::options::OrderedSwitch::seq_of(&h.pending_effort)),
                    text: h.text.clone(),
                    tool: h.tool.clone(),
                    error: h.error.clone(),
                    options: h.options.clone(),
                    no_model: h.no_model.clone(),
                    remembered: h.remembered,
                    #[cfg(test)]
                    remembered_file: h.remembered_file.clone(),
                    cut_off: h.cut_off,
                    not_cut_off: h.not_cut_off,
                    cancelled: h.turn.as_ref().is_some_and(Claim::is_cancelled),
                    steer_recovery,
                    unflushed_pause: h.unflushed_pause,
                    queue_dirty: super::remember::is_unflushed_queue_dirty(&key),
                    pending_turn_mark: super::remember::pending_turn_mark(&key),
                    dispatch_idle: h.dispatch_idle || (!h.running && h.cut_off.is_none() && h.unflushed_pause.is_none() && has_idle_work(h)),
                    turn_switch_err: h.turn_switch_err.clone(),
                    after_prompt_switch: h.after_prompt_switch.clone(),
                    out_of_turn_permissions: h.permissions.iter().filter(|p| h.permission_owners.get(&p.asked_at).is_some_and(Option::is_none)).map(|p| p.asked_at).collect(),
                    close_after_turn: h.close_after_turn,
                    accept_all: h.accept_all,
                });
            }
            if ok && handed.pending_ids.iter().any(|id| !prompt_ids.contains(id)) {
                ok = false;
            }
            if ok {
                st.agents.remove(&account);
            }
            (list, ok)
        };
        if !valid {
            eprintln!("ACP adapter for {account} changed state during hand-over; skipping.");
            reject_handed(&ag, handed);
            continue;
        }
        handed.sessions = sessions;
        out.push(handed);
    }
    out
}

/// RAII lease on an `Agent` incremented atomically under `state()` when selected, so a concurrent
/// turn completion on another session cannot retire or detach the adapter before this operation
/// finishes registering its session or completes its control RPCs.
pub(super) struct AgentLease(pub(super) Arc<Agent>);

impl std::ops::Deref for AgentLease {
    type Target = Agent;

    fn deref(&self) -> &Agent {
        &self.0
    }
}

impl AgentLease {
    pub(super) fn into_arc(self) -> Arc<Agent> {
        let ag = self.0.clone();
        drop(self);
        ag
    }
}

impl Drop for AgentLease {
    fn drop(&mut self) {
        self.0.leases.fetch_sub(1, Ordering::SeqCst);
        idle::note_used(&self.0.account);
    }
}

impl Agent {
    pub(super) fn lease(self: &Arc<Self>) -> AgentLease {
        self.leases.fetch_add(1, Ordering::SeqCst);
        idle::note_used(&self.account);
        AgentLease(self.clone())
    }

    /// Whether this adapter was told otherwise than this build tells one (`start_mode::told_for`).
    pub(super) fn caps_stale(&self) -> bool {
        self.told.as_ref() != Some(&super::start_mode::told_for(self.who.as_ref().map(|(harness, _)| *harness), self.packages.is_some()))
    }

    /// Whether this adapter was launched on an older managed npm package stamp.
    pub(super) fn packages_stale(&self) -> bool {
        self.packages.as_deref().is_some_and(|was| was != package_stamp())
    }
}

/// How long a retired stale adapter gets after stdin EOF to run its cleanup (`dispose()`) and
/// close its harness subprocesses before being force-killed.
const RETIRE_GRACE: Duration = Duration::from_secs(5);

/// Whether `account` still has any open turn (including an autonomous harness turn), pending
/// permission/form, queued prompt or switch, active caller lease, or in-flight RPC on `ag` that
/// keeps a stale adapter from being retired right now.
fn account_busy(st: &State, account: &str, ag: &Agent) -> bool {
    let sessions_busy = st.sessions.values().any(|h| {
        h.account == account
            && (h.running
                || h.autonomous_busy
                || h.background_waiting
                || !h.permissions.is_empty()
                || h.loading > 0
                || h.teardown.is_active()
                || h.cancelling > 0
                || h.replaying
                || h.starting_prompt.is_some()
                || h.steering.is_some()
                || !h.queue.is_empty()
                || h.pending_model.is_some()
                || h.pending_effort.is_some())
    });
    sessions_busy || ag.leases.load(Ordering::SeqCst) > 0 || !ag.client.pending_ids().is_empty()
}

fn packages_unavailable_in_test(st: &State, account: &str) -> bool {
    #[cfg(test)]
    return st.packages_unavailable.contains(account);
    #[cfg(not(test))]
    {
        let _ = (st, account);
        false
    }
}

fn detach_retired_locked(st: &mut State, account: &str) -> Option<Arc<Agent>> {
    let ag = st.agents.remove(account)?;
    for h in st.sessions.values_mut().filter(|h| h.account == account && (h.loaded || h.held)) {
        h.loaded = false;
        h.held = false;
        h.close_after_turn = false;
        h.autonomous_busy = false;
        h.background_waiting = false;
        h.autonomous_at = 0;
    }
    Some(ag)
}

enum RetireCheck {
    None,
    Retired(Arc<Agent>),
    NeedsPackageCheck(Arc<Agent>),
}

/// Inspects `account`'s adapter under `state()` without performing disk I/O: capability-stale
/// idle adapters detach immediately; package-stale idle adapters return a candidate so the caller
/// checks `packages_ready()` off-lock and revalidates before detaching.
fn check_retire_locked(st: &mut State, account: &str) -> RetireCheck {
    if HANDING_OVER.load(Ordering::SeqCst) {
        return RetireCheck::None;
    }
    let Some(ag) = st.agents.get(account) else { return RetireCheck::None };
    if !ag.client.is_writable() || account_busy(st, account, ag) {
        return RetireCheck::None;
    }
    if ag.caps_stale() {
        return detach_retired_locked(st, account).map_or(RetireCheck::None, RetireCheck::Retired);
    }
    if !ag.packages_stale() || packages_unavailable_in_test(st, account) {
        return RetireCheck::None;
    }
    RetireCheck::NeedsPackageCheck(ag.clone())
}

fn commit_package_retire(account: &str, candidate: &Arc<Agent>) -> Option<Arc<Agent>> {
    let mut st = state();
    if HANDING_OVER.load(Ordering::SeqCst) || packages_unavailable_in_test(&st, account) {
        return None;
    }
    let ag = st.agents.get(account)?;
    if !Arc::ptr_eq(ag, candidate) || !ag.client.is_writable() || !ag.packages_stale() || account_busy(&st, account, ag) {
        return None;
    }
    detach_retired_locked(&mut st, account)
}

/// Shuts down a retired adapter (a stale one, or an idle one: idle.rs) gently via stdin EOF
/// (`RETIRE_GRACE`) on a background thread (never under `state()` and never on the RPC reader
/// thread) so it can run `dispose()` and close its harness subprocesses, then notifies the board.
/// `why` goes in the server's log.
fn drop_retired(account: &str, retired: Option<Arc<Agent>>, why: &str) -> bool {
    let Some(ag) = retired else { return false };
    eprintln!("ACP adapter for {account} is now idle; {why}.");
    let _ = std::thread::Builder::new().name("acp-retire".into()).spawn(move || {
        ag.client.end_gracefully(RETIRE_GRACE);
        drop(ag);
    });
    notify(Change::Board);
    true
}

/// Retires `account`'s stale adapter if every hosted session on it is now idle, doing package
/// manifest checks off-lock only when the adapter is actually package-stale and idle.
pub(super) fn retire_if_stale(account: &str) -> bool {
    let check = {
        let mut st = state();
        check_retire_locked(&mut st, account)
    };
    match check {
        RetireCheck::None => false,
        RetireCheck::Retired(ag) => drop_retired(account, Some(ag), STALE),
        RetireCheck::NeedsPackageCheck(candidate) => {
            if !super::install::packages_ready() {
                return false;
            }
            drop_retired(account, commit_package_retire(account, &candidate), STALE)
        }
    }
}

/// What the server's log says of a stale adapter it retires.
const STALE: &str = "retiring stale adapter so the next use starts the updated package";

/// Retires every idle stale adapter across all accounts (called once `install_adapters` finishes
/// installing updated managed packages on disk).
pub(super) fn retire_all_stale() {
    let (mut retired, mut pending) = (Vec::new(), Vec::new());
    {
        let mut st = state();
        let accounts: Vec<String> = st.agents.keys().cloned().collect();
        for account in accounts {
            match check_retire_locked(&mut st, &account) {
                RetireCheck::None => {}
                RetireCheck::Retired(ag) => retired.push((account, ag)),
                RetireCheck::NeedsPackageCheck(ag) => pending.push((account, ag)),
            }
        }
    }
    if !pending.is_empty() && super::install::packages_ready() {
        for (account, candidate) in pending {
            if let Some(ag) = commit_package_retire(&account, &candidate) {
                retired.push((account, ag));
            }
        }
    }
    for (account, ag) in retired {
        drop_retired(&account, Some(ag), STALE);
    }
}

/// Whether a handed adapter has any session with an active turn, pending permission/form, or
/// queued prompt/switch that would be interrupted or lost if the adapter restarted right now.
fn has_active_work(h: &Handed) -> bool {
    let pending: HashSet<u64> = h.pending_ids.iter().copied().collect();
    h.sessions.iter().any(|s| {
        (s.running && s.prompt_id.is_some_and(|id| pending.contains(&id)))
            || s.autonomous_busy
            || s.background_waiting
            || !s.permissions.is_empty()
            || !s.queue.is_empty()
            || !s.queued_items.is_empty()
            || s.starting_prompt.is_some()
            || s.pending_model.is_some()
            || s.pending_effort.is_some()
    })
}

fn merge_returned(dst: &mut Vec<QueuedMessage>, extra: Vec<QueuedMessage>) {
    for msg in extra {
        if !dst.iter().any(|m| m.id == msg.id) {
            dst.push(msg);
        }
    }
}

fn merge_held(dst: &mut Vec<HeldPrompt>, extra: Vec<HeldPrompt>) {
    for msg in extra {
        if !dst.iter().any(|m| m.id == msg.id) {
            dst.push(msg);
        }
    }
}

enum UnreusedSync {
    Pause(String, i64, i64, bool),
    Mark(String, i64, TurnMark, bool),
    Queue(String, bool),
}

fn flush_unreused_sync(pending: Vec<UnreusedSync>) {
    if pending.is_empty() {
        return;
    }
    let sync = super::remember::lock_turn_sync();
    for item in pending {
        match item {
            UnreusedSync::Pause(key, cancel_id, at, remembered) if remembered => {
                if super::remember::try_note_queue_and_turn_locked(&sync, &key, Some((cancel_id, TurnMark::Paused(at)))).is_ok() {
                    super::set(&key, |h| {
                        if h.unflushed_pause == Some((cancel_id, at)) {
                            h.unflushed_pause = None;
                        }
                    });
                }
            }
            UnreusedSync::Mark(key, began, mark, remembered) if remembered => {
                super::remember::note_queue_and_turn_locked(&sync, &key, Some((began, mark)));
            }
            UnreusedSync::Queue(key, remembered) if remembered => {
                super::remember::note_queue_locked(&sync, &key);
            }
            _ => {}
        }
    }
    drop(sync);
}

/// Ownership snapshot of an unreattached adapter captured BEFORE its pipes are closed.
/// Applies a persisted recovery block to `h` when worker termination could not be verified (e.g.
/// a legacy ungrouped reattached adapter or incomplete descendant verification): clears `cut_off`,
/// records a monotonic `not_cut_off` + `unflushed_pause`, sets the recovery-block error, and
/// returns `(block_id, block_at)` for persisting `TurnMark::Paused(block_at)`.
pub(super) fn apply_recovery_block(h: &mut Hosted, now: i64) -> (i64, i64) {
    let block_at = h.not_cut_off.unwrap_or(0).max(now).max(h.since).max(h.note_seq).max(h.cut_off.unwrap_or(0));
    let block_id = (h.note_seq.max(h.since).max(h.cut_off.unwrap_or(0)) + 1).max(block_at);
    (h.cut_off, h.cut_off_shown, h.claimed_cut, h.claimed_cut_turn, h.recovering_cut) = (None, None, None, None, None);
    h.not_cut_off = Some(block_at);
    h.note_seq = h.note_seq.max(block_id);
    h.unflushed_pause = Some((block_id, block_at));
    h.error = Some("Its previous agent is still running; couldn't stop it to recover.".into());
    (block_id, block_at)
}

/// Ownership and verified-descendant snapshot of an unreattached adapter captured BEFORE its pipes
/// are closed (`crate::procs::ChildTree`).
#[cfg(test)]
fn snapshot_adapter_tree(pid: u32, handed_own_group: bool) -> crate::procs::ChildTree {
    crate::procs::ChildTree::snapshot(pid, handed_own_group)
}

fn snapshot_handed_tree(h: &Handed) -> crate::procs::ChildTree {
    crate::procs::ChildTree::snapshot_with(h.pid, h.own_group, &h.escaped_procs, h.verification_incomplete).with_label(h.account.clone())
}

#[cfg(test)]
fn retire_unreattached_gracefully(snap: crate::procs::ChildTree, grace: Duration) -> bool {
    snap.retire_gracefully(grace)
}

#[cfg(test)]
fn terminate_unreattached(snap: crate::procs::ChildTree) -> bool {
    snap.terminate()
}

/// Restores sessions whose handed adapter was retired or failed to re-attach, merging handed
/// pauses, drafts (including steering snapshots), queued follow-ups, and active-turn cut markers
/// into any cold-loaded state by turn order so neither queued prompts nor turn boundaries are lost
/// and stopped or finished turns are never revived.
#[cfg(test)]
fn restore_unreused_sessions(account: &str, sessions: Vec<HandedSession>, terminated: bool) -> bool {
    let outcome = if terminated { crate::procs::CleanupOutcome::Verified } else { crate::procs::CleanupOutcome::Unverifiable };
    restore_unreused_sessions_with(account, sessions, outcome, super::NOTIFY.get().is_some())
}

struct UnreusedIdleTurn {
    cut_off: Option<i64>,
    not_cut_off: Option<i64>,
    pending_pause: Option<(i64, i64)>,
    clear_stale_cut: Option<i64>,
    persist_active_cut: Option<i64>,
    persist_turn_mark: Option<(i64, TurnMark)>,
}

/// Reconciles an idle `HandedSession`'s turn boundary (`pending_turn_mark`, `cut_off`,
/// `not_cut_off`, `s_seq`) against any cold-loaded disk row (`prev_cut`, `prev_not_cut`,
/// `prev_seq`) so neither newer Stop boundaries nor `RestoreActive` marks are overwritten.
#[allow(clippy::too_many_arguments)]
fn reconcile_unreused_idle_turn(
    pending_turn_mark: Option<(i64, TurnMark)>,
    s_cut_off: Option<i64>,
    s_not_cut_off: Option<i64>,
    s_seq: i64,
    prev_present: bool,
    prev_cut: Option<i64>,
    prev_not_cut: Option<i64>,
    prev_seq: i64,
) -> UnreusedIdleTurn {
    let prev_has_pause = prev_cut.is_none() && prev_not_cut.is_some();
    let mut out = UnreusedIdleTurn {
        cut_off: None,
        not_cut_off: prev_not_cut,
        pending_pause: None,
        clear_stale_cut: None,
        persist_active_cut: None,
        persist_turn_mark: None,
    };
    if let Some((mark_began, mark @ TurnMark::RestoreActive { expected, restore })) = pending_turn_mark {
        if prev_has_pause && prev_seq >= expected {
            return out;
        }
        if prev_cut.is_some_and(|c| c > expected) {
            (out.cut_off, out.not_cut_off) = (prev_cut, None);
            return out;
        }
        if !prev_present || prev_cut != Some(restore) || prev_not_cut.is_some() {
            out.persist_turn_mark = Some((mark_began, mark));
        }
        (out.cut_off, out.not_cut_off) = (Some(restore), None);
        return out;
    }
    if let Some(s_cut) = s_cut_off {
        if prev_has_pause && prev_seq >= s_cut {
            // Cold disk row holds a newer Stop boundary than the handed cut.
            return out;
        }
        let win_cut = prev_cut.map_or(s_cut, |pc| pc.max(s_cut));
        let disk_cut_stale = !prev_present || prev_cut != Some(win_cut) || prev_not_cut.is_some();
        (out.cut_off, out.not_cut_off, out.persist_active_cut) = (Some(win_cut), None, disk_cut_stale.then_some(win_cut));
        return out;
    }
    if let Some(pause_at) = s_not_cut_off {
        let pause_id = s_seq.max(pause_at);
        if prev_cut.is_some_and(|c| c > pause_id) {
            (out.cut_off, out.not_cut_off) = (prev_cut, None);
            return out;
        }
        let resolved_at = prev_not_cut.map_or(pause_at, |w| w.max(pause_at));
        let resolved_id = if prev_has_pause { pause_id.max(prev_seq) } else { pause_id };
        let disk_pause_stale = !prev_present
            || prev_cut.is_some()
            || prev_not_cut.is_none()
            || prev_seq < resolved_id
            || prev_not_cut.is_some_and(|w| w < resolved_at);
        (out.not_cut_off, out.pending_pause) = (Some(resolved_at), disk_pause_stale.then_some((resolved_id, resolved_at)));
        return out;
    }
    if prev_cut.is_some_and(|c| c > s_seq) {
        (out.cut_off, out.not_cut_off) = (prev_cut, None);
    } else if let Some(stale_cut) = prev_cut {
        // Handed finished turn (`s_seq >= stale_cut`) supersedes stale active disk row.
        out.clear_stale_cut = Some(stale_cut);
    }
    out
}

fn restore_unreused_sessions_with(account: &str, sessions: Vec<HandedSession>, outcome: crate::procs::CleanupOutcome, notify_ready: bool) -> bool {
    let notify_override = (!notify_ready).then_some(false);
    let terminated = outcome == crate::procs::CleanupOutcome::Verified;
    let can_keep_idle = outcome != crate::procs::CleanupOutcome::Unverifiable;
    let mut pending: Vec<UnreusedSync> = Vec::new();
    let mut to_dispatch_idle: Vec<String> = Vec::new();
    let now = crate::util::now_ms();
    {
        let mut st = state();
        for s in sessions {
            let mut handed_queue = if !s.queued_items.is_empty() { s.queued_items } else { s.queue };
            let mut priority_next = queue::split_priority_next(s.priority_next, &s.priority_next_ids, &mut handed_queue);
            queue::normalize(&mut handed_queue);
            if s.unflushed_pause.is_none()
                && !s.running
                && !s.queue_dirty
                && s.pending_turn_mark.is_none()
                && s.pending_model.is_none()
                && s.pending_effort.is_none()
                && !s.dispatch_idle
                && s.returned.is_empty()
                && s.steer_recovery.as_ref().is_none_or(|r| !super::steer::snapshot_has_returned(r))
                && handed_queue.is_empty()
                && priority_next.is_empty()
                && s.starting_prompt.is_none()
                && s.cut_off.is_none()
                && s.not_cut_off.is_none()
                && !st.sessions.contains_key(&s.key)
            {
                continue;
            }
            let prev = st.sessions.remove(&s.key);
            let prev_seq = prev.as_ref().map_or(0, |p| p.note_seq);
            let key = s.key.clone();
            let remembered = s.remembered || prev.as_ref().is_some_and(|p| p.remembered);
            #[cfg(test)]
            let remembered_file = s.remembered_file.or_else(|| prev.as_ref().and_then(|p| p.remembered_file.clone()));
            let mut returned = s.returned;
            if let Some(rec) = &s.steer_recovery {
                super::steer::merge_snapshot_returned(rec, &mut returned);
            }
            let mut error = s.error;
            let mut restored_model = None;
            let mut restored_effort = None;
            let mut restored_dispatch_idle = false;
            let (mut queue, mut pnext, cut_off, not_cut_off, unflushed_pause, sync_item) = if let Some((cancel_id, at)) = s.unflushed_pause {
                unread::note_key(&key, s.starting_prompt.iter().chain(&priority_next).chain(&handed_queue), Ended::Stopped);
                if let Some(p) = prev {
                    if !s.queue_dirty {
                        merge_returned(&mut returned, p.returned);
                    }
                }
                (
                    Vec::new(),
                    Vec::new(),
                    None,
                    s.not_cut_off.or(Some(at)),
                    Some((cancel_id, at)),
                    Some(UnreusedSync::Pause(key.clone(), cancel_id, at, remembered)),
                )
            } else if s.running {
                let suppressed = !s.permissions.is_empty() || s.cancelled;
                if suppressed {
                    let mut all_q = Vec::new();
                    if let Some(sp) = s.starting_prompt {
                        all_q.push(sp);
                    }
                    all_q.append(&mut priority_next);
                    all_q.append(&mut handed_queue);
                    if let Some(p) = prev {
                        if !s.queue_dirty {
                            merge_held(&mut all_q, p.priority_next);
                            merge_held(&mut all_q, p.queue);
                            merge_returned(&mut returned, p.returned);
                        }
                    }
                    unread::return_from_key(&key, &mut returned, all_q, Ended::handed_over(s.cancelled));
                    let pause_at = s.not_cut_off.map_or(now, |w| w.max(now));
                    let cancel_id = if s.cancelled { s.note_seq.max(s.since) } else { s.since };
                    (
                        Vec::new(),
                        Vec::new(),
                        None,
                        Some(pause_at),
                        Some((cancel_id, pause_at)),
                        Some(UnreusedSync::Pause(key.clone(), cancel_id, pause_at, remembered)),
                    )
                } else {
                    unread::note_key(&key, &s.starting_prompt, Ended::Restarted);
                    if let Some(sp) = s.starting_prompt.filter(queue::is_user) {
                        merge_returned(&mut returned, vec![sp.into_wire()]);
                    }
                    let (prev_cut, prev_not_cut) = match prev {
                        Some(p) => {
                            if !s.queue_dirty {
                                merge_held(&mut priority_next, p.priority_next);
                                merge_held(&mut handed_queue, p.queue);
                                merge_returned(&mut returned, p.returned);
                            }
                            (p.cut_off, p.not_cut_off)
                        }
                        None => (None, None),
                    };
                    let prev_has_pause = prev_cut.is_none() && prev_not_cut.is_some();
                    let s_cut = (s.since > 0).then_some(s.since);
                    if prev_has_pause && s_cut.is_none_or(|c| prev_seq >= c) {
                        let mut all_q = Vec::new();
                        all_q.append(&mut priority_next);
                        all_q.append(&mut handed_queue);
                        unread::return_from_key(&key, &mut returned, all_q, Ended::Stopped);
                        let sync_item = (s.queue_dirty || !returned.is_empty()).then(|| UnreusedSync::Queue(key.clone(), remembered));
                        (Vec::new(), Vec::new(), None, prev_not_cut, None, sync_item)
                    } else if terminated {
                        let cut_began = match (s_cut, prev_cut) {
                            (Some(a), Some(b)) => Some(a.max(b)),
                            (a, b) => a.or(b),
                        };
                        let sync_item = cut_began
                            .map(|b| UnreusedSync::Mark(key.clone(), b, TurnMark::Active, remembered))
                            .or_else(|| s.queue_dirty.then(|| UnreusedSync::Queue(key.clone(), remembered)));
                        (handed_queue, priority_next, cut_began, None, None, sync_item)
                    } else {
                        let mut all_q = Vec::new();
                        all_q.append(&mut priority_next);
                        all_q.append(&mut handed_queue);
                        unread::return_from_key(&key, &mut returned, all_q, Ended::Failed);
                        let block_at = prev_not_cut.unwrap_or(0).max(s.not_cut_off.unwrap_or(0)).max(now).max(s.since).max(s.note_seq);
                        let block_id = (s.note_seq.max(s.since).max(prev_seq).max(prev_cut.unwrap_or(0)) + 1).max(block_at);
                        error = Some("Its previous agent is still running; couldn't stop it to recover.".into());
                        (
                            Vec::new(),
                            Vec::new(),
                            None,
                            Some(block_at),
                            Some((block_id, block_at)),
                            Some(UnreusedSync::Pause(key.clone(), block_id, block_at, remembered)),
                        )
                    }
                }
            } else {
                let s_seq = s.note_seq.max(s.since);
                let prev_present = prev.is_some();
                let (prev_cut, prev_not_cut) = match prev {
                    Some(p) => {
                        if !s.queue_dirty {
                            merge_held(&mut priority_next, p.priority_next);
                            merge_held(&mut handed_queue, p.queue);
                            merge_returned(&mut returned, p.returned);
                        }
                        (p.cut_off, p.not_cut_off)
                    }
                    None => (None, None),
                };
                let prev_has_pause = prev_cut.is_none() && prev_not_cut.is_some();
                let mut turn = reconcile_unreused_idle_turn(
                    s.pending_turn_mark,
                    s.cut_off,
                    s.not_cut_off,
                    s_seq,
                    prev_present,
                    prev_cut,
                    prev_not_cut,
                    prev_seq,
                );
                if !terminated && (turn.cut_off.is_some() || s.autonomous_busy) {
                    let block_at = turn.not_cut_off.unwrap_or(0).max(prev_not_cut.unwrap_or(0)).max(now).max(s_seq).max(turn.cut_off.unwrap_or(0));
                    let block_id = (s_seq.max(prev_seq).max(turn.cut_off.unwrap_or(0)).max(prev_cut.unwrap_or(0)) + 1).max(block_at);
                    turn.cut_off = None;
                    turn.not_cut_off = Some(block_at);
                    turn.pending_pause = Some((block_id, block_at));
                    turn.persist_active_cut = None;
                    turn.persist_turn_mark = None;
                    error = Some("Its previous agent is still running; couldn't stop it to recover.".into());
                }
                let disk_pause_newer = prev_has_pause && (prev_seq > s_seq || (prev_seq == s_seq && s.not_cut_off.is_none()));
                let keep_idle_dispatch = can_keep_idle
                    && turn.cut_off.is_none()
                    && turn.pending_pause.is_none()
                    && s.cut_off.is_none()
                    && !disk_pause_newer
                    && (s.dispatch_idle || turn.not_cut_off.is_none())
                    && (s.starting_prompt.is_some()
                        || !priority_next.is_empty()
                        || !handed_queue.is_empty()
                        || s.pending_model.is_some()
                        || s.pending_effort.is_some()
                        || s.after_prompt_switch.is_some());
                if keep_idle_dispatch {
                    if let Some(sp) = s.starting_prompt {
                        handed_queue.insert(0, sp);
                    }
                    // Cold-loading an idle disk row moves queued user prompts into `prev.returned`;
                    // drop any IDs kept runnable here so the prompt isn't both sent and duplicated
                    // in the reply box, while preserving unrelated returned drafts.
                    returned.retain(|r| !priority_next.iter().any(|m| m.id == r.id) && !handed_queue.iter().any(|m| m.id == r.id));
                    restored_model = super::options::OrderedSwitch::from_wire(s.pending_model, s.pending_switch_order.0);
                    restored_effort = super::options::OrderedSwitch::from_wire(s.pending_effort, s.pending_switch_order.1);
                    restored_dispatch_idle = true;
                } else if turn.cut_off.is_none() {
                    let mut all_q = Vec::new();
                    if let Some(sp) = s.starting_prompt {
                        all_q.push(sp);
                    }
                    all_q.append(&mut priority_next);
                    all_q.append(&mut handed_queue);
                    unread::return_from_key(&key, &mut returned, all_q, Ended::Restarted);
                }
                let sync_item = if let Some((cancel_id, at)) = turn.pending_pause {
                    Some(UnreusedSync::Pause(key.clone(), cancel_id, at, remembered))
                } else if let Some(stale_cut) = turn.clear_stale_cut {
                    Some(UnreusedSync::Mark(key.clone(), stale_cut, TurnMark::Done, remembered))
                } else if let Some(active_cut) = turn.persist_active_cut {
                    Some(UnreusedSync::Mark(key.clone(), active_cut, TurnMark::Active, remembered))
                } else if let Some((mark_began, mark)) = turn.persist_turn_mark.or_else(|| s.pending_turn_mark.filter(|(_, m)| !matches!(m, TurnMark::RestoreActive { .. }))) {
                    Some(UnreusedSync::Mark(key.clone(), mark_began, mark, remembered))
                } else {
                    (s.queue_dirty || !returned.is_empty() || !handed_queue.is_empty() || !priority_next.is_empty()).then(|| UnreusedSync::Queue(key.clone(), remembered))
                };
                (handed_queue, priority_next, turn.cut_off, turn.not_cut_off, turn.pending_pause, sync_item)
            };
            queue::normalize(&mut queue);
            pnext.retain(|p| !queue.iter().any(|q| q.id == p.id));
            let restored_after_prompt = if unflushed_pause.is_none() && (cut_off.is_some() || restored_dispatch_idle) {
                recovered::resolve_after_prompt_switch(&pnext, &queue, s.after_prompt_switch, &mut restored_model, &mut restored_effort)
            } else {
                None
            };
            let note_seq = s.note_seq.max(s.since).max(prev_seq).max(unflushed_pause.map_or(0, |(id, _)| id)).max(cut_off.unwrap_or(0));
            if restored_dispatch_idle {
                to_dispatch_idle.push(s.key.clone());
            }
            let hosted = Hosted {
                account: account.to_string(), id: s.id, cwd: s.cwd, loaded: false, held: false, close_after_turn: false, accept_all: s.accept_all,
                running: false, turn: None, prompt_id: None, since: s.since, note_seq, queue, priority_next: pnext,
                returned, pending_model: restored_model, pending_effort: restored_effort,
                after_prompt_switch: restored_after_prompt, dispatch_idle: restored_dispatch_idle, error,
                options: s.options, no_model: s.no_model, remembered,
                #[cfg(test)]
                remembered_file,
                cut_off, not_cut_off, unflushed_pause, ..Default::default()
            };
            super::options::ConfigOwner::sync_from_hosted(&hosted);
            st.sessions.insert(s.key, hosted);
            if let Some(item) = sync_item {
                pending.push(item);
            }
        }
    }
    let changed = !pending.is_empty() || !to_dispatch_idle.is_empty();
    flush_unreused_sync(pending);
    for key in to_dispatch_idle {
        recovered::dispatch_idle_session(&key, notify_override, None);
    }
    changed
}

/// Restores adapter-independent pending Stop pauses carried across a server `exec`
/// (`hand_over_pauses`), attempting an immediate checked flush and retaining `unflushed_pause` if
/// `hosted.json` is still unwritable. Returns how many pending pauses were restored.
pub fn take_over_pauses(pauses: Vec<HandedPause>) -> usize {
    if pauses.is_empty() {
        return 0;
    }
    let mut pending: Vec<UnreusedSync> = Vec::new();
    let mut restored = 0;
    {
        let mut st = state();
        for p in pauses {
            let (cancel_id, at) = p.unflushed_pause;
            let key = p.key.clone();
            let not_cut_off = p.not_cut_off.map_or(at, |w| w.max(at));
            if let Some(existing) = st.sessions.get_mut(&p.key).filter(|h| h.loaded || h.held) {
                if existing.unflushed_pause.is_none() && existing.cut_off.is_none() && existing.not_cut_off.is_some_and(|w| w >= at) {
                    continue;
                }
                existing.cut_off = None;
                existing.not_cut_off = Some(existing.not_cut_off.map_or(not_cut_off, |w| w.max(not_cut_off)));
                existing.note_seq = existing.note_seq.max(p.note_seq).max(cancel_id);
                existing.unflushed_pause = Some((cancel_id, at));
                existing.queue.clear();
                existing.priority_next.clear();
                merge_returned(&mut existing.returned, p.returned);
                let remembered = existing.remembered || p.remembered;
                existing.remembered = remembered;
                pending.push(UnreusedSync::Pause(key, cancel_id, at, remembered));
                restored += 1;
                continue;
            }
            let prev = st.sessions.remove(&p.key);
            // Keep `p.returned` from the previous server; never merge stale disk drafts back in.
            let returned = p.returned;
            let (remembered, accept_all) = (p.remembered || prev.as_ref().is_some_and(|old| old.remembered), prev.as_ref().is_some_and(|old| old.accept_all));
            #[cfg(test)]
            let remembered_file = p.remembered_file.or_else(|| prev.and_then(|old| old.remembered_file));
            let note_seq = p.note_seq.max(p.since).max(cancel_id);
            st.sessions.insert(
                p.key,
                Hosted {
                    account: p.account,
                    id: p.id,
                    cwd: p.cwd,
                    loaded: false,
                    held: false,
                    close_after_turn: false, accept_all,
                    running: false,
                    turn: None,
                    prompt_id: None,
                    since: p.since,
                    note_seq,
                    returned,
                    error: p.error,
                    options: p.options,
                    no_model: p.no_model,
                    remembered,
                    #[cfg(test)]
                    remembered_file,
                    cut_off: None,
                    not_cut_off: Some(not_cut_off),
                    unflushed_pause: Some((cancel_id, at)),
                    ..Default::default()
                },
            );
            pending.push(UnreusedSync::Pause(key, cancel_id, at, remembered));
            restored += 1;
        }
    }
    flush_unreused_sync(pending);
    if restored > 0 {
        notify(Change::Board);
    }
    restored
}

/// Takes over ACP adapter processes and their sessions handed across an `exec` (`serve.rs`).
/// Must run before the engine's first board scan so handed-over active turns clear the `cut_off`
/// mark `load_remembered` reads from `hosted.json`. Returns how many adapters were taken over.
pub fn take_over(handed: Vec<Handed>) -> usize {
    take_over_with_grace(handed, super::NOTIFY.get().is_some(), RETIRE_GRACE)
}

#[cfg(test)]
pub(super) fn take_over_with(handed: Vec<Handed>, notify_ready: bool) -> usize {
    take_over_with_grace(handed, notify_ready, RETIRE_GRACE)
}

struct RetiringAdapter {
    account: String,
    sessions: Vec<HandedSession>,
    snap: crate::procs::ChildTree,
    stdout: Option<std::fs::File>,
}

pub(super) fn take_over_with_grace(handed: Vec<Handed>, notify_ready: bool, retire_grace: Duration) -> usize {
    let notify_override = (!notify_ready).then_some(false);
    let expected_packages = package_stamp();
    let any_pkg_stale = handed.iter().any(|h| h.packages.as_deref().is_some_and(|was| was != expected_packages));
    let global_pkgs_ready = !any_pkg_stale || super::install::packages_ready();
    let mut taken = 0;
    let mut restored_unreused = false;
    let mut deferred_resumes = Vec::new();
    let mut deferred_flushes: Vec<(Arc<Agent>, String)> = Vec::new();
    let mut deferred_closes: Vec<String> = Vec::new();
    let mut retiring: Vec<RetiringAdapter> = Vec::new();
    let mut unreattached: Vec<(String, Vec<HandedSession>, crate::procs::ChildTree)> = Vec::new();
    for mut h in handed {
        if !h.arrived_whole() {
            let snap = snapshot_handed_tree(&h).with_lifeline(take_lifeline(&mut h));
            h.close_fds();
            unreattached.push((h.account, std::mem::take(&mut h.sessions), snap));
            continue;
        }
        let stale_told = h.told.as_ref() != Some(&super::start_mode::told_for(h.who.as_ref().map(|(harness, _)| *harness), h.packages.is_some()));
        let stale_packages = h.packages.as_deref().is_some_and(|was| was != expected_packages);
        if stale_told || stale_packages {
            let reason = if stale_told {
                "was told another build of Codealong's capabilities"
            } else {
                "was built for different package versions"
            };
            let pkgs_ready = global_pkgs_ready && !packages_unavailable_in_test(&state(), &h.account);
            let can_restart = stale_told || (stale_packages && pkgs_ready);
            if can_restart && !has_active_work(&h) {
                eprintln!("ACP adapter for {} {reason} and is idle; letting it restart.", h.account);
                let snap = snapshot_handed_tree(&h).with_lifeline(take_lifeline(&mut h));
                // Close ONLY stdin first and keep draining stdout nonblockingly during `retire_grace`
                // so final notifications written during `dispose()` never trigger `EPIPE`/`SIGPIPE`.
                // SAFETY: `h.stdin_fd` is owned exclusively by `h` and cleared immediately.
                unsafe { crate::os::pty::close(h.stdin_fd) };
                h.stdin_fd = -1;
                // SAFETY: `h.stdout_fd` is owned exclusively by `h` and transferred to `File`.
                let stdout = match unsafe { crate::os::procs::pipe_from_handed(h.stdout_fd) } {
                    Ok(f) => {
                        crate::procs::nonblocking(&f);
                        Some(f)
                    }
                    Err(_) => {
                        // SAFETY: fallback close when descriptor cannot be wrapped in `File`.
                        unsafe { crate::os::pty::close(h.stdout_fd) };
                        None
                    }
                };
                h.stdout_fd = -1;
                retiring.push(RetiringAdapter { account: h.account, sessions: std::mem::take(&mut h.sessions), snap, stdout });
                continue;
            }
            if !can_restart {
                eprintln!("ACP adapter for {} {reason} but replacement packages aren't installed yet; keeping it until ready.", h.account);
            } else {
                eprintln!("ACP adapter for {} {reason} but has active sessions; keeping it until idle.", h.account);
            }
        }
        let of = h.account.clone();
        // Pre-register `RollbackGuard` + reader `AnswerHook` for every resumed session with
        // `steer_recovery` BEFORE starting the stdout reader so buffered or fast `-32603` replies
        // record `known_non_delivered = true` synchronously with zero gap.
        let mut recovery_guards: HashMap<u64, super::steer::RollbackGuard> = HashMap::new();
        let mut resumed_turns: HashMap<u64, Claim> = HashMap::new();
        let mut answer_hooks: HashMap<u64, rpc::AnswerHook> = HashMap::new();
        for s in &h.sessions {
            if let (true, Some(req_id)) = (s.running, s.prompt_id) {
                let turn = if s.cancelled { Claim::already_cancelled() } else { Claim::already_sent() };
                resumed_turns.insert(req_id, turn.clone());
                if let Some(snap) = s.steer_recovery.as_ref() {
                    let msg_id = snap.queued.as_ref().map(|(m, _, _)| m.id.clone());
                    let prev_settled_known = snap.prev_outcome.is_some();
                    let prev_cancelled = matches!(
                        snap.prev_outcome.as_ref(),
                        Some(super::steer::SettledOutcome::Ok(v)) if v.get("stopReason").and_then(Value::as_str) == Some("cancelled")
                    );
                    let guard = super::steer::RollbackGuard::new(&h.account, &s.key, msg_id, None, 0);
                    let handle = guard.handle();
                    answer_hooks.insert(
                        req_id,
                        Box::new(move |ans| {
                            if ans.is_ok() {
                                turn.mark_settled_from_answer(ans);
                            } else if matches!(ans, Err(rpc::Failure::Refused(_))) && prev_settled_known {
                                if prev_cancelled {
                                    turn.mark_cancelled();
                                }
                                turn.mark_settled();
                            }
                            let outcome = match ans {
                                Ok(v) => super::steer::FlightOutcome::Delivered(Some(v.clone())),
                                Err(rpc::Failure::Refused(_)) => super::steer::FlightOutcome::NotDelivered,
                                Err(_) => super::steer::FlightOutcome::Uncertain,
                            };
                            handle.on_reader_answer(outcome);
                        }),
                    );
                    recovery_guards.insert(req_id, guard);
                } else {
                    answer_hooks.insert(req_id, Box::new(move |ans| turn.mark_settled_from_answer(ans)));
                }
            }
        }
        // Snapshot process ownership BEFORE `from_handed_watched` can close the fds on error so a
        // parent exiting on EOF cannot hide surviving worker children from cleanup.
        let pre_snap = snapshot_handed_tree(&h);
        let lifeline = take_lifeline(&mut h);
        // Gate the reader thread's callbacks until `ag` and its sessions are installed in `state()`
        // so a buffered `$/cancel_request` or update isn't dropped by `current()`.
        let ready = Arc::new((Mutex::new(false), Condvar::new()));
        let gate = ready.clone();
        // SAFETY: `serve.rs::take_handover` received both fds from `HandOverSocket` and passed
        // exclusive ownership here. Seed the reattached owner from `pre_snap.export_state()` so
        // freshly captured live workers and incomplete-verification state transfer into the live
        // `ProcessTree` while leaving `captured == false` for future descendants.
        let restored = unsafe {
            rpc::Client::from_handed_with_cleanup(pre_snap.export_state(), h.stdin_fd, h.stdout_fd, h.next_id, &h.pending_ids, h.unread, rpc::Wire::JsonRpc2, answer_hooks, move |link, heard| {
                let (lock, cv) = &*gate;
                let mut open = lock.lock().unwrap_or_else(|e| e.into_inner());
                while !*open {
                    open = cv.wait(open).unwrap_or_else(|e| e.into_inner());
                }
                drop(open);
                match heard {
                    rpc::Heard::Line(msg) => hear(&of, link, msg),
                    rpc::Heard::Closed(_) => stopped(&of, link),
                }
            })
        };
        h.stdin_fd = -1;
        h.stdout_fd = -1;
        let (client, mut waiters) = match restored {
            Ok(pair) => pair,
            Err(e) => {
                eprintln!("Couldn't take ACP adapter for {} over: {e}", h.account);
                unreattached.push((h.account, std::mem::take(&mut h.sessions), pre_snap.with_lifeline(lifeline)));
                continue;
            }
        };
        client.keep_lifeline(lifeline);
        let session_keys: Vec<&str> = h.sessions.iter().map(|s| s.key.as_str()).collect();
        super::steer::migrate_handed_caps(&mut h.caps, h.packages.as_deref(), h.who.as_ref().map(|(harness, _)| *harness), &session_keys);
        let ag = Arc::new(Agent { account: h.account.clone(), who: h.who, packages: h.packages, told: h.told, client, caps: Mutex::new(h.caps), leases: std::sync::atomic::AtomicUsize::new(0) });
        let mut to_resume = Vec::new();
        let mut to_flush = Vec::new();
        let mut to_sync_turn = Vec::new();
        let mut to_pause_turn = Vec::new();
        let mut to_flush_pause = Vec::new();
        let mut to_note_queue = Vec::new();
        let mut to_note_queue_and_mark = Vec::new();
        {
            let mut st = state();
            st.agents.insert(h.account.clone(), ag.clone());
            for s in h.sessions {
                let mut handed_queue = if !s.queued_items.is_empty() { s.queued_items } else { s.queue };
                let priority_next = queue::split_priority_next(s.priority_next, &s.priority_next_ids, &mut handed_queue);
                queue::normalize(&mut handed_queue);
                if s.running {
                    let waiting = !s.permissions.is_empty();
                    let suppressed = waiting || s.cancelled;
                    if let Some((req_id, rx)) = s.prompt_id.and_then(|id| waiters.remove(&id).map(|rx| (id, rx))) {
                        let turn = resumed_turns.remove(&req_id).unwrap_or_else(|| if s.cancelled { Claim::already_cancelled() } else { Claim::already_sent() });
                        let mut live_returned = s.returned;
                        let (handoff, steer_recovery) = match s.steer_recovery {
                            Some(snap) => {
                                if !snap.deferred_returned.is_empty() {
                                    live_returned.retain(|m| !snap.deferred_returned.iter().any(|d| d.id == m.id));
                                }
                                let guard = recovery_guards
                                    .remove(&req_id)
                                    .unwrap_or_else(|| super::steer::RollbackGuard::new(&ag.account, &s.key, snap.queued.as_ref().map(|(m, _, _)| m.id.clone()), Some(turn.clone()), 0));
                                let (hnd, rec) = super::steer::SteerHandoff::from_handed(&s.key, &turn, snap, ag.clone(), req_id, guard);
                                (Some(hnd), Some((turn.clone(), rec)))
                            }
                            None => (None, None),
                        };
                        let persist_queue = s.queue_dirty || !handed_queue.is_empty() || !priority_next.is_empty() || !live_returned.is_empty() || s.starting_prompt.is_some() || steer_recovery.is_some();
                        let mut hosted = Hosted {
                            account: h.account.clone(),
                            id: s.id,
                            cwd: s.cwd,
                            loaded: s.loaded, held: s.held, close_after_turn: s.close_after_turn, accept_all: s.accept_all,
                            running: true, autonomous_busy: s.autonomous_busy, background_waiting: s.background_waiting, autonomous_at: s.autonomous_at,
                            phase: super::Phase::PromptTurn,
                            turn: Some(turn.clone()),
                            prompt_id: Some(req_id),
                            steer_recovery,
                            since: s.since,
                            note_seq: s.note_seq.max(s.since),
                            permission_owners: s.permissions.iter().map(|p| (p.asked_at, (!s.out_of_turn_permissions.contains(&p.asked_at)).then(|| turn.clone()))).collect(),
                            permissions: s.permissions,
                            queue: handed_queue,
                            priority_next,
                            starting_prompt: s.starting_prompt.map(|msg| queue::StartingPrompt::new(msg, Some(turn.clone()))),
                            returned: live_returned,
                            pending_model: super::options::OrderedSwitch::from_wire(s.pending_model, s.pending_switch_order.0),
                            pending_effort: super::options::OrderedSwitch::from_wire(s.pending_effort, s.pending_switch_order.1),
                            after_prompt_switch: s.after_prompt_switch,
                            turn_switch_err: s.turn_switch_err,
                            replaying: false,
                            text: s.text,
                            tool: s.tool,
                            error: s.error,
                            options: s.options,
                            no_model: s.no_model,
                            remembered: s.remembered,
                            #[cfg(test)]
                            remembered_file: s.remembered_file,
                            cut_off: None,
                            not_cut_off: s.not_cut_off,
                            ..Default::default()
                        };
                        hosted.sync_prompt_blocked(); super::options::reconcile_after_prompt_switch(&mut hosted);
                        st.sessions.insert(s.key.clone(), hosted);
                        if let Some(mark) = s.pending_turn_mark.filter(|_| !suppressed && s.remembered) {
                            to_note_queue_and_mark.push((s.key.clone(), mark));
                        } else if persist_queue {
                            to_note_queue.push(s.key.clone());
                        }
                        if suppressed {
                            to_sync_turn.push((s.key.clone(), s.since));
                        }
                        to_resume.push((s.key, turn, req_id, rx, s.since, handoff));
                    } else {
                        let now = crate::util::now_ms();
                        let pause_at = s.not_cut_off.map_or(now, |w| w.max(now));
                        let cancel_id = if s.cancelled { s.note_seq.max(s.since) } else { s.since };
                        let mut all_queued = Vec::with_capacity(handed_queue.len() + priority_next.len() + usize::from(s.starting_prompt.is_some()));
                        if let Some(starting) = s.starting_prompt {
                            all_queued.push(starting);
                        }
                        all_queued.extend(priority_next);
                        all_queued.extend(handed_queue);
                        let mut base_returned = s.returned;
                        if let Some(rec) = &s.steer_recovery {
                            super::steer::merge_snapshot_returned(rec, &mut base_returned);
                        }
                        let (queue, returned) = if suppressed {
                            unread::return_from_key(&s.key, &mut base_returned, all_queued, Ended::handed_over(s.cancelled));
                            (Vec::new(), base_returned)
                        } else {
                            (all_queued, base_returned)
                        };
                        if suppressed {
                            if s.remembered {
                                to_flush_pause.push((s.key.clone(), cancel_id, pause_at));
                            } else {
                                to_pause_turn.push((s.key.clone(), cancel_id, pause_at));
                            }
                        } else if s.queue_dirty || !queue.is_empty() || !returned.is_empty() {
                            to_note_queue.push(s.key.clone());
                        }
                        st.sessions.insert(
                            s.key,
                            Hosted {
                                account: h.account.clone(),
                                id: s.id,
                                cwd: s.cwd,
                                loaded: s.loaded, held: s.held, close_after_turn: false, accept_all: s.accept_all,
                                running: false, autonomous_busy: s.autonomous_busy, background_waiting: s.background_waiting, autonomous_at: s.autonomous_at,
                                turn: None,
                                prompt_id: None,
                                since: s.since,
                                note_seq: s.note_seq.max(s.since).max(if suppressed { cancel_id } else { 0 }),
                                permissions: Vec::new(),
                                queue,
                                returned,
                                pending_model: None,
                                pending_effort: None,
                                replaying: false,
                                text: String::new(),
                                tool: None,
                                error: s.error,
                                options: s.options,
                                no_model: s.no_model,
                                remembered: s.remembered,
                                #[cfg(test)]
                                remembered_file: s.remembered_file,
                                cut_off: (!suppressed).then_some(s.since),
                                not_cut_off: suppressed.then_some(pause_at),
                                unflushed_pause: (suppressed && s.remembered).then_some((cancel_id, pause_at)),
                                ..Default::default()
                            },
                        );
                    }
                } else {
                    let persist_queue = s.queue_dirty || !priority_next.is_empty() || !handed_queue.is_empty() || !s.returned.is_empty();
                    let pause = s.unflushed_pause;
                    let remembered = s.remembered;
                    let key = s.key.clone();
                    let mut hosted = Hosted {
                        account: h.account.clone(),
                        id: s.id,
                        cwd: s.cwd,
                        loaded: s.loaded, held: s.held, close_after_turn: s.close_after_turn, accept_all: s.accept_all,
                        running: false,
                        autonomous_busy: s.autonomous_busy,
                        background_waiting: s.background_waiting,
                        autonomous_at: s.autonomous_at,
                        turn: None,
                        prompt_id: None,
                        since: s.since,
                        note_seq: s.note_seq.max(s.since).max(pause.map_or(0, |(id, _)| id)),
                        permission_owners: s.permissions.iter().map(|p| (p.asked_at, None)).collect(),
                        permissions: s.permissions,
                        queue: handed_queue,
                        priority_next,
                        returned: s.returned,
                        pending_model: super::options::OrderedSwitch::from_wire(s.pending_model, s.pending_switch_order.0),
                        pending_effort: super::options::OrderedSwitch::from_wire(s.pending_effort, s.pending_switch_order.1),
                        after_prompt_switch: if pause.is_some() { None } else { s.after_prompt_switch },
                        dispatch_idle: false,
                        replaying: false,
                        text: s.text,
                        tool: s.tool,
                        error: s.error,
                        options: s.options,
                        no_model: s.no_model,
                        remembered,
                        #[cfg(test)]
                        remembered_file: s.remembered_file,
                        cut_off: if pause.is_some() { None } else { s.cut_off },
                        not_cut_off: s.not_cut_off.or_else(|| pause.map(|(_, at)| at)),
                        unflushed_pause: pause,
                        ..Default::default()
                    };
                    hosted.sync_prompt_blocked(); super::options::reconcile_after_prompt_switch(&mut hosted);
                    let has_queued = has_idle_work(&hosted);
                    let has_flushable = hosted.pending_model.is_some()
                        || hosted.pending_effort.is_some()
                        || (!hosted.autonomous_busy && hosted.permissions.is_empty() && has_queued);
                    let close_ready = hosted.close_after_turn && super::release::deferred_close_ready(&hosted, 0);
                    hosted.dispatch_idle = has_queued && pause.is_none() && s.cut_off.is_none();
                    st.sessions.insert(s.key, hosted);
                    if let Some((cancel_id, at)) = pause {
                        if remembered {
                            to_flush_pause.push((key.clone(), cancel_id, at));
                        }
                    } else if let Some(mark) = s.pending_turn_mark {
                        if remembered {
                            to_note_queue_and_mark.push((key.clone(), mark));
                        } else if persist_queue {
                            to_note_queue.push(key.clone());
                        }
                    } else if persist_queue {
                        to_note_queue.push(key.clone());
                    }
                    if has_flushable && pause.is_none() && s.cut_off.is_none() {
                        to_flush.push(key);
                    } else {
                        deferred_closes.extend(close_ready.then_some(key));
                    }
                }
            }
        }
        // Release the reader callback gate now that `ag` and all sessions are in `state()`.
        {
            let (lock, cv) = &*ready;
            *lock.lock().unwrap_or_else(|e| e.into_inner()) = true;
            cv.notify_all();
        }
        // Reconcile still-running sessions against live state under `TURN_SYNC` so an immediate
        // `$/cancel_request` -> `on_withdrawn` on `from_handed`'s reader isn't clobbered.
        for (key, began) in to_sync_turn {
            sync_turn(&key, began);
        }
        for (key, began, at) in to_pause_turn {
            note_turn(&key, began, TurnMark::Paused(at));
        }
        if !to_flush_pause.is_empty() {
            let sync = super::remember::lock_turn_sync();
            for (key, cancel_id, at) in to_flush_pause {
                if super::remember::try_note_queue_and_turn_locked(&sync, &key, Some((cancel_id, TurnMark::Paused(at)))).is_ok() {
                    super::set(&key, |h| {
                        if h.unflushed_pause == Some((cancel_id, at)) {
                            h.unflushed_pause = None;
                        }
                    });
                }
            }
        }
        if !to_note_queue_and_mark.is_empty() {
            let sync = super::remember::lock_turn_sync();
            for (key, mark) in to_note_queue_and_mark {
                let _ = super::remember::try_note_queue_and_turn_locked(&sync, &key, Some(mark));
            }
        }
        for key in to_note_queue {
            note_queue(&key);
        }
        for (key, turn, req_id, rx, began, handoff) in to_resume {
            deferred_resumes.push((ag.clone(), key, turn, req_id, rx, began, handoff));
        }
        for key in to_flush {
            deferred_flushes.push((ag.clone(), key));
        }
        taken += 1;
    }
    restored_unreused |= finish_retiring_and_unreattached(retiring, unreattached, retire_grace, notify_ready);
    for (ag, key, turn, req_id, rx, began, handoff) in deferred_resumes {
        resume_turn(ag, key, turn, req_id, rx, began, handoff);
    }
    flush_deferred_after_takeover(deferred_flushes, deferred_closes, notify_override);
    if taken > 0 || restored_unreused {
        notify(Change::Board);
    }
    taken
}

fn flush_deferred_after_takeover(deferred_flushes: Vec<(Arc<Agent>, String)>, deferred_closes: Vec<String>, notify_override: Option<bool>) {
    for (ag, key) in deferred_flushes {
        let acct = ag.account.clone();
        drop(ag);
        if !recovered::dispatch_idle_session(&key, notify_override, None) {
            super::retire_if_stale(&acct);
        }
    }
    for key in deferred_closes {
        recovered::schedule_idle_recheck(key);
    }
}

/// Polls all retiring stale idle adapters concurrently against one shared `retire_grace` deadline
/// while nonblockingly draining their stdout pipes, then terminates any survivors and unreattached
/// adapters together against one shared 2s deadline (recording `Pending`/`Unverifiable` per-tree
/// obligations in `procs::CleanupTracker`) before restoring each adapter's own unreused sessions
/// with its own `CleanupOutcome` (preserving idle work on `Verified`/`Pending` while gating
/// dispatch on `procs::is_cleanup_blocked`).
fn finish_retiring_and_unreattached(
    mut retiring: Vec<RetiringAdapter>,
    mut unreattached: Vec<(String, Vec<HandedSession>, crate::procs::ChildTree)>,
    retire_grace: Duration,
    notify_ready: bool,
) -> bool {
    let mut completed: Vec<(String, Vec<HandedSession>, crate::procs::CleanupOutcome)> = Vec::new();
    if !retiring.is_empty() {
        let deadline = Instant::now() + retire_grace;
        loop {
            let mut i = 0;
            while i < retiring.len() {
                if let Some(stdout) = retiring[i].stdout.as_mut() {
                    if !crate::procs::drain_nonblocking(stdout) {
                        retiring[i].stdout = None;
                    }
                }
                if let Some(outcome) = retiring[i].snap.poll_graceful() {
                    let item = retiring.swap_remove(i);
                    drop(item.stdout);
                    completed.push((item.account, item.sessions, outcome));
                } else {
                    i += 1;
                }
            }
            if retiring.is_empty() || Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        for item in retiring {
            drop(item.stdout);
            unreattached.push((item.account, item.sessions, item.snap));
        }
    }
    if !unreattached.is_empty() {
        let mut meta = Vec::with_capacity(unreattached.len());
        let mut snaps = Vec::with_capacity(unreattached.len());
        for (account, sessions, snap) in unreattached {
            meta.push((account, sessions));
            snaps.push(snap);
        }
        let outcomes = crate::procs::ChildTree::terminate_all_within(snaps, Duration::from_secs(2));
        for ((account, sessions), outcome) in meta.into_iter().zip(outcomes) {
            completed.push((account, sessions, outcome));
        }
    }
    let mut restored_unreused = false;
    for (account, sessions, outcome) in completed {
        restored_unreused |= restore_unreused_sessions_with(&account, sessions, outcome, notify_ready);
    }
    restored_unreused
}

#[cfg(test)]
mod tests {
    use super::super::client_capabilities;
    use super::*;
    use serde_json::json;
    use std::process::Command;

    fn fake_adapter(account: &str, script: &str) -> Arc<Agent> {
        let cmd = super::super::tests::stand_in_sh(script);
        let log = std::fs::OpenOptions::new().write(true).open("/dev/null").unwrap();
        let ag = super::super::connect(account, cmd, log).unwrap();
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        state().agents.insert(account.to_string(), ag.clone());
        ag
    }

    fn wait_until(timeout: Duration, cond: impl Fn() -> bool) -> bool {
        let until = Instant::now() + timeout;
        while Instant::now() < until {
            if cond() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        false
    }

    /// A handed-over session of the account in `dir`, with what waits for it.
    fn handed_session(dir: &std::path::Path, key: &str, running: bool, queue: Vec<HeldPrompt>) -> HandedSession {
        let id = key.rsplit(':').next().unwrap_or_default().to_string();
        HandedSession {
            key: key.into(),
            id,
            cwd: "/w".into(),
            loaded: true,
            held: true,
            running,
            autonomous_busy: false,
            background_waiting: false,
            autonomous_at: 0,
            prompt_id: running.then_some(1),
            since: 1000,
            note_seq: 1000,
            permissions: Vec::new(),
            queued_items: queue.clone(),
            queue,
            priority_next: Vec::new(),
            priority_next_ids: Vec::new(),
            starting_prompt: None,
            returned: Vec::new(),
            pending_model: None,
            pending_effort: None,
            pending_switch_order: (0, 0),
            text: String::new(),
            tool: None,
            error: None,
            options: Value::Null,
            no_model: None,
            remembered: true,
            remembered_file: Some(dir.join("hosted.json")),
            cut_off: None,
            not_cut_off: None,
            cancelled: false,
            steer_recovery: None,
            unflushed_pause: None,
            queue_dirty: false,
            pending_turn_mark: None,
            dispatch_idle: false,
            turn_switch_err: None,
            after_prompt_switch: None,
            out_of_turn_permissions: Vec::new(),
            close_after_turn: false,
            accept_all: false,
        }
    }

    #[test]
    fn a_hand_over_whose_turn_doesnt_go_on_tells_the_agents_whose_messages_it_drops() {
        use queue::unread::{dropped_for, from_agent};
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let dir = crate::store::test_dir("unread-handover");
        let agent = |from: &str| queue::make_as(from_agent(from, "Approve the northwind plan?"), Some(queue::QueueAuthor::Agent));
        let yours = queue::make_as("Check the tests.".into(), Some(queue::QueueAuthor::User));
        let acct = "test-unread-handover";
        // A turn stopped just before the relaunch, whose adapter the new build couldn't take.
        let stopped = format!("antigravity:{acct}:s-stopped");
        let mut s = handed_session(&dir, &stopped, true, vec![agent("claude:work:helper"), yours.clone()]);
        s.cancelled = true;
        // One running that the new build couldn't stop to recover: what it had to start is
        // dropped as the restart's, and what waited as its failing's.
        let running = format!("antigravity:{acct}:s-running");
        let mut r = handed_session(&dir, &running, true, vec![agent("codex:work:docs")]);
        r.starting_prompt = Some(agent("claude:work:helper"));
        // An idle one whose queue the new build couldn't keep.
        let idle = format!("antigravity:{acct}:s-idle");
        let i = handed_session(&dir, &idle, false, vec![agent("claude:work:helper")]);
        // A Stop the old build hadn't written down yet, and one written down after the turn began.
        let paused = format!("antigravity:{acct}:s-paused");
        let mut p = handed_session(&dir, &paused, true, vec![agent("claude:work:helper")]);
        p.unflushed_pause = Some((1500, 1500));
        let written = format!("antigravity:{acct}:s-written");
        let w = handed_session(&dir, &written, true, vec![agent("claude:work:helper")]);
        state().sessions.insert(written.clone(), Hosted { account: acct.into(), id: "s-written".into(), not_cut_off: Some(5000), note_seq: 5000, ..Hosted::default() });
        restore_unreused_sessions(acct, vec![s, r, i, p, w], false);
        assert_eq!(state().sessions[&stopped].returned.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![yours.id.as_str()]);
        assert_eq!(dropped_for(&stopped), vec![("claude:work:helper".to_string(), Ended::Stopped)]);
        assert_eq!(dropped_for(&running), vec![("claude:work:helper".to_string(), Ended::Restarted), ("codex:work:docs".to_string(), Ended::Failed)]);
        assert_eq!(dropped_for(&idle), vec![("claude:work:helper".to_string(), Ended::Restarted)]);
        assert_eq!(dropped_for(&paused), vec![("claude:work:helper".to_string(), Ended::Stopped)]);
        assert_eq!(dropped_for(&written), vec![("claude:work:helper".to_string(), Ended::Stopped)]);
        for key in [&stopped, &running, &idle, &paused, &written] {
            state().sessions.remove(key);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Handing over an ACP adapter with an active turn, a pending permission request, and a queued
    /// follow-up prompt keeps the adapter alive, answers the permission request on the resumed
    /// agent, finishes the active turn without marking `cut_off`, and runs the queued follow-up.
    #[cfg(unix)]
    #[test]
    fn handing_over_an_active_acp_turn_preserves_permissions_streaming_and_queue() {
        let account = "test-acp-handover";
        let key = format!("antigravity:{account}:s-handover");
        // Fake ACP adapter:
        // 1. Reads first `session/prompt`, asks a permission request (`id: 99`).
        // 2. Waits for the permission response (which arrives AFTER hand-over!), then streams a
        //    chunk and finishes prompt 1.
        // 3. Reads the queued second `session/prompt`, streams "queued ok", and answers it.
        let script = r#"
read p1
id1=${p1#*\"id\":}; id1=${id1%%,*}
printf '{"jsonrpc":"2.0","id":99,"method":"session/request_permission","params":{"sessionId":"s-handover","toolCall":{"toolCallId":"call-1","title":"Run test"},"options":[{"optionId":"allow","kind":"allow_once","name":"Allow"}]}}\n'
read perm
printf '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s-handover","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"after handover"}}}}\n'
printf '{"jsonrpc":"2.0","id":%s,"result":{"stopReason":"end_turn"}}\n' "$id1"
read p2
id2=${p2#*\"id\":}; id2=${id2%%,*}
printf '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s-handover","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"queued ok"}}}}\n'
printf '{"jsonrpc":"2.0","id":%s,"result":{"stopReason":"end_turn"}}\n' "$id2"
cat >/dev/null
"#;
        let ag = fake_adapter(account, script);
        let pid = ag.client.pid();
        let turn = {
            let mut st = state();
            let mut h = Hosted { account: account.into(), id: "s-handover".into(), cwd: "/w".into(), loaded: true, held: true, ..Default::default() };
            let turn = super::super::begin(&mut h);
            queue::enqueue(&mut h, "follow up".into(), None);
            st.sessions.insert(key.clone(), h);
            turn
        };
        super::super::run_turn(ag.clone(), key.clone(), "first prompt".into(), turn);

        // Wait until the prompt id is recorded and the permission request has arrived.
        assert!(
            wait_until(Duration::from_secs(5), || {
                let st = state();
                st.sessions.get(&key).is_some_and(|h| h.prompt_id.is_some() && !h.permissions.is_empty())
            }),
            "prompt and permission request did not arrive"
        );

        // Hand over this test account and round-trip its JSON manifest as `serve.rs` does.
        let handed = hand_over_matching(|a| a == account);
        assert_eq!(handed.len(), 1);
        let (stdin_fd, stdout_fd, lifeline_fd) = (handed[0].stdin_fd, handed[0].stdout_fd, handed[0].lifeline_fd);
        let json = serde_json::to_vec(&handed).unwrap();
        let mut restored: Vec<Handed> = serde_json::from_slice(&json).unwrap();
        restored[0].stdin_fd = stdin_fd;
        restored[0].stdout_fd = stdout_fd;
        restored[0].lifeline_fd = lifeline_fd;
        // Clear in-memory session to simulate a fresh server process (with a stale `cut_off` from
        // hosted.json that `take_over` must clear).
        state().sessions.insert(key.clone(), Hosted { account: account.into(), id: "s-handover".into(), cwd: "/w".into(), remembered: true, cut_off: Some(1234), ..Default::default() });
        drop(ag);
        assert!(crate::procs::pid_alive(pid), "adapter must stay alive after hand_over");

        assert_eq!(take_over(restored), 1);
        {
            let st = state();
            let h = &st.sessions[&key];
            assert!(h.running, "turn must still be running after take_over");
            assert_eq!(h.cut_off, None, "take_over must clear hosted.json cut_off");
            assert_eq!(h.permissions.len(), 1, "pending permission must survive take_over");
            assert_eq!(h.queue.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["follow up"]);
        }

        // Answer the permission request on the resumed server; both turns should complete cleanly.
        super::super::answer(&key, "call-1", crate::harness::Answer::Allow).unwrap();
        assert!(
            wait_until(Duration::from_secs(5), || {
                let st = state();
                st.sessions.get(&key).is_some_and(|h| !h.running && h.queue.is_empty())
            }),
            "resumed turn and queued follow-up did not finish"
        );
        {
            let st = state();
            let h = &st.sessions[&key];
            assert_eq!(h.cut_off, None);
            assert_eq!(h.error, None);
        }

        // Clean up the test adapter and session.
        state().sessions.remove(&key);
        let ag = state().agents.remove(account);
        drop(ag);
        assert!(wait_until(Duration::from_secs(5), || !crate::procs::pid_alive(pid)), "adapter should exit when dropped");
    }

    /// An adapter handed over with a stale npm package stamp and no active sessions (no sessions,
    /// or only idle sessions) is rejected on `take_over` so the new server restarts it at once.
    #[cfg(unix)]
    #[test]
    fn take_over_skips_adapter_when_package_stamp_changed() {
        let account = "test-acp-pkg-mismatch";
        let key = format!("claude:{account}:s-idle");
        let ag = fake_adapter(account, "cat >/dev/null");
        let pid = ag.client.pid();
        state().sessions.insert(
            key.clone(),
            Hosted { account: account.into(), id: "s-idle".into(), cwd: "/w".into(), loaded: true, held: true, running: false, ..Default::default() },
        );
        let mut handed = hand_over_matching(|a| a == account);
        assert_eq!(handed.len(), 1);
        assert_eq!(handed[0].sessions.len(), 1);
        handed[0].packages = Some("old-package@0.0.1".into());
        state().sessions.remove(&key);
        drop(ag);

        assert_eq!(take_over(handed), 0);
        assert!(!state().agents.contains_key(account));
        // Closing its stdin causes `cat` to exit and `take_over`'s reaper reaps it.
        assert!(wait_until(Duration::from_secs(5), || !crate::procs::pid_alive(pid)));
    }

    /// An adapter told in `initialize` what another build of Codealong takes, or handed over by a
    /// server from before that was written down, goes by that while it runs (claude-agent-acp
    /// leaves `AskUserQuestion` out for a client that takes no forms), so it's let go and restarts.
    #[cfg(unix)]
    #[test]
    fn take_over_skips_adapter_told_other_capabilities() {
        let account = "test-acp-told-mismatch";
        let ag = fake_adapter(account, "cat >/dev/null");
        let pid = ag.client.pid();
        let mut handed = hand_over_matching(|a| a == account);
        assert_eq!(handed.len(), 1);
        assert_eq!(handed[0].told, Some(client_capabilities()));
        handed[0].told = None;
        drop(ag);

        assert_eq!(take_over(handed), 0);
        assert!(!state().agents.contains_key(account));
        assert!(wait_until(Duration::from_secs(5), || !crate::procs::pid_alive(pid)));
    }

    /// An account with an in-flight non-prompt control RPC (such as `session/load` or
    /// `session/set_config_option`) is detected by `has_control_in_flight` and not handed over
    /// mid-handshake.
    #[cfg(unix)]
    #[test]
    fn control_rpc_in_flight_is_detected() {
        let account = "test-acp-control-inflight";
        let ag = fake_adapter(account, "cat >/dev/null");
        let pid = ag.client.pid();
        {
            let st = state();
            assert!(!has_control_in_flight(&st, account, &ag));
        }
        let (_id, _rx) = ag.client.start_request_if("session/set_config_option", json!({}), None, || true).unwrap().unwrap();
        {
            let st = state();
            assert!(has_control_in_flight(&st, account, &ag));
        }
        let removed = state().agents.remove(account);
        drop((ag, removed));
        assert!(wait_until(Duration::from_secs(5), || !crate::procs::pid_alive(pid)));
    }

    /// A sent turn that was intentionally cancelled before server handover keeps its cancelled
    /// state across `hand_over` -> `take_over`, so if the adapter then exits without returning a
    /// `session/prompt` result, the new server does not mark it `cut_off`.
    #[test]
    fn handing_over_a_cancelled_turn_preserves_cancellation_on_adapter_exit() {
        if crate::os::is_windows() {
            return;
        }
        let account = "test-acp-handover-cancel";
        let key = format!("claude:{account}:s-cancel");
        let ag = fake_adapter(account, "while IFS= read -r _; do :; done");
        let pid = ag.client.pid();
        let (req_id, _rx) = ag.client.start_request_if("session/prompt", json!({ "sessionId": "s-cancel", "prompt": [] }), None, || true).unwrap().unwrap();
        let claim = Claim::already_sent();
        claim.mark_cancelled();
        let began = 1_796_150_000_000_i64;
        state().sessions.insert(
            key.clone(),
            Hosted { account: account.into(), id: "s-cancel".into(), cwd: "/w".into(), loaded: true, held: true, running: true, turn: Some(claim), prompt_id: Some(req_id), since: began, remembered: false, ..Default::default() },
        );

        let handed = hand_over_matching(|a| a == account);
        assert_eq!(handed.len(), 1);
        assert!(handed[0].sessions[0].cancelled);
        state().sessions.remove(&key);
        drop(ag);

        assert_eq!(take_over(handed), 1);
        // Kill the adapter without returning a prompt result: must NOT mark `cut_off`.
        crate::os::procs::signal(pid, crate::os::procs::Signal::Kill).unwrap();
        assert!(wait_until(Duration::from_secs(5), || !state().sessions.get(&key).is_some_and(|h| h.running)));
        {
            let st = state();
            let h = st.sessions.get(&key).unwrap();
            assert_eq!(h.cut_off, None, "cancelled turn must not become cut_off after handover");
            assert!(h.not_cut_off.is_some());
        }
        state().sessions.remove(&key);
        state().agents.remove(account);
    }

    /// A `$/cancel_request` already buffered at takeover waits on the callback gate until
    /// `take_over` has installed the agent and sessions, so `on_withdrawn` removes the permission,
    /// responds to the adapter, and `hosted.json` converges to active instead of paused.
    #[test]
    fn take_over_handles_buffered_withdrawal_without_dropping_it() {
        if crate::os::is_windows() {
            return;
        }
        let dir = crate::store::test_dir("acp-handover-withdraw");
        let hosted_path = dir.join("hosted.json");
        let heard_path = dir.join("heard");
        let account = "test-acp-handover-withdraw";
        let key = format!("claude:{account}:s-withdraw");
        super::super::remember_in(&hosted_path, super::super::Remembered::new(Harness::Claude, account.into(), "s-withdraw".into(), "/w".into())).unwrap();
        let script = format!("while IFS= read -r line; do printf '%s\\n' \"$line\" >> '{}'; done", heard_path.display());
        let ag = fake_adapter(account, &script);
        let pid = ag.client.pid();
        let (req_id, _rx) = ag.client.start_request_if("session/prompt", json!({ "sessionId": "s-withdraw", "prompt": [] }), None, || true).unwrap().unwrap();
        let began = 1_796_150_000_000_i64;
        let perm = Permission { rpc: json!(77), tool_call: "call-77".into(), label: "Run".into(), input: None, options: Vec::new(), plan: false, answering: false, asked_at: began + 1, form: None, link: None };
        state().sessions.insert(
            key.clone(),
            Hosted { account: account.into(), id: "s-withdraw".into(), cwd: "/w".into(), loaded: true, held: true, running: true, turn: Some(Claim::already_sent()), prompt_id: Some(req_id), since: began, permissions: vec![perm], remembered: true, remembered_file: Some(hosted_path.clone()), ..Default::default() },
        );

        let mut handed = hand_over_matching(|a| a == account);
        assert_eq!(handed.len(), 1);
        // Simulate a `$/cancel_request` already sitting in the pipe at takeover.
        handed[0].unread = b"{\"jsonrpc\":\"2.0\",\"method\":\"$/cancel_request\",\"params\":{\"requestId\":77}}\n".to_vec();
        state().sessions.remove(&key);
        drop(ag);

        assert_eq!(take_over(handed), 1);
        assert!(wait_until(Duration::from_secs(5), || state().sessions.get(&key).is_some_and(|h| h.permissions.is_empty())));
        assert!(
            wait_until(Duration::from_secs(5), || std::fs::read_to_string(&heard_path).unwrap_or_default().contains(r#""id":77"#)),
            "withdrawn permission must receive its cancelled JSON-RPC response"
        );
        // `take_over` and `on_withdrawn` both synced against `hosted_path`; disk must converge to active.
        assert!(
            wait_until(Duration::from_secs(5), || {
                let disk: Vec<super::super::Remembered> = crate::store::read_or_default(&hosted_path);
                disk.iter().find(|r| r.account == account && r.id == "s-withdraw").is_some_and(|r| r.turn == Some(began) && r.paused_turn.is_none())
            }),
            "withdrawn permission must leave hosted.json active, not paused"
        );

        // End the fake adapter so `resume_turn` drops its `Arc<Agent>` and reaps the child.
        crate::os::procs::signal(pid, crate::os::procs::Signal::Kill).unwrap();
        assert!(wait_until(Duration::from_secs(5), || !state().sessions.get(&key).is_some_and(|h| h.running)));
        state().sessions.remove(&key);
        let ag = state().agents.remove(account);
        drop(ag);
        assert!(wait_until(Duration::from_secs(5), || !crate::procs::pid_alive(pid)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `hand_over` treats in-flight `cancel()` writes (`Hosted::cancelling > 0`) as a control
    /// operation so it waits rather than freezing stdin between draining `permissions` and writing
    /// the cancellation replies / `session/cancel`.
    #[test]
    fn hand_over_waits_for_in_flight_cancel_writes() {
        if crate::os::is_windows() {
            return;
        }
        let account = "test-acp-handover-cancelling";
        let key = format!("claude:{account}:s-cancelling");
        let ag = fake_adapter(account, "cat >/dev/null");
        let pid = ag.client.pid();
        let (req_id, _rx) = ag.client.start_request_if("session/prompt", json!({ "sessionId": "s-cancelling", "prompt": [] }), None, || true).unwrap().unwrap();
        let claim = Claim::already_sent();
        claim.mark_cancelled();
        state().sessions.insert(
            key.clone(),
            Hosted { account: account.into(), id: "s-cancelling".into(), cwd: "/w".into(), loaded: true, held: true, running: true, cancelling: 1, turn: Some(claim), prompt_id: Some(req_id), since: 1_000, ..Default::default() },
        );
        assert!(has_control_in_flight(&state(), account, &ag));

        let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let done_bg = done.clone();
        let bg = std::thread::spawn(move || {
            let handed = hand_over_matching(|a| a == account);
            done_bg.store(true, Ordering::SeqCst);
            handed
        });
        std::thread::sleep(Duration::from_millis(120));
        assert!(!done.load(Ordering::SeqCst), "hand_over must wait while cancel writes are in flight");
        // Finish the cancel writes -> hand_over can now freeze and succeed.
        state().sessions.get_mut(&key).unwrap().cancelling = 0;
        let mut handed = bg.join().unwrap();
        assert_eq!(handed.len(), 1);
        for h in &mut handed {
            h.close_fds();
        }
        state().sessions.remove(&key);
        drop(ag);
        crate::os::procs::signal(pid, crate::os::procs::Signal::Kill).unwrap();
        crate::os::pty::reap(pid);
        assert!(wait_until(Duration::from_secs(5), || !crate::procs::pid_alive(pid)));
    }

    /// A stale package stamp with an open turn keeps using the old adapter (sending prompts on
    /// that account to it meanwhile), preserves staleness across another server hand-over, and
    /// retires the old adapter cleanly without cutting any turn as soon as every session is idle.
    #[test]
    fn stale_package_stamp_defers_restart_until_account_is_idle() {
        if crate::os::is_windows() {
            return;
        }
        super::super::init(|_| {});
        let dir = crate::store::test_dir("acp-stale-deferred");
        let gate1 = dir.join("finish-s1");
        let gate2 = dir.join("finish-s2");
        let heard_path = dir.join("heard");
        let disposed_path = dir.join("disposed");
        struct TouchOnDrop(PathBuf);
        impl Drop for TouchOnDrop { fn drop(&mut self) { let _ = std::fs::write(&self.0, b"unwind"); } }
        let _gates = (TouchOnDrop(gate1.clone()), TouchOnDrop(gate2.clone()));
        let account = "test-acp-stale-deferred";
        let key1 = format!("claude:{account}:s1");
        let key2 = format!("claude:{account}:s2");
        let script = format!(
            r#"
gate1="{gate1}"
gate2="{gate2}"
heard="{heard}"
disposed="{disposed}"
while IFS= read -r line; do
  printf '%s\n' "$line" >> "$heard"
  id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
  case "$line" in
    *'"method":"session/prompt"'*'"s1"'*)
      p1="$id"
      (
        while [ ! -f "$gate1" ]; do sleep 0.02; done
        printf '{{"jsonrpc":"2.0","id":%s,"result":{{"stopReason":"end_turn"}}}}\n' "$p1"
      ) &
      ;;
    *'"method":"session/prompt"'*'"s2"'*)
      p2="$id"
      (
        while [ ! -f "$gate2" ]; do sleep 0.02; done
        printf '{{"jsonrpc":"2.0","id":%s,"result":{{"stopReason":"end_turn"}}}}\n' "$p2"
      ) &
      ;;
  esac
done
printf 'disposed\n' > "$disposed"
"#,
            gate1 = gate1.display(),
            gate2 = gate2.display(),
            heard = heard_path.display(),
            disposed = disposed_path.display()
        );
        let ag = fake_adapter(account, &script);
        let pid = ag.client.pid();
        let turn1 = {
            let mut st = state();
            let mut h1 = Hosted { account: account.into(), id: "s1".into(), cwd: "/w".into(), loaded: true, held: true, ..Default::default() };
            let t = super::super::begin(&mut h1);
            st.sessions.insert(key1.clone(), h1);
            st.sessions.insert(key2.clone(), Hosted { account: account.into(), id: "s2".into(), cwd: "/w".into(), loaded: true, held: true, ..Default::default() });
            t
        };
        super::super::run_turn(ag.clone(), key1.clone(), "turn on s1".into(), turn1);
        assert!(wait_until(Duration::from_secs(5), || state().sessions.get(&key1).is_some_and(|h| h.running && h.prompt_id.is_some())));

        // Handover #1 with a stale package stamp while s1 is mid-turn: must be taken over, not cut.
        let mut handed1 = hand_over_matching(|a| a == account);
        assert_eq!(handed1.len(), 1);
        handed1[0].packages = Some("old-package@0.81.2".into());
        state().sessions.remove(&key1);
        state().sessions.remove(&key2);
        drop(ag);

        assert_eq!(take_over(handed1), 1);
        assert!(crate::procs::pid_alive(pid), "stale adapter with active turn must stay alive");
        assert_eq!(state().agents[account].packages.as_deref(), Some("old-package@0.81.2"));
        assert!(state().sessions[&key1].running && state().sessions[&key1].cut_off.is_none());

        // A second handover while still waiting preserves the stale stamp too.
        let handed2 = hand_over_matching(|a| a == account);
        assert_eq!(handed2.len(), 1);
        assert_eq!(handed2[0].packages.as_deref(), Some("old-package@0.81.2"));
        state().sessions.remove(&key1);
        state().sessions.remove(&key2);
        assert_eq!(take_over(handed2), 1);
        assert_eq!(state().agents[account].packages.as_deref(), Some("old-package@0.81.2"));

        // A prompt sent to s2 meanwhile goes to the old adapter without cutting s1.
        let a: crate::config::AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "claude", "home": "/h" })).unwrap();
        assert_eq!(super::super::send(&a, &key2, "turn on s2", None).unwrap().message, "Sent.");
        assert!(wait_until(Duration::from_secs(5), || state().sessions.get(&key2).is_some_and(|h| h.running && h.prompt_id.is_some())));

        // Finish s1: s2 is still mid-turn, so the old adapter must stay alive.
        std::fs::write(&gate1, b"go").unwrap();
        assert!(wait_until(Duration::from_secs(5), || state().sessions.get(&key1).is_some_and(|h| !h.running)));
        assert!(state().agents.contains_key(account), "old adapter must stay while s2 is mid-turn");
        assert!(crate::procs::pid_alive(pid));

        // Finish s2: every session on the account is now idle -> stale adapter is retired gently
        // via stdin EOF (so its EOF cleanup runs before exit), sessions are marked unloaded so the
        // next prompt picks them up in the new package, and nothing is cut.
        std::fs::write(&gate2, b"go").unwrap();
        assert!(wait_until(Duration::from_secs(5), || !state().agents.contains_key(account)), "stale adapter must retire once all sessions are idle");
        assert!(wait_until(Duration::from_secs(5), || !crate::procs::pid_alive(pid)), "retired stale adapter must exit");
        assert!(disposed_path.exists(), "retired stale adapter must receive stdin EOF and run its cleanup before exit");
        {
            let st = state();
            for k in [&key1, &key2] {
                let h = &st.sessions[k];
                assert!(!h.running && !h.loaded && !h.held);
                assert_eq!((h.cut_off, h.error.as_deref()), (None, None));
            }
        }
        let sent = std::fs::read_to_string(&heard_path).unwrap_or_default();
        assert_eq!(sent.lines().filter(|l| l.contains(r#""method":"session/prompt""#)).count(), 2, "{sent}");

        state().sessions.remove(&key1);
        state().sessions.remove(&key2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A stale adapter with an out-of-turn pending permission request stays alive across Allow
    /// while the approved autonomous turn runs (including across another handover), and retires
    /// cleanly once the harness reports the turn has ended.
    #[test]
    fn stale_package_stamp_waits_for_pending_permission_before_retiring() {
        if crate::os::is_windows() {
            return;
        }
        super::super::init(|_| {});
        let dir = crate::store::test_dir("acp-stale-perm");
        let tool_ran = dir.join("tool-ran");
        let account = "test-acp-stale-perm";
        let key = format!("claude:{account}:s-perm");
        let script = format!(
            r#"
tool_ran="{tool_ran}"
while IFS= read -r line; do
  case "$line" in
    *'"optionId":"allow"'*)
      printf 'ran\n' > "$tool_ran"
      sleep 0.04
      printf '{{"jsonrpc":"2.0","method":"session/update","params":{{"sessionId":"s-perm","update":{{"sessionUpdate":"tool_call_update","title":"ls","status":"in_progress"}}}}}}\n'
      ;;
  esac
done
"#,
            tool_ran = tool_ran.display()
        );
        let ag = fake_adapter(account, &script);
        let pid = ag.client.pid();
        let perm = Permission {
            rpc: json!(55),
            tool_call: "call-55".into(),
            label: "Run ls".into(),
            input: None,
            options: vec![super::super::Offered { id: "allow".into(), kind: "allow_once".into(), name: "Allow".into() }],
            plan: false,
            answering: false,
            asked_at: 1_000,
            form: None,
            link: None,
        };
        state().sessions.insert(
            key.clone(),
            Hosted { account: account.into(), id: "s-perm".into(), cwd: "/w".into(), loaded: true, held: true, running: false, permissions: vec![perm], ..Default::default() },
        );

        let mut handed = hand_over_matching(|a| a == account);
        assert_eq!(handed.len(), 1);
        handed[0].packages = Some("old-package@0.81.2".into());
        state().sessions.remove(&key);
        drop(ag);

        assert_eq!(take_over(handed), 1);
        assert!(state().agents.contains_key(account), "stale adapter must wait for pending permission");
        assert!(crate::procs::pid_alive(pid));

        // Answer Allow on the out-of-turn permission: the approved tool starts running, so the
        // stale adapter must stay alive rather than cutting off the work the user just approved.
        super::super::answer(&key, "call-55", crate::harness::Answer::Allow).unwrap();
        assert!(wait_until(Duration::from_secs(5), || tool_ran.exists()), "approved tool must run");
        // What the adapter says of the tool moves `autonomous_at` on, so `activity_at` below is read
        // once it's been taken in. Taken in after that, it made the last look at the harness an
        // older one than the activity, which retires nothing. The adapter says it 40 ms after the
        // tool ran, which fails about half the runs without this wait.
        assert!(wait_until(Duration::from_secs(5), || state().sessions[&key].tool.as_deref() == Some("ls")), "what the tool's run says must be taken in");
        assert!(state().agents.contains_key(account), "stale adapter must stay alive while approved autonomous turn runs");
        assert!(crate::procs::pid_alive(pid));

        // An older board snapshot scanned BEFORE the permission answer must NOT clear
        // `autonomous_busy` or retire the adapter even if that earlier snapshot saw Idle.
        let activity_at = state().sessions[&key].autonomous_at;
        let mut stale_idle = crate::fixtures::session(&key);
        stale_idle.status = crate::model::Status::Idle;
        super::super::overlay_at(&mut stale_idle, 0, activity_at - 1);
        assert!(state().agents.contains_key(account), "older Idle snapshot must not clear newer ACP activity");
        assert!(state().sessions[&key].autonomous_busy);

        // While the harness still reports the autonomous turn Working, overlay and another
        // handover must both keep the stale adapter alive.
        let mut s_working = crate::fixtures::session(&key);
        s_working.status = crate::model::Status::Working;
        super::super::overlay_at(&mut s_working, 0, activity_at + 10);
        assert!(state().agents.contains_key(account));

        let handed2 = hand_over_matching(|a| a == account);
        assert_eq!(handed2.len(), 1);
        assert!(has_active_work(&handed2[0]));
        state().sessions.remove(&key);
        assert_eq!(take_over(handed2), 1);
        assert!(state().agents.contains_key(account));

        // Once the harness reports the turn ended (even if Status::Needs lingers from an
        // unanswered aside while `turn_open == false`) at a scan >= activity_at, overlay retires.
        let mut s_done = crate::fixtures::session(&key);
        s_done.status = crate::model::Status::Needs;
        s_done.turn_open = false;
        super::super::overlay_at(&mut s_done, 0, activity_at + 20);
        assert!(wait_until(Duration::from_secs(5), || !state().agents.contains_key(account)));
        assert!(wait_until(Duration::from_secs(5), || !crate::procs::pid_alive(pid)));
        {
            let st = state();
            let h = &st.sessions[&key];
            assert!(!h.loaded && !h.held && !h.autonomous_busy && h.permissions.is_empty());
            assert_eq!((h.cut_off, h.error.as_deref()), (None, None));
        }

        state().sessions.remove(&key);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Declining an out-of-turn form also resumes the agent, so a stale adapter must stay alive
    /// until the harness reports the resumed autonomous turn has finished.
    #[test]
    fn declining_out_of_turn_form_keeps_stale_adapter_until_turn_ends() {
        if crate::os::is_windows() {
            return;
        }
        super::super::init(|_| {});
        let account = "test-acp-stale-form-decline";
        let key = format!("claude:{account}:s-form");
        let ag = fake_adapter(account, "cat >/dev/null");
        let pid = ag.client.pid();
        let form = super::super::forms::read(&json!({
            "mode": "form",
            "message": "Pick a color",
            "requestedSchema": {
                "type": "object",
                "properties": { "question_0": { "type": "string", "title": "Color", "enum": ["Red", "Blue"] } },
                "required": ["question_0"]
            }
        }))
        .unwrap();
        let perm = Permission {
            rpc: json!(77),
            tool_call: "form-77".into(),
            label: "Pick a color".into(),
            input: None,
            options: Vec::new(),
            plan: false,
            answering: false,
            asked_at: 1_000,
            form: Some(form),
            link: None,
        };
        state().sessions.insert(
            key.clone(),
            Hosted { account: account.into(), id: "s-form".into(), cwd: "/w".into(), loaded: true, held: true, running: false, permissions: vec![perm], ..Default::default() },
        );

        let mut handed = hand_over_matching(|a| a == account);
        handed[0].packages = Some("old-package@0.81.2".into());
        state().sessions.remove(&key);
        drop(ag);
        assert_eq!(take_over(handed), 1);

        // Decline the form (`Answer::Deny` -> `{"action":"decline"}`): agent resumes, so the stale
        // adapter must stay alive until a later harness snapshot reports it idle.
        super::super::answer(&key, "form-77", crate::harness::Answer::Deny).unwrap();
        assert!(state().agents.contains_key(account), "declining a form must not retire the stale adapter before the agent processes it");
        assert!(state().sessions[&key].autonomous_busy);
        assert!(crate::procs::pid_alive(pid));

        let activity_at = state().sessions[&key].autonomous_at;
        let mut s_idle = crate::fixtures::session(&key);
        s_idle.status = crate::model::Status::Idle;
        super::super::overlay_at(&mut s_idle, 0, activity_at + 10);
        assert!(wait_until(Duration::from_secs(5), || !state().agents.contains_key(account)));
        assert!(wait_until(Duration::from_secs(5), || !crate::procs::pid_alive(pid)));
        state().sessions.remove(&key);
    }

    /// `_session/steering` answering `startedNewTurn` while the prior prompt finishes marks the
    /// session `autonomous_busy` before dropping the lease so the stale adapter isn't retired
    /// before the new turn's first stream update arrives.
    #[test]
    fn steer_started_new_turn_keeps_stale_adapter_until_turn_ends() {
        if crate::os::is_windows() {
            return;
        }
        super::super::init(|_| {});
        let account = "test-acp-stale-steer";
        let key = format!("claude:{account}:s-steer");
        let script = r#"
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/^{"id":\([0-9]*\),.*/\1/p')
  case "$line" in
    *'"method":"_session/steering"'*)
      printf '{"jsonrpc":"2.0","id":%s,"result":{"outcome":"startedNewTurn"}}\n' "$id"
      ;;
  esac
done
"#;
        let ag = fake_adapter(account, script);
        let pid = ag.client.pid();
        *ag.caps.lock().unwrap() = json!({ super::super::STEERS: true });
        state().sessions.insert(
            key.clone(),
            Hosted { account: account.into(), id: "s-steer".into(), cwd: "/w".into(), loaded: true, held: true, running: true, turn: Some(Claim::already_sent()), ..Default::default() },
        );
        // Mark the adapter package-stale directly; simulate the prior prompt finishing right as
        // `_session/steering` answers `startedNewTurn` with no stream updates yet.
        let handed = hand_over_matching(|a| a == account);
        // `prompt_id` is None so force a stale adapter via `state()` instead.
        assert!(handed.is_empty());
        let _ = handed;
        let stale_ag = Arc::new(Agent {
            account: account.into(),
            who: None,
            packages: Some("old-package@0.81.2".into()),
            told: Some(client_capabilities()),
            client: {
                let mut cmd = std::process::Command::new(crate::procs::posix_tool("sh"));
                cmd.args(["-c", script]);
                let log = std::fs::File::create(crate::store::test_dir("acp-stale-steer-log").join("log")).unwrap();
                rpc::Client::spawn(cmd, rpc::Stderr::Log(log), rpc::Wire::JsonRpc2, |_, _| {}).unwrap()
            },
            caps: Mutex::new(json!({ super::super::STEERS: true })),
            leases: std::sync::atomic::AtomicUsize::new(0),
        });
        let stale_pid = stale_ag.client.pid();
        state().agents.insert(account.into(), stale_ag);
        drop(ag);
        assert!(wait_until(Duration::from_secs(5), || !crate::procs::pid_alive(pid)));

        // Prior turn finishes during steer: clear `running` in another thread isn't needed if we
        // test that `steer` sets `autonomous_busy` and keeps the adapter alive once `running` clears.
        let msg = super::super::steer(&key, "follow up").unwrap();
        assert!(msg.is_some());
        assert!(state().sessions[&key].autonomous_busy);
        state().sessions.get_mut(&key).unwrap().running = false;
        assert!(!retire_if_stale(account), "startedNewTurn must keep stale adapter alive until harness goes idle");
        assert!(state().agents.contains_key(account));
        assert!(crate::procs::pid_alive(stale_pid));

        let activity_at = state().sessions[&key].autonomous_at;
        let mut s_idle = crate::fixtures::session(&key);
        s_idle.status = crate::model::Status::Idle;
        super::super::overlay_at(&mut s_idle, 0, activity_at + 10);
        assert!(wait_until(Duration::from_secs(5), || !state().agents.contains_key(account)));
        assert!(wait_until(Duration::from_secs(5), || !crate::procs::pid_alive(stale_pid)));
        state().sessions.remove(&key);
    }

    /// An active `AgentLease` (e.g. session B between `session/new` answering and registering its
    /// session in `state()`) keeps a stale adapter attached while session A finishes its turn, so
    /// B's first turn runs and streams cleanly before the adapter retires.
    #[test]
    fn stale_adapter_lease_holds_across_start_while_other_session_finishes() {
        if crate::os::is_windows() {
            return;
        }
        super::super::init(|_| {});
        let dir = crate::store::test_dir("acp-stale-lease");
        let gate_a = dir.join("finish-a");
        let gate_b = dir.join("finish-b");
        struct TouchOnDrop(PathBuf);
        impl Drop for TouchOnDrop { fn drop(&mut self) { let _ = std::fs::write(&self.0, b"unwind"); } }
        let _gates = (TouchOnDrop(gate_a.clone()), TouchOnDrop(gate_b.clone()));
        let account = "test-acp-stale-lease";
        let key_a = format!("claude:{account}:sa");
        let key_b = format!("claude:{account}:sb");
        let script = format!(
            r#"
gate_a="{gate_a}"
gate_b="{gate_b}"
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
  case "$line" in
    *'"method":"session/new"'*)
      printf '{{"jsonrpc":"2.0","id":%s,"result":{{"sessionId":"sb"}}}}\n' "$id"
      ;;
    *'"method":"session/prompt"'*'"sa"'*)
      pa="$id"
      (
        while [ ! -f "$gate_a" ]; do sleep 0.02; done
        printf '{{"jsonrpc":"2.0","id":%s,"result":{{"stopReason":"end_turn"}}}}\n' "$pa"
      ) &
      ;;
    *'"method":"session/prompt"'*'"sb"'*)
      pb="$id"
      (
        printf '{{"jsonrpc":"2.0","method":"session/update","params":{{"sessionId":"sb","update":{{"sessionUpdate":"agent_message_chunk","content":{{"type":"text","text":"hello from B"}}}}}}}}\n'
        while [ ! -f "$gate_b" ]; do sleep 0.02; done
        printf '{{"jsonrpc":"2.0","id":%s,"result":{{"stopReason":"end_turn"}}}}\n' "$pb"
      ) &
      ;;
  esac
done
"#,
            gate_a = gate_a.display(),
            gate_b = gate_b.display()
        );
        let ag = fake_adapter(account, &script);
        let pid = ag.client.pid();
        let turn_a = {
            let mut st = state();
            let mut ha = Hosted { account: account.into(), id: "sa".into(), cwd: "/w".into(), loaded: true, held: true, ..Default::default() };
            let t = super::super::begin(&mut ha);
            st.sessions.insert(key_a.clone(), ha);
            t
        };
        super::super::run_turn(ag.clone(), key_a.clone(), "turn A".into(), turn_a);
        assert!(wait_until(Duration::from_secs(5), || state().sessions.get(&key_a).is_some_and(|h| h.running && h.prompt_id.is_some())));

        // Handover marks the adapter stale while A is mid-turn.
        let mut handed = hand_over_matching(|a| a == account);
        handed[0].packages = Some("old-package@0.81.2".into());
        state().sessions.remove(&key_a);
        drop(ag);
        assert_eq!(take_over(handed), 1);

        // Session B acquires the leased adapter and completes `session/new`, leaving `pending_ids`
        // empty before B is inserted into `state().sessions`.
        let a: crate::config::AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "claude", "home": "/h" })).unwrap();
        let lease_b = super::super::agent(&a).unwrap();
        let created = lease_b.request("session/new", json!({ "cwd": "/w", "mcpServers": [] }), Some(Duration::from_secs(5))).unwrap();
        assert_eq!(created["sessionId"], "sb");
        assert_eq!(lease_b.client.pending_ids().len(), 1, "only A's prompt is pending now");

        // Now A finishes while B is still unregistered and holds only its `AgentLease`.
        std::fs::write(&gate_a, b"go").unwrap();
        assert!(wait_until(Duration::from_secs(5), || state().sessions.get(&key_a).is_some_and(|h| !h.running)));
        assert!(state().agents.contains_key(account), "stale adapter must not detach while B holds its start lease");
        assert!(crate::procs::pid_alive(pid));

        // B registers and starts its first turn on the still-attached adapter: its streamed update
        // must be accepted by `current()`, and once B finishes the stale adapter retires cleanly.
        let turn_b = {
            let mut st = state();
            let mut hb = Hosted { account: account.into(), id: "sb".into(), cwd: "/w".into(), loaded: true, held: true, ..Default::default() };
            let t = super::super::begin(&mut hb);
            st.sessions.insert(key_b.clone(), hb);
            t
        };
        super::super::run_turn(lease_b.into_arc(), key_b.clone(), "turn B".into(), turn_b);
        assert!(wait_until(Duration::from_secs(5), || super::super::stream(&key_b).is_some_and(|s| s.text == "hello from B")), "B's updates must not be dropped by current()");
        std::fs::write(&gate_b, b"go").unwrap();
        assert!(wait_until(Duration::from_secs(5), || !state().agents.contains_key(account)));
        assert!(wait_until(Duration::from_secs(5), || !crate::procs::pid_alive(pid)));

        state().sessions.remove(&key_a);
        state().sessions.remove(&key_b);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// When target managed packages aren't installed on disk (e.g. offline/failed npm upgrade),
    /// a usable older adapter stays alive across consecutive turns instead of retiring on idle
    /// and stalling every turn, then retires once the packages become available.
    #[test]
    fn unavailable_upgrade_keeps_stale_fallback_across_consecutive_turns() {
        if crate::os::is_windows() {
            return;
        }
        super::super::init(|_| {});
        let dir = crate::store::test_dir("acp-failed-install");
        let gate1 = dir.join("finish-1");
        struct TouchOnDrop(PathBuf);
        impl Drop for TouchOnDrop { fn drop(&mut self) { let _ = std::fs::write(&self.0, b"unwind"); } }
        let _gate = TouchOnDrop(gate1.clone());
        let account = "test-acp-failed-install";
        let key = format!("claude:{account}:s1");
        let script = format!(
            r#"
gate1="{gate1}"
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
  case "$line" in
    *'"method":"session/prompt"'*)
      p="$id"
      (
        while [ ! -f "$gate1" ]; do sleep 0.02; done
        printf '{{"jsonrpc":"2.0","id":%s,"result":{{"stopReason":"end_turn"}}}}\n' "$p"
      ) &
      ;;
  esac
done
"#,
            gate1 = gate1.display()
        );
        let ag = fake_adapter(account, &script);
        let pid = ag.client.pid();
        // Handover with stale package stamp while packages are marked unavailable on disk.
        let turn0 = {
            let mut st = state();
            st.packages_unavailable.insert(account.into());
            let mut h = Hosted { account: account.into(), id: "s1".into(), cwd: "/w".into(), loaded: true, held: true, ..Default::default() };
            let t = super::super::begin(&mut h);
            st.sessions.insert(key.clone(), h);
            t
        };
        let (req_id, _rx) = ag.client.start_request_if("session/prompt", json!({ "sessionId": "s1", "prompt": [] }), None, || true).unwrap().unwrap();
        state().sessions.get_mut(&key).unwrap().prompt_id = Some(req_id);
        let _ = turn0;
        let mut handed = hand_over_matching(|a| a == account);
        handed[0].packages = Some("old-package@0.81.2".into());
        state().sessions.remove(&key);
        drop(ag);

        assert_eq!(take_over(handed), 1);
        std::fs::write(&gate1, b"go").unwrap();
        assert!(wait_until(Duration::from_secs(5), || state().sessions.get(&key).is_some_and(|h| !h.running)));
        // Turn 1 finished, but replacement packages aren't installed: adapter must stay usable.
        assert!(state().agents.contains_key(account), "fallback adapter must not retire before replacement packages exist");
        assert_eq!(state().agents[account].client.pid(), pid);

        // Turn 2 runs on the same fallback PID immediately without restarting.
        let a: crate::config::AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "claude", "home": "/h" })).unwrap();
        assert_eq!(super::super::send(&a, &key, "second turn", None).unwrap().message, "Sent.");
        assert!(wait_until(Duration::from_secs(5), || state().sessions.get(&key).is_some_and(|h| !h.running)));
        assert_eq!(state().agents[account].client.pid(), pid);

        // An offline handover while ALREADY IDLE must also keep the usable fallback rather than
        // dropping it when replacement packages aren't installed yet.
        let handed_idle = hand_over_matching(|a| a == account);
        assert_eq!(handed_idle.len(), 1);
        assert!(!has_active_work(&handed_idle[0]));
        state().sessions.remove(&key);
        assert_eq!(take_over(handed_idle), 1, "idle fallback must survive offline handover when replacement packages are unavailable");
        assert_eq!(state().agents[account].client.pid(), pid);

        // Once the upgrade succeeds on disk, `retire_all_stale()` retires the idle fallback cleanly.
        state().packages_unavailable.remove(account);
        super::super::retire_all_stale();
        assert!(wait_until(Duration::from_secs(5), || !state().agents.contains_key(account)));
        assert!(wait_until(Duration::from_secs(5), || !crate::procs::pid_alive(pid)));
        state().sessions.remove(&key);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `options::switch_mode` acquires its `AgentLease` before checking `h.loaded`, so when an
    /// idle stale adapter retires inside `agent(a)` the replacement adapter resumes the session
    /// before calling `session/set_config_option`.
    #[test]
    fn options_switch_reloads_session_when_stale_adapter_retires() {
        if crate::os::is_windows() {
            return;
        }
        super::super::init(|_| {});
        let dir = crate::store::test_dir("acp-opt-retire");
        let heard = dir.join("heard");
        let replacement = format!(
            r#"sh -c 'heard="{heard}"; while IFS= read -r line; do printf "%s\n" "$line" >> "$heard"; id=$(printf "%s" "$line" | sed -n "s/^{{\"id\":\([0-9]*\),.*/\1/p"); case "$line" in *"\"method\":\"initialize\""*) printf "{{\"jsonrpc\":\"2.0\",\"id\":%s,\"result\":{{\"agentCapabilities\":{{\"sessionCapabilities\":{{\"resume\":{{}}}}}}}}}}\n" "$id" ;; *"\"method\":\"session/resume\""*) printf "{{\"jsonrpc\":\"2.0\",\"id\":%s,\"result\":{{\"configOptions\":[{{\"id\":\"mode\",\"category\":\"mode\",\"currentValue\":\"default\",\"options\":[{{\"value\":\"default\"}},{{\"value\":\"auto\"}}]}}]}}}}\n" "$id" ;; *"\"method\":\"session/set_config_option\""*) printf "{{\"jsonrpc\":\"2.0\",\"id\":%s,\"result\":{{\"configOptions\":[{{\"id\":\"mode\",\"category\":\"mode\",\"currentValue\":\"auto\",\"options\":[{{\"value\":\"default\"}},{{\"value\":\"auto\"}}]}}]}}}}\n" "$id" ;; esac; done'"#,
            heard = heard.display()
        );
        let account = "test-acp-opt-retire";
        let key = format!("claude:{account}:s-opt");
        let stale_ag = Arc::new(Agent {
            account: account.into(),
            who: None,
            packages: Some("old-package@0.81.2".into()),
            told: Some(client_capabilities()),
            client: {
                let mut cmd = std::process::Command::new(crate::procs::posix_tool("sh"));
                cmd.args(["-c", "cat >/dev/null"]);
                let log = std::fs::File::create(dir.join("stale.log")).unwrap();
                rpc::Client::spawn(cmd, rpc::Stderr::Log(log), rpc::Wire::JsonRpc2, |_, _| {}).unwrap()
            },
            caps: Mutex::new(json!({})),
            leases: std::sync::atomic::AtomicUsize::new(0),
        });
        let stale_pid = stale_ag.client.pid();
        {
            let mut st = state();
            st.agents.insert(account.into(), stale_ag);
            st.sessions.insert(
                key.clone(),
                Hosted {
                    account: account.into(),
                    id: "s-opt".into(),
                    cwd: dir.to_string_lossy().into_owned(),
                    loaded: true,
                    held: true,
                    options: json!([{ "id": "mode", "category": "mode", "currentValue": "default", "options": [{ "value": "default" }, { "value": "auto" }] }]),
                    ..Default::default()
                },
            );
        }
        let a: crate::config::AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "claude", "home": "/h", "acp": replacement })).unwrap();
        let mode = super::super::switch_mode(&a, &key, "auto", None).unwrap();
        assert_eq!(mode, "auto");
        assert!(wait_until(Duration::from_secs(5), || !crate::procs::pid_alive(stale_pid)));
        let log = std::fs::read_to_string(&heard).unwrap();
        assert!(log.contains(r#""method":"session/resume""#), "replacement adapter must resume session before set_config_option: {log}");
        assert!(log.contains(r#""method":"session/set_config_option""#), "{log}");

        state().sessions.remove(&key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Handover serializes `queue` as bare strings for rollback to pre-#331 builds while accepting
    /// both pre-#331 string arrays and #331 structured `{id, at, text}` arrays on upgrade.
    #[test]
    fn handover_queue_serde_supports_rollback_legacy_and_pr331_formats() {
        let q = HeldPrompt { id: "acp-q-331-7".into(), at: 1_700_000_000_000, text: "keep my id".into(), author: None, bot_voice: false };
        let sample = HandedSession {
            key: "antigravity:a:s1".into(),
            id: "s1".into(),
            cwd: "/w".into(),
            loaded: true,
            held: true,
            running: true,
            autonomous_busy: false, background_waiting: false,
            autonomous_at: 0,
            prompt_id: Some(1),
            since: 1000,
            note_seq: 1000,
            permissions: Vec::new(),
            queue: vec![q.clone()],
            queued_items: vec![q.clone()],
            priority_next: Vec::new(),
            priority_next_ids: Vec::new(),
            starting_prompt: None,
            returned: Vec::new(),
            pending_model: None,
            pending_effort: None,
                pending_switch_order: (0, 0),
            text: String::new(),
            tool: None,
            error: None,
            options: serde_json::Value::Null,
            no_model: None,
            remembered: true,
            remembered_file: None,
            cut_off: None,
            not_cut_off: None,
            cancelled: false,
            steer_recovery: None,
            unflushed_pause: None,
            queue_dirty: false,
            pending_turn_mark: None,
            dispatch_idle: false,
            turn_switch_err: None,
            after_prompt_switch: None, out_of_turn_permissions: Vec::new(), close_after_turn: false, accept_all: false,
        };
        let bytes = serde_json::to_vec(&sample).unwrap();

        // Rollback to pre-#331: `queue` serializes as `Vec<String>`.
        #[derive(Deserialize)]
        struct Pre331Session {
            queue: Vec<String>,
        }
        let pre331: Pre331Session = serde_json::from_slice(&bytes).expect("pre-#331 build must deserialize queue as Vec<String>");
        assert_eq!(pre331.queue, vec!["keep my id"]);

        // Upgrade from pre-#331: bare strings without `queued_items`.
        let mut legacy_val: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        legacy_val.as_object_mut().unwrap().remove("queued_items");
        let legacy: HandedSession = serde_json::from_value(legacy_val).unwrap();
        assert_eq!(legacy.queue.len(), 1);
        assert_eq!(legacy.queue[0].text, "keep my id");
        assert_ne!(legacy.queue[0].id, q.id);

        // Upgrade from #331: `queue` holds `{id, at, text}` objects and `queued_items` is absent.
        let mut pr331_val: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        pr331_val.as_object_mut().unwrap().remove("queued_items");
        pr331_val["queue"] = serde_json::to_value(vec![q.clone()]).unwrap();
        let pr331: HandedSession = serde_json::from_value(pr331_val).expect("#331 manifest with structured queue must deserialize");
        assert_eq!(pr331.queue, vec![q]);
    }

    /// Handover takeover persists legacy string queues imported during ordinary takeover into
    /// `hosted.json` so a subsequent cold restart doesn't lose them.
    #[test]
    fn handover_queue_is_rollback_compatible_and_persists_legacy_queues_to_hosted_json() {
        if crate::os::is_windows() {
            return;
        }
        let dir = crate::store::test_dir("acp-handover-legacy-queue");
        let hosted_path = dir.join("hosted.json");
        let account = "test-handover-legacy-queue";
        let key = super::super::key_of(Harness::Antigravity, account, "s-q");
        super::super::remember_in(&hosted_path, super::super::Remembered::new(Harness::Antigravity, account.into(), "s-q".into(), "/w".into())).unwrap();

        let script = r#"
read -r line
while IFS= read -r line; do
  case "$line" in *'"method":"test/exit"'*) exit 0 ;; esac
done
"#;
        let ag = fake_adapter(account, script);
        let pid = ag.client.pid();
        let (req_id, _rx) = ag.client.start_request_if("session/prompt", serde_json::json!({ "sessionId": "s-q", "prompt": [] }), None, || true).unwrap().unwrap();
        let mut h = Hosted {
            account: account.into(),
            id: "s-q".into(),
            cwd: "/w".into(),
            loaded: true,
            held: true,
            running: true,
            turn: Some(Claim::already_sent()),
            prompt_id: Some(req_id),
            since: 1000,
            remembered: true,
            remembered_file: Some(hosted_path.clone()),
            ..Default::default()
        };
        let q = queue::enqueue(&mut h, "keep after takeover".into(), Some(queue::QueueAuthor::User));
        state().sessions.insert(key.clone(), h);

        let handed = hand_over_matching(|a| a == account);
        assert_eq!(handed.len(), 1);
        let (stdin_fd, stdout_fd, lifeline_fd) = (handed[0].stdin_fd, handed[0].stdout_fd, handed[0].lifeline_fd);
        let bytes = serde_json::to_vec(&handed).unwrap();

        // Direction 1: rollback to an older build whose `HandedSession.queue` is `Vec<String>`.
        #[derive(Deserialize)]
        struct OldHanded {
            sessions: Vec<OldSession>,
        }
        #[derive(Deserialize)]
        struct OldSession {
            queue: Vec<String>,
        }
        let old: Vec<OldHanded> = serde_json::from_slice(&bytes).expect("older build must deserialize queue as Vec<String>");
        assert_eq!(old[0].sessions[0].queue, vec!["keep after takeover"]);

        // Direction 2: upgrade from an older build (strip `queued_items`, leaving only `queue: Vec<String>`).
        let mut raw: Vec<serde_json::Value> = serde_json::from_slice(&bytes).unwrap();
        raw[0]["sessions"][0].as_object_mut().unwrap().remove("queued_items");
        let mut legacy: Vec<Handed> = serde_json::from_value(serde_json::Value::Array(raw)).unwrap();
        legacy[0].stdin_fd = stdin_fd;
        legacy[0].stdout_fd = stdout_fd;
        legacy[0].lifeline_fd = lifeline_fd;
        legacy[0].sessions[0].remembered_file = Some(hosted_path.clone());
        state().sessions.remove(&key);
        drop(ag);

        assert_eq!(take_over(legacy), 1);
        // Takeover must immediately persist the imported legacy queue to hosted.json.
        let disk: Vec<super::super::Remembered> = crate::store::read_or_default(&hosted_path);
        assert_eq!(disk[0].queue.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["keep after takeover"]);
        assert_ne!(disk[0].queue[0].id, q.id, "legacy string queue gets fresh id on upgrade");

        // Simulating a cold restart from hosted.json with an active turn preserves the imported queue.
        let mut r = disk[0].clone();
        r.turn = Some(1000);
        let reloaded = r.into_hosted(2000);
        assert_eq!(reloaded.queue.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["keep after takeover"]);

        state().sessions.remove(&key);
        if let Some(ag) = state().agents.remove(account) {
            let _ = ag.client.notify("test/exit", serde_json::json!({}));
            drop(ag);
        }
        assert!(wait_until(Duration::from_secs(5), || !crate::procs::pid_alive(pid)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn hand_over_skips_while_steering_is_in_flight_and_preserves_priority_next() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let dir = crate::store::test_dir("acp-handover-steer");
        let heard = dir.join("heard.log");
        let script = format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> '{}'; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/prompt"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; *'"method":"test/exit"'*) exit 0;; esac; done"#,
            heard.display()
        );
        let account = "test-acp-handover-steer";
        let key = format!("claude:{account}:s-steer");
        let ag = fake_adapter(account, &script);
        // Simulate a previous build's cached caps (only `STEERS: true`, no `STEERS_PROMPT_REQUIRED`)
        // on a managed Claude adapter to verify upgrade migration in `take_over`.
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} }, super::super::STEERS: true });
        let pid = ag.client.pid();
        let held = super::super::queue::make_as("Steered prompt".into(), Some(super::super::queue::QueueAuthor::User));
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: account.into(),
                id: "s-steer".into(),
                cwd: "/w".into(),
                loaded: true,
                held: true,
                running: false,
                steering: Some(super::super::steer::SteerClaim::new(held.clone(), Vec::new(), Vec::new())),
                ..Default::default()
            },
        );
        // While `steering` is in flight, `has_control_in_flight` blocks hand-over until it settles.
        assert!(has_control_in_flight(&state(), account, &ag));

        // Once moved to `priority_next` (e.g. after `promptRequired` on a settling turn),
        // hand-over transfers it intact, keeps rollback compatibility in `queue`/`queued_items`,
        // migrates `STEERS_PROMPT_REQUIRED`, and flushes `prio` first and alone before `User queued`.
        let prio = super::super::queue::make_as(crate::acp::by_codealong("Run me next alone"), Some(super::super::queue::QueueAuthor::Codealong));
        {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            h.steering = None;
            h.priority_next.push(prio.clone());
            let _ = super::super::queue::enqueue(h, "User queued".into(), Some(super::super::queue::QueueAuthor::User));
        }
        assert!(!has_control_in_flight(&state(), account, &ag));
        let mut handed = hand_over_matching(|a| a == account);
        assert_eq!(handed.len(), 1);
        handed[0].packages = Some(super::super::package_stamp());
        handed[0].who = Some((crate::model::Harness::Claude, dir.clone()));
        // As this build tells a Claude Code adapter, so it's taken over rather than restarted.
        handed[0].told = Some(super::super::start_mode::told_for(Some(crate::model::Harness::Claude), true));
        assert!(handed[0].sessions[0].priority_next.is_empty(), "priority_next must stay empty on wire so PR #367 rollback doesn't double-dispatch");
        assert_eq!(handed[0].sessions[0].priority_next_ids, vec![prio.id.clone()]);
        let (stdin_fd, stdout_fd, lifeline_fd) = (handed[0].stdin_fd, handed[0].stdout_fd, handed[0].lifeline_fd);
        let bytes = serde_json::to_vec(&handed).unwrap();

        // Rollback check 1 (older pre-#367 reader): ignores `priority_next` and `priority_next_ids`,
        // reads `queue` or `queued_items` and dispatches each prompt once.
        #[derive(Deserialize)]
        struct OlderHanded {
            sessions: Vec<OlderSession>,
        }
        #[derive(Deserialize)]
        struct OlderSession {
            queue: Vec<String>,
            queued_items: Vec<HeldPrompt>,
        }
        let older: Vec<OlderHanded> = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(older[0].sessions[0].queue.len(), 2);
        assert!(older[0].sessions[0].queue[0].contains("Run me next alone"));
        assert_eq!(older[0].sessions[0].queue[1], "User queued");
        assert_eq!(older[0].sessions[0].queued_items.len(), 2);
        assert_eq!(older[0].sessions[0].queued_items[0].id, prio.id);

        // Rollback check 2 (immediate parent PR #367 reader): reads BOTH `queued_items` and
        // `priority_next` without deduplicating; total queued+priority dispatch count must still be 2.
        #[derive(Deserialize)]
        struct ParentHanded {
            sessions: Vec<ParentSession>,
        }
        #[derive(Deserialize)]
        struct ParentSession {
            #[serde(default)]
            queued_items: Vec<HeldPrompt>,
            #[serde(default)]
            priority_next: Vec<HeldPrompt>,
        }
        let parent: Vec<ParentHanded> = serde_json::from_slice(&bytes).unwrap();
        let total_parent = parent[0].sessions[0].priority_next.len() + parent[0].sessions[0].queued_items.len();
        assert_eq!(total_parent, 2, "parent reader must dispatch each prompt exactly once");
        assert!(parent[0].sessions[0].priority_next.is_empty());

        let mut restored: Vec<Handed> = serde_json::from_slice(&bytes).unwrap();
        restored[0].stdin_fd = stdin_fd;
        restored[0].stdout_fd = stdout_fd;
        restored[0].lifeline_fd = lifeline_fd;
        state().sessions.remove(&key);
        drop(ag);

        assert_eq!(take_over(restored), 1);
        assert!(state().agents[account].can("steer_prompt_required"), "upgrade take_over must migrate STEERS_PROMPT_REQUIRED for managed Claude");
        // Verify receiving half flushed both prompts in exact order (`prio` first, then `User queued`)
        // without duplicating `prio` from the rollback-compatible `queued_items`.
        assert!(wait_until(Duration::from_secs(10), || {
            let st = state();
            st.sessions.get(&key).is_some_and(|h| !h.running && h.priority_next.is_empty() && h.queue.is_empty())
                && st.agents.get(account).is_some_and(|ag| Arc::strong_count(ag) == 1)
        }));
        let prompts: Vec<String> = std::fs::read_to_string(&heard)
            .unwrap_or_default()
            .lines()
            .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok()?.pointer("/params/prompt/0/text").and_then(serde_json::Value::as_str).map(String::from))
            .collect();
        assert_eq!(prompts.len(), 2, "{prompts:?}");
        assert!(prompts[0].contains("Run me next alone"), "priority_next must run first: {prompts:?}");
        assert_eq!(prompts[1], "User queued", "normal queue must run second: {prompts:?}");

        state().sessions.remove(&key);
        if let Some(ag) = state().agents.remove(account) {
            let _ = ag.client.notify("test/exit", serde_json::json!({}));
            drop(ag);
        }
        assert!(wait_until(Duration::from_secs(5), || !crate::procs::pid_alive(pid)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn take_over_strips_unchecked_legacy_steer_prompt_required_for_old_claude() {
        let dir = crate::store::test_dir("acp-handover-old-claude");
        let script = r#"while IFS= read -r line; do case "$line" in *'"method":"test/exit"'*) exit 0;; esac; done"#;
        let account = "test-acp-handover-old-claude";
        let key = format!("claude:{account}:s-old");
        let ag = fake_adapter(account, script);
        // Simulate PR #367 caching unchecked `STEERS_PROMPT_REQUIRED: true` for a Claude 0.63.0 adapter.
        *ag.caps.lock().unwrap() = json!({
            "sessionCapabilities": { "resume": {} },
            super::super::STEERS: true,
            super::super::STEERS_PROMPT_REQUIRED: true
        });
        let pid = ag.client.pid();
        state().sessions.insert(
            key.clone(),
            Hosted { account: account.into(), id: "s-old".into(), cwd: "/w".into(), loaded: true, held: true, autonomous_busy: true, ..Default::default() },
        );
        let mut handed = hand_over_matching(|a| a == account);
        assert_eq!(handed.len(), 1);
        handed[0].packages = Some("@agentclientprotocol/claude-agent-acp@0.63.0".into());
        handed[0].who = Some((crate::model::Harness::Claude, dir.clone()));
        // As this build tells a Claude Code adapter, so it's taken over rather than restarted.
        handed[0].told = Some(super::super::start_mode::told_for(Some(crate::model::Harness::Claude), true));
        state().sessions.remove(&key);
        drop(ag);

        assert_eq!(take_over(handed), 1);
        assert!(!state().agents[account].can("steer_prompt_required"), "unchecked legacy flag for 0.63.0 must be stripped");

        // Unchecked legacy flag on a custom `acp` command (`packages: None`) is also stripped.
        let mut custom_legacy = json!({ super::super::STEERS: true, super::super::STEERS_PROMPT_REQUIRED: true });
        super::super::steer::migrate_handed_caps(&mut custom_legacy, None, Some(crate::model::Harness::Claude), &[key.as_str()]);
        assert_eq!(custom_legacy.get(super::super::STEERS_PROMPT_REQUIRED), None);

        // Explicit capability validated by `init_caps` (stamped verified) must survive handover even without a package stamp.
        let mut explicit_caps = super::super::init_caps(&json!({
            "agentInfo": { "name": "custom-acp", "version": "1.0.0" },
            "_meta": { "steering": { "supported": true, "promptRequired": true } }
        }));
        super::super::steer::migrate_handed_caps(&mut explicit_caps, None, Some(crate::model::Harness::Claude), &[key.as_str()]);
        assert_eq!(explicit_caps.get(super::super::STEERS_PROMPT_REQUIRED), Some(&json!(true)));

        // Codex handover migration: 1.13.1 stays blocked (and strips unchecked legacy flag), 2.14.1 upgrades cleanly
        // both with explicit Harness::Codex and via legacy session-key fallback (`harness: None`).
        let codex_key = "codex:codex-work:s1";
        let mut codex_old = json!({ super::super::STEERS: true, super::super::STEERS_PROMPT_REQUIRED: true });
        super::super::steer::migrate_handed_caps(&mut codex_old, Some("@agentclientprotocol/codex-acp@1.13.1"), Some(crate::model::Harness::Codex), &[codex_key]);
        assert_eq!(codex_old.get(super::super::STEERS_PROMPT_REQUIRED), None);
        let mut codex_new = json!({ super::super::STEERS: true });
        super::super::steer::migrate_handed_caps(&mut codex_new, Some("@agentclientprotocol/codex-acp@2.14.1"), Some(crate::model::Harness::Codex), &[codex_key]);
        assert_eq!(codex_new.get(super::super::STEERS_PROMPT_REQUIRED), Some(&json!(true)));
        let mut codex_legacy_key = json!({ super::super::STEERS: true });
        super::super::steer::migrate_handed_caps(&mut codex_legacy_key, Some("@agentclientprotocol/codex-acp@2.14.1"), None, &[codex_key]);
        assert_eq!(codex_legacy_key.get(super::super::STEERS_PROMPT_REQUIRED), Some(&json!(true)));
        let mut unknown_legacy_key = json!({ super::super::STEERS: true });
        super::super::steer::migrate_handed_caps(&mut unknown_legacy_key, Some("@agentclientprotocol/codex-acp@2.14.1"), None, &["unknown:acct:s1"]);
        assert_eq!(unknown_legacy_key.get(super::super::STEERS_PROMPT_REQUIRED), None);

        state().sessions.remove(&key);
        if let Some(ag) = state().agents.remove(account) {
            let _ = ag.client.notify("test/exit", serde_json::json!({}));
            drop(ag);
        }
        assert!(wait_until(Duration::from_secs(5), || !crate::procs::pid_alive(pid)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn handing_over_preserves_unflushed_pause_for_retry_after_repair() {
        // Platform-independent JSON round-trip of `HandedSession::unflushed_pause` + `returned`.
        let serialized = serde_json::to_vec(&HandedSession {
            key: "antigravity:a:s-json".into(),
            id: "s-json".into(),
            cwd: "/w".into(),
            loaded: false,
            held: false,
            running: false,
            autonomous_busy: false, background_waiting: false,
            autonomous_at: 0,
            prompt_id: None,
            since: 2500,
            note_seq: 2501,
            permissions: Vec::new(),
            queue: Vec::new(),
            queued_items: Vec::new(),
            priority_next: Vec::new(),
            priority_next_ids: Vec::new(),
            starting_prompt: None,
            returned: vec![QueuedMessage::new("q-1", 2000, "Saved draft")],
            pending_model: None,
            pending_effort: None,
                pending_switch_order: (0, 0),
            text: String::new(),
            tool: None,
            error: None,
            options: Value::Null,
            no_model: None,
            remembered: true,
            remembered_file: None,
            cut_off: None,
            not_cut_off: Some(2500),
            cancelled: false,
            steer_recovery: None,
            unflushed_pause: Some((2501, 2500)),
            queue_dirty: false,
            pending_turn_mark: None,
            dispatch_idle: false,
            turn_switch_err: None,
            after_prompt_switch: None, out_of_turn_permissions: Vec::new(), close_after_turn: false, accept_all: false,
        })
        .unwrap();
        let decoded: HandedSession = serde_json::from_slice(&serialized).unwrap();
        assert_eq!(decoded.unflushed_pause, Some((2501, 2500)));
        assert_eq!(decoded.returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["Saved draft"]);

        // Live descriptor handover is Unix-only (`os::procs::dup_pipe` returns None on Windows).
        if crate::os::is_windows() {
            return;
        }
        let dir = crate::store::test_dir("acp-handover-unflushed-pause");
        let script = r#"while IFS= read -r line; do case "$line" in *'"method":"test/exit"'*) exit 0;; esac; done"#;

        // Case 1: Reused adapter with still-corrupt `hosted.json` keeps `unflushed_pause` until repair.
        let account = "test-acp-handover-unflushed-pause";
        let key = format!("antigravity:{account}:s-pause");
        let hosted_path = dir.join("hosted-reused.json");
        std::fs::write(&hosted_path, "{corrupt json").unwrap();
        let ag = fake_adapter(account, script);
        let pid = ag.client.pid();
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: account.into(),
                id: "s-pause".into(),
                cwd: "/w".into(),
                loaded: true,
                held: true,
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                not_cut_off: Some(2500),
                unflushed_pause: Some((2501, 2500)),
                returned: vec![QueuedMessage::new("q-reused", 2000, "Reused draft")],
                ..Default::default()
            },
        );
        let handed = hand_over_matching(|a| a == account);
        assert_eq!(handed.len(), 1);
        state().sessions.remove(&key);
        drop(ag);

        assert_eq!(take_over(handed), 1);
        assert_eq!(state().sessions[&key].unflushed_pause, Some((2501, 2500)));
        assert_eq!(state().sessions[&key].cut_off, None);
        assert_eq!(state().sessions[&key].returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["Reused draft"]);

        state().sessions.remove(&key);
        if let Some(ag) = state().agents.remove(account) {
            let _ = ag.client.notify("test/exit", serde_json::json!({}));
            drop(ag);
        }
        assert!(wait_until(Duration::from_secs(5), || !crate::procs::pid_alive(pid)));

        // Case 2: Stale adapter retired on takeover (`told` differs) while old active marker `turn: Some(1000)`
        // is still on disk and pre-loaded into `state().sessions`. Takeover must NOT revive the stopped turn:
        // (a) with corrupt disk, memory clears `cut_off` and preserves `unflushed_pause` + `returned`;
        // (b) a SECOND handover with no live adapter (`loaded: false, held: false`) still carries the
        //     pending pause via `hand_over_pauses` / `take_over_pauses` over a pre-loaded old active row;
        // (c) once disk holds the old active marker again and is writable, retrying Stop flushes `paused_turn` + `returned`.
        let account2 = "test-acp-handover-stale-unflushed-pause";
        let key2 = format!("antigravity:{account2}:s-stale-pause");
        let hosted_path2 = dir.join("hosted-stale.json");
        let mut old_rec = super::super::Remembered::new(Harness::Antigravity, account2.into(), "s-stale-pause".into(), "/w".into());
        old_rec.turn = Some(1000);
        super::super::remember_in(&hosted_path2, old_rec.clone()).unwrap();
        let ag2 = fake_adapter(account2, script);
        let pid2 = ag2.client.pid();
        state().sessions.insert(
            key2.clone(),
            Hosted {
                account: account2.into(),
                id: "s-stale-pause".into(),
                cwd: "/w".into(),
                loaded: true,
                held: true,
                remembered: true,
                remembered_file: Some(hosted_path2.clone()),
                not_cut_off: Some(2500),
                unflushed_pause: Some((2501, 2500)),
                returned: vec![QueuedMessage::new("q-stale", 2000, "Stale draft")],
                ..Default::default()
            },
        );
        let mut handed2 = hand_over_matching(|a| a == account2);
        assert_eq!(handed2.len(), 1);
        handed2[0].told = Some(json!({ "old_build": true }));
        drop(ag2);
        // Simulate new server startup having loaded the old active marker from `hosted.json` before `take_over`,
        // while `hosted.json` is still unwritable/corrupt during `take_over`.
        let mut preloaded = super::super::remember::load_remembered_in(&hosted_path2, 2600).remove(0).into_hosted(2600);
        preloaded.remembered_file = Some(hosted_path2.clone());
        assert_eq!(preloaded.cut_off, Some(1000));
        state().sessions.insert(key2.clone(), preloaded);
        std::fs::write(&hosted_path2, "{corrupt json").unwrap();

        assert_eq!(take_over(handed2), 0, "stale idle adapter must be retired");
        assert!(wait_until(Duration::from_secs(5), || !crate::procs::pid_alive(pid2)));
        {
            let st = state();
            let h = &st.sessions[&key2];
            assert!(!h.loaded && !h.held);
            assert_eq!(h.cut_off, None, "retired stale adapter must not leave old active cut_off");
            assert_eq!(h.not_cut_off, Some(2500));
            assert_eq!(h.unflushed_pause, Some((2501, 2500)));
            assert_eq!(h.returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["Stale draft"]);
        }

        // Second handover while no live adapter exists (`loaded == false, held == false`) and
        // `hosted.json` is still unwritable: `any_running()` must report true and `hand_over_pauses`
        // + `take_over_pauses` must carry the pending pause over a cold-loaded old active row.
        assert!(any_running(), "unflushed_pause must keep server handover active even without a live adapter");
        let pauses_wire = serde_json::to_vec(&hand_over_pauses()).unwrap();
        let mut pauses: Vec<HandedPause> = serde_json::from_slice(&pauses_wire).unwrap();
        pauses.retain(|p| p.key == key2);
        assert_eq!(pauses.len(), 1);
        pauses[0].remembered_file = Some(hosted_path2.clone());
        // Simulate next server build cold-loading the old active row (e.g. readable but unwritable) before `take_over_pauses`.
        state().sessions.insert(
            key2.clone(),
            Hosted {
                account: account2.into(),
                id: "s-stale-pause".into(),
                cwd: "/w".into(),
                remembered: true,
                remembered_file: Some(hosted_path2.clone()),
                cut_off: Some(1000),
                ..Default::default()
            },
        );
        assert_eq!(take_over_pauses(pauses), 1);
        {
            let st = state();
            let h = &st.sessions[&key2];
            assert_eq!(h.cut_off, None, "second handover must still suppress old active cut_off");
            assert_eq!(h.not_cut_off, Some(2500));
            assert_eq!(h.unflushed_pause, Some((2501, 2500)));
            assert_eq!(h.returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["Stale draft"]);
        }

        // Repair disk with the old active marker still on it, then retry Stop: clears `turn` and writes pause + returned.
        let _ = std::fs::remove_file(&hosted_path2);
        super::super::remember_in(&hosted_path2, old_rec).unwrap();
        super::super::cancel(&key2).unwrap();
        let disk = super::super::remember::load_remembered_in(&hosted_path2, 2700);
        assert_eq!(disk[0].turn, None);
        assert_eq!(disk[0].paused_turn, Some(2501));
        assert_eq!(disk[0].returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["Stale draft"]);

        // Case 3: Stale adapter retired on takeover when disk IS writable with old active marker `turn: Some(1000)`
        // flushes the pause immediately so a cold reload cannot revive the stopped turn either.
        let account3 = "test-acp-handover-stale-flush-now";
        let key3 = format!("antigravity:{account3}:s-stale-flush");
        let hosted_path3 = dir.join("hosted-stale-flush.json");
        let mut old_rec3 = super::super::Remembered::new(Harness::Antigravity, account3.into(), "s-stale-flush".into(), "/w".into());
        old_rec3.turn = Some(1000);
        super::super::remember_in(&hosted_path3, old_rec3).unwrap();
        let ag3 = fake_adapter(account3, script);
        let pid3 = ag3.client.pid();
        state().sessions.insert(
            key3.clone(),
            Hosted {
                account: account3.into(),
                id: "s-stale-flush".into(),
                cwd: "/w".into(),
                loaded: true,
                held: true,
                remembered: true,
                remembered_file: Some(hosted_path3.clone()),
                not_cut_off: Some(2500),
                unflushed_pause: Some((2501, 2500)),
                returned: vec![QueuedMessage::new("q-flush", 2000, "Flush draft")],
                ..Default::default()
            },
        );
        let mut handed3 = hand_over_matching(|a| a == account3);
        assert_eq!(handed3.len(), 1);
        handed3[0].told = Some(json!({ "old_build": true }));
        drop(ag3);
        let mut preloaded3 = super::super::remember::load_remembered_in(&hosted_path3, 2600).remove(0).into_hosted(2600);
        preloaded3.remembered_file = Some(hosted_path3.clone());
        state().sessions.insert(key3.clone(), preloaded3);

        assert_eq!(take_over(handed3), 0);
        assert!(wait_until(Duration::from_secs(5), || !crate::procs::pid_alive(pid3)));
        assert_eq!(state().sessions[&key3].cut_off, None);
        assert_eq!(state().sessions[&key3].unflushed_pause, None);
        let disk3 = super::super::remember::load_remembered_in(&hosted_path3, 2700);
        assert_eq!(disk3[0].turn, None);
        assert_eq!(disk3[0].paused_turn, Some(2501));
        assert_eq!(disk3[0].returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["Flush draft"]);

        state().sessions.remove(&key2);
        state().sessions.remove(&key3);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Failed adapter reattachment (`stdin_fd < 0` or `from_handed` error) for a running session
    /// with a returned draft, steering-snapshot deferred draft, and queued follow-ups must:
    /// 1) terminate an owned adapter child that stays alive after EOF (and never call `reap(0)`);
    /// 2) preserve `cut_off`, queued follow-ups, returned drafts, and steering-snapshot drafts in
    ///    both memory and `hosted.json`.
    #[test]
    fn failed_reattachment_preserves_active_turn_cut_off_queued_prompts_and_returned_drafts() {
        let dir = crate::store::test_dir("acp-handover-failed-reattach");
        let hosted_path = dir.join("hosted.json");
        let account = "test-acp-failed-reattach";
        let key = format!("antigravity:{account}:s-active");
        let queued = queue::make_as("Queued follow-up".into(), Some(queue::QueueAuthor::User));
        let disk_draft = QueuedMessage::new("d-1", 900, "Disk returned draft");
        let handed_draft = QueuedMessage::new("d-2", 950, "Handed returned draft");
        let steer_draft = QueuedMessage::new("d-steer", 960, "Steer snapshot draft");
        let mut rec = super::super::Remembered::new(Harness::Antigravity, account.into(), "s-active".into(), "/w".into());
        rec.turn = Some(1000);
        rec.queue = vec![queued.clone()];
        rec.returned = vec![disk_draft.clone()];
        super::super::remember_in(&hosted_path, rec).unwrap();

        // Simulate startup cold-loading `hosted.json` before `take_over`.
        let mut preloaded = super::super::remember::load_remembered_in(&hosted_path, 2000).remove(0).into_hosted(2000);
        preloaded.remembered_file = Some(hosted_path.clone());
        state().sessions.insert(key.clone(), preloaded);

        // Spawn a real owned adapter child on POSIX (where pipe handover is supported) that spawns
        // a separate background worker surviving parent EOF, verifying `take_over` terminates BOTH
        // adapter and owned worker before making the session recoverable.
        let worker_pid_file = dir.join("worker.pid");
        let (pid, worker_pid) = if !crate::os::procs::supports_pipe_handover() {
            (0, None)
        } else {
            let mut child_cmd = Command::new(crate::procs::posix_tool("sh"));
            crate::os::procs::own_group(&mut child_cmd);
            child_cmd.args([
                "-c",
                &format!("sleep 30 & echo $! > '{}'; exec <&-; sleep 30", worker_pid_file.display()),
            ]);
            let child = child_cmd.spawn().unwrap();
            let pid = child.id();
            std::mem::forget(child);
            assert!(wait_until(Duration::from_secs(5), || {
                std::fs::read_to_string(&worker_pid_file).ok().and_then(|s| s.trim().parse::<u32>().ok()).is_some_and(crate::procs::pid_alive)
            }));
            (pid, Some(std::fs::read_to_string(&worker_pid_file).unwrap().trim().parse::<u32>().unwrap()))
        };

        let handed = Handed {
            account: account.into(),
            who: None,
            packages: None,
            told: Some(client_capabilities()),
            pid,
            own_group: !crate::os::is_windows(),
            escaped_procs: Vec::new(),
            verification_incomplete: false,
            caps: Value::Null,
            next_id: 2,
            pending_ids: vec![1],
            unread: Vec::new(),
            sessions: vec![HandedSession {
                key: key.clone(),
                id: "s-active".into(),
                cwd: "/w".into(),
                loaded: true,
                held: true,
                running: true,
                autonomous_busy: false, background_waiting: false,
                autonomous_at: 0,
                prompt_id: Some(1),
                since: 1000,
                note_seq: 1000,
                permissions: Vec::new(),
                queue: vec![queued.clone()],
                queued_items: vec![queued.clone()],
                priority_next: Vec::new(),
                priority_next_ids: Vec::new(),
                starting_prompt: None,
                returned: vec![handed_draft.clone()],
                pending_model: None,
                pending_effort: None,
                pending_switch_order: (0, 0),
                text: String::new(),
                tool: None,
                error: None,
                options: Value::Null,
                no_model: None,
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                cut_off: None,
                not_cut_off: None,
                cancelled: false,
                steer_recovery: Some(super::super::steer::SteerRecoverySnapshot {
                    queued: None,
                    direct: None,
                    direct_before_ids: Vec::new(),
                    prev_outcome: None,
                    superseded: false,
                    deferred_returned: vec![steer_draft.clone()],
                    user_sent_at: None,
                }),
                unflushed_pause: None,
                queue_dirty: false,
            pending_turn_mark: None,
            dispatch_idle: false,
            turn_switch_err: None,
            after_prompt_switch: None, out_of_turn_permissions: Vec::new(), close_after_turn: false, accept_all: false,
            }],
            stdin_fd: -1,
            stdout_fd: -1,
            watcher: 0,
            lifeline_fd: -1,
        };

        assert_eq!(take_over(vec![handed]), 0);
        assert!(wait_until(Duration::from_secs(5), || !crate::procs::pid_alive(pid)), "failed reattachment must terminate owned adapter child that stays alive after EOF");
        if let Some(wpid) = worker_pid {
            assert!(wait_until(Duration::from_secs(5), || !crate::procs::pid_alive(wpid)), "failed reattachment must also terminate separate worker child {wpid}");
        }
        {
            let st = state();
            let h = &st.sessions[&key];
            assert!(!h.loaded && !h.held && !h.running);
            assert_eq!(h.cut_off, Some(1000), "failed reattachment must keep interrupted-turn cut_off in memory");
            assert_eq!(h.queue.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["Queued follow-up"]);
            let returned_texts: Vec<&str> = h.returned.iter().map(|m| m.text.as_str()).collect();
            assert!(returned_texts.contains(&"Disk returned draft"), "must keep cold-loaded returned draft: {returned_texts:?}");
            assert!(returned_texts.contains(&"Handed returned draft"), "must keep handed returned draft: {returned_texts:?}");
            assert!(returned_texts.contains(&"Steer snapshot draft"), "must keep steering-snapshot deferred draft: {returned_texts:?}");
        }
        // Disk (`hosted.json`) must also preserve `turn: Some(1000)`, queued follow-ups, and all three drafts.
        let disk = super::super::remember::load_remembered_in(&hosted_path, 2100);
        assert_eq!(disk.len(), 1);
        assert_eq!(disk[0].turn, Some(1000), "failed reattachment must keep active turn marker on disk");
        assert_eq!(disk[0].queue.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["Queued follow-up"]);
        let disk_returned: Vec<&str> = disk[0].returned.iter().map(|m| m.text.as_str()).collect();
        assert!(disk_returned.contains(&"Disk returned draft"), "{disk_returned:?}");
        assert!(disk_returned.contains(&"Handed returned draft"), "{disk_returned:?}");
        assert!(disk_returned.contains(&"Steer snapshot draft"), "{disk_returned:?}");

        // Missing disk row with both an uncertain selected steer prompt (`rec.queued`) and a later
        // deferred draft (`rec.deferred_returned`) must preserve both in order on failed reattachment.
        let key_steer = format!("antigravity:{account}:s-steer-snap");
        let path_steer = dir.join("hosted-steer-snap.json");
        std::fs::write(&path_steer, "[]").unwrap();
        let selected_prompt = queue::make_as("Selected steer prompt".into(), Some(queue::QueueAuthor::User));
        let deferred_later = QueuedMessage::new("d-after-steer", 2000, "Later deferred draft");
        let sess_steer = HandedSession {
            key: key_steer.clone(),
            id: "s-steer-snap".into(),
            cwd: "/w".into(),
            loaded: true,
            held: true,
            running: true,
            autonomous_busy: false, background_waiting: false,
            autonomous_at: 0,
            prompt_id: Some(9),
            since: 1500,
            note_seq: 1500,
            permissions: Vec::new(),
            queue: Vec::new(),
            queued_items: Vec::new(),
            priority_next: Vec::new(),
            priority_next_ids: Vec::new(),
            starting_prompt: None,
            returned: Vec::new(),
            pending_model: None,
            pending_effort: None,
                pending_switch_order: (0, 0),
            text: String::new(),
            tool: None,
            error: None,
            options: Value::Null,
            no_model: None,
            remembered: true,
            remembered_file: Some(path_steer.clone()),
            cut_off: None,
            not_cut_off: None,
            cancelled: false,
            steer_recovery: Some(super::super::steer::SteerRecoverySnapshot {
                queued: Some((selected_prompt.clone(), Vec::new(), Vec::new())),
                direct: None,
                direct_before_ids: Vec::new(),
                prev_outcome: Some(super::super::steer::SettledOutcome::Err("refused".into())),
                superseded: false,
                deferred_returned: vec![deferred_later.clone()],
                user_sent_at: None,
            }),
            unflushed_pause: None,
            queue_dirty: false,
            pending_turn_mark: None,
            dispatch_idle: false,
            turn_switch_err: None,
            after_prompt_switch: None, out_of_turn_permissions: Vec::new(), close_after_turn: false, accept_all: false,
        };
        assert!(restore_unreused_sessions(account, vec![sess_steer], true));
        assert_eq!(
            state().sessions[&key_steer].returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(),
            vec!["Selected steer prompt", "Later deferred draft"]
        );
        let disk_steer = super::super::remember::load_remembered_in(&path_steer, 2200);
        assert_eq!(disk_steer.len(), 1);
        assert_eq!(
            disk_steer[0].returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(),
            vec!["Selected steer prompt", "Later deferred draft"]
        );

        state().sessions.remove(&key);
        state().sessions.remove(&key_steer);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Covers idle stopped session vs stale active disk row, reverse-order newer disk pause vs
    /// older handed cut, finished handed turn clearing stale disk cut with and without drafts,
    /// newer handed pause against missing/unmarked/older-pause disk rows, suppressed cancelled
    /// session surviving a second handover, prefix AND suffix queue/returned deduplication, and
    /// `take_over_pauses` preserving `held: true` when `loaded: false`.
    #[test]
    fn failed_reattachment_stopped_and_paused_sessions_preserve_pause_and_dedupe_returned() {
        let dir = crate::store::test_dir("acp-handover-pause-dedupe");

        // Case A: Idle stopped session (`cut_off: None, not_cut_off: Some(2500), note_seq: 2501`,
        // `unflushed_pause: None`) with returned draft + stale active disk row (`turn: Some(1000)`):
        // must resolve in favor of the newer pause and persist `paused_turn` instead of importing `1000`.
        let acct_a = "test-stopped-stale-disk";
        let key_a = format!("antigravity:{acct_a}:s-a");
        let path_a = dir.join("hosted-a.json");
        let mut rec_a = super::super::Remembered::new(Harness::Antigravity, acct_a.into(), "s-a".into(), "/w".into());
        rec_a.turn = Some(1000);
        super::super::remember_in(&path_a, rec_a).unwrap();
        let mut pre_a = super::super::remember::load_remembered_in(&path_a, 2600).remove(0).into_hosted(2600);
        pre_a.remembered_file = Some(path_a.clone());
        assert_eq!(pre_a.cut_off, Some(1000));
        state().sessions.insert(key_a.clone(), pre_a);

        let draft_a = QueuedMessage::new("da-1", 2000, "Stopped draft");
        let dup_q = queue::make_as("Already in disk returned".into(), Some(queue::QueueAuthor::User));
        state().sessions.get_mut(&key_a).unwrap().returned.push(dup_q.to_wire());
        let sess_a = HandedSession {
            key: key_a.clone(),
            id: "s-a".into(),
            cwd: "/w".into(),
            loaded: true,
            held: true,
            running: false,
            autonomous_busy: false, background_waiting: false,
            autonomous_at: 0,
            prompt_id: None,
            since: 2500,
            note_seq: 2501,
            permissions: Vec::new(),
            queue: vec![dup_q.clone()],
            queued_items: vec![dup_q.clone()],
            priority_next: Vec::new(),
            priority_next_ids: Vec::new(),
            starting_prompt: None,
            returned: vec![draft_a.clone()],
            pending_model: None,
            pending_effort: None,
                pending_switch_order: (0, 0),
            text: String::new(),
            tool: None,
            error: None,
            options: Value::Null,
            no_model: None,
            remembered: true,
            remembered_file: Some(path_a.clone()),
            cut_off: None,
            not_cut_off: Some(2500),
            cancelled: false,
            steer_recovery: None,
            unflushed_pause: None,
            queue_dirty: false,
            pending_turn_mark: None,
            dispatch_idle: false,
            turn_switch_err: None,
            after_prompt_switch: None, out_of_turn_permissions: Vec::new(), close_after_turn: false, accept_all: false,
        };
        assert!(restore_unreused_sessions(acct_a, vec![sess_a], true));
        {
            let st = state();
            let h = &st.sessions[&key_a];
            assert_eq!(h.cut_off, None, "newer handed pause must beat stale disk active turn");
            assert_eq!(h.not_cut_off, Some(2500));
            assert_eq!(h.unflushed_pause, None, "writable disk flushed winning pause");
            assert_eq!(h.returned.iter().filter(|m| m.id == dup_q.id).count(), 1, "idle branch must dedupe returned prompt by ID");
            assert!(h.returned.iter().any(|m| m.id == draft_a.id));
        }
        let disk_a = super::super::remember::load_remembered_in(&path_a, 2700);
        assert_eq!(disk_a[0].turn, None);
        assert_eq!(disk_a[0].paused_turn, Some(2501));

        // Case B: Suppressed cancelled running session (`cancelled: true, since: 1000, note_seq: 1500`)
        // on failed reattachment while `hosted.json` is corrupt must retain `unflushed_pause` using
        // the reserved cancellation note ID (1500) so it survives a second handover.
        let acct_b = "test-cancelled-corrupt";
        let key_b = format!("antigravity:{acct_b}:s-b");
        let path_b = dir.join("hosted-b.json");
        std::fs::write(&path_b, "{corrupt json").unwrap();
        let sess_b = HandedSession {
            key: key_b.clone(),
            id: "s-b".into(),
            cwd: "/w".into(),
            loaded: true,
            held: true,
            running: true,
            autonomous_busy: false, background_waiting: false,
            autonomous_at: 0,
            prompt_id: Some(1),
            since: 1000,
            note_seq: 1500,
            permissions: Vec::new(),
            queue: Vec::new(),
            queued_items: Vec::new(),
            priority_next: Vec::new(),
            priority_next_ids: Vec::new(),
            starting_prompt: None,
            returned: Vec::new(),
            pending_model: None,
            pending_effort: None,
                pending_switch_order: (0, 0),
            text: String::new(),
            tool: None,
            error: None,
            options: Value::Null,
            no_model: None,
            remembered: true,
            remembered_file: Some(path_b.clone()),
            cut_off: None,
            not_cut_off: Some(1500),
            cancelled: true,
            steer_recovery: None,
            unflushed_pause: None,
            queue_dirty: false,
            pending_turn_mark: None,
            dispatch_idle: false,
            turn_switch_err: None,
            after_prompt_switch: None, out_of_turn_permissions: Vec::new(), close_after_turn: false, accept_all: false,
        };
        assert!(restore_unreused_sessions(acct_b, vec![sess_b], true));
        {
            let st = state();
            let h = &st.sessions[&key_b];
            assert_eq!(h.cut_off, None);
            assert!(h.unflushed_pause.is_some_and(|(id, _)| id == 1500), "must retain reserved cancel_id 1500: {:?}", h.unflushed_pause);
        }
        let pauses_b: Vec<HandedPause> = hand_over_pauses().into_iter().filter(|p| p.key == key_b).collect();
        assert_eq!(pauses_b.len(), 1);
        assert_eq!(pauses_b[0].unflushed_pause.0, 1500);

        // Case C: Permission-waiting session where `Remembered::into_hosted` already moved `q1` from
        // paused disk queue into `prev.returned` (prefix overlap) AND Case C2 where disk already
        // returned `q2` while handed queue holds `[q1, q2]` (suffix overlap): both must yield
        // `["Prompt 1", "Prompt 2"]` in memory and on cold reload.
        let acct_c = "test-perm-dedupe";
        let key_c = format!("antigravity:{acct_c}:s-c");
        let path_c = dir.join("hosted-c.json");
        let q1 = queue::make_as("Prompt 1".into(), Some(queue::QueueAuthor::User));
        let q2 = queue::make_as("Prompt 2".into(), Some(queue::QueueAuthor::User));
        let mut rec_c = super::super::Remembered::new(Harness::Antigravity, acct_c.into(), "s-c".into(), "/w".into());
        rec_c.paused_turn = Some(1000);
        rec_c.paused_at = Some(1100);
        rec_c.queue = vec![q1.clone()];
        super::super::remember_in(&path_c, rec_c).unwrap();
        let mut pre_c = super::super::remember::load_remembered_in(&path_c, 1200).remove(0).into_hosted(1200);
        pre_c.remembered_file = Some(path_c.clone());
        assert_eq!(pre_c.returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["Prompt 1"]);
        state().sessions.insert(key_c.clone(), pre_c);

        let perm = Permission {
            rpc: json!(1),
            tool_call: "call-1".into(),
            label: "Allow?".into(),
            input: None,
            options: Vec::new(),
            plan: false,
            answering: false,
            asked_at: 1100,
            form: None,
            link: None,
        };
        let sess_c = HandedSession {
            key: key_c.clone(),
            id: "s-c".into(),
            cwd: "/w".into(),
            loaded: true,
            held: true,
            running: true,
            autonomous_busy: false, background_waiting: false,
            autonomous_at: 0,
            prompt_id: Some(1),
            since: 1000,
            note_seq: 1000,
            permissions: vec![perm.clone()],
            queue: vec![q1.clone(), q2.clone()],
            queued_items: vec![q1.clone(), q2.clone()],
            priority_next: Vec::new(),
            priority_next_ids: Vec::new(),
            starting_prompt: None,
            returned: Vec::new(),
            pending_model: None,
            pending_effort: None,
                pending_switch_order: (0, 0),
            text: String::new(),
            tool: None,
            error: None,
            options: Value::Null,
            no_model: None,
            remembered: true,
            remembered_file: Some(path_c.clone()),
            cut_off: None,
            not_cut_off: Some(1100),
            cancelled: false,
            steer_recovery: None,
            unflushed_pause: None,
            queue_dirty: false,
            pending_turn_mark: None,
            dispatch_idle: false,
            turn_switch_err: None,
            after_prompt_switch: None, out_of_turn_permissions: Vec::new(), close_after_turn: false, accept_all: false,
        };
        assert!(restore_unreused_sessions(acct_c, vec![sess_c], true));
        let texts_c: Vec<String> = state().sessions[&key_c].returned.iter().map(|m| m.text.clone()).collect();
        assert_eq!(texts_c, vec!["Prompt 1", "Prompt 2"], "must not duplicate prompt already moved into prev.returned");

        // Case C2 (suffix overlap): cold row already returned `q2`, handed queue has `[q1, q2]`.
        let key_c2 = format!("antigravity:{acct_c}:s-c2");
        let path_c2 = dir.join("hosted-c2.json");
        let mut rec_c2 = super::super::Remembered::new(Harness::Antigravity, acct_c.into(), "s-c2".into(), "/w".into());
        rec_c2.paused_turn = Some(1000);
        rec_c2.paused_at = Some(1100);
        rec_c2.returned = vec![q2.to_wire()];
        super::super::remember_in(&path_c2, rec_c2).unwrap();
        let mut pre_c2 = super::super::remember::load_remembered_in(&path_c2, 1200).remove(0).into_hosted(1200);
        pre_c2.remembered_file = Some(path_c2.clone());
        state().sessions.insert(key_c2.clone(), pre_c2);
        let sess_c2 = HandedSession {
            key: key_c2.clone(),
            id: "s-c2".into(),
            cwd: "/w".into(),
            loaded: true,
            held: true,
            running: true,
            autonomous_busy: false, background_waiting: false,
            autonomous_at: 0,
            prompt_id: Some(1),
            since: 1000,
            note_seq: 1000,
            permissions: vec![perm],
            queue: vec![q1.clone(), q2.clone()],
            queued_items: vec![q1.clone(), q2.clone()],
            priority_next: Vec::new(),
            priority_next_ids: Vec::new(),
            starting_prompt: None,
            returned: Vec::new(),
            pending_model: None,
            pending_effort: None,
                pending_switch_order: (0, 0),
            text: String::new(),
            tool: None,
            error: None,
            options: Value::Null,
            no_model: None,
            remembered: true,
            remembered_file: Some(path_c2.clone()),
            cut_off: None,
            not_cut_off: Some(1100),
            cancelled: false,
            steer_recovery: None,
            unflushed_pause: None,
            queue_dirty: false,
            pending_turn_mark: None,
            dispatch_idle: false,
            turn_switch_err: None,
            after_prompt_switch: None, out_of_turn_permissions: Vec::new(), close_after_turn: false, accept_all: false,
        };
        assert!(restore_unreused_sessions(acct_c, vec![sess_c2], true));
        assert_eq!(state().sessions[&key_c2].returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["Prompt 1", "Prompt 2"]);
        let reloaded_c2 = super::super::remember::load_remembered_in(&path_c2, 1300).remove(0).into_hosted(1300);
        assert_eq!(reloaded_c2.returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["Prompt 1", "Prompt 2"]);

        // Case D: `take_over_pauses` must preserve `held: true` on a reattached worker whose `loaded` is `false`.
        let acct_d = "test-pause-keeps-held";
        let key_d = format!("antigravity:{acct_d}:s-d");
        state().sessions.insert(
            key_d.clone(),
            Hosted { account: acct_d.into(), id: "s-d".into(), cwd: "/w".into(), loaded: false, held: true, ..Default::default() },
        );
        let pause_d = HandedPause {
            key: key_d.clone(),
            account: acct_d.into(),
            id: "s-d".into(),
            cwd: "/w".into(),
            since: 2000,
            note_seq: 2001,
            returned: Vec::new(),
            error: None,
            options: Value::Null,
            no_model: None,
            remembered: false,
            remembered_file: None,
            not_cut_off: Some(2000),
            unflushed_pause: (2001, 2000),
        };
        assert_eq!(take_over_pauses(vec![pause_d]), 1);
        assert!(state().sessions[&key_d].held && !state().sessions[&key_d].loaded, "take_over_pauses must preserve held: true when loaded: false");

        // Case E: Finished handed turn (`cut_off: None, not_cut_off: None, since: 2000, note_seq: 2000`)
        // clears stale active disk row (`turn: Some(1000)`) on disk so a cold restart leaves the turn
        // finished BOTH without a returned draft (E1) and with a returned draft (E2).
        let acct_e = "test-finished-clears-stale-cut";
        let mut extra_keys = Vec::new();
        for (suffix, drafts) in [("no-draft", Vec::new()), ("with-draft", vec![QueuedMessage::new("de-1", 2050, "After finish")])] {
            let key_e = format!("antigravity:{acct_e}:s-{suffix}");
            extra_keys.push(key_e.clone());
            let path_e = dir.join(format!("hosted-{suffix}.json"));
            let mut rec_e = super::super::Remembered::new(Harness::Antigravity, acct_e.into(), format!("s-{suffix}"), "/w".into());
            rec_e.turn = Some(1000);
            super::super::remember_in(&path_e, rec_e).unwrap();
            let mut pre_e = super::super::remember::load_remembered_in(&path_e, 2100).remove(0).into_hosted(2100);
            pre_e.remembered_file = Some(path_e.clone());
            assert_eq!(pre_e.cut_off, Some(1000));
            state().sessions.insert(key_e.clone(), pre_e);
            let sess_e = HandedSession {
                key: key_e.clone(),
                id: format!("s-{suffix}"),
                cwd: "/w".into(),
                loaded: true,
                held: true,
                running: false,
                autonomous_busy: false, background_waiting: false,
                autonomous_at: 0,
                prompt_id: None,
                since: 2000,
                note_seq: 2000,
                permissions: Vec::new(),
                queue: Vec::new(),
                queued_items: Vec::new(),
                priority_next: Vec::new(),
                priority_next_ids: Vec::new(),
                starting_prompt: None,
                returned: drafts.clone(),
                pending_model: None,
                pending_effort: None,
                pending_switch_order: (0, 0),
                text: String::new(),
                tool: None,
                error: None,
                options: Value::Null,
                no_model: None,
                remembered: true,
                remembered_file: Some(path_e.clone()),
                cut_off: None,
                not_cut_off: None,
                cancelled: false,
                steer_recovery: None,
                unflushed_pause: None,
                queue_dirty: false,
            pending_turn_mark: None,
            dispatch_idle: false,
            turn_switch_err: None,
            after_prompt_switch: None, out_of_turn_permissions: Vec::new(), close_after_turn: false, accept_all: false,
            };
            assert!(restore_unreused_sessions(acct_e, vec![sess_e], true));
            assert_eq!(state().sessions[&key_e].cut_off, None);
            let disk_e = super::super::remember::load_remembered_in(&path_e, 2200);
            assert_eq!(disk_e[0].turn, None, "cold restart ({suffix}) must leave finished turn cleared on disk");
            assert_eq!(disk_e[0].returned, drafts);
        }

        // Case F: Newer handed pause against a missing/unmarked/older-pause disk row must flush
        // the winning pause boundary and retain `unflushed_pause` if the write fails.
        let acct_f = "test-pause-beats-older-pause";
        let key_f1 = format!("antigravity:{acct_f}:s-missing");
        let path_f1 = dir.join("hosted-f1.json");
        std::fs::write(&path_f1, "[]").unwrap();
        let sess_f1 = HandedSession {
            key: key_f1.clone(),
            id: "s-missing".into(),
            cwd: "/w".into(),
            loaded: true,
            held: true,
            running: false,
            autonomous_busy: false, background_waiting: false,
            autonomous_at: 0,
            prompt_id: None,
            since: 2500,
            note_seq: 2501,
            permissions: Vec::new(),
            queue: Vec::new(),
            queued_items: Vec::new(),
            priority_next: Vec::new(),
            priority_next_ids: Vec::new(),
            starting_prompt: None,
            returned: Vec::new(),
            pending_model: None,
            pending_effort: None,
                pending_switch_order: (0, 0),
            text: String::new(),
            tool: None,
            error: None,
            options: Value::Null,
            no_model: None,
            remembered: true,
            remembered_file: Some(path_f1.clone()),
            cut_off: None,
            not_cut_off: Some(2500),
            cancelled: false,
            steer_recovery: None,
            unflushed_pause: None,
            queue_dirty: false,
            pending_turn_mark: None,
            dispatch_idle: false,
            turn_switch_err: None,
            after_prompt_switch: None, out_of_turn_permissions: Vec::new(), close_after_turn: false, accept_all: false,
        };
        assert!(restore_unreused_sessions(acct_f, vec![sess_f1], true));
        let disk_f1 = super::super::remember::load_remembered_in(&path_f1, 2600);
        assert_eq!(disk_f1.len(), 1);
        assert_eq!(disk_f1[0].paused_turn, Some(2501));
        assert_eq!(disk_f1[0].paused_at, Some(2500));

        let key_f2 = format!("antigravity:{acct_f}:s-older-pause");
        let path_f2 = dir.join("hosted-f2.json");
        let mut rec_f2 = super::super::Remembered::new(Harness::Antigravity, acct_f.into(), "s-older-pause".into(), "/w".into());
        rec_f2.paused_turn = Some(1200);
        rec_f2.paused_at = Some(1200);
        super::super::remember_in(&path_f2, rec_f2).unwrap();
        let mut pre_f2 = super::super::remember::load_remembered_in(&path_f2, 1300).remove(0).into_hosted(1300);
        pre_f2.remembered_file = Some(path_f2.clone());
        state().sessions.insert(key_f2.clone(), pre_f2);
        std::fs::write(&path_f2, "{corrupt json").unwrap();
        let sess_f2 = HandedSession {
            key: key_f2.clone(),
            id: "s-older-pause".into(),
            cwd: "/w".into(),
            loaded: true,
            held: true,
            running: false,
            autonomous_busy: false, background_waiting: false,
            autonomous_at: 0,
            prompt_id: None,
            since: 2500,
            note_seq: 2501,
            permissions: Vec::new(),
            queue: Vec::new(),
            queued_items: Vec::new(),
            priority_next: Vec::new(),
            priority_next_ids: Vec::new(),
            starting_prompt: None,
            returned: Vec::new(),
            pending_model: None,
            pending_effort: None,
                pending_switch_order: (0, 0),
            text: String::new(),
            tool: None,
            error: None,
            options: Value::Null,
            no_model: None,
            remembered: true,
            remembered_file: Some(path_f2.clone()),
            cut_off: None,
            not_cut_off: Some(2500),
            cancelled: false,
            steer_recovery: None,
            unflushed_pause: None,
            queue_dirty: false,
            pending_turn_mark: None,
            dispatch_idle: false,
            turn_switch_err: None,
            after_prompt_switch: None, out_of_turn_permissions: Vec::new(), close_after_turn: false, accept_all: false,
        };
        assert!(restore_unreused_sessions(acct_f, vec![sess_f2], true));
        assert_eq!(state().sessions[&key_f2].unflushed_pause, Some((2501, 2500)), "failed flush of newer pause over older pause must retain unflushed_pause");

        // Case G (reverse order): Older handed cut (`cut_off: Some(1000)`) must NOT override a
        // newer Stop recorded on disk (`paused_turn: Some(1500), paused_at: Some(1500)`).
        let acct_g = "test-disk-pause-beats-handed-cut";
        let key_g = format!("antigravity:{acct_g}:s-g");
        let path_g = dir.join("hosted-g.json");
        let mut rec_g = super::super::Remembered::new(Harness::Antigravity, acct_g.into(), "s-g".into(), "/w".into());
        rec_g.paused_turn = Some(1500);
        rec_g.paused_at = Some(1500);
        super::super::remember_in(&path_g, rec_g).unwrap();
        let mut pre_g = super::super::remember::load_remembered_in(&path_g, 1600).remove(0).into_hosted(1600);
        pre_g.remembered_file = Some(path_g.clone());
        assert_eq!(pre_g.note_seq, 1500);
        state().sessions.insert(key_g.clone(), pre_g);
        let q_g = queue::make_as("Queued behind old cut".into(), Some(queue::QueueAuthor::User));
        let sess_g = HandedSession {
            key: key_g.clone(),
            id: "s-g".into(),
            cwd: "/w".into(),
            loaded: true,
            held: true,
            running: false,
            autonomous_busy: false, background_waiting: false,
            autonomous_at: 0,
            prompt_id: None,
            since: 1000,
            note_seq: 1000,
            permissions: Vec::new(),
            queue: vec![q_g.clone()],
            queued_items: vec![q_g.clone()],
            priority_next: Vec::new(),
            priority_next_ids: Vec::new(),
            starting_prompt: None,
            returned: Vec::new(),
            pending_model: None,
            pending_effort: None,
                pending_switch_order: (0, 0),
            text: String::new(),
            tool: None,
            error: None,
            options: Value::Null,
            no_model: None,
            remembered: true,
            remembered_file: Some(path_g.clone()),
            cut_off: Some(1000),
            not_cut_off: None,
            cancelled: false,
            steer_recovery: None,
            unflushed_pause: None,
            queue_dirty: false,
            pending_turn_mark: None,
            dispatch_idle: false,
            turn_switch_err: None,
            after_prompt_switch: None, out_of_turn_permissions: Vec::new(), close_after_turn: false, accept_all: false,
        };
        assert!(restore_unreused_sessions(acct_g, vec![sess_g], true));
        {
            let st = state();
            let h = &st.sessions[&key_g];
            assert_eq!(h.cut_off, None, "newer disk pause must beat older handed cut_off");
            assert_eq!(h.not_cut_off, Some(1500));
            assert!(h.note_seq >= 1500);
            assert!(h.queue.is_empty(), "queued prompt behind superseded cut moves to returned");
            assert_eq!(h.returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["Queued behind old cut"]);
        }

        for k in [key_a, key_b, key_c, key_c2, key_d, key_f1, key_f2, key_g].into_iter().chain(extra_keys) {
            state().sessions.remove(&k);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Covers PR #435 review findings:
    /// 1+2. Parent exiting on EOF while its worker stays alive is still killed via owned process group;
    ///      unverifiable termination (`!own_group` after parent exit) returns `false`.
    /// 4.   `terminated == false` persists a recovery block (`TurnMark::Paused`) that clears
    ///      harness-inferred `s.cut_off` in `overlay` both immediately and after cold reload.
    /// 5.   Handed `running: true, since: 1000` respects a newer cold disk Stop (`paused_turn: 1500`).
    /// 6.   Handed idle `cut_off: Some(2000)` beating disk `paused_turn: 1000` persists `TurnMark::Active`
    ///      even with zero drafts so cold reload keeps `cut_off: Some(2000)`.
    /// 7.   Handover payload from `hand_over_matching` with compatibility copy of `deferred_returned`
    ///      in `s.returned` still merges unanchored selected prompt A ahead of deferred B (`[A, B]`).
    #[test]
    fn unreattached_eof_worker_kill_recovery_block_turn_order_and_compat_steer_merge() {
        let dir = crate::store::test_dir("acp-handover-435-fixes");

        // 1+2. Parent exits immediately on stdin EOF while its background worker stays alive (ignoring
        // stdin/stdout). With `own_group`, `take_over` kills the reparented worker even after parent exit.
        if !crate::os::is_windows() {
            let acct_eof = "test-eof-worker-kill";
            let key_eof = format!("antigravity:{acct_eof}:s-eof");
            let path_eof = dir.join("hosted-eof.json");
            let mut rec_eof = super::super::Remembered::new(Harness::Antigravity, acct_eof.into(), "s-eof".into(), "/w".into());
            rec_eof.turn = Some(1000);
            super::super::remember_in(&path_eof, rec_eof).unwrap();

            let worker_pid_file = dir.join("eof-worker.pid");
            let mut cmd = Command::new(crate::procs::posix_tool("sh"));
            crate::os::procs::own_group(&mut cmd);
            cmd.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).args([
                "-c",
                &format!("(sleep 30 </dev/null >/dev/null 2>&1) & echo $! > '{}'; cat >/dev/null", worker_pid_file.display()),
            ]);
            let mut child = cmd.spawn().unwrap();
            let pid = child.id();
            let stdin = child.stdin.take().unwrap();
            assert!(wait_until(Duration::from_secs(5), || {
                std::fs::read_to_string(&worker_pid_file).ok().and_then(|s| s.trim().parse::<u32>().ok()).is_some_and(crate::procs::pid_alive)
            }));
            let worker_pid: u32 = std::fs::read_to_string(&worker_pid_file).unwrap().trim().parse().unwrap();
            // Close stdin so parent exits immediately on EOF while worker stays alive and is reparented.
            drop(stdin);
            assert!(
                wait_until(Duration::from_secs(5), || crate::os::procs::is_zombie(pid)),
                "parent should exit on EOF (becoming an un-reaped zombie)"
            );
            assert!(crate::procs::pid_alive(worker_pid), "worker must survive parent EOF before take_over");
            // Verify a child NOT in its own process group that already exited on EOF (zombie)
            // cannot prove no worker survived and therefore withholds recovery.
            let unowned = Command::new(crate::procs::posix_tool("sh")).args(["-c", "exit 0"]).spawn().unwrap();
            let unowned_pid = unowned.id();
            std::mem::forget(unowned);
            assert!(wait_until(Duration::from_secs(5), || crate::os::procs::is_zombie(unowned_pid)));
            let unowned_snap = snapshot_adapter_tree(unowned_pid, false);
            assert!(!unowned_snap.own_group());
            assert!(!terminate_unreattached(unowned_snap), "unowned zombie pid must withhold recovery");
            std::mem::forget(child);

            let handed = Handed {
                account: acct_eof.into(),
                who: None,
                packages: None,
                told: Some(client_capabilities()),
                pid,
                own_group: true,
                escaped_procs: Vec::new(),
                verification_incomplete: false,
                caps: Value::Null,
                next_id: 2,
                pending_ids: vec![1],
                unread: Vec::new(),
                sessions: vec![HandedSession {
                    key: key_eof.clone(),
                    id: "s-eof".into(),
                    cwd: "/w".into(),
                    loaded: true,
                    held: true,
                    running: true,
                    autonomous_busy: false, background_waiting: false,
                    autonomous_at: 0,
                    prompt_id: Some(1),
                    since: 1000,
                    note_seq: 1000,
                    permissions: Vec::new(),
                    queue: Vec::new(),
                    queued_items: Vec::new(),
                    priority_next: Vec::new(),
                    priority_next_ids: Vec::new(),
                    starting_prompt: None,
                    returned: Vec::new(),
                    pending_model: None,
                    pending_effort: None,
                pending_switch_order: (0, 0),
                    text: String::new(),
                    tool: None,
                    error: None,
                    options: Value::Null,
                    no_model: None,
                    remembered: true,
                    remembered_file: Some(path_eof.clone()),
                    cut_off: None,
                    not_cut_off: None,
                    cancelled: false,
                    steer_recovery: None,
                    unflushed_pause: None,
                    queue_dirty: false,
            pending_turn_mark: None,
            dispatch_idle: false,
            turn_switch_err: None,
            after_prompt_switch: None, out_of_turn_permissions: Vec::new(), close_after_turn: false, accept_all: false,
                }],
                stdin_fd: -1,
                stdout_fd: -1,
                watcher: 0,
                lifeline_fd: -1,
            };
            assert_eq!(take_over(vec![handed]), 0);
            assert!(!crate::procs::pid_alive(worker_pid), "owned process group kill must terminate worker {worker_pid} even after parent exited on EOF");
            assert_eq!(state().sessions[&key_eof].cut_off, Some(1000));
            state().sessions.remove(&key_eof);

            // Without `own_group`, an already-exited parent cannot prove no worker survived.
            let unverified = terminate_unreattached(snapshot_adapter_tree(pid, false));
            assert!(!unverified, "unowned already-exited pid must withhold recovery");
        }

        // 4. `terminated == false` must persist a recovery block that clears harness-inferred
        // `s.cut_off` in `overlay` AND keeps the turn non-recoverable across a cold reload.
        let acct_blk = "test-terminated-false-block";
        let key_blk = format!("antigravity:{acct_blk}:s-blk");
        let path_blk = dir.join("hosted-blk.json");
        let mut rec_blk = super::super::Remembered::new(Harness::Antigravity, acct_blk.into(), "s-blk".into(), "/w".into());
        rec_blk.turn = Some(1000);
        super::super::remember_in(&path_blk, rec_blk).unwrap();
        let mut pre_blk = super::super::remember::load_remembered_in(&path_blk, 1100).remove(0).into_hosted(1100);
        pre_blk.remembered_file = Some(path_blk.clone());
        state().sessions.insert(key_blk.clone(), pre_blk);
        let sess_blk = HandedSession {
            key: key_blk.clone(),
            id: "s-blk".into(),
            cwd: "/w".into(),
            loaded: true,
            held: true,
            running: true,
            autonomous_busy: false, background_waiting: false,
            autonomous_at: 0,
            prompt_id: Some(1),
            since: 1000,
            note_seq: 1000,
            permissions: Vec::new(),
            queue: Vec::new(),
            queued_items: Vec::new(),
            priority_next: Vec::new(),
            priority_next_ids: Vec::new(),
            starting_prompt: None,
            returned: Vec::new(),
            pending_model: None,
            pending_effort: None,
                pending_switch_order: (0, 0),
            text: String::new(),
            tool: None,
            error: None,
            options: Value::Null,
            no_model: None,
            remembered: true,
            remembered_file: Some(path_blk.clone()),
            cut_off: None,
            not_cut_off: None,
            cancelled: false,
            steer_recovery: None,
            unflushed_pause: None,
            queue_dirty: false,
            pending_turn_mark: None,
            dispatch_idle: false,
            turn_switch_err: None,
            after_prompt_switch: None, out_of_turn_permissions: Vec::new(), close_after_turn: false, accept_all: false,
        };
        assert!(restore_unreused_sessions(acct_blk, vec![sess_blk], false));
        {
            let h = &state().sessions[&key_blk];
            assert_eq!(h.cut_off, None);
            assert!(h.not_cut_off.is_some(), "failed termination must record pause/block boundary");
            assert!(h.error.is_some());
        }
        let mut live_s = crate::fixtures::session(&key_blk);
        live_s.live = false;
        live_s.last_prompt_at = 1000;
        live_s.last_activity = 1005;
        live_s.cut_off = Some(1005);
        super::super::overlay(&mut live_s, 0);
        assert_eq!(live_s.cut_off, None, "overlay must clear harness-inferred cut_off when terminated == false");
        assert_eq!(live_s.status, crate::model::Status::Error);

        // Cold reload from disk must preserve the recovery block and still clear harness-inferred cut_off.
        let disk_blk = super::super::remember::load_remembered_in(&path_blk, 2000);
        assert_eq!(disk_blk.len(), 1);
        assert_eq!(disk_blk[0].turn, None, "failed termination must clear active turn on disk");
        assert!(disk_blk[0].paused_turn.is_some() && disk_blk[0].paused_at.is_some());
        let reloaded_blk = disk_blk[0].clone().into_hosted(2000);
        assert_eq!(reloaded_blk.cut_off, None);
        assert!(reloaded_blk.not_cut_off.is_some());
        state().sessions.insert(key_blk.clone(), reloaded_blk);
        let mut cold_s = crate::fixtures::session(&key_blk);
        cold_s.live = false;
        cold_s.last_prompt_at = 1000;
        cold_s.last_activity = 1005;
        cold_s.cut_off = Some(1005);
        super::super::overlay(&mut cold_s, 0);
        assert_eq!(cold_s.cut_off, None, "cold reload must keep harness-inferred cut_off suppressed");

        // 5. Running handed session (`running: true, since: 1000`) must respect a newer cold disk
        // Stop (`paused_turn: 1500, paused_at: 1500`) instead of reviving `cut_off: Some(1000)`.
        let acct_run = "test-running-vs-disk-stop";
        let key_run = format!("antigravity:{acct_run}:s-run");
        let path_run = dir.join("hosted-run.json");
        let mut rec_run = super::super::Remembered::new(Harness::Antigravity, acct_run.into(), "s-run".into(), "/w".into());
        rec_run.paused_turn = Some(1500);
        rec_run.paused_at = Some(1500);
        super::super::remember_in(&path_run, rec_run).unwrap();
        let mut pre_run = super::super::remember::load_remembered_in(&path_run, 1600).remove(0).into_hosted(1600);
        pre_run.remembered_file = Some(path_run.clone());
        state().sessions.insert(key_run.clone(), pre_run);
        let q_run = queue::make_as("Queued during older running turn".into(), Some(queue::QueueAuthor::User));
        let sess_run = HandedSession {
            key: key_run.clone(),
            id: "s-run".into(),
            cwd: "/w".into(),
            loaded: true,
            held: true,
            running: true,
            autonomous_busy: false, background_waiting: false,
            autonomous_at: 0,
            prompt_id: Some(7),
            since: 1000,
            note_seq: 1000,
            permissions: Vec::new(),
            queue: vec![q_run.clone()],
            queued_items: vec![q_run.clone()],
            priority_next: Vec::new(),
            priority_next_ids: Vec::new(),
            starting_prompt: None,
            returned: Vec::new(),
            pending_model: None,
            pending_effort: None,
                pending_switch_order: (0, 0),
            text: String::new(),
            tool: None,
            error: None,
            options: Value::Null,
            no_model: None,
            remembered: true,
            remembered_file: Some(path_run.clone()),
            cut_off: None,
            not_cut_off: None,
            cancelled: false,
            steer_recovery: None,
            unflushed_pause: None,
            queue_dirty: false,
            pending_turn_mark: None,
            dispatch_idle: false,
            turn_switch_err: None,
            after_prompt_switch: None, out_of_turn_permissions: Vec::new(), close_after_turn: false, accept_all: false,
        };
        assert!(restore_unreused_sessions(acct_run, vec![sess_run], true));
        {
            let h = &state().sessions[&key_run];
            assert_eq!(h.cut_off, None, "newer disk Stop must beat older handed running turn");
            assert_eq!(h.not_cut_off, Some(1500));
            assert!(h.queue.is_empty());
            assert_eq!(h.returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["Queued during older running turn"]);
        }
        let disk_run = super::super::remember::load_remembered_in(&path_run, 1700);
        assert_eq!(disk_run[0].turn, None);
        assert_eq!(disk_run[0].paused_turn, Some(1500));

        // 6. Winning handed idle `cut_off: Some(2000)` against persisted `paused_turn: 1000` with
        // ZERO drafts must persist `TurnMark::Active(2000)` so cold reload keeps the interrupted turn.
        let acct_cut = "test-handed-cut-persists-active";
        let key_cut = format!("antigravity:{acct_cut}:s-cut");
        let path_cut = dir.join("hosted-cut.json");
        let mut rec_cut = super::super::Remembered::new(Harness::Antigravity, acct_cut.into(), "s-cut".into(), "/w".into());
        rec_cut.paused_turn = Some(1000);
        rec_cut.paused_at = Some(1000);
        super::super::remember_in(&path_cut, rec_cut).unwrap();
        let mut pre_cut = super::super::remember::load_remembered_in(&path_cut, 1100).remove(0).into_hosted(1100);
        pre_cut.remembered_file = Some(path_cut.clone());
        state().sessions.insert(key_cut.clone(), pre_cut);
        let sess_cut = HandedSession {
            key: key_cut.clone(),
            id: "s-cut".into(),
            cwd: "/w".into(),
            loaded: true,
            held: true,
            running: false,
            autonomous_busy: false, background_waiting: false,
            autonomous_at: 0,
            prompt_id: None,
            since: 2000,
            note_seq: 2000,
            permissions: Vec::new(),
            queue: Vec::new(),
            queued_items: Vec::new(),
            priority_next: Vec::new(),
            priority_next_ids: Vec::new(),
            starting_prompt: None,
            returned: Vec::new(),
            pending_model: None,
            pending_effort: None,
                pending_switch_order: (0, 0),
            text: String::new(),
            tool: None,
            error: None,
            options: Value::Null,
            no_model: None,
            remembered: true,
            remembered_file: Some(path_cut.clone()),
            cut_off: Some(2000),
            not_cut_off: None,
            cancelled: false,
            steer_recovery: None,
            unflushed_pause: None,
            queue_dirty: false,
            pending_turn_mark: None,
            dispatch_idle: false,
            turn_switch_err: None,
            after_prompt_switch: None, out_of_turn_permissions: Vec::new(), close_after_turn: false, accept_all: false,
        };
        assert!(restore_unreused_sessions(acct_cut, vec![sess_cut], true));
        assert_eq!(state().sessions[&key_cut].cut_off, Some(2000));
        let disk_cut = super::super::remember::load_remembered_in(&path_cut, 2100);
        assert_eq!(disk_cut.len(), 1);
        assert_eq!(disk_cut[0].turn, Some(2000), "winning handed cut_off must persist TurnMark::Active even with no drafts");
        assert_eq!(disk_cut[0].paused_turn, None);
        assert_eq!(disk_cut[0].clone().into_hosted(2100).cut_off, Some(2000));

        // 7a. Cross-platform compat-copy merge (also runs on Windows where pipe handover is
        // unsupported): `HandedSession.returned` carrying a compatibility copy of `deferred_returned`
        // (`[B]`) alongside unanchored selected prompt `A` must strip `B` before merging -> `[A, B]`.
        let acct_st_x = "test-compat-steer-xplat";
        let key_st_x = format!("antigravity:{acct_st_x}:s-stx");
        let path_st_x = dir.join("hosted-stx.json");
        std::fs::write(&path_st_x, "[]").unwrap();
        let selected_a = queue::make_as("Selected A".into(), Some(queue::QueueAuthor::User));
        let deferred_b = QueuedMessage::new("def-b", 2000, "Deferred B");
        let snap_st = super::super::steer::SteerRecoverySnapshot {
            queued: Some((selected_a.clone(), Vec::new(), Vec::new())),
            direct: None,
            direct_before_ids: Vec::new(),
            prev_outcome: Some(super::super::steer::SettledOutcome::Err("refused".into())),
            superseded: false,
            deferred_returned: vec![deferred_b.clone()],
            user_sent_at: None,
        };
        let sess_st_x = HandedSession {
            key: key_st_x.clone(),
            id: "s-stx".into(),
            cwd: "/w".into(),
            loaded: true,
            held: true,
            running: true,
            autonomous_busy: false, background_waiting: false,
            autonomous_at: 0,
            prompt_id: Some(11),
            since: 1800,
            note_seq: 1800,
            permissions: Vec::new(),
            queue: Vec::new(),
            queued_items: Vec::new(),
            priority_next: Vec::new(),
            priority_next_ids: Vec::new(),
            starting_prompt: None,
            returned: vec![deferred_b.clone()],
            pending_model: None,
            pending_effort: None,
                pending_switch_order: (0, 0),
            text: String::new(),
            tool: None,
            error: None,
            options: Value::Null,
            no_model: None,
            remembered: true,
            remembered_file: Some(path_st_x.clone()),
            cut_off: None,
            not_cut_off: None,
            cancelled: false,
            steer_recovery: Some(snap_st.clone()),
            unflushed_pause: None,
            queue_dirty: false,
            pending_turn_mark: None,
            dispatch_idle: false,
            turn_switch_err: None,
            after_prompt_switch: None, out_of_turn_permissions: Vec::new(), close_after_turn: false, accept_all: false,
        };
        assert!(restore_unreused_sessions(acct_st_x, vec![sess_st_x], true));
        assert_eq!(
            state().sessions[&key_st_x].returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(),
            vec!["Selected A", "Deferred B"],
            "compat copy of B in s.returned must not invert unanchored [A, B] into [B, A]"
        );
        let disk_st_x = super::super::remember::load_remembered_in(&path_st_x, 2200);
        assert_eq!(
            disk_st_x[0].returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(),
            vec!["Selected A", "Deferred B"]
        );
        state().sessions.remove(&key_st_x);

        // 7b. Live `hand_over_matching` payload round-trip (POSIX, where pipe handover is supported).
        if crate::os::procs::supports_pipe_handover() {
            let acct_st = "test-compat-steer-order";
            let key_st = format!("antigravity:{acct_st}:s-st");
            let path_st = dir.join("hosted-st.json");
            std::fs::write(&path_st, "[]").unwrap();
            let ag_st = fake_adapter(acct_st, "sleep 30");
            let (req_id, _rx_st) = ag_st.client.start_request_if("session/prompt", json!({ "sessionId": "s-st" }), None, || true).unwrap().unwrap();
            let turn_st = Claim::already_sent();
            let guard_st = super::super::steer::RollbackGuard::new(acct_st, &key_st, Some(selected_a.id.clone()), Some(turn_st.clone()), 0);
            let (_hnd_st, rec_st) = super::super::steer::SteerHandoff::from_handed(&key_st, &turn_st, snap_st, ag_st.clone(), req_id, guard_st);
            state().sessions.insert(
                key_st.clone(),
                Hosted {
                    account: acct_st.into(),
                    id: "s-st".into(),
                    cwd: "/w".into(),
                    loaded: true,
                    held: true,
                    running: true,
                    turn: Some(turn_st),
                    prompt_id: Some(req_id),
                    since: 1800,
                    note_seq: 1800,
                    steer_recovery: Some((Claim::already_sent(), rec_st.clone())),
                    remembered: true,
                    remembered_file: Some(path_st.clone()),
                    ..Default::default()
                },
            );
            {
                let mut st = state();
                let h = st.sessions.get_mut(&key_st).unwrap();
                let t = h.turn.clone().unwrap();
                h.steer_recovery = Some((t, rec_st));
            }
            let mut handed_st = hand_over_matching(|a| a == acct_st);
            assert_eq!(handed_st.len(), 1);
            let mut h_st = handed_st.remove(0);
            h_st.sessions[0].returned.push(deferred_b);
            h_st.close_fds();
            assert_eq!(take_over(vec![h_st]), 0);
            assert_eq!(
                state().sessions[&key_st].returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(),
                vec!["Selected A", "Deferred B"],
                "hand_over_matching payload with compat copy of B must restore [A, B]"
            );
            state().sessions.remove(&key_st);
            state().agents.remove(acct_st);
        }

        // 10. Startup order: `restore_unreused_sessions(..., terminated = false)` followed by
        // `take_over_recovered_queues` carrying an older `TurnMark::Active` / `RestoreActive` must
        // NOT reinstate `cut_off` or replace the recovery block with runnable queue items.
        let acct_rq = "test-block-vs-recovered-queue";
        let key_rq = format!("antigravity:{acct_rq}:s-rq");
        let path_rq = dir.join("hosted-rq.json");
        let mut rec_rq = super::super::Remembered::new(Harness::Antigravity, acct_rq.into(), "s-rq".into(), "/w".into());
        rec_rq.turn = Some(1000);
        super::super::remember_in(&path_rq, rec_rq).unwrap();
        let mut pre_rq = super::super::remember::load_remembered_in(&path_rq, 1100).remove(0).into_hosted(1100);
        pre_rq.remembered_file = Some(path_rq.clone());
        state().sessions.insert(key_rq.clone(), pre_rq);
        let sess_rq = HandedSession {
            key: key_rq.clone(),
            id: "s-rq".into(),
            cwd: "/w".into(),
            loaded: true,
            held: true,
            running: false,
            autonomous_busy: false, background_waiting: false,
            autonomous_at: 0,
            prompt_id: None,
            since: 1000,
            note_seq: 1000,
            permissions: Vec::new(),
            queue: Vec::new(),
            queued_items: Vec::new(),
            priority_next: Vec::new(),
            priority_next_ids: Vec::new(),
            starting_prompt: None,
            returned: Vec::new(),
            pending_model: None,
            pending_effort: None,
                pending_switch_order: (0, 0),
            text: String::new(),
            tool: None,
            error: None,
            options: Value::Null,
            no_model: None,
            remembered: true,
            remembered_file: Some(path_rq.clone()),
            cut_off: Some(1000),
            not_cut_off: None,
            cancelled: false,
            steer_recovery: None,
            unflushed_pause: None,
            queue_dirty: false,
            pending_turn_mark: None,
            dispatch_idle: false,
            turn_switch_err: None,
            after_prompt_switch: None, out_of_turn_permissions: Vec::new(), close_after_turn: false, accept_all: false,
        };
        assert!(restore_unreused_sessions(acct_rq, vec![sess_rq], false));
        let block_seq = state().sessions[&key_rq].note_seq;
        let rq_item = HandedRecoveredQueue {
            key: key_rq.clone(),
            account: acct_rq.into(),
            id: "s-rq".into(),
            cwd: "/w".into(),
            queue: vec![queue::make_as("Carryover follow-up".into(), Some(queue::QueueAuthor::User))],
            priority_next: Vec::new(),
            priority_next_ids: Vec::new(),
            returned: Vec::new(),
            clear_turn_began: None,
            pending_turn_mark: Some((block_seq, TurnMark::RestoreActive { expected: block_seq, restore: 1000 })),
            pending_model: None,
            pending_effort: None,
            dispatch_idle_priority: false,
            ..Default::default()
        };
        assert_eq!(take_over_recovered_queues_with(vec![rq_item], false), 1);
        {
            let h = &state().sessions[&key_rq];
            assert_eq!(h.cut_off, None, "recovered-queue RestoreActive must not undo termination-failure block");
            assert!(h.not_cut_off.is_some());
            assert!(h.queue.is_empty(), "blocked session must move carryover queue to returned");
            assert_eq!(h.returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["Carryover follow-up"]);
        }
        let disk_rq = super::super::remember::load_remembered_in(&path_rq, 2200);
        assert_eq!(disk_rq[0].turn, None, "disk must remain paused after recovered-queue pass");
        assert!(disk_rq[0].paused_turn.is_some());

        // 11. Stale-adapter retirement path in `take_over` (`!has_active_work` with idle `cut_off`):
        // must verify termination (killing owned group worker or withholding recovery if unowned).
        if crate::os::procs::supports_pipe_handover() {
            let acct_stale = "test-stale-cut-worker";
            let key_stale = format!("antigravity:{acct_stale}:s-stale");
            let path_stale = dir.join("hosted-stale-cut.json");
            let mut rec_st = super::super::Remembered::new(Harness::Antigravity, acct_stale.into(), "s-stale".into(), "/w".into());
            rec_st.turn = Some(2000);
            super::super::remember_in(&path_stale, rec_st).unwrap();
            let wfile = dir.join("stale-worker.pid");
            let ag_stale = fake_adapter(acct_stale, &format!("(sleep 30 </dev/null >/dev/null 2>&1) & echo $! > '{}'; cat >/dev/null", wfile.display()));
            assert!(wait_until(Duration::from_secs(5), || {
                std::fs::read_to_string(&wfile).ok().and_then(|s| s.trim().parse::<u32>().ok()).is_some_and(crate::procs::pid_alive)
            }));
            let wpid: u32 = std::fs::read_to_string(&wfile).unwrap().trim().parse().unwrap();
            state().sessions.insert(
                key_stale.clone(),
                Hosted {
                    account: acct_stale.into(),
                    id: "s-stale".into(),
                    cwd: "/w".into(),
                    loaded: true,
                    held: true,
                    cut_off: Some(2000),
                    since: 2000,
                    note_seq: 2000,
                    remembered: true,
                    remembered_file: Some(path_stale.clone()),
                    ..Default::default()
                },
            );
            let mut handed_stale = hand_over_matching(|a| a == acct_stale);
            assert_eq!(handed_stale.len(), 1);
            handed_stale[0].told = Some(json!({ "old_build": true }));
            drop(ag_stale);
            assert_eq!(take_over(handed_stale), 0);
            assert!(!crate::procs::pid_alive(wpid), "stale retirement path must terminate worker {wpid} before restoring cut_off");
            assert_eq!(state().sessions[&key_stale].cut_off, Some(2000));
            state().sessions.remove(&key_stale);
        }

        // 12. Failed reattachment with `queue_dirty: true` and empty handed `returned` while cold
        // disk row still contains an already-delivered draft: must NOT resurrect the cold draft.
        let acct_dirty = "test-dirty-empty-reattach";
        let key_dirty = format!("antigravity:{acct_dirty}:s-dirty");
        let path_dirty = dir.join("hosted-dirty.json");
        let mut rec_dirty = super::super::Remembered::new(Harness::Antigravity, acct_dirty.into(), "s-dirty".into(), "/w".into());
        rec_dirty.turn = Some(1500);
        rec_dirty.returned = vec![QueuedMessage::new("delivered-1", 1400, "Already delivered")];
        super::super::remember_in(&path_dirty, rec_dirty).unwrap();
        let mut pre_dirty = super::super::remember::load_remembered_in(&path_dirty, 1600).remove(0).into_hosted(1600);
        pre_dirty.remembered_file = Some(path_dirty.clone());
        state().sessions.insert(key_dirty.clone(), pre_dirty);
        let sess_dirty = HandedSession {
            key: key_dirty.clone(),
            id: "s-dirty".into(),
            cwd: "/w".into(),
            loaded: true,
            held: true,
            running: true,
            autonomous_busy: false, background_waiting: false,
            autonomous_at: 0,
            prompt_id: Some(12),
            since: 1500,
            note_seq: 1500,
            permissions: Vec::new(),
            queue: Vec::new(),
            queued_items: Vec::new(),
            priority_next: Vec::new(),
            priority_next_ids: Vec::new(),
            starting_prompt: None,
            returned: Vec::new(),
            pending_model: None,
            pending_effort: None,
                pending_switch_order: (0, 0),
            text: String::new(),
            tool: None,
            error: None,
            options: Value::Null,
            no_model: None,
            remembered: true,
            remembered_file: Some(path_dirty.clone()),
            cut_off: None,
            not_cut_off: None,
            cancelled: false,
            steer_recovery: None,
            unflushed_pause: None,
            queue_dirty: true,
            pending_turn_mark: None,
            dispatch_idle: false,
            turn_switch_err: None,
            after_prompt_switch: None, out_of_turn_permissions: Vec::new(), close_after_turn: false, accept_all: false,
        };
        assert!(restore_unreused_sessions(acct_dirty, vec![sess_dirty], true));
        assert!(state().sessions[&key_dirty].returned.is_empty(), "dirty empty handed returned must not resurrect delivered cold draft");
        let disk_dirty = super::super::remember::load_remembered_in(&path_dirty, 1700);
        assert!(disk_dirty[0].returned.is_empty(), "dirty empty handed returned must flush clean empty list to disk");

        for k in [key_blk, key_run, key_cut, key_rq, key_dirty] {
            state().sessions.remove(&k);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Covers PR #448 review findings in `acp/handover.rs`:
    /// 2. Worker in a different process group (`set -m`) is captured via verified descendants before
    ///    closing pipes and killed; incomplete descendant verification withholds recovery.
    /// 3. Blocked session with an existing draft receiving a markless (`None`) or older `Done`
    ///    `HandedRecoveredQueue` with `dispatch_idle_priority = true` preserves the draft, moves
    ///    incoming queue prompts to `returned`, and never arms idle dispatch.
    /// 4. `hand_over_matching` preserves `own_group = true` from `rpc::Handed` even after the leader
    ///    already became an un-reaped zombie while a worker keeps stdout open.
    /// 5. Reattached legacy ungrouped adapter (`own_group = false`) whose worker outlives the leader
    ///    withholds automatic recovery with a persisted `TurnMark::Paused` block when stopped.
    /// 9. Stale idle adapter retirement closes pipes first so `dispose()` runs on stdin EOF (writing
    ///    an observable marker) before force-killing any survivors after `RETIRE_GRACE`.
    #[test]
    fn pr448_review_escaped_group_blocked_queue_zombie_own_group_ungrouped_reattach_and_graceful_stale_retire() {
        let dir = crate::store::test_dir("acp-handover-448-fixes");

        // 3. Blocked session with existing draft + markless / older-Done `HandedRecoveredQueue`
        // carrying `dispatch_idle_priority: true`.
        {
            let acct = "test-448-markless-block";
            let key = format!("antigravity:{acct}:s-blk");
            let path = dir.join("hosted-markless.json");
            let mut rec = super::super::Remembered::new(Harness::Antigravity, acct.into(), "s-blk".into(), "/w".into());
            rec.turn = Some(1000);
            super::super::remember_in(&path, rec).unwrap();
            let mut pre = super::super::remember::load_remembered_in(&path, 1100).remove(0).into_hosted(1100);
            pre.remembered_file = Some(path.clone());
            state().sessions.insert(key.clone(), pre);
            let sess = HandedSession {
                key: key.clone(),
                id: "s-blk".into(),
                cwd: "/w".into(),
                loaded: true,
                held: true,
                running: true,
                autonomous_busy: false, background_waiting: false,
                autonomous_at: 0,
                prompt_id: Some(1),
                since: 1000,
                note_seq: 1000,
                permissions: Vec::new(),
                queue: Vec::new(),
                queued_items: Vec::new(),
                priority_next: Vec::new(),
                priority_next_ids: Vec::new(),
                starting_prompt: None,
                returned: vec![QueuedMessage::new("draft-1", 1050, "Existing draft")],
                pending_model: None,
                pending_effort: None,
                pending_switch_order: (0, 0),
                text: String::new(),
                tool: None,
                error: None,
                options: Value::Null,
                no_model: None,
                remembered: true,
                remembered_file: Some(path.clone()),
                cut_off: None,
                not_cut_off: None,
                cancelled: false,
                steer_recovery: None,
                unflushed_pause: None,
                queue_dirty: false,
                dispatch_idle: false,
                pending_turn_mark: None,
                turn_switch_err: None,
            after_prompt_switch: None, out_of_turn_permissions: Vec::new(), close_after_turn: false, accept_all: false,
            };
            assert!(restore_unreused_sessions(acct, vec![sess], false));
            assert!(state().sessions[&key].unflushed_pause.is_none(), "block flushed to disk");
            assert!(state().sessions[&key].not_cut_off.is_some());

            // Markless snapshot with `dispatch_idle_priority: true`.
            let markless = HandedRecoveredQueue {
                key: key.clone(),
                account: acct.into(),
                id: "s-blk".into(),
                cwd: "/w".into(),
                queue: vec![queue::make_as("Carryover prompt".into(), Some(queue::QueueAuthor::User))],
                priority_next: Vec::new(),
                priority_next_ids: Vec::new(),
                returned: Vec::new(),
                clear_turn_began: None,
                pending_turn_mark: None,
                pending_model: None,
                pending_effort: None,
                dispatch_idle_priority: true,
                ..Default::default()
            };
            assert_eq!(take_over_recovered_queues_with(vec![markless], false), 1);
            {
                let h = &state().sessions[&key];
                assert_eq!(h.cut_off, None);
                assert!(h.not_cut_off.is_some());
                assert!(h.queue.is_empty() && h.priority_next.is_empty(), "blocked session must not restore runnable queue");
                let texts: Vec<&str> = h.returned.iter().map(|m| m.text.as_str()).collect();
                assert_eq!(texts, vec!["Existing draft", "Carryover prompt"], "existing draft must not be erased");
            }
            assert!(!has_active_idle_dispatch(&key), "blocked session must never schedule idle dispatch");

            // Older `TurnMark::Done` snapshot with `dispatch_idle_priority: true`.
            let older_done = HandedRecoveredQueue {
                key: key.clone(),
                account: acct.into(),
                id: "s-blk".into(),
                cwd: "/w".into(),
                queue: vec![queue::make_as("Older done prompt".into(), Some(queue::QueueAuthor::User))],
                priority_next: Vec::new(),
                priority_next_ids: Vec::new(),
                returned: Vec::new(),
                clear_turn_began: Some(900),
                pending_turn_mark: Some((900, TurnMark::Done)),
                pending_model: None,
                pending_effort: None,
                dispatch_idle_priority: true,
                ..Default::default()
            };
            assert_eq!(take_over_recovered_queues_with(vec![older_done], false), 1);
            {
                let h = &state().sessions[&key];
                assert_eq!(h.cut_off, None);
                assert!(h.not_cut_off.is_some());
                assert!(h.queue.is_empty() && h.priority_next.is_empty());
                let texts: Vec<&str> = h.returned.iter().map(|m| m.text.as_str()).collect();
                assert_eq!(texts, vec!["Existing draft", "Carryover prompt", "Older done prompt"]);
            }
            assert!(!has_active_idle_dispatch(&key));
            state().sessions.remove(&key);
        }

        if crate::os::procs::supports_pipe_handover() {
            // 2. Worker in a different process group (`set -m`) captured before closing pipes and killed;
            // incomplete descendant verification withholds recovery.
            {
                let acct = "test-448-escaped-pgrp";
                let key = format!("antigravity:{acct}:s-esc");
                let path = dir.join("hosted-esc.json");
                let mut rec = super::super::Remembered::new(Harness::Antigravity, acct.into(), "s-esc".into(), "/w".into());
                rec.turn = Some(1000);
                super::super::remember_in(&path, rec).unwrap();

                let wfile = dir.join("escaped-worker.pid");
                let mut cmd = Command::new(crate::procs::posix_tool("sh"));
                crate::os::procs::own_group(&mut cmd);
                cmd.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).args([
                    "-c",
                    &format!(
                        "if command -v setsid >/dev/null 2>&1; then setsid sleep 30 </dev/null >/dev/null 2>&1 & else set -m; sleep 30 </dev/null >/dev/null 2>&1 & fi; echo $! > '{}'; cat >/dev/null",
                        wfile.display()
                    ),
                ]);
                let child = cmd.spawn().unwrap();
                let pid = child.id();
                assert!(wait_until(Duration::from_secs(5), || {
                    std::fs::read_to_string(&wfile)
                        .ok()
                        .and_then(|s| s.trim().parse::<u32>().ok())
                        .is_some_and(|wp| crate::procs::pid_alive(wp) && crate::os::procs::group_of(wp).is_some_and(|g| g != pid))
                }));
                let wpid: u32 = std::fs::read_to_string(&wfile).unwrap().trim().parse().unwrap();
                assert_ne!(crate::os::procs::group_of(wpid), Some(pid), "worker must run in a different process group than leader");
                std::mem::forget(child);

                let handed = Handed {
                    account: acct.into(),
                    who: None,
                    packages: None,
                    told: Some(client_capabilities()),
                    pid,
                    own_group: true,
                    escaped_procs: Vec::new(),
                    verification_incomplete: false,
                    caps: Value::Null,
                    next_id: 2,
                    pending_ids: vec![1],
                    unread: Vec::new(),
                    sessions: vec![HandedSession {
                        key: key.clone(),
                        id: "s-esc".into(),
                        cwd: "/w".into(),
                        loaded: true,
                        held: true,
                        running: true,
                        autonomous_busy: false, background_waiting: false,
                        autonomous_at: 0,
                        prompt_id: Some(1),
                        since: 1000,
                        note_seq: 1000,
                        permissions: Vec::new(),
                        queue: Vec::new(),
                        queued_items: Vec::new(),
                        priority_next: Vec::new(),
                        priority_next_ids: Vec::new(),
                        starting_prompt: None,
                        returned: Vec::new(),
                        pending_model: None,
                        pending_effort: None,
                pending_switch_order: (0, 0),
                        text: String::new(),
                        tool: None,
                        error: None,
                        options: Value::Null,
                        no_model: None,
                        remembered: true,
                        remembered_file: Some(path.clone()),
                        cut_off: None,
                        not_cut_off: None,
                        cancelled: false,
                        steer_recovery: None,
                        unflushed_pause: None,
                        queue_dirty: false,
                        dispatch_idle: false,
                        pending_turn_mark: None,
                        turn_switch_err: None,
                        after_prompt_switch: None, out_of_turn_permissions: Vec::new(), close_after_turn: false, accept_all: false,
                    }],
                    stdin_fd: -1,
                    stdout_fd: -1,
                    watcher: 0,
                    lifeline_fd: -1,
                };
                assert_eq!(take_over(vec![handed]), 0);
                assert!(!crate::procs::pid_alive(wpid), "escaped worker {wpid} in another process group must be killed");
                assert_eq!(state().sessions[&key].cut_off, Some(1000));
                state().sessions.remove(&key);

                // Incomplete descendant verification must withhold recovery (`false`).
                let mut inc_cmd = Command::new(crate::procs::posix_tool("sh"));
                crate::os::procs::own_group(&mut inc_cmd);
                inc_cmd.args(["-c", "sleep 30"]);
                let inc_child = inc_cmd.spawn().unwrap();
                let inc_pid = inc_child.id();
                std::mem::forget(inc_child);
                let mut snap = snapshot_adapter_tree(inc_pid, true);
                snap.mark_incomplete();
                assert!(!terminate_unreattached(snap), "incomplete descendant verification must return false");
                assert!(!crate::procs::pid_alive(inc_pid));
            }

            // 4. `hand_over_matching` preserves `own_group = true` from `rpc::Handed` even when the
            // leader is already a zombie (macOS `getpgid` returns ESRCH) while a worker holds stdout.
            {
                let acct = "test-448-zombie-hand-over";
                let wfile = dir.join("zombie-ho-worker.pid");
                let ag = fake_adapter(acct, &format!("(sleep 30 </dev/null 2>/dev/null) & echo $! > '{}'; exit 0", wfile.display()));
                let leader_pid = ag.client.pid();
                assert!(wait_until(Duration::from_secs(5), || {
                    std::fs::read_to_string(&wfile).ok().and_then(|s| s.trim().parse::<u32>().ok()).is_some_and(crate::procs::pid_alive)
                }));
                let wpid: u32 = std::fs::read_to_string(&wfile).unwrap().trim().parse().unwrap();
                assert!(wait_until(Duration::from_secs(5), || crate::os::procs::is_zombie(leader_pid)));
                state().agents.insert(acct.into(), ag);

                let mut handed = hand_over_matching(|a| a == acct);
                assert_eq!(handed.len(), 1);
                let mut h = handed.remove(0);
                assert!(h.own_group, "hand_over_matching must carry own_group = true from rpc::Handed even after leader became a zombie");
                let snap = snapshot_adapter_tree(h.pid, h.own_group);
                assert!(snap.own_group());
                h.close_fds();
                assert!(terminate_unreattached(snap));
                assert!(!crate::procs::pid_alive(wpid));
                state().agents.remove(acct);
            }

            // 5. Reattached legacy ungrouped adapter (`own_group = false`) whose worker outlives the
            // leader must withhold automatic recovery with a persisted `TurnMark::Paused` block.
            {
                let acct = "test-448-ungrouped-reattach";
                let key = format!("antigravity:{acct}:s-ung");
                let path = dir.join("hosted-ung.json");
                let mut rec = super::super::Remembered::new(Harness::Antigravity, acct.into(), "s-ung".into(), "/w".into());
                rec.turn = Some(2000);
                super::super::remember_in(&path, rec).unwrap();

                let wfile = dir.join("ung-reattach-worker.pid");
                let mut cmd = Command::new(crate::procs::posix_tool("sh"));
                cmd.args([
                    "-c",
                    &format!(
                        "IFS= read -r _ || exit 0; ( (sleep 30 </dev/null >/dev/null 2>&1) & echo $! > '{0}.new' ); mv '{0}.new' '{0}'; while IFS= read -r _; do :; done",
                        wfile.display()
                    ),
                ]);
                let raw_client = crate::rpc::Client::spawn(cmd, crate::rpc::Stderr::Tail, crate::rpc::Wire::JsonRpc2, |_, _| {}).unwrap();
                let rpc_h = raw_client.hand_over().expect("ungrouped hand_over succeeds");
                assert!(!rpc_h.own_group);
                drop(raw_client);

                let handed = Handed {
                    account: acct.into(),
                    who: None,
                    packages: None,
                    told: Some(client_capabilities()),
                    pid: rpc_h.pid,
                    own_group: rpc_h.own_group,
                    escaped_procs: Vec::new(),
                    verification_incomplete: false,
                    caps: Value::Null,
                    next_id: 2,
                    pending_ids: vec![1],
                    unread: Vec::new(),
                    sessions: vec![HandedSession {
                        key: key.clone(),
                        id: "s-ung".into(),
                        cwd: "/w".into(),
                        loaded: true,
                        held: true,
                        running: true,
                        autonomous_busy: false, background_waiting: false,
                        autonomous_at: 0,
                        prompt_id: Some(1),
                        since: 2000,
                        note_seq: 2000,
                        permissions: Vec::new(),
                        queue: Vec::new(),
                        queued_items: Vec::new(),
                        priority_next: Vec::new(),
                        priority_next_ids: Vec::new(),
                        starting_prompt: None,
                        returned: Vec::new(),
                        pending_model: None,
                        pending_effort: None,
                pending_switch_order: (0, 0),
                        text: String::new(),
                        tool: None,
                        error: None,
                        options: Value::Null,
                        no_model: None,
                        remembered: true,
                        remembered_file: Some(path.clone()),
                        cut_off: None,
                        not_cut_off: None,
                        cancelled: false,
                        steer_recovery: None,
                        unflushed_pause: None,
                        queue_dirty: false,
                        dispatch_idle: false,
                        pending_turn_mark: None,
                        turn_switch_err: None,
                        after_prompt_switch: None, out_of_turn_permissions: Vec::new(), close_after_turn: false, accept_all: false,
                    }],
                    stdin_fd: rpc_h.stdin_fd,
                    stdout_fd: rpc_h.stdout_fd,
                    watcher: rpc_h.watcher,
                    lifeline_fd: rpc_h.lifeline_fd,
                };
                assert_eq!(take_over(vec![handed]), 1);
                let ag = state().agents[acct].clone();
                assert!(!ag.client.workers_verified());

                // Spawn the worker AFTER `take_over` so `pre_snap` cannot already track it, then
                // break the reattached ungrouped adapter by killing only its leader while its worker lives.
                // The shell that starts the worker has gone by the time its pid is written, so it's
                // nobody's child: macOS closes a dying leader's pipes before it hands its children to
                // launchd, and a worker still the leader's when its output ends is found and killed.
                ag.client.notify("spawn-worker", Value::Null).expect("notify reattached ungrouped adapter");
                assert!(wait_until(Duration::from_secs(5), || {
                    std::fs::read_to_string(&wfile).ok().and_then(|s| s.trim().parse::<u32>().ok()).is_some_and(crate::procs::pid_alive)
                }));
                let wpid: u32 = std::fs::read_to_string(&wfile).unwrap().trim().parse().unwrap();
                let _ = crate::os::procs::signal(rpc_h.pid, crate::os::procs::Signal::Kill);
                assert!(wait_until(Duration::from_secs(5), || {
                    let st = state();
                    !st.agents.contains_key(acct)
                        && st.sessions.get(&key).is_some_and(|h| !h.running && h.unflushed_pause.is_none())
                }));
                assert!(crate::procs::pid_alive(wpid), "worker outlived the ungrouped leader");
                {
                    let h = &state().sessions[&key];
                    assert_eq!(h.cut_off, None, "unverified ungrouped stop must NOT set cut_off for automatic recovery");
                    assert!(h.not_cut_off.is_some(), "unverified ungrouped stop must record recovery block");
                    assert!(h.error.as_deref().is_some_and(|e| e.contains("still running")));
                }
                let disk = super::super::remember::load_remembered_in(&path, 2500);
                assert_eq!(disk[0].turn, None, "disk must clear turn to prevent cold auto-recovery");
                assert!(disk[0].paused_turn.is_some(), "disk must persist recovery block");
                let _ = crate::os::procs::signal(wpid, crate::os::procs::Signal::Kill);
                state().sessions.remove(&key);
            }

            // 9. Stale idle adapter retirement in `take_over` closes pipes FIRST so EOF cleanup
            // (`dispose()`) runs before any forced kill; hung adapters are still killed after grace.
            {
                let acct = "test-448-stale-dispose";
                let disposed_file = dir.join("disposed.txt");
                let ag = fake_adapter(acct, &format!("cat >/dev/null; printf disposed > '{}'; exit 0", disposed_file.display()));
                let pid = ag.client.pid();
                let rpc_h = ag.client.hand_over().expect("hand_over succeeds");
                drop(ag);
                let stale = Handed {
                    account: acct.into(),
                    who: None,
                    packages: None,
                    told: Some(json!({ "old": true })),
                    pid: rpc_h.pid,
                    own_group: rpc_h.own_group,
                    escaped_procs: Vec::new(),
                    verification_incomplete: false,
                    caps: Value::Null,
                    next_id: rpc_h.next_id,
                    pending_ids: Vec::new(),
                    unread: rpc_h.unread,
                    sessions: Vec::new(),
                    stdin_fd: rpc_h.stdin_fd,
                    stdout_fd: rpc_h.stdout_fd,
                    watcher: rpc_h.watcher,
                    lifeline_fd: rpc_h.lifeline_fd,
                };
                assert_eq!(take_over(vec![stale]), 0);
                assert_eq!(std::fs::read_to_string(&disposed_file).ok().as_deref(), Some("disposed"), "stale idle adapter must receive stdin EOF and run dispose() before SIGKILL");
                assert!(!crate::procs::pid_alive(pid));

                // A stale idle adapter that ignores EOF is force-killed once grace expires.
                let mut hung_cmd = Command::new(crate::procs::posix_tool("sh"));
                crate::os::procs::own_group(&mut hung_cmd);
                hung_cmd.args(["-c", "sleep 30"]);
                let hung_child = hung_cmd.spawn().unwrap();
                let hung_pid = hung_child.id();
                std::mem::forget(hung_child);
                let snap = snapshot_adapter_tree(hung_pid, true);
                assert!(retire_unreattached_gracefully(snap, Duration::from_millis(80)));
                assert!(!crate::procs::pid_alive(hung_pid));
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Regression tests for PR #451 review findings:
    /// 4. `persist_turn_end` routes `TurnMark::Paused` through checked write even when queue is empty,
    ///    keeping `unflushed_pause` intact when disk write fails.
    /// 5. `run_turn_loop` aborts and verifies a closed adapter before publishing `cut_off`, withholding
    ///    auto-recovery if `abort()` times out.
    /// 6. `any_running()` stays true while a post-timeout adapter is still unterminated, and
    ///    `hand_over_with` carries pending cleanup across `exec` with an unreattached `Handed` entry
    ///    and an unverified recovery block.
    /// 11. Stale idle retirement closes stdin first and drains stdout during grace so final
    ///     notifications written during `dispose()` never trigger `EPIPE`/`SIGPIPE`.
    /// 12. Multiple stale idle adapters retire concurrently under one shared grace deadline while
    ///     healthy adapters reattach immediately.
    #[test]
    fn pr451_review() {
        let dir = crate::store::test_dir("acp-pr451-review");

        // 4. `persist_turn_end` with empty queue + failed disk write preserves `unflushed_pause`.
        {
            let bad_path = dir.join("unwritable-hosted-dir");
            std::fs::create_dir_all(&bad_path).unwrap();
            let key = "test-451-empty-queue-pause".to_string();
            {
                let mut st = state();
                let mut h = Hosted {
                    account: "test-451-f4".into(),
                    id: "s-f4".into(),
                    cwd: "/w".into(),
                    since: 1000,
                    note_seq: 1000,
                    remembered: true,
                    remembered_file: Some(bad_path.clone()),
                    ..Default::default()
                };
                let (bid, bat) = apply_recovery_block(&mut h, 1500);
                assert_eq!(h.unflushed_pause, Some((bid, bat)));
                st.sessions.insert(key.clone(), h);
                drop(st);
                let sync = super::super::remember::lock_turn_sync();
                super::super::remember::persist_turn_end(&sync, &key, false, false, true, Some(bid), bat);
                assert_eq!(state().sessions[&key].unflushed_pause, Some((bid, bat)), "failed write with empty queue must preserve unflushed_pause");
                assert!(super::super::remember::has_unflushed_queue(&key), "failed pause write must be tracked in UNFLUSHED_QUEUES");
            }
            super::super::remember::clear_unflushed_queue(&key);
            state().sessions.remove(&key);
        }

        if crate::os::procs::supports_pipe_handover() {
            // 5. `run_turn_loop` does not publish `cut_off` when `abort()` times out on a closed
            // adapter whose worker/process is still alive, and when `abort()` succeeds the worker
            // is already terminated before `cut_off` becomes visible.
            {
                let acct = "test-451-cut-before-verify";
                let key = format!("{acct}:s-cut");
                let path = dir.join("hosted-f5.json");
                // Spawn grouped directly with a no-op reader callback so `run_turn_loop` itself
                // drives the single `abort()` call and deterministically hits `fail_next_abort()`.
                let cmd = super::super::tests::stand_in_sh(
                    "while IFS= read -r line; do case \"$line\" in *'\"method\":\"session/prompt\"'*) exec 1>&-; sleep 30 ;; esac; done",
                );
                let client = rpc::Client::spawn_grouped(cmd, rpc::Stderr::Tail, rpc::Wire::JsonRpc2, |_, _| {}).unwrap();
                let ag = Arc::new(Agent {
                    account: acct.into(),
                    who: None,
                    packages: None,
                    told: Some(client_capabilities()),
                    client,
                    caps: Mutex::new(Value::Null),
                    leases: std::sync::atomic::AtomicUsize::new(0),
                });
                let pid = ag.client.pid();
                let claim = Claim::already_sent();
                let (req_id, rx) = ag.client.start_request_if("session/prompt", json!({"sessionId": "s-cut"}), None, || true).unwrap().unwrap();
                {
                    let mut st = state();
                    st.agents.insert(acct.into(), ag.clone());
                    st.sessions.insert(
                        key.clone(),
                        Hosted {
                            account: acct.into(),
                            id: "s-cut".into(),
                            cwd: "/w".into(),
                            loaded: true,
                            held: true,
                            running: true,
                            turn: Some(claim.clone()),
                            prompt_id: Some(req_id),
                            since: 2000,
                            note_seq: 2000,
                            remembered: true,
                            remembered_file: Some(path.clone()),
                            ..Default::default()
                        },
                    );
                }
                super::super::remember::note_turn(&key, 2000, TurnMark::Active);
                // Hold `rpc-reaper` until after we assert the unverified state so `watch_stopped`'s
                // background reaper cannot race ahead of `run_turn_loop`'s check.
                ag.client.set_hold_reaper(true);
                ag.client.fail_next_abort();
                resume_turn(ag.clone(), key.clone(), claim, req_id, rx, 2000, None);
                assert!(wait_until(Duration::from_secs(5), || state().sessions.get(&key).is_some_and(|h| !h.running)));
                {
                    let st = state();
                    let h = &st.sessions[&key];
                    assert_eq!(h.cut_off, None, "run_turn_loop must NOT publish cut_off while abort() failed / worker unverified");
                    assert!(h.not_cut_off.is_some(), "unverified cut must record recovery block");
                    assert!(h.error.as_deref().is_some_and(|e| e.contains("still running")));
                }
                // Release the gated reaper and verify it cleans up and reaps the adapter.
                ag.client.set_hold_reaper(false);
                assert!(wait_until(Duration::from_secs(5), || ag.client.is_terminated() && !crate::procs::pid_alive(pid)));
                state().agents.remove(acct);
                state().sessions.remove(&key);
            }

            // 6. Lingering post-timeout adapter keeps `any_running() == true` and is carried across
            // `hand_over_with` -> `take_over` so the next server kills and reaps it while active
            // turns receive an unverified recovery block.
            {
                let acct = "test-451-pending-cleanup";
                let key = format!("{acct}:s-ling");
                let path = dir.join("hosted-f6.json");
                // Spawn grouped with a no-op reader callback so `stopped()` cannot race and
                // consume `fail_next_abort()` or detach `acct` before `hand_over_with` runs.
                let cmd = super::super::tests::stand_in_sh("exec 1>&-; sleep 30");
                let client = rpc::Client::spawn_grouped(cmd, rpc::Stderr::Tail, rpc::Wire::JsonRpc2, |_, _| {}).unwrap();
                let ag = Arc::new(Agent {
                    account: acct.into(),
                    who: None,
                    packages: None,
                    told: Some(client_capabilities()),
                    client,
                    caps: Mutex::new(Value::Null),
                    leases: std::sync::atomic::AtomicUsize::new(0),
                });
                let pid = ag.client.pid();
                let claim = Claim::already_sent();
                {
                    let mut st = state();
                    st.agents.insert(acct.into(), ag.clone());
                    st.sessions.insert(
                        key.clone(),
                        Hosted {
                            account: acct.into(),
                            id: "s-ling".into(),
                            cwd: "/w".into(),
                            loaded: true,
                            held: true,
                            running: true,
                            turn: Some(claim),
                            prompt_id: Some(1),
                            since: 3000,
                            note_seq: 3000,
                            remembered: true,
                            remembered_file: Some(path.clone()),
                            ..Default::default()
                        },
                    );
                }
                // Wait for stdout EOF (`is_closed()`), having armed `fail_next_abort()` so the
                // adapter stays in `st.agents` with `is_closed() == true` and `is_terminated() == false`.
                ag.client.fail_next_abort();
                assert!(!ag.client.abort());
                assert!(ag.client.is_closed());
                assert!(!ag.client.is_terminated());
                assert!(any_running(), "any_running() must report true while a closed adapter is still unterminated");
                // Arm `fail_next_abort()` once more so `hand_over_with`'s 1s drain hands the live
                // PID across `exec` as an unreattached `Handed` entry.
                ag.client.fail_next_abort();
                let (handed, _recovered) = hand_over_with(|a| a == acct);
                assert_eq!(handed.len(), 1, "lingering post-timeout adapter must be carried across exec");
                assert_eq!(handed[0].pid, pid);
                assert!(handed[0].own_group);
                assert_eq!(handed[0].stdin_fd, -1);
                assert_eq!(handed[0].stdout_fd, -1);
                assert!(!state().agents.contains_key(acct), "old server detached the lingering adapter");
                {
                    let h = &state().sessions[&key];
                    assert_eq!(h.cut_off, None, "lingering handover detach must withhold auto-recovery");
                    assert!(h.not_cut_off.is_some());
                }
                assert!(crate::procs::pid_alive(pid), "disarm_for_handover left cleanup to the next server");
                assert_eq!(take_over(handed), 0);
                assert!(!crate::procs::pid_alive(pid), "next server's take_over killed and reaped the carried adapter");
                state().sessions.remove(&key);
            }

            // 11 & 12. Stale idle retirement keeps draining stdout during grace (no EPIPE/SIGPIPE)
            // and retires multiple stale adapters concurrently under one shared deadline while
            // reattaching healthy adapters immediately.
            {
                let acct1 = "test-451-retire-1";
                let acct2 = "test-451-retire-2";
                let acct_ok = "test-451-healthy";
                let f1 = dir.join("retire1.txt");
                let f2 = dir.join("retire2.txt");
                // Adapter 1: on stdin EOF, writes a JSON-RPC notification to stdout (must not fail
                // with EPIPE/SIGPIPE!), then waits for Adapter 2's EOF marker `f2` before writing `f1`.
                // This proves BOTH adapters receive stdin EOF concurrently under one shared deadline.
                let ag1 = fake_adapter(
                    acct1,
                    &format!(
                        "cat >/dev/null; printf '{{\"jsonrpc\":\"2.0\",\"method\":\"session/update\",\"params\":{{}}}}\\n' && while [ ! -f '{}' ]; do sleep 0.02; done && printf both > '{}'; exit 0",
                        f2.display(),
                        f1.display()
                    ),
                );
                let ag2 = fake_adapter(
                    acct2,
                    &format!(
                        "cat >/dev/null; printf '{{\"jsonrpc\":\"2.0\",\"method\":\"session/update\",\"params\":{{}}}}\\n' && printf got2 > '{}'; exit 0",
                        f2.display()
                    ),
                );
                let ag_ok = fake_adapter(acct_ok, "cat >/dev/null");
                let (pid1, pid2, pid_ok) = (ag1.client.pid(), ag2.client.pid(), ag_ok.client.pid());
                let (h1, h2, h_ok) = (ag1.client.hand_over().unwrap(), ag2.client.hand_over().unwrap(), ag_ok.client.hand_over().unwrap());
                drop((ag1, ag2, ag_ok));
                let mk = |acct: &str, h: rpc::Handed, told: Option<Value>| Handed {
                    account: acct.into(),
                    who: None,
                    packages: None,
                    told,
                    pid: h.pid,
                    own_group: h.own_group,
                    escaped_procs: Vec::new(),
                    verification_incomplete: false,
                    caps: Value::Null,
                    next_id: h.next_id,
                    pending_ids: Vec::new(),
                    unread: h.unread,
                    sessions: Vec::new(),
                    stdin_fd: h.stdin_fd,
                    stdout_fd: h.stdout_fd,
                    watcher: h.watcher,
                    lifeline_fd: h.lifeline_fd,
                };
                let batch = vec![
                    mk(acct1, h1, Some(json!({"old": 1}))),
                    mk(acct2, h2, Some(json!({"old": 2}))),
                    mk(acct_ok, h_ok, Some(client_capabilities())),
                ];
                assert_eq!(take_over_with_grace(batch, false, Duration::from_secs(3)), 1, "healthy adapter reattached");
                assert_eq!(std::fs::read_to_string(&f2).ok().as_deref(), Some("got2"), "adapter 2 wrote stdout notification and disposal marker without EPIPE");
                assert_eq!(std::fs::read_to_string(&f1).ok().as_deref(), Some("both"), "adapter 1 received EOF concurrently with adapter 2 and saw its marker");
                assert!(!crate::procs::pid_alive(pid1));
                assert!(!crate::procs::pid_alive(pid2));
                assert!(crate::procs::pid_alive(pid_ok), "healthy adapter stayed alive");
                if let Some(ag) = state().agents.remove(acct_ok) {
                    let _ = ag.client.abort();
                }
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Regression tests for PR #458 review findings:
    /// - Queued automated review + pending model switch on an unwritable skipped adapter are
    ///   snapshotted under `TURN_SYNC` BEFORE `let_go` detaches the adapter and survive handover once.
    /// - Disarming a lingering adapter transfers captured escaped descendant identities and
    ///   incomplete-verification state so the next server kills escaped workers even when the leader
    ///   is already a zombie.
    /// - Timed-out `ChildTree` cleanups in the orphan reaper keep `any_running() == true` and carry
    ///   across two consecutive upgrades without losing worker identities.
    /// - Multiple hung unreattached survivors are signaled together and share one termination deadline.
    #[test]
    fn pr458_review() {
        let dir = crate::store::test_dir("acp-pr458-review");

        if crate::os::procs::supports_pipe_handover() {
            // 1. Unwritable skipped adapter with idle queued review + pending model switch:
            // snapshot must capture both BEFORE `let_go` drains queued prompts and clears switches.
            {
                let acct = "test-458-unwritable-idle-snap";
                let key = format!("{acct}:s-idle");
                let hosted_path = dir.join("hosted-idle.json");
                let rem = super::super::Remembered::new(Harness::Claude, acct.into(), "s-idle".into(), "/w".into());
                super::super::remember_in(&hosted_path, rem).unwrap();

                let cmd = super::super::tests::stand_in_sh("exec 1>&-; sleep 30");
                let client = rpc::Client::spawn_grouped(cmd, rpc::Stderr::Tail, rpc::Wire::JsonRpc2, |_, _| {}).unwrap();
                let ag = Arc::new(Agent {
                    account: acct.into(),
                    who: None,
                    packages: None,
                    told: Some(client_capabilities()),
                    client,
                    caps: Mutex::new(Value::Null),
                    leases: std::sync::atomic::AtomicUsize::new(0),
                });
                assert!(wait_until(Duration::from_secs(5), || ag.client.is_closed()));
                let mut h = Hosted {
                    account: acct.into(),
                    id: "s-idle".into(),
                    cwd: "/w".into(),
                    loaded: true,
                    held: true,
                    running: false,
                    since: 1000,
                    note_seq: 1000,
                    pending_model: Some("claude-opus-4-6".into()),
                    remembered: true,
                    remembered_file: Some(hosted_path.clone()),
                    ..Default::default()
                };
                let review = queue::enqueue(&mut h, crate::acp::by_codealong("Automated PR review on unwritable adapter"), Some(super::super::QueueAuthor::Codealong));
                {
                    let mut st = state();
                    st.agents.insert(acct.into(), ag.clone());
                    st.sessions.insert(key.clone(), h);
                }

                let (_handed, recovered) = hand_over_with(|a| a == acct);
                assert_eq!(recovered.len(), 1, "idle review + model switch on unwritable adapter must survive in recovered");
                assert_eq!(recovered[0].key, key);
                assert_eq!(recovered[0].pending_model.as_deref(), Some("claude-opus-4-6"));
                assert_eq!(recovered[0].queue.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![review.id.as_str()]);
                assert!(recovered[0].dispatch_idle_priority);

                // Takeover restores the review + pending model switch once without duplicating.
                state().sessions.remove(&key);
                let cold = super::super::remember::load_remembered_in(&hosted_path, 2000).remove(0).into_hosted(2000);
                state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold });
                assert_eq!(take_over_recovered_queues_with(recovered, false), 1);
                {
                    let h = &state().sessions[&key];
                    assert_eq!(h.pending_model.as_deref(), Some("claude-opus-4-6"));
                    assert_eq!(h.queue.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![review.id.as_str()]);
                }
                super::super::remember::clear_unflushed_queue(&key);
                state().sessions.remove(&key);
            }

            // 2. Disarming a lingering adapter whose leader is already a zombie transfers captured
            // escaped out-of-group worker identities across `exec` so the next server kills them.
            {
                let acct = "test-458-disarm-escaped";
                let wfile = dir.join("escaped-worker.pid");
                let script = format!(
                    "if command -v setsid >/dev/null 2>&1; then setsid sleep 30 </dev/null >/dev/null 2>&1 & else set -m; sleep 30 </dev/null >/dev/null 2>&1 & fi; echo $! > '{}'; exec 1>&-; sleep 30",
                    wfile.display()
                );
                let cmd = super::super::tests::stand_in_sh(&script);
                let client = rpc::Client::spawn_grouped(cmd, rpc::Stderr::Tail, rpc::Wire::JsonRpc2, |_, _| {}).unwrap();
                let ag = Arc::new(Agent {
                    account: acct.into(),
                    who: None,
                    packages: None,
                    told: Some(client_capabilities()),
                    client,
                    caps: Mutex::new(Value::Null),
                    leases: std::sync::atomic::AtomicUsize::new(0),
                });
                let pid = ag.client.pid();
                assert!(wait_until(Duration::from_secs(5), || {
                    std::fs::read_to_string(&wfile)
                        .ok()
                        .and_then(|s| s.trim().parse::<u32>().ok())
                        .is_some_and(|w| crate::procs::pid_alive(w) && crate::os::procs::group_of(w) != Some(pid))
                }));
                let wpid: u32 = std::fs::read_to_string(&wfile).unwrap().trim().parse().unwrap();
                assert!(wait_until(Duration::from_secs(5), || ag.client.is_closed()));
                state().agents.insert(acct.into(), ag.clone());

                // First `abort()` captures the escaped worker while the leader is live, then times out.
                ag.client.fail_next_abort();
                assert!(!ag.client.abort());
                // Kill ONLY the leader so it becomes a zombie (children reparented to init);
                // a fresh `snapshot_descendants(pid)` on the next server could no longer find `wpid`.
                let _ = crate::os::procs::signal(pid, crate::os::procs::Signal::Kill);
                assert!(wait_until(Duration::from_secs(5), || crate::os::procs::is_zombie(pid)));
                assert!(crate::procs::pid_alive(wpid));

                // Second `abort()` inside `hand_over_with` times out -> `disarm_for_handover()`
                // must export `escaped_procs` containing `wpid` into `Handed`.
                ag.client.fail_next_abort();
                let (handed, _) = hand_over_with(|a| a == acct);
                assert_eq!(handed.len(), 1);
                assert!(handed[0].escaped_procs.iter().any(|&(p, _)| p == wpid), "Handed must carry captured escaped worker {wpid}: {:?}", handed[0].escaped_procs);

                // Next server's `take_over` kills `wpid` using the carried `escaped_procs` and reaps `pid`.
                assert_eq!(take_over(handed), 0);
                assert!(!crate::procs::pid_alive(wpid), "next server must kill carried escaped worker {wpid}");
                assert!(!crate::procs::pid_alive(pid), "next server must reap leader {pid}");
            }

            // 3. Shared-deadline `terminate_all_within` runs real `kill_tree` on BOTH held trees up
            // front BEFORE the shared deadline expires, enqueues BOTH into `orphan_reapers()` on
            // the single deadline timeout, keeps `any_running() == true`, and carries BOTH across
            // consecutive upgrades.
            {
                let acct1 = "test-458-orphan-1";
                let acct2 = "test-458-orphan-2";
                let mut cmd1 = Command::new(crate::procs::posix_tool("sh"));
                crate::os::procs::own_group(&mut cmd1);
                cmd1.args(["-c", "sleep 30"]);
                let child1 = cmd1.spawn().unwrap();
                let pid1 = child1.id();
                std::mem::forget(child1);

                let mut cmd2 = Command::new(crate::procs::posix_tool("sh"));
                crate::os::procs::own_group(&mut cmd2);
                cmd2.args(["-c", "sleep 30"]);
                let child2 = cmd2.spawn().unwrap();
                let pid2 = child2.id();
                std::mem::forget(child2);

                let hold = Arc::new(std::sync::atomic::AtomicBool::new(true));
                let trace = Arc::new(Mutex::new(Vec::new()));
                let ct1 = crate::procs::ChildTree::snapshot(pid1, true).with_label(acct1).with_reap_gate(hold.clone(), trace.clone());
                let ct2 = crate::procs::ChildTree::snapshot(pid2, true).with_label(acct2).with_reap_gate(hold.clone(), trace.clone());

                // Hold the background orphan reaper for these labels so both timed-out trees stay
                // queued for the consecutive upgrade check below.
                crate::procs::set_hold_orphan_reaper_for(acct1, true);
                crate::procs::set_hold_orphan_reaper_for(acct2, true);
                let results = crate::procs::ChildTree::terminate_all_within(vec![ct1, ct2], Duration::from_millis(60));
                assert_eq!(
                    *trace.lock().unwrap(),
                    vec![format!("signal:{acct1}"), format!("signal:{acct2}"), format!("timeout:{acct1}"), format!("timeout:{acct2}")],
                    "both trees must run real kill_tree up front before either times out on the shared deadline"
                );
                assert_eq!(
                    results,
                    vec![crate::procs::CleanupOutcome::Pending, crate::procs::CleanupOutcome::Pending],
                    "held trees must time out together on the single shared deadline"
                );
                assert!(
                    wait_until(Duration::from_secs(2), || crate::os::procs::is_zombie(pid1) && crate::os::procs::is_zombie(pid2)),
                    "real kill_tree must have terminated both children while reaping was held"
                );
                assert!(any_running(), "timed-out orphan reapers must keep any_running() == true");
                assert!(crate::procs::has_pending_orphan_for(acct1));
                assert!(crate::procs::has_pending_orphan_for(acct2));

                // Consecutive upgrade exports BOTH timed-out trees from the real orphan queue.
                let (carried, _) = hand_over_with(|a| a == acct1 || a == acct2);
                crate::procs::set_hold_orphan_reaper_for(acct1, false);
                crate::procs::set_hold_orphan_reaper_for(acct2, false);
                assert_eq!(carried.len(), 2, "second consecutive upgrade must carry both timed-out trees");
                let carried_pids: HashSet<u32> = carried.iter().map(|h| h.pid).collect();
                assert_eq!(carried_pids, HashSet::from([pid1, pid2]));
                assert_eq!(take_over(carried), 0);
                assert!(!crate::procs::pid_alive(pid1), "next server's take_over must kill and reap carried tree 1");
                assert!(!crate::procs::pid_alive(pid2), "next server's take_over must kill and reap carried tree 2");
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Regression tests for PR #466 review findings:
    /// - Already-dirty running session on an unwritable skipped adapter does NOT replay stale
    ///   pre-detach queue state whether `persist_let_go` succeeds or fails.
    /// - `complete_stopped` yields while `hand_over_with` owns an account, so concurrent EOF /
    ///   reaper callbacks cannot wipe queued reviews or pending switches before the handover snapshot.
    /// - When a disarmed skipped adapter's cleanup returns `ok == false` during `take_over`,
    ///   `take_over_recovered_queues_with` withholds automatic idle dispatch so no replacement
    ///   adapter starts while the old worker may still be alive.
    #[test]
    fn pr466_review() {
        let dir = crate::store::test_dir("acp-pr466-review");

        if crate::os::procs::supports_pipe_handover() {
            // 1a. Dirty running session on unwritable skipped adapter + `persist_let_go` SUCCEEDS:
            // `let_go` moves the queued user message into `returned` and flushes disk; `recovered`
            // must NOT replay the stale pre-detach runnable queue.
            {
                let acct = "test-466-dirty-run-ok";
                let key = format!("claude:{acct}:s-run-ok");
                let hosted_path = dir.join("hosted-run-ok.json");
                let rem = super::super::Remembered::new(Harness::Claude, acct.into(), "s-run-ok".into(), "/w".into());
                super::super::remember_in(&hosted_path, rem).unwrap();

                let cmd = super::super::tests::stand_in_sh("exec 1>&-; sleep 30");
                let client = rpc::Client::spawn_grouped(cmd, rpc::Stderr::Tail, rpc::Wire::JsonRpc2, |_, _| {}).unwrap();
                let ag = Arc::new(Agent {
                    account: acct.into(),
                    who: None,
                    packages: None,
                    told: Some(client_capabilities()),
                    client,
                    caps: Mutex::new(Value::Null),
                    leases: std::sync::atomic::AtomicUsize::new(0),
                });
                assert!(wait_until(Duration::from_secs(5), || ag.client.is_closed()));
                let claim = Claim::already_sent();
                let mut h = Hosted {
                    account: acct.into(),
                    id: "s-run-ok".into(),
                    cwd: "/w".into(),
                    loaded: true,
                    held: true,
                    running: true,
                    turn: Some(claim),
                    prompt_id: Some(1),
                    since: 1000,
                    note_seq: 1000,
                    remembered: true,
                    remembered_file: Some(hosted_path.clone()),
                    ..Default::default()
                };
                let user_msg = queue::enqueue(&mut h, "Queued user follow-up".into(), Some(super::super::QueueAuthor::User));
                {
                    let mut st = state();
                    st.agents.insert(acct.into(), ag.clone());
                    st.sessions.insert(key.clone(), h);
                }
                // Record a pre-detach dirty entry in `UNFLUSHED_QUEUES` holding the runnable queue.
                super::super::remember::record_unflushed_queue(HandedRecoveredQueue {
                    key: key.clone(),
                    account: acct.into(),
                    id: "s-run-ok".into(),
                    cwd: "/w".into(),
                    queue: vec![user_msg.clone().into()],
                    priority_next: Vec::new(),
                    priority_next_ids: Vec::new(),
                    returned: Vec::new(),
                    pending_model: None,
                    pending_effort: None,
                    after_prompt_model_id: None,
                    after_prompt_effort_id: None,
                    after_prompt_model: None,
                    after_prompt_effort: None,
                    fallback_model: None,
                    fallback_effort: None,
                    turn_switch_err: None,
                    clear_turn_began: None,
                    pending_turn_mark: None,
                    dispatch_idle_priority: false,
                    queue_dirty: false,
                    ..Default::default()
                });

                let (_handed, recovered) = hand_over_with(|a| a == acct);
                assert!(recovered.is_empty(), "successful persist_let_go must clear dirty running entry instead of replaying stale runnable queue: {recovered:?}");
                let disk = super::super::remember::load_remembered_in(&hosted_path, 2000);
                assert!(disk[0].queue.is_empty());
                assert_eq!(disk[0].returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["Queued user follow-up"]);
                state().sessions.remove(&key);
            }

            // 1b. Dirty running session on unwritable skipped adapter + `persist_let_go` FAILS:
            // `recovered` must reflect the FINAL post-`let_go` state (draft in `returned`, empty
            // runnable `queue`), NOT the stale pre-detach runnable queue.
            {
                let acct = "test-466-dirty-run-fail";
                let key = format!("{acct}:s-run-fail");
                let bad_path = dir.join("unwritable-run-fail-dir");
                std::fs::create_dir_all(&bad_path).unwrap();

                let cmd = super::super::tests::stand_in_sh("exec 1>&-; sleep 30");
                let client = rpc::Client::spawn_grouped(cmd, rpc::Stderr::Tail, rpc::Wire::JsonRpc2, |_, _| {}).unwrap();
                let ag = Arc::new(Agent {
                    account: acct.into(),
                    who: None,
                    packages: None,
                    told: Some(client_capabilities()),
                    client,
                    caps: Mutex::new(Value::Null),
                    leases: std::sync::atomic::AtomicUsize::new(0),
                });
                assert!(wait_until(Duration::from_secs(5), || ag.client.is_closed()));
                let claim = Claim::already_sent();
                let mut h = Hosted {
                    account: acct.into(),
                    id: "s-run-fail".into(),
                    cwd: "/w".into(),
                    loaded: true,
                    held: true,
                    running: true,
                    turn: Some(claim),
                    prompt_id: Some(1),
                    since: 1000,
                    note_seq: 1000,
                    remembered: true,
                    remembered_file: Some(bad_path.clone()),
                    ..Default::default()
                };
                let user_msg = queue::enqueue(&mut h, "Draft moved on let_go".into(), Some(super::super::QueueAuthor::User));
                {
                    let mut st = state();
                    st.agents.insert(acct.into(), ag.clone());
                    st.sessions.insert(key.clone(), h);
                }
                super::super::remember::record_unflushed_queue(HandedRecoveredQueue {
                    key: key.clone(),
                    account: acct.into(),
                    id: "s-run-fail".into(),
                    cwd: "/w".into(),
                    queue: vec![user_msg.clone().into()],
                    priority_next: Vec::new(),
                    priority_next_ids: Vec::new(),
                    returned: Vec::new(),
                    pending_model: None,
                    pending_effort: None,
                    after_prompt_model_id: None,
                    after_prompt_effort_id: None,
                    after_prompt_model: None,
                    after_prompt_effort: None,
                    fallback_model: None,
                    fallback_effort: None,
                    turn_switch_err: None,
                    clear_turn_began: None,
                    pending_turn_mark: None,
                    dispatch_idle_priority: false,
                    queue_dirty: false,
                    ..Default::default()
                });

                let (_handed, recovered) = hand_over_with(|a| a == acct);
                assert_eq!(recovered.len(), 1);
                assert!(recovered[0].queue.is_empty(), "failed persist_let_go must carry empty runnable queue after let_go moved draft to returned");
                assert_eq!(recovered[0].returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["Draft moved on let_go"]);
                super::super::remember::clear_unflushed_queue(&key);
                state().sessions.remove(&key);
            }

            // 2. Concurrent `complete_stopped` during handover yields instead of wiping idle queued
            // review + pending model switch before `hand_over_with` snapshots them.
            {
                let acct = "test-466-eof-race";
                let key = format!("{acct}:s-race");
                let cmd = super::super::tests::stand_in_sh("exec 1>&-; sleep 30");
                let client = rpc::Client::spawn_grouped(cmd, rpc::Stderr::Tail, rpc::Wire::JsonRpc2, |_, _| {}).unwrap();
                let ag = Arc::new(Agent {
                    account: acct.into(),
                    who: None,
                    packages: None,
                    told: Some(client_capabilities()),
                    client,
                    caps: Mutex::new(Value::Null),
                    leases: std::sync::atomic::AtomicUsize::new(0),
                });
                assert!(wait_until(Duration::from_secs(5), || ag.client.is_closed()));
                let mut h = Hosted {
                    account: acct.into(),
                    id: "s-race".into(),
                    cwd: "/w".into(),
                    loaded: true,
                    held: true,
                    running: false,
                    since: 1000,
                    note_seq: 1000,
                    pending_model: Some("claude-opus-4-6".into()),
                    ..Default::default()
                };
                let review = queue::enqueue(&mut h, crate::acp::by_codealong("Review during EOF handover race"), Some(super::super::QueueAuthor::Codealong));
                {
                    let mut st = state();
                    st.agents.insert(acct.into(), ag.clone());
                    st.sessions.insert(key.clone(), h);
                }
                let _ho = enter_handing_over_account_for_test(acct);
                super::super::complete_stopped(acct, &ag.client);
                {
                    let st = state();
                    assert!(st.agents.contains_key(acct), "complete_stopped must yield while account is handing over");
                    let h = &st.sessions[&key];
                    assert_eq!(h.pending_model.as_deref(), Some("claude-opus-4-6"));
                    assert_eq!(h.queue.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![review.id.as_str()]);
                }
                drop(_ho);
                let (_handed, recovered) = hand_over_with(|a| a == acct);
                assert_eq!(recovered.len(), 1);
                assert_eq!(recovered[0].pending_model.as_deref(), Some("claude-opus-4-6"));
                assert_eq!(recovered[0].queue.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![review.id.as_str()]);
                super::super::remember::clear_unflushed_queue(&key);
                state().sessions.remove(&key);
            }

            // 3. Disarmed skipped adapter whose cleanup finishes unverified (`verification_incomplete`)
            // still kills and reaps the process without leaving the account permanently blocked or
            // carrying a `pid == 0` tombstone into subsequent upgrades.
            {
                let acct = "test-466-cleanup-blocks-idle";
                let key = format!("{acct}:s-blocked-idle");
                let hosted_path = dir.join("hosted-blocked-idle.json");
                let rem = super::super::Remembered::new(Harness::Claude, acct.into(), "s-blocked-idle".into(), "/w".into());
                super::super::remember_in(&hosted_path, rem).unwrap();

                let cmd = super::super::tests::stand_in_sh("exec 1>&-; sleep 30");
                let client = rpc::Client::spawn_grouped(cmd, rpc::Stderr::Tail, rpc::Wire::JsonRpc2, |_, _| {}).unwrap();
                let ag = Arc::new(Agent {
                    account: acct.into(),
                    who: None,
                    packages: None,
                    told: Some(client_capabilities()),
                    client,
                    caps: Mutex::new(Value::Null),
                    leases: std::sync::atomic::AtomicUsize::new(0),
                });
                let pid = ag.client.pid();
                assert!(wait_until(Duration::from_secs(5), || ag.client.is_closed()));
                let mut h = Hosted {
                    account: acct.into(),
                    id: "s-blocked-idle".into(),
                    cwd: "/w".into(),
                    loaded: true,
                    held: true,
                    running: false,
                    since: 1000,
                    note_seq: 1000,
                    pending_model: Some("claude-opus-4-6".into()),
                    remembered: true,
                    remembered_file: Some(hosted_path.clone()),
                    ..Default::default()
                };
                let review = queue::enqueue(&mut h, crate::acp::by_codealong("Queued review after unverified cleanup"), Some(super::super::QueueAuthor::Codealong));
                {
                    let mut st = state();
                    st.agents.insert(acct.into(), ag.clone());
                    st.sessions.insert(key.clone(), h);
                }
                // Force `hand_over_with`'s 1s drain to disarm and emit an unreattached `Handed` with
                // `verification_incomplete = true`: `take_over` kills/reaps `pid` and does not hold
                // a permanent account-wide block.
                ag.client.fail_next_abort();
                let (mut handed, recovered) = hand_over_with(|a| a == acct);
                assert_eq!(handed.len(), 1);
                assert_eq!(recovered.len(), 1);
                assert!(recovered[0].dispatch_idle_priority);
                handed[0].verification_incomplete = true;
                assert_eq!(take_over(handed), 0);
                assert!(!crate::procs::pid_alive(pid));
                assert!(!recovered::is_cleanup_blocked(acct), "exited unverified cleanup must not permanently block account");

                // Restoring the recovered queue preserves the queued review, model switch, and
                // schedules idle dispatch once init runs.
                state().sessions.remove(&key);
                let cold = super::super::remember::load_remembered_in(&hosted_path, 2000).remove(0).into_hosted(2000);
                state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold });
                assert_eq!(take_over_recovered_queues_with(recovered, false), 1);
                {
                    let h = &state().sessions[&key];
                    assert!(h.dispatch_idle);
                    assert_eq!(h.pending_model.as_deref(), Some("claude-opus-4-6"));
                    assert_eq!(h.queue.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![review.id.as_str()]);
                }
                assert_eq!(recovered::pending_idle_dispatch_keys(|a| a == acct), vec![key.clone()]);

                // A second consecutive upgrade does NOT emit any `pid == 0` tombstone while still
                // carrying the recovered idle review + switch.
                let (handed2, recovered2) = hand_over_with(|a| a == acct);
                assert!(handed2.is_empty(), "must not emit pid-less tombstone across consecutive upgrades");
                assert_eq!(recovered2.len(), 1);
                assert!(recovered2[0].dispatch_idle_priority);
                assert_eq!(recovered2[0].pending_model.as_deref(), Some("claude-opus-4-6"));
                assert_eq!(recovered2[0].queue.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![review.id.as_str()]);
                clear_active_idle_dispatch(&key);
                super::super::remember::clear_unflushed_queue(&key);
                state().sessions.remove(&key);
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Regression tests for PR #471 review findings:
    /// 1. Disarming a `Handed` client whose leader was dropped on `NotChild` drops the stale
    ///    `client.pid()` (never exporting it for killing) and emits no `pid == 0` tombstone.
    /// 2. An unwritable adapter whose `abort_within(1s)` succeeds with `workers_verified == false`
    ///    does not emit a `pid == 0` tombstone or permanently block the account.
    /// 3. Legacy pid-less `verification_incomplete` entries in either order never permanently block
    ///    an account.
    /// 4. `ChildTree::poll_graceful` keeps an escaped-only (`pid == 0`) tree pending while a live
    ///    escaped worker remains so forced cleanup kills it.
    /// 5. A skipped adapter that becomes unwritable AFTER `snapshot_unwritable_idle` is NOT detached
    ///    by `drain_unwritable_and_orphans` without its idle queued work being snapshotted.
    /// 6. An already-sent running turn with `prompt_id: None` is NOT treated as an uncommitted
    ///    pickup and does NOT overlay its pre-detach draft back into a runnable queue.
    #[test]
    fn pr471_review() {
        let dir = crate::store::test_dir("acp-pr471-review");
        if crate::os::procs::supports_pipe_handover() {
            // 1. Reattached `NotChild` leader dropped inside `disarm_for_handover()` does not export
            // stale `client.pid()` or an immortal `pid == 0` tombstone.
            // Spawn `sleep 30` directly (no `sh` EXIT trap wrapper) so `dead_pid` is the sole
            // stdout writer and reaping it closes stdout deterministically.
            {
                let acct = "test-471-dropped-leader-pid";
                let mut cmd = Command::new(crate::procs::posix_tool("sleep"));
                cmd.arg("30");
                let first = rpc::Client::spawn_grouped(cmd, rpc::Stderr::Tail, rpc::Wire::JsonRpc2, |_, _| {}).unwrap();
                let rpc_h = first.hand_over().unwrap();
                let dead_pid = rpc_h.pid;
                let _ = crate::os::procs::signal(dead_pid, crate::os::procs::Signal::Kill);
                assert!(wait_until(Duration::from_secs(5), || crate::os::procs::try_reap(dead_pid)));
                // SAFETY: `rpc_h.stdin_fd` and `rpc_h.stdout_fd` are owned exclusively by `rpc_h`.
                let (client, _) = unsafe {
                    rpc::Client::from_handed_watched(dead_pid, true, rpc_h.stdin_fd, rpc_h.stdout_fd, 1, &[], Vec::new(), rpc::Wire::JsonRpc2, HashMap::new(), |_, _| {})
                }
                .unwrap();
                let ag = Arc::new(Agent {
                    account: acct.into(),
                    who: None,
                    packages: None,
                    told: Some(client_capabilities()),
                    client,
                    caps: Mutex::new(Value::Null),
                    leases: std::sync::atomic::AtomicUsize::new(0),
                });
                assert!(wait_until(Duration::from_secs(5), || ag.client.is_closed()));
                ag.client.fail_next_abort();
                state().agents.insert(acct.into(), ag.clone());
                let (handed, _) = hand_over_with(|a| a == acct);
                assert!(handed.is_empty(), "dropped NotChild leader must not export stale client.pid()={dead_pid} or a pid-less tombstone: {handed:?}");
                assert!(!recovered::is_cleanup_blocked(acct));
            }

            // 2. Unwritable ungrouped adapter whose `abort_within(1s)` succeeds with
            // `workers_verified == false` emits no pid-less tombstone and does not block `acct`.
            {
                let acct = "test-471-unverified-abort";
                let cmd = super::super::tests::stand_in_sh("exec 1>&-; exit 0");
                let client = rpc::Client::spawn(cmd, rpc::Stderr::Tail, rpc::Wire::JsonRpc2, |_, _| {}).unwrap();
                let ag = Arc::new(Agent {
                    account: acct.into(),
                    who: None,
                    packages: None,
                    told: Some(client_capabilities()),
                    client,
                    caps: Mutex::new(Value::Null),
                    leases: std::sync::atomic::AtomicUsize::new(0),
                });
                assert!(wait_until(Duration::from_secs(5), || ag.client.is_closed()));
                state().agents.insert(acct.into(), ag);
                let (handed, _) = hand_over_with(|a| a == acct);
                assert!(handed.is_empty(), "unverified abort completion must not carry a pid-less tombstone");
                assert!(!recovered::is_cleanup_blocked(acct));
            }

            // 3. Legacy pid-less `verification_incomplete` cleanup entries in BOTH orders
            // (`[incomplete, verified]` and `[verified, incomplete]`) never permanently block `acct`.
            {
                let acct = "test-471-aggregate-account";
                let mk = |incomplete: bool| Handed {
                    account: acct.into(),
                    who: None,
                    packages: None,
                    told: Some(client_capabilities()),
                    pid: 0,
                    own_group: false,
                    escaped_procs: Vec::new(),
                    verification_incomplete: incomplete,
                    caps: Value::Null,
                    next_id: 1,
                    pending_ids: Vec::new(),
                    unread: Vec::new(),
                    sessions: Vec::new(),
                    stdin_fd: -1,
                    stdout_fd: -1,
                    watcher: 0,
                    lifeline_fd: -1,
                };
                assert_eq!(take_over(vec![mk(true), mk(false)]), 0);
                assert!(!recovered::is_cleanup_blocked(acct), "[incomplete, verified] must not leave account blocked");

                assert_eq!(take_over(vec![mk(false), mk(true)]), 0);
                assert!(!recovered::is_cleanup_blocked(acct), "[verified, incomplete] must not leave account blocked");
            }

            // 4. `ChildTree::poll_graceful` on an escaped-only (`pid == 0`) tree stays pending
            // while a live escaped worker remains, so forced cleanup kills it without leaving the
            // account blocked afterwards.
            {
                let mut wcmd = Command::new(crate::procs::posix_tool("sh"));
                crate::os::procs::own_group(&mut wcmd);
                wcmd.args(["-c", "sleep 30"]);
                let mut worker = wcmd.spawn().unwrap();
                let wpid = worker.id();
                let start_key = crate::os::procs::proc_start_key(wpid).unwrap();
                let mut ct = crate::procs::ChildTree::snapshot_with(0, false, &[(wpid, start_key)], true).with_label("test-471-escaped-poll");
                assert_eq!(ct.poll_graceful(), None, "escaped-only tree with live worker must remain pending in poll_graceful");
                assert!(!ct.terminate());
                let _ = worker.wait();
                assert!(
                    wait_until(Duration::from_secs(5), || !crate::procs::pid_alive(wpid) && !recovered::is_cleanup_blocked("test-471-escaped-poll")),
                    "forced cleanup must kill live escaped worker and clear pending block"
                );
            }

            // 5. Skipped adapter becoming unwritable AFTER `snapshot_skipped_idle` still preserves
            // its idle queued review + model switch AND transfers cleanup ownership when its abort
            // times out, so `take_over` kills/reaps the tree without stranding it.
            {
                let acct = "test-471-late-unwritable";
                let key = format!("{acct}:s-late");
                let cmd = super::super::tests::stand_in_sh("sleep 30");
                let client = rpc::Client::spawn_grouped(cmd, rpc::Stderr::Tail, rpc::Wire::JsonRpc2, |_, _| {}).unwrap();
                let ag = Arc::new(Agent {
                    account: acct.into(),
                    who: None,
                    packages: None,
                    told: Some(client_capabilities()),
                    client,
                    caps: Mutex::new(Value::Null),
                    leases: std::sync::atomic::AtomicUsize::new(1),
                });
                let pid = ag.client.pid();
                let mut h = Hosted {
                    account: acct.into(),
                    id: "s-late".into(),
                    cwd: "/w".into(),
                    loaded: true,
                    held: true,
                    running: false,
                    since: 1000,
                    note_seq: 1000,
                    pending_model: Some("claude-opus-4-6".into()),
                    ..Default::default()
                };
                let review = queue::enqueue(&mut h, crate::acp::by_codealong("Review preserved across late EOF"), Some(super::super::QueueAuthor::Codealong));
                {
                    let mut st = state();
                    st.agents.insert(acct.into(), ag.clone());
                    st.sessions.insert(key.clone(), h);
                }
                let ag_hook = ag.clone();
                AFTER_UNWRITABLE_SNAPSHOT_HOOK
                    .get_or_init(|| Mutex::new(HashMap::new()))
                    .lock()
                    .unwrap()
                    .insert(
                        acct.into(),
                        Box::new(move || {
                            ag_hook.client.fail_next_abort();
                            assert!(!ag_hook.client.abort_within(Duration::ZERO));
                            assert!(!ag_hook.client.is_writable());
                            ag_hook.client.fail_next_abort();
                        }),
                    );
                let (mut handed, recovered) = hand_over_with(|a| a == acct);
                assert_eq!(handed.len(), 1, "late-unwritable skipped adapter must transfer cleanup ownership on abort timeout");
                assert_eq!(handed[0].pid, pid);
                assert_eq!(handed[0].stdin_fd, -1);
                assert_eq!(recovered.len(), 1, "late-unwritable skipped adapter must still carry queued review + switch");
                assert_eq!(recovered[0].pending_model.as_deref(), Some("claude-opus-4-6"));
                assert_eq!(recovered[0].queue.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![review.id.as_str()]);
                assert!(recovered[0].dispatch_idle_priority);

                // Even if takeover cleanup has `verification_incomplete = true`, `take_over` kills
                // and reaps the tree without leaving `acct` permanently blocked.
                handed[0].verification_incomplete = true;
                assert_eq!(take_over_with(handed, false), 0);
                assert!(!crate::procs::pid_alive(pid), "take_over must kill and reap the late-unwritable adapter");
                assert!(!recovered::is_cleanup_blocked(acct));
                state().sessions.remove(&key);
                assert_eq!(take_over_recovered_queues_with(recovered, false), 1);
                assert_eq!(recovered::pending_idle_dispatch_keys(|a| a == acct), vec![key.clone()]);
                assert_eq!(state().sessions[&key].pending_model.as_deref(), Some("claude-opus-4-6"));
                clear_active_idle_dispatch(&key);
                super::super::remember::clear_unflushed_queue(&key);
                state().agents.remove(acct);
                state().sessions.remove(&key);
            }

            // 6. Already-sent running turn with `prompt_id: None` (transport failure cleared
            // `prompt_id`) is NOT treated as an uncommitted pickup and never overlays its returned
            // draft back into a runnable queue (both when disk flush succeeds and when it fails).
            {
                let acct = "test-471-sent-no-prompt-id";
                let key = format!("claude:{acct}:s-sent");
                let hosted_path = dir.join("hosted-sent.json");
                let rem = super::super::Remembered::new(Harness::Claude, acct.into(), "s-sent".into(), "/w".into());
                super::super::remember_in(&hosted_path, rem).unwrap();

                let cmd = super::super::tests::stand_in_sh("exec 1>&-; sleep 30");
                let client = rpc::Client::spawn_grouped(cmd, rpc::Stderr::Tail, rpc::Wire::JsonRpc2, |_, _| {}).unwrap();
                let ag = Arc::new(Agent {
                    account: acct.into(),
                    who: None,
                    packages: None,
                    told: Some(client_capabilities()),
                    client,
                    caps: Mutex::new(Value::Null),
                    leases: std::sync::atomic::AtomicUsize::new(0),
                });
                assert!(wait_until(Duration::from_secs(5), || ag.client.is_closed()));
                let mut h = Hosted {
                    account: acct.into(),
                    id: "s-sent".into(),
                    cwd: "/w".into(),
                    loaded: true,
                    held: true,
                    running: true,
                    turn: Some(Claim::already_sent()),
                    prompt_id: None,
                    since: 1000,
                    note_seq: 1000,
                    remembered: true,
                    remembered_file: Some(hosted_path.clone()),
                    ..Default::default()
                };
                queue::enqueue(&mut h, "Draft after transport failure".into(), Some(super::super::QueueAuthor::User));
                assert!(!has_uncommitted_pickup(&h), "already-sent turn with prompt_id: None must not match has_uncommitted_pickup");
                {
                    let mut st = state();
                    st.agents.insert(acct.into(), ag);
                    st.sessions.insert(key.clone(), h);
                }
                let (_handed, recovered) = hand_over_with(|a| a == acct);
                assert!(recovered.is_empty(), "already-sent turn must not be snapshotted into pre_detach_idle: {recovered:?}");
                let disk = super::super::remember::load_remembered_in(&hosted_path, 2000);
                assert!(disk[0].queue.is_empty());
                assert_eq!(disk[0].returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["Draft after transport failure"]);
                state().sessions.remove(&key);
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Regression tests for PR #475 review findings & unified `CleanupTracker` state machine:
    /// 1. Rejecting a handover after `Client::hand_over()` reclaims `ProcessTree` ownership before
    ///    closing pipes so `drain_unwritable_and_orphans` either kills/reaps it or exports its
    ///    cleanup record (never losing the live tree to `Owner::HandedOut`).
    /// 2. A live adapter on a cleanup-blocked account carries the older unverifiable obligation
    ///    alongside it across consecutive upgrades without reattachment clearing the block.
    /// 3. In a mixed-result batch (`[unverifiable, verified-sibling-with-session]`), the cleanly
    ///    terminated sibling preserves its queued review, `pending_model`, and `dispatch_idle`
    ///    while automatic dispatch stays withheld by the account's block.
    /// 4. A verifiable timeout stays tied to its `ProcessTree` in `CleanupTracker.pending` (never
    ///    emitting a permanent PID-less incomplete record): once verified exited across an upgrade
    ///    OR in the background orphan reaper, the block clears and idle dispatch resumes.
    #[test]
    fn pr475_review() {
        let dir = crate::store::test_dir("acp-pr475-review");
        if crate::os::procs::supports_pipe_handover() {
            // 1a. Rejected handover after `Client::hand_over()` (validation fails) reclaims tree
            // ownership and exports cleanup record when 1s abort fails -> `take_over` kills & reaps.
            {
                let acct = "test-475-rejected-transfer-export";
                let key = format!("{acct}:s-rej");
                let cmd = super::super::tests::stand_in_sh("sleep 30");
                let client = rpc::Client::spawn_grouped(cmd, rpc::Stderr::Tail, rpc::Wire::JsonRpc2, |_, _| {}).unwrap();
                let ag = Arc::new(Agent {
                    account: acct.into(),
                    who: None,
                    packages: None,
                    told: Some(client_capabilities()),
                    client,
                    caps: Mutex::new(Value::Null),
                    leases: std::sync::atomic::AtomicUsize::new(0),
                });
                let pid = ag.client.pid();
                let h = Hosted {
                    account: acct.into(),
                    id: "s-rej".into(),
                    cwd: "/w".into(),
                    loaded: true,
                    held: true,
                    running: false,
                    since: 1000,
                    note_seq: 1000,
                    ..Default::default()
                };
                {
                    let mut st = state();
                    st.agents.insert(acct.into(), ag.clone());
                    st.sessions.insert(key.clone(), h);
                }
                let key_hook = key.clone();
                let ag_hook = ag.clone();
                BEFORE_VALIDATE_HANDED_HOOK
                    .get_or_init(|| Mutex::new(HashMap::new()))
                    .lock()
                    .unwrap()
                    .insert(
                        acct.into(),
                        Box::new(move || {
                            state().sessions.get_mut(&key_hook).unwrap().teardown = super::super::release::TearDown::Deleting;
                            ag_hook.client.fail_next_abort();
                        }),
                    );
                let (handed, _) = hand_over_with(|a| a == acct);
                assert_eq!(handed.len(), 1, "rejected transfer must export cleanup ownership instead of stranding live tree");
                assert_eq!(handed[0].pid, pid);
                assert!(handed[0].own_group);
                assert_eq!(handed[0].stdin_fd, -1);
                assert_eq!(take_over_with(handed, false), 0);
                assert!(!crate::procs::pid_alive(pid), "next server must kill and reap rejected transfer's process tree");
                assert!(!recovered::is_cleanup_blocked(acct), "verified cleanup of rejected transfer must not leave account blocked");
                state().sessions.remove(&key);
            }

            // 1b. Rejected handover with normal drain kills & reaps the reclaimed tree directly.
            {
                let acct = "test-475-rejected-transfer-abort";
                let key = format!("{acct}:s-rej-abort");
                let cmd = super::super::tests::stand_in_sh("sleep 30");
                let client = rpc::Client::spawn_grouped(cmd, rpc::Stderr::Tail, rpc::Wire::JsonRpc2, |_, _| {}).unwrap();
                let ag = Arc::new(Agent {
                    account: acct.into(),
                    who: None,
                    packages: None,
                    told: Some(client_capabilities()),
                    client,
                    caps: Mutex::new(Value::Null),
                    leases: std::sync::atomic::AtomicUsize::new(0),
                });
                let pid = ag.client.pid();
                let h = Hosted {
                    account: acct.into(),
                    id: "s-rej-abort".into(),
                    cwd: "/w".into(),
                    loaded: true,
                    held: true,
                    running: false,
                    since: 1000,
                    note_seq: 1000,
                    ..Default::default()
                };
                {
                    let mut st = state();
                    st.agents.insert(acct.into(), ag);
                    st.sessions.insert(key.clone(), h);
                }
                let key_hook = key.clone();
                BEFORE_VALIDATE_HANDED_HOOK
                    .get_or_init(|| Mutex::new(HashMap::new()))
                    .lock()
                    .unwrap()
                    .insert(acct.into(), Box::new(move || { state().sessions.get_mut(&key_hook).unwrap().teardown = super::super::release::TearDown::Deleting; }));
                let (handed, _) = hand_over_with(|a| a == acct);
                assert!(handed.is_empty());
                assert!(!crate::procs::pid_alive(pid), "reclaimed rejected transfer must be killed and reaped during drain");
                state().sessions.remove(&key);
            }

            // 2. Live adapter + pending orphan cleanup carry TOGETHER across upgrade without
            // reattaching the live adapter clearing the orphan's live PID; and a legacy pid-less
            // `verification_incomplete` tombstone handed alongside a live adapter is dropped.
            {
                let acct = "test-475-live-and-blocked";
                let cmd = super::super::tests::stand_in_sh("sleep 30");
                let client = rpc::Client::spawn_grouped(cmd, rpc::Stderr::Tail, rpc::Wire::JsonRpc2, |_, _| {}).unwrap();
                let ag = Arc::new(Agent {
                    account: acct.into(),
                    who: None,
                    packages: None,
                    told: Some(client_capabilities()),
                    client,
                    caps: Mutex::new(Value::Null),
                    leases: std::sync::atomic::AtomicUsize::new(0),
                });
                state().agents.insert(acct.into(), ag);

                let mut ocmd = Command::new(crate::procs::posix_tool("sleep"));
                crate::os::procs::own_group(&mut ocmd);
                ocmd.arg("30");
                let orphan_child = ocmd.spawn().unwrap();
                let opid = orphan_child.id();
                std::mem::forget(orphan_child);
                let hold = Arc::new(std::sync::atomic::AtomicBool::new(true));
                let trace = Arc::new(Mutex::new(Vec::new()));
                let ct = crate::procs::ChildTree::snapshot(opid, true).with_label(acct).with_reap_gate(hold, trace);
                crate::procs::set_hold_orphan_reaper_for(acct, true);
                assert_eq!(crate::procs::ChildTree::terminate_all_within(vec![ct], Duration::from_millis(40)), vec![crate::procs::CleanupOutcome::Pending]);
                assert!(recovered::is_cleanup_blocked(acct));

                let (handed1, _) = hand_over_with(|a| a == acct);
                assert_eq!(handed1.len(), 2, "upgrade 1 must carry BOTH live adapter and pending orphan cleanup");
                assert!(handed1.iter().any(|h| h.stdin_fd >= 0 && h.stdout_fd >= 0));
                assert!(handed1.iter().any(|h| h.stdin_fd < 0 && h.pid == opid));
                crate::procs::set_hold_orphan_reaper_for(acct, false);
                assert_eq!(take_over_with(handed1, false), 1, "live adapter must reattach cleanly");
                assert!(wait_until(Duration::from_secs(5), || !recovered::is_cleanup_blocked(acct) && !crate::procs::pid_alive(opid)));

                // A legacy pid-less `verification_incomplete` tombstone alongside the live adapter
                // is dropped on takeover and never re-exported on the next upgrade.
                let (mut handed2, _) = hand_over_with(|a| a == acct);
                assert_eq!(handed2.len(), 1);
                handed2.push(Handed {
                    account: acct.into(),
                    who: None,
                    packages: None,
                    told: Some(client_capabilities()),
                    pid: 0,
                    own_group: false,
                    escaped_procs: Vec::new(),
                    verification_incomplete: true,
                    caps: Value::Null,
                    next_id: 1,
                    pending_ids: Vec::new(),
                    unread: Vec::new(),
                    sessions: Vec::new(),
                    stdin_fd: -1,
                    stdout_fd: -1,
                    watcher: 0,
                    lifeline_fd: -1,
                });
                assert_eq!(take_over_with(handed2, false), 1);
                assert!(!recovered::is_cleanup_blocked(acct), "legacy pid-less tombstone must not block live adapter");
                let (handed3, _) = hand_over_with(|a| a == acct);
                assert_eq!(handed3.len(), 1, "dropped legacy tombstone must not re-appear on next upgrade");
                assert_eq!(take_over_with(handed3, false), 1);

                if let Some(live) = state().agents.remove(acct) {
                    assert!(live.client.abort());
                }
            }

            // 3. Mixed-result batch (`[pending sibling cleanup, cleanly-terminated sibling with idle session]`):
            // the cleanly terminated sibling preserves its automated review, `pending_model`, and
            // `dispatch_idle == true` while automatic dispatch is withheld by the pending sibling block.
            {
                let acct = "test-475-mixed-sibling";
                let key = format!("{acct}:s-sibling");
                let review = queue::make_as(crate::acp::by_codealong("Automated review on clean sibling"), Some(super::super::QueueAuthor::Codealong));
                let mut ocmd = Command::new(crate::procs::posix_tool("sleep"));
                crate::os::procs::own_group(&mut ocmd);
                ocmd.arg("30");
                let orphan_child = ocmd.spawn().unwrap();
                let opid = orphan_child.id();
                std::mem::forget(orphan_child);
                let hold = Arc::new(std::sync::atomic::AtomicBool::new(true));
                let trace = Arc::new(Mutex::new(Vec::new()));
                let ct = crate::procs::ChildTree::snapshot(opid, true).with_label(acct).with_reap_gate(hold, trace);
                crate::procs::set_hold_orphan_reaper_for(acct, true);
                assert_eq!(crate::procs::ChildTree::terminate_all_within(vec![ct], Duration::from_millis(40)), vec![crate::procs::CleanupOutcome::Pending]);
                let clean_sibling = Handed {
                    account: acct.into(),
                    who: None,
                    packages: None,
                    told: Some(client_capabilities()),
                    pid: 0,
                    own_group: false,
                    escaped_procs: Vec::new(),
                    verification_incomplete: false,
                    caps: Value::Null,
                    next_id: 1,
                    pending_ids: Vec::new(),
                    unread: Vec::new(),
                    sessions: vec![HandedSession {
                        key: key.clone(),
                        id: "s-sibling".into(),
                        cwd: "/w".into(),
                        loaded: true,
                        held: true,
                        running: false,
                        autonomous_busy: false, background_waiting: false,
                        autonomous_at: 0,
                        prompt_id: None,
                        since: 1000,
                        note_seq: 1000,
                        permissions: Vec::new(),
                        queue: vec![review.clone()],
                        queued_items: vec![review.clone()],
                        priority_next: Vec::new(),
                        priority_next_ids: Vec::new(),
                        starting_prompt: None,
                        returned: Vec::new(),
                        pending_model: Some("claude-opus-4-6".into()),
                        pending_effort: None,
                pending_switch_order: (0, 0),
                        text: String::new(),
                        tool: None,
                        error: None,
                        options: Value::Null,
                        no_model: None,
                        remembered: false,
                        remembered_file: None,
                        cut_off: None,
                        not_cut_off: None,
                        cancelled: false,
                        steer_recovery: None,
                        unflushed_pause: None,
                        queue_dirty: false,
                        pending_turn_mark: None,
                        dispatch_idle: true,
                        turn_switch_err: None,
                        after_prompt_switch: None, out_of_turn_permissions: Vec::new(), close_after_turn: false, accept_all: false,
                    }],
                    stdin_fd: -1,
                    stdout_fd: -1,
                    watcher: 0,
                    lifeline_fd: -1,
                };
                assert_eq!(take_over_with(vec![clean_sibling], false), 0);
                assert!(recovered::is_cleanup_blocked(acct));
                assert!(recovered::pending_idle_dispatch_keys(|a| a == acct).is_empty(), "dispatch must be withheld while sibling block is active");
                {
                    let h = &state().sessions[&key];
                    assert!(h.dispatch_idle, "clean sibling must retain dispatch_idle intent");
                    assert_eq!(h.pending_model.as_deref(), Some("claude-opus-4-6"), "clean sibling must preserve pending_model");
                    assert_eq!(h.queue.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![review.id.as_str()], "clean sibling must preserve automated review");
                }
                crate::procs::set_hold_orphan_reaper_for(acct, false);
                assert!(wait_until(Duration::from_secs(5), || !recovered::is_cleanup_blocked(acct) && !crate::procs::pid_alive(opid)));
                clear_active_idle_dispatch(&key);
                state().sessions.remove(&key);
            }

            // 4a. Verifiable timeout -> upgrade -> verified exit -> resumed dispatch (no permanent
            // PID-less incomplete record).
            {
                let acct = "test-475-verifiable-timeout-upgrade";
                let key = format!("{acct}:s-timeout");
                let mut cmd = Command::new(crate::procs::posix_tool("sleep"));
                crate::os::procs::own_group(&mut cmd);
                cmd.arg("30");
                let child = cmd.spawn().unwrap();
                let pid = child.id();
                std::mem::forget(child);

                let hold = Arc::new(std::sync::atomic::AtomicBool::new(true));
                let trace = Arc::new(Mutex::new(Vec::new()));
                let ct = crate::procs::ChildTree::snapshot(pid, true).with_label(acct).with_reap_gate(hold, trace);
                crate::procs::set_hold_orphan_reaper_for(acct, true);
                let outcomes = crate::procs::ChildTree::terminate_all_within(vec![ct], Duration::from_millis(40));
                assert_eq!(outcomes, vec![crate::procs::CleanupOutcome::Pending]);
                assert!(recovered::is_cleanup_blocked(acct));

                let review = queue::make_as(crate::acp::by_codealong("Review waiting for verifiable timeout"), Some(super::super::QueueAuthor::Codealong));
                let rec = HandedRecoveredQueue {
                    key: key.clone(),
                    account: acct.into(),
                    id: "s-timeout".into(),
                    cwd: "/w".into(),
                    queue: vec![review.clone()],
                    priority_next: Vec::new(),
                    priority_next_ids: Vec::new(),
                    returned: Vec::new(),
                    clear_turn_began: None,
                    pending_turn_mark: None,
                    dispatch_idle_priority: true,
                    pending_model: Some("claude-opus-4-6".into()),
                    pending_effort: None,
                    after_prompt_model_id: None,
                    after_prompt_effort_id: None,
                    after_prompt_model: None,
                    after_prompt_effort: None,
                    fallback_model: None,
                    fallback_effort: None,
                    turn_switch_err: None,
                    queue_dirty: false,
                    ..Default::default()
                };
                assert_eq!(take_over_recovered_queues_with(vec![rec], false), 1);
                assert!(recovered::pending_idle_dispatch_keys(|a| a == acct).is_empty(), "dispatch must be withheld while verifiable tree is pending");
                assert!(state().sessions[&key].dispatch_idle);

                // Next upgrade carries ONLY the verifiable tree (`incomplete == false`) + idle work.
                let (handed2, recovered2) = hand_over_with(|a| a == acct);
                crate::procs::set_hold_orphan_reaper_for(acct, false);
                assert_eq!(handed2.len(), 1, "verifiable timeout must NOT append a second PID-less incomplete record");
                assert_eq!(handed2[0].pid, pid);
                assert!(!handed2[0].verification_incomplete);
                assert_eq!(recovered2.len(), 1);
                assert!(recovered2[0].dispatch_idle_priority);

                // Next server verifies the tree's exit -> block clears and dispatch resumes!
                assert_eq!(take_over_with(handed2, false), 0);
                assert!(!crate::procs::pid_alive(pid));
                assert!(!recovered::is_cleanup_blocked(acct), "verified exit of timed-out tree must clear block");
                state().sessions.remove(&key);
                assert_eq!(take_over_recovered_queues_with(recovered2, false), 1);
                assert_eq!(recovered::pending_idle_dispatch_keys(|a| a == acct), vec![key.clone()], "idle dispatch must resume once cleanup verifies");
                clear_active_idle_dispatch(&key);
                super::super::remember::clear_unflushed_queue(&key);
                state().sessions.remove(&key);
            }

            // 4b. Verifiable timeout settling in background orphan reaper clears block and
            // automatically resumes held idle dispatch through `ON_CLEANUP_SETTLED` (installed
            // directly without calling global `acp::init` so parallel tests' deferred dispatches
            // are never consumed).
            {
                let _ = super::super::NOTIFY.set(Box::new(|_| {}));
                crate::procs::set_on_cleanup_settled(on_cleanup_settled);
                let acct = "test-475-verifiable-timeout-bg";
                let key = format!("{acct}:s-bg");
                let prompt_log = dir.join("bg-resumed.log");
                let script = format!(
                    r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/prompt"'*) printf '%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
                    prompt_log.display(),
                );
                let ag = fake_adapter(acct, &script);
                let mut cmd = Command::new(crate::procs::posix_tool("sleep"));
                crate::os::procs::own_group(&mut cmd);
                cmd.arg("30");
                let child = cmd.spawn().unwrap();
                let pid = child.id();
                std::mem::forget(child);

                let hold = Arc::new(std::sync::atomic::AtomicBool::new(true));
                let trace = Arc::new(Mutex::new(Vec::new()));
                let ct = crate::procs::ChildTree::snapshot(pid, true).with_label(acct).with_reap_gate(hold, trace);
                crate::procs::set_hold_orphan_reaper_for(acct, true);
                assert_eq!(crate::procs::ChildTree::terminate_all_within(vec![ct], Duration::from_millis(40)), vec![crate::procs::CleanupOutcome::Pending]);
                assert!(recovered::is_cleanup_blocked(acct));

                state().sessions.insert(
                    key.clone(),
                    Hosted {
                        account: acct.into(),
                        id: "s-bg".into(),
                        cwd: "/w".into(),
                        loaded: true,
                        held: true,
                        ..Default::default()
                    },
                );
                let review = queue::make_as(crate::acp::by_codealong("Review resumed after background reap"), Some(super::super::QueueAuthor::Codealong));
                let rec = HandedRecoveredQueue {
                    key: key.clone(),
                    account: acct.into(),
                    id: "s-bg".into(),
                    cwd: "/w".into(),
                    queue: vec![review],
                    priority_next: Vec::new(),
                    priority_next_ids: Vec::new(),
                    returned: Vec::new(),
                    clear_turn_began: None,
                    pending_turn_mark: None,
                    dispatch_idle_priority: true,
                    pending_model: None,
                    pending_effort: None,
                    after_prompt_model_id: None,
                    after_prompt_effort_id: None,
                    after_prompt_model: None,
                    after_prompt_effort: None,
                    fallback_model: None,
                    fallback_effort: None,
                    turn_switch_err: None,
                    queue_dirty: false,
                    ..Default::default()
                };
                assert_eq!(take_over_recovered_queues_with(vec![rec], true), 1);
                assert!(!prompt_log.exists(), "prompt must NOT dispatch while verifiable cleanup is still pending");

                // Release background reaper: it reaps `pid` verified, clears the block, and
                // invokes `ON_CLEANUP_SETTLED`, which automatically dispatches the held review!
                crate::procs::set_hold_orphan_reaper_for(acct, false);
                assert!(
                    wait_until(Duration::from_secs(5), || {
                        !recovered::is_cleanup_blocked(acct)
                            && !crate::procs::pid_alive(pid)
                            && std::fs::read_to_string(&prompt_log).is_ok_and(|s| s.contains("Review resumed after background reap"))
                    }),
                    "verified background reap must clear block and resume held idle dispatch automatically"
                );
                assert!(ag.client.abort());
                clear_active_idle_dispatch(&key);
                super::super::remember::clear_unflushed_queue(&key);
                state().agents.remove(acct);
                state().sessions.remove(&key);
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Regression tests for PR #478 review findings:
    /// 1. A skipped adapter that stays WRITABLE after `stop_reader` is still terminated (or
    ///    disarmed & transferred on timeout) rather than left stranded across `exec`.
    /// 2. Successful reattachment via `from_handed_with_cleanup` preserves `escaped_procs` and
    ///    `verification_incomplete` across both a second handover and a later `abort()`.
    /// 3. A live adapter with a queued prompt in the same `take_over` batch as an older
    ///    unverifiable obligation defers `flush_queued` past cleanup classification and dispatches
    ///    nothing while blocked (and direct `flush_queued` respects the same account gate).
    /// 4. A mixed batch with a verified RUNNING sibling preserves `cut_off`, while BOTH
    ///    `acp::carry_on` and `reconnect::Continuer::due` respect `is_cleanup_blocked` until clear.
    /// 5. `CleanupOutcome::Pending` preserves the timed-out tree's own idle review & switch so
    ///    they resume once cleanup verifies (instead of being discarded via `queue::return_from`).
    /// 6. Cleanup settling between `take_over_recovered_queues_with(..., false)` and init is
    ///    reconciled by `flush_deferred_idle_dispatches_with` and dispatches once.
    #[test]
    fn pr478_review() {
        let dir = crate::store::test_dir("acp-pr478-review");
        if crate::os::procs::supports_pipe_handover() {
            // 1a. Writable skipped adapter whose 1s abort times out exports its cleanup ownership.
            {
                let acct = "test-478-writable-skipped-disarm";
                let key = format!("{acct}:s-w-disarm");
                let cmd = super::super::tests::stand_in_sh("sleep 30");
                let client = rpc::Client::spawn_grouped(cmd, rpc::Stderr::Tail, rpc::Wire::JsonRpc2, |_, _| {}).unwrap();
                let ag = Arc::new(Agent {
                    account: acct.into(),
                    who: None,
                    packages: None,
                    told: Some(client_capabilities()),
                    client,
                    caps: Mutex::new(Value::Null),
                    leases: std::sync::atomic::AtomicUsize::new(1),
                });
                let pid = ag.client.pid();
                let mut h = Hosted {
                    account: acct.into(),
                    id: "s-w-disarm".into(),
                    cwd: "/w".into(),
                    loaded: true,
                    held: true,
                    running: false,
                    since: 1000,
                    note_seq: 1000,
                    pending_model: Some("claude-opus-4-6".into()),
                    ..Default::default()
                };
                let review = queue::enqueue(&mut h, crate::acp::by_codealong("Review on writable skipped adapter"), Some(super::super::QueueAuthor::Codealong));
                {
                    let mut st = state();
                    st.agents.insert(acct.into(), ag.clone());
                    st.sessions.insert(key.clone(), h);
                }
                assert!(ag.client.is_writable());
                ag.client.fail_next_abort();
                let (handed, recovered) = hand_over_with(|a| a == acct);
                assert_eq!(handed.len(), 1, "writable skipped adapter whose abort times out must transfer cleanup ownership");
                assert_eq!(handed[0].pid, pid);
                assert_eq!(handed[0].stdin_fd, -1);
                assert_eq!(recovered.len(), 1);
                assert_eq!(recovered[0].queue.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![review.id.as_str()]);
                assert_eq!(take_over_with(handed, false), 0);
                assert!(!crate::procs::pid_alive(pid), "next server must kill and reap writable skipped adapter");
                super::super::remember::clear_unflushed_queue(&key);
                state().sessions.remove(&key);
            }

            // 1b. Writable skipped adapter with normal drain is killed & reaped directly.
            {
                let acct = "test-478-writable-skipped-abort";
                let cmd = super::super::tests::stand_in_sh("sleep 30");
                let client = rpc::Client::spawn_grouped(cmd, rpc::Stderr::Tail, rpc::Wire::JsonRpc2, |_, _| {}).unwrap();
                let ag = Arc::new(Agent {
                    account: acct.into(),
                    who: None,
                    packages: None,
                    told: Some(client_capabilities()),
                    client,
                    caps: Mutex::new(Value::Null),
                    leases: std::sync::atomic::AtomicUsize::new(1),
                });
                let pid = ag.client.pid();
                state().agents.insert(acct.into(), ag);
                let (handed, _) = hand_over_with(|a| a == acct);
                assert!(handed.is_empty());
                assert!(!crate::procs::pid_alive(pid), "writable skipped adapter must be terminated and reaped during handover");
            }

            // 2. Successful reattachment preserves `escaped_procs` and `verification_incomplete`
            // across a second handover AND kills the carried escaped worker on later `abort()`.
            {
                let acct = "test-478-reattach-preserves-tree";
                let cmd = super::super::tests::stand_in_sh("sleep 30");
                let client = rpc::Client::spawn_grouped(cmd, rpc::Stderr::Tail, rpc::Wire::JsonRpc2, |_, _| {}).unwrap();
                let ag = Arc::new(Agent {
                    account: acct.into(),
                    who: None,
                    packages: None,
                    told: Some(client_capabilities()),
                    client,
                    caps: Mutex::new(Value::Null),
                    leases: std::sync::atomic::AtomicUsize::new(0),
                });
                state().agents.insert(acct.into(), ag);

                let mut wcmd = Command::new(crate::procs::posix_tool("sleep"));
                crate::os::procs::own_group(&mut wcmd);
                wcmd.arg("30");
                let mut worker = wcmd.spawn().unwrap();
                let wpid = worker.id();
                let start_key = crate::os::procs::proc_start_key(wpid).unwrap();

                let (mut handed1, _) = hand_over_with(|a| a == acct);
                assert_eq!(handed1.len(), 1);
                handed1[0].escaped_procs.push((wpid, start_key));
                handed1[0].verification_incomplete = true;

                assert_eq!(take_over_with(handed1, false), 1);
                {
                    let live = &state().agents[acct];
                    assert!(!live.client.workers_verified(), "incomplete verification must NOT become verified after reattachment");
                }
                let (handed2, _) = hand_over_with(|a| a == acct);
                assert_eq!(handed2.len(), 1);
                assert!(handed2[0].escaped_procs.contains(&(wpid, start_key)), "second handover must retain carried escaped worker");
                assert!(handed2[0].verification_incomplete, "second handover must retain verification_incomplete");

                assert_eq!(take_over_with(handed2, false), 1);
                let live = state().agents.remove(acct).unwrap();
                assert!(live.client.abort());
                let status = worker.wait().unwrap();
                assert!(!status.success() && status.code().is_none(), "abort must terminate carried escaped worker by signal, got {status:?}");
                assert!(wait_until(Duration::from_secs(5), || !crate::procs::pid_alive(wpid)), "later abort must kill carried escaped worker");
            }

            // 3. Live adapter with queued prompt while account cleanup is blocked:
            // deferred flush sees the block and sends NOTHING (and direct `flush_queued` also skips).
            {
                let acct = "test-478-live-queued-blocked";
                let key = format!("{acct}:s-live-q");
                let prompt_log = dir.join("live-blocked.log");
                let script = format!(
                    r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/prompt"'*) printf '%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
                    prompt_log.display(),
                );
                let ag = fake_adapter(acct, &script);
                let mut h = Hosted {
                    account: acct.into(),
                    id: "s-live-q".into(),
                    cwd: "/w".into(),
                    loaded: true,
                    held: true,
                    running: false,
                    since: 1000,
                    note_seq: 1000,
                    pending_model: Some("claude-opus-4-6".into()),
                    ..Default::default()
                };
                let review = queue::enqueue(&mut h, crate::acp::by_codealong("Queued prompt on blocked live adapter"), Some(super::super::QueueAuthor::Codealong));
                state().sessions.insert(key.clone(), h);
                crate::procs::set_cleanup_blocked_for_test(acct, true);

                let (handed, _) = hand_over_with(|a| a == acct);
                assert_eq!(handed.len(), 1);
                state().sessions.remove(&key);
                assert_eq!(take_over_with(handed, true), 1);
                assert!(recovered::is_cleanup_blocked(acct));
                std::thread::sleep(Duration::from_millis(120));
                assert!(!prompt_log.exists(), "live adapter must NOT flush queued prompt while cleanup block is active");
                {
                    let h = &state().sessions[&key];
                    assert!(h.dispatch_idle);
                    assert_eq!(h.pending_model.as_deref(), Some("claude-opus-4-6"));
                    assert_eq!(h.queue.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![review.id.as_str()]);
                }
                // Direct `flush_queued` must also consult the account gate and send nothing.
                let live = state().agents[acct].clone();
                queue::flush_queued(live.clone(), key.clone());
                std::thread::sleep(Duration::from_millis(120));
                assert!(!prompt_log.exists(), "direct flush_queued must also respect is_cleanup_blocked");
                assert!(live.client.abort());
                drop(ag);
                clear_active_idle_dispatch(&key);
                crate::procs::set_cleanup_blocked_for_test(acct, false);
                state().agents.remove(acct);
                state().sessions.remove(&key);
            }

            // 4. Verified RUNNING sibling while account cleanup is blocked: `cut_off` is preserved,
            // while BOTH `acp::carry_on` and `reconnect::Continuer::due` refuse to start
            // continuation until the account cleanup block clears.
            {
                let _ = super::super::NOTIFY.set(Box::new(|_| {}));
                let acct = "test-478-mixed-running-sibling";
                let key = format!("claude:{acct}:s-run-sib");
                let running_sibling = Handed {
                    account: acct.into(),
                    who: None,
                    packages: None,
                    told: Some(client_capabilities()),
                    pid: 0,
                    own_group: false,
                    escaped_procs: Vec::new(),
                    verification_incomplete: false,
                    caps: Value::Null,
                    next_id: 1,
                    pending_ids: Vec::new(),
                    unread: Vec::new(),
                    sessions: vec![HandedSession {
                        key: key.clone(),
                        id: "s-run-sib".into(),
                        cwd: "/w".into(),
                        loaded: true,
                        held: true,
                        running: true,
                        autonomous_busy: false, background_waiting: false,
                        autonomous_at: 0,
                        prompt_id: Some(1),
                        since: 1000,
                        note_seq: 1000,
                        permissions: Vec::new(),
                        queue: Vec::new(),
                        queued_items: Vec::new(),
                        priority_next: Vec::new(),
                        priority_next_ids: Vec::new(),
                        starting_prompt: None,
                        returned: Vec::new(),
                        pending_model: None,
                        pending_effort: None,
                pending_switch_order: (0, 0),
                        after_prompt_switch: None, out_of_turn_permissions: Vec::new(), close_after_turn: false, accept_all: false,
                        text: String::new(),
                        tool: None,
                        error: None,
                        options: Value::Null,
                        no_model: None,
                        remembered: false,
                        remembered_file: None,
                        cut_off: None,
                        not_cut_off: None,
                        cancelled: false,
                        steer_recovery: None,
                        unflushed_pause: None,
                        queue_dirty: false,
                        pending_turn_mark: None,
                        dispatch_idle: false,
                        turn_switch_err: None,
                    }],
                    stdin_fd: -1,
                    stdout_fd: -1,
                    watcher: 0,
                    lifeline_fd: -1,
                };
                crate::procs::set_cleanup_blocked_for_test(acct, true);
                assert_eq!(take_over_with(vec![running_sibling], false), 0);
                assert!(recovered::is_cleanup_blocked(acct));
                assert_eq!(state().sessions[&key].cut_off, Some(1000), "verified running sibling must preserve cut_off");

                let cfg: crate::config::AccountCfg = serde_json::from_value(json!({
                    "name": acct,
                    "harness": "claude",
                    "home": dir.to_string_lossy(),
                }))
                .unwrap();
                let err = super::super::carry_on(&cfg, &key, crate::start::CARRY_ON, None, 1000).unwrap_err();
                assert!(err.to_string().contains("still stopping"), "carry_on must refuse while account cleanup is blocked: {err}");
                assert_eq!(state().sessions[&key].cut_off, Some(1000), "blocked carry_on must leave cut_off unclaimed");

                let mut board = crate::model::Board::default();
                let sess = crate::model::Session {
                    account: acct.into(),
                    hosted: true,
                    live: false,
                    status: crate::model::Status::Error,
                    title: "s-run-sib".into(),
                    cut_off: Some(1000),
                    ..crate::fixtures::session(&key)
                };
                let mut lane = crate::model::Lane::new("/w", "p", "r");
                lane.sessions.push(sess);
                board.lanes.push(lane);
                let mut continuer = crate::reconnect::Continuer::default();
                assert!(continuer.due(&board, 2000, true).jobs.is_empty(), "Continuer must withhold cut-off continuation while account cleanup is blocked");

                crate::procs::set_cleanup_blocked_for_test(acct, false);
                assert_eq!(continuer.due(&board, 2000, true).jobs.len(), 1, "Continuer must schedule cut-off continuation once cleanup clears");
                state().sessions.remove(&key);
            }

            // 5. `CleanupOutcome::Pending` preserves the timed-out tree's OWN idle review + switch
            // so settlement resumes them (instead of discarding them via `queue::return_from`).
            {
                let acct = "test-478-pending-keeps-idle";
                let key = format!("{acct}:s-pending-idle");
                let mut cmd = Command::new(crate::procs::posix_tool("sleep"));
                crate::os::procs::own_group(&mut cmd);
                cmd.arg("30");
                let child = cmd.spawn().unwrap();
                let pid = child.id();
                std::mem::forget(child);

                let hold = Arc::new(std::sync::atomic::AtomicBool::new(true));
                let trace = Arc::new(Mutex::new(Vec::new()));
                let ct = crate::procs::ChildTree::snapshot(pid, true).with_label(acct).with_reap_gate(hold, trace);
                crate::procs::set_hold_orphan_reaper_for(acct, true);
                assert_eq!(crate::procs::ChildTree::terminate_all_within(vec![ct], Duration::from_millis(40)), vec![crate::procs::CleanupOutcome::Pending]);
                assert!(recovered::is_cleanup_blocked(acct));

                let review = queue::make_as(crate::acp::by_codealong("Review on timed-out tree itself"), Some(super::super::QueueAuthor::Codealong));
                let sess = HandedSession {
                    key: key.clone(),
                    id: "s-pending-idle".into(),
                    cwd: "/w".into(),
                    loaded: true,
                    held: true,
                    running: false,
                    autonomous_busy: false, background_waiting: false,
                    autonomous_at: 0,
                    prompt_id: None,
                    since: 1000,
                    note_seq: 1000,
                    permissions: Vec::new(),
                    queue: vec![review.clone()],
                    queued_items: vec![review.clone()],
                    priority_next: Vec::new(),
                    priority_next_ids: Vec::new(),
                    starting_prompt: None,
                    returned: Vec::new(),
                    pending_model: Some("claude-opus-4-6".into()),
                    pending_effort: None,
                pending_switch_order: (0, 0),
                    after_prompt_switch: None, out_of_turn_permissions: Vec::new(), close_after_turn: false, accept_all: false,
                    text: String::new(),
                    tool: None,
                    error: None,
                    options: Value::Null,
                    no_model: None,
                    remembered: false,
                    remembered_file: None,
                    cut_off: None,
                    not_cut_off: None,
                    cancelled: false,
                    steer_recovery: None,
                    unflushed_pause: None,
                    queue_dirty: false,
                    pending_turn_mark: None,
                    dispatch_idle: true,
                    turn_switch_err: None,
                };
                restore_unreused_sessions_with(acct, vec![sess], crate::procs::CleanupOutcome::Pending, false);
                assert!(recovered::pending_idle_dispatch_keys(|a| a == acct).is_empty(), "pending tree must withhold immediate dispatch");
                {
                    let h = &state().sessions[&key];
                    assert!(h.dispatch_idle, "pending tree must retain dispatch_idle");
                    assert_eq!(h.pending_model.as_deref(), Some("claude-opus-4-6"), "pending tree must retain pending_model");
                    assert_eq!(h.queue.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![review.id.as_str()], "pending tree must retain automated review");
                }
                crate::procs::set_hold_orphan_reaper_for(acct, false);
                assert!(wait_until(Duration::from_secs(5), || !recovered::is_cleanup_blocked(acct) && !crate::procs::pid_alive(pid)));
                // Reconcile if `ON_CLEANUP_SETTLED` wasn't registered yet; either way work must now be scheduled or resumed.
                let _ = recovered::resume_unblocked_idle_dispatches_with(acct, false);
                assert!(has_active_idle_dispatch(&key) || state().sessions[&key].error.is_some());
                clear_active_idle_dispatch(&key);
                state().sessions.remove(&key);
            }

            // 6. Settlement between `take_over_recovered_queues_with(..., false)` and init flush is
            // reconciled by `flush_deferred_idle_dispatches_with` and dispatches once.
            {
                let acct = "test-478-settle-before-init";
                let key = format!("{acct}:s-before-init");
                let prompt_log = dir.join("before-init.log");
                let script = format!(
                    r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/prompt"'*) printf '%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
                    prompt_log.display(),
                );
                let ag = fake_adapter(acct, &script);
                state().sessions.insert(
                    key.clone(),
                    Hosted {
                        account: acct.into(),
                        id: "s-before-init".into(),
                        cwd: "/w".into(),
                        loaded: true,
                        held: true,
                        ..Default::default()
                    },
                );
                // Block account before queue restoration so no `active_idle_dispatches` entry is created.
                crate::procs::set_cleanup_blocked_for_test(acct, true);
                let review = queue::make_as(crate::acp::by_codealong("Review settled before init"), Some(super::super::QueueAuthor::Codealong));
                let rec = HandedRecoveredQueue {
                    key: key.clone(),
                    account: acct.into(),
                    id: "s-before-init".into(),
                    cwd: "/w".into(),
                    queue: vec![review],
                    priority_next: Vec::new(),
                    priority_next_ids: Vec::new(),
                    returned: Vec::new(),
                    clear_turn_began: None,
                    pending_turn_mark: None,
                    dispatch_idle_priority: true,
                    pending_model: None,
                    pending_effort: None,
                    after_prompt_model: None,
                    after_prompt_effort: None,
                    fallback_model: None,
                    fallback_effort: None,
                    after_prompt_model_id: None,
                    after_prompt_effort_id: None,
                    turn_switch_err: None,
                    queue_dirty: false,
                    ..Default::default()
                };
                assert_eq!(take_over_recovered_queues_with(vec![rec], false), 1);
                assert!(recovered::pending_idle_dispatch_keys(|a| a == acct).is_empty());
                assert!(state().sessions[&key].dispatch_idle);

                // Clear block before init flush (simulating reaper settlement before `acp::init`
                // registered `ON_CLEANUP_SETTLED`): `flush_deferred_idle_dispatches_with` must
                // reconcile `h.dispatch_idle` and dispatch the held review!
                crate::procs::set_cleanup_blocked_for_test(acct, false);
                assert_eq!(
                    flush_deferred_idle_dispatches_with(|a| a == acct, |_, _| Err(anyhow::anyhow!("loaded adapter used"))),
                    1,
                    "init flush must reconcile sessions whose cleanup settled before callback registration"
                );
                assert!(
                    wait_until(Duration::from_secs(5), || std::fs::read_to_string(&prompt_log).is_ok_and(|s| s.contains("Review settled before init"))),
                    "reconciled pre-init settlement must dispatch held review"
                );
                assert!(ag.client.abort());
                clear_active_idle_dispatch(&key);
                super::super::remember::clear_unflushed_queue(&key);
                state().agents.remove(acct);
                state().sessions.remove(&key);
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// PR #488 review #1: A resumed turn with a buffered `end_turn` settles cleanly WITHOUT
    /// applying pending switches or taking the next queued prompt while a sibling cleanup is held
    /// in `CleanupTracker.pending`; once that sibling cleanup verifies, the queued prompt runs.
    #[test]
    fn pr488_resumed_turn_with_buffered_end_turn_waits_for_cleanup_gate() {
        if !crate::os::procs::supports_pipe_handover() {
            return;
        }
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        crate::procs::set_on_cleanup_settled(on_cleanup_settled);
        let dir = crate::store::test_dir("acp-pr488-resumed-gate");
        let acct = "test-488-resumed-gate";
        let key = format!("{acct}:s-resumed");
        let prompt_log = dir.join("resumed-followup.log");
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/prompt"'*) printf '%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; *'"method":"session/set_config_option"'*) printf 'switch:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{}}}}";; esac; done"#,
            prompt_log.display(),
            prompt_log.display(),
        );
        let ag = fake_adapter(acct, &script);
        let turn = Claim::already_sent();
        let mut h = Hosted {
            account: acct.into(),
            id: "s-resumed".into(),
            cwd: "/w".into(),
            loaded: true,
            held: true,
            running: true,
            turn: Some(turn),
            prompt_id: Some(7),
            since: 1000,
            note_seq: 1000,
            ..Default::default()
        };
        let review = queue::enqueue(&mut h, crate::acp::by_codealong("Followup gated behind sibling cleanup"), Some(super::super::QueueAuthor::Codealong));
        state().sessions.insert(key.clone(), h);

        // Hold a verifiable sibling tree in `CleanupTracker.pending` before takeover.
        let mut scmd = Command::new(crate::procs::posix_tool("sleep"));
        crate::os::procs::own_group(&mut scmd);
        scmd.arg("30");
        let schild = scmd.spawn().unwrap();
        let spid = schild.id();
        std::mem::forget(schild);
        let hold = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let trace = Arc::new(Mutex::new(Vec::new()));
        let ct = crate::procs::ChildTree::snapshot(spid, true).with_label(acct).with_reap_gate(hold, trace);
        crate::procs::set_hold_orphan_reaper_for(acct, true);
        assert_eq!(crate::procs::ChildTree::terminate_all_within(vec![ct], Duration::from_millis(40)), vec![crate::procs::CleanupOutcome::Pending]);
        assert!(recovered::is_cleanup_blocked(acct));

        let rpc_h = ag.client.hand_over().unwrap();
        state().agents.remove(acct);
        state().sessions.remove(&key);
        let buffered_end_turn = b"{\"jsonrpc\":\"2.0\",\"id\":7,\"result\":{\"stopReason\":\"end_turn\"}}\n".to_vec();
        let live_handed = Handed {
            account: acct.into(),
            who: None,
            packages: None,
            told: Some(client_capabilities()),
            pid: rpc_h.pid,
            own_group: rpc_h.own_group,
            escaped_procs: Vec::new(),
            verification_incomplete: false,
            caps: json!({ "sessionCapabilities": { "resume": {} } }),
            next_id: 8,
            pending_ids: vec![7],
            unread: buffered_end_turn,
            sessions: vec![HandedSession {
                key: key.clone(),
                id: "s-resumed".into(),
                cwd: "/w".into(),
                loaded: true,
                held: true,
                running: true,
                autonomous_busy: false, background_waiting: false,
                autonomous_at: 0,
                prompt_id: Some(7),
                since: 1000,
                note_seq: 1000,
                permissions: Vec::new(),
                queue: vec![review.clone().into()],
                queued_items: vec![review.clone().into()],
                priority_next: Vec::new(),
                priority_next_ids: Vec::new(),
                starting_prompt: None,
                returned: Vec::new(),
                pending_model: None,
                pending_effort: None,
                pending_switch_order: (0, 0),
                after_prompt_switch: None, out_of_turn_permissions: Vec::new(), close_after_turn: false, accept_all: false,
                text: String::new(),
                tool: None,
                error: None,
                options: Value::Null,
                no_model: None,
                remembered: false,
                remembered_file: None,
                cut_off: None,
                not_cut_off: None,
                cancelled: false,
                steer_recovery: None,
                unflushed_pause: None,
                queue_dirty: false,
                pending_turn_mark: None,
                dispatch_idle: false,
                turn_switch_err: None,
            }],
            stdin_fd: rpc_h.stdin_fd,
            stdout_fd: rpc_h.stdout_fd,
            watcher: rpc_h.watcher,
            lifeline_fd: rpc_h.lifeline_fd,
        };
        assert_eq!(take_over_with(vec![live_handed], true), 1);
        // Existing turn settles to idle cleanly WITHOUT sending the queued follow-up while blocked.
        assert!(wait_until(Duration::from_secs(5), || !state().sessions[&key].running), "buffered end_turn must settle existing turn");
        std::thread::sleep(Duration::from_millis(120));
        assert!(!prompt_log.exists(), "resumed turn must NOT take follow-up prompt while sibling cleanup is pending");
        assert!(state().sessions[&key].dispatch_idle, "held follow-up must arm dispatch_idle for settlement");
        assert_eq!(state().sessions[&key].queue.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![review.id.as_str()]);

        // Release sibling reaper -> once verified, `on_cleanup_settled` dispatches the held review!
        crate::procs::set_hold_orphan_reaper_for(acct, false);
        assert!(
            wait_until(Duration::from_secs(5), || {
                !recovered::is_cleanup_blocked(acct)
                    && !crate::procs::pid_alive(spid)
                    && std::fs::read_to_string(&prompt_log).is_ok_and(|s| s.contains("Followup gated behind sibling cleanup"))
            }),
            "settling sibling cleanup must dispatch held follow-up from resumed turn"
        );
        if let Some(live) = state().agents.remove(acct) {
            assert!(live.client.abort());
        }
        clear_active_idle_dispatch(&key);
        state().sessions.remove(&key);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// PR #488 review #2: A writable adapter skipped because session A has a control RPC preserves
    /// running sibling session B's queued automated review, user follow-up, and pending model
    /// switch behind session B's verified cut (rather than draining them through `return_waiting`).
    #[test]
    fn pr488_writable_skipped_running_sibling_preserves_queue_behind_verified_cut() {
        if !crate::os::procs::supports_pipe_handover() {
            return;
        }
        let dir = crate::store::test_dir("acp-pr488-writable-sibling");
        let acct = "test-488-writable-sibling";
        let key_a = format!("claude:{acct}:s-control");
        let key_b = format!("claude:{acct}:s-running");
        let hosted_path = dir.join("hosted.json");
        let rem_b = super::super::Remembered::new(Harness::Claude, acct.into(), "s-running".into(), "/w".into());
        super::super::remember_in(&hosted_path, rem_b).unwrap();

        let cmd = super::super::tests::stand_in_sh("sleep 30");
        let client = rpc::Client::spawn_grouped(cmd, rpc::Stderr::Tail, rpc::Wire::JsonRpc2, |_, _| {}).unwrap();
        let ag = Arc::new(Agent {
            account: acct.into(),
            who: None,
            packages: None,
            told: Some(client_capabilities()),
            client,
            caps: Mutex::new(Value::Null),
            leases: std::sync::atomic::AtomicUsize::new(0),
        });
        let pid = ag.client.pid();
        let sess_a = Hosted { account: acct.into(), id: "s-control".into(), cwd: "/w".into(), loaded: true, held: true, loading: 1, ..Default::default() };
        let mut sess_b = Hosted {
            account: acct.into(),
            id: "s-running".into(),
            cwd: "/w".into(),
            loaded: true,
            held: true,
            running: true,
            turn: Some(Claim::already_sent()),
            prompt_id: Some(1),
            since: 1000,
            note_seq: 1000,
            pending_model: Some("claude-opus-4-6".into()),
            remembered: true,
            remembered_file: Some(hosted_path.clone()),
            ..Default::default()
        };
        let review = queue::enqueue(&mut sess_b, crate::acp::by_codealong("Review queued on running sibling"), Some(super::super::QueueAuthor::Codealong));
        let user = queue::enqueue(&mut sess_b, "User queued on running sibling".into(), Some(super::super::QueueAuthor::User));
        {
            let mut st = state();
            st.agents.insert(acct.into(), ag);
            st.sessions.insert(key_a.clone(), sess_a);
            st.sessions.insert(key_b.clone(), sess_b);
        }
        let (handed, _recovered) = hand_over_with(|a| a == acct);
        assert!(handed.is_empty());
        assert!(!crate::procs::pid_alive(pid), "writable skipped adapter must be cleanly aborted");
        {
            let hb = &state().sessions[&key_b];
            assert_eq!(hb.cut_off, Some(1000), "running sibling must record verified cut_off");
            assert_eq!(hb.pending_model.as_deref(), Some("claude-opus-4-6"), "running sibling must preserve pending_model behind verified cut");
            let qids: Vec<&str> = hb.queue.iter().map(|m| m.id.as_str()).collect();
            assert!(qids.contains(&review.id.as_str()), "automated follow-up must stay queued behind verified cut: {qids:?}");
            assert!(qids.contains(&user.id.as_str()), "user follow-up must stay queued behind verified cut: {qids:?}");
            assert!(hb.returned.is_empty(), "verified cut must not demote queued user follow-up to returned");
        }
        let disk = super::super::remember::load_remembered_in(&hosted_path, 2000);
        assert_eq!(disk[0].turn, Some(1000));
        assert_eq!(disk[0].queue.len(), 2, "persisted hosted.json must keep both follow-ups behind verified cut");
        state().sessions.remove(&key_a);
        state().sessions.remove(&key_b);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// PR #488 review #3: Successful reattachment transfers `pre_snap`'s freshly captured live
    /// escaped worker into the live `Owner::Handed(ProcessTree)` so a subsequent handover and
    /// abort keep and kill it even if it reparents.
    #[test]
    fn pr488_reattach_carries_pre_snap_escaped_worker() {
        if !crate::os::procs::supports_pipe_handover() {
            return;
        }
        let dir = crate::store::test_dir("acp-pr488-presnap-worker");
        let acct = "test-488-presnap-worker";
        let wfile = dir.join("worker.pid");
        let script = format!(
            "if command -v setsid >/dev/null 2>&1; then setsid sleep 30 </dev/null >/dev/null 2>&1 & else set -m; sleep 30 </dev/null >/dev/null 2>&1 & fi; echo $! > '{}'; sleep 30",
            wfile.display()
        );
        let cmd = super::super::tests::stand_in_sh(&script);
        let client = rpc::Client::spawn_grouped(cmd, rpc::Stderr::Tail, rpc::Wire::JsonRpc2, |_, _| {}).unwrap();
        let pid = client.pid();
        let ag = Arc::new(Agent {
            account: acct.into(),
            who: None,
            packages: None,
            told: Some(client_capabilities()),
            client,
            caps: Mutex::new(Value::Null),
            leases: std::sync::atomic::AtomicUsize::new(0),
        });
        assert!(wait_until(Duration::from_secs(5), || {
            std::fs::read_to_string(&wfile)
                .ok()
                .and_then(|s| s.trim().parse::<u32>().ok())
                .is_some_and(|w| crate::procs::pid_alive(w) && crate::os::procs::group_of(w) != Some(pid))
        }));
        let wpid: u32 = std::fs::read_to_string(&wfile).unwrap().trim().parse().unwrap();
        state().agents.insert(acct.into(), ag);

        // First handover has empty `escaped_procs`; `take_over`'s `pre_snap` captures `wpid` and
        // seeds it into the live reattached `Owner::Handed(ProcessTree)`.
        let (handed1, _) = hand_over_with(|a| a == acct);
        assert_eq!(handed1.len(), 1);
        assert!(handed1[0].escaped_procs.is_empty());
        assert_eq!(take_over_with(handed1, false), 1);

        // Second handover must already carry `wpid` captured by `pre_snap` during reattachment.
        let (handed2, _) = hand_over_with(|a| a == acct);
        assert_eq!(handed2.len(), 1);
        assert!(handed2[0].escaped_procs.iter().any(|&(p, _)| p == wpid), "reattached owner must carry pre_snap's escaped worker {wpid}");
        assert_eq!(take_over_with(handed2, false), 1);
        let live = state().agents.remove(acct).unwrap();
        assert!(live.client.abort());
        assert!(wait_until(Duration::from_secs(5), || !crate::procs::pid_alive(wpid)), "abort must kill pre_snap's escaped worker {wpid}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// PR #488 review #4: A handed live adapter with an unloaded (`held: true, loaded: false`)
    /// idle session taken over before `acp::init` (`notify_ready == false`) defers its dispatch
    /// cleanly until init and sends its automated prompt once (instead of failing `in_app()`).
    #[test]
    fn pr488_unloaded_handed_idle_session_defers_until_init() {
        if !crate::os::procs::supports_pipe_handover() {
            return;
        }
        let dir = crate::store::test_dir("acp-pr488-unloaded-defer");
        let acct = "test-488-unloaded-defer";
        let key = format!("claude:{acct}:s-unloaded");
        let cmd = super::super::tests::stand_in_sh("sleep 30");
        let client = rpc::Client::spawn_grouped(cmd, rpc::Stderr::Tail, rpc::Wire::JsonRpc2, |_, _| {}).unwrap();
        let rpc_h = client.hand_over().unwrap();
        let review = queue::make_as(crate::acp::by_codealong("Deferred unloaded idle review"), Some(super::super::QueueAuthor::Codealong));
        let handed = Handed {
            account: acct.into(),
            who: None,
            packages: None,
            told: Some(client_capabilities()),
            pid: rpc_h.pid,
            own_group: rpc_h.own_group,
            escaped_procs: Vec::new(),
            verification_incomplete: false,
            caps: json!({ "sessionCapabilities": { "resume": {} } }),
            next_id: 1,
            pending_ids: Vec::new(),
            unread: Vec::new(),
            sessions: vec![HandedSession {
                key: key.clone(),
                id: "s-unloaded".into(),
                cwd: "/w".into(),
                loaded: false,
                held: true,
                running: false,
                autonomous_busy: false, background_waiting: false,
                autonomous_at: 0,
                prompt_id: None,
                since: 1000,
                note_seq: 1000,
                permissions: Vec::new(),
                queue: vec![review.clone().into()],
                queued_items: vec![review.clone().into()],
                priority_next: Vec::new(),
                priority_next_ids: Vec::new(),
                starting_prompt: None,
                returned: Vec::new(),
                pending_model: None,
                pending_effort: None,
                pending_switch_order: (0, 0),
                after_prompt_switch: None, out_of_turn_permissions: Vec::new(), close_after_turn: false, accept_all: false,
                text: String::new(),
                tool: None,
                error: None,
                options: Value::Null,
                no_model: None,
                remembered: false,
                remembered_file: None,
                cut_off: None,
                not_cut_off: None,
                cancelled: false,
                steer_recovery: None,
                unflushed_pause: None,
                queue_dirty: false,
                pending_turn_mark: None,
                dispatch_idle: true,
                turn_switch_err: None,
            }],
            stdin_fd: rpc_h.stdin_fd,
            stdout_fd: rpc_h.stdout_fd,
            watcher: rpc_h.watcher,
            lifeline_fd: rpc_h.lifeline_fd,
        };
        assert_eq!(take_over_with(vec![handed], false), 1);
        assert_eq!(recovered::pending_idle_dispatch_keys(|a| a == acct), vec![key.clone()], "unloaded handed idle session must defer until acp::init");
        assert_eq!(state().sessions[&key].queue.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![review.id.as_str()]);

        if let Some(live) = state().agents.remove(acct) {
            assert!(live.client.abort());
        }
        clear_active_idle_dispatch(&key);
        state().sessions.remove(&key);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// PR #488 review #5, #6, #7, #8:
    /// - #5: Cut-off hosted PR reviewer stays pending while account cleanup is blocked, then emits
    ///   `Job::CarryOn` once cleanup settles.
    /// - #6: `reconnect::cut_turns` reflects cleanup-blocked state so settlement changes
    ///   `board_hash` on an otherwise unchanged board.
    /// - #7: `overlay_at` clearing `autonomous_busy` retries held `dispatch_idle` work.
    /// - #8: `Continuer::due` scopes `cleanup_blocked` to hosted cuts only, leaving unrelated
    ///   terminal sessions on the same account eligible.
    #[test]
    fn pr488_cleanup_gate_covers_autoreview_cut_turns_terminal_exemption_and_autonomous_idle() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let dir = crate::store::test_dir("acp-pr488-gates");

        // #6 & #8: `cut_turns` changes on settlement & terminal session on same account is NOT blocked.
        {
            let acct = "test-488-terminal-vs-hosted";
            let hosted_key = format!("claude:{acct}:s-hosted");
            let term_key = format!("claude:{acct}:s-term");
            let mut board = crate::model::Board::default();
            let hosted_sess = crate::model::Session {
                account: acct.into(),
                hosted: true,
                live: false,
                status: crate::model::Status::Error,
                title: "s-hosted".into(),
                cut_off: Some(1000),
                ..crate::fixtures::session(&hosted_key)
            };
            let term_sess = crate::model::Session {
                account: acct.into(),
                hosted: false,
                live: false,
                status: crate::model::Status::Error,
                title: "s-term".into(),
                cut_off: Some(1000),
                last_activity: 1000,
                ..crate::fixtures::session(&term_key)
            };
            let mut lane = crate::model::Lane::new("/w", "p", "r");
            lane.sessions.push(hosted_sess);
            lane.sessions.push(term_sess);
            board.lanes.push(lane);

            crate::procs::set_cleanup_blocked_for_test(acct, true);
            let before = crate::reconnect::cut_turns(&board);
            assert_eq!(before.len(), 1);
            assert!(before[0].3, "cut_turns must include blocked=true while account cleanup is blocked");

            let mut continuer = crate::reconnect::Continuer::default();
            continuer.ended_with_server(vec![term_key.clone()], 1500);
            let due_blocked = continuer.due(&board, 2000, true);
            let due_keys: Vec<&str> = due_blocked.jobs.iter().map(|j| j.session.as_str()).collect();
            assert_eq!(due_keys, vec![term_key.as_str()], "terminal cut-off must NOT be blocked by ACP cleanup while hosted cut-off IS withheld");

            crate::procs::set_cleanup_blocked_for_test(acct, false);
            let after = crate::reconnect::cut_turns(&board);
            assert_ne!(before, after, "settlement must change cut_turns (and therefore board_hash) on an otherwise unchanged board");
            assert!(!after[0].3);
            let due_clear = continuer.due(&board, 2500, true);
            assert!(due_clear.jobs.iter().any(|j| j.session == hosted_key), "hosted cut-off must schedule once cleanup clears");
        }

        // #7: `overlay_at` clearing `autonomous_busy` retries held `dispatch_idle` queued work.
        {
            let acct = "test-488-autonomous-idle-resume";
            let key = format!("{acct}:s-auto");
            let prompt_log = dir.join("auto-resumed.log");
            let script = format!(
                r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/prompt"'*) printf '%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
                prompt_log.display(),
            );
            let ag = super::super::tests::stand_in(acct, &script, &dir);
            let mut h = Hosted {
                account: acct.into(),
                id: "s-auto".into(),
                cwd: "/w".into(),
                loaded: true,
                held: true,
                running: false,
                autonomous_busy: true,
                autonomous_at: 1000,
                dispatch_idle: true,
                ..Default::default()
            };
            queue::enqueue(&mut h, crate::acp::by_codealong("Queued prompt after autonomous turn"), Some(super::super::QueueAuthor::Codealong));
            state().sessions.insert(key.clone(), h);

            let mut board_sess = crate::model::Session {
                account: acct.into(),
                hosted: true,
                live: false,
                status: crate::model::Status::Idle,
                title: "s-auto".into(),
                ..crate::fixtures::session(&key)
            };
            super::super::overlay_at(&mut board_sess, 2000, 2000);
            assert!(!state().sessions[&key].autonomous_busy);
            assert!(
                wait_until(Duration::from_secs(5), || std::fs::read_to_string(&prompt_log).is_ok_and(|s| s.contains("Queued prompt after autonomous turn"))),
                "clearing autonomous_busy in overlay_at must resume held dispatch_idle work"
            );
            assert!(ag.client.abort());
            clear_active_idle_dispatch(&key);
            state().agents.remove(acct);
            state().sessions.remove(&key);
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unreused_restore_honors_newer_disk_stop_dedupes_dispatched_drafts_and_reconciles_restore_active() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let dir = crate::store::test_dir("unreused-restore-454");

        // 1. Older snapshot's `dispatch_idle: true` must not override a newer Stop on disk.
        let acct_stop = "test-unreused-newer-stop";
        let path_stop = dir.join("hosted-stop.json");
        let key_stop = super::super::key_of(Harness::Antigravity, acct_stop, "s-stop");
        let mut rem_stop = super::super::remember::Remembered::new(Harness::Antigravity, acct_stop.into(), "s-stop".into(), "/w".into());
        rem_stop.paused_turn = Some(2000);
        rem_stop.paused_at = Some(2000);
        super::super::remember::remember_in(&path_stop, rem_stop).unwrap();
        let cold_stop = super::super::remember::load_remembered_in(&path_stop, 2500)[0].clone().into_hosted(2500);
        state().sessions.insert(key_stop.clone(), Hosted { remembered_file: Some(path_stop.clone()), ..cold_stop });
        let auto_q = queue::make_as(crate::acp::by_codealong("Stale automated prompt"), Some(queue::QueueAuthor::Codealong));
        let user_q = queue::make_as("Stale user prompt".into(), Some(queue::QueueAuthor::User));
        let sess_stop = HandedSession {
            key: key_stop.clone(),
            id: "s-stop".into(),
            cwd: "/w".into(),
            loaded: true,
            held: true,
            running: false,
            autonomous_busy: false, background_waiting: false,
            autonomous_at: 0,
            prompt_id: None,
            since: 1000,
            note_seq: 1000,
            permissions: Vec::new(),
            queue: vec![auto_q.clone(), user_q.clone()],
            queued_items: vec![auto_q, user_q.clone()],
            priority_next: Vec::new(),
            priority_next_ids: Vec::new(),
            starting_prompt: None,
            returned: Vec::new(),
            pending_model: None,
            pending_effort: None,
                pending_switch_order: (0, 0),
            text: String::new(),
            tool: None,
            error: None,
            options: Value::Null,
            no_model: None,
            remembered: true,
            remembered_file: Some(path_stop.clone()),
            cut_off: None,
            not_cut_off: None,
            cancelled: false,
            steer_recovery: None,
            unflushed_pause: None,
            queue_dirty: false,
            pending_turn_mark: None,
            dispatch_idle: true,
            turn_switch_err: None,
            after_prompt_switch: None, out_of_turn_permissions: Vec::new(), close_after_turn: false, accept_all: false,
        };
        assert!(restore_unreused_sessions_with(acct_stop, vec![sess_stop], crate::procs::CleanupOutcome::Verified, false));
        assert!(pending_idle_dispatch_keys(|a| a == acct_stop).is_empty(), "newer Stop on disk must prevent scheduling stale dispatch_idle");
        {
            let h = &state().sessions[&key_stop];
            assert!(h.queue.is_empty() && h.priority_next.is_empty() && !h.dispatch_idle);
            assert_eq!(h.returned.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![user_q.id.as_str()]);
        }

        // 2. Cold idle disk row moves queued user prompt Q into `prev.returned` alongside an
        // unrelated returned draft D: keeping Q runnable must remove Q from `returned` while
        // preserving D intact.
        let acct_dedupe = "test-unreused-dedupe-returned";
        let path_dedupe = dir.join("hosted-dedupe.json");
        let key_dedupe = super::super::key_of(Harness::Antigravity, acct_dedupe, "s-dedupe");
        let q_user = queue::make_as("Runnable queued user prompt".into(), Some(queue::QueueAuthor::User));
        let d_unrelated = QueuedMessage::new("acp-q-unrelated-1", 500, "Unrelated returned draft");
        let mut rem_dedupe = super::super::remember::Remembered::new(Harness::Antigravity, acct_dedupe.into(), "s-dedupe".into(), "/w".into());
        rem_dedupe.queue = vec![q_user.clone()];
        rem_dedupe.returned = vec![d_unrelated.clone()];
        super::super::remember::remember_in(&path_dedupe, rem_dedupe).unwrap();
        let cold_dedupe = super::super::remember::load_remembered_in(&path_dedupe, 2500)[0].clone().into_hosted(2500);
        assert_eq!(cold_dedupe.returned.len(), 2, "cold idle load places both D and Q in prev.returned");
        state().sessions.insert(key_dedupe.clone(), Hosted { remembered_file: Some(path_dedupe.clone()), ..cold_dedupe });
        let sess_dedupe = HandedSession {
            key: key_dedupe.clone(),
            id: "s-dedupe".into(),
            cwd: "/w".into(),
            loaded: true,
            held: true,
            running: false,
            autonomous_busy: false, background_waiting: false,
            autonomous_at: 0,
            prompt_id: None,
            since: 1000,
            note_seq: 1000,
            permissions: Vec::new(),
            queue: vec![q_user.clone()],
            queued_items: vec![q_user.clone()],
            priority_next: Vec::new(),
            priority_next_ids: Vec::new(),
            starting_prompt: None,
            returned: Vec::new(),
            pending_model: None,
            pending_effort: None,
                pending_switch_order: (0, 0),
            text: String::new(),
            tool: None,
            error: None,
            options: Value::Null,
            no_model: None,
            remembered: true,
            remembered_file: Some(path_dedupe.clone()),
            cut_off: None,
            not_cut_off: None,
            cancelled: false,
            steer_recovery: None,
            unflushed_pause: None,
            queue_dirty: false,
            pending_turn_mark: None,
            dispatch_idle: true,
            turn_switch_err: None,
            after_prompt_switch: None, out_of_turn_permissions: Vec::new(), close_after_turn: false, accept_all: false,
        };
        assert!(restore_unreused_sessions_with(acct_dedupe, vec![sess_dedupe], crate::procs::CleanupOutcome::Verified, false));
        assert_eq!(pending_idle_dispatch_keys(|a| a == acct_dedupe), vec![key_dedupe.clone()]);
        {
            let h = &state().sessions[&key_dedupe];
            assert_eq!(h.queue.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![q_user.id.as_str()]);
            assert_eq!(h.returned, vec![d_unrelated], "dispatched Q must be removed from returned while unrelated D survives");
        }
        clear_active_idle_dispatch(&key_dedupe);

        // 3. Disk turn 2000 + handed cut 1000 + `RestoreActive { expected: 2000, restore: 1000 }`
        // must reconcile to 1000 in BOTH memory (`h.cut_off`) and on disk (`hosted.json` `turn`).
        let acct_ra = "test-unreused-reconcile-restore-active";
        let path_ra = dir.join("hosted-ra.json");
        let key_ra = super::super::key_of(Harness::Antigravity, acct_ra, "s-ra");
        let mut rem_ra = super::super::remember::Remembered::new(Harness::Antigravity, acct_ra.into(), "s-ra".into(), "/w".into());
        rem_ra.turn = Some(2000);
        super::super::remember::remember_in(&path_ra, rem_ra).unwrap();
        let cold_ra = super::super::remember::load_remembered_in(&path_ra, 2500)[0].clone().into_hosted(2500);
        assert_eq!(cold_ra.cut_off, Some(2000));
        state().sessions.insert(key_ra.clone(), Hosted { remembered_file: Some(path_ra.clone()), ..cold_ra });
        let sess_ra = HandedSession {
            key: key_ra.clone(),
            id: "s-ra".into(),
            cwd: "/w".into(),
            loaded: true,
            held: true,
            running: false,
            autonomous_busy: false, background_waiting: false,
            autonomous_at: 0,
            prompt_id: None,
            since: 1000,
            note_seq: 2000,
            permissions: Vec::new(),
            queue: Vec::new(),
            queued_items: Vec::new(),
            priority_next: Vec::new(),
            priority_next_ids: Vec::new(),
            starting_prompt: None,
            returned: Vec::new(),
            pending_model: None,
            pending_effort: None,
                pending_switch_order: (0, 0),
            text: String::new(),
            tool: None,
            error: None,
            options: Value::Null,
            no_model: None,
            remembered: true,
            remembered_file: Some(path_ra.clone()),
            cut_off: Some(1000),
            not_cut_off: None,
            cancelled: false,
            steer_recovery: None,
            unflushed_pause: None,
            queue_dirty: false,
            pending_turn_mark: Some((2000, TurnMark::RestoreActive { expected: 2000, restore: 1000 })),
            dispatch_idle: false,
            turn_switch_err: None,
            after_prompt_switch: None, out_of_turn_permissions: Vec::new(), close_after_turn: false, accept_all: false,
        };
        assert!(restore_unreused_sessions_with(acct_ra, vec![sess_ra], crate::procs::CleanupOutcome::Verified, false));
        assert_eq!(state().sessions[&key_ra].cut_off, Some(1000), "in-memory cut_off must match RestoreActive restore=1000");
        let disk_ra = super::super::remember::load_remembered_in(&path_ra, 2600);
        assert_eq!(disk_ra[0].turn, Some(1000), "on-disk turn must match RestoreActive restore=1000");

        for k in [key_stop, key_dedupe, key_ra] {
            state().sessions.remove(&k);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ordinary_send_blocked_in_resume_carries_queued_automated_followup_across_handover() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-ordinary-resume-queued-auto-handover";
        let dir = crate::store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = super::super::key_of(Harness::Antigravity, acct, "s1");
        let rem = super::super::remember::Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned());
        super::super::remember::remember_in(&hosted_path, rem).unwrap();

        let saw_resume = dir.join("saw_resume");
        let resume_gate = dir.join("resume_gate");
        let script1 = format!(
            r#"
parent=$$
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/resume"'*)
            : > '{saw}'
            while [ ! -f '{gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{}}}}"
            ;;
        *'"method":"session/prompt"'*)
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
            ;;
    esac
done
"#,
            saw = saw_resume.display(),
            gate = resume_gate.display(),
        );
        let ag1 = super::super::tests::stand_in(acct, &script1, &dir);
        *ag1.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let cold = super::super::remember::load_remembered_in(&hosted_path, 2000)[0].clone().into_hosted(2000);
        state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold });
        let a_cfg = super::super::tests::test_account(acct, "antigravity");
        let (a_bg, k_bg) = (a_cfg.clone(), key.clone());
        let send_t = std::thread::spawn(move || super::super::send(&a_bg, &k_bg, "Ordinary direct prompt", None));
        assert!(wait_until(Duration::from_secs(5), || saw_resume.exists()));

        let auto_text = crate::acp::by_codealong("Automated follow-up behind ordinary resume");
        let q = super::super::send_as(&a_cfg, &key, &auto_text, None, Some(queue::QueueAuthor::Codealong)).unwrap();
        assert!(q.queued.is_some());
        assert!(state().sessions[&key].starting_prompt.is_none());

        assert!(any_running());
        let (handed, recovered) = hand_over_with(|a| a == acct);
        assert!(handed.is_empty());
        assert_eq!(recovered.len(), 1, "queued automated follow-up behind ordinary resume must be carried");
        assert!(recovered[0].dispatch_idle_priority);
        assert_eq!(recovered[0].queue.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec![auto_text.as_str()]);

        std::fs::write(&resume_gate, "go").unwrap();
        ag1.client.abort();
        let _ = send_t.join().unwrap();
        drop(ag1);
        state().agents.remove(acct);

        let log2 = dir.join("replacement.log");
        let script2 = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{}}}}";; *'"method":"session/prompt"'*) printf '%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            log2.display(),
        );
        let ag2 = super::super::tests::stand_in(acct, &script2, &dir);
        *ag2.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let cold2 = super::super::remember::load_remembered_in(&hosted_path, 3000)[0].clone().into_hosted(3000);
        state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold2 });
        let round_tripped: Vec<HandedRecoveredQueue> = serde_json::from_str(&serde_json::to_string(&recovered).unwrap()).unwrap();
        assert_eq!(take_over_recovered_queues_with(round_tripped, false), 1);
        assert_eq!(flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_cfg.clone())), 1);
        assert!(wait_until(Duration::from_secs(5), || {
            !state().sessions[&key].running && std::fs::read_to_string(&log2).is_ok_and(|s| s.contains("Automated follow-up behind ordinary resume"))
        }));
        assert_eq!(std::fs::read_to_string(&log2).unwrap().lines().count(), 1);
        drop(ag2);
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    #[test]
    fn ordinary_cold_send_blocked_in_initialize_carries_queued_automated_followup_across_handover() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-cold-send-blocked-in-initialize";
        let dir = crate::store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = super::super::key_of(Harness::Antigravity, acct, "s1");
        let rem = super::super::remember::Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned());
        super::super::remember::remember_in(&hosted_path, rem).unwrap();

        let saw_init = dir.join("saw_init");
        let init_gate = dir.join("init_gate");
        let script_file = dir.join("fake-acp-init.sh");
        std::fs::write(
            &script_file,
            format!(
                r#"#!/bin/sh
parent=$$
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"initialize"'*)
            : > '{saw}'
            while [ ! -f '{gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
            exit 1
            ;;
    esac
done
"#,
                saw = saw_init.display(),
                gate = init_gate.display(),
            ),
        )
        .unwrap();
        let acp_cmd = format!("sh '{}'", script_file.display());
        let a_cfg = super::super::tests::test_account_with_acp(acct, "antigravity", &acp_cmd);
        let cold = super::super::remember::load_remembered_in(&hosted_path, 2000)[0].clone().into_hosted(2000);
        state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold });

        let (a_bg, k_bg) = (a_cfg.clone(), key.clone());
        let send_t = std::thread::spawn(move || super::super::send(&a_bg, &k_bg, "Cold send in initialize", None));
        assert!(wait_until(Duration::from_secs(5), || saw_init.exists()));
        assert!(!state().agents.contains_key(acct), "adapter must not be registered before initialize finishes");
        assert!(!has_active_idle_dispatch(&key), "ordinary cold send has no active idle dispatch");

        let auto_text = crate::acp::by_codealong("Automated follow-up during initialize");
        let q = super::super::send_as(&a_cfg, &key, &auto_text, None, Some(queue::QueueAuthor::Codealong)).unwrap();
        assert!(q.queued.is_some());

        assert!(any_running());
        let (handed, recovered) = hand_over_with(|a| a == acct);
        assert!(handed.is_empty());
        assert_eq!(recovered.len(), 1, "unregistered cold send in initialize must still carry queued automated follow-up");
        assert!(recovered[0].dispatch_idle_priority);
        assert_eq!(recovered[0].queue.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec![auto_text.as_str()]);

        std::fs::write(&init_gate, "go").unwrap();
        let _ = send_t.join().unwrap();

        let log2 = dir.join("after-init-ho.log");
        let script2 = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{}}}}";; *'"method":"session/prompt"'*) printf '%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            log2.display(),
        );
        let ag2 = super::super::tests::stand_in(acct, &script2, &dir);
        *ag2.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let cold2 = super::super::remember::load_remembered_in(&hosted_path, 3000)[0].clone().into_hosted(3000);
        state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold2 });
        let round_tripped: Vec<HandedRecoveredQueue> = serde_json::from_str(&serde_json::to_string(&recovered).unwrap()).unwrap();
        let a_repl = super::super::tests::test_account(acct, "antigravity");
        assert_eq!(take_over_recovered_queues_with(round_tripped, false), 1);
        assert_eq!(flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_repl.clone())), 1);
        assert!(wait_until(Duration::from_secs(5), || {
            !state().sessions[&key].running && std::fs::read_to_string(&log2).is_ok_and(|s| s.contains("Automated follow-up during initialize"))
        }));
        drop(ag2);
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    #[test]
    fn blocked_recovered_queue_does_not_leak_switches_or_switch_error_to_next_send() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-blocked-recovered-no-switch-leak";
        let dir = crate::store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = super::super::key_of(Harness::Antigravity, acct, "s1");
        let mut rem = super::super::remember::Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned());
        rem.paused_turn = Some(2000);
        rem.paused_at = Some(2000);
        super::super::remember::remember_in(&hosted_path, rem).unwrap();

        let cold = super::super::remember::load_remembered_in(&hosted_path, 2500)[0].clone().into_hosted(2500);
        state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold });
        let old_prompt = queue::make_as("Old queued prompt".into(), Some(queue::QueueAuthor::User));
        let carried = HandedRecoveredQueue {
            key: key.clone(),
            account: acct.into(),
            id: "s1".into(),
            cwd: dir.to_string_lossy().into_owned(),
            queue: vec![old_prompt.clone()],
            dispatch_idle_priority: true,
            pending_model: Some("opus".into()),
            pending_effort: Some("high".into()),
            after_prompt_model: Some("haiku".into()),
            after_prompt_effort: Some("low".into()),
            turn_switch_err: Some("Queued switch failed: old error.".into()),
            ..Default::default()
        };
        assert_eq!(take_over_recovered_queues_with(vec![carried], false), 1);
        {
            let h = &state().sessions[&key];
            assert!(h.queue.is_empty());
            assert_eq!(h.returned.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![old_prompt.id.as_str()]);
            assert_eq!(h.pending_model, None, "blocked snapshot must not restore pending_model");
            assert_eq!(h.pending_effort, None, "blocked snapshot must not restore pending_effort");
            assert_eq!(h.after_prompt_switch, None, "blocked snapshot must not restore after_prompt_switch");
            assert_eq!(h.turn_switch_err, None, "blocked snapshot must not restore turn_switch_err");
        }

        let log = dir.join("fresh-send.log");
        let opts = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"},{"value":"haiku"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"low"},{"value":"medium"},{"value":"high"}]}]"#;
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/set_config_option"'*) printf 'SET:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            opts.replace('"', r#"\""#),
            log.display(),
            opts.replace('"', r#"\""#),
            log.display(),
        );
        let ag = super::super::tests::stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let a_cfg = super::super::tests::test_account(acct, "antigravity");
        super::super::send(&a_cfg, &key, "Fresh manual prompt", None).unwrap();
        assert!(wait_until(Duration::from_secs(5), || {
            !state().sessions[&key].running && std::fs::read_to_string(&log).is_ok_and(|s| s.contains("Fresh manual prompt"))
        }));
        let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
        assert_eq!(lines.len(), 1, "fresh manual send after blocked snapshot must not send any old switch RPC: {lines:?}");
        assert!(lines[0].starts_with("PROMPT:"));
        assert_eq!(state().sessions[&key].error, None, "fresh manual send must not inherit old turn_switch_err");
        drop(ag);
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    #[test]
    fn error_only_recovered_snapshot_publishes_switch_error_immediately() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-error-only-recovered-snapshot";
        let dir = crate::store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = super::super::key_of(Harness::Antigravity, acct, "s1");
        super::super::remember::remember_in(
            &hosted_path,
            super::super::remember::Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned()),
        )
        .unwrap();
        let cold = super::super::remember::load_remembered_in(&hosted_path, 2000)[0].clone().into_hosted(2000);
        state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold });

        // Handover carrying ONLY `turn_switch_err` (all switches failed, no queued prompts):
        // since `has_idle_work` is false, restore must surface the failure on `h.error` immediately.
        let carried = HandedRecoveredQueue {
            key: key.clone(),
            account: acct.into(),
            id: "s1".into(),
            cwd: dir.to_string_lossy().into_owned(),
            dispatch_idle_priority: true,
            turn_switch_err: Some("Queued switch failed: its agent doesn't offer bogus.".into()),
            ..Default::default()
        };
        let rt: Vec<HandedRecoveredQueue> = serde_json::from_str(&serde_json::to_string(&vec![carried]).unwrap()).unwrap();
        assert_eq!(take_over_recovered_queues_with(rt, false), 1);
        {
            let h = &state().sessions[&key];
            assert!(
                h.error.as_deref().is_some_and(|e| e.contains("doesn't offer bogus")),
                "error-only snapshot must publish failure to h.error immediately: {:?}",
                h.error
            );
            assert_eq!(h.turn_switch_err, None, "published switch error must not linger in turn_switch_err");
        }
        assert!(!has_active_idle_dispatch(&key), "error-only snapshot has no runnable work to dispatch");
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    #[test]
    fn recovered_cold_dispatch_completing_lookup_during_session_close_defers_and_resumes_on_close() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-cold-lookup-races-session-close";
        let dir = crate::store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = super::super::key_of(Harness::Antigravity, acct, "s1");
        super::super::remember::remember_in(
            &hosted_path,
            super::super::remember::Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned()),
        )
        .unwrap();

        let log = dir.join("cold-close.log");
        let saw_close = dir.join("saw_close");
        let close_gate = dir.join("close_gate");
        let script = format!(
            r#"
parent=$$
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/close"'*)
            printf 'CLOSE\n' >> '{log}'
            : > '{saw}'
            while [ ! -f '{gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{}}}}"
            ;;
        *'"method":"session/resume"'*)
            printf 'RESUME\n' >> '{log}'
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":[]}}}}"
            ;;
        *'"method":"session/prompt"'*)
            printf 'PROMPT:%s\n' "$line" >> '{log}'
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
            ;;
    esac
done
"#,
            log = log.display(),
            saw = saw_close.display(),
            gate = close_gate.display(),
        );
        let ag = super::super::tests::stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {}, "close": {} } });
        let cold = super::super::remember::load_remembered_in(&hosted_path, 2000)[0].clone().into_hosted(2000);
        // Session is unloaded (`loaded: false`) so recovered dispatch takes the cold lookup path,
        // while `held: true` allows a concurrent `close_when_idle` to send `session/close`.
        state().sessions.insert(key.clone(), Hosted { loaded: false, held: true, remembered_file: Some(hosted_path.clone()), ..cold });

        let q_msg = queue::make_as(crate::acp::by_codealong("Recovered cold prompt racing close"), Some(queue::QueueAuthor::Codealong));
        let carried = HandedRecoveredQueue {
            key: key.clone(),
            account: acct.into(),
            id: "s1".into(),
            cwd: dir.to_string_lossy().into_owned(),
            queue: vec![q_msg],
            dispatch_idle_priority: true,
            ..Default::default()
        };
        assert_eq!(take_over_recovered_queues_with(vec![carried], false), 1);

        let a_cfg = super::super::tests::test_account(acct, "antigravity");
        let (lookup_entered_tx, lookup_entered_rx) = std::sync::mpsc::channel();
        let (lookup_release_tx, lookup_release_rx) = std::sync::mpsc::channel();
        let lookup_release_rx = Mutex::new(lookup_release_rx);
        let gate_first = std::sync::atomic::AtomicBool::new(true);
        assert_eq!(
            flush_deferred_idle_dispatches_with(
                |a| a == acct,
                move |_, _| {
                    if gate_first.swap(false, std::sync::atomic::Ordering::SeqCst) {
                        let _ = lookup_entered_tx.send(());
                        let _ = lookup_release_rx.lock().unwrap().recv_timeout(Duration::from_secs(5));
                    }
                    Ok(a_cfg.clone())
                },
            ),
            1
        );
        lookup_entered_rx.recv_timeout(Duration::from_secs(5)).expect("cold lookup entered");

        // Start `session/close` while cold lookup is blocked, then let cold lookup FINISH before
        // `session/close` replies: cold claim must park in `WaitingClose` instead of dropping the entry.
        super::super::release::close_when_idle(&key);
        super::super::tests::wait_until("session/close awaiting reply", 5, || {
            saw_close.exists() && state().sessions[&key].teardown == super::super::release::TearDown::Closing
        });
        let _ = lookup_release_tx.send(());
        std::thread::sleep(Duration::from_millis(80));
        assert!(has_active_idle_dispatch(&key), "cold claim seeing TearDown::Closing must keep record in WaitingClose");

        std::fs::write(&close_gate, "go").unwrap();
        super::super::tests::wait_until("deferred cold prompt resumes after close completes", 5, || {
            !state().sessions[&key].running
                && !state().sessions[&key].teardown.is_active()
                && std::fs::read_to_string(&log).is_ok_and(|s| s.lines().count() >= 3)
        });
        let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
        assert_eq!(lines[0], "CLOSE");
        assert_eq!(lines[1], "RESUME");
        assert!(lines[2].contains("Recovered cold prompt racing close"));
        drop(ag);
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    #[test]
    fn removing_bound_prompt_before_handover_promotes_switch_instead_of_rebinding_to_queue_head() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-removed-bound-prompt-does-not-rebind";
        let dir = crate::store::test_dir(acct);
        let key = super::super::key_of(Harness::Antigravity, acct, "s1");

        // Part A: explicit `after_prompt_model_id` pointing to removed prompt `A` while `B` is still
        // queued must promote `"sonnet"` into `pending_model` (runs before `B`), NOT rebind to `B`.
        let msg_b = queue::make_as(crate::acp::by_codealong("Unrelated prompt B"), Some(queue::QueueAuthor::Codealong));
        let explicit_missing = HandedRecoveredQueue {
            key: key.clone(),
            account: acct.into(),
            id: "s1".into(),
            cwd: dir.to_string_lossy().into_owned(),
            queue: vec![msg_b.clone()],
            dispatch_idle_priority: false,
            after_prompt_model_id: Some("removed-prompt-a".into()),
            after_prompt_model: Some("sonnet".into()),
            ..Default::default()
        };
        assert_eq!(take_over_recovered_queues_with(vec![explicit_missing], false), 1);
        {
            let h = &state().sessions[&key];
            assert_eq!(h.after_prompt_switch, None, "switch whose explicitly named prompt was removed must NOT rebind to unrelated B");
            assert_eq!(h.pending_model.as_deref(), Some("sonnet"), "orphaned explicit after-prompt switch must promote to pending_model");
        }
        super::super::tests::cleanup_session(acct, &key, &dir);

        // Part B: legacy snapshot omitting all `after_prompt_*_id` fields still falls back to head `B`.
        let legacy_no_id = HandedRecoveredQueue {
            key: key.clone(),
            account: acct.into(),
            id: "s1".into(),
            cwd: dir.to_string_lossy().into_owned(),
            queue: vec![msg_b.clone()],
            dispatch_idle_priority: false,
            after_prompt_model: Some("sonnet".into()),
            ..Default::default()
        };
        assert_eq!(take_over_recovered_queues_with(vec![legacy_no_id], false), 1);
        {
            let h = &state().sessions[&key];
            assert_eq!(
                h.after_prompt_switch.as_ref().and_then(|a| a.model_target()),
                Some((msg_b.id.as_str(), "sonnet")),
                "legacy snapshot without prompt IDs still infers queue head"
            );
            assert_eq!(h.pending_model, None);
        }
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    #[test]
    fn failed_reattachment_of_running_turn_preserves_after_prompt_switch_for_surviving_queue() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-failed-reattach-running-preserves-after-prompt";
        let dir = crate::store::test_dir(acct);
        let key = super::super::key_of(Harness::Antigravity, acct, "s1");

        let msg_a = queue::make_as(crate::acp::by_codealong("Queued A after active turn"), Some(queue::QueueAuthor::Codealong));
        let msg_b = queue::make_as(crate::acp::by_codealong("Queued B after A"), Some(queue::QueueAuthor::Codealong));
        let sess = HandedSession {
            key: key.clone(),
            id: "s1".into(),
            cwd: dir.to_string_lossy().into_owned(),
            loaded: true,
            held: true,
            running: true,
            autonomous_busy: false, background_waiting: false,
            autonomous_at: 0,
            prompt_id: Some(42),
            since: 5000,
            note_seq: 5000,
            permissions: Vec::new(),
            queue: vec![msg_a.clone(), msg_b.clone()],
            queued_items: vec![msg_a.clone(), msg_b.clone()],
            priority_next: Vec::new(),
            priority_next_ids: Vec::new(),
            starting_prompt: None,
            returned: Vec::new(),
            pending_model: None,
            pending_effort: None,
                pending_switch_order: (0, 0),
            text: String::new(),
            tool: None,
            error: None,
            options: Value::Null,
            no_model: None,
            remembered: false,
            remembered_file: None,
            cut_off: None,
            not_cut_off: None,
            cancelled: false,
            steer_recovery: None,
            unflushed_pause: None,
            queue_dirty: false,
            pending_turn_mark: None,
            dispatch_idle: false,
            turn_switch_err: None,
            after_prompt_switch: super::super::options::AfterPromptSwitch::from_slots(
                Some(super::super::options::BoundSwitch { prompt_id: msg_a.id.clone(), value: "sonnet".into(), seq: 0 }),
                None,
            ),
            out_of_turn_permissions: Vec::new(), close_after_turn: false, accept_all: false,
        };
        assert!(restore_unreused_sessions(acct, vec![sess], true));
        {
            let h = &state().sessions[&key];
            assert_eq!(h.cut_off, Some(5000), "failed reattachment of active turn records cut_off");
            assert_eq!(h.queue.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![msg_a.id.as_str(), msg_b.id.as_str()]);
            assert_eq!(
                h.after_prompt_switch.as_ref().and_then(|a| a.model_target()),
                Some((msg_a.id.as_str(), "sonnet")),
                "after_prompt_switch must survive failed reattachment when target prompt A survives"
            );
        }
        // Part B: if bound prompt `A` was removed while `B` survives, failed reattachment promotes
        // `A`'s orphaned switches into `pending_model` / `pending_effort` (matching
        // `apply_recovered_switches`) so `B` gets the same model and effort through either path.
        state().sessions.remove(&key);
        let orphan_sess = HandedSession {
            key: key.clone(),
            id: "s1".into(),
            cwd: dir.to_string_lossy().into_owned(),
            loaded: true,
            held: true,
            running: true,
            autonomous_busy: false, background_waiting: false,
            autonomous_at: 0,
            prompt_id: Some(43),
            since: 6000,
            note_seq: 6000,
            permissions: Vec::new(),
            queue: vec![msg_b.clone()],
            queued_items: vec![msg_b.clone()],
            priority_next: Vec::new(),
            priority_next_ids: Vec::new(),
            starting_prompt: None,
            returned: Vec::new(),
            pending_model: None,
            pending_effort: None,
                pending_switch_order: (0, 0),
            text: String::new(),
            tool: None,
            error: None,
            options: Value::Null,
            no_model: None,
            remembered: false,
            remembered_file: None,
            cut_off: None,
            not_cut_off: None,
            cancelled: false,
            steer_recovery: None,
            unflushed_pause: None,
            queue_dirty: false,
            pending_turn_mark: None,
            dispatch_idle: false,
            turn_switch_err: None,
            after_prompt_switch: super::super::options::AfterPromptSwitch::from_slots(
                Some(super::super::options::BoundSwitch { prompt_id: msg_a.id.clone(), value: "sonnet".into(), seq: 0 }),
                Some(super::super::options::BoundSwitch { prompt_id: msg_a.id.clone(), value: "high".into(), seq: 0 }),
            ),
            out_of_turn_permissions: Vec::new(), close_after_turn: false, accept_all: false,
        };
        assert!(restore_unreused_sessions(acct, vec![orphan_sess], true));
        {
            let h = &state().sessions[&key];
            assert_eq!(h.queue.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![msg_b.id.as_str()]);
            assert_eq!(h.after_prompt_switch, None, "orphaned switch must not rebind to B");
            assert_eq!(h.pending_model.as_deref(), Some("sonnet"), "orphaned model switch must promote to pending_model before B");
            assert_eq!(h.pending_effort.as_deref(), Some("high"), "orphaned effort switch must promote to pending_effort before B");
        }
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    #[test]
    fn cleanup_settling_before_init_installs_callback_is_reconciled_by_flush_deferred() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-cleanup-settled-before-init-callback";
        let dir = crate::store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = super::super::key_of(Harness::Antigravity, acct, "s1");
        super::super::remember::remember_in(
            &hosted_path,
            super::super::remember::Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned()),
        )
        .unwrap();

        crate::procs::set_cleanup_blocked_for_test(acct, true);
        assert!(recovered::is_cleanup_blocked(acct));

        let cold = super::super::remember::load_remembered_in(&hosted_path, 2000)[0].clone().into_hosted(2000);
        state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold });
        let msg = queue::make_as(crate::acp::by_codealong("Reconciled after pre-init cleanup"), Some(queue::QueueAuthor::Codealong));
        let carried = HandedRecoveredQueue {
            key: key.clone(),
            account: acct.into(),
            id: "s1".into(),
            cwd: dir.to_string_lossy().into_owned(),
            queue: vec![msg],
            dispatch_idle_priority: true,
            ..Default::default()
        };
        // Restored before `acp::init` (`notify_ready = false`) while cleanup is pending -> parked in WaitingCleanup.
        assert_eq!(take_over_recovered_queues_with(vec![carried], false), 1);
        assert!(pending_idle_dispatch_keys(|a| a == acct).is_empty(), "WaitingCleanup is not yet WaitingInit");
        assert!(has_active_idle_dispatch(&key), "WaitingCleanup entry stays registered and discoverable");

        // Cleanup clears BEFORE `flush_deferred_idle_dispatches` runs without firing any global
        // callback (simulating settlement before `acp::init` installs `set_on_cleanup_settled`).
        crate::procs::set_cleanup_blocked_for_test(acct, false);
        assert!(!recovered::is_cleanup_blocked(acct));

        // Now `flush_deferred_idle_dispatches_with` runs (as `acp::init` does) and reconciles the
        // unblocked WaitingCleanup entry!
        let log = dir.join("pre-init-cleanup.log");
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) printf 'RESUME\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":[]}}}}";; *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            log.display(),
            log.display(),
        );
        let ag = super::super::tests::stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let a_cfg = super::super::tests::test_account(acct, "antigravity");
        assert_eq!(flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_cfg.clone())), 1);
        super::super::tests::wait_until("reconciled WaitingCleanup prompt runs", 5, || {
            !state().sessions[&key].running && std::fs::read_to_string(&log).is_ok_and(|s| s.contains("Reconciled after pre-init cleanup"))
        });
        drop(ag);
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    #[test]
    fn register_pre_init_then_block_cleanup_then_init_then_settle_dispatches_once() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-register-block-cleanup-init-then-settle";
        let dir = crate::store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = super::super::key_of(Harness::Antigravity, acct, "s1");
        super::super::remember::remember_in(
            &hosted_path,
            super::super::remember::Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned()),
        )
        .unwrap();

        let log = dir.join("reg-block-init-settle.log");
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            log.display(),
        );
        let ag = super::super::tests::stand_in(acct, &script, &dir);
        let msg = queue::make_as(crate::acp::by_codealong("Order register->block->init->settle"), Some(queue::QueueAuthor::Codealong));
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                remembered: true,
                remembered_file: Some(hosted_path),
                ..Default::default()
            },
        );
        let carried = HandedRecoveredQueue {
            key: key.clone(),
            account: acct.into(),
            id: "s1".into(),
            cwd: dir.to_string_lossy().into_owned(),
            queue: vec![msg],
            dispatch_idle_priority: true,
            ..Default::default()
        };

        // 1. Register pre-init (`notify_ready = false`): enters `Waiting`.
        assert_eq!(take_over_recovered_queues_with(vec![carried], false), 1);
        assert_eq!(pending_idle_dispatch_keys(|a| a == acct), vec![key.clone()]);

        // 2. Cleanup blocks AFTER registration.
        crate::procs::set_cleanup_blocked_for_test(acct, true);
        assert!(pending_idle_dispatch_keys(|a| a == acct).is_empty());

        // 3. Init runs while cleanup is blocked: must launch 0 and keep entry `Waiting`.
        assert_eq!(flush_deferred_idle_dispatches_with(|a| a == acct, |_, _| Err(anyhow::anyhow!("unexpected lookup"))), 0);
        assert!(has_active_idle_dispatch(&key));
        assert!(!log.exists());

        // 4. Cleanup settles: `on_cleanup_settled` advances the `Waiting` entry and delivers the prompt!
        crate::procs::set_cleanup_blocked_for_test(acct, false);
        on_cleanup_settled(acct);
        super::super::tests::wait_until("prompt delivered after cleanup settlement", 5, || {
            !state().sessions[&key].running && std::fs::read_to_string(&log).is_ok_and(|s| s.contains("Order register->block->init->settle"))
        });
        assert_eq!(std::fs::read_to_string(&log).unwrap().lines().count(), 1);
        drop(ag);
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    #[test]
    fn overlapping_init_and_cleanup_settlement_after_cold_dequeue_does_not_double_claim() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-overlap-init-settle-after-dequeue";
        let dir = crate::store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = super::super::key_of(Harness::Antigravity, acct, "s1");
        super::super::remember::remember_in(
            &hosted_path,
            super::super::remember::Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned()),
        )
        .unwrap();

        let log = dir.join("overlap-dequeue.log");
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) printf 'RESUME\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":[]}}}}";; *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            log.display(),
            log.display(),
        );
        let ag = super::super::tests::stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });

        let cold = super::super::remember::load_remembered_in(&hosted_path, 2000)[0].clone().into_hosted(2000);
        state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path), ..cold });
        let msg_a = queue::make_as(crate::acp::by_codealong("First prompt A"), Some(queue::QueueAuthor::Codealong));
        let msg_b = queue::make_as(crate::acp::by_codealong("Second prompt B"), Some(queue::QueueAuthor::Codealong));
        let carried = HandedRecoveredQueue {
            key: key.clone(),
            account: acct.into(),
            id: "s1".into(),
            cwd: dir.to_string_lossy().into_owned(),
            queue: vec![msg_a.clone(), msg_b.clone()],
            priority_next_ids: vec![msg_a.id.clone(), msg_b.id.clone()],
            dispatch_idle_priority: true,
            ..Default::default()
        };
        assert_eq!(take_over_recovered_queues_with(vec![carried], false), 1);

        let (dequeued_tx, dequeued_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        set_after_cold_idle_dequeue_hook(
            key.clone(),
            Some(Box::new(move || {
                let _ = dequeued_tx.send(());
                let _ = release_rx.recv_timeout(Duration::from_secs(5));
            })),
        );

        let a_cfg = super::super::tests::test_account(acct, "antigravity");
        let a_first = a_cfg.clone();
        assert_eq!(flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_first.clone())), 1);
        dequeued_rx.recv_timeout(Duration::from_secs(5)).expect("first worker paused right after dequeue");
        assert_eq!(state().sessions[&key].steering.as_ref().map(|s| s.msg.id.as_str()), Some(msg_a.id.as_str()));

        // Overlapping init AND cleanup settlement scans while worker 1 is paused after dequeuing A
        // must both see the active `Running` record under the map lock and launch NOTHING!
        assert_eq!(flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_cfg.clone())), 0);
        assert_eq!(recovered::resume_unblocked_idle_dispatches_with(acct, true), 0);
        assert_eq!(state().sessions[&key].steering.as_ref().map(|s| s.msg.id.as_str()), Some(msg_a.id.as_str()));
        assert_eq!(state().sessions[&key].priority_next.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![msg_b.id.as_str()]);

        let _ = release_tx.send(());
        super::super::tests::wait_until("A and B complete in order without double claim", 5, || {
            !state().sessions[&key].running && std::fs::read_to_string(&log).is_ok_and(|s| s.lines().count() >= 3)
        });
        let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
        assert_eq!(lines.len(), 3, "expected RESUME, A, B exactly once: {lines:?}");
        assert_eq!(lines[0], "RESUME");
        assert!(lines[1].contains("First prompt A"));
        assert!(lines[2].contains("Second prompt B"));
        drop(ag);
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    /// PR #493 review #1 & #2:
    /// - #1: Even when a writable skipped adapter has a real outstanding `session/prompt` RPC and
    ///   a barrier lets its `run_turn_loop` waiter finish racing BEFORE `finish_handover_abort`
    ///   acquires `state()`, claiming ownership before `abort_within` keeps the waiter from
    ///   draining queued prompts and switches.
    /// - #2: Pending model, effort, and after-prompt switches on that verified-cut sibling are
    ///   carried in `HandedRecoveredQueue` across `exec` and restored onto a replacement server
    ///   reconstructed from `hosted.json` + the handover payload.
    #[test]
    fn pr493_skipped_writable_running_sibling_beats_waiter_race_and_carries_switches_across_exec() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-493-waiter-race-and-cut-switches";
        let dir = crate::store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key_ctrl = super::super::key_of(Harness::Antigravity, acct, "s-ctrl");
        let key_run = super::super::key_of(Harness::Antigravity, acct, "s-run");
        super::super::remember::remember_in(
            &hosted_path,
            super::super::remember::Remembered::new(Harness::Antigravity, acct.into(), "s-run".into(), dir.to_string_lossy().into_owned()),
        )
        .unwrap();

        let saw_prompt = dir.join("saw_prompt");
        let script = format!(
            r#"while IFS= read -r line; do case "$line" in *'"method":"session/prompt"'*) : > '{}';; esac; done"#,
            saw_prompt.display(),
        );
        let ag = super::super::tests::stand_in(acct, &script, &dir);
        state().sessions.insert(
            key_ctrl.clone(),
            Hosted {
                account: acct.into(),
                id: "s-ctrl".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                loading: 1, // forces the writable adapter to skip handover
                ..Default::default()
            },
        );
        state().sessions.insert(
            key_run.clone(),
            Hosted {
                account: acct.into(),
                id: "s-run".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );

        let a_cfg = super::super::tests::test_account(acct, "antigravity");
        super::super::send(&a_cfg, &key_run, "Active turn on sibling", None).unwrap();
        super::super::tests::wait_until("real prompt RPC in flight", 5, || {
            saw_prompt.exists() && state().sessions[&key_run].prompt_id.is_some()
        });

        // Queue an automated review, a user follow-up, pending model/effort switches, and an
        // after-prompt switch bound to the automated review.
        let auto_msg = queue::make_as(crate::acp::by_codealong("Automated follow-up"), Some(super::super::QueueAuthor::Codealong));
        let user_msg = queue::make_as("User follow-up".into(), Some(super::super::QueueAuthor::User));
        {
            let mut st = state();
            let h = st.sessions.get_mut(&key_run).unwrap();
            h.priority_next.push(auto_msg.clone().into());
            h.queue.push(user_msg.clone());
            h.pending_model = Some("claude-opus-4-6".into());
            h.pending_effort = Some("high".into());
            h.after_prompt_switch = super::super::options::AfterPromptSwitch::from_slots(
                Some(super::super::options::BoundSwitch { prompt_id: auto_msg.id.clone(), value: "claude-sonnet-4-6".into(), seq: 0 }),
                None,
            );
        }

        // Pause `drain_unwritable_and_orphans` right AFTER `abort_within` and wait on the explicit
        // lost-turn signal from `run_turn_loop` to prove the waiter woke, checked `h.turn`, and
        // exited BEFORE `finish_handover_abort` acquired `state()`.
        let (lost_tx, lost_rx) = std::sync::mpsc::channel();
        super::super::remember::set_lost_turn_signal(&key_run, lost_tx);
        let waiter_raced = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let waiter_raced_hook = waiter_raced.clone();
        let ag_hook = ag.clone();
        set_after_handover_abort_hook(
            acct,
            Box::new(move || {
                assert!(ag_hook.client.pending_ids().is_empty());
                lost_rx.recv_timeout(Duration::from_secs(5)).expect("run_turn_loop must wake, check turn ownership, and exit before finish_handover_abort");
                waiter_raced_hook.store(true, Ordering::SeqCst);
            }),
        );

        let (handed, recovered) = hand_over_with(|a| a == acct);
        assert!(waiter_raced.load(Ordering::SeqCst), "after-abort barrier must have run");
        assert!(handed.is_empty(), "loading sibling must make writable adapter skip handover");
        assert!(any_running(), "cut sibling with switches must keep any_running true for consecutive handovers");

        // Verify disk persisted the cut mark + queues, and handover payload carried the switches.
        let disk = super::super::remember::load_remembered_in(&hosted_path, 5000);
        assert!(disk[0].turn.is_some(), "hosted.json must record active cut mark");
        assert_eq!(disk[0].priority_next_ids, vec![auto_msg.id.clone()]);
        assert_eq!(disk[0].queue.len(), 2);

        let rec_rt: Vec<HandedRecoveredQueue> = serde_json::from_str(&serde_json::to_string(&recovered).unwrap()).unwrap();
        let cut_rec = rec_rt.iter().find(|r| r.key == key_run).expect("verified-cut sibling switches must travel in HandedRecoveredQueue");
        assert!(!cut_rec.dispatch_idle_priority, "cut-off sibling must NOT arm idle dispatch");
        assert_eq!(cut_rec.pending_model.as_deref(), Some("claude-opus-4-6"));
        assert_eq!(cut_rec.pending_effort.as_deref(), Some("high"));
        assert_eq!(cut_rec.after_prompt_model_id.as_deref(), Some(auto_msg.id.as_str()));
        assert_eq!(cut_rec.after_prompt_model.as_deref(), Some("claude-sonnet-4-6"));

        // Reconstruct a clean replacement server from disk (`hosted.json`) + `HandedRecoveredQueue`.
        {
            let mut st = state();
            st.sessions.remove(&key_ctrl);
            st.sessions.remove(&key_run);
            let cold = disk[0].clone().into_hosted(5000);
            st.sessions.insert(key_run.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold });
        }
        assert_eq!(take_over_recovered_queues_with(rec_rt, false), 1);
        {
            let h = &state().sessions[&key_run];
            assert!(h.cut_off.is_some(), "replacement server must keep cut_off");
            assert!(!h.dispatch_idle, "cut-off sibling waits for carry_on, not idle dispatch");
            assert_eq!(h.priority_next.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![auto_msg.id.as_str()]);
            assert_eq!(h.queue.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![user_msg.id.as_str()]);
            assert_eq!(h.pending_model.as_deref(), Some("claude-opus-4-6"));
            assert_eq!(h.pending_effort.as_deref(), Some("high"));
            assert_eq!(
                h.after_prompt_switch.as_ref().and_then(|a| a.model_target()),
                Some((auto_msg.id.as_str(), "claude-sonnet-4-6")),
                "after_prompt_switch must survive exec reconstruction"
            );
        }
        drop(ag);
        super::super::tests::cleanup_session(acct, &key_run, &dir);
    }

    /// PR #493 review #3 & #4:
    /// - #4: When a cleanup-blocked turn ends with `close_after_turn == true` and queued work,
    ///   `defer_blocked_turn_followup` registers `WaitingClose` so cleanup settling while
    ///   `session/close` is in flight resumes the queued prompt once `finish_close` completes.
    /// - #3: Even if cleanup clears between reading `cleanup_blocked` and calling
    ///   `defer_blocked_turn_followup`, the same `cleanup_blocked` flag registers and returns a
    ///   ready `LaunchSpec` so queued work is never stranded.
    #[test]
    fn pr493_turn_end_cleanup_block_with_close_after_turn_and_racy_settlement() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));

        // Part A (#4): cleanup settles while `session/close` claimed by `close_after_turn` is in flight.
        {
            let acct = "test-493-close-after-turn-cleanup";
            let dir = crate::store::test_dir(acct);
            let key = super::super::key_of(Harness::Antigravity, acct, "s-close");
            let log = dir.join("close-turn.log");
            let saw_prompt = dir.join("saw_prompt");
            let prompt_gate = dir.join("prompt_gate");
            let saw_close = dir.join("saw_close");
            let close_gate = dir.join("close_gate");
            let script = format!(
                r#"
parent=$$
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/prompt"'*Initial*)
            printf 'PROMPT1\n' >> '{log}'
            : > '{saw_p}'
            while [ ! -f '{p_gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
            ;;
        *'"method":"session/close"'*)
            printf 'CLOSE\n' >> '{log}'
            : > '{saw_c}'
            while [ ! -f '{c_gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{}}}}"
            ;;
        *'"method":"session/resume"'*)
            printf 'RESUME\n' >> '{log}'
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":[]}}}}"
            ;;
        *'"method":"session/prompt"'*)
            printf 'PROMPT2:%s\n' "$line" >> '{log}'
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
            ;;
    esac
done
"#,
                log = log.display(),
                saw_p = saw_prompt.display(),
                p_gate = prompt_gate.display(),
                saw_c = saw_close.display(),
                c_gate = close_gate.display(),
            );
            let ag = super::super::tests::stand_in(acct, &script, &dir);
            *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {}, "close": {} } });
            state().sessions.insert(
                key.clone(),
                Hosted { account: acct.into(), id: "s-close".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, held: true, ..Default::default() },
            );
            let a_cfg = super::super::tests::test_account(acct, "antigravity");
            super::super::send(&a_cfg, &key, "Initial turn", None).unwrap();
            super::super::tests::wait_until("initial prompt in flight", 5, || saw_prompt.exists());

            // Block cleanup, arm `close_after_turn`, and enqueue follow-up work.
            crate::procs::set_cleanup_blocked_for_test(acct, true);
            {
                let mut st = state();
                let h = st.sessions.get_mut(&key).unwrap();
                h.close_after_turn = true;
                queue::enqueue(h, crate::acp::by_codealong("Follow-up after close and cleanup"), Some(super::super::QueueAuthor::Codealong));
            }
            std::fs::write(&prompt_gate, "go").unwrap();
            super::super::tests::wait_until("session/close in flight", 5, || {
                saw_close.exists() && state().sessions[&key].teardown == super::super::release::TearDown::Closing
            });
            assert!(has_active_idle_dispatch(&key), "blocked turn ending into close_after_turn must register WaitingClose");

            // Attach the test account lookup, then clear cleanup WHILE `session/close` is still held.
            let a_lookup = a_cfg.clone();
            recovered::set_idle_dispatch_lookup(&key, Box::new(move |_, _| Ok(a_lookup.clone())));
            crate::procs::set_cleanup_blocked_for_test(acct, false);
            on_cleanup_settled(acct);
            std::thread::sleep(Duration::from_millis(60));
            assert!(
                !std::fs::read_to_string(&log).unwrap_or_default().contains("PROMPT2"),
                "must stay parked in WaitingClose until session/close completes"
            );

            // Now let `session/close` complete: `finish_close` -> `on_close_finished` resumes it!
            std::fs::write(&close_gate, "go").unwrap();
            super::super::tests::wait_until("queued follow-up dispatched after close completes", 5, || {
                !state().sessions[&key].running
                    && !state().sessions[&key].teardown.is_active()
                    && std::fs::read_to_string(&log).is_ok_and(|s| s.contains("Follow-up after close and cleanup"))
            });
            let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
            assert_eq!(lines[0], "PROMPT1");
            assert_eq!(lines[1], "CLOSE");
            assert_eq!(lines[2], "RESUME");
            assert!(lines[3].contains("Follow-up after close and cleanup"));
            drop(ag);
            super::super::tests::cleanup_session(acct, &key, &dir);
        }

        // Part B (#3): cleanup clears AFTER `cleanup_blocked` was read as `true`.
        {
            let acct = "test-493-racy-cleanup-clear";
            let dir = crate::store::test_dir(acct);
            let key = super::super::key_of(Harness::Antigravity, acct, "s-race");
            let log = dir.join("race-clear.log");
            let script = format!(
                r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/prompt"'*) printf '%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
                log.display(),
            );
            let ag = super::super::tests::stand_in(acct, &script, &dir);
            let mut h = Hosted { account: acct.into(), id: "s-race".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, held: true, ..Default::default() };
            queue::enqueue(&mut h, crate::acp::by_codealong("Prompt after racy clear"), Some(super::super::QueueAuthor::Codealong));
            state().sessions.insert(key.clone(), h);

            // Cleanup is already clear now, simulating settlement between the earlier
            // `cleanup_blocked = true` check and the turn-end `else` branch.
            assert!(!recovered::is_cleanup_blocked(acct));
            let action = {
                let mut st = state();
                defer_blocked_turn_followup(&mut st, &key, true)
            };
            assert!(!matches!(action, recovered::IdleAction::None), "already-clear cleanup must immediately claim an IdleAction instead of stranding the queue");
            execute_idle_action(action);
            super::super::tests::wait_until("racy-clear queued prompt delivered", 5, || {
                !state().sessions[&key].running && std::fs::read_to_string(&log).is_ok_and(|s| s.contains("Prompt after racy clear"))
            });
            drop(ag);
            super::super::tests::cleanup_session(acct, &key, &dir);
        }
    }

    #[test]
    fn reusable_adapter_handover_promotes_orphaned_after_prompt_switch_when_bound_prompt_removed() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));

        // Part A: `queue::unqueue` removing bound prompt A while turn runs promotes A's switches before B.
        {
            let acct = "test-unqueue-promotes-orphan-after-prompt";
            let dir = crate::store::test_dir(acct);
            let key = super::super::key_of(Harness::Antigravity, acct, "s1");
            let msg_a = queue::make_as("Bound prompt A".into(), Some(queue::QueueAuthor::User));
            let msg_b = queue::make_as("Surviving prompt B".into(), Some(queue::QueueAuthor::User));
            state().sessions.insert(
                key.clone(),
                Hosted {
                    account: acct.into(),
                    id: "s1".into(),
                    cwd: dir.to_string_lossy().into_owned(),
                    loaded: true,
                    held: true,
                    running: true,
                    queue: vec![msg_a.clone(), msg_b.clone()],
                    after_prompt_switch: super::super::options::AfterPromptSwitch::from_slots(
                        Some(super::super::options::BoundSwitch { prompt_id: msg_a.id.clone(), value: "sonnet".into(), seq: 0 }),
                        Some(super::super::options::BoundSwitch { prompt_id: msg_a.id.clone(), value: "high".into(), seq: 0 }),
                    ),
                    ..Default::default()
                },
            );
            queue::unqueue(&key, &msg_a.id).unwrap();
            {
                let h = &state().sessions[&key];
                assert_eq!(h.queue.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![msg_b.id.as_str()]);
                assert_eq!(h.after_prompt_switch, None);
                assert_eq!(h.pending_model.as_deref(), Some("sonnet"));
                assert_eq!(h.pending_effort.as_deref(), Some("high"));
            }
            super::super::tests::cleanup_session(acct, &key, &dir);
        }

        // Part B: Reusable-adapter `take_over` where bound prompt A is absent and B survives promotes
        // A's switches into `pending_model` / `pending_effort` so B runs with the promoted selection!
        {
            let acct = "test-reusable-takeover-promotes-orphan-after-prompt";
            let dir = crate::store::test_dir(acct);
            let key = super::super::key_of(Harness::Antigravity, acct, "s1");

            let turn_gate = dir.join("turn.gate");
            let saw_turn = dir.join("saw.turn");
            let log = dir.join("reusable-orphan.log");
            let opts_opus = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"opus"},{"value":"sonnet"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"medium"},{"value":"high"}]}]"#;
            let opts_sonnet = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"opus"},{"value":"sonnet"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"medium"},{"value":"high"}]}]"#;
            let opts_high = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"opus"},{"value":"sonnet"}]},{"id":"thought_level","category":"thought_level","currentValue":"high","options":[{"value":"medium"},{"value":"high"}]}]"#;
            let script = format!(
                r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/prompt"'*) if echo "$line" | grep -q "Initial turn"; then : > '{}'; (while [ ! -f '{}' ]; do sleep 0.02; done; printf 'T0_DONE\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}") & else printf 'PROMPT:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"; fi;; *'"value":"sonnet"'*) printf 'SET:sonnet\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"value":"high"'*) printf 'SET:high\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; esac; done"#,
                saw_turn.display(),
                turn_gate.display(),
                log.display(),
                log.display(),
                log.display(),
                opts_sonnet.replace('"', r#"\""#),
                log.display(),
                opts_high.replace('"', r#"\""#),
            );
            let ag = fake_adapter(acct, &script);
            let msg_b = queue::make_as(crate::acp::by_codealong("Surviving prompt B on reusable adapter"), Some(queue::QueueAuthor::Codealong));
            state().sessions.insert(
                key.clone(),
                Hosted {
                    account: acct.into(),
                    id: "s1".into(),
                    cwd: dir.to_string_lossy().into_owned(),
                    loaded: true,
                    held: true,
                    options: serde_json::from_str(opts_opus).unwrap(),
                    ..Default::default()
                },
            );
            let a_cfg = super::super::tests::test_account(acct, "antigravity");
            super::super::send(&a_cfg, &key, "Initial turn", None).unwrap();
            assert!(wait_until(Duration::from_secs(5), || saw_turn.exists() && state().sessions[&key].prompt_id.is_some()));
            super::super::set(&key, |h| {
                h.queue = vec![msg_b.clone()];
                h.after_prompt_switch = super::super::options::AfterPromptSwitch::from_slots(
                    Some(super::super::options::BoundSwitch { prompt_id: "removed-prompt-a".into(), value: "sonnet".into(), seq: 0 }),
                    Some(super::super::options::BoundSwitch { prompt_id: "removed-prompt-a".into(), value: "high".into(), seq: 0 }),
                );
            });

            let (handed, _rec) = hand_over_with(|a| a == acct);
            assert_eq!(handed.len(), 1, "adapter must be reusable for handover");
            drop(ag);
            assert_eq!(take_over_with(handed, true), 1);
            {
                let h = &state().sessions[&key];
                assert_eq!(h.after_prompt_switch, None, "orphaned switch promoted on reusable reattachment");
                assert_eq!(h.pending_model.as_deref(), Some("sonnet"));
                assert_eq!(h.pending_effort.as_deref(), Some("high"));
            }

            std::fs::write(&turn_gate, "go").unwrap();
            assert!(wait_until(Duration::from_secs(5), || {
                !state().sessions[&key].running && std::fs::read_to_string(&log).is_ok_and(|s| s.lines().count() >= 4)
            }));
            let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
            assert_eq!(lines.len(), 4, "expected T0_DONE, SET sonnet, SET high, PROMPT B: {lines:?}");
            assert_eq!(lines[0], "T0_DONE");
            assert_eq!(lines[1], "SET:sonnet");
            assert_eq!(lines[2], "SET:high");
            assert!(lines[3].contains("Surviving prompt B on reusable adapter"));
            super::super::tests::cleanup_session(acct, &key, &dir);
        }
    }

    /// PR #493 review #5: `flush_queued_inner(..., false)` on an unloaded session preserves its
    /// `WaitingInit` registration (instead of erasing it via `FlushClaim::Skip`) and delivers
    /// exactly one prompt once init flushes deferred dispatches.
    #[test]
    fn pr493_unloaded_flush_queued_preserves_waiting_init_and_delivers_once() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-493-unloaded-flush-init";
        let dir = crate::store::test_dir(acct);
        let key = super::super::key_of(Harness::Antigravity, acct, "s-unloaded-flush");
        let log = dir.join("unloaded-flush.log");
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":[]}}}}";; *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            log.display(),
        );
        let ag = super::super::tests::stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let mut h = Hosted { account: acct.into(), id: "s-unloaded-flush".into(), cwd: dir.to_string_lossy().into_owned(), loaded: false, held: true, ..Default::default() };
        queue::enqueue(&mut h, crate::acp::by_codealong("Deliver exactly once via init"), Some(super::super::QueueAuthor::Codealong));
        state().sessions.insert(key.clone(), h);

        let a_cfg = super::super::tests::test_account(acct, "antigravity");
        let a_lookup = a_cfg.clone();
        queue::flush_queued_inner(ag.clone(), key.clone(), Some(Box::new(move |_, _| Ok(a_lookup.clone()))), false);
        super::super::tests::wait_until("unloaded flush registered in WaitingInit", 5, || {
            pending_idle_dispatch_keys(|a| a == acct).contains(&key)
        });
        std::thread::sleep(Duration::from_millis(80));
        assert!(!log.exists(), "must not send prompt before init flushes WaitingInit");

        assert_eq!(flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_cfg.clone())), 1);
        super::super::tests::wait_until("prompt delivered once after init", 5, || {
            !state().sessions[&key].running && std::fs::read_to_string(&log).is_ok_and(|s| s.contains("Deliver exactly once via init"))
        });
        std::thread::sleep(Duration::from_millis(60));
        let prompt_lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
        assert_eq!(prompt_lines.len(), 1, "adapter must receive exactly one prompt: {prompt_lines:?}");
        drop(ag);
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    /// PR #493 review #6: Takeover and `flush_queued` must NOT flush queued prompts into a loaded
    /// session while `autonomous_busy == true`; nothing sends until `overlay_at` observes it idle.
    #[test]
    fn pr493_autonomous_busy_handed_session_waits_for_overlay_idle_before_flushing() {
        if !crate::os::procs::supports_pipe_handover() {
            return;
        }
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-493-autonomous-takeover-gate";
        let dir = crate::store::test_dir(acct);
        let key = super::super::key_of(Harness::Antigravity, acct, "s-auto-busy");
        let log = dir.join("auto-takeover.log");
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            log.display(),
        );
        let ag = super::super::tests::stand_in(acct, &script, &dir);
        let rpc_h = ag.client.hand_over().expect("hand_over succeeds");
        state().agents.remove(acct);
        drop(ag);

        let review = queue::make_as(crate::acp::by_codealong("Wait for autonomous turn to end"), Some(super::super::QueueAuthor::Codealong));
        let handed = Handed {
            account: acct.into(),
            who: None,
            packages: None,
            told: Some(client_capabilities()),
            pid: rpc_h.pid,
            own_group: rpc_h.own_group,
            escaped_procs: Vec::new(),
            verification_incomplete: false,
            caps: Value::Null,
            next_id: 2,
            pending_ids: Vec::new(),
            unread: Vec::new(),
            sessions: vec![HandedSession {
                key: key.clone(),
                id: "s-auto-busy".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                running: false,
                autonomous_busy: true, background_waiting: false,
                autonomous_at: 0,
                prompt_id: None,
                since: 1000,
                note_seq: 1000,
                permissions: Vec::new(),
                queue: vec![review.clone()],
                queued_items: vec![review],
                priority_next: Vec::new(),
                priority_next_ids: Vec::new(),
                starting_prompt: None,
                returned: Vec::new(),
                pending_model: None,
                pending_effort: None,
                pending_switch_order: (0, 0),
                after_prompt_switch: None, out_of_turn_permissions: Vec::new(), close_after_turn: false, accept_all: false,
                text: String::new(),
                tool: None,
                error: None,
                options: Value::Null,
                no_model: None,
                remembered: false,
                remembered_file: None,
                cut_off: None,
                not_cut_off: None,
                cancelled: false,
                steer_recovery: None,
                unflushed_pause: None,
                queue_dirty: false,
                pending_turn_mark: None,
                dispatch_idle: true,
                turn_switch_err: None,
            }],
            stdin_fd: rpc_h.stdin_fd,
            stdout_fd: rpc_h.stdout_fd,
            watcher: rpc_h.watcher,
            lifeline_fd: rpc_h.lifeline_fd,
        };
        assert_eq!(take_over_with(vec![handed], true), 1);
        let live = state().agents[acct].clone();
        // Also try a direct `flush_queued` while `autonomous_busy == true`.
        queue::flush_queued(live.clone(), key.clone());
        std::thread::sleep(Duration::from_millis(100));
        assert!(!log.exists(), "neither takeover nor flush_queued may send while autonomous_busy is true");
        assert!(state().sessions[&key].autonomous_busy);
        assert!(state().sessions[&key].dispatch_idle);

        // Once `overlay_at` observes the session idle, the queued prompt flushes exactly once.
        let mut board_sess = crate::model::Session {
            account: acct.into(),
            hosted: true,
            live: false,
            status: crate::model::Status::Idle,
            title: "s-auto-busy".into(),
            ..crate::fixtures::session(&key)
        };
        super::super::overlay_at(&mut board_sess, 2000, 2000);
        super::super::tests::wait_until("queued prompt sent once autonomous turn ends", 5, || {
            !state().sessions[&key].running && std::fs::read_to_string(&log).is_ok_and(|s| s.contains("Wait for autonomous turn to end"))
        });
        let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
        assert_eq!(lines.len(), 1, "prompt must be sent exactly once after overlay_at clears autonomous_busy: {lines:?}");
        assert!(live.client.abort());
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    /// PR #498 review #1: A successful `session/prompt` response settled by the reader `AnswerHook`
    /// while `run_turn_loop` is paused before recording completion must still preserve queued
    /// automated follow-ups and pending switches when a skipped-adapter handover takes ownership.
    #[test]
    fn pr498_settled_turn_paused_after_prompt_preserves_followups_and_switches_on_skipped_handover() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-498-settled-turn-preserves-followups";
        let dir = crate::store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key_ctrl = super::super::key_of(Harness::Antigravity, acct, "s-ctrl");
        let key_run = super::super::key_of(Harness::Antigravity, acct, "s-run");
        super::super::remember::remember_in(
            &hosted_path,
            super::super::remember::Remembered::new(Harness::Antigravity, acct.into(), "s-run".into(), dir.to_string_lossy().into_owned()),
        )
        .unwrap();

        let prompt_gate = dir.join("prompt_gate");
        let saw_prompt = dir.join("saw_prompt");
        let script = format!(
            r#"
parent=$$
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/prompt"'*)
            : > '{saw}'
            while [ ! -f '{gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
            ;;
    esac
done
"#,
            saw = saw_prompt.display(),
            gate = prompt_gate.display(),
        );
        let ag = super::super::tests::stand_in(acct, &script, &dir);
        state().sessions.insert(
            key_ctrl.clone(),
            Hosted { account: acct.into(), id: "s-ctrl".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, held: true, loading: 1, ..Default::default() },
        );
        state().sessions.insert(
            key_run.clone(),
            Hosted {
                account: acct.into(),
                id: "s-run".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );

        let (pause_tx, pause_rx) = std::sync::mpsc::channel();
        super::super::remember::pause_after_prompt(&key_run, pause_rx);
        let a_cfg = super::super::tests::test_account(acct, "antigravity");
        super::super::send(&a_cfg, &key_run, "Turn that settles right before handover", None).unwrap();
        super::super::tests::wait_until("prompt in flight", 5, || saw_prompt.exists() && state().sessions[&key_run].prompt_id.is_some());

        let auto_msg = queue::make_as(crate::acp::by_codealong("Follow-up after settled turn"), Some(super::super::QueueAuthor::Codealong));
        {
            let mut st = state();
            let h = st.sessions.get_mut(&key_run).unwrap();
            h.priority_next.push(auto_msg.clone().into());
            h.pending_model = Some("claude-opus-4-6".into());
        }

        // Release the prompt response so the reader `AnswerHook` settles `turn` (`SETTLED_OK`),
        // while `pause_after_prompt` keeps `run_turn_loop` from acquiring `state()`.
        std::fs::write(&prompt_gate, "go").unwrap();
        super::super::tests::wait_until("reader settled prompt RPC", 5, || ag.client.pending_ids().is_empty());

        let (handed, recovered) = hand_over_with(|a| a == acct);
        let _ = pause_tx.send(());
        assert!(handed.is_empty());
        let disk = super::super::remember::load_remembered_in(&hosted_path, 5000);
        assert_eq!(disk[0].turn, None, "settled turn must persist TurnMark::Done on disk");
        let rec = recovered.iter().find(|r| r.key == key_run).expect("settled turn follow-up must travel in HandedRecoveredQueue");
        assert!(rec.dispatch_idle_priority, "settled turn follow-up must arm idle dispatch on next server");
        assert_eq!(rec.pending_model.as_deref(), Some("claude-opus-4-6"));
        assert_eq!(rec.priority_next_ids, vec![auto_msg.id.clone()]);
        drop(ag);
        state().sessions.remove(&key_ctrl);
        super::super::tests::cleanup_session(acct, &key_run, &dir);
    }

    /// PR #498 review #2: A concurrent `overlay_at` running between `claim_for_handover_abort`
    /// and `finish_handover_abort` clears `h.autonomous_busy` because the adapter was removed from
    /// `st.agents`; capturing `was_autonomous` in `DetachClaim` ensures an unverified exit still
    /// records a durable recovery block (`not_cut_off` + `paused_turn`).
    #[test]
    fn pr498_overlay_between_claim_and_finish_keeps_unverified_autonomous_recovery_block() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-498-overlay-between-claim-and-finish";
        let dir = crate::store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key_ctrl = super::super::key_of(Harness::Antigravity, acct, "s-ctrl");
        let key_auto = super::super::key_of(Harness::Antigravity, acct, "s-auto");
        super::super::remember::remember_in(
            &hosted_path,
            super::super::remember::Remembered::new(Harness::Antigravity, acct.into(), "s-auto".into(), dir.to_string_lossy().into_owned()),
        )
        .unwrap();

        // Spawn an UNGROUPED adapter (`Client::spawn`) so `workers_verified() == false`.
        let cmd = super::super::tests::stand_in_sh("while IFS= read -r _; do :; done");
        let client = crate::rpc::Client::spawn(cmd, crate::rpc::Stderr::Tail, crate::rpc::Wire::JsonRpc2, |_, _| {}).unwrap();
        assert!(!client.workers_verified());
        let ag = Arc::new(Agent { account: acct.into(), who: None, packages: None, told: Some(client_capabilities()), client, caps: Mutex::new(Value::Null), leases: std::sync::atomic::AtomicUsize::new(0) });
        state().agents.insert(acct.into(), ag.clone());
        state().sessions.insert(
            key_ctrl.clone(),
            Hosted { account: acct.into(), id: "s-ctrl".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, held: true, loading: 1, ..Default::default() },
        );
        state().sessions.insert(
            key_auto.clone(),
            Hosted {
                account: acct.into(),
                id: "s-auto".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                autonomous_busy: true,
                autonomous_at: 1000,
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );

        let key_hook = key_auto.clone();
        let acct_hook = acct.to_string();
        set_after_handover_abort_hook(
            acct,
            Box::new(move || {
                // Concurrent board overlay sees `!is_alive` and clears `h.autonomous_busy`.
                let mut board_sess = crate::model::Session {
                    account: acct_hook,
                    hosted: true,
                    live: false,
                    status: crate::model::Status::Idle,
                    title: "s-auto".into(),
                    ..crate::fixtures::session(&key_hook)
                };
                super::super::overlay_at(&mut board_sess, 2000, 2000);
                assert!(!state().sessions[&key_hook].autonomous_busy);
            }),
        );

        let _ = hand_over_with(|a| a == acct);
        assert!(state().sessions[&key_auto].not_cut_off.is_some(), "unverified autonomous exit must record not_cut_off even after concurrent overlay_at");
        let disk = super::super::remember::load_remembered_in(&hosted_path, 3000);
        assert!(disk[0].paused_turn.is_some(), "unverified autonomous exit must persist durable paused_turn on disk");
        drop(ag);
        state().sessions.remove(&key_ctrl);
        super::super::tests::cleanup_session(acct, &key_auto, &dir);
    }

    /// PR #498 review #3 & #10:
    /// - #3: A loaded cut-off session (e.g. reloaded for a permission-mode change between two
    ///   consecutive handovers) keeps its queued prompts and switches across a second skipped
    ///   handover.
    /// - #10: Deferred automated work on an `autonomous_busy` session survives a second skipped
    ///   handover and is carried with `dispatch_idle_priority = true`.
    #[test]
    fn pr498_two_consecutive_handovers_preserve_cut_and_autonomous_deferred_work() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-498-second-skipped-handover-cut-and-auto";
        let dir = crate::store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key_ctrl = super::super::key_of(Harness::Antigravity, acct, "s-ctrl");
        let key_cut = super::super::key_of(Harness::Antigravity, acct, "s-cut");
        let key_auto = super::super::key_of(Harness::Antigravity, acct, "s-auto");
        super::super::remember::remember_in(
            &hosted_path,
            super::super::remember::Remembered::new(Harness::Antigravity, acct.into(), "s-cut".into(), dir.to_string_lossy().into_owned()),
        )
        .unwrap();

        let ag = super::super::tests::stand_in(acct, "while IFS= read -r _; do :; done", &dir);
        let cut_auto = queue::make_as(crate::acp::by_codealong("Queued behind reloaded cut"), Some(super::super::QueueAuthor::Codealong));
        let auto_deferred = queue::make_as(crate::acp::by_codealong("Deferred on autonomous session"), Some(super::super::QueueAuthor::Codealong));
        state().sessions.insert(
            key_ctrl.clone(),
            Hosted { account: acct.into(), id: "s-ctrl".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, held: true, loading: 1, ..Default::default() },
        );
        // Loaded cut-off session (simulating a permission-mode `load` between two handovers).
        state().sessions.insert(
            key_cut.clone(),
            Hosted {
                account: acct.into(),
                id: "s-cut".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                running: false,
                cut_off: Some(2000),
                priority_next: vec![cut_auto.clone().into()],
                pending_model: Some("claude-opus-4-6".into()),
                after_prompt_switch: super::super::options::AfterPromptSwitch::from_slots(
                    Some(super::super::options::BoundSwitch { prompt_id: cut_auto.id.clone(), value: "claude-sonnet-4-6".into(), seq: 0 }),
                    None,
                ),
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        // Autonomous-busy session with deferred automated follow-up and pending switch.
        state().sessions.insert(
            key_auto.clone(),
            Hosted {
                account: acct.into(),
                id: "s-auto".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                running: false,
                autonomous_busy: true,
                autonomous_at: 2000,
                dispatch_idle: true,
                queue: vec![auto_deferred.clone()],
                pending_model: Some("claude-haiku-4-5".into()),
                ..Default::default()
            },
        );

        let (handed, recovered) = hand_over_with(|a| a == acct);
        assert!(handed.is_empty());

        let cut_rec = recovered.iter().find(|r| r.key == key_cut).expect("reloaded cut session must carry switches across 2nd skipped handover");
        assert!(!cut_rec.dispatch_idle_priority);
        assert_eq!(cut_rec.priority_next_ids, vec![cut_auto.id.clone()]);
        assert_eq!(cut_rec.pending_model.as_deref(), Some("claude-opus-4-6"));
        assert_eq!(cut_rec.after_prompt_model_id.as_deref(), Some(cut_auto.id.as_str()));
        assert_eq!(cut_rec.after_prompt_model.as_deref(), Some("claude-sonnet-4-6"));

        let auto_rec = recovered.iter().find(|r| r.key == key_auto).expect("autonomous-busy deferred work must survive 2nd skipped handover");
        assert!(auto_rec.dispatch_idle_priority);
        assert_eq!(auto_rec.queue.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![auto_deferred.id.as_str()]);
        assert_eq!(auto_rec.pending_model.as_deref(), Some("claude-haiku-4-5"));

        drop(ag);
        state().sessions.remove(&key_ctrl);
        state().sessions.remove(&key_auto);
        super::super::tests::cleanup_session(acct, &key_cut, &dir);
    }

    /// PR #498 review #4 & #11:
    /// - #4 (cold): Autonomous activity arriving between `claim_cold_work` and `send_held` leaves
    ///   the prompt queued with `dispatch_idle = true` instead of sending into the autonomous turn.
    /// - #4 (loaded): Autonomous activity arriving during a loaded switch RPC prevents
    ///   `settle_switch_worker_locked` from promoting the queued prompt until `overlay_at` is idle.
    /// - #11: `close_when_idle` closing a held `autonomous_busy` session clears `autonomous_busy`
    ///   in `finish_close` so `on_close_finished` wakes the deferred prompt immediately.
    #[test]
    fn pr498_autonomous_busy_gates_cold_and_loaded_promotion_and_wakes_on_close() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));

        // Part A (#4 cold race): autonomous_busy arrives after cold dequeue, before `send_held`.
        {
            let acct = "test-498-cold-autonomous-race";
            let dir = crate::store::test_dir(acct);
            let key = super::super::key_of(Harness::Antigravity, acct, "s-cold-auto");
            let log = dir.join("cold-auto.log");
            let script = format!(
                r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) printf 'RESUME\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":[]}}}}";; *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
                log.display(),
                log.display(),
            );
            let ag = super::super::tests::stand_in(acct, &script, &dir);
            *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
            let msg = queue::make_as(crate::acp::by_codealong("Hold during cold autonomous race"), Some(super::super::QueueAuthor::Codealong));
            state().sessions.insert(
                key.clone(),
                Hosted { account: acct.into(), id: "s-cold-auto".into(), cwd: dir.to_string_lossy().into_owned(), loaded: false, held: false, ..Default::default() },
            );
            let carried = HandedRecoveredQueue {
                key: key.clone(),
                account: acct.into(),
                id: "s-cold-auto".into(),
                cwd: dir.to_string_lossy().into_owned(),
                queue: vec![msg.clone()],
                priority_next_ids: vec![msg.id.clone()],
                dispatch_idle_priority: true,
                ..Default::default()
            };
            assert_eq!(take_over_recovered_queues_with(vec![carried], false), 1);

            let (hook_hit_tx, hook_hit_rx) = std::sync::mpsc::channel();
            let key_hook = key.clone();
            set_after_cold_idle_dequeue_hook(
                key.clone(),
                Some(Box::new(move || {
                    // Simulate autonomous activity arriving right after `claim_cold_work` releases `state()`.
                    super::super::set(&key_hook, |h| {
                        h.loaded = true;
                        h.held = true;
                        h.autonomous_busy = true;
                        h.autonomous_at = 1000;
                    });
                    let _ = hook_hit_tx.send(());
                })),
            );
            let a_cfg = super::super::tests::test_account(acct, "antigravity");
            assert_eq!(flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_cfg.clone())), 1);
            hook_hit_rx.recv_timeout(Duration::from_secs(5)).expect("cold dequeue hook ran");
            super::super::tests::wait_until("held prompt re-queued behind autonomous_busy", 5, || {
                let st = state();
                st.sessions.get(&key).is_some_and(|h| h.steering.is_none() && h.priority_next.iter().any(|m| m.id == msg.id) && h.dispatch_idle)
            });
            std::thread::sleep(Duration::from_millis(60));
            assert!(!log.exists(), "send_held must NOT send into autonomous turn");

            // Now `overlay_at` observes it idle -> prompt delivers once.
            let mut board_sess = crate::model::Session {
                account: acct.into(),
                hosted: true,
                live: false,
                status: crate::model::Status::Idle,
                title: "s-cold-auto".into(),
                ..crate::fixtures::session(&key)
            };
            super::super::overlay_at(&mut board_sess, 2000, 2000);
            super::super::tests::wait_until("re-queued prompt sent after autonomous turn ends", 5, || {
                !state().sessions[&key].running && std::fs::read_to_string(&log).is_ok_and(|s| s.contains("Hold during cold autonomous race"))
            });
            drop(ag);
            super::super::tests::cleanup_session(acct, &key, &dir);
        }

        // Part B (#4 loaded switch race): autonomous_busy arrives during a loaded switch RPC.
        {
            let acct = "test-498-loaded-switch-autonomous-race";
            let dir = crate::store::test_dir(acct);
            let key = super::super::key_of(Harness::Antigravity, acct, "s-sw-auto");
            let log = dir.join("sw-auto.log");
            let saw_set = dir.join("saw_set");
            let set_gate = dir.join("set_gate");
            let opts = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;
            let opts_opus = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;
            let script = format!(
                r#"
parent=$$
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/set_config_option"'*)
            printf 'SET\n' >> '{log}'
            : > '{saw}'
            while [ ! -f '{gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts}}}}}"
            ;;
        *'"method":"session/prompt"'*)
            printf 'PROMPT:%s\n' "$line" >> '{log}'
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
            ;;
    esac
done
"#,
                log = log.display(),
                saw = saw_set.display(),
                gate = set_gate.display(),
                opts = opts_opus.replace('"', r#"\""#),
            );
            let ag = super::super::tests::stand_in(acct, &script, &dir);
            let mut h = Hosted {
                account: acct.into(),
                id: "s-sw-auto".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                pending_model: Some("opus".into()),
                options: serde_json::from_str(opts).unwrap(),
                ..Default::default()
            };
            queue::enqueue(&mut h, crate::acp::by_codealong("Wait behind autonomous switch"), Some(super::super::QueueAuthor::Codealong));
            state().sessions.insert(key.clone(), h);

            queue::flush_queued(ag.clone(), key.clone());
            super::super::tests::wait_until("switch RPC in flight", 5, || saw_set.exists());

            // Autonomous activity starts WHILE `session/set_config_option` is in flight.
            super::super::set(&key, |h| {
                h.autonomous_busy = true;
                h.autonomous_at = 1000;
            });
            std::fs::write(&set_gate, "go").unwrap();
            super::super::tests::wait_until("switch worker went idle without promoting prompt", 5, || !state().sessions[&key].running);
            std::thread::sleep(Duration::from_millis(60));
            let during = std::fs::read_to_string(&log).unwrap_or_default();
            assert!(during.contains("SET") && !during.contains("PROMPT"), "switch may complete but prompt must not promote while autonomous_busy: {during}");
            assert!(state().sessions[&key].dispatch_idle, "held prompt must retain dispatch_idle for overlay_at wake");

            let mut board_sess = crate::model::Session {
                account: acct.into(),
                hosted: true,
                live: false,
                status: crate::model::Status::Idle,
                title: "s-sw-auto".into(),
                ..crate::fixtures::session(&key)
            };
            super::super::overlay_at(&mut board_sess, 2000, 2000);
            super::super::tests::wait_until("prompt delivered once autonomous turn ends", 5, || {
                !state().sessions[&key].running && std::fs::read_to_string(&log).is_ok_and(|s| s.contains("Wait behind autonomous switch"))
            });
            drop(ag);
            super::super::tests::cleanup_session(acct, &key, &dir);
        }

        // Part C (#11): `close_when_idle` closing a held `autonomous_busy` session wakes deferred work on `finish_close`.
        {
            let acct = "test-498-close-autonomous-wakes-idle";
            let dir = crate::store::test_dir(acct);
            let key = super::super::key_of(Harness::Antigravity, acct, "s-close-auto");
            let log = dir.join("close-auto.log");
            let saw_close = dir.join("saw_close");
            let close_gate = dir.join("close_gate");
            let script = format!(
                r#"
parent=$$
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/close"'*)
            printf 'CLOSE\n' >> '{log}'
            : > '{saw}'
            while [ ! -f '{gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{}}}}"
            ;;
        *'"method":"session/resume"'*)
            printf 'RESUME\n' >> '{log}'
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":[]}}}}"
            ;;
        *'"method":"session/prompt"'*)
            printf 'PROMPT:%s\n' "$line" >> '{log}'
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
            ;;
    esac
done
"#,
                log = log.display(),
                saw = saw_close.display(),
                gate = close_gate.display(),
            );
            let ag = super::super::tests::stand_in(acct, &script, &dir);
            *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {}, "close": {} } });
            let mut h = Hosted {
                account: acct.into(),
                id: "s-close-auto".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                autonomous_busy: true,
                autonomous_at: 1000,
                dispatch_idle: true,
                ..Default::default()
            };
            queue::enqueue(&mut h, crate::acp::by_codealong("Wake after close_when_idle on autonomous"), Some(super::super::QueueAuthor::Codealong));
            state().sessions.insert(key.clone(), h);

            super::super::release::close_when_idle(&key);
            super::super::tests::wait_until("session/close in flight", 5, || {
                saw_close.exists() && state().sessions[&key].teardown == super::super::release::TearDown::Closing
            });
            // Park lookup via `flush_queued_with_lookup` while Closing (as any live wake does).
            let a_cfg = super::super::tests::test_account(acct, "antigravity");
            queue::flush_queued_with_lookup(ag.clone(), key.clone(), Some(Box::new(move |_, _| Ok(a_cfg.clone()))));
            std::fs::write(&close_gate, "go").unwrap();
            super::super::tests::wait_until("deferred prompt resumes after close clears autonomous_busy", 5, || {
                !state().sessions[&key].running
                    && !state().sessions[&key].teardown.is_active()
                    && std::fs::read_to_string(&log).is_ok_and(|s| s.contains("Wake after close_when_idle on autonomous"))
            });
            let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
            assert_eq!(lines[0], "CLOSE");
            assert_eq!(lines[1], "RESUME");
            assert!(lines[2].contains("Wake after close_when_idle on autonomous"));
            drop(ag);
            super::super::tests::cleanup_session(acct, &key, &dir);
        }
    }

    #[test]
    fn cleanup_settling_before_autonomous_turn_ends_keeps_loaded_prompt_parked_until_overlay_idle() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-cleanup-before-autonomous-idle-keeps-prompt-parked";
        let dir = crate::store::test_dir(acct);
        let key = super::super::key_of(Harness::Antigravity, acct, "s1");

        let log = dir.join("auto-cleanup.log");
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            log.display(),
        );
        let ag = super::super::tests::stand_in(acct, &script, &dir);
        let msg = queue::make_as(crate::acp::by_codealong("Prompt waits for autonomous idle after cleanup"), Some(queue::QueueAuthor::Codealong));
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                running: false,
                autonomous_busy: true,
                autonomous_at: 1000,
                queue: vec![msg],
                ..Default::default()
            },
        );

        // 1. Block cleanup and register waiting idle dispatch (creating the `Waiting` entry in map).
        crate::procs::set_cleanup_blocked_for_test(acct, true);
        assert!(!dispatch_idle_session(&key, None, None));
        assert!(has_waiting_idle_dispatch(&key));

        // 2. Cleanup settles FIRST while `autonomous_busy` is STILL true: prompt must stay parked!
        crate::procs::set_cleanup_blocked_for_test(acct, false);
        on_cleanup_settled(acct);
        std::thread::sleep(Duration::from_millis(80));
        assert!(!log.exists(), "cleanup settlement must NOT launch prompt while autonomous_busy is true");
        assert!(has_waiting_idle_dispatch(&key));

        // 3. `overlay_at` observes harness idle -> clears `autonomous_busy` and dispatches prompt once!
        let mut s = crate::fixtures::session("s1");
        s.key = key.clone();
        s.account = acct.into();
        s.status = crate::model::Status::Idle;
        s.turn_open = false;
        super::super::overlay_at(&mut s, 2000, 2000);
        assert!(wait_until(Duration::from_secs(5), || {
            !state().sessions[&key].running && std::fs::read_to_string(&log).is_ok_and(|l| l.contains("Prompt waits for autonomous idle after cleanup"))
        }));
        assert_eq!(std::fs::read_to_string(&log).unwrap().lines().count(), 1);
        drop(ag);
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    /// PR #500 review #1: A switch worker running on a loaded `autonomous_busy` session must be
    /// detached as a switch worker (not a `Waiting` prompt `Claim` bypassed by `turn.stop()`):
    /// - Verified exit preserves queued automated follow-ups and requested switches.
    /// - Unverified exit records a durable recovery block (`not_cut_off` + `paused_turn`).
    #[test]
    fn pr500_switch_worker_on_autonomous_session_verified_and_unverified_detach() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let opts = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;

        // Part A: Verified exit with `session/set_config_option` held open preserves queue + switch.
        {
            let acct = "test-500-auto-switch-verified";
            let dir = crate::store::test_dir(acct);
            let key = super::super::key_of(Harness::Antigravity, acct, "s-sw-v");
            let saw_set = dir.join("saw_set");
            let script = format!(
                r#"while IFS= read -r line; do case "$line" in *'"method":"session/set_config_option"'*) : > '{}';; esac; done"#,
                saw_set.display(),
            );
            let ag = super::super::tests::stand_in(acct, &script, &dir);
            let auto_msg = queue::make_as(crate::acp::by_codealong("Follow-up on autonomous switch"), Some(super::super::QueueAuthor::Codealong));
            state().sessions.insert(
                key.clone(),
                Hosted {
                    account: acct.into(),
                    id: "s-sw-v".into(),
                    cwd: dir.to_string_lossy().into_owned(),
                    loaded: true,
                    held: true,
                    autonomous_busy: true,
                    autonomous_at: 1000,
                    pending_model: Some("opus".into()),
                    priority_next: vec![auto_msg.clone().into()],
                    options: serde_json::from_str(opts).unwrap(),
                    ..Default::default()
                },
            );
            queue::flush_queued(ag.clone(), key.clone());
            super::super::tests::wait_until("switch RPC in flight on autonomous session", 5, || saw_set.exists() && state().sessions[&key].is_switch_worker());

            let (handed, recovered) = hand_over_with(|a| a == acct);
            assert!(handed.is_empty());
            let rec = recovered.iter().find(|r| r.key == key).expect("verified autonomous switch worker must carry follow-up and switch");
            assert!(rec.dispatch_idle_priority);
            assert_eq!(rec.priority_next_ids, vec![auto_msg.id.clone()]);
            assert_eq!(rec.pending_model.as_deref(), Some("opus"));
            drop(ag);
            super::super::tests::cleanup_session(acct, &key, &dir);
        }

        // Part B: Unverified exit (ungrouped adapter) with `session/set_config_option` held open records durable pause.
        {
            let acct = "test-500-auto-switch-unverified";
            let dir = crate::store::test_dir(acct);
            let hosted_path = dir.join("hosted.json");
            let key = super::super::key_of(Harness::Antigravity, acct, "s-sw-u");
            super::super::remember::remember_in(
                &hosted_path,
                super::super::remember::Remembered::new(Harness::Antigravity, acct.into(), "s-sw-u".into(), dir.to_string_lossy().into_owned()),
            )
            .unwrap();
            let saw_set = dir.join("saw_set");
            let script = format!(
                r#"while IFS= read -r line; do case "$line" in *'"method":"session/set_config_option"'*) : > '{}';; esac; done"#,
                saw_set.display(),
            );
            let cmd = super::super::tests::stand_in_sh(&script);
            let client = crate::rpc::Client::spawn(cmd, crate::rpc::Stderr::Tail, crate::rpc::Wire::JsonRpc2, |_, _| {}).unwrap();
            assert!(!client.workers_verified());
            let ag = Arc::new(Agent { account: acct.into(), who: None, packages: None, told: Some(client_capabilities()), client, caps: Mutex::new(Value::Null), leases: std::sync::atomic::AtomicUsize::new(0) });
            state().agents.insert(acct.into(), ag.clone());
            state().sessions.insert(
                key.clone(),
                Hosted {
                    account: acct.into(),
                    id: "s-sw-u".into(),
                    cwd: dir.to_string_lossy().into_owned(),
                    loaded: true,
                    held: true,
                    autonomous_busy: true,
                    autonomous_at: 1000,
                    pending_model: Some("opus".into()),
                    options: serde_json::from_str(opts).unwrap(),
                    remembered: true,
                    remembered_file: Some(hosted_path.clone()),
                    ..Default::default()
                },
            );
            queue::flush_queued(ag.clone(), key.clone());
            super::super::tests::wait_until("switch RPC in flight on ungrouped autonomous session", 5, || saw_set.exists() && state().sessions[&key].is_switch_worker());

            let _ = hand_over_with(|a| a == acct);
            assert!(state().sessions[&key].not_cut_off.is_some(), "unverified autonomous switch worker must record not_cut_off");
            let disk = super::super::remember::load_remembered_in(&hosted_path, 3000);
            assert!(disk[0].paused_turn.is_some(), "unverified autonomous switch worker must persist durable paused_turn");
            drop(ag);
            super::super::tests::cleanup_session(acct, &key, &dir);
        }
    }

    /// PR #500 review #2: A single-session writable adapter whose settled prompt waiter is held
    /// past `TURN_SETTLE_WAIT` (so `Client::hand_over()` closes stdin before `!settled` rejects
    /// handover) must still preserve queued follow-ups and pending switches on verified detach.
    #[test]
    fn pr500_rejected_hand_over_after_turn_settle_wait_preserves_followups() {
        if !crate::os::procs::supports_pipe_handover() {
            return;
        }
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-500-rejected-settle-wait";
        let dir = crate::store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = super::super::key_of(Harness::Antigravity, acct, "s-settle-reject");
        super::super::remember::remember_in(
            &hosted_path,
            super::super::remember::Remembered::new(Harness::Antigravity, acct.into(), "s-settle-reject".into(), dir.to_string_lossy().into_owned()),
        )
        .unwrap();

        let saw_prompt = dir.join("saw_prompt");
        let prompt_gate = dir.join("prompt_gate");
        let script = format!(
            r#"
parent=$$
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/prompt"'*)
            : > '{saw}'
            while [ ! -f '{gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
            ;;
    esac
done
"#,
            saw = saw_prompt.display(),
            gate = prompt_gate.display(),
        );
        let ag = super::super::tests::stand_in(acct, &script, &dir);
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s-settle-reject".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        let (pause_tx, pause_rx) = std::sync::mpsc::channel();
        super::super::remember::pause_after_prompt(&key, pause_rx);
        let a_cfg = super::super::tests::test_account(acct, "antigravity");
        super::super::send(&a_cfg, &key, "Turn held past TURN_SETTLE_WAIT", None).unwrap();
        super::super::tests::wait_until("prompt in flight", 5, || saw_prompt.exists() && state().sessions[&key].prompt_id.is_some());

        let auto_msg = queue::make_as(crate::acp::by_codealong("Follow-up after rejected settle wait"), Some(super::super::QueueAuthor::Codealong));
        {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            h.priority_next.push(auto_msg.clone().into());
            h.pending_model = Some("claude-opus-4-6".into());
        }
        // Settle the RPC response in the reader while keeping `run_turn_loop` paused past TURN_SETTLE_WAIT.
        std::fs::write(&prompt_gate, "go").unwrap();
        super::super::tests::wait_until("reader settled prompt RPC", 5, || ag.client.pending_ids().is_empty());

        // No artificial loading sibling: `hand_over_matching` calls `Client::hand_over()` (closing
        // stdin), waits `TURN_SETTLE_WAIT`, rejects the transfer, and `drain_unwritable_and_orphans`
        // must still preserve the follow-up and pending switch because handover itself closed stdin.
        let (handed, recovered) = hand_over_with(|a| a == acct);
        let _ = pause_tx.send(());
        assert!(handed.is_empty(), "stalled turn waiter must cause handover rejection");
        let rec = recovered.iter().find(|r| r.key == key).expect("rejected writable handover must preserve settled turn follow-up");
        assert!(rec.dispatch_idle_priority);
        assert_eq!(rec.priority_next_ids, vec![auto_msg.id.clone()]);
        assert_eq!(rec.pending_model.as_deref(), Some("claude-opus-4-6"));
        drop(ag);
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    /// PR #500 review #3: If a running turn on a skipped account is omitted by `snapshot_skipped_idle`
    /// and its waiter then completes cleanly in `run_turn_loop`'s `HANDING_OVER` branch BEFORE
    /// `claim_for_handover_abort`, verified detach must still preserve its queued follow-ups and
    /// pending switches instead of draining them via `return_waiting`.
    #[test]
    fn pr500_turn_completing_in_handing_over_between_snapshot_and_claim_preserves_work() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-500-complete-between-snapshot-and-claim";
        let dir = crate::store::test_dir(acct);
        let key_ctrl = super::super::key_of(Harness::Antigravity, acct, "s-ctrl");
        let key_run = super::super::key_of(Harness::Antigravity, acct, "s-run");
        let saw_prompt = dir.join("saw_prompt");
        let prompt_gate = dir.join("prompt_gate");
        let script = format!(
            r#"
parent=$$
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/prompt"'*)
            : > '{saw}'
            while [ ! -f '{gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
            ;;
    esac
done
"#,
            saw = saw_prompt.display(),
            gate = prompt_gate.display(),
        );
        let ag = super::super::tests::stand_in(acct, &script, &dir);
        state().sessions.insert(
            key_ctrl.clone(),
            Hosted { account: acct.into(), id: "s-ctrl".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, held: true, loading: 1, ..Default::default() },
        );
        state().sessions.insert(
            key_run.clone(),
            Hosted { account: acct.into(), id: "s-run".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, held: true, ..Default::default() },
        );

        let (pause_tx, pause_rx) = std::sync::mpsc::channel();
        super::super::remember::pause_after_prompt(&key_run, pause_rx);
        let a_cfg = super::super::tests::test_account(acct, "antigravity");
        super::super::send(&a_cfg, &key_run, "Turn finishing between snapshot and claim", None).unwrap();
        super::super::tests::wait_until("prompt in flight", 5, || saw_prompt.exists() && state().sessions[&key_run].prompt_id.is_some());

        let auto_msg = queue::make_as(crate::acp::by_codealong("Follow-up after HANDING_OVER finish"), Some(super::super::QueueAuthor::Codealong));
        {
            let mut st = state();
            let h = st.sessions.get_mut(&key_run).unwrap();
            h.priority_next.push(auto_msg.clone().into());
            h.pending_model = Some("claude-opus-4-6".into());
        }
        std::fs::write(&prompt_gate, "go").unwrap();
        super::super::tests::wait_until("reader settled prompt", 5, || ag.client.pending_ids().is_empty());

        // Release `pause_after_prompt` AFTER `snapshot_skipped_idle` (which saw `h.running == true`
        // and skipped `key_run`) and WAIT for `run_turn_loop` to complete in the `HANDING_OVER`
        // branch (`!h.running`) BEFORE `drain_unwritable_and_orphans` calls `claim_for_handover_abort`.
        let key_hook = key_run.clone();
        AFTER_UNWRITABLE_SNAPSHOT_HOOK.get_or_init(|| Mutex::new(HashMap::new())).lock().unwrap().insert(
            acct.to_string(),
            Box::new(move || {
                let _ = pause_tx.send(());
                super::super::tests::wait_until("run_turn_loop completed in HANDING_OVER branch", 5, || !state().sessions[&key_hook].running);
            }),
        );

        let (handed, recovered) = hand_over_with(|a| a == acct);
        assert!(handed.is_empty());
        let rec = recovered.iter().find(|r| r.key == key_run).expect("idle session finished between snapshot and claim must preserve follow-up and switch");
        assert!(rec.dispatch_idle_priority);
        assert_eq!(rec.priority_next_ids, vec![auto_msg.id.clone()]);
        assert_eq!(rec.pending_model.as_deref(), Some("claude-opus-4-6"));
        drop(ag);
        state().sessions.remove(&key_ctrl);
        super::super::tests::cleanup_session(acct, &key_run, &dir);
    }

    /// PR #500 review #4: A board scan (`overlay_at`) arriving while `session/close` is in flight
    /// (`TearDown::Closing`) must NOT clear `h.autonomous_busy`; if the adapter refuses the close,
    /// `on_close_finished` must NOT resume the session or send the deferred prompt into the active
    /// autonomous worker.
    #[test]
    fn pr500_overlay_during_closing_and_refused_close_preserves_autonomous_busy() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-500-closing-refused-autonomous";
        let dir = crate::store::test_dir(acct);
        let key = super::super::key_of(Harness::Antigravity, acct, "s-close-refused");
        let log = dir.join("close-refused.log");
        let saw_close = dir.join("saw_close");
        let close_gate = dir.join("close_gate");
        let script = format!(
            r#"
parent=$$
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/close"'*)
            printf 'CLOSE\n' >> '{log}'
            : > '{saw}'
            while [ ! -f '{gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{{\"code\":-32603,\"message\":\"busy\"}}}}"
            ;;
        *'"method":"session/resume"'*)
            printf 'RESUME\n' >> '{log}'
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":[]}}}}"
            ;;
        *'"method":"session/prompt"'*)
            printf 'PROMPT:%s\n' "$line" >> '{log}'
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
            ;;
    esac
done
"#,
            log = log.display(),
            saw = saw_close.display(),
            gate = close_gate.display(),
        );
        let ag = super::super::tests::stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {}, "close": {} } });
        let mut h = Hosted {
            account: acct.into(),
            id: "s-close-refused".into(),
            cwd: dir.to_string_lossy().into_owned(),
            loaded: true,
            held: true,
            autonomous_busy: true,
            autonomous_at: 1000,
            dispatch_idle: true,
            ..Default::default()
        };
        queue::enqueue(&mut h, crate::acp::by_codealong("Must wait on refused close"), Some(super::super::QueueAuthor::Codealong));
        state().sessions.insert(key.clone(), h);

        super::super::release::close_when_idle(&key);
        super::super::tests::wait_until("session/close in flight", 5, || {
            saw_close.exists() && state().sessions[&key].teardown == super::super::release::TearDown::Closing
        });
        let a_cfg = super::super::tests::test_account(acct, "antigravity");
        queue::flush_queued_with_lookup(ag.clone(), key.clone(), Some(Box::new(move |_, _| Ok(a_cfg.clone()))));

        // Board scan during `TearDown::Closing` must NOT clear `autonomous_busy`.
        let mut board_sess = crate::model::Session {
            account: acct.into(),
            hosted: true,
            live: false,
            status: crate::model::Status::Idle,
            title: "s-close-refused".into(),
            ..crate::fixtures::session(&key)
        };
        super::super::overlay_at(&mut board_sess, 2000, 2000);
        assert!(state().sessions[&key].autonomous_busy, "overlay_at during TearDown::Closing must preserve autonomous_busy");

        // Refuse `session/close`: `finish_close` leaves `held = true` and `autonomous_busy = true`,
        // so `on_close_finished` must NOT resume or send the prompt.
        std::fs::write(&close_gate, "go").unwrap();
        super::super::tests::wait_until("refused close finished", 5, || !state().sessions[&key].teardown.is_active());
        std::thread::sleep(Duration::from_millis(80));
        let lines_after_refusal = std::fs::read_to_string(&log).unwrap_or_default();
        assert!(
            !lines_after_refusal.contains("RESUME") && !lines_after_refusal.contains("PROMPT"),
            "refused close on autonomous session must NOT resume or send prompt: {lines_after_refusal}"
        );
        assert!(state().sessions[&key].autonomous_busy);
        drop(ag);
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    /// PR #500 review #5: When handover interrupts an in-flight post-turn `session/set_config_option`
    /// RPC (after `take_pending_switch` moved targets into `h.inherited_switch`), verified detach
    /// must restore outstanding `inherited_switch` targets into `pending_model`/`pending_effort`
    /// without clobbering a newer request for the same slot.
    #[test]
    fn pr500_post_turn_inherited_switch_restored_on_skipped_handover_without_clobbering_newer() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-500-post-turn-inherited-switch";
        let dir = crate::store::test_dir(acct);
        let key = super::super::key_of(Harness::Antigravity, acct, "s-post-sw");
        let saw_prompt = dir.join("saw_prompt");
        let prompt_gate = dir.join("prompt_gate");
        let saw_set = dir.join("saw_set");
        let opts = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"low"},{"value":"medium"},{"value":"high"}]}]"#;
        let script = format!(
            r#"
parent=$$
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/prompt"'*)
            : > '{saw_p}'
            while [ ! -f '{p_gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
            ;;
        *'"method":"session/set_config_option"'*)
            : > '{saw_s}'
            ;;
    esac
done
"#,
            saw_p = saw_prompt.display(),
            p_gate = prompt_gate.display(),
            saw_s = saw_set.display(),
        );
        let ag = super::super::tests::stand_in(acct, &script, &dir);
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s-post-sw".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                options: serde_json::from_str(opts).unwrap(),
                ..Default::default()
            },
        );
        let auto_msg = queue::make_as(crate::acp::by_codealong("Follow-up needing opus + low"), Some(super::super::QueueAuthor::Codealong));
        let a_cfg = super::super::tests::test_account(acct, "antigravity");
        super::super::send(&a_cfg, &key, "Turn finishing into post-turn switch", None).unwrap();
        super::super::tests::wait_until("prompt in flight", 5, || saw_prompt.exists() && state().sessions[&key].prompt_id.is_some());
        // Queue ("opus", "high") DURING the running turn, then let `session/prompt` finish so
        // `run_turn_loop` enters post-turn `take_pending_switch` -> `session/set_config_option`.
        {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            h.pending_model = Some("opus".into());
            h.pending_effort = Some("high".into());
        }
        std::fs::write(&prompt_gate, "go").unwrap();
        // Wait until `session/prompt` finished and `take_pending_switch` moved ("opus", "high")
        // into `inherited_switch` and sent `session/set_config_option`.
        super::super::tests::wait_until("post-turn set_config_option in flight", 5, || {
            saw_set.exists() && state().sessions[&key].inherited_switch.0.as_deref() == Some("opus")
        });
        // Queue a newer effort ("low") while keeping `pending_model == None`, plus an automated follow-up.
        {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            h.pending_effort = Some("low".into());
            h.priority_next.push(auto_msg.clone().into());
        }

        let (handed, recovered) = hand_over_with(|a| a == acct);
        assert!(handed.is_empty());
        let rec = recovered.iter().find(|r| r.key == key).expect("interrupted post-turn switch must be carried in HandedRecoveredQueue");
        assert!(rec.dispatch_idle_priority);
        assert_eq!(rec.pending_model.as_deref(), Some("opus"), "outstanding inherited model must be restored");
        assert_eq!(rec.pending_effort.as_deref(), Some("low"), "newer pending_effort must NOT be clobbered by old inherited effort");
        assert_eq!(rec.priority_next_ids, vec![auto_msg.id.clone()]);
        drop(ag);
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    /// PR #501 review #2: A permission opening in the window between `claim_cold_work` dequeue and
    /// `send_held` turn claim must NOT start a held Codealong prompt and must NOT drop a held
    /// Agent prompt via `WaitsOnItsUser` — both are re-parked with their original ID and priority
    /// until the permission withdraws.
    #[test]
    fn permission_opening_after_cold_dequeue_reparks_codealong_and_agent_prompts_with_id_and_priority() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));

        for (tag, author, needle, prompt_text) in [
            (
                "codealong",
                queue::QueueAuthor::Codealong,
                "Held codealong prompt reparked on permission",
                crate::acp::by_codealong("Held codealong prompt reparked on permission"),
            ),
            (
                "agent",
                queue::QueueAuthor::Agent,
                "Held agent prompt reparked on permission",
                "Held agent prompt reparked on permission".to_string(),
            ),
        ] {
            let acct = format!("test-cold-dequeue-perm-race-{tag}");
            let dir = crate::store::test_dir(&acct);
            let key = super::super::key_of(Harness::Antigravity, &acct, "s1");
            let log = dir.join("perm-race.log");
            let script = format!(
                r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":[]}}}}";; *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
                log.display(),
            );
            let ag = super::super::tests::stand_in(&acct, &script, &dir);
            *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });

            let msg = queue::make_as(prompt_text.clone(), Some(author));
            let orig_id = msg.id.clone();
            state().sessions.insert(
                key.clone(),
                Hosted {
                    account: acct.clone(),
                    id: "s1".into(),
                    cwd: dir.to_string_lossy().into_owned(),
                    loaded: false,
                    held: false,
                    dispatch_idle: true,
                    priority_next: vec![msg],
                    ..Default::default()
                },
            );

            // Inject an open permission right after `claim_cold_work` dequeues into `h.steering`
            // and before `send_held` acquires `state()`.
            let k_hook = key.clone();
            set_after_cold_idle_dequeue_hook(
                key.clone(),
                Some(Box::new(move || {
                    super::super::set(&k_hook, |h| {
                        h.loaded = true;
                        h.held = true;
                        h.permissions.push(super::super::Permission {
                            rpc: json!(91),
                            tool_call: "tc-91".into(),
                            label: "Approve tool".into(),
                            input: None,
                            options: vec![super::super::Offered { id: "allow".into(), kind: "allow_once".into(), name: "Allow".into() }],
                            plan: false,
                            answering: false,
                            asked_at: 2000,
                            form: None,
                            link: None,
                        });
                    });
                })),
            );

            let a_cfg = super::super::tests::test_account(&acct, "antigravity");
            let a_lookup = a_cfg.clone();
            assert!(dispatch_idle_session(&key, Some(true), Some(Box::new(move |_, _| Ok(a_lookup.clone())))));

            super::super::tests::wait_until("held prompt re-parked with original id and priority", 5, || {
                let st = state();
                st.sessions.get(&key).is_some_and(|h| {
                    !h.running
                        && h.steering.is_none()
                        && h.priority_next.iter().any(|m| m.id == orig_id)
                        && has_waiting_idle_dispatch(&key)
                })
            });
            std::thread::sleep(Duration::from_millis(60));
            assert!(!log.exists(), "{tag} prompt must NOT send while permission is open");

            // Withdraw the permission -> coalesced `schedule_idle_recheck` sends the prompt once!
            super::super::permissions::on_withdrawn(&acct, &ag.client, &json!(91));
            super::super::tests::wait_until("re-parked prompt dispatched after withdrawal", 5, || {
                !state().sessions[&key].running
                    && std::fs::read_to_string(&log).is_ok_and(|l| l.contains(needle))
            });
            let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
            assert_eq!(lines.len(), 1, "{tag} prompt must send exactly once after withdrawal: {lines:?}");
            drop(ag);
            super::super::tests::cleanup_session(&acct, &key, &dir);
        }
    }

    /// PR #503 review #1: Answering an out-of-turn permission while a switch-only worker is blocked
    /// must NOT write `TurnMark::Active` for `h.since` to `hosted.json`, so after verified detach
    /// and disk reload the session is not treated as cut off and its follow-up runs exactly once.
    #[test]
    fn pr503_answered_permission_during_blocked_switch_worker_runs_followup_once_after_reload() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-503-perm-during-switch-worker";
        let dir = crate::store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = super::super::key_of(Harness::Antigravity, acct, "s-perm-sw");
        super::super::remember::remember_in(
            &hosted_path,
            super::super::remember::Remembered::new(Harness::Antigravity, acct.into(), "s-perm-sw".into(), dir.to_string_lossy().into_owned()),
        )
        .unwrap();

        let opts = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;
        let saw_set = dir.join("saw_set");
        let set_gate = dir.join("set_gate");
        let script1 = format!(
            r#"
parent=$$
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/set_config_option"'*)
            : > '{saw}'
            while [ ! -f '{gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts}}}}}"
            ;;
    esac
done
"#,
            saw = saw_set.display(),
            gate = set_gate.display(),
            opts = opts.replace('"', r#"\""#),
        );
        let ag1 = super::super::tests::stand_in(acct, &script1, &dir);
        let follow_up = queue::make_as(crate::acp::by_codealong("Follow-up after answered switch perm"), Some(super::super::QueueAuthor::Codealong));
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s-perm-sw".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                since: 1000,
                note_seq: 1000,
                pending_model: Some("opus".into()),
                queue: vec![follow_up],
                options: serde_json::from_str(opts).unwrap(),
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        queue::flush_queued(ag1.clone(), key.clone());
        super::super::tests::wait_until("switch worker blocked in set_config_option", 5, || {
            saw_set.exists() && state().sessions[&key].is_switch_worker()
        });

        // Deliver and answer an out-of-turn permission while the switch worker is blocked.
        let perm_params = json!({
            "sessionId": "s-perm-sw",
            "toolCall": { "toolCallId": "tc-sw-1", "title": "Read file" },
            "options": [{ "optionId": "allow-1", "kind": "allow_once", "name": "Allow" }]
        });
        super::super::permissions::on_permission(acct, &ag1.client, json!(900), &perm_params);
        super::super::permissions::answer(&key, "tc-sw-1", codealong_peer::api::Answer::Allow).unwrap();
        let disk_after_answer = super::super::remember::load_remembered_in(&hosted_path, 2000);
        assert_eq!(disk_after_answer[0].turn, None, "answering permission during switch worker must NOT write TurnMark::Active");
        assert_eq!(disk_after_answer[0].paused_turn, None);

        // Verified handover detaches the skipped adapter while switch RPC is in flight.
        let (_handed, recovered) = hand_over_with(|a| a == acct);
        assert_eq!(recovered.len(), 1);
        assert!(recovered[0].dispatch_idle_priority);
        drop(ag1);
        state().agents.remove(acct);
        state().sessions.remove(&key);

        // Reload from disk (`into_hosted`): must NOT be marked `cut_off`, and takeover must run the
        // follow-up prompt exactly once.
        let cold = super::super::remember::load_remembered_in(&hosted_path, 3000)[0].clone().into_hosted(3000);
        assert_eq!(cold.cut_off, None, "disk reload must not treat switch-worker permission answer as a cut-off turn");
        state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold });
        let log2 = dir.join("reload.log");
        let script2 = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) printf 'RESUME\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/set_config_option"'*) printf 'SET:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            log2.display(),
            opts.replace('"', r#"\""#),
            log2.display(),
            opts.replace('"', r#"\""#),
            log2.display(),
        );
        let ag2 = super::super::tests::stand_in(acct, &script2, &dir);
        *ag2.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let a_cfg = super::super::tests::test_account(acct, "antigravity");
        let rt: Vec<HandedRecoveredQueue> = serde_json::from_str(&serde_json::to_string(&recovered).unwrap()).unwrap();
        assert_eq!(take_over_recovered_queues_with(rt, false), 1);
        assert_eq!(flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_cfg.clone())), 1);
        super::super::tests::wait_until("follow-up ran once after reload", 5, || {
            !state().sessions[&key].running && std::fs::read_to_string(&log2).is_ok_and(|s| s.contains("Follow-up after answered switch perm"))
        });
        let prompts: Vec<String> = std::fs::read_to_string(&log2).unwrap().lines().filter(|l| l.starts_with("PROMPT:")).map(str::to_string).collect();
        assert_eq!(prompts.len(), 1, "follow-up must run exactly once: {prompts:?}");
        drop(ag2);
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    /// PR #503 review #2: Starting with `autonomous_busy = false`, a `Working` scan during
    /// `TearDown::Closing` must set `autonomous_busy = true` while the writable adapter still holds
    /// the session, so a refused `session/close` keeps the deferred prompt parked until a later `Idle` scan.
    #[test]
    fn pr503_working_scan_during_closing_with_autonomous_busy_false_defers_delivery_until_idle() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-503-closing-working-scan";
        let dir = crate::store::test_dir(acct);
        let key = super::super::key_of(Harness::Antigravity, acct, "s-close-work");
        let log = dir.join("close-work.log");
        let saw_close = dir.join("saw_close");
        let close_gate = dir.join("close_gate");
        let script = format!(
            r#"
parent=$$
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/close"'*)
            printf 'CLOSE\n' >> '{log}'
            : > '{saw}'
            while [ ! -f '{gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{{\"code\":-32603,\"message\":\"busy\"}}}}"
            ;;
        *'"method":"session/resume"'*)
            printf 'RESUME\n' >> '{log}'
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":[]}}}}"
            ;;
        *'"method":"session/prompt"'*)
            printf 'PROMPT:%s\n' "$line" >> '{log}'
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
            ;;
    esac
done
"#,
            log = log.display(),
            saw = saw_close.display(),
            gate = close_gate.display(),
        );
        let ag = super::super::tests::stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {}, "close": {} } });
        let mut h = Hosted {
            account: acct.into(),
            id: "s-close-work".into(),
            cwd: dir.to_string_lossy().into_owned(),
            loaded: true,
            held: true,
            autonomous_busy: false,
            autonomous_at: 0,
            dispatch_idle: true,
            ..Default::default()
        };
        queue::enqueue(&mut h, crate::acp::by_codealong("Deferred until idle after refused close"), Some(super::super::QueueAuthor::Codealong));
        state().sessions.insert(key.clone(), h);

        super::super::release::close_when_idle(&key);
        super::super::tests::wait_until("session/close in flight", 5, || {
            saw_close.exists() && state().sessions[&key].teardown == super::super::release::TearDown::Closing
        });
        let a_cfg = super::super::tests::test_account(acct, "antigravity");
        queue::flush_queued_with_lookup(ag.clone(), key.clone(), Some(Box::new(move |_, _| Ok(a_cfg.clone()))));

        // Working scan arrives during `TearDown::Closing` while `autonomous_busy` was false.
        let mut working_sess = crate::model::Session {
            account: acct.into(),
            hosted: true,
            live: false,
            status: crate::model::Status::Working,
            title: "s-close-work".into(),
            ..crate::fixtures::session(&key)
        };
        super::super::overlay_at(&mut working_sess, 2000, 2000);
        assert!(state().sessions[&key].autonomous_busy, "Working scan during Closing must record autonomous_busy");

        // Refused close must NOT resume or send the prompt while `autonomous_busy` is true.
        std::fs::write(&close_gate, "go").unwrap();
        super::super::tests::wait_until("refused close finished", 5, || !state().sessions[&key].teardown.is_active());
        std::thread::sleep(Duration::from_millis(80));
        let log_after_refusal = std::fs::read_to_string(&log).unwrap_or_default();
        assert!(
            !log_after_refusal.contains("RESUME") && !log_after_refusal.contains("PROMPT"),
            "refused close after Working scan must keep prompt parked: {log_after_refusal}"
        );

        // Stale Idle scan (before the Working scan at 2000) must NOT dispatch either.
        let mut stale_idle = crate::model::Session {
            account: acct.into(),
            hosted: true,
            live: false,
            status: crate::model::Status::Idle,
            title: "s-close-work".into(),
            ..crate::fixtures::session(&key)
        };
        super::super::overlay_at(&mut stale_idle, 1500, 1500);
        assert!(state().sessions[&key].autonomous_busy);

        // Fresh Idle scan clears `autonomous_busy` and delivers the deferred prompt once.
        let mut fresh_idle = crate::model::Session {
            account: acct.into(),
            hosted: true,
            live: false,
            status: crate::model::Status::Idle,
            title: "s-close-work".into(),
            ..crate::fixtures::session(&key)
        };
        super::super::overlay_at(&mut fresh_idle, 3000, 3000);
        super::super::tests::wait_until("deferred prompt dispatched on Idle scan", 5, || {
            !state().sessions[&key].running && std::fs::read_to_string(&log).is_ok_and(|l| l.contains("Deferred until idle after refused close"))
        });
        let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
        assert_eq!(lines[0], "CLOSE");
        assert_eq!(lines[1], "RESUME");
        assert!(lines[2].contains("Deferred until idle after refused close"));
        drop(ag);
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    /// PR #503 review #3: Across multi-batch post-turn switches (model succeeds in batch 1, effort
    /// arrives while batch 1 is in flight and starts batch 2), handover interrupting batch 2 must
    /// retain BOTH the succeeded model target from batch 1 and the in-flight effort target.
    #[test]
    fn pr503_post_turn_multi_batch_switch_retains_succeeded_model_on_takeover() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-503-post-turn-multi-batch";
        let dir = crate::store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = super::super::key_of(Harness::Antigravity, acct, "s-multi-batch");
        super::super::remember::remember_in(
            &hosted_path,
            super::super::remember::Remembered::new(Harness::Antigravity, acct.into(), "s-multi-batch".into(), dir.to_string_lossy().into_owned()),
        )
        .unwrap();

        let opts_sonnet = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"medium"},{"value":"high"}]}]"#;
        let opts_opus = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"sonnet"},{"value":"opus"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"medium"},{"value":"high"}]}]"#;
        let opts_opus_high = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"sonnet"},{"value":"opus"}]},{"id":"thought_level","category":"thought_level","currentValue":"high","options":[{"value":"medium"},{"value":"high"}]}]"#;

        let saw_prompt = dir.join("saw_prompt");
        let prompt_gate = dir.join("prompt_gate");
        let saw_model = dir.join("saw_model");
        let model_gate = dir.join("model_gate");
        let saw_effort = dir.join("saw_effort");
        let effort_gate = dir.join("effort_gate");
        let script1 = format!(
            r#"
parent=$$
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/prompt"'*)
            : > '{saw_p}'
            while [ ! -f '{gate_p}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
            ;;
        *'"method":"session/set_config_option"'*'"value":"opus"'*)
            : > '{saw_m}'
            while [ ! -f '{gate_m}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts_m}}}}}"
            ;;
        *'"method":"session/set_config_option"'*'"value":"high"'*)
            : > '{saw_e}'
            while [ ! -f '{gate_e}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts_e}}}}}"
            ;;
    esac
done
"#,
            saw_p = saw_prompt.display(),
            gate_p = prompt_gate.display(),
            saw_m = saw_model.display(),
            gate_m = model_gate.display(),
            opts_m = opts_opus.replace('"', r#"\""#),
            saw_e = saw_effort.display(),
            gate_e = effort_gate.display(),
            opts_e = opts_opus_high.replace('"', r#"\""#),
        );
        let ag1 = super::super::tests::stand_in(acct, &script1, &dir);
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s-multi-batch".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                options: serde_json::from_str(opts_sonnet).unwrap(),
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        let a_cfg = super::super::tests::test_account(acct, "antigravity");
        super::super::send(&a_cfg, &key, "Turn 1 finishing into two switch batches", None).unwrap();
        super::super::tests::wait_until("turn 1 prompt in flight", 5, || saw_prompt.exists() && state().sessions[&key].prompt_id.is_some());

        // Queue batch 1 (model = "opus") plus follow-up, then release Turn 1.
        let follow_up = queue::make_as(crate::acp::by_codealong("Follow-up needs opus and high"), Some(super::super::QueueAuthor::Codealong));
        {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            h.pending_model = Some("opus".into());
            h.priority_next.push(follow_up.into());
        }
        std::fs::write(&prompt_gate, "go").unwrap();
        super::super::tests::wait_until("batch 1 model RPC in flight", 5, || saw_model.exists());

        // Queue batch 2 (effort = "high") WHILE batch 1 is in flight, then let batch 1 succeed.
        state().sessions.get_mut(&key).unwrap().pending_effort = Some("high".into());
        std::fs::write(&model_gate, "go").unwrap();
        super::super::tests::wait_until("batch 2 effort RPC in flight", 5, || saw_effort.exists());

        // Handover interrupts batch 2: BOTH "opus" (succeeded in batch 1) and "high" (in batch 2) must carry.
        let (_handed, recovered) = hand_over_with(|a| a == acct);
        let rec = recovered.iter().find(|r| r.key == key).expect("multi-batch switch handover must carry recovered queue");
        assert_eq!(rec.pending_model.as_deref(), Some("opus"), "succeeded batch-1 model must not be wiped by batch 2");
        assert_eq!(rec.pending_effort.as_deref(), Some("high"), "in-flight batch-2 effort must be carried");
        drop(ag1);
        state().agents.remove(acct);
        state().sessions.remove(&key);

        // Replacement adapter resets options to sonnet/medium on `session/resume`: must re-apply
        // BOTH "opus" and "high" before sending the follow-up prompt.
        let log2 = dir.join("multi-batch-repl.log");
        let script2 = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) printf 'RESUME\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/set_config_option"'*'"value":"opus"'*) printf 'SET_MODEL\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/set_config_option"'*'"value":"high"'*) printf 'SET_EFFORT\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            log2.display(),
            opts_sonnet.replace('"', r#"\""#),
            log2.display(),
            opts_opus.replace('"', r#"\""#),
            log2.display(),
            opts_opus_high.replace('"', r#"\""#),
            log2.display(),
        );
        let ag2 = super::super::tests::stand_in(acct, &script2, &dir);
        *ag2.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let cold2 = super::super::remember::load_remembered_in(&hosted_path, 3000)[0].clone().into_hosted(3000);
        state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold2 });
        let rt: Vec<HandedRecoveredQueue> = serde_json::from_str(&serde_json::to_string(&recovered).unwrap()).unwrap();
        assert_eq!(take_over_recovered_queues_with(rt, false), 1);
        assert_eq!(flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_cfg.clone())), 1);
        super::super::tests::wait_until("replacement applied opus + high and sent follow-up", 5, || {
            !state().sessions[&key].running && std::fs::read_to_string(&log2).is_ok_and(|l| l.lines().count() >= 4)
        });
        let lines: Vec<String> = std::fs::read_to_string(&log2).unwrap().lines().map(str::to_string).collect();
        assert_eq!(lines[0], "RESUME");
        assert_eq!(lines[1], "SET_MODEL");
        assert_eq!(lines[2], "SET_EFFORT");
        assert!(lines[3].contains("Follow-up needs opus and high"));
        drop(ag2);
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    /// PR #503 review #6: An out-of-turn form arriving on an idle session of a skipped account
    /// (either before or after `snapshot_skipped_idle`) must suppress recovery dispatch so
    /// `collect_final_recovered` never reinstates `pre_detach_idle` after discarding the form.
    #[test]
    fn pr503_out_of_turn_form_after_idle_snapshot_suppresses_pre_detach_dispatch() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        for form_after_snapshot in [false, true] {
            let acct = if form_after_snapshot { "test-503-form-after-snap" } else { "test-503-form-before-snap" };
            let dir = crate::store::test_dir(acct);
            let key = super::super::key_of(Harness::Antigravity, acct, "s-form-idle");
            let sib_key = super::super::key_of(Harness::Antigravity, acct, "s-form-sib");
            let log = dir.join("takeover.log");

            // Hold a sibling session in `loading > 0` so `hand_over_matching` skips this adapter.
            let ag1 = super::super::tests::stand_in(acct, "while IFS= read -r _; do :; done", &dir);
            let follow_up = queue::make_as(crate::acp::by_codealong("Must NOT run after discarded form"), Some(super::super::QueueAuthor::Codealong));
            state().sessions.insert(
                key.clone(),
                Hosted {
                    account: acct.into(),
                    id: "s-form-idle".into(),
                    cwd: dir.to_string_lossy().into_owned(),
                    loaded: true,
                    held: true,
                    running: false,
                    queue: vec![follow_up],
                    ..Default::default()
                },
            );
            state().sessions.insert(
                sib_key.clone(),
                Hosted {
                    account: acct.into(),
                    id: "s-form-sib".into(),
                    cwd: dir.to_string_lossy().into_owned(),
                    loaded: false,
                    held: false,
                    loading: 1,
                    ..Default::default()
                },
            );
            let form_params = json!({
                "sessionId": "s-form-idle",
                "toolCallId": "toolu_form_1",
                "mode": "form",
                "message": "Pick one.",
                "requestedSchema": {
                    "type": "object",
                    "properties": {
                        "q": { "type": "string", "title": "Choice", "oneOf": [{ "const": "Yes", "title": "Yes" }] }
                    }
                }
            });
            if form_after_snapshot {
                let ag_hook = ag1.clone();
                let params_hook = form_params.clone();
                AFTER_UNWRITABLE_SNAPSHOT_HOOK
                    .get_or_init(|| Mutex::new(HashMap::new()))
                    .lock()
                    .unwrap()
                    .insert(
                        acct.into(),
                        Box::new(move || {
                            super::super::permissions::on_form(acct, &ag_hook.client, json!("f-after"), &params_hook);
                        }),
                    );
            } else {
                super::super::permissions::on_form(acct, &ag1.client, json!("f-before"), &form_params);
            }

            let (_handed, recovered) = hand_over_with(|a| a == acct);
            assert!(
                recovered.iter().all(|r| r.key != key || (r.queue.is_empty() && r.priority_next.is_empty())),
                "out-of-turn form (after_snapshot={form_after_snapshot}) must suppress pre_detach_idle reinstatement: {recovered:?}"
            );
            drop(ag1);
            state().agents.remove(acct);
            state().sessions.remove(&sib_key);

            // Take over on a fresh adapter and verify the follow-up is never sent.
            let script2 = format!(
                r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) printf 'RESUME\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":[]}}}}";; *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
                log.display(),
                log.display(),
            );
            let ag2 = super::super::tests::stand_in(acct, &script2, &dir);
            *ag2.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
            let a_cfg = super::super::tests::test_account(acct, "antigravity");
            let _ = take_over_recovered_queues_with(recovered, false);
            let _ = flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_cfg.clone()));
            std::thread::sleep(Duration::from_millis(80));
            assert!(!log.exists(), "takeover must leave follow-up unsent after discarded form (after_snapshot={form_after_snapshot})");
            drop(ag2);
            super::super::tests::cleanup_session(acct, &key, &dir);
        }
    }

    /// PR #505 review #12: `schedule_idle_recheck` delegates thread lifecycle to
    /// `throttle::background`, draining coalesced keys and releasing its running flag so later
    /// keys scheduled after the drain are still picked up cleanly.
    #[test]
    fn schedule_idle_recheck_drains_coalesced_keys_and_releases_worker_for_later_keys() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-505-schedule-idle-recheck-drain";
        let dir = crate::store::test_dir(acct);
        let key1 = super::super::key_of(Harness::Antigravity, acct, "s1");
        let key2 = super::super::key_of(Harness::Antigravity, acct, "s2");
        let log = dir.join("recheck.log");
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            log.display(),
        );
        let ag = super::super::tests::stand_in(acct, &script, &dir);
        for (k, id, text) in [(&key1, "s1", "First recheck wave"), (&key2, "s2", "Second recheck wave")] {
            state().sessions.insert(
                k.clone(),
                Hosted {
                    account: acct.into(),
                    id: id.into(),
                    cwd: dir.to_string_lossy().into_owned(),
                    loaded: true,
                    held: true,
                    dispatch_idle: true,
                    queue: vec![queue::make_as(crate::acp::by_codealong(text), Some(queue::QueueAuthor::Codealong))],
                    ..Default::default()
                },
            );
        }

        // First wave drains `key1` and exits cleanly.
        schedule_idle_recheck(key1.clone());
        super::super::tests::wait_until("first wave drained key1", 5, || {
            !state().sessions[&key1].running && std::fs::read_to_string(&log).is_ok_and(|l| l.contains("First recheck wave"))
        });
        // Second wave after the first worker exited MUST still spawn and drain `key2`.
        schedule_idle_recheck(key2.clone());
        super::super::tests::wait_until("second wave drained key2", 5, || {
            !state().sessions[&key2].running && std::fs::read_to_string(&log).is_ok_and(|l| l.contains("Second recheck wave"))
        });

        // PR #509 review #19: If the front key panics while a second key is already queued,
        // `schedule_idle_recheck` keeps the active key recoverable for a bounded retry and still
        // drains the second queued key without waiting for an unrelated withdrawal.
        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        for (k, text) in [(&key1, "Recovered after transient panic"), (&key2, "Queued behind panicking key")] {
            super::super::set(k, |h| {
                h.dispatch_idle = true;
                h.queue.push(queue::make_as(crate::acp::by_codealong(text), Some(queue::QueueAuthor::Codealong)));
            });
        }
        recovered::set_on_idle_recheck_hook(
            key1.clone(),
            Some(Box::new(move || {
                let _ = entered_tx.send(());
                let _ = release_rx.recv_timeout(Duration::from_secs(5));
                panic!("simulated transient idle-recheck panic");
            })),
        );
        schedule_idle_recheck(key1.clone());
        entered_rx.recv_timeout(Duration::from_secs(5)).expect("worker entered key1 hook");
        // Queue `key2` while `key1` is still running before `key1` panics!
        schedule_idle_recheck(key2.clone());
        let _ = release_tx.send(());
        super::super::tests::wait_until("key1 retried and key2 drained after panic", 5, || {
            !state().sessions[&key1].running
                && !state().sessions[&key2].running
                && std::fs::read_to_string(&log).is_ok_and(|l| {
                    l.contains("Recovered after transient panic") && l.contains("Queued behind panicking key")
                })
        });

        drop(ag);
        state().sessions.remove(&key2);
        super::super::tests::cleanup_session(acct, &key1, &dir);
    }

    /// PR #506 review #1: A `Working` scan arriving after `Client::hand_over()` has transferred
    /// stdin (before `hand_over_matching` snapshots `autonomous_busy` into `HandedSession`) must
    /// NOT clear `autonomous_busy`; after `take_over`, queued prompt delivery waits for a fresh `Idle` scan.
    #[test]
    fn pr506_working_scan_during_descriptor_transfer_preserves_autonomous_busy_until_idle() {
        if !crate::os::procs::supports_pipe_handover() {
            return;
        }
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-506-descriptor-transfer-auto";
        let dir = crate::store::test_dir(acct);
        let key = super::super::key_of(Harness::Antigravity, acct, "s-desc-auto");
        let log = dir.join("desc-auto.log");
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            log.display(),
        );
        let ag = super::super::tests::stand_in(acct, &script, &dir);
        let follow_up = queue::make_as(crate::acp::by_codealong("Wait for idle after live handover"), Some(super::super::QueueAuthor::Codealong));
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s-desc-auto".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                running: false,
                autonomous_busy: true,
                autonomous_at: 1000,
                queue: vec![follow_up],
                ..Default::default()
            },
        );

        let key_hook = key.clone();
        BEFORE_VALIDATE_HANDED_HOOK
            .get_or_init(|| Mutex::new(HashMap::new()))
            .lock()
            .unwrap()
            .insert(
                acct.into(),
                Box::new(move || {
                    // `ag.client.hand_over()` has already discarded stdin (`!is_writable()`).
                    let mut working = crate::model::Session {
                        account: acct.into(),
                        hosted: true,
                        live: false,
                        status: crate::model::Status::Working,
                        title: "s-desc-auto".into(),
                        ..crate::fixtures::session(&key_hook)
                    };
                    super::super::overlay_at(&mut working, 2000, 2000);
                }),
            );

        let (handed, _recovered) = hand_over_with(|a| a == acct);
        assert_eq!(handed.len(), 1);
        assert_eq!(handed[0].sessions.len(), 1);
        assert!(handed[0].sessions[0].autonomous_busy, "Working scan during descriptor transfer must preserve autonomous_busy");
        assert_eq!(handed[0].sessions[0].autonomous_at, 2000);

        state().sessions.remove(&key);
        state().agents.remove(acct);
        assert_eq!(take_over_with_grace(handed, true, Duration::from_secs(5)), 1);
        std::thread::sleep(Duration::from_millis(80));
        assert!(!log.exists(), "queued prompt must NOT dispatch immediately after take_over while autonomous_busy");

        // Stale Idle scan (before 2000) must keep it parked.
        let mut stale_idle = crate::model::Session {
            account: acct.into(),
            hosted: true,
            live: true,
            status: crate::model::Status::Idle,
            title: "s-desc-auto".into(),
            ..crate::fixtures::session(&key)
        };
        super::super::overlay_at(&mut stale_idle, 1500, 1500);
        assert!(state().sessions[&key].autonomous_busy);
        assert!(!log.exists());

        // Fresh Idle scan clears `autonomous_busy` and dispatches the queued prompt once.
        let mut fresh_idle = crate::model::Session {
            account: acct.into(),
            hosted: true,
            live: true,
            status: crate::model::Status::Idle,
            title: "s-desc-auto".into(),
            ..crate::fixtures::session(&key)
        };
        super::super::overlay_at(&mut fresh_idle, 3000, 3000);
        super::super::tests::wait_until("prompt dispatched on fresh Idle scan", 5, || {
            !state().sessions[&key].running && std::fs::read_to_string(&log).is_ok_and(|l| l.contains("Wait for idle after live handover"))
        });
        assert_eq!(std::fs::read_to_string(&log).unwrap().lines().count(), 1);
        drop(ag);
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    /// PR #506 review #2: A form arriving during post-turn `session/set_config_option` (`Phase::PostTurnSwitch`)
    /// must NOT be cleared by `finish_turn_fields` and must block promoting the next queued prompt
    /// while remaining answerable.
    #[test]
    fn pr506_form_during_post_turn_switch_stays_answerable_and_blocks_prompt_promotion() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-506-form-post-turn-switch";
        let dir = crate::store::test_dir(acct);
        let key = super::super::key_of(Harness::Antigravity, acct, "s-post-form");
        let log = dir.join("post-form.log");
        let saw_prompt = dir.join("saw_prompt");
        let prompt_gate = dir.join("prompt_gate");
        let saw_set = dir.join("saw_set");
        let set_gate = dir.join("set_gate");
        let opts_sonnet = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;
        let opts_opus = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;
        let script = format!(
            r#"
parent=$$
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/prompt"'*)
            printf 'PROMPT:%s\n' "$line" >> '{log}'
            : > '{saw_p}'
            if [ ! -f '{gate_p}' ]; then
                while [ ! -f '{gate_p}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
            fi
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
            ;;
        *'"method":"session/set_config_option"'*)
            : > '{saw_s}'
            while [ ! -f '{gate_s}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts}}}}}"
            ;;
        *'"id":"f-post-turn"'*)
            printf 'FORM_REPLY:%s\n' "$line" >> '{log}'
            ;;
    esac
done
"#,
            log = log.display(),
            saw_p = saw_prompt.display(),
            gate_p = prompt_gate.display(),
            saw_s = saw_set.display(),
            gate_s = set_gate.display(),
            opts = opts_opus.replace('"', r#"\""#),
        );
        let ag = super::super::tests::stand_in(acct, &script, &dir);
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s-post-form".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                options: serde_json::from_str(opts_sonnet).unwrap(),
                ..Default::default()
            },
        );
        let a_cfg = super::super::tests::test_account(acct, "antigravity");
        super::super::send(&a_cfg, &key, "Turn 1 before post-turn switch", None).unwrap();
        super::super::tests::wait_until("turn 1 prompt in flight", 5, || saw_prompt.exists() && state().sessions[&key].prompt_id.is_some());

        let follow_up = queue::make_as(crate::acp::by_codealong("Follow-up blocked by post-turn form"), Some(super::super::QueueAuthor::Codealong));
        {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            h.pending_model = Some("opus".into());
            h.queue.push(follow_up);
        }
        std::fs::write(&prompt_gate, "go").unwrap();
        super::super::tests::wait_until("post-turn switch RPC in flight", 5, || {
            saw_set.exists() && state().sessions[&key].phase() == super::super::Phase::PostTurnSwitch
        });

        // Out-of-turn form arrives during `Phase::PostTurnSwitch`.
        let form_params = json!({
            "sessionId": "s-post-form",
            "toolCallId": "toolu_post_1",
            "mode": "form",
            "message": "Confirm step.",
            "requestedSchema": {
                "type": "object",
                "properties": {
                    "q": { "type": "string", "title": "Proceed", "oneOf": [{ "const": "Yes", "title": "Yes" }] }
                }
            }
        });
        super::super::permissions::on_form(acct, &ag.client, json!("f-post-turn"), &form_params);
        std::fs::write(&set_gate, "go").unwrap();
        super::super::tests::wait_until("post-turn switch settled to idle with form preserved", 5, || !state().sessions[&key].running);
        std::thread::sleep(Duration::from_millis(60));

        assert_eq!(state().sessions[&key].permissions.len(), 1, "post-turn form must NOT be cleared by finish_turn_fields");
        let after_switch_log = std::fs::read_to_string(&log).unwrap_or_default();
        assert!(
            !after_switch_log.contains("Follow-up blocked by post-turn form"),
            "queued follow-up must NOT promote while post-turn form is unanswered: {after_switch_log}"
        );

        // Answering the form succeeds and delivers the reply, then an Idle scan releases the follow-up.
        let form_id = super::super::permissions::pending(&key).expect("post-turn form must remain pending").id;
        super::super::permissions::answer_form(&key, &form_id, &json!({ "Proceed": ["Yes"] })).unwrap();
        super::super::tests::wait_until("form reply written", 5, || {
            std::fs::read_to_string(&log).is_ok_and(|l| l.contains("FORM_REPLY:"))
        });
        assert!(state().sessions[&key].autonomous_busy);

        let now = crate::util::now_ms() + 10_000;
        let mut idle_sess = crate::model::Session {
            account: acct.into(),
            hosted: true,
            live: true,
            status: crate::model::Status::Idle,
            title: "s-post-form".into(),
            ..crate::fixtures::session(&key)
        };
        super::super::overlay_at(&mut idle_sess, now, now);
        super::super::tests::wait_until("follow-up ran after form answered and idle", 5, || {
            !state().sessions[&key].running && std::fs::read_to_string(&log).is_ok_and(|l| l.contains("Follow-up blocked by post-turn form"))
        });
        drop(ag);
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    /// PR #506 review #3: A cold switch worker awaiting `session/resume` (`loaded == false, held == false`)
    /// is omitted by `claim_for_handover_abort`; if an out-of-turn form arrives after `snapshot_skipped_idle`,
    /// `collect_final_recovered`'s `blocked_keys` must see `!h.permissions.is_empty()` and suppress reinstatement.
    #[test]
    fn pr506_form_during_cold_switch_resume_suppresses_pre_detach_snapshot() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-506-cold-resume-form";
        let dir = crate::store::test_dir(acct);
        let key = super::super::key_of(Harness::Antigravity, acct, "s-cold-sw");
        let log = dir.join("cold-sw.log");

        let ag1 = super::super::tests::stand_in(acct, "while IFS= read -r _; do :; done", &dir);
        let follow_up = queue::make_as(crate::acp::by_codealong("Must NOT reinstate after resume form"), Some(super::super::QueueAuthor::Codealong));
        let turn = Claim::default();
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s-cold-sw".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: false,
                held: false,
                loading: 1,
                running: true,
                phase: super::super::Phase::SwitchWorker,
                turn: Some(turn),
                pending_model: Some("opus".into()),
                queue: vec![follow_up],
                ..Default::default()
            },
        );
        let form_params = json!({
            "sessionId": "s-cold-sw",
            "toolCallId": "toolu_resume_1",
            "mode": "form",
            "message": "Need answer during resume.",
            "requestedSchema": {
                "type": "object",
                "properties": {
                    "q": { "type": "string", "title": "Confirm", "oneOf": [{ "const": "Yes", "title": "Yes" }] }
                }
            }
        });
        let ag_hook = ag1.clone();
        AFTER_UNWRITABLE_SNAPSHOT_HOOK
            .get_or_init(|| Mutex::new(HashMap::new()))
            .lock()
            .unwrap()
            .insert(
                acct.into(),
                Box::new(move || {
                    super::super::permissions::on_form(acct, &ag_hook.client, json!("f-cold-resume"), &form_params);
                }),
            );

        let (_handed, recovered) = hand_over_with(|a| a == acct);
        assert!(
            recovered.iter().all(|r| r.key != key || (r.queue.is_empty() && r.priority_next.is_empty() && r.pending_model.is_none())),
            "form arriving during cold resume must suppress pre_detach_idle reinstatement: {recovered:?}"
        );
        drop(ag1);
        state().agents.remove(acct);
        state().sessions.remove(&key);

        let script2 = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) printf 'RESUME\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":[]}}}}";; *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            log.display(),
            log.display(),
        );
        let ag2 = super::super::tests::stand_in(acct, &script2, &dir);
        *ag2.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let a_cfg = super::super::tests::test_account(acct, "antigravity");
        let _ = take_over_recovered_queues_with(recovered, false);
        let _ = flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_cfg.clone()));
        std::thread::sleep(Duration::from_millis(80));
        assert!(!log.exists(), "takeover must NOT dispatch work after form during cold resume");
        drop(ag2);
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    /// PR #506 review #6: If a cold dispatcher dequeues a user prompt into `h.steering` on a
    /// still-held session right before a form arrives and handover detaches it, detach must
    /// suppress post-detach dispatch too and preserve the user's text as a returned draft.
    #[test]
    fn pr506_cold_dequeue_steering_before_form_suppresses_dispatch_and_preserves_user_draft() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-506-cold-steer-form";
        let dir = crate::store::test_dir(acct);
        let key = super::super::key_of(Harness::Antigravity, acct, "s-cold-steer");
        let sib_key = super::super::key_of(Harness::Antigravity, acct, "s-cold-steer-sib");
        let log = dir.join("cold-steer.log");

        let ag1 = super::super::tests::stand_in(acct, "while IFS= read -r _; do :; done", &dir);
        let user_msg = queue::make("User draft text saved across form detach".into());
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s-cold-steer".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: false,
                held: true,
                running: false,
                dispatch_idle: true,
                queue: vec![user_msg],
                ..Default::default()
            },
        );
        state().sessions.insert(
            sib_key.clone(),
            Hosted {
                account: acct.into(),
                id: "s-cold-steer-sib".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: false,
                held: false,
                loading: 1,
                ..Default::default()
            },
        );

        let form_params = json!({
            "sessionId": "s-cold-steer",
            "toolCallId": "toolu_steer_form",
            "mode": "form",
            "message": "Form interrupts cold steer.",
            "requestedSchema": {
                "type": "object",
                "properties": {
                    "q": { "type": "string", "title": "Choice", "oneOf": [{ "const": "Yes", "title": "Yes" }] }
                }
            }
        });
        let (dequeued_tx, dequeued_rx) = std::sync::mpsc::channel();
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let ag_hook = ag1.clone();
        set_after_cold_idle_dequeue_hook(
            key.clone(),
            Some(Box::new(move || {
                super::super::permissions::on_form(acct, &ag_hook.client, json!("f-cold-steer"), &form_params);
                let _ = dequeued_tx.send(());
                let _ = done_rx.recv_timeout(Duration::from_secs(5));
            })),
        );

        let a_cfg = super::super::tests::test_account(acct, "antigravity");
        let a_lookup = a_cfg.clone();
        assert!(dispatch_idle_session(&key, Some(true), Some(Box::new(move |_, _| Ok(a_lookup.clone())))));
        dequeued_rx.recv_timeout(Duration::from_secs(5)).expect("cold worker dequeued into h.steering and form arrived");

        let (_handed, recovered) = hand_over_with(|a| a == acct);
        let _ = done_tx.send(());
        drop(ag1);
        state().agents.remove(acct);
        state().sessions.remove(&sib_key);

        let rec = recovered.iter().find(|r| r.key == key).expect("suppressed user draft must be preserved in non-dispatching snapshot");
        assert!(rec.queue.is_empty() && rec.priority_next.is_empty(), "suppressed steering prompt must NOT remain runnable: {rec:?}");
        assert!(!rec.dispatch_idle_priority, "draft-only snapshot must NOT arm dispatch_idle_priority");
        assert!(
            rec.returned.iter().any(|m| m.text == "User draft text saved across form detach"),
            "user draft must be preserved in returned: {:?}",
            rec.returned
        );

        // Take over on a fresh adapter: must NOT dispatch any prompt, and must restore the user draft.
        state().sessions.remove(&key);
        let script2 = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) printf 'RESUME\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":[]}}}}";; *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            log.display(),
            log.display(),
        );
        let ag2 = super::super::tests::stand_in(acct, &script2, &dir);
        *ag2.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let rt: Vec<HandedRecoveredQueue> = serde_json::from_str(&serde_json::to_string(&recovered).unwrap()).unwrap();
        assert_eq!(take_over_recovered_queues_with(rt, false), 1);
        assert_eq!(flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_cfg.clone())), 0);
        std::thread::sleep(Duration::from_millis(80));
        assert!(!log.exists(), "takeover must NOT send prompt after suppressed cold-dequeue form");
        assert!(
            state().sessions[&key].returned.iter().any(|m| m.text == "User draft text saved across form detach"),
            "takeover must restore user text as returned draft"
        );
        drop(ag2);
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    /// PR #509 review #5: Clean handover preserves per-permission ownership (`out_of_turn_permissions`)
    /// so an autonomous permission open when a direct prompt started survives `clear_for_turn` after
    /// takeover when the resumed prompt settles.
    #[test]
    fn handover_preserves_out_of_turn_permission_ownership_across_direct_prompt() {
        if !crate::os::procs::supports_pipe_handover() {
            return;
        }
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-509-handover-perm-ownership";
        let dir = crate::store::test_dir(acct);
        let key = super::super::key_of(Harness::Antigravity, acct, "s1");

        let saw_prompt = dir.join("saw_prompt");
        let prompt_gate = dir.join("prompt.gate");
        let script = format!(
            r#"
parent=$$
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/prompt"'*)
            : > '{saw}'
            (
                while [ ! -f '{gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
                echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
            ) &
            ;;
    esac
done
"#,
            saw = saw_prompt.display(),
            gate = prompt_gate.display(),
        );
        let ag = super::super::tests::stand_in(acct, &script, &dir);
        let mut h = Hosted {
            account: acct.into(),
            id: "s1".into(),
            cwd: dir.to_string_lossy().into_owned(),
            loaded: true,
            held: true,
            ..Default::default()
        };
        // Autonomous permission arrives while idle (`permission_owners[1000] == None`).
        h.permissions.push(super::super::Permission {
            rpc: json!(85),
            tool_call: "tc-auto-85".into(),
            label: "Autonomous approval".into(),
            input: None,
            options: vec![super::super::Offered { id: "allow".into(), kind: "allow_once".into(), name: "Allow".into() }],
            plan: false,
            answering: false,
            asked_at: 1000,
            form: None,
            link: None,
        });
        h.permission_owners.insert(1000, None);
        state().sessions.insert(key.clone(), h);

        // Direct user prompt starts while `tc-auto-85` is still open.
        let a_cfg = super::super::tests::test_account(acct, "antigravity");
        assert!(super::super::send(&a_cfg, &key, "Direct user prompt", None).unwrap().queued.is_none());
        super::super::tests::wait_until("direct prompt in flight", 5, || saw_prompt.exists() && state().sessions[&key].prompt_id.is_some());

        // Hand over and take over: `out_of_turn_permissions` must carry `1000` across exec.
        let (handed, _recovered) = hand_over_with(|a| a == acct);
        assert_eq!(handed.len(), 1);
        assert_eq!(handed[0].sessions[0].out_of_turn_permissions, vec![1000]);
        state().sessions.remove(&key);
        take_over_with_grace(handed, false, Duration::from_secs(60));

        // Let the resumed direct prompt settle -> `tc-auto-85` MUST survive `clear_for_turn`!
        std::fs::write(&prompt_gate, "go").unwrap();
        super::super::tests::wait_until("resumed prompt settled", 5, || !state().sessions[&key].running);
        assert!(
            state().sessions[&key].permissions.iter().any(|p| p.tool_call == "tc-auto-85"),
            "autonomous permission carried across handover must survive resumed prompt settlement"
        );
        drop(ag);
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    /// PR #511 review #1: An out-of-turn form arriving right after a refusal reply settles in the
    /// reader — before `run_turn_loop` wakes to finish the failed turn — must stay pending and
    /// answerable rather than being cleared by turn-end cleanup.
    #[test]
    fn pr511_form_after_refusal_before_turn_loop_wakes_stays_answerable() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-511-form-after-refusal";
        let dir = crate::store::test_dir(acct);
        let key = super::super::key_of(Harness::Antigravity, acct, "s-refusal-form");
        let log = dir.join("refusal-form.log");
        let saw_prompt = dir.join("saw_prompt");
        let prompt_gate = dir.join("prompt_gate");
        let script = format!(
            r#"
parent=$$
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/prompt"'*)
            : > '{saw}'
            while [ ! -f '{gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"refusal\"}}}}"
            ;;
        *'"id":"f-after-refusal"'*)
            printf 'FORM_REPLY:%s\n' "$line" >> '{log}'
            ;;
    esac
done
"#,
            saw = saw_prompt.display(),
            gate = prompt_gate.display(),
            log = log.display(),
        );
        let ag = super::super::tests::stand_in(acct, &script, &dir);
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s-refusal-form".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                ..Default::default()
            },
        );
        let (pause_tx, pause_rx) = std::sync::mpsc::channel();
        super::super::remember::pause_after_prompt(&key, pause_rx);
        let a_cfg = super::super::tests::test_account(acct, "antigravity");
        super::super::send(&a_cfg, &key, "Prompt refused by agent", None).unwrap();
        super::super::tests::wait_until("prompt in flight", 5, || saw_prompt.exists() && state().sessions[&key].prompt_id.is_some());

        // Settle the refusal in the reader while `run_turn_loop` is still paused before wakeup.
        std::fs::write(&prompt_gate, "go").unwrap();
        super::super::tests::wait_until("reader settled refusal reply", 5, || ag.client.pending_ids().is_empty());

        let form_params = json!({
            "sessionId": "s-refusal-form",
            "toolCallId": "toolu_refusal_1",
            "mode": "form",
            "message": "Confirm follow-up.",
            "requestedSchema": {
                "type": "object",
                "properties": {
                    "q": { "type": "string", "title": "Proceed", "oneOf": [{ "const": "Yes", "title": "Yes" }] }
                }
            }
        });
        super::super::permissions::on_form(acct, &ag.client, json!("f-after-refusal"), &form_params);
        let _ = pause_tx.send(());
        super::super::tests::wait_until("refused turn finished", 5, || !state().sessions[&key].running);

        let pending = super::super::permissions::pending(&key).expect("out-of-turn form after refusal must remain pending");
        super::super::permissions::answer_form(&key, &pending.id, &json!({ "Proceed": ["Yes"] })).unwrap();
        super::super::tests::wait_until("form reply written", 5, || {
            std::fs::read_to_string(&log).is_ok_and(|l| l.contains("FORM_REPLY:"))
        });
        drop(ag);
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    /// PR #511 review #2: If a cold switch worker already has a cached runnable entry in
    /// `UNFLUSHED_QUEUES` when an out-of-turn form arrives during `session/resume`, handover must
    /// scrub runnable prompts/switches/`dispatch_idle_priority` from the cached entry while
    /// preserving any user draft and `pending_turn_mark`.
    #[test]
    fn pr511_form_during_cold_switch_resume_scrubs_cached_unflushed_queue_entry() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-511-cold-resume-unflushed-scrub";
        let dir = crate::store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = super::super::key_of(Harness::Antigravity, acct, "s-cold-unflushed");
        let log = dir.join("cold-unflushed.log");
        super::super::remember::remember_in(
            &hosted_path,
            super::super::remember::Remembered::new(Harness::Antigravity, acct.into(), "s-cold-unflushed".into(), dir.to_string_lossy().into_owned()),
        )
        .unwrap();

        let ag1 = super::super::tests::stand_in(acct, "while IFS= read -r _; do :; done", &dir);
        let auto_msg = queue::make_as(crate::acp::by_codealong("Automated prompt in cached unflushed queue"), Some(super::super::QueueAuthor::Codealong));
        let user_msg = queue::make("User draft in cached unflushed queue".into());
        let turn = Claim::default();
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s-cold-unflushed".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: false,
                held: false,
                loading: 1,
                running: true,
                phase: super::super::Phase::SwitchWorker,
                turn: Some(turn),
                pending_model: Some("opus".into()),
                queue: vec![auto_msg.clone(), user_msg.clone()],
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        super::super::remember::record_unflushed_queue(HandedRecoveredQueue {
            key: key.clone(),
            account: acct.into(),
            id: "s-cold-unflushed".into(),
            cwd: dir.to_string_lossy().into_owned(),
            queue: vec![auto_msg.clone(), user_msg.clone()],
            priority_next_ids: vec![auto_msg.id.clone()],
            dispatch_idle_priority: true,
            pending_model: Some("opus".into()),
            pending_turn_mark: Some((1000, super::super::TurnMark::Done)),
            queue_dirty: true,
            ..Default::default()
        });
        let form_params = json!({
            "sessionId": "s-cold-unflushed",
            "toolCallId": "toolu_unflushed_1",
            "mode": "form",
            "message": "Form during cold resume.",
            "requestedSchema": {
                "type": "object",
                "properties": {
                    "q": { "type": "string", "title": "Confirm", "oneOf": [{ "const": "Yes", "title": "Yes" }] }
                }
            }
        });
        let ag_hook = ag1.clone();
        AFTER_UNWRITABLE_SNAPSHOT_HOOK
            .get_or_init(|| Mutex::new(HashMap::new()))
            .lock()
            .unwrap()
            .insert(
                acct.into(),
                Box::new(move || {
                    super::super::permissions::on_form(acct, &ag_hook.client, json!("f-cold-unflushed"), &form_params);
                }),
            );
        super::super::remember::set_write_queue_hook(hosted_path.clone(), Some(Box::new(|| Some(Err(anyhow::anyhow!("disk full"))))));

        let (_handed, recovered) = hand_over_with(|a| a == acct);
        super::super::remember::set_write_queue_hook(hosted_path.clone(), None);
        let rec = recovered.iter().find(|r| r.key == key).expect("scrubbed entry must retain user draft and pending_turn_mark");
        assert!(rec.queue.is_empty() && rec.priority_next.is_empty() && rec.priority_next_ids.is_empty(), "runnable queues must be scrubbed: {rec:?}");
        assert!(!rec.dispatch_idle_priority, "dispatch_idle_priority must be cleared: {rec:?}");
        assert_eq!(rec.pending_model, None, "pending switches must be scrubbed: {rec:?}");
        assert_eq!(rec.pending_turn_mark, Some((1000, super::super::TurnMark::Done)));
        assert_eq!(rec.returned.len(), 1);
        assert_eq!(rec.returned[0].text, "User draft in cached unflushed queue");

        drop(ag1);
        state().agents.remove(acct);
        state().sessions.remove(&key);
        super::super::remember::clear_unflushed_queue(&key);

        let script2 = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) printf 'RESUME\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":[]}}}}";; *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            log.display(),
            log.display(),
        );
        let ag2 = super::super::tests::stand_in(acct, &script2, &dir);
        *ag2.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let a_cfg = super::super::tests::test_account(acct, "antigravity");
        assert_eq!(take_over_recovered_queues_with(recovered, false), 1);
        assert_eq!(flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_cfg.clone())), 0);
        std::thread::sleep(Duration::from_millis(80));
        assert!(!log.exists(), "takeover must NOT dispatch work after scrubbing cached unflushed queue");
        assert!(
            state().sessions[&key].returned.iter().any(|m| m.text == "User draft in cached unflushed queue"),
            "user draft must still be restored"
        );
        drop(ag2);
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    /// PR #511 review #3: When unverified detach hits `Phase::PostTurnSwitch` with `autonomous_busy`
    /// set (after the prompt turn already settled), `let_go_session_with_turn` must persist a
    /// recovery-block `TurnMark::Paused` (`paused_turn`) rather than `TurnMark::Done`.
    #[test]
    fn pr511_unverified_post_turn_switch_with_autonomous_busy_persists_paused_turn() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-511-unverified-post-turn-autonomous";
        let dir = crate::store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = super::super::key_of(Harness::Antigravity, acct, "s-post-unver");
        super::super::remember::remember_in(
            &hosted_path,
            super::super::remember::Remembered::new(Harness::Antigravity, acct.into(), "s-post-unver".into(), dir.to_string_lossy().into_owned()),
        )
        .unwrap();

        let opts = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;
        let saw_prompt = dir.join("saw_prompt");
        let prompt_gate = dir.join("prompt_gate");
        let saw_set = dir.join("saw_set");
        let script = format!(
            r#"
parent=$$
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/prompt"'*)
            : > '{saw_p}'
            while [ ! -f '{gate_p}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
            ;;
        *'"method":"session/set_config_option"'*)
            : > '{saw_s}'
            ;;
    esac
done
"#,
            saw_p = saw_prompt.display(),
            gate_p = prompt_gate.display(),
            saw_s = saw_set.display(),
        );
        let ag = super::super::tests::stand_in(acct, &script, &dir);
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s-post-unver".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                options: serde_json::from_str(opts).unwrap(),
                ..Default::default()
            },
        );
        let a_cfg = super::super::tests::test_account(acct, "antigravity");
        super::super::send(&a_cfg, &key, "Turn settling into post-turn switch", None).unwrap();
        super::super::tests::wait_until("prompt in flight", 5, || saw_prompt.exists() && state().sessions[&key].prompt_id.is_some());

        state().sessions.get_mut(&key).unwrap().pending_model = Some("opus".into());
        std::fs::write(&prompt_gate, "go").unwrap();
        super::super::tests::wait_until("post-turn switch in flight", 5, || {
            saw_set.exists() && state().sessions[&key].phase() == super::super::Phase::PostTurnSwitch
        });

        // Autonomous post-turn output arrives during `Phase::PostTurnSwitch`, then abort fails.
        super::super::hear(
            acct,
            &ag.client,
            &json!({
                "jsonrpc": "2.0",
                "method": "session/update",
                "params": {
                    "sessionId": "s-post-unver",
                    "update": { "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "autonomous work" } }
                }
            }),
        );
        assert!(state().sessions[&key].autonomous_busy, "post-turn autonomous chunk must set autonomous_busy");
        ag.client.fail_next_abort();

        let (_handed, recovered) = hand_over_with(|a| a == acct);
        assert!(recovered.iter().all(|r| r.key != key), "unverified post-turn autonomous detach must suppress recovered work: {recovered:?}");
        let disk = super::super::remember::load_remembered_in(&hosted_path, 5000);
        assert!(disk[0].paused_turn.is_some(), "hosted.json must persist recovery-block paused_turn: {:?}", disk[0]);
        assert_eq!(disk[0].turn, None);
        let reloaded = disk[0].clone().into_hosted(6000);
        assert_eq!(reloaded.cut_off, None);
        assert!(reloaded.not_cut_off.is_some(), "reloaded session must keep recovery block");
        drop(ag);
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    /// PR #511 review #4: Deferred `close_after_turn` must NOT run `session/close` while a
    /// post-turn form or autonomous post-turn work is active (in either `run_turn_loop` or
    /// `settle_switch_worker_locked`), must keep `close_after_turn = true`, and must run once
    /// the session actually becomes idle.
    #[test]
    fn pr511_deferred_archive_close_retained_during_post_turn_form_and_autonomous_work() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let opts_sonnet = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;
        let opts_opus = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;

        // Part A: `run_turn_loop` post-turn form retains `close_after_turn` until withdrawal.
        {
            let acct = "test-511-defer-close-post-form";
            let dir = crate::store::test_dir(acct);
            let key = super::super::key_of(Harness::Antigravity, acct, "s-close-form");
            let log = dir.join("close-form.log");
            let saw_prompt = dir.join("saw_prompt");
            let prompt_gate = dir.join("prompt_gate");
            let saw_set = dir.join("saw_set");
            let set_gate = dir.join("set_gate");
            let script = format!(
                r#"
parent=$$
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/prompt"'*)
            : > '{saw_p}'
            while [ ! -f '{gate_p}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
            ;;
        *'"method":"session/set_config_option"'*)
            : > '{saw_s}'
            while [ ! -f '{gate_s}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts}}}}}"
            ;;
        *'"method":"session/close"'*)
            printf 'CLOSE\n' >> '{log}'
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{}}}}"
            ;;
    esac
done
"#,
                saw_p = saw_prompt.display(),
                gate_p = prompt_gate.display(),
                saw_s = saw_set.display(),
                gate_s = set_gate.display(),
                opts = opts_opus.replace('"', r#"\""#),
                log = log.display(),
            );
            let ag = super::super::tests::stand_in(acct, &script, &dir);
            *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "close": {} } });
            state().sessions.insert(
                key.clone(),
                Hosted {
                    account: acct.into(),
                    id: "s-close-form".into(),
                    cwd: dir.to_string_lossy().into_owned(),
                    loaded: true,
                    held: true,
                    options: serde_json::from_str(opts_sonnet).unwrap(),
                    ..Default::default()
                },
            );
            let a_cfg = super::super::tests::test_account(acct, "antigravity");
            super::super::send(&a_cfg, &key, "Turn with deferred close + post-turn form", None).unwrap();
            super::super::tests::wait_until("prompt in flight", 5, || saw_prompt.exists() && state().sessions[&key].prompt_id.is_some());
            {
                let mut st = state();
                let h = st.sessions.get_mut(&key).unwrap();
                h.close_after_turn = true;
                h.pending_model = Some("opus".into());
            }
            std::fs::write(&prompt_gate, "go").unwrap();
            super::super::tests::wait_until("post-turn switch in flight", 5, || {
                saw_set.exists() && state().sessions[&key].phase() == super::super::Phase::PostTurnSwitch
            });
            let form_params = json!({
                "sessionId": "s-close-form",
                "toolCallId": "toolu_close_form",
                "mode": "form",
                "message": "Hold close.",
                "requestedSchema": {
                    "type": "object",
                    "properties": {
                        "q": { "type": "string", "title": "Proceed", "oneOf": [{ "const": "Yes", "title": "Yes" }] }
                    }
                }
            });
            super::super::permissions::on_form(acct, &ag.client, json!("f-close-hold"), &form_params);
            std::fs::write(&set_gate, "go").unwrap();
            super::super::tests::wait_until("turn settled with form still pending", 5, || !state().sessions[&key].running);
            std::thread::sleep(Duration::from_millis(60));
            assert!(!log.exists(), "session/close must NOT run while post-turn form is pending");
            assert!(state().sessions[&key].close_after_turn, "close_after_turn must stay armed while form is pending");

            super::super::permissions::on_withdrawn(acct, &ag.client, &json!("f-close-hold"));
            super::super::tests::wait_until("deferred close ran after form withdrawal", 5, || {
                std::fs::read_to_string(&log).is_ok_and(|l| l.contains("CLOSE"))
            });
            drop(ag);
            super::super::tests::cleanup_session(acct, &key, &dir);
        }

        // Part B: `run_turn_loop` post-turn `autonomous_busy` retains `close_after_turn` until fresh Idle scan.
        {
            let acct = "test-511-defer-close-post-auto";
            let dir = crate::store::test_dir(acct);
            let key = super::super::key_of(Harness::Antigravity, acct, "s-close-auto");
            let log = dir.join("close-auto.log");
            let saw_prompt = dir.join("saw_prompt");
            let prompt_gate = dir.join("prompt_gate");
            let saw_set = dir.join("saw_set");
            let set_gate = dir.join("set_gate");
            let script = format!(
                r#"
parent=$$
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/prompt"'*)
            : > '{saw_p}'
            while [ ! -f '{gate_p}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
            ;;
        *'"method":"session/set_config_option"'*)
            : > '{saw_s}'
            while [ ! -f '{gate_s}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts}}}}}"
            ;;
        *'"method":"session/close"'*)
            printf 'CLOSE\n' >> '{log}'
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{}}}}"
            ;;
    esac
done
"#,
                saw_p = saw_prompt.display(),
                gate_p = prompt_gate.display(),
                saw_s = saw_set.display(),
                gate_s = set_gate.display(),
                opts = opts_opus.replace('"', r#"\""#),
                log = log.display(),
            );
            let ag = super::super::tests::stand_in(acct, &script, &dir);
            *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "close": {} } });
            state().sessions.insert(
                key.clone(),
                Hosted {
                    account: acct.into(),
                    id: "s-close-auto".into(),
                    cwd: dir.to_string_lossy().into_owned(),
                    loaded: true,
                    held: true,
                    options: serde_json::from_str(opts_sonnet).unwrap(),
                    ..Default::default()
                },
            );
            let a_cfg = super::super::tests::test_account(acct, "antigravity");
            super::super::send(&a_cfg, &key, "Turn with deferred close + autonomous work", None).unwrap();
            super::super::tests::wait_until("prompt in flight", 5, || saw_prompt.exists() && state().sessions[&key].prompt_id.is_some());
            {
                let mut st = state();
                let h = st.sessions.get_mut(&key).unwrap();
                h.close_after_turn = true;
                h.pending_model = Some("opus".into());
            }
            std::fs::write(&prompt_gate, "go").unwrap();
            super::super::tests::wait_until("post-turn switch in flight", 5, || {
                saw_set.exists() && state().sessions[&key].phase() == super::super::Phase::PostTurnSwitch
            });
            super::super::set(&key, |h| {
                h.autonomous_busy = true;
                h.autonomous_at = 2000;
            });
            std::fs::write(&set_gate, "go").unwrap();
            super::super::tests::wait_until("turn settled while autonomous_busy", 5, || !state().sessions[&key].running);
            std::thread::sleep(Duration::from_millis(60));
            assert!(!log.exists(), "session/close must NOT run while autonomous_busy is active");
            assert!(state().sessions[&key].close_after_turn, "close_after_turn must stay armed while autonomous_busy");

            let mut idle_sess = crate::model::Session {
                account: acct.into(),
                hosted: true,
                live: true,
                status: crate::model::Status::Idle,
                title: "s-close-auto".into(),
                ..crate::fixtures::session(&key)
            };
            super::super::overlay_at(&mut idle_sess, 5000, 5000);
            super::super::tests::wait_until("deferred close ran after autonomous Idle scan", 5, || {
                std::fs::read_to_string(&log).is_ok_and(|l| l.contains("CLOSE"))
            });
            drop(ag);
            super::super::tests::cleanup_session(acct, &key, &dir);
        }

        // Part C: `settle_switch_worker_locked` retains `close_after_turn` while `autonomous_busy`.
        {
            let acct = "test-511-defer-close-switch-worker";
            let dir = crate::store::test_dir(acct);
            let key = super::super::key_of(Harness::Antigravity, acct, "s-close-sw");
            let log = dir.join("close-sw.log");
            let script = format!(
                r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/set_config_option"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/close"'*) printf 'CLOSE\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{}}}}";; esac; done"#,
                opts_opus.replace('"', r#"\""#),
                log.display(),
            );
            let ag = super::super::tests::stand_in(acct, &script, &dir);
            *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "close": {} } });
            state().sessions.insert(
                key.clone(),
                Hosted {
                    account: acct.into(),
                    id: "s-close-sw".into(),
                    cwd: dir.to_string_lossy().into_owned(),
                    loaded: true,
                    held: true,
                    autonomous_busy: true,
                    autonomous_at: 2000,
                    close_after_turn: true,
                    pending_model: Some("opus".into()),
                    options: serde_json::from_str(opts_sonnet).unwrap(),
                    ..Default::default()
                },
            );
            queue::flush_queued(ag.clone(), key.clone());
            super::super::tests::wait_until("switch worker applied opus and returned idle", 5, || {
                !state().sessions[&key].running && state().sessions[&key].pending_model.is_none()
            });
            std::thread::sleep(Duration::from_millis(60));
            assert!(!log.exists(), "switch worker must NOT run session/close while autonomous_busy");
            assert!(state().sessions[&key].close_after_turn, "switch worker must keep close_after_turn armed");

            let mut idle_sess = crate::model::Session {
                account: acct.into(),
                hosted: true,
                live: true,
                status: crate::model::Status::Idle,
                title: "s-close-sw".into(),
                ..crate::fixtures::session(&key)
            };
            super::super::overlay_at(&mut idle_sess, 5000, 5000);
            super::super::tests::wait_until("deferred switch-worker close ran after Idle scan", 5, || {
                std::fs::read_to_string(&log).is_ok_and(|l| l.contains("CLOSE"))
            });
            drop(ag);
            super::super::tests::cleanup_session(acct, &key, &dir);
        }
    }

    /// PR #511 review #7: `Client::hand_over_within` publishes `handed_out = true` BEFORE
    /// `stdin_guard.discard()`, so a concurrent `Working` scan arriving immediately after stdin is
    /// discarded — even starting with `autonomous_busy == false` — still records `autonomous_busy`
    /// onto the transferred `HandedSession` and defers follow-ups until a fresh `Idle` scan.
    #[test]
    fn pr511_working_scan_after_stdin_discard_starting_idle_preserves_autonomous_busy() {
        if !crate::os::procs::supports_pipe_handover() {
            return;
        }
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-511-working-after-discard-idle";
        let dir = crate::store::test_dir(acct);
        let key = super::super::key_of(Harness::Antigravity, acct, "s-discard-work");
        let log = dir.join("discard-work.log");
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            log.display(),
        );
        let ag = super::super::tests::stand_in(acct, &script, &dir);
        let follow_up = queue::make_as(crate::acp::by_codealong("Wait for idle after discard Working scan"), Some(super::super::QueueAuthor::Codealong));
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s-discard-work".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                autonomous_busy: false,
                autonomous_at: 0,
                priority_next: vec![follow_up],
                ..Default::default()
            },
        );

        let key_hook = key.clone();
        let acct_hook = acct.to_string();
        ag.client.set_after_discard_stdin_hook(move || {
            let mut working = crate::model::Session {
                account: acct_hook,
                hosted: true,
                live: true,
                status: crate::model::Status::Working,
                title: "s-discard-work".into(),
                ..crate::fixtures::session(&key_hook)
            };
            super::super::overlay_at(&mut working, 2000, 2000);
        });

        let (handed, _recovered) = hand_over_with(|a| a == acct);
        assert_eq!(handed.len(), 1, "writable adapter must transfer cleanly");
        assert!(handed[0].sessions[0].autonomous_busy, "Working scan after stdin discard must set autonomous_busy on HandedSession");

        drop(ag);
        state().agents.remove(acct);
        state().sessions.remove(&key);

        let a_cfg = super::super::tests::test_account(acct, "antigravity");
        assert_eq!(super::super::take_over(handed), 1);
        assert!(state().sessions[&key].autonomous_busy, "take_over must preserve autonomous_busy");
        assert_eq!(flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_cfg.clone())), 0);
        std::thread::sleep(Duration::from_millis(80));
        assert!(!log.exists(), "queued follow-up must stay deferred while autonomous_busy is true");

        let mut fresh_idle = crate::model::Session {
            account: acct.into(),
            hosted: true,
            live: true,
            status: crate::model::Status::Idle,
            title: "s-discard-work".into(),
            ..crate::fixtures::session(&key)
        };
        super::super::overlay_at(&mut fresh_idle, 5000, 5000);
        super::super::tests::wait_until("follow-up dispatched after fresh Idle scan", 5, || {
            !state().sessions[&key].running && std::fs::read_to_string(&log).is_ok_and(|l| l.contains("Wait for idle after discard Working scan"))
        });
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    /// PR #515 review #1: When an out-of-turn form arrives during `Phase::PostTurnSwitch` with NO
    /// preceding Working scan or message chunk (`autonomous_busy == false`) and worker termination
    /// is unverified, detach must still treat recorded out-of-turn ownership as autonomous work
    /// and persist `TurnMark::Paused` (`paused_turn`) rather than `TurnMark::Done`.
    #[test]
    fn pr515_unverified_post_turn_switch_with_out_of_turn_form_only_persists_paused_turn() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-515-unverified-post-turn-form-only";
        let dir = crate::store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = super::super::key_of(Harness::Antigravity, acct, "s-post-form-unver");
        super::super::remember::remember_in(
            &hosted_path,
            super::super::remember::Remembered::new(Harness::Antigravity, acct.into(), "s-post-form-unver".into(), dir.to_string_lossy().into_owned()),
        )
        .unwrap();

        let opts = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;
        let saw_prompt = dir.join("saw_prompt");
        let prompt_gate = dir.join("prompt_gate");
        let saw_set = dir.join("saw_set");
        let script = format!(
            r#"
parent=$$
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/prompt"'*)
            : > '{saw_p}'
            while [ ! -f '{gate_p}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
            ;;
        *'"method":"session/set_config_option"'*)
            : > '{saw_s}'
            ;;
    esac
done
"#,
            saw_p = saw_prompt.display(),
            gate_p = prompt_gate.display(),
            saw_s = saw_set.display(),
        );
        let ag = super::super::tests::stand_in(acct, &script, &dir);
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s-post-form-unver".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                options: serde_json::from_str(opts).unwrap(),
                ..Default::default()
            },
        );
        let a_cfg = super::super::tests::test_account(acct, "antigravity");
        super::super::send(&a_cfg, &key, "Turn settling before out-of-turn form", None).unwrap();
        super::super::tests::wait_until("prompt in flight", 5, || saw_prompt.exists() && state().sessions[&key].prompt_id.is_some());

        state().sessions.get_mut(&key).unwrap().pending_model = Some("opus".into());
        std::fs::write(&prompt_gate, "go").unwrap();
        super::super::tests::wait_until("post-turn switch in flight", 5, || {
            saw_set.exists() && state().sessions[&key].phase() == super::super::Phase::PostTurnSwitch
        });

        // Out-of-turn form arrives with NO Working scan and NO message chunk (`autonomous_busy == false`).
        let form_params = json!({
            "sessionId": "s-post-form-unver",
            "toolCallId": "toolu_form_only",
            "mode": "form",
            "message": "Only evidence of autonomous work.",
            "requestedSchema": {
                "type": "object",
                "properties": {
                    "q": { "type": "string", "title": "Confirm", "oneOf": [{ "const": "Yes", "title": "Yes" }] }
                }
            }
        });
        super::super::permissions::on_form(acct, &ag.client, json!("f-only"), &form_params);
        assert!(!state().sessions[&key].autonomous_busy, "on_form alone must not set autonomous_busy");
        ag.client.fail_next_abort();

        let (_handed, recovered) = hand_over_with(|a| a == acct);
        assert!(recovered.iter().all(|r| r.key != key));
        let disk = super::super::remember::load_remembered_in(&hosted_path, 5000);
        assert!(disk[0].paused_turn.is_some(), "unverified detach with out-of-turn form must persist paused_turn: {:?}", disk[0]);
        assert_eq!(disk[0].turn, None);
        let reloaded = disk[0].clone().into_hosted(6000);
        assert_eq!(reloaded.cut_off, None);
        assert!(reloaded.not_cut_off.is_some(), "cold restart must preserve recovery block");
        drop(ag);
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    /// PR #515 review #2: An empty `UNFLUSHED_QUEUES` entry (clearing the last delivered draft
    /// failed to flush to `hosted.json`) suppressed by an out-of-turn form must survive handover
    /// with `queue_dirty: true`, so the replacement flushes the empty queue to `hosted.json`
    /// without putting the old delivered draft back in the reply box.
    #[test]
    fn pr515_suppressed_empty_unflushed_queue_preserves_dirty_write_without_reloading_old_draft() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-515-empty-dirty-unflushed";
        let dir = crate::store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = super::super::key_of(Harness::Antigravity, acct, "s-dirty-empty");
        let mut rem = super::super::remember::Remembered::new(Harness::Antigravity, acct.into(), "s-dirty-empty".into(), dir.to_string_lossy().into_owned());
        rem.returned = vec![QueuedMessage::new("draft-old", 1000, "Old delivered draft")];
        super::super::remember::remember_in(&hosted_path, rem).unwrap();

        let ag1 = super::super::tests::stand_in(acct, "while IFS= read -r _; do :; done", &dir);
        let turn = Claim::default();
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s-dirty-empty".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: false,
                held: false,
                loading: 1,
                running: true,
                phase: super::super::Phase::SwitchWorker,
                turn: Some(turn),
                unflushed_queue: true,
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        // Empty unflushed queue entry representing a failed write that cleared "Old delivered draft".
        super::super::remember::record_unflushed_queue(HandedRecoveredQueue {
            key: key.clone(),
            account: acct.into(),
            id: "s-dirty-empty".into(),
            cwd: dir.to_string_lossy().into_owned(),
            queue_dirty: true,
            ..Default::default()
        });
        let form_params = json!({
            "sessionId": "s-dirty-empty",
            "toolCallId": "toolu_dirty_1",
            "mode": "form",
            "message": "Form suppresses session.",
            "requestedSchema": {
                "type": "object",
                "properties": {
                    "q": { "type": "string", "title": "Confirm", "oneOf": [{ "const": "Yes", "title": "Yes" }] }
                }
            }
        });
        let ag_hook = ag1.clone();
        AFTER_UNWRITABLE_SNAPSHOT_HOOK
            .get_or_init(|| Mutex::new(HashMap::new()))
            .lock()
            .unwrap()
            .insert(
                acct.into(),
                Box::new(move || {
                    super::super::permissions::on_form(acct, &ag_hook.client, json!("f-dirty"), &form_params);
                }),
            );
        super::super::remember::set_write_queue_hook(hosted_path.clone(), Some(Box::new(|| Some(Err(anyhow::anyhow!("disk full"))))));

        let (_handed, recovered) = hand_over_with(|a| a == acct);
        super::super::remember::set_write_queue_hook(hosted_path.clone(), None);
        let rec = recovered.iter().find(|r| r.key == key).expect("dirty empty unflushed queue must survive suppression");
        assert!(rec.queue_dirty, "queue_dirty must remain true on suppressed dirty snapshot");
        assert!(rec.queue.is_empty() && rec.returned.is_empty());

        drop(ag1);
        state().agents.remove(acct);
        state().sessions.remove(&key);
        super::super::remember::clear_unflushed_queue(&key);

        // Replacement cold-reloads from stale `hosted.json` (which still has "Old delivered draft").
        let reloaded = super::super::remember::load_remembered_in(&hosted_path, 3000)[0].clone().into_hosted(3000);
        assert_eq!(reloaded.returned.len(), 1, "stale hosted.json still holds the old draft before takeover");
        state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..reloaded });

        let rt: Vec<HandedRecoveredQueue> = serde_json::from_str(&serde_json::to_string(&recovered).unwrap()).unwrap();
        assert_eq!(take_over_recovered_queues_with(rt, false), 1);
        assert!(state().sessions[&key].returned.is_empty(), "replacement must NOT put old delivered draft back in reply box");
        let flushed = super::super::remember::load_remembered_in(&hosted_path, 4000);
        assert!(flushed[0].returned.is_empty(), "replacement must flush empty returned list to hosted.json");
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    /// PR #515 review #5: Clean handover carries `close_after_turn` across an open blocker
    /// (out-of-turn form or `autonomous_busy`) so clearing the blocker after takeover closes the
    /// archived worker exactly once.
    #[test]
    fn pr515_clean_handover_preserves_close_after_turn_across_blocker_and_closes_once() {
        if !crate::os::procs::supports_pipe_handover() {
            return;
        }
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));

        for with_form in [true, false] {
            let tag = if with_form { "form" } else { "autonomous" };
            let acct = format!("test-515-handover-close-after-turn-{tag}");
            let dir = crate::store::test_dir(&acct);
            let key = super::super::key_of(Harness::Antigravity, &acct, "s-hand-close");
            let log = dir.join("hand-close.log");
            let script = format!(
                r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/close"'*) printf 'CLOSE\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{}}}}";; esac; done"#,
                log.display(),
            );
            let ag = super::super::tests::stand_in(&acct, &script, &dir);
            *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "close": {} } });
            state().sessions.insert(
                key.clone(),
                Hosted {
                    account: acct.clone(),
                    id: "s-hand-close".into(),
                    cwd: dir.to_string_lossy().into_owned(),
                    loaded: true,
                    held: true,
                    close_after_turn: true,
                    autonomous_busy: !with_form,
                    autonomous_at: if with_form { 0 } else { 2000 },
                    ..Default::default()
                },
            );
            if with_form {
                let form_params = json!({
                    "sessionId": "s-hand-close",
                    "toolCallId": "toolu_hand_close",
                    "mode": "form",
                    "message": "Hold archive close across handover.",
                    "requestedSchema": {
                        "type": "object",
                        "properties": {
                            "q": { "type": "string", "title": "Proceed", "oneOf": [{ "const": "Yes", "title": "Yes" }] }
                        }
                    }
                });
                super::super::permissions::on_form(&acct, &ag.client, json!("f-hand-close"), &form_params);
            }

            let (handed, _recovered) = hand_over_with(|a| a == acct);
            assert_eq!(handed.len(), 1);
            assert!(handed[0].sessions[0].close_after_turn, "{tag}: HandedSession must carry close_after_turn");
            drop(ag);
            state().agents.remove(&acct);
            state().sessions.remove(&key);

            assert_eq!(super::super::take_over(handed), 1);
            assert!(state().sessions[&key].close_after_turn, "{tag}: take_over must restore close_after_turn");
            std::thread::sleep(Duration::from_millis(60));
            assert!(!log.exists(), "{tag}: session/close must NOT run while blocker is still active after takeover");

            if with_form {
                let ag_new = state().agents[&acct].clone();
                super::super::permissions::on_withdrawn(&acct, &ag_new.client, &json!("f-hand-close"));
            } else {
                let mut idle_sess = crate::model::Session {
                    account: acct.clone(),
                    hosted: true,
                    live: true,
                    status: crate::model::Status::Idle,
                    title: "s-hand-close".into(),
                    ..crate::fixtures::session(&key)
                };
                super::super::overlay_at(&mut idle_sess, 5000, 5000);
            }
            super::super::tests::wait_until("archived worker closed once after blocker cleared", 5, || {
                !state().sessions[&key].held && std::fs::read_to_string(&log).is_ok_and(|l| l.contains("CLOSE"))
            });
            let raw = std::fs::read_to_string(&log).unwrap();
            let closes: Vec<_> = raw.lines().collect();
            assert_eq!(closes, vec!["CLOSE"], "{tag}: archived worker must close exactly once");
            super::super::tests::cleanup_session(&acct, &key, &dir);
        }
    }

    /// PR #515 review #7: Archiving a cold `ready_options` pickup sets `close_after_turn`; if the
    /// adapter starts autonomous work during `session/resume`, the last `Loading::drop` must keep
    /// `close_after_turn` armed instead of closing early, and close only once a fresh `Idle` scan
    /// clears `autonomous_busy`.
    #[test]
    fn pr515_cold_pickup_with_archive_and_autonomous_work_defers_close_until_idle() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-515-cold-pickup-archive-autonomous";
        let dir = crate::store::test_dir(acct);
        let key = super::super::key_of(Harness::Antigravity, acct, "s-cold-close");
        let log = dir.join("cold-close.log");
        let saw_resume = dir.join("saw_resume");
        let resume_gate = dir.join("resume_gate");
        let opts_sonnet = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;
        let opts_opus = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;
        let script = format!(
            r#"
parent=$$
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/resume"'*)
            : > '{saw}'
            while [ ! -f '{gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts_s}}}}}"
            ;;
        *'"method":"session/set_config_option"'*)
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts_o}}}}}"
            ;;
        *'"method":"session/close"'*)
            printf 'CLOSE\n' >> '{log}'
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{}}}}"
            ;;
    esac
done
"#,
            saw = saw_resume.display(),
            gate = resume_gate.display(),
            opts_s = opts_sonnet.replace('"', r#"\""#),
            opts_o = opts_opus.replace('"', r#"\""#),
            log = log.display(),
        );
        let ag = super::super::tests::stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {}, "close": {} } });
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s-cold-close".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: false,
                held: false,
                ..Default::default()
            },
        );
        let a_cfg = super::super::tests::test_account(acct, "antigravity");
        let (a_bg, k_bg) = (a_cfg.clone(), key.clone());
        let sw_thread = std::thread::spawn(move || super::super::options::switch(&a_bg, &k_bg, crate::harness::Switch::Model("opus"), None));
        super::super::tests::wait_until("cold pickup blocked in session/resume", 5, || {
            saw_resume.exists() && state().sessions[&key].loading > 0
        });

        // Archive during pickup -> arms `close_after_turn`, and adapter emits autonomous output.
        super::super::release::close_when_idle(&key);
        assert!(state().sessions[&key].close_after_turn, "archive during loading must arm close_after_turn");
        super::super::hear(
            acct,
            &ag.client,
            &json!({
                "jsonrpc": "2.0",
                "method": "session/update",
                "params": {
                    "sessionId": "s-cold-close",
                    "update": { "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "autonomous during resume" } }
                }
            }),
        );
        assert!(state().sessions[&key].autonomous_busy);

        // Let `session/resume` and `switch` finish -> last `Loading::drop` must NOT close while autonomous_busy.
        std::fs::write(&resume_gate, "go").unwrap();
        sw_thread.join().unwrap().unwrap();
        super::super::tests::wait_until("cold pickup finished loading", 5, || state().sessions[&key].loading == 0);
        std::thread::sleep(Duration::from_millis(60));
        assert!(!log.exists(), "Loading::drop must NOT close while autonomous_busy is active");
        assert!(state().sessions[&key].close_after_turn, "close_after_turn must stay armed after Loading::drop");

        // Fresh Idle scan clears `autonomous_busy` and closes the archived worker once.
        let now = crate::util::now_ms() + 10_000;
        let mut idle_sess = crate::model::Session {
            account: acct.into(),
            hosted: true,
            live: true,
            status: crate::model::Status::Idle,
            title: "s-cold-close".into(),
            ..crate::fixtures::session(&key)
        };
        super::super::overlay_at(&mut idle_sess, now, now);
        super::super::tests::wait_until("deferred close ran after fresh Idle scan", 5, || {
            !state().sessions[&key].held && std::fs::read_to_string(&log).is_ok_and(|l| l.contains("CLOSE"))
        });
        assert_eq!(std::fs::read_to_string(&log).unwrap().lines().collect::<Vec<_>>(), vec!["CLOSE"]);
        drop(ag);
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    /// The adapter's `Handed` as a hand-over makes it, from the client's own (`rpc::Handed`).
    fn handed_from(account: &str, h: rpc::Handed) -> Handed {
        Handed {
            account: account.into(),
            who: None,
            packages: None,
            told: Some(client_capabilities()),
            pid: h.pid,
            own_group: h.own_group,
            escaped_procs: Vec::new(),
            verification_incomplete: false,
            caps: Value::Null,
            next_id: h.next_id,
            pending_ids: Vec::new(),
            unread: h.unread,
            sessions: Vec::new(),
            stdin_fd: h.stdin_fd,
            stdout_fd: h.stdout_fd,
            watcher: h.watcher,
            lifeline_fd: h.lifeline_fd,
        }
    }

    /// The watcher in an adapter's group goes with it only where it's taken on. Handed to a build
    /// from before there were watchers, which would close the pipe it doesn't know and so end the
    /// adapter, the watcher is told to go first: nothing of it goes, and the adapter is left be. An
    /// adapter whose watcher's pipe didn't come is being ended by it, and isn't taken back.
    #[test]
    fn an_adapters_watcher_goes_with_it_only_where_its_taken_on() {
        if !crate::os::procs::supports_pipe_handover() {
            return;
        }
        let dir = crate::store::test_dir("acp-lifeline-hand-over");
        {
            let acct = "test-lifeline-older-build";
            let said = dir.join("older.txt");
            // What ended `cat`: its input closing, or a SIGTERM to the group (the trap runs once
            // `cat` has gone, and the script goes on).
            let ag = fake_adapter(acct, &format!(r#"trap 'echo term >> "{f}"' TERM; cat >/dev/null; echo eof >> "{f}""#, f = said.display()));
            let pid = ag.client.pid();
            let mut handed = vec![handed_from(acct, ag.client.hand_over().unwrap())];
            state().agents.remove(acct);
            drop(ag);
            assert!(handed[0].watcher > 1 && handed[0].lifeline_fd >= 0, "a grouped adapter is handed with its watcher");
            release_lifelines(&mut handed);
            assert_eq!((handed[0].watcher, handed[0].lifeline_fd), (0, -1), "nothing of the watcher is left to hand over");
            // The adapter's input closes as the older build would close it: it leaves by itself.
            handed[0].close_fds();
            crate::os::pty::reap(pid);
            let said = std::fs::read_to_string(&said).unwrap_or_default();
            assert_eq!(said.trim(), "eof", "the adapter left as its input closed, never signalled by its watcher");
        }
        {
            let acct = "test-lifeline-missing-pipe";
            let ag = fake_adapter(acct, "cat >/dev/null");
            let pid = ag.client.pid();
            let mut h = handed_from(acct, ag.client.hand_over().unwrap());
            state().agents.remove(acct);
            drop(ag);
            // The copy of the watcher's pipe didn't come, as one the old build couldn't send:
            // closed there, so the watcher is ending the adapter's group.
            // SAFETY: the copy `hand_over` made, which nothing else has.
            unsafe { crate::os::pty::close(h.lifeline_fd) };
            h.lifeline_fd = -1;
            assert_eq!(take_over(vec![h]), 0, "an adapter its watcher is ending isn't taken back");
            assert!(!state().agents.contains_key(acct));
            assert!(wait_until(Duration::from_secs(30), || !crate::procs::pid_alive(pid)), "the adapter was ended");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// PR #521 review #1: A reattached running prompt must restore `autonomous_busy` and
    /// `autonomous_at` alongside `close_after_turn` (e.g. after an out-of-turn form was answered
    /// mid-turn), so if the prompt settles before the next scan, `claim_deferred_close` keeps
    /// `close_after_turn` armed until a fresh `Idle` scan arrives.
    #[test]
    fn pr521_reattached_running_prompt_preserves_autonomous_busy_and_defers_close_until_idle() {
        if !crate::os::procs::supports_pipe_handover() {
            return;
        }
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-521-running-prompt-autonomous-close";
        let dir = crate::store::test_dir(acct);
        let key = super::super::key_of(Harness::Antigravity, acct, "s-run-auto-close");
        let log = dir.join("run-auto-close.log");
        let saw_prompt = dir.join("saw_prompt");
        let prompt_gate = dir.join("prompt_gate");
        let script = format!(
            r#"
parent=$$
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/prompt"'*)
            : > '{saw}'
            (
                while [ ! -f '{gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
                echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
            ) &
            ;;
        *'"method":"session/close"'*)
            printf 'CLOSE\n' >> '{log}'
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{}}}}"
            ;;
    esac
done
"#,
            saw = saw_prompt.display(),
            gate = prompt_gate.display(),
            log = log.display(),
        );
        let ag = super::super::tests::stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "close": {} } });
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s-run-auto-close".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                ..Default::default()
            },
        );
        let a_cfg = super::super::tests::test_account(acct, "antigravity");
        super::super::send(&a_cfg, &key, "Direct prompt while out-of-turn form answered", None).unwrap();
        super::super::tests::wait_until("prompt in flight", 5, || saw_prompt.exists() && state().sessions[&key].prompt_id.is_some());

        // Archive during the running prompt and mark autonomous work (as answering an out-of-turn
        // form mid-turn does, leaving permissions empty and `autonomous_busy = true`).
        super::super::set(&key, |h| {
            h.close_after_turn = true;
            h.autonomous_busy = true;
            h.autonomous_at = 2000;
        });

        let (handed, _recovered) = hand_over_with(|a| a == acct);
        assert_eq!(handed.len(), 1);
        assert!(handed[0].sessions[0].running && handed[0].sessions[0].autonomous_busy && handed[0].sessions[0].close_after_turn);
        drop(ag);
        state().agents.remove(acct);
        state().sessions.remove(&key);

        assert_eq!(super::super::take_over(handed), 1);
        {
            let h = &state().sessions[&key];
            assert!(h.running && h.autonomous_busy && h.autonomous_at == 2000 && h.close_after_turn);
        }

        // Prompt settles before any Idle scan -> must NOT send `session/close` while autonomous_busy!
        std::fs::write(&prompt_gate, "go").unwrap();
        super::super::tests::wait_until("resumed prompt settled", 5, || !state().sessions[&key].running);
        std::thread::sleep(Duration::from_millis(60));
        assert!(!log.exists(), "session/close must NOT run before fresh Idle scan clears autonomous_busy");
        assert!(state().sessions[&key].close_after_turn);

        let mut idle_sess = crate::model::Session {
            account: acct.into(),
            hosted: true,
            live: true,
            status: crate::model::Status::Idle,
            title: "s-run-auto-close".into(),
            ..crate::fixtures::session(&key)
        };
        super::super::overlay_at(&mut idle_sess, 5000, 5000);
        super::super::tests::wait_until("archived worker closed once on fresh Idle scan", 5, || {
            !state().sessions[&key].held && std::fs::read_to_string(&log).is_ok_and(|l| l.contains("CLOSE"))
        });
        let raw = std::fs::read_to_string(&log).unwrap();
        assert_eq!(raw.lines().collect::<Vec<_>>(), vec!["CLOSE"]);
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    /// PR #521 review #2: Deferred-close eligibility (`!autonomous_busy`) must remain separate from
    /// idle dispatch registration in `Loading::drop` and `cancel`: a regular prompt queued without
    /// `dispatch_idle` while an autonomous chunk arrives before `Loading`/`Cancelling` drops must
    /// still park in `IDLE_DISPATCHES` so the next `Idle` scan dispatches it.
    #[test]
    fn pr521_prompt_queued_during_stop_with_autonomous_chunk_parks_and_dispatches_on_idle() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-521-stop-resume-autonomous-park";
        let dir = crate::store::test_dir(acct);
        let key = super::super::key_of(Harness::Antigravity, acct, "s-park-auto");
        let log = dir.join("park-auto.log");
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            log.display(),
        );
        let ag = super::super::tests::stand_in(acct, &script, &dir);
        let queued = queue::make("Prompt accepted while cancelling".into());
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s-park-auto".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                running: false,
                autonomous_busy: true,
                autonomous_at: 2000,
                dispatch_idle: false,
                queue: vec![queued],
                ..Default::default()
            },
        );

        // Drop a `Loading` guard while `autonomous_busy == true` and `dispatch_idle == false`.
        {
            let _loading = super::super::Loading::new(&key);
            super::super::set(&key, |h| h.loading += 1);
        }
        assert!(has_waiting_idle_dispatch(&key), "Loading::drop must register Waiting dispatch even when autonomous_busy");
        assert!(state().sessions[&key].dispatch_idle, "Loading::drop must mark dispatch_idle so Idle scan wakes it");
        std::thread::sleep(Duration::from_millis(60));
        assert!(!log.exists(), "prompt must NOT dispatch while autonomous_busy is true");

        // Fresh Idle scan clears `autonomous_busy` and wakes the parked prompt once.
        let mut idle_sess = crate::model::Session {
            account: acct.into(),
            hosted: true,
            live: true,
            status: crate::model::Status::Idle,
            title: "s-park-auto".into(),
            ..crate::fixtures::session(&key)
        };
        super::super::overlay_at(&mut idle_sess, 5000, 5000);
        super::super::tests::wait_until("parked prompt dispatched on fresh Idle scan", 5, || {
            !state().sessions[&key].running && std::fs::read_to_string(&log).is_ok_and(|l| l.contains("Prompt accepted while cancelling"))
        });
        let raw = std::fs::read_to_string(&log).unwrap();
        assert_eq!(raw.lines().count(), 1);
        drop(ag);
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    /// PR #521 review #3: In production startup order (`take_over_pauses` -> `take_over_recovered_queues_with`),
    /// when `hosted.json` holds a stale delivered draft and the first pause flush fails, reconciling
    /// the authoritative dirty empty queue must NOT resurrect the stale draft when the next write succeeds.
    #[test]
    fn pr521_failed_take_over_pauses_then_dirty_empty_queue_flushes_without_reviving_old_draft() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-521-pause-and-dirty-empty";
        let dir = crate::store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = super::super::key_of(Harness::Antigravity, acct, "s-pause-dirty");
        let mut rem = super::super::remember::Remembered::new(Harness::Antigravity, acct.into(), "s-pause-dirty".into(), dir.to_string_lossy().into_owned());
        rem.turn = Some(1000);
        rem.returned = vec![QueuedMessage::new("stale-1", 900, "Stale delivered draft")];
        super::super::remember::remember_in(&hosted_path, rem).unwrap();

        // Cold startup loads stale `hosted.json` into memory (containing "Stale delivered draft").
        let cold = super::super::remember::load_remembered_in(&hosted_path, 1500)[0].clone().into_hosted(1500);
        assert_eq!(cold.returned.len(), 1);
        state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold });

        // First flush fails (disk still unwritable during `take_over_pauses` and `take_over_recovered_queues`).
        super::super::remember::set_write_queue_hook(hosted_path.clone(), Some(Box::new(|| Some(Err(anyhow::anyhow!("disk full"))))));
        let pause = HandedPause {
            key: key.clone(),
            account: acct.into(),
            id: "s-pause-dirty".into(),
            cwd: dir.to_string_lossy().into_owned(),
            since: 1000,
            note_seq: 2000,
            returned: Vec::new(),
            error: None,
            options: Value::Null,
            no_model: None,
            remembered: true,
            remembered_file: Some(hosted_path.clone()),
            not_cut_off: Some(1900),
            unflushed_pause: (2000, 1900),
        };
        assert_eq!(take_over_pauses(vec![pause]), 1);
        assert!(state().sessions[&key].unflushed_pause.is_some(), "failed pause flush must keep unflushed_pause");

        let dirty_empty = HandedRecoveredQueue {
            key: key.clone(),
            account: acct.into(),
            id: "s-pause-dirty".into(),
            cwd: dir.to_string_lossy().into_owned(),
            queue_dirty: true,
            ..Default::default()
        };
        assert_eq!(take_over_recovered_queues_with(vec![dirty_empty], false), 1);
        assert!(state().sessions[&key].returned.is_empty(), "dirty empty snapshot must override stale disk draft even while unflushed_pause is set");

        // Disk recovers -> next write succeeds and saves empty `returned` + `paused_turn` cleanly.
        super::super::remember::set_write_queue_hook(hosted_path.clone(), None);
        let sync = super::super::remember::lock_turn_sync();
        super::super::remember::try_note_queue_and_turn_locked(&sync, &key, Some((2000, super::super::TurnMark::Paused(1900)))).unwrap();
        drop(sync);
        let disk = super::super::remember::load_remembered_in(&hosted_path, 3000);
        assert!(disk[0].returned.is_empty(), "disk write must NOT resurrect stale delivered draft: {:?}", disk[0]);
        assert_eq!(disk[0].paused_turn, Some(2000));
        assert_eq!(disk[0].turn, None);
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    /// PR #521 review #4: An out-of-turn form arriving during a cold `session/resume` pickup
    /// (`loaded == false, held == false`) must still be claimed by `claim_for_handover_abort`, so
    /// an unverified abort persists `TurnMark::Paused` to `hosted.json` and prevents an old active
    /// `turn` on disk from reappearing on cold reload.
    #[test]
    fn pr521_cold_pickup_with_out_of_turn_form_and_unverified_abort_persists_paused_turn() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-521-cold-pickup-form-unverified";
        let dir = crate::store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = super::super::key_of(Harness::Antigravity, acct, "s-cold-unver");
        let mut rem = super::super::remember::Remembered::new(Harness::Antigravity, acct.into(), "s-cold-unver".into(), dir.to_string_lossy().into_owned());
        rem.turn = Some(1000);
        super::super::remember::remember_in(&hosted_path, rem).unwrap();

        let ag = super::super::tests::stand_in(acct, "while IFS= read -r _; do :; done", &dir);
        let turn = Claim::default();
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s-cold-unver".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: false,
                held: false,
                loading: 1,
                running: true,
                phase: super::super::Phase::PromptTurn,
                turn: Some(turn),
                since: 1000,
                note_seq: 1000,
                cut_off: Some(1000),
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        let form_params = json!({
            "sessionId": "s-cold-unver",
            "toolCallId": "toolu_cold_unver",
            "mode": "form",
            "message": "Form during cold pickup.",
            "requestedSchema": {
                "type": "object",
                "properties": {
                    "q": { "type": "string", "title": "Proceed", "oneOf": [{ "const": "Yes", "title": "Yes" }] }
                }
            }
        });
        super::super::permissions::on_form(acct, &ag.client, json!("f-cold-unver"), &form_params);
        assert!(!state().sessions[&key].loaded && !state().sessions[&key].held && !state().sessions[&key].autonomous_busy);
        ag.client.fail_next_abort();

        let (_handed, _recovered) = hand_over_with(|a| a == acct);
        let disk = super::super::remember::load_remembered_in(&hosted_path, 5000);
        assert!(disk[0].paused_turn.is_some(), "unverified cold pickup with form must persist paused_turn: {:?}", disk[0]);
        assert_eq!(disk[0].turn, None, "old active turn must be cleared on disk");
        let reloaded = disk[0].clone().into_hosted(6000);
        assert_eq!(reloaded.cut_off, None, "cold reload must NOT revive old active cut_off turn");
        assert!(reloaded.not_cut_off.is_some());
        drop(ag);
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    /// PR #521 review #5: `mark_idle_priority_dispatch_locked` caching dispatch intent after a
    /// successful queue write must keep `queue_dirty == false`, so applying that clean dispatch
    /// snapshot onto a paused session preserves existing pause drafts instead of overwriting them.
    #[test]
    fn pr521_clean_dispatch_only_snapshot_preserves_queue_dirty_false_and_existing_pause_drafts() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-521-clean-dispatch-not-dirty";
        let dir = crate::store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = super::super::key_of(Harness::Antigravity, acct, "s-clean-disp");
        super::super::remember::remember_in(
            &hosted_path,
            super::super::remember::Remembered::new(Harness::Antigravity, acct.into(), "s-clean-disp".into(), dir.to_string_lossy().into_owned()),
        )
        .unwrap();

        let queued = queue::make_as(crate::acp::by_codealong("Already persisted prompt"), Some(super::super::QueueAuthor::Codealong));
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s-clean-disp".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: false,
                held: false,
                queue: vec![queued],
                unflushed_queue: false,
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        // Persist queue successfully, then mark dispatch intent in UNFLUSHED_QUEUES.
        let sync = super::super::remember::lock_turn_sync();
        super::super::remember::try_note_queue_locked(&sync, &key).unwrap();
        super::super::remember::mark_idle_priority_dispatch_locked(&sync, &key);
        drop(sync);

        let snaps = super::super::remember::snapshot_unflushed_queues(|a| a == acct);
        assert_eq!(snaps.len(), 1);
        assert!(!snaps[0].queue_dirty, "clean dispatch-only snapshot must keep queue_dirty == false");
        assert!(!super::super::remember::is_unflushed_queue_dirty(&key));

        // Applying this clean dispatch snapshot onto a paused session must preserve existing drafts.
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s-clean-disp".into(),
                cwd: dir.to_string_lossy().into_owned(),
                not_cut_off: Some(2000),
                returned: vec![QueuedMessage::new("pause-draft", 1500, "Keep my pause draft")],
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        assert_eq!(take_over_recovered_queues_with(snaps, false), 1);
        assert!(
            state().sessions[&key].returned.iter().any(|m| m.text == "Keep my pause draft"),
            "clean dispatch snapshot must NOT erase existing pause drafts: {:?}",
            state().sessions[&key].returned
        );
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    /// PR #514 review #7: A permission withdrawal arriving after `on_close_finished` evaluates a
    /// blocker and before `schedule_idle_recheck` removes the active key must schedule a second
    /// pass rather than dropping the wake and stranding the parked prompt.
    #[test]
    fn idle_recheck_withdrawal_after_eval_before_removal_triggers_second_pass_and_dispatches() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-514-recheck-wake-while-active";
        let dir = crate::store::test_dir(acct);
        let key = super::super::key_of(Harness::Antigravity, acct, "s1");

        let log = dir.join("recheck-active.log");
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            log.display(),
        );
        let ag = super::super::tests::stand_in(acct, &script, &dir);
        let follow = queue::make_as(crate::acp::by_codealong("Follow-up woken on second pass"), Some(super::super::QueueAuthor::Codealong));
        let mut h = Hosted {
            account: acct.into(),
            id: "s1".into(),
            cwd: dir.to_string_lossy().into_owned(),
            loaded: true,
            held: true,
            dispatch_idle: true,
            queue: vec![follow],
            permissions: vec![super::super::Permission {
                rpc: json!(86),
                tool_call: "tc-86".into(),
                label: "Approve".into(),
                input: None,
                options: vec![super::super::Offered { id: "allow".into(), kind: "allow_once".into(), name: "Allow".into() }],
                plan: false,
                answering: false,
                asked_at: 1000,
                form: None,
                link: None,
            }],
            ..Default::default()
        };
        park_waiting_idle_dispatch_locked(&key, &mut h, None);
        state().sessions.insert(key.clone(), h);

        // Hook runs AFTER pass #1's `on_close_finished` saw the permission open and BEFORE the
        // worker removes `key` from `active`: withdrawing the permission must re-arm a second pass!
        let ag_hook = ag.clone();
        set_after_idle_recheck_eval_hook(
            key.clone(),
            Some(Box::new(move || {
                super::super::permissions::on_withdrawn(acct, &ag_hook.client, &json!(86));
            })),
        );

        schedule_idle_recheck(key.clone());
        super::super::tests::wait_until("second recheck pass dispatched parked prompt", 5, || {
            !state().sessions[&key].running && std::fs::read_to_string(&log).is_ok_and(|s| s.contains("Follow-up woken on second pass"))
        });
        assert_eq!(std::fs::read_to_string(&log).unwrap().lines().count(), 1);
        drop(ag);
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    /// PR #514 review #8: Withdrawing a permission while `h.loading > 0` (pickup in progress) must
    /// leave `h.close_after_turn` pending instead of clearing it early, so `Loading::drop` still
    /// runs `session/close` once pickup finishes.
    #[test]
    fn withdrawing_permission_during_pickup_preserves_close_after_turn_until_loading_drops() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-514-close-preserved-during-loading";
        let dir = crate::store::test_dir(acct);
        let key = super::super::key_of(Harness::Antigravity, acct, "s1");

        let log = dir.join("close-loading.log");
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/close"'*) printf 'CLOSE\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{}}}}";; esac; done"#,
            log.display(),
        );
        let ag = super::super::tests::stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "close": {} } });
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                loading: 1,
                close_after_turn: true,
                permissions: vec![super::super::Permission {
                    rpc: json!(87),
                    tool_call: "tc-87".into(),
                    label: "Approve".into(),
                    input: None,
                    options: vec![super::super::Offered { id: "allow".into(), kind: "allow_once".into(), name: "Allow".into() }],
                    plan: false,
                    answering: false,
                    asked_at: 1000,
                    form: None,
                    link: None,
                }],
                ..Default::default()
            },
        );
        let loading_guard = super::super::Loading::new(&key);

        // Withdrawing permission while `h.loading == 1` must keep `close_after_turn == true` and not close yet.
        super::super::permissions::on_withdrawn(acct, &ag.client, &json!(87));
        on_close_finished(&key);
        assert!(state().sessions[&key].close_after_turn, "on_close_finished must preserve close_after_turn while loading > 0");
        assert!(!log.exists(), "must not close while pickup is still loading");

        // Dropping `Loading` completes pickup and runs the deferred `session/close` once.
        drop(loading_guard);
        super::super::tests::wait_until("deferred close ran on Loading::drop", 5, || {
            std::fs::read_to_string(&log).is_ok_and(|s| s.contains("CLOSE"))
        });
        assert_eq!(std::fs::read_to_string(&log).unwrap().lines().count(), 1);
        drop(ag);
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    /// PR #514 review #12: Panic retry budget is bounded per key, NOT across the whole worker
    /// chain: when A panics twice (exhausts its budget) and B panics once, B's retry AND healthy C
    /// still complete without any external wake.
    #[test]
    fn idle_recheck_bounds_panic_retries_per_key_so_later_keys_still_drain_without_external_wake() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-514-recheck-per-key-budget";
        let dir = crate::store::test_dir(acct);
        let key_a = super::super::key_of(Harness::Antigravity, acct, "s-a");
        let key_b = super::super::key_of(Harness::Antigravity, acct, "s-b");
        let key_c = super::super::key_of(Harness::Antigravity, acct, "s-c");

        let log = dir.join("per-key-budget.log");
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            log.display(),
        );
        let ag = super::super::tests::stand_in(acct, &script, &dir);
        for (k, id, text) in [
            (&key_b, "s-b", "Prompt B succeeds on retry"),
            (&key_c, "s-c", "Prompt C succeeds cleanly"),
        ] {
            let msg = queue::make_as(crate::acp::by_codealong(text), Some(super::super::QueueAuthor::Codealong));
            let mut h = Hosted {
                account: acct.into(),
                id: id.into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                dispatch_idle: true,
                queue: vec![msg],
                ..Default::default()
            };
            park_waiting_idle_dispatch_locked(k, &mut h, None);
            state().sessions.insert(k.clone(), h);
        }

        // Gate key_a's first attempt until B and C are also queued, then panic A twice (re-arming
        // A's panic hook once on attempt 1) and panic B once (no re-arm -> attempt 2 succeeds).
        let (a_entered_tx, a_entered_rx) = std::sync::mpsc::channel();
        let (go_tx, go_rx) = std::sync::mpsc::channel();
        let a_hits = Arc::new(AtomicUsize::new(0));
        let a_hits_1 = Arc::clone(&a_hits);
        let ka_retry = key_a.clone();
        recovered::set_on_idle_recheck_hook(
            key_a.clone(),
            Some(Box::new(move || {
                let _ = a_entered_tx.send(());
                let _ = go_rx.recv_timeout(Duration::from_secs(5));
                a_hits_1.fetch_add(1, Ordering::SeqCst);
                let a_hits_2 = Arc::clone(&a_hits_1);
                recovered::set_on_idle_recheck_hook(
                    ka_retry,
                    Some(Box::new(move || {
                        a_hits_2.fetch_add(1, Ordering::SeqCst);
                        panic!("simulated second panic on key A");
                    })),
                );
                panic!("simulated first panic on key A");
            })),
        );
        let b_hits = Arc::new(AtomicUsize::new(0));
        let b_hits_1 = Arc::clone(&b_hits);
        recovered::set_on_idle_recheck_hook(
            key_b.clone(),
            Some(Box::new(move || {
                b_hits_1.fetch_add(1, Ordering::SeqCst);
                panic!("simulated first panic on key B");
            })),
        );

        schedule_idle_recheck(key_a.clone());
        a_entered_rx.recv_timeout(Duration::from_secs(5)).expect("worker entered key A");
        schedule_idle_recheck(key_b.clone());
        schedule_idle_recheck(key_c.clone());
        let _ = go_tx.send(());

        // Without any external wake, A exhausts its 2 attempts, B retries and delivers, and C delivers!
        super::super::tests::wait_until("B retry and healthy C both delivered", 5, || {
            std::fs::read_to_string(&log).is_ok_and(|s| s.contains("Prompt B succeeds on retry") && s.contains("Prompt C succeeds cleanly"))
        });
        assert_eq!(a_hits.load(Ordering::SeqCst), 2, "key A must run initial attempt + 1 retry");
        assert_eq!(b_hits.load(Ordering::SeqCst), 1, "key B panicked once before succeeding on retry");
        drop(ag);
        state().sessions.remove(&key_b);
        state().sessions.remove(&key_c);
        super::super::tests::cleanup_session(acct, &key_a, &dir);
    }

    /// PR #514 review #13: Answering an out-of-turn permission while a direct prompt is running
    /// removes the permission and sets `autonomous_busy`/`autonomous_at`. Handover and takeover
    /// must restore both fields on the running session so its queued successor stays parked until
    /// a fresh `Idle` scan clears `autonomous_busy`.
    #[test]
    fn handover_preserves_autonomous_busy_after_answering_out_of_turn_permission_during_direct_prompt() {
        if !crate::os::procs::supports_pipe_handover() {
            return;
        }
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-514-handover-running-auto-busy";
        let dir = crate::store::test_dir(acct);
        let key = super::super::key_of(Harness::Antigravity, acct, "s1");

        let log = dir.join("running-auto.log");
        let saw_prompt = dir.join("saw_prompt");
        let prompt_gate = dir.join("prompt.gate");
        let script = format!(
            r#"
parent=$$
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/prompt"'*)
            printf 'PROMPT:%s\n' "$line" >> '{log}'
            if [ ! -f '{saw}' ]; then
                : > '{saw}'
                (
                    while [ ! -f '{gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
                    echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
                ) &
            else
                echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
            fi
            ;;
    esac
done
"#,
            log = log.display(),
            saw = saw_prompt.display(),
            gate = prompt_gate.display(),
        );
        let ag = super::super::tests::stand_in(acct, &script, &dir);
        let mut h = Hosted {
            account: acct.into(),
            id: "s1".into(),
            cwd: dir.to_string_lossy().into_owned(),
            loaded: true,
            held: true,
            ..Default::default()
        };
        h.permissions.push(super::super::Permission {
            rpc: json!(88),
            tool_call: "tc-auto-88".into(),
            label: "Autonomous approval".into(),
            input: None,
            options: vec![super::super::Offered { id: "allow".into(), kind: "allow_once".into(), name: "Allow".into() }],
            plan: false,
            answering: false,
            asked_at: 1000,
            form: None,
            link: None,
        });
        h.permission_owners.insert(1000, None);
        state().sessions.insert(key.clone(), h);

        // Direct user prompt starts while `tc-auto-88` is open; then queue a follow-up prompt.
        let a_cfg = super::super::tests::test_account(acct, "antigravity");
        assert!(super::super::send(&a_cfg, &key, "Direct turn 1", None).unwrap().queued.is_none());
        super::super::tests::wait_until("direct turn 1 in flight", 5, || saw_prompt.exists() && state().sessions[&key].prompt_id.is_some());
        assert!(super::super::send(&a_cfg, &key, "Queued successor waits for idle", None).unwrap().queued.is_some());

        // Answer the out-of-turn permission before handover -> permission removed, `autonomous_busy` set!
        let perm_id = super::super::permissions::pending(&key).expect("autonomous permission pending").id;
        super::super::permissions::answer(&key, &perm_id, codealong_peer::api::Answer::Allow).unwrap();
        let auto_at = {
            let h = &state().sessions[&key];
            assert!(h.permissions.is_empty());
            assert!(h.autonomous_busy && h.autonomous_at > 0);
            h.autonomous_at
        };

        // Hand over and take over: `autonomous_busy` and `autonomous_at` must survive on the running session.
        let (handed, _recovered) = hand_over_with(|a| a == acct);
        assert!(handed[0].sessions[0].autonomous_busy);
        assert_eq!(handed[0].sessions[0].autonomous_at, auto_at);
        state().sessions.remove(&key);
        take_over_with_grace(handed, false, Duration::from_secs(60));
        {
            let h = &state().sessions[&key];
            assert!(h.autonomous_busy, "take_over must restore autonomous_busy on running session");
            assert_eq!(h.autonomous_at, auto_at, "take_over must restore autonomous_at on running session");
        }

        // Let the resumed direct prompt settle -> successor MUST stay parked while `autonomous_busy` is true!
        std::fs::write(&prompt_gate, "go").unwrap();
        super::super::tests::wait_until("resumed direct turn settled", 5, || !state().sessions[&key].running);
        std::thread::sleep(Duration::from_millis(80));
        let mid_log = std::fs::read_to_string(&log).unwrap();
        assert!(!mid_log.contains("Queued successor waits for idle"), "successor must stay parked while autonomous_busy: {mid_log}");

        // Fresh Idle scan clears `autonomous_busy` and dispatches the queued successor once.
        let fresh = auto_at + 5000;
        let mut idle_sess = crate::model::Session {
            account: acct.into(),
            hosted: true,
            live: true,
            status: crate::model::Status::Idle,
            title: "s1".into(),
            ..crate::fixtures::session(&key)
        };
        super::super::overlay_at(&mut idle_sess, fresh, fresh);
        super::super::tests::wait_until("successor delivered after fresh Idle", 5, || {
            !state().sessions[&key].running && std::fs::read_to_string(&log).is_ok_and(|s| s.contains("Queued successor waits for idle"))
        });
        drop(ag);
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    /// PR #514 review #15: Deferred `finish_close` is dispatched off the single `schedule_idle_recheck`
    /// worker so a second session's permission withdrawal resumes immediately even while the first
    /// adapter's `session/close` RPC reply is still held.
    #[test]
    fn deferred_close_runs_off_recheck_worker_so_other_session_resumes_while_close_is_held() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct1 = "test-514-off-worker-close-1";
        let acct2 = "test-514-off-worker-close-2";
        let dir1 = crate::store::test_dir(acct1);
        let dir2 = crate::store::test_dir(acct2);
        let key1 = super::super::key_of(Harness::Antigravity, acct1, "s1");
        let key2 = super::super::key_of(Harness::Antigravity, acct2, "s2");

        let saw_close1 = dir1.join("saw_close1");
        let close1_gate = dir1.join("close1.gate");
        let script1 = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/close"'*) : > '{}'; (while [ ! -f '{}' ]; do sleep 0.02; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{}}}}") & ;; esac; done"#,
            saw_close1.display(),
            close1_gate.display(),
        );
        let log2 = dir2.join("s2.log");
        let script2 = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            log2.display(),
        );
        let ag1 = super::super::tests::stand_in(acct1, &script1, &dir1);
        *ag1.caps.lock().unwrap() = json!({ "sessionCapabilities": { "close": {} } });
        let ag2 = super::super::tests::stand_in(acct2, &script2, &dir2);

        state().sessions.insert(
            key1.clone(),
            Hosted {
                account: acct1.into(),
                id: "s1".into(),
                cwd: dir1.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                close_after_turn: true,
                permissions: vec![super::super::Permission {
                    rpc: json!(89),
                    tool_call: "tc-89".into(),
                    label: "Approve".into(),
                    input: None,
                    options: vec![super::super::Offered { id: "allow".into(), kind: "allow_once".into(), name: "Allow".into() }],
                    plan: false,
                    answering: false,
                    asked_at: 1000,
                    form: None,
                    link: None,
                }],
                ..Default::default()
            },
        );
        let msg2 = queue::make_as(crate::acp::by_codealong("Session 2 resumes while session 1 closes"), Some(super::super::QueueAuthor::Codealong));
        let mut h2 = Hosted {
            account: acct2.into(),
            id: "s2".into(),
            cwd: dir2.to_string_lossy().into_owned(),
            loaded: true,
            held: true,
            dispatch_idle: true,
            queue: vec![msg2],
            permissions: vec![super::super::Permission {
                rpc: json!(90),
                tool_call: "tc-90".into(),
                label: "Approve".into(),
                input: None,
                options: vec![super::super::Offered { id: "allow".into(), kind: "allow_once".into(), name: "Allow".into() }],
                plan: false,
                answering: false,
                asked_at: 1000,
                form: None,
                link: None,
            }],
            ..Default::default()
        };
        park_waiting_idle_dispatch_locked(&key2, &mut h2, None);
        state().sessions.insert(key2.clone(), h2);

        // Withdraw session 1's permission -> claims `session/close` and holds on `close1_gate`.
        super::super::permissions::on_withdrawn(acct1, &ag1.client, &json!(89));
        super::super::tests::wait_until("session 1 close RPC in flight", 5, || saw_close1.exists());

        // Withdraw session 2's permission while session 1's close is STILL held -> session 2 MUST deliver!
        super::super::permissions::on_withdrawn(acct2, &ag2.client, &json!(90));
        super::super::tests::wait_until("session 2 resumed while session 1 close held", 5, || {
            !state().sessions[&key2].running && std::fs::read_to_string(&log2).is_ok_and(|s| s.contains("Session 2 resumes while session 1 closes"))
        });

        // Now release session 1's close gate cleanly.
        std::fs::write(&close1_gate, "go").unwrap();
        super::super::tests::wait_until("session 1 finished closing", 5, || !state().sessions[&key1].teardown.is_active());
        drop((ag1, ag2));
        super::super::tests::cleanup_session(acct1, &key1, &dir1);
        super::super::tests::cleanup_session(acct2, &key2, &dir2);
    }

    /// PR #528 review #2: For an unremembered session (`!h.remembered`), a clean dispatch snapshot
    /// recorded in `UNFLUSHED_QUEUES` via `mark_idle_priority_dispatch_locked` MUST be cleared by
    /// `try_note_queue_and_turn_locked` once the prompt is unqueued or finishes running, so a
    /// subsequent handover never replays the stale snapshot.
    #[test]
    fn pr528_unremembered_session_dispatch_and_unqueue_clears_stale_unflushed_entry_before_handover() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));

        // Part A: Unqueue on an unremembered session clears its `UNFLUSHED_QUEUES` dispatch entry.
        {
            let acct = "test-528-unremembered-unqueue";
            let dir = crate::store::test_dir(acct);
            let key = super::super::key_of(Harness::Antigravity, acct, "s-unrem-unq");
            let msg = queue::make("Prompt user later unqueues".into());
            let msg_id = msg.id.clone();
            state().sessions.insert(
                key.clone(),
                Hosted {
                    account: acct.into(),
                    id: "s-unrem-unq".into(),
                    cwd: dir.to_string_lossy().into_owned(),
                    loaded: false,
                    held: false,
                    remembered: false,
                    queue: vec![msg],
                    ..Default::default()
                },
            );
            let sync = super::super::remember::lock_turn_sync();
            super::super::remember::mark_idle_priority_dispatch_locked(&sync, &key);
            drop(sync);
            assert!(super::super::remember::has_unflushed_queue(&key));

            super::super::unqueue(&key, &msg_id).unwrap();
            assert!(!super::super::remember::has_unflushed_queue(&key), "unqueuing on an unremembered session must clear UNFLUSHED_QUEUES");
            let (_handed, recovered) = hand_over_with(|a| a == acct);
            assert!(recovered.is_empty(), "handover after unqueue must NOT emit stale recovered queue: {recovered:?}");
            super::super::tests::cleanup_session(acct, &key, &dir);
        }

        // Part B: Completed turn on an unremembered session clears its `UNFLUSHED_QUEUES` dispatch entry.
        {
            let acct = "test-528-unremembered-completed-turn";
            let dir = crate::store::test_dir(acct);
            let key = super::super::key_of(Harness::Antigravity, acct, "s-unrem-done");
            let log = dir.join("unrem-done.log");
            let script = format!(
                r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
                log.display(),
            );
            let ag = super::super::tests::stand_in(acct, &script, &dir);
            let msg = queue::make_as(crate::acp::by_codealong("Prompt that already ran"), Some(super::super::QueueAuthor::Codealong));
            state().sessions.insert(
                key.clone(),
                Hosted {
                    account: acct.into(),
                    id: "s-unrem-done".into(),
                    cwd: dir.to_string_lossy().into_owned(),
                    loaded: true,
                    held: true,
                    remembered: false,
                    queue: vec![msg],
                    ..Default::default()
                },
            );
            let sync = super::super::remember::lock_turn_sync();
            super::super::remember::mark_idle_priority_dispatch_locked(&sync, &key);
            drop(sync);
            assert!(super::super::remember::has_unflushed_queue(&key));

            queue::flush_queued(ag.clone(), key.clone());
            super::super::tests::wait_until("prompt finished on unremembered session", 5, || {
                !state().sessions[&key].running && std::fs::read_to_string(&log).is_ok_and(|l| l.contains("Prompt that already ran"))
            });
            assert!(!super::super::remember::has_unflushed_queue(&key), "turn completion on unremembered session must clear UNFLUSHED_QUEUES");
            // Simulate cold handover (adapter gone) so `collect_final_recovered` inspects `UNFLUSHED_QUEUES`.
            drop(ag);
            state().agents.remove(acct);
            let (_handed, recovered) = hand_over_with(|a| a == acct);
            assert!(recovered.is_empty(), "handover after completed turn must NOT emit stale recovered queue: {recovered:?}");
            super::super::tests::cleanup_session(acct, &key, &dir);
        }
    }

    /// PR #529 review #3:
    /// 1) Detach (`let_go`) with `stopped_before_send && keep_work` restores an unwritten
    ///    `starting_prompt` (its constituent parts + `deferred_returned`) and switch bindings
    ///    (with `OrderedSwitch.seq` intact) via `RestoreOnly` without invoking `repark_starting_locked`'s
    ///    turn/IDLE_DISPATCH transition.
    /// 2) Across a real server handover, a held `starting_prompt` parked behind an out-of-turn
    ///    permission stays queued until the permission is answered on the new server and is then
    ///    delivered exactly once.
    #[test]
    fn detach_restores_unwritten_prompt_only_and_handover_delivers_parked_prompt_once() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));

        // Part 1: `let_go` with `stopped_before_send && keep_work` uses `RestoreOnly` (keeps
        // multi-part queue items, deferred_returned, and switch seq without clobbering IDLE_DISPATCH).
        {
            let acct = "test-529-detach-restore-only";
            let key = format!("{acct}:s1");
            let part1 = queue::make_as("Part one".into(), Some(super::super::QueueAuthor::User));
            let part2 = queue::make_as("Part two".into(), Some(super::super::QueueAuthor::User));
            let merged = queue::make_as("Part one\n\nPart two".into(), Some(super::super::QueueAuthor::User));
            let def = QueuedMessage::new("def-1", 100, "Deferred draft");
            let turn = Claim::default();
            let mut h = Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: "/w".into(),
                loaded: true,
                held: true,
                running: true,
                phase: super::super::Phase::PromptTurn,
                turn: Some(turn.clone()),
                starting_prompt: Some(queue::StartingPrompt {
                    held: true,
                    parts: vec![part1.clone(), part2.clone()],
                    deferred_returned: vec![def.clone()],
                    ..queue::StartingPrompt::new(merged, Some(turn))
                }),
                inherited_switch: (
                    Some(super::super::options::OrderedSwitch::new("gemini-4-neon-xhigh", 7)),
                    Some(super::super::options::OrderedSwitch::new("low", 3)),
                ),
                ..Default::default()
            };
            park_waiting_idle_dispatch_locked(&key, &mut h, None);
            {
                let mut st = state();
                st.sessions.insert(key.clone(), h);
                let _ = let_go(&mut st, acct);
            }
            {
                let h = &state().sessions[&key];
                assert_eq!(h.queue.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![part1.id.as_str(), part2.id.as_str()]);
                assert_eq!(h.returned.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec!["def-1"]);
                assert!(h.starting_prompt.is_none());
                assert_eq!(
                    h.pending_model,
                    Some(super::super::options::OrderedSwitch::new("gemini-4-neon-xhigh", 7)),
                    "detach must preserve model switch seq"
                );
                assert_eq!(
                    h.pending_effort,
                    Some(super::super::options::OrderedSwitch::new("low", 3)),
                    "detach must preserve effort switch seq"
                );
            }
            clear_active_idle_dispatch(&key);
            state().sessions.remove(&key);
        }

        // Part 2: Handover with a held `starting_prompt` parked behind an out-of-turn permission
        // delivers the prompt exactly once after the permission is answered on the new server.
        {
            let acct = "test-529-handover-parked-starting-prompt";
            let dir = crate::store::test_dir(acct);
            let key = super::super::key_of(Harness::Claude, acct, "s1");
            let prompt_log = dir.join("prompts.log");
            let script = format!(
                r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
                prompt_log.display(),
            );
            let ag = fake_adapter(acct, &script);
            let msg = queue::make_as(crate::acp::by_codealong("Deliver once after handover"), Some(super::super::QueueAuthor::Codealong));
            let perm = Permission {
                rpc: json!(55),
                tool_call: "tc-55".into(),
                label: "Approve".into(),
                input: None,
                options: vec![super::super::Offered { id: "allow".into(), kind: "allow_once".into(), name: "Allow".into() }],
                plan: false,
                answering: false,
                asked_at: 1000,
                form: None,
                link: None,
            };
            let turn = Claim::default();
            turn.set_blocked(true);
            assert!(!turn.try_send(true), "blocked held turn must park into PARKED");
            {
                let mut st = state();
                st.sessions.insert(
                    key.clone(),
                    Hosted {
                        account: acct.into(),
                        id: "s1".into(),
                        cwd: dir.to_string_lossy().into_owned(),
                        loaded: true,
                        held: true,
                        running: true,
                        phase: super::super::Phase::PromptTurn,
                        turn: Some(turn.clone()),
                        starting_prompt: Some(queue::StartingPrompt { held: true, ..queue::StartingPrompt::new(msg, Some(turn.clone())) }),
                        permissions: vec![perm],
                        permission_owners: HashMap::from([(1000, None)]),
                        ..Default::default()
                    },
                );
            }
            assert!(queue::repark_blocked_starting(&key, &turn, None), "parked held prompt must repark behind out-of-turn permission");

            // Hand over the live adapter + session while the out-of-turn permission is still open.
            let (handed, recovered) = hand_over_with(|a| a == acct);
            assert_eq!(handed.len(), 1, "live adapter must hand over cleanly: recovered={recovered:?}");
            assert_eq!(handed[0].sessions.len(), 1);
            assert_eq!(handed[0].sessions[0].out_of_turn_permissions, vec![1000]);

            // Simulate the new server: drop old state, clear idle dispatch, take over!
            drop(ag);
            clear_active_idle_dispatch(&key);
            state().sessions.remove(&key);
            assert_eq!(take_over_with(handed, true), 1);
            assert!(!prompt_log.exists(), "parked prompt must NOT dispatch before out-of-turn permission is answered");

            // Answer the out-of-turn permission on the new server: this marks `autonomous_busy`
            // while the agent finishes its autonomous turn, so the prompt must wait until idle.
            super::super::permissions::answer(&key, "tc-55", codealong_peer::api::Answer::Allow).unwrap();
            assert!(state().sessions[&key].autonomous_busy, "answering out-of-turn permission must mark autonomous_busy");
            assert!(!prompt_log.exists(), "parked prompt must wait while autonomous turn finishes");

            // Once the harness scan reports the autonomous turn idle, `overlay_at` clears
            // `autonomous_busy` and resumes the parked prompt -> delivered exactly once!
            let mut s = crate::model::Session::new(Harness::Claude, acct, "s1");
            let scan_ts = state().sessions[&key].autonomous_at.saturating_add(1);
            super::super::overlay_at(&mut s, scan_ts, scan_ts);
            super::super::tests::wait_until("parked prompt delivered after takeover", 5, || {
                !state().sessions[&key].running
                    && std::fs::read_to_string(&prompt_log).is_ok_and(|s| s.contains("Deliver once after handover"))
            });
            let lines: Vec<String> = std::fs::read_to_string(&prompt_log).unwrap().lines().map(str::to_string).collect();
            assert_eq!(lines.len(), 1, "parked starting prompt must be delivered exactly once after handover: {lines:?}");

            super::super::tests::cleanup_session(acct, &key, &dir);
        }
    }

    /// PR #529 review #1 (`HandedSession` variant): `hand_over_with` -> JSON -> `take_over_with`
    /// preserves `OrderedSwitch.seq` via `HandedSession::pending_switch_order` and advances the
    /// new server's `ConfigOwner` past the carried sequence so a compound model selected after an
    /// effort still wins after takeover while any post-takeover selection outranks both.
    #[test]
    fn handed_session_preserves_pending_switch_order_across_take_over() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-529-handed-session-switch-order";
        let dir = crate::store::test_dir(acct);
        let key = super::super::key_of(Harness::Antigravity, acct, "s1");

        let log = dir.join("hs-order.log");
        let opts_init = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"gemini-4-neon"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"low"},{"value":"medium"},{"value":"xhigh"}]}]"#;
        let opts_neon = r#"[{"id":"model","category":"model","currentValue":"gemini-4-neon","options":[{"value":"sonnet"},{"value":"gemini-4-neon"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"low"},{"value":"medium"},{"value":"xhigh"}]}]"#;
        let opts_xhigh = r#"[{"id":"model","category":"model","currentValue":"gemini-4-neon","options":[{"value":"sonnet"},{"value":"gemini-4-neon"}]},{"id":"thought_level","category":"thought_level","currentValue":"xhigh","options":[{"value":"low"},{"value":"medium"},{"value":"xhigh"}]}]"#;
        let opts_low = r#"[{"id":"model","category":"model","currentValue":"gemini-4-neon","options":[{"value":"sonnet"},{"value":"gemini-4-neon"}]},{"id":"thought_level","category":"thought_level","currentValue":"low","options":[{"value":"low"},{"value":"medium"},{"value":"xhigh"}]}]"#;
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"value":"gemini-4-neon"'*) printf 'MODEL:neon\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"value":"xhigh"'*) printf 'EFFORT:xhigh\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"value":"low"'*) printf 'EFFORT:low\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/prompt"'*) printf 'PROMPT\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            opts_init.replace('"', r#"\""#),
            log.display(),
            opts_neon.replace('"', r#"\""#),
            log.display(),
            opts_xhigh.replace('"', r#"\""#),
            log.display(),
            opts_low.replace('"', r#"\""#),
            log.display(),
        );
        let ag = fake_adapter(acct, &script);
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let perm = Permission {
            rpc: json!(61),
            tool_call: "tc-61".into(),
            label: "Approve".into(),
            input: None,
            options: vec![super::super::Offered { id: "allow".into(), kind: "allow_once".into(), name: "Allow".into() }],
            plan: false,
            answering: false,
            asked_at: 1000,
            form: None,
            link: None,
        };
        let msg = queue::make_as(crate::acp::by_codealong("Prompt after handed session takeover"), Some(super::super::QueueAuthor::Codealong));
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: false,
                held: true,
                cancelling: 1,
                queue: vec![msg],
                permissions: vec![perm],
                permission_owners: HashMap::from([(1000, None)]),
                options: Value::Null,
                ..Default::default()
            },
        );

        let a_cfg = super::super::tests::test_account(acct, "antigravity");
        assert_eq!(super::super::options::switch(&a_cfg, &key, crate::harness::Switch::Effort("low"), None).unwrap(), super::super::options::Switched::Queued);
        assert_eq!(super::super::options::switch(&a_cfg, &key, crate::harness::Switch::Model("gemini-4-neon-xhigh"), None).unwrap(), super::super::options::Switched::Queued);
        state().sessions.get_mut(&key).unwrap().cancelling = 0;

        let (mut handed, recovered) = hand_over_with(|a| a == acct);
        assert_eq!(handed.len(), 1, "adapter must hand over cleanly: recovered={recovered:?}");
        assert_eq!(handed[0].sessions.len(), 1);
        let hs = &handed[0].sessions[0];
        assert!(hs.pending_switch_order.0 > hs.pending_switch_order.1, "HandedSession must carry order: {hs:?}");
        // Round-trip the `HandedSession` struct through JSON to verify wire serialization.
        let hs_wire: HandedSession = serde_json::from_slice(&serde_json::to_vec(hs).unwrap()).unwrap();
        assert_eq!(hs_wire.pending_switch_order, hs.pending_switch_order);
        handed[0].sessions[0] = hs_wire;

        drop(ag);
        clear_active_idle_dispatch(&key);
        state().sessions.remove(&key);
        assert_eq!(take_over_with(handed, true), 1);
        {
            let h = &state().sessions[&key];
            assert!(
                super::super::options::OrderedSwitch::seq_of(&h.pending_model) > super::super::options::OrderedSwitch::seq_of(&h.pending_effort),
                "take_over must preserve pending_model.seq > pending_effort.seq"
            );
        }

        // Answer the out-of-turn permission, attach test account lookup to the waiting entry, and
        // finish the autonomous turn so `overlay_at` resumes the cold session -> compound `xhigh`
        // must win over older `low`!
        super::super::permissions::answer(&key, "tc-61", codealong_peer::api::Answer::Allow).unwrap();
        let a_d = a_cfg.clone();
        {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            park_waiting_idle_dispatch_locked(&key, h, Some(Box::new(move |_, _| Ok(a_d.clone()))));
        }
        let mut s = crate::model::Session::new(Harness::Antigravity, acct, "s1");
        let scan_ts = state().sessions[&key].autonomous_at.saturating_add(1);
        super::super::overlay_at(&mut s, scan_ts, scan_ts);
        super::super::tests::wait_until("handed session resumed and settled", 5, || {
            !state().sessions[&key].running
                && state().sessions[&key].loaded
                && std::fs::read_to_string(&log).is_ok_and(|s| s.contains("PROMPT"))
        });
        let events = std::fs::read_to_string(&log).unwrap_or_default();
        assert!(!events.contains("EFFORT:low"), "stale low effort must NOT overwrite compound model after HandedSession takeover: {events}");
        {
            let h = &state().sessions[&key];
            assert_eq!(super::super::options::current_option(&h.options, "model").as_deref(), Some("gemini-4-neon"));
            assert_eq!(super::super::options::current_option(&h.options, "thought_level").as_deref(), Some("xhigh"));
        }
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    #[test]
    fn handover_preserves_background_waiting_and_counts_it_as_active_work() {
        if !crate::os::procs::supports_pipe_handover() {
            return;
        }
        super::super::init(|_| {});
        let account = "test-handover-bg-wait";
        let key = super::super::key_of(Harness::Claude, account, "s-bg");
        let dir = crate::store::test_dir(account);
        let ag = fake_adapter(account, "while IFS= read -r _; do :; done");
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: account.into(),
                id: "s-bg".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                running: false,
                autonomous_busy: false,
                background_waiting: true,
                ..Default::default()
            },
        );
        let mut handed = hand_over_matching(|a| a == account);
        assert_eq!(handed.len(), 1);
        assert!(handed[0].sessions[0].background_waiting);
        assert!(!handed[0].sessions[0].autonomous_busy);
        assert!(has_active_work(&handed[0]), "background_waiting must keep a stale adapter across handover");
        handed[0].told = Some(serde_json::json!({ "old": true }));
        state().sessions.remove(&key);
        drop(ag);
        let took = take_over_with_grace(handed, true, Duration::from_secs(2));
        assert_eq!(took, 1);
        {
            let st = state();
            let h = &st.sessions[&key];
            assert!(h.background_waiting && !h.autonomous_busy && h.loaded);
        }
        assert!(!retire_if_stale(account), "stale adapter must wait while background_waiting is true");
        assert!(state().agents.contains_key(account));
        state().sessions.get_mut(&key).unwrap().background_waiting = false;
        assert!(retire_if_stale(account), "stale adapter should retire once background_waiting clears");
        assert!(!state().agents.contains_key(account));
        super::super::tests::cleanup_session(account, &key, &dir);
    }

    /// Regression test: an older server handing over a stale `pid == 0, verification_incomplete`
    /// tombstone alongside a live adapter must NOT block the account, must dispatch queued prompts
    /// on idle sessions after takeover, and must promote queued follow-ups when a turn finishes.
    #[test]
    fn stale_pidless_incomplete_handover_does_not_block_queued_prompts_or_turn_promotion() {
        if !crate::os::procs::supports_pipe_handover() {
            return;
        }
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-stale-tombstone-unblocked";
        let dir = crate::store::test_dir(acct);
        let idle_key = format!("claude:{acct}:s-idle");
        let turn_key = format!("claude:{acct}:s-turn");
        let prompt_log = dir.join("prompts.log");
        let first_started = dir.join("first.started");
        let first_gate = dir.join("first.gate");
        let script = format!(
            r#"while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
  case "$line" in
    *'"method":"session/prompt"'*)
      printf '%s\n' "$line" >> '{log}'
      case "$line" in
        *'First turn'*)
          : > '{started}'
          while [ ! -f '{gate}' ]; do sleep 0.02; done
          ;;
      esac
      echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
      ;;
  esac
done"#,
            log = prompt_log.display(),
            started = first_started.display(),
            gate = first_gate.display(),
        );
        let ag = fake_adapter(acct, &script);
        let mut h_idle = Hosted {
            account: acct.into(),
            id: "s-idle".into(),
            cwd: dir.to_string_lossy().into_owned(),
            loaded: true,
            held: true,
            running: false,
            since: 1000,
            note_seq: 1000,
            ..Default::default()
        };
        queue::enqueue(&mut h_idle, "Queued prompt on idle session".into(), Some(super::super::QueueAuthor::User));
        let h_turn = Hosted {
            account: acct.into(),
            id: "s-turn".into(),
            cwd: dir.to_string_lossy().into_owned(),
            loaded: true,
            held: true,
            running: false,
            since: 1000,
            note_seq: 1000,
            ..Default::default()
        };
        {
            let mut st = state();
            st.sessions.insert(idle_key.clone(), h_idle);
            st.sessions.insert(turn_key.clone(), h_turn);
        }

        let (mut handed, _) = hand_over_with(|a| a == acct);
        assert_eq!(handed.len(), 1);
        let stale_tombstone = Handed {
            account: acct.into(),
            who: None,
            packages: None,
            told: Some(client_capabilities()),
            pid: 0,
            own_group: false,
            escaped_procs: Vec::new(),
            verification_incomplete: true,
            caps: Value::Null,
            next_id: 1,
            pending_ids: Vec::new(),
            unread: Vec::new(),
            sessions: Vec::new(),
            stdin_fd: -1,
            stdout_fd: -1,
            watcher: 0,
            lifeline_fd: -1,
        };
        handed.insert(0, stale_tombstone);
        {
            let mut st = state();
            st.sessions.remove(&idle_key);
            st.sessions.remove(&turn_key);
        }

        // 1. Takeover drops the stale tombstone without blocking `acct` and dispatches the idle
        // session's queued prompt immediately.
        assert_eq!(take_over_with(handed, true), 1);
        assert!(!recovered::is_cleanup_blocked(acct), "stale pid-less tombstone must not block account");
        assert!(
            wait_until(Duration::from_secs(5), || std::fs::read_to_string(&prompt_log).is_ok_and(|s| s.contains("Queued prompt on idle session"))),
            "idle session's queued prompt must drain after takeover"
        );
        assert!(wait_until(Duration::from_secs(5), || !state().sessions[&idle_key].running && state().sessions[&idle_key].queue.is_empty()));

        // 2. Sending a turn and queueing a follow-up while it runs promotes the follow-up on turn
        // end without leaving it stuck in `queue`.
        let a_cfg = super::super::tests::test_account(acct, "claude");
        super::super::send(&a_cfg, &turn_key, "First turn", None).unwrap();
        assert!(wait_until(Duration::from_secs(5), || first_started.exists()));
        queue::enqueue(state().sessions.get_mut(&turn_key).unwrap(), "Queued follow-up after first turn".into(), Some(super::super::QueueAuthor::User));
        std::fs::write(&first_gate, "go").unwrap();
        assert!(
            wait_until(Duration::from_secs(5), || {
                !state().sessions[&turn_key].running
                    && state().sessions[&turn_key].queue.is_empty()
                    && std::fs::read_to_string(&prompt_log).is_ok_and(|s| s.contains("Queued follow-up after first turn"))
            }),
            "queued follow-up must promote automatically when turn finishes"
        );

        // 3. Subsequent handover carries only the live adapter (no tombstone).
        let (handed2, _) = hand_over_with(|a| a == acct);
        assert_eq!(handed2.len(), 1, "subsequent handover must not emit a pid-less tombstone");
        assert_eq!(take_over_with(handed2, false), 1);
        if let Some(live) = state().agents.remove(acct) {
            assert!(live.client.abort());
        }
        drop(ag);
        clear_active_idle_dispatch(&idle_key);
        clear_active_idle_dispatch(&turn_key);
        state().sessions.remove(&idle_key);
        state().sessions.remove(&turn_key);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
