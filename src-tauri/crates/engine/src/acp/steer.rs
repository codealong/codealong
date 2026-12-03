//! A message put into the turn a session Codealong runs is taking, where its agent takes that:
//! - `_session/steering {sessionId, prompt, _meta}` (`claude-agent-acp` >= 0.81.2 and `codex-acp`
//!   1.13.1), advertised in `initialize`'s answer as `_meta.steering.supported`, which answers
//!   `injected`, `promptRequired` when the turn had already settled (opt-in via
//!   `_meta.steering.idleBehavior`), `startedNewTurn`, or `failed`; or
//! - a concurrent `session/prompt` (`agy acp`, since 1.5.0), which injects the prompt into the
//!   running turn, supersedes the prior in-flight `session/prompt` (which settles immediately with
//!   `end_turn`), and keeps the new `session/prompt` open as the turn owner (or returns JSON-RPC
//!   `-32603` without superseding the prior prompt if injection fails).
//!
//! Hosted Send now (`can_steer`, `steer_now`, `steer_queued`) requires either an adapter that
//! honors `_meta.steering.idleBehavior = "promptRequired"` (`steer_prompt_required`:
//! `claude-agent-acp` >= 0.81.2 or explicit `_meta.steering.promptRequired: true`) or concurrent
//! `session/prompt` steering (`steer_prompt`, `agy acp`), because older `claude-agent-acp` (e.g.
//! v0.63.0) and `codex-acp` 1.13.1 drop `_meta` and start an untracked detached turn if the
//! active turn ended before injection. `steer` remains available for Codex async-aside answers
//! (`actions/aside.rs`).

use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::handover::AgentLease;
use super::queue::{HeldPrompt, QueueAuthor};
use super::remember::{lock_turn_sync, note_queue_locked, queue_write_for, queue_write_for_opts, try_note_queue, write_queue};
use super::{
    check_not_handing_over, mark_autonomous, note_queue, notify, prompt_blocks_in, queue, retire_if_stale, run_turn_loop, send_held, set, state, Agent, Change, Claim, Hosted, TurnStart,
    HANDING_OVER, REQUEST_TIMEOUT, STEERS, STEERS_PROMPT_REQUIRED,
};
use crate::config::AccountCfg;
use crate::model::{Harness, QueuedMessage};
use crate::rpc;

/// Managed Claude ACP adapter name in `initialize`'s `agentInfo.name`.
const CLAUDE_AGENT_ACP_NAME: &str = "@agentclientprotocol/claude-agent-acp";
/// Minimum `claude-agent-acp` semver verified to honor `_meta.steering.idleBehavior =
/// "promptRequired"` (v0.63.0 ignores `_meta` and starts a detached turn when idle).
const CLAUDE_PROMPT_REQUIRED_MIN: (u64, u64, u64) = (0, 81, 2);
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

