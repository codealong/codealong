//! Concurrent `session/prompt` steering (`agy acp`, since 1.5.0), where a second `session/prompt`
//! supersedes the active prompt (which settles with `end_turn`) and becomes the turn owner, or
//! returns JSON-RPC `-32603` without superseding it. Owns the supersession handshake, timeout
//! recovery, and live server handover snapshot (`SteerRecoverySnapshot`, `SteerHandoff`).

use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::super::handover::AgentLease;
use super::super::queue::{HeldPrompt, QueueAuthor};
use super::super::remember::{lock_turn_sync, note_queue_locked, queue_write_for, queue_write_for_opts, write_queue};
use super::super::{notify, prompt_blocks_in, queue, retire_if_stale, run_turn_loop, state, Agent, Change, Claim, Hosted, TurnStart, HANDING_OVER};
use super::{flush_matching_steering, flush_steering_returned, merge_steering_returned, persist_after_delivery, turn_stopped_or_failed, Steered};
use crate::rpc;

pub(in crate::acp) enum NewSteerOutcome {
    Ok,
    Refused(anyhow::Error),
    Uncertain(anyhow::Error),
}

pub(in crate::acp) enum SteerSignal {
    PreviousSettled,
    NewSettled(NewSteerOutcome),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::acp) enum HandoffState {
    #[default]
    Pending,
    HandedOff,
    NewFailed,
    TimedOut,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(in crate::acp) enum SettledOutcome {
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
pub(in crate::acp) struct SteerRecoverySnapshot {
    pub(in crate::acp) queued: Option<(HeldPrompt, Vec<String>, Vec<String>)>,
    pub(in crate::acp) direct: Option<HeldPrompt>,
    pub(in crate::acp) prev_outcome: Option<SettledOutcome>,
}

#[derive(Debug, Default)]
pub(in crate::acp) struct HandoffRecovery {
    pub(in crate::acp) state: HandoffState,
    pub(in crate::acp) queued: Option<(HeldPrompt, Vec<String>, Vec<String>)>,
    /// Retained copy of a reply-box direct steer (`queued == None`) so if the UI clears the draft
    /// after an uncertain or handed-off result and the adapter later explicitly rejects the steer,
    /// the draft returns to `h.returned` exactly once.
    pub(in crate::acp) direct: Option<HeldPrompt>,
    /// ID of the `SteerClaim` owned by this prompt steer so timeout/exit cleanup only flushes its
    /// own claim and never touches a newer steer.
    pub(in crate::acp) steer_id: Option<String>,
    pub(in crate::acp) prev_cancel_gen: u64,
    /// Previous prompt's settlement recorded under this lock by `notify_superseded` so timeout
    /// ownership and settlement cannot race or drop the result.
    pub(in crate::acp) prev_settled: Option<Result<Value>>,
    /// Previous prompt's full outcome (`end_turn`, `refusal`, `max_tokens`, `cancelled`, or `Err`)
    /// retained across handoff so a delayed `-32603` rejection recovers both the selected prompt
    /// and the previous turn's outcome.
    pub(in crate::acp) prev_outcome: Option<SettledOutcome>,
}

/// Snapshots `rec` for `acp/handover.rs` when a prompt steer has already handed off and still
/// needs recovery data in case the replacement RPC is later rejected after `exec`.
pub(in crate::acp) fn snapshot_recovery(rec: &Arc<Mutex<HandoffRecovery>>) -> Option<SteerRecoverySnapshot> {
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
pub(in crate::acp) struct SupersededWait {
    pub(in crate::acp) prev_turn: Claim,
    pub(in crate::acp) prev_prompt_id: u64,
    pub(in crate::acp) recovery: Arc<Mutex<HandoffRecovery>>,
    pub(in crate::acp) tx: mpsc::Sender<SteerSignal>,
}

impl SupersededWait {
    fn matches(&self, turn: &Claim, req_id: u64) -> bool {
        self.prev_turn.is(turn) && self.prev_prompt_id == req_id
    }

    pub(in crate::acp) fn timed_out_steer_id(&self) -> Option<Option<String>> {
        let rec = self.recovery.lock().unwrap_or_else(|e| e.into_inner());
        (rec.state == HandoffState::TimedOut).then(|| rec.steer_id.clone())
    }
}

/// Coordinates ownership of a prompt-based steer's `session/prompt` between `finish_prompt_steer`
/// and the `run_turn_loop` thread awaiting its response.
pub(in crate::acp) struct SteerHandoff {
    pub(in crate::acp) key: String,
    pub(in crate::acp) prev_turn: Claim,
    pub(in crate::acp) prev_prompt_id: u64,
    pub(in crate::acp) new_turn: Claim,
    pub(in crate::acp) prev_steer_recovery: Option<(Claim, Arc<Mutex<HandoffRecovery>>)>,
    pub(in crate::acp) recovery: Arc<Mutex<HandoffRecovery>>,
    pub(in crate::acp) tx: mpsc::Sender<SteerSignal>,
}

impl SteerHandoff {
    /// Rebuilds a post-handoff `SteerHandoff` and live `HandoffRecovery` after server handover
    /// (`acp/handover.rs`) so a delayed `-32603` rejection on the resumed RPC still recovers the
    /// selected prompt and settles the previous turn's outcome.
    pub(in crate::acp) fn from_handed(key: &str, turn: &Claim, snap: SteerRecoverySnapshot) -> (Self, Arc<Mutex<HandoffRecovery>>) {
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
    pub(in crate::acp) fn on_settled(self, ag: &Agent, raw: std::result::Result<Value, rpc::Failure>) -> Option<Result<Value>> {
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
pub(in crate::acp) fn notify_superseded(h: &mut Hosted, turn: &Claim, req_id: Option<u64>, r: Result<Value>) -> bool {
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


pub(in crate::acp) struct PromptSteerPrep {
    pub(in crate::acp) ag: AgentLease,
    pub(in crate::acp) session_id: String,
    pub(in crate::acp) prev_turn: Claim,
    pub(in crate::acp) prev_prompt_id: u64,
    pub(in crate::acp) prev_since: i64,
    pub(in crate::acp) prev_cancel_gen: u64,
    pub(in crate::acp) prev_steer_recovery: Option<(Claim, Arc<Mutex<HandoffRecovery>>)>,
    pub(in crate::acp) new_turn: Claim,
    pub(in crate::acp) recovery: Arc<Mutex<HandoffRecovery>>,
    pub(in crate::acp) signal_tx: mpsc::Sender<SteerSignal>,
    pub(in crate::acp) signal_rx: mpsc::Receiver<SteerSignal>,
}

/// Swaps turn ownership on `h` to a fresh `Claim::already_sent()` and registers `h.superseded`
/// for `(prev_turn, prev_prompt_id)` so the old `run_turn_loop` hands off quietly when `agy acp`
/// supersedes it.
pub(in crate::acp) fn prep_prompt_steer(h: &mut Hosted, ag: AgentLease) -> Option<PromptSteerPrep> {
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
pub(in crate::acp) enum PromptSteerResult {
    Steered(Steered),
    FallbackToSend,
    Uncertain(String),
}

pub(in crate::acp) fn rollback_prompt_steer(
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
    sync: super::super::remember::SyncGuard,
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

pub(in crate::acp) fn finish_prompt_steer_after_write(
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

pub(in crate::acp) fn finish_prompt_steer(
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
        Ready(Option<super::super::remember::QueueWrite>),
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

