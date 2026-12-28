//! A message put into the turn a session Codealong runs is taking, where its agent takes that:
//! - `_session/steering {sessionId, prompt, _meta}` (`claude-agent-acp` >= 0.81.2 and `codex-acp`
//!   >= 2.14.1), advertised in `initialize`'s answer as `_meta.steering.supported`, which answers
//!   `injected`, `promptRequired` when the turn had already settled (opt-in via
//!   `_meta.steering.idleBehavior`), `startedNewTurn`, or `failed`; or
//! - a concurrent `session/prompt` (`agy acp`, since 1.5.0), which injects the prompt into the
//!   running turn, supersedes the prior in-flight `session/prompt` (which settles immediately with
//!   `end_turn`), and keeps the new `session/prompt` open as the turn owner (or returns JSON-RPC
//!   `-32603` without superseding the prior prompt if injection fails).
//!
//! Hosted Send now (`can_steer`, `steer_now`, `steer_queued`) requires either an adapter that
//! honors `_meta.steering.idleBehavior = "promptRequired"` (`steer_prompt_required`:
//! `claude-agent-acp` >= 0.81.2, `codex-acp` >= 2.14.1, or explicit
//! `_meta.steering.promptRequired: true`) or concurrent `session/prompt` steering (`steer_prompt`,
//! `agy acp`), because older `claude-agent-acp` (e.g. v0.63.0) and `codex-acp` (e.g. v1.13.1) drop
//! `_meta` and start an untracked detached turn if the active turn ended before injection. `steer`
//! remains available for Codex async-aside answers (`actions/aside.rs`).
//!
//! Besides your Send now, what waited goes in by the same path (`steer_waiting`): into a turn
//! its adapter holds open only for background agents (`steer_held_queues`), and once a message
//! from Codealong or another agent has waited `LONG_WAIT_MS` for a turn still running
//! (`steer/waited.rs`).

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};

use super::handover::AgentLease;
use super::queue::{HeldPrompt, QueueAuthor};
use super::remember::{lock_turn_sync, note_queue_locked, queue_write_for, queue_write_for_opts, try_note_queue, try_note_queue_and_turn_locked, try_note_queue_locked, write_queue_opt};
use super::{
    check_not_handing_over, mark_autonomous, note_queue, notify, prompt_blocks_in, queue, retire_if_stale, send_held, set, state, Agent, Change, Claim, Hosted, TurnMark,
    HANDING_OVER, REQUEST_TIMEOUT, STEERS, STEERS_PROMPT_REQUIRED,
};
use crate::config::AccountCfg;
use crate::model::{Harness, QueuedMessage};
use crate::rpc;

/// Synthetic marker recording that `STEERS_PROMPT_REQUIRED` was validated by the version gate
/// (or explicit `_meta.steering.promptRequired`), distinguishing it on handover from unchecked
/// `STEERS_PROMPT_REQUIRED: true` cached by older builds.
const STEERS_PROMPT_REQUIRED_VERIFIED: &str = "_steering_prompt_required_verified";

/// Strict SemVer 2.0.0 precedence check against a release tuple `min`:
/// - Requires exactly three numeric components (`MAJOR.MINOR.PATCH`).
/// - Rejects empty prerelease (`-`) or build (`+`) suffixes.
/// - Treats a prerelease (`0.81.2-rc.1`) as lower precedence than its release (`0.81.2`), while
///   build metadata (`0.81.2+build`) does not lower precedence.
fn semver_at_least(version: &str, min: (u64, u64, u64)) -> bool {
    let s = version.trim().trim_start_matches('v');
    let before_build = match s.split_once('+') {
        Some((head, build)) if !build.is_empty() => head,
        Some(_) => return false,
        None => s,
    };
    let (core, has_pre) = match before_build.split_once('-') {
        Some((head, pre)) if !pre.is_empty() => (head, true),
        Some(_) => return false,
        None => (before_build, false),
    };
    let mut parts = core.split('.');
    let (Some(maj), Some(min_v), Some(pat), None) = (
        parts.next().and_then(|p| p.parse::<u64>().ok()),
        parts.next().and_then(|p| p.parse::<u64>().ok()),
        parts.next().and_then(|p| p.parse::<u64>().ok()),
        parts.next(),
    ) else {
        return false;
    };
    let tuple = (maj, min_v, pat);
    tuple > min || (tuple == min && !has_pre)
}

/// Whether a managed package version stamp (`name@version,name@version,…`) contains `pkg_name`
/// at version `>= min`.
pub(crate) fn package_at_least(packages: Option<&str>, pkg_name: &str, min: (u64, u64, u64)) -> bool {
    let prefix = format!("{pkg_name}@");
    packages.is_some_and(|stamp| stamp.split(',').filter_map(|p| p.trim().strip_prefix(&prefix)).any(|v| semver_at_least(v, min)))
}

/// Records synthetic steering capability flags (`STEERS`, `STEERS_PROMPT_REQUIRED`,
/// `STEERS_PROMPT_REQUIRED_VERIFIED`) on `caps` from an adapter's `initialize` response.
pub(super) fn init_steering_caps(init: &Value, caps: &mut Value) {
    let steers = init.pointer("/_meta/steering/supported").and_then(Value::as_bool) == Some(true);
    let agent_name = init.pointer("/agentInfo/name").and_then(Value::as_str);
    let agent_version = init.pointer("/agentInfo/version").and_then(Value::as_str);
    let version_verified = agent_name.zip(agent_version).is_some_and(|(name, ver)| {
        super::slot::above()
            .acps()
            .into_iter()
            .filter_map(|a| a.steer_prompt_required())
            .any(|(pkg, min)| pkg == name && semver_at_least(ver, min))
    });
    let steers_prompt_required = steers && (version_verified || init.pointer("/_meta/steering/promptRequired").and_then(Value::as_bool) == Some(true));
    if !steers_prompt_required {
        if let Some(c) = caps.as_object_mut() {
            c.remove(STEERS_PROMPT_REQUIRED);
            c.remove(STEERS_PROMPT_REQUIRED_VERIFIED);
        }
    }
    if steers {
        if !caps.is_object() {
            *caps = json!({});
        }
        if let Some(c) = caps.as_object_mut() {
            c.insert(STEERS.into(), Value::Bool(true));
            if steers_prompt_required {
                c.insert(STEERS_PROMPT_REQUIRED.into(), Value::Bool(true));
                c.insert(STEERS_PROMPT_REQUIRED_VERIFIED.into(), Value::Bool(true));
            }
        }
    }
}

/// Revalidates and upgrades cached steering capabilities handed over from an older server build:
/// - Preserves flags already stamped `STEERS_PROMPT_REQUIRED_VERIFIED` by a version-gated build.
/// - Strips unchecked legacy `STEERS_PROMPT_REQUIRED` flags (e.g. from PR #367 on Claude 0.63.0).
/// - Grants `STEERS_PROMPT_REQUIRED` only when `STEERS` is true and the managed package stamp
///   satisfies the harness adapter's `Acp::steer_prompt_required` minimum version.
pub(super) fn migrate_handed_caps(caps: &mut Value, packages: Option<&str>, harness: Option<Harness>, session_keys: &[&str]) {
    if caps.get(STEERS_PROMPT_REQUIRED_VERIFIED).and_then(Value::as_bool) == Some(true) {
        return;
    }
    if let Some(c) = caps.as_object_mut() {
        c.remove(STEERS_PROMPT_REQUIRED);
    }
    if caps.get(STEERS).and_then(Value::as_bool) != Some(true) {
        return;
    }
    let harness = harness.or_else(|| session_keys.iter().find_map(|k| crate::config::harness_named(k.split(':').next()?)));
    let Some((pkg_name, min_ver)) = harness.and_then(|h| super::slot::above().acp(h)?.steer_prompt_required()) else {
        return;
    };
    if package_at_least(packages, pkg_name, min_ver) {
        if let Some(c) = caps.as_object_mut() {
            c.insert(STEERS_PROMPT_REQUIRED.into(), Value::Bool(true));
            c.insert(STEERS_PROMPT_REQUIRED_VERIFIED.into(), Value::Bool(true));
        }
    }
}

/// Where an agent's capabilities note that a concurrent `session/prompt` steers the running turn
/// and supersedes the prior `session/prompt` (`agy acp`, since 1.5.0).
pub(super) const STEER_PROMPT: &str = "_steer_prompt";
const AGY_ACP_AGENT_NAME: &str = "Antigravity ACP Server";

/// Records synthetic steering capability flags (`STEERS`, `STEERS_PROMPT_REQUIRED`,
/// `STEER_PROMPT`) on `caps` from an adapter's `initialize` response, stripping untrusted flags.
pub(super) fn apply_init_caps(init: &Value, caps: &mut Value) {
    init_steering_caps(init, caps);
    let steer_prompt = init.pointer("/agentInfo/name").and_then(Value::as_str) == Some(AGY_ACP_AGENT_NAME) || caps.pointer("/_meta/antigravity").is_some();
    if !steer_prompt {
        if let Some(c) = caps.as_object_mut() {
            c.remove(STEER_PROMPT);
        }
        return;
    }
    if !caps.is_object() {
        *caps = json!({});
    }
    if let Some(c) = caps.as_object_mut() {
        c.insert(STEER_PROMPT.into(), Value::Bool(true));
    }
}

/// Whether `caps` indicates an adapter supporting concurrent `session/prompt` steering (including
/// already-running `agy acp` processes handed over with `_meta.antigravity`).
pub(super) fn can_steer_prompt(caps: &Value) -> bool {
    caps.get(STEER_PROMPT).and_then(Value::as_bool).unwrap_or(false) || caps.pointer("/_meta/antigravity").is_some()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SteerMode {
    /// `_session/steering` extension RPC (`claude-agent-acp`, `codex-acp`).
    Extension,
    /// Concurrent `session/prompt` that supersedes the active prompt (`agy acp`).
    Prompt,
}

/// Tracks in-flight steering transitions and rollbacks that must finish persisting `hosted.json`
/// before `acp::hand_over()` returns to `exec`, even if `CONTROL_WAIT` skipped the adapter or a
/// refusal arrived before the steering thread woke up to acquire `TURN_SYNC`.
///
/// Lock ordering: leaf lock — never acquire `TURN_SYNC`, `state()`, or `HandoffRecovery` while
/// holding `ROLLBACK_SYNC`.
static ROLLBACK_SYNC: OnceLock<(Mutex<(u64, Vec<SteerFlight>)>, Condvar)> = OnceLock::new();

fn rollback_sync() -> &'static (Mutex<(u64, Vec<SteerFlight>)>, Condvar) {
    ROLLBACK_SYNC.get_or_init(|| (Mutex::new((1, Vec::new())), Condvar::new()))
}

/// Confirmed or uncertain delivery disposition of an in-flight steering RPC, preserved through
/// handover timeout fallback so neither a stalled waiter nor a delayed `Failure::Closed` callback
/// loses confirmed injection (`Delivered`), prompt-steer turn results (`Delivered(Some(v))`),
/// next-turn priority (`PromptRequired`), or guaranteed non-delivery (`NotDelivered`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum FlightOutcome {
    /// No reply yet, or stream closed / uncertain transport error.
    Uncertain,
    /// Confirmed delivered (`injected` / `startedNewTurn` with `None`, or prompt-steer `Ok(v)`
    /// carrying `Some(v)` so a timed-out handover fallback can run `finish_turn_fields` and write
    /// `TurnMark::Done` including `stopReason: "max_tokens"` / `"refusal"` / `"cancelled"`).
    Delivered(Option<Value>),
    /// `_session/steering` answered `promptRequired`: keep next-turn priority instead of falling
    /// back to middle-of-queue restoration.
    PromptRequired,
    /// Confirmed NOT delivered (`Refused`, `Failed`, `PreWriteAborted`, or zero-byte write error).
    NotDelivered,
}

impl FlightOutcome {
    fn should_replace(&self, next: &FlightOutcome) -> bool {
        if *next == FlightOutcome::Uncertain {
            return *self == FlightOutcome::Uncertain;
        }
        // Never downgrade a `Delivered(Some(v))` (carrying the prompt result) to `Delivered(None)`.
        !(matches!(self, FlightOutcome::Delivered(Some(_))) && matches!(next, FlightOutcome::Delivered(None)))
    }
}

struct SteerFlight {
    id: u64,
    account: String,
    key: String,
    msg_id: Option<String>,
    orig_turn: Option<Claim>,
    orig_cancel_gen: u64,
    /// When `Some((ag, req_id))`, the RPC has been written and is awaiting a reply. While `req_id`
    /// remains in `ag.client.pending_ids()`, handover does not block on a hung adapter; the
    /// instant the reader pops `req_id` from `pending_ids()`, `on_reader_answer` flips
    /// `reader_answered = true` and `rpc = None` with the reply's exact `FlightOutcome`.
    rpc: Option<(Arc<Agent>, u64)>,
    /// Set synchronously by the stdout reader's `AnswerHook` before the waiter thread wakes up, so
    /// neither a fast reply racing `set_rpc` nor a waiter stalled before `mark_finishing` can lose
    /// the reply's disposition.
    reader_answered: bool,
    outcome: FlightOutcome,
    /// Prompt-steer post-handoff recovery `(new_turn, recovery)` so the timeout fallback can still
    /// settle or recover a prompt after `h.steering` transferred into `h.steer_recovery` (or for a
    /// direct prompt steer).
    recovery: Option<(Claim, Arc<Mutex<HandoffRecovery>>)>,
}

impl SteerFlight {
    fn needs_drain(&self) -> bool {
        if self.reader_answered {
            return true;
        }
        match &self.rpc {
            None => true,
            Some((ag, req_id)) => !ag.client.pending_ids().contains(req_id),
        }
    }
}

/// Non-owning handle to a `RollbackGuard`'s flight entry for `rpc::AnswerHook` callbacks running
/// on the stdout reader thread.
#[derive(Clone, Copy)]
pub(super) struct RollbackHandle(u64);

impl RollbackHandle {
    pub(super) fn on_reader_answer(self, outcome: FlightOutcome) {
        let (lock, cv) = rollback_sync();
        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(f) = st.1.iter_mut().find(|f| f.id == self.0) {
            f.reader_answered = true;
            f.rpc = None;
            // Never let a delayed `Failure::Closed` (`Uncertain`) downgrade an already-recorded
            // definitive outcome (e.g. a writer-first zero-byte `NotDelivered` result).
            if f.outcome.should_replace(&outcome) {
                f.outcome = outcome;
            }
        }
        cv.notify_all();
    }
}

pub(super) struct RollbackGuard(u64);

impl RollbackGuard {
    pub(super) fn new(account: impl Into<String>, key: impl Into<String>, msg_id: Option<String>, orig_turn: Option<Claim>, orig_cancel_gen: u64) -> Self {
        let (lock, _) = rollback_sync();
        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
        let id = st.0;
        st.0 = st.0.wrapping_add(1).max(1);
        st.1.push(SteerFlight {
            id,
            account: account.into(),
            key: key.into(),
            msg_id,
            orig_turn,
            orig_cancel_gen,
            rpc: None,
            reader_answered: false,
            outcome: FlightOutcome::Uncertain,
            recovery: None,
        });
        Self(id)
    }

    pub(super) fn handle(&self) -> RollbackHandle {
        RollbackHandle(self.0)
    }

    pub(super) fn attach_recovery(&self, turn: Claim, recovery: Arc<Mutex<HandoffRecovery>>) {
        let (lock, _) = rollback_sync();
        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(f) = st.1.iter_mut().find(|f| f.id == self.0) {
            f.recovery = Some((turn, recovery));
        }
    }

    pub(super) fn set_rpc(&self, ag: Arc<Agent>, req_id: u64) {
        let (lock, cv) = rollback_sync();
        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(f) = st.1.iter_mut().find(|f| f.id == self.0) {
            // If the stdout reader already accepted the reply or the writer already settled a
            // definitive outcome before `set_rpc` ran, keep it intact.
            if !f.reader_answered && f.outcome == FlightOutcome::Uncertain {
                f.rpc = Some((ag, req_id));
            }
        }
        cv.notify_all();
    }

    pub(super) fn mark_finishing(&self, outcome: FlightOutcome) {
        let (lock, _) = rollback_sync();
        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(f) = st.1.iter_mut().find(|f| f.id == self.0) {
            f.rpc = None;
            if f.outcome.should_replace(&outcome) {
                f.outcome = outcome;
            }
        }
    }
}

impl Drop for RollbackGuard {
    fn drop(&mut self) {
        let (lock, cv) = rollback_sync();
        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
        st.1.retain(|f| f.id != self.0);
        cv.notify_all();
    }
}

pub(super) fn has_pending_drain(pick: impl Fn(&str) -> bool) -> bool {
    let (lock, _) = rollback_sync();
    let st = lock.lock().unwrap_or_else(|e| e.into_inner());
    st.1.iter().any(|f| pick(&f.account) && f.needs_drain())
}

pub(super) fn wait_pending_rollbacks(timeout: Duration, pick: impl Fn(&str) -> bool) -> bool {
    let (lock, cv) = rollback_sync();
    let deadline = Instant::now() + timeout;
    let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
    loop {
        if !st.1.iter().any(|f| pick(&f.account) && f.needs_drain()) {
            return true;
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return false;
        }
        let wait = left.min(Duration::from_millis(10));
        let (next, _) = cv.wait_timeout(st, wait).unwrap_or_else(|e| e.into_inner());
        st = next;
    }
}

/// Durable fallback run by `handover::hand_over_with` under `TURN_SYNC` when
/// `wait_pending_rollbacks` times out before `exec`: applies EVERY pending flight's in-memory
/// disposition (`Delivered`, `PromptRequired`, `NotDelivered`, `Uncertain`) across `h.steering`
/// and `h.steer_recovery` FIRST, then persists each affected session once via a checked write to
/// `hosted.json`. Any failed write is recorded in `remember::UNFLUSHED_QUEUES` (with the full
/// `queue_write_for` snapshot) so `hand_over_with` carries it across `exec`.
pub(super) fn persist_timed_out_rollbacks(sync: &super::remember::SyncGuard, pick: impl Fn(&str) -> bool) {
    #[allow(clippy::type_complexity)]
    let pending: Vec<(String, Option<String>, FlightOutcome, Option<Claim>, u64, Option<(Claim, Arc<Mutex<HandoffRecovery>>)>)> = {
        let (lock, _) = rollback_sync();
        let st = lock.lock().unwrap_or_else(|e| e.into_inner());
        st.1.iter()
            .filter(|f| pick(&f.account) && f.needs_drain())
            .map(|f| (f.key.clone(), f.msg_id.clone(), f.outcome.clone(), f.orig_turn.clone(), f.orig_cancel_gen, f.recovery.clone()))
            .collect()
    };
    let mut keys_order: Vec<String> = Vec::new();
    let mut done_turns: HashMap<String, Option<i64>> = HashMap::new();
    let mut idle_priority_dispatch: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut delivered_user_sends: Vec<(String, HeldPrompt, i64)> = Vec::new();
    for (key, msg_id, outcome, orig_turn, orig_cancel_gen, recovery) in pending {
        eprintln!("codealong: handover rollback drain timed out for {key} ({outcome:?}); flushing durable queue state before exec.");
        if !done_turns.contains_key(&key) {
            keys_order.push(key.clone());
            done_turns.insert(key.clone(), None);
        }
        let mut st = state();
        if let Some(h) = st.sessions.get_mut(&key) {
            match outcome {
                FlightOutcome::Delivered(ref result) => {
                    if let Some(ref id) = msg_id {
                        flush_matching_steering(h, Some(id), None);
                    }
                    if let Some((ref new_turn, ref rec)) = recovery {
                        let (began, user_sent) = prompt::settle_timed_out_delivered_handoff(h, new_turn, rec, result.as_ref());
                        if let Some(began) = began {
                            done_turns.insert(key.clone(), Some(began));
                        }
                        if let Some((msg, at)) = user_sent {
                            delivered_user_sends.push((key.clone(), msg, at));
                        }
                    }
                }
                FlightOutcome::PromptRequired => {
                    if let Some(sc) = msg_id.as_ref().and_then(|id| h.steering.as_ref().filter(|sc| sc.msg.id == *id)) {
                        let msg = sc.msg.clone();
                        let before = sc.before_ids.clone();
                        let after = sc.after_ids.clone();
                        if !h.running || same_turn(&orig_turn, &h.turn) {
                            let committed = commit_priority_next(h, msg, &orig_turn, orig_cancel_gen);
                            if !h.running && h.cut_off.is_none() && matches!(committed, PriorityCommit::Committed) {
                                idle_priority_dispatch.insert(key.clone());
                            }
                        } else {
                            rollback_steer_claim(h, msg, &before, &after, &orig_turn, orig_cancel_gen, true);
                        }
                    }
                }
                FlightOutcome::NotDelivered => {
                    if let Some((ref new_turn, ref rec)) = recovery {
                        if let Some(began) = prompt::recover_timed_out_handoff(h, new_turn, rec, msg_id.as_deref()) {
                            done_turns.insert(key.clone(), Some(began));
                        }
                    } else if let Some(sc) = msg_id.as_ref().and_then(|id| h.steering.as_ref().filter(|sc| sc.msg.id == *id)) {
                        let msg = sc.msg.clone();
                        let before = sc.before_ids.clone();
                        let after = sc.after_ids.clone();
                        rollback_steer_claim(h, msg, &before, &after, &orig_turn, orig_cancel_gen, true);
                    }
                }
                FlightOutcome::Uncertain => {}
            }
        }
    }
    for key in keys_order {
        let done_turn_began = done_turns.get(&key).copied().flatten();
        let persisted = match done_turn_began {
            Some(began) => try_note_queue_and_turn_locked(sync, &key, Some((began, TurnMark::Done))),
            None => try_note_queue_locked(sync, &key),
        };
        if let Err(e) = persisted {
            eprintln!("codealong: couldn't persist timed-out steering recovery for {key} ({e:#}); carrying it in handover payload.");
        }
        let has_idle_runnable = state().sessions.get_mut(&key).is_some_and(|h| {
            let ok = !h.running && h.cut_off.is_none() && h.unflushed_pause.is_none() && super::handover::has_idle_work(h);
            if ok {
                h.dispatch_idle = true;
            }
            ok
        });
        if idle_priority_dispatch.contains(&key) || has_idle_runnable {
            super::remember::mark_idle_priority_dispatch_locked(sync, &key);
        }
    }
    for (key, msg, at) in delivered_user_sends {
        queue::notify_user_sent(&key, &msg, at);
    }
}

mod prompt;
mod recovery;
mod waited;

pub use waited::{steer_waited, turns as waited_turns, Waited, LONG_WAIT_MS};

pub(super) use prompt::{
    flush_steer_recovery, merge_snapshot_returned, notify_superseded, snapshot_has_returned, snapshot_recovery, snapshot_recovery_chain_returned, take_superseded_held, visit_recovery_chain,
    HandoffRecovery, SettledOutcome, SteerHandoff, SteerRecoverySnapshot, SupersededWait,
};
use prompt::{finish_prompt_steer, finish_prompt_steer_as, live_anchors, mark_recovery_superseded_by, prep_prompt_steer, prep_prompt_steer_direct, PromptSteerPrep, PromptSteerResult};
#[cfg(test)]
use prompt::{finish_prompt_steer_after_write, HandoffState, NewSteerOutcome, SteerSignal};

/// In-flight steered prompt owned by `steer_queued` on `Hosted::steering`.
/// While `!written`, `hosted.json` persistence (`queue_write_for`) keeps it in the durable queue
/// so a crash or concurrent save never drops it; before the RPC bytes are written to the adapter
/// pipe, `written` transitions to `true` and is durably persisted to `hosted.json` (moving the
/// user prompt out of runnable `queue` into rollback-safe `returned`) so a crash after injection
/// cannot replay it. Any later prompts drained by a concurrent Stop wait in `deferred_returned`
/// until this claim resolves so FIFO order is preserved using `after_ids`.
#[derive(Clone, Debug)]
pub(super) struct SteerClaim {
    pub(super) msg: HeldPrompt,
    pub(super) written: bool,
    pub(super) priority: bool,
    /// Set by `queue::enqueue_running` if a newer own-PR review for the same PR URL enters
    /// `h.queue` while this older review's steering RPC is in flight, so neither rollback nor
    /// `promptRequired` promotion can resurrect the stale review.
    pub(super) superseded: bool,
    /// Stable slot keys (`id` plus any PR review URL) that sat before/after `msg` when claimed,
    /// so Stop, recovery snapshots, and rollback merge `msg` back at its original relative position.
    pub(super) before_ids: Vec<String>,
    pub(super) after_ids: Vec<String>,
    pub(super) deferred_returned: Vec<QueuedMessage>,
}

impl SteerClaim {
    pub(super) fn new(msg: HeldPrompt, before_ids: Vec<String>, after_ids: Vec<String>) -> Self {
        Self { msg, written: false, priority: false, superseded: false, before_ids, after_ids, deferred_returned: Vec::new() }
    }

    pub(super) fn with_priority(mut self, priority: bool) -> Self {
        self.priority = priority;
        self
    }

    fn written(msg: HeldPrompt, before_ids: Vec<String>, after_ids: Vec<String>) -> Self {
        Self { msg, written: true, priority: false, superseded: false, before_ids, after_ids, deferred_returned: Vec::new() }
    }
}

/// Outcome of `steer_queued`: the user-facing status line and whether steering actually
/// interrupted a running step (`true` only on `injected`, so `stops::noted_if` doesn't record a
/// completed stop on `promptRequired`).
#[derive(Debug, PartialEq, Eq)]
pub struct Steered {
    pub message: String,
    pub interrupted: bool,
}

enum SteerOutcome {
    Injected,
    StartedNewTurn,
    PromptRequired,
    Failed,
}

enum SteerWire {
    Outcome(SteerOutcome, Option<RollbackGuard>),
    PreWriteAborted(Option<RollbackGuard>),
    Refused(anyhow::Error, Option<RollbackGuard>),
    Uncertain(anyhow::Error, Option<RollbackGuard>),
}

pub(super) fn same_turn(orig: &Option<Claim>, cur: &Option<Claim>) -> bool {
    match (orig, cur) {
        (Some(a), Some(b)) => a.is(b),
        (None, None) => true,
        _ => false,
    }
}

fn turn_stopped_or_failed(orig: &Option<Claim>, orig_cancel_gen: u64, h: &Hosted) -> bool {
    orig.as_ref().is_some_and(|c| c.is_cancelled() || c.stopped()) || h.cancel_gen != orig_cancel_gen || h.cancelling > 0 || h.error.is_some() || h.teardown.is_active()
}

/// Undoes a pending steering/priority claim on write failure: drops stale superseded reviews,
/// restores `msg` into `h.queue` at its original relative position whenever the turn was neither
/// stopped nor failed and either is still running or ended cleanly during server handover (leaving
/// `h.queue` for the replacement server), or flushes `msg` into `h.returned` in original order.
/// Only acts when `h.steering` still holds `msg.id` so a late error cannot clobber a newer steer.
/// Drains any remaining `priority_next`/`queue` items from the same stopped/cancelled turn into
/// `h.steering.deferred_returned` before flushing `msg` into `h.returned` with its saved anchors,
/// so an extension steering reply handled before `run_turn_loop` finishes draining preserves FIFO order.
/// Other agents' messages it drops are noted for their senders (`queue::unread`).
fn flush_stopped_steer(h: &mut Hosted, orig_turn: &Option<Claim>, msg: &HeldPrompt) {
    if same_turn(orig_turn, &h.turn) && (!h.priority_next.is_empty() || !h.queue.is_empty()) {
        let mut drained = std::mem::take(&mut h.priority_next);
        drained.append(&mut h.queue);
        h.queue_gen = h.queue_gen.wrapping_add(1);
        queue::unread::note(h, &drained, queue::unread::ended_of(h));
        if let Some(sc) = h.steering.as_mut() {
            queue::return_from(&mut sc.deferred_returned, drained);
        } else {
            queue::return_from(&mut h.returned, drained);
        }
    }
    flush_steering_returned(h, Some(msg));
}

/// Whether `h.steer_recovery` still holds a non-superseded prompt matching `id` that can still be
/// restored to `h.queue` if its steer RPC is refused (`options::reconcile_after_prompt_switch`).
pub(super) fn recovery_has_live_prompt(h: &Hosted, id: &str) -> bool {
    let Some((_, rec)) = &h.steer_recovery else { return false };
    let mut found = false;
    visit_recovery_chain(rec, |r| {
        if !r.superseded
            && (r.queued.as_ref().is_some_and(|(m, _, _)| m.id == id) || r.direct.as_ref().is_some_and(|m| m.id == id))
        {
            found = true;
        }
    });
    found
}

fn rollback_steer_claim(h: &mut Hosted, msg: HeldPrompt, before_ids: &[String], after_ids: &[String], orig_turn: &Option<Claim>, orig_cancel_gen: u64, handing_over: bool) {
    if !h.steering.as_ref().is_some_and(|sc| sc.msg.id == msg.id) {
        return;
    }
    let (live_before, live_after) = live_anchors(h, before_ids, after_ids);
    if h.steering.as_ref().is_some_and(|sc| sc.superseded) {
        flush_steering_returned(h, None);
    } else if !turn_stopped_or_failed(orig_turn, orig_cancel_gen, h) && (h.running || handing_over) {
        flush_steering_returned(h, None);
        queue::restore_relative(&mut h.queue, msg, &live_before, &live_after);
    } else {
        flush_stopped_steer(h, orig_turn, &msg);
    }
    h.queue_gen = h.queue_gen.wrapping_add(1);
    super::options::reconcile_after_prompt_switch(h);
}

/// Rolls back `msg` under `sync`, persists `hosted.json`, and marks idle handover dispatch when
/// the session is now idle with runnable work so a skipped adapter carries it across `exec`.
#[allow(clippy::too_many_arguments)]
fn rollback_and_note_idle_locked(
    sync: &super::remember::SyncGuard,
    account: &str,
    key: &str,
    msg: HeldPrompt,
    before_ids: &[String],
    after_ids: &[String],
    orig_turn: &Option<Claim>,
    orig_cancel_gen: u64,
) {
    let handing_over = super::handover::is_handing_over_account(account);
    let mark_idle = {
        let mut st = state();
        st.sessions.get_mut(key).is_some_and(|h| {
            rollback_steer_claim(h, msg, before_ids, after_ids, orig_turn, orig_cancel_gen, handing_over);
            let idle = !h.running && h.cut_off.is_none() && h.unflushed_pause.is_none() && super::handover::has_idle_work(h);
            if idle {
                h.dispatch_idle = true;
            }
            idle
        })
    };
    note_queue_locked(sync, key);
    if mark_idle {
        super::remember::mark_idle_priority_dispatch_locked(sync, key);
    }
}

enum PriorityCommit {
    Committed,
    Stopped(bool),
    Superseded,
}

fn commit_priority_next(h: &mut Hosted, msg: HeldPrompt, orig_turn: &Option<Claim>, orig_cancel_gen: u64) -> PriorityCommit {
    let out = if h.steering.as_ref().is_some_and(|sc| sc.superseded) {
        flush_steering_returned(h, None);
        h.queue_gen = h.queue_gen.wrapping_add(1);
        PriorityCommit::Superseded
    } else if turn_stopped_or_failed(orig_turn, orig_cancel_gen, h) {
        let returned = queue::is_user(&msg);
        flush_stopped_steer(h, orig_turn, &msg);
        h.queue_gen = h.queue_gen.wrapping_add(1);
        PriorityCommit::Stopped(returned)
    } else {
        flush_steering_returned(h, None);
        h.priority_next.push(msg);
        h.queue_gen = h.queue_gen.wrapping_add(1);
        PriorityCommit::Committed
    };
    super::options::reconcile_after_prompt_switch(h);
    out
}

fn steer_mode(ag: &Agent, require_prompt_required: bool) -> Option<SteerMode> {
    if ag.can("steer") && (!require_prompt_required || ag.can("steer_prompt_required")) {
        Some(SteerMode::Extension)
    } else if ag.can("steer_prompt") {
        Some(SteerMode::Prompt)
    } else {
        None
    }
}

/// Whether `ag` takes a message into the turn it's taking by `_session/steering`, starting none
/// of its own when that turn has ended (`steer_mode`).
pub(super) fn takes_into_turn(ag: &Agent) -> bool {
    steer_mode(ag, true) == Some(SteerMode::Extension)
}

pub(super) fn can_steer_hosted(h: &Hosted, ag: Option<&Agent>, require_prompt_required: bool) -> bool {
    let Some(mode) = ag.filter(|a| !a.client.is_closed()).and_then(|a| steer_mode(a, require_prompt_required)) else {
        return false;
    };
    let ready = match mode {
        SteerMode::Extension => true,
        SteerMode::Prompt => h.prompt_id.is_some(),
    };
    h.running
        && h.loaded
        && !h.teardown.is_active()
        && !h.adopting
        && h.cancelling == 0
        && h.permissions.is_empty()
        && h.steering.is_none()
        && h.superseded.is_none()
        && !h.turn.as_ref().is_some_and(Claim::is_cancelled)
        && ready
}

/// Whether the hosted session `key` is in a running turn whose ACP adapter supports safe mid-turn
/// steering (`_session/steering` with `idleBehavior: "promptRequired"` or `agy acp`'s concurrent
/// `session/prompt`).
pub fn can_steer(key: &str) -> bool {
    let st = state();
    st.sessions.get(key).is_some_and(|h| can_steer_hosted(h, st.agents.get(&h.account).map(AsRef::as_ref), true))
}

fn persist_after_delivery(key: &str) -> Option<String> {
    match try_note_queue(key).or_else(|_| try_note_queue(key)) {
        Ok(()) => None,
        Err(e) => {
            eprintln!("codealong: steered prompt for {key} delivered, but couldn't update hosted.json: {e:#}");
            Some(format!("{e}"))
        }
    }
}

/// Merges `deferred` (and an optional unsent/uncertain user `msg`, placed ahead of the first
/// surviving item in `after_ids` (searching `target` first when `deferred` was already flushed to
/// `h.returned` before rejection), else after the last surviving item in `before_ids`, else at `0`
/// (or at the back of `target` when `deferred` is empty) so prompts enqueued while `msg` was in
/// flight stay behind it, without duplicates.
pub(super) fn merge_steering_returned(
    target: &mut Vec<QueuedMessage>,
    msg: Option<&HeldPrompt>,
    before_ids: &[String],
    after_ids: &[String],
    deferred: &[QueuedMessage],
) {
    let mut batch: Vec<QueuedMessage> = deferred.iter().filter(|d| !target.iter().any(|r| r.id == d.id)).cloned().collect();
    if let Some(m) = msg.filter(|m| queue::is_user(m)) {
        if !target.iter().any(|r| r.id == m.id) && !batch.iter().any(|r| r.id == m.id) {
            if let Some(pos) = target.iter().position(|r| after_ids.iter().any(|id| id == &r.id)) {
                target.insert(pos, m.to_wire());
            } else if batch.is_empty() {
                if let Some(pos) = target.iter().rposition(|r| before_ids.iter().any(|id| id == &r.id)).map(|i| i + 1) {
                    target.insert(pos, m.to_wire());
                } else {
                    target.push(m.to_wire());
                }
            } else {
                let pos = batch
                    .iter()
                    .position(|d| after_ids.iter().any(|id| id == &d.id))
                    .or_else(|| batch.iter().rposition(|d| before_ids.iter().any(|id| id == &d.id)).map(|i| i + 1))
                    .unwrap_or(0);
                batch.insert(pos, m.to_wire());
            }
        }
    }
    target.append(&mut batch);
}

/// Clears `h.steering` and flushes any `deferred_returned` prompts into `h.returned`, placing
/// `returned_user` (if the steered prompt itself was not delivered and is user-authored) at its
/// original relative position among the deferred entries. One that's another agent's is dropped
/// as one that waited is (`queue::unread`).
pub(super) fn flush_steering_returned(h: &mut Hosted, returned_user: Option<&HeldPrompt>) {
    queue::unread::note(h, returned_user, queue::unread::ended_of(h));
    let (before_ids, after_ids, deferred) = h.steering.take().map(|sc| (sc.before_ids, sc.after_ids, sc.deferred_returned)).unwrap_or_default();
    merge_steering_returned(&mut h.returned, returned_user, &before_ids, &after_ids, &deferred);
}

/// Flushes `h.steering` only when it still holds the claim with ID `steer_id`, so a delayed
/// timeout or adapter-exit waiter never clears a newer turn's steering claim.
pub(super) fn flush_matching_steering(h: &mut Hosted, steer_id: Option<&str>, returned_user: Option<&HeldPrompt>) -> bool {
    let matches = steer_id.is_some_and(|id| h.steering.as_ref().is_some_and(|sc| sc.msg.id == id));
    if matches {
        flush_steering_returned(h, returned_user);
    }
    matches
}

#[allow(clippy::too_many_arguments)]
fn send_steer_guarded(
    ag: &Arc<Agent>,
    key: &str,
    session_id: &str,
    text: &str,
    orig_turn: &Option<Claim>,
    orig_prompt_id: Option<u64>,
    orig_cancel_gen: u64,
    steer_id: Option<&str>,
    use_prompt_required: bool,
    timeout: Duration,
    images: &Path,
    files: &Path,
    guard: Option<RollbackGuard>,
) -> SteerWire {
    send_steer_guarded_if(ag, key, session_id, text, orig_turn, orig_prompt_id, orig_cancel_gen, steer_id, use_prompt_required, timeout, images, files, guard, None)
}

/// `text` as the blocks that go into the turn session `key` is taking, with what its harness has
/// its agent told after a message that isn't yours (`Acp::said_going_in`). Your words that Codealong
/// carries (said out loud, or passed on) are yours: after a "stop" of yours, it mustn't hear that you
/// turned nothing down and to carry on.
fn prompt_going_in(key: &str, text: &str, can_image: bool, images: &Path, files: &Path) -> Value {
    let mut prompt = prompt_blocks_in(text, can_image, images, files);
    let said = || super::slot::above().acp(crate::config::harness_named(key.split(':').next()?)?)?.said_going_in();
    let yours = queue::is_user_prompt(text) || crate::glance::users_own(text);
    if let Some(said) = (!yours).then(said).flatten() {
        if let Some(blocks) = prompt.as_array_mut() {
            blocks.push(json!({ "type": "text", "text": said }));
        }
    }
    prompt
}

#[allow(clippy::too_many_arguments)]
fn send_steer_guarded_if(
    ag: &Arc<Agent>,
    key: &str,
    session_id: &str,
    text: &str,
    orig_turn: &Option<Claim>,
    orig_prompt_id: Option<u64>,
    orig_cancel_gen: u64,
    steer_id: Option<&str>,
    use_prompt_required: bool,
    timeout: Duration,
    images: &Path,
    files: &Path,
    guard: Option<RollbackGuard>,
    pre_write: Option<&dyn Fn() -> bool>,
) -> SteerWire {
    let prompt = prompt_going_in(key, text, ag.can("image"), images, files);
    let params = if use_prompt_required {
        json!({
            "sessionId": session_id,
            "prompt": prompt,
            "_meta": { "steering": { "idleBehavior": "promptRequired" } }
        })
    } else {
        json!({
            "sessionId": session_id,
            "prompt": prompt,
        })
    };
    let deadline = Instant::now() + timeout;
    let wanted = || {
        if HANDING_OVER.load(Ordering::SeqCst) {
            return false;
        }
        if !pre_write.is_none_or(|f| f()) {
            return false;
        }
        if let Some(pid) = orig_prompt_id {
            if !ag.client.pending_ids().contains(&pid) {
                return false;
            }
        }
        let mut st = state();
        let Some(h) = st.sessions.get_mut(key) else { return false };
        let claim_ok = match steer_id {
            Some(id) => h.steering.as_ref().is_some_and(|s| s.msg.id == id && s.written && !s.superseded),
            None => h.steering.is_none(),
        };
        let ok = h.running
            && h.loaded
            && !h.teardown.is_active()
            && !h.adopting
            && h.cancelling == 0
            && h.cancel_gen == orig_cancel_gen
            && h.permissions.is_empty()
            && same_turn(orig_turn, &h.turn)
            && h.prompt_id == orig_prompt_id
            && !h.turn.as_ref().is_some_and(Claim::is_cancelled)
            && claim_ok;
        if ok {
            h.close_after_turn = false;
            h.turn_author = None;
        }
        ok
    };
    let started = if let Some(handle) = guard.as_ref().map(RollbackGuard::handle) {
        ag.client.try_start_request_if_watched(
            "_session/steering",
            params,
            Some(deadline),
            Box::new(move |ans| {
                let outcome = match ans {
                    Ok(v) => match v.get("outcome").and_then(Value::as_str) {
                        Some("injected" | "startedNewTurn") => FlightOutcome::Delivered(None),
                        Some("promptRequired") => FlightOutcome::PromptRequired,
                        _ => FlightOutcome::NotDelivered,
                    },
                    Err(rpc::Failure::Refused(_)) => FlightOutcome::NotDelivered,
                    Err(_) => FlightOutcome::Uncertain,
                };
                handle.on_reader_answer(outcome);
            }),
            wanted,
        )
    } else {
        ag.client.try_start_request_if("_session/steering", params, Some(deadline), wanted)
    };
    let (req_id, rx) = match started {
        None => {
            if let Some(g) = guard.as_ref() {
                g.mark_finishing(FlightOutcome::NotDelivered);
            }
            return SteerWire::PreWriteAborted(guard);
        }
        Some(Ok((req_id, rx))) => {
            if let Some(g) = guard.as_ref() {
                g.set_rpc(ag.clone(), req_id);
            }
            (req_id, rx)
        }
        Some(Err((e, wrote_any))) => {
            if let Some(g) = guard.as_ref() {
                g.mark_finishing(if wrote_any { FlightOutcome::Uncertain } else { FlightOutcome::NotDelivered });
            }
            let err = ag.failure("_session/steering", e);
            return if wrote_any { SteerWire::Uncertain(err, guard) } else { SteerWire::Refused(err, guard) };
        }
    };
    match ag.client.finish_request(req_id, rx, Some(deadline)) {
        Ok(answer) => {
            let outcome = match answer.get("outcome").and_then(Value::as_str) {
                Some("injected") => SteerOutcome::Injected,
                Some("startedNewTurn") => SteerOutcome::StartedNewTurn,
                Some("promptRequired") => SteerOutcome::PromptRequired,
                _ => SteerOutcome::Failed,
            };
            let flight_outcome = match outcome {
                SteerOutcome::Injected | SteerOutcome::StartedNewTurn => FlightOutcome::Delivered(None),
                SteerOutcome::PromptRequired => FlightOutcome::PromptRequired,
                SteerOutcome::Failed => FlightOutcome::NotDelivered,
            };
            if let Some(g) = guard.as_ref() {
                g.mark_finishing(flight_outcome);
            }
            SteerWire::Outcome(outcome, guard)
        }
        Err(rpc::Failure::Refused(v)) => {
            if let Some(g) = guard.as_ref() {
                g.mark_finishing(FlightOutcome::NotDelivered);
            }
            SteerWire::Refused(ag.failure("_session/steering", rpc::Failure::Refused(v)), guard)
        }
        Err(e) => {
            if let Some(g) = guard.as_ref() {
                g.mark_finishing(FlightOutcome::Uncertain);
            }
            SteerWire::Uncertain(ag.failure("_session/steering", e), guard)
        }
    }
}

fn steer_direct(key: &str, text: &str, author: Option<QueueAuthor>, require_prompt_required: bool, timeout: Duration, images: &Path, files: &Path) -> Result<Option<crate::send::Sent>> {
    steer_direct_if(key, text, author, require_prompt_required, timeout, images, files, None)
}

#[allow(clippy::too_many_arguments)]
fn steer_direct_if(
    key: &str,
    text: &str,
    author: Option<QueueAuthor>,
    require_prompt_required: bool,
    timeout: Duration,
    images: &Path,
    files: &Path,
    pre_write: Option<&dyn Fn() -> bool>,
) -> Result<Option<crate::send::Sent>> {
    check_not_handing_over()?;
    enum Ready {
        Extension(AgentLease, String, Option<Claim>, Option<u64>, u64, bool),
        Prompt(PromptSteerPrep),
    }
    let ready = {
        let _sync = lock_turn_sync();
        let mut st = state();
        if HANDING_OVER.load(Ordering::SeqCst) {
            bail!("Codealong is updating its server.");
        }
        let Some(account) = st.sessions.get(key).map(|h| h.account.clone()) else { return Ok(None) };
        let ag = st.agents.get(&account).cloned();
        let Some(h) = st.sessions.get_mut(key) else { return Ok(None) };
        if author == Some(QueueAuthor::Agent) && !h.permissions.is_empty() {
            return Err(crate::send::WaitsOnItsUser { to: key.to_string(), title: String::new(), agent: true }.into());
        }
        // What Codealong puts in by itself (a PR's news that waited long for the turn, nudges.rs)
        // goes after a model or effort you picked for after the turn, as what waited in the queue
        // does (`waited::switch_waits`); your own Send now goes in at once.
        if !can_steer_hosted(h, ag.as_deref(), require_prompt_required) || (author == Some(QueueAuthor::Codealong) && waited::switch_waits(h)) {
            return Ok(None);
        }
        let ag = ag.unwrap();
        match steer_mode(&ag, require_prompt_required) {
            Some(SteerMode::Extension) => {
                let use_pr = ag.can("steer_prompt_required");
                Ready::Extension(ag.lease(), h.id.clone(), h.turn.clone(), h.prompt_id, h.cancel_gen, use_pr)
            }
            Some(SteerMode::Prompt) => {
                let Some(prep) = prep_prompt_steer_direct(h, ag.lease(), queue::make_as(text.to_string(), author)) else { return Ok(None) };
                Ready::Prompt(prep)
            }
            None => return Ok(None),
        }
    };
    match ready {
        Ready::Extension(ag, id, orig_turn, orig_prompt_id, orig_cancel_gen, use_prompt_required) => {
            let account = ag.account.clone();
            let wire = send_steer_guarded_if(&ag.0, key, &id, text, &orig_turn, orig_prompt_id, orig_cancel_gen, None, use_prompt_required, timeout, images, files, None, pre_write);
            if matches!(wire, SteerWire::Outcome(SteerOutcome::StartedNewTurn, _)) {
                set(key, mark_autonomous);
            }
            drop(ag);
            retire_if_stale(&account);
            match wire {
                SteerWire::Outcome(SteerOutcome::Injected, _) => Ok(Some(crate::send::sent("Sent into the turn it's taking.".into()))),
                SteerWire::Outcome(SteerOutcome::StartedNewTurn, _) => Ok(Some(crate::send::sent("Sent: its turn had just ended, so it starts another with it.".into()))),
                SteerWire::Outcome(SteerOutcome::PromptRequired | SteerOutcome::Failed, _) | SteerWire::PreWriteAborted(_) => {
                    if require_prompt_required && state().sessions.get(key).is_some_and(|h| turn_stopped_or_failed(&orig_turn, orig_cancel_gen, h)) {
                        bail!("Its turn was stopped, so nothing was sent.");
                    }
                    Ok(None)
                }
                SteerWire::Refused(e, _) => Err(e),
                SteerWire::Uncertain(e, _) => Ok(Some(crate::send::Sent {
                    uncertain: true,
                    ..crate::send::sent(format!("Couldn't confirm Send now ({e:#}): it may have already reached the agent, so look there before sending it again."))
                })),
            }
        }
        Ready::Prompt(prep) => match finish_prompt_steer_as(key, text, author, prep, None, timeout, images, files, pre_write)? {
            PromptSteerResult::Steered(s) => Ok(Some(crate::send::sent(s.message))),
            PromptSteerResult::FallbackToSend => Ok(None),
            PromptSteerResult::Uncertain(msg) => Ok(Some(crate::send::Sent { uncertain: true, ..crate::send::sent(msg) })),
        },
    }
}

/// Puts `text` into the turn the session `key` is taking, and says how that went; None when it
/// isn't taking one, its agent doesn't take that, or the agent couldn't, for the caller to send
/// it as its next prompt instead. Used for Codex aside answers (`actions/aside.rs`), which accept
/// `startedNewTurn` too.
pub fn steer(key: &str, text: &str) -> Result<Option<String>> {
    Ok(steer_aside(key, text)?.map(|s| s.message))
}

/// Like `steer`, returning the full `Sent` so callers (hosted Codex async aside answers) preserve
/// `Sent::uncertain` and its original warning message on post-write timeouts instead of reporting
/// confirmed delivery.
pub fn steer_aside(key: &str, text: &str) -> Result<Option<crate::send::Sent>> {
    steer_direct(key, text, None, false, REQUEST_TIMEOUT, &crate::attachments::images_dir(), &crate::attachments::files_dir())
}

/// Like `steer_aside`, also running `pre_write` right before the RPC wire write (after attachment
/// preparation and under the RPC writer lock) so an async aside question replaced mid-turn aborts
/// cleanly before any bytes go on the pipe. `pre_write` must not acquire `acp::state()`.
pub fn steer_aside_if(key: &str, text: &str, pre_write: &dyn Fn() -> bool) -> Result<Option<crate::send::Sent>> {
    steer_direct_if(key, text, None, false, REQUEST_TIMEOUT, &crate::attachments::images_dir(), &crate::attachments::files_dir(), Some(pre_write))
}

/// Puts `text` into the turn a hosted session is taking (Send now from the reply box, `send.rs`),
/// only when its ACP adapter honors `idleBehavior: "promptRequired"` so it cannot start an
/// untracked detached turn over queued follow-ups. Returns `Sent { uncertain: true }` on post-write
/// timeout so the reply box does not restore the draft for duplicate retry, and errors instead of
/// falling through if the running turn was stopped while steering was in flight.
pub fn steer_now(key: &str, text: &str, author: Option<QueueAuthor>) -> Result<Option<crate::send::Sent>> {
    steer_direct(key, text, author, true, REQUEST_TIMEOUT, &crate::attachments::images_dir(), &crate::attachments::files_dir())
}

/// What's sent to the hosted session `s` goes into the turn it's taking (`steer_now`) when you
/// asked for that with Send now (`now`), or when its adapter holds the turn open only for agents
/// it left running in the background (`take_held_turn`); None otherwise, or when it couldn't,
/// for the caller to send it after the turn.
pub fn steer_into(s: &crate::model::Session, text: &str, author: Option<QueueAuthor>, now: bool) -> Result<Option<crate::send::Sent>> {
    let held = !now && take_held_turn(s);
    if !now && !held {
        return Ok(None);
    }
    match steer_now(&s.key, text, author) {
        // A held turn was over by all it showed: the message went as the next one does.
        Ok(sent) => Ok(sent.map(|sent| if held && !sent.uncertain { crate::send::Sent { message: "Sent.".into(), ..sent } } else { sent })),
        // Nothing went in (the adapter refused it, as it does a command during the hold, or the
        // turn stopped meanwhile): unasked for, it goes as any send would.
        Err(_) if held => Ok(None),
        Err(e) => Err(e),
    }
}

/// Whether the hosted session `s` has ended its turn by its records, leaving agents it started
/// in the background running (`Session::agents`), while its adapter still holds that turn's
/// `session/prompt` open for them (claude-agent-acp's `Turn.deferredSettle`, `.claude/rules/acp.md`).
/// Queued behind that turn, a message would wait until they all end, though nothing of the
/// agent's own runs, where a terminal session takes it at once; steered into the held turn, the
/// adapter goes on with it. Not while messages already wait in the queue (they go first) or a
/// model or effort you picked waits for the turn's end (the message goes after it). When it is,
/// the reply the turn streamed last, which is in the records, is let go, so the next one streams
/// on its own rather than run on from it (`on_update` appends until a tool call).
fn take_held_turn(s: &crate::model::Session) -> bool {
    if !s.hosted || s.agents.is_empty() {
        return false;
    }
    {
        let mut st = state();
        let Some(h) = st.sessions.get_mut(&s.key).filter(|h| takes_a_message(h)) else { return false };
        h.text.clear();
        h.tool = None;
    }
    notify(Change::Stream(super::Stream { key: s.key.clone(), text: String::new(), tool: None }));
    true
}

/// Whether a message goes into the hosted session's held turn rather than after it
/// (`take_held_turn`).
fn takes_a_message(h: &Hosted) -> bool {
    h.running && h.queue.is_empty() && h.pending_model.is_none() && h.pending_effort.is_none()
}

/// Whether the session `s` is one Codealong runs that's in a turn (`in_turn`), so what's sent to
/// it would wait for that turn's end: not one whose turn is over by its records and only held
/// open for the agents it left running, which takes a message now (`steer_into`).
pub fn taking_turn(s: &crate::model::Session) -> bool {
    state().sessions.get(&s.key).is_some_and(|h| !h.permissions.is_empty() || (h.running && (s.agents.is_empty() || !takes_a_message(h))))
}

/// `taking_turn`, or its agent has begun a turn by itself, as it does when a command it left
/// running ends: the adapter may say so before the records do (`Hosted::autonomous_busy`). The
/// board clears that as it next reads them, so it's for a last look before something is sent.
pub fn begun_a_turn(s: &crate::model::Session) -> bool {
    taking_turn(s) || state().sessions.get(&s.key).is_some_and(|h| h.autonomous_busy)
}

/// How the messages that waited for each hosted session's turn go into it while its adapter
/// holds it open for its background agents (`steer_held_queues`), by session key.
static HELD_STEERS: OnceLock<Mutex<HashMap<String, HeldSteer>>> = OnceLock::new();

#[derive(Default)]
struct HeldSteer {
    /// When the last one went in: the next waits for the records to say a turn ended since
    /// (`Session::turn_ended`), whoever's message began it, so it goes after that one's reply
    /// rather than with it.
    at: i64,
    /// One is on its way.
    in_flight: bool,
    /// One the adapter wouldn't take into the held turn, which waits for the turn's end as before.
    refused: Option<String>,
}

fn held_steers() -> std::sync::MutexGuard<'static, HashMap<String, HeldSteer>> {
    HELD_STEERS.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// What came of putting a message that waited into a held turn (`steer_held_head`).
#[derive(Debug, PartialEq)]
pub(super) enum HeldSteered {
    /// It went in, or nothing was due after all.
    Went,
    /// The adapter wouldn't take it (`id`), and it's back at the head of the queue.
    Refused(String),
    /// It left the queue, but whether it reached the agent isn't known: said as a notice.
    Unknown(String),
}

/// Puts the first message waiting for each hosted session's turn into it where its adapter holds
/// that turn open only for agents it left running in the background, as a message sent then goes
/// in (`steer_into`): one at a time, each after the last one's reply. Runs on each board
/// (serve.rs), the steers on threads of their own, each telling `report` how it went: an error
/// only when a message left the queue without its delivery being known.
pub fn steer_held_queues(board: &crate::model::Board, report: impl Fn(std::result::Result<(), String>) + Clone + Send + 'static) {
    for (key, title) in held_queues_due(board) {
        let (done, report) = (key.clone(), report.clone());
        let account = |name: &str| crate::config::current().ok()?.accounts.iter().find(|a| a.name == name).cloned();
        crate::throttle::background("acp-held-queue", move || steer_held_head(&key, account), move |went| {
            if let Some(e) = held_steers().get_mut(&done) {
                e.in_flight = false;
                if let Some(HeldSteered::Refused(id)) = &went {
                    e.refused = Some(id.clone());
                }
            }
            match went {
                Some(HeldSteered::Went) => report(Ok(())),
                Some(HeldSteered::Unknown(why)) => {
                    eprintln!("codealong: a message held for {done}'s turn left the queue without an answer: {why}");
                    report(Err(unconfirmed(&title)));
                }
                _ => {}
            }
        });
    }
}

/// What's said of a message that waited and left the queue without its delivery being known.
pub(super) fn unconfirmed(title: &str) -> String {
    format!("A message that waited for “{title}” went into its turn, but no answer came to say it got there. Look in its conversation before sending it again.")
}

/// The hosted sessions on `board` (with their titles) whose turn, ended by its records with
/// agents left running (`Session::agents`), has messages waiting for it that one can go in from
/// now, each marked as on its way; it forgets the sessions no longer so. Whether that turn ended
/// on an error isn't looked at, where a turn ending on one otherwise sends nothing that waited
/// (`return_on_error`): its records say so of an API error or a usage limit
/// (claude/session.rs), but not of a refusal or the token limit (`.claude/rules/acp.md`).
fn held_queues_due(board: &crate::model::Board) -> Vec<(String, String)> {
    let held: Vec<&crate::model::Session> = board.lanes.iter().flat_map(|l| &l.sessions).filter(|s| s.hosted && !s.agents.is_empty() && !s.queued.is_empty()).collect();
    let ready: Vec<&crate::model::Session> = {
        let st = state();
        held.iter().copied().filter(|s| st.sessions.get(&s.key).is_some_and(takes_held_steer)).collect()
    };
    let mut steers = held_steers();
    steers.retain(|k, _| held.iter().any(|s| &s.key == k));
    let mut due = Vec::new();
    for s in ready {
        let e = steers.entry(s.key.clone()).or_default();
        if !e.in_flight && s.turn_ended.unwrap_or(0) >= e.at && e.refused.as_deref() != s.queued.first().map(|m| m.id.as_str()) {
            e.in_flight = true;
            due.push((s.key.clone(), s.title.clone()));
        }
    }
    due
}

/// Whether a hosted session's held turn can take a message that waited for it now: it's running,
/// no model or effort you picked waits for its end (the messages go after it), and nothing is
/// asked of you or already on its way in.
fn takes_held_steer(h: &Hosted) -> bool {
    h.running && h.pending_model.is_none() && h.pending_effort.is_none() && h.permissions.is_empty() && h.steering.is_none()
}

/// Puts the first message waiting for the hosted session `key`'s held turn into it, as Send now
/// does (`steer_queued`) on its `account`, once the reply the turn streamed last is let go
/// (`take_held_turn`).
fn steer_held_head(key: &str, account: impl Fn(&str) -> Option<AccountCfg>) -> HeldSteered {
    let Some((name, id)) = (|| {
        let mut st = state();
        let h = st.sessions.get_mut(key).filter(|h| takes_held_steer(h))?;
        let id = h.queue.first()?.id.clone();
        h.text.clear();
        h.tool = None;
        Some((h.account.clone(), id))
    })() else { return HeldSteered::Went };
    notify(Change::Stream(super::Stream { key: key.to_string(), text: String::new(), tool: None }));
    let Some(a) = account(&name) else { return HeldSteered::Went };
    if let Some(e) = held_steers().get_mut(key) {
        e.at = crate::util::now_ms();
    }
    steer_waiting(&a, key, id, Unsteered::GoesNext)
}

/// Puts the message `id` that waits for the hosted session `key` into the turn it's taking, as
/// Send now does (`steer_queued`), one the turn won't take as it ends going where `unsteered`
/// says, and says what came of it.
pub(super) fn steer_waiting(a: &AccountCfg, key: &str, id: String, unsteered: Unsteered) -> HeldSteered {
    let result = steer_queued_with(a, key, &id, None, REQUEST_TIMEOUT, &crate::attachments::images_dir(), &crate::attachments::files_dir(), unsteered);
    held_steered(result.map(|_| ()), state().sessions.get(key).is_some_and(|h| h.queue.iter().any(|m| m.id == id)), id)
}

/// Where a queued message goes that the running turn won't take (its agent answers
/// `promptRequired`: the turn is settling, or codex-acp's compact or review turn takes no steer).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Unsteered {
    /// Next, alone and before the rest of the queue: Send now, which you asked for.
    GoesNext,
    /// Back in its place in the queue, for the turn's end: a message put in by itself after it
    /// waited (`steer/waited.rs`), which mustn't go ahead of your queued replies, nor out of the
    /// batch Codealong's messages go in at a turn's end.
    StaysInPlace,
}

/// What came of steering the message `id` that waited (`result`): one that failed and is still
/// in the queue (`queued`) was refused and put back; one that failed and isn't left it without
/// its delivery known, as a timeout after it was written does.
fn held_steered(result: Result<()>, queued: bool, id: String) -> HeldSteered {
    match result {
        Ok(()) => HeldSteered::Went,
        Err(_) if queued => HeldSteered::Refused(id),
        Err(e) => HeldSteered::Unknown(format!("{e:#}")),
    }
}

/// Sends a message Codealong holds in `Hosted::queue` (`id`) into the running turn now via
/// `_session/steering`, leaving any other queued messages waiting in order.
pub fn steer_queued(a: &AccountCfg, key: &str, id: &str, fallback: Option<&Path>) -> Result<Steered> {
    steer_queued_with(a, key, id, fallback, REQUEST_TIMEOUT, &crate::attachments::images_dir(), &crate::attachments::files_dir(), Unsteered::GoesNext)
}

#[allow(clippy::too_many_arguments)]
fn steer_queued_with(a: &AccountCfg, key: &str, id: &str, fallback: Option<&Path>, timeout: Duration, images: &Path, files: &Path, unsteered: Unsteered) -> Result<Steered> {
    let in_place = unsteered == Unsteered::StaysInPlace;
    check_not_handing_over()?;
    enum Ready {
        Extension {
            ag: AgentLease,
            session_id: String,
            msg: HeldPrompt,
            before_ids: Vec<String>,
            after_ids: Vec<String>,
            orig_turn: Option<Claim>,
            orig_prompt_id: Option<u64>,
            orig_cancel_gen: u64,
            guard: RollbackGuard,
        },
        Prompt { prep: PromptSteerPrep, msg: HeldPrompt, before_ids: Vec<String>, after_ids: Vec<String> },
        PriorityNext,
    }
    let ready = {
        let sync = lock_turn_sync();
        enum Claimed {
            Extension {
                ag: Arc<Agent>,
                session_id: String,
                msg: HeldPrompt,
                before_ids: Vec<String>,
                after_ids: Vec<String>,
                orig_turn: Option<Claim>,
                orig_prompt_id: Option<u64>,
                orig_cancel_gen: u64,
                write: Option<super::remember::QueueWrite>,
            },
            Prompt { prep: PromptSteerPrep, msg: HeldPrompt, before_ids: Vec<String>, after_ids: Vec<String> },
            PriorityNext {
                account: String,
                msg: HeldPrompt,
                before_ids: Vec<String>,
                after_ids: Vec<String>,
                orig_turn: Option<Claim>,
                orig_cancel_gen: u64,
                write: Option<super::remember::QueueWrite>,
            },
        }
        let claimed = {
            let mut st = state();
            if HANDING_OVER.load(Ordering::SeqCst) {
                bail!("Codealong is updating its server.");
            }
            let account = st.sessions.get(key).ok_or_else(|| anyhow!("Codealong doesn't run that session."))?.account.clone();
            let ag = st.agents.get(&account).cloned();
            let h = st.sessions.get_mut(key).ok_or_else(|| anyhow!("Codealong doesn't run that session."))?;
            if h.teardown.is_active() {
                bail!("It's being archived.");
            }
            if h.steering.is_some() || h.superseded.is_some() {
                bail!("Another message is already being sent now.");
            }
            let Some(pos) = h.queue.iter().position(|m| m.id == id) else {
                bail!("Codealong doesn't hold that message any more: its turn has already started.");
            };
            if !h.running {
                bail!("Its turn has already ended, so it takes what's held next.");
            }
            if !h.loaded || h.adopting {
                bail!("It's still being picked up in Codealong: try again in a moment.");
            }
            if h.cancelling > 0 || h.turn.as_ref().is_some_and(Claim::is_cancelled) {
                bail!("Its turn is already stopping.");
            }
            if !h.permissions.is_empty() {
                bail!("It's waiting on you: answer it first.");
            }
            let Some((ag, mode)) = ag.filter(|ag| !ag.client.is_closed()).and_then(|ag| steer_mode(&ag, true).map(|m| (ag, m))) else {
                bail!("This agent doesn't take messages into a running turn.");
            };
            let mut before_ids: Vec<String> = Vec::with_capacity(h.priority_next.len() + pos + 1);
            if let Some(sp) = &h.starting_prompt {
                before_ids.push(sp.msg.id.clone());
            }
            before_ids.extend(h.priority_next.iter().map(|m| m.id.clone()));
            before_ids.extend(h.queue[..pos].iter().map(|m| m.id.clone()));
            let after_ids: Vec<String> = h.queue[pos + 1..].iter().map(|m| m.id.clone()).collect();
            match mode {
                SteerMode::Extension => {
                    let msg = h.queue.remove(pos);
                    h.queue_gen = h.queue_gen.wrapping_add(1);
                    h.close_after_turn = false;
                    // Mark `written = true` and persist `hosted.json` BEFORE writing `_session/steering`
                    // so a crash after injection cannot replay the prompt from runnable `queue` while
                    // keeping user text recoverable in `returned`.
                    h.steering = Some(SteerClaim::written(msg.clone(), before_ids.clone(), after_ids.clone()));
                    let write = queue_write_for(key, h, None, None);
                    Claimed::Extension { ag, session_id: h.id.clone(), msg, before_ids, after_ids, orig_turn: h.turn.clone(), orig_prompt_id: h.prompt_id, orig_cancel_gen: h.cancel_gen, write }
                }
                SteerMode::Prompt => {
                    if h.prompt_id.is_none() {
                        if in_place {
                            bail!("Its turn is ending, so it goes in its place at the turn's end.");
                        } else if h.turn.as_ref().is_some_and(Claim::is_sent) {
                            let msg = h.queue.remove(pos);
                            h.queue_gen = h.queue_gen.wrapping_add(1);
                            h.close_after_turn = false;
                            // Keep `h.steering` visible to handover until `write_queue` finishes;
                            // commit to `h.priority_next` only after disk persistence succeeds.
                            h.steering = Some(SteerClaim::new(msg.clone(), before_ids.clone(), after_ids.clone()));
                            let mut next_priority = h.priority_next.clone();
                            next_priority.push(msg.clone());
                            let write = queue_write_for_opts(key, h, None, Some(&next_priority), None, true);
                            Claimed::PriorityNext { account, msg, before_ids, after_ids, orig_turn: h.turn.clone(), orig_cancel_gen: h.cancel_gen, write }
                        } else {
                            bail!("Its turn is still starting: try again in a moment.");
                        }
                    } else {
                        let prep = prep_prompt_steer(h, ag.lease()).ok_or_else(|| anyhow!("Its turn is still starting: try again in a moment."))?;
                        let msg = h.queue.remove(pos);
                        prep.recovery.lock().unwrap_or_else(|e| e.into_inner()).steer_id = Some(msg.id.clone());
                        mark_recovery_superseded_by(prep.prev_steer_recovery.as_ref(), &msg);
                        h.queue_gen = h.queue_gen.wrapping_add(1);
                        h.steering = Some(SteerClaim::new(msg.clone(), before_ids.clone(), after_ids.clone()));
                        Claimed::Prompt { prep, msg, before_ids, after_ids }
                    }
                }
            }
        };
        match claimed {
            Claimed::PriorityNext { account, msg, before_ids, after_ids, orig_turn, orig_cancel_gen, write } => {
                let rollback_guard = RollbackGuard::new(&account, key, Some(msg.id.clone()), orig_turn.clone(), orig_cancel_gen);
                if let Err(e) = write_queue_opt(&sync, key, write.as_ref()) {
                    rollback_guard.mark_finishing(FlightOutcome::NotDelivered);
                    rollback_and_note_idle_locked(&sync, &account, key, msg, &before_ids, &after_ids, &orig_turn, orig_cancel_gen);
                    drop(sync);
                    drop(rollback_guard);
                    notify(Change::Board);
                    bail!("Couldn't save queue state before sending: {e:#}");
                }
                let outcome = {
                    let mut st = state();
                    st.sessions.get_mut(key).map_or(PriorityCommit::Committed, |h| commit_priority_next(h, msg, &orig_turn, orig_cancel_gen))
                };
                match outcome {
                    PriorityCommit::Committed => Ready::PriorityNext,
                    PriorityCommit::Superseded => {
                        note_queue_locked(&sync, key);
                        drop(sync);
                        drop(rollback_guard);
                        notify(Change::Board);
                        bail!(queue::REPLACED);
                    }
                    PriorityCommit::Stopped(returned) => {
                        note_queue_locked(&sync, key);
                        drop(sync);
                        drop(rollback_guard);
                        notify(Change::Board);
                        if returned {
                            bail!("Its turn was stopped; it was put back in the reply box.");
                        }
                        bail!("Its turn was stopped; it wasn't sent.");
                    }
                }
            }
            Claimed::Prompt { prep, msg, before_ids, after_ids } => Ready::Prompt { prep, msg, before_ids, after_ids },
            Claimed::Extension { ag, session_id, msg, before_ids, after_ids, orig_turn, orig_prompt_id, orig_cancel_gen, write } => {
                let guard = RollbackGuard::new(&ag.account, key, Some(msg.id.clone()), orig_turn.clone(), orig_cancel_gen);
                if let Err(e) = write_queue_opt(&sync, key, write.as_ref()) {
                    guard.mark_finishing(FlightOutcome::NotDelivered);
                    rollback_and_note_idle_locked(&sync, &ag.account, key, msg, &before_ids, &after_ids, &orig_turn, orig_cancel_gen);
                    drop(sync);
                    drop(guard);
                    notify(Change::Board);
                    bail!("Couldn't save queue state before sending: {e:#}");
                }
                Ready::Extension { ag: ag.lease(), session_id, msg, before_ids, after_ids, orig_turn, orig_prompt_id, orig_cancel_gen, guard }
            }
        }
    };
    let (ag, session_id, msg, before_ids, after_ids, orig_turn, orig_prompt_id, orig_cancel_gen, guard) = match ready {
        Ready::PriorityNext => {
            notify(Change::Board);
            return Ok(Steered { message: "Sent: its turn had just ended, so it goes next.".into(), interrupted: false });
        }
        Ready::Prompt { prep, msg, before_ids, after_ids } => {
            let text = msg.text.clone();
            return match finish_prompt_steer(key, &text, prep, Some((msg, before_ids, after_ids)), timeout, images, files)? {
                PromptSteerResult::Steered(s) => Ok(s),
                PromptSteerResult::FallbackToSend => bail!("Its turn ended before Send now went through."),
                PromptSteerResult::Uncertain(msg) => bail!("{msg}"),
            };
        }
        Ready::Extension { ag, session_id, msg, before_ids, after_ids, orig_turn, orig_prompt_id, orig_cancel_gen, guard } => {
            (ag, session_id, msg, before_ids, after_ids, orig_turn, orig_prompt_id, orig_cancel_gen, guard)
        }
    };

    let account = ag.account.clone();
    let restore_non_delivered = |msg: HeldPrompt, before_ids: &[String], after_ids: &[String], orig_turn: &Option<Claim>| {
        let _guard = RollbackGuard::new(&account, key, Some(msg.id.clone()), orig_turn.clone(), orig_cancel_gen);
        _guard.mark_finishing(FlightOutcome::NotDelivered);
        let sync = lock_turn_sync();
        rollback_and_note_idle_locked(&sync, &account, key, msg, before_ids, after_ids, orig_turn, orig_cancel_gen);
        drop(sync);
        drop(_guard);
        notify(Change::Board);
    };

    let sent_at = crate::util::now_ms();
    let wire = send_steer_guarded(&ag.0, key, &session_id, &msg.text, &orig_turn, orig_prompt_id, orig_cancel_gen, Some(&msg.id), true, timeout, images, files, Some(guard));
    if matches!(wire, SteerWire::Outcome(SteerOutcome::StartedNewTurn, _)) {
        set(key, mark_autonomous);
    }
    let prompt_required = matches!(wire, SteerWire::Outcome(SteerOutcome::PromptRequired, _));
    let prompt_settled = orig_prompt_id.is_some_and(|pid| !ag.client.pending_ids().contains(&pid));
    drop(ag);
    retire_if_stale(&account);
    match wire {
        SteerWire::Outcome(SteerOutcome::Injected, _guard) => {
            {
                let mut st = state();
                if let Some(h) = st.sessions.get_mut(key) {
                    flush_steering_returned(h, None);
                }
            }
            let warn = persist_after_delivery(key);
            drop(_guard);
            queue::notify_user_sent(key, &msg, sent_at);
            notify(Change::Board);
            let message = match warn {
                Some(w) => format!("Sent into the turn it's taking (couldn't save queue state: {w})."),
                None => "Sent into the turn it's taking.".into(),
            };
            Ok(Steered { message, interrupted: true })
        }
        SteerWire::Outcome(SteerOutcome::StartedNewTurn, _guard) => {
            {
                let mut st = state();
                if let Some(h) = st.sessions.get_mut(key) {
                    flush_steering_returned(h, None);
                }
            }
            let _ = persist_after_delivery(key);
            drop(_guard);
            queue::notify_user_sent(key, &msg, sent_at);
            notify(Change::Board);
            Ok(Steered { message: "Sent: its turn had just ended, so it starts another with it.".into(), interrupted: false })
        }
        SteerWire::Outcome(SteerOutcome::PromptRequired, rollback_guard) | SteerWire::PreWriteAborted(rollback_guard) => {
            enum Next {
                Stopped(bool),
                SendNow,
                PriorityNext(Option<super::remember::QueueWrite>),
                Restored(&'static str),
            }
            let next = {
                let sync = lock_turn_sync();
                let next = {
                    let mut st = state();
                    let Some(h) = st.sessions.get_mut(key) else {
                        bail!("Codealong doesn't run that session.");
                    };
                    if h.steering.as_ref().is_some_and(|sc| sc.superseded) {
                        flush_steering_returned(h, None);
                        h.queue_gen = h.queue_gen.wrapping_add(1);
                        Next::Restored(queue::REPLACED)
                    } else if turn_stopped_or_failed(&orig_turn, orig_cancel_gen, h) {
                        let returned = queue::is_user(&msg);
                        flush_stopped_steer(h, &orig_turn, &msg);
                        Next::Stopped(returned)
                    } else if !h.running {
                        // Flip `written = false` so `hosted.json` keeps `msg` recoverable while
                        // `send_held` claims it into `h.starting_prompt`.
                        if let Some(sc) = h.steering.as_mut() {
                            sc.written = false;
                        }
                        Next::SendNow
                    } else if !in_place
                        && same_turn(&orig_turn, &h.turn)
                        && (prompt_required || ((h.prompt_id.is_none() || prompt_settled) && !HANDING_OVER.load(Ordering::SeqCst) && h.permissions.is_empty()))
                    {
                        // Keep `h.steering` visible to handover until `write_queue` succeeds so
                        // `hand_over_matching` cannot snapshot a tentative `priority_next` move.
                        let mut next_priority = h.priority_next.clone();
                        next_priority.push(msg.clone());
                        Next::PriorityNext(queue_write_for_opts(key, h, None, Some(&next_priority), None, true))
                    } else {
                        let (live_before, live_after) = live_anchors(h, &before_ids, &after_ids);
                        flush_steering_returned(h, None);
                        h.queue_gen = h.queue_gen.wrapping_add(1);
                        queue::restore_relative(&mut h.queue, msg.clone(), &live_before, &live_after);
                        let why = if HANDING_OVER.load(Ordering::SeqCst) {
                            "Codealong is updating its server."
                        } else if !h.permissions.is_empty() {
                            "It's waiting on you: answer it first."
                        } else if in_place && same_turn(&orig_turn, &h.turn) {
                            "Its turn doesn't take it now, so it waits in its place for the turn's end."
                        } else {
                            "Its turn ended and another started; it's still queued."
                        };
                        Next::Restored(why)
                    }
                };
                match next {
                    Next::PriorityNext(write) => {
                        if let Err(e) = write_queue_opt(&sync, key, write.as_ref()) {
                            // Persist the restored queue if the failure was transient so a
                            // restart won't lose an automated prompt or return a user draft.
                            rollback_and_note_idle_locked(&sync, &account, key, msg, &before_ids, &after_ids, &orig_turn, orig_cancel_gen);
                            drop(sync);
                            drop(rollback_guard);
                            notify(Change::Board);
                            bail!("Couldn't save queue state for next turn: {e:#}");
                        }
                        let outcome = {
                            let mut st = state();
                            st.sessions.get_mut(key).map_or(PriorityCommit::Committed, |h| commit_priority_next(h, msg.clone(), &orig_turn, orig_cancel_gen))
                        };
                        match outcome {
                            PriorityCommit::Committed => Next::PriorityNext(None),
                            PriorityCommit::Stopped(returned) => {
                                note_queue_locked(&sync, key);
                                Next::Stopped(returned)
                            }
                            PriorityCommit::Superseded => {
                                note_queue_locked(&sync, key);
                                Next::Restored(queue::REPLACED)
                            }
                        }
                    }
                    other => {
                        note_queue_locked(&sync, key);
                        other
                    }
                }
            };
            drop(rollback_guard);
            match next {
                Next::Stopped(returned) => {
                    notify(Change::Board);
                    if returned {
                        bail!("Its turn was stopped; it was put back in the reply box.");
                    }
                    bail!("Its turn was stopped; it wasn't sent.");
                }
                Next::PriorityNext(_) => {
                    notify(Change::Board);
                    Ok(Steered { message: "Sent: its turn had just ended, so it goes next.".into(), interrupted: false })
                }
                Next::Restored(why) => {
                    notify(Change::Board);
                    bail!("{why}");
                }
                Next::SendNow => match send_held(a, key, msg.clone(), orig_cancel_gen, fallback) {
                    Ok(_) => Ok(Steered { message: "Sent: its turn had just ended, so it starts another with it.".into(), interrupted: false }),
                    Err(e) => {
                        // `send_held` transfers `h.steering` -> `h.starting_prompt` before loading,
                        // so `abandon` already recovered it if `load` failed; if `send_held` failed
                        // before starting a turn (e.g. disabled account or intervening Stop),
                        // `h.steering` still holds `msg.id` and we recover it here.
                        let still_held = state().sessions.get(key).is_some_and(|h| h.steering.as_ref().is_some_and(|sc| sc.msg.id == msg.id));
                        if still_held {
                            restore_non_delivered(msg, &before_ids, &after_ids, &orig_turn);
                        }
                        Err(e)
                    }
                },
            }
        }
        SteerWire::Outcome(SteerOutcome::Failed, _rollback_guard) => {
            restore_non_delivered(msg, &before_ids, &after_ids, &orig_turn);
            bail!("The agent didn't take it into the turn.");
        }
        SteerWire::Refused(e, _rollback_guard) => {
            restore_non_delivered(msg, &before_ids, &after_ids, &orig_turn);
            Err(e)
        }
        SteerWire::Uncertain(e, _rollback_guard) => {
            {
                let mut st = state();
                if let Some(h) = st.sessions.get_mut(key) {
                    flush_steering_returned(h, None);
                }
            }
            note_queue(key);
            drop(_rollback_guard);
            notify(Change::Board);
            bail!("Couldn't confirm Send now ({e:#}): it may have already reached the agent, so it wasn't put back in the queue.");
        }
    }
}

/// The questions each hosted session's agent asked aside (actions/aside.rs) that Codealong has
/// put your answer to into the turn it's taking, by session key: the question's id among what it
/// waits on, and the turn's `since`. Its record has the answer only once its agent takes it at
/// its next step, which can be minutes away: 2m17s behind a context compaction on 2026-12-16,
/// while the question showed as still asked and each click on Answer sent it again.
static ANSWERED_ASIDE: OnceLock<Mutex<HashMap<String, (String, i64)>>> = OnceLock::new();

fn answered_asides() -> std::sync::MutexGuard<'static, HashMap<String, (String, i64)>> {
    ANSWERED_ASIDE.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// Notes that the turn the hosted session `key` is taking has your answer to the question `id`
/// its agent asked aside, and has the board composed again, which shows it working on; with no
/// turn running, nothing has it yet.
pub fn note_answered_aside(key: &str, id: &str) {
    let turn = state().sessions.get(key).filter(|h| h.running).map(|h| h.since);
    let mut answered = answered_asides();
    match turn {
        Some(since) => answered.insert(key.to_string(), (id.to_string(), since)),
        None => answered.remove(key),
    };
    drop(answered);
    notify(Change::Board);
}

/// The question asked aside that the turn the hosted session `key` is still taking has your
/// answer to (`note_answered_aside`). None once that turn has ended: one that ended before its
/// agent took the answer leaves the question asked.
pub fn answered_aside(key: &str) -> Option<String> {
    let turn = state().sessions.get(key).filter(|h| h.running).map(|h| h.since);
    let mut answered = answered_asides();
    match answered.get(key) {
        Some((id, since)) if Some(*since) == turn => Some(id.clone()),
        Some(_) => answered.remove(key).and(None),
        None => None,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use super::super::{run_turn_loop, TurnStart};
    use super::super::queue::QueueAuthor;
    use super::super::remember::{load_remembered_in, queue_write_for, remember_in, Remembered};
    use super::super::tests::{heard, stand_in};
    use super::super::{begin, cancel, init_caps, key_of, queue, send, state, Hosted, STEERS, STEERS_PROMPT_REQUIRED};
    use super::*;
    use crate::model::Harness;
    use crate::store;

    fn account(name: &str, harness: &str) -> AccountCfg {
        serde_json::from_value(json!({ "name": name, "harness": harness, "home": "/h" })).unwrap()
    }

    /// An answer put into a hosted Codex session's turn takes its question out of what it waits
    /// on while the record still asks it (its agent takes the answer at its next step, 2m17s
    /// behind a compaction on 2026-12-16), so it isn't asked, or answered, again. A turn that
    /// ends without taking it leaves the question asked, and a later turn has nothing of it.
    #[test]
    fn a_question_answered_into_the_turn_waits_no_more_until_that_turn_ends() {
        let dir = store::test_dir("acp-answered-aside");
        let home = dir.join("codex");
        let rollouts = home.join("sessions/2026/12/16");
        std::fs::create_dir_all(&rollouts).unwrap();
        let id = "answered-aside";
        let asks = r#"{"type":"event_msg","payload":{"type":"item_completed","item":{"type":"AgentMessage","delivery":"async","id":"call_1","questions":[{"title":"Which version?","options":["With the chart","Table only"]}]}}}"#;
        std::fs::write(rollouts.join(format!("rollout-2026-12-16T13-59-22-{id}.jsonl")), format!("{{\"type\":\"session_meta\",\"payload\":{{\"id\":\"{id}\",\"cwd\":\"/work\"}}}}\n{asks}\n")).unwrap();
        let acct: AccountCfg = serde_json::from_value(json!({ "name": "test-answered-aside", "harness": "codex", "home": home })).unwrap();
        let key = key_of(Harness::Codex, &acct.name, id);
        let s = crate::model::Session { hosted: true, live: true, ..crate::model::Session::new(Harness::Codex, &acct.name, id) };
        let adapter = crate::harness::adapter(Harness::Codex).asks_aside().unwrap();
        let ctx = crate::harness::Ctx::of(&acct);
        let asked = || adapter.asked_aside_checked(&ctx, &s).unwrap().map(|p| p.id);
        let reply = || adapter.aside_reply(&ctx, &s, "aside-call_1", Some(&json!({ "Which version?": "Table only" }))).unwrap();
        let turn = |running: bool, since: i64| {
            let mut st = state();
            let h = st.sessions.entry(key.clone()).or_insert_with(|| Hosted { account: acct.name.clone(), id: id.into(), cwd: "/work".into(), ..Default::default() });
            (h.running, h.since) = (running, since);
        };
        turn(true, 1_000);
        assert_eq!(asked().as_deref(), Some("aside-call_1"));
        assert!(reply().is_ok());
        note_answered_aside(&key, "aside-call_1");
        assert_eq!(answered_aside(&key).as_deref(), Some("aside-call_1"));
        assert_eq!(asked(), None, "answered in its turn, it waits on you no more");
        assert_eq!(reply().unwrap_err().to_string(), "It isn't asking that any more.");
        // Another turn began without its agent taking it: asked again.
        turn(true, 2_000);
        assert_eq!((answered_aside(&key), asked().as_deref()), (None, Some("aside-call_1")));
        note_answered_aside(&key, "aside-call_1");
        assert_eq!(asked(), None);
        // That turn ended without its agent taking it: asked again, and noted with no turn
        // running, nothing has it.
        turn(false, 2_000);
        assert_eq!((answered_aside(&key), asked().as_deref()), (None, Some("aside-call_1")));
        note_answered_aside(&key, "aside-call_1");
        turn(true, 3_000);
        assert_eq!(asked().as_deref(), Some("aside-call_1"));
        state().sessions.remove(&key);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_steer_whose_turn_stopped_before_it_went_in_is_told_to_its_sender_with_what_waited() {
        use queue::unread::{dropped_for, from_agent, Ended};
        // Put in after it waited (steer/waited.rs) or with Send now, an agent's message is on its
        // way into the turn when the turn is stopped: it and what still waits are dropped.
        let mut h = Hosted { account: "work".into(), id: "steer-stopped-unread".into(), ..Hosted::default() };
        let steered = queue::make_as(from_agent("claude:work:helper", "May I merge the atlas fix?"), Some(QueueAuthor::Agent));
        queue::enqueue(&mut h, from_agent("codex:work:docs", "The kestrel docs are done."), Some(QueueAuthor::Agent));
        let yours = queue::enqueue(&mut h, "Check the tests too.".into(), Some(QueueAuthor::User));
        h.steering = Some(SteerClaim::new(steered.clone(), Vec::new(), Vec::new()));
        h.cancel_gen = 1;
        assert!(matches!(commit_priority_next(&mut h, steered, &None, 0), PriorityCommit::Stopped(false)));
        assert_eq!(h.returned.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![yours.id.as_str()]);
        assert_eq!(dropped_for("steer-stopped-unread"), vec![("codex:work:docs".to_string(), Ended::Stopped), ("claude:work:helper".to_string(), Ended::Stopped)]);
        // One whose turn ended on an error says so.
        let mut h = Hosted { account: "work".into(), id: "steer-failed-unread".into(), error: Some("Overloaded.".into()), ..Hosted::default() };
        let steered = queue::make_as(from_agent("claude:work:helper", "Ready?"), Some(QueueAuthor::Agent));
        h.steering = Some(SteerClaim::new(steered.clone(), Vec::new(), Vec::new()));
        flush_stopped_steer(&mut h, &None, &steered);
        assert_eq!(dropped_for("steer-failed-unread"), vec![("claude:work:helper".to_string(), Ended::Failed)]);
    }

    fn steer_script(outcome: &str) -> String {
        format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"_session/steering"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"outcome\":\"{outcome}\"}}}}";; *'"method":"session/prompt"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#
        )
    }

    fn claude_steer_caps() -> Value {
        json!({ STEERS: true, STEERS_PROMPT_REQUIRED: true })
    }

    fn setup(account_name: &str, harness: Harness, script: &str, caps: Value) -> (std::path::PathBuf, String) {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let dir = store::test_dir(account_name);
        let key = key_of(harness, account_name, "s1");
        let ag = stand_in(account_name, script, &dir);
        *ag.caps.lock().unwrap() = caps;
        state().sessions.insert(key.clone(), Hosted { account: account_name.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, running: true, ..Default::default() });
        (dir, key)
    }

    fn cleanup(account_name: &str, key: &str, dir: &Path) {
        let _removed = {
            let mut st = state();
            st.sessions.remove(key);
            st.agents.remove(account_name)
        };
        super::super::remember::clear_unflushed_queue(key);
        super::super::handover::clear_active_idle_dispatch(key);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn init_caps_gates_hosted_send_now_on_verified_version_or_explicit_capability() {
        const CLAUDE_AGENT_ACP_NAME: &str = "@agentclientprotocol/claude-agent-acp";
        const CODEX_ACP_NAME: &str = "@agentclientprotocol/codex-acp";
        let claude_0114 = json!({
            "agentInfo": { "name": CLAUDE_AGENT_ACP_NAME, "version": "0.114.0" },
            "_meta": { "steering": { "supported": true } }
        });
        let claude_063 = json!({
            "agentInfo": { "name": CLAUDE_AGENT_ACP_NAME, "version": "0.63.0" },
            "_meta": { "steering": { "supported": true } }
        });
        let codex_113 = json!({
            "agentInfo": { "name": CODEX_ACP_NAME, "version": "1.13.1" },
            "_meta": { "steering": { "supported": true } }
        });
        let codex_214 = json!({
            "agentInfo": { "name": CODEX_ACP_NAME, "version": "2.14.1" },
            "_meta": { "steering": { "supported": true } }
        });
        let explicit_init = json!({
            "agentInfo": { "name": "custom-acp", "version": "1.0.0" },
            "_meta": { "steering": { "supported": true, "promptRequired": true } }
        });
        let claude_caps = init_caps(&claude_0114);
        let old_claude_caps = init_caps(&claude_063);
        let old_codex_caps = init_caps(&codex_113);
        let codex_caps = init_caps(&codex_214);
        let explicit_caps = init_caps(&explicit_init);
        assert_eq!(claude_caps.get(STEERS_PROMPT_REQUIRED), Some(&Value::Bool(true)));
        assert_eq!(claude_caps.get(STEERS_PROMPT_REQUIRED_VERIFIED), Some(&Value::Bool(true)));
        assert_eq!(old_claude_caps.get(STEERS), Some(&Value::Bool(true)));
        assert_eq!(old_claude_caps.get(STEERS_PROMPT_REQUIRED), None, "v0.63.0 ignores idleBehavior and must not pass");
        assert_eq!(old_codex_caps.get(STEERS), Some(&Value::Bool(true)));
        assert_eq!(old_codex_caps.get(STEERS_PROMPT_REQUIRED), None, "codex-acp v1.13.1 drops _meta and must not pass");
        assert_eq!(codex_caps.get(STEERS), Some(&Value::Bool(true)));
        assert_eq!(codex_caps.get(STEERS_PROMPT_REQUIRED), Some(&Value::Bool(true)));
        assert_eq!(codex_caps.get(STEERS_PROMPT_REQUIRED_VERIFIED), Some(&Value::Bool(true)));
        assert_eq!(explicit_caps.get(STEERS_PROMPT_REQUIRED), Some(&Value::Bool(true)));
        assert_eq!(explicit_caps.get(STEERS_PROMPT_REQUIRED_VERIFIED), Some(&Value::Bool(true)));

        // SemVer precedence & malformed-version rejection for Claude and Codex adapters.
        for (name, ver, expected) in [
            (CLAUDE_AGENT_ACP_NAME, "0.81.2", true),
            (CLAUDE_AGENT_ACP_NAME, "v0.81.2+build.7", true),
            (CLAUDE_AGENT_ACP_NAME, "0.81.3-rc.1", true),
            (CLAUDE_AGENT_ACP_NAME, "0.81.2-rc.1", false),
            (CLAUDE_AGENT_ACP_NAME, "0.81.2-rc.1+build.1", false),
            (CLAUDE_AGENT_ACP_NAME, "0.81.2.1", false),
            (CLAUDE_AGENT_ACP_NAME, "0.81.2+", false),
            (CLAUDE_AGENT_ACP_NAME, "0.81.2-", false),
            (CODEX_ACP_NAME, "2.14.1", true),
            (CODEX_ACP_NAME, "v2.14.1+build.3", true),
            (CODEX_ACP_NAME, "2.15.0-preview.1", true),
            (CODEX_ACP_NAME, "2.14.1-preview.2", false),
            (CODEX_ACP_NAME, "2.13.0", false),
            (CODEX_ACP_NAME, "1.13.1", false),
        ] {
            let caps = init_caps(&json!({
                "agentInfo": { "name": name, "version": ver },
                "_meta": { "steering": { "supported": true } }
            }));
            assert_eq!(caps.get(STEERS_PROMPT_REQUIRED) == Some(&Value::Bool(true)), expected, "{name} version {ver}");
        }

        // Old codex-acp (1.13.1) with a second prompt waiting must not be steerable via hosted Send now, while aside `steer` still works.
        let acct = "test-codex-gate";
        let (dir, key) = setup(acct, Harness::Codex, &steer_script("startedNewTurn"), old_codex_caps);
        let (q1, _q2) = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            (queue::enqueue(h, "first".into(), Some(QueueAuthor::User)), queue::enqueue(h, "second".into(), Some(QueueAuthor::User)))
        };
        assert!(!can_steer(&key));
        assert!(steer_queued(&account(acct, "codex"), &key, &q1.id, None).is_err());
        assert_eq!(state().sessions[&key].queue.len(), 2, "both queued prompts stay untouched");
        assert!(heard(&dir).is_empty(), "codex-acp 1.13.1 must not receive _session/steering from hosted Send now");
        assert!(steer(&key, "aside answer").unwrap().is_some());
        assert_eq!(heard(&dir).len(), 1);
        assert!(!heard(&dir)[0].contains("idleBehavior"), "{}", heard(&dir)[0]);
        cleanup(acct, &key, &dir);

        // Verified codex-acp (>= 2.14.1) enables hosted Send now and sends `idleBehavior: "promptRequired"`.
        let acct_new = "test-codex-214-steer";
        let (dir_new, key_new) = setup(acct_new, Harness::Codex, &steer_script("injected"), codex_caps.clone());
        let (cq1, cq2) = {
            let mut st = state();
            let h = st.sessions.get_mut(&key_new).unwrap();
            (queue::enqueue(h, "send now".into(), Some(QueueAuthor::User)), queue::enqueue(h, "stay queued".into(), Some(QueueAuthor::User)))
        };
        assert!(can_steer(&key_new));
        let steered = steer_queued(&account(acct_new, "codex"), &key_new, &cq1.id, None).unwrap();
        assert_eq!(steered.message, "Sent into the turn it's taking.");
        assert!(steered.interrupted);
        let sent: Value = serde_json::from_str(&heard(&dir_new)[0]).unwrap();
        assert_eq!(sent["method"], "_session/steering");
        assert_eq!(sent.pointer("/params/_meta/steering/idleBehavior"), Some(&json!("promptRequired")));
        assert_eq!(sent.pointer("/params/prompt/0/text"), Some(&json!("send now")));
        let remaining: Vec<String> = state().sessions[&key_new].queue.iter().map(|m| m.id.clone()).collect();
        assert_eq!(remaining, vec![cq2.id]);
        cleanup(acct_new, &key_new, &dir_new);

        // Verified codex-acp returning `promptRequired` (e.g. non-steerable compact/review turn or
        // racing turn end) promotes the message to priority_next without starting a detached turn.
        let acct_pr = "test-codex-214-prompt-required";
        let pr_script = r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"_session/steering"'*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"outcome\":\"promptRequired\",\"reason\":\"noRunningTurn\"}}";; esac; done"#;
        let (dir_pr, key_pr) = setup(acct_pr, Harness::Codex, pr_script, codex_caps);
        let (pq1, pq2) = {
            let mut st = state();
            let h = st.sessions.get_mut(&key_pr).unwrap();
            (queue::enqueue(h, "first".into(), Some(QueueAuthor::User)), queue::enqueue(h, "second".into(), Some(QueueAuthor::User)))
        };
        let promoted = steer_queued(&account(acct_pr, "codex"), &key_pr, &pq2.id, None).unwrap();
        assert_eq!(promoted.message, "Sent: its turn had just ended, so it goes next.");
        assert!(!promoted.interrupted);
        let st = state();
        let h = &st.sessions[&key_pr];
        assert_eq!(h.priority_next.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![pq2.id.as_str()]);
        assert_eq!(h.queue.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![pq1.id.as_str()]);
        drop(st);
        cleanup(acct_pr, &key_pr, &dir_pr);
    }

    /// Claude Code cancels a call that waits behind the running one to take a message in, in words
    /// that read as its user's no, so a message that isn't yours says so (2026-12-23: 10 agents
    /// stopped there and waited).
    #[test]
    fn a_message_not_yours_says_a_call_it_cancels_wasnt_turned_down() {
        let news = "[Codealong · PR news · not from your user; reply here]\nOn your PR #7 “Pin the northwind lockfile”: its checks passed.";
        let texts = |acct: &str, harness: Harness, caps: Value, text: &str, author: QueueAuthor| {
            let (dir, key) = setup(acct, harness, &steer_script("injected"), caps);
            let id = queue::enqueue(state().sessions.get_mut(&key).unwrap(), text.into(), Some(author)).id;
            steer_queued(&account(acct, harness.config()), &key, &id, None).unwrap();
            let sent: Value = serde_json::from_str(&heard(&dir)[0]).unwrap();
            cleanup(acct, &key, &dir);
            sent.pointer("/params/prompt").unwrap().as_array().unwrap().iter().map(|b| b["text"].as_str().unwrap().to_string()).collect::<Vec<_>>()
        };
        let said = super::super::slot::above().acp(Harness::Claude).unwrap().said_going_in().unwrap();
        assert_eq!(texts("test-going-in-news", Harness::Claude, claude_steer_caps(), news, QueueAuthor::Codealong), [news, said]);
        assert_eq!(texts("test-going-in-yours", Harness::Claude, claude_steer_caps(), "Use the staging bucket", QueueAuthor::User), ["Use the staging bucket"]);
        let spoken = format!("{}\nStop, don't push that.", crate::glance::OUT_LOUD);
        assert_eq!(texts("test-going-in-spoken", Harness::Claude, claude_steer_caps(), &spoken, QueueAuthor::Codealong), [spoken.as_str()], "your words, which Codealong only carries");
        let codex = json!({ STEERS: true, STEERS_PROMPT_REQUIRED: true });
        assert_eq!(texts("test-going-in-codex", Harness::Codex, codex, news, QueueAuthor::Codealong), [news], "Codex cancels nothing for one");
    }

    #[test]
    fn can_steer_checks_running_loaded_and_adapter_capability() {
        let acct = "test-can-steer";
        let (dir, key) = setup(acct, Harness::Claude, "while IFS= read -r _; do :; done", claude_steer_caps());
        assert!(can_steer(&key));
        state().sessions.get_mut(&key).unwrap().running = false;
        assert!(!can_steer(&key));
        state().sessions.get_mut(&key).unwrap().running = true;
        state().sessions.get_mut(&key).unwrap().adopting = true;
        assert!(!can_steer(&key));
        state().sessions.get_mut(&key).unwrap().adopting = false;
        *state().agents[acct].caps.lock().unwrap() = json!({ STEERS: true });
        assert!(!can_steer(&key));
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn steer_queued_pops_chosen_message_and_keeps_others_queued() {
        let acct = "test-steer-queued-injected";
        let (dir, key) = setup(acct, Harness::Claude, &steer_script("injected"), claude_steer_caps());
        let (q1, q2) = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            (queue::enqueue(h, "first queued".into(), Some(QueueAuthor::User)), queue::enqueue(h, "second queued".into(), Some(QueueAuthor::User)))
        };
        let steered = steer_queued(&account(acct, "claude"), &key, &q2.id, None).unwrap();
        assert_eq!(steered, Steered { message: "Sent into the turn it's taking.".into(), interrupted: true });
        assert!(state().sessions[&key].steering.is_none());
        let remaining: Vec<String> = state().sessions[&key].queue.iter().map(|m| m.text.clone()).collect();
        assert_eq!(remaining, vec!["first queued".to_string()]);
        let lines = heard(&dir);
        assert_eq!(lines.len(), 1);
        assert!(lines[0].contains(r#""method":"_session/steering""#), "{}", lines[0]);
        assert!(lines[0].contains(r#""text":"second queued""#), "{}", lines[0]);
        assert!(lines[0].contains(r#""idleBehavior":"promptRequired""#), "{}", lines[0]);
        assert!(steer_queued(&account(acct, "claude"), &key, &q2.id, None).is_err());
        assert_eq!(state().sessions[&key].queue.len(), 1);
        assert_eq!(state().sessions[&key].queue[0].id, q1.id);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn steer_queued_restores_message_when_adapter_rejects_or_fails() {
        let acct = "test-steer-queued-failed";
        let (dir, key) = setup(acct, Harness::Claude, &steer_script("failed"), claude_steer_caps());
        let (q1, q2) = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            (queue::enqueue(h, "first".into(), Some(QueueAuthor::User)), queue::enqueue(h, "second".into(), Some(QueueAuthor::User)))
        };
        let err = steer_queued(&account(acct, "claude"), &key, &q1.id, None).unwrap_err().to_string();
        assert!(err.contains("didn't take it"), "{err}");
        let ids: Vec<String> = state().sessions[&key].queue.iter().map(|m| m.id.clone()).collect();
        assert_eq!(ids, vec![q1.id, q2.id]);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn steer_queued_prompt_required_claims_priority_next_alone_with_mixed_authors_and_survives_cold_recovery() {
        let acct = "test-steer-priority-mixed";
        let (dir, key) = setup(acct, Harness::Claude, &steer_script("promptRequired"), claude_steer_caps());
        let hosted_path = dir.join("hosted.json");
        let (_u1, r1, _r2) = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            h.remembered = true;
            h.remembered_file = Some(hosted_path.clone());
            let turn = begin(h);
            assert!(turn.send());
            let u1 = queue::enqueue(h, "User follow-up".into(), Some(QueueAuthor::User));
            let r1 = queue::enqueue(h, crate::send::by_codealong("Review 1"), Some(QueueAuthor::Codealong));
            let r2 = queue::enqueue(h, crate::send::by_codealong("Review 2"), Some(QueueAuthor::Codealong));
            (u1, r1, r2)
        };
        let steered = steer_queued(&account(acct, "claude"), &key, &r1.id, None).unwrap();
        assert!(!steered.interrupted, "promptRequired did not interrupt a running step");
        assert!(steered.message.contains("goes next"), "{}", steered.message);

        // Cold recovery from hosted.json must keep Review 1 in `priority_next` so it still runs
        // next and alone, ahead of the user prompt and without batching with Review 2.
        let disk = load_remembered_in(&hosted_path, 5_000);
        assert_eq!(disk.len(), 1);
        let mut reloaded = disk[0].clone().into_hosted(6_000);
        let next = queue::take_next(&mut reloaded).unwrap();
        assert_eq!(next, crate::send::by_codealong("Review 1"));
        assert!(!next.contains("Review 2"));
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn steer_queued_persists_in_flight_claim_before_write_so_cold_recovery_never_replays_it() {
        let acct = "test-steer-cold-recovery-inflight";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let saw = dir.join("saw");
        let release = dir.join("release");
        let script = format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"_session/steering"'*) : > '{}'; while [ ! -f '{}' ]; do sleep 0.02; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"outcome\":\"injected\"}}}}";; esac; done"#,
            saw.display(),
            release.display(),
        );
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let key = key_of(Harness::Claude, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = claude_steer_caps();
        let q = {
            let mut st = state();
            let mut h = Hosted { account: acct.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, running: true, remembered: true, remembered_file: Some(hosted_path.clone()), ..Default::default() };
            let _ = begin(&mut h);
            let q = queue::enqueue(&mut h, "Already sent to adapter".into(), Some(QueueAuthor::User));
            st.sessions.insert(key.clone(), h);
            q
        };
        note_queue(&key);
        let key_t = key.clone();
        let q_id = q.id.clone();
        let handle = std::thread::spawn(move || steer_queued(&account(acct, "claude"), &key_t, &q_id, None));
        let deadline = Instant::now() + Duration::from_secs(5);
        while !saw.exists() {
            assert!(Instant::now() < deadline, "steering request did not reach adapter");
            std::thread::sleep(Duration::from_millis(20));
        }
        // While adapter holds the reply, simulate a cold crash recovery from `hosted.json`.
        let disk: Vec<Remembered> = load_remembered_in(&hosted_path, 5_000);
        assert_eq!(disk.len(), 1);
        let recovered = disk[0].clone().into_hosted(6_000);
        assert!(recovered.queue.is_empty(), "in-flight steered prompt must NOT stay runnable in hosted.json");
        assert_eq!(recovered.returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["Already sent to adapter"]);

        std::fs::write(&release, b"go").unwrap();
        assert!(handle.join().unwrap().unwrap().interrupted);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn steer_queued_defers_later_returned_prompts_on_stop_until_steer_resolves_in_fifo_order() {
        let acct = "test-steer-stop-fifo";
        let dir = store::test_dir(acct);
        let saw = dir.join("saw");
        let release = dir.join("release");
        let script = format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"_session/steering"'*) : > '{}'; while [ ! -f '{}' ]; do sleep 0.02; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"outcome\":\"promptRequired\"}}}}";; esac; done"#,
            saw.display(),
            release.display(),
        );
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let key = key_of(Harness::Claude, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = claude_steer_caps();
        let (qa, _qb) = {
            let mut st = state();
            let mut h = Hosted { account: acct.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, running: true, ..Default::default() };
            let turn = begin(&mut h);
            assert!(turn.send());
            let a = queue::enqueue(&mut h, "Prompt A".into(), Some(QueueAuthor::User));
            let b = queue::enqueue(&mut h, "Prompt B".into(), Some(QueueAuthor::User));
            st.sessions.insert(key.clone(), h);
            (a, b)
        };
        let key_t = key.clone();
        let qa_id = qa.id.clone();
        let handle = std::thread::spawn(move || steer_queued(&account(acct, "claude"), &key_t, &qa_id, None));
        let deadline = Instant::now() + Duration::from_secs(5);
        while !saw.exists() {
            assert!(Instant::now() < deadline, "steering request did not reach adapter");
            std::thread::sleep(Duration::from_millis(20));
        }
        // Stop while steering A is in flight: B must NOT be exposed in `h.returned` before A resolves.
        cancel(&key).unwrap();
        assert!(state().sessions[&key].returned.is_empty(), "B must wait in deferred_returned until A resolves");
        {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            h.running = false;
            h.turn = None;
        }
        std::fs::write(&release, b"go").unwrap();
        let err = handle.join().unwrap().unwrap_err().to_string();
        assert!(err.contains("stopped"), "{err}");
        let texts: Vec<String> = state().sessions[&key].returned.iter().map(|m| m.text.clone()).collect();
        assert_eq!(texts, vec!["Prompt A", "Prompt B"], "Stop must restore [A, B] in exact FIFO order");
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn steer_queued_prompt_required_restores_relative_order_when_other_turn_started() {
        let acct = "test-steer-relative-restore";
        let dir = store::test_dir(acct);
        let release = dir.join("release");
        let saw = dir.join("saw");
        let script = format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"_session/steering"'*) : > '{}'; while [ ! -f '{}' ]; do sleep 0.02; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"outcome\":\"promptRequired\"}}}}";; esac; done"#,
            saw.display(),
            release.display(),
        );
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let key = key_of(Harness::Claude, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = claude_steer_caps();
        let (a_msg, b_msg, c_msg) = {
            let mut st = state();
            let mut h = Hosted { account: acct.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, running: true, ..Default::default() };
            let _ = begin(&mut h);
            let a = queue::enqueue(&mut h, "A".into(), Some(QueueAuthor::User));
            let b = queue::enqueue(&mut h, "B".into(), Some(QueueAuthor::User));
            let c = queue::enqueue(&mut h, "C".into(), Some(QueueAuthor::User));
            st.sessions.insert(key.clone(), h);
            (a, b, c)
        };
        let key_t = key.clone();
        let b_id = b_msg.id.clone();
        let handle = std::thread::spawn(move || steer_queued(&account(acct, "claude"), &key_t, &b_id, None));
        let deadline = Instant::now() + Duration::from_secs(5);
        while !saw.exists() {
            assert!(Instant::now() < deadline, "steering request was not written");
            std::thread::sleep(Duration::from_millis(20));
        }
        {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            assert_eq!(h.queue.remove(0).id, a_msg.id);
            let _ = begin(h);
        }
        std::fs::write(&release, b"go").unwrap();
        let err = handle.join().unwrap().unwrap_err().to_string();
        assert!(err.contains("another started"), "{err}");
        let ids: Vec<String> = state().sessions[&key].queue.iter().map(|m| m.id.clone()).collect();
        assert_eq!(ids, vec![b_msg.id, c_msg.id], "B must restore ahead of C, not after C");
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn steer_queued_pre_write_abort_on_settled_same_turn_promotes_priority_next() {
        let acct = "test-steer-prewrite-settled-same-turn";
        let (dir, key) = setup(acct, Harness::Claude, &steer_script("injected"), claude_steer_caps());
        // Simulate a running turn whose `session/prompt` (id 999) already settled on the wire
        // (e.g. while `run_turn_loop` applies a queued model switch on the same turn claim).
        let (r1, _u1) = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            let _ = begin(h);
            h.prompt_id = Some(999);
            let u1 = queue::enqueue(h, "User waiting".into(), Some(QueueAuthor::User));
            let r1 = queue::enqueue(h, crate::send::by_codealong("Selected review"), Some(QueueAuthor::Codealong));
            (r1, u1)
        };
        let steered = steer_queued(&account(acct, "claude"), &key, &r1.id, None).unwrap();
        assert!(!steered.interrupted);
        assert!(steered.message.contains("goes next"), "{}", steered.message);
        assert!(heard(&dir).is_empty(), "pre-write abort must not write _session/steering");
        let next = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            queue::take_next(h).unwrap()
        };
        assert_eq!(next, crate::send::by_codealong("Selected review"));
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn steer_queued_prompt_required_when_idle_transfers_starting_prompt_and_recovers_on_stop_or_error() {
        let acct = "test-steer-idle-fallback";
        let dir = store::test_dir(acct);
        let release = dir.join("release");
        let saw = dir.join("saw");
        let script = format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"_session/steering"'*) : > '{}'; while [ ! -f '{}' ]; do sleep 0.02; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"outcome\":\"promptRequired\"}}}}";; *'"method":"session/prompt"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            saw.display(),
            release.display(),
        );
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let key = key_of(Harness::Claude, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = claude_steer_caps();
        let q1 = {
            let mut st = state();
            let mut h = Hosted { account: acct.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, running: true, ..Default::default() };
            let _ = begin(&mut h);
            let q = queue::enqueue(&mut h, "Run after idle".into(), Some(QueueAuthor::User));
            st.sessions.insert(key.clone(), h);
            q
        };
        let key_t = key.clone();
        let q1_id = q1.id.clone();
        let handle = std::thread::spawn(move || steer_queued(&account(acct, "claude"), &key_t, &q1_id, None));
        let deadline = Instant::now() + Duration::from_secs(5);
        while !saw.exists() {
            assert!(Instant::now() < deadline, "steering request was not written");
            std::thread::sleep(Duration::from_millis(20));
        }
        {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            h.running = false;
            h.turn = None;
        }
        std::fs::write(&release, b"go").unwrap();
        let steered = handle.join().unwrap().unwrap();
        assert!(!steered.interrupted);
        assert!(steered.message.contains("starts another"), "{}", steered.message);
        let deadline = Instant::now() + Duration::from_secs(5);
        while !heard(&dir).iter().any(|l| l.contains(r#""method":"session/prompt""#)) {
            assert!(Instant::now() < deadline, "fallback session/prompt did not run");
            std::thread::sleep(Duration::from_millis(20));
        }

        // Verify Stop after `send_held` claims `starting_prompt` and before `session/prompt` hits
        // the adapter recovers the prompt into `h.returned`.
        let q_stop = queue::make_as("Stop before write".into(), Some(QueueAuthor::User));
        {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            h.running = false;
            h.turn = None;
            h.returned.clear();
            let turn = begin(h);
            h.starting_prompt = Some(queue::StartingPrompt::new(q_stop.clone(), Some(turn)));
        }
        cancel(&key).unwrap();
        assert_eq!(state().sessions[&key].returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["Stop before write"]);

        // Verify failed fallback `send_held` (disabled account when unloaded) recovers the prompt
        // into `h.returned` instead of dropping it.
        let _ = std::fs::remove_file(&saw);
        let _ = std::fs::remove_file(&release);
        let q2 = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            h.running = true;
            h.loaded = true;
            h.returned.clear();
            let _ = begin(h);
            queue::enqueue(h, "Must not be lost".into(), Some(QueueAuthor::User))
        };
        let mut disabled = account(acct, "claude");
        disabled.disabled = true;
        let key_t2 = key.clone();
        let q2_id = q2.id.clone();
        let handle2 = std::thread::spawn(move || steer_queued(&disabled, &key_t2, &q2_id, None));
        let deadline = Instant::now() + Duration::from_secs(5);
        while !saw.exists() {
            assert!(Instant::now() < deadline, "second steering request was not written");
            std::thread::sleep(Duration::from_millis(20));
        }
        {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            h.running = false;
            h.loaded = false;
            h.turn = None;
        }
        std::fs::write(&release, b"go").unwrap();
        assert!(handle2.join().unwrap().is_err(), "disabled account fallback must fail");
        assert!(state().sessions[&key].steering.is_none());
        assert_eq!(state().sessions[&key].returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["Must not be lost"]);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn steer_queued_does_not_restart_stopped_session_on_prompt_required() {
        let acct = "test-steer-stop-race";
        let dir = store::test_dir(acct);
        let release = dir.join("release");
        let saw = dir.join("saw");
        let script = format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"_session/steering"'*) : > '{}'; while [ ! -f '{}' ]; do sleep 0.02; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"outcome\":\"promptRequired\"}}}}";; esac; done"#,
            saw.display(),
            release.display(),
        );
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let key = key_of(Harness::Claude, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = claude_steer_caps();
        let q = {
            let mut st = state();
            let mut h = Hosted { account: acct.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, running: true, ..Default::default() };
            let turn = begin(&mut h);
            assert!(turn.send());
            let q = queue::enqueue(&mut h, "Return me on stop".into(), Some(QueueAuthor::User));
            st.sessions.insert(key.clone(), h);
            q
        };
        let key_t = key.clone();
        let q_id = q.id.clone();
        let handle = std::thread::spawn(move || steer_queued(&account(acct, "claude"), &key_t, &q_id, None));
        let deadline = Instant::now() + Duration::from_secs(5);
        while !saw.exists() {
            assert!(Instant::now() < deadline, "steering request was not written");
            std::thread::sleep(Duration::from_millis(20));
        }
        cancel(&key).unwrap();
        {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            h.running = false;
            h.turn = None;
        }
        std::fs::write(&release, b"go").unwrap();
        let err = handle.join().unwrap().unwrap_err().to_string();
        assert!(err.contains("stopped"), "{err}");
        assert!(!state().sessions[&key].running, "stopped session must NOT be restarted");
        assert!(state().sessions[&key].steering.is_none());
        assert_eq!(state().sessions[&key].returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["Return me on stop"]);
        assert!(!heard(&dir).iter().any(|l| l.contains(r#""method":"session/prompt""#)));
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn send_now_from_reply_box_does_not_restart_stopped_session_and_marks_timeout_uncertain() {
        // Part 1: Stop between direct Send now and `promptRequired` must NOT fall through to `send_as`.
        let acct = "test-direct-sendnow-stop";
        let dir = store::test_dir(acct);
        let saw = dir.join("saw");
        let release = dir.join("release");
        let script = format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"_session/steering"'*) : > '{}'; while [ ! -f '{}' ]; do sleep 0.02; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"outcome\":\"promptRequired\"}}}}";; esac; done"#,
            saw.display(),
            release.display(),
        );
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let key = key_of(Harness::Claude, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = claude_steer_caps();
        {
            let mut st = state();
            let mut h = Hosted { account: acct.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, running: true, ..Default::default() };
            let turn = begin(&mut h);
            assert!(turn.send());
            st.sessions.insert(key.clone(), h);
        }
        let a = account(acct, "claude");
        let cfg = crate::config::Config { accounts: vec![a], ..Default::default() };
        let mut s = crate::fixtures::session(&key);
        s.harness = Harness::Claude;
        s.account = acct.into();
        s.hosted = true;
        s.live = true;
        s.status = crate::model::Status::Working;
        let board = crate::model::Board { lanes: vec![crate::fixtures::lane("/work/r", vec![s])], ..Default::default() };

        let key_t = key.clone();
        let handle = std::thread::spawn(move || crate::send::send(&board, &cfg, &key_t, "direct steer", crate::send::Sender::You, true));
        let deadline = Instant::now() + Duration::from_secs(5);
        while !saw.exists() {
            assert!(Instant::now() < deadline, "direct steering request did not reach adapter");
            std::thread::sleep(Duration::from_millis(20));
        }
        cancel(&key).unwrap();
        {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            h.running = false;
            h.turn = None;
        }
        std::fs::write(&release, b"go").unwrap();
        let err = handle.join().unwrap().unwrap_err().to_string();
        assert!(err.contains("stopped"), "{err}");
        assert!(!state().sessions[&key].running, "direct Send now must NOT restart a stopped session");
        assert!(!heard(&dir).iter().any(|l| l.contains(r#""method":"session/prompt""#)));
        cleanup(acct, &key, &dir);

        // Part 2: Direct Send now timeout after write returns `Sent { uncertain: true }` so the
        // reply box does not restore the draft for duplicate retry.
        let acct2 = "test-direct-sendnow-timeout";
        let dir2 = store::test_dir(acct2);
        let ready2 = dir2.join("ready");
        let saw2 = dir2.join("saw");
        let script2 = format!(
            r#": > '{}'; while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; : > '{}'; done"#,
            ready2.display(),
            saw2.display(),
        );
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let key2 = key_of(Harness::Claude, acct2, "s1");
        let ag2 = stand_in(acct2, &script2, &dir2);
        *ag2.caps.lock().unwrap() = claude_steer_caps();
        state().sessions.insert(key2.clone(), Hosted { account: acct2.into(), id: "s1".into(), cwd: dir2.to_string_lossy().into_owned(), loaded: true, running: true, ..Default::default() });
        let deadline = Instant::now() + Duration::from_secs(5);
        while !ready2.exists() {
            assert!(Instant::now() < deadline, "withholding adapter did not start");
            std::thread::sleep(Duration::from_millis(20));
        }
        let sent = steer_direct(&key2, "maybe delivered", Some(QueueAuthor::User), true, Duration::from_millis(250), &dir2, &dir2).unwrap().unwrap();
        assert!(sent.uncertain, "post-write timeout must return Sent {{ uncertain: true }}: {sent:?}");
        let deadline = Instant::now() + Duration::from_secs(5);
        while !saw2.exists() {
            assert!(Instant::now() < deadline, "adapter did not log steering request");
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(heard(&dir2).len(), 1);
        cleanup(acct2, &key2, &dir2);
    }

    #[test]
    fn steer_queued_timeout_does_not_requeue_uncertain_delivery() {
        let acct = "test-steer-timeout";
        let dir = store::test_dir(acct);
        let ready = dir.join("ready");
        let saw = dir.join("saw");
        let script = format!(
            r#": > '{}'; while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; : > '{}'; done"#,
            ready.display(),
            saw.display(),
        );
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let key = key_of(Harness::Claude, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = claude_steer_caps();
        let q = {
            let mut st = state();
            let mut h = Hosted { account: acct.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, running: true, ..Default::default() };
            let q = queue::enqueue(&mut h, "Uncertain delivery".into(), Some(QueueAuthor::User));
            st.sessions.insert(key.clone(), h);
            q
        };
        let deadline = Instant::now() + Duration::from_secs(5);
        while !ready.exists() {
            assert!(Instant::now() < deadline, "adapter did not start");
            std::thread::sleep(Duration::from_millis(20));
        }
        let err = steer_queued_with(&account(acct, "claude"), &key, &q.id, None, Duration::from_millis(250), &dir, &dir, Unsteered::GoesNext).unwrap_err().to_string();
        assert!(err.contains("wasn't put back in the queue"), "{err}");
        assert!(state().sessions[&key].queue.is_empty(), "uncertain post-write timeout must not auto-requeue");
        assert!(state().sessions[&key].steering.is_none());
        let deadline = Instant::now() + Duration::from_secs(5);
        while !saw.exists() {
            assert!(Instant::now() < deadline, "adapter did not observe steering write");
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(heard(&dir).len(), 1);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn steer_aside_if_pre_write_guard_aborts_before_rpc_wire_write() {
        let acct = "test-steer-aside-prewrite";
        let dir = store::test_dir(acct);
        let script = r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; done"#;
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let key = key_of(Harness::Codex, acct, "s1");
        let ag = stand_in(acct, script, &dir);
        *ag.caps.lock().unwrap() = claude_steer_caps();
        {
            let mut st = state();
            st.sessions.insert(
                key.clone(),
                Hosted { account: acct.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, running: true, ..Default::default() },
            );
        }
        let guard_calls = std::sync::atomic::AtomicUsize::new(0);
        let res = steer_direct_if(
            &key,
            "Answer for replaced question A",
            None,
            false,
            Duration::from_secs(2),
            &dir,
            &dir,
            Some(&|| {
                guard_calls.fetch_add(1, Ordering::SeqCst);
                false
            }),
        )
        .unwrap();
        assert!(res.is_none(), "false pre_write guard must abort steering before wire write");
        assert_eq!(guard_calls.load(Ordering::SeqCst), 1, "pre_write guard must run under the RPC writer lock");
        assert!(heard(&dir).is_empty(), "aborted steer must send zero bytes to the adapter pipe");
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn pre_write_turn_change_aborts_steering_before_writing_to_adapter() {
        let acct = "test-steer-prewrite-race";
        let (dir, key) = setup(acct, Harness::Claude, &steer_script("injected"), claude_steer_caps());
        let orig_turn = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            begin(h)
        };
        {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            let _ = begin(h);
        }
        let ag = state().agents[acct].clone();
        let wire = send_steer_guarded(&ag, &key, "s1", "stale steer", &Some(orig_turn), None, 0, None, true, Duration::from_secs(2), &dir, &dir, None);
        assert!(matches!(wire, SteerWire::PreWriteAborted(_)));
        assert!(heard(&dir).is_empty(), "must not write _session/steering into a newer turn");
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn unwritten_and_written_steering_persist_correctly_in_hosted_json() {
        let acct = "test-steer-recoverable";
        let (dir, key) = setup(acct, Harness::Claude, "while IFS= read -r _; do :; done", claude_steer_caps());
        let held = queue::make_as("Recover me".into(), Some(QueueAuthor::User));
        {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            h.remembered = true;
            h.remembered_file = Some(dir.join("hosted.json"));
            h.steering = Some(SteerClaim::new(held.clone(), Vec::new(), Vec::new()));
        }
        let w = queue_write_for(&key, &state().sessions[&key], None, None).unwrap();
        assert_eq!(w.queue, vec![held.clone()], "unwritten steering must stay persisted in hosted.json");
        assert!(w.returned.is_empty());
        state().sessions.get_mut(&key).unwrap().steering.as_mut().unwrap().written = true;
        let w2 = queue_write_for(&key, &state().sessions[&key], None, None).unwrap();
        assert!(w2.queue.is_empty(), "written steering must not stay in runnable hosted.json queue");
        assert_eq!(w2.returned, vec![held.to_wire()], "written user steering must stay recoverable in returned");
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn steer_sends_image_blocks_using_scratch_attachment_dirs() {
        let acct = "test-steer-image";
        let (dir, key) = setup(acct, Harness::Claude, &steer_script("injected"), json!({ STEERS: true, STEERS_PROMPT_REQUIRED: true, "promptCapabilities": { "image": true } }));
        let images = dir.join("images");
        let files = dir.join("files");
        let png: &[u8] = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00\x00\x01\x00\x00\x00\x01\x08\x06\x00\x00\x00\x1f\x15\xc4\x89";
        let shot = crate::attachments::keep_in(&images, &files, png, "shot.png").unwrap();
        let text = format!("Look at this\n![image]({})", shot.path);
        let said = steer_direct(&key, &text, Some(QueueAuthor::User), true, REQUEST_TIMEOUT, &images, &files).unwrap().unwrap();
        assert_eq!(said.message, "Sent into the turn it's taking.");
        let lines = heard(&dir);
        assert_eq!(lines.len(), 1);
        let sent: Value = serde_json::from_str(&lines[0]).unwrap();
        let blocks = sent.pointer("/params/prompt").and_then(Value::as_array).unwrap();
        assert_eq!(blocks.len(), 2, "{blocks:?}");
        assert_eq!(blocks[0], json!({ "type": "text", "text": "Look at this" }));
        assert_eq!(blocks[1]["type"], "image");
        assert_eq!(blocks[1]["mimeType"], "image/png");
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn harness_steerable_tracks_hosted_acp_capability_even_when_waiting_on_background_agent() {
        let acct = "test-hosted-steerable";
        let (dir, key) = setup(acct, Harness::Claude, "while IFS= read -r _; do :; done", claude_steer_caps());
        let cfg = account(acct, "claude");
        let mut s = crate::fixtures::session(&key);
        s.hosted = true;
        s.live = true;
        s.status = crate::model::Status::Working;
        assert!(crate::harness::steerable(&s, Some(&cfg)));
        // Stuck mid-turn (`board::apply_stalled_turn`), its turn is still the one to send into.
        let stuck = crate::model::Session { status: crate::model::Status::Needs, stalled_since: Some(1), ..s.clone() };
        assert!(crate::harness::steerable(&stuck, Some(&cfg)));
        assert!(!crate::harness::steerable(&crate::model::Session { stalled_since: None, ..stuck }, Some(&cfg)), "waiting on an approval");
        s.agents = vec!["Study Codealong's model and effort picker".into()];
        assert!(s.left_running());
        assert!(crate::harness::steerable(&s, Some(&cfg)));
        *state().agents[acct].caps.lock().unwrap() = json!({ STEERS: true });
        assert!(!crate::harness::steerable(&s, Some(&cfg)));
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn send_with_now_steers_hosted_session_instead_of_queuing() {
        let acct = "test-send-now-hosted";
        let (dir, key) = setup(acct, Harness::Claude, &steer_script("injected"), claude_steer_caps());
        let a = account(acct, "claude");
        let cfg = crate::config::Config { accounts: vec![a], ..Default::default() };
        let mut s = crate::fixtures::session(&key);
        s.harness = Harness::Claude;
        s.account = acct.into();
        s.hosted = true;
        s.live = true;
        s.status = crate::model::Status::Working;
        let lane = crate::fixtures::lane("/work/r", vec![s]);
        let board = crate::model::Board { lanes: vec![lane], ..Default::default() };

        let steered = crate::send::send(&board, &cfg, &key, "steer me now", crate::send::Sender::You, true).unwrap();
        assert_eq!(steered.message, "Sent into the turn it's taking.");
        assert_eq!(steered.queued, None);
        assert!(state().sessions[&key].queue.is_empty());

        let queued = crate::send::send(&board, &cfg, &key, "wait for turn end", crate::send::Sender::You, false).unwrap();
        assert!(queued.queued.is_some());
        assert_eq!(state().sessions[&key].queue.len(), 1);
        cleanup(acct, &key, &dir);
    }

    /// A hosted Claude session whose records say its turn ended asking you something, with an
    /// agent it started still running in the background, on the board `held_board` gives.
    fn held_session(acct: &str, key: &str) -> crate::model::Session {
        let mut s = crate::fixtures::session(key);
        (s.harness, s.account, s.hosted, s.live) = (Harness::Claude, acct.into(), true, true);
        (s.status, s.asks) = (crate::model::Status::Needs, true);
        s.agents = vec!["Trim the snapshot payload".into()];
        s
    }

    fn held_board(s: &crate::model::Session) -> crate::model::Board {
        crate::model::Board { lanes: vec![crate::fixtures::lane("/work/r", vec![s.clone()])], ..Default::default() }
    }

    /// A hosted turn that ended by its records, asking you something, while its adapter holds the
    /// prompt open for an agent it left running in the background takes what you send at once,
    /// as a terminal session would, instead of queueing it until the agent ends (2026-12-08: a
    /// reply sat queued for ten minutes behind a background agent, with no Send now offered).
    /// What already waits goes first, as does a model picked meanwhile, and Send now is offered for it.
    #[test]
    fn a_send_goes_into_a_turn_held_open_for_background_agents() {
        let acct = "test-send-held-for-agents";
        let (dir, key) = setup(acct, Harness::Claude, &steer_script("injected"), claude_steer_caps());
        let a = account(acct, "claude");
        let cfg = crate::config::Config { accounts: vec![a.clone()], ..Default::default() };
        let mut s = held_session(acct, &key);
        let board = held_board;
        assert!(crate::harness::steerable(&s, Some(&a)), "Send now is offered while the turn is held");

        // A model picked during the hold waits for the turn's end, and the message goes after it.
        state().sessions.get_mut(&key).unwrap().pending_model = Some(super::super::options::OrderedSwitch::new("haiku", 1));
        let after_switch = crate::send::send(&board(&s), &cfg, &key, "On the new model", crate::send::Sender::You, false).unwrap();
        assert!(after_switch.queued.is_some());
        assert!(heard(&dir).is_empty(), "{:?}", heard(&dir));
        {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            (h.pending_model, h.queue) = (None, Vec::new());
            // The reply that ended the held turn, already in its records.
            h.text = "Shall I draft it?".into();
        }

        let sent = crate::send::send(&board(&s), &cfg, &key, "Yes, draft it", crate::send::Sender::You, false).unwrap();
        assert_eq!((sent.message.as_str(), sent.queued), ("Sent.", None));
        assert!(state().sessions[&key].queue.is_empty());
        assert!(heard(&dir).iter().any(|l| l.contains("_session/steering") && l.contains("Yes, draft it")), "{:?}", heard(&dir));
        assert_eq!(state().sessions[&key].text, "", "the next reply streams on its own, not on from the last");

        // Something already queued goes first: a send waits behind it.
        {
            let mut st = state();
            queue::enqueue(st.sessions.get_mut(&key).unwrap(), "earlier".into(), Some(QueueAuthor::User));
        }
        let behind = crate::send::send(&board(&s), &cfg, &key, "later", crate::send::Sender::You, false).unwrap();
        assert!(behind.queued.is_some());
        assert_eq!(state().sessions[&key].queue.len(), 2);

        // With no agents left running, the turn is the agent's own: a send waits for its end.
        state().sessions.get_mut(&key).unwrap().queue.clear();
        (s.status, s.asks, s.agents) = (crate::model::Status::Working, false, Vec::new());
        let waits = crate::send::send(&board(&s), &cfg, &key, "after it", crate::send::Sender::You, false).unwrap();
        assert!(waits.queued.is_some());
        cleanup(acct, &key, &dir);
    }

    /// What Codealong sends by itself goes to a session only between its turns (reconnect.rs): a
    /// turn held open for the agents it left running takes it, but not past what already waits,
    /// and a turn its agent has begun by itself is one before its records say so.
    #[test]
    fn a_turn_held_for_agents_isnt_one_being_taken_and_one_begun_by_itself_is() {
        let acct = "test-taking-turn";
        let key = key_of(Harness::Claude, acct, "s1");
        let mut s = held_session(acct, &key);
        assert!(!taking_turn(&s) && !begun_a_turn(&s), "not one Codealong runs");
        state().sessions.insert(key.clone(), Hosted { account: acct.into(), id: "s1".into(), cwd: "/w".into(), loaded: true, running: true, ..Default::default() });
        let set = |f: &dyn Fn(&mut Hosted)| f(state().sessions.get_mut(&key).unwrap());
        assert!(!taking_turn(&s), "held for its agents");
        set(&|h| drop(queue::enqueue(h, "earlier".into(), Some(QueueAuthor::User))));
        assert!(taking_turn(&s), "another would only wait behind it");
        set(&|h| h.queue.clear());
        s.agents.clear();
        assert!(taking_turn(&s));
        // A command its turn left running holds no turn open.
        s.background = Some("npm run build".into());
        set(&|h| h.running = false);
        assert!(!taking_turn(&s) && !begun_a_turn(&s));
        set(&|h| super::super::mark_autonomous(h));
        assert!(begun_a_turn(&s), "the command ended, and its agent went on from it");
        state().sessions.remove(&key);
    }

    /// One the adapter won't take into the held turn (claude-agent-acp refuses a command there)
    /// waits for the turn's end as before, unasked for; asked for with Send now, the refusal is
    /// still said.
    #[test]
    fn a_send_the_held_turn_refuses_waits_for_its_end() {
        let acct = "test-send-held-refused";
        let script = r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"_session/steering"'*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{\"code\":-32603,\"message\":\"A turn is still running\"}}";; esac; done"#;
        let (dir, key) = setup(acct, Harness::Claude, script, claude_steer_caps());
        let cfg = crate::config::Config { accounts: vec![account(acct, "claude")], ..Default::default() };
        let s = held_session(acct, &key);

        let sent = crate::send::send(&held_board(&s), &cfg, &key, "/plugin list", crate::send::Sender::You, false).unwrap();
        assert!(sent.queued.is_some(), "{}", sent.message);
        assert_eq!(state().sessions[&key].queue.len(), 1);
        assert!(heard(&dir).iter().any(|l| l.contains("_session/steering")), "{:?}", heard(&dir));

        state().sessions.get_mut(&key).unwrap().queue.clear();
        assert!(crate::send::send(&held_board(&s), &cfg, &key, "now", crate::send::Sender::You, true).is_err());
        cleanup(acct, &key, &dir);
    }

    /// Messages that waited for a turn its adapter now holds open for background agents go into
    /// it as a send then would: the first at once, the next only once the records say a turn
    /// ended since the first went in (its reply), whatever the first was (the records leave out
    /// the prompt of a message from Codealong or an agent, so a prompt can't tell), none while
    /// one is on its way, and not one the adapter refused, which waits for the turn's end; a
    /// session no longer held is forgotten.
    #[test]
    fn what_waited_goes_into_a_turn_held_open_for_background_agents_one_at_a_time() {
        let mut s = held_session("test-held-due", "claude:test-held-due:s1");
        let queued = |id: &str| QueuedMessage::new(id, 1, id);
        s.queued = vec![queued("q1"), queued("q2")];
        let mut other = held_session("test-held-due", "claude:test-held-due:s2");
        other.queued = Vec::new();
        let board = |s: &crate::model::Session| crate::model::Board { lanes: vec![crate::fixtures::lane("/work/r", vec![s.clone(), other.clone()])], ..Default::default() };
        let entry = |f: &dyn Fn(&mut HeldSteer)| f(held_steers().get_mut(&s.key).unwrap());
        let hosted = Hosted { account: "test-held-due".into(), id: "s1".into(), cwd: "/w".into(), loaded: true, running: true, ..Default::default() };
        state().sessions.insert(s.key.clone(), hosted);
        state().sessions.get_mut(&s.key).unwrap().pending_effort = Some(super::super::options::OrderedSwitch::new("high", 1));
        assert!(held_queues_due(&board(&s)).is_empty(), "an effort picked meanwhile goes first, at the turn's end");
        state().sessions.get_mut(&s.key).unwrap().pending_effort = None;

        let due = |s: &crate::model::Session| vec![(s.key.clone(), s.title.clone())];
        assert_eq!(held_queues_due(&board(&s)), due(&s), "nothing waits on the session's own turn");
        assert!(held_queues_due(&board(&s)).is_empty(), "one is on its way");
        entry(&|e| (e.in_flight, e.at) = (false, 5_000));
        (s.last_prompt_at, s.turn_ended) = (1_000, Some(4_000));
        assert!(held_queues_due(&board(&s)).is_empty(), "the records don't have its reply yet");
        s.turn_ended = Some(5_100);
        assert_eq!(held_queues_due(&board(&s)), due(&s), "nor the prompt, but the turn it began has ended");
        entry(&|e| (e.in_flight, e.refused) = (false, Some("q1".into())));
        assert!(held_queues_due(&board(&s)).is_empty(), "the refused one waits for the turn's end");
        s.queued.remove(0);
        assert_eq!(held_queues_due(&board(&s)), due(&s));
        s.agents.clear();
        assert!(held_queues_due(&board(&s)).is_empty());
        assert!(!held_steers().contains_key(&s.key), "forgotten once its turn isn't held");
        state().sessions.remove(&s.key);
    }

    /// The first message waiting for a held turn goes in as Send now puts it, the rest waiting,
    /// and the reply the turn streamed last is let go; with a model picked meanwhile none goes;
    /// one the adapter refuses stays first in the queue and is named.
    #[test]
    fn the_first_message_waiting_for_a_held_turn_goes_into_it() {
        let acct = "test-held-head";
        let (dir, key) = setup(acct, Harness::Claude, &steer_script("injected"), claude_steer_caps());
        let a = account(acct, "claude");
        let found = |name: &str| (name == acct).then(|| a.clone());
        {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            queue::enqueue(h, "first".into(), Some(QueueAuthor::User));
            queue::enqueue(h, "second".into(), Some(QueueAuthor::User));
            h.pending_model = Some(super::super::options::OrderedSwitch::new("haiku", 1));
            h.text = "Shall I go on?".into();
        }
        assert_eq!(steer_held_head(&key, found), HeldSteered::Went);
        assert!(heard(&dir).is_empty(), "the model picked meanwhile goes first, at the turn's end");
        state().sessions.get_mut(&key).unwrap().pending_model = None;

        assert_eq!(steer_held_head(&key, found), HeldSteered::Went);
        assert!(heard(&dir).iter().any(|l| l.contains("_session/steering") && l.contains("first")), "{:?}", heard(&dir));
        {
            let st = state();
            let h = &st.sessions[&key];
            assert_eq!(h.queue.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["second"]);
            assert_eq!(h.text, "");
        }
        cleanup(acct, &key, &dir);

        let acct = "test-held-head-refused";
        let script = r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"_session/steering"'*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{\"code\":-32603,\"message\":\"A turn is still running\"}}";; esac; done"#;
        let (dir, key) = setup(acct, Harness::Claude, script, claude_steer_caps());
        let a = account(acct, "claude");
        let id = {
            let mut st = state();
            queue::enqueue(st.sessions.get_mut(&key).unwrap(), "/plugin list".into(), Some(QueueAuthor::User)).id
        };
        assert_eq!(steer_held_head(&key, |_| Some(a.clone())), HeldSteered::Refused(id.clone()));
        assert_eq!(state().sessions[&key].queue.first().map(|m| m.id.clone()), Some(id));
        cleanup(acct, &key, &dir);
    }

    /// A steer that failed with its message still queued was refused; one whose message left the
    /// queue anyway (a timeout after it was written) isn't known to have arrived, and says so.
    #[test]
    fn a_held_steer_that_failed_is_refused_or_unknown_by_whether_its_message_is_still_queued() {
        assert_eq!(held_steered(Ok(()), false, "q1".into()), HeldSteered::Went);
        assert_eq!(held_steered(Err(anyhow!("refused")), true, "q1".into()), HeldSteered::Refused("q1".into()));
        assert_eq!(held_steered(Err(anyhow!("timed out")), false, "q1".into()), HeldSteered::Unknown("timed out".into()));
    }

    #[test]
    fn steer_queued_advances_queue_gen_so_concurrent_enqueue_never_reinjects_steered_prompt() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-steer-queue-gen";
        let (dir, key) = setup(acct, Harness::Claude, &steer_script("injected"), claude_steer_caps());
        let a = account(acct, "claude");
        let qa = {
            let mut st = state();
            queue::enqueue(st.sessions.get_mut(&key).unwrap(), "Prompt A".into(), Some(queue::QueueAuthor::User))
        };
        let (_, gen_before, _, _, _) = {
            let st = state();
            queue::prepare_enqueue(&st, &key, "Prompt B".into(), Some(queue::QueueAuthor::User), false).unwrap()
        };

        let said = steer_queued(&a, &key, &qa.id, None).unwrap();
        assert_eq!(said.message, "Sent into the turn it's taking.");
        {
            let st = state();
            let h = &st.sessions[&key];
            assert!(h.queue.is_empty());
            assert_ne!(h.queue_gen, gen_before, "steer_queued must advance queue_gen so stale enqueue cannot re-insert A");
        }
        let lines = heard(&dir);
        assert_eq!(lines.len(), 1);
        assert!(lines[0].contains("Prompt A"));
        cleanup(acct, &key, &dir);
    }

    fn wait_until(what: &str, secs: u64, mut cond: impl FnMut() -> bool) {
        let until = Instant::now() + Duration::from_secs(secs);
        while !cond() {
            assert!(Instant::now() < until, "timed out waiting for: {what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Fake `agy acp` script: each `session/prompt` stays open until either superseded by a newer
    /// `session/prompt` (in which case the previous one settles immediately with `end_turn`, matching
    /// `agy acp`'s `FinishSteer`/`Superseded`), `gate` appears, or `session/cancel` cancels it.
    /// Prompts containing `FAIL_STEER` fail immediately with JSON-RPC `-32603` without superseding.
    fn agy_async_script(active_file: &Path, gate: &Path) -> String {
        format!(
            r#"
parent=$$
(
    while [ ! -f '{gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
    cur=$(cat '{active}' 2>/dev/null || true)
    if [ -n "$cur" ] && [ -f '{gate}' ]; then
        rm -f '{active}'
        echo "{{\"jsonrpc\":\"2.0\",\"id\":$cur,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
    fi
) &
watcher=$!
trap 'kill $watcher 2>/dev/null || true' EXIT
while IFS= read -r line; do
    printf '%s\n' "$line" >> "$1"
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/prompt"'*FAIL_STEER*)
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{{\"code\":-32603,\"message\":\"Failed to send user message: invalid\"}}}}"
            ;;
        *'"method":"session/prompt"'*)
            if [ -f '{gate}' ]; then
                echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
            else
                prev=$(cat '{active}' 2>/dev/null || true)
                printf '%s' "$id" > '{active}'
                if [ -n "$prev" ]; then
                    echo "{{\"jsonrpc\":\"2.0\",\"id\":$prev,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
                fi
            fi
            ;;
        *'"method":"session/cancel"'*)
            cur=$(cat '{active}' 2>/dev/null || true)
            rm -f '{active}'
            if [ -n "$cur" ]; then
                echo "{{\"jsonrpc\":\"2.0\",\"id\":$cur,\"result\":{{\"stopReason\":\"cancelled\"}}}}"
            fi
            touch '{gate}'
            ;;
    esac
done
"#,
            active = active_file.display(),
            gate = gate.display()
        )
    }

    #[test]
    fn init_caps_detects_antigravity_prompt_steering_and_strips_untrusted_flag() {
        let agy_init = json!({
            "agentInfo": { "name": "Antigravity ACP Server", "version": "1.5.22" },
            "agentCapabilities": {
                "loadSession": true,
                "_meta": { "antigravity": { "tier": true } }
            }
        });
        let caps = init_caps(&agy_init);
        assert_eq!(caps.get(STEER_PROMPT), Some(&Value::Bool(true)));
        assert_eq!(caps.get(STEERS), None);

        // Name alone (e.g. older `agy acp` 1.5.x before `_meta.antigravity`) still enables it.
        let agy_name_only = json!({
            "agentInfo": { "name": "Antigravity ACP Server", "version": "1.5.0" },
            "agentCapabilities": { "loadSession": true }
        });
        assert_eq!(init_caps(&agy_name_only).get(STEER_PROMPT), Some(&Value::Bool(true)));

        // Non-Antigravity adapters cannot spoof `_steer_prompt`.
        let other = json!({
            "agentInfo": { "name": "other-acp", "version": "1.0.0" },
            "agentCapabilities": { STEER_PROMPT: true }
        });
        assert_eq!(init_caps(&other).get(STEER_PROMPT), None);
    }

    #[test]
    fn can_steer_for_prompt_mode_requires_active_prompt_id_and_supports_handed_over_meta() {
        let acct = "test-can-steer-prompt";
        let (dir, key) = setup(acct, Harness::Antigravity, "while IFS= read -r _; do :; done", json!({ STEER_PROMPT: true }));
        // Not steerable before `prompt_id` is written.
        assert!(!can_steer(&key));
        {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            h.turn = Some(Claim::already_sent());
            h.prompt_id = Some(42);
        }
        assert!(can_steer(&key));
        // Not steerable while another steer is in flight or after cancel.
        let (tx, _rx) = mpsc::channel();
        let cur_turn = state().sessions[&key].turn.clone().unwrap();
        state().sessions.get_mut(&key).unwrap().superseded = Some(SupersededWait {
            prev_turn: cur_turn,
            prev_prompt_id: 42,
            recovery: Arc::new(Mutex::new(HandoffRecovery::default())),
            tx,
        });
        assert!(!can_steer(&key));
        state().sessions.get_mut(&key).unwrap().superseded = None;
        state().sessions.get_mut(&key).unwrap().turn.as_ref().unwrap().mark_cancelled();
        assert!(!can_steer(&key));
        state().sessions.get_mut(&key).unwrap().turn = Some(Claim::already_sent());
        assert!(can_steer(&key));
        // Existing handed-over `agy acp` processes with `_meta.antigravity` in `caps` also work.
        *state().agents[acct].caps.lock().unwrap() = json!({ "_meta": { "antigravity": { "tier": true } } });
        assert!(can_steer(&key));
        *state().agents[acct].caps.lock().unwrap() = json!({});
        assert!(!can_steer(&key));
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn prompt_steer_queued_supersedes_active_prompt_keeps_other_queued_and_drains_after_turn() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-steer-queued";
        let dir = store::test_dir(acct);
        let active = dir.join("active");
        let gate = dir.join("gate");
        let script = agy_async_script(&active, &gate);
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        state().sessions.insert(key.clone(), Hosted { account: acct.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, ..Default::default() });
        let a = account(acct, "antigravity");

        send(&a, &key, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded", 10, || state().sessions[&key].prompt_id.is_some());
        let first_prompt_id = state().sessions[&key].prompt_id.unwrap();
        assert!(can_steer(&key));

        let q1 = send(&a, &key, "still queued", None).unwrap().queued.unwrap();
        let q2 = send(&a, &key, "steer me now", None).unwrap().queued.unwrap();
        assert_eq!(state().sessions[&key].queue.len(), 2);

        let said = steer_queued(&a, &key, &q2, None).unwrap();
        assert_eq!(said.message, "Sent into the turn it's taking.");
        assert!(said.interrupted);
        {
            let st = state();
            let h = &st.sessions[&key];
            assert!(h.running, "superseded prompt must not end the running turn");
            assert!(h.steering.is_none());
            assert!(h.superseded.is_none());
            assert!(h.prompt_id.is_some() && h.prompt_id != Some(first_prompt_id), "prompt_id should advance to the steering prompt");
            let remaining: Vec<&str> = h.queue.iter().map(|m| m.text.as_str()).collect();
            assert_eq!(remaining, vec!["still queued"], "other queued prompts must stay queued until turn ends");
            assert_eq!(h.queue[0].id, q1);
        }

        std::fs::write(&gate, "go").unwrap();
        wait_until("steered turn and queued follow-up finish", 10, || !state().sessions[&key].running);
        assert!(state().sessions[&key].queue.is_empty());
        let lines = heard(&dir);
        let texts: Vec<&str> = lines
            .iter()
            .filter_map(|l| {
                if l.contains("turn 1") { Some("turn 1") }
                else if l.contains("steer me now") { Some("steer me now") }
                else if l.contains("still queued") { Some("still queued") }
                else { None }
            })
            .collect();
        assert_eq!(texts, vec!["turn 1", "steer me now", "still queued"]);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn prompt_steer_supports_reply_box_send_now_and_consecutive_steers() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-steer-consecutive";
        let dir = store::test_dir(acct);
        let active = dir.join("active");
        let gate = dir.join("gate");
        let script = agy_async_script(&active, &gate);
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        state().sessions.insert(key.clone(), Hosted { account: acct.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, ..Default::default() });
        let a = account(acct, "antigravity");
        let cfg = crate::config::Config { accounts: vec![a.clone()], ..Default::default() };
        let mut s = crate::fixtures::session(&key);
        s.harness = Harness::Antigravity;
        s.account = acct.into();
        s.hosted = true;
        s.live = true;
        s.status = crate::model::Status::Working;
        let board = crate::model::Board { lanes: vec![crate::fixtures::lane("/work/r", vec![s])], ..Default::default() };

        send(&a, &key, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded", 10, || state().sessions[&key].prompt_id.is_some());

        // First steer from reply box (Send now).
        let r1 = crate::send::send(&board, &cfg, &key, "steer 1", crate::send::Sender::You, true).unwrap();
        assert_eq!(r1.message, "Sent into the turn it's taking.");
        assert_eq!(r1.queued, None);
        assert!(state().sessions[&key].running);
        let id_after_first = state().sessions[&key].prompt_id.unwrap();

        // Second consecutive steer from queue.
        let q2 = send(&a, &key, "steer 2", None).unwrap().queued.unwrap();
        let r2 = steer_queued(&a, &key, &q2, None).unwrap();
        assert_eq!(r2.message, "Sent into the turn it's taking.");
        assert!(state().sessions[&key].running);
        assert_ne!(state().sessions[&key].prompt_id, Some(id_after_first));

        std::fs::write(&gate, "go").unwrap();
        wait_until("turn finishes after consecutive steers", 10, || !state().sessions[&key].running);
        let lines = heard(&dir);
        assert_eq!(lines.len(), 3, "{lines:?}");
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn prompt_steer_failure_rolls_back_turn_and_restores_queued_message() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-steer-fail";
        let dir = store::test_dir(acct);
        let active = dir.join("active");
        let gate = dir.join("gate");
        let script = agy_async_script(&active, &gate);
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        state().sessions.insert(key.clone(), Hosted { account: acct.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, ..Default::default() });
        let a = account(acct, "antigravity");

        send(&a, &key, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded", 10, || state().sessions[&key].prompt_id.is_some());
        let first_prompt_id = state().sessions[&key].prompt_id.unwrap();

        let q1 = send(&a, &key, "FAIL_STEER bad prompt", None).unwrap().queued.unwrap();
        let q2 = send(&a, &key, "keep me second", None).unwrap().queued.unwrap();

        let err = steer_queued(&a, &key, &q1, None).unwrap_err().to_string();
        assert!(err.contains("Failed to send user message"), "{err}");
        {
            let st = state();
            let h = &st.sessions[&key];
            assert!(h.running, "original turn must stay running after failed steer");
            assert!(h.steering.is_none());
            assert!(h.superseded.is_none());
            assert_eq!(h.prompt_id, Some(first_prompt_id), "prompt_id must roll back to original prompt");
            let ids: Vec<&str> = h.queue.iter().map(|m| m.id.as_str()).collect();
            assert_eq!(ids, vec![q1.as_str(), q2.as_str()], "queued messages must be restored in order");
        }

        state().sessions.get_mut(&key).unwrap().queue.retain(|m| m.id != q1);
        std::fs::write(&gate, "go").unwrap();
        wait_until("original turn and remaining queue finish", 10, || !state().sessions[&key].running);
        assert!(state().sessions[&key].queue.is_empty());
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn prompt_steer_cancel_after_steer_stops_cleanly_and_returns_remaining_queue() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-steer-cancel";
        let dir = store::test_dir(acct);
        let active = dir.join("active");
        let gate = dir.join("gate");
        let script = agy_async_script(&active, &gate);
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        state().sessions.insert(key.clone(), Hosted { account: acct.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, ..Default::default() });
        let a = account(acct, "antigravity");

        send(&a, &key, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded", 10, || state().sessions[&key].prompt_id.is_some());
        let q1 = send(&a, &key, "steer me", None).unwrap().queued.unwrap();
        let _q2 = send(&a, &key, "wait after", None).unwrap().queued.unwrap();

        steer_queued(&a, &key, &q1, None).unwrap();
        cancel(&key).unwrap();
        wait_until("steered turn cancels cleanly", 10, || !state().sessions[&key].running);
        {
            let st = state();
            let h = &st.sessions[&key];
            assert_eq!(h.cut_off, None);
            assert!(h.queue.is_empty());
            assert_eq!(h.returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["wait after"]);
        }
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn prompt_steer_queued_promotes_to_priority_next_when_turn_just_settled() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-steer-settled-promote";
        let (dir, key) = setup(acct, Harness::Antigravity, "while IFS= read -r _; do :; done", json!({ STEER_PROMPT: true }));
        let (q1, q2) = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            let turn = Claim::already_sent();
            turn.mark_settled();
            h.turn = Some(turn);
            h.prompt_id = None;
            (queue::enqueue(h, "first".into(), Some(QueueAuthor::User)), queue::enqueue(h, "second".into(), Some(QueueAuthor::User)))
        };
        let said = steer_queued(&account(acct, "antigravity"), &key, &q2.id, None).unwrap();
        assert!(said.message.contains("goes next"), "{}", said.message);
        assert!(!said.interrupted);
        {
            let st = state();
            let h = &st.sessions[&key];
            assert_eq!(h.priority_next.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![q2.id.as_str()]);
            assert_eq!(h.queue.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![q1.id.as_str()]);
        }
        // A cancelled-settled turn must NOT promote queued messages to priority_next.
        {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            let turn = Claim::already_sent();
            turn.mark_cancelled();
            turn.mark_settled();
            h.turn = Some(turn);
            h.prompt_id = None;
        }
        assert!(steer_queued(&account(acct, "antigravity"), &key, &q1.id, None).is_err());
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn prompt_steer_rollback_finishes_session_when_previous_prompt_settled_concurrently() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-steer-rollback-settled";
        let dir = store::test_dir(acct);
        let active = dir.join("active");
        let gate = dir.join("gate");
        let script = agy_async_script(&active, &gate);
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        let prev_turn = Claim::already_sent();
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                running: true,
                turn: Some(prev_turn),
                prompt_id: Some(99),
                since: 1000,
                ..Default::default()
            },
        );
        let (prep, msg) = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            let _ = queue::enqueue(h, "FAIL_STEER bad".into(), Some(QueueAuthor::User));
            let prep = prep_prompt_steer(h, ag.lease()).unwrap();
            let msg = h.queue.remove(0);
            h.steering = Some(SteerClaim::new(msg.clone(), Vec::new(), Vec::new()));
            let sup = h.superseded.take().unwrap();
            sup.recovery.lock().unwrap().prev_settled = Some(Ok(json!({ "stopReason": "end_turn" })));
            let _ = sup.tx.send(SteerSignal::PreviousSettled);
            prep.new_turn.mark_cancelled();
            (prep, msg)
        };
        let text = msg.text.clone();
        let err = finish_prompt_steer(&key, &text, prep, Some((msg, Vec::new(), Vec::new())), REQUEST_TIMEOUT, &crate::attachments::images_dir(), &crate::attachments::files_dir())
            .unwrap_err()
            .to_string();
        assert!(err.contains("stopping"), "{err}");
        wait_until("previous turn finishes cleanly via Settled fallback", 10, || !state().sessions[&key].running);
        {
            let st = state();
            let h = &st.sessions[&key];
            assert!(h.steering.is_none());
            assert_eq!(h.returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["FAIL_STEER bad"]);
        }
        std::fs::write(&gate, "go").unwrap();
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn send_held_when_another_turn_starts_preserves_id_and_writes_single_copy() {
        let acct = "test-send-held-raced-running";
        let (dir, key) = setup(acct, Harness::Claude, "while IFS= read -r _; do :; done", claude_steer_caps());
        let hosted_path = dir.join("hosted.json");
        let a = account(acct, "claude");
        let orig = queue::make_as("Held prompt".into(), Some(QueueAuthor::User));
        {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            h.remembered = true;
            h.remembered_file = Some(hosted_path.clone());
            h.since = 1000;
            // Another turn is already running while `h.steering` holds the unwritten prompt.
            h.running = true;
            h.steering = Some(SteerClaim::new(orig.clone(), Vec::new(), Vec::new()));
        }
        let sent = send_held(&a, &key, orig.clone(), 0, None).unwrap();
        assert_eq!(sent.queued.as_deref(), Some(orig.id.as_str()), "must preserve original HeldPrompt ID");
        {
            let st = state();
            let h = &st.sessions[&key];
            assert!(h.steering.is_none());
            assert_eq!(h.queue, vec![orig.clone()]);
        }
        // Disk write must contain the prompt exactly once under its original ID, and cold recovery
        // from that file must yield a single runnable copy.
        let saved: Vec<Remembered> = load_remembered_in(&hosted_path, 2000);
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].queue, vec![orig.clone()], "must not duplicate prompt on disk");
        let recovered = saved[0].clone().into_hosted(2000);
        assert_eq!(recovered.queue, vec![orig]);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn prompt_steer_commits_in_flight_to_hosted_json_before_write_and_aborts_on_save_failure() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-steer-durable-inflight";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let active = dir.join("active");
        let gate = dir.join("gate");
        let saw_steer = dir.join("saw_steer");
        let release_steer = dir.join("release_steer");
        let script = format!(
            r#"
parent=$$
(
    while [ ! -f '{gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
    cur=$(cat '{active}' 2>/dev/null || true)
    if [ -n "$cur" ] && [ -f '{gate}' ]; then
        rm -f '{active}'
        echo "{{\"jsonrpc\":\"2.0\",\"id\":$cur,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
    fi
) &
watcher=$!
trap 'kill $watcher 2>/dev/null || true' EXIT
while IFS= read -r line; do
    printf '%s\n' "$line" >> "$1"
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/prompt"'*)
            prev=$(cat '{active}' 2>/dev/null || true)
            if [ -n "$prev" ]; then
                : > '{saw_steer}'
                while [ ! -f '{release_steer}' ]; do sleep 0.02; done
                printf '%s' "$id" > '{active}'
                echo "{{\"jsonrpc\":\"2.0\",\"id\":$prev,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
            else
                printf '%s' "$id" > '{active}'
            fi
            ;;
    esac
done
"#,
            active = active.display(),
            gate = gate.display(),
            saw_steer = saw_steer.display(),
            release_steer = release_steer.display(),
        );
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        let a = account(acct, "antigravity");

        send(&a, &key, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded", 10, || state().sessions[&key].prompt_id.is_some());
        let q1 = send(&a, &key, "steer me once", None).unwrap().queued.unwrap();
        let q2 = send(&a, &key, "stay queued", None).unwrap().queued.unwrap();

        let key_t = key.clone();
        let q1_t = q1.clone();
        let a_t = a.clone();
        let handle = std::thread::spawn(move || steer_queued(&a_t, &key_t, &q1_t, None));

        // Wait until the adapter has received `q1` and is withholding its reply.
        wait_until("adapter received steering prompt", 10, || saw_steer.exists());
        let rows = super::super::remember::load_remembered_in(&hosted_path, 2000);
        let row = rows.iter().find(|r| r.account == acct && r.id == "s1").expect("hosted.json row");
        assert_eq!(row.queue.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![q2.as_str()], "in-flight steered prompt must leave runnable queue on disk before pipe write");
        assert_eq!(row.returned.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![q1.as_str()], "in-flight user prompt sits only in transient returned until confirmed");

        std::fs::write(&release_steer, "go").unwrap();
        let steered = handle.join().unwrap().unwrap();
        assert_eq!(steered.message, "Sent into the turn it's taking.");
        let rows_after = super::super::remember::load_remembered_in(&hosted_path, 2000);
        let row_after = rows_after.iter().find(|r| r.account == acct && r.id == "s1").expect("hosted.json row after delivery");
        assert_eq!(row_after.queue.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![q2.as_str()]);
        assert!(row_after.returned.is_empty());

        // Now make `hosted.json` unwritable: dispatch must abort BEFORE writing `q2` to the pipe.
        let blocker = dir.join("not-a-dir");
        std::fs::write(&blocker, b"x").unwrap();
        let heard_before = heard(&dir).len();
        let pid_before = state().sessions[&key].prompt_id;
        state().sessions.get_mut(&key).unwrap().remembered_file = Some(blocker.join("hosted.json"));
        let err = steer_queued(&a, &key, &q2, None).unwrap_err().to_string();
        assert!(err.contains("Couldn't save queue state"), "{err}");
        assert_eq!(heard(&dir).len(), heard_before, "must not write to adapter pipe when pre-write save fails");
        {
            let st = state();
            let h = &st.sessions[&key];
            assert_eq!(h.prompt_id, pid_before);
            assert_eq!(h.queue.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![q2.as_str()]);
            assert!(h.steering.is_none());
            assert!(h.superseded.is_none());
        }

        state().sessions.get_mut(&key).unwrap().remembered_file = Some(hosted_path);
        state().sessions.get_mut(&key).unwrap().queue.clear();
        std::fs::write(&gate, "go").unwrap();
        wait_until("turn finishes cleanly", 10, || !state().sessions[&key].running);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn prompt_steer_timeout_keeps_ownership_unresolved_and_delayed_rejection_restores_original_turn() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-steer-timeout-delayed-reject";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let active = dir.join("active");
        let gate = dir.join("gate");
        let saw_steer = dir.join("saw_steer");
        let reject_gate = dir.join("reject_gate");
        let script = format!(
            r#"
parent=$$
(
    while [ ! -f '{gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
    cur=$(cat '{active}' 2>/dev/null || true)
    if [ -n "$cur" ] && [ -f '{gate}' ]; then
        rm -f '{active}'
        echo "{{\"jsonrpc\":\"2.0\",\"id\":$cur,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
    fi
) &
watcher=$!
trap 'kill $watcher 2>/dev/null || true' EXIT
while IFS= read -r line; do
    printf '%s\n' "$line" >> "$1"
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/prompt"'*)
            prev=$(cat '{active}' 2>/dev/null || true)
            if [ -n "$prev" ]; then
                : > '{saw_steer}'
                (
                    while [ ! -f '{reject_gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
                    if [ -f '{reject_gate}' ]; then
                        echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{{\"code\":-32603,\"message\":\"delayed reject\"}}}}"
                    fi
                ) &
            else
                printf '%s' "$id" > '{active}'
            fi
            ;;
    esac
done
"#,
            active = active.display(),
            gate = gate.display(),
            saw_steer = saw_steer.display(),
            reject_gate = reject_gate.display(),
        );
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        let a = account(acct, "antigravity");

        send(&a, &key, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded", 10, || state().sessions[&key].prompt_id.is_some());
        let first_prompt_id = state().sessions[&key].prompt_id.unwrap();
        let q1 = send(&a, &key, "slow steer", None).unwrap().queued.unwrap();

        let err = steer_queued_with(&a, &key, &q1, None, Duration::from_millis(200), &dir, &dir, Unsteered::GoesNext).unwrap_err().to_string();
        assert!(err.contains("Couldn't confirm Send now"), "{err}");
        wait_until("adapter saw slow steer", 10, || saw_steer.exists());
        {
            let st = state();
            let h = &st.sessions[&key];
            assert!(h.running, "turn must remain running after timeout");
            assert!(h.superseded.is_some(), "ownership must remain unresolved while neither request has settled");
            assert!(h.steering.as_ref().is_some_and(|s| s.msg.id == q1 && s.written), "prompt must stay with unresolved handoff outside runnable queue");
        }
        // On disk while unresolved, `q1` is outside automatic replay (`queue`) and recoverable in `returned`.
        let rows_mid = load_remembered_in(&hosted_path, 2000);
        let row_mid = rows_mid.iter().find(|r| r.account == acct && r.id == "s1").expect("hosted.json row while timed out");
        assert!(row_mid.queue.is_empty(), "timed-out prompt must stay outside runnable queue: {:?}", row_mid.queue);
        assert_eq!(row_mid.returned.iter().map(|m| (m.id.as_str(), m.text.as_str())).collect::<Vec<_>>(), vec![(q1.as_str(), "slow steer")]);

        // Now adapter sends a delayed rejection for the steer while the original prompt is still running.
        std::fs::write(&reject_gate, "go").unwrap();
        wait_until("delayed rejection restores original prompt ownership and rejected prompt", 10, || {
            let st = state();
            let h = &st.sessions[&key];
            h.superseded.is_none() && h.steering.is_none() && h.prompt_id == Some(first_prompt_id)
        });
        {
            let st = state();
            let h = &st.sessions[&key];
            assert!(h.running, "delayed steer rejection must NOT end the still-running original turn");
            assert_eq!(
                h.queue.iter().map(|m| (m.id.as_str(), m.text.as_str())).collect::<Vec<_>>(),
                vec![(q1.as_str(), "slow steer")],
                "delayed rejection must restore the prompt's ID and text exactly once",
            );
        }

        state().sessions.get_mut(&key).unwrap().queue.clear();
        std::fs::write(&gate, "go").unwrap();
        wait_until("original turn settles cleanly", 10, || !state().sessions[&key].running);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn prompt_steer_adapter_exit_with_both_requests_outstanding_reports_error() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-steer-adapter-exit";
        let dir = store::test_dir(acct);
        let active = dir.join("active");
        let script = format!(
            r#"
while IFS= read -r line; do
    printf '%s\n' "$line" >> "$1"
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/prompt"'*)
            if [ -f '{active}' ]; then
                exit 1
            else
                printf '%s' "$id" > '{active}'
            fi
            ;;
    esac
done
"#,
            active = active.display(),
        );
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        state().sessions.insert(key.clone(), Hosted { account: acct.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, ..Default::default() });
        let a = account(acct, "antigravity");

        send(&a, &key, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded", 10, || state().sessions[&key].prompt_id.is_some());
        let q1 = send(&a, &key, "steer during crash", None).unwrap().queued.unwrap();

        let err = steer_queued(&a, &key, &q1, None).unwrap_err().to_string();
        assert!(err.contains("Couldn't confirm Send now"), "adapter exit must not claim delivery succeeded: {err}");
        wait_until("session ends after adapter exit", 10, || !state().sessions[&key].running);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn prompt_steer_write_respects_deadline_when_adapter_stops_reading_stdin() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-steer-write-deadline";
        let dir = store::test_dir(acct);
        let read_one = dir.join("read_one");
        let gate = dir.join("gate");
        // Reads the first `session/prompt` and then stops reading stdin until `gate` appears,
        // filling the OS pipe buffer on a large steering prompt.
        let script = format!(
            r#"
IFS= read -r line
printf '%s\n' "$line" >> "$1"
: > '{read_one}'
while [ ! -f '{gate}' ]; do sleep 0.05; done
"#,
            read_one = read_one.display(),
            gate = gate.display(),
        );
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        state().sessions.insert(key.clone(), Hosted { account: acct.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, ..Default::default() });
        let a = account(acct, "antigravity");

        send(&a, &key, "turn 1", None).unwrap();
        wait_until("adapter read turn 1 and stopped reading stdin", 10, || read_one.exists() && state().sessions[&key].prompt_id.is_some());
        let big = "x".repeat(300_000);
        let q1 = send(&a, &key, &big, None).unwrap().queued.unwrap();

        let err = steer_queued_with(&a, &key, &q1, None, Duration::from_millis(200), &dir, &dir, Unsteered::GoesNext).unwrap_err().to_string();
        assert!(err.contains("Couldn't confirm Send now") || err.contains("timed out") || err.contains("reading its input"), "{err}");
        assert!(!gate.exists(), "write must time out while adapter is still stalled");

        std::fs::write(&gate, "go").unwrap();
        wait_until("turn ends once stalled adapter exits", 10, || !state().sessions[&key].running);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn prompt_steer_stop_during_handshake_preserves_fifo_draft_order() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-steer-stop-fifo";
        let dir = store::test_dir(acct);
        let active = dir.join("active");
        let gate = dir.join("gate");
        let script = agy_async_script(&active, &gate);
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        state().sessions.insert(key.clone(), Hosted { account: acct.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, ..Default::default() });
        let a = account(acct, "antigravity");

        send(&a, &key, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded", 10, || state().sessions[&key].prompt_id.is_some());
        let qa = send(&a, &key, "Draft A", None).unwrap().queued.unwrap();
        let qb = send(&a, &key, "Draft B", None).unwrap().queued.unwrap();

        // Enter the pre-write handshake with A selected while B waits behind it.
        let (prep, msg_a, after_ids) = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            let prep = prep_prompt_steer(h, ag.lease()).unwrap();
            let after_ids: Vec<String> = h.queue[1..].iter().map(|m| m.id.clone()).collect();
            let msg_a = h.queue.remove(0);
            assert_eq!(msg_a.id, qa);
            assert_eq!(after_ids, vec![qb.clone()]);
            h.steering = Some(SteerClaim::new(msg_a.clone(), Vec::new(), after_ids.clone()));
            (prep, msg_a, after_ids)
        };

        // User hits Stop before A writes: B must stay deferred until A's handshake resolves so no
        // window can observe or acknowledge B ahead of A.
        cancel(&key).unwrap();
        {
            let st = state();
            let h = &st.sessions[&key];
            assert!(h.returned.is_empty(), "B must not be exposed in h.returned ahead of A");
            let deferred: Vec<&str> = h.steering.as_ref().unwrap().deferred_returned.iter().map(|m| m.text.as_str()).collect();
            assert_eq!(deferred, vec!["Draft B"]);
        }

        let text = msg_a.text.clone();
        let err = finish_prompt_steer(&key, &text, prep, Some((msg_a, Vec::new(), after_ids)), REQUEST_TIMEOUT, &dir, &dir).unwrap_err().to_string();
        assert!(err.contains("stopping"), "{err}");
        wait_until("cancelled turn settles", 10, || !state().sessions[&key].running);
        {
            let st = state();
            let h = &st.sessions[&key];
            assert!(h.steering.is_none());
            assert!(h.queue.is_empty());
            let returned: Vec<&str> = h.returned.iter().map(|m| m.text.as_str()).collect();
            assert_eq!(returned, vec!["Draft A", "Draft B"], "Stop during handshake must preserve [A, B] FIFO order");
        }
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn stop_after_turn_already_idle_blocks_delayed_direct_and_queued_steer_fallbacks() {
        for (tag, outcome) in [("pr", "promptRequired"), ("failed", "failed")] {
            let acct = format!("test-stop-idle-direct-{tag}");
            let dir = store::test_dir(&acct);
            let saw = dir.join("saw");
            let gate = dir.join("gate");
            let script = format!(
                r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"_session/steering"'*) touch '{}'; while [ ! -f '{}' ]; do sleep 0.02; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"outcome\":\"{outcome}\"}}}}";; *'"method":"session/prompt"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
                saw.display(),
                gate.display(),
            );
            let _ = super::super::NOTIFY.set(Box::new(|_| {}));
            let key = key_of(Harness::Claude, &acct, "s1");
            let ag = stand_in(&acct, &script, &dir);
            *ag.caps.lock().unwrap() = claude_steer_caps();
            let orig_turn = Claim::already_sent();
            state().sessions.insert(
                key.clone(),
                Hosted { account: acct.clone(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, running: true, turn: Some(orig_turn), ..Default::default() },
            );
            let a = account(&acct, "claude");
            let cfg = crate::config::Config { accounts: vec![a], ..Default::default() };
            let mut s = crate::fixtures::session(&key);
            s.harness = Harness::Claude;
            s.account = acct.clone();
            s.hosted = true;
            s.live = true;
            s.status = crate::model::Status::Working;
            let board = crate::model::Board { lanes: vec![crate::fixtures::lane("/work/r", vec![s])], ..Default::default() };
            let key_bg = key.clone();
            let t = std::thread::spawn(move || crate::send::send(&board, &cfg, &key_bg, "Do not restart after stop", crate::send::Sender::You, true));
            wait_until("adapter saw direct steer", 5, || saw.exists());
            // Original turn finishes cleanly BEFORE Stop arrives on the loaded idle session.
            {
                let mut st = state();
                let h = st.sessions.get_mut(&key).unwrap();
                h.running = false;
                h.turn = None;
            }
            cancel(&key).unwrap();
            assert_eq!(state().sessions[&key].cancelling, 0, "cancel completed on idle session");
            std::fs::write(&gate, "go").unwrap();
            let err = t.join().unwrap().unwrap_err().to_string();
            assert!(err.contains("stopped"), "{tag}: {err}");
            assert!(!heard(&dir).iter().any(|l| l.contains("\"session/prompt\"")), "{tag}: must not restart stopped session: {:?}", heard(&dir));
            cleanup(&acct, &key, &dir);
        }

        // Same race for queued steering (`steer_queued`): turn finishes cleanly, Stop completes
        // while idle (`h.cancelling == 0`), then delayed `promptRequired` arrives.
        let acct = "test-stop-idle-queued";
        let dir = store::test_dir(acct);
        let saw = dir.join("saw");
        let gate = dir.join("gate");
        let script = format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"_session/steering"'*) touch '{}'; while [ ! -f '{}' ]; do sleep 0.02; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"outcome\":\"promptRequired\"}}}}";; *'"method":"session/prompt"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            saw.display(),
            gate.display(),
        );
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let key = key_of(Harness::Claude, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = claude_steer_caps();
        let orig_turn = Claim::already_sent();
        state().sessions.insert(
            key.clone(),
            Hosted { account: acct.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, running: true, turn: Some(orig_turn), ..Default::default() },
        );
        let qa = queue::enqueue(state().sessions.get_mut(&key).unwrap(), "Queued prompt".into(), Some(QueueAuthor::User));
        let a = account(acct, "claude");
        let key_bg = key.clone();
        let id_bg = qa.id.clone();
        let t = std::thread::spawn(move || steer_queued(&a, &key_bg, &id_bg, None));
        wait_until("adapter saw queued steer", 5, || saw.exists());
        {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            h.running = false;
            h.turn = None;
        }
        cancel(&key).unwrap();
        assert_eq!(state().sessions[&key].cancelling, 0);
        std::fs::write(&gate, "go").unwrap();
        let err = t.join().unwrap().unwrap_err().to_string();
        assert!(err.contains("stopped"), "{err}");
        assert!(!heard(&dir).iter().any(|l| l.contains("\"session/prompt\"")), "must not restart stopped session: {:?}", heard(&dir));
        assert_eq!(state().sessions[&key].returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["Queued prompt"]);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn steer_queued_prompt_required_priority_next_surfaces_write_failure() {
        let acct = "test-steer-prio-write-fail";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let saw = dir.join("saw");
        let gate = dir.join("gate");
        let script = format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"_session/steering"'*) touch '{}'; while [ ! -f '{}' ]; do sleep 0.02; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"outcome\":\"promptRequired\"}}}}";; esac; done"#,
            saw.display(),
            gate.display(),
        );
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let key = key_of(Harness::Claude, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = claude_steer_caps();
        let orig_turn = Claim::already_sent();
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                running: true,
                turn: Some(orig_turn),
                since: 1000,
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        let (user_msg, review, review2) = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            let user_msg = queue::enqueue(h, "User waiting".into(), Some(QueueAuthor::User));
            let review = queue::enqueue(h, crate::send::by_codealong("Automated PR review 1"), Some(QueueAuthor::Codealong));
            let review2 = queue::enqueue(h, crate::send::by_codealong("Automated PR review 2"), Some(QueueAuthor::Codealong));
            (user_msg, review, review2)
        };
        let a = account(acct, "claude");
        let key_bg = key.clone();
        let id_bg = review.id.clone();
        let t = std::thread::spawn(move || steer_queued(&a, &key_bg, &id_bg, None));
        wait_until("pre-write persisted and adapter saw steer", 5, || saw.exists());
        // Inject a one-shot write failure for the post-`promptRequired` `PriorityNext` save so
        // rollback's `note_queue_locked` succeeds and re-persists the restored queue to disk.
        super::super::remember::set_write_queue_hook(
            hosted_path.clone(),
            Some(Box::new(|| Some(Err(anyhow!("simulated transient disk failure"))))),
        );
        std::fs::write(&gate, "go").unwrap();
        let err = t.join().unwrap().unwrap_err().to_string();
        assert!(err.contains("Couldn't save queue state") && err.contains("simulated transient disk failure"), "must surface original persistence error after promptRequired: {err}");
        {
            let st = state();
            let h = &st.sessions[&key];
            assert!(h.steering.is_none());
            assert!(h.priority_next.is_empty(), "failed write must undo move into priority_next");
            let ids: Vec<&str> = h.queue.iter().map(|m| m.id.as_str()).collect();
            assert_eq!(ids, vec![user_msg.id.as_str(), review.id.as_str(), review2.id.as_str()], "must restore prompt at its original position in queue");
        }
        // Reloading `hosted.json` after the one-shot write failure must still contain the restored
        // automated review in exact order (never dropped by the earlier pre-write claim).
        let saved = load_remembered_in(&hosted_path, 2000);
        assert_eq!(saved.len(), 1);
        assert!(saved[0].priority_next_ids.is_empty());
        assert!(saved[0].returned.is_empty());
        let saved_ids: Vec<&str> = saved[0].queue.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(saved_ids, vec![user_msg.id.as_str(), review.id.as_str(), review2.id.as_str()], "restored queue must be persisted back to hosted.json");
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn handover_waits_for_pending_priority_next_write_and_receives_original_queue_on_failure() {
        let acct = "test-steer-prio-handover-race";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let saw = dir.join("saw");
        let gate = dir.join("gate");
        // Keep turn 1's `session/prompt` open (so the session has a real pending `prompt_id` and
        // is completely handover-eligible except for `h.steering`), and reply `promptRequired` to
        // `_session/steering` once `gate` appears.
        let script = format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"_session/steering"'*) touch '{}'; while [ ! -f '{}' ]; do sleep 0.02; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"outcome\":\"promptRequired\"}}}}";; esac; done"#,
            saw.display(),
            gate.display(),
        );
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let key = key_of(Harness::Claude, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = claude_steer_caps();
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        let a = account(acct, "claude");
        send(&a, &key, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded", 10, || state().sessions[&key].prompt_id.is_some());
        let orig_turn = state().sessions[&key].turn.clone();

        let (user_msg, review1, review2) = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            let u = queue::enqueue(h, "User waiting".into(), Some(QueueAuthor::User));
            let r1 = queue::enqueue(h, crate::send::by_codealong("Automated PR review 1"), Some(QueueAuthor::Codealong));
            let r2 = queue::enqueue(h, crate::send::by_codealong("Automated PR review 2"), Some(QueueAuthor::Codealong));
            (u, r1, r2)
        };
        let key_bg = key.clone();
        let id_bg = review1.id.clone();
        let a_bg = a.clone();
        let t = std::thread::spawn(move || steer_queued(&a_bg, &key_bg, &id_bg, None));
        wait_until("pre-write persisted and adapter saw steer", 5, || saw.exists());

        // Pause inside `write_queue` for the `Next::PriorityNext` commit so a SINGLE concurrent
        // `hand_over_matching` call runs while the write is in flight, then fail the write.
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        super::super::remember::set_write_queue_hook(
            hosted_path.clone(),
            Some(Box::new(move || {
                let _ = entered_tx.send(());
                let _ = release_rx.recv();
                Some(Err(anyhow!("disk failed during handover")))
            })),
        );
        std::fs::write(&gate, "go").unwrap();
        entered_rx.recv_timeout(Duration::from_secs(5)).expect("entered PriorityNext write_queue");

        // While the `PriorityNext` write is pending, `h.steering` is the ONLY thing holding back
        // handover (`running == true` with a real pending `prompt_id`), and `h.priority_next` is
        // still empty. Spawn ONE concurrent `hand_over_matching` call that waits until rollback
        // clears `h.steering` and then snapshots the session.
        assert!(state().sessions[&key].steering.is_some(), "steering claim must stay visible to handover during write_queue");
        assert!(state().sessions[&key].priority_next.is_empty(), "priority_next must not be mutated before write_queue succeeds");
        let (ho_done_tx, ho_done_rx) = mpsc::channel();
        let acct_ho = acct.to_string();
        let ho_thread = std::thread::spawn(move || {
            let handed = super::super::handover::hand_over_matching(|a| a == acct_ho);
            let _ = ho_done_tx.send(());
            handed
        });
        assert!(ho_done_rx.recv_timeout(Duration::from_millis(80)).is_err(), "handover must wait while PriorityNext write is pending");

        // Fail the write -> rollback clears `h.steering`, restores original queue order, and that
        // SAME concurrent `hand_over_matching` call immediately receives the original queue.
        let _ = release_tx.send(());
        let err = t.join().unwrap().unwrap_err().to_string();
        assert!(err.contains("disk failed during handover"), "{err}");
        let mut handed = ho_thread.join().unwrap();
        assert_eq!(handed.len(), 1, "single concurrent handover must succeed once rollback completes");
        let wire = serde_json::to_value(&handed[0]).unwrap();
        let sess = &wire["sessions"][0];
        assert!(sess.get("priority_next_ids").is_none(), "replacement must not receive priority_next_ids after failed write: {sess}");
        let handed_ids: Vec<&str> = sess["queued_items"].as_array().unwrap().iter().map(|m| m["id"].as_str().unwrap()).collect();
        assert_eq!(handed_ids, vec![user_msg.id.as_str(), review1.id.as_str(), review2.id.as_str()], "replacement must receive original queue order");
        let h0 = &mut handed[0];
        for fd in [&mut h0.stdin_fd, &mut h0.stdout_fd] {
            if *fd >= 0 {
                // SAFETY: test owns the handed fds and closes them cleanly.
                unsafe { crate::os::pty::close(*fd) };
                *fd = -1;
            }
        }

        // Verify clean turn end during `HANDING_OVER` (`running = false`, `handing_over = true`)
        // restores an automated prompt into `h.queue` instead of discarding it.
        let mut clean_ho = Hosted {
            running: false,
            turn: None,
            queue: vec![
                queue::HeldPrompt { id: user_msg.id.clone(), at: user_msg.at, text: "User waiting".into(), author: Some(QueueAuthor::User), bot_voice: false },
                queue::HeldPrompt { id: review2.id.clone(), at: review2.at, text: crate::send::by_codealong("Automated PR review 2"), author: Some(QueueAuthor::Codealong), bot_voice: false },
            ],
            ..Default::default()
        };
        let r1_held = queue::HeldPrompt { id: review1.id.clone(), at: review1.at, text: crate::send::by_codealong("Automated PR review 1"), author: Some(QueueAuthor::Codealong), bot_voice: false };
        clean_ho.steering = Some(SteerClaim::new(r1_held.clone(), vec![user_msg.id.clone()], vec![review2.id.clone()]));
        rollback_steer_claim(&mut clean_ho, r1_held, &[user_msg.id.clone()], &[review2.id.clone()], &orig_turn, 0, true);
        assert!(clean_ho.steering.is_none());
        let ids: Vec<&str> = clean_ho.queue.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, vec![user_msg.id.as_str(), review1.id.as_str(), review2.id.as_str()], "clean handover turn end must keep automated prompt queued for replacement server");

        // Verify adapter `stopReason == "cancelled"` without local Stop marks the claim cancelled
        // so handover rollback puts a user draft in `returned` with nothing runnable left in `queue`.
        let cancelled_turn = Claim::already_sent();
        let mut cancelled_ho = Hosted { running: true, turn: Some(cancelled_turn.clone()), ..Default::default() };
        let user_draft = queue::make_as("Draft during adapter cancel".into(), Some(QueueAuthor::User));
        cancelled_ho.steering = Some(SteerClaim::new(user_draft.clone(), Vec::new(), Vec::new()));
        super::super::finish_turn_fields(&mut cancelled_ho, &cancelled_turn, &Ok(json!({ "stopReason": "cancelled" })), false, Some(1000), 1100);
        cancelled_ho.running = false;
        cancelled_ho.turn = None;
        assert!(cancelled_ho.error.is_none() && cancelled_ho.cancel_gen == 0);
        rollback_steer_claim(&mut cancelled_ho, user_draft.clone(), &[], &[], &Some(cancelled_turn), 0, true);
        assert!(cancelled_ho.queue.is_empty(), "adapter-cancelled turn must not leave runnable prompts for replacement server");
        assert_eq!(cancelled_ho.returned, vec![user_draft.into_wire()]);

        cleanup(acct, &key, &dir);
    }

    #[test]
    fn prompt_steer_prewrite_settled_priority_next_rolls_back_on_save_failure() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-prewrite-prio-save-fail";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let active = dir.join("active");
        let finish_gate = dir.join("finish_gate");
        let script = format!(
            r#"
parent=$$
(
    while [ ! -f '{finish_gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
    cur=$(cat '{active}' 2>/dev/null || true)
    if [ -n "$cur" ] && [ -f '{finish_gate}' ]; then
        rm -f '{active}'
        echo "{{\"jsonrpc\":\"2.0\",\"id\":$cur,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
    fi
) &
watcher=$!
trap 'kill $watcher 2>/dev/null || true' EXIT
while IFS= read -r line; do
    printf '%s\n' "$line" >> "$1"
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/prompt"'*)
            if [ ! -f '{finish_gate}' ] && [ ! -f '{active}' ]; then
                printf '%s' "$id" > '{active}'
            else
                echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
            fi
            ;;
    esac
done
"#,
            active = active.display(),
            finish_gate = finish_gate.display(),
        );
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        let a = account(acct, "antigravity");
        send(&a, &key, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded", 10, || state().sessions[&key].prompt_id.is_some());
        let first_prompt_id = state().sessions[&key].prompt_id.unwrap();

        let (prep, r1_msg, before_ids, after_ids) = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            let _ = queue::enqueue(h, "User waiting".into(), Some(QueueAuthor::User));
            let _ = queue::enqueue(h, crate::send::by_codealong("Selected review 1"), Some(QueueAuthor::Codealong));
            let _ = queue::enqueue(h, crate::send::by_codealong("Review 2"), Some(QueueAuthor::Codealong));
            let prep = prep_prompt_steer(h, ag.lease()).unwrap();
            let before_ids: Vec<String> = h.queue[..1].iter().map(|m| m.id.clone()).collect();
            let after_ids: Vec<String> = h.queue[2..].iter().map(|m| m.id.clone()).collect();
            let r1_msg = h.queue.remove(1);
            h.steering = Some(SteerClaim::written(r1_msg.clone(), before_ids.clone(), after_ids.clone()));
            (prep, r1_msg, before_ids, after_ids)
        };
        // Settle turn 1 cleanly BEFORE `finish_prompt_steer` writes, so it enters the pre-write
        // settled `priority_next` promotion branch; inject a one-shot save failure on that branch.
        std::fs::write(&finish_gate, "go").unwrap();
        wait_until("turn 1 settled cleanly", 10, || !ag.client.pending_ids().contains(&first_prompt_id) && state().sessions[&key].superseded.is_none());
        super::super::remember::set_write_queue_hook(
            hosted_path.clone(),
            Some(Box::new(|| Some(Err(anyhow!("simulated prompt-steer prio write failure"))))),
        );
        let text = r1_msg.text.clone();
        let err = finish_prompt_steer(&key, &text, prep, Some((r1_msg.clone(), before_ids, after_ids)), REQUEST_TIMEOUT, &dir, &dir).unwrap_err().to_string();
        assert!(err.contains("Couldn't save queue state") && err.contains("simulated prompt-steer prio write failure"), "{err}");
        assert!(state().sessions[&key].priority_next.is_empty(), "failed write must not leave prompt in priority_next");
        wait_until("turn settles and drains restored queue", 10, || !state().sessions[&key].running && state().sessions[&key].queue.is_empty());
        let lines = heard(&dir);
        let r1_pos = lines.iter().position(|l| l.contains("Selected review 1")).expect("restored review ran");
        let r2_pos = lines.iter().position(|l| l.contains("Review 2")).expect("Review 2 ran");
        assert!(r1_pos < r2_pos || lines[r1_pos].find("Selected review 1").unwrap() < lines[r1_pos].find("Review 2").unwrap(), "order preserved: {lines:?}");
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn superseded_steered_review_is_dropped_on_both_rollback_after_dequeue_and_prompt_required() {
        let old_review_text = crate::send::by_codealong(
            "Codex reviewed your pull request #99 “Fix steer” (https://github.com/codealong/codealong/pull/99) at 1111111, as gwen has another agent review the pull requests their sessions open. Its review is in [r1.md](files/a/r1.md).",
        );
        let new_review_text = crate::send::by_codealong(
            "Codex reviewed your pull request #99 “Fix steer” (https://github.com/codealong/codealong/pull/99) at 2222222, as gwen has another agent review the pull requests their sessions open. Its review is in [r2.md](files/b/r2.md).",
        );

        // Case 1: newer review B enqueues AND is popped (`take_next`) before older review A fails;
        // A must still be dropped because `SteerClaim::superseded` recorded the replacement.
        let acct1 = "test-steer-superseded-after-dequeue";
        let dir1 = store::test_dir(acct1);
        let saw1 = dir1.join("saw");
        let gate1 = dir1.join("gate");
        let script1 = format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"_session/steering"'*) touch '{}'; while [ ! -f '{}' ]; do sleep 0.02; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"outcome\":\"failed\"}}}}";; esac; done"#,
            saw1.display(),
            gate1.display(),
        );
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let key1 = key_of(Harness::Claude, acct1, "s1");
        let ag1 = stand_in(acct1, &script1, &dir1);
        *ag1.caps.lock().unwrap() = claude_steer_caps();
        state().sessions.insert(
            key1.clone(),
            Hosted { account: acct1.into(), id: "s1".into(), cwd: dir1.to_string_lossy().into_owned(), loaded: true, running: true, turn: Some(Claim::already_sent()), ..Default::default() },
        );
        let r_old1 = queue::enqueue(state().sessions.get_mut(&key1).unwrap(), old_review_text.clone(), Some(QueueAuthor::Codealong));
        let a1 = account(acct1, "claude");
        let key1_bg = key1.clone();
        let id1_bg = r_old1.id.clone();
        let t1 = std::thread::spawn(move || steer_queued(&a1, &key1_bg, &id1_bg, None));
        wait_until("adapter saw steer for old review 1", 5, || saw1.exists());
        {
            let mut st = state();
            let h = st.sessions.get_mut(&key1).unwrap();
            let _ = queue::enqueue(h, new_review_text.clone(), Some(QueueAuthor::Codealong));
            // Pop newer review B so it has already left `h.queue` when A rolls back.
            let popped = queue::take_next(h).unwrap();
            assert!(popped.contains("2222222"));
            assert!(h.queue.is_empty());
        }
        std::fs::write(&gate1, "go").unwrap();
        assert!(t1.join().unwrap().is_err());
        assert!(state().sessions[&key1].queue.is_empty(), "stale superseded review must not be restored after newer review left queue");
        cleanup(acct1, &key1, &dir1);

        // Case 2: newer review B enqueues while older review A is in flight, then adapter replies
        // `promptRequired`; A must NOT be promoted into `priority_next` alongside queued B.
        let acct2 = "test-steer-superseded-prompt-required";
        let dir2 = store::test_dir(acct2);
        let saw2 = dir2.join("saw");
        let gate2 = dir2.join("gate");
        let script2 = format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"_session/steering"'*) touch '{}'; while [ ! -f '{}' ]; do sleep 0.02; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"outcome\":\"promptRequired\"}}}}";; esac; done"#,
            saw2.display(),
            gate2.display(),
        );
        let key2 = key_of(Harness::Claude, acct2, "s1");
        let ag2 = stand_in(acct2, &script2, &dir2);
        *ag2.caps.lock().unwrap() = claude_steer_caps();
        state().sessions.insert(
            key2.clone(),
            Hosted { account: acct2.into(), id: "s1".into(), cwd: dir2.to_string_lossy().into_owned(), loaded: true, running: true, turn: Some(Claim::already_sent()), ..Default::default() },
        );
        let r_old2 = queue::enqueue(state().sessions.get_mut(&key2).unwrap(), old_review_text, Some(QueueAuthor::Codealong));
        let a2 = account(acct2, "claude");
        let key2_bg = key2.clone();
        let id2_bg = r_old2.id.clone();
        let t2 = std::thread::spawn(move || steer_queued(&a2, &key2_bg, &id2_bg, None));
        wait_until("adapter saw steer for old review 2", 5, || saw2.exists());
        let r_new2 = queue::enqueue(state().sessions.get_mut(&key2).unwrap(), new_review_text, Some(QueueAuthor::Codealong));
        std::fs::write(&gate2, "go").unwrap();
        let err = t2.join().unwrap().unwrap_err().to_string();
        assert!(err.contains(queue::REPLACED), "{err}");
        {
            let st = state();
            let h = &st.sessions[&key2];
            assert!(h.priority_next.is_empty(), "superseded review must not be promoted into priority_next");
            assert_eq!(h.queue.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![r_new2.id.as_str()]);
        }
        cleanup(acct2, &key2, &dir2);
    }

    #[test]
    fn stop_while_steering_sole_user_draft_preserves_order_with_concurrent_enqueue() {
        let acct = "test-stop-steer-sole-draft-order";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let saw = dir.join("saw");
        let gate = dir.join("gate");
        let script = format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"_session/steering"'*) touch '{}'; while [ ! -f '{}' ]; do sleep 0.02; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"outcome\":\"promptRequired\"}}}}";; esac; done"#,
            saw.display(),
            gate.display(),
        );
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let key = key_of(Harness::Claude, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = claude_steer_caps();
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                running: true,
                turn: Some(Claim::already_sent()),
                since: 1000,
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        // A is the sole user draft when steered (`before_ids = []`, `after_ids = []`).
        let qa = queue::enqueue(state().sessions.get_mut(&key).unwrap(), "Draft A".into(), Some(QueueAuthor::User));
        let a = account(acct, "claude");
        let key_bg = key.clone();
        let id_bg = qa.id.clone();
        let t = std::thread::spawn(move || steer_queued(&a, &key_bg, &id_bg, None));
        wait_until("adapter saw steer for sole draft A", 5, || saw.exists());
        // B enqueues while A's RPC is in flight, then Stop defers B.
        let _qb = queue::enqueue(state().sessions.get_mut(&key).unwrap(), "Draft B".into(), Some(QueueAuthor::User));
        cancel(&key).unwrap();

        // Reloading `hosted.json` must already have `[Draft A, Draft B]` in exact FIFO order.
        let saved = load_remembered_in(&hosted_path, 2000);
        let disk_texts: Vec<&str> = saved[0].returned.iter().map(|m| m.text.as_str()).collect();
        assert_eq!(disk_texts, vec!["Draft A", "Draft B"], "disk recovery snapshot must preserve [A, B]");

        std::fs::write(&gate, "go").unwrap();
        let err = t.join().unwrap().unwrap_err().to_string();
        assert!(err.contains("stopped"), "{err}");
        let live_texts: Vec<String> = state().sessions[&key].returned.iter().map(|m| m.text.clone()).collect();
        assert_eq!(live_texts, vec!["Draft A", "Draft B"], "live returned drafts must preserve [A, B]");
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn restore_relative_preserves_slot_after_in_place_review_replacement() {
        let acct = "test-steer-rollback-review-slot";
        let dir = store::test_dir(acct);
        let saw = dir.join("saw");
        let gate = dir.join("gate");
        let script = format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"_session/steering"'*) touch '{}'; while [ ! -f '{}' ]; do sleep 0.02; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"outcome\":\"failed\"}}}}";; esac; done"#,
            saw.display(),
            gate.display(),
        );
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let key = key_of(Harness::Claude, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = claude_steer_caps();
        state().sessions.insert(
            key.clone(),
            Hosted { account: acct.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, running: true, turn: Some(Claim::already_sent()), ..Default::default() },
        );
        let review_a_old = crate::send::by_codealong(
            "Codex reviewed your pull request #77 “Slot test” (https://github.com/codealong/codealong/pull/77) at 1111111, as gwen has another agent review the pull requests their sessions open. Its review is in [r1.md](files/a/r1.md).",
        );
        let review_a_new = crate::send::by_codealong(
            "Codex reviewed your pull request #77 “Slot test” (https://github.com/codealong/codealong/pull/77) at 2222222, as gwen has another agent review the pull requests their sessions open. Its review is in [r2.md](files/b/r2.md).",
        );
        let (_ra_old, auto_b) = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            let ra = queue::enqueue(h, review_a_old, Some(QueueAuthor::Codealong));
            let ab = queue::enqueue(h, crate::send::by_codealong("Automated B"), Some(QueueAuthor::Codealong));
            (ra, ab)
        };
        let a = account(acct, "claude");
        let key_bg = key.clone();
        let id_bg = auto_b.id.clone();
        let t = std::thread::spawn(move || steer_queued(&a, &key_bg, &id_bg, None));
        wait_until("adapter saw steer for Automated B", 5, || saw.exists());
        // Replace review A in place with a newer review for PR #77 (different ID, same PR URL).
        let ra_new = queue::enqueue(state().sessions.get_mut(&key).unwrap(), review_a_new, Some(QueueAuthor::Codealong));
        std::fs::write(&gate, "go").unwrap();
        assert!(t.join().unwrap().is_err());
        let ids: Vec<String> = state().sessions[&key].queue.iter().map(|m| m.id.clone()).collect();
        assert_eq!(ids, vec![ra_new.id, auto_b.id], "rollback must keep replacement review A ahead of Automated B");
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn steer_queued_rollback_preserves_fifo_when_new_prompt_enqueues_during_rpc() {
        let acct = "test-steer-rollback-fifo-concurrent-enqueue";
        let dir = store::test_dir(acct);
        let saw = dir.join("saw");
        let gate = dir.join("gate");
        let script = format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"_session/steering"'*) touch '{}'; while [ ! -f '{}' ]; do sleep 0.02; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"outcome\":\"failed\"}}}}";; esac; done"#,
            saw.display(),
            gate.display(),
        );
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let key = key_of(Harness::Claude, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = claude_steer_caps();
        let orig_turn = Claim::already_sent();
        state().sessions.insert(
            key.clone(),
            Hosted { account: acct.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, running: true, turn: Some(orig_turn), ..Default::default() },
        );
        let qa = queue::enqueue(state().sessions.get_mut(&key).unwrap(), "First user A".into(), Some(QueueAuthor::User));
        let a = account(acct, "claude");
        let key_bg = key.clone();
        let id_bg = qa.id.clone();
        let t = std::thread::spawn(move || steer_queued(&a, &key_bg, &id_bg, None));
        wait_until("adapter saw steer for A", 5, || saw.exists());
        // While A is in flight, B enqueues behind it; rollback must restore `[A, B]`, not `[B, A]`.
        let qb = queue::enqueue(state().sessions.get_mut(&key).unwrap(), "Later user B".into(), Some(QueueAuthor::User));
        std::fs::write(&gate, "go").unwrap();
        assert!(t.join().unwrap().is_err());
        let ids: Vec<String> = state().sessions[&key].queue.iter().map(|m| m.id.clone()).collect();
        assert_eq!(ids, vec![qa.id, qb.id], "rollback must keep earlier A ahead of later-enqueued B");
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn steer_queued_rollback_drops_stale_review_superseded_by_newer_same_pr_review() {
        let acct = "test-steer-rollback-review-dedupe";
        let dir = store::test_dir(acct);
        let saw = dir.join("saw");
        let gate = dir.join("gate");
        let script = format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"_session/steering"'*) touch '{}'; while [ ! -f '{}' ]; do sleep 0.02; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"outcome\":\"failed\"}}}}";; esac; done"#,
            saw.display(),
            gate.display(),
        );
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let key = key_of(Harness::Claude, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = claude_steer_caps();
        let orig_turn = Claim::already_sent();
        state().sessions.insert(
            key.clone(),
            Hosted { account: acct.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, running: true, turn: Some(orig_turn), ..Default::default() },
        );
        let old_review_text = crate::send::by_codealong(
            "Codex reviewed your pull request #42 “Fix steering” (https://github.com/codealong/codealong/pull/42) at 1111111, as gwen has another agent review the pull requests their sessions open. Its review is in [r1.md](files/a/r1.md).",
        );
        let new_review_text = crate::send::by_codealong(
            "Codex reviewed your pull request #42 “Fix steering” (https://github.com/codealong/codealong/pull/42) at 2222222, as gwen has another agent review the pull requests their sessions open. Its review is in [r2.md](files/b/r2.md).",
        );
        let r_old = queue::enqueue(state().sessions.get_mut(&key).unwrap(), old_review_text, Some(QueueAuthor::Codealong));
        let a = account(acct, "claude");
        let key_bg = key.clone();
        let id_bg = r_old.id.clone();
        let t = std::thread::spawn(move || steer_queued(&a, &key_bg, &id_bg, None));
        wait_until("adapter saw steer for old review", 5, || saw.exists());
        // A newer review for the same PR URL enters the queue while the older one is in flight.
        let r_new = queue::enqueue(state().sessions.get_mut(&key).unwrap(), new_review_text, Some(QueueAuthor::Codealong));
        std::fs::write(&gate, "go").unwrap();
        assert!(t.join().unwrap().is_err());
        let ids: Vec<String> = state().sessions[&key].queue.iter().map(|m| m.id.clone()).collect();
        assert_eq!(ids, vec![r_new.id], "stale rolled-back review must be dropped when a newer review for the same PR is already queued");
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn stop_while_steering_middle_prompt_preserves_exact_order_in_snapshot_and_returned() {
        let acct = "test-stop-steer-middle-order";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let saw = dir.join("saw");
        let gate = dir.join("gate");
        let script = format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"_session/steering"'*) touch '{}'; while [ ! -f '{}' ]; do sleep 0.02; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"outcome\":\"promptRequired\"}}}}";; esac; done"#,
            saw.display(),
            gate.display(),
        );
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let key = key_of(Harness::Claude, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = claude_steer_caps();
        let orig_turn = Claim::already_sent();
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                running: true,
                turn: Some(orig_turn),
                since: 1000,
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        let (_qa, qb, _qc) = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            let qa = queue::enqueue(h, "First A".into(), Some(QueueAuthor::User));
            let qb = queue::enqueue(h, "Middle B".into(), Some(QueueAuthor::User));
            let qc = queue::enqueue(h, "Last C".into(), Some(QueueAuthor::User));
            (qa, qb, qc)
        };
        let a = account(acct, "claude");
        let key_bg = key.clone();
        let id_bg = qb.id.clone();
        let t = std::thread::spawn(move || steer_queued(&a, &key_bg, &id_bg, None));
        wait_until("adapter saw middle steer", 5, || saw.exists());
        cancel(&key).unwrap();
        // While B is still in flight, A and C wait in `deferred_returned`, and the on-disk
        // recovery snapshot must already merge them in exact `[A, B, C]` order.
        {
            let st = state();
            assert!(st.sessions[&key].returned.is_empty(), "later prompts wait until B resolves");
        }
        let saved: Vec<Remembered> = load_remembered_in(&hosted_path, 2000);
        let snap_texts: Vec<&str> = saved[0].returned.iter().map(|m| m.text.as_str()).collect();
        assert_eq!(snap_texts, vec!["First A", "Middle B", "Last C"], "recovery snapshot must keep [A, B, C]");

        std::fs::write(&gate, "go").unwrap();
        let err = t.join().unwrap().unwrap_err().to_string();
        assert!(err.contains("stopped"), "{err}");
        let returned_texts: Vec<String> = state().sessions[&key].returned.iter().map(|m| m.text.clone()).collect();
        assert_eq!(returned_texts, vec!["First A", "Middle B", "Last C"], "Stop + promptRequired must restore [A, B, C]");
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn prompt_steer_failure_with_clean_turn_end_restores_automated_message() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-steer-auto-restore";
        let dir = store::test_dir(acct);
        let active = dir.join("active");
        let reject_gate = dir.join("reject_gate");
        // Deterministic ordering: when `FAIL_STEER` arrives, turn 1 finishes FIRST with natural
        // `end_turn` (winning the handoff CAS), and the `-32603` rejection for the steer is held
        // behind `reject_gate` until after `steer_queued` returns. Subsequent turns finish cleanly.
        let script = format!(
            r#"
parent=$$
rejected=0
while IFS= read -r line; do
    printf '%s\n' "$line" >> "$1"
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/prompt"'*FAIL_STEER*)
            if [ "$rejected" = "0" ]; then
                rejected=1
                prev=$(cat '{active}' 2>/dev/null || true)
                rm -f '{active}'
                if [ -n "$prev" ]; then
                    echo "{{\"jsonrpc\":\"2.0\",\"id\":$prev,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
                fi
                (
                    while [ ! -f '{reject_gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
                    if [ -f '{reject_gate}' ]; then
                        echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{{\"code\":-32603,\"message\":\"steer rejected at turn end\"}}}}"
                    fi
                ) &
            else
                echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
            fi
            ;;
        *'"method":"session/prompt"'*)
            if [ "$rejected" = "0" ] && [ ! -f '{active}' ]; then
                printf '%s' "$id" > '{active}'
            else
                echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
            fi
            ;;
    esac
done
"#,
            active = active.display(),
            reject_gate = reject_gate.display(),
        );
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        state().sessions.insert(key.clone(), Hosted { account: acct.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, ..Default::default() });
        let a = account(acct, "antigravity");

        send(&a, &key, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded", 10, || state().sessions[&key].prompt_id.is_some());
        let (_u1, r1, _r2) = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            let u1 = queue::enqueue(h, "User follow-up".into(), Some(QueueAuthor::User));
            let r1 = queue::enqueue(h, crate::send::by_codealong("FAIL_STEER review 1"), Some(QueueAuthor::Codealong));
            let r2 = queue::enqueue(h, crate::send::by_codealong("Review 2"), Some(QueueAuthor::Codealong));
            (u1, r1, r2)
        };

        // Turn 1's natural `end_turn` arrives before `reject_gate` releases `-32603`.
        let steered = steer_queued(&a, &key, &r1.id, None).unwrap();
        assert_eq!(steered.message, "Sent into the turn it's taking.");
        // Now release the explicit `-32603` rejection after handoff: the turn must settle cleanly
        // (no error) and restore+run the automated message in its original relative queue position.
        std::fs::write(&reject_gate, "go").unwrap();
        wait_until("clean turn end drains restored queue including automated message", 10, || !state().sessions[&key].running && state().sessions[&key].queue.is_empty());
        assert_eq!(state().sessions[&key].error, None, "explicit rejection after natural end_turn must not fail the whole turn");

        let lines = heard(&dir);
        let review_sends: Vec<&String> = lines.iter().filter(|l| l.contains("FAIL_STEER review 1")).collect();
        assert_eq!(review_sends.len(), 2, "rejected automated message must be restored and run on clean turn end, not dropped: {lines:?}");
        let second_review = lines.iter().position(|l| l.contains("Review 2")).expect("Review 2 ran");
        let user_pos = lines.iter().position(|l| l.contains("User follow-up")).expect("User follow-up ran");
        let restored_r1_pos = lines.iter().rposition(|l| l.contains("FAIL_STEER review 1")).unwrap();
        assert!(
            user_pos < restored_r1_pos
                && (restored_r1_pos < second_review || lines[restored_r1_pos].find("FAIL_STEER review 1").unwrap() < lines[restored_r1_pos].find("Review 2").unwrap()),
            "restored automated message kept its relative position after User follow-up and ahead of Review 2: {lines:?}"
        );

        // Also exercise the `PreviousSettled(Ok)` + `STEER_NEW_FAILED` -> `recv_new_err` ->
        // `rollback_prompt_steer` handler with a REAL written steer rejected by the adapter:
        // start a real turn, write the steer to the adapter so `SteerHandoff::on_settled` handles
        // the real `-32603` rejection and sets `STEER_NEW_FAILED`, then deliver `PreviousSettled(Ok)`
        // ahead of that real `NewSettled(Refused)` into `finish_prompt_steer_after_write`.
        let acct2 = "test-agy-steer-prev-ok-new-failed";
        let dir2 = store::test_dir(acct2);
        let active2 = dir2.join("active");
        let script2 = format!(
            r#"
rejected=0
while IFS= read -r line; do
    printf '%s\n' "$line" >> "$1"
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/prompt"'*Auto\ settled\ 1*)
            if [ "$rejected" = "0" ]; then
                rejected=1
                echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{{\"code\":-32603,\"message\":\"steer rejected at turn end\"}}}}"
            else
                echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
            fi
            ;;
        *'"method":"session/prompt"'*)
            if [ "$rejected" = "0" ] && [ ! -f '{active}' ]; then
                printf '%s' "$id" > '{active}'
            else
                echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
            fi
            ;;
    esac
done
"#,
            active = active2.display(),
        );
        let key2 = key_of(Harness::Antigravity, acct2, "s1");
        let ag2 = stand_in(acct2, &script2, &dir2);
        *ag2.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        state().sessions.insert(key2.clone(), Hosted { account: acct2.into(), id: "s1".into(), cwd: dir2.to_string_lossy().into_owned(), loaded: true, ..Default::default() });
        let a2 = account(acct2, "antigravity");
        send(&a2, &key2, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded (part 2)", 10, || state().sessions[&key2].prompt_id.is_some());
        let (prep, r1_msg, before_ids, after_ids) = {
            let mut st = state();
            let h = st.sessions.get_mut(&key2).unwrap();
            let _ = queue::enqueue(h, "User 2".into(), Some(QueueAuthor::User));
            let _ = queue::enqueue(h, crate::send::by_codealong("Auto settled 1"), Some(QueueAuthor::Codealong));
            let _ = queue::enqueue(h, crate::send::by_codealong("Auto settled 2"), Some(QueueAuthor::Codealong));
            let prep = prep_prompt_steer(h, ag2.lease()).unwrap();
            let before_ids: Vec<String> = h.queue[..1].iter().map(|m| m.id.clone()).collect();
            let after_ids: Vec<String> = h.queue[2..].iter().map(|m| m.id.clone()).collect();
            let r1_msg = h.queue.remove(1);
            h.steering = Some(SteerClaim::written(r1_msg.clone(), before_ids.clone(), after_ids.clone()));
            (prep, r1_msg, before_ids, after_ids)
        };
        // Write the steer for real and let `SteerHandoff::on_settled` handle the adapter's `-32603`
        // rejection on a side channel, setting `HandoffState::NewFailed`.
        prep.recovery.lock().unwrap().queued = Some((r1_msg.clone(), before_ids, after_ids));
        let (side_tx, side_rx) = mpsc::channel();
        let (req_id, rx) = prep
            .ag
            .client
            .start_request_if("session/prompt", json!({ "sessionId": prep.session_id, "prompt": [{ "type": "text", "text": r1_msg.text }] }), None, || true)
            .unwrap()
            .unwrap();
        state().sessions.get_mut(&key2).unwrap().prompt_id = Some(req_id);
        run_turn_loop(
            prep.ag.0.clone(),
            key2.clone(),
            Some(TurnStart::Resumed(
                prep.new_turn.clone(),
                req_id,
                rx,
                prep.prev_since,
                Some(SteerHandoff {
                    key: key2.clone(),
                    prev_turn: prep.prev_turn.clone(),
                    prev_prompt_id: prep.prev_prompt_id,
                    new_turn: prep.new_turn.clone(),
                    prev_steer_recovery: None,
                    recovery: prep.recovery.clone(),
                    tx: side_tx,
                    rollback_guard: None,
                }),
            )),
        );
        let real_rejection = side_rx.recv_timeout(Duration::from_secs(5)).expect("adapter rejected written steer");
        assert_eq!(prep.recovery.lock().unwrap().state, HandoffState::NewFailed);
        // Now simulate `PreviousSettled` arriving at `signal_rx` ahead of `real_rejection`,
        // hitting the `PreviousSettled` + `NewFailed` -> `recv_new_err` branch.
        let sup = state().sessions.get_mut(&key2).unwrap().superseded.take().unwrap();
        sup.recovery.lock().unwrap().prev_settled = Some(Ok(json!({ "stopReason": "end_turn" })));
        let _ = sup.tx.send(SteerSignal::PreviousSettled);
        let _ = sup.tx.send(real_rejection);
        let err = finish_prompt_steer_after_write(&key2, prep, true, Instant::now() + REQUEST_TIMEOUT)
            .unwrap_err()
            .to_string();
        assert!(err.contains("steer rejected at turn end"), "must surface adapter rejection from recv_new_err: {err}");
        wait_until("Settled fallback drains restored automated message", 10, || !state().sessions[&key2].running && state().sessions[&key2].queue.is_empty());
        let lines = heard(&dir2);
        let u2 = lines.iter().position(|l| l.contains("User 2")).expect("User 2 ran");
        let a1 = lines.iter().rposition(|l| l.contains("Auto settled 1")).expect("Auto settled 1 restored and ran");
        let a2 = lines.iter().position(|l| l.contains("Auto settled 2")).expect("Auto settled 2 ran");
        assert!(
            u2 < a1 && (a1 < a2 || lines[a1].find("Auto settled 1").unwrap() < lines[a1].find("Auto settled 2").unwrap()),
            "Settled fallback must preserve intra-batch order (Auto settled 1 before Auto settled 2): {lines:?}"
        );
        cleanup(acct2, &key2, &dir2);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn prompt_steer_rechecks_prev_prompt_pending_and_honors_failed_turn_policy() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-steer-refusal-prewrite";
        let dir = store::test_dir(acct);
        let active = dir.join("active");
        let refusal_gate = dir.join("refusal_gate");
        let script = format!(
            r#"
parent=$$
(
    while [ ! -f '{refusal_gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
    cur=$(cat '{active}' 2>/dev/null || true)
    if [ -n "$cur" ] && [ -f '{refusal_gate}' ]; then
        rm -f '{active}'
        echo "{{\"jsonrpc\":\"2.0\",\"id\":$cur,\"result\":{{\"stopReason\":\"refusal\"}}}}"
    fi
) &
watcher=$!
trap 'kill $watcher 2>/dev/null || true' EXIT
while IFS= read -r line; do
    printf '%s\n' "$line" >> "$1"
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/prompt"'*)
            printf '%s' "$id" > '{active}'
            ;;
    esac
done
"#,
            active = active.display(),
            refusal_gate = refusal_gate.display(),
        );
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        state().sessions.insert(key.clone(), Hosted { account: acct.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, ..Default::default() });
        let a = account(acct, "antigravity");

        send(&a, &key, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded", 10, || state().sessions[&key].prompt_id.is_some());
        let first_prompt_id = state().sessions[&key].prompt_id.unwrap();
        // The stand-in looks for a prompt to refuse once, as the gate appears: it must have taken
        // turn 1 in by then. Codealong records the id as it writes the prompt, and a stand-in that
        // starts `sed` for each line it reads was still behind on a busy runner, so the gate found
        // nothing to refuse and the wait below timed out (CI, 2026-12-11 and 2026-12-13).
        wait_until("the stand-in took turn 1 in", 30, || std::fs::read_to_string(&active).is_ok_and(|id| id == first_prompt_id.to_string()));
        let _qa = send(&a, &key, "Selected draft A", None).unwrap().queued.unwrap();
        let _qb = send(&a, &key, "Waiting draft B", None).unwrap().queued.unwrap();

        let (prep, msg_a, after_ids) = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            let prep = prep_prompt_steer(h, ag.lease()).unwrap();
            let after_ids: Vec<String> = h.queue[1..].iter().map(|m| m.id.clone()).collect();
            let msg_a = h.queue.remove(0);
            h.steering = Some(SteerClaim::new(msg_a.clone(), Vec::new(), after_ids.clone()));
            (prep, msg_a, after_ids)
        };

        // While attachment prep runs (before `start_request_if` writes), the original prompt settles
        // with `refusal`.
        std::fs::write(&refusal_gate, "go").unwrap();
        wait_until("original prompt settled with refusal", 10, || {
            !ag.client.pending_ids().contains(&first_prompt_id) && state().sessions[&key].superseded.is_none()
        });

        let text = msg_a.text.clone();
        let err = finish_prompt_steer(&key, &text, prep, Some((msg_a, Vec::new(), after_ids)), REQUEST_TIMEOUT, &dir, &dir).unwrap_err().to_string();
        assert!(err.contains("turn ended"), "{err}");
        wait_until("failed turn settles via normal policy", 10, || !state().sessions[&key].running);
        assert_eq!(heard(&dir).len(), 1, "must NOT dispatch a fresh turn after refusal: {:?}", heard(&dir));
        {
            let st = state();
            let h = &st.sessions[&key];
            assert!(h.queue.is_empty());
            assert!(h.priority_next.is_empty());
            let returned: Vec<&str> = h.returned.iter().map(|m| m.text.as_str()).collect();
            assert_eq!(returned, vec!["Selected draft A", "Waiting draft B"], "failed-turn policy must return drafts in FIFO order");
        }
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn priority_next_persists_separately_across_cold_restart_ahead_of_user_prompts() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-priority-next-cold-restart";
        let (dir, key) = setup(acct, Harness::Antigravity, "while IFS= read -r _; do :; done", json!({ STEER_PROMPT: true }));
        let hosted_path = dir.join("hosted.json");
        let (_u1, r1, _r2) = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            h.remembered = true;
            h.remembered_file = Some(hosted_path.clone());
            h.turn = Some(Claim::already_sent());
            h.prompt_id = None;
            h.since = 1000;
            let u1 = queue::enqueue(h, "User follow-up".into(), Some(QueueAuthor::User));
            let r1 = queue::enqueue(h, crate::send::by_codealong("Selected review"), Some(QueueAuthor::Codealong));
            let r2 = queue::enqueue(h, crate::send::by_codealong("Second review"), Some(QueueAuthor::Codealong));
            (u1, r1, r2)
        };

        let said = steer_queued(&account(acct, "antigravity"), &key, &r1.id, None).unwrap();
        assert!(said.message.contains("goes next"), "{}", said.message);

        // Simulate cold restart from `hosted.json`: verify both rollback-compatible legacy read
        // (payload still present in `queue`) and current reader (`priority_next` runs first/alone).
        #[derive(serde::Deserialize)]
        struct LegacyRow {
            account: String,
            id: String,
            #[serde(default)]
            queue: Vec<HeldPrompt>,
        }
        let legacy: Vec<LegacyRow> = crate::store::read_or_default(&hosted_path);
        let legacy_row = legacy.iter().find(|r| r.account == acct && r.id == "s1").expect("legacy row");
        assert!(legacy_row.queue.iter().any(|m| m.id == r1.id && m.text.contains("Selected review")), "older builds must find selected payload in queue");

        let rows = load_remembered_in(&hosted_path, 2000);
        let row = rows.into_iter().find(|r| r.account == acct && r.id == "s1").expect("remembered row");
        assert_eq!(row.priority_next_ids, vec![r1.id.as_str()]);
        let mut recovered = row.into_hosted(2000);
        assert_eq!(recovered.priority_next.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![r1.id.as_str()]);
        let next = queue::take_next(&mut recovered).expect("priority_next drains first");
        assert_eq!(next, crate::send::by_codealong("Selected review"));
        assert!(!next.contains("Second review"), "selected review must not be batched with other reviews after restart");
        assert!(!next.contains("User follow-up"), "waiting user prompt must not jump ahead of selected review after restart");
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn notify_superseded_ignores_stale_claim_with_reused_rpc_id() {
        let old_turn = Claim::already_sent();
        let new_prev_turn = Claim::already_sent();
        let (tx, rx) = mpsc::channel();
        let recovery = Arc::new(Mutex::new(HandoffRecovery::default()));
        let mut h = Hosted {
            superseded: Some(SupersededWait {
                prev_turn: new_prev_turn.clone(),
                prev_prompt_id: 1,
                recovery: recovery.clone(),
                tx,
            }),
            ..Default::default()
        };

        // A stale waiter from a previous adapter process (whose RPC IDs also started at 1) must
        // not consume the newer steer's channel.
        assert!(!notify_superseded(&mut h, &old_turn, Some(1), Ok(json!({ "stopReason": "end_turn" }))));
        assert!(h.superseded.is_some(), "stale claim must not consume newer steer's superseded waiter");
        assert!(rx.try_recv().is_err());

        // Matching both Claim and RPC ID resolves it and stores the settlement under `recovery`.
        assert!(!notify_superseded(&mut h, &new_prev_turn, Some(1), Ok(json!({ "stopReason": "end_turn" }))));
        assert!(h.superseded.is_none());
        assert!(matches!(rx.try_recv(), Ok(SteerSignal::PreviousSettled)));
        assert!(recovery.lock().unwrap().prev_settled.as_ref().is_some_and(Result::is_ok));
    }

    #[test]
    fn prompt_steer_rejected_preflight_never_writes_uncommitted_prompt() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-steer-preflight-reject";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let active = dir.join("active");
        let gate = dir.join("gate");
        let script = agy_async_script(&active, &gate);
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        let a = account(acct, "antigravity");

        send(&a, &key, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded", 10, || state().sessions[&key].prompt_id.is_some());
        let first_prompt_id = state().sessions[&key].prompt_id.unwrap();
        let _q1 = send(&a, &key, "must not write uncommitted", None).unwrap().queued.unwrap();

        let (prep, msg) = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            let prep = prep_prompt_steer(h, ag.lease()).unwrap();
            let msg = h.queue.remove(0);
            h.steering = Some(SteerClaim::new(msg.clone(), Vec::new(), Vec::new()));
            // Permission arrives during attachment prep before preflight commits `written = true`.
            h.permissions.push(super::super::Permission {
                rpc: json!(1),
                tool_call: "tc1".into(),
                label: "Approve?".into(),
                input: None,
                options: Vec::new(),
                plan: false,
                answering: false,
                asked_at: 1000,
                form: None,
                link: None,
            });
            (prep, msg)
        };

        let heard_before = heard(&dir).len();
        let text = msg.text.clone();
        let err = finish_prompt_steer(&key, &text, prep, Some((msg.clone(), Vec::new(), Vec::new())), REQUEST_TIMEOUT, &dir, &dir).unwrap_err().to_string();
        assert!(err.contains("waiting on you"), "{err}");
        assert_eq!(heard(&dir).len(), heard_before, "rejected preflight must never write to the pipe");
        {
            let st = state();
            let h = &st.sessions[&key];
            assert_eq!(h.prompt_id, Some(first_prompt_id));
            assert_eq!(h.queue, vec![msg]);
            assert!(h.steering.is_none());
        }
        state().sessions.get_mut(&key).unwrap().permissions.clear();
        state().sessions.get_mut(&key).unwrap().queue.clear();
        std::fs::write(&gate, "go").unwrap();
        wait_until("turn finishes cleanly", 10, || !state().sessions[&key].running);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn prompt_steer_zero_byte_full_pipe_timeout_restores_selected_message() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-steer-zero-byte-restore";
        let dir = store::test_dir(acct);
        let read_one = dir.join("read_one");
        let gate = dir.join("gate");
        let script = format!(
            r#"
IFS= read -r line
printf '%s\n' "$line" >> "$1"
: > '{read_one}'
while [ ! -f '{gate}' ]; do sleep 0.05; done
"#,
            read_one = read_one.display(),
            gate = gate.display(),
        );
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        state().sessions.insert(key.clone(), Hosted { account: acct.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, ..Default::default() });
        let a = account(acct, "antigravity");

        send(&a, &key, "turn 1", None).unwrap();
        wait_until("adapter read turn 1 and stopped reading stdin", 10, || read_one.exists() && state().sessions[&key].prompt_id.is_some());
        let first_prompt_id = state().sessions[&key].prompt_id.unwrap();
        // Keep the steering JSON line <= PIPE_BUF (512 bytes, atomic on POSIX) and strictly larger
        // than the fill lines below so once a fill line hits `WouldBlock`, the steering write is
        // guaranteed to accept 0 bytes (`Wrote::Nothing`) on POSIX (or fail cleanly on closed pipe
        // after Windows partial-write cancellation).
        let q1_text = format!("keep me on zero-byte timeout {}", "y".repeat(350));
        let q1 = send(&a, &key, &q1_text, None).unwrap().queued.unwrap();

        let pad = "x".repeat(300);
        let expect_fill_wrote_any = crate::os::is_windows();
        for _ in 0..512 {
            match ag.client.try_start_request_if("fill", json!({ "p": pad }), Some(Instant::now() + Duration::from_millis(80)), || true) {
                Some(Ok(_)) => continue,
                Some(Err((rpc::Failure::Timeout, wrote_any))) => {
                    assert_eq!(wrote_any, expect_fill_wrote_any);
                    break;
                }
                other => panic!("unexpected result filling pipe: {other:?}"),
            }
        }

        let err = steer_queued_with(&a, &key, &q1, None, Duration::from_millis(150), &dir, &dir, Unsteered::GoesNext).unwrap_err().to_string();
        assert!(!err.contains("may have already reached"), "zero-byte timeout must not be reported uncertain: {err}");
        {
            let st = state();
            let h = &st.sessions[&key];
            assert_eq!(h.prompt_id, Some(first_prompt_id));
            assert_eq!(h.queue.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![q1.as_str()], "zero-byte timeout must restore the selected prompt");
            assert!(h.steering.is_none());
            assert!(h.superseded.is_none());
        }

        state().sessions.get_mut(&key).unwrap().queue.clear();
        std::fs::write(&gate, "go").unwrap();
        wait_until("turn ends after stalled adapter exits", 10, || !state().sessions[&key].running);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn prompt_steer_honors_deadline_when_second_request_holds_stdin_writer() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-steer-writer-contention";
        let dir = store::test_dir(acct);
        let read_one = dir.join("read_one");
        let gate = dir.join("gate");
        let script = format!(
            r#"
IFS= read -r line
printf '%s\n' "$line" >> "$1"
: > '{read_one}'
while [ ! -f '{gate}' ]; do sleep 0.05; done
"#,
            read_one = read_one.display(),
            gate = gate.display(),
        );
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        state().sessions.insert(key.clone(), Hosted { account: acct.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, ..Default::default() });
        let a = account(acct, "antigravity");

        send(&a, &key, "turn 1", None).unwrap();
        wait_until("adapter read turn 1", 10, || read_one.exists() && state().sessions[&key].prompt_id.is_some());
        let first_prompt_id = state().sessions[&key].prompt_id.unwrap();
        let q1 = send(&a, &key, "steered while writer busy", None).unwrap().queued.unwrap();

        // A sibling session on the same account holds the shared stdin writer with a large write (no deadline).
        let link = ag.client.link();
        let entered = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let entered_c = entered.clone();
        let holder = std::thread::spawn(move || {
            link.start_request_if("session/prompt", json!({ "pad": "x".repeat(1 << 20) }), None, || {
                entered_c.store(true, Ordering::SeqCst);
                true
            })
        });
        wait_until("sibling request holds stdin writer", 10, || entered.load(Ordering::SeqCst));

        let err = steer_queued_with(&a, &key, &q1, None, Duration::from_millis(150), &dir, &dir, Unsteered::GoesNext).unwrap_err().to_string();
        assert!(!gate.exists(), "steer must time out acquiring writer while sibling still blocks");
        assert!(!err.contains("may have already reached"), "timed-out writer acquisition wrote zero bytes: {err}");
        {
            let st = state();
            let h = &st.sessions[&key];
            assert_eq!(h.prompt_id, Some(first_prompt_id));
            assert_eq!(h.queue.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![q1.as_str()]);
        }

        state().sessions.get_mut(&key).unwrap().queue.clear();
        std::fs::write(&gate, "go").unwrap();
        let _ = holder.join();
        wait_until("turn ends once stalled adapter exits", 10, || !state().sessions[&key].running);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn priority_next_automated_prompt_survives_crash_between_turn_end_and_next_turn_start() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-priority-handoff-crash";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let active = dir.join("active");
        let finish_turn1 = dir.join("finish_turn1");
        let saw_switch = dir.join("saw_switch");
        let release_switch = dir.join("release_switch");
        // Turn 1 stays active until `finish_turn1`; a queued `session/set_config_option` (model
        // switch applied between turn 1 end and next prompt start in `ready_model`) pauses right
        // after turn 1 finishes and BEFORE `mark_starting_in_flight` commits the next prompt!
        let script = format!(
            r#"
parent=$$
(
    while [ ! -f '{finish_turn1}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
    cur=$(cat '{active}' 2>/dev/null || true)
    if [ -n "$cur" ] && [ -f '{finish_turn1}' ]; then
        rm -f '{active}'
        echo "{{\"jsonrpc\":\"2.0\",\"id\":$cur,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
    fi
) &
watcher=$!
trap 'kill $watcher 2>/dev/null || true' EXIT
while IFS= read -r line; do
    printf '%s\n' "$line" >> "$1"
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/set_config_option"'*)
            : > '{saw_switch}'
            while [ ! -f '{release_switch}' ]; do sleep 0.02; done
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{}}}}"
            ;;
        *'"method":"session/prompt"'*)
            if [ -f '{finish_turn1}' ]; then
                echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
            else
                printf '%s' "$id" > '{active}'
            fi
            ;;
    esac
done
"#,
            active = active.display(),
            finish_turn1 = finish_turn1.display(),
            saw_switch = saw_switch.display(),
            release_switch = release_switch.display(),
        );
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        let a = account(acct, "antigravity");

        send(&a, &key, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded", 10, || state().sessions[&key].prompt_id.is_some());
        let (_u1, r1, _r2) = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            let u1 = queue::enqueue(h, "User follow-up".into(), Some(QueueAuthor::User));
            let r1 = queue::enqueue(h, crate::send::by_codealong("Priority review"), Some(QueueAuthor::Codealong));
            let r2 = queue::enqueue(h, crate::send::by_codealong("Second review"), Some(QueueAuthor::Codealong));
            h.priority_next.push(h.queue.remove(1));
            // Pause `ready_model` on the next turn via `no_model` + a mode option so `ready_model`
            // sends `session/set_config_option` AFTER turn 1 ends and BEFORE `mark_starting_in_flight`.
            h.options = json!([{ "id": "mode", "category": "mode", "currentValue": "code", "options": [{ "value": "code", "name": "Code" }] }]);
            h.no_model = Some(super::super::modelless::NoModel::default());
            (u1, r1, r2)
        };
        note_queue(&key);

        // Finish turn 1; `run_turn_loop` hands off to `r1` and pauses in `ready_model` before `mark_starting_in_flight`.
        std::fs::write(&finish_turn1, "go").unwrap();
        wait_until("handoff reached ready_model before next turn start commit", 10, || saw_switch.exists());

        // Simulate a crash right between turn 1's end and turn 2's `mark_starting_in_flight`.
        let rows = load_remembered_in(&hosted_path, 3000);
        let row = rows.into_iter().find(|r| r.account == acct && r.id == "s1").expect("remembered row");
        assert!(row.turn.is_some(), "turn marker must stay active across queued/priority handoff");
        assert_eq!(row.priority_next_ids, vec![r1.id.as_str()], "starting priority prompt must keep priority_next_ids before in-flight commit");
        let mut recovered = row.into_hosted(3000);
        assert_eq!(recovered.priority_next.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![r1.id.as_str()]);
        let next = queue::take_next(&mut recovered).expect("automated priority prompt must not be discarded");
        assert_eq!(next, crate::send::by_codealong("Priority review"));
        assert!(!next.contains("Second review"));

        std::fs::write(&release_switch, "go").unwrap();
        wait_until("all queued turns finish", 10, || !state().sessions[&key].running);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn prompt_steer_prewrite_priority_promotion_rolls_back_on_unwritable_hosted_json() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-steer-promote-save-fail";
        let dir = store::test_dir(acct);
        let active = dir.join("active");
        let gate = dir.join("gate");
        let script = agy_async_script(&active, &gate);
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        let blocker = dir.join("not-a-dir");
        std::fs::write(&blocker, b"x").unwrap();
        let hosted_path = dir.join("hosted.json");
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                remembered: true,
                remembered_file: Some(hosted_path),
                ..Default::default()
            },
        );
        let a = account(acct, "antigravity");

        send(&a, &key, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded", 10, || state().sessions[&key].prompt_id.is_some());
        let first_prompt_id = state().sessions[&key].prompt_id.unwrap();
        let (prep, r1) = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            let _u1 = queue::enqueue(h, "User follow-up".into(), Some(QueueAuthor::User));
            let r1 = queue::enqueue(h, crate::send::by_codealong("Review 1"), Some(QueueAuthor::Codealong));
            let prep = prep_prompt_steer(h, ag.lease()).unwrap();
            let msg = h.queue.remove(1);
            assert_eq!(msg.id, r1.id);
            h.steering = Some(SteerClaim::new(msg.clone(), Vec::new(), Vec::new()));
            h.remembered_file = Some(blocker.join("hosted.json"));
            (prep, msg)
        };

        // Original turn finishes cleanly before write while `hosted.json` is unwritable.
        std::fs::write(&gate, "go").unwrap();
        wait_until("turn 1 settled cleanly", 10, || !ag.client.pending_ids().contains(&first_prompt_id) && state().sessions[&key].superseded.is_none());

        let text = r1.text.clone();
        let err = finish_prompt_steer(&key, &text, prep, Some((r1.clone(), Vec::new(), Vec::new())), REQUEST_TIMEOUT, &dir, &dir).unwrap_err().to_string();
        assert!(err.contains("Couldn't save queue state"), "failed promotion write must error instead of reporting 'goes next': {err}");
        assert!(state().sessions[&key].priority_next.is_empty(), "failed promotion write must roll back priority_next");
        wait_until("session settles cleanly after rollback", 10, || !state().sessions[&key].running);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn reply_box_prompt_steer_falls_back_to_normal_send_when_turn_ends_cleanly_before_write() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-reply-box-fallback";
        let dir = store::test_dir(acct);
        let active = dir.join("active");
        let gate = dir.join("gate");
        let script = agy_async_script(&active, &gate);
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        state().sessions.insert(key.clone(), Hosted { account: acct.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, ..Default::default() });
        let a = account(acct, "antigravity");

        send(&a, &key, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded", 10, || state().sessions[&key].prompt_id.is_some());
        let first_prompt_id = state().sessions[&key].prompt_id.unwrap();
        let prep = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            prep_prompt_steer(h, ag.lease()).unwrap()
        };

        // Turn 1 settles cleanly during attachment prep before write.
        std::fs::write(&gate, "go").unwrap();
        wait_until("turn 1 settled cleanly", 10, || !ag.client.pending_ids().contains(&first_prompt_id) && state().sessions[&key].superseded.is_none());

        let res = finish_prompt_steer(&key, "reply box follow-up", prep, None, REQUEST_TIMEOUT, &dir, &dir).unwrap();
        assert!(matches!(res, PromptSteerResult::FallbackToSend), "reply-box send must fall back to normal send, got {res:?}");
        wait_until("previous turn settles cleanly", 10, || !state().sessions[&key].running);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn paused_restart_with_second_draft_steered_preserves_fifo_order() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-paused-restart-second-draft";
        let (dir, key) = setup(acct, Harness::Antigravity, "while IFS= read -r _; do :; done", json!({ STEER_PROMPT: true }));
        let hosted_path = dir.join("hosted.json");
        let (qa, qb) = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            h.remembered = true;
            h.remembered_file = Some(hosted_path.clone());
            h.turn = Some(Claim::already_sent());
            h.since = 1000;
            let qa = queue::enqueue(h, "Draft A".into(), Some(QueueAuthor::User));
            let qb = queue::enqueue(h, "Draft B".into(), Some(QueueAuthor::User));
            // Select B (second draft) for steering: A stays in `queue`, B is written in `steering`.
            let b = h.queue.remove(1);
            assert_eq!(b.id, qb.id);
            h.steering = Some(SteerClaim { msg: b, written: true, superseded: false, priority: false, before_ids: vec![qa.id.clone()], after_ids: Vec::new(), deferred_returned: Vec::new() });
            // A permission arrives, pausing the turn on disk.
            h.permissions.push(super::super::Permission {
                rpc: json!(1),
                tool_call: "tc1".into(),
                label: "Allow?".into(),
                input: None,
                options: Vec::new(),
                plan: false,
                answering: false,
                asked_at: 1000,
                form: None,
                link: None,
            });
            (qa, qb)
        };
        note_queue(&key);

        let rows = load_remembered_in(&hosted_path, 2000);
        let row = rows.into_iter().find(|r| r.account == acct && r.id == "s1").expect("remembered row");
        assert_eq!(row.queue.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![qa.id.as_str()]);
        assert_eq!(row.returned.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![qb.id.as_str()]);
        let recovered = row.into_hosted(2000);
        let texts: Vec<&str> = recovered.returned.iter().map(|m| m.text.as_str()).collect();
        assert_eq!(texts, vec!["Draft A", "Draft B"], "paused restart must keep [A, B] FIFO order across queue and returned");
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn reply_box_prompt_steer_timeout_returns_uncertain_sent_instead_of_error() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-reply-box-timeout-uncertain";
        let dir = store::test_dir(acct);
        let active = dir.join("active");
        let saw_steer = dir.join("saw_steer");
        let reject_gate = dir.join("reject_gate");
        let gate = dir.join("gate");
        // Reads turn 1 and the reply-box steer prompt, withholds steer's `-32603` rejection until
        // `reject_gate`, and keeps turn 1 open until `gate`.
        let script = format!(
            r#"
parent=$$
(
    while [ ! -f '{gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
    cur=$(cat '{active}' 2>/dev/null || true)
    if [ -n "$cur" ] && [ -f '{gate}' ]; then
        echo "{{\"jsonrpc\":\"2.0\",\"id\":$cur,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
    fi
) &
watcher=$!
trap 'kill $watcher 2>/dev/null || true' EXIT
while IFS= read -r line; do
    printf '%s\n' "$line" >> "$1"
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/prompt"'*)
            if [ -f '{active}' ]; then
                : > '{saw_steer}'
                (
                    while [ ! -f '{reject_gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
                    if [ -f '{reject_gate}' ]; then
                        echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{{\"code\":-32603,\"message\":\"late reject\"}}}}"
                    fi
                ) &
            else
                printf '%s' "$id" > '{active}'
            fi
            ;;
    esac
done
"#,
            active = active.display(),
            saw_steer = saw_steer.display(),
            reject_gate = reject_gate.display(),
            gate = gate.display(),
        );
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        state().sessions.insert(key.clone(), Hosted { account: acct.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, ..Default::default() });
        let a = account(acct, "antigravity");

        send(&a, &key, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded", 10, || state().sessions[&key].prompt_id.is_some());
        let first_prompt_id = state().sessions[&key].prompt_id.unwrap();

        let sent = steer_direct(&key, "reply box slow steer", Some(QueueAuthor::User), true, Duration::from_millis(200), &dir, &dir)
            .unwrap()
            .expect("reply-box timeout must return Sent { uncertain: true } instead of Err or None");
        assert!(sent.uncertain, "must mark reply-box timeout uncertain so draft is not restored immediately: {sent:?}");
        assert!(sent.message.contains("Couldn't confirm Send now"), "{}", sent.message);
        wait_until("adapter received reply-box steer", 10, || saw_steer.exists());

        // Now release an explicit `-32603` rejection: turn 1 must regain ownership and the direct
        // reply-box draft must return into `h.returned` exactly once.
        std::fs::write(&reject_gate, "go").unwrap();
        wait_until("delayed rejection restores turn 1 and returns direct draft", 10, || {
            let st = state();
            let h = &st.sessions[&key];
            h.prompt_id == Some(first_prompt_id) && !h.returned.is_empty()
        });
        {
            let st = state();
            let h = &st.sessions[&key];
            assert_eq!(h.prompt_id, Some(first_prompt_id));
            assert!(h.superseded.is_none());
            let returned: Vec<&str> = h.returned.iter().map(|m| m.text.as_str()).collect();
            assert_eq!(returned, vec!["reply box slow steer"], "rejected direct draft must return exactly once");
        }

        std::fs::write(&gate, "go").unwrap();
        wait_until("turn 1 ends cleanly", 10, || !state().sessions[&key].running);
        assert_eq!(state().sessions[&key].returned.len(), 1, "turn end must not duplicate returned direct draft");
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn stop_during_ready_model_clears_active_turn_marker_and_returns_drafts() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-stop-during-ready-model";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let active = dir.join("active");
        let finish_turn1 = dir.join("finish_turn1");
        let saw_switch = dir.join("saw_switch");
        let release_switch = dir.join("release_switch");
        let script = format!(
            r#"
parent=$$
(
    while [ ! -f '{finish_turn1}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
    cur=$(cat '{active}' 2>/dev/null || true)
    if [ -n "$cur" ] && [ -f '{finish_turn1}' ]; then
        rm -f '{active}'
        echo "{{\"jsonrpc\":\"2.0\",\"id\":$cur,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
    fi
) &
watcher=$!
trap 'kill $watcher 2>/dev/null || true' EXIT
while IFS= read -r line; do
    printf '%s\n' "$line" >> "$1"
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/set_config_option"'*)
            : > '{saw_switch}'
            while [ ! -f '{release_switch}' ]; do sleep 0.02; done
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{}}}}"
            ;;
        *'"method":"session/prompt"'*)
            if [ -f '{finish_turn1}' ]; then
                echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
            else
                printf '%s' "$id" > '{active}'
            fi
            ;;
    esac
done
"#,
            active = active.display(),
            finish_turn1 = finish_turn1.display(),
            saw_switch = saw_switch.display(),
            release_switch = release_switch.display(),
        );
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        let a = account(acct, "antigravity");

        send(&a, &key, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded", 10, || state().sessions[&key].prompt_id.is_some());
        {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            let _ = queue::enqueue(h, "Stopped before dispatch".into(), Some(QueueAuthor::User));
            h.options = json!([{ "id": "mode", "category": "mode", "currentValue": "code", "options": [{ "value": "code", "name": "Code" }] }]);
            h.no_model = Some(super::super::modelless::NoModel::default());
        }
        note_queue(&key);

        std::fs::write(&finish_turn1, "go").unwrap();
        wait_until("handoff reached ready_model", 10, || saw_switch.exists());

        // Press Stop BEFORE releasing `ready_model`: disk must clear `turn` and persist returned
        // drafts together so a restart before `ready_model` finishes never carries on a stopped turn.
        super::super::cancel(&key).unwrap();
        let rows = load_remembered_in(&hosted_path, 4000);
        let row = rows.into_iter().find(|r| r.account == acct && r.id == "s1").expect("remembered row");
        assert_eq!(row.turn, None, "Stop during ready_model must clear active turn marker on disk");
        assert!(row.paused_turn.is_some(), "Stop during ready_model must record paused turn on disk");
        let returned_texts: Vec<&str> = row.returned.iter().map(|m| m.text.as_str()).collect();
        assert_eq!(returned_texts, vec!["Stopped before dispatch"]);
        let recovered = row.into_hosted(4000);
        assert_eq!(recovered.cut_off, None, "restart after Stop during ready_model must not mark turn cut off");

        std::fs::write(&release_switch, "go").unwrap();
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn prompt_steer_timeout_followed_by_adapter_exit_clears_steering_and_flushes_deferred() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-timeout-exit-flushes-steering";
        let dir = store::test_dir(acct);
        let saw_steer = dir.join("saw_steer");
        let exit_gate = dir.join("exit_gate");
        let script = format!(
            r#"
count=0
while IFS= read -r line; do
    printf '%s\n' "$line" >> "$1"
    case "$line" in
        *'"method":"session/prompt"'*)
            count=$((count + 1))
            if [ "$count" -ge 2 ]; then
                : > '{saw_steer}'
                while [ ! -f '{exit_gate}' ]; do sleep 0.02; done
                exit 0
            fi
            ;;
    esac
done
"#,
            saw_steer = saw_steer.display(),
            exit_gate = exit_gate.display(),
        );
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        state().sessions.insert(key.clone(), Hosted { account: acct.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, ..Default::default() });
        let a = account(acct, "antigravity");

        send(&a, &key, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded", 10, || state().sessions[&key].prompt_id.is_some());
        let qa = send(&a, &key, "Draft A", None).unwrap().queued.unwrap();
        let _qb = send(&a, &key, "Draft B", None).unwrap().queued.unwrap();

        let err = steer_queued_with(&a, &key, &qa, None, Duration::from_millis(200), &dir, &dir, Unsteered::GoesNext).unwrap_err().to_string();
        assert!(err.contains("timed out"), "{err}");
        wait_until("adapter saw timed-out steer", 10, || saw_steer.exists());
        assert!(state().sessions[&key].steering.is_some(), "timed-out steer retains claim until resolved");

        // Adapter exits: `let_go` runs and clears `running`/`superseded`, and must flush `h.steering`
        // so deferred Draft B is returned to `h.returned` instead of staying stuck in `h.steering`.
        std::fs::write(&exit_gate, "go").unwrap();
        wait_until("adapter exit flushes steering and returns deferred Draft B", 10, || {
            let st = state();
            let h = &st.sessions[&key];
            !h.running && h.steering.is_none() && h.returned.iter().any(|m| m.text == "Draft B")
        });
        {
            let st = state();
            let h = &st.sessions[&key];
            assert!(h.steering.is_none());
            assert!(h.superseded.is_none());
            let returned: Vec<&str> = h.returned.iter().map(|m| m.text.as_str()).collect();
            assert_eq!(returned, vec!["Draft B"]);
        }
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn notify_superseded_and_timeout_share_recovery_lock_without_dropping_settlement() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-timeout-vs-notify-lock";
        let dir = store::test_dir(acct);
        let saw_steer = dir.join("saw_steer");
        let reject_gate = dir.join("reject_gate");
        // Adapter withholds turn 1's response; the test calls `notify_superseded` directly and
        // drops the channel message before `finish_prompt_steer`'s timeout expires, simulating the
        // exact interleaving where `notify_superseded` observed `Pending` right before timeout.
        let script = format!(
            r#"
parent=$$
count=0
while IFS= read -r line; do
    printf '%s\n' "$line" >> "$1"
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/prompt"'*)
            count=$((count + 1))
            if [ "$count" -eq 2 ]; then
                : > '{saw_steer}'
                (
                    while [ ! -f '{reject_gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
                    if [ -f '{reject_gate}' ]; then
                        echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{{\"code\":-32603,\"message\":\"late reject\"}}}}"
                    fi
                ) &
            elif [ "$count" -ge 3 ]; then
                echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
            fi
            ;;
    esac
done
"#,
            saw_steer = saw_steer.display(),
            reject_gate = reject_gate.display(),
        );
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        state().sessions.insert(key.clone(), Hosted { account: acct.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, ..Default::default() });
        let a = account(acct, "antigravity");

        send(&a, &key, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded", 10, || state().sessions[&key].prompt_id.is_some());
        let first_prompt_id = state().sessions[&key].prompt_id.unwrap();
        let (prep, msg) = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            let _ = queue::enqueue(h, "Recover across lock".into(), Some(QueueAuthor::User));
            let prep = prep_prompt_steer(h, ag.lease()).unwrap();
            let msg = h.queue.remove(0);
            h.steering = Some(SteerClaim::written(msg.clone(), Vec::new(), Vec::new()));
            (prep, msg)
        };
        // Write the steer RPC and start its waiter thread first, then deterministically record
        // `prev_settled` under `recovery` (without sending on `tx`) BEFORE calling
        // `finish_prompt_steer_after_write` with an already-expired deadline. Zero timing race!
        let (req_id, rx) = prep
            .ag
            .client
            .start_request_if("session/prompt", json!({ "sessionId": prep.session_id, "prompt": [{ "type": "text", "text": msg.text }] }), None, || true)
            .unwrap()
            .unwrap();
        {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            h.prompt_id = Some(req_id);
            let mut rec = prep.recovery.lock().unwrap();
            rec.steer_id = Some(msg.id.clone());
            rec.queued = Some((msg.clone(), Vec::new(), Vec::new()));
        }
        run_turn_loop(
            prep.ag.0.clone(),
            key.clone(),
            Some(TurnStart::Resumed(
                prep.new_turn.clone(),
                req_id,
                rx,
                prep.prev_since,
                Some(SteerHandoff {
                    key: key.clone(),
                    prev_turn: prep.prev_turn.clone(),
                    prev_prompt_id: prep.prev_prompt_id,
                    new_turn: prep.new_turn.clone(),
                    prev_steer_recovery: None,
                    recovery: prep.recovery.clone(),
                    tx: prep.signal_tx.clone(),
                    rollback_guard: None,
                }),
            )),
        );
        wait_until("steer written", 10, || saw_steer.exists());
        {
            let mut st = state();
            if let Some(s) = st.sessions.get_mut(&key).unwrap().superseded.take() {
                s.recovery.lock().unwrap().prev_settled = Some(Ok(json!({ "stopReason": "end_turn" })));
            }
        }
        let expired = Instant::now().checked_sub(Duration::from_millis(10)).unwrap_or_else(Instant::now);
        let res = finish_prompt_steer_after_write(&key, prep, true, expired).unwrap();
        assert!(matches!(res, PromptSteerResult::Steered(_)), "must observe prev_settled under lock instead of timing out: {res:?}");
        // Releasing `-32603` now must recover and re-run the prompt cleanly!
        std::fs::write(&reject_gate, "go").unwrap();
        wait_until("rejected prompt recovered and ran", 10, || !state().sessions[&key].running && state().sessions[&key].queue.is_empty());
        assert_eq!(state().sessions[&key].error, None);
        let sends = heard(&dir).into_iter().filter(|l| l.contains("Recover across lock")).count();
        assert_eq!(sends, 2, "prompt must be recovered and run after lock-synchronized handoff");
        let _ = first_prompt_id;
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn prompt_steer_rejected_after_non_clean_previous_turn_returns_selection_and_queue() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-non-clean-prev-reject";
        let dir = store::test_dir(acct);
        let active = dir.join("active");
        let reject_gate = dir.join("reject_gate");
        // Turn 1 answers `refusal` when steer arrives; steer withholds `-32603` until `reject_gate`.
        let script = format!(
            r#"
parent=$$
while IFS= read -r line; do
    printf '%s\n' "$line" >> "$1"
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/prompt"'*)
            if [ -f '{active}' ]; then
                prev=$(cat '{active}')
                rm -f '{active}'
                echo "{{\"jsonrpc\":\"2.0\",\"id\":$prev,\"result\":{{\"stopReason\":\"refusal\"}}}}"
                (
                    while [ ! -f '{reject_gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
                    if [ -f '{reject_gate}' ]; then
                        echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{{\"code\":-32603,\"message\":\"steer rejected\"}}}}"
                    fi
                ) &
            else
                printf '%s' "$id" > '{active}'
            fi
            ;;
    esac
done
"#,
            active = active.display(),
            reject_gate = reject_gate.display(),
        );
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        state().sessions.insert(key.clone(), Hosted { account: acct.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, ..Default::default() });
        let a = account(acct, "antigravity");

        send(&a, &key, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded", 10, || state().sessions[&key].prompt_id.is_some());
        let _qa = send(&a, &key, "Draft A", None).unwrap().queued.unwrap();
        let qb = send(&a, &key, "Draft B", None).unwrap().queued.unwrap();
        let _qc = send(&a, &key, "Draft C", None).unwrap().queued.unwrap();

        let err = steer_queued(&a, &key, &qb, None).unwrap_err().to_string();
        assert!(err.contains("Couldn't confirm Send now"), "unsuccessful previous refusal must not report confirmed delivery: {err}");
        assert!(state().sessions[&key].steering.is_none(), "steering claim must move to steer_recovery once previous turn settled");
        assert!(state().sessions[&key].steer_recovery.is_some(), "post-unsuccessful recovery must stay alive until new prompt settles");
        std::fs::write(&reject_gate, "go").unwrap();
        wait_until("failed turn settles and returns A, B, C", 10, || !state().sessions[&key].running);
        {
            let st = state();
            let h = &st.sessions[&key];
            assert!(h.error.as_deref().is_some_and(|e| e.starts_with("The agent refused.")), "{:?}", h.error);
            assert!(h.queue.is_empty());
            let returned: Vec<&str> = h.returned.iter().map(|m| m.text.as_str()).collect();
            assert_eq!(returned, vec!["Draft A", "Draft B", "Draft C"], "rejection after refusal must return selection + remaining queue in FIFO order");
        }
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn prompt_steer_stop_after_handoff_before_rejection_preserves_returned_order() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-stop-after-handoff-order";
        let dir = store::test_dir(acct);
        let active = dir.join("active");
        let reject_gate = dir.join("reject_gate");
        let script = format!(
            r#"
parent=$$
while IFS= read -r line; do
    printf '%s\n' "$line" >> "$1"
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/prompt"'*)
            if [ -f '{active}' ]; then
                prev=$(cat '{active}')
                rm -f '{active}'
                echo "{{\"jsonrpc\":\"2.0\",\"id\":$prev,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
                (
                    while [ ! -f '{reject_gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
                    if [ -f '{reject_gate}' ]; then
                        echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{{\"code\":-32603,\"message\":\"steer rejected\"}}}}"
                    fi
                ) &
            else
                printf '%s' "$id" > '{active}'
            fi
            ;;
    esac
done
"#,
            active = active.display(),
            reject_gate = reject_gate.display(),
        );
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        state().sessions.insert(key.clone(), Hosted { account: acct.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, ..Default::default() });
        let a = account(acct, "antigravity");

        send(&a, &key, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded", 10, || state().sessions[&key].prompt_id.is_some());
        let qa = send(&a, &key, "Draft A", None).unwrap().queued.unwrap();
        let qb = send(&a, &key, "Draft B", None).unwrap().queued.unwrap();
        let _qc = send(&a, &key, "Draft C", None).unwrap().queued.unwrap();

        // Steer B; previous turn ends cleanly and clears `h.steering`.
        steer_queued(&a, &key, &qb, None).unwrap();
        assert!(state().sessions[&key].steering.is_none());

        // Press Stop before B's rejection arrives: A and C stay deferred in `steer_recovery` so an
        // open `SessionReply` cannot acknowledge C ahead of B's delayed rejection.
        super::super::cancel(&key).unwrap();
        {
            let st = state();
            assert!(st.sessions[&key].returned.is_empty(), "A and C must stay deferred until B resolves: {:?}", st.sessions[&key].returned);
        }
        let _ = qa;

        // Now release B's `-32603` rejection: A, B, and C flush in exact [Draft A, Draft B, Draft C]
        // FIFO order.
        std::fs::write(&reject_gate, "go").unwrap();
        wait_until("turn finishes with A, B, and C flushed in order", 10, || !state().sessions[&key].running);
        let after_reject: Vec<String> = state().sessions[&key].returned.iter().map(|m| m.text.clone()).collect();
        assert_eq!(after_reject, vec!["Draft A", "Draft B", "Draft C"], "reply box draft order must stay FIFO across Stop and delayed rejection");
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn prompt_steer_recovery_survives_server_handover_before_rejection() {
        if crate::os::is_windows() {
            return;
        }
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-steer-handover-reject";
        let dir = store::test_dir(acct);
        let active = dir.join("active");
        let reject_gate = dir.join("reject_gate");
        let script = format!(
            r#"
parent=$$
rejected=0
while IFS= read -r line; do
    printf '%s\n' "$line" >> "$1"
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/prompt"'*)
            if [ "$rejected" = "0" ] && [ -f '{active}' ]; then
                rejected=1
                prev=$(cat '{active}')
                rm -f '{active}'
                echo "{{\"jsonrpc\":\"2.0\",\"id\":$prev,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
                (
                    while [ ! -f '{reject_gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
                    if [ -f '{reject_gate}' ]; then
                        echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{{\"code\":-32603,\"message\":\"steer rejected after handover\"}}}}"
                    fi
                ) &
            elif [ "$rejected" = "0" ]; then
                printf '%s' "$id" > '{active}'
            else
                echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
            fi
            ;;
    esac
done
"#,
            active = active.display(),
            reject_gate = reject_gate.display(),
        );
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        state().sessions.insert(key.clone(), Hosted { account: acct.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, ..Default::default() });
        let a = account(acct, "antigravity");

        send(&a, &key, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded", 10, || state().sessions[&key].prompt_id.is_some());
        let qb = send(&a, &key, "Survive handover steer", None).unwrap().queued.unwrap();

        steer_queued(&a, &key, &qb, None).unwrap();
        assert!(state().sessions[&key].steer_recovery.is_some(), "post-handoff steer recovery must live on Hosted");

        // Hand over the live adapter and sessions (serializing & deserializing via JSON, as `exec` does)
        // BEFORE the adapter rejects the replacement RPC.
        let handed = super::super::handover::hand_over_matching(|name| name == acct);
        assert_eq!(handed.len(), 1, "live adapter with handed-off steer must hand over cleanly");
        let mut h = handed.into_iter().next().unwrap();
        let (stdin_fd, stdout_fd, lifeline_fd) = (h.stdin_fd, h.stdout_fd, h.lifeline_fd);
        let json_str = serde_json::to_string(&h).unwrap();
        let mut round_tripped: super::super::handover::Handed = serde_json::from_str(&json_str).unwrap();
        round_tripped.stdin_fd = stdin_fd;
        round_tripped.stdout_fd = stdout_fd;
        round_tripped.lifeline_fd = lifeline_fd;
        h.stdin_fd = -1;
        h.stdout_fd = -1;
        h.lifeline_fd = -1;
        drop(h);
        state().sessions.remove(&key);

        let taken = super::super::handover::take_over(vec![round_tripped]);
        assert_eq!(taken, 1);

        // Now release `-32603` on the resumed server: it must recover and run the prompt cleanly!
        std::fs::write(&reject_gate, "go").unwrap();
        wait_until("resumed server recovers and runs rejected steer", 10, || !state().sessions[&key].running && state().sessions[&key].queue.is_empty());
        assert_eq!(state().sessions[&key].error, None, "handover must preserve recovery so rejection doesn't fail the turn");
        let sends = heard(&dir).into_iter().filter(|l| l.contains("Survive handover steer")).count();
        assert_eq!(sends, 2, "rejected prompt must be restored and re-run after server handover");
        cleanup(acct, &key, &dir);
    }

    /// Helper script for Antigravity prompt-steer tests where turn 1 settles cleanly (or with a
    /// custom `stopReason` in `prev_reason`) when `prev_gate` appears, and the second (steering)
    /// `session/prompt` stays pending until `reject_gate` appears and then returns `-32603`
    /// (subsequent prompts succeed with `end_turn`).
    fn agy_delayed_reject_script(active: &Path, saw_steer: &Path, prev_gate: &Path, prev_reason: &str, reject_gate: &Path) -> String {
        format!(
            r#"
parent=$$
(
    while [ ! -f '{prev_gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
    cur=$(cat '{active}' 2>/dev/null || true)
    if [ -n "$cur" ] && [ -f '{prev_gate}' ]; then
        echo "{{\"jsonrpc\":\"2.0\",\"id\":$cur,\"result\":{{\"stopReason\":\"{prev_reason}\"}}}}"
    fi
) &
w1=$!
(
    while [ ! -f '{reject_gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
    sid=$(cat '{saw_steer}' 2>/dev/null || true)
    if [ -n "$sid" ] && [ -f '{reject_gate}' ]; then
        echo "{{\"jsonrpc\":\"2.0\",\"id\":$sid,\"error\":{{\"code\":-32603,\"message\":\"delayed steer rejected\"}}}}"
    fi
) &
w2=$!
trap 'kill $w1 $w2 2>/dev/null || true' EXIT
while IFS= read -r line; do
    printf '%s\n' "$line" >> "$1"
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/prompt"'*)
            if [ ! -f '{active}' ]; then
                printf '%s' "$id" > '{active}'
            elif [ ! -f '{saw_steer}' ]; then
                printf '%s' "$id" > '{saw_steer}'
            else
                echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
            fi
            ;;
        *'"method":"session/cancel"'*)
            ;;
    esac
done
"#,
            active = active.display(),
            saw_steer = saw_steer.display(),
            prev_gate = prev_gate.display(),
            prev_reason = prev_reason,
            reject_gate = reject_gate.display(),
        )
    }

    #[test]
    fn prompt_steer_previous_cancelled_keeps_claim_and_recovers_draft_on_new_rejection() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        // Part 1: deterministic signal sequence — previous prompt settles with `stopReason:
        // "cancelled"`, then new prompt returns `-32603` within the wait window -> rolls back and
        // puts draft in `h.returned`.
        let acct = "test-agy-prev-cancelled-reject-fast";
        let dir = store::test_dir(acct);
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, "while IFS= read -r _; do :; done", &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        let prev_turn = Claim::already_sent();
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                running: true,
                turn: Some(prev_turn),
                prompt_id: Some(7),
                since: 1000,
                ..Default::default()
            },
        );
        let (prep, draft_a) = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            let _ = queue::enqueue(h, "Draft A".into(), Some(QueueAuthor::User));
            let prep = prep_prompt_steer(h, ag.lease()).unwrap();
            let draft_a = h.queue.remove(0);
            h.steering = Some(SteerClaim::written(draft_a.clone(), Vec::new(), Vec::new()));
            h.superseded = None;
            (prep, draft_a)
        };
        {
            let mut rec = prep.recovery.lock().unwrap();
            rec.steer_id = Some(draft_a.id.clone());
            rec.queued = Some((draft_a, Vec::new(), Vec::new()));
            rec.prev_settled = Some(Ok(json!({ "stopReason": "cancelled" })));
        }
        prep.signal_tx.send(SteerSignal::PreviousSettled).unwrap();
        prep.signal_tx.send(SteerSignal::NewSettled(NewSteerOutcome::Refused(anyhow!("delayed steer rejected"), None))).unwrap();
        let err = finish_prompt_steer_after_write(&key, prep, true, Instant::now() + Duration::from_secs(5)).unwrap_err().to_string();
        assert!(err.contains("delayed steer rejected"), "{err}");
        wait_until("session settles cancelled and returns draft A", 10, || !state().sessions[&key].running);
        let h = state().sessions[&key].clone();
        assert!(h.queue.is_empty(), "cancelled turn must not keep runnable queue");
        assert_eq!(h.returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["Draft A"]);
        cleanup(acct, &key, &dir);

        // Part 2: previous prompt settles with `stopReason: "cancelled"` and new prompt stays open
        // past the 1s wait -> returns uncertain, moves claim into `h.steer_recovery` (so handover
        // isn't blocked), then delayed `-32603` settles the cancelled turn and recovers draft A.
        let acct2 = "test-agy-prev-cancelled-reject-delayed";
        let dir2 = store::test_dir(acct2);
        let active2 = dir2.join("active");
        let saw_steer2 = dir2.join("saw_steer");
        let prev_gate2 = dir2.join("prev_gate");
        let reject_gate2 = dir2.join("reject_gate");
        let script2 = agy_delayed_reject_script(&active2, &saw_steer2, &prev_gate2, "cancelled", &reject_gate2);
        let key2 = key_of(Harness::Antigravity, acct2, "s1");
        let ag2 = stand_in(acct2, &script2, &dir2);
        *ag2.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        state().sessions.insert(key2.clone(), Hosted { account: acct2.into(), id: "s1".into(), cwd: dir2.to_string_lossy().into_owned(), loaded: true, ..Default::default() });
        let a2 = account(acct2, "antigravity");

        send(&a2, &key2, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded (part 2)", 10, || state().sessions[&key2].prompt_id.is_some());
        let qa2 = queue::enqueue(state().sessions.get_mut(&key2).unwrap(), "Draft delayed".into(), Some(QueueAuthor::User));
        let key2_bg = key2.clone();
        let id2_bg = qa2.id.clone();
        let a2_bg = a2.clone();
        let t2 = std::thread::spawn(move || steer_queued(&a2_bg, &key2_bg, &id2_bg, None));
        wait_until("adapter saw steer prompt (part 2)", 10, || saw_steer2.exists());
        std::fs::write(&prev_gate2, "go").unwrap();
        let err2 = t2.join().unwrap().unwrap_err().to_string();
        assert!(err2.contains("Couldn't confirm Send now"), "must report uncertain, not delivered: {err2}");
        assert!(state().sessions[&key2].steering.is_none(), "steering claim must move to steer_recovery once previous turn settled");
        assert!(state().sessions[&key2].steer_recovery.is_some(), "post-unsuccessful recovery must stay alive until new prompt settles");
        std::fs::write(&reject_gate2, "go").unwrap();
        wait_until("delayed rejection settles cancelled turn and returns draft", 10, || !state().sessions[&key2].running);
        let h2 = state().sessions[&key2].clone();
        assert!(h2.steering.is_none());
        assert!(h2.steer_recovery.is_none());
        assert!(h2.queue.is_empty());
        assert_eq!(h2.returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["Draft delayed"]);
        cleanup(acct2, &key2, &dir2);
    }

    #[test]
    fn hand_over_with_waits_for_pending_rollback_guard_after_skipping_adapter() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-handover-waits-rollback-guard";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let saw = dir.join("saw");
        let gate = dir.join("gate");
        // Real adapter script: keeps turn 1 open and refuses `_session/steering` with `-32603`
        // once `gate` appears (exercising the real pre-registered `RollbackGuard` with zero gap).
        let script = format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"_session/steering"'*) touch '{}'; while [ ! -f '{}' ]; do sleep 0.02; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{{\"code\":-32603,\"message\":\"refused\"}}}}";; esac; done"#,
            saw.display(),
            gate.display(),
        );
        let key = key_of(Harness::Claude, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = claude_steer_caps();
        let review_text = crate::send::by_codealong("Automated PR review waiting for rollback");
        let a = account(acct, "claude");
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        send(&a, &key, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded", 5, || state().sessions[&key].prompt_id.is_some());
        let pending_req_id = state().sessions[&key].prompt_id.unwrap();
        let review = queue::enqueue(state().sessions.get_mut(&key).unwrap(), review_text, Some(QueueAuthor::Codealong));
        note_queue(&key);

        // Verify zero-gap detection on live `ag`: a still-pending RPC must not block handover
        // drain (so a hung adapter never stalls `exec`), while a popped RPC response requires
        // draining immediately even before the waiter thread wakes up.
        let guard_pending = RollbackGuard::new(acct, &key, Some(review.id.clone()), None, 0);
        guard_pending.set_rpc(ag.clone(), pending_req_id);
        assert!(wait_pending_rollbacks(Duration::from_millis(50), |n| n == acct), "in-flight pending RPC must not block handover drain");
        drop(guard_pending);

        let guard_popped = RollbackGuard::new(acct, &key, Some(review.id.clone()), None, 0);
        guard_popped.set_rpc(ag.clone(), pending_req_id + 999);
        assert!(!wait_pending_rollbacks(Duration::from_millis(30), |n| n == acct), "popped RPC response must require drain even before waiter wakes");
        drop(guard_popped);

        let key_bg = key.clone();
        let id_bg = review.id.clone();
        let a_bg = a.clone();
        let t = std::thread::spawn(move || steer_queued(&a_bg, &key_bg, &id_bg, None));
        wait_until("pre-write persisted and adapter saw steer", 5, || saw.exists());
        let before_disk: Vec<Remembered> = store::read_or_default(&hosted_path);
        assert!(before_disk[0].queue.is_empty(), "pre-write snapshot omits written automated review");

        // Pause inside the post-refusal `note_queue_locked` write so `hand_over_with` runs while
        // the real adapter refusal rollback is in flight (no manual `RollbackGuard::new()`).
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        super::super::remember::set_write_queue_hook(
            hosted_path.clone(),
            Some(Box::new(move || {
                let _ = entered_tx.send(());
                let _ = release_rx.recv();
                None
            })),
        );
        std::fs::write(&gate, "go").unwrap();
        entered_rx.recv_timeout(Duration::from_secs(5)).expect("entered post-refusal rollback write");

        let (done_tx, done_rx) = mpsc::channel();
        let acct_s = acct.to_string();
        let ho = std::thread::spawn(move || {
            let (handed, _) = super::super::handover::hand_over_with(|name| name == acct_s);
            let _ = done_tx.send(handed.len());
        });
        assert!(done_rx.recv_timeout(Duration::from_millis(120)).is_err(), "hand_over_with must block until real refusal rollback finishes");

        let _ = release_tx.send(());
        let _ = t.join().unwrap().unwrap_err();
        let _handed_len = done_rx.recv_timeout(Duration::from_secs(5)).expect("hand_over_with resumes once rollback finishes");
        ho.join().unwrap();
        let after_disk: Vec<Remembered> = store::read_or_default(&hosted_path);
        assert_eq!(after_disk[0].queue.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![review.id.as_str()], "hosted.json must contain restored review before hand_over returns");

        // Timeout fallback: if a non-delivered rollback stalls past drain timeout,
        // `persist_timed_out_rollbacks` persists the recovered automated review before `exec`.
        {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            h.queue.clear();
            let held = queue::make_as(crate::send::by_codealong("Timed-out rollback review"), Some(QueueAuthor::Codealong));
            h.steering = Some(SteerClaim::written(held.clone(), Vec::new(), Vec::new()));
            let held_id = held.id.clone();
            let orig_turn = h.turn.clone();
            drop(st);
            note_queue(&key);
            let before_fb: Vec<Remembered> = store::read_or_default(&hosted_path);
            assert!(before_fb[0].queue.is_empty());

            let stalled = RollbackGuard::new(acct, &key, Some(held_id.clone()), orig_turn, 0);
            stalled.mark_finishing(FlightOutcome::NotDelivered);
            assert!(!wait_pending_rollbacks(Duration::from_millis(25), |n| n == acct));
            let sync = lock_turn_sync();
            persist_timed_out_rollbacks(&sync, |n| n == acct);
            drop(sync);
            drop(stalled);

            let after_fb: Vec<Remembered> = store::read_or_default(&hosted_path);
            assert_eq!(after_fb[0].queue.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![held_id.as_str()], "timeout fallback must durably recover review before exec");
            assert!(state().sessions[&key].steering.is_none());
        }
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn send_held_rejects_superseded_review_on_both_idle_and_busy_paths() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-send-held-superseded";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let script = r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/prompt"'*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"stopReason\":\"end_turn\"}}";; esac; done"#;
        let key = key_of(Harness::Claude, acct, "s1");
        let ag = stand_in(acct, script, &dir);
        *ag.caps.lock().unwrap() = claude_steer_caps();
        let a = account(acct, "claude");
        let old_review_text = crate::send::by_codealong(
            "Codex reviewed your pull request #99 “Fix steer” (https://github.com/codealong/codealong/pull/99) at 1111111, as gwen has another agent review the pull requests their sessions open. Its review is in [r1.md](files/a/r1.md).",
        );
        let new_review_text = crate::send::by_codealong(
            "Codex reviewed your pull request #99 “Fix steer” (https://github.com/codealong/codealong/pull/99) at 2222222, as gwen has another agent review the pull requests their sessions open. Its review is in [r2.md](files/b/r2.md).",
        );
        let old_review = queue::make_as(old_review_text, Some(QueueAuthor::Codealong));

        // Part 1: idle path (`!h.running`) — another turn superseded `h.steering` in the gap.
        let mut sc = SteerClaim::new(old_review.clone(), Vec::new(), Vec::new());
        sc.superseded = true;
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                running: false,
                steering: Some(sc),
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        let err_idle = send_held(&a, &key, old_review.clone(), 0, None).unwrap_err().to_string();
        assert!(err_idle.contains(queue::REPLACED), "idle send_held must reject superseded review: {err_idle}");
        assert!(state().sessions[&key].steering.is_none());
        assert!(!state().sessions[&key].running);
        assert!(heard(&dir).is_empty(), "superseded old review must never be sent to adapter");

        // Part 2: busy path (`h.running == true`) — newer review is already in `h.queue`.
        let new_review = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            h.running = true;
            h.turn = Some(Claim::already_sent());
            let mut sc2 = SteerClaim::new(old_review.clone(), Vec::new(), Vec::new());
            sc2.superseded = true;
            h.steering = Some(sc2);
            queue::enqueue(h, new_review_text, Some(QueueAuthor::Codealong))
        };
        let err_busy = send_held(&a, &key, old_review.clone(), 0, None).unwrap_err().to_string();
        assert!(err_busy.contains(queue::REPLACED), "busy send_held must reject superseded review: {err_busy}");
        let h = state().sessions[&key].clone();
        assert!(h.steering.is_none());
        assert_eq!(h.queue.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![new_review.id.as_str()], "old review must not overwrite newer review in queue");
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn superseded_review_is_aborted_before_reaching_adapter_pipe_in_both_modes() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let old_review_text = crate::send::by_codealong(
            "Codex reviewed your pull request #101 “Fix steer” (https://github.com/codealong/codealong/pull/101) at 1111111, as gwen has another agent review the pull requests their sessions open. Its review is in [r1.md](files/a/r1.md).",
        );
        let new_review_text = crate::send::by_codealong(
            "Codex reviewed your pull request #101 “Fix steer” (https://github.com/codealong/codealong/pull/101) at 2222222, as gwen has another agent review the pull requests their sessions open. Its review is in [r2.md](files/b/r2.md).",
        );

        // Part 1: extension mode (`send_steer_guarded`) aborts before writing `_session/steering`.
        let acct1 = "test-superseded-pipe-ext";
        let (dir1, key1) = setup(acct1, Harness::Claude, &steer_script("injected"), claude_steer_caps());
        let old_msg = queue::make_as(old_review_text.clone(), Some(QueueAuthor::Codealong));
        let orig_turn = Claim::already_sent();
        let ag1 = state().agents[acct1].clone();
        {
            let mut st = state();
            let h = st.sessions.get_mut(&key1).unwrap();
            h.turn = Some(orig_turn.clone());
            let mut sc = SteerClaim::written(old_msg.clone(), Vec::new(), Vec::new());
            sc.superseded = true;
            h.steering = Some(sc);
        }
        let wire = send_steer_guarded(&ag1, &key1, "s1", &old_msg.text, &Some(orig_turn), None, 0, Some(&old_msg.id), true, REQUEST_TIMEOUT, &dir1, &dir1, None);
        assert!(matches!(wire, SteerWire::PreWriteAborted(_)), "superseded extension steer must abort before write");
        assert!(heard(&dir1).is_empty(), "superseded review must never reach adapter pipe");
        cleanup(acct1, &key1, &dir1);

        // Part 2: prompt-steer mode (`finish_prompt_steer`) aborts before writing `session/prompt`.
        let acct2 = "test-superseded-pipe-prompt";
        let dir2 = store::test_dir(acct2);
        let active2 = dir2.join("active");
        let gate2 = dir2.join("gate");
        let script2 = agy_async_script(&active2, &gate2);
        let key2 = key_of(Harness::Antigravity, acct2, "s1");
        let ag2 = stand_in(acct2, &script2, &dir2);
        *ag2.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        state().sessions.insert(key2.clone(), Hosted { account: acct2.into(), id: "s1".into(), cwd: dir2.to_string_lossy().into_owned(), loaded: true, ..Default::default() });
        let a2 = account(acct2, "antigravity");
        send(&a2, &key2, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded", 10, || state().sessions[&key2].prompt_id.is_some());
        let (prep, old_held) = {
            let mut st = state();
            let h = st.sessions.get_mut(&key2).unwrap();
            let _ = queue::enqueue(h, old_review_text.clone(), Some(QueueAuthor::Codealong));
            let prep = prep_prompt_steer(h, ag2.lease()).unwrap();
            let old_held = h.queue.remove(0);
            h.steering = Some(SteerClaim::new(old_held.clone(), Vec::new(), Vec::new()));
            let _ = queue::enqueue(h, new_review_text, Some(QueueAuthor::Codealong));
            assert!(h.steering.as_ref().unwrap().superseded);
            (prep, old_held)
        };
        let err = finish_prompt_steer(&key2, &old_held.text, prep, Some((old_held.clone(), Vec::new(), Vec::new())), REQUEST_TIMEOUT, &dir2, &dir2)
            .unwrap_err()
            .to_string();
        assert!(err.contains(queue::REPLACED), "{err}");
        assert!(!heard(&dir2).iter().any(|l| l.contains("1111111")), "superseded old review must never be written to adapter pipe");
        std::fs::write(&gate2, "go").unwrap();
        cleanup(acct2, &key2, &dir2);
    }

    #[test]
    fn superseded_unwritten_steer_omitted_from_hosted_json_across_enqueue_and_unqueue() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-superseded-unwritten-disk";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, "while IFS= read -r _; do :; done", &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        let a = account(acct, "antigravity");
        let old_review_text = crate::send::by_codealong(
            "Codex reviewed your pull request #105 “Fix steer” (https://github.com/codealong/codealong/pull/105) at 1111111, as gwen has another agent review the pull requests their sessions open. Its review is in [r1.md](files/a/r1.md).",
        );
        let new_review_text = crate::send::by_codealong(
            "Codex reviewed your pull request #105 “Fix steer” (https://github.com/codealong/codealong/pull/105) at 2222222, as gwen has another agent review the pull requests their sessions open. Its review is in [r2.md](files/b/r2.md).",
        );
        let old_review = queue::make_as(old_review_text, Some(QueueAuthor::Codealong));
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                running: true,
                turn: Some(Claim::already_sent()),
                since: 1000,
                steering: Some(SteerClaim::new(old_review.clone(), Vec::new(), Vec::new())),
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        note_queue(&key);
        // Enqueue replacement through production `send_as` -> `enqueue_running`.
        let sent = super::super::send_as(&a, &key, &new_review_text, None, Some(QueueAuthor::Codealong)).unwrap();
        let new_id = sent.queued.expect("replacement queued id");
        let after_enqueue: Vec<Remembered> = store::read_or_default(&hosted_path);
        assert_eq!(after_enqueue[0].queue.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![new_id.as_str()], "tentative enqueue snapshot must omit superseded unwritten steer");

        // Remove replacement through production `unqueue` -> disk must now have NO runnable reviews.
        super::super::unqueue(&key, &new_id).unwrap();
        let after_remove: Vec<Remembered> = store::read_or_default(&hosted_path);
        assert!(after_remove[0].queue.is_empty(), "removing replacement must not re-serialize superseded unwritten steer: {:?}", after_remove[0].queue);
        let reloaded = load_remembered_in(&hosted_path, 2000)[0].clone().into_hosted(2000);
        assert!(reloaded.queue.is_empty(), "cold reload must not resurrect superseded review");
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn stop_while_steering_sole_ordinary_draft_preserves_order_behind_priority_next() {
        let acct = "test-stop-steer-behind-priority-next";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let saw = dir.join("saw");
        let gate = dir.join("gate");
        let script = format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"_session/steering"'*) touch '{}'; while [ ! -f '{}' ]; do sleep 0.02; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"outcome\":\"promptRequired\"}}}}";; esac; done"#,
            saw.display(),
            gate.display(),
        );
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let key = key_of(Harness::Claude, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = claude_steer_caps();
        let draft_p = queue::make_as("Draft P".into(), Some(QueueAuthor::User));
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                running: true,
                turn: Some(Claim::already_sent()),
                since: 1000,
                priority_next: vec![draft_p],
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        // Q is the sole ordinary queued draft while P sits ahead of it in `priority_next`.
        let qq = queue::enqueue(state().sessions.get_mut(&key).unwrap(), "Draft Q".into(), Some(QueueAuthor::User));
        let a = account(acct, "claude");
        let key_bg = key.clone();
        let id_bg = qq.id.clone();
        let t = std::thread::spawn(move || steer_queued(&a, &key_bg, &id_bg, None));
        wait_until("adapter saw steer for Q", 5, || saw.exists());
        cancel(&key).unwrap();

        let saved = load_remembered_in(&hosted_path, 2000);
        let disk_texts: Vec<&str> = saved[0].returned.iter().map(|m| m.text.as_str()).collect();
        assert_eq!(disk_texts, vec!["Draft P", "Draft Q"], "disk snapshot must keep [P, Q]");

        std::fs::write(&gate, "go").unwrap();
        let err = t.join().unwrap().unwrap_err().to_string();
        assert!(err.contains("stopped"), "{err}");
        let live_texts: Vec<String> = state().sessions[&key].returned.iter().map(|m| m.text.clone()).collect();
        assert_eq!(live_texts, vec!["Draft P", "Draft Q"], "live returned drafts must keep [P, Q]");
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn remove_then_fresh_review_append_does_not_steal_rollback_anchor() {
        let acct = "test-steer-remove-fresh-review-anchor";
        let dir = store::test_dir(acct);
        let saw = dir.join("saw");
        let gate = dir.join("gate");
        let script = format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"_session/steering"'*) touch '{}'; while [ ! -f '{}' ]; do sleep 0.02; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"outcome\":\"failed\"}}}}";; esac; done"#,
            saw.display(),
            gate.display(),
        );
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let key = key_of(Harness::Claude, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = claude_steer_caps();
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                running: true,
                turn: Some(Claim::already_sent()),
                since: 1000,
                ..Default::default()
            },
        );
        let review_a_old = crate::send::by_codealong(
            "Codex reviewed your pull request #88 “Fix steer” (https://github.com/codealong/codealong/pull/88) at 1111111, as gwen has another agent review the pull requests their sessions open. Its review is in [r1.md](files/a/r1.md).",
        );
        let review_a_fresh = crate::send::by_codealong(
            "Codex reviewed your pull request #88 “Fix steer” (https://github.com/codealong/codealong/pull/88) at 2222222, as gwen has another agent review the pull requests their sessions open. Its review is in [r2.md](files/b/r2.md).",
        );
        let (ra, rb) = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            let ra = queue::enqueue(h, review_a_old, Some(QueueAuthor::Codealong));
            let rb = queue::enqueue(h, crate::send::by_codealong("Automated B"), Some(QueueAuthor::Codealong));
            (ra, rb)
        };
        let a = account(acct, "claude");
        let key_bg = key.clone();
        let id_bg = rb.id.clone();
        let t = std::thread::spawn(move || steer_queued(&a, &key_bg, &id_bg, None));
        wait_until("adapter saw steer for B", 5, || saw.exists());

        // Remove original review A, then append X and a fresh review for PR #88 at the back.
        super::super::unqueue(&key, &ra.id).unwrap();
        let (rx, r_fresh) = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            let rx = queue::enqueue(h, crate::send::by_codealong("Automated X"), Some(QueueAuthor::Codealong));
            let r_fresh = queue::enqueue(h, review_a_fresh, Some(QueueAuthor::Codealong));
            (rx, r_fresh)
        };
        std::fs::write(&gate, "go").unwrap();
        let _ = t.join().unwrap().unwrap_err();
        let ids: Vec<String> = state().sessions[&key].queue.iter().map(|m| m.id.clone()).collect();
        assert_eq!(ids, vec![rb.id, rx.id, r_fresh.id], "freshly appended review after removal must not pull B behind later arrivals");
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn handover_after_clean_previous_end_turn_preserves_recovery_when_replacement_rejects_steer() {
        if crate::os::is_windows() {
            return;
        }
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-handover-delayed-reject";
        let dir = store::test_dir(acct);
        let active = dir.join("active");
        let saw_steer = dir.join("saw_steer");
        let prev_gate = dir.join("prev_gate");
        let reject_gate = dir.join("reject_gate");
        let script = agy_delayed_reject_script(&active, &saw_steer, &prev_gate, "end_turn", &reject_gate);
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        state().sessions.insert(key.clone(), Hosted { account: acct.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, ..Default::default() });
        let a = account(acct, "antigravity");

        send(&a, &key, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded", 10, || state().sessions[&key].prompt_id.is_some());
        let qa = queue::enqueue(state().sessions.get_mut(&key).unwrap(), "Draft survives handover".into(), Some(QueueAuthor::User));
        let key_bg = key.clone();
        let id_bg = qa.id.clone();
        let a_bg = a.clone();
        let t = std::thread::spawn(move || steer_queued(&a_bg, &key_bg, &id_bg, None));
        wait_until("adapter saw steer prompt", 10, || saw_steer.exists());
        // Previous turn finishes cleanly while replacement `session/prompt` stays open.
        std::fs::write(&prev_gate, "go").unwrap();
        let steered = t.join().unwrap().unwrap();
        assert!(steered.interrupted);
        assert!(state().sessions[&key].steering.is_none(), "steering claim cleared on clean handoff");
        assert!(state().sessions[&key].steer_recovery.is_some(), "post-handoff steer_recovery retained");

        // Live server handover + take_over while the replacement `session/prompt` is still pending.
        let handed = super::super::handover::hand_over_matching(|name| name == acct);
        assert_eq!(handed.len(), 1, "clean handoff session must hand over live");
        let wire_json = serde_json::to_string(&handed).unwrap();
        assert!(wire_json.contains("steer_recovery"), "handed payload must carry steer_recovery: {wire_json}");
        let mut round_tripped: Vec<super::super::handover::Handed> = serde_json::from_str(&wire_json).unwrap();
        round_tripped[0].stdin_fd = handed[0].stdin_fd;
        round_tripped[0].stdout_fd = handed[0].stdout_fd;
        round_tripped[0].lifeline_fd = handed[0].lifeline_fd;
        std::mem::forget(handed);
        state().sessions.remove(&key);
        let taken = super::super::handover::take_over(round_tripped);
        assert_eq!(taken, 1);

        // Now release the `-32603` rejection AFTER take_over: the replacement server must recover
        // and execute "Draft survives handover" instead of failing the turn and losing it.
        std::fs::write(&reject_gate, "go").unwrap();
        wait_until("replacement server recovers and runs rejected steer draft", 10, || {
            !state().sessions[&key].running && heard(&dir).iter().filter(|l| l.contains("Draft survives handover")).count() >= 2
        });
        assert!(state().sessions[&key].error.is_none(), "recovered rejection must settle cleanly: {:?}", state().sessions[&key].error);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn clean_handoff_retains_superseded_flag_for_delayed_rejection_after_replacement_removed() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-clean-handoff-superseded";
        let dir = store::test_dir(acct);
        let active = dir.join("active");
        let saw_steer = dir.join("saw_steer");
        let prev_gate = dir.join("prev_gate");
        let reject_gate = dir.join("reject_gate");
        let script = agy_delayed_reject_script(&active, &saw_steer, &prev_gate, "end_turn", &reject_gate);
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        state().sessions.insert(key.clone(), Hosted { account: acct.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, ..Default::default() });
        let a = account(acct, "antigravity");

        let old_review = crate::send::by_codealong(
            "Codex reviewed your pull request #120 “Fix steer” (https://github.com/codealong/codealong/pull/120) at 1111111, as gwen has another agent review the pull requests their sessions open. Its review is in [r1.md](files/a/r1.md).",
        );
        let new_review = crate::send::by_codealong(
            "Codex reviewed your pull request #120 “Fix steer” (https://github.com/codealong/codealong/pull/120) at 2222222, as gwen has another agent review the pull requests their sessions open. Its review is in [r2.md](files/b/r2.md).",
        );

        send(&a, &key, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded", 10, || state().sessions[&key].prompt_id.is_some());
        let r_old = queue::enqueue(state().sessions.get_mut(&key).unwrap(), old_review, Some(QueueAuthor::Codealong));
        let key_bg = key.clone();
        let id_bg = r_old.id.clone();
        let a_bg = a.clone();
        let t = std::thread::spawn(move || steer_queued(&a_bg, &key_bg, &id_bg, None));
        wait_until("adapter saw steer prompt", 10, || saw_steer.exists());
        std::fs::write(&prev_gate, "go").unwrap();
        t.join().unwrap().unwrap();
        assert!(state().sessions[&key].steering.is_none());

        // Newer review supersedes the in-flight steered review, then is removed before `-32603`.
        let r_new = super::super::send_as(&a, &key, &new_review, None, Some(QueueAuthor::Codealong)).unwrap().queued.unwrap();
        super::super::unqueue(&key, &r_new).unwrap();
        assert!(state().sessions[&key].queue.is_empty());

        std::fs::write(&reject_gate, "go").unwrap();
        wait_until("delayed rejection settles without resurrecting stale review", 10, || !state().sessions[&key].running);
        assert!(state().sessions[&key].queue.is_empty());
        assert_eq!(heard(&dir).iter().filter(|l| l.contains("1111111")).count(), 1, "superseded review must not be re-dispatched after delayed rejection");
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn stop_between_clean_handoff_and_delayed_rejection_preserves_fifo_order() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-stop-clean-handoff-delayed-reject";
        let dir = store::test_dir(acct);
        let active = dir.join("active");
        let saw_steer = dir.join("saw_steer");
        let prev_gate = dir.join("prev_gate");
        let reject_gate = dir.join("reject_gate");
        let script = agy_delayed_reject_script(&active, &saw_steer, &prev_gate, "end_turn", &reject_gate);
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        state().sessions.insert(key.clone(), Hosted { account: acct.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, ..Default::default() });
        let a = account(acct, "antigravity");

        send(&a, &key, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded", 10, || state().sessions[&key].prompt_id.is_some());
        let (qa, _qb) = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            let qa = queue::enqueue(h, "Draft A".into(), Some(QueueAuthor::User));
            let qb = queue::enqueue(h, "Draft B".into(), Some(QueueAuthor::User));
            (qa, qb)
        };
        let key_bg = key.clone();
        let id_bg = qa.id.clone();
        let a_bg = a.clone();
        let t = std::thread::spawn(move || steer_queued(&a_bg, &key_bg, &id_bg, None));
        wait_until("adapter saw steer prompt", 10, || saw_steer.exists());
        std::fs::write(&prev_gate, "go").unwrap();
        t.join().unwrap().unwrap();
        assert!(state().sessions[&key].steering.is_none());

        // Stop arrives between clean `end_turn` and the delayed `-32603` rejection: B must stay
        // deferred (not exposed in `h.returned`) until A resolves so `[A, B]` order holds.
        cancel(&key).unwrap();
        assert!(state().sessions[&key].returned.is_empty(), "Draft B must stay deferred until A's delayed rejection resolves: {:?}", state().sessions[&key].returned);

        std::fs::write(&reject_gate, "go").unwrap();
        wait_until("delayed rejection resolves and exposes [Draft A, Draft B]", 10, || !state().sessions[&key].running);
        let returned: Vec<String> = state().sessions[&key].returned.iter().map(|m| m.text.clone()).collect();
        assert_eq!(returned, vec!["Draft A", "Draft B"], "Stop between clean handoff and delayed rejection must preserve [A, B]");
        cleanup(acct, &key, &dir);
    }

    /// Helper script for consecutive three-prompt Antigravity tests: prompt 1 ends cleanly when
    /// prompt 2 arrives; prompt 2 stays open until `reject_second` sends `-32603`; prompt 3 writes
    /// `saw_third` and stays open until `finish_third` sends `end_turn` (or `-32603` when
    /// `reject_third` is true).
    fn agy_three_prompt_script(active: &Path, saw_third: &Path, reject_second: &Path, finish_third: &Path, reject_third: bool) -> String {
        let third_reply = if reject_third {
            r#"echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{\"code\":-32603,\"message\":\"third prompt rejected\"}}""#
        } else {
            r#"echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"stopReason\":\"end_turn\"}}""#
        };
        format!(
            r#"
parent=$$
count=0
while IFS= read -r line; do
    printf '%s\n' "$line" >> "$1"
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/prompt"'*)
            count=$((count + 1))
            if [ "$count" -eq 1 ]; then
                printf '%s' "$id" > '{active}'
            elif [ "$count" -eq 2 ]; then
                prev=$(cat '{active}')
                rm -f '{active}'
                echo "{{\"jsonrpc\":\"2.0\",\"id\":$prev,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
                (
                    while [ ! -f '{reject_second}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
                    if [ -f '{reject_second}' ]; then
                        echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{{\"code\":-32603,\"message\":\"second steer rejected\"}}}}"
                    fi
                ) &
            elif [ "$count" -eq 3 ]; then
                : > '{saw_third}'
                (
                    while [ ! -f '{finish_third}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
                    if [ -f '{finish_third}' ]; then
                        {third_reply}
                    fi
                ) &
            else
                echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
            fi
            ;;
        *'"method":"session/cancel"'*)
            ;;
    esac
done
"#,
            active = active.display(),
            saw_third = saw_third.display(),
            reject_second = reject_second.display(),
            finish_third = finish_third.display(),
            third_reply = third_reply,
        )
    }

    #[test]
    fn consecutive_steers_recover_earlier_rejected_prompt_without_disturbing_newer_claim() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-consecutive-steer-reject-b";
        let dir = store::test_dir(acct);
        let active = dir.join("active");
        let saw_c = dir.join("saw_c");
        let reject_b = dir.join("reject_b");
        let finish_c = dir.join("finish_c");
        let script = agy_three_prompt_script(&active, &saw_c, &reject_b, &finish_c, false);
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        state().sessions.insert(key.clone(), Hosted { account: acct.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, ..Default::default() });
        let a = account(acct, "antigravity");

        send(&a, &key, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded", 10, || state().sessions[&key].prompt_id.is_some());

        // Steer B from the reply box: Turn 1 returns `end_turn`, so B reports success while B's RPC stays open.
        let sent_b = steer_direct(&key, "Direct steer B", Some(QueueAuthor::User), true, REQUEST_TIMEOUT, &dir, &dir)
            .unwrap()
            .expect("steer B succeeded");
        assert!(!sent_b.uncertain);

        // Start steer C on a background thread while B is still open, then release B's `-32603`
        // rejection only once C has written its prompt and installed its claim.
        let key_c = key.clone();
        let dir_c = dir.clone();
        let steer_c = std::thread::spawn(move || steer_direct(&key_c, "Direct steer C", Some(QueueAuthor::User), true, REQUEST_TIMEOUT, &dir_c, &dir_c));
        wait_until("steer C installed claim and wrote prompt", 10, || saw_c.exists());

        std::fs::write(&reject_b, "go").unwrap();
        let sent_c = steer_c.join().unwrap().unwrap().expect("steer C must complete without being disturbed by B's rejection");
        assert!(!sent_c.uncertain, "C must receive B's clean prev_outcome instead of failing: {sent_c:?}");
        {
            let st = state();
            let h = &st.sessions[&key];
            assert!(h.running, "C must still own the running turn");
            let returned: Vec<&str> = h.returned.iter().map(|m| m.text.as_str()).collect();
            assert_eq!(returned, vec!["Direct steer B"], "rejected B must be recovered once without disturbing C");
        }

        std::fs::write(&finish_c, "go").unwrap();
        wait_until("steer C finishes cleanly", 10, || !state().sessions[&key].running);
        assert_eq!(state().sessions[&key].error, None);
        let returned: Vec<String> = state().sessions[&key].returned.iter().map(|m| m.text.clone()).collect();
        assert_eq!(returned, vec!["Direct steer B"], "B must stay recovered exactly once");
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn rejected_direct_draft_after_refusal_stays_out_of_runnable_queue_during_pending_model_switch() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-direct-reject-refusal-switch";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let active = dir.join("active");
        let reject_gate = dir.join("reject_gate");
        let saw_switch = dir.join("saw_switch");
        let release_switch = dir.join("release_switch");
        let script = format!(
            r#"
parent=$$
while IFS= read -r line; do
    printf '%s\n' "$line" >> "$1"
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/set_config_option"'*)
            : > '{saw_switch}'
            while [ ! -f '{release_switch}' ]; do sleep 0.02; done
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{}}}}"
            ;;
        *'"method":"session/prompt"'*)
            if [ -f '{active}' ]; then
                prev=$(cat '{active}')
                rm -f '{active}'
                echo "{{\"jsonrpc\":\"2.0\",\"id\":$prev,\"result\":{{\"stopReason\":\"refusal\"}}}}"
                (
                    while [ ! -f '{reject_gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
                    if [ -f '{reject_gate}' ]; then
                        echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{{\"code\":-32603,\"message\":\"direct rejected\"}}}}"
                    fi
                ) &
            else
                printf '%s' "$id" > '{active}'
            fi
            ;;
    esac
done
"#,
            active = active.display(),
            reject_gate = reject_gate.display(),
            saw_switch = saw_switch.display(),
            release_switch = release_switch.display(),
        );
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                options: json!([{ "id": "model", "category": "model", "currentValue": "m1", "options": [{ "value": "m1", "name": "M1" }, { "value": "m2", "name": "M2" }] }]),
                ..Default::default()
            },
        );
        let a = account(acct, "antigravity");

        send(&a, &key, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded", 10, || state().sessions[&key].prompt_id.is_some());
        let _qa = send(&a, &key, "Queued draft A", None).unwrap().queued.unwrap();
        // Queue a pending model switch so `run_turn_loop` pauses in `apply_queued_switch` AFTER
        // `on_settled` returns and BEFORE `finish_turn_fields` runs.
        state().sessions.get_mut(&key).unwrap().pending_model = Some("m2".into());

        let sent = steer_direct(&key, "Direct draft B", Some(QueueAuthor::User), true, REQUEST_TIMEOUT, &dir, &dir)
            .unwrap()
            .expect("direct steer settled with uncertain");
        assert!(sent.uncertain, "refusal stopReason must report uncertain until new prompt settles");

        // Release `-32603`: `on_settled` must persist `TurnMark::Done` + returned drafts (with an
        // EMPTY runnable queue) BEFORE `apply_queued_switch` delays final cleanup.
        std::fs::write(&reject_gate, "go").unwrap();
        wait_until("pending model switch entered after on_settled", 10, || saw_switch.exists());

        let rows = load_remembered_in(&hosted_path, 5000);
        let row = rows.into_iter().find(|r| r.account == acct && r.id == "s1").expect("remembered row");
        assert_eq!(row.turn, None, "failed turn marker must be cleared atomically with returned drafts");
        assert!(row.queue.is_empty(), "rejected direct draft and waiting queue must not stay in runnable queue: {:?}", row.queue);
        let disk_returned: Vec<&str> = row.returned.iter().map(|m| m.text.as_str()).collect();
        assert_eq!(disk_returned, vec!["Queued draft A", "Direct draft B"]);
        let recovered = row.into_hosted(5000);
        assert_eq!(recovered.cut_off, None, "cold restart during pending switch must not mark failed turn cut off");
        assert!(recovered.queue.is_empty(), "cold restart must not make failed-turn drafts runnable");
        let rec_returned: Vec<&str> = recovered.returned.iter().map(|m| m.text.as_str()).collect();
        assert_eq!(rec_returned, vec!["Queued draft A", "Direct draft B"]);

        std::fs::write(&release_switch, "go").unwrap();
        wait_until("turn finishes after model switch", 10, || !state().sessions[&key].running);
        assert!(state().sessions[&key].error.as_deref().is_some_and(|e| e.starts_with("The agent refused.")));
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn rejected_non_user_direct_steer_does_not_return_to_user_reply_box() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-non-user-direct-steer";
        let dir = store::test_dir(acct);
        let active = dir.join("active");
        let saw_steer = dir.join("saw_steer");
        let reject_gate = dir.join("reject_gate");
        let gate = dir.join("gate");
        let script = agy_delayed_reject_script(&active, &saw_steer, &gate, "end_turn", &reject_gate);
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        state().sessions.insert(key.clone(), Hosted { account: acct.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, ..Default::default() });
        let a = account(acct, "antigravity");

        send(&a, &key, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded", 10, || state().sessions[&key].prompt_id.is_some());
        let first_prompt_id = state().sessions[&key].prompt_id.unwrap();

        let agent_author = QueueAuthor::from_sender(&crate::send::Sender::Agent(Some("other:s2".into())));
        assert_eq!(agent_author, Some(QueueAuthor::Agent));
        let said = queue::unread::from_agent("claude:work:helper", "Message from another agent");
        let sent = steer_direct(&key, &said, agent_author, true, Duration::from_millis(200), &dir, &dir)
            .unwrap()
            .expect("timed-out agent steer returns uncertain");
        assert!(sent.uncertain);
        wait_until("adapter saw agent steer", 10, || saw_steer.exists());

        std::fs::write(&reject_gate, "go").unwrap();
        wait_until("turn 1 regains ownership after rejected agent steer", 10, || state().sessions[&key].prompt_id == Some(first_prompt_id));
        assert!(state().sessions[&key].returned.is_empty(), "rejected non-user steer must NOT be placed in the user's reply box");
        // Its sender is told the turn, which goes on, refused it (`queue::unread`).
        assert_eq!(queue::unread::dropped_for(&key), vec![("claude:work:helper".to_string(), queue::unread::Ended::Refused)]);

        std::fs::write(&gate, "go").unwrap();
        wait_until("turn 1 finishes cleanly", 10, || !state().sessions[&key].running);
        assert!(state().sessions[&key].returned.is_empty());
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn fast_refusal_after_clean_handoff_before_transfer_preserves_deferred_user_drafts() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        // Subcase A: `SteerHandoff::on_settled` receives `Ok(refusal)` right after `rec.state`
        // flips to `HandedOff` and BEFORE `finish_prompt_steer_after_write` acquires `state()`.
        // `on_settled` must clear `h.steering` so `finish_turn_fields` places queued user drafts
        // straight into `h.returned`, and `transfer_steering_to_recovery` must not move anything
        // into the detached `recovery`.
        let acct = "test-agy-fast-refusal-detached-rec";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, "while IFS= read -r _; do :; done", &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                running: true,
                turn: Some(Claim::already_sent()),
                prompt_id: Some(11),
                since: 1000,
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        let (prep, draft_a, draft_b) = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            let _ = queue::enqueue(h, "Draft A".into(), Some(QueueAuthor::User));
            let draft_b = queue::enqueue(h, "Draft B".into(), Some(QueueAuthor::User));
            let prep = prep_prompt_steer(h, ag.lease()).unwrap();
            let draft_a = h.queue.remove(0);
            h.steering = Some(SteerClaim::written(draft_a.clone(), Vec::new(), vec![draft_b.id.clone()]));
            (prep, draft_a, draft_b)
        };
        {
            let mut rec = prep.recovery.lock().unwrap();
            rec.state = HandoffState::HandedOff;
            rec.steer_id = Some(draft_a.id.clone());
            rec.queued = Some((draft_a.clone(), Vec::new(), vec![draft_b.id.clone()]));
            rec.prev_outcome = Some(prompt::SettledOutcome::Ok(json!({ "stopReason": "end_turn" })));
        }
        let handoff = SteerHandoff {
            key: key.clone(),
            prev_turn: prep.prev_turn.clone(),
            prev_prompt_id: prep.prev_prompt_id,
            new_turn: prep.new_turn.clone(),
            prev_steer_recovery: None,
            recovery: prep.recovery.clone(),
            tx: prep.signal_tx.clone(),
            rollback_guard: None,
        };
        let settled = handoff.on_settled(&ag, Ok(json!({ "stopReason": "refusal" }))).expect("refusal settles replacement turn");
        assert!(state().sessions[&key].steering.is_none(), "on_settled must flush matching h.steering before finish_turn_fields");
        assert!(state().sessions[&key].steer_recovery.is_none(), "on_settled must detach h.steer_recovery");
        run_turn_loop(ag.clone(), key.clone(), Some(TurnStart::Settled(prep.new_turn.clone(), 1000, settled)));
        wait_until("refusal finishes turn and returns Draft B", 5, || !state().sessions[&key].running);
        assert_eq!(state().sessions[&key].returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["Draft B"]);

        // Subcase B: even if `h.steering.deferred_returned` still held a deferred user draft when
        // `h.steer_recovery` was detached, `finish_prompt_steer_after_write` flushes it straight
        // into `h.returned` and `hosted.json` instead of dropping it into detached `prep.recovery`.
        let draft_c = queue::make_as("Draft C".into(), Some(QueueAuthor::User));
        {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            h.steering = Some(SteerClaim {
                msg: draft_a.clone(),
                written: true,
                superseded: false,
                priority: false,
                before_ids: Vec::new(),
                after_ids: vec![draft_c.id.clone()],
                deferred_returned: vec![draft_c.to_wire()],
            });
            h.steer_recovery = None;
        }
        {
            let mut rec = prep.recovery.lock().unwrap();
            rec.state = HandoffState::Pending;
            rec.prev_settled = Some(Ok(json!({ "stopReason": "end_turn" })));
        }
        prep.signal_tx.send(SteerSignal::PreviousSettled).unwrap();
        let res = finish_prompt_steer_after_write(&key, prep, true, Instant::now() + Duration::from_secs(5)).unwrap();
        assert!(matches!(res, PromptSteerResult::Steered(_)));
        let returned_live: Vec<String> = state().sessions[&key].returned.iter().map(|m| m.text.clone()).collect();
        assert_eq!(returned_live, vec!["Draft B", "Draft C"], "detached recovery must flush deferred drafts to h.returned");
        let saved: Vec<Remembered> = store::read_or_default(&hosted_path);
        let returned_disk: Vec<&str> = saved[0].returned.iter().map(|m| m.text.as_str()).collect();
        assert_eq!(returned_disk, vec!["Draft B", "Draft C"], "detached recovery must persist deferred drafts to hosted.json");
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn handover_after_unsuccessful_previous_turn_preserves_direct_and_queued_recovery() {
        if crate::os::is_windows() {
            return;
        }
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));

        // Part 1: Direct Send now — previous turn settles with `cancelled`, wait times out
        // (`Uncertain`), live server handover carries `steer_recovery`, then delayed `-32603`
        // after `take_over` recovers the direct draft into `h.returned`.
        let acct1 = "test-agy-ho-cancelled-direct";
        let dir1 = store::test_dir(acct1);
        let active1 = dir1.join("active");
        let saw1 = dir1.join("saw_steer");
        let prev_gate1 = dir1.join("prev_gate");
        let reject_gate1 = dir1.join("reject_gate");
        let script1 = agy_delayed_reject_script(&active1, &saw1, &prev_gate1, "cancelled", &reject_gate1);
        let key1 = key_of(Harness::Antigravity, acct1, "s1");
        let ag1 = stand_in(acct1, &script1, &dir1);
        *ag1.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        state().sessions.insert(key1.clone(), Hosted { account: acct1.into(), id: "s1".into(), cwd: dir1.to_string_lossy().into_owned(), loaded: true, ..Default::default() });
        let a1 = account(acct1, "antigravity");

        send(&a1, &key1, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded (direct)", 10, || state().sessions[&key1].prompt_id.is_some());
        let key1_bg = key1.clone();
        let t1 = std::thread::spawn(move || steer_now(&key1_bg, "Direct survives cancelled handover", Some(QueueAuthor::User)));
        wait_until("adapter saw direct steer", 10, || saw1.exists());
        std::fs::write(&prev_gate1, "go").unwrap();
        let sent1 = t1.join().unwrap().unwrap().expect("direct steer returns uncertain Sent");
        assert!(sent1.uncertain, "must report uncertain: {sent1:?}");
        assert!(state().sessions[&key1].steer_recovery.is_some());

        let handed1 = super::super::handover::hand_over_matching(|name| name == acct1);
        assert_eq!(handed1.len(), 1, "post-unsuccessful direct steer must hand over live");
        let wire1 = serde_json::to_string(&handed1).unwrap();
        assert!(wire1.contains("steer_recovery"), "handed payload must carry direct steer_recovery: {wire1}");
        let mut rt1: Vec<super::super::handover::Handed> = serde_json::from_str(&wire1).unwrap();
        rt1[0].stdin_fd = handed1[0].stdin_fd;
        rt1[0].stdout_fd = handed1[0].stdout_fd;
        rt1[0].lifeline_fd = handed1[0].lifeline_fd;
        std::mem::forget(handed1);
        state().sessions.remove(&key1);
        assert_eq!(super::super::handover::take_over(rt1), 1);

        std::fs::write(&reject_gate1, "go").unwrap();
        wait_until("direct draft recovered after handover + rejection", 10, || !state().sessions[&key1].running);
        assert_eq!(
            state().sessions[&key1].returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(),
            vec!["Direct survives cancelled handover"],
        );
        cleanup(acct1, &key1, &dir1);

        // Part 2: Queued steer — previous turn settles with `cancelled`, wait times out
        // (`Uncertain`), `h.steering` transfers into `h.steer_recovery` so live handover is NOT
        // blocked for the account, and delayed `-32603` after `take_over` returns [A, B] in FIFO.
        let acct2 = "test-agy-ho-cancelled-queued";
        let dir2 = store::test_dir(acct2);
        let active2 = dir2.join("active");
        let saw2 = dir2.join("saw_steer");
        let prev_gate2 = dir2.join("prev_gate");
        let reject_gate2 = dir2.join("reject_gate");
        let script2 = agy_delayed_reject_script(&active2, &saw2, &prev_gate2, "cancelled", &reject_gate2);
        let key2 = key_of(Harness::Antigravity, acct2, "s1");
        let ag2 = stand_in(acct2, &script2, &dir2);
        *ag2.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        state().sessions.insert(key2.clone(), Hosted { account: acct2.into(), id: "s1".into(), cwd: dir2.to_string_lossy().into_owned(), loaded: true, ..Default::default() });
        let a2 = account(acct2, "antigravity");

        send(&a2, &key2, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded (queued)", 10, || state().sessions[&key2].prompt_id.is_some());
        let qa = queue::enqueue(state().sessions.get_mut(&key2).unwrap(), "Queued A".into(), Some(QueueAuthor::User));
        let _qb = queue::enqueue(state().sessions.get_mut(&key2).unwrap(), "Queued B".into(), Some(QueueAuthor::User));
        let key2_bg = key2.clone();
        let id_bg = qa.id.clone();
        let a2_bg = a2.clone();
        let t2 = std::thread::spawn(move || steer_queued(&a2_bg, &key2_bg, &id_bg, None));
        wait_until("adapter saw queued steer", 10, || saw2.exists());
        std::fs::write(&prev_gate2, "go").unwrap();
        let err2 = t2.join().unwrap().unwrap_err().to_string();
        assert!(err2.contains("Couldn't confirm Send now"), "{err2}");
        assert!(state().sessions[&key2].steering.is_none(), "h.steering must be cleared into steer_recovery");
        assert!(state().sessions[&key2].steer_recovery.is_some());

        let handed2 = super::super::handover::hand_over_matching(|name| name == acct2);
        assert_eq!(handed2.len(), 1, "post-unsuccessful queued steer must not block account handover");
        let wire2 = serde_json::to_string(&handed2).unwrap();
        assert!(wire2.contains("steer_recovery"), "handed payload must carry queued steer_recovery: {wire2}");
        let mut rt2: Vec<super::super::handover::Handed> = serde_json::from_str(&wire2).unwrap();
        rt2[0].stdin_fd = handed2[0].stdin_fd;
        rt2[0].stdout_fd = handed2[0].stdout_fd;
        rt2[0].lifeline_fd = handed2[0].lifeline_fd;
        std::mem::forget(handed2);
        state().sessions.remove(&key2);
        assert_eq!(super::super::handover::take_over(rt2), 1);

        std::fs::write(&reject_gate2, "go").unwrap();
        wait_until("queued drafts recovered after handover + rejection", 10, || !state().sessions[&key2].running);
        assert_eq!(
            state().sessions[&key2].returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(),
            vec!["Queued A", "Queued B"],
        );
        cleanup(acct2, &key2, &dir2);
    }

    #[test]
    fn consecutive_prompt_steer_propagates_superseded_and_anchor_rename_to_prev_recovery() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-consecutive-prev-recovery-chain";
        let dir = store::test_dir(acct);
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, "while IFS= read -r _; do :; done", &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        let a = account(acct, "antigravity");

        let review_a_old = crate::send::by_codealong(
            "Codex reviewed your pull request #201 “Fix steer” (https://github.com/codealong/codealong/pull/201) at 1111111, as gwen has another agent review the pull requests their sessions open. Its review is in [r1.md](files/a/r1.md).",
        );
        let review_a_new = crate::send::by_codealong(
            "Codex reviewed your pull request #201 “Fix steer” (https://github.com/codealong/codealong/pull/201) at 2222222, as gwen has another agent review the pull requests their sessions open. Its review is in [r2.md](files/b/r2.md).",
        );
        let anchor_old_text = crate::send::by_codealong(
            "Codex reviewed your pull request #202 “Other PR” (https://github.com/codealong/codealong/pull/202) at 3333333, as gwen has another agent review the pull requests their sessions open. Its review is in [r3.md](files/c/r3.md).",
        );
        let anchor_new_text = crate::send::by_codealong(
            "Codex reviewed your pull request #202 “Other PR” (https://github.com/codealong/codealong/pull/202) at 4444444, as gwen has another agent review the pull requests their sessions open. Its review is in [r4.md](files/d/r4.md).",
        );

        let turn_a = Claim::already_sent();
        let held_a = queue::make_as(review_a_old, Some(QueueAuthor::Codealong));
        let anchor_old = queue::make_as(anchor_old_text, Some(QueueAuthor::Codealong));
        let anchor_old_id = anchor_old.id.clone();
        let rec_a = Arc::new(Mutex::new(HandoffRecovery {
            state: HandoffState::HandedOff,
            queued: Some((held_a, vec![anchor_old_id.clone()], Vec::new())),
            prev_outcome: Some(prompt::SettledOutcome::Ok(json!({ "stopReason": "end_turn" }))),
            ..Default::default()
        }));
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                running: true,
                turn: Some(turn_a.clone()),
                prompt_id: Some(50),
                since: 1000,
                queue: vec![anchor_old],
                steer_recovery: Some((turn_a.clone(), rec_a.clone())),
                ..Default::default()
            },
        );

        // Start a consecutive direct steer B: `prep_prompt_steer` parks A's recovery into
        // `prep_b.prev_steer_recovery` and links `rec_b.prev_recovery = Some(rec_a)`.
        let prep_b = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            prep_prompt_steer(h, ag.lease()).unwrap()
        };

        // While B is pending: (1) newer review for PR #201 arrives and is then removed; (2) newer
        // review for PR #202 replaces `anchor_old` in place (renaming the anchor ID).
        let r_new_201 = super::super::send_as(&a, &key, &review_a_new, None, Some(QueueAuthor::Codealong)).unwrap().queued.unwrap();
        super::super::unqueue(&key, &r_new_201).unwrap();
        let anchor_new_id = super::super::send_as(&a, &key, &anchor_new_text, None, Some(QueueAuthor::Codealong)).unwrap().queued.unwrap();
        assert_ne!(anchor_new_id, anchor_old_id);

        // B is rejected with `-32603`, restoring A's recovery back onto `h.steer_recovery`.
        let _ = prompt::rollback_prompt_steer(&key, &prep_b, anyhow!("B rejected"), None, None, false).unwrap_err();
        assert!(state().sessions[&key].steer_recovery.as_ref().is_some_and(|(c, r)| c.is(&turn_a) && Arc::ptr_eq(r, &rec_a)));
        {
            let r = rec_a.lock().unwrap();
            assert!(r.superseded, "superseded flag must propagate through prev_recovery chain");
            assert_eq!(r.queued.as_ref().unwrap().1, vec![anchor_new_id.clone()], "anchor rename must propagate through prev_recovery chain");
        }

        // Now A itself gets a delayed `-32603` rejection: obsolete review A must NOT be restored.
        let (tx_a, _rx_a) = mpsc::channel();
        let handoff_a = SteerHandoff {
            key: key.clone(),
            prev_turn: turn_a.clone(),
            prev_prompt_id: 0,
            new_turn: turn_a.clone(),
            prev_steer_recovery: None,
            recovery: rec_a,
            tx: tx_a,
            rollback_guard: None,
        };
        let settled = handoff_a.on_settled(&ag, Err(rpc::Failure::Refused(json!({"code": -32603, "message": "A rejected"})))).expect("settles prev end_turn");
        assert!(settled.is_ok());
        let ids: Vec<String> = state().sessions[&key].queue.iter().map(|m| m.id.clone()).collect();
        assert_eq!(ids, vec![anchor_new_id], "obsolete review A must not be restored into queue");
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn rollback_steer_claim_ignores_stale_id_after_newer_steer_claims_session() {
        let review_a = queue::make_as(crate::send::by_codealong("Review A"), Some(QueueAuthor::Codealong));
        let review_b = queue::make_as(crate::send::by_codealong("Review B"), Some(QueueAuthor::Codealong));
        let turn = Claim::already_sent();
        let mut h = Hosted {
            running: true,
            turn: Some(turn.clone()),
            steering: Some(SteerClaim::new(review_b.clone(), vec!["anchor-1".into()], Vec::new())),
            ..Default::default()
        };
        rollback_steer_claim(&mut h, review_a, &[], &[], &Some(turn), 0, false);
        assert_eq!(h.steering.as_ref().map(|sc| sc.msg.id.as_str()), Some(review_b.id.as_str()), "stale rollback must never clobber a newer steer claim");
        assert!(h.queue.is_empty(), "stale rollback must not restore already-cleared prompt");
        assert!(h.returned.is_empty());
    }

    #[test]
    fn pending_direct_steer_stop_then_early_rejection_preserves_deferred_draft_live_and_on_disk() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-pending-direct-stop-early-reject";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let active = dir.join("active");
        let saw_steer = dir.join("saw_steer");
        let reject_gate = dir.join("reject_gate");
        let prev_gate = dir.join("prev_gate");
        let script = agy_delayed_reject_script(&active, &saw_steer, &prev_gate, "end_turn", &reject_gate);
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        let a = account(acct, "antigravity");

        send(&a, &key, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded", 10, || state().sessions[&key].prompt_id.is_some());

        // Start direct steer B while Turn 1 stays pending, wait until B is written, then queue C
        // and press Stop so C moves into `rec.deferred_returned`.
        let key_bg = key.clone();
        let dir_bg = dir.clone();
        let steer_b = std::thread::spawn(move || steer_direct(&key_bg, "Direct B", Some(QueueAuthor::User), true, REQUEST_TIMEOUT, &dir_bg, &dir_bg));
        wait_until("adapter saw direct steer B", 10, || saw_steer.exists());
        let _qc = send(&a, &key, "Queued C", None).unwrap().queued.unwrap();
        cancel(&key).unwrap();
        assert!(state().sessions[&key].returned.is_empty(), "Queued C should wait in recovery.deferred_returned while B is pending");

        // Now reject B BEFORE Turn 1 settles -> hits `rollback_prompt_steer_locked`, which must
        // flush C into both live `h.returned` and `hosted.json`.
        std::fs::write(&reject_gate, "go").unwrap();
        let err = steer_b.join().unwrap().unwrap_err().to_string();
        assert!(err.contains("delayed steer rejected"), "{err}");

        let live_returned: Vec<String> = state().sessions[&key].returned.iter().map(|m| m.text.clone()).collect();
        assert_eq!(live_returned, vec!["Queued C"], "early rollback must flush deferred C to live reply box");
        let rows = load_remembered_in(&hosted_path, 5000);
        let row = rows.into_iter().find(|r| r.account == acct && r.id == "s1").expect("remembered row");
        let disk_returned: Vec<&str> = row.returned.iter().map(|m| m.text.as_str()).collect();
        assert_eq!(disk_returned, vec!["Queued C"], "early rollback must persist deferred C in hosted.json");

        std::fs::write(&prev_gate, "go").unwrap();
        wait_until("turn 1 finishes", 10, || !state().sessions[&key].running);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn handover_manifest_with_deferred_returned_stays_readable_by_parent_build_and_deferred_by_current() {
        if crate::os::is_windows() {
            return;
        }
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-handover-deferred-compat";
        let dir = store::test_dir(acct);
        let active = dir.join("active");
        let saw_steer = dir.join("saw_steer");
        let prev_gate = dir.join("prev_gate");
        let reject_gate = dir.join("reject_gate");
        let script = agy_delayed_reject_script(&active, &saw_steer, &prev_gate, "end_turn", &reject_gate);
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        state().sessions.insert(key.clone(), Hosted { account: acct.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, ..Default::default() });
        let a = account(acct, "antigravity");

        send(&a, &key, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded", 10, || state().sessions[&key].prompt_id.is_some());
        let qa = send(&a, &key, "Draft A", None).unwrap().queued.unwrap();
        let qb = send(&a, &key, "Draft B", None).unwrap().queued.unwrap();
        let _qc = send(&a, &key, "Draft C", None).unwrap().queued.unwrap();
        let _ = qa;

        let key_bg = key.clone();
        let qb_bg = qb.clone();
        let a_bg = a.clone();
        let t = std::thread::spawn(move || steer_queued(&a_bg, &key_bg, &qb_bg, None));
        wait_until("adapter saw steer B", 10, || saw_steer.exists());
        std::fs::write(&prev_gate, "go").unwrap();
        t.join().unwrap().unwrap();

        // Stop defers A and C inside `steer_recovery.deferred_returned`.
        cancel(&key).unwrap();
        assert!(state().sessions[&key].returned.is_empty());

        let handed = super::super::handover::hand_over_matching(|name| name == acct);
        assert_eq!(handed.len(), 1);
        let mut h = handed.into_iter().next().unwrap();
        let (stdin_fd, stdout_fd, lifeline_fd) = (h.stdin_fd, h.stdout_fd, h.lifeline_fd);
        let json_str = serde_json::to_string(&h).unwrap();

        // Parent build (`2059c45f3`) reads BOTH `HandedSession.returned` and
        // `steer_recovery.deferred_returned` without stripping: `HandedSession.returned` must stay
        // empty so a downgraded server does not expose A/C for `SessionReply` acknowledgement ahead
        // of unresolved B, while `steer_recovery.deferred_returned` carries `[Draft A, Draft C]`.
        let mut wire: Value = serde_json::from_str(&json_str).unwrap();
        assert!(
            wire["sessions"][0].get("returned").is_none_or(|v| v.as_array().is_some_and(Vec::is_empty)),
            "HandedSession.returned must not prematurely expose deferred drafts to parent build: {wire}"
        );
        let deferred_json = wire["sessions"][0]["steer_recovery"]["deferred_returned"].clone();
        let deferred_texts: Vec<&str> = deferred_json.as_array().unwrap().iter().map(|m| m["text"].as_str().unwrap()).collect();
        assert_eq!(deferred_texts, vec!["Draft A", "Draft C"]);

        // Also verify upgrading from a build that duplicated deferred drafts into
        // `HandedSession.returned` still strips them back out of live `h.returned` on `take_over`.
        wire["sessions"][0]["returned"] = deferred_json;
        let mut round_tripped: super::super::handover::Handed = serde_json::from_value(wire).unwrap();
        round_tripped.stdin_fd = stdin_fd;
        round_tripped.stdout_fd = stdout_fd;
        round_tripped.lifeline_fd = lifeline_fd;
        h.stdin_fd = -1;
        h.stdout_fd = -1;
        h.lifeline_fd = -1;
        drop(h);
        state().sessions.remove(&key);

        assert_eq!(super::super::handover::take_over(vec![round_tripped]), 1);
        assert!(state().sessions[&key].returned.is_empty(), "take_over must keep A and C deferred until B resolves");
        // Attempting to acknowledge A or C before B resolves is a no-op since neither is exposed.
        queue::ack_returned(&key, &[qa]).unwrap();
        assert!(state().sessions[&key].returned.is_empty());

        std::fs::write(&reject_gate, "go").unwrap();
        wait_until("resumed server flushes [A, B, C] on rejection", 10, || !state().sessions[&key].running);
        let final_texts: Vec<String> = state().sessions[&key].returned.iter().map(|m| m.text.clone()).collect();
        assert_eq!(final_texts, vec!["Draft A", "Draft B", "Draft C"]);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn early_rollback_after_prev_refusal_persists_done_turn_and_returned_drafts_before_model_switch() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-early-rollback-refusal-switch";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let active = dir.join("active");
        let saw_switch = dir.join("saw_switch");
        let release_switch = dir.join("release_switch");
        // Both responses arrive immediately: Turn 1 returns `refusal`, and the steer returns
        // `-32603` right behind it so `finish_prompt_steer_after_write` hits early rollback via
        // `rollback_prompt_steer_locked` (NOT `HandedOff`/`TimedOut`)!
        let script = format!(
            r#"
while IFS= read -r line; do
    printf '%s\n' "$line" >> "$1"
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/set_config_option"'*)
            : > '{saw_switch}'
            while [ ! -f '{release_switch}' ]; do sleep 0.02; done
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{}}}}"
            ;;
        *'"method":"session/prompt"'*)
            if [ -f '{active}' ]; then
                prev=$(cat '{active}')
                rm -f '{active}'
                echo "{{\"jsonrpc\":\"2.0\",\"id\":$prev,\"result\":{{\"stopReason\":\"refusal\"}}}}"
                echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{{\"code\":-32603,\"message\":\"early steer rejected\"}}}}"
            else
                printf '%s' "$id" > '{active}'
            fi
            ;;
    esac
done
"#,
            active = active.display(),
            saw_switch = saw_switch.display(),
            release_switch = release_switch.display(),
        );
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                options: json!([{ "id": "model", "category": "model", "currentValue": "m1", "options": [{ "value": "m1", "name": "M1" }, { "value": "m2", "name": "M2" }] }]),
                ..Default::default()
            },
        );
        let a = account(acct, "antigravity");

        send(&a, &key, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded", 10, || state().sessions[&key].prompt_id.is_some());
        let _qa = send(&a, &key, "Queued A", None).unwrap().queued.unwrap();
        let qb = send(&a, &key, "Queued B", None).unwrap().queued.unwrap();
        state().sessions.get_mut(&key).unwrap().pending_model = Some("m2".into());

        let err = steer_queued(&a, &key, &qb, None).unwrap_err().to_string();
        assert!(err.contains("early steer rejected"), "{err}");

        wait_until("pending model switch entered during TurnStart::Settled", 10, || saw_switch.exists());
        let rows = load_remembered_in(&hosted_path, 5000);
        let row = rows.into_iter().find(|r| r.account == acct && r.id == "s1").expect("remembered row");
        assert_eq!(row.turn, None, "early rollback on failed turn must clear active turn marker before model switch");
        assert!(row.queue.is_empty(), "early rollback on failed turn must not leave runnable drafts on disk: {:?}", row.queue);
        let disk_returned: Vec<&str> = row.returned.iter().map(|m| m.text.as_str()).collect();
        assert_eq!(disk_returned, vec!["Queued A", "Queued B"]);

        std::fs::write(&release_switch, "go").unwrap();
        wait_until("turn finishes after model switch", 10, || !state().sessions[&key].running);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn stop_before_queued_prompt_steer_handoff_preserves_fifo_order_on_delayed_rejection() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-stop-before-handoff-fifo";
        let dir = store::test_dir(acct);
        let active = dir.join("active");
        let saw_steer = dir.join("saw_steer");
        let prev_gate = dir.join("prev_gate");
        let reject_gate = dir.join("reject_gate");
        let script = agy_delayed_reject_script(&active, &saw_steer, &prev_gate, "end_turn", &reject_gate);
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        state().sessions.insert(key.clone(), Hosted { account: acct.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, ..Default::default() });
        let a = account(acct, "antigravity");

        send(&a, &key, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded", 10, || state().sessions[&key].prompt_id.is_some());
        let _qa = send(&a, &key, "Draft A", None).unwrap().queued.unwrap();
        let qb = send(&a, &key, "Draft B", None).unwrap().queued.unwrap();
        let _qc = send(&a, &key, "Draft C", None).unwrap().queued.unwrap();

        let key_bg = key.clone();
        let qb_bg = qb.clone();
        let a_bg = a.clone();
        let t = std::thread::spawn(move || steer_queued(&a_bg, &key_bg, &qb_bg, None));
        wait_until("adapter saw steer B", 10, || saw_steer.exists());

        // Press Stop BEFORE Turn 1 settles: A and C move into `SteerClaim.deferred_returned`.
        cancel(&key).unwrap();
        assert!(state().sessions[&key].returned.is_empty());

        // Turn 1 settles cleanly (`end_turn`): handoff clears `h.steering` and MUST transfer A and C
        // to `steer_recovery.deferred_returned` rather than exposing them ahead of B.
        std::fs::write(&prev_gate, "go").unwrap();
        t.join().unwrap().unwrap();
        assert!(state().sessions[&key].steering.is_none());
        assert!(state().sessions[&key].returned.is_empty(), "A and C must stay deferred across clean handoff until B resolves");

        std::fs::write(&reject_gate, "go").unwrap();
        wait_until("delayed rejection resolves and flushes [A, B, C]", 10, || !state().sessions[&key].running);
        let returned: Vec<String> = state().sessions[&key].returned.iter().map(|m| m.text.clone()).collect();
        assert_eq!(returned, vec!["Draft A", "Draft B", "Draft C"]);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn rejected_direct_steer_after_refusal_preserves_order_ahead_of_later_queued_draft() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-direct-b-then-queued-c-refusal";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let active = dir.join("active");
        let saw_steer = dir.join("saw_steer");
        let prev_gate = dir.join("prev_gate");
        let reject_gate = dir.join("reject_gate");
        let script = agy_delayed_reject_script(&active, &saw_steer, &prev_gate, "refusal", &reject_gate);
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        let a = account(acct, "antigravity");

        // Start with an EMPTY queue, send direct steer B, then queue C after B.
        send(&a, &key, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded", 10, || state().sessions[&key].prompt_id.is_some());

        let key_bg = key.clone();
        let dir_bg = dir.clone();
        let steer_b = std::thread::spawn(move || steer_direct(&key_bg, "Direct B", Some(QueueAuthor::User), true, REQUEST_TIMEOUT, &dir_bg, &dir_bg));
        wait_until("adapter saw direct B", 10, || saw_steer.exists());
        let _qc = send(&a, &key, "Queued C", None).unwrap().queued.unwrap();

        // Turn 1 refuses; direct B reports uncertain after 1s, then gets delayed `-32603`.
        std::fs::write(&prev_gate, "go").unwrap();
        let sent = steer_b.join().unwrap().unwrap().expect("direct B uncertain after refusal");
        assert!(sent.uncertain);

        std::fs::write(&reject_gate, "go").unwrap();
        wait_until("turn finishes with [Direct B, Queued C]", 10, || !state().sessions[&key].running);
        let live: Vec<String> = state().sessions[&key].returned.iter().map(|m| m.text.clone()).collect();
        assert_eq!(live, vec!["Direct B", "Queued C"], "live returned order must be [B, C]");
        let rows = load_remembered_in(&hosted_path, 5000);
        let row = rows.into_iter().find(|r| r.account == acct && r.id == "s1").expect("remembered row");
        let disk: Vec<&str> = row.returned.iter().map(|m| m.text.as_str()).collect();
        assert_eq!(disk, vec!["Direct B", "Queued C"], "persisted returned order must be [B, C]");
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn direct_steer_samples_queue_position_at_claim_before_later_enqueue_and_stop() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-direct-claim-before-enqueue-stop";
        let dir = store::test_dir(acct);
        let active = dir.join("active");
        let saw_steer = dir.join("saw_steer");
        let prev_gate = dir.join("prev_gate");
        let reject_gate = dir.join("reject_gate");
        let script = agy_delayed_reject_script(&active, &saw_steer, &prev_gate, "end_turn", &reject_gate);
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        state().sessions.insert(key.clone(), Hosted { account: acct.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, ..Default::default() });
        let a = account(acct, "antigravity");

        send(&a, &key, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded", 10, || state().sessions[&key].prompt_id.is_some());

        // Claim direct steer B while queue is empty (simulating the window before pipe write).
        let prep = {
            let mut st = state();
            let ag = st.agents[acct].clone();
            let h = st.sessions.get_mut(&key).unwrap();
            prep_prompt_steer_direct(h, ag.lease(), queue::make_as("Direct B".into(), Some(QueueAuthor::User))).unwrap()
        };
        // Enqueue C BEFORE `finish_prompt_steer_as` writes B: C must NOT be recorded as a predecessor
        // of B, and Stop during the write must defer C rather than exposing it immediately.
        let _qc = send(&a, &key, "Queued C", None).unwrap().queued.unwrap();
        let key_bg = key.clone();
        let dir_bg = dir.clone();
        let t = std::thread::spawn(move || finish_prompt_steer_as(&key_bg, "Direct B", Some(QueueAuthor::User), prep, None, REQUEST_TIMEOUT, &dir_bg, &dir_bg, None));
        wait_until("adapter saw direct B", 10, || saw_steer.exists());

        cancel(&key).unwrap();
        assert!(state().sessions[&key].returned.is_empty(), "C must stay deferred while direct B is unresolved");
        std::fs::write(&prev_gate, "go").unwrap();
        let _ = t.join().unwrap().unwrap();
        std::fs::write(&reject_gate, "go").unwrap();
        wait_until("delayed rejection flushes [Direct B, Queued C]", 10, || !state().sessions[&key].running);
        let returned: Vec<String> = state().sessions[&key].returned.iter().map(|m| m.text.clone()).collect();
        assert_eq!(returned, vec!["Direct B", "Queued C"], "direct B claimed before C must stay ahead of C");
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn consecutive_review_steers_for_same_pr_do_not_requeue_older_head_on_rejection() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-consecutive-review-steers";
        let dir = store::test_dir(acct);
        let active = dir.join("active");
        let saw_r2 = dir.join("saw_r2");
        let reject_r1 = dir.join("reject_r1");
        let finish_r2 = dir.join("finish_r2");
        let script = agy_three_prompt_script(&active, &saw_r2, &reject_r1, &finish_r2, false);
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        state().sessions.insert(key.clone(), Hosted { account: acct.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, ..Default::default() });
        let a = account(acct, "antigravity");

        let old_review = crate::send::by_codealong(
            "Codex reviewed your pull request #77 “Harden steer” (https://github.com/codealong/codealong/pull/77) at 1111111, as gwen has another agent review the pull requests their sessions open. Its review is in [r1.md](files/a/r1.md).",
        );
        let new_review = crate::send::by_codealong(
            "Codex reviewed your pull request #77 “Harden steer” (https://github.com/codealong/codealong/pull/77) at 2222222, as gwen has another agent review the pull requests their sessions open. Its review is in [r2.md](files/b/r2.md).",
        );

        send(&a, &key, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded", 10, || state().sessions[&key].prompt_id.is_some());

        // Steer older review (at head 1111111): Turn 1 finishes cleanly while R1 stays pending.
        let r1_id = super::super::send_as(&a, &key, &old_review, None, Some(QueueAuthor::Codealong)).unwrap().queued.unwrap();
        steer_queued(&a, &key, &r1_id, None).unwrap();

        // Now steer newer review for the SAME PR (at head 2222222): R2 leaves `h.queue` and takes
        // ownership before R1 gets `-32603`.
        let r2_id = super::super::send_as(&a, &key, &new_review, None, Some(QueueAuthor::Codealong)).unwrap().queued.unwrap();
        let key_bg = key.clone();
        let a_bg = a.clone();
        let steer_r2 = std::thread::spawn(move || steer_queued(&a_bg, &key_bg, &r2_id, None));
        wait_until("adapter saw newer review R2", 10, || saw_r2.exists());

        std::fs::write(&reject_r1, "go").unwrap();
        steer_r2.join().unwrap().unwrap();
        assert!(state().sessions[&key].queue.is_empty(), "rejected stale review R1 must not be requeued while R2 is in flight");

        std::fs::write(&finish_r2, "go").unwrap();
        wait_until("R2 finishes cleanly", 10, || !state().sessions[&key].running);
        assert!(state().sessions[&key].queue.is_empty());
        assert_eq!(heard(&dir).iter().filter(|l| l.contains("1111111")).count(), 1, "stale review head 1111111 must never be re-dispatched");
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn hand_over_with_stops_skipped_reader_before_drain_and_preserves_reader_accepted_refusal() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));

        // Part A: refusal arrives while `TURN_SYNC` is held by another thread (no write_queue hook
        // needed). The stdout reader accepts `-32603` synchronously into `ROLLBACK_SYNC`, so
        // `hand_over_with` waits until the waiter persists the recovered review to `hosted.json`.
        let acct1 = "test-ho-reader-accept-refusal";
        let dir1 = store::test_dir(acct1);
        let hosted1 = dir1.join("hosted.json");
        let saw1 = dir1.join("saw");
        let gate1 = dir1.join("gate");
        let script1 = format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"_session/steering"'*) touch '{}'; while [ ! -f '{}' ]; do sleep 0.02; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{{\"code\":-32603,\"message\":\"refused\"}}}}";; esac; done"#,
            saw1.display(),
            gate1.display(),
        );
        let key1 = key_of(Harness::Claude, acct1, "s1");
        let ag1 = stand_in(acct1, &script1, &dir1);
        *ag1.caps.lock().unwrap() = claude_steer_caps();
        let a1 = account(acct1, "claude");
        state().sessions.insert(
            key1.clone(),
            Hosted {
                account: acct1.into(),
                id: "s1".into(),
                cwd: dir1.to_string_lossy().into_owned(),
                loaded: true,
                remembered: true,
                remembered_file: Some(hosted1.clone()),
                ..Default::default()
            },
        );
        send(&a1, &key1, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded (part A)", 5, || state().sessions[&key1].prompt_id.is_some());
        let review1 = queue::enqueue(state().sessions.get_mut(&key1).unwrap(), crate::send::by_codealong("Review survives reader race"), Some(QueueAuthor::Codealong));
        note_queue(&key1);

        let key1_bg = key1.clone();
        let id1_bg = review1.id.clone();
        let a1_bg = a1.clone();
        let t1 = std::thread::spawn(move || steer_queued(&a1_bg, &key1_bg, &id1_bg, None));
        wait_until("adapter saw steer (part A)", 5, || saw1.exists());

        // Hold `TURN_SYNC` so the waiter cannot run its rollback yet, then let the adapter send
        // `-32603`: the reader hook flips `has_pending_drain` immediately before the waiter runs.
        let hold_sync = lock_turn_sync();
        std::fs::write(&gate1, "go").unwrap();
        wait_until("reader accepted refusal before waiter acquired TURN_SYNC", 5, || has_pending_drain(|n| n == acct1));
        let (done_tx, done_rx) = mpsc::channel();
        let acct1_s = acct1.to_string();
        let ho1 = std::thread::spawn(move || {
            let res = super::super::handover::hand_over_with(|n| n == acct1_s);
            let _ = done_tx.send(res.1.len());
        });
        assert!(done_rx.recv_timeout(Duration::from_millis(120)).is_err(), "hand_over_with must wait for reader-accepted refusal");
        drop(hold_sync);
        let _ = t1.join().unwrap().unwrap_err();
        assert_eq!(done_rx.recv_timeout(Duration::from_secs(5)).expect("hand_over_with resumes"), 0);
        ho1.join().unwrap();
        let disk1: Vec<Remembered> = store::read_or_default(&hosted1);
        assert_eq!(disk1[0].queue.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![review1.id.as_str()]);
        cleanup(acct1, &key1, &dir1);

        // Part B: skipped adapter whose steer RPC is STILL pending when `hand_over_with` runs has
        // its stdout reader stopped BEFORE drain returns, so a reply written after `hand_over_with`
        // cannot be accepted by the old server.
        let acct2 = "test-ho-stop-skipped-reader";
        let dir2 = store::test_dir(acct2);
        let saw2 = dir2.join("saw");
        let gate2 = dir2.join("gate");
        let script2 = format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"_session/steering"'*) touch '{}'; while [ ! -f '{}' ]; do sleep 0.02; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{{\"code\":-32603,\"message\":\"late post-stop refusal\"}}}}";; esac; done"#,
            saw2.display(),
            gate2.display(),
        );
        let key2 = key_of(Harness::Claude, acct2, "s1");
        let ag2 = stand_in(acct2, &script2, &dir2);
        *ag2.caps.lock().unwrap() = claude_steer_caps();
        let a2 = account(acct2, "claude");
        state().sessions.insert(key2.clone(), Hosted { account: acct2.into(), id: "s1".into(), cwd: dir2.to_string_lossy().into_owned(), loaded: true, ..Default::default() });
        send(&a2, &key2, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded (part B)", 5, || state().sessions[&key2].prompt_id.is_some());
        let review2 = queue::enqueue(state().sessions.get_mut(&key2).unwrap(), crate::send::by_codealong("Pending steer on skipped adapter"), Some(QueueAuthor::Codealong));
        let key2_bg = key2.clone();
        let id2_bg = review2.id.clone();
        let a2_bg = a2.clone();
        let dir2_bg = dir2.clone();
        let t2 = std::thread::spawn(move || steer_queued_with(&a2_bg, &key2_bg, &id2_bg, None, Duration::from_secs(15), &dir2_bg, &dir2_bg, Unsteered::GoesNext));
        wait_until("adapter saw steer (part B)", 5, || saw2.exists());

        // `hand_over_with` skips the busy adapter, stops its stdout reader, and returns cleanly.
        let (handed2, carried2) = super::super::handover::hand_over_with(|n| n == acct2);
        assert!(handed2.is_empty(), "adapter with pending steer must be skipped");
        assert!(carried2.is_empty());

        // Writing the refusal AFTER `hand_over_with` returned must NOT be accepted by the stopped reader.
        std::fs::write(&gate2, "go").unwrap();
        std::thread::sleep(Duration::from_millis(80));
        assert!(!has_pending_drain(|n| n == acct2), "stopped skipped reader must never accept a reply after hand_over_with");
        cleanup(acct2, &key2, &dir2);
        let _ = t2.join();
    }

    #[test]
    fn real_refusal_with_stalled_waiter_recovers_automated_prompt_in_timeout_fallback() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-stalled-waiter-reader-disposition";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let script = r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"_session/steering"'*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{\"code\":-32603,\"message\":\"refused\"}}";; esac; done"#;
        let key = key_of(Harness::Claude, acct, "s1");
        let ag = stand_in(acct, script, &dir);
        *ag.caps.lock().unwrap() = claude_steer_caps();
        let review = queue::make_as(crate::send::by_codealong("Automated review with stalled waiter"), Some(QueueAuthor::Codealong));
        let turn = Claim::already_sent();
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                running: true,
                turn: Some(turn.clone()),
                since: 1000,
                steering: Some(SteerClaim::written(review.clone(), Vec::new(), Vec::new())),
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        note_queue(&key);
        let before: Vec<Remembered> = store::read_or_default(&hosted_path);
        assert!(before[0].queue.is_empty());

        // Start a real `_session/steering` RPC with the reader hook attached, and deliberately
        // NEVER call `finish_request` or `mark_finishing` (simulating a stalled waiter thread).
        let guard = RollbackGuard::new(acct, &key, Some(review.id.clone()), Some(turn), 0);
        let handle = guard.handle();
        let (req_id, _stalled_rx) = ag
            .client
            .try_start_request_if_watched(
                "_session/steering",
                json!({ "sessionId": "s1", "prompt": [] }),
                Some(Instant::now() + Duration::from_secs(5)),
                Box::new(move |ans| {
                    let outcome = if matches!(ans, Err(rpc::Failure::Refused(_))) {
                        FlightOutcome::NotDelivered
                    } else {
                        FlightOutcome::Uncertain
                    };
                    handle.on_reader_answer(outcome);
                }),
                || true,
            )
            .unwrap()
            .unwrap();
        guard.set_rpc(ag.clone(), req_id);

        wait_until("reader hook recorded refusal disposition", 5, || has_pending_drain(|n| n == acct));
        let sync = lock_turn_sync();
        persist_timed_out_rollbacks(&sync, |n| n == acct);
        drop(sync);
        drop(guard);

        assert!(super::super::remember::snapshot_unflushed_queues(|n| n == acct).is_empty());
        let after: Vec<Remembered> = store::read_or_default(&hosted_path);
        assert_eq!(after[0].queue.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![review.id.as_str()], "timeout fallback must recover real refusal even if waiter stalled before mark_finishing");
        assert!(state().sessions[&key].steering.is_none());
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn timeout_fallback_recovers_transferred_prompt_steer_from_steer_recovery() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-timeout-fallback-steer-recovery";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, "while IFS= read -r _; do :; done", &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        let review = queue::make_as(crate::send::by_codealong("Transferred automated review"), Some(QueueAuthor::Codealong));
        let turn = Claim::already_sent();
        let rec = Arc::new(Mutex::new(HandoffRecovery {
            state: HandoffState::HandedOff,
            queued: Some((review.clone(), Vec::new(), Vec::new())),
            steer_id: Some(review.id.clone()),
            prev_outcome: Some(prompt::SettledOutcome::Ok(json!({ "stopReason": "end_turn" }))),
            ..Default::default()
        }));
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                running: true,
                turn: Some(turn.clone()),
                since: 1000,
                steering: None, // already transferred to `h.steer_recovery`
                steer_recovery: Some((turn.clone(), rec.clone())),
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        note_queue(&key);
        let before: Vec<Remembered> = store::read_or_default(&hosted_path);
        assert!(before[0].queue.is_empty());

        let guard = RollbackGuard::new(acct, &key, Some(review.id.clone()), Some(turn.clone()), 0);
        guard.attach_recovery(turn.clone(), rec.clone());
        guard.handle().on_reader_answer(FlightOutcome::NotDelivered);

        let sync = lock_turn_sync();
        persist_timed_out_rollbacks(&sync, |n| n == acct);
        drop(sync);
        drop(guard);

        let carried = super::super::remember::snapshot_unflushed_queues(|n| n == acct);
        assert_eq!(carried.len(), 1, "clean predecessor finish with restored automated review must carry idle dispatch across exec");
        assert!(carried[0].dispatch_idle_priority);
        assert!(state().sessions[&key].steer_recovery.is_none());
        assert!(!state().sessions[&key].running);
        let after: Vec<Remembered> = store::read_or_default(&hosted_path);
        assert_eq!(after[0].turn, None);
        assert_eq!(after[0].queue.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![review.id.as_str()], "timeout fallback must recover transferred prompt from steer_recovery");

        // A late `SteerHandoff::on_settled` waking before `exec` MUST return `None` (finalized by
        // fallback) instead of `Some(Err(..))`, so `run_turn_loop` does not fail the turn and wipe
        // the restored automated review from `h.queue` and `hosted.json`.
        let (tx, _rx) = mpsc::channel();
        let handoff = SteerHandoff {
            key: key.clone(),
            prev_turn: turn.clone(),
            prev_prompt_id: 0,
            new_turn: turn.clone(),
            prev_steer_recovery: None,
            recovery: rec,
            tx,
            rollback_guard: None,
        };
        let late = handoff.on_settled(&ag, Err(rpc::Failure::Refused(json!({ "code": -32603, "message": "late" }))));
        assert!(late.is_none(), "fallback settlement must be final so late waiter never fails the turn");
        if let Some(res) = late {
            run_turn_loop(ag.clone(), key.clone(), Some(TurnStart::Settled(turn, 1000, res)));
        }
        assert_eq!(state().sessions[&key].queue.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![review.id.as_str()]);
        let after_late: Vec<Remembered> = store::read_or_default(&hosted_path);
        assert_eq!(after_late[0].queue.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![review.id.as_str()]);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn clean_replacement_after_unsuccessful_previous_clears_uncertain_draft_from_hosted_json() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-clean-after-refusal-clears-disk";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let active = dir.join("active");
        let saw_steer = dir.join("saw_steer");
        let prev_gate = dir.join("prev_gate");
        let finish_gate = dir.join("finish_gate");
        // Turn 1 settles with `refusal` when `prev_gate` appears; replacement prompt succeeds with
        // `end_turn` once `finish_gate` appears (after the 1s `wait_after_unsuccessful_prev`).
        let script = format!(
            r#"
parent=$$
while IFS= read -r line; do
    printf '%s\n' "$line" >> "$1"
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/prompt"'*)
            if [ -f '{active}' ]; then
                prev=$(cat '{active}')
                rm -f '{active}'
                : > '{saw_steer}'
                (
                    while [ ! -f '{prev_gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
                    if [ -f '{prev_gate}' ]; then
                        echo "{{\"jsonrpc\":\"2.0\",\"id\":$prev,\"result\":{{\"stopReason\":\"refusal\"}}}}"
                    fi
                ) &
                (
                    while [ ! -f '{finish_gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
                    if [ -f '{finish_gate}' ]; then
                        echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
                    fi
                ) &
            else
                printf '%s' "$id" > '{active}'
            fi
            ;;
    esac
done
"#,
            active = active.display(),
            saw_steer = saw_steer.display(),
            prev_gate = prev_gate.display(),
            finish_gate = finish_gate.display(),
        );
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        let a = account(acct, "antigravity");

        send(&a, &key, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded", 10, || state().sessions[&key].prompt_id.is_some());
        let qa = queue::enqueue(state().sessions.get_mut(&key).unwrap(), "Delivered draft".into(), Some(QueueAuthor::User));
        note_queue(&key);
        let key_bg = key.clone();
        let id_bg = qa.id.clone();
        let a_bg = a.clone();
        let t = std::thread::spawn(move || steer_queued(&a_bg, &key_bg, &id_bg, None));
        wait_until("adapter saw steer", 10, || saw_steer.exists());
        std::fs::write(&prev_gate, "go").unwrap();
        let err = t.join().unwrap().unwrap_err().to_string();
        assert!(err.contains("Couldn't confirm Send now"), "{err}");

        // While the replacement is still running uncertainly, `hosted.json` holds the draft in `returned`.
        let mid_disk = load_remembered_in(&hosted_path, 3000);
        assert_eq!(mid_disk[0].returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["Delivered draft"]);

        // Replacement succeeds cleanly -> `hosted.json` MUST clear the delivered draft from `returned`.
        std::fs::write(&finish_gate, "go").unwrap();
        wait_until("replacement turn completes cleanly", 10, || !state().sessions[&key].running);
        let after_disk = load_remembered_in(&hosted_path, 4000);
        assert!(after_disk[0].returned.is_empty(), "cold restart must not return a successfully delivered draft: {:?}", after_disk[0].returned);
        let reloaded = after_disk[0].clone().into_hosted(4000);
        assert!(reloaded.returned.is_empty());
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn hosted_json_snapshot_preserves_parked_uncertain_prev_recovery_during_consecutive_steer() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-parked-prev-recovery-disk";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, "while IFS= read -r _; do :; done", &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });

        let turn_a = Claim::already_sent();
        let draft_a = queue::make_as("Uncertain Draft A".into(), Some(QueueAuthor::User));
        let draft_def = queue::make_as("Deferred Draft X".into(), Some(QueueAuthor::User));
        let rec_a = Arc::new(Mutex::new(HandoffRecovery {
            state: HandoffState::HandedOff,
            queued: Some((draft_a.clone(), Vec::new(), vec![draft_def.id.clone()])),
            steer_id: Some(draft_a.id.clone()),
            prev_outcome: Some(prompt::SettledOutcome::Ok(json!({ "stopReason": "refusal" }))),
            deferred_returned: vec![draft_def.to_wire()],
            ..Default::default()
        }));
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                running: true,
                turn: Some(turn_a.clone()),
                prompt_id: Some(41),
                since: 1000,
                steer_recovery: Some((turn_a, rec_a)),
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        // Start consecutive queued steer B (parking A in `rec_b.prev_recovery`) and simulate B's
        // preflight disk write (`sc.written = true` + `note_queue`).
        let draft_b = queue::make_as("Queued Draft B".into(), Some(QueueAuthor::User));
        let _prep_b = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            let prep_b = prep_prompt_steer(h, ag.lease()).unwrap();
            h.steering = Some(SteerClaim::written(draft_b.clone(), Vec::new(), Vec::new()));
            prep_b
        };
        note_queue(&key);

        let reloaded = load_remembered_in(&hosted_path, 3000)[0].clone().into_hosted(3000);
        let texts: Vec<&str> = reloaded.returned.iter().map(|m| m.text.as_str()).collect();
        assert_eq!(
            texts,
            vec!["Uncertain Draft A", "Deferred Draft X", "Queued Draft B"],
            "cold reload while consecutive steer B is pending must retain parked uncertain A and deferred X in order",
        );
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn from_handed_and_direct_steer_ignore_unrelated_superseded_live_claim() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-from-handed-unrelated-superseded";
        let dir = store::test_dir(acct);
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, "while IFS= read -r _; do :; done", &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });

        // Part A: `SteerHandoff::from_handed` retains queued `steer_id` and ignores an unrelated
        // superseded review in `h.steering`.
        let draft_a = queue::make_as("Handed user draft".into(), Some(QueueAuthor::User));
        let review_b = queue::make_as(crate::send::by_codealong("Unrelated superseded review"), Some(QueueAuthor::Codealong));
        let turn_a = Claim::already_sent();
        let snap = SteerRecoverySnapshot {
            queued: Some((draft_a.clone(), Vec::new(), Vec::new())),
            direct: None,
            direct_before_ids: Vec::new(),
            prev_outcome: Some(prompt::SettledOutcome::Ok(json!({ "stopReason": "cancelled" }))),
            superseded: false,
            deferred_returned: Vec::new(),
            user_sent_at: None,
        };
        let guard = RollbackGuard::new(acct, &key, Some(draft_a.id.clone()), Some(turn_a.clone()), 0);
        let (handoff_a, rec_a) = SteerHandoff::from_handed(&key, &turn_a, snap, ag.clone(), 99, guard);
        assert_eq!(rec_a.lock().unwrap().steer_id.as_deref(), Some(draft_a.id.as_str()));
        let mut sc_b = SteerClaim::written(review_b.clone(), Vec::new(), Vec::new());
        sc_b.superseded = true;
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                running: true,
                turn: Some(Claim::already_sent()),
                since: 1000,
                steering: Some(sc_b),
                ..Default::default()
            },
        );
        let _ = handoff_a.on_settled(&ag, Err(rpc::Failure::Refused(json!({ "code": -32603, "message": "rejected" }))));
        assert_eq!(
            state().sessions[&key].returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(),
            vec!["Handed user draft"],
            "unrelated superseded live claim must not discard handed-over user draft",
        );

        // Part B: Direct steer (`steer_id == None`) must ALSO ignore an unrelated superseded review
        // in `h.steering`.
        let direct_a = queue::make_as("Direct user draft".into(), Some(QueueAuthor::User));
        let turn_d = Claim::already_sent();
        let rec_d = Arc::new(Mutex::new(HandoffRecovery {
            state: HandoffState::HandedOff,
            direct: Some(direct_a),
            steer_id: None,
            prev_outcome: Some(prompt::SettledOutcome::Ok(json!({ "stopReason": "end_turn" }))),
            ..Default::default()
        }));
        let (tx_d, _rx_d) = mpsc::channel();
        let handoff_d = SteerHandoff {
            key: key.clone(),
            prev_turn: turn_d.clone(),
            prev_prompt_id: 0,
            new_turn: turn_d,
            prev_steer_recovery: None,
            recovery: rec_d,
            tx: tx_d,
            rollback_guard: None,
        };
        let settled = handoff_d.on_settled(&ag, Err(rpc::Failure::Refused(json!({ "code": -32603, "message": "rejected" })))).unwrap();
        assert!(settled.is_ok());
        assert_eq!(
            state().sessions[&key].returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(),
            vec!["Handed user draft", "Direct user draft"],
            "unrelated superseded live claim must not discard direct user steer",
        );
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn timed_out_fallback_carries_recovered_queue_in_handover_payload_when_disk_write_fails() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-fallback-write-fail-handover-carry";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Claude, acct, "s1");
        let review = queue::make_as(crate::send::by_codealong("Review survives unwritable hosted.json"), Some(QueueAuthor::Codealong));
        let turn = Claim::already_sent();
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                running: true,
                turn: Some(turn.clone()),
                since: 1000,
                steering: Some(SteerClaim::written(review.clone(), Vec::new(), Vec::new())),
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        // Disk starts with pre-write state (missing the automated review).
        note_queue(&key);
        let before: Vec<Remembered> = store::read_or_default(&hosted_path);
        assert!(before[0].queue.is_empty());

        // Also attach a parked uncertain user recovery so we verify `HandedRecoveredQueue` carries
        // the full `queue_write_for` snapshot (not just raw `h.queue`/`h.returned`).
        let parked_user = queue::make_as("Parked uncertain draft".into(), Some(QueueAuthor::User));
        let parked_rec = Arc::new(Mutex::new(HandoffRecovery {
            state: HandoffState::HandedOff,
            queued: Some((parked_user.clone(), Vec::new(), Vec::new())),
            steer_id: Some(parked_user.id.clone()),
            prev_outcome: Some(prompt::SettledOutcome::Ok(json!({ "stopReason": "refusal" }))),
            ..Default::default()
        }));
        state().sessions.get_mut(&key).unwrap().steer_recovery = Some((turn.clone(), parked_rec));

        // Fail the fallback `hosted.json` write via the write hook.
        super::super::remember::set_write_queue_hook(hosted_path.clone(), Some(Box::new(|| Some(Err(anyhow!("disk full during handover"))))));
        let guard = RollbackGuard::new(acct, &key, Some(review.id.clone()), Some(turn), 0);
        guard.mark_finishing(FlightOutcome::NotDelivered);
        let sync = lock_turn_sync();
        persist_timed_out_rollbacks(&sync, |n| n == acct);
        drop(sync);
        drop(guard);

        let carried = super::super::remember::snapshot_unflushed_queues(|n| n == acct);
        assert_eq!(carried.len(), 1, "failed fallback disk write must carry recovered queue in handover payload");
        assert_eq!(
            carried[0].returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(),
            vec!["Parked uncertain draft"],
            "carried snapshot must come from queue_write_for so parked recoveries aren't dropped",
        );
        let wire = serde_json::to_string(&carried).unwrap();
        let round_tripped: Vec<super::super::handover::HandedRecoveredQueue> = serde_json::from_str(&wire).unwrap();

        // Takeover while `hosted.json` is STILL unwritable must retain the carried recovery in
        // `UNFLUSHED_QUEUES` so a second handover still carries it across `exec`.
        let stale = load_remembered_in(&hosted_path, 2000)[0].clone().into_hosted(2000);
        assert!(stale.queue.is_empty());
        state().sessions.insert(key.clone(), Hosted { remembered_file: Some(hosted_path.clone()), ..stale.clone() });
        super::super::remember::set_write_queue_hook(hosted_path.clone(), Some(Box::new(|| Some(Err(anyhow!("disk still full during takeover"))))));
        assert_eq!(super::super::handover::take_over_recovered_queues(round_tripped), 1);
        assert!(super::super::handover::any_running(), "unflushed carried queue must keep handover active across repeated restarts");
        let second_carry = super::super::remember::snapshot_unflushed_queues(|n| n == acct);
        assert_eq!(second_carry.len(), 1, "second handover must still carry unflushed recovery while disk remains unwritable");

        // Now repair disk and apply the second carried snapshot: persists to `hosted.json` and clears `UNFLUSHED_QUEUES`.
        super::super::remember::set_write_queue_hook(hosted_path.clone(), None);
        state().sessions.insert(key.clone(), Hosted { remembered_file: Some(hosted_path.clone()), ..stale });
        assert_eq!(super::super::handover::take_over_recovered_queues(second_carry), 1);
        assert!(super::super::remember::snapshot_unflushed_queues(|n| n == acct).is_empty(), "successful takeover write must clear UNFLUSHED_QUEUES");
        assert_eq!(state().sessions[&key].queue.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![review.id.as_str()]);
        assert_eq!(state().sessions[&key].returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["Parked uncertain draft"]);
        let after: Vec<Remembered> = store::read_or_default(&hosted_path);
        assert_eq!(after[0].queue.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![review.id.as_str()], "new server must re-persist carried recovery to hosted.json");
        assert_eq!(after[0].returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["Parked uncertain draft"]);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn timeout_fallback_restores_parked_prev_recovery_when_previous_turn_still_pending() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-fallback-restores-parked-prev-rec";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, "while IFS= read -r _; do :; done", &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });

        let turn_a = Claim::already_sent();
        let draft_a = queue::make_as("Uncertain Draft A".into(), Some(QueueAuthor::User));
        let rec_a = Arc::new(Mutex::new(HandoffRecovery {
            state: HandoffState::HandedOff,
            queued: Some((draft_a.clone(), Vec::new(), Vec::new())),
            steer_id: Some(draft_a.id.clone()),
            prev_outcome: Some(prompt::SettledOutcome::Ok(json!({ "stopReason": "refusal" }))),
            ..Default::default()
        }));
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                running: true,
                turn: Some(turn_a.clone()),
                prompt_id: Some(77),
                since: 1000,
                steer_recovery: Some((turn_a.clone(), rec_a.clone())),
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        // Start direct steer B while A's RPC (77) is still pending: parks A inside `rec_b.prev_recovery`.
        let direct_b = queue::make_as("Direct Steer B".into(), Some(QueueAuthor::User));
        let prep_b = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            prep_prompt_steer_direct(h, ag.lease(), direct_b).unwrap()
        };
        let guard_b = RollbackGuard::new(acct, &key, None, Some(turn_a.clone()), 0);
        guard_b.attach_recovery(prep_b.new_turn.clone(), prep_b.recovery.clone());
        guard_b.handle().on_reader_answer(FlightOutcome::NotDelivered);

        let sync = lock_turn_sync();
        persist_timed_out_rollbacks(&sync, |n| n == acct);
        drop(sync);
        drop(guard_b);

        {
            let st = state();
            let h = &st.sessions[&key];
            assert!(h.turn.as_ref().is_some_and(|t| t.is(&turn_a)), "fallback must restore A's turn ownership");
            assert_eq!(h.prompt_id, Some(77), "fallback must restore A's prompt_id");
            assert!(h.steer_recovery.as_ref().is_some_and(|(c, r)| c.is(&turn_a) && Arc::ptr_eq(r, &rec_a)), "fallback must restore parked A recovery onto h.steer_recovery");
        }
        let reloaded = load_remembered_in(&hosted_path, 3000)[0].clone().into_hosted(3000);
        let texts: Vec<&str> = reloaded.returned.iter().map(|m| m.text.as_str()).collect();
        assert_eq!(texts, vec!["Uncertain Draft A", "Direct Steer B"], "cold reload must retain A then rejected direct B in order");

        // Part 2: exercise the real transition that admits a newer queued steer C through public
        // `steer_queued`: A settles (`notify_superseded` + `finish_prompt_steer_after_write`), so
        // B2 transitions to `HandedOff` (`h.superseded == None`), then public `steer_queued` admits
        // C (parking B2 behind C and claiming `h.steering`). When superseded direct steer B2
        // (`steer_id == None`) then hits `persist_timed_out_rollbacks`, it must NOT steal C's
        // `h.steering` claim and cold reload must preserve exact `[Direct Steer B2, Queued Steer C]`.
        let prep_b2 = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            h.returned.clear();
            prep_prompt_steer_direct(h, ag.lease(), queue::make_as("Direct Steer B2".into(), Some(QueueAuthor::User))).unwrap()
        };
        let b2_turn = prep_b2.new_turn.clone();
        let b2_rec = prep_b2.recovery.clone();
        let (b2_req_id, _b2_rx) = ag.client.try_start_request_if("session/prompt", json!({ "sessionId": "s1", "prompt": [] }), None, || true).unwrap().unwrap();
        {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            // Record B2's live pending prompt_id and settle A cleanly so `finish_prompt_steer_after_write`
            // clears `h.superseded` and transitions B2 to `HandedOff` (admitting public `steer_queued`).
            h.prompt_id = Some(b2_req_id);
            let _ = notify_superseded(h, &turn_a, Some(77), Ok(json!({ "stopReason": "refusal" })));
        }
        let _ = finish_prompt_steer_after_write(&key, prep_b2, false, Instant::now() + Duration::from_secs(5)).unwrap();
        let queued_c = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            assert!(h.superseded.is_none(), "handoff must clear h.superseded before admitting public steer_queued");
            queue::enqueue(h, "Queued Steer C".into(), Some(QueueAuthor::User))
        };
        let a_acct = account(acct, "antigravity");
        let key_c = key.clone();
        let cid = queued_c.id.clone();
        let steer_c = std::thread::spawn(move || steer_queued(&a_acct, &key_c, &cid, None));
        wait_until("public steer_queued claims h.steering for C", 10, || {
            state().sessions[&key].steering.as_ref().is_some_and(|sc| sc.msg.id == queued_c.id && sc.written)
        });

        let guard_b2 = RollbackGuard::new(acct, &key, None, Some(turn_a), 0);
        guard_b2.attach_recovery(b2_turn, b2_rec);
        guard_b2.handle().on_reader_answer(FlightOutcome::NotDelivered);
        let sync = lock_turn_sync();
        persist_timed_out_rollbacks(&sync, |n| n == acct);
        drop(sync);
        drop(guard_b2);
        {
            let st = state();
            let h = &st.sessions[&key];
            assert_eq!(h.steering.as_ref().map(|sc| sc.msg.id.as_str()), Some(queued_c.id.as_str()), "superseded direct B2 must not steal newer queued steer C's h.steering claim");
            assert_eq!(h.returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["Direct Steer B", "Direct Steer B2"]);
        }
        let reloaded_chain = load_remembered_in(&hosted_path, 3000)[0].clone().into_hosted(3000);
        let chain_texts: Vec<&str> = reloaded_chain.returned.iter().map(|m| m.text.as_str()).collect();
        assert_eq!(
            chain_texts,
            vec!["Direct Steer B", "Direct Steer B2", "Queued Steer C"],
            "superseded fallback must preserve exact [B, B2, C] order on disk while C retains h.steering",
        );
        ag.client.abort();
        let _ = steer_c.join();
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn two_timed_out_rollbacks_same_session_apply_together_and_later_success_clears_unflushed() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-two-rollbacks-same-key";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");
        let review_a = queue::make_as(crate::send::by_codealong("Review A"), Some(QueueAuthor::Codealong));
        let review_b = queue::make_as(crate::send::by_codealong("Review B"), Some(QueueAuthor::Codealong));
        let turn_a = Claim::already_sent();
        let turn_b = Claim::already_sent();
        let rec_a = Arc::new(Mutex::new(HandoffRecovery {
            state: HandoffState::HandedOff,
            queued: Some((review_a.clone(), Vec::new(), Vec::new())),
            steer_id: Some(review_a.id.clone()),
            prev_outcome: Some(prompt::SettledOutcome::Ok(json!({ "stopReason": "end_turn" }))),
            ..Default::default()
        }));
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                running: true,
                turn: Some(turn_b.clone()),
                since: 1000,
                steering: Some(SteerClaim::written(review_b.clone(), vec![review_a.id.clone()], Vec::new())),
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        note_queue(&key);

        // Two guards on the same session: A in `steer_recovery`, B in `h.steering`.
        // Fail only the first write with a one-shot hook, then verify a subsequent successful
        // write clears any unflushed snapshot.
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let calls_c = calls.clone();
        super::super::remember::set_write_queue_hook(
            hosted_path.clone(),
            Some(Box::new(move || {
                if calls_c.fetch_add(1, Ordering::SeqCst) == 0 {
                    Some(Err(anyhow!("one-shot failure")))
                } else {
                    None
                }
            })),
        );
        let guard_a = RollbackGuard::new(acct, &key, Some(review_a.id.clone()), Some(turn_a.clone()), 0);
        guard_a.attach_recovery(turn_a, rec_a);
        guard_a.handle().on_reader_answer(FlightOutcome::NotDelivered);
        let guard_b = RollbackGuard::new(acct, &key, Some(review_b.id.clone()), Some(turn_b), 0);
        guard_b.mark_finishing(FlightOutcome::NotDelivered);

        let sync = lock_turn_sync();
        persist_timed_out_rollbacks(&sync, |n| n == acct);
        // Both rollbacks were applied in memory before a SINGLE disk write attempt (which failed on shot 0).
        assert_eq!(calls.load(Ordering::SeqCst), 1, "persist_timed_out_rollbacks must coalesce per-session writes after applying all rollbacks");
        let carried = super::super::remember::snapshot_unflushed_queues(|n| n == acct);
        assert_eq!(carried.len(), 1);
        assert_eq!(carried[0].queue.len(), 2, "carried snapshot must already contain both recovered reviews");

        // Now the second write succeeds -> clears `UNFLUSHED_QUEUES` so earlier snapshot cannot overwrite on takeover.
        assert!(super::super::remember::try_note_queue_locked(&sync, &key).is_ok());
        drop(sync);
        drop(guard_a);
        drop(guard_b);
        super::super::remember::set_write_queue_hook(hosted_path.clone(), None);
        assert!(super::super::remember::snapshot_unflushed_queues(|n| n == acct).is_empty(), "subsequent successful write must clear earlier failed snapshot");
        let disk: Vec<Remembered> = store::read_or_default(&hosted_path);
        assert_eq!(disk[0].queue.len(), 2);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn timeout_fallback_preserves_confirmed_injection_and_prompt_required_priority() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));

        // Part A: confirmed `injected` with stalled waiter -> fallback clears `h.steering` so a
        // cold reload does NOT re-offer the already-delivered user draft.
        let acct1 = "test-fallback-confirmed-injected";
        let dir1 = store::test_dir(acct1);
        let hosted1 = dir1.join("hosted.json");
        let key1 = key_of(Harness::Claude, acct1, "s1");
        let draft = queue::make_as("Already injected draft".into(), Some(QueueAuthor::User));
        let turn1 = Claim::already_sent();
        state().sessions.insert(
            key1.clone(),
            Hosted {
                account: acct1.into(),
                id: "s1".into(),
                cwd: dir1.to_string_lossy().into_owned(),
                loaded: true,
                running: true,
                turn: Some(turn1.clone()),
                since: 1000,
                steering: Some(SteerClaim::written(draft.clone(), Vec::new(), Vec::new())),
                remembered: true,
                remembered_file: Some(hosted1.clone()),
                ..Default::default()
            },
        );
        note_queue(&key1);
        assert_eq!(load_remembered_in(&hosted1, 2000)[0].returned.len(), 1, "pre-write snapshot holds written user draft in returned");

        let guard1 = RollbackGuard::new(acct1, &key1, Some(draft.id.clone()), Some(turn1), 0);
        guard1.handle().on_reader_answer(FlightOutcome::Delivered(None));
        let sync = lock_turn_sync();
        persist_timed_out_rollbacks(&sync, |n| n == acct1);
        drop(sync);
        drop(guard1);
        assert!(state().sessions[&key1].steering.is_none());
        let after1 = load_remembered_in(&hosted1, 2000)[0].clone().into_hosted(2000);
        assert!(after1.returned.is_empty(), "confirmed injection fallback must clear written draft from disk returned: {:?}", after1.returned);
        cleanup(acct1, &key1, &dir1);

        // Part B: `promptRequired` with stalled waiter -> fallback promotes selected message to
        // `priority_next` so it keeps next-turn priority ahead of earlier queued prompts.
        let acct2 = "test-fallback-prompt-required-priority";
        let dir2 = store::test_dir(acct2);
        let hosted2 = dir2.join("hosted.json");
        let key2 = key_of(Harness::Claude, acct2, "s1");
        let draft_a = queue::make_as("Earlier queued A".into(), Some(QueueAuthor::User));
        let draft_b = queue::make_as("Priority B".into(), Some(QueueAuthor::User));
        let turn2 = Claim::already_sent();
        state().sessions.insert(
            key2.clone(),
            Hosted {
                account: acct2.into(),
                id: "s1".into(),
                cwd: dir2.to_string_lossy().into_owned(),
                loaded: true,
                running: true,
                turn: Some(turn2.clone()),
                since: 1000,
                queue: vec![draft_a.clone()],
                steering: Some(SteerClaim::written(draft_b.clone(), vec![draft_a.id.clone()], Vec::new())),
                remembered: true,
                remembered_file: Some(hosted2.clone()),
                ..Default::default()
            },
        );
        let guard2 = RollbackGuard::new(acct2, &key2, Some(draft_b.id.clone()), Some(turn2), 0);
        guard2.handle().on_reader_answer(FlightOutcome::PromptRequired);
        let sync = lock_turn_sync();
        persist_timed_out_rollbacks(&sync, |n| n == acct2);
        drop(sync);
        drop(guard2);
        assert_eq!(state().sessions[&key2].priority_next.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![draft_b.id.as_str()]);
        let after2 = load_remembered_in(&hosted2, 2000);
        assert_eq!(after2[0].priority_next_ids, vec![draft_b.id.clone()], "promptRequired fallback must persist priority_next_ids");
        cleanup(acct2, &key2, &dir2);
    }

    #[test]
    fn parked_uncertain_recovery_succeeding_behind_direct_steer_clears_hosted_json_returned() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-parked-uncertain-ok-behind-direct";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, "while IFS= read -r _; do :; done", &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });

        let turn_a = Claim::already_sent();
        let draft_a = queue::make_as("Uncertain A delivered behind direct B".into(), Some(QueueAuthor::User));
        let rec_a = Arc::new(Mutex::new(HandoffRecovery {
            state: HandoffState::HandedOff,
            queued: Some((draft_a.clone(), Vec::new(), Vec::new())),
            steer_id: Some(draft_a.id.clone()),
            prev_outcome: Some(prompt::SettledOutcome::Ok(json!({ "stopReason": "refusal" }))),
            ..Default::default()
        }));
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                running: true,
                turn: Some(turn_a.clone()),
                prompt_id: Some(81),
                since: 1000,
                steer_recovery: Some((turn_a.clone(), rec_a.clone())),
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        // Direct steer B starts while A is still open, parking A into `rec_b.prev_recovery`.
        let direct_b = queue::make_as("Direct B".into(), Some(QueueAuthor::User));
        let prep_b = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            prep_prompt_steer_direct(h, ag.lease(), direct_b).unwrap()
        };
        note_queue(&key);
        assert_eq!(load_remembered_in(&hosted_path, 2000)[0].returned.len(), 1, "hosted.json initially holds uncertain A");

        // A succeeds cleanly while B owns `h.steer_recovery`: A's `on_settled` must clear A from
        // `hosted.json` even though `clear_matching_recovery` returns false.
        let (tx_a, _rx_a) = mpsc::channel();
        let handoff_a = SteerHandoff {
            key: key.clone(),
            prev_turn: turn_a.clone(),
            prev_prompt_id: 0,
            new_turn: turn_a,
            prev_steer_recovery: None,
            recovery: rec_a,
            tx: tx_a,
            rollback_guard: None,
        };
        let _ = handoff_a.on_settled(&ag, Ok(json!({ "stopReason": "end_turn" })));
        let disk_after_a = load_remembered_in(&hosted_path, 2000);
        assert!(disk_after_a[0].returned.is_empty(), "parked A succeeding behind direct B must clear A from hosted.json: {:?}", disk_after_a[0].returned);

        // Also test the case where B hands off cleanly (`had_queued == false`) detaching a parked
        // disk-backed recovery directly inside `finish_prompt_steer_after_write`.
        let draft_c = queue::make_as("Uncertain C detached by direct B".into(), Some(QueueAuthor::User));
        let rec_c = Arc::new(Mutex::new(HandoffRecovery {
            state: HandoffState::HandedOff,
            queued: Some((draft_c.clone(), Vec::new(), Vec::new())),
            steer_id: Some(draft_c.id.clone()),
            prev_outcome: Some(prompt::SettledOutcome::Ok(json!({ "stopReason": "refusal" }))),
            ..Default::default()
        }));
        prep_b.recovery.lock().unwrap().prev_recovery = Some((Claim::already_sent(), rec_c));
        note_queue(&key);
        assert_eq!(load_remembered_in(&hosted_path, 2000)[0].returned.len(), 1);
        prep_b.recovery.lock().unwrap().prev_settled = Some(Ok(json!({ "stopReason": "end_turn" })));
        prep_b.signal_tx.send(SteerSignal::PreviousSettled).unwrap();
        let _ = finish_prompt_steer_after_write(&key, prep_b, false, Instant::now() + Duration::from_secs(5)).unwrap();
        let disk_after_b = load_remembered_in(&hosted_path, 2000);
        assert!(disk_after_b[0].returned.is_empty(), "direct B detaching parked C must rewrite hosted.json: {:?}", disk_after_b[0].returned);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn writer_zero_byte_not_delivered_survives_delayed_abort_closed_hook() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-writer-first-zero-byte-vs-closed";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Claude, acct, "s1");
        let review = queue::make_as(crate::send::by_codealong("Unsent review survives delayed Closed"), Some(QueueAuthor::Codealong));
        let turn = Claim::already_sent();
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                running: true,
                turn: Some(turn.clone()),
                since: 1000,
                steering: Some(SteerClaim::written(review.clone(), Vec::new(), Vec::new())),
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        note_queue(&key);
        assert!(store::read_or_default::<Vec<Remembered>>(&hosted_path)[0].queue.is_empty());

        let guard = RollbackGuard::new(acct, &key, Some(review.id.clone()), Some(turn), 0);
        let handle = guard.handle();
        // Writer-first order: writer records zero-byte `NotDelivered`, THEN `abort()` delivers a
        // delayed `Failure::Closed` (`Uncertain`) callback on the reader handle.
        guard.mark_finishing(FlightOutcome::NotDelivered);
        handle.on_reader_answer(FlightOutcome::Uncertain);

        let sync = lock_turn_sync();
        persist_timed_out_rollbacks(&sync, |n| n == acct);
        drop(sync);
        drop(guard);

        let after: Vec<Remembered> = store::read_or_default(&hosted_path);
        assert_eq!(after[0].queue.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![review.id.as_str()], "delayed Closed hook must not erase writer-first zero-byte NotDelivered proof");
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn clean_drain_with_failed_disk_write_still_carries_recovery_across_handover() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-clean-drain-failed-disk-write-carry";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let saw = dir.join("saw");
        let gate = dir.join("gate");
        let script = format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"_session/steering"'*) touch '{}'; while [ ! -f '{}' ]; do sleep 0.02; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{{\"code\":-32603,\"message\":\"refused\"}}}}";; esac; done"#,
            saw.display(),
            gate.display(),
        );
        let key = key_of(Harness::Claude, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = claude_steer_caps();
        let a = account(acct, "claude");
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        send(&a, &key, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded", 5, || state().sessions[&key].prompt_id.is_some());
        let review = queue::enqueue(state().sessions.get_mut(&key).unwrap(), crate::send::by_codealong("Review survives failed write during clean drain"), Some(QueueAuthor::Codealong));
        note_queue(&key);

        let key_bg = key.clone();
        let id_bg = review.id.clone();
        let a_bg = a.clone();
        let t = std::thread::spawn(move || steer_queued(&a_bg, &key_bg, &id_bg, None));
        wait_until("adapter saw steer", 5, || saw.exists());

        // Fail the post-refusal `note_queue_locked` write: the waiter still restores in memory and
        // drops its `RollbackGuard` BEFORE `hand_over_with` runs (so the guard list is empty!).
        super::super::remember::set_write_queue_hook(hosted_path.clone(), Some(Box::new(|| Some(Err(anyhow!("disk failed during clean drain"))))));
        std::fs::write(&gate, "go").unwrap();
        let _ = t.join().unwrap().unwrap_err();
        assert!(!has_pending_drain(|n| n == acct), "waiter already dropped its RollbackGuard");

        // Mark session not-running (as if adapter wasn't handed over live) and run `hand_over_with`:
        // even with an empty guard list, `hand_over_with` must carry the failed persistence write!
        state().agents.remove(acct);
        let (handed, carried) = super::super::handover::hand_over_with(|n| n == acct);
        assert!(handed.is_empty());
        assert_eq!(carried.len(), 1, "empty guard list must still carry failed rollback persistence across exec");
        assert_eq!(carried[0].queue.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![review.id.as_str()]);

        super::super::remember::set_write_queue_hook(hosted_path.clone(), None);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn timed_out_newer_review_r2_rejected_before_r1_restores_r2_once() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-r2-timeout-rejected-before-r1";
        let dir = store::test_dir(acct);
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, "while IFS= read -r _; do :; done", &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        let r1_text = crate::send::by_codealong(
            "Codex reviewed your pull request #88 “Fix steer” (https://github.com/codealong/codealong/pull/88) at 1111111, as gwen has another agent review the pull requests their sessions open. Its review is in [r1.md](files/a/r1.md).",
        );
        let r2_text = crate::send::by_codealong(
            "Codex reviewed your pull request #88 “Fix steer” (https://github.com/codealong/codealong/pull/88) at 2222222, as gwen has another agent review the pull requests their sessions open. Its review is in [r2.md](files/b/r2.md).",
        );
        let r1 = queue::make_as(r1_text, Some(QueueAuthor::Codealong));
        let r2 = queue::make_as(r2_text, Some(QueueAuthor::Codealong));
        let r2_id = r2.id.clone();
        let turn_r1 = Claim::already_sent();
        let rec_r1 = Arc::new(Mutex::new(HandoffRecovery {
            state: HandoffState::HandedOff,
            queued: Some((r1, Vec::new(), Vec::new())),
            superseded: true,
            prev_outcome: Some(prompt::SettledOutcome::Ok(json!({ "stopReason": "end_turn" }))),
            ..Default::default()
        }));
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                running: true,
                turn: Some(turn_r1.clone()),
                prompt_id: Some(20),
                since: 1000,
                steer_recovery: Some((turn_r1.clone(), rec_r1.clone())),
                ..Default::default()
            },
        );
        let prep_r2 = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            let prep = prep_prompt_steer(h, ag.lease()).unwrap();
            h.steering = Some(SteerClaim::written(r2.clone(), Vec::new(), Vec::new()));
            prep
        };
        {
            let mut rec = prep_r2.recovery.lock().unwrap();
            rec.state = HandoffState::TimedOut;
            rec.steer_id = Some(r2_id.clone());
            rec.queued = Some((r2, Vec::new(), Vec::new()));
        }
        let handoff_r2 = SteerHandoff {
            key: key.clone(),
            prev_turn: prep_r2.prev_turn.clone(),
            prev_prompt_id: prep_r2.prev_prompt_id,
            new_turn: prep_r2.new_turn.clone(),
            prev_steer_recovery: prep_r2.prev_steer_recovery.clone(),
            recovery: prep_r2.recovery.clone(),
            tx: prep_r2.signal_tx.clone(),
            rollback_guard: None,
        };
        // Reject R2 first while R1 is still pending -> reinstates R1 onto `h.steer_recovery` and
        // MUST restore R2 into `h.queue` exactly once (not suppress R2 because of superseded R1).
        assert!(handoff_r2.on_settled(&ag, Err(rpc::Failure::Refused(json!({"code": -32603, "message": "R2 rejected"})))).is_none());
        let st = state();
        let h = &st.sessions[&key];
        assert!(h.steer_recovery.as_ref().is_some_and(|(c, r)| c.is(&turn_r1) && Arc::ptr_eq(r, &rec_r1)));
        let queued_ids: Vec<&str> = h.queue.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(queued_ids, vec![r2_id.as_str()], "superseded predecessor R1 must not suppress newer review R2");
        drop(st);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn replacement_rejected_before_original_refusal_persists_done_turn_before_model_switch() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-reverse-order-reject-before-refusal-switch";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let active = dir.join("active");
        let refusal_gate = dir.join("refusal_gate");
        let saw_switch = dir.join("saw_switch");
        let release_switch = dir.join("release_switch");
        // Steer B is rejected FIRST while Turn 1 is still pending, so early rollback restores B to
        // runnable `h.queue`; THEN `refusal_gate` sends `refusal` for Turn 1 -> normal `run_turn_loop`
        // must drain `h.queue` and persist `TurnMark::Done` BEFORE `apply_queued_switch` runs!
        let script = format!(
            r#"
parent=$$
while IFS= read -r line; do
    printf '%s\n' "$line" >> "$1"
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/set_config_option"'*)
            : > '{saw_switch}'
            while [ ! -f '{release_switch}' ]; do sleep 0.02; done
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{}}}}"
            ;;
        *'"method":"session/prompt"'*)
            if [ -f '{active}' ]; then
                prev=$(cat '{active}')
                rm -f '{active}'
                echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{{\"code\":-32603,\"message\":\"steer rejected first\"}}}}"
                (
                    while [ ! -f '{refusal_gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
                    if [ -f '{refusal_gate}' ]; then
                        echo "{{\"jsonrpc\":\"2.0\",\"id\":$prev,\"result\":{{\"stopReason\":\"refusal\"}}}}"
                    fi
                ) &
            else
                printf '%s' "$id" > '{active}'
            fi
            ;;
    esac
done
"#,
            active = active.display(),
            refusal_gate = refusal_gate.display(),
            saw_switch = saw_switch.display(),
            release_switch = release_switch.display(),
        );
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                options: json!([{ "id": "model", "category": "model", "currentValue": "m1", "options": [{ "value": "m1", "name": "M1" }, { "value": "m2", "name": "M2" }] }]),
                ..Default::default()
            },
        );
        let a = account(acct, "antigravity");

        send(&a, &key, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded", 10, || state().sessions[&key].prompt_id.is_some());
        let _qa = send(&a, &key, "Queued A", None).unwrap().queued.unwrap();
        let qb = send(&a, &key, "Queued B", None).unwrap().queued.unwrap();
        state().sessions.get_mut(&key).unwrap().pending_model = Some("m2".into());

        // Steer B rejected first while Turn 1 is still pending -> B restored to runnable `h.queue`.
        let err = steer_queued(&a, &key, &qb, None).unwrap_err().to_string();
        assert!(err.contains("steer rejected first"), "{err}");
        assert_eq!(state().sessions[&key].queue.len(), 2);

        // Now release Turn 1's refusal: normal `run_turn_loop` must drain & persist `TurnMark::Done`
        // BEFORE blocking in `apply_queued_switch`.
        std::fs::write(&refusal_gate, "go").unwrap();
        wait_until("pending model switch entered", 10, || saw_switch.exists());

        let rows = load_remembered_in(&hosted_path, 5000);
        let row = rows.into_iter().find(|r| r.account == acct && r.id == "s1").expect("remembered row");
        assert_eq!(row.turn, None, "normal failed-turn path must clear active turn marker before model switch");
        assert!(row.queue.is_empty(), "normal failed-turn path must drain runnable queue before model switch: {:?}", row.queue);
        let disk_returned: Vec<&str> = row.returned.iter().map(|m| m.text.as_str()).collect();
        assert_eq!(disk_returned, vec!["Queued A", "Queued B"]);

        std::fs::write(&release_switch, "go").unwrap();
        wait_until("turn finishes after model switch", 10, || !state().sessions[&key].running);
        assert!(state().sessions[&key].error.as_deref().is_some_and(|e| e.contains("The agent refused.") && e.contains("reply box")));
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn failed_early_rollback_write_sets_unflushed_queue_and_retries_after_model_switch() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-failed-rollback-write-retry";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let unwritable_path = dir.join("missing-parent").join("hosted.json");
        let active = dir.join("active");
        let saw_switch = dir.join("saw_switch");
        let release_switch = dir.join("release_switch");
        let script = format!(
            r#"
while IFS= read -r line; do
    printf '%s\n' "$line" >> "$1"
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/set_config_option"'*)
            : > '{saw_switch}'
            while [ ! -f '{release_switch}' ]; do sleep 0.02; done
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{}}}}"
            ;;
        *'"method":"session/prompt"'*)
            if [ -f '{active}' ]; then
                prev=$(cat '{active}')
                rm -f '{active}'
                echo "{{\"jsonrpc\":\"2.0\",\"id\":$prev,\"result\":{{\"stopReason\":\"refusal\"}}}}"
                echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{{\"code\":-32603,\"message\":\"early reject\"}}}}"
            else
                printf '%s' "$id" > '{active}'
            fi
            ;;
    esac
done
"#,
            active = active.display(),
            saw_switch = saw_switch.display(),
            release_switch = release_switch.display(),
        );
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                options: json!([{ "id": "model", "category": "model", "currentValue": "m1", "options": [{ "value": "m1", "name": "M1" }, { "value": "m2", "name": "M2" }] }]),
                ..Default::default()
            },
        );
        let a = account(acct, "antigravity");

        send(&a, &key, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded", 10, || state().sessions[&key].prompt_id.is_some());
        let _qa = send(&a, &key, "Queued A", None).unwrap().queued.unwrap();
        let qb = send(&a, &key, "Queued B", None).unwrap().queued.unwrap();
        // Make the rollback save fail while `hosted.json` still holds runnable `[Queued A, Queued B]`
        // and an active turn marker: point `remembered_file` to a path inside a read-only parent
        // file (so `create_dir_all` fails cleanly on every OS), then restore `hosted_path` while the
        // model switch is blocked.
        let blocker = dir.join("missing-parent");
        std::fs::write(&blocker, "file-not-dir").unwrap();
        let prep = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            h.pending_model = Some("m2".into());
            let prep = prep_prompt_steer(h, ag.lease()).unwrap();
            let pos = h.queue.iter().position(|m| m.id == qb).unwrap();
            let before = h.queue[..pos].iter().map(|m| m.id.clone()).collect();
            let after = h.queue[pos + 1..].iter().map(|m| m.id.clone()).collect();
            let msg = h.queue.remove(pos);
            h.steering = Some(SteerClaim::written(msg.clone(), before, after));
            // Simulate Turn 1 already settled (`h.superseded = None`) and point `remembered_file`
            // to the unwritable path after claim so the pre-switch rollback save fails.
            h.superseded = None;
            h.remembered_file = Some(unwritable_path);
            (prep, msg)
        };
        let (prep, msg) = prep;
        // Inject `prev_settled = refusal` and call `rollback_prompt_steer` directly so the save fails!
        let err = prompt::rollback_prompt_steer(&key, &prep, anyhow!("early reject"), Some(Ok(json!({ "stopReason": "refusal" }))), Some((msg, Vec::new(), Vec::new())), false)
            .unwrap_err()
            .to_string();
        assert!(err.contains("early reject"), "{err}");

        wait_until("pending model switch entered after failed rollback save", 10, || saw_switch.exists());
        assert!(state().sessions[&key].unflushed_queue, "failed rollback save must retain unflushed_queue for retry");

        // Restore writable `hosted_path` before letting the model switch finish -> `finish_turn_fields`
        // must see `unflushed_queue` and rewrite `hosted.json` even though live `h.queue` is already empty!
        state().sessions.get_mut(&key).unwrap().remembered_file = Some(hosted_path.clone());
        std::fs::write(&release_switch, "go").unwrap();
        wait_until("turn finishes and flushes retried queue", 10, || !state().sessions[&key].running);
        let _sync = lock_turn_sync();

        let rows = load_remembered_in(&hosted_path, 5000);
        let row = rows.into_iter().find(|r| r.account == acct && r.id == "s1").expect("remembered row");
        assert_eq!(row.turn, None, "retry must clear active turn marker on disk");
        assert!(row.queue.is_empty(), "retry must clear runnable queue on disk: {:?}", row.queue);
        let disk_returned: Vec<&str> = row.returned.iter().map(|m| m.text.as_str()).collect();
        assert_eq!(disk_returned, vec!["Queued A", "Queued B"]);
        drop(_sync);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn direct_steer_includes_priority_next_in_predecessors_across_stop_and_rejection() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-direct-priority-next-anchor";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let active = dir.join("active");
        let saw_steer = dir.join("saw_steer");
        let prev_gate = dir.join("prev_gate");
        let reject_gate = dir.join("reject_gate");
        let script = agy_delayed_reject_script(&active, &saw_steer, &prev_gate, "end_turn", &reject_gate);
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        let a = account(acct, "antigravity");

        send(&a, &key, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded", 10, || state().sessions[&key].prompt_id.is_some());
        // Promote user draft A into `priority_next` while ordinary `h.queue` is empty.
        {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            h.priority_next.push(queue::make_as("Priority A".into(), Some(QueueAuthor::User)));
        }

        let key_bg = key.clone();
        let dir_bg = dir.clone();
        let steer_b = std::thread::spawn(move || steer_direct(&key_bg, "Direct B", Some(QueueAuthor::User), true, REQUEST_TIMEOUT, &dir_bg, &dir_bg));
        wait_until("adapter saw direct B", 10, || saw_steer.exists());
        std::fs::write(&prev_gate, "go").unwrap();
        steer_b.join().unwrap().unwrap().expect("direct B handed off");

        // Stop defers Priority A, then B gets `-32603`: order must be [Priority A, Direct B]!
        cancel(&key).unwrap();
        assert!(state().sessions[&key].returned.is_empty());
        std::fs::write(&reject_gate, "go").unwrap();
        wait_until("turn finishes with [Priority A, Direct B]", 10, || !state().sessions[&key].running);
        let _sync = lock_turn_sync();
        let live: Vec<String> = state().sessions[&key].returned.iter().map(|m| m.text.clone()).collect();
        assert_eq!(live, vec!["Priority A", "Direct B"], "live order must keep priority_next A ahead of direct B");
        let rows = load_remembered_in(&hosted_path, 5000);
        let row = rows.into_iter().find(|r| r.account == acct && r.id == "s1").expect("remembered row");
        let disk: Vec<&str> = row.returned.iter().map(|m| m.text.as_str()).collect();
        assert_eq!(disk, vec!["Priority A", "Direct B"], "persisted order must keep priority_next A ahead of direct B");
        drop(_sync);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn adapter_exit_during_early_rollback_preserves_active_turn_marker_for_carry_on() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-adapter-exit-preserves-carry-on";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, "while IFS= read -r _; do :; done", &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        let a = account(acct, "antigravity");

        send(&a, &key, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded", 10, || state().sessions[&key].prompt_id.is_some());
        let prep = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            let prep = prep_prompt_steer_direct(h, ag.lease(), queue::make_as("Direct B".into(), Some(QueueAuthor::User))).unwrap();
            // Simulate adapter exiting mid-work (reader wakes both waiters before `stopped()` runs):
            // detach `ag` from `st.agents` before `abort()` so `stopped()` cannot race ahead and
            // clear `still_ours` before `rollback_prompt_steer` runs.
            h.superseded = None;
            st.agents.remove(acct);
            prep
        };
        ag.client.abort();
        wait_until("adapter client closed", 10, || ag.client.is_closed());
        {
            let st = state();
            let h = &st.sessions[&key];
            assert!(h.running && h.turn.as_ref().is_some_and(|t| t.is(&prep.new_turn)), "rollback must still own the turn so failed_turn_mark is exercised");
        }

        // Rollback runs with `prev_settled = Err(adapter stopped)` while `still_ours` is still true:
        // it MUST leave the active turn marker on disk so a cold restart offers Carry on.
        let _ = prompt::rollback_prompt_steer(&key, &prep, anyhow!("adapter stopped"), Some(Err(anyhow!("adapter stopped"))), None, false).unwrap_err();
        wait_until("settled cut turn finishes", 10, || !state().sessions[&key].running);
        let _sync = lock_turn_sync();

        let rows = load_remembered_in(&hosted_path, 5000);
        let row = rows.into_iter().find(|r| r.account == acct && r.id == "s1").expect("remembered row");
        assert!(row.turn.is_some(), "mid-work adapter exit must preserve active turn marker on disk for Carry on");
        let recovered = row.into_hosted(5000);
        assert!(recovered.cut_off.is_some(), "cold restart after adapter exit must still offer Carry on");
        drop(_sync);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn rejecting_second_direct_steer_transfers_deferred_draft_into_reinstated_recovery() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-second-direct-reject-defers-into-b";
        let dir = store::test_dir(acct);
        let active = dir.join("active");
        let saw_c = dir.join("saw_c");
        let reject_b = dir.join("reject_b");
        let reject_c = dir.join("reject_c");
        let script = agy_three_prompt_script(&active, &saw_c, &reject_b, &reject_c, true);
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        state().sessions.insert(key.clone(), Hosted { account: acct.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, ..Default::default() });
        let a = account(acct, "antigravity");

        send(&a, &key, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded", 10, || state().sessions[&key].prompt_id.is_some());

        // B takes over Turn 1 (`HandedOff`, B's RPC stays pending).
        let sent_b = steer_direct(&key, "Direct B", Some(QueueAuthor::User), true, REQUEST_TIMEOUT, &dir, &dir)
            .unwrap()
            .expect("B handed off");
        assert!(!sent_b.uncertain);

        // Send direct steer C while B is pending, queue D, then press Stop.
        let key_c = key.clone();
        let dir_c = dir.clone();
        let steer_c = std::thread::spawn(move || steer_direct(&key_c, "Direct C", Some(QueueAuthor::User), true, REQUEST_TIMEOUT, &dir_c, &dir_c));
        wait_until("adapter saw direct C", 10, || saw_c.exists());
        let qd = send(&a, &key, "Queued D", None).unwrap().queued.unwrap();
        cancel(&key).unwrap();
        assert!(state().sessions[&key].returned.is_empty());

        // Reject C first: rollback reinstates B's recovery and MUST transfer D into B's
        // `deferred_returned` rather than exposing D in `h.returned` while B is still unresolved.
        std::fs::write(&reject_c, "go").unwrap();
        let err_c = steer_c.join().unwrap().unwrap_err().to_string();
        assert!(err_c.contains("third prompt rejected"), "{err_c}");
        assert!(state().sessions[&key].returned.is_empty(), "D must stay deferred inside reinstated B recovery until B resolves");
        // An open `SessionReply` trying to acknowledge D before B resolves sees nothing to ack.
        queue::ack_returned(&key, &[qd]).unwrap();
        assert!(state().sessions[&key].returned.is_empty());

        // Now reject B: `[Direct B, Queued D]` flushes in exact FIFO order!
        std::fs::write(&reject_b, "go").unwrap();
        wait_until("B rejection settles and exposes [Direct B, Queued D]", 10, || !state().sessions[&key].running);
        let returned: Vec<String> = state().sessions[&key].returned.iter().map(|m| m.text.clone()).collect();
        assert_eq!(returned, vec!["Direct B", "Queued D"]);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn timed_out_delivered_max_tokens_finishes_turn_returns_followup_and_clears_turn_marker() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-fallback-delivered-max-tokens";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, "while IFS= read -r _; do :; done", &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        let turn = Claim::already_sent();
        let steered = queue::make_as("Delivered prompt".into(), Some(QueueAuthor::User));
        let user_followup = queue::make_as("User follow-up after max_tokens".into(), Some(QueueAuthor::User));
        let auto_followup = queue::make_as(crate::send::by_codealong("Auto follow-up after max_tokens"), Some(QueueAuthor::Codealong));
        let rec = Arc::new(Mutex::new(HandoffRecovery {
            state: HandoffState::HandedOff,
            queued: Some((steered.clone(), Vec::new(), Vec::new())),
            steer_id: Some(steered.id.clone()),
            prev_outcome: Some(prompt::SettledOutcome::Ok(json!({ "stopReason": "end_turn" }))),
            ..Default::default()
        }));
        let (tx, _rx) = std::sync::mpsc::channel();
        let guard = RollbackGuard::new(acct, &key, Some(steered.id.clone()), Some(turn.clone()), 0);
        guard.attach_recovery(turn.clone(), rec.clone());
        let handle = guard.handle();
        let handoff = SteerHandoff {
            key: key.clone(),
            prev_turn: Claim::already_sent(),
            prev_prompt_id: 1,
            new_turn: turn.clone(),
            prev_steer_recovery: None,
            recovery: rec.clone(),
            tx,
            rollback_guard: Some(guard),
        };
        let mut rem = Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned());
        rem.turn = Some(1000);
        rem.queue = vec![user_followup.clone(), auto_followup.clone()];
        remember_in(&hosted_path, rem).unwrap();
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                running: true,
                turn: Some(turn.clone()),
                prompt_id: Some(2),
                since: 1000,
                queue: vec![user_followup.clone(), auto_followup.clone()],
                steer_recovery: Some((turn.clone(), rec.clone())),
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );

        // Reader received `Ok({"stopReason": "max_tokens"})`, but waiter stalled past rollback drain.
        let reply = json!({ "stopReason": "max_tokens" });
        handle.on_reader_answer(FlightOutcome::Delivered(Some(reply.clone())));
        let sync = lock_turn_sync();
        persist_timed_out_rollbacks(&sync, |n| n == acct);
        drop(sync);

        {
            let st = state();
            let h = &st.sessions[&key];
            assert!(!h.running, "delivered max_tokens fallback must end the turn");
            assert!(h.turn.is_none());
            assert!(h.steer_recovery.is_none());
            assert!(h.error.as_deref().is_some_and(|e| e.starts_with("The reply ran out of room.")), "unexpected error: {:?}", h.error);
            assert!(h.queue.is_empty(), "failed-turn follow-ups must not remain runnable");
            assert_eq!(h.returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["User follow-up after max_tokens"]);
        }
        let saved: Vec<Remembered> = store::read_or_default(&hosted_path);
        assert_eq!(saved[0].turn, None, "delivered max_tokens fallback must clear active turn marker so exec does not trigger Carry on");
        assert!(saved[0].queue.is_empty(), "disk queue must not retain failed-turn follow-ups");
        assert_eq!(saved[0].returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["User follow-up after max_tokens"]);

        // Late waiter must return `None` instead of double-finishing the turn.
        assert!(handoff.on_settled(&ag, Ok(reply)).is_none(), "late waiter must return None after FallbackSettled");
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn refusal_waiter_parked_between_state_read_and_turn_sync_returns_none_after_fallback() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-waiter-parked-before-turn-sync";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, "while IFS= read -r _; do :; done", &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        let turn = Claim::already_sent();
        let review = queue::make_as(crate::send::by_codealong("Review must not be discarded by late waiter"), Some(QueueAuthor::Codealong));
        let rec = Arc::new(Mutex::new(HandoffRecovery {
            state: HandoffState::HandedOff,
            queued: Some((review.clone(), Vec::new(), Vec::new())),
            steer_id: Some(review.id.clone()),
            prev_outcome: Some(prompt::SettledOutcome::Ok(json!({ "stopReason": "end_turn" }))),
            ..Default::default()
        }));
        let (tx, _rx) = std::sync::mpsc::channel();
        let guard = RollbackGuard::new(acct, &key, Some(review.id.clone()), Some(turn.clone()), 0);
        guard.attach_recovery(turn.clone(), rec.clone());
        let handle = guard.handle();
        let handoff = SteerHandoff {
            key: key.clone(),
            prev_turn: Claim::already_sent(),
            prev_prompt_id: 1,
            new_turn: turn.clone(),
            prev_steer_recovery: None,
            recovery: rec.clone(),
            tx,
            rollback_guard: Some(guard),
        };
        let mut rem = Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned());
        rem.turn = Some(1000);
        remember_in(&hosted_path, rem).unwrap();
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                running: true,
                turn: Some(turn.clone()),
                prompt_id: Some(2),
                since: 1000,
                steer_recovery: Some((turn.clone(), rec.clone())),
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );

        let (parked_tx, parked_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        prompt::set_on_settled_before_lock_hook(
            key.clone(),
            Some(Box::new(move || {
                let _ = parked_tx.send(());
                let _ = release_rx.recv();
            })),
        );
        handle.on_reader_answer(FlightOutcome::NotDelivered);
        let ag_bg = ag.clone();
        let waiter = std::thread::spawn(move || handoff.on_settled(&ag_bg, Err(rpc::Failure::Refused(json!({ "code": -32603, "message": "refused" })))));

        // Wait until the refusal waiter has read `HandedOff` and parked BEFORE acquiring `TURN_SYNC`.
        parked_rx.recv_timeout(Duration::from_secs(5)).expect("waiter parked before TURN_SYNC");

        // Fallback runs under `TURN_SYNC`, consumes `prev_outcome`, restores the automated review,
        // and sets `FallbackSettled`.
        let sync = lock_turn_sync();
        persist_timed_out_rollbacks(&sync, |n| n == acct);
        drop(sync);
        assert_eq!(state().sessions[&key].queue.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![review.id.as_str()]);

        // Release the parked waiter: it must recheck `FallbackSettled` under `TURN_SYNC` and
        // return `None` instead of falling through to `Some(Err(...))`.
        let _ = release_tx.send(());
        let late = waiter.join().unwrap();
        assert!(late.is_none(), "waiter parked between initial state read and TURN_SYNC must return None after FallbackSettled");
        assert_eq!(state().sessions[&key].queue.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![review.id.as_str()], "restored automated review must stay queued");
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn idle_prompt_required_carries_across_exec_and_dispatches_automated_prompt_once() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-idle-prompt-required-exec-dispatch";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Claude, acct, "s1");
        let orig_turn = Claim::already_sent();
        let review = queue::make_as(crate::send::by_codealong("Automated Send now on already-ended turn"), Some(QueueAuthor::Codealong));

        // Original turn already ended cleanly: `hosted.json` has `turn: None` and `!h.running`.
        let mut rem = Remembered::new(Harness::Claude, acct.into(), "s1".into(), dir.to_string_lossy().into_owned());
        rem.turn = None;
        remember_in(&hosted_path, rem).unwrap();
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: false,
                running: false,
                turn: None,
                steering: Some(SteerClaim::written(review.clone(), Vec::new(), Vec::new())),
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );

        let guard = RollbackGuard::new(acct, &key, Some(review.id.clone()), Some(orig_turn), 0);
        guard.handle().on_reader_answer(FlightOutcome::PromptRequired);
        let sync = lock_turn_sync();
        persist_timed_out_rollbacks(&sync, |n| n == acct);
        drop(sync);
        drop(guard);

        // Even though `hosted.json` write succeeded, `UNFLUSHED_QUEUES` must carry the idle
        // priority dispatch across `exec` because `hosted.json` has `turn: None`.
        let carried = super::super::remember::snapshot_unflushed_queues(|n| n == acct);
        assert_eq!(carried.len(), 1);
        assert!(carried[0].dispatch_idle_priority, "idle PromptRequired must carry dispatch_idle_priority across exec");
        let wire = serde_json::to_string(&carried).unwrap();
        let round_tripped: Vec<super::super::handover::HandedRecoveredQueue> = serde_json::from_str(&wire).unwrap();

        // Cold recovery from `hosted.json` alone drops automated prompts when `turn: None`.
        let cold = load_remembered_in(&hosted_path, 2000)[0].clone().into_hosted(2000);
        assert!(cold.priority_next.is_empty() && cold.queue.is_empty(), "Remembered::into_hosted drops idle automated prompts");
        assert!(cold.returned.is_empty());

        // Replacement server loads cold row, attaches replacement adapter, and applies carried
        // recovered queues: must dispatch the automated prompt ONCE.
        let log = dir.join("dispatched.log");
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/prompt"'*) printf '%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            log.display(),
        );
        let ag = stand_in(acct, &script, &dir);
        state().sessions.insert(
            key.clone(),
            Hosted { loaded: true, held: true, remembered_file: Some(hosted_path.clone()), ..cold },
        );
        super::super::remember::clear_unflushed_queue(&key);
        assert_eq!(super::super::handover::take_over_recovered_queues(round_tripped), 1);

        wait_until("replacement server dispatches automated priority prompt", 5, || {
            std::fs::read_to_string(&log).is_ok_and(|s| s.contains("Automated Send now on already-ended turn"))
        });
        wait_until("dispatched turn finishes cleanly", 5, || !state().sessions[&key].running);
        let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
        assert_eq!(lines.len(), 1, "carried idle priority prompt must dispatch exactly once");
        assert!(super::super::remember::snapshot_unflushed_queues(|n| n == acct).is_empty(), "consumed idle dispatch must not re-carry");
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn queued_prompt_steer_with_live_claim_and_parked_prev_turn_restores_prev_turn_and_recovery() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-queued-prompt-steer-live-claim-prev";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, "while IFS= read -r _; do :; done", &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        let mut rem = Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned());
        rem.turn = Some(1000);
        remember_in(&hosted_path, rem).unwrap();

        let prev_turn = Claim::already_sent();
        let parked_a = queue::make_as("Parked steer A".into(), Some(QueueAuthor::User));
        let rec_a = Arc::new(Mutex::new(HandoffRecovery {
            state: HandoffState::HandedOff,
            queued: Some((parked_a.clone(), Vec::new(), Vec::new())),
            steer_id: Some(parked_a.id.clone()),
            prev_outcome: Some(prompt::SettledOutcome::Ok(json!({ "stopReason": "end_turn" }))),
            ..Default::default()
        }));
        let queued_b = queue::make_as("Queued prompt steer B".into(), Some(QueueAuthor::User));
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                running: true,
                turn: Some(prev_turn.clone()),
                prompt_id: Some(11),
                since: 1000,
                queue: vec![queued_b.clone()],
                steer_recovery: Some((prev_turn.clone(), rec_a.clone())),
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );

        // Claim queued prompt steer B: has BOTH live `h.steering` AND attached `HandoffRecovery`!
        let prep_b = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            let prep = prep_prompt_steer(h, ag.lease()).unwrap();
            let msg = h.queue.remove(0);
            prep.recovery.lock().unwrap().steer_id = Some(msg.id.clone());
            h.steering = Some(SteerClaim::written(msg, Vec::new(), Vec::new()));
            prep
        };
        let guard_b = RollbackGuard::new(acct, &key, Some(queued_b.id.clone()), Some(prev_turn.clone()), 0);
        guard_b.attach_recovery(prep_b.new_turn.clone(), prep_b.recovery.clone());
        guard_b.handle().on_reader_answer(FlightOutcome::NotDelivered);

        let sync = lock_turn_sync();
        persist_timed_out_rollbacks(&sync, |n| n == acct);
        drop(sync);
        drop(guard_b);

        {
            let st = state();
            let h = &st.sessions[&key];
            assert!(h.turn.as_ref().is_some_and(|t| t.is(&prev_turn)), "queued prompt steer refusal must restore previous pending turn ownership");
            assert_eq!(h.prompt_id, Some(11));
            assert!(h.superseded.is_none());
            assert!(h.steering.is_none());
            assert!(h.steer_recovery.as_ref().is_some_and(|(c, r)| c.is(&prev_turn) && Arc::ptr_eq(r, &rec_a)), "parked prev_recovery must be restored");
            assert_eq!(h.queue.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![queued_b.id.as_str()]);
            assert_eq!(prep_b.recovery.lock().unwrap().state, HandoffState::FallbackSettled);
        }

        // Second scenario: live queued prompt steer when the previous turn ALREADY failed
        // (`prev_settled: max_tokens`): rejected queued prompt must NOT return to runnable queue.
        let queued_c = queue::make_as("Queued prompt steer C after failure".into(), Some(QueueAuthor::User));
        let prep_c = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            h.queue = vec![queued_c.clone()];
            let prep = prep_prompt_steer(h, ag.lease()).unwrap();
            let msg = h.queue.remove(0);
            prep.recovery.lock().unwrap().steer_id = Some(msg.id.clone());
            h.steering = Some(SteerClaim::written(msg, Vec::new(), Vec::new()));
            notify_superseded(h, &prev_turn, Some(11), Ok(json!({ "stopReason": "max_tokens" })));
            prep
        };
        let guard_c = RollbackGuard::new(acct, &key, Some(queued_c.id.clone()), Some(prev_turn.clone()), 0);
        guard_c.attach_recovery(prep_c.new_turn.clone(), prep_c.recovery.clone());
        guard_c.handle().on_reader_answer(FlightOutcome::NotDelivered);
        let sync = lock_turn_sync();
        persist_timed_out_rollbacks(&sync, |n| n == acct);
        drop(sync);
        drop(guard_c);

        {
            let st = state();
            let h = &st.sessions[&key];
            assert!(!h.running, "failed previous turn must end on queued prompt steer refusal");
            assert!(h.queue.is_empty(), "rejected queued prompt must not return to runnable queue after max_tokens");
            assert!(h.returned.iter().any(|m| m.id == queued_c.id), "rejected user prompt must move to returned");
        }
        let saved: Vec<Remembered> = store::read_or_default(&hosted_path);
        assert_eq!(saved[0].turn, None);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn direct_prompt_steer_refused_with_unconsumed_prev_settled_max_tokens_applies_failed_turn_policy() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-direct-prompt-steer-prev-settled-max-tokens";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, "while IFS= read -r _; do :; done", &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        let mut rem = Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned());
        rem.turn = Some(1000);
        remember_in(&hosted_path, rem).unwrap();

        let prev_turn = Claim::already_sent();
        let queued_followup = queue::make_as("Queued follow-up".into(), Some(QueueAuthor::User));
        let direct_msg = queue::make_as("Direct Send now".into(), Some(QueueAuthor::User));
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                running: true,
                turn: Some(prev_turn.clone()),
                prompt_id: Some(7),
                since: 1000,
                queue: vec![queued_followup.clone()],
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );

        // Prep direct prompt steer, then `notify_superseded` fires with `max_tokens` while
        // handshake is still `Pending` (removing `h.superseded` and storing `rec.prev_settled`).
        let prep = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            let p = prep_prompt_steer_direct(h, ag.lease(), direct_msg.clone()).unwrap();
            notify_superseded(h, &prev_turn, Some(7), Ok(json!({ "stopReason": "max_tokens" })));
            assert!(h.superseded.is_none());
            p
        };
        let guard = RollbackGuard::new(acct, &key, None, Some(prev_turn), 0);
        guard.attach_recovery(prep.new_turn.clone(), prep.recovery.clone());
        guard.handle().on_reader_answer(FlightOutcome::NotDelivered);

        let sync = lock_turn_sync();
        persist_timed_out_rollbacks(&sync, |n| n == acct);
        drop(sync);
        drop(guard);

        {
            let st = state();
            let h = &st.sessions[&key];
            assert!(!h.running, "unconsumed prev_settled max_tokens must end the turn");
            assert_eq!(h.error.as_deref(), Some("The reply ran out of room."));
            assert!(h.queue.is_empty(), "queued follow-up must not remain runnable after max_tokens");
            let returned_texts: Vec<&str> = h.returned.iter().map(|m| m.text.as_str()).collect();
            assert_eq!(returned_texts, vec!["Queued follow-up", "Direct Send now"]);
        }
        let saved: Vec<Remembered> = store::read_or_default(&hosted_path);
        assert_eq!(saved[0].turn, None, "turn marker must clear on disk");
        assert!(saved[0].queue.is_empty());
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn handed_running_session_with_failed_empty_cleanup_write_flushes_disk_returned_on_take_over() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-handed-live-dirty-empty-flush";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Claude, acct, "s1");
        let ag = stand_in(acct, "while IFS= read -r _; do :; done", &dir);
        let a = account(acct, "claude");
        let mut rem = Remembered::new(Harness::Claude, acct.into(), "s1".into(), dir.to_string_lossy().into_owned());
        let delivered_draft = queue::make_as("Already injected draft".into(), Some(QueueAuthor::User)).into_wire();
        rem.returned = vec![delivered_draft.clone()];
        remember_in(&hosted_path, rem).unwrap();

        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        send(&a, &key, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded", 5, || state().sessions[&key].prompt_id.is_some());

        // Write `delivered_draft` into `hosted.json` `returned` (modeling pre-write steering
        // persistence during the active turn), then leave in-memory `h.returned` empty and fail
        // the delivery-cleanup write. The send writes the queue once more after it notes the
        // prompt's id, both under this lock, so with it held that write is over.
        let sync = lock_turn_sync();
        let mut disk_rows: Vec<Remembered> = store::read_or_default(&hosted_path);
        disk_rows[0].returned = vec![delivered_draft.clone()];
        std::fs::write(&hosted_path, serde_json::to_vec(&disk_rows).unwrap()).unwrap();
        drop(sync);
        super::super::remember::set_write_queue_hook(hosted_path.clone(), Some(Box::new(|| Some(Err(anyhow!("disk full on cleanup"))))));
        assert!(super::super::remember::try_note_queue(&key).is_err());
        assert!(super::super::remember::has_unflushed_queue(&key));
        let before: Vec<Remembered> = store::read_or_default(&hosted_path);
        assert_eq!(before[0].returned.len(), 1, "stale draft still sits on disk");

        // Hand over the live running adapter: on Unix `recovered` excludes the live session while
        // `HandedSession.queue_dirty` carries the flush obligation across `exec`; on Windows (no
        // pipe handover) `handed` is empty and `recovered` carries the authoritative empty lists.
        let (handed, recovered) = super::super::handover::hand_over_with(|n| n == acct);
        super::super::remember::set_write_queue_hook(hosted_path.clone(), None);
        super::super::remember::clear_unflushed_queue(&key);
        if crate::os::procs::supports_pipe_handover() {
            assert_eq!(handed.len(), 1);
            assert!(recovered.is_empty());

            // Part A (failed reattachment): cold row still holds `delivered_draft` in `returned`,
            // and `Handed` loses its pipe fds (`stdin_fd = -1, stdout_fd = -1`). `restore_unreused_sessions`
            // must treat `queue_dirty == true` as authoritative and clear `hosted.json` instead of
            // merging the stale cold `returned` list back in.
            let mut failed_reattach: super::super::handover::Handed = serde_json::from_str(&serde_json::to_string(&handed[0]).unwrap()).unwrap();
            failed_reattach.stdin_fd = -1;
            failed_reattach.stdout_fd = -1;
            failed_reattach.pid = 0;
            let cold = load_remembered_in(&hosted_path, 2000)[0].clone().into_hosted(2000);
            assert_eq!(cold.returned.len(), 1);
            state().sessions.insert(key.clone(), Hosted { remembered_file: Some(hosted_path.clone()), ..cold });
            assert_eq!(super::super::handover::take_over(vec![failed_reattach]), 0);
            assert!(state().sessions[&key].returned.is_empty(), "failed reattachment with queue_dirty must not re-merge stale cold returned draft");
            let after_fail: Vec<Remembered> = store::read_or_default(&hosted_path);
            assert!(after_fail[0].returned.is_empty(), "failed reattachment with queue_dirty must clear stale disk returned draft");

            // Part B (successful live reattachment): restore stale disk draft and verify live
            // `take_over` ALSO forces a checked write of the authoritative empty lists.
            let mut disk_rows: Vec<Remembered> = store::read_or_default(&hosted_path);
            disk_rows[0].returned = vec![delivered_draft.clone()];
            std::fs::write(&hosted_path, serde_json::to_vec(&disk_rows).unwrap()).unwrap();
            state().sessions.remove(&key);
            assert_eq!(super::super::handover::take_over(handed), 1);
            let after: Vec<Remembered> = store::read_or_default(&hosted_path);
            assert!(after[0].returned.is_empty(), "take_over must flush dirty empty lists so cold start does not re-offer delivered draft");
        } else {
            assert!(handed.is_empty());
            assert_eq!(recovered.len(), 1);
            let cold = load_remembered_in(&hosted_path, 2000)[0].clone().into_hosted(2000);
            state().sessions.insert(key.clone(), Hosted { remembered_file: Some(hosted_path.clone()), ..cold });
            assert_eq!(super::super::handover::take_over_recovered_queues(recovered), 1);
            let after: Vec<Remembered> = store::read_or_default(&hosted_path);
            assert!(after[0].returned.is_empty(), "Windows skipped-adapter recovery must clear stale disk returned draft");
        }
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn failed_restore_active_write_carries_turn_mark_across_handover_and_restores_original_cut() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-failed-restore-active-handover";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Claude, acct, "s1");

        // Disk holds the newer failed Carry-on attempt's active turn (`2000`), while in memory
        // zero-byte recovery restored `cut_off = Some(1000)`.
        let mut rem = Remembered::new(Harness::Claude, acct.into(), "s1".into(), dir.to_string_lossy().into_owned());
        rem.turn = Some(2000);
        remember_in(&hosted_path, rem).unwrap();
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                running: false,
                cut_off: Some(1000),
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );

        // Fail the `RestoreActive { expected: 2000, restore: 1000 }` write.
        super::super::remember::set_write_queue_hook(hosted_path.clone(), Some(Box::new(|| Some(Err(anyhow!("disk full on restore"))))));
        {
            let sync = lock_turn_sync();
            let _ = try_note_queue_and_turn_locked(&sync, &key, Some((2000, TurnMark::RestoreActive { expected: 2000, restore: 1000 })));
        }
        let carried = super::super::remember::snapshot_unflushed_queues(|n| n == acct);
        assert_eq!(carried.len(), 1);
        assert_eq!(carried[0].pending_turn_mark, Some((2000, TurnMark::RestoreActive { expected: 2000, restore: 1000 })));
        let wire = serde_json::to_string(&carried).unwrap();
        let round_tripped: Vec<super::super::handover::HandedRecoveredQueue> = serde_json::from_str(&wire).unwrap();

        // Simulate cold reload on the replacement server with repaired disk: disk still says `2000`.
        super::super::remember::set_write_queue_hook(hosted_path.clone(), None);
        super::super::remember::clear_unflushed_queue(&key);
        let stale = load_remembered_in(&hosted_path, 3000)[0].clone().into_hosted(3000);
        assert_eq!(stale.cut_off, Some(2000));
        state().sessions.insert(key.clone(), Hosted { remembered_file: Some(hosted_path.clone()), ..stale });

        assert_eq!(super::super::handover::take_over_recovered_queues(round_tripped), 1);
        assert_eq!(state().sessions[&key].cut_off, Some(1000), "takeover must restore original cut identity in memory");
        let after: Vec<Remembered> = store::read_or_default(&hosted_path);
        assert_eq!(after[0].turn, Some(1000), "takeover must retry TurnMark::RestoreActive on disk");
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn release_clears_unflushed_queue_so_handover_does_not_recreate_released_session() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-release-clears-unflushed-queue";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Claude, acct, "s1");

        remember_in(&hosted_path, Remembered::new(Harness::Claude, acct.into(), "s1".into(), dir.to_string_lossy().into_owned())).unwrap();
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                running: false,
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );

        // Fail an empty delivery-cleanup write so `UNFLUSHED_QUEUES` records an empty snapshot.
        super::super::remember::set_write_queue_hook(hosted_path.clone(), Some(Box::new(|| Some(Err(anyhow!("disk full"))))));
        assert!(super::super::remember::try_note_queue(&key).is_err());
        assert!(super::super::remember::has_unflushed_queue(&key));

        // Storage recovers and the user releases the session: must clear `UNFLUSHED_QUEUES` too.
        super::super::remember::set_write_queue_hook(hosted_path.clone(), None);
        assert!(super::super::release::release(&key, Harness::Claude).unwrap());
        assert!(!super::super::remember::has_unflushed_queue(&key), "release must clear UNFLUSHED_QUEUES");

        let (_handed, recovered) = super::super::handover::hand_over_with(|n| n == acct);
        assert!(recovered.is_empty(), "handover must not carry or recreate a released session");
        assert!(!state().sessions.contains_key(&key));
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn deferred_idle_dispatch_waits_for_init_resumes_cold_sibling_and_preserves_lookup_failure() {
        let acct = "test-deferred-idle-dispatch-init-resume-lookup";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key1 = key_of(Harness::Claude, acct, "s1");
        let key2 = key_of(Harness::Claude, acct, "s2");
        let key3 = key_of(Harness::Claude, acct, "s3");

        let mut rem1 = Remembered::new(Harness::Claude, acct.into(), "s1".into(), dir.to_string_lossy().into_owned());
        rem1.turn = None;
        let mut rem2 = Remembered::new(Harness::Claude, acct.into(), "s2".into(), dir.to_string_lossy().into_owned());
        rem2.turn = None;
        let mut rem3 = Remembered::new(Harness::Claude, acct.into(), "s3".into(), dir.to_string_lossy().into_owned());
        rem3.turn = None;
        remember_in(&hosted_path, rem1).unwrap();
        remember_in(&hosted_path, rem2).unwrap();
        remember_in(&hosted_path, rem3).unwrap();

        let p1 = queue::make_as(crate::send::by_codealong("Prompt for loaded s1"), Some(QueueAuthor::Codealong));
        let p2 = queue::make_as(crate::send::by_codealong("Prompt for cold sibling s2"), Some(QueueAuthor::Codealong));
        let p3 = queue::make_as(crate::send::by_codealong("Prompt with broken config"), Some(QueueAuthor::Codealong));
        let mk_carried = |key: &str, id: &str, msg: &HeldPrompt| super::super::handover::HandedRecoveredQueue {
            key: key.to_string(),
            account: acct.into(),
            id: id.into(),
            cwd: dir.to_string_lossy().into_owned(),
            queue: vec![msg.clone()],
            priority_next: Vec::new(),
            priority_next_ids: vec![msg.id.clone()],
            returned: Vec::new(),
            clear_turn_began: None,
            pending_turn_mark: None,
            dispatch_idle_priority: true,
            pending_model: None,
            pending_effort: None,
            ..Default::default()
        };

        // Part A (startup before `acp::init` — neither `NOTIFY` nor loaded adapter present):
        // `take_over_recovered_queues_with(..., false)` must defer dispatch into `PENDING_IDLE_DISPATCH`.
        let cold1 = load_remembered_in(&hosted_path, 2000).into_iter().find(|r| r.id == "s1").unwrap().into_hosted(2000);
        let cold2 = load_remembered_in(&hosted_path, 2000).into_iter().find(|r| r.id == "s2").unwrap().into_hosted(2000);
        state().sessions.insert(key1.clone(), Hosted { loaded: true, held: true, remembered_file: Some(hosted_path.clone()), ..cold1 });
        state().sessions.insert(key2.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold2 });
        assert_eq!(
            super::super::handover::take_over_recovered_queues_with(vec![mk_carried(&key1, "s1", &p1), mk_carried(&key2, "s2", &p2)], false),
            2
        );
        let pending_keys = super::super::handover::pending_idle_dispatch_keys(|a| a == acct);
        assert_eq!(pending_keys.len(), 2, "dispatches must defer until acp::init installs NOTIFY");

        // Part B (two sessions sharing one alive adapter — s1 loaded, s2 cold/unloaded):
        // Simulate `acp::init` installing `NOTIFY` and flushing deferred dispatches. s2 MUST call
        // `session/resume` before `session/prompt` even though the account's adapter is already alive!
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let log = dir.join("rpc.log");
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) printf 'RESUME:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{}}}}";; *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            log.display(),
            log.display(),
        );
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let a_cfg = account(acct, "claude");
        let a_cfg_bg = a_cfg.clone();
        assert_eq!(
            super::super::handover::flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_cfg_bg.clone())),
            2
        );
        wait_until("both recovered sessions dispatched and finished", 5, || {
            std::fs::read_to_string(&log).is_ok_and(|s| s.contains("Prompt for loaded s1") && s.contains("Prompt for cold sibling s2"))
                && !state().sessions[&key1].running
                && !state().sessions[&key2].running
        });
        let events: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
        let s2_resume_idx = events.iter().position(|l| l.starts_with("RESUME:") && l.contains("\"sessionId\":\"s2\""));
        let s2_prompt_idx = events.iter().position(|l| l.starts_with("PROMPT:") && l.contains("Prompt for cold sibling s2"));
        assert!(s2_resume_idx.is_some(), "cold sibling s2 must resume before sending prompt: {events:?}");
        assert!(s2_resume_idx < s2_prompt_idx, "s2 must resume strictly before its prompt: {events:?}");
        assert_eq!(events.iter().filter(|l| l.contains("Prompt for loaded s1")).count(), 1);
        assert_eq!(events.iter().filter(|l| l.contains("Prompt for cold sibling s2")).count(), 1);

        // Part C (config lookup failure): must surface an error AND preserve the pending dispatch
        // in `UNFLUSHED_QUEUES` instead of silently dropping it.
        let cold3 = load_remembered_in(&hosted_path, 2000).into_iter().find(|r| r.id == "s3").unwrap().into_hosted(2000);
        state().sessions.insert(key3.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold3 });
        assert_eq!(super::super::handover::take_over_recovered_queues_with(vec![mk_carried(&key3, "s3", &p3)], false), 1);
        assert_eq!(
            super::super::handover::flush_deferred_idle_dispatches_with(|a| a == acct, |_, _| Err(anyhow!("config.toml parse error"))),
            1
        );
        wait_until("lookup failure surfaced error and preserved unflushed dispatch", 5, || {
            state().sessions[&key3].error.as_deref().is_some_and(|e| e.contains("config.toml parse error"))
                && super::super::remember::snapshot_unflushed_queues(|a| a == acct).iter().any(|q| q.key == key3 && q.dispatch_idle_priority)
        });
        drop(ag);
        state().sessions.remove(&key1);
        state().sessions.remove(&key2);
        super::super::remember::clear_unflushed_queue(&key1);
        super::super::remember::clear_unflushed_queue(&key2);
        cleanup(acct, &key3, &dir);
    }

    #[test]
    fn direct_steer_refusal_does_not_steal_later_queued_live_steering_claim() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-direct-refusal-does-not-steal-queued";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, "while IFS= read -r _; do :; done", &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        let mut rem = Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned());
        rem.turn = Some(1000);
        remember_in(&hosted_path, rem).unwrap();

        let turn_a = Claim::already_sent();
        let turn_b = Claim::already_sent();
        let direct_a = queue::make_as("Direct steer A".into(), Some(QueueAuthor::User));
        let queued_b = queue::make_as("Later queued steer B".into(), Some(QueueAuthor::User));
        let rec_a = Arc::new(Mutex::new(HandoffRecovery {
            state: HandoffState::HandedOff,
            direct: Some(direct_a.clone()),
            steer_id: None,
            prev_outcome: Some(prompt::SettledOutcome::Ok(json!({ "stopReason": "end_turn" }))),
            ..Default::default()
        }));
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                running: true,
                turn: Some(turn_b),
                prompt_id: Some(20),
                since: 1000,
                steering: Some(SteerClaim::written(queued_b.clone(), Vec::new(), Vec::new())),
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );

        let guard_a = RollbackGuard::new(acct, &key, None, Some(turn_a.clone()), 0);
        guard_a.attach_recovery(turn_a, rec_a);
        guard_a.handle().on_reader_answer(FlightOutcome::NotDelivered);
        let sync = lock_turn_sync();
        persist_timed_out_rollbacks(&sync, |n| n == acct);
        drop(sync);
        drop(guard_a);

        let st = state();
        let h = &st.sessions[&key];
        assert_eq!(h.steering.as_ref().map(|s| s.msg.id.as_str()), Some(queued_b.id.as_str()), "older direct refusal must not steal later queued steer's live h.steering");
        assert!(h.queue.is_empty(), "later queued steer B must not be moved into h.queue");
        assert_eq!(h.returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["Direct steer A"], "older direct draft A must be recovered into returned");
        drop(st);
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn restore_active_does_not_revive_cut_over_newer_paused_turn_in_memory_or_disk() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-restore-active-respects-newer-stop";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Claude, acct, "s1");

        // Cold row holds a newer Stop (`paused_turn = 3000, paused_at = 3000`, `turn = None`).
        let mut rem = Remembered::new(Harness::Claude, acct.into(), "s1".into(), dir.to_string_lossy().into_owned());
        rem.paused_turn = Some(3000);
        rem.paused_at = Some(3000);
        remember_in(&hosted_path, rem).unwrap();

        let cold = load_remembered_in(&hosted_path, 3100)[0].clone().into_hosted(3100);
        assert_eq!(cold.cut_off, None);
        assert_eq!(cold.note_seq, 3000);
        assert_eq!(cold.not_cut_off, Some(3000));
        state().sessions.insert(key.clone(), Hosted { remembered_file: Some(hosted_path.clone()), ..cold });

        // Older carried `RestoreActive { expected: 2000, restore: 1000 }` must NOT revive cut_off
        // in memory OR on disk because `paused_turn = 3000 > expected = 2000`.
        let carried = super::super::handover::HandedRecoveredQueue {
            key: key.clone(),
            account: acct.into(),
            id: "s1".into(),
            cwd: dir.to_string_lossy().into_owned(),
            queue: Vec::new(),
            priority_next: Vec::new(),
            priority_next_ids: Vec::new(),
            returned: Vec::new(),
            clear_turn_began: None,
            pending_turn_mark: Some((2000, TurnMark::RestoreActive { expected: 2000, restore: 1000 })),
            dispatch_idle_priority: false,
            pending_model: None,
            pending_effort: None,
            ..Default::default()
        };
        assert_eq!(super::super::handover::take_over_recovered_queues(vec![carried]), 1);
        {
            let st = state();
            let h = &st.sessions[&key];
            assert_eq!(h.cut_off, None, "in-memory state must keep newer Stop instead of reviving cut_off");
            assert_eq!(h.not_cut_off, Some(3000));
        }
        let after: Vec<Remembered> = store::read_or_default(&hosted_path);
        assert_eq!(after[0].turn, None, "disk row must keep newer Stop");
        assert_eq!(after[0].paused_turn, Some(3000));
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn refused_replacement_with_clean_prev_settled_finishes_turn_and_clears_active_marker() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-refused-replacement-clean-prev-settled";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, "while IFS= read -r _; do :; done", &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        let mut rem = Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned());
        rem.turn = Some(1000);
        remember_in(&hosted_path, rem).unwrap();

        let prev_turn = Claim::already_sent();
        let direct_msg = queue::make_as("Direct Send now on clean prev".into(), Some(QueueAuthor::User));
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                running: true,
                turn: Some(prev_turn.clone()),
                prompt_id: Some(7),
                since: 1000,
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );

        let prep = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            let p = prep_prompt_steer_direct(h, ag.lease(), direct_msg.clone()).unwrap();
            notify_superseded(h, &prev_turn, Some(7), Ok(json!({ "stopReason": "end_turn" })));
            p
        };
        let guard = RollbackGuard::new(acct, &key, None, Some(prev_turn), 0);
        guard.attach_recovery(prep.new_turn.clone(), prep.recovery.clone());
        guard.handle().on_reader_answer(FlightOutcome::NotDelivered);
        let sync = lock_turn_sync();
        persist_timed_out_rollbacks(&sync, |n| n == acct);
        drop(sync);
        drop(guard);

        {
            let st = state();
            let h = &st.sessions[&key];
            assert!(!h.running, "known clean predecessor must finish the turn on fallback");
            assert!(h.turn.is_none());
            assert_eq!(h.returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["Direct Send now on clean prev"]);
        }
        let after: Vec<Remembered> = store::read_or_default(&hosted_path);
        assert_eq!(after[0].turn, None, "clean predecessor must clear active turn marker so restart does not offer Carry on");
        let cold = load_remembered_in(&hosted_path, 2000)[0].clone().into_hosted(2000);
        assert_eq!(cold.cut_off, None);
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn delivered_clean_end_turn_carries_user_and_automated_followups_across_exec_and_runs_once() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-delivered-clean-carries-followups";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");
        let turn = Claim::already_sent();
        let steered = queue::make_as("Delivered steer".into(), Some(QueueAuthor::User));
        let user_followup = queue::make_as("User follow-up".into(), Some(QueueAuthor::User));
        let auto_followup = queue::make_as(crate::send::by_codealong("Automated follow-up"), Some(QueueAuthor::Codealong));
        let rec = Arc::new(Mutex::new(HandoffRecovery {
            state: HandoffState::HandedOff,
            queued: Some((steered.clone(), Vec::new(), Vec::new())),
            steer_id: Some(steered.id.clone()),
            prev_outcome: Some(prompt::SettledOutcome::Ok(json!({ "stopReason": "end_turn" }))),
            ..Default::default()
        }));
        let mut rem = Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned());
        rem.turn = Some(1000);
        rem.queue = vec![user_followup.clone(), auto_followup.clone()];
        remember_in(&hosted_path, rem).unwrap();
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: false,
                running: true,
                turn: Some(turn.clone()),
                prompt_id: Some(2),
                since: 1000,
                queue: vec![user_followup.clone(), auto_followup.clone()],
                steer_recovery: Some((turn.clone(), rec.clone())),
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );

        let guard = RollbackGuard::new(acct, &key, Some(steered.id.clone()), Some(turn.clone()), 0);
        guard.attach_recovery(turn, rec);
        guard.handle().on_reader_answer(FlightOutcome::Delivered(Some(json!({ "stopReason": "end_turn" }))));
        let sync = lock_turn_sync();
        persist_timed_out_rollbacks(&sync, |n| n == acct);
        drop(sync);
        drop(guard);

        let disk_after_finish: Vec<Remembered> = store::read_or_default(&hosted_path);
        assert_eq!(disk_after_finish[0].turn, None, "clean end_turn must clear active turn marker");
        let carried = super::super::remember::snapshot_unflushed_queues(|a| a == acct);
        assert_eq!(carried.len(), 1);
        assert!(carried[0].dispatch_idle_priority, "clean end_turn with follow-ups must carry idle dispatch across exec");
        let round_tripped: Vec<super::super::handover::HandedRecoveredQueue> = serde_json::from_str(&serde_json::to_string(&carried).unwrap()).unwrap();

        // Cold recovery alone moves user_followup to `returned` and drops auto_followup.
        let cold = load_remembered_in(&hosted_path, 2000)[0].clone().into_hosted(2000);
        assert!(cold.queue.is_empty());
        assert_eq!(cold.returned.len(), 1);

        // Replacement server runs carried follow-ups ONCE via load-aware path after `acp::init`.
        let log = dir.join("followups.log");
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{}}}}";; *'"method":"session/prompt"'*) printf '%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            log.display(),
        );
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold });
        super::super::remember::clear_unflushed_queue(&key);
        assert_eq!(super::super::handover::take_over_recovered_queues_with(round_tripped, false), 1);
        let a_cfg = account(acct, "antigravity");
        assert_eq!(super::super::handover::flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_cfg.clone())), 1);

        wait_until("both user and automated follow-ups ran once", 5, || {
            std::fs::read_to_string(&log).is_ok_and(|s| s.contains("User follow-up") && s.contains("Automated follow-up")) && !state().sessions[&key].running
        });
        let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
        assert_eq!(lines.len(), 2, "both user and automated follow-ups must run exactly once: {lines:?}");
        assert!(lines[0].contains("User follow-up"));
        assert!(lines[1].contains("Automated follow-up"));
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn same_drain_superseded_max_tokens_and_successor_refusal_applies_failed_turn_policy() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-same-drain-a-max-tokens-b-refused";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, "while IFS= read -r _; do :; done", &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        let mut rem = Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned());
        rem.turn = Some(1000);
        remember_in(&hosted_path, rem).unwrap();

        let turn_a = Claim::already_sent();
        let prompt_a = queue::make_as("Steer A".into(), Some(QueueAuthor::User));
        let prompt_b = queue::make_as("Steer B".into(), Some(QueueAuthor::User));
        let auto_c = queue::make_as(crate::send::by_codealong("Auto follow-up C"), Some(QueueAuthor::Codealong));
        let rec_a = Arc::new(Mutex::new(HandoffRecovery {
            state: HandoffState::HandedOff,
            queued: Some((prompt_a.clone(), Vec::new(), Vec::new())),
            steer_id: Some(prompt_a.id.clone()),
            prev_outcome: Some(prompt::SettledOutcome::Ok(json!({ "stopReason": "end_turn" }))),
            ..Default::default()
        }));
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                running: true,
                turn: Some(turn_a.clone()),
                prompt_id: Some(11),
                since: 1000,
                queue: vec![prompt_b.clone(), auto_c.clone()],
                steer_recovery: Some((turn_a.clone(), rec_a.clone())),
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );

        // Steer B supersedes A while A is still pending.
        let prep_b = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            let prep = prep_prompt_steer(h, ag.lease()).unwrap();
            let msg = h.queue.remove(0);
            prep.recovery.lock().unwrap().steer_id = Some(msg.id.clone());
            h.steering = Some(SteerClaim::written(msg, Vec::new(), Vec::new()));
            prep
        };

        // BOTH A's `max_tokens` reply AND B's refusal arrive in the SAME drain (A registered first).
        let guard_a = RollbackGuard::new(acct, &key, Some(prompt_a.id.clone()), Some(turn_a.clone()), 0);
        guard_a.attach_recovery(turn_a, rec_a);
        guard_a.handle().on_reader_answer(FlightOutcome::Delivered(Some(json!({ "stopReason": "max_tokens" }))));

        let guard_b = RollbackGuard::new(acct, &key, Some(prompt_b.id.clone()), Some(prep_b.prev_turn.clone()), 0);
        guard_b.attach_recovery(prep_b.new_turn.clone(), prep_b.recovery.clone());
        guard_b.handle().on_reader_answer(FlightOutcome::NotDelivered);

        let sync = lock_turn_sync();
        persist_timed_out_rollbacks(&sync, |n| n == acct);
        drop(sync);
        drop(guard_a);
        drop(guard_b);

        {
            let st = state();
            let h = &st.sessions[&key];
            assert!(!h.running, "A's max_tokens forwarded to B must end the turn instead of restoring A as pending");
            assert!(h.turn.is_none());
            assert!(h.queue.is_empty(), "failed-turn follow-ups must not remain runnable");
            assert!(h.error.as_deref().is_some_and(|e| e.starts_with("The reply ran out of room.")), "unexpected error: {:?}", h.error);
            assert_eq!(h.returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["Steer B"]);
        }
        let after: Vec<Remembered> = store::read_or_default(&hosted_path);
        assert_eq!(after[0].turn, None, "turn marker must clear on disk");
        assert!(after[0].queue.is_empty());
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    fn agy_gated_prompt_switch_script(prompt_gate: &Path, stop_reason: &str, saw_switch: &Path, release_switch: &Path) -> String {
        format!(
            r#"
parent=$$
while IFS= read -r line; do
    printf '%s\n' "$line" >> "$1"
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/set_config_option"'*)
            : > '{saw_switch}'
            while [ ! -f '{release_switch}' ]; do sleep 0.02; done
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{}}}}"
            ;;
        *'"method":"session/prompt"'*)
            (
                while [ ! -f '{prompt_gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
                if [ -f '{prompt_gate}' ]; then
                    echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"{stop_reason}\"}}}}"
                fi
            ) &
            ;;
    esac
done
"#,
            prompt_gate = prompt_gate.display(),
            stop_reason = stop_reason,
            saw_switch = saw_switch.display(),
            release_switch = release_switch.display(),
        )
    }

    #[test]
    fn late_queued_switch_after_failed_turn_still_checkpoints_before_model_rpc() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-late-switch-checkpoints-failed-turn";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let refusal_gate = dir.join("refusal_gate");
        let saw_switch = dir.join("saw_switch");
        let release_switch = dir.join("release_switch");
        let script = agy_gated_prompt_switch_script(&refusal_gate, "refusal", &saw_switch, &release_switch);
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                options: json!([{ "id": "model", "category": "model", "currentValue": "m1", "options": [{ "value": "m1", "name": "M1" }, { "value": "m2", "name": "M2" }] }]),
                ..Default::default()
            },
        );
        let a = account(acct, "antigravity");

        send(&a, &key, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded", 10, || state().sessions[&key].prompt_id.is_some());
        let _qa = send(&a, &key, "Queued A", None).unwrap().queued.unwrap();

        // Hold `TURN_SYNC` with `pending_model == None`, then release Turn 1's refusal and wait
        // until the worker has ACTUALLY observed no pending switch on its first pass
        // (`switch_loop_idle_checks > 0`) and parked at `lock_turn_sync()`. Only THEN queue
        // `pending_model` and release `sync`: the loop re-checks, selects the switch, and MUST
        // checkpoint the failed turn BEFORE sending the model RPC.
        let sync = lock_turn_sync();
        std::fs::write(&refusal_gate, "go").unwrap();
        wait_until("worker observed no pending switch on first pass", 10, || state().sessions[&key].switch_loop_idle_checks > 0);
        state().sessions.get_mut(&key).unwrap().pending_model = Some("m2".into());
        drop(sync);

        wait_until("late model switch RPC entered", 10, || saw_switch.exists());
        let rows = load_remembered_in(&hosted_path, 5000);
        let row = rows.into_iter().find(|r| r.account == acct && r.id == "s1").expect("remembered row");
        assert_eq!(row.turn, None, "late-queued switch must still clear active turn marker before model RPC");
        assert!(row.queue.is_empty(), "late-queued switch must still drain runnable queue before model RPC: {:?}", row.queue);
        let disk_returned: Vec<&str> = row.returned.iter().map(|m| m.text.as_str()).collect();
        assert_eq!(disk_returned, vec!["Queued A"]);

        std::fs::write(&release_switch, "go").unwrap();
        wait_until("turn finishes after late switch", 10, || !state().sessions[&key].running);
        let _sync = lock_turn_sync();
        drop(_sync);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn second_write_failure_and_adapter_exit_during_switch_retain_and_retry_unflushed_queue() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));

        // Exercises three paths when a refused turn enters a blocked post-turn model switch:
        // - `"second-fail"`: pre-switch and turn-end writes both fail -> retains `unflushed_queue`
        //   and `UNFLUSHED_QUEUES` until a subsequent checked atomic write succeeds.
        // - `"exit-after-fail"`: pre-switch write fails, then adapter exits during switch ->
        //   `stopped()` -> `let_go()` retries the flush atomically and keeps `cut_off == None`.
        // - `"exit-after-ok"`: pre-switch write SUCCEEDS (`UNFLUSHED_QUEUES` empty), then `let_go`
        //   runs while switch is still blocked -> live settled claim keeps `cut_off == None`!
        for mode in ["second-fail", "exit-after-fail", "exit-after-ok"] {
            let acct = format!("test-agy-unflushed-retry-{mode}");
            let dir = store::test_dir(&acct);
            let hosted_path = dir.join("hosted.json");
            let unwritable_path = dir.join("missing-parent").join("hosted.json");
            let blocker = dir.join("missing-parent");
            std::fs::write(&blocker, "file-not-dir").unwrap();
            let refusal_gate = dir.join("refusal_gate");
            let saw_switch = dir.join("saw_switch");
            let release_switch = dir.join("release_switch");
            let script = agy_gated_prompt_switch_script(&refusal_gate, "refusal", &saw_switch, &release_switch);
            let key = key_of(Harness::Antigravity, &acct, "s1");
            let ag = stand_in(&acct, &script, &dir);
            *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
            state().sessions.insert(
                key.clone(),
                Hosted {
                    account: acct.clone(),
                    id: "s1".into(),
                    cwd: dir.to_string_lossy().into_owned(),
                    loaded: true,
                    remembered: true,
                    remembered_file: Some(hosted_path.clone()),
                    options: json!([{ "id": "model", "category": "model", "currentValue": "m1", "options": [{ "value": "m1", "name": "M1" }, { "value": "m2", "name": "M2" }] }]),
                    ..Default::default()
                },
            );
            let a = account(&acct, "antigravity");

            send(&a, &key, "turn 1", None).unwrap();
            wait_until("turn 1 prompt_id recorded", 10, || state().sessions[&key].prompt_id.is_some());
            let _qa = send(&a, &key, "Queued A", None).unwrap().queued.unwrap();
            let _qb = send(&a, &key, "Queued B", None).unwrap().queued.unwrap();

            {
                let mut st = state();
                let h = st.sessions.get_mut(&key).unwrap();
                h.pending_model = Some("m2".into());
                if mode != "exit-after-ok" {
                    h.remembered_file = Some(unwritable_path);
                }
            }
            std::fs::write(&refusal_gate, "go").unwrap();
            wait_until("pending model switch entered", 10, || saw_switch.exists());
            assert!(state().sessions[&key].queue.is_empty());

            if mode == "exit-after-ok" {
                // Pre-switch checkpoint succeeded, so `UNFLUSHED_QUEUES` is empty. Force `let_go`
                // directly while the switch RPC is still blocked so `let_go` deterministically
                // runs BEFORE the switch waiter finishes.
                assert!(!state().sessions[&key].unflushed_queue);
                assert!(!super::super::remember::has_unflushed_queue(&key));
                let changed = {
                    let mut st = state();
                    super::super::let_go(&mut st, &acct)
                };
                super::super::remember::persist_let_go(changed);
                let st = state();
                let h = &st.sessions[&key];
                assert_eq!(h.cut_off, None, "settled turn exiting via let_go after successful checkpoint must not set cut_off");
                assert!(h.not_cut_off.is_some(), "settled turn exiting via let_go must record not_cut_off");
                drop(st);
                let rows = load_remembered_in(&hosted_path, 5000);
                let row = rows.into_iter().find(|r| r.account == acct && r.id == "s1").expect("remembered row");
                assert_eq!(row.turn, None);
                assert!(row.queue.is_empty());
                let disk_returned: Vec<&str> = row.returned.iter().map(|m| m.text.as_str()).collect();
                assert_eq!(disk_returned, vec!["Queued A", "Queued B"]);
                std::fs::write(&release_switch, "go").unwrap();
            } else if mode == "exit-after-fail" {
                assert!(state().sessions[&key].unflushed_queue);
                state().sessions.get_mut(&key).unwrap().remembered_file = Some(hosted_path.clone());
                ag.client.abort();
                wait_until("adapter exit finishes session and flushes queue", 10, || {
                    let st = state();
                    !st.agents.contains_key(&acct) && !st.sessions[&key].running && !st.sessions[&key].unflushed_queue
                });
                let _sync = lock_turn_sync();
                let st = state();
                let h = &st.sessions[&key];
                assert!(!h.unflushed_queue, "let_go retry must clear unflushed_queue after successful save");
                assert_eq!(h.cut_off, None, "already-failed turn crashing during switch must not set cut_off");
                drop(st);
                let rows = load_remembered_in(&hosted_path, 5000);
                let row = rows.into_iter().find(|r| r.account == acct && r.id == "s1").expect("remembered row");
                assert_eq!(row.turn, None, "let_go retry must clear active turn marker on disk");
                assert!(row.queue.is_empty(), "let_go retry must clear runnable queue on disk: {:?}", row.queue);
                let disk_returned: Vec<&str> = row.returned.iter().map(|m| m.text.as_str()).collect();
                assert_eq!(disk_returned, vec!["Queued A", "Queued B"]);
                drop(_sync);
            } else {
                assert!(state().sessions[&key].unflushed_queue);
                std::fs::write(&release_switch, "go").unwrap();
                wait_until("turn finishes with second write failure", 10, || !state().sessions[&key].running);
                {
                    let _sync = lock_turn_sync();
                    assert!(state().sessions[&key].unflushed_queue, "second write failure must retain unflushed_queue");
                    let carried = super::super::remember::snapshot_unflushed_queues(|n| n == acct);
                    assert_eq!(carried.len(), 1, "second write failure must keep UNFLUSHED_QUEUES entry");
                    assert!(carried[0].clear_turn_began.is_some(), "UNFLUSHED_QUEUES must keep pending TurnMark::Done");
                }
                state().sessions.get_mut(&key).unwrap().remembered_file = Some(hosted_path.clone());
                note_queue(&key);
                assert!(!state().sessions[&key].unflushed_queue, "successful save must clear unflushed_queue");
                assert!(super::super::remember::snapshot_unflushed_queues(|n| n == acct).is_empty());
                let rows = load_remembered_in(&hosted_path, 5000);
                let row = rows.into_iter().find(|r| r.account == acct && r.id == "s1").expect("remembered row");
                assert_eq!(row.turn, None, "deferred flush must clear active turn marker on disk");
                assert!(row.queue.is_empty(), "deferred flush must clear runnable queue on disk: {:?}", row.queue);
                let disk_returned: Vec<&str> = row.returned.iter().map(|m| m.text.as_str()).collect();
                assert_eq!(disk_returned, vec!["Queued A", "Queued B"]);
            }
            cleanup(&acct, &key, &dir);
        }
    }

    #[test]
    fn transient_post_dispatch_write_failure_retries_on_clean_turn_end_and_let_go() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));

        for mode in ["clean-end", "let-go", "let-go-during-write"] {
            let acct = format!("test-agy-post-dispatch-retry-{mode}");
            let dir = store::test_dir(&acct);
            let hosted_path = dir.join("hosted.json");
            let prompt_gate = dir.join("prompt_gate");
            let saw_switch = dir.join("saw_switch");
            let release_switch = dir.join("release_switch");
            let script = agy_gated_prompt_switch_script(&prompt_gate, "end_turn", &saw_switch, &release_switch);
            let key = key_of(Harness::Antigravity, &acct, "s1");
            let ag = stand_in(&acct, &script, &dir);
            *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
            state().sessions.insert(
                key.clone(),
                Hosted {
                    account: acct.clone(),
                    id: "s1".into(),
                    cwd: dir.to_string_lossy().into_owned(),
                    loaded: true,
                    remembered: true,
                    remembered_file: Some(hosted_path.clone()),
                    ..Default::default()
                },
            );
            let a = account(&acct, "antigravity");

            // Let pre-dispatch writes (`prompt_id == None`) succeed, then fail the first
            // post-dispatch write (`resolve_starting_sent`'s `note_queue_locked`, where
            // `prompt_id.is_some()`). In `"let-go-during-write"` mode, gate the write in flight so
            // `ag.client.abort()` -> `stopped()` -> `let_go()` runs BEFORE the failure is recorded.
            let (in_write_tx, in_write_rx) = mpsc::channel::<()>();
            let (release_fail_tx, release_fail_rx) = mpsc::channel::<()>();
            let pause_write = mode == "let-go-during-write";
            let release_fail_rx = Arc::new(Mutex::new(Some(release_fail_rx)));
            fn arm_post_dispatch_fail(
                path: std::path::PathBuf,
                key: String,
                pause: bool,
                in_tx: mpsc::Sender<()>,
                rel_rx: Arc<Mutex<Option<mpsc::Receiver<()>>>>,
            ) {
                let p2 = path.clone();
                let k2 = key.clone();
                super::super::remember::set_write_queue_hook(
                    path,
                    Some(Box::new(move || {
                        if state().sessions.get(&k2).is_some_and(|h| h.prompt_id.is_some()) {
                            if pause {
                                let _ = in_tx.send(());
                                if let Some(rx) = rel_rx.lock().unwrap().take() {
                                    let _ = rx.recv_timeout(Duration::from_secs(10));
                                }
                            }
                            Some(Err(anyhow!("transient post-dispatch write failure")))
                        } else {
                            arm_post_dispatch_fail(p2.clone(), k2.clone(), pause, in_tx.clone(), rel_rx.clone());
                            None
                        }
                    })),
                );
            }
            arm_post_dispatch_fail(hosted_path.clone(), key.clone(), pause_write, in_write_tx, release_fail_rx);

            send(&a, &key, "Delivered prompt", None).unwrap();
            if mode == "let-go-during-write" {
                in_write_rx.recv_timeout(Duration::from_secs(10)).expect("resolve_starting_sent entered disk write");
                assert!(!super::super::remember::has_unflushed_queue(&key), "write has not failed yet when adapter exits");
                // Abort adapter while `resolve_starting_sent` still holds `TURN_SYNC`: `let_go`
                // detaches the session with both dirty indicators clear, then `persist_let_go`
                // blocks on `TURN_SYNC` until the gated write fails, rechecks, and retries!
                ag.client.abort();
                wait_until("let_go detached session while write is still paused", 10, || {
                    let st = state();
                    !st.agents.contains_key(&acct) && !st.sessions[&key].running
                });
                let _ = release_fail_tx.send(());
                wait_until("persist_let_go retried and cleared delivered prompt on disk", 10, || {
                    let _sync = lock_turn_sync();
                    !super::super::remember::has_unflushed_queue(&key) && load_remembered_in(&hosted_path, 5000)[0].returned.is_empty()
                });
            } else {
                wait_until("post-dispatch write failure recorded", 10, || {
                    state().sessions[&key].prompt_id.is_some() && super::super::remember::has_unflushed_queue(&key)
                });
                {
                    let _sync = lock_turn_sync();
                    let before = load_remembered_in(&hosted_path, 5000);
                    assert_eq!(
                        before[0].returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(),
                        vec!["Delivered prompt"],
                        "transient post-dispatch failure must leave delivered prompt on disk before retry",
                    );
                }

                if mode == "clean-end" {
                    std::fs::write(&prompt_gate, "go").unwrap();
                    wait_until("clean turn finishes and retries flush", 10, || !state().sessions[&key].running);
                    let _sync = lock_turn_sync();
                    assert!(!super::super::remember::has_unflushed_queue(&key), "clean turn end must retry and clear UNFLUSHED_QUEUES");
                    let after = load_remembered_in(&hosted_path, 5000);
                    assert_eq!(after[0].turn, None);
                    assert!(after[0].returned.is_empty(), "clean turn end retry must clear delivered prompt from disk returned: {:?}", after[0].returned);
                } else {
                    ag.client.abort();
                    wait_until("let_go finishes session and retries flush", 10, || {
                        let st = state();
                        !st.agents.contains_key(&acct) && !st.sessions[&key].running && !super::super::remember::has_unflushed_queue(&key)
                    });
                    let _sync = lock_turn_sync();
                    let after = load_remembered_in(&hosted_path, 5000);
                    assert!(after[0].returned.is_empty(), "let_go retry must clear delivered prompt from disk returned: {:?}", after[0].returned);
                }
            }
            super::super::remember::set_write_queue_hook(hosted_path.clone(), None);
            cleanup(&acct, &key, &dir);
        }
    }

    #[test]
    fn refused_extension_steer_on_idle_turn_carries_automated_prompt_through_takeover() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-refused-ext-steer-idle-turn-auto";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Claude, acct, "s1");
        let mut rem = Remembered::new(Harness::Claude, acct.into(), "s1".into(), dir.to_string_lossy().into_owned());
        rem.turn = None;
        remember_in(&hosted_path, rem).unwrap();

        let auto_msg = queue::make_as(crate::send::by_codealong("Automated review after idle turn"), Some(QueueAuthor::Codealong));
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                running: false,
                steering: Some(SteerClaim::written(auto_msg.clone(), Vec::new(), Vec::new())),
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );

        let guard = RollbackGuard::new(acct, &key, Some(auto_msg.id.clone()), None, 0);
        guard.handle().on_reader_answer(FlightOutcome::NotDelivered);
        let sync = lock_turn_sync();
        persist_timed_out_rollbacks(&sync, |n| n == acct);
        drop(sync);
        drop(guard);

        // Disk has turn: None and the automated prompt; cold load alone drops automated prompts.
        let disk: Vec<Remembered> = store::read_or_default(&hosted_path);
        assert_eq!(disk[0].turn, None);
        let carried = super::super::remember::snapshot_unflushed_queues(|a| a == acct);
        assert_eq!(carried.len(), 1);
        assert!(carried[0].dispatch_idle_priority, "refused extension steer on idle turn must carry idle dispatch");
        assert_eq!(carried[0].queue.len(), 1);
        let round_tripped: Vec<super::super::handover::HandedRecoveredQueue> = serde_json::from_str(&serde_json::to_string(&carried).unwrap()).unwrap();

        let cold = load_remembered_in(&hosted_path, 2000)[0].clone().into_hosted(2000);
        assert!(cold.queue.is_empty(), "cold load alone drops automated prompt");

        // Takeover restores and dispatches the automated prompt once on the replacement server.
        let log = dir.join("idle-auto.log");
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{}}}}";; *'"method":"session/prompt"'*) printf '%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            log.display(),
        );
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold });
        super::super::remember::clear_unflushed_queue(&key);
        assert_eq!(super::super::handover::take_over_recovered_queues_with(round_tripped, false), 1);
        let a_cfg = account(acct, "claude");
        assert_eq!(super::super::handover::flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_cfg.clone())), 1);

        wait_until("automated prompt ran once after takeover", 5, || {
            std::fs::read_to_string(&log).is_ok_and(|s| s.contains("Automated review after idle turn")) && !state().sessions[&key].running
        });
        let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
        assert_eq!(lines.len(), 1, "automated prompt must run exactly once: {lines:?}");
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn same_drain_live_waiter_consuming_prev_settled_still_applies_max_tokens_on_refusal() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-live-waiter-consumes-prev-settled-max-tokens";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, "while IFS= read -r _; do :; done", &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        let mut rem = Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned());
        rem.turn = Some(1000);
        remember_in(&hosted_path, rem).unwrap();

        let turn_a = Claim::already_sent();
        let prompt_a = queue::make_as("Steer A".into(), Some(QueueAuthor::User));
        let prompt_b = queue::make_as("Steer B".into(), Some(QueueAuthor::User));
        let auto_c = queue::make_as(crate::send::by_codealong("Auto follow-up C"), Some(QueueAuthor::Codealong));
        let rec_a = Arc::new(Mutex::new(HandoffRecovery {
            state: HandoffState::HandedOff,
            queued: Some((prompt_a.clone(), Vec::new(), Vec::new())),
            steer_id: Some(prompt_a.id.clone()),
            prev_outcome: Some(prompt::SettledOutcome::Ok(json!({ "stopReason": "end_turn" }))),
            ..Default::default()
        }));
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                running: true,
                turn: Some(turn_a.clone()),
                prompt_id: Some(11),
                since: 1000,
                queue: vec![prompt_b.clone(), auto_c.clone()],
                steer_recovery: Some((turn_a.clone(), rec_a.clone())),
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );

        let prep_b = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            let prep = prep_prompt_steer(h, ag.lease()).unwrap();
            let msg = h.queue.remove(0);
            prep.recovery.lock().unwrap().steer_id = Some(msg.id.clone());
            h.steering = Some(SteerClaim::written(msg, Vec::new(), Vec::new()));
            prep
        };

        // Spawn a live waiter thread simulating `finish_prompt_steer_after_write` consuming
        // `SteerSignal::PreviousSettled` and taking `rec_b.prev_settled` as soon as A settles.
        let rec_b_for_waiter = prep_b.recovery.clone();
        let rx_b = prep_b.signal_rx;
        let waiter = std::thread::spawn(move || {
            let sig = rx_b.recv_timeout(Duration::from_secs(5)).expect("must receive PreviousSettled");
            assert!(matches!(sig, prompt::SteerSignal::PreviousSettled));
            let taken = rec_b_for_waiter.lock().unwrap().prev_settled.take();
            assert!(taken.is_some(), "waiter must consume prev_settled");
        });

        // 1. A settles with `max_tokens` during fallback drain, waking the live waiter.
        let guard_a = RollbackGuard::new(acct, &key, Some(prompt_a.id.clone()), Some(turn_a.clone()), 0);
        guard_a.attach_recovery(turn_a, rec_a);
        guard_a.handle().on_reader_answer(FlightOutcome::Delivered(Some(json!({ "stopReason": "max_tokens" }))));
        {
            let sync = lock_turn_sync();
            persist_timed_out_rollbacks(&sync, |n| n == acct);
        }
        drop(guard_a);

        // Wait until the live waiter has emptied `rec_b.prev_settled`.
        waiter.join().unwrap();
        assert!(prep_b.recovery.lock().unwrap().prev_settled.is_none());

        // 2. Now B's refusal settles in fallback drain; `rec_b.prev_outcome` must still preserve `max_tokens`!
        let guard_b = RollbackGuard::new(acct, &key, Some(prompt_b.id.clone()), Some(prep_b.prev_turn.clone()), 0);
        guard_b.attach_recovery(prep_b.new_turn.clone(), prep_b.recovery.clone());
        guard_b.handle().on_reader_answer(FlightOutcome::NotDelivered);
        {
            let sync = lock_turn_sync();
            persist_timed_out_rollbacks(&sync, |n| n == acct);
        }
        drop(guard_b);

        {
            let st = state();
            let h = &st.sessions[&key];
            assert!(!h.running, "refused successor must still see max_tokens and finish the turn");
            assert!(h.turn.is_none());
            assert!(h.queue.is_empty(), "failed-turn policy must drop automated follow-up");
            assert!(h.error.as_deref().is_some_and(|e| e.starts_with("The reply ran out of room.")), "unexpected error: {:?}", h.error);
            assert_eq!(h.returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["Steer B"]);
        }
        let after: Vec<Remembered> = store::read_or_default(&hosted_path);
        assert_eq!(after[0].turn, None);
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn lookup_error_retry_does_not_reinstall_concurrently_unqueued_prompt() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-lookup-err-concurrent-unqueue";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");
        let rem = Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned());
        remember_in(&hosted_path, rem).unwrap();

        let p = queue::make_as("User prompt to remove".into(), Some(QueueAuthor::User));
        let carried = super::super::handover::HandedRecoveredQueue {
            key: key.clone(),
            account: acct.into(),
            id: "s1".into(),
            cwd: dir.to_string_lossy().into_owned(),
            queue: vec![p.clone()],
            priority_next: Vec::new(),
            priority_next_ids: Vec::new(),
            returned: Vec::new(),
            clear_turn_began: None,
            pending_turn_mark: None,
            dispatch_idle_priority: true,
            pending_model: None,
            pending_effort: None,
            ..Default::default()
        };
        let cold = load_remembered_in(&hosted_path, 2000)[0].clone().into_hosted(2000);
        state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold });
        assert_eq!(super::super::handover::take_over_recovered_queues_with(vec![carried], false), 1);

        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let release_rx = Arc::new(Mutex::new(release_rx));
        assert_eq!(
            super::super::handover::flush_deferred_idle_dispatches_with(
                |a| a == acct,
                move |_, _| {
                    let _ = entered_tx.send(());
                    let _ = release_rx.lock().unwrap().recv_timeout(Duration::from_secs(5));
                    anyhow::bail!("temporary lookup error")
                },
            ),
            1
        );
        entered_rx.recv_timeout(Duration::from_secs(5)).expect("worker must enter lookup");

        // User removes the queued prompt while lookup is parked.
        let _ = queue::unqueue(&key, &p.id).expect("unqueue must succeed");

        // Let lookup fail; retry must see the queue is now empty and NOT reinstall the prompt.
        let _ = release_tx.send(());
        wait_until("lookup worker exits", 5, || !super::super::handover::has_active_idle_dispatch(&key));

        assert!(
            super::super::remember::snapshot_unflushed_queues(|a| a == acct).is_empty(),
            "lookup error must not reinstall an unqueued prompt in UNFLUSHED_QUEUES"
        );
        {
            let st = state();
            let h = &st.sessions[&key];
            assert!(h.queue.is_empty() && h.priority_next.is_empty());
            assert!(h.error.is_none(), "no error should be recorded after user unqueued the prompt: {:?}", h.error);
        }
        let (_handed, recovered) = super::super::handover::hand_over_with(|a| a == acct);
        assert!(recovered.is_empty(), "next handover must not replay the removed prompt: {recovered:?}");
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn second_handover_during_cold_idle_lookup_preserves_and_runs_prompt_once() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-second-handover-during-idle-lookup";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");
        let rem = Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned());
        remember_in(&hosted_path, rem).unwrap();

        let auto_msg = queue::make_as(crate::send::by_codealong("Automated prompt across two handovers"), Some(QueueAuthor::Codealong));
        let carried = super::super::handover::HandedRecoveredQueue {
            key: key.clone(),
            account: acct.into(),
            id: "s1".into(),
            cwd: dir.to_string_lossy().into_owned(),
            queue: vec![auto_msg.clone()],
            priority_next: Vec::new(),
            priority_next_ids: vec![auto_msg.id.clone()],
            returned: Vec::new(),
            clear_turn_began: None,
            pending_turn_mark: None,
            dispatch_idle_priority: true,
            pending_model: None,
            pending_effort: None,
            ..Default::default()
        };
        let cold = load_remembered_in(&hosted_path, 2000)[0].clone().into_hosted(2000);
        state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold });
        assert_eq!(super::super::handover::take_over_recovered_queues_with(vec![carried], false), 1);

        let a_cfg = account(acct, "antigravity");
        let a_cfg_for_first = a_cfg.clone();
        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let release_rx = Arc::new(Mutex::new(release_rx));
        assert_eq!(
            super::super::handover::flush_deferred_idle_dispatches_with(
                |a| a == acct,
                move |_, _| {
                    let _ = entered_tx.send(());
                    let _ = release_rx.lock().unwrap().recv_timeout(Duration::from_secs(5));
                    Ok(a_cfg_for_first.clone())
                },
            ),
            1
        );
        entered_rx.recv_timeout(Duration::from_secs(5)).expect("worker must enter lookup");

        // Takeover's write already cleared UNFLUSHED_QUEUES, yet `any_running()` must still be true
        // and a second handover must carry the automated prompt.
        assert!(super::super::remember::snapshot_unflushed_queues(|a| a == acct).is_empty());
        assert!(super::super::handover::any_running(), "any_running must stay true while cold idle lookup is in flight");
        let (_handed2, recovered2) = super::super::handover::hand_over_with(|a| a == acct);
        assert_eq!(recovered2.len(), 1, "second handover must carry pending idle prompt");
        assert!(recovered2[0].dispatch_idle_priority);
        assert_eq!(recovered2[0].queue.len(), 1);
        assert_eq!(recovered2[0].queue[0].text, auto_msg.text);

        // Release the first worker; it must back off because `carried_by_handover` was set.
        let _ = release_tx.send(());

        // Replacement server receives `recovered2`, resumes the cold session, and runs the prompt ONCE.
        let log = dir.join("second-handover.log");
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{}}}}";; *'"method":"session/prompt"'*) printf '%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            log.display(),
        );
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let cold2 = load_remembered_in(&hosted_path, 3000)[0].clone().into_hosted(3000);
        state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold2 });
        let round_tripped: Vec<super::super::handover::HandedRecoveredQueue> = serde_json::from_str(&serde_json::to_string(&recovered2).unwrap()).unwrap();
        assert_eq!(super::super::handover::take_over_recovered_queues_with(round_tripped, false), 1);
        assert_eq!(super::super::handover::flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_cfg.clone())), 1);

        wait_until("prompt runs once after second handover", 5, || {
            std::fs::read_to_string(&log).is_ok_and(|s| s.contains("Automated prompt across two handovers")) && !state().sessions[&key].running
        });
        let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
        assert_eq!(lines.len(), 1, "prompt must run exactly once: {lines:?}");
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn recovered_idle_followup_applies_pending_model_and_effort_before_first_prompt() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-recovered-idle-pending-model-effort";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");
        let mut rem = Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned());
        rem.turn = Some(1000);
        remember_in(&hosted_path, rem).unwrap();

        let turn = Claim::already_sent();
        let steered = queue::make_as("Initial steered turn".into(), Some(QueueAuthor::User));
        let followup = queue::make_as(crate::send::by_codealong("Follow-up after switch"), Some(QueueAuthor::Codealong));
        let rec = Arc::new(Mutex::new(HandoffRecovery {
            state: HandoffState::HandedOff,
            queued: Some((steered.clone(), Vec::new(), Vec::new())),
            steer_id: Some(steered.id.clone()),
            ..Default::default()
        }));
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                running: true,
                turn: Some(turn.clone()),
                prompt_id: Some(7),
                since: 1000,
                queue: vec![followup.clone()],
                pending_model: Some("opus".into()),
                pending_effort: Some("high".into()),
                steer_recovery: Some((turn.clone(), rec.clone())),
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );

        let guard = RollbackGuard::new(acct, &key, Some(steered.id.clone()), Some(turn.clone()), 0);
        guard.attach_recovery(turn, rec);
        guard.handle().on_reader_answer(FlightOutcome::Delivered(Some(json!({ "stopReason": "end_turn" }))));
        {
            let sync = lock_turn_sync();
            persist_timed_out_rollbacks(&sync, |n| n == acct);
        }
        drop(guard);

        let carried = super::super::remember::snapshot_unflushed_queues(|a| a == acct);
        assert_eq!(carried.len(), 1);
        assert_eq!(carried[0].pending_model.as_deref(), Some("opus"));
        assert_eq!(carried[0].pending_effort.as_deref(), Some("high"));
        let round_tripped: Vec<super::super::handover::HandedRecoveredQueue> = serde_json::from_str(&serde_json::to_string(&carried).unwrap()).unwrap();

        let log = dir.join("rpc-order.log");
        let resume_opts = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"medium"},{"value":"high"}]}]"#;
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) printf 'RESUME\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/set_config_option"'*) printf 'SET:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            log.display(),
            resume_opts.replace('"', r#"\""#),
            log.display(),
            resume_opts.replace('"', r#"\""#),
            log.display(),
        );
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let cold = load_remembered_in(&hosted_path, 2000)[0].clone().into_hosted(2000);
        state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold });
        super::super::remember::clear_unflushed_queue(&key);
        assert_eq!(super::super::handover::take_over_recovered_queues_with(round_tripped, false), 1);
        let a_cfg = account(acct, "antigravity");
        assert_eq!(super::super::handover::flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_cfg.clone())), 1);

        wait_until("prompt runs after config options", 5, || {
            std::fs::read_to_string(&log).is_ok_and(|s| s.contains("PROMPT:")) && !state().sessions[&key].running
        });
        let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
        assert_eq!(lines.len(), 4, "expected resume, model switch, effort switch, prompt: {lines:?}");
        assert_eq!(lines[0], "RESUME");
        assert!(lines[1].starts_with("SET:") && lines[1].contains("\"configId\":\"model\"") && lines[1].contains("\"value\":\"opus\""), "expected model switch second: {:?}", lines[1]);
        assert!(lines[2].starts_with("SET:") && lines[2].contains("\"configId\":\"thought_level\"") && lines[2].contains("\"value\":\"high\""), "expected effort switch third: {:?}", lines[2]);
        assert!(lines[3].starts_with("PROMPT:") && lines[3].contains("Follow-up after switch"), "expected prompt last: {:?}", lines[3]);
        {
            let st = state();
            let h = &st.sessions[&key];
            assert!(h.pending_model.is_none());
            assert!(h.pending_effort.is_none());
        }
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn cold_recovered_queue_batches_consecutive_codealong_messages_into_single_prompt() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-cold-recovered-batches-codealong";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");
        let rem = Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned());
        remember_in(&hosted_path, rem).unwrap();

        let auto1 = queue::make_as(crate::send::by_codealong("First review notice"), Some(QueueAuthor::Codealong));
        let auto2 = queue::make_as(crate::send::by_codealong("Second review notice"), Some(QueueAuthor::Codealong));
        let carried = super::super::handover::HandedRecoveredQueue {
            key: key.clone(),
            account: acct.into(),
            id: "s1".into(),
            cwd: dir.to_string_lossy().into_owned(),
            queue: vec![auto1, auto2],
            priority_next: Vec::new(),
            priority_next_ids: Vec::new(),
            returned: Vec::new(),
            clear_turn_began: None,
            pending_turn_mark: None,
            dispatch_idle_priority: true,
            pending_model: None,
            pending_effort: None,
            ..Default::default()
        };

        let log = dir.join("batch.log");
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{}}}}";; *'"method":"session/prompt"'*) printf '%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            log.display(),
        );
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let cold = load_remembered_in(&hosted_path, 2000)[0].clone().into_hosted(2000);
        state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold });
        assert_eq!(super::super::handover::take_over_recovered_queues_with(vec![carried], false), 1);
        let a_cfg = account(acct, "antigravity");
        assert_eq!(super::super::handover::flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_cfg.clone())), 1);

        wait_until("batched Codealong prompt completes", 5, || {
            std::fs::read_to_string(&log).is_ok_and(|s| !s.is_empty()) && !state().sessions[&key].running && state().sessions[&key].queue.is_empty()
        });
        let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
        assert_eq!(lines.len(), 1, "two consecutive Codealong messages must coalesce into ONE prompt RPC: {lines:?}");
        assert!(lines[0].contains("First review notice") && lines[0].contains("Second review notice"), "single prompt must carry both messages: {:?}", lines[0]);
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn take_over_recovered_queues_done_mark_parity_for_matching_pause_and_newer_stop() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-done-mark-pause-parity";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key_match = key_of(Harness::Antigravity, acct, "s-match");
        let key_newer = key_of(Harness::Antigravity, acct, "s-newer");
        let key_legacy = key_of(Harness::Antigravity, acct, "s-legacy");

        let mut rem_match = Remembered::new(Harness::Antigravity, acct.into(), "s-match".into(), dir.to_string_lossy().into_owned());
        rem_match.turn = None;
        rem_match.paused_turn = Some(2000);
        rem_match.paused_at = Some(2050);
        let mut rem_newer = Remembered::new(Harness::Antigravity, acct.into(), "s-newer".into(), dir.to_string_lossy().into_owned());
        rem_newer.turn = None;
        rem_newer.paused_turn = Some(3000);
        rem_newer.paused_at = Some(3050);
        let mut rem_legacy = Remembered::new(Harness::Antigravity, acct.into(), "s-legacy".into(), dir.to_string_lossy().into_owned());
        rem_legacy.turn = None;
        rem_legacy.paused_turn = None;
        rem_legacy.paused_at = Some(1500);
        remember_in(&hosted_path, rem_match).unwrap();
        remember_in(&hosted_path, rem_newer).unwrap();
        remember_in(&hosted_path, rem_legacy).unwrap();

        let loaded = load_remembered_in(&hosted_path, 3100);
        let cold_match = loaded.iter().find(|r| r.id == "s-match").unwrap().clone().into_hosted(3100);
        let cold_newer = loaded.iter().find(|r| r.id == "s-newer").unwrap().clone().into_hosted(3100);
        let cold_legacy = loaded.iter().find(|r| r.id == "s-legacy").unwrap().clone().into_hosted(3100);
        assert_eq!((cold_match.cut_off, cold_match.note_seq, cold_match.not_cut_off), (None, 2000, Some(2050)));
        assert_eq!((cold_newer.cut_off, cold_newer.note_seq, cold_newer.not_cut_off), (None, 3000, Some(3050)));
        assert_eq!((cold_legacy.cut_off, cold_legacy.note_seq, cold_legacy.not_cut_off), (None, 0, Some(1500)));
        state().sessions.insert(key_match.clone(), Hosted { remembered_file: Some(hosted_path.clone()), ..cold_match });
        state().sessions.insert(key_newer.clone(), Hosted { remembered_file: Some(hosted_path.clone()), ..cold_newer });
        state().sessions.insert(key_legacy.clone(), Hosted { remembered_file: Some(hosted_path.clone()), ..cold_legacy });

        let mk_done = |key: &str, id: &str| super::super::handover::HandedRecoveredQueue {
            key: key.to_string(),
            account: acct.into(),
            id: id.into(),
            cwd: dir.to_string_lossy().into_owned(),
            queue: Vec::new(),
            priority_next: Vec::new(),
            priority_next_ids: Vec::new(),
            returned: Vec::new(),
            clear_turn_began: Some(2000),
            pending_turn_mark: Some((2000, TurnMark::Done)),
            dispatch_idle_priority: false,
            pending_model: None,
            pending_effort: None,
            ..Default::default()
        };
        assert_eq!(
            super::super::handover::take_over_recovered_queues(vec![mk_done(&key_match, "s-match"), mk_done(&key_newer, "s-newer"), mk_done(&key_legacy, "s-legacy")]),
            3
        );

        {
            let st = state();
            let hm = &st.sessions[&key_match];
            assert_eq!(hm.cut_off, None);
            assert_eq!(hm.not_cut_off, None, "matching Done must clear in-memory not_cut_off just like disk");
            let hn = &st.sessions[&key_newer];
            assert_eq!(hn.cut_off, None);
            assert_eq!(hn.not_cut_off, Some(3050), "older Done must preserve newer Stop in memory");
            let hl = &st.sessions[&key_legacy];
            assert_eq!(hl.cut_off, None);
            assert_eq!(hl.not_cut_off, None, "Done must clear migrated legacy paused_at-only suppression in memory just like disk");
        }
        let after: Vec<Remembered> = store::read_or_default(&hosted_path);
        let dm = after.iter().find(|r| r.id == "s-match").unwrap();
        assert_eq!((dm.turn, dm.paused_turn, dm.paused_at), (None, None, None), "matching Done must clear paused_turn/paused_at on disk");
        let dn = after.iter().find(|r| r.id == "s-newer").unwrap();
        assert_eq!((dn.turn, dn.paused_turn, dn.paused_at), (None, Some(3000), Some(3050)), "older Done must preserve newer Stop on disk");
        let dl = after.iter().find(|r| r.id == "s-legacy").unwrap();
        assert_eq!((dl.turn, dl.paused_turn, dl.paused_at), (None, None, None), "Done must clear migrated legacy paused_at on disk");
        cleanup(acct, &key_match, &dir);
        cleanup(acct, &key_newer, &dir);
        cleanup(acct, &key_legacy, &dir);
    }

    #[test]
    fn refused_extension_steer_completing_during_drain_carries_automated_prompt_through_takeover() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-refused-ext-steer-during-drain";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let saw_steer = dir.join("saw_steer");
        let steer_gate = dir.join("steer_gate");
        let prompt_gate = dir.join("prompt_gate");
        let script = format!(
            r#"
parent=$$
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/prompt"'*)
            (
                while [ ! -f '{prompt_gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
                if [ -f '{prompt_gate}' ]; then
                    echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
                fi
            ) &
            ;;
        *'"method":"_session/steering"'*)
            : > '{saw_steer}'
            (
                while [ ! -f '{steer_gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
                if [ -f '{steer_gate}' ]; then
                    echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{{\"code\":-32603,\"message\":\"refused\"}}}}"
                fi
            ) &
            ;;
    esac
done
"#,
            prompt_gate = prompt_gate.display(),
            saw_steer = saw_steer.display(),
            steer_gate = steer_gate.display(),
        );
        let key = key_of(Harness::Claude, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = claude_steer_caps();
        let rem = Remembered::new(Harness::Claude, acct.into(), "s1".into(), dir.to_string_lossy().into_owned());
        remember_in(&hosted_path, rem).unwrap();
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        let a = account(acct, "claude");
        send(&a, &key, "initial turn", None).unwrap();
        wait_until("turn 1 prompt_id recorded", 5, || state().sessions[&key].prompt_id.is_some());
        let auto_id = super::super::send_as(&a, &key, &crate::send::by_codealong("Automated review during drain"), None, Some(QueueAuthor::Codealong))
            .unwrap()
            .queued
            .unwrap();

        let (a_bg, key_bg, id_bg) = (a.clone(), key.clone(), auto_id.clone());
        let steer_thread = std::thread::spawn(move || steer_queued(&a_bg, &key_bg, &id_bg, None));
        wait_until("adapter saw steering request", 5, || saw_steer.exists());

        // Original turn ends cleanly while `_session/steering` is still open.
        std::fs::write(&prompt_gate, "go").unwrap();
        wait_until("original turn ended cleanly", 5, || !state().sessions[&key].running);

        // Hold an extra lease so `hand_over_with` skips the adapter, and pause
        // `restore_non_delivered`'s `note_queue_locked` write so `hand_over_with` enters
        // `wait_pending_rollbacks` while the normal refusal rollback completes BEFORE the deadline.
        let _keep_skipped = ag.lease();
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        super::super::remember::set_write_queue_hook(
            hosted_path.clone(),
            Some(Box::new(move || {
                let _ = entered_tx.send(());
                let _ = release_rx.recv();
                None
            })),
        );
        let acct_s = acct.to_string();
        let ho = std::thread::spawn(move || super::super::handover::hand_over_with(|n| n == acct_s));
        wait_until("hand_over_with marked account handing over", 5, || super::super::handover::is_handing_over_account(acct));
        std::fs::write(&steer_gate, "go").unwrap();
        entered_rx.recv_timeout(Duration::from_secs(5)).expect("entered normal refusal rollback write");

        // Release rollback write so `restore_non_delivered` completes BEFORE the drain deadline!
        let _ = release_tx.send(());
        let _ = steer_thread.join().unwrap().unwrap_err();
        let (handed, recovered) = ho.join().unwrap();
        drop(_keep_skipped);
        super::super::remember::set_write_queue_hook(hosted_path.clone(), None);

        assert!(handed.is_empty(), "adapter with active steer was skipped");
        assert_eq!(recovered.len(), 1, "completed refusal during drain must still carry idle dispatch");
        assert!(recovered[0].dispatch_idle_priority);
        assert_eq!(recovered[0].queue.len(), 1);
        assert!(recovered[0].queue[0].text.contains("Automated review during drain"));
        drop(ag);

        // Cold load alone drops the automated prompt; takeover runs it ONCE.
        let cold = load_remembered_in(&hosted_path, 2000)[0].clone().into_hosted(2000);
        assert!(cold.queue.is_empty());
        let log = dir.join("drain-auto.log");
        let script2 = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{}}}}";; *'"method":"session/prompt"'*) printf '%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            log.display(),
        );
        let ag2 = stand_in(acct, &script2, &dir);
        *ag2.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold });
        super::super::remember::clear_unflushed_queue(&key);
        let round_tripped: Vec<super::super::handover::HandedRecoveredQueue> = serde_json::from_str(&serde_json::to_string(&recovered).unwrap()).unwrap();
        assert_eq!(super::super::handover::take_over_recovered_queues_with(round_tripped, false), 1);
        assert_eq!(super::super::handover::flush_deferred_idle_dispatches_with(|n| n == acct, move |_, _| Ok(a.clone())), 1);

        wait_until("automated prompt ran once after takeover", 5, || {
            std::fs::read_to_string(&log).is_ok_and(|s| s.contains("Automated review during drain")) && !state().sessions[&key].running
        });
        assert_eq!(std::fs::read_to_string(&log).unwrap().lines().count(), 1);
        drop(ag2);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn second_handover_between_cold_dequeue_and_send_held_preserves_and_runs_prompt_once() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-second-handover-after-cold-dequeue";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");
        let rem = Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned());
        remember_in(&hosted_path, rem).unwrap();

        let auto_msg = queue::make_as(crate::send::by_codealong("Automated prompt parked after dequeue"), Some(QueueAuthor::Codealong));
        let carried = super::super::handover::HandedRecoveredQueue {
            key: key.clone(),
            account: acct.into(),
            id: "s1".into(),
            cwd: dir.to_string_lossy().into_owned(),
            queue: vec![auto_msg.clone()],
            priority_next: Vec::new(),
            priority_next_ids: vec![auto_msg.id.clone()],
            returned: Vec::new(),
            clear_turn_began: None,
            pending_turn_mark: None,
            dispatch_idle_priority: true,
            pending_model: None,
            pending_effort: None,
            ..Default::default()
        };
        let cold = load_remembered_in(&hosted_path, 2000)[0].clone().into_hosted(2000);
        state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold });
        assert_eq!(super::super::handover::take_over_recovered_queues_with(vec![carried], false), 1);

        let (parked_tx, parked_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        super::super::handover::set_after_cold_idle_dequeue_hook(
            key.clone(),
            Some(Box::new(move || {
                let _ = parked_tx.send(());
                let _ = release_rx.recv_timeout(Duration::from_secs(5));
            })),
        );
        let a_cfg = account(acct, "antigravity");
        let a_first = a_cfg.clone();
        assert_eq!(super::super::handover::flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_first.clone())), 1);
        parked_rx.recv_timeout(Duration::from_secs(5)).expect("worker parked after dequeue and before send_held");

        // After dequeue (before `send_held`), `any_running()` must STILL be true and a second
        // handover must capture the claimed prompt from `h.steering`.
        assert!(super::super::handover::any_running(), "any_running must remain true between dequeue and send_held");
        let (_handed2, recovered2) = super::super::handover::hand_over_with(|a| a == acct);
        assert_eq!(recovered2.len(), 1, "second handover after dequeue must carry the claimed prompt");
        assert!(recovered2[0].dispatch_idle_priority);
        assert_eq!(recovered2[0].queue.len(), 1);
        assert_eq!(recovered2[0].queue[0].text, auto_msg.text);

        // Release the first worker; `send_held` sees `carried_by_handover` and backs off cleanly.
        let _ = release_tx.send(());
        wait_until("first worker exits cleanly", 5, || {
            state().sessions.get(&key).is_none_or(|h| h.steering.is_none())
                && !super::super::handover::has_active_idle_dispatch(&key)
                && !super::super::handover::is_idle_dispatch_carried(&key)
        });
        assert!(state().sessions[&key].error.is_none(), "backed-off worker must not record an error");

        // Replacement server applies `recovered2` and runs the automated prompt ONCE.
        let log = dir.join("after-dequeue.log");
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{}}}}";; *'"method":"session/prompt"'*) printf '%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            log.display(),
        );
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let cold2 = load_remembered_in(&hosted_path, 3000)[0].clone().into_hosted(3000);
        state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold2 });
        let round_tripped: Vec<super::super::handover::HandedRecoveredQueue> = serde_json::from_str(&serde_json::to_string(&recovered2).unwrap()).unwrap();
        assert_eq!(super::super::handover::take_over_recovered_queues_with(round_tripped, false), 1);
        assert_eq!(super::super::handover::flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_cfg.clone())), 1);

        wait_until("prompt runs once after post-dequeue handover", 5, || {
            std::fs::read_to_string(&log).is_ok_and(|s| s.contains("Automated prompt parked after dequeue")) && !state().sessions[&key].running
        });
        assert_eq!(std::fs::read_to_string(&log).unwrap().lines().count(), 1);
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn loaded_idle_session_is_owned_only_by_handed_session_and_runs_once_across_startup_order() {
        if !crate::os::procs::supports_pipe_handover() {
            return;
        }
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-loaded-idle-single-owner-startup";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");
        let rem = Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned());
        remember_in(&hosted_path, rem).unwrap();

        let log = dir.join("single-owner.log");
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/prompt"'*) printf '%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            log.display(),
        );
        let ag = stand_in(acct, &script, &dir);
        let auto_msg = queue::make_as(crate::send::by_codealong("Single-owner idle follow-up"), Some(QueueAuthor::Codealong));
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                running: false,
                queue: vec![auto_msg.clone()],
                dispatch_idle: true,
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        {
            let sync = lock_turn_sync();
            super::super::remember::mark_idle_priority_dispatch_locked(&sync, &key);
        }

        let (handed, recovered) = super::super::handover::hand_over_with(|a| a == acct);
        assert_eq!(handed.len(), 1, "clean idle adapter must hand over via HandedSession");
        assert!(recovered.is_empty(), "loaded idle session must NOT be duplicated in HandedRecoveredQueue: {recovered:?}");
        drop(ag);
        state().sessions.remove(&key);
        super::super::remember::clear_unflushed_queue(&key);

        // Run the real startup order: `take_over(handed)` FIRST, wait until the fast adapter
        // finishes and returns to idle, THEN `take_over_recovered_queues(recovered)`.
        assert_eq!(super::super::handover::take_over(handed), 1);
        wait_until("HandedSession flushes idle prompt and returns to idle", 5, || {
            std::fs::read_to_string(&log).is_ok_and(|s| s.contains("Single-owner idle follow-up")) && !state().sessions[&key].running
        });
        assert_eq!(super::super::handover::take_over_recovered_queues(recovered), 0);
        std::thread::sleep(Duration::from_millis(80));
        assert_eq!(std::fs::read_to_string(&log).unwrap().lines().count(), 1, "loaded idle prompt must run exactly once");
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn partial_unqueue_after_lookup_failure_retains_dispatch_intent_for_remaining_automated_prompt() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-partial-unqueue-after-lookup-fail";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");
        let rem = Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned());
        remember_in(&hosted_path, rem).unwrap();

        let user_p = queue::make_as("User prompt to remove".into(), Some(QueueAuthor::User));
        let auto_p = queue::make_as(crate::send::by_codealong("Remaining automated prompt"), Some(QueueAuthor::Codealong));
        let carried = super::super::handover::HandedRecoveredQueue {
            key: key.clone(),
            account: acct.into(),
            id: "s1".into(),
            cwd: dir.to_string_lossy().into_owned(),
            queue: vec![user_p.clone(), auto_p.clone()],
            priority_next: Vec::new(),
            priority_next_ids: Vec::new(),
            returned: Vec::new(),
            clear_turn_began: None,
            pending_turn_mark: None,
            dispatch_idle_priority: true,
            pending_model: None,
            pending_effort: None,
            ..Default::default()
        };
        let cold = load_remembered_in(&hosted_path, 2000)[0].clone().into_hosted(2000);
        state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold });
        assert_eq!(super::super::handover::take_over_recovered_queues_with(vec![carried], false), 1);

        // 1. Lookup fails, leaving error and recording dispatch intent.
        assert_eq!(
            super::super::handover::flush_deferred_idle_dispatches_with(|a| a == acct, |_, _| anyhow::bail!("missing config")),
            1
        );
        wait_until("lookup failure recorded", 5, || !super::super::handover::has_active_idle_dispatch(&key));
        assert!(state().sessions[&key].error.is_some());

        // 2. User removes one of the two messages; `unqueue` writes `hosted.json` and clears `UNFLUSHED_QUEUES`.
        let _ = queue::unqueue(&key, &user_p.id).expect("unqueue must succeed");
        assert!(super::super::remember::snapshot_unflushed_queues(|a| a == acct).is_empty(), "successful unqueue clears UNFLUSHED_QUEUES");
        assert!(super::super::handover::any_running(), "dispatch intent must survive write success while automated prompt remains");

        // 3. Next handover MUST still carry the remaining automated prompt with `dispatch_idle_priority`.
        let (_handed, recovered2) = super::super::handover::hand_over_with(|a| a == acct);
        assert_eq!(recovered2.len(), 1);
        assert!(recovered2[0].dispatch_idle_priority);
        assert_eq!(recovered2[0].queue.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![auto_p.id.as_str()]);

        // 4. Cold load drops `auto_p`, then takeover dispatches it ONCE.
        let log = dir.join("remaining-auto.log");
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{}}}}";; *'"method":"session/prompt"'*) printf '%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            log.display(),
        );
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let cold2 = load_remembered_in(&hosted_path, 3000)[0].clone().into_hosted(3000);
        assert!(cold2.queue.is_empty());
        state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold2 });
        let a_cfg = account(acct, "antigravity");
        assert_eq!(super::super::handover::take_over_recovered_queues_with(recovered2, false), 1);
        assert_eq!(super::super::handover::flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_cfg.clone())), 1);

        wait_until("remaining automated prompt ran once", 5, || {
            std::fs::read_to_string(&log).is_ok_and(|s| s.contains("Remaining automated prompt")) && !state().sessions[&key].running
        });
        assert_eq!(std::fs::read_to_string(&log).unwrap().lines().count(), 1);
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn model_switch_requested_during_ordinary_slow_resume_applies_after_turn_not_before_prompt() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-switch-during-ordinary-slow-resume";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");
        let rem = Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned());
        remember_in(&hosted_path, rem).unwrap();

        let saw_resume = dir.join("saw_resume");
        let resume_gate = dir.join("resume_gate");
        let log = dir.join("ordinary-resume.log");
        let opts = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;
        let script = format!(
            r#"
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/resume"'*)
            printf 'RESUME\n' >> '{log}'
            : > '{saw_resume}'
            while [ ! -f '{resume_gate}' ]; do sleep 0.02; done
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts}}}}}"
            ;;
        *'"method":"session/set_config_option"'*)
            printf 'SET:%s\n' "$line" >> '{log}'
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
            saw_resume = saw_resume.display(),
            resume_gate = resume_gate.display(),
            opts = opts.replace('"', r#"\""#),
        );
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let cold = load_remembered_in(&hosted_path, 2000)[0].clone().into_hosted(2000);
        state().sessions.insert(
            key.clone(),
            Hosted {
                loaded: false,
                held: false,
                remembered_file: Some(hosted_path.clone()),
                options: serde_json::from_str(opts).unwrap(),
                ..cold
            },
        );
        let a = account(acct, "antigravity");
        let (a_bg, key_bg) = (a.clone(), key.clone());
        let send_thread = std::thread::spawn(move || send(&a_bg, &key_bg, "Ordinary prompt on old model", None));

        wait_until("ordinary session/resume entered", 5, || saw_resume.exists());
        let switched = super::super::options::switch(&a, &key, crate::harness::Switch::Model("opus"), None).unwrap();
        assert_eq!(switched, super::super::options::Switched::Queued, "switch during resume must report Queued for after this turn");

        std::fs::write(&resume_gate, "go").unwrap();
        send_thread.join().unwrap().unwrap();
        wait_until("ordinary turn and post-turn switch complete", 5, || {
            !state().sessions[&key].running && std::fs::read_to_string(&log).is_ok_and(|s| s.lines().count() >= 3)
        });
        let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
        assert_eq!(lines.len(), 3, "expected RESUME, PROMPT, then SET: {lines:?}");
        assert_eq!(lines[0], "RESUME");
        assert!(lines[1].starts_with("PROMPT:") && lines[1].contains("Ordinary prompt on old model"), "prompt must run before queued switch: {:?}", lines[1]);
        assert!(lines[2].starts_with("SET:") && lines[2].contains("\"value\":\"opus\""), "queued switch must apply AFTER prompt: {:?}", lines[2]);
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn skipped_adapter_switch_only_recovery_sends_config_rpc_without_prompt() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-skipped-switch-only-recovery";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");
        let mut rem = Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned());
        rem.turn = Some(1000);
        remember_in(&hosted_path, rem).unwrap();

        let turn = Claim::already_sent();
        let steered = queue::make_as("Turn with pending switch only".into(), Some(QueueAuthor::User));
        let rec = Arc::new(Mutex::new(HandoffRecovery {
            state: HandoffState::HandedOff,
            queued: Some((steered.clone(), Vec::new(), Vec::new())),
            steer_id: Some(steered.id.clone()),
            ..Default::default()
        }));
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                running: true,
                turn: Some(turn.clone()),
                prompt_id: Some(9),
                since: 1000,
                pending_model: Some("opus".into()),
                pending_effort: Some("high".into()),
                steer_recovery: Some((turn.clone(), rec.clone())),
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );

        let guard = RollbackGuard::new(acct, &key, Some(steered.id.clone()), Some(turn.clone()), 0);
        guard.attach_recovery(turn, rec);
        guard.handle().on_reader_answer(FlightOutcome::Delivered(Some(json!({ "stopReason": "end_turn" }))));
        {
            let sync = lock_turn_sync();
            persist_timed_out_rollbacks(&sync, |n| n == acct);
        }
        drop(guard);

        let carried = super::super::remember::snapshot_unflushed_queues(|a| a == acct);
        assert_eq!(carried.len(), 1, "switch-only recovery must be carried even with an empty prompt queue");
        assert!(carried[0].dispatch_idle_priority);
        assert!(carried[0].queue.is_empty());
        assert_eq!(carried[0].pending_model.as_deref(), Some("opus"));
        assert_eq!(carried[0].pending_effort.as_deref(), Some("high"));
        let round_tripped: Vec<super::super::handover::HandedRecoveredQueue> = serde_json::from_str(&serde_json::to_string(&carried).unwrap()).unwrap();

        let log = dir.join("switch-only.log");
        let opts = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"medium"},{"value":"high"}]}]"#;
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) printf 'RESUME\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/set_config_option"'*) printf 'SET:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            log.display(),
            opts.replace('"', r#"\""#),
            log.display(),
            opts.replace('"', r#"\""#),
            log.display(),
        );
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let cold = load_remembered_in(&hosted_path, 2000)[0].clone().into_hosted(2000);
        state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold });
        super::super::remember::clear_unflushed_queue(&key);
        let a_cfg = account(acct, "antigravity");
        assert_eq!(super::super::handover::take_over_recovered_queues_with(round_tripped, false), 1);
        assert_eq!(super::super::handover::flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_cfg.clone())), 1);

        wait_until("switch-only recovery applied", 5, || {
            !super::super::handover::has_active_idle_dispatch(&key)
                && state().sessions[&key].pending_model.is_none()
                && state().sessions[&key].pending_effort.is_none()
        });
        let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
        assert_eq!(lines.len(), 3, "expected RESUME, model SET, effort SET and NO prompt: {lines:?}");
        assert_eq!(lines[0], "RESUME");
        assert!(lines[1].starts_with("SET:") && lines[1].contains("\"value\":\"opus\""));
        assert!(lines[2].starts_with("SET:") && lines[2].contains("\"value\":\"high\""));
        assert!(!lines.iter().any(|l| l.starts_with("PROMPT:")), "switch-only recovery must not start a prompt");
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn failed_recovered_switch_before_successful_prompt_stays_visible_in_error() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-failed-recovered-switch-error-survives";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");
        let rem = Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned());
        remember_in(&hosted_path, rem).unwrap();

        let followup = queue::make_as(crate::send::by_codealong("Follow-up after failed switch"), Some(QueueAuthor::Codealong));
        let carried = super::super::handover::HandedRecoveredQueue {
            key: key.clone(),
            account: acct.into(),
            id: "s1".into(),
            cwd: dir.to_string_lossy().into_owned(),
            queue: vec![followup],
            priority_next: Vec::new(),
            priority_next_ids: Vec::new(),
            returned: Vec::new(),
            clear_turn_began: None,
            pending_turn_mark: None,
            dispatch_idle_priority: true,
            pending_model: Some("opus".into()),
            pending_effort: None,
            ..Default::default()
        };

        let log = dir.join("failed-switch.log");
        let opts = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) printf 'RESUME\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/set_config_option"'*) printf 'SET_ERR\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{{\"code\":-32603,\"message\":\"model switch rejected\"}}}}";; *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            log.display(),
            opts.replace('"', r#"\""#),
            log.display(),
            log.display(),
        );
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let cold = load_remembered_in(&hosted_path, 2000)[0].clone().into_hosted(2000);
        state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold });
        let a_cfg = account(acct, "antigravity");
        assert_eq!(super::super::handover::take_over_recovered_queues_with(vec![carried], false), 1);
        assert_eq!(super::super::handover::flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_cfg.clone())), 1);

        wait_until("prompt succeeds after rejected switch", 5, || {
            std::fs::read_to_string(&log).is_ok_and(|s| s.contains("PROMPT:")) && !state().sessions[&key].running
        });
        let err = state().sessions[&key].error.clone();
        assert!(
            err.as_deref().is_some_and(|e| e.contains("Queued switch failed") && e.contains("model switch rejected")),
            "failed recovered switch error must remain visible after successful prompt: {err:?}"
        );
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn adapter_cancelled_turn_preserves_cancellation_and_fifo_for_delayed_extension_prompt_required() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-ext-adapter-cancelled-prompt-required";
        let dir = store::test_dir(acct);
        let saw_steer = dir.join("saw_steer");
        let steer_gate = dir.join("steer_gate");
        let cancel_gate = dir.join("cancel_gate");
        // Adapter holds Turn 1's `session/prompt`, receives `_session/steering`, replies
        // `stopReason: "cancelled"` for Turn 1 when `cancel_gate` appears (adapter-originated
        // cancellation without user Stop), then replies `{"outcome":"promptRequired"}` once
        // `steer_gate` appears.
        let script = format!(
            r#"
parent=$$
while IFS= read -r line; do
    printf '%s\n' "$line" >> "$1"
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/prompt"'*)
            (
                while [ ! -f '{cancel_gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
                if [ -f '{cancel_gate}' ]; then
                    echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"cancelled\"}}}}"
                fi
            ) &
            ;;
        *'"method":"_session/steering"'*)
            : > '{saw_steer}'
            (
                while [ ! -f '{steer_gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
                if [ -f '{steer_gate}' ]; then
                    echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"outcome\":\"promptRequired\"}}}}"
                fi
            ) &
            ;;
    esac
done
"#,
            cancel_gate = cancel_gate.display(),
            saw_steer = saw_steer.display(),
            steer_gate = steer_gate.display(),
        );
        let key = key_of(Harness::Claude, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = claude_steer_caps();
        state().sessions.insert(key.clone(), Hosted { account: acct.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, ..Default::default() });
        let a = account(acct, "claude");

        // Hold `run_turn_loop` right after `finish_request` returns so the worker cannot drain
        // `h.queue` before `_session/steering`'s `promptRequired` reply is processed.
        let (worker_tx, worker_rx) = mpsc::channel();
        super::super::remember::pause_after_prompt(&key, worker_rx);

        send(&a, &key, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded", 10, || state().sessions[&key].prompt_id.is_some());
        let _qa = send(&a, &key, "Draft A", None).unwrap().queued.unwrap();
        let qb = send(&a, &key, "Steered B", None).unwrap().queued.unwrap();

        let a_bg = a.clone();
        let key_bg = key.clone();
        let q_bg = qb.clone();
        let steer_t = std::thread::spawn(move || steer_queued(&a_bg, &key_bg, &q_bg, None));
        wait_until("adapter saw extension steer", 10, || saw_steer.exists());

        // Adapter reports `stopReason: "cancelled"` on Turn 1 -> reader marks BOTH `CANCELLED` and
        // `SETTLED` while `run_turn_loop` stays paused before draining `Draft A`.
        std::fs::write(&cancel_gate, "go").unwrap();
        wait_until("reader marked turn cancelled and settled", 10, || {
            state().sessions[&key].turn.as_ref().is_some_and(|t| t.is_cancelled() && t.is_settled())
        });

        // Release `{"outcome":"promptRequired"}` while the worker is still paused: `steer_queued`
        // must see the cancelled claim, return the stopped-turn error, drain `Draft A` ahead of
        // `Steered B` (`[Draft A, Steered B]`), and NOT start a second `session/prompt`.
        std::fs::write(&steer_gate, "go").unwrap();
        let err = steer_t.join().unwrap().unwrap_err().to_string();
        assert!(err.contains("stopped"), "promptRequired after cancelled turn must return stopped-turn error: {err}");
        let mid_returned: Vec<String> = state().sessions[&key].returned.iter().map(|m| m.text.clone()).collect();
        assert_eq!(mid_returned, vec!["Draft A", "Steered B"], "flushing cancelled steer before worker drains must keep [A, B] FIFO order");

        // Now release the worker and verify final state keeps `[Draft A, Steered B]` and 1 prompt.
        let _ = worker_tx.send(());
        wait_until("cancelled turn finishes", 10, || !state().sessions[&key].running);
        let prompt_count = heard(&dir).iter().filter(|l| l.contains(r#""method":"session/prompt""#)).count();
        assert_eq!(prompt_count, 1, "delayed promptRequired after adapter-cancelled turn must not send a second prompt");
        let returned: Vec<String> = state().sessions[&key].returned.iter().map(|m| m.text.clone()).collect();
        assert_eq!(returned, vec!["Draft A", "Steered B"]);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn reader_end_turn_then_eof_and_rollback_restore_mark_claim_settled_before_let_go() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));

        // Part A: drive through real `send` -> `run_turn_loop` with the turn worker gated after
        // `finish_request` so it cannot reach line 1615 while the adapter replies `end_turn` and
        // immediately exits (EOF). `run_turn_loop`'s production `AnswerHook` marks `Claim` settled
        // on the reader thread BEFORE EOF calls `stopped()` -> `let_go()` -> `persist_let_go()`.
        let acct = "test-reader-end-turn-then-eof";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let script = r#"
while IFS= read -r line; do
    printf '%s\n' "$line" >> "$1"
    id=$(printf '%s' "$line" | sed -n 's/^{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/prompt"'*)
            echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"stopReason\":\"end_turn\"}}"
            exit 0
            ;;
    esac
done
"#;
        let key = key_of(Harness::Antigravity, acct, "s1");
        let _ag = stand_in(acct, script, &dir);
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        let a = account(acct, "antigravity");
        let (worker_tx, worker_rx) = mpsc::channel();
        super::super::remember::pause_after_prompt(&key, worker_rx);

        send(&a, &key, "turn 1", None).unwrap();

        // Wait until `let_go` detached the session AND `persist_let_go` cleared disk `turn: None`
        // while the turn worker is STILL paused before line 1615.
        wait_until("reader processed end_turn then EOF and persisted Done", 10, || {
            let st = state();
            let detached = !st.agents.contains_key(acct) && !st.sessions[&key].running;
            drop(st);
            if !detached {
                return false;
            }
            let _sync = lock_turn_sync();
            load_remembered_in(&hosted_path, 5000).first().is_some_and(|r| r.turn.is_none())
        });
        assert_eq!(state().sessions[&key].cut_off, None, "completed turn exiting on EOF before worker runs must not set cut_off");
        assert!(state().sessions[&key].not_cut_off.is_some());
        let _ = worker_tx.send(());
        cleanup(acct, &key, &dir);

        // Part B: `rollback_prompt_steer` restoring an already-finished previous turn marks
        // `prep.prev_turn` settled synchronously before releasing `state()` / spawning `Settled`.
        let acct2 = "test-rollback-restore-marks-settled";
        let dir2 = store::test_dir(acct2);
        let key2 = key_of(Harness::Antigravity, acct2, "s1");
        let ag2 = stand_in(acct2, "while IFS= read -r _; do :; done", &dir2);
        *ag2.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        let prev_turn = Claim::already_sent();
        state().sessions.insert(
            key2.clone(),
            Hosted {
                account: acct2.into(),
                id: "s1".into(),
                cwd: dir2.to_string_lossy().into_owned(),
                loaded: true,
                running: true,
                turn: Some(prev_turn.clone()),
                prompt_id: Some(15),
                since: 1000,
                ..Default::default()
            },
        );
        let prep = {
            let mut st = state();
            let h = st.sessions.get_mut(&key2).unwrap();
            let p = prep_prompt_steer_direct(h, ag2.lease(), queue::make_as("Direct B".into(), Some(QueueAuthor::User))).unwrap();
            h.superseded = None;
            p
        };
        let _ = prompt::rollback_prompt_steer(&key2, &prep, anyhow!("rejected"), Some(Ok(json!({ "stopReason": "end_turn" }))), None, false).unwrap_err();
        assert!(prev_turn.is_settled(), "rollback_prompt_steer must mark restored finished claim settled immediately");
        wait_until("settled turn finishes", 10, || !state().sessions[&key2].running);
        cleanup(acct2, &key2, &dir2);
    }

    #[test]
    fn refusal_followed_by_eof_with_worker_winning_does_not_mark_cut_off() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-refusal-then-eof-worker-wins";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let gate = dir.join("gate");
        let script = format!(
            r#"
parent=$$
while IFS= read -r line; do
    printf '%s\n' "$line" >> "$1"
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/prompt"'*)
            while [ ! -f '{gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{{\"code\":-32603,\"message\":\"refused\"}}}}"
            exit 0
            ;;
    esac
done
"#,
            gate = gate.display(),
        );
        let key = key_of(Harness::Antigravity, acct, "s1");
        let _ag = stand_in(acct, &script, &dir);
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        let a = account(acct, "antigravity");

        send(&a, &key, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded", 10, || state().sessions[&key].prompt_id.is_some());
        let _qa = send(&a, &key, "Queued A", None).unwrap().queued.unwrap();

        // Remove `ag` from `state().agents` before releasing the refusal + EOF so `stopped()`
        // cannot beat `run_turn_loop`: the worker wins finalization while `ag.client.is_closed()`.
        state().agents.remove(acct);
        std::fs::write(&gate, "go").unwrap();
        wait_until("worker finishes refused turn after EOF", 10, || !state().sessions[&key].running);
        let _sync = lock_turn_sync();
        assert_eq!(state().sessions[&key].cut_off, None, "JSON-RPC refusal followed by EOF must not record cut_off when worker wins");
        let rows = load_remembered_in(&hosted_path, 5000);
        assert_eq!(rows[0].turn, None, "refusal followed by EOF must clear active turn marker on disk");
        assert_eq!(rows[0].returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["Queued A"]);
        drop(_sync);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn resolve_starting_sent_after_persist_let_go_retries_transient_write_failure() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-resolve-after-let-go-retries";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");
        let turn = Claim::default();
        assert!(turn.send());
        let starting = queue::make_as("Delivered prompt".into(), Some(QueueAuthor::User));
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                running: true,
                turn: Some(turn.clone()),
                since: 1000,
                starting_prompt: Some(queue::StartingPrompt::new(starting, Some(turn.clone()))),
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        queue::mark_starting_in_flight(&key, &turn, Some(1000), None).unwrap();

        // Opposite lock order: `let_go` + `persist_let_go` run and release `TURN_SYNC` BEFORE
        // `resolve_starting_sent` acquires it (still leaving `in_flight` on disk in `returned`).
        let detached = {
            let mut st = state();
            super::super::let_go(&mut st, acct)
        };
        super::super::remember::persist_let_go(detached);
        assert_eq!(
            load_remembered_in(&hosted_path, 5000)[0].returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(),
            vec!["Delivered prompt"],
        );

        // Now `resolve_starting_sent` runs after `turn` already detached, hits a one-shot transient
        // write failure, and MUST retry immediately so the delivered prompt is cleared from disk!
        super::super::remember::set_write_queue_hook(hosted_path.clone(), Some(Box::new(|| Some(Err(anyhow!("one-shot failure after let_go"))))));
        queue::resolve_starting_sent(&key, &turn, 42, 0);
        let _sync = lock_turn_sync();
        assert!(!super::super::remember::has_unflushed_queue(&key));
        assert!(load_remembered_in(&hosted_path, 5000)[0].returned.is_empty(), "detached resolve_starting_sent must retry and clear delivered prompt on disk");
        drop(_sync);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn steer_refused_then_eof_sets_settled_only_when_predecessor_already_settled() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));

        // Part A: live steer `-32603` + EOF when predecessor ALREADY settled vs STILL pending.
        for prev_already_settled in [true, false] {
            let suffix = if prev_already_settled { "settled-prev" } else { "pending-prev" };
            let acct = format!("test-live-steer-refused-eof-{suffix}");
            let dir = store::test_dir(&acct);
            let hosted_path = dir.join("hosted.json");
            let active = dir.join("active");
            let script = format!(
                r#"
while IFS= read -r line; do
    printf '%s\n' "$line" >> "$1"
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/prompt"'*)
            if [ -f '{active}' ]; then
                echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{{\"code\":-32603,\"message\":\"rejected\"}}}}"
                exit 0
            else
                printf '%s' "$id" > '{active}'
            fi
            ;;
    esac
done
"#,
                active = active.display(),
            );
            let key = key_of(Harness::Antigravity, &acct, "s1");
            let ag = stand_in(&acct, &script, &dir);
            *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
            state().sessions.insert(
                key.clone(),
                Hosted {
                    account: acct.clone(),
                    id: "s1".into(),
                    cwd: dir.to_string_lossy().into_owned(),
                    loaded: true,
                    remembered: true,
                    remembered_file: Some(hosted_path.clone()),
                    ..Default::default()
                },
            );
            let a = account(&acct, "antigravity");
            send(&a, &key, "turn 1", None).unwrap();
            wait_until("turn 1 prompt_id recorded", 10, || state().sessions[&key].prompt_id.is_some());

            let prep = {
                let mut st = state();
                let h = st.sessions.get_mut(&key).unwrap();
                if prev_already_settled {
                    h.turn.as_ref().unwrap().mark_settled();
                }
                prep_prompt_steer_direct(h, ag.lease(), queue::make_as("Direct B".into(), Some(QueueAuthor::User))).unwrap()
            };
            let new_turn = prep.new_turn.clone();
            let dir_bg = dir.clone();
            let key_bg = key.clone();
            let t = std::thread::spawn(move || finish_prompt_steer(&key_bg, "Direct B", prep, None, Duration::from_secs(5), &dir_bg, &dir_bg));
            wait_until("adapter exited after refusing steer", 10, || !state().agents.contains_key(&acct) && !state().sessions[&key].running);
            let _ = t.join();
            if prev_already_settled {
                assert!(new_turn.is_settled(), "refused steer + EOF with already-settled predecessor must mark new_turn settled");
                assert_eq!(state().sessions[&key].cut_off, None, "refused steer + EOF with settled predecessor must not set cut_off");
            } else {
                assert!(!new_turn.is_settled(), "refused steer + EOF with still-pending predecessor must keep cut-off behavior");
                assert!(state().sessions[&key].cut_off.is_some(), "still-pending predecessor must retain cut_off on EOF");
            }
            cleanup(&acct, &key, &dir);
        }

        // Part B: resumed steer (`take_over` via `from_handed_watched`) with `snap.prev_outcome = end_turn`
        // receiving `-32603` + EOF before `resume_turn` runs must mark `turn` settled and avoid `cut_off`.
        if crate::os::procs::supports_pipe_handover() {
            let acct = "test-resumed-steer-refused-eof";
            let dir = store::test_dir(acct);
            let hosted_path = dir.join("hosted.json");
            let gate = dir.join("gate");
            let script = format!(
                r#"
parent=$$
while IFS= read -r line; do
    printf '%s\n' "$line" >> "$1"
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/prompt"'*)
            (
                while [ ! -f '{gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
                if [ -f '{gate}' ]; then
                    echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{{\"code\":-32603,\"message\":\"resumed refused\"}}}}"
                    kill -TERM "$parent" 2>/dev/null || true
                fi
            ) &
            ;;
    esac
done
"#,
                gate = gate.display(),
            );
            let key = key_of(Harness::Antigravity, acct, "s1");
            let ag = stand_in(acct, &script, &dir);
            *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
            let turn = Claim::already_sent();
            let (req_id, _rx) = ag.client.try_start_request_if("session/prompt", json!({ "sessionId": "s1", "prompt": [] }), None, || true).unwrap().unwrap();
            let rec = Arc::new(Mutex::new(HandoffRecovery {
                state: HandoffState::HandedOff,
                direct: Some(queue::make_as("Resumed direct B".into(), Some(QueueAuthor::User))),
                prev_outcome: Some(prompt::SettledOutcome::Ok(json!({ "stopReason": "end_turn" }))),
                ..Default::default()
            }));
            state().sessions.insert(
                key.clone(),
                Hosted {
                    account: acct.into(),
                    id: "s1".into(),
                    cwd: dir.to_string_lossy().into_owned(),
                    loaded: true,
                    running: true,
                    turn: Some(turn.clone()),
                    prompt_id: Some(req_id),
                    since: 1000,
                    steer_recovery: Some((turn, rec)),
                    remembered: true,
                    remembered_file: Some(hosted_path.clone()),
                    ..Default::default()
                },
            );
            note_queue(&key);
            let mut rem = Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned());
            rem.turn = Some(1000);
            remember_in(&hosted_path, rem).unwrap();

            let (handed, _) = super::super::handover::hand_over_with(|n| n == acct);
            assert_eq!(handed.len(), 1);
            state().sessions.remove(&key);
            let (worker_tx, worker_rx) = mpsc::channel();
            super::super::remember::pause_after_prompt(&key, worker_rx);
            assert_eq!(super::super::handover::take_over(handed), 1);

            std::fs::write(&gate, "go").unwrap();
            wait_until("resumed steer refused + EOF detached via let_go and cleared turn", 10, || {
                let st = state();
                let detached = !st.agents.contains_key(acct) && !st.sessions[&key].running;
                drop(st);
                if !detached {
                    return false;
                }
                let _sync = lock_turn_sync();
                load_remembered_in(&hosted_path, 5000).first().is_some_and(|r| r.turn.is_none())
            });
            assert_eq!(state().sessions[&key].cut_off, None, "resumed steer -32603 + EOF with known prev_outcome must not set cut_off");
            let _ = worker_tx.send(());
            cleanup(acct, &key, &dir);
        }
    }

    #[test]
    fn delayed_let_go_flush_does_not_clobber_newer_turns_pending_done_mark() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-delayed-let-go-reconcile-turn-mark";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");

        // Disk holds newer Turn 2 (`turn = Some(2000)`), and Turn 2's `Done(2000)` write failed,
        // recording `pending_turn_mark = Some((2000, TurnMark::Done))` in `UNFLUSHED_QUEUES`.
        let mut rem = Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned());
        rem.turn = Some(2000);
        remember_in(&hosted_path, rem).unwrap();
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        super::super::remember::set_write_queue_hook(hosted_path.clone(), Some(Box::new(|| Some(Err(anyhow!("turn 2 done write failed"))))));
        {
            let sync = lock_turn_sync();
            super::super::remember::note_queue_and_turn_locked(&sync, &key, Some((2000, TurnMark::Done)));
        }
        assert!(super::super::remember::has_unflushed_queue(&key));
        assert_eq!(load_remembered_in(&hosted_path, 5000)[0].turn, Some(2000));

        // Now disk recovers and a delayed `persist_let_go` from older Turn 1 (`1000`) runs:
        // reconciliation must keep newer `Done(2000)` over stale `Done(1000)` so Turn 2 is cleared!
        super::super::remember::set_write_queue_hook(hosted_path.clone(), None);
        super::super::remember::persist_let_go(vec![(key.clone(), Some((1000, TurnMark::Done)), false)]);
        assert!(!super::super::remember::has_unflushed_queue(&key));
        assert_eq!(load_remembered_in(&hosted_path, 5000)[0].turn, None, "delayed older Done(1000) must not clobber newer pending Done(2000)");
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn cold_idle_worker_preserves_dequeued_prompt_when_handover_starts_before_capture() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-cold-idle-handover-before-capture";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");
        let rem = Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned());
        remember_in(&hosted_path, rem).unwrap();

        let auto_msg = queue::make_as(crate::send::by_codealong("Single automated prompt pre-capture"), Some(QueueAuthor::Codealong));
        let carried = super::super::handover::HandedRecoveredQueue {
            key: key.clone(),
            account: acct.into(),
            id: "s1".into(),
            cwd: dir.to_string_lossy().into_owned(),
            queue: vec![auto_msg.clone()],
            priority_next: Vec::new(),
            priority_next_ids: vec![auto_msg.id.clone()],
            returned: Vec::new(),
            clear_turn_began: None,
            pending_turn_mark: None,
            dispatch_idle_priority: true,
            pending_model: None,
            pending_effort: None,
            ..Default::default()
        };
        let cold = load_remembered_in(&hosted_path, 2000)[0].clone().into_hosted(2000);
        state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold });
        assert_eq!(super::super::handover::take_over_recovered_queues_with(vec![carried], false), 1);

        let (parked_tx, parked_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        super::super::handover::set_after_cold_idle_dequeue_hook(
            key.clone(),
            Some(Box::new(move || {
                let _ = parked_tx.send(());
                let _ = release_rx.recv_timeout(Duration::from_secs(5));
            })),
        );
        let a_cfg = account(acct, "antigravity");
        let a_first = a_cfg.clone();
        assert_eq!(super::super::handover::flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_first.clone())), 1);
        parked_rx.recv_timeout(Duration::from_secs(5)).expect("worker parked after dequeue");

        // Handover begins BEFORE `hand_over_with` acquires `TURN_SYNC` and marks `carried_by_handover`.
        // Clear `dispatch_idle` before releasing so observing `dispatch_idle == true` proves the worker
        // ran its `send_held` failure handler and preserved `h.steering` + `ACTIVE_IDLE_DISPATCH`.
        let ho_guard = super::super::handover::enter_handing_over_account_for_test(acct);
        state().sessions.get_mut(&key).unwrap().dispatch_idle = false;
        let _ = release_tx.send(());
        wait_until("worker finished pre-capture handover backoff", 5, || state().sessions[&key].dispatch_idle);
        assert!(super::super::handover::has_active_idle_dispatch(&key), "ACTIVE_IDLE_DISPATCH must stay intact until captured");
        assert!(state().sessions[&key].steering.is_some(), "h.steering must stay intact until captured");
        assert!(state().sessions[&key].error.is_none());

        drop(ho_guard);
        let (_handed2, recovered2) = super::super::handover::hand_over_with(|a| a == acct);
        assert_eq!(recovered2.len(), 1, "handover must capture prompt preserved by pre-capture backoff");
        assert!(recovered2[0].dispatch_idle_priority);
        assert_eq!(recovered2[0].queue.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec![auto_msg.text.as_str()]);

        let log = dir.join("pre-capture.log");
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{}}}}";; *'"method":"session/prompt"'*) printf '%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            log.display(),
        );
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let cold2 = load_remembered_in(&hosted_path, 3000)[0].clone().into_hosted(3000);
        state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold2 });
        let round_tripped: Vec<super::super::handover::HandedRecoveredQueue> = serde_json::from_str(&serde_json::to_string(&recovered2).unwrap()).unwrap();
        assert_eq!(super::super::handover::take_over_recovered_queues_with(round_tripped, false), 1);
        assert_eq!(super::super::handover::flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_cfg.clone())), 1);
        wait_until("automated prompt runs once on takeover", 5, || {
            std::fs::read_to_string(&log).is_ok_and(|s| s.contains("Single automated prompt pre-capture")) && !state().sessions[&key].running
        });
        assert_eq!(std::fs::read_to_string(&log).unwrap().lines().count(), 1);
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn second_handover_during_slow_resume_preserves_unwritten_automated_prompt() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-handover-during-slow-resume";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");
        let rem = Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned());
        remember_in(&hosted_path, rem).unwrap();

        let auto_msg = queue::make_as(crate::send::by_codealong("Automated prompt during slow resume"), Some(QueueAuthor::Codealong));
        let carried = super::super::handover::HandedRecoveredQueue {
            key: key.clone(),
            account: acct.into(),
            id: "s1".into(),
            cwd: dir.to_string_lossy().into_owned(),
            queue: vec![auto_msg.clone()],
            priority_next: Vec::new(),
            priority_next_ids: vec![auto_msg.id.clone()],
            returned: Vec::new(),
            clear_turn_began: None,
            pending_turn_mark: None,
            dispatch_idle_priority: true,
            pending_model: None,
            pending_effort: None,
            ..Default::default()
        };

        let log1 = dir.join("first.log");
        let saw_resume = dir.join("saw_resume");
        let resume_gate = dir.join("resume_gate");
        let script1 = format!(
            r#"
parent=$$
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/resume"'*)
            printf 'RESUME\n' >> '{log}'
            : > '{saw}'
            while [ ! -f '{gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{}}}}"
            ;;
        *'"method":"session/prompt"'*)
            printf 'PROMPT:%s\n' "$line" >> '{log}'
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
            ;;
    esac
done
"#,
            log = log1.display(),
            saw = saw_resume.display(),
            gate = resume_gate.display(),
        );
        let ag1 = stand_in(acct, &script1, &dir);
        *ag1.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let cold = load_remembered_in(&hosted_path, 2000)[0].clone().into_hosted(2000);
        state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold });
        let a_cfg = account(acct, "antigravity");
        let a_first = a_cfg.clone();
        assert_eq!(super::super::handover::take_over_recovered_queues_with(vec![carried], false), 1);
        assert_eq!(super::super::handover::flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_first.clone())), 1);
        wait_until("slow session/resume entered", 5, || saw_resume.exists() && state().sessions[&key].running && state().sessions[&key].loading > 0);

        // Second handover while `session/resume` outlasts `CONTROL_WAIT` skips the adapter and MUST
        // carry the still-unwritten automated prompt in `recovered2`.
        assert!(super::super::handover::any_running());
        let (handed2, recovered2) = super::super::handover::hand_over_with(|a| a == acct);
        assert!(handed2.is_empty(), "adapter mid-resume must be skipped");
        assert_eq!(recovered2.len(), 1, "unwritten automated prompt during slow resume must be carried");
        assert!(recovered2[0].dispatch_idle_priority);
        assert_eq!(recovered2[0].queue.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec![auto_msg.text.as_str()]);

        // Release old resume and tear down the skipped adapter (as `exec` does): old worker must
        // abort without writing `session/prompt`.
        std::fs::write(&resume_gate, "go").unwrap();
        ag1.client.abort();
        wait_until("old worker exits without sending prompt", 5, || !state().sessions[&key].running && state().sessions[&key].loading == 0);
        let first_log = std::fs::read_to_string(&log1).unwrap_or_default();
        assert!(!first_log.contains("PROMPT:"), "old worker must not write session/prompt after carryover: {first_log}");
        drop(ag1);
        state().agents.remove(acct);

        // Replacement server takes over `recovered2` and runs the automated prompt ONCE.
        let log2 = dir.join("second.log");
        let script2 = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{}}}}";; *'"method":"session/prompt"'*) printf '%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            log2.display(),
        );
        let ag2 = stand_in(acct, &script2, &dir);
        *ag2.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let cold2 = load_remembered_in(&hosted_path, 3000)[0].clone().into_hosted(3000);
        state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold2 });
        let round_tripped: Vec<super::super::handover::HandedRecoveredQueue> = serde_json::from_str(&serde_json::to_string(&recovered2).unwrap()).unwrap();
        assert_eq!(super::super::handover::take_over_recovered_queues_with(round_tripped, false), 1);
        assert_eq!(super::super::handover::flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_cfg.clone())), 1);
        wait_until("carried automated prompt runs once", 5, || {
            std::fs::read_to_string(&log2).is_ok_and(|s| s.contains("Automated prompt during slow resume")) && !state().sessions[&key].running
        });
        assert_eq!(std::fs::read_to_string(&log2).unwrap().lines().count(), 1);
        drop(ag2);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn handed_idle_session_flushes_pending_done_turn_mark_on_take_over() {
        if !crate::os::procs::supports_pipe_handover() {
            return;
        }
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-handed-idle-pending-done-mark";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");

        let mut rem = Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned());
        rem.turn = Some(1000);
        remember_in(&hosted_path, rem).unwrap();
        let ag = stand_in(acct, "while IFS= read -r _; do :; done", &dir);
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                running: false,
                since: 1000,
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        // Simulate a failed `TurnMark::Done(1000)` write so `UNFLUSHED_QUEUES` holds `pending_turn_mark`.
        super::super::remember::set_write_queue_hook(hosted_path.clone(), Some(Box::new(|| Some(Err(anyhow!("disk full on turn end"))))));
        {
            let sync = lock_turn_sync();
            super::super::remember::note_queue_and_turn_locked(&sync, &key, Some((1000, TurnMark::Done)));
        }
        assert!(super::super::remember::has_unflushed_queue(&key));
        assert_eq!(load_remembered_in(&hosted_path, 2000)[0].turn, Some(1000));

        // Hand over the live adapter: single-owner filtering excludes `key` from `recovered`, so
        // `HandedSession` itself must carry `pending_turn_mark`.
        let (handed, recovered) = super::super::handover::hand_over_with(|n| n == acct);
        assert_eq!(handed.len(), 1);
        assert!(recovered.is_empty(), "single-owner loaded idle session must not duplicate into recovered");
        drop(ag);

        // Disk recovers, new server takes over `handed`: `take_over` must flush `TurnMark::Done(1000)`.
        super::super::remember::set_write_queue_hook(hosted_path.clone(), None);
        super::super::remember::clear_unflushed_queue(&key);
        state().sessions.remove(&key);
        assert_eq!(super::super::handover::take_over(handed), 1);

        let rows = load_remembered_in(&hosted_path, 3000);
        assert_eq!(rows[0].turn, None, "take_over must flush carried pending_turn_mark Done(1000) to disk");
        assert_eq!(rows[0].clone().into_hosted(3000).cut_off, None, "cold reload after take_over must not resurrect stale cut_off");
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn unreused_handed_idle_session_preserves_and_dispatches_automated_prompt_and_switch() {
        if !crate::os::procs::supports_pipe_handover() {
            return;
        }
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-unreused-handed-idle-dispatch";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");
        let rem = Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned());
        remember_in(&hosted_path, rem).unwrap();

        let ag = stand_in(acct, "while IFS= read -r _; do :; done", &dir);
        let auto_msg = queue::make_as(crate::send::by_codealong("Unreused handed idle automated prompt"), Some(QueueAuthor::Codealong));
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                running: false,
                queue: vec![auto_msg.clone()],
                pending_model: Some("opus".into()),
                dispatch_idle: true,
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        let (mut handed, recovered) = super::super::handover::hand_over_with(|n| n == acct);
        assert_eq!(handed.len(), 1);
        assert!(recovered.is_empty());
        drop(ag);

        // Simulate un-reattachable pipes (`stdin_fd = -1, stdout_fd = -1, pid = 0`) after closing
        // the old descriptors so `take_over_with` falls through to `restore_unreused_sessions_with`.
        let h0 = &mut handed[0];
        for fd in [&mut h0.stdin_fd, &mut h0.stdout_fd] {
            if *fd >= 0 {
                unsafe { crate::os::pty::close(*fd) };
                *fd = -1;
            }
        }
        h0.pid = 0;

        state().sessions.remove(&key);
        assert_eq!(super::super::handover::take_over_with(handed, false), 0);
        assert_eq!(super::super::handover::pending_idle_dispatch_keys(|a| a == acct), vec![key.clone()]);
        {
            let h = &state().sessions[&key];
            assert_eq!(h.pending_model.as_deref(), Some("opus"), "unreused restore must preserve pending_model");
            assert_eq!(h.queue.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec![auto_msg.text.as_str()]);
            assert!(h.dispatch_idle);
        }

        let log = dir.join("unreused-idle.log");
        let opts = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) printf 'RESUME\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/set_config_option"'*) printf 'SET:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            log.display(),
            opts.replace('"', r#"\""#),
            log.display(),
            opts.replace('"', r#"\""#),
            log.display(),
        );
        let ag2 = stand_in(acct, &script, &dir);
        *ag2.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let a_cfg = account(acct, "antigravity");
        assert_eq!(super::super::handover::flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_cfg.clone())), 1);
        wait_until("unreused idle switch and automated prompt complete", 5, || {
            !state().sessions[&key].running && std::fs::read_to_string(&log).is_ok_and(|s| s.lines().count() >= 3)
        });
        let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
        assert_eq!(lines.len(), 3, "expected RESUME, SET, PROMPT: {lines:?}");
        assert_eq!(lines[0], "RESUME");
        assert!(lines[1].starts_with("SET:") && lines[1].contains("\"value\":\"opus\""));
        assert!(lines[2].starts_with("PROMPT:") && lines[2].contains("Unreused handed idle automated prompt"));
        drop(ag2);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn switch_only_recovery_serializes_concurrent_send_behind_single_resume_and_switch() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-switch-only-serializes-send";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");
        let rem = Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned());
        remember_in(&hosted_path, rem).unwrap();

        let carried = super::super::handover::HandedRecoveredQueue {
            key: key.clone(),
            account: acct.into(),
            id: "s1".into(),
            cwd: dir.to_string_lossy().into_owned(),
            queue: Vec::new(),
            priority_next: Vec::new(),
            priority_next_ids: Vec::new(),
            returned: Vec::new(),
            clear_turn_began: None,
            pending_turn_mark: None,
            dispatch_idle_priority: true,
            pending_model: Some("opus".into()),
            pending_effort: None,
            ..Default::default()
        };

        let log = dir.join("switch-only-send.log");
        let saw_resume = dir.join("saw_resume");
        let resume_gate = dir.join("resume_gate");
        let opts = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;
        let script = format!(
            r#"
parent=$$
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/resume"'*)
            printf 'RESUME\n' >> '{log}'
            : > '{saw}'
            while [ ! -f '{gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts}}}}}"
            ;;
        *'"method":"session/set_config_option"'*)
            printf 'SET:%s\n' "$line" >> '{log}'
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
            saw = saw_resume.display(),
            gate = resume_gate.display(),
            opts = opts.replace('"', r#"\""#),
        );
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let cold = load_remembered_in(&hosted_path, 2000)[0].clone().into_hosted(2000);
        state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold });
        let a_cfg = account(acct, "antigravity");
        let a_first = a_cfg.clone();
        assert_eq!(super::super::handover::take_over_recovered_queues_with(vec![carried], false), 1);
        assert_eq!(super::super::handover::flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_first.clone())), 1);
        wait_until("switch-only session/resume entered", 5, || saw_resume.exists());

        // Ordinary `send` arrives while switch-only recovery is mid-resume: it must queue behind
        // the switch-only owner rather than launching a second `session/resume` or racing `set_config_option`.
        let sent = send(&a_cfg, &key, "Concurrent ordinary prompt", None).unwrap();
        assert!(sent.queued.is_some(), "ordinary send during switch-only resume must queue behind it");

        std::fs::write(&resume_gate, "go").unwrap();
        wait_until("switch and queued prompt complete", 5, || {
            !state().sessions[&key].running && std::fs::read_to_string(&log).is_ok_and(|s| s.lines().count() >= 3)
        });
        let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
        assert_eq!(lines.len(), 3, "expected single RESUME, SET, then PROMPT: {lines:?}");
        assert_eq!(lines[0], "RESUME");
        assert!(lines[1].starts_with("SET:") && lines[1].contains("\"value\":\"opus\""));
        assert!(lines[2].starts_with("PROMPT:") && lines[2].contains("Concurrent ordinary prompt"));
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn cold_idle_dequeue_handover_preserves_priority_order_for_multiple_prompts() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-cold-idle-dequeue-preserves-priority";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");
        let rem = Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned());
        remember_in(&hosted_path, rem).unwrap();

        // Priority automated prompt A ahead of ordinary user prompt B: without preserving
        // `priority_next_ids` across the post-dequeue handover, user prompt B would jump ahead of A.
        let prio_a = queue::make_as(crate::send::by_codealong("Priority A"), Some(QueueAuthor::Codealong));
        let user_b = queue::make_as("Ordinary user B".into(), Some(QueueAuthor::User));
        let carried = super::super::handover::HandedRecoveredQueue {
            key: key.clone(),
            account: acct.into(),
            id: "s1".into(),
            cwd: dir.to_string_lossy().into_owned(),
            queue: vec![prio_a.clone(), user_b.clone()],
            priority_next: Vec::new(),
            priority_next_ids: vec![prio_a.id.clone()],
            returned: Vec::new(),
            clear_turn_began: None,
            pending_turn_mark: None,
            dispatch_idle_priority: true,
            pending_model: None,
            pending_effort: None,
            ..Default::default()
        };
        let cold = load_remembered_in(&hosted_path, 2000)[0].clone().into_hosted(2000);
        state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold });
        assert_eq!(super::super::handover::take_over_recovered_queues_with(vec![carried], false), 1);

        let (parked_tx, parked_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        super::super::handover::set_after_cold_idle_dequeue_hook(
            key.clone(),
            Some(Box::new(move || {
                let _ = parked_tx.send(());
                let _ = release_rx.recv_timeout(Duration::from_secs(5));
            })),
        );
        let a_cfg = account(acct, "antigravity");
        let a_first = a_cfg.clone();
        assert_eq!(super::super::handover::flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_first.clone())), 1);
        parked_rx.recv_timeout(Duration::from_secs(5)).expect("worker parked after dequeuing priority A");

        let (_handed2, recovered2) = super::super::handover::hand_over_with(|a| a == acct);
        assert_eq!(recovered2.len(), 1);
        assert!(recovered2[0].priority_next_ids.contains(&prio_a.id), "priority_next_ids must preserve dequeued priority A: {:?}", recovered2[0].priority_next_ids);
        let _ = release_tx.send(());
        wait_until("first worker backed off", 5, || {
            state().sessions.get(&key).is_none_or(|h| h.steering.is_none())
                && !super::super::handover::has_active_idle_dispatch(&key)
                && !super::super::handover::is_idle_dispatch_carried(&key)
        });

        let log = dir.join("priority-order.log");
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{}}}}";; *'"method":"session/prompt"'*) printf '%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            log.display(),
        );
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let cold2 = load_remembered_in(&hosted_path, 3000)[0].clone().into_hosted(3000);
        state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold2 });
        let round_tripped: Vec<super::super::handover::HandedRecoveredQueue> = serde_json::from_str(&serde_json::to_string(&recovered2).unwrap()).unwrap();
        assert_eq!(super::super::handover::take_over_recovered_queues_with(round_tripped, false), 1);
        assert_eq!(super::super::handover::flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_cfg.clone())), 1);

        wait_until("both prompts run in priority order", 5, || {
            !state().sessions[&key].running && std::fs::read_to_string(&log).is_ok_and(|s| s.lines().count() >= 2)
        });
        let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
        assert_eq!(lines.len(), 2, "expected A then B: {lines:?}");
        assert!(lines[0].contains("Priority A"), "priority A must run before ordinary user B: {lines:?}");
        assert!(lines[1].contains("Ordinary user B"), "ordinary user B must run second: {lines:?}");
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn disabled_account_blocks_unloaded_switch_only_recovery_even_with_live_adapter() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-disabled-account-switch-only";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");
        let other_key = key_of(Harness::Antigravity, acct, "s-other");
        let rem = Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned());
        remember_in(&hosted_path, rem).unwrap();

        let log = dir.join("disabled.log");
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); printf '%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{}}}}"; done"#,
            log.display(),
        );
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        // Another session is live on the adapter, while `s1` is unloaded.
        state().sessions.insert(
            other_key.clone(),
            Hosted { account: acct.into(), id: "s-other".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, held: true, ..Default::default() },
        );
        let cold = load_remembered_in(&hosted_path, 2000)[0].clone().into_hosted(2000);
        state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold });

        let carried = super::super::handover::HandedRecoveredQueue {
            key: key.clone(),
            account: acct.into(),
            id: "s1".into(),
            cwd: dir.to_string_lossy().into_owned(),
            queue: Vec::new(),
            priority_next: Vec::new(),
            priority_next_ids: Vec::new(),
            returned: Vec::new(),
            clear_turn_began: None,
            pending_turn_mark: None,
            dispatch_idle_priority: true,
            pending_model: Some("opus".into()),
            pending_effort: None,
            ..Default::default()
        };
        let mut disabled_cfg = account(acct, "antigravity");
        disabled_cfg.disabled = true;
        assert_eq!(super::super::handover::take_over_recovered_queues_with(vec![carried], false), 1);
        assert_eq!(super::super::handover::flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(disabled_cfg.clone())), 1);

        wait_until("disabled-account error recorded", 5, || {
            !super::super::handover::has_active_idle_dispatch(&key) && state().sessions[&key].error.is_some()
        });
        let h = state().sessions[&key].clone();
        assert!(h.pending_model.is_none() && !h.dispatch_idle && !h.running);
        assert!(h.error.as_deref().is_some_and(|e| e.contains("Couldn't apply queued switch after restart")), "expected switch error: {:?}", h.error);
        let logged = std::fs::read_to_string(&log).unwrap_or_default();
        assert!(logged.is_empty(), "disabled account must not send session/resume or set_config_option for unloaded session: {logged}");
        state().sessions.remove(&other_key);
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn switch_only_recovery_preserves_switches_when_handover_starts_before_agent() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-switch-only-handover-before-agent";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");
        let rem = Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned());
        remember_in(&hosted_path, rem).unwrap();

        let carried = super::super::handover::HandedRecoveredQueue {
            key: key.clone(),
            account: acct.into(),
            id: "s1".into(),
            cwd: dir.to_string_lossy().into_owned(),
            queue: Vec::new(),
            priority_next: Vec::new(),
            priority_next_ids: Vec::new(),
            returned: Vec::new(),
            clear_turn_began: None,
            pending_turn_mark: None,
            dispatch_idle_priority: true,
            pending_model: Some("opus".into()),
            pending_effort: Some("high".into()),
            ..Default::default()
        };
        let cold = load_remembered_in(&hosted_path, 2000)[0].clone().into_hosted(2000);
        state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold });
        assert_eq!(super::super::handover::take_over_recovered_queues_with(vec![carried], false), 1);

        let (parked_tx, parked_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        super::super::options::set_before_switch_only_agent_hook(
            key.clone(),
            Some(Box::new(move || {
                let _ = parked_tx.send(());
                let _ = release_rx.recv_timeout(Duration::from_secs(5));
            })),
        );
        let a_cfg = account(acct, "antigravity");
        let a_first = a_cfg.clone();
        assert_eq!(super::super::handover::flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_first.clone())), 1);
        parked_rx.recv_timeout(Duration::from_secs(5)).expect("switch-only worker parked before agent(a)");

        // Handover starts BEFORE `agent(a)` runs and before `hand_over_with` marks `carried_by_handover`.
        let ho_guard = super::super::handover::enter_handing_over_account_for_test(acct);
        state().sessions.get_mut(&key).unwrap().dispatch_idle = false;
        let _ = release_tx.send(());
        wait_until("switch-only worker backed off preserving switches", 5, || {
            !state().sessions[&key].running && state().sessions[&key].dispatch_idle
        });
        assert!(super::super::handover::has_active_idle_dispatch(&key));
        assert_eq!(state().sessions[&key].pending_model.as_deref(), Some("opus"));
        assert_eq!(state().sessions[&key].pending_effort.as_deref(), Some("high"));
        assert!(state().sessions[&key].error.is_none());

        drop(ho_guard);
        let (_handed2, recovered2) = super::super::handover::hand_over_with(|a| a == acct);
        assert_eq!(recovered2.len(), 1, "handover must capture preserved switches");
        assert!(recovered2[0].dispatch_idle_priority);
        assert_eq!(recovered2[0].pending_model.as_deref(), Some("opus"));
        assert_eq!(recovered2[0].pending_effort.as_deref(), Some("high"));

        let log = dir.join("switch-only-handover.log");
        let opts = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"medium"},{"value":"high"}]}]"#;
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) printf 'RESUME\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/set_config_option"'*) printf 'SET:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; esac; done"#,
            log.display(),
            opts.replace('"', r#"\""#),
            log.display(),
            opts.replace('"', r#"\""#),
        );
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let cold2 = load_remembered_in(&hosted_path, 3000)[0].clone().into_hosted(3000);
        state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold2 });
        let round_tripped: Vec<super::super::handover::HandedRecoveredQueue> = serde_json::from_str(&serde_json::to_string(&recovered2).unwrap()).unwrap();
        assert_eq!(super::super::handover::take_over_recovered_queues_with(round_tripped, false), 1);
        assert_eq!(super::super::handover::flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_cfg.clone())), 1);
        wait_until("carried switches applied on replacement", 5, || {
            !super::super::handover::has_active_idle_dispatch(&key) && std::fs::read_to_string(&log).is_ok_and(|s| s.lines().count() >= 3)
        });
        let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
        assert_eq!(lines.len(), 3, "expected RESUME, model SET, effort SET: {lines:?}");
        assert!(lines[1].contains("\"value\":\"opus\"") && lines[2].contains("\"value\":\"high\""));
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn switch_back_to_current_model_during_resume_cancels_inherited_recovered_switch() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-cancel-inherited-switch-during-resume";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");
        let rem = Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned());
        remember_in(&hosted_path, rem).unwrap();

        let auto_msg = queue::make_as(crate::send::by_codealong("Prompt with cancelled inherited switch"), Some(QueueAuthor::Codealong));
        let carried = super::super::handover::HandedRecoveredQueue {
            key: key.clone(),
            account: acct.into(),
            id: "s1".into(),
            cwd: dir.to_string_lossy().into_owned(),
            queue: vec![auto_msg],
            priority_next: Vec::new(),
            priority_next_ids: Vec::new(),
            returned: Vec::new(),
            clear_turn_began: None,
            pending_turn_mark: None,
            dispatch_idle_priority: true,
            pending_model: Some("opus".into()),
            pending_effort: None,
            ..Default::default()
        };

        let log = dir.join("cancel-inherited.log");
        let saw_resume = dir.join("saw_resume");
        let resume_gate = dir.join("resume_gate");
        let opts = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;
        let script = format!(
            r#"
parent=$$
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/resume"'*)
            printf 'RESUME\n' >> '{log}'
            : > '{saw}'
            while [ ! -f '{gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts}}}}}"
            ;;
        *'"method":"session/set_config_option"'*)
            printf 'SET:%s\n' "$line" >> '{log}'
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
            saw = saw_resume.display(),
            gate = resume_gate.display(),
            opts = opts.replace('"', r#"\""#),
        );
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let cold = load_remembered_in(&hosted_path, 2000)[0].clone().into_hosted(2000);
        assert!(cold.options.is_null(), "cold Hosted starts with null options until session/resume answers");
        state().sessions.insert(
            key.clone(),
            Hosted {
                loaded: false,
                held: false,
                remembered_file: Some(hosted_path.clone()),
                ..cold
            },
        );
        let a_cfg = account(acct, "antigravity");
        let a_first = a_cfg.clone();
        assert_eq!(super::super::handover::take_over_recovered_queues_with(vec![carried], false), 1);
        assert_eq!(super::super::handover::flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_first.clone())), 1);
        wait_until("resume parked with inherited switch", 5, || saw_resume.exists());

        // User selects the current model ("sonnet") while cold resume is parked (`h.options` is
        // still null): reconciled once `session/resume` returns `configOptions`, cancelling the
        // inherited "opus" switch so it never applies before `session/prompt`.
        let res = super::super::options::switch(&a_cfg, &key, crate::harness::Switch::Model("sonnet"), None).unwrap();
        assert_eq!(res, super::super::options::Switched::Queued);

        std::fs::write(&resume_gate, "go").unwrap();
        wait_until("turn finishes without opus switch", 5, || {
            !state().sessions[&key].running && std::fs::read_to_string(&log).is_ok_and(|s| s.contains("PROMPT:"))
        });
        let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
        assert_eq!(lines.len(), 2, "expected only RESUME and PROMPT (no SET for cancelled opus): {lines:?}");
        assert_eq!(lines[0], "RESUME");
        assert!(lines[1].starts_with("PROMPT:"));
        assert_eq!(
            super::super::options::current_option(&state().sessions[&key].options, "model").as_deref(),
            Some("sonnet")
        );
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn failed_recovered_switch_error_survives_handover_during_active_prompt() {
        if !crate::os::procs::supports_pipe_handover() {
            return;
        }
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-failed-switch-error-survives-handover";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");
        let rem = Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned());
        remember_in(&hosted_path, rem).unwrap();

        let followup = queue::make_as(crate::send::by_codealong("Prompt handed over after switch error"), Some(QueueAuthor::Codealong));
        let carried = super::super::handover::HandedRecoveredQueue {
            key: key.clone(),
            account: acct.into(),
            id: "s1".into(),
            cwd: dir.to_string_lossy().into_owned(),
            queue: vec![followup],
            priority_next: Vec::new(),
            priority_next_ids: Vec::new(),
            returned: Vec::new(),
            clear_turn_began: None,
            pending_turn_mark: None,
            dispatch_idle_priority: true,
            pending_model: Some("opus".into()),
            pending_effort: None,
            ..Default::default()
        };

        let saw_prompt = dir.join("saw_prompt");
        let prompt_gate = dir.join("prompt_gate");
        let opts = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;
        let script = format!(
            r#"
parent=$$
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/resume"'*)
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts}}}}}"
            ;;
        *'"method":"session/set_config_option"'*)
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{{\"code\":-32603,\"message\":\"model switch rejected\"}}}}"
            ;;
        *'"method":"session/prompt"'*)
            : > '{saw}'
            (
                while [ ! -f '{gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
                if [ -f '{gate}' ]; then
                    echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
                fi
            ) &
            ;;
    esac
done
"#,
            opts = opts.replace('"', r#"\""#),
            saw = saw_prompt.display(),
            gate = prompt_gate.display(),
        );
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let cold = load_remembered_in(&hosted_path, 2000)[0].clone().into_hosted(2000);
        state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold });
        let a_cfg = account(acct, "antigravity");
        assert_eq!(super::super::handover::take_over_recovered_queues_with(vec![carried], false), 1);
        assert_eq!(super::super::handover::flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_cfg.clone())), 1);
        wait_until("prompt active with recorded turn_switch_err", 5, || {
            saw_prompt.exists() && state().sessions[&key].prompt_id.is_some() && state().sessions[&key].turn_switch_err.is_some()
        });

        let (handed, _) = super::super::handover::hand_over_with(|n| n == acct);
        assert_eq!(handed.len(), 1);
        drop(ag);
        state().sessions.remove(&key);
        assert_eq!(super::super::handover::take_over(handed), 1);
        assert!(state().sessions[&key].turn_switch_err.is_some(), "take_over must restore turn_switch_err onto Hosted");

        std::fs::write(&prompt_gate, "go").unwrap();
        wait_until("resumed prompt finishes", 5, || !state().sessions[&key].running);
        let err = state().sessions[&key].error.clone();
        assert!(
            err.as_deref().is_some_and(|e| e.contains("Queued switch failed") && e.contains("model switch rejected")),
            "turn_switch_err must survive handover and appear in h.error after end_turn: {err:?}"
        );
        cleanup(acct, &key, &dir);
    }

    /// Hosted bot user messages queued via `send_as_for_bot` emit `Change::UserSent` only when
    /// actually dispatched (via `steer_queued` or post-turn `resolve_starting_sent`), never while
    /// queued, never when unqueued/removed, and never for non-bot or direct sends.
    #[test]
    fn hosted_bot_queued_prompts_emit_user_sent_only_when_dispatched_or_steered() {
        let acct = "test-bot-voice-queue";
        let (dir, key) = setup(acct, Harness::Claude, &steer_script("injected"), claude_steer_caps());
        let a = account(acct, "claude");
        let _ = queue::take_user_sent_spy(&key);

        // Queue a bot user prompt, an unqueued bot user prompt, and a non-bot user prompt.
        let q_steer = super::super::send_as(&a, &key, "Steer bot prompt", None, Some(QueueAuthor::User)).unwrap();
        assert_eq!(super::super::mark_bot_voice(&key, q_steer.queued.as_deref().unwrap()), super::super::BotVoiceMark::Tracked);
        let q_drop = super::super::send_as(&a, &key, "Removed bot prompt", None, Some(QueueAuthor::User)).unwrap();
        assert_eq!(super::super::mark_bot_voice(&key, q_drop.queued.as_deref().unwrap()), super::super::BotVoiceMark::Tracked);
        let q_plain = super::super::send_as(&a, &key, "Non-bot prompt", None, Some(QueueAuthor::User)).unwrap();
        assert!(q_steer.queued.is_some() && q_drop.queued.is_some() && q_plain.queued.is_some());
        assert!(queue::take_user_sent_spy(&key).is_empty(), "queueing must not emit UserSent");

        // Removing a queued bot prompt emits nothing.
        super::super::unqueue(&key, q_drop.queued.as_deref().unwrap()).unwrap();
        assert!(queue::take_user_sent_spy(&key).is_empty(), "unqueueing must not emit UserSent");

        // Steering the queued bot prompt emits UserSent once with its text.
        steer_queued(&a, &key, q_steer.queued.as_deref().unwrap(), None).unwrap();
        let steered = queue::take_user_sent_spy(&key);
        assert_eq!(steered.len(), 1, "{steered:?}");
        assert_eq!(steered[0].0, "Steer bot prompt");

        // Steering a non-bot queued prompt does NOT emit UserSent.
        steer_queued(&a, &key, q_plain.queued.as_deref().unwrap(), None).unwrap();
        assert!(queue::take_user_sent_spy(&key).is_empty(), "non-bot prompt must not emit UserSent");

        // Post-turn dispatch (`take_next_for` -> `resolve_starting_sent`) emits for `held: true, bot_voice: true`
        // and does NOT emit for direct sends (`held: false`).
        let q_next = super::super::send_as(&a, &key, "After turn prompt", None, Some(QueueAuthor::User)).unwrap();
        assert_eq!(super::super::mark_bot_voice(&key, q_next.queued.as_deref().unwrap()), super::super::BotVoiceMark::Tracked);
        let next_turn = Claim::default();
        {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            h.turn = Some(next_turn.clone());
            let popped = queue::take_next_for(h, Some(next_turn.clone()));
            assert_eq!(popped.as_deref(), Some("After turn prompt"));
        }
        queue::resolve_starting_sent(&key, &next_turn, 77, 5_000);
        let dispatched = queue::take_user_sent_spy(&key);
        assert_eq!(dispatched, vec![("After turn prompt".to_string(), 5_000)]);

        // Direct send (`held: false`) does not emit UserSent so ToBot doesn't double-log.
        let direct_turn = Claim::default();
        {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            h.turn = Some(direct_turn.clone());
            let mut direct_msg = queue::make_as("Direct".into(), Some(QueueAuthor::User));
            direct_msg.bot_voice = true;
            h.starting_prompt = Some(queue::StartingPrompt::new(direct_msg, Some(direct_turn.clone())));
        }
        queue::resolve_starting_sent(&key, &direct_turn, 78, 6_000);
        assert!(queue::take_user_sent_spy(&key).is_empty());

        // Already-dispatched ID reports AlreadySent; returned ID reports Dropped.
        assert_eq!(super::super::mark_bot_voice(&key, "acp-q-already-gone"), super::super::BotVoiceMark::AlreadySent);
        {
            let mut st = state();
            st.sessions.get_mut(&key).unwrap().returned.push(QueuedMessage::new("acp-q-returned", 10, "Stopped"));
        }
        assert_eq!(super::super::mark_bot_voice(&key, "acp-q-returned"), super::super::BotVoiceMark::Dropped);

        cleanup(acct, &key, &dir);
    }

    /// Concurrent `session/prompt` steering (`agy acp`) must NOT emit `Change::UserSent` when the
    /// previous turn settles cleanly while the replacement prompt is still awaiting acceptance:
    /// - If Antigravity later rejects the replacement (`-32603`) and `recover_delayed_steer`
    ///   retries it through `resolve_starting_sent`, `UserSent` is emitted exactly ONCE.
    /// - If Stop arrives before the delayed rejection so it returns to drafts (`h.returned`),
    ///   `UserSent` is emitted ZERO times.
    #[test]
    fn prompt_steer_delayed_rejection_emits_user_sent_once_on_retry_and_never_on_return_to_drafts() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));

        // Case 1: clean handoff -> delayed `-32603` rejection -> automatic retry succeeds -> 1 UserSent.
        {
            let acct = "test-agy-bot-voice-retry";
            let dir = store::test_dir(acct);
            let active = dir.join("active");
            let saw_steer = dir.join("saw_steer");
            let prev_gate = dir.join("prev_gate");
            let reject_gate = dir.join("reject_gate");
            let script = agy_delayed_reject_script(&active, &saw_steer, &prev_gate, "end_turn", &reject_gate);
            let key = key_of(Harness::Antigravity, acct, "s1");
            let ag = stand_in(acct, &script, &dir);
            *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
            state().sessions.insert(key.clone(), Hosted { account: acct.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, ..Default::default() });
            let a = account(acct, "antigravity");
            let _ = queue::take_user_sent_spy(&key);

            send(&a, &key, "turn 1", None).unwrap();
            wait_until("turn 1 prompt_id recorded", 10, || state().sessions[&key].prompt_id.is_some());
            let q = super::super::send_as(&a, &key, "Retry bot prompt", None, Some(QueueAuthor::User)).unwrap();
            let qid = q.queued.unwrap();
            assert_eq!(super::super::mark_bot_voice(&key, &qid), super::super::BotVoiceMark::Tracked);

            let (key_bg, id_bg, a_bg) = (key.clone(), qid.clone(), a.clone());
            let t = std::thread::spawn(move || steer_queued(&a_bg, &key_bg, &id_bg, None));
            wait_until("adapter saw steer prompt", 10, || saw_steer.exists());
            std::fs::write(&prev_gate, "go").unwrap();
            t.join().unwrap().unwrap();
            assert!(queue::take_user_sent_spy(&key).is_empty(), "must NOT emit UserSent before replacement prompt is accepted/settled");

            // Now reject the replacement prompt: `recover_delayed_steer` puts it back in the queue
            // and the turn loop retries it once (which ends cleanly with end_turn).
            std::fs::write(&reject_gate, "go").unwrap();
            wait_until("retry finishes cleanly", 10, || !state().sessions[&key].running);
            let sent = queue::take_user_sent_spy(&key);
            assert_eq!(sent.len(), 1, "delayed rejection + retry must emit UserSent exactly once: {sent:?}");
            assert_eq!(sent[0].0, "Retry bot prompt");
            cleanup(acct, &key, &dir);
        }

        // Case 2: clean handoff -> Stop -> delayed `-32603` rejection -> returned to drafts -> 0 UserSent.
        {
            let acct = "test-agy-bot-voice-stop";
            let dir = store::test_dir(acct);
            let active = dir.join("active");
            let saw_steer = dir.join("saw_steer");
            let prev_gate = dir.join("prev_gate");
            let reject_gate = dir.join("reject_gate");
            let script = agy_delayed_reject_script(&active, &saw_steer, &prev_gate, "end_turn", &reject_gate);
            let key = key_of(Harness::Antigravity, acct, "s1");
            let ag = stand_in(acct, &script, &dir);
            *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
            state().sessions.insert(key.clone(), Hosted { account: acct.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, ..Default::default() });
            let a = account(acct, "antigravity");
            let _ = queue::take_user_sent_spy(&key);

            send(&a, &key, "turn 1", None).unwrap();
            wait_until("turn 1 prompt_id recorded", 10, || state().sessions[&key].prompt_id.is_some());
            let q = super::super::send_as(&a, &key, "Stopped bot prompt", None, Some(QueueAuthor::User)).unwrap();
            let qid = q.queued.unwrap();
            assert_eq!(super::super::mark_bot_voice(&key, &qid), super::super::BotVoiceMark::Tracked);

            let (key_bg, id_bg, a_bg) = (key.clone(), qid.clone(), a.clone());
            let t = std::thread::spawn(move || steer_queued(&a_bg, &key_bg, &id_bg, None));
            wait_until("adapter saw steer prompt", 10, || saw_steer.exists());
            std::fs::write(&prev_gate, "go").unwrap();
            t.join().unwrap().unwrap();
            assert!(queue::take_user_sent_spy(&key).is_empty(), "must NOT emit UserSent on clean handoff alone");

            cancel(&key).unwrap();
            std::fs::write(&reject_gate, "go").unwrap();
            wait_until("stopped delayed rejection settles", 10, || !state().sessions[&key].running);
            assert!(queue::take_user_sent_spy(&key).is_empty(), "rejected prompt returned to drafts must emit zero UserSent");
            let returned: Vec<String> = state().sessions[&key].returned.iter().map(|m| m.text.clone()).collect();
            assert_eq!(returned, vec!["Stopped bot prompt"]);
            cleanup(acct, &key, &dir);
        }
    }
}