/// Records synthetic steering capability flags (`STEERS`, `STEERS_PROMPT_REQUIRED`,
/// `STEERS_PROMPT_REQUIRED_VERIFIED`) on `caps` from an adapter's `initialize` response.
pub(super) fn init_steering_caps(init: &Value, caps: &mut Value) {
    let steers = init.pointer("/_meta/steering/supported").and_then(Value::as_bool) == Some(true);
    let agent_name = init.pointer("/agentInfo/name").and_then(Value::as_str);
    let agent_version = init.pointer("/agentInfo/version").and_then(Value::as_str);
    let claude_verified = agent_name == Some(CLAUDE_AGENT_ACP_NAME) && agent_version.is_some_and(|v| semver_at_least(v, CLAUDE_PROMPT_REQUIRED_MIN));
    let steers_prompt_required = steers && (claude_verified || init.pointer("/_meta/steering/promptRequired").and_then(Value::as_bool) == Some(true));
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
///   proves `claude-agent-acp >= 0.81.2`.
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
    let is_claude = harness == Some(Harness::Claude) || session_keys.iter().any(|k| k.starts_with("claude:"));
    if !is_claude {
        return;
    }
    let prefix = format!("{CLAUDE_AGENT_ACP_NAME}@");
    let verified_pkg = packages.is_some_and(|stamp| {
        stamp
            .split(',')
            .filter_map(|p| p.trim().strip_prefix(&prefix))
            .any(|v| semver_at_least(v, CLAUDE_PROMPT_REQUIRED_MIN))
    });
    if verified_pkg {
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

pub(super) enum NewSteerOutcome {
    Ok,
    Refused(anyhow::Error),
    Uncertain(anyhow::Error),
}

pub(super) enum SteerSignal {
    PreviousSettled,
    NewSettled(NewSteerOutcome),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum HandoffState {
    #[default]
    Pending,
    HandedOff,
    NewFailed,
    TimedOut,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) enum SettledOutcome {
    Ok(Value),
    Err(String),
}

impl SettledOutcome {
    fn from_result(r: &Result<Value>) -> Self {
        match r {
            Ok(v) => Self::Ok(v.clone()),
            Err(e) => Self::Err(format!("{e:#}")),
        }
    }

    fn into_result(self) -> Result<Value> {
        match self {
            Self::Ok(v) => Ok(v),
            Self::Err(s) => Err(anyhow!("{s}")),
        }
    }

    fn is_clean(&self) -> bool {
        matches!(self, Self::Ok(v) if !matches!(v.get("stopReason").and_then(Value::as_str), Some("cancelled" | "refusal" | "max_tokens")))
    }
}

/// Serializable post-handoff steer recovery carried across a server `exec` (`acp/handover.rs`)
/// while the replacement `session/prompt` RPC is still waiting for the adapter.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct SteerRecoverySnapshot {
    pub(super) queued: Option<(HeldPrompt, Vec<String>, Vec<String>)>,
    pub(super) direct: Option<HeldPrompt>,
    pub(super) prev_outcome: Option<SettledOutcome>,
}

#[derive(Debug, Default)]
pub(super) struct HandoffRecovery {
    state: HandoffState,
    queued: Option<(HeldPrompt, Vec<String>, Vec<String>)>,
    /// Retained copy of a reply-box direct steer (`queued == None`) so if the UI clears the draft
    /// after an uncertain or handed-off result and the adapter later explicitly rejects the steer,
    /// the draft returns to `h.returned` exactly once.
    direct: Option<HeldPrompt>,
    /// ID of the `SteerClaim` owned by this prompt steer so timeout/exit cleanup only flushes its
    /// own claim and never touches a newer steer.
    steer_id: Option<String>,
    prev_cancel_gen: u64,
    /// Previous prompt's settlement recorded under this lock by `notify_superseded` so timeout
    /// ownership and settlement cannot race or drop the result.
    prev_settled: Option<Result<Value>>,
    /// Previous prompt's full outcome (`end_turn`, `refusal`, `max_tokens`, `cancelled`, or `Err`)
    /// retained across handoff so a delayed `-32603` rejection recovers both the selected prompt
    /// and the previous turn's outcome.
    prev_outcome: Option<SettledOutcome>,
}

/// Snapshots `rec` for `acp/handover.rs` when a prompt steer has already handed off and still
/// needs recovery data in case the replacement RPC is later rejected after `exec`.
pub(super) fn snapshot_recovery(rec: &Arc<Mutex<HandoffRecovery>>) -> Option<SteerRecoverySnapshot> {
    let r = rec.lock().unwrap_or_else(|e| e.into_inner());
    if r.state == HandoffState::HandedOff && r.prev_outcome.is_some() && (r.queued.is_some() || r.direct.is_some()) {
        Some(SteerRecoverySnapshot {
            queued: r.queued.clone(),
            direct: r.direct.clone(),
            prev_outcome: r.prev_outcome.clone(),
        })
    } else {
        None
    }
}

/// Tracks the superseded turn's unique `Claim` and RPC ID while a prompt-based steer handshake is
/// pending or unresolved after timeout, preventing stale waiters from an earlier adapter process
/// (which also starts JSON-RPC IDs at 1) from matching a newer steer.
#[derive(Clone, Debug)]
pub(super) struct SupersededWait {
    prev_turn: Claim,
    prev_prompt_id: u64,
    recovery: Arc<Mutex<HandoffRecovery>>,
    tx: mpsc::Sender<SteerSignal>,
}

impl SupersededWait {
    fn matches(&self, turn: &Claim, req_id: u64) -> bool {
        self.prev_turn.is(turn) && self.prev_prompt_id == req_id
    }

    pub(super) fn timed_out_steer_id(&self) -> Option<Option<String>> {
        let rec = self.recovery.lock().unwrap_or_else(|e| e.into_inner());
        (rec.state == HandoffState::TimedOut).then(|| rec.steer_id.clone())
    }
}

/// Coordinates ownership of a prompt-based steer's `session/prompt` between `finish_prompt_steer`
/// and the `run_turn_loop` thread awaiting its response.
pub(super) struct SteerHandoff {
    key: String,
    prev_turn: Claim,
    prev_prompt_id: u64,
    new_turn: Claim,
    prev_steer_recovery: Option<(Claim, Arc<Mutex<HandoffRecovery>>)>,
    recovery: Arc<Mutex<HandoffRecovery>>,
    tx: mpsc::Sender<SteerSignal>,
}

impl SteerHandoff {
    /// Rebuilds a post-handoff `SteerHandoff` and live `HandoffRecovery` after server handover
    /// (`acp/handover.rs`) so a delayed `-32603` rejection on the resumed RPC still recovers the
    /// selected prompt and settles the previous turn's outcome.
    pub(super) fn from_handed(key: &str, turn: &Claim, snap: SteerRecoverySnapshot) -> (Self, Arc<Mutex<HandoffRecovery>>) {
        let recovery = Arc::new(Mutex::new(HandoffRecovery {
            state: HandoffState::HandedOff,
            queued: snap.queued,
            direct: snap.direct,
            steer_id: None,
            // Handed-over `Hosted` starts with `cancel_gen = 0` and carries prior Stop in `turn.is_cancelled()`.
            prev_cancel_gen: 0,
            prev_settled: None,
            prev_outcome: snap.prev_outcome,
        }));
        let (tx, _rx) = mpsc::channel();
        (
            Self {
                key: key.to_string(),
                prev_turn: turn.clone(),
                prev_prompt_id: 0,
                new_turn: turn.clone(),
                prev_steer_recovery: None,
                recovery: recovery.clone(),
                tx,
            },
            recovery,
        )
    }

    /// Called by `run_turn_loop` when the steering `session/prompt` settles. Returns `Some(r)` to
    /// run normal end-of-turn cleanup, or `None` when an early error won before handoff (or a
    /// delayed rejection arrived after timeout while the original prompt is still running) so
    /// ownership returns to the previous turn's waiter.
    pub(super) fn on_settled(self, ag: &Agent, raw: std::result::Result<Value, rpc::Failure>) -> Option<Result<Value>> {
        match raw {
            Ok(v) => {
                let st_now = {
                    let mut rec = self.recovery.lock().unwrap_or_else(|e| e.into_inner());
                    if rec.state == HandoffState::Pending {
                        rec.state = HandoffState::HandedOff;
                        HandoffState::Pending
                    } else {
                        rec.state
                    }
                };
                if st_now == HandoffState::Pending {
                    let _ = self.tx.send(SteerSignal::NewSettled(NewSteerOutcome::Ok));
                    clear_recovery_if(&self.key, &self.new_turn);
                } else if st_now == HandoffState::TimedOut {
                    let sync = lock_turn_sync();
                    let cleared = {
                        let mut st = state();
                        let (transitioned, steer_id) = {
                            let mut rec = self.recovery.lock().unwrap_or_else(|e| e.into_inner());
                            if rec.state == HandoffState::TimedOut {
                                rec.state = HandoffState::HandedOff;
                                (true, rec.steer_id.clone())
                            } else {
                                (false, rec.steer_id.clone())
                            }
                        };
                        if let Some(h) = st.sessions.get_mut(&self.key) {
                            clear_matching_recovery(h, &self.new_turn);
                            if transitioned {
                                if h.superseded.as_ref().is_some_and(|s| s.matches(&self.prev_turn, self.prev_prompt_id)) {
                                    h.superseded = None;
                                }
                                flush_matching_steering(h, steer_id.as_deref(), None);
                                true
                            } else {
                                flush_matching_steering(h, steer_id.as_deref(), None)
                            }
                        } else {
                            false
                        }
                    };
                    if cleared {
                        note_queue_locked(&sync, &self.key);
                        drop(sync);
                        notify(Change::Board);
                    }
                } else {
                    clear_recovery_if(&self.key, &self.new_turn);
                }
                Some(Ok(v))
            }
            Err(failure) => {
                let is_refused = matches!(failure, rpc::Failure::Refused(_));
                let err = ag.failure("session/prompt", failure);
                let mut st_now = {
                    let mut rec = self.recovery.lock().unwrap_or_else(|e| e.into_inner());
                    if rec.state == HandoffState::Pending {
                        rec.state = HandoffState::NewFailed;
                        HandoffState::Pending
                    } else {
                        rec.state
                    }
                };
                if st_now == HandoffState::Pending {
                    let outcome = if is_refused { NewSteerOutcome::Refused(err) } else { NewSteerOutcome::Uncertain(err) };
                    let _ = self.tx.send(SteerSignal::NewSettled(outcome));
                    return None;
                }
                if st_now == HandoffState::TimedOut {
                    // Delayed settlement after timeout: synchronize with `notify_superseded` under
                    // `state()` -> `recovery` so Thread 1 and Thread 2 cannot race on `TimedOut`.
                    // If the original prompt is still pending, hand turn ownership back to Thread 1
                    // and restore any explicitly rejected prompt. Even if adapter exit already ran
                    // `let_go` (clearing `running`/`superseded`), flush our matching `h.steering`.
                    let sync = lock_turn_sync();
                    let (restored_prev, flushed_exit, next_state) = {
                        let mut st = state();
                        let (taken, cur_state) = {
                            let mut rec = self.recovery.lock().unwrap_or_else(|e| e.into_inner());
                            if rec.state == HandoffState::TimedOut {
                                rec.state = HandoffState::NewFailed;
                                (Some((rec.queued.take(), rec.direct.take(), rec.steer_id.clone(), rec.prev_cancel_gen)), HandoffState::NewFailed)
                            } else {
                                (None, rec.state)
                            }
                        };
                        if let Some((queued, direct, steer_id, prev_cancel_gen)) = taken {
                            if let Some(h) = st.sessions.get_mut(&self.key) {
                                clear_matching_recovery(h, &self.new_turn);
                                let still_ours = h.running && h.turn.as_ref().is_some_and(|t| t.is(&self.new_turn));
                                let prev_still_pending = h.superseded.as_ref().is_some_and(|s| s.matches(&self.prev_turn, self.prev_prompt_id));
                                if still_ours && prev_still_pending {
                                    h.superseded = None;
                                    if self.new_turn.is_cancelled() {
                                        self.prev_turn.mark_cancelled();
                                    }
                                    h.turn = Some(self.prev_turn.clone());
                                    h.prompt_id = Some(self.prev_prompt_id);
                                    h.steer_recovery = self.prev_steer_recovery.clone();
                                    if is_refused && !h.steering.as_ref().is_some_and(|sc| sc.superseded) {
                                        if let Some((msg, before_ids, after_ids)) = queued {
                                            h.queue_gen = h.queue_gen.wrapping_add(1);
                                            if turn_stopped_or_failed(&Some(self.prev_turn.clone()), prev_cancel_gen, h) {
                                                if !flush_matching_steering(h, steer_id.as_deref(), Some(&msg)) {
                                                    merge_steering_returned(&mut h.returned, Some(&msg), &before_ids, &after_ids, &[]);
                                                }
                                            } else {
                                                flush_matching_steering(h, steer_id.as_deref(), None);
                                                queue::restore_relative(&mut h.queue, msg, &before_ids, &after_ids);
                                            }
                                        } else if let Some(msg) = direct {
                                            h.queue_gen = h.queue_gen.wrapping_add(1);
                                            flush_matching_steering(h, steer_id.as_deref(), None);
                                            merge_steering_returned(&mut h.returned, Some(&msg), &[], &[], &[]);
                                        } else {
                                            flush_matching_steering(h, steer_id.as_deref(), None);
                                        }
                                    } else {
                                        flush_matching_steering(h, steer_id.as_deref(), None);
                                    }
                                    (true, false, cur_state)
                                } else {
                                    let flushed = flush_matching_steering(h, steer_id.as_deref(), None);
                                    (false, flushed, cur_state)
                                }
                            } else {
                                (false, false, cur_state)
                            }
                        } else {
                            (false, false, cur_state)
                        }
                    };
                    if restored_prev {
                        note_queue_locked(&sync, &self.key);
                        drop(sync);
                        notify(Change::Board);
                        return None;
                    }
                    if flushed_exit {
                        note_queue_locked(&sync, &self.key);
                        drop(sync);
                        notify(Change::Board);
                    } else {
                        drop(sync);
                    }
                    st_now = next_state;
                }
                if is_refused && st_now == HandoffState::HandedOff {
                    // Explicit `-32603` rejection arrived after the previous prompt settled and won
                    // handoff (`end_turn`, `refusal`, `max_tokens`, `cancelled`, or `Err`): recover
                    // the rejected prompt (queued or direct) and settle the previous turn's actual
                    // outcome so clean turn ends drain in order and failed turns return drafts.
                    let sync = lock_turn_sync();
                    let (settled_prev, flushed_exit) = {
                        let mut st = state();
                        let recovered = {
                            let mut rec = self.recovery.lock().unwrap_or_else(|e| e.into_inner());
                            rec.prev_outcome.take().map(|prev| (prev, rec.queued.take(), rec.direct.take(), rec.steer_id.clone(), rec.prev_cancel_gen))
                        };
                        if let Some((prev_outcome, queued, direct, steer_id, prev_cancel_gen)) = recovered {
                            if let Some(h) = st.sessions.get_mut(&self.key) {
                                clear_matching_recovery(h, &self.new_turn);
                                let still_ours = h.running && h.turn.as_ref().is_some_and(|t| t.is(&self.new_turn));
                                if still_ours {
                                    let stopped = turn_stopped_or_failed(&Some(self.new_turn.clone()), prev_cancel_gen, h);
                                    let prev_clean = prev_outcome.is_clean();
                                    if h.steering.as_ref().is_some_and(|sc| sc.superseded) {
                                        flush_matching_steering(h, steer_id.as_deref(), None);
                                    } else if let Some((msg, before_ids, after_ids)) = queued {
                                        h.queue_gen = h.queue_gen.wrapping_add(1);
                                        if stopped {
                                            if !flush_matching_steering(h, steer_id.as_deref(), Some(&msg)) {
                                                merge_steering_returned(&mut h.returned, Some(&msg), &before_ids, &after_ids, &[]);
                                            }
                                        } else {
                                            flush_matching_steering(h, steer_id.as_deref(), None);
                                            queue::restore_relative(&mut h.queue, msg, &before_ids, &after_ids);
                                        }
                                    } else if let Some(msg) = direct {
                                        h.queue_gen = h.queue_gen.wrapping_add(1);
                                        flush_matching_steering(h, steer_id.as_deref(), None);
                                        if !stopped && !prev_clean && !h.queue.is_empty() {
                                            h.queue.push(msg);
                                        } else {
                                            merge_steering_returned(&mut h.returned, Some(&msg), &[], &[], &[]);
                                        }
                                    } else {
                                        flush_matching_steering(h, steer_id.as_deref(), None);
                                    }
                                    (Some(prev_outcome.into_result()), false)
                                } else {
                                    let flushed = flush_matching_steering(h, steer_id.as_deref(), None);
                                    (None, flushed)
                                }
                            } else {
                                (None, false)
                            }
                        } else {
                            (None, false)
                        }
                    };
                    if let Some(prev_res) = settled_prev {
                        note_queue_locked(&sync, &self.key);
                        drop(sync);
                        notify(Change::Board);
                        return Some(prev_res);
                    }
                    if flushed_exit {
                        note_queue_locked(&sync, &self.key);
                        drop(sync);
                        notify(Change::Board);
                    } else {
                        drop(sync);
                    }
                }
                let sync = lock_turn_sync();
                let flushed = {
                    let mut st = state();
                    let steer_id = self.recovery.lock().unwrap_or_else(|e| e.into_inner()).steer_id.clone();
                    if let Some(h) = st.sessions.get_mut(&self.key) {
                        clear_matching_recovery(h, &self.new_turn);
                        flush_matching_steering(h, steer_id.as_deref(), None)
                    } else {
                        false
                    }
                };
                if flushed {
                    note_queue_locked(&sync, &self.key);
                    drop(sync);
                    notify(Change::Board);
                }
                Some(Err(err))
            }
        }
    }
}

/// Called by a superseded `run_turn_loop` under `state()` when its `session/prompt` settles:
/// matches both the turn's unique `Claim` and RPC ID, recording the settlement and deciding
/// timeout ownership under the same `recovery` lock so neither timeout nor rejection can lose it.
/// Returns `true` when it cleared a timed-out `h.steering` and the caller should persist `hosted.json`.
pub(super) fn notify_superseded(h: &mut Hosted, turn: &Claim, req_id: Option<u64>, r: Result<Value>) -> bool {
    let Some(prev_id) = req_id else { return false };
    if !h.superseded.as_ref().is_some_and(|s| s.matches(turn, prev_id)) {
        return false;
    }
    let Some(s) = h.superseded.take() else { return false };
    let timed_out_steer_id = {
        let mut rec = s.recovery.lock().unwrap_or_else(|e| e.into_inner());
        if rec.state == HandoffState::TimedOut {
            rec.state = HandoffState::HandedOff;
            rec.prev_outcome = Some(SettledOutcome::from_result(&r));
            Some(rec.steer_id.clone())
        } else {
            if rec.prev_settled.is_none() {
                rec.prev_settled = Some(r);
            }
            None
        }
    };
    if let Some(steer_id) = timed_out_steer_id {
        flush_matching_steering(h, steer_id.as_deref(), None);
        return true;
    }
    let _ = s.tx.send(SteerSignal::PreviousSettled);
    false
}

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
        Self { msg, written: false, superseded: false, before_ids, after_ids, deferred_returned: Vec::new() }
    }

    fn written(msg: HeldPrompt, before_ids: Vec<String>, after_ids: Vec<String>) -> Self {
        Self { msg, written: true, superseded: false, before_ids, after_ids, deferred_returned: Vec::new() }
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
    Outcome(SteerOutcome),
    PreWriteAborted,
    Refused(anyhow::Error),
    Uncertain(anyhow::Error),
}

fn same_turn(orig: &Option<Claim>, cur: &Option<Claim>) -> bool {
    match (orig, cur) {
        (Some(a), Some(b)) => a.is(b),
        (None, None) => true,
        _ => false,
    }
}

fn turn_stopped_or_failed(orig: &Option<Claim>, orig_cancel_gen: u64, h: &Hosted) -> bool {
    orig.as_ref().is_some_and(|c| c.is_cancelled() || c.stopped()) || h.cancel_gen != orig_cancel_gen || h.cancelling > 0 || h.error.is_some() || h.deleting
}

/// Undoes a pending steering/priority claim on write failure: drops stale superseded reviews,
/// restores `msg` into `h.queue` at its original relative position whenever the turn was neither
/// stopped nor failed and either is still running or ended cleanly during server handover (leaving
/// `h.queue` for the replacement server), or flushes `msg` into `h.returned` in original order.
fn rollback_steer_claim(h: &mut Hosted, msg: HeldPrompt, before_ids: &[String], after_ids: &[String], orig_turn: &Option<Claim>, orig_cancel_gen: u64, handing_over: bool) {
    if h.steering.as_ref().is_some_and(|sc| sc.superseded) {
        flush_steering_returned(h, None);
    } else if !turn_stopped_or_failed(orig_turn, orig_cancel_gen, h) && (h.running || handing_over) {
        flush_steering_returned(h, None);
        queue::restore_relative(&mut h.queue, msg, before_ids, after_ids);
    } else {
        flush_steering_returned(h, Some(&msg));
    }
    h.queue_gen = h.queue_gen.wrapping_add(1);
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

fn can_steer_hosted(h: &Hosted, ag: Option<&Agent>, require_prompt_required: bool) -> bool {
    let Some(mode) = ag.filter(|a| !a.client.is_closed()).and_then(|a| steer_mode(a, require_prompt_required)) else {
        return false;
    };
    let ready = match mode {
        SteerMode::Extension => true,
        SteerMode::Prompt => h.prompt_id.is_some(),
    };
    h.running
        && h.loaded
        && !h.deleting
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
/// original relative position among the deferred entries.
pub(super) fn flush_steering_returned(h: &mut Hosted, returned_user: Option<&HeldPrompt>) {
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

fn clear_matching_recovery(h: &mut Hosted, claim: &Claim) {
    if h.steer_recovery.as_ref().is_some_and(|(c, _)| c.is(claim)) {
        h.steer_recovery = None;
    }
}

fn clear_recovery_if(key: &str, claim: &Claim) {
    let mut st = state();
    if let Some(h) = st.sessions.get_mut(key) {
        clear_matching_recovery(h, claim);
    }
}

#[allow(clippy::too_many_arguments)]
fn send_steer_guarded(
    ag: &Agent,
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
) -> SteerWire {
    let prompt = prompt_blocks_in(text, ag.can("image"), images, files);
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
    let started = ag.client.try_start_request_if("_session/steering", params, Some(deadline), || {
        if HANDING_OVER.load(Ordering::SeqCst) {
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
            Some(id) => h.steering.as_ref().is_some_and(|s| s.msg.id == id && s.written),
            None => h.steering.is_none(),
        };
        let ok = h.running
            && h.loaded
            && !h.deleting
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
        }
        ok
    });
    let (req_id, rx) = match started {
        None => return SteerWire::PreWriteAborted,
        Some(Ok(pair)) => pair,
        Some(Err((e, wrote_any))) => {
            let err = ag.failure("_session/steering", e);
            return if wrote_any { SteerWire::Uncertain(err) } else { SteerWire::Refused(err) };
        }
    };
    match ag.client.finish_request(req_id, rx, Some(deadline)) {
        Ok(answer) => SteerWire::Outcome(match answer.get("outcome").and_then(Value::as_str) {
            Some("injected") => SteerOutcome::Injected,
            Some("startedNewTurn") => SteerOutcome::StartedNewTurn,
            Some("promptRequired") => SteerOutcome::PromptRequired,
            _ => SteerOutcome::Failed,
        }),
        Err(rpc::Failure::Refused(v)) => SteerWire::Refused(ag.failure("_session/steering", rpc::Failure::Refused(v))),
        Err(e) => SteerWire::Uncertain(ag.failure("_session/steering", e)),
    }
}

struct PromptSteerPrep {
    ag: AgentLease,
    session_id: String,
    prev_turn: Claim,
    prev_prompt_id: u64,
    prev_since: i64,
    prev_cancel_gen: u64,
    prev_steer_recovery: Option<(Claim, Arc<Mutex<HandoffRecovery>>)>,
    new_turn: Claim,
    recovery: Arc<Mutex<HandoffRecovery>>,
    signal_tx: mpsc::Sender<SteerSignal>,
    signal_rx: mpsc::Receiver<SteerSignal>,
}

/// Swaps turn ownership on `h` to a fresh `Claim::already_sent()` and registers `h.superseded`
/// for `(prev_turn, prev_prompt_id)` so the old `run_turn_loop` hands off quietly when `agy acp`
/// supersedes it.
fn prep_prompt_steer(h: &mut Hosted, ag: AgentLease) -> Option<PromptSteerPrep> {
    let prev_prompt_id = h.prompt_id?;
    let prev_turn = h.turn.clone()?;
    let prev_since = h.since;
    let prev_cancel_gen = h.cancel_gen;
    let prev_steer_recovery = h.steer_recovery.take();
    let new_turn = Claim::already_sent();
    let recovery = Arc::new(Mutex::new(HandoffRecovery { prev_cancel_gen, ..Default::default() }));
    let (signal_tx, signal_rx) = mpsc::channel();
    h.close_after_turn = false;
    h.superseded = Some(SupersededWait {
        prev_turn: prev_turn.clone(),
        prev_prompt_id,
        recovery: recovery.clone(),
        tx: signal_tx.clone(),
    });
    h.steer_recovery = Some((new_turn.clone(), recovery.clone()));
    h.turn = Some(new_turn.clone());
    h.prompt_id = None;
    Some(PromptSteerPrep { ag, session_id: h.id.clone(), prev_turn, prev_prompt_id, prev_since, prev_cancel_gen, prev_steer_recovery, new_turn, recovery, signal_tx, signal_rx })
}

fn is_clean_stop(r: &Result<Value>) -> bool {
    r.as_ref().is_ok_and(|v| !matches!(v.get("stopReason").and_then(Value::as_str), Some("cancelled" | "refusal" | "max_tokens")))
}

#[derive(Debug)]
enum PromptSteerResult {
    Steered(Steered),
    FallbackToSend,
    Uncertain(String),
}

fn rollback_prompt_steer(
    key: &str,
    prep: &PromptSteerPrep,
    err: anyhow::Error,
    prev_settled: Option<Result<Value>>,
    queued: Option<(HeldPrompt, Vec<String>, Vec<String>)>,
    uncertain: bool,
) -> Result<PromptSteerResult> {
    rollback_prompt_steer_locked(lock_turn_sync(), key, prep, err, prev_settled, queued, uncertain)
}

fn rollback_prompt_steer_locked(
    sync: super::remember::SyncGuard,
    key: &str,
    prep: &PromptSteerPrep,
    err: anyhow::Error,
    prev_settled: Option<Result<Value>>,
    queued: Option<(HeldPrompt, Vec<String>, Vec<String>)>,
    uncertain: bool,
) -> Result<PromptSteerResult> {
    let mut settle_prev: Option<(Arc<Agent>, Claim, i64, Result<Value>)> = None;
    {
        let mut st = state();
        if let Some(h) = st.sessions.get_mut(key) {
            clear_matching_recovery(h, &prep.new_turn);
            let still_ours = h.running && h.turn.as_ref().is_some_and(|t| t.is(&prep.new_turn));
            let prev_still_pending = h.superseded.as_ref().is_some_and(|s| s.matches(&prep.prev_turn, prep.prev_prompt_id));
            if prev_still_pending {
                h.superseded = None;
            }
            let superseded_review = h.steering.as_ref().is_some_and(|sc| sc.superseded);
            if still_ours {
                if prep.new_turn.is_cancelled() {
                    prep.prev_turn.mark_cancelled();
                }
                let stopped = turn_stopped_or_failed(&Some(prep.prev_turn.clone()), prep.prev_cancel_gen, h);
                if prev_still_pending {
                    h.turn = Some(prep.prev_turn.clone());
                    h.prompt_id = Some(prep.prev_prompt_id);
                    h.steer_recovery = prep.prev_steer_recovery.clone();
                    if uncertain || superseded_review {
                        flush_steering_returned(h, None);
                    } else if let Some((msg, before_ids, after_ids)) = queued {
                        h.queue_gen = h.queue_gen.wrapping_add(1);
                        if stopped {
                            flush_steering_returned(h, Some(&msg));
                        } else {
                            flush_steering_returned(h, None);
                            queue::restore_relative(&mut h.queue, msg, &before_ids, &after_ids);
                        }
                    } else {
                        flush_steering_returned(h, None);
                    }
                } else {
                    let prev_res = prev_settled.or_else(|| prep.recovery.lock().unwrap_or_else(|e| e.into_inner()).prev_settled.take());
                    if uncertain || superseded_review {
                        flush_steering_returned(h, None);
                    } else if let Some((msg, before_ids, after_ids)) = queued {
                        h.queue_gen = h.queue_gen.wrapping_add(1);
                        if stopped {
                            flush_steering_returned(h, Some(&msg));
                        } else {
                            // Restore the selected prompt's ID, author, and relative queue
                            // position (whether user or automated) before normal turn-end
                            // settlement runs so clean turn ends never drop automated messages
                            // and failed turns return drafts in FIFO order.
                            flush_steering_returned(h, None);
                            queue::restore_relative(&mut h.queue, msg, &before_ids, &after_ids);
                        }
                    } else {
                        flush_steering_returned(h, None);
                    }
                    h.turn = Some(prep.prev_turn.clone());
                    h.prompt_id = None;
                    if let Some(r) = prev_res {
                        settle_prev = Some((prep.ag.0.clone(), prep.prev_turn.clone(), prep.prev_since, r));
                    } else {
                        h.running = false;
                        h.turn = None;
                    }
                }
            } else {
                if queued.is_some() {
                    h.queue_gen = h.queue_gen.wrapping_add(1);
                }
                if uncertain || superseded_review {
                    flush_steering_returned(h, None);
                } else if let Some((msg, _, _)) = queued {
                    flush_steering_returned(h, Some(&msg));
                } else {
                    flush_steering_returned(h, None);
                }
            }
        }
    }
    note_queue_locked(&sync, key);
    drop(sync);
    notify(Change::Board);
    if let Some((ag, turn, began, r)) = settle_prev {
        run_turn_loop(ag, key.to_string(), Some(TurnStart::Settled(turn, began, r)));
    }
    if uncertain {
        Ok(PromptSteerResult::Uncertain(format!("{err:#}")))
    } else {
        Err(err)
    }
}

fn finish_prompt_steer_after_write(
    key: &str,
    prep: PromptSteerPrep,
    had_queued: bool,
    deadline: Instant,
) -> Result<PromptSteerResult> {
    let take_queued = || prep.recovery.lock().unwrap_or_else(|e| e.into_inner()).queued.take();
    let recv_new_err = |mut prev_settled: Option<Result<Value>>| -> (anyhow::Error, bool, Option<Result<Value>>) {
        let wait_until = Instant::now() + Duration::from_secs(1);
        loop {
            let left = wait_until.saturating_duration_since(Instant::now());
            match prep.signal_rx.recv_timeout(left) {
                Ok(SteerSignal::NewSettled(NewSteerOutcome::Refused(e))) => return (e, false, prev_settled),
                Ok(SteerSignal::NewSettled(NewSteerOutcome::Uncertain(e))) => {
                    return (anyhow!("Couldn't confirm Send now ({e:#}): it may have already reached the agent."), true, prev_settled);
                }
                Ok(SteerSignal::PreviousSettled) => {
                    if prev_settled.is_none() {
                        prev_settled = prep.recovery.lock().unwrap_or_else(|e| e.into_inner()).prev_settled.take();
                    }
                }
                _ => return (anyhow!("The agent didn't take it into the turn."), false, prev_settled),
            }
        }
    };

    let handle_prev_settled = |prev_r: Result<Value>| -> Option<Result<PromptSteerResult>> {
        match prev_r {
            Ok(v) => {
                let failed_first = {
                    let mut rec = prep.recovery.lock().unwrap_or_else(|e| e.into_inner());
                    match rec.state {
                        HandoffState::Pending => {
                            rec.prev_outcome = Some(SettledOutcome::Ok(v.clone()));
                            rec.state = HandoffState::HandedOff;
                            false
                        }
                        HandoffState::NewFailed => true,
                        HandoffState::HandedOff | HandoffState::TimedOut => false,
                    }
                };
                if failed_first {
                    let (e, uncertain, prev_res) = recv_new_err(Some(Ok(v)));
                    return Some(rollback_prompt_steer(key, &prep, e, prev_res, take_queued(), uncertain));
                }
                None
            }
            Err(prev_err) => {
                // Previous prompt errored (e.g. adapter exited with both requests outstanding): never
                // claim delivery succeeded. Wait briefly to see whether the new prompt also failed.
                let wait_until = Instant::now() + Duration::from_secs(1);
                loop {
                    let left = wait_until.saturating_duration_since(Instant::now());
                    match prep.signal_rx.recv_timeout(left) {
                        Ok(SteerSignal::NewSettled(NewSteerOutcome::Ok)) => return None,
                        Ok(SteerSignal::NewSettled(NewSteerOutcome::Refused(e))) => return Some(rollback_prompt_steer(key, &prep, e, Some(Err(prev_err)), take_queued(), false)),
                        Ok(SteerSignal::NewSettled(NewSteerOutcome::Uncertain(e))) => {
                            return Some(rollback_prompt_steer(
                                key,
                                &prep,
                                anyhow!("Couldn't confirm Send now ({e:#}): it may have already reached the agent."),
                                Some(Err(prev_err)),
                                take_queued(),
                                true,
                            ));
                        }
                        _ => {
                            let failed_first = {
                                let mut rec = prep.recovery.lock().unwrap_or_else(|e| e.into_inner());
                                match rec.state {
                                    HandoffState::Pending => {
                                        rec.prev_outcome = Some(SettledOutcome::Err(format!("{prev_err:#}")));
                                        rec.state = HandoffState::HandedOff;
                                        false
                                    }
                                    HandoffState::NewFailed => true,
                                    HandoffState::HandedOff | HandoffState::TimedOut => false,
                                }
                            };
                            if failed_first {
                                let (e, uncertain, prev_res) = recv_new_err(Some(Err(prev_err)));
                                return Some(rollback_prompt_steer(key, &prep, e, prev_res, take_queued(), uncertain));
                            }
                            {
                                let mut st = state();
                                if let Some(h) = st.sessions.get_mut(key) {
                                    flush_steering_returned(h, None);
                                }
                            }
                            let _ = persist_after_delivery(key);
                            notify(Change::Board);
                            return Some(Ok(PromptSteerResult::Uncertain(format!("Couldn't confirm Send now ({prev_err:#}): it may have already reached the agent."))));
                        }
                    }
                }
            }
        }
    };

    let wait_left = deadline.saturating_duration_since(Instant::now());
    match prep.signal_rx.recv_timeout(wait_left) {
        Ok(SteerSignal::PreviousSettled) => {
            let prev_r = prep.recovery.lock().unwrap_or_else(|e| e.into_inner()).prev_settled.take();
            if let Some(prev_r) = prev_r {
                if let Some(early) = handle_prev_settled(prev_r) {
                    return early;
                }
            }
        }
        Ok(SteerSignal::NewSettled(NewSteerOutcome::Ok)) => {}
        Ok(SteerSignal::NewSettled(NewSteerOutcome::Refused(e))) => return rollback_prompt_steer(key, &prep, e, None, take_queued(), false),
        Ok(SteerSignal::NewSettled(NewSteerOutcome::Uncertain(e))) => {
            return rollback_prompt_steer(key, &prep, anyhow!("Couldn't confirm Send now ({e:#}): it may have already reached the agent."), None, take_queued(), true);
        }
        Err(_) => {
            // Decide timeout ownership under the same `recovery` lock where `notify_superseded`
            // records `prev_settled`, so a settlement that won before timeout is never dropped.
            enum TimeoutDecision {
                TimedOut,
                PrevReady(Result<Value>),
                NewFailed,
                AlreadyHandedOff,
            }
            let decision = {
                let mut rec = prep.recovery.lock().unwrap_or_else(|e| e.into_inner());
                match rec.state {
                    HandoffState::Pending => {
                        if let Some(prev_r) = rec.prev_settled.take() {
                            TimeoutDecision::PrevReady(prev_r)
                        } else {
                            rec.state = HandoffState::TimedOut;
                            TimeoutDecision::TimedOut
                        }
                    }
                    HandoffState::NewFailed => TimeoutDecision::NewFailed,
                    HandoffState::HandedOff | HandoffState::TimedOut => TimeoutDecision::AlreadyHandedOff,
                }
            };
            match decision {
                TimeoutDecision::TimedOut => {
                    // Keep `h.superseded`, `h.steering` (`written: true`, outside runnable `queue`
                    // on disk and recoverable in `returned`), and `prep.recovery` intact so turn
                    // ownership and the prompt remain unresolved until either the original prompt
                    // settles (delayed supersession) or the new prompt settles (delayed rejection
                    // restores ownership and the rejected prompt).
                    notify(Change::Board);
                    return Ok(PromptSteerResult::Uncertain("Couldn't confirm Send now (timed out): it may have already reached the agent.".into()));
                }
                TimeoutDecision::PrevReady(prev_r) => {
                    if let Some(early) = handle_prev_settled(prev_r) {
                        return early;
                    }
                }
                TimeoutDecision::NewFailed => {
                    let (e, uncertain, prev_res) = recv_new_err(None);
                    return rollback_prompt_steer(key, &prep, e, prev_res, take_queued(), uncertain);
                }
                TimeoutDecision::AlreadyHandedOff => {}
            }
        }
    }

    {
        let mut st = state();
        if let Some(h) = st.sessions.get_mut(key) {
            flush_steering_returned(h, None);
            if h.superseded.as_ref().is_some_and(|s| s.matches(&prep.prev_turn, prep.prev_prompt_id)) {
                h.superseded = None;
            }
        }
    }
    let warn = if had_queued { persist_after_delivery(key) } else { None };
    notify(Change::Board);
    let message = match warn {
        Some(w) => format!("Sent into the turn it's taking (couldn't save queue state: {w})."),
        None => "Sent into the turn it's taking.".into(),
    };
    Ok(PromptSteerResult::Steered(Steered { message, interrupted: true }))
}

fn finish_prompt_steer(
    key: &str,
    text: &str,
    prep: PromptSteerPrep,
    queued: Option<(HeldPrompt, Vec<String>, Vec<String>)>,
    timeout: Duration,
    images: &Path,
    files: &Path,
) -> Result<PromptSteerResult> {
    struct RetireOnDrop(String);
    impl Drop for RetireOnDrop {
        fn drop(&mut self) {
            retire_if_stale(&self.0);
        }
    }
    let _retire = RetireOnDrop(prep.ag.account.clone());
    let prep = prep;
    let deadline = Instant::now() + timeout;

    let prompt = prompt_blocks_in(text, prep.ag.can("image"), images, files);

    // Preflight and durably commit the in-flight transition to `hosted.json` before writing
    // `session/prompt` to the adapter pipe. Distinguish a rejected preflight from a session that
    // needs no disk write so a transient permission cannot let an uncommitted prompt fall through.
    enum Preflight {
        Rejected,
        Ready(Option<super::remember::QueueWrite>),
    }
    let preflight_ok = {
        let sync = lock_turn_sync();
        let preflight = {
            let mut st = state();
            if HANDING_OVER.load(Ordering::SeqCst) || !prep.ag.client.pending_ids().contains(&prep.prev_prompt_id) {
                Preflight::Rejected
            } else if let Some(h) = st.sessions.get_mut(key) {
                let claim_ok = queued.as_ref().is_none_or(|(msg, _, _)| h.steering.as_ref().is_some_and(|s| s.msg.id == msg.id));
                let ok = h.running
                    && h.turn.as_ref().is_some_and(|t| t.is(&prep.new_turn))
                    && !prep.new_turn.is_cancelled()
                    && h.cancelling == 0
                    && h.cancel_gen == prep.prev_cancel_gen
                    && h.permissions.is_empty()
                    && h.superseded.as_ref().is_some_and(|s| s.matches(&prep.prev_turn, prep.prev_prompt_id))
                    && claim_ok;
                if !ok {
                    Preflight::Rejected
                } else if queued.is_some() {
                    if let Some(sc) = h.steering.as_mut() {
                        sc.written = true;
                    }
                    Preflight::Ready(queue_write_for(key, h, None, None))
                } else {
                    Preflight::Ready(None)
                }
            } else {
                Preflight::Rejected
            }
        };
        match preflight {
            Preflight::Rejected => false,
            Preflight::Ready(write) => {
                if let Some(w) = write.as_ref() {
                    if let Err(e) = write_queue(&sync, key, w) {
                        return rollback_prompt_steer_locked(sync, key, &prep, anyhow!("Couldn't save queue state before sending: {e:#}"), None, queued, false);
                    }
                }
                true
            }
        }
    };

    let started = if preflight_ok {
        let queued_id = queued.as_ref().map(|(msg, _, _)| msg.id.as_str());
        prep.ag.client.try_start_request_if("session/prompt", json!({ "sessionId": prep.session_id, "prompt": prompt }), Some(deadline), || {
            if HANDING_OVER.load(Ordering::SeqCst) || !prep.ag.client.pending_ids().contains(&prep.prev_prompt_id) {
                return false;
            }
            let st = state();
            !prep.new_turn.is_cancelled()
                && st.sessions.get(key).is_some_and(|h| {
                    let claim_ok = match queued_id {
                        Some(id) => h.steering.as_ref().is_some_and(|s| s.msg.id == id && s.written),
                        None => h.steering.is_none(),
                    };
                    h.running
                        && h.turn.as_ref().is_some_and(|t| t.is(&prep.new_turn))
                        && h.cancelling == 0
                        && h.cancel_gen == prep.prev_cancel_gen
                        && h.permissions.is_empty()
                        && h.superseded.as_ref().is_some_and(|s| s.matches(&prep.prev_turn, prep.prev_prompt_id))
                        && claim_ok
                })
        })
    } else {
        None
    };
    let (req_id, rx) = match started {
        None => {
            // If `prev_prompt_id` settled right before write (e.g. during attachment preparation),
            // wait briefly for Thread 1's `PreviousSettled` so we honor the queue's failed-turn
            // policy (refusal/max_tokens/cancelled), promote a queued prompt to `priority_next` on
            // clean end, or fall back to normal send for a reply-box Send now.
            let mut prev_res = {
                let mut rec = prep.recovery.lock().unwrap_or_else(|e| e.into_inner());
                if rec.state == HandoffState::Pending { rec.prev_settled.take() } else { None }
            };
            if prev_res.is_none() && !prep.ag.client.pending_ids().contains(&prep.prev_prompt_id) {
                let wait_until = Instant::now() + Duration::from_secs(1);
                loop {
                    let left = wait_until.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        break;
                    }
                    match prep.signal_rx.recv_timeout(left) {
                        Ok(SteerSignal::PreviousSettled) => {
                            let mut rec = prep.recovery.lock().unwrap_or_else(|e| e.into_inner());
                            if rec.state == HandoffState::Pending {
                                prev_res = rec.prev_settled.take();
                            }
                            break;
                        }
                        _ => break,
                    }
                }
            }
            if prev_res.as_ref().is_some_and(is_clean_stop) && !prep.new_turn.is_cancelled() {
                if let Some((ref msg, _, _)) = queued {
                    let mut settle_prev = None;
                    let promoted = {
                        let sync = lock_turn_sync();
                        let tentative = {
                            let st = state();
                            st.sessions.get(key).and_then(|h| {
                                let still_ours = h.running && h.turn.as_ref().is_some_and(|t| t.is(&prep.new_turn));
                                let superseded = h.steering.as_ref().is_some_and(|sc| sc.superseded);
                                if still_ours && !superseded && !turn_stopped_or_failed(&Some(prep.prev_turn.clone()), prep.prev_cancel_gen, h) {
                                    let mut next_priority = h.priority_next.clone();
                                    next_priority.push(msg.clone());
                                    Some(queue_write_for_opts(key, h, None, Some(&next_priority), None, true))
                                } else {
                                    None
                                }
                            })
                        };
                        if let Some(maybe_write) = tentative {
                            if let Some(w) = maybe_write.as_ref() {
                                if let Err(e) = write_queue(&sync, key, w) {
                                    return rollback_prompt_steer_locked(sync, key, &prep, anyhow!("Couldn't save queue state for next turn: {e:#}"), prev_res, queued, false);
                                }
                            }
                            let committed = {
                                let mut st = state();
                                if let Some(h) = st.sessions.get_mut(key) {
                                    let still_ours = h.running && h.turn.as_ref().is_some_and(|t| t.is(&prep.new_turn));
                                    let superseded = h.steering.as_ref().is_some_and(|sc| sc.superseded);
                                    if still_ours && !superseded && !turn_stopped_or_failed(&Some(prep.prev_turn.clone()), prep.prev_cancel_gen, h) {
                                        clear_matching_recovery(h, &prep.new_turn);
                                        flush_steering_returned(h, None);
                                        h.queue_gen = h.queue_gen.wrapping_add(1);
                                        h.priority_next.push(msg.clone());
                                        h.turn = Some(prep.prev_turn.clone());
                                        h.prompt_id = None;
                                        settle_prev = prev_res.take().map(|res| (prep.ag.0.clone(), prep.prev_turn.clone(), prep.prev_since, res));
                                        true
                                    } else {
                                        false
                                    }
                                } else {
                                    false
                                }
                            };
                            if !committed {
                                note_queue_locked(&sync, key);
                            }
                            committed
                        } else {
                            false
                        }
                    };
                    if promoted {
                        notify(Change::Board);
                        if let Some((ag, turn, began, res)) = settle_prev {
                            run_turn_loop(ag, key.to_string(), Some(TurnStart::Settled(turn, began, res)));
                        }
                        return Ok(PromptSteerResult::Steered(Steered { message: "Sent: its turn had just ended, so it goes next.".into(), interrupted: false }));
                    }
                } else {
                    // Reply-box Send now: previous turn finished cleanly before write, so settle
                    // it and return `FallbackToSend` (`Ok(None)`) for `send.rs` to deliver once.
                    let mut settle_prev = None;
                    let fell_back = {
                        let sync = lock_turn_sync();
                        let ok = {
                            let mut st = state();
                            if let Some(h) = st.sessions.get_mut(key) {
                                let still_ours = h.running && h.turn.as_ref().is_some_and(|t| t.is(&prep.new_turn));
                                if still_ours && !turn_stopped_or_failed(&Some(prep.prev_turn.clone()), prep.prev_cancel_gen, h) {
                                    clear_matching_recovery(h, &prep.new_turn);
                                    h.turn = Some(prep.prev_turn.clone());
                                    h.prompt_id = None;
                                    settle_prev = prev_res.take().map(|res| (prep.ag.0.clone(), prep.prev_turn.clone(), prep.prev_since, res));
                                    true
                                } else {
                                    false
                                }
                            } else {
                                false
                            }
                        };
                        drop(sync);
                        ok
                    };
                    if fell_back {
                        notify(Change::Board);
                        if let Some((ag, turn, began, res)) = settle_prev {
                            run_turn_loop(ag, key.to_string(), Some(TurnStart::Settled(turn, began, res)));
                        }
                        return Ok(PromptSteerResult::FallbackToSend);
                    }
                }
            }
            let why = if HANDING_OVER.load(Ordering::SeqCst) {
                "Codealong is updating its server."
            } else if prep.new_turn.is_cancelled() {
                "Its turn is already stopping."
            } else if prev_res.is_some() {
                "Its turn ended before Send now went through."
            } else if state().sessions.get(key).is_some_and(|h| !h.permissions.is_empty()) {
                "It's waiting on you: answer it first."
            } else {
                "Its turn is already stopping."
            };
            return rollback_prompt_steer(key, &prep, anyhow!("{why}"), prev_res, queued, false);
        }
        Some(Err((e, wrote_any))) => {
            let err = prep.ag.failure("session/prompt", e);
            let msg = if wrote_any { anyhow!("Couldn't confirm Send now ({err:#}): it may have already reached the agent.") } else { err };
            return rollback_prompt_steer(key, &prep, msg, None, queued, wrote_any);
        }
        Some(Ok(pair)) => pair,
    };
    let had_queued = queued.is_some();
    let steer_id = queued.as_ref().map(|(msg, _, _)| msg.id.clone());
    let direct = queued.is_none().then(|| queue::make_as(text.to_string(), Some(QueueAuthor::User)));
    {
        let mut rec = prep.recovery.lock().unwrap_or_else(|e| e.into_inner());
        rec.steer_id = steer_id;
        rec.queued = queued;
        rec.direct = direct;
    }
    {
        let mut st = state();
        if let Some(h) = st.sessions.get_mut(key).filter(|h| h.turn.as_ref().is_some_and(|t| t.is(&prep.new_turn))) {
            h.prompt_id = Some(req_id);
        }
    }
    run_turn_loop(
        prep.ag.0.clone(),
        key.to_string(),
        Some(TurnStart::Resumed(
            prep.new_turn.clone(),
            req_id,
            rx,
            prep.prev_since,
            Some(SteerHandoff {
                key: key.to_string(),
                prev_turn: prep.prev_turn.clone(),
                prev_prompt_id: prep.prev_prompt_id,
                new_turn: prep.new_turn.clone(),
                prev_steer_recovery: prep.prev_steer_recovery.clone(),
                recovery: prep.recovery.clone(),
                tx: prep.signal_tx.clone(),
            }),
        )),
    );
    finish_prompt_steer_after_write(key, prep, had_queued, deadline)
}

fn steer_direct(key: &str, text: &str, require_prompt_required: bool, timeout: Duration, images: &Path, files: &Path) -> Result<Option<crate::send::Sent>> {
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
        if !can_steer_hosted(h, ag.as_deref(), require_prompt_required) {
            return Ok(None);
        }
        let ag = ag.unwrap();
        match steer_mode(&ag, require_prompt_required) {
            Some(SteerMode::Extension) => {
                let use_pr = ag.can("steer_prompt_required");
                Ready::Extension(ag.lease(), h.id.clone(), h.turn.clone(), h.prompt_id, h.cancel_gen, use_pr)
            }
            Some(SteerMode::Prompt) => {
                let Some(prep) = prep_prompt_steer(h, ag.lease()) else { return Ok(None) };
                Ready::Prompt(prep)
            }
            None => return Ok(None),
        }
    };
    match ready {
        Ready::Extension(ag, id, orig_turn, orig_prompt_id, orig_cancel_gen, use_prompt_required) => {
            let account = ag.account.clone();
            let wire = send_steer_guarded(&ag, key, &id, text, &orig_turn, orig_prompt_id, orig_cancel_gen, None, use_prompt_required, timeout, images, files);
            if matches!(wire, SteerWire::Outcome(SteerOutcome::StartedNewTurn)) {
                set(key, mark_autonomous);
            }
            drop(ag);
            retire_if_stale(&account);
            match wire {
                SteerWire::Outcome(SteerOutcome::Injected) => Ok(Some(crate::send::sent("Sent into the turn it's taking.".into()))),
                SteerWire::Outcome(SteerOutcome::StartedNewTurn) => Ok(Some(crate::send::sent("Sent: its turn had just ended, so it starts another with it.".into()))),
                SteerWire::Outcome(SteerOutcome::PromptRequired | SteerOutcome::Failed) | SteerWire::PreWriteAborted => {
                    if require_prompt_required && state().sessions.get(key).is_some_and(|h| turn_stopped_or_failed(&orig_turn, orig_cancel_gen, h)) {
                        bail!("Its turn was stopped, so nothing was sent.");
                    }
                    Ok(None)
                }
                SteerWire::Refused(e) => Err(e),
                SteerWire::Uncertain(e) => Ok(Some(crate::send::Sent {
                    uncertain: true,
                    ..crate::send::sent(format!("Couldn't confirm Send now ({e:#}): it may have already reached the agent, so look there before sending it again."))
                })),
            }
        }
        Ready::Prompt(prep) => match finish_prompt_steer(key, text, prep, None, timeout, images, files)? {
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
    Ok(steer_direct(key, text, false, REQUEST_TIMEOUT, &crate::attachments::images_dir(), &crate::attachments::files_dir())?.map(|s| s.message))
}

/// Puts `text` into the turn a hosted session is taking (Send now from the reply box, `send.rs`),
/// only when its ACP adapter honors `idleBehavior: "promptRequired"` so it cannot start an
/// untracked detached turn over queued follow-ups. Returns `Sent { uncertain: true }` on post-write
/// timeout so the reply box does not restore the draft for duplicate retry, and errors instead of
/// falling through if the running turn was stopped while steering was in flight.
pub fn steer_now(key: &str, text: &str) -> Result<Option<crate::send::Sent>> {
    steer_direct(key, text, true, REQUEST_TIMEOUT, &crate::attachments::images_dir(), &crate::attachments::files_dir())
}

/// Sends a message Codealong holds in `Hosted::queue` (`id`) into the running turn now via
/// `_session/steering`, leaving any other queued messages waiting in order.
pub fn steer_queued(a: &AccountCfg, key: &str, id: &str, fallback: Option<&Path>) -> Result<Steered> {
    steer_queued_with(a, key, id, fallback, REQUEST_TIMEOUT, &crate::attachments::images_dir(), &crate::attachments::files_dir())
}

fn steer_queued_with(a: &AccountCfg, key: &str, id: &str, fallback: Option<&Path>, timeout: Duration, images: &Path, files: &Path) -> Result<Steered> {
    check_not_handing_over()?;
    enum Ready {
        Extension { ag: AgentLease, session_id: String, msg: HeldPrompt, before_ids: Vec<String>, after_ids: Vec<String>, orig_turn: Option<Claim>, orig_prompt_id: Option<u64>, orig_cancel_gen: u64 },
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
            PriorityNext { msg: HeldPrompt, before_ids: Vec<String>, after_ids: Vec<String>, orig_turn: Option<Claim>, orig_cancel_gen: u64, write: Option<super::remember::QueueWrite> },
        }
        let claimed = {
            let mut st = state();
            if HANDING_OVER.load(Ordering::SeqCst) {
                bail!("Codealong is updating its server.");
            }
            let account = st.sessions.get(key).ok_or_else(|| anyhow!("Codealong doesn't run that session."))?.account.clone();
            let ag = st.agents.get(&account).cloned();
            let h = st.sessions.get_mut(key).ok_or_else(|| anyhow!("Codealong doesn't run that session."))?;
            if h.deleting {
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
            let before_ids = queue::slot_keys(&h.queue[..pos]);
            let after_ids = queue::slot_keys(&h.queue[pos + 1..]);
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
                        if h.turn.as_ref().is_some_and(Claim::is_sent) {
                            let msg = h.queue.remove(pos);
                            h.queue_gen = h.queue_gen.wrapping_add(1);
                            h.close_after_turn = false;
                            // Keep `h.steering` visible to handover until `write_queue` finishes;
                            // commit to `h.priority_next` only after disk persistence succeeds.
                            h.steering = Some(SteerClaim::new(msg.clone(), before_ids.clone(), after_ids.clone()));
                            let mut next_priority = h.priority_next.clone();
                            next_priority.push(msg.clone());
                            let write = queue_write_for_opts(key, h, None, Some(&next_priority), None, true);
                            Claimed::PriorityNext { msg, before_ids, after_ids, orig_turn: h.turn.clone(), orig_cancel_gen: h.cancel_gen, write }
                        } else {
                            bail!("Its turn is still starting: try again in a moment.");
                        }
                    } else {
                        let prep = prep_prompt_steer(h, ag.lease()).ok_or_else(|| anyhow!("Its turn is still starting: try again in a moment."))?;
                        let msg = h.queue.remove(pos);
                        h.queue_gen = h.queue_gen.wrapping_add(1);
                        h.steering = Some(SteerClaim::new(msg.clone(), before_ids.clone(), after_ids.clone()));
                        Claimed::Prompt { prep, msg, before_ids, after_ids }
                    }
                }
            }
        };
        match claimed {
            Claimed::PriorityNext { msg, before_ids, after_ids, orig_turn, orig_cancel_gen, write } => {
                if let Some(w) = write.as_ref() {
                    if let Err(e) = write_queue(&sync, key, w) {
                        {
                            let mut st = state();
                            if let Some(h) = st.sessions.get_mut(key) {
                                rollback_steer_claim(h, msg, &before_ids, &after_ids, &orig_turn, orig_cancel_gen, HANDING_OVER.load(Ordering::SeqCst));
                            }
                        }
                        note_queue_locked(&sync, key);
                        drop(sync);
                        notify(Change::Board);
                        bail!("Couldn't save queue state before sending: {e:#}");
                    }
                }
                let stopped = {
                    let mut st = state();
                    if let Some(h) = st.sessions.get_mut(key) {
                        if turn_stopped_or_failed(&orig_turn, orig_cancel_gen, h) {
                            let returned = queue::is_user(&msg);
                            flush_steering_returned(h, Some(&msg));
                            h.queue_gen = h.queue_gen.wrapping_add(1);
                            Some(returned)
                        } else {
                            flush_steering_returned(h, None);
                            h.priority_next.push(msg);
                            h.queue_gen = h.queue_gen.wrapping_add(1);
                            None
                        }
                    } else {
                        None
                    }
                };
                if let Some(returned) = stopped {
                    note_queue_locked(&sync, key);
                    drop(sync);
                    notify(Change::Board);
                    if returned {
                        bail!("Its turn was stopped; it was put back in the reply box.");
                    }
                    bail!("Its turn was stopped; it wasn't sent.");
                }
                Ready::PriorityNext
            }
            Claimed::Prompt { prep, msg, before_ids, after_ids } => Ready::Prompt { prep, msg, before_ids, after_ids },
            Claimed::Extension { ag, session_id, msg, before_ids, after_ids, orig_turn, orig_prompt_id, orig_cancel_gen, write } => {
                if let Some(w) = write.as_ref() {
                    if let Err(e) = write_queue(&sync, key, w) {
                        {
                            let mut st = state();
                            if let Some(h) = st.sessions.get_mut(key) {
                                rollback_steer_claim(h, msg, &before_ids, &after_ids, &orig_turn, orig_cancel_gen, HANDING_OVER.load(Ordering::SeqCst));
                            }
                        }
                        note_queue_locked(&sync, key);
                        drop(sync);
                        notify(Change::Board);
                        bail!("Couldn't save queue state before sending: {e:#}");
                    }
                }
                Ready::Extension { ag: ag.lease(), session_id, msg, before_ids, after_ids, orig_turn, orig_prompt_id, orig_cancel_gen }
            }
        }
    };
    let (ag, session_id, msg, before_ids, after_ids, orig_turn, orig_prompt_id, orig_cancel_gen) = match ready {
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
        Ready::Extension { ag, session_id, msg, before_ids, after_ids, orig_turn, orig_prompt_id, orig_cancel_gen } => {
            (ag, session_id, msg, before_ids, after_ids, orig_turn, orig_prompt_id, orig_cancel_gen)
        }
    };

    let restore_non_delivered = |msg: HeldPrompt, before_ids: &[String], after_ids: &[String], orig_turn: &Option<Claim>| {
        let sync = lock_turn_sync();
        {
            let mut st = state();
            if let Some(h) = st.sessions.get_mut(key) {
                rollback_steer_claim(h, msg, before_ids, after_ids, orig_turn, orig_cancel_gen, HANDING_OVER.load(Ordering::SeqCst));
            }
        }
        note_queue_locked(&sync, key);
        drop(sync);
        notify(Change::Board);
    };

    let account = ag.account.clone();
    let wire = send_steer_guarded(&ag, key, &session_id, &msg.text, &orig_turn, orig_prompt_id, orig_cancel_gen, Some(&msg.id), true, timeout, images, files);
    if matches!(wire, SteerWire::Outcome(SteerOutcome::StartedNewTurn)) {
        set(key, mark_autonomous);
    }
    let prompt_settled = orig_prompt_id.is_some_and(|pid| !ag.client.pending_ids().contains(&pid));
    drop(ag);
    retire_if_stale(&account);
    match wire {
        SteerWire::Outcome(SteerOutcome::Injected) => {
            {
                let mut st = state();
                if let Some(h) = st.sessions.get_mut(key) {
                    flush_steering_returned(h, None);
                }
            }
            let warn = persist_after_delivery(key);
            notify(Change::Board);
            let message = match warn {
                Some(w) => format!("Sent into the turn it's taking (couldn't save queue state: {w})."),
                None => "Sent into the turn it's taking.".into(),
            };
            Ok(Steered { message, interrupted: true })
        }
        SteerWire::Outcome(SteerOutcome::StartedNewTurn) => {
            {
                let mut st = state();
                if let Some(h) = st.sessions.get_mut(key) {
                    flush_steering_returned(h, None);
                }
            }
            let _ = persist_after_delivery(key);
            notify(Change::Board);
            Ok(Steered { message: "Sent: its turn had just ended, so it starts another with it.".into(), interrupted: false })
        }
        SteerWire::Outcome(SteerOutcome::PromptRequired) | SteerWire::PreWriteAborted => {
            let prompt_required = matches!(wire, SteerWire::Outcome(SteerOutcome::PromptRequired));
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
                        Next::Restored("A newer review for that pull request already replaced it.")
                    } else if turn_stopped_or_failed(&orig_turn, orig_cancel_gen, h) {
                        let returned = queue::is_user(&msg);
                        flush_steering_returned(h, Some(&msg));
                        Next::Stopped(returned)
                    } else if !h.running {
                        // Flip `written = false` so `hosted.json` keeps `msg` recoverable while
                        // `send_held` claims it into `h.starting_prompt`.
                        if let Some(sc) = h.steering.as_mut() {
                            sc.written = false;
                        }
                        Next::SendNow
                    } else if same_turn(&orig_turn, &h.turn)
                        && (prompt_required || ((h.prompt_id.is_none() || prompt_settled) && !HANDING_OVER.load(Ordering::SeqCst) && h.permissions.is_empty()))
                    {
                        // Keep `h.steering` visible to handover until `write_queue` succeeds so
                        // `hand_over_matching` cannot snapshot a tentative `priority_next` move.
                        let mut next_priority = h.priority_next.clone();
                        next_priority.push(msg.clone());
                        Next::PriorityNext(queue_write_for_opts(key, h, None, Some(&next_priority), None, true))
                    } else {
                        flush_steering_returned(h, None);
                        h.queue_gen = h.queue_gen.wrapping_add(1);
                        queue::restore_relative(&mut h.queue, msg.clone(), &before_ids, &after_ids);
                        let why = if HANDING_OVER.load(Ordering::SeqCst) {
                            "Codealong is updating its server."
                        } else if !h.permissions.is_empty() {
                            "It's waiting on you: answer it first."
                        } else {
                            "Its turn ended and another started; it's still queued."
                        };
                        Next::Restored(why)
                    }
                };
                match next {
                    Next::PriorityNext(write) => {
                        if let Some(w) = write.as_ref() {
                            if let Err(e) = write_queue(&sync, key, w) {
                                {
                                    let mut st = state();
                                    if let Some(h) = st.sessions.get_mut(key) {
                                        rollback_steer_claim(h, msg, &before_ids, &after_ids, &orig_turn, orig_cancel_gen, HANDING_OVER.load(Ordering::SeqCst));
                                    }
                                }
                                // Persist the restored queue if the failure was transient so a
                                // restart won't lose an automated prompt or return a user draft.
                                note_queue_locked(&sync, key);
                                drop(sync);
                                notify(Change::Board);
                                bail!("Couldn't save queue state for next turn: {e:#}");
                            }
                        }
                        enum CommitOutcome {
                            Committed,
                            Stopped(bool),
                            Superseded,
                        }
                        let outcome = {
                            let mut st = state();
                            if let Some(h) = st.sessions.get_mut(key) {
                                if h.steering.as_ref().is_some_and(|sc| sc.superseded) {
                                    flush_steering_returned(h, None);
                                    h.queue_gen = h.queue_gen.wrapping_add(1);
                                    CommitOutcome::Superseded
                                } else if turn_stopped_or_failed(&orig_turn, orig_cancel_gen, h) {
                                    let returned = queue::is_user(&msg);
                                    flush_steering_returned(h, Some(&msg));
                                    h.queue_gen = h.queue_gen.wrapping_add(1);
                                    CommitOutcome::Stopped(returned)
                                } else {
                                    flush_steering_returned(h, None);
                                    h.priority_next.push(msg.clone());
                                    h.queue_gen = h.queue_gen.wrapping_add(1);
                                    CommitOutcome::Committed
                                }
                            } else {
                                CommitOutcome::Committed
                            }
                        };
                        match outcome {
                            CommitOutcome::Committed => Next::PriorityNext(None),
                            CommitOutcome::Stopped(returned) => {
                                note_queue_locked(&sync, key);
                                Next::Stopped(returned)
                            }
                            CommitOutcome::Superseded => {
                                note_queue_locked(&sync, key);
                                Next::Restored("A newer review for that pull request already replaced it.")
                            }
                        }
                    }
                    other => {
                        note_queue_locked(&sync, key);
                        other
                    }
                }
            };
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
                        // `h.steering` is still present and we recover it here.
                        let still_held = state().sessions.get(key).is_some_and(|h| h.steering.is_some());
                        if still_held {
                            restore_non_delivered(msg, &before_ids, &after_ids, &orig_turn);
                        }
                        Err(e)
                    }
                },
            }
        }
        SteerWire::Outcome(SteerOutcome::Failed) => {
            restore_non_delivered(msg, &before_ids, &after_ids, &orig_turn);
            bail!("The agent didn't take it into the turn.");
        }
        SteerWire::Refused(e) => {
            restore_non_delivered(msg, &before_ids, &after_ids, &orig_turn);
            Err(e)
        }
        SteerWire::Uncertain(e) => {
            {
                let mut st = state();
                if let Some(h) = st.sessions.get_mut(key) {
                    flush_steering_returned(h, None);
                }
            }
            note_queue(key);
            notify(Change::Board);
            bail!("Couldn't confirm Send now ({e:#}): it may have already reached the agent, so it wasn't put back in the queue.");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::queue::QueueAuthor;
    use super::super::remember::{load_remembered_in, queue_write_for, Remembered};
    use super::super::tests::{heard, stand_in};
    use super::super::{begin, cancel, init_caps, key_of, queue, send, state, Hosted, STEERS, STEERS_PROMPT_REQUIRED};
    use super::*;
    use crate::model::Harness;
    use crate::store;

    fn account(name: &str, harness: &str) -> AccountCfg {
        serde_json::from_value(json!({ "name": name, "harness": harness, "home": "/h" })).unwrap()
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
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn init_caps_gates_hosted_send_now_on_verified_version_or_explicit_capability() {
        let claude_0114 = json!({
            "agentInfo": { "name": CLAUDE_AGENT_ACP_NAME, "version": "0.114.0" },
            "_meta": { "steering": { "supported": true } }
        });
        let claude_063 = json!({
            "agentInfo": { "name": CLAUDE_AGENT_ACP_NAME, "version": "0.63.0" },
            "_meta": { "steering": { "supported": true } }
        });
        let codex_init = json!({
            "agentInfo": { "name": "@agentclientprotocol/codex-acp", "version": "1.13.1" },
            "_meta": { "steering": { "supported": true } }
        });
        let explicit_init = json!({
            "agentInfo": { "name": "custom-acp", "version": "1.0.0" },
            "_meta": { "steering": { "supported": true, "promptRequired": true } }
        });
        let claude_caps = init_caps(&claude_0114);
        let old_claude_caps = init_caps(&claude_063);
        let codex_caps = init_caps(&codex_init);
        let explicit_caps = init_caps(&explicit_init);
        assert_eq!(claude_caps.get(STEERS_PROMPT_REQUIRED), Some(&Value::Bool(true)));
        assert_eq!(claude_caps.get(STEERS_PROMPT_REQUIRED_VERIFIED), Some(&Value::Bool(true)));
        assert_eq!(old_claude_caps.get(STEERS), Some(&Value::Bool(true)));
        assert_eq!(old_claude_caps.get(STEERS_PROMPT_REQUIRED), None, "v0.63.0 ignores idleBehavior and must not pass");
        assert_eq!(codex_caps.get(STEERS), Some(&Value::Bool(true)));
        assert_eq!(codex_caps.get(STEERS_PROMPT_REQUIRED), None);
        assert_eq!(explicit_caps.get(STEERS_PROMPT_REQUIRED), Some(&Value::Bool(true)));
        assert_eq!(explicit_caps.get(STEERS_PROMPT_REQUIRED_VERIFIED), Some(&Value::Bool(true)));

        // SemVer precedence & malformed-version rejection: `0.81.2-rc.1` and `0.81.2.1` must fail,
        // while `0.81.2`, `0.81.2+build`, and `0.81.3-rc.1` pass.
        for (ver, expected) in [
            ("0.81.2", true),
            ("v0.81.2+build.7", true),
            ("0.81.3-rc.1", true),
            ("0.81.2-rc.1", false),
            ("0.81.2-rc.1+build.1", false),
            ("0.81.2.1", false),
            ("0.81.2+", false),
            ("0.81.2-", false),
        ] {
            let caps = init_caps(&json!({
                "agentInfo": { "name": CLAUDE_AGENT_ACP_NAME, "version": ver },
                "_meta": { "steering": { "supported": true } }
            }));
            assert_eq!(caps.get(STEERS_PROMPT_REQUIRED) == Some(&Value::Bool(true)), expected, "version {ver}");
        }

        // Codex with a second prompt waiting must not be steerable via hosted Send now, while aside `steer` still works.
        let acct = "test-codex-gate";
        let (dir, key) = setup(acct, Harness::Codex, &steer_script("startedNewTurn"), codex_caps);
        let (q1, _q2) = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            (queue::enqueue(h, "first".into(), Some(QueueAuthor::User)), queue::enqueue(h, "second".into(), Some(QueueAuthor::User)))
        };
        assert!(!can_steer(&key));
        assert!(steer_queued(&account(acct, "codex"), &key, &q1.id, None).is_err());
        assert_eq!(state().sessions[&key].queue.len(), 2, "both queued prompts stay untouched");
        assert!(heard(&dir).is_empty(), "codex-acp must not receive _session/steering from hosted Send now");
        assert!(steer(&key, "aside answer").unwrap().is_some());
        assert_eq!(heard(&dir).len(), 1);
        assert!(!heard(&dir)[0].contains("idleBehavior"), "{}", heard(&dir)[0]);
        cleanup(acct, &key, &dir);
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
        let sent = steer_direct(&key2, "maybe delivered", true, Duration::from_millis(250), &dir2, &dir2).unwrap().unwrap();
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
        let err = steer_queued_with(&account(acct, "claude"), &key, &q.id, None, Duration::from_millis(250), &dir, &dir).unwrap_err().to_string();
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
        let wire = send_steer_guarded(&ag, &key, "s1", "stale steer", &Some(orig_turn), None, 0, None, true, Duration::from_secs(2), &dir, &dir);
        assert!(matches!(wire, SteerWire::PreWriteAborted));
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
        let said = steer_direct(&key, &text, true, REQUEST_TIMEOUT, &images, &files).unwrap().unwrap();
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
            h.turn = Some(Claim::already_sent());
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

        let err = steer_queued_with(&a, &key, &q1, None, Duration::from_millis(200), &dir, &dir).unwrap_err().to_string();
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

        let err = steer_queued_with(&a, &key, &q1, None, Duration::from_millis(200), &dir, &dir).unwrap_err().to_string();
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
                queue::HeldPrompt { id: user_msg.id.clone(), at: user_msg.at, text: "User waiting".into(), author: Some(QueueAuthor::User) },
                queue::HeldPrompt { id: review2.id.clone(), at: review2.at, text: crate::send::by_codealong("Automated PR review 2"), author: Some(QueueAuthor::Codealong) },
            ],
            ..Default::default()
        };
        let r1_held = queue::HeldPrompt { id: review1.id.clone(), at: review1.at, text: crate::send::by_codealong("Automated PR review 1"), author: Some(QueueAuthor::Codealong) };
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
        super::super::finish_turn_fields(&mut cancelled_ho, &cancelled_turn, &Ok(json!({ "stopReason": "cancelled" })), false, Some(1000), None, 1100);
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
            let before_ids = queue::slot_keys(&h.queue[..1]);
            let after_ids = queue::slot_keys(&h.queue[2..]);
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
        assert!(err.contains("newer review"), "{err}");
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
            let before_ids = queue::slot_keys(&h.queue[..1]);
            let after_ids = queue::slot_keys(&h.queue[2..]);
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

        let err = steer_queued_with(&a, &key, &q1, None, Duration::from_millis(150), &dir, &dir).unwrap_err().to_string();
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

        let err = steer_queued_with(&a, &key, &q1, None, Duration::from_millis(150), &dir, &dir).unwrap_err().to_string();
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
            h.steering = Some(SteerClaim { msg: b, written: true, superseded: false, before_ids: vec![qa.id.clone()], after_ids: Vec::new(), deferred_returned: Vec::new() });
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

        let sent = steer_direct(&key, "reply box slow steer", true, Duration::from_millis(200), &dir, &dir)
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

        let err = steer_queued_with(&a, &key, &qa, None, Duration::from_millis(200), &dir, &dir).unwrap_err().to_string();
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
            h.steering = Some(SteerClaim::new(msg.clone(), Vec::new(), Vec::new()));
            (prep, msg)
        };
        let prev_turn = prep.prev_turn.clone();
        // Spawn a helper that calls `notify_superseded` once the steer RPC is written, simulating
        // settlement recorded under `recovery` right as the timeout fires.
        let key_bg = key.clone();
        let saw_bg = saw_steer.clone();
        let bg = std::thread::spawn(move || {
            wait_until("steer written", 10, || saw_bg.exists());
            let mut st = state();
            if let Some(h) = st.sessions.get_mut(&key_bg) {
                // Record `prev_settled` directly and clear `superseded` WITHOUT sending on `tx`,
                // forcing `finish_prompt_steer` to hit `recv_timeout` -> `Err(Timeout)` and
                // observe `rec.prev_settled` under the shared `recovery` lock!
                if let Some(s) = h.superseded.take() {
                    let mut rec = s.recovery.lock().unwrap();
                    rec.prev_settled = Some(Ok(json!({ "stopReason": "end_turn" })));
                }
            }
        });

        let text = msg.text.clone();
        let res = finish_prompt_steer(&key, &text, prep, Some((msg, Vec::new(), Vec::new())), Duration::from_millis(300), &dir, &dir).unwrap();
        bg.join().unwrap();
        assert!(matches!(res, PromptSteerResult::Steered(_)), "must observe prev_settled under lock instead of timing out: {res:?}");
        // Releasing `-32603` now must recover and re-run the prompt cleanly!
        std::fs::write(&reject_gate, "go").unwrap();
        wait_until("rejected prompt recovered and ran", 10, || !state().sessions[&key].running && state().sessions[&key].queue.is_empty());
        assert_eq!(state().sessions[&key].error, None);
        let sends = heard(&dir).into_iter().filter(|l| l.contains("Recover across lock")).count();
        assert_eq!(sends, 2, "prompt must be recovered and run after lock-synchronized handoff");
        let _ = (first_prompt_id, prev_turn);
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

        let steered = steer_queued(&a, &key, &qb, None).unwrap();
        assert_eq!(steered.message, "Sent into the turn it's taking.");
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
        let _qa = send(&a, &key, "Draft A", None).unwrap().queued.unwrap();
        let qb = send(&a, &key, "Draft B", None).unwrap().queued.unwrap();
        let _qc = send(&a, &key, "Draft C", None).unwrap().queued.unwrap();

        // Steer B; previous turn ends cleanly and clears `h.steering`.
        steer_queued(&a, &key, &qb, None).unwrap();
        assert!(state().sessions[&key].steering.is_none());

        // Press Stop before B's rejection arrives: A and C move into `h.returned`.
        super::super::cancel(&key).unwrap();
        {
            let st = state();
            let returned: Vec<&str> = st.sessions[&key].returned.iter().map(|m| m.text.as_str()).collect();
            assert_eq!(returned, vec!["Draft A", "Draft C"]);
        }

        // Now release B's `-32603` rejection: B must insert before C in `h.returned` -> [A, B, C].
        std::fs::write(&reject_gate, "go").unwrap();
        wait_until("turn finishes with B restored before C", 10, || !state().sessions[&key].running);
        let returned: Vec<String> = state().sessions[&key].returned.iter().map(|m| m.text.clone()).collect();
        assert_eq!(returned, vec!["Draft A", "Draft B", "Draft C"], "B must restore ahead of surviving C in h.returned");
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
        let (stdin_fd, stdout_fd) = (h.stdin_fd, h.stdout_fd);
        let json_str = serde_json::to_string(&h).unwrap();
        let mut round_tripped: super::super::handover::Handed = serde_json::from_str(&json_str).unwrap();
        round_tripped.stdin_fd = stdin_fd;
        round_tripped.stdout_fd = stdout_fd;
        h.stdin_fd = -1;
        h.stdout_fd = -1;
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
}
