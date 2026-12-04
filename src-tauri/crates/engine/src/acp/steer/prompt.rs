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
use super::super::remember::{failed_turn_mark, lock_turn_sync, note_queue_and_turn_locked, note_queue_locked, queue_write_for, queue_write_for_opts, write_queue};
use super::super::{notify, prompt_blocks_in, queue, retire_if_stale, run_turn_loop, state, Agent, Change, Claim, Hosted, TurnMark, TurnStart, HANDING_OVER};
use super::{flush_matching_steering, flush_steering_returned, merge_steering_returned, persist_after_delivery, turn_stopped_or_failed, FlightOutcome, RollbackGuard, Steered};
use crate::model::QueuedMessage;
use crate::rpc;

pub(in crate::acp) enum NewSteerOutcome {
    Ok(Option<RollbackGuard>),
    Refused(anyhow::Error, Option<RollbackGuard>),
    Uncertain(anyhow::Error, Option<RollbackGuard>),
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
    /// Handover timeout fallback already finalized recovery/delivery in `Hosted`; a late
    /// `SteerHandoff::on_settled` waiter waking before `exec` must return `None` without touching
    /// the session or failing the turn.
    FallbackSettled,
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

    pub(in crate::acp) fn is_clean(&self) -> bool {
        matches!(self, Self::Ok(v) if !matches!(v.get("stopReason").and_then(Value::as_str), Some("cancelled" | "refusal" | "max_tokens")))
    }
}

/// Serializable post-handoff steer recovery carried across a server `exec` (`acp/handover.rs`)
/// while the replacement `session/prompt` RPC is still waiting for the adapter.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(in crate::acp) struct SteerRecoverySnapshot {
    pub(in crate::acp) queued: Option<(HeldPrompt, Vec<String>, Vec<String>)>,
    pub(in crate::acp) direct: Option<HeldPrompt>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(in crate::acp) direct_before_ids: Vec<String>,
    pub(in crate::acp) prev_outcome: Option<SettledOutcome>,
    #[serde(default)]
    pub(in crate::acp) superseded: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(in crate::acp) deferred_returned: Vec<QueuedMessage>,
}

#[derive(Debug, Default)]
pub(in crate::acp) struct HandoffRecovery {
    pub(in crate::acp) state: HandoffState,
    pub(in crate::acp) queued: Option<(HeldPrompt, Vec<String>, Vec<String>)>,
    /// Retained copy of a direct steer (`queued == None`, with its original sender's `QueueAuthor`)
    /// so if the UI clears the draft after an uncertain or handed-off result and the adapter later
    /// explicitly rejects the steer, a user-authored draft returns to `h.returned` exactly once.
    pub(in crate::acp) direct: Option<HeldPrompt>,
    /// Queue item IDs that already sat in `h.queue` when a direct steer was sent, so Stop/rejection
    /// merges a rejected direct steer after pre-existing drafts and ahead of later ones.
    pub(in crate::acp) direct_before_ids: Vec<String>,
    /// ID of the `SteerClaim` owned by this prompt steer so timeout/exit cleanup only flushes its
    /// own claim and never touches a newer steer.
    pub(in crate::acp) steer_id: Option<String>,
    pub(in crate::acp) superseded: bool,
    pub(in crate::acp) prev_cancel_gen: u64,
    /// Previous prompt's settlement recorded under this lock by `notify_superseded` so timeout
    /// ownership and settlement cannot race or drop the result.
    pub(in crate::acp) prev_settled: Option<Result<Value>>,
    /// Previous prompt's full outcome (`end_turn`, `refusal`, `max_tokens`, `cancelled`, or `Err`)
    /// retained across handoff so a delayed `-32603` rejection recovers both the selected prompt
    /// and the previous turn's outcome.
    pub(in crate::acp) prev_outcome: Option<SettledOutcome>,
    /// Prompts drained on Stop while this post-handoff steer is still unresolved; held out of
    /// `h.returned` until the replacement `session/prompt` settles so an open `SessionReply`
    /// cannot acknowledge later drafts ahead of a delayed `-32603` rejection.
    pub(in crate::acp) deferred_returned: Vec<QueuedMessage>,
    /// Earlier post-handoff recovery `(prev_turn, prev_rec)` parked while a consecutive prompt
    /// steer is pending, so own-PR review supersession, anchor renames, disk snapshots, and
    /// timeout-fallback rejection all reach or restore it cleanly.
    pub(in crate::acp) prev_recovery: Option<(Claim, Arc<Mutex<HandoffRecovery>>)>,
    /// Superseded `(prev_turn, prev_prompt_id)` owned before this steer so handover timeout
    /// fallback can restore turn ownership and `prev_recovery` if `prev` is still pending.
    pub(in crate::acp) prev_prompt: Option<(Claim, u64)>,
}

/// Visits `rec` and any parked `prev_recovery` chain one mutex lock at a time so nested
/// `HandoffRecovery` locks are never held simultaneously.
pub(in crate::acp) fn visit_recovery_chain(rec: &Arc<Mutex<HandoffRecovery>>, mut f: impl FnMut(&mut HandoffRecovery)) {
    let mut cur = Some(rec.clone());
    while let Some(node) = cur {
        let next = {
            let mut r = node.lock().unwrap_or_else(|e| e.into_inner());
            f(&mut r);
            r.prev_recovery.as_ref().map(|(_, p)| p.clone())
        };
        cur = next;
    }
}

/// Snapshots `rec` for `acp/handover.rs` when a prompt steer has already handed off and still
/// needs recovery data (or deferred returned drafts) while the replacement RPC stays open.
pub(in crate::acp) fn snapshot_recovery(rec: &Arc<Mutex<HandoffRecovery>>) -> Option<SteerRecoverySnapshot> {
    let r = rec.lock().unwrap_or_else(|e| e.into_inner());
    let has_recovery = r.prev_outcome.is_some() && (r.queued.is_some() || r.direct.is_some());
    if r.state == HandoffState::HandedOff && (has_recovery || !r.deferred_returned.is_empty()) {
        Some(SteerRecoverySnapshot {
            queued: r.queued.clone(),
            direct: r.direct.clone(),
            direct_before_ids: r.direct_before_ids.clone(),
            prev_outcome: r.prev_outcome.clone(),
            superseded: r.superseded,
            deferred_returned: r.deferred_returned.clone(),
        })
    } else {
        None
    }
}

/// Flushes any `deferred_returned` entries from `h.steer_recovery` (and any parked `prev_recovery`
/// chain) into `h.returned` and clears `h.steer_recovery`. Returns whether `h.returned` changed OR
/// a disk-backed recovery (whose uncertain queued user draft was serialized into `hosted.json`'s
/// `returned`) was cleared so callers rewrite `hosted.json` and don't leave delivered drafts behind.
pub(in crate::acp) fn flush_steer_recovery(h: &mut Hosted) -> bool {
    let Some((_, rec)) = h.steer_recovery.take() else { return false };
    let had_disk = recovery_had_disk_returned(&rec);
    flush_recovery_chain_deferred(h, &rec) || had_disk
}

/// Whether `rec` or any parked `prev_recovery` node contributed a prompt to `hosted.json`'s
/// persisted `returned` list (`snapshot_recovery_chain_returned`), so clearing the recovery must
/// rewrite `hosted.json` even when `h.returned` itself did not gain any new items.
pub(in crate::acp) fn recovery_had_disk_returned(rec: &Arc<Mutex<HandoffRecovery>>) -> bool {
    let mut had = false;
    visit_recovery_chain(rec, |r| {
        if !r.deferred_returned.is_empty()
            || (!r.superseded
                && r.prev_outcome.as_ref().is_some_and(|p| !p.is_clean())
                && r.queued.as_ref().is_some_and(|(m, _, _)| queue::is_user(m)))
        {
            had = true;
        }
    });
    had
}

fn snapshot_recovery_chain_returned_nodes(rec: &Arc<Mutex<HandoffRecovery>>) -> Vec<Arc<Mutex<HandoffRecovery>>> {
    let mut chain = Vec::new();
    let mut cur = Some(rec.clone());
    while let Some(node) = cur {
        let next = node.lock().unwrap_or_else(|e| e.into_inner()).prev_recovery.as_ref().map(|(_, p)| p.clone());
        chain.push(node);
        cur = next;
    }
    chain
}

/// Projects `rec` and every parked `prev_recovery` node (oldest to newest, preserving FIFO order
/// and deduplicating IDs) onto `returned` for `hosted.json` persistence (`remember.rs`), so an
/// unresolved uncertain steer parked behind a consecutive steer is never erased from disk.
pub(in crate::acp) fn snapshot_recovery_chain_returned(rec: &Arc<Mutex<HandoffRecovery>>, returned: &mut Vec<QueuedMessage>) {
    for node in snapshot_recovery_chain_returned_nodes(rec).into_iter().rev() {
        let r = node.lock().unwrap_or_else(|e| e.into_inner());
        let uncertain_queued = if !r.superseded && r.prev_outcome.as_ref().is_some_and(|p| !p.is_clean()) {
            r.queued.as_ref()
        } else {
            None
        };
        if let Some((msg, before, after)) = uncertain_queued {
            merge_steering_returned(returned, Some(msg), before, after, &r.deferred_returned);
        } else if !r.deferred_returned.is_empty() {
            merge_steering_returned(returned, None, &[], &[], &r.deferred_returned);
        }
    }
}

/// Merges any surviving user-authored selected prompt (`queued`, when unsuperseded and the
/// previous turn outcome was unsuccessful) and `deferred_returned` drafts from a handed-over
/// `SteerRecoverySnapshot` into `returned` using its saved ordering anchors. Strips any
/// compatibility copies of `snap.deferred_returned` already present in `returned` before merging
/// so an unanchored selected prompt lands ahead of its later deferred drafts (`[A, B]`).
pub(in crate::acp) fn merge_snapshot_returned(snap: &SteerRecoverySnapshot, returned: &mut Vec<QueuedMessage>) {
    let uncertain_queued = if !snap.superseded && snap.prev_outcome.as_ref().is_some_and(|p| !p.is_clean()) {
        snap.queued.as_ref()
    } else {
        None
    };
    if let Some((msg, before, after)) = uncertain_queued {
        if !snap.deferred_returned.is_empty() {
            returned.retain(|m| !snap.deferred_returned.iter().any(|d| d.id == m.id));
        }
        merge_steering_returned(returned, Some(msg), before, after, &snap.deferred_returned);
    } else if !snap.deferred_returned.is_empty() {
        merge_steering_returned(returned, None, &[], &[], &snap.deferred_returned);
    }
}

/// Whether `snap` carries any user-authored prompt or deferred draft that must be merged on
/// failed reattachment or missing-waiter handover recovery.
pub(in crate::acp) fn snapshot_has_returned(snap: &SteerRecoverySnapshot) -> bool {
    !snap.deferred_returned.is_empty()
        || (!snap.superseded
            && snap.prev_outcome.as_ref().is_some_and(|p| !p.is_clean())
            && snap.queued.as_ref().is_some_and(|(m, _, _)| queue::is_user(m)))
}

fn live_claim_superseded(h: &Hosted, steer_id: Option<&str>) -> bool {
    steer_id.is_some_and(|id| h.steering.as_ref().is_some_and(|sc| sc.msg.id == id && sc.superseded))
}

fn flush_recovery_chain_deferred(h: &mut Hosted, rec: &Arc<Mutex<HandoffRecovery>>) -> bool {
    let mut chain = Vec::new();
    let mut cur = Some(rec.clone());
    while let Some(node) = cur {
        let next = node.lock().unwrap_or_else(|e| e.into_inner()).prev_recovery.take().map(|(_, p)| p);
        chain.push(node);
        cur = next;
    }
    let mut changed = false;
    for node in chain.into_iter().rev() {
        changed |= flush_recovery_deferred(h, &node);
    }
    changed
}

fn flush_recovery_deferred(h: &mut Hosted, rec: &Arc<Mutex<HandoffRecovery>>) -> bool {
    let deferred = std::mem::take(&mut rec.lock().unwrap_or_else(|e| e.into_inner()).deferred_returned);
    if deferred.is_empty() {
        return false;
    }
    let before = h.returned.len();
    merge_steering_returned(&mut h.returned, None, &[], &[], &deferred);
    h.returned.len() != before
}

/// Moves matching `h.steering` (`superseded`, live anchors, and any `deferred_returned`) into
/// `recovery` when handoff clears `h.steering` while the replacement `session/prompt` can still
/// return `-32603`. If `recovery` is already detached (the replacement prompt settled and cleared
/// `h.steer_recovery` first), flushes any matching `h.steering` and `recovery.deferred_returned`
/// straight into `h.returned` so deferred drafts are never lost. Returns whether `h.steering` or
/// `h.returned` changed.
fn transfer_steering_to_recovery(h: &mut Hosted, recovery: &Arc<Mutex<HandoffRecovery>>, steer_id: Option<&str>) -> bool {
    let attached = h.steer_recovery.as_ref().is_some_and(|(_, r)| Arc::ptr_eq(r, recovery));
    if !attached {
        return flush_matching_steering(h, steer_id, None) | flush_recovery_deferred(h, recovery);
    }
    let matches = steer_id.is_some_and(|id| h.steering.as_ref().is_some_and(|sc| sc.msg.id == id));
    let sc = matches.then(|| h.steering.take()).flatten();
    let Some(sc) = sc else { return false };
    let mut rec = recovery.lock().unwrap_or_else(|e| e.into_inner());
    if sc.superseded {
        rec.superseded = true;
    }
    if let Some((_, ref mut b, ref mut a)) = rec.queued {
        *b = sc.before_ids;
        *a = sc.after_ids;
    }
    for d in sc.deferred_returned {
        if !rec.deferred_returned.iter().any(|e| e.id == d.id) {
            rec.deferred_returned.push(d);
        }
    }
    true
}

/// Clears `h.steering` when a held transfer (`send_held` / `enqueue_running`) discovers that a
/// newer own-PR review already superseded it under `state()`.
pub(in crate::acp) fn take_superseded_held(h: &mut Hosted) -> bool {
    if !h.steering.as_ref().is_some_and(|sc| sc.superseded) {
        return false;
    }
    flush_steering_returned(h, None);
    super::super::options::reconcile_after_prompt_switch(h);
    h.queue_gen = h.queue_gen.wrapping_add(1);
    true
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
    pub(in crate::acp) rollback_guard: Option<RollbackGuard>,
}

impl SteerHandoff {
    /// Rebuilds a post-handoff `SteerHandoff` and live `HandoffRecovery` after server handover
    /// (`acp/handover.rs`) so a delayed `-32603` rejection on the resumed RPC still recovers the
    /// selected prompt and settles the previous turn's outcome.
    pub(in crate::acp) fn from_handed(
        key: &str,
        turn: &Claim,
        snap: SteerRecoverySnapshot,
        ag: Arc<Agent>,
        req_id: u64,
        rollback_guard: RollbackGuard,
    ) -> (Self, Arc<Mutex<HandoffRecovery>>) {
        let steer_id = snap.queued.as_ref().map(|(m, _, _)| m.id.clone());
        let recovery = Arc::new(Mutex::new(HandoffRecovery {
            state: HandoffState::HandedOff,
            queued: snap.queued,
            direct: snap.direct,
            direct_before_ids: snap.direct_before_ids,
            steer_id,
            superseded: snap.superseded,
            // Handed-over `Hosted` starts with `cancel_gen = 0` and carries prior Stop in `turn.is_cancelled()`.
            prev_cancel_gen: 0,
            prev_settled: None,
            prev_outcome: snap.prev_outcome,
            deferred_returned: snap.deferred_returned,
            prev_recovery: None,
            prev_prompt: None,
        }));
        rollback_guard.attach_recovery(turn.clone(), recovery.clone());
        rollback_guard.set_rpc(ag, req_id);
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
                rollback_guard: Some(rollback_guard),
            },
            recovery,
        )
    }

    /// Called by `run_turn_loop` when the steering `session/prompt` settles. Returns `Some(r)` to
    /// run normal end-of-turn cleanup, or `None` when an early error won before handoff (or a
    /// delayed rejection arrived after timeout while the original prompt is still running) so
    /// ownership returns to the previous turn's waiter.
    pub(in crate::acp) fn on_settled(mut self, ag: &Agent, raw: std::result::Result<Value, rpc::Failure>) -> Option<Result<Value>> {
        match raw {
            Ok(v) => {
                if let Some(g) = self.rollback_guard.as_ref() {
                    g.mark_finishing(FlightOutcome::Delivered(Some(v.clone())));
                }
                let st_now = {
                    let mut rec = self.recovery.lock().unwrap_or_else(|e| e.into_inner());
                    if rec.state == HandoffState::FallbackSettled {
                        HandoffState::FallbackSettled
                    } else if rec.state == HandoffState::Pending {
                        rec.state = HandoffState::HandedOff;
                        HandoffState::Pending
                    } else {
                        rec.state
                    }
                };
                if st_now == HandoffState::FallbackSettled {
                    drop(self.rollback_guard);
                    return None;
                }
                #[cfg(test)]
                run_on_settled_before_lock_hook(&self.key);
                let guard = self.rollback_guard.take();
                let sync = lock_turn_sync();
                let (fallback_settled, changed) = {
                    let mut st = state();
                    let had_disk = recovery_had_disk_returned(&self.recovery);
                    let (fallback, transitioned, steer_id, deferred) = {
                        let mut rec = self.recovery.lock().unwrap_or_else(|e| e.into_inner());
                        if rec.state == HandoffState::FallbackSettled {
                            (true, false, None, Vec::new())
                        } else {
                            let def = if st_now == HandoffState::TimedOut { std::mem::take(&mut rec.deferred_returned) } else { Vec::new() };
                            rec.queued = None;
                            rec.direct = None;
                            rec.prev_outcome = None;
                            let trans = st_now == HandoffState::TimedOut && rec.state == HandoffState::TimedOut;
                            if trans {
                                rec.state = HandoffState::HandedOff;
                            }
                            (false, trans, rec.steer_id.clone(), def)
                        }
                    };
                    if fallback {
                        (true, false)
                    } else if let Some(h) = st.sessions.get_mut(&self.key) {
                        clear_matching_recovery(h, &self.new_turn);
                        let mut changed = had_disk | flush_matching_steering(h, steer_id.as_deref(), None) | flush_recovery_chain_deferred(h, &self.recovery);
                        if transitioned {
                            if h.superseded.as_ref().is_some_and(|s| s.matches(&self.prev_turn, self.prev_prompt_id)) {
                                h.superseded = None;
                            }
                            changed = true;
                        }
                        if !deferred.is_empty() {
                            merge_steering_returned(&mut h.returned, None, &[], &[], &deferred);
                            changed = true;
                        }
                        (false, changed)
                    } else {
                        (false, false)
                    }
                };
                if fallback_settled {
                    drop(sync);
                    drop(guard);
                    return None;
                }
                if changed {
                    note_queue_locked(&sync, &self.key);
                    drop(sync);
                    notify(Change::Board);
                } else {
                    drop(sync);
                }
                if st_now == HandoffState::Pending {
                    let _ = self.tx.send(SteerSignal::NewSettled(NewSteerOutcome::Ok(guard)));
                } else {
                    drop(guard);
                }
                Some(Ok(v))
            }
            Err(failure) => {
                let is_refused = matches!(failure, rpc::Failure::Refused(_));
                if let Some(g) = self.rollback_guard.as_ref() {
                    g.mark_finishing(if is_refused { FlightOutcome::NotDelivered } else { FlightOutcome::Uncertain });
                }
                let rollback_guard = self.rollback_guard.take().or_else(|| {
                    if is_refused {
                        let rec = self.recovery.lock().unwrap_or_else(|e| e.into_inner());
                        let g = RollbackGuard::new(&ag.account, &self.key, rec.steer_id.clone(), Some(self.prev_turn.clone()), rec.prev_cancel_gen);
                        g.mark_finishing(FlightOutcome::NotDelivered);
                        Some(g)
                    } else {
                        None
                    }
                });
                let err = ag.failure("session/prompt", failure);
                let mut st_now = {
                    let mut rec = self.recovery.lock().unwrap_or_else(|e| e.into_inner());
                    if rec.state == HandoffState::FallbackSettled {
                        HandoffState::FallbackSettled
                    } else if rec.state == HandoffState::Pending {
                        rec.state = HandoffState::NewFailed;
                        HandoffState::Pending
                    } else {
                        rec.state
                    }
                };
                if st_now == HandoffState::FallbackSettled {
                    drop(rollback_guard);
                    return None;
                }
                if st_now == HandoffState::Pending {
                    let outcome = if is_refused {
                        NewSteerOutcome::Refused(err, rollback_guard)
                    } else {
                        NewSteerOutcome::Uncertain(err, rollback_guard)
                    };
                    let _ = self.tx.send(SteerSignal::NewSettled(outcome));
                    return None;
                }
                #[cfg(test)]
                run_on_settled_before_lock_hook(&self.key);
                if st_now == HandoffState::TimedOut {
                    // Delayed settlement after timeout: synchronize with `notify_superseded` under
                    // `state()` -> `recovery` so Thread 1 and Thread 2 cannot race on `TimedOut`.
                    // If the original prompt is still pending, hand turn ownership back to Thread 1
                    // and restore any explicitly rejected prompt. If the original prompt already
                    // settled unsuccessfully while timed out, recover the draft and settle that
                    // original outcome.
                    let sync = lock_turn_sync();
                    enum TimedOutAction {
                        None(bool, HandoffState),
                        RestoredPrev,
                        SettlePrev(Result<Value>, Option<(i64, TurnMark)>),
                    }
                    let action = {
                        let mut st = state();
                        let (taken, cur_state) = {
                            let mut rec = self.recovery.lock().unwrap_or_else(|e| e.into_inner());
                            if rec.state == HandoffState::TimedOut {
                                rec.state = HandoffState::NewFailed;
                                (Some((rec.queued.take(), rec.direct.take(), std::mem::take(&mut rec.direct_before_ids), rec.steer_id.clone(), rec.superseded, rec.prev_cancel_gen, rec.prev_outcome.take(), std::mem::take(&mut rec.deferred_returned))), HandoffState::NewFailed)
                            } else {
                                (None, rec.state)
                            }
                        };
                        if let Some((queued, direct, direct_before_ids, steer_id, rec_superseded, prev_cancel_gen, prev_outcome, rec_deferred)) = taken {
                            if let Some(h) = st.sessions.get_mut(&self.key) {
                                clear_matching_recovery(h, &self.new_turn);
                                let still_ours = h.running && h.turn.as_ref().is_some_and(|t| t.is(&self.new_turn));
                                let prev_still_pending = h.superseded.as_ref().is_some_and(|s| s.matches(&self.prev_turn, self.prev_prompt_id));
                                let superseded = rec_superseded || live_claim_superseded(h, steer_id.as_deref());
                                if still_ours && prev_still_pending {
                                    h.superseded = None;
                                    if self.new_turn.is_cancelled() {
                                        self.prev_turn.mark_cancelled();
                                    }
                                    h.turn = Some(self.prev_turn.clone());
                                    h.prompt_id = Some(self.prev_prompt_id);
                                    h.steer_recovery = self.prev_steer_recovery.clone();
                                    recover_delayed_steer(h, is_refused && !superseded, queued, direct, &direct_before_ids, steer_id.as_deref(), rec_deferred, &self.prev_turn, prev_cancel_gen, true, self.prev_steer_recovery.as_ref().map(|(_, r)| r));
                                    TimedOutAction::RestoredPrev
                                } else if still_ours && prev_outcome.is_some() {
                                    let outcome = prev_outcome.unwrap();
                                    let prev_clean = outcome.is_clean();
                                    let prev_res = outcome.into_result();
                                    let done_turn_mark = if !prev_clean { failed_turn_mark(h, &self.new_turn, &prev_res, ag.client.is_closed(), h.since, crate::util::now_ms()) } else { None };
                                    h.superseded = None;
                                    recover_delayed_steer(h, is_refused && !superseded, queued, direct, &direct_before_ids, steer_id.as_deref(), rec_deferred, &self.new_turn, prev_cancel_gen, prev_clean, None);
                                    TimedOutAction::SettlePrev(prev_res, done_turn_mark)
                                } else if is_refused && prev_outcome.is_some() {
                                    let outcome = prev_outcome.unwrap();
                                    recover_superseded_delayed_steer(h, !superseded, queued, direct, &direct_before_ids, steer_id.as_deref(), rec_deferred, prev_cancel_gen, outcome.is_clean(), &self.recovery);
                                    TimedOutAction::SettlePrev(outcome.into_result(), None)
                                } else {
                                    let flushed = flush_matching_steering(h, steer_id.as_deref(), None)
                                        | {
                                            let before = h.returned.len();
                                            merge_steering_returned(&mut h.returned, None, &[], &[], &rec_deferred);
                                            h.returned.len() != before
                                        };
                                    TimedOutAction::None(flushed, cur_state)
                                }
                            } else {
                                TimedOutAction::None(false, cur_state)
                            }
                        } else {
                            TimedOutAction::None(false, cur_state)
                        }
                    };
                    match action {
                        TimedOutAction::RestoredPrev => {
                            note_queue_locked(&sync, &self.key);
                            drop(sync);
                            drop(rollback_guard);
                            notify(Change::Board);
                            return None;
                        }
                        TimedOutAction::SettlePrev(prev_res, done_turn_mark) => {
                            note_queue_and_turn_locked(&sync, &self.key, done_turn_mark);
                            drop(sync);
                            drop(rollback_guard);
                            notify(Change::Board);
                            return Some(prev_res);
                        }
                        TimedOutAction::None(flushed_exit, next_state) => {
                            if next_state == HandoffState::FallbackSettled {
                                drop(sync);
                                drop(rollback_guard);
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
                    }
                }
                if is_refused && st_now == HandoffState::HandedOff {
                    // Explicit `-32603` rejection arrived after the previous prompt settled and won
                    // handoff (`end_turn`, `refusal`, `max_tokens`, `cancelled`, or `Err`): recover
                    // the rejected prompt (queued or direct) and settle the previous turn's actual
                    // outcome. When a second steer has already taken ownership (`!still_ours`),
                    // still recover our rejected prompt once without disturbing the newer steer's
                    // claim and return `prev_outcome` so `notify_superseded` forwards it cleanly.
                    let sync = lock_turn_sync();
                    let (fallback_settled, settled_prev, done_turn_mark, flushed_exit) = {
                        let mut st = state();
                        let (fallback, recovered) = {
                            let mut rec = self.recovery.lock().unwrap_or_else(|e| e.into_inner());
                            if rec.state == HandoffState::FallbackSettled {
                                (true, None)
                            } else {
                                (false, rec.prev_outcome.take().map(|prev| (prev, rec.queued.take(), rec.direct.take(), std::mem::take(&mut rec.direct_before_ids), rec.steer_id.clone(), rec.superseded, rec.prev_cancel_gen, std::mem::take(&mut rec.deferred_returned))))
                            }
                        };
                        if fallback {
                            (true, None, None, false)
                        } else if let Some((prev_outcome, queued, direct, direct_before_ids, steer_id, rec_superseded, prev_cancel_gen, rec_deferred)) = recovered {
                            if let Some(h) = st.sessions.get_mut(&self.key) {
                                clear_matching_recovery(h, &self.new_turn);
                                let still_ours = h.running && h.turn.as_ref().is_some_and(|t| t.is(&self.new_turn));
                                let prev_clean = prev_outcome.is_clean();
                                let superseded = rec_superseded || live_claim_superseded(h, steer_id.as_deref());
                                if still_ours {
                                    let prev_res = prev_outcome.into_result();
                                    let done_turn_mark = if !prev_clean { failed_turn_mark(h, &self.new_turn, &prev_res, ag.client.is_closed(), h.since, crate::util::now_ms()) } else { None };
                                    recover_delayed_steer(h, !superseded, queued, direct, &direct_before_ids, steer_id.as_deref(), rec_deferred, &self.new_turn, prev_cancel_gen, prev_clean, None);
                                    (false, Some(prev_res), done_turn_mark, false)
                                } else {
                                    recover_superseded_delayed_steer(h, !superseded, queued, direct, &direct_before_ids, steer_id.as_deref(), rec_deferred, prev_cancel_gen, prev_clean, &self.recovery);
                                    (false, Some(prev_outcome.into_result()), None, false)
                                }
                            } else {
                                (false, None, None, false)
                            }
                        } else {
                            (false, None, None, false)
                        }
                    };
                    if fallback_settled {
                        drop(sync);
                        drop(rollback_guard);
                        return None;
                    }
                    if let Some(prev_res) = settled_prev {
                        note_queue_and_turn_locked(&sync, &self.key, done_turn_mark);
                        drop(sync);
                        drop(rollback_guard);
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
                let (fallback_settled, flushed) = {
                    let mut st = state();
                    let had_disk = recovery_had_disk_returned(&self.recovery);
                    let (fallback, steer_id, deferred) = {
                        let mut rec = self.recovery.lock().unwrap_or_else(|e| e.into_inner());
                        if rec.state == HandoffState::FallbackSettled {
                            (true, None, Vec::new())
                        } else {
                            (false, rec.steer_id.clone(), std::mem::take(&mut rec.deferred_returned))
                        }
                    };
                    if fallback {
                        (true, false)
                    } else if let Some(h) = st.sessions.get_mut(&self.key) {
                        let cleared = clear_matching_recovery(h, &self.new_turn);
                        let mut changed = flush_matching_steering(h, steer_id.as_deref(), None) | flush_recovery_chain_deferred(h, &self.recovery) || (cleared && had_disk);
                        if !deferred.is_empty() {
                            let before = h.returned.len();
                            merge_steering_returned(&mut h.returned, None, &[], &[], &deferred);
                            changed |= h.returned.len() != before;
                        }
                        (false, changed)
                    } else {
                        (false, false)
                    }
                };
                if fallback_settled {
                    drop(sync);
                    drop(rollback_guard);
                    return None;
                }
                if flushed {
                    note_queue_locked(&sync, &self.key);
                    drop(sync);
                    notify(Change::Board);
                } else {
                    drop(sync);
                }
                drop(rollback_guard);
                Some(Err(err))
            }
        }
    }
}

#[cfg(test)]
use tests::run_on_settled_before_lock_hook;
#[cfg(test)]
pub(in crate::acp) use tests::set_on_settled_before_lock_hook;

/// Whether `msg` is an automated own-PR review that has already been superseded by a newer review
/// for the same PR currently sitting in `h.steering`, an unsuperseded `h.steer_recovery` (excluding
/// `ignore_rec`, e.g. a reinstated predecessor), `h.priority_next`, or `h.queue`.
fn review_superseded_in_flight(h: &Hosted, msg: &HeldPrompt, ignore_rec: Option<&Arc<Mutex<HandoffRecovery>>>) -> bool {
    let Some(pr_key) = queue::review_pr_key(msg) else { return false };
    let same_pr = |other: &HeldPrompt| other.id != msg.id && queue::review_pr_key(other).as_deref() == Some(pr_key.as_str());
    if h.steering.as_ref().is_some_and(|sc| !sc.superseded && same_pr(&sc.msg)) {
        return true;
    }
    if h.priority_next.iter().any(&same_pr) || h.queue.iter().any(&same_pr) {
        return true;
    }
    if let Some((_, rec)) = &h.steer_recovery {
        if ignore_rec.is_none_or(|me| !Arc::ptr_eq(rec, me)) {
            let r = rec.lock().unwrap_or_else(|e| e.into_inner());
            if !r.superseded && (r.queued.as_ref().is_some_and(|(m, _, _)| same_pr(m)) || r.direct.as_ref().is_some_and(&same_pr)) {
                return true;
            }
        }
    }
    false
}

fn nearest_unresolved_predecessor(rec: &Arc<Mutex<HandoffRecovery>>) -> Option<Arc<Mutex<HandoffRecovery>>> {
    let mut cur = rec.lock().unwrap_or_else(|e| e.into_inner()).prev_recovery.as_ref().map(|(_, p)| p.clone());
    while let Some(node) = cur {
        let (ok, next) = { let r = node.lock().unwrap_or_else(|e| e.into_inner()); (!matches!(r.state, HandoffState::NewFailed | HandoffState::FallbackSettled) && (r.queued.is_some() || r.direct.as_ref().is_some_and(queue::is_user)), r.prev_recovery.as_ref().map(|(_, p)| p.clone())) };
        if ok { return Some(node); }
        cur = next;
    }
    None
}
fn merge_into_returned_or_target(h: &mut Hosted, target: Option<&Arc<Mutex<HandoffRecovery>>>, msg: Option<&HeldPrompt>, before_ids: &[String], after_ids: &[String], deferred: &[QueuedMessage]) {
    if let Some(rec) = target {
        let mut r = rec.lock().unwrap_or_else(|e| e.into_inner());
        if r.queued.is_some() || r.direct.as_ref().is_some_and(queue::is_user) { merge_steering_returned(&mut r.deferred_returned, msg, before_ids, after_ids, deferred); return; }
    }
    merge_steering_returned(&mut h.returned, msg, before_ids, after_ids, deferred);
}

fn merge_into_returned_or_reinstated(h: &mut Hosted, msg: Option<&HeldPrompt>, before_ids: &[String], after_ids: &[String], deferred: &[QueuedMessage]) {
    let target = h.steer_recovery.as_ref().map(|(_, r)| r.clone());
    merge_into_returned_or_target(h, target.as_ref(), msg, before_ids, after_ids, deferred);
}

/// Clears `h.steering` (when `steer_id` is `None` or matches) and merges its `deferred_returned`,
/// `extra_deferred`, and optional `returned_user` into either a reinstated unresolved
/// `h.steer_recovery` or live `h.returned`.
fn flush_steering_into_returned_or_reinstated(
    h: &mut Hosted,
    steer_id: Option<&str>,
    returned_user: Option<&HeldPrompt>,
    fallback_before: &[String],
    fallback_after: &[String],
    extra_deferred: &[QueuedMessage],
) {
    let take_claim = match (steer_id, h.steering.as_ref()) {
        (Some(id), Some(sc)) => sc.msg.id == id,
        (None, Some(_)) => true,
        _ => false,
    };
    let (before_ids, after_ids, mut combined) = if take_claim {
        let sc = h.steering.take().unwrap();
        (sc.before_ids, sc.after_ids, sc.deferred_returned)
    } else {
        (fallback_before.to_vec(), fallback_after.to_vec(), Vec::new())
    };
    for d in extra_deferred {
        if !combined.iter().any(|e| e.id == d.id) {
            combined.push(d.clone());
        }
    }
    merge_into_returned_or_reinstated(h, returned_user, &before_ids, &after_ids, &combined);
}

/// Marks `prev_rec` (and any parked recovery chain behind it) superseded if `new_msg` is an
/// automated own-PR review for the same PR URL.
pub(in crate::acp) fn mark_recovery_superseded_by(prev_rec: Option<&(Claim, Arc<Mutex<HandoffRecovery>>)>, new_msg: &HeldPrompt) {
    let Some(pr_key) = queue::review_pr_key(new_msg) else { return };
    let Some((_, rec)) = prev_rec else { return };
    let matches = |m: &HeldPrompt| m.id != new_msg.id && queue::review_pr_key(m).as_deref() == Some(pr_key.as_str());
    visit_recovery_chain(rec, |r| {
        if r.queued.as_ref().is_some_and(|(m, _, _)| matches(m)) || r.direct.as_ref().is_some_and(matches) {
            r.superseded = true;
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn recover_delayed_steer(
    h: &mut Hosted,
    can_restore: bool,
    queued: Option<(HeldPrompt, Vec<String>, Vec<String>)>,
    direct: Option<HeldPrompt>,
    direct_before_ids: &[String],
    steer_id: Option<&str>,
    rec_deferred: Vec<QueuedMessage>,
    turn_for_stop: &Claim,
    prev_cancel_gen: u64,
    prev_clean: bool,
    reinstated_rec: Option<&Arc<Mutex<HandoffRecovery>>>,
) {
    let stopped = turn_stopped_or_failed(&Some(turn_for_stop.clone()), prev_cancel_gen, h);
    if !prev_clean {
        // Previous turn already failed (`refusal`, `max_tokens`, `cancelled`, or `Err`): keep
        // rejected drafts OUT of runnable `h.queue` and drain waiting items directly into
        // `h.returned` so a restart during any pending model switch never runs failed-turn drafts.
        if can_restore {
            if let Some((msg, before_ids, after_ids)) = queued {
                if !review_superseded_in_flight(h, &msg, reinstated_rec) {
                    let (live_before, live_after) = live_anchors(h, &before_ids, &after_ids);
                    h.queue_gen = h.queue_gen.wrapping_add(1);
                    if stopped {
                        append_deferred_to_steering(h, steer_id, &rec_deferred);
                        if !flush_matching_steering(h, steer_id, Some(&msg)) {
                            merge_steering_returned(&mut h.returned, Some(&msg), &live_before, &live_after, &rec_deferred);
                        }
                    } else {
                        flush_matching_steering(h, steer_id, None);
                        queue::restore_relative(&mut h.queue, msg, &live_before, &live_after);
                        let mut drained = std::mem::take(&mut h.priority_next);
                        drained.append(&mut h.queue);
                        queue::return_from(&mut h.returned, drained);
                        merge_steering_returned(&mut h.returned, None, &[], &[], &rec_deferred);
                    }
                    return;
                }
            } else if let Some(msg) = direct {
                h.queue_gen = h.queue_gen.wrapping_add(1);
                flush_matching_steering(h, steer_id, None);
                let mut combined = Vec::new();
                if !stopped {
                    let mut drained = std::mem::take(&mut h.priority_next);
                    drained.append(&mut h.queue);
                    queue::return_from(&mut combined, drained);
                }
                for d in rec_deferred {
                    if !combined.iter().any(|m| m.id == d.id) {
                        combined.push(d);
                    }
                }
                // Merge `msg` around `combined` using `direct_before_ids` so drafts queued after
                // `msg` stay behind `msg` even when the queue was empty when `msg` was sent.
                merge_steering_returned(&mut h.returned, Some(&msg), direct_before_ids, &[], &combined);
                return;
            }
        }
        flush_matching_steering(h, steer_id, None);
        if !stopped {
            let mut drained = std::mem::take(&mut h.priority_next);
            drained.append(&mut h.queue);
            queue::return_from(&mut h.returned, drained);
        }
        merge_steering_returned(&mut h.returned, None, &[], &[], &rec_deferred);
        return;
    }
    if can_restore {
        if let Some((msg, before_ids, after_ids)) = queued {
            if !review_superseded_in_flight(h, &msg, reinstated_rec) {
                let (live_before, live_after) = live_anchors(h, &before_ids, &after_ids);
                h.queue_gen = h.queue_gen.wrapping_add(1);
                if stopped {
                    flush_steering_into_returned_or_reinstated(h, steer_id, Some(&msg), &live_before, &live_after, &rec_deferred);
                } else {
                    flush_steering_into_returned_or_reinstated(h, steer_id, None, &[], &[], &rec_deferred);
                    queue::restore_relative(&mut h.queue, msg, &live_before, &live_after);
                }
                return;
            }
        } else if let Some(msg) = direct {
            h.queue_gen = h.queue_gen.wrapping_add(1);
            flush_steering_into_returned_or_reinstated(h, steer_id, Some(&msg), direct_before_ids, &[], &rec_deferred);
            return;
        }
    }
    flush_steering_into_returned_or_reinstated(h, steer_id, None, &[], &[], &rec_deferred);
}

/// Recovers a delayed `-32603` rejected prompt after a newer steer (or Stop/exit) has already
/// taken ownership (`!still_ours`), without touching the newer steer's claim.
#[allow(clippy::too_many_arguments)]
fn recover_superseded_delayed_steer(
    h: &mut Hosted,
    can_restore: bool,
    queued: Option<(HeldPrompt, Vec<String>, Vec<String>)>,
    direct: Option<HeldPrompt>,
    direct_before_ids: &[String],
    steer_id: Option<&str>,
    rec_deferred: Vec<QueuedMessage>,
    prev_cancel_gen: u64,
    prev_clean: bool,
    self_rec: &Arc<Mutex<HandoffRecovery>>,
) {
    flush_matching_steering(h, steer_id, None);
    let session_stopped = !h.running || h.turn.as_ref().is_some_and(Claim::is_cancelled) || h.cancel_gen != prev_cancel_gen;
    let pred = nearest_unresolved_predecessor(self_rec);
    if can_restore {
        if let Some((msg, before_ids, after_ids)) = queued {
            if !review_superseded_in_flight(h, &msg, Some(self_rec)) {
                h.queue_gen = h.queue_gen.wrapping_add(1);
                if prev_clean && !session_stopped {
                    merge_into_returned_or_target(h, pred.as_ref(), None, &[], &[], &rec_deferred);
                    queue::restore_relative(&mut h.queue, msg, &before_ids, &after_ids);
                } else {
                    merge_into_returned_or_target(h, pred.as_ref(), Some(&msg), &before_ids, &after_ids, &rec_deferred);
                }
                return;
            }
        } else if let Some(msg) = direct {
            if !review_superseded_in_flight(h, &msg, Some(self_rec)) {
                h.queue_gen = h.queue_gen.wrapping_add(1);
                merge_into_returned_or_target(h, pred.as_ref(), Some(&msg), direct_before_ids, &[], &rec_deferred);
                return;
            }
        }
    }
    merge_into_returned_or_target(h, pred.as_ref(), None, &[], &[], &rec_deferred);
}

pub(in crate::acp) fn live_anchors(h: &Hosted, fallback_before: &[String], fallback_after: &[String]) -> (Vec<String>, Vec<String>) {
    match &h.steering {
        Some(sc) => (sc.before_ids.clone(), sc.after_ids.clone()),
        None => (fallback_before.to_vec(), fallback_after.to_vec()),
    }
}

fn append_deferred_to_steering(h: &mut Hosted, steer_id: Option<&str>, extra: &[QueuedMessage]) {
    if extra.is_empty() {
        return;
    }
    let matches = match (steer_id, h.steering.as_ref()) {
        (Some(id), Some(sc)) => sc.msg.id == id,
        (None, Some(_)) => true,
        _ => false,
    };
    if matches {
        if let Some(sc) = h.steering.as_mut() {
            for d in extra {
                if !sc.deferred_returned.iter().any(|e| e.id == d.id) {
                    sc.deferred_returned.push(d.clone());
                }
            }
        }
    }
}

/// Called by a superseded `run_turn_loop` under `state()` when its `session/prompt` settles:
/// matches both the turn's unique `Claim` and RPC ID, recording the settlement and deciding
/// timeout ownership under the same `recovery` lock so neither timeout nor rejection can lose it.
/// Returns `true` when it updated a timed-out `h.steering` and the caller should persist `hosted.json`.
pub(in crate::acp) fn notify_superseded(h: &mut Hosted, turn: &Claim, req_id: Option<u64>, r: Result<Value>) -> bool {
    let Some(prev_id) = req_id else { return false };
    if !h.superseded.as_ref().is_some_and(|s| s.matches(turn, prev_id)) {
        return false;
    }
    let Some(s) = h.superseded.take() else { return false };
    let timed_out_handoff = {
        let mut rec = s.recovery.lock().unwrap_or_else(|e| e.into_inner());
        rec.prev_outcome.get_or_insert_with(|| SettledOutcome::from_result(&r));
        if rec.state == HandoffState::TimedOut {
            rec.state = HandoffState::HandedOff;
            Some((rec.steer_id.clone(), rec.prev_recovery.take()))
        } else {
            if rec.prev_settled.is_none() {
                rec.prev_settled = Some(r);
            }
            None
        }
    };
    if let Some((steer_id, prev_rec)) = timed_out_handoff {
        if let Some((_, prev_rec)) = prev_rec {
            flush_recovery_chain_deferred(h, &prev_rec);
        }
        transfer_steering_to_recovery(h, &s.recovery, steer_id.as_deref());
        return true;
    }
    let _ = s.tx.send(SteerSignal::PreviousSettled);
    false
}

/// Fallback recovery run under `TURN_SYNC` -> `state()` by `persist_timed_out_rollbacks` when a
/// prompt-steer refusal arrived while its live `h.steering` claim and/or `HandoffRecovery` was
/// still attached (including direct steers and pre-transfer queued steers) and its waiter stalled
/// past `ROLLBACK_DRAIN_WAIT`. Settles the attached recovery and any live `h.steering` claim
/// together, consumes both `prev_outcome` and `prev_settled`, restores `prev_recovery` + previous
/// turn ownership when the superseded turn is still pending, marks `HandoffState::FallbackSettled`
/// so a late waiter returns `None` instead of failing the turn, and returns `Some(began)` when an
/// unsuccessful previous turn should also clear `TurnMark::Done`.
pub(in crate::acp) fn recover_timed_out_handoff(
    h: &mut Hosted,
    new_turn: &Claim,
    rec: &Arc<Mutex<HandoffRecovery>>,
    fallback_steer_id: Option<&str>,
) -> Option<i64> {
    let still_ours = h.running && h.turn.as_ref().is_some_and(|t| t.is(new_turn));
    let taken = {
        let mut r = rec.lock().unwrap_or_else(|e| e.into_inner());
        if r.state == HandoffState::FallbackSettled {
            return None;
        }
        r.state = HandoffState::FallbackSettled;
        let prev_outcome = r.prev_outcome.take().or_else(|| r.prev_settled.take().map(|res| SettledOutcome::from_result(&res)));
        // Keep `prev_recovery` linked when `!still_ours` (superseded by a newer steer) so any
        // outer recovery chain walking `prev_recovery` still snapshots earlier uncertain drafts.
        let prev_recovery = if still_ours { r.prev_recovery.take() } else { None };
        (
            prev_outcome,
            r.queued.take(),
            r.direct.take(),
            std::mem::take(&mut r.direct_before_ids),
            r.steer_id.clone().or_else(|| fallback_steer_id.map(str::to_string)),
            r.superseded,
            r.prev_cancel_gen,
            std::mem::take(&mut r.deferred_returned),
            r.prev_prompt.take(),
            prev_recovery,
        )
    };
    let (prev_outcome, mut queued, direct, direct_before_ids, steer_id, rec_superseded, prev_cancel_gen, mut rec_deferred, prev_prompt, prev_steer_recovery) = taken;
    let mut claim_superseded = false;
    if queued.is_none() && direct.is_none() {
        if let Some(id) = steer_id.as_deref() {
            if h.steering.as_ref().is_some_and(|sc| sc.msg.id == id) {
                if let Some(sc) = h.steering.take() {
                    claim_superseded = sc.superseded;
                    for d in sc.deferred_returned {
                        if !rec_deferred.iter().any(|e| e.id == d.id) {
                            rec_deferred.push(d);
                        }
                    }
                    queued = Some((sc.msg, sc.before_ids, sc.after_ids));
                }
            }
        }
    }
    clear_matching_recovery(h, new_turn);
    let prev_still_pending = prev_prompt.as_ref().is_some_and(|(pt, pid)| h.superseded.as_ref().is_some_and(|s| s.matches(pt, *pid)));
    let superseded = rec_superseded || claim_superseded || live_claim_superseded(h, steer_id.as_deref());
    let prev_clean = prev_outcome.as_ref().is_none_or(SettledOutcome::is_clean);
    if still_ours && prev_still_pending {
        let (prev_turn, prev_prompt_id) = prev_prompt.unwrap();
        h.superseded = None;
        if new_turn.is_cancelled() {
            prev_turn.mark_cancelled();
        }
        h.turn = Some(prev_turn.clone());
        h.prompt_id = Some(prev_prompt_id);
        let reinstated_rec = prev_steer_recovery.as_ref().map(|(_, r)| r.clone());
        h.steer_recovery = prev_steer_recovery;
        recover_delayed_steer(h, !superseded, queued, direct, &direct_before_ids, steer_id.as_deref(), rec_deferred, &prev_turn, prev_cancel_gen, true, reinstated_rec.as_ref());
    } else if still_ours {
        h.superseded = None;
        if let Some((_, prev_rec)) = prev_steer_recovery {
            flush_recovery_chain_deferred(h, &prev_rec);
        }
        recover_delayed_steer(h, !superseded, queued, direct, &direct_before_ids, steer_id.as_deref(), rec_deferred, new_turn, prev_cancel_gen, prev_clean, None);
        if let Some(outcome) = prev_outcome {
            let began = h.since;
            let now = crate::util::now_ms();
            let prev_res = outcome.into_result();
            let _ = super::super::finish_turn_fields(h, new_turn, &prev_res, false, Some(began), None, now);
            (h.running, h.turn, h.since) = (false, None, now);
            return Some(began);
        }
    } else {
        recover_superseded_delayed_steer(h, !superseded, queued, direct, &direct_before_ids, steer_id.as_deref(), rec_deferred, prev_cancel_gen, prev_clean, rec);
        if let (Some(outcome), Some(prev_id)) = (prev_outcome, h.superseded.as_ref().filter(|s| s.prev_turn.is(new_turn)).map(|s| s.prev_prompt_id)) {
            let _ = notify_superseded(h, new_turn, Some(prev_id), outcome.into_result());
        }
    }
    None
}

/// Fallback finalization run under `TURN_SYNC` -> `state()` when a prompt-steer replacement
/// succeeded (`Ok(v)`) on the wire and its waiter stalled past `ROLLBACK_DRAIN_WAIT`: clears the
/// delivered recovery/claim so a cold restart does not re-offer the delivered draft, marks
/// `HandoffState::FallbackSettled` so a late waiter is a clean no-op, runs `finish_turn_fields`
/// (returning `Some(began)` for `TurnMark::Done`) when `new_turn` still owns the turn, or
/// forwards `Ok(v)` via `notify_superseded` when a newer steer already superseded `new_turn`.
pub(in crate::acp) fn settle_timed_out_delivered_handoff(
    h: &mut Hosted,
    new_turn: &Claim,
    rec: &Arc<Mutex<HandoffRecovery>>,
    result: Option<&Value>,
) -> Option<i64> {
    let (steer_id, deferred) = {
        let mut r = rec.lock().unwrap_or_else(|e| e.into_inner());
        if r.state == HandoffState::FallbackSettled {
            return None;
        }
        r.state = HandoffState::FallbackSettled;
        r.queued = None;
        r.direct = None;
        r.prev_outcome = None;
        r.prev_settled = None;
        (r.steer_id.clone(), std::mem::take(&mut r.deferred_returned))
    };
    clear_matching_recovery(h, new_turn);
    flush_matching_steering(h, steer_id.as_deref(), None);
    flush_recovery_chain_deferred(h, rec);
    if !deferred.is_empty() {
        merge_steering_returned(&mut h.returned, None, &[], &[], &deferred);
    }
    if let Some(v) = result {
        if h.running && h.turn.as_ref().is_some_and(|t| t.is(new_turn)) {
            let began = h.since;
            let now = crate::util::now_ms();
            let _ = super::super::finish_turn_fields(h, new_turn, &Ok(v.clone()), false, Some(began), None, now);
            (h.running, h.turn, h.superseded, h.since) = (false, None, None, now);
            return Some(began);
        }
        if let Some(prev_id) = h.superseded.as_ref().filter(|s| s.prev_turn.is(new_turn)).map(|s| s.prev_prompt_id) {
            let _ = notify_superseded(h, new_turn, Some(prev_id), Ok(v.clone()));
        }
    }
    None
}

fn clear_matching_recovery(h: &mut Hosted, claim: &Claim) -> bool {
    if h.steer_recovery.as_ref().is_some_and(|(c, _)| c.is(claim)) {
        h.steer_recovery = None;
        true
    } else {
        false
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
    prep_prompt_steer_with(h, ag, None)
}

/// Like `prep_prompt_steer`, recording a direct steer's prompt and current queue anchor IDs under
/// `state()` at claim time so later enqueues or a Stop before `run_turn_loop` starts cannot distort
/// FIFO order or expose later drafts prematurely.
pub(in crate::acp) fn prep_prompt_steer_direct(h: &mut Hosted, ag: AgentLease, direct: HeldPrompt) -> Option<PromptSteerPrep> {
    prep_prompt_steer_with(h, ag, Some(direct))
}

fn prep_prompt_steer_with(h: &mut Hosted, ag: AgentLease, direct: Option<HeldPrompt>) -> Option<PromptSteerPrep> {
    let prev_prompt_id = h.prompt_id?;
    let prev_turn = h.turn.clone()?;
    let prev_since = h.since;
    let prev_cancel_gen = h.cancel_gen;
    let prev_steer_recovery = h.steer_recovery.take();
    if let Some(ref msg) = direct {
        mark_recovery_superseded_by(prev_steer_recovery.as_ref(), msg);
    }
    let prev_recovery = prev_steer_recovery.clone();
    let direct_before_ids = if direct.is_some() {
        h.priority_next.iter().chain(h.queue.iter()).map(|m| m.id.clone()).collect()
    } else {
        Vec::new()
    };
    let new_turn = Claim::already_sent();
    let recovery = Arc::new(Mutex::new(HandoffRecovery {
        prev_cancel_gen,
        direct,
        direct_before_ids,
        prev_recovery,
        prev_prompt: Some((prev_turn.clone(), prev_prompt_id)),
        ..Default::default()
    }));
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
    let mut done_turn_mark: Option<(i64, TurnMark)> = None;
    let mut failed_persist = false;
    {
        let mut st = state();
        if prep.recovery.lock().unwrap_or_else(|e| e.into_inner()).state == HandoffState::FallbackSettled {
            return Err(err);
        }
        if let Some(h) = st.sessions.get_mut(key) {
            clear_matching_recovery(h, &prep.new_turn);
            let rec_deferred = std::mem::take(&mut prep.recovery.lock().unwrap_or_else(|e| e.into_inner()).deferred_returned);
            let still_ours = h.running && h.turn.as_ref().is_some_and(|t| t.is(&prep.new_turn));
            let prev_still_pending = h.superseded.as_ref().is_some_and(|s| s.matches(&prep.prev_turn, prep.prev_prompt_id));
            if prev_still_pending {
                h.superseded = None;
            }
            let superseded_review = queued.as_ref().is_some_and(|(m, _, _)| live_claim_superseded(h, Some(&m.id)));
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
                        flush_steering_into_returned_or_reinstated(h, None, None, &[], &[], &rec_deferred);
                    } else if let Some((msg, before_ids, after_ids)) = queued {
                        let (live_before, live_after) = live_anchors(h, &before_ids, &after_ids);
                        h.queue_gen = h.queue_gen.wrapping_add(1);
                        if stopped {
                            flush_steering_into_returned_or_reinstated(h, Some(&msg.id), Some(&msg), &live_before, &live_after, &rec_deferred);
                        } else {
                            flush_steering_into_returned_or_reinstated(h, Some(&msg.id), None, &[], &[], &rec_deferred);
                            queue::restore_relative(&mut h.queue, msg, &live_before, &live_after);
                        }
                    } else {
                        flush_steering_into_returned_or_reinstated(h, None, None, &[], &[], &rec_deferred);
                    }
                } else {
                    let prev_res = prev_settled.or_else(|| prep.recovery.lock().unwrap_or_else(|e| e.into_inner()).prev_settled.take());
                    let prev_failed = prev_res.as_ref().is_some_and(|r| !is_clean_stop(r));
                    if prev_failed {
                        // Previous turn already failed (`refusal`, `max_tokens`, `cancelled`, or
                        // `Err`): keep rejected drafts OUT of runnable `h.queue` and persist
                        // returned drafts atomically with the matching failed-turn mark (leaving
                        // `TurnMark::Active` intact for a mid-work adapter exit so cold restarts
                        // still offer Carry on).
                        failed_persist = true;
                        done_turn_mark = prev_res
                            .as_ref()
                            .and_then(|r| failed_turn_mark(h, &prep.prev_turn, r, prep.ag.client.is_closed(), prep.prev_since, crate::util::now_ms()));
                        if uncertain || superseded_review {
                            flush_steering_returned(h, None);
                            if !stopped {
                                let mut drained = std::mem::take(&mut h.priority_next);
                                drained.append(&mut h.queue);
                                queue::return_from(&mut h.returned, drained);
                            }
                            merge_steering_returned(&mut h.returned, None, &[], &[], &rec_deferred);
                        } else if let Some((msg, before_ids, after_ids)) = queued {
                            let (live_before, live_after) = live_anchors(h, &before_ids, &after_ids);
                            h.queue_gen = h.queue_gen.wrapping_add(1);
                            if stopped {
                                append_deferred_to_steering(h, Some(&msg.id), &rec_deferred);
                                if !flush_matching_steering(h, Some(&msg.id), Some(&msg)) {
                                    merge_steering_returned(&mut h.returned, Some(&msg), &live_before, &live_after, &rec_deferred);
                                }
                            } else {
                                flush_steering_returned(h, None);
                                queue::restore_relative(&mut h.queue, msg, &live_before, &live_after);
                                let mut drained = std::mem::take(&mut h.priority_next);
                                drained.append(&mut h.queue);
                                queue::return_from(&mut h.returned, drained);
                                merge_steering_returned(&mut h.returned, None, &[], &[], &rec_deferred);
                            }
                        } else {
                            flush_steering_returned(h, None);
                            if !stopped {
                                let mut drained = std::mem::take(&mut h.priority_next);
                                drained.append(&mut h.queue);
                                queue::return_from(&mut h.returned, drained);
                            }
                            merge_steering_returned(&mut h.returned, None, &[], &[], &rec_deferred);
                        }
                    } else if uncertain || superseded_review {
                        flush_steering_returned(h, None);
                        merge_steering_returned(&mut h.returned, None, &[], &[], &rec_deferred);
                    } else if let Some((msg, before_ids, after_ids)) = queued {
                        let (live_before, live_after) = live_anchors(h, &before_ids, &after_ids);
                        h.queue_gen = h.queue_gen.wrapping_add(1);
                        if stopped {
                            append_deferred_to_steering(h, Some(&msg.id), &rec_deferred);
                            if !flush_matching_steering(h, Some(&msg.id), Some(&msg)) {
                                merge_steering_returned(&mut h.returned, Some(&msg), &live_before, &live_after, &rec_deferred);
                            }
                        } else {
                            // Restore the selected prompt's ID, author, and relative queue
                            // position (whether user or automated) before normal turn-end
                            // settlement runs so clean turn ends never drop automated messages
                            // and failed turns return drafts in FIFO order.
                            flush_steering_returned(h, None);
                            merge_steering_returned(&mut h.returned, None, &[], &[], &rec_deferred);
                            queue::restore_relative(&mut h.queue, msg, &live_before, &live_after);
                        }
                    } else {
                        flush_steering_returned(h, None);
                        merge_steering_returned(&mut h.returned, None, &[], &[], &rec_deferred);
                    }
                    h.turn = Some(prep.prev_turn.clone());
                    h.prompt_id = None;
                    if let Some(r) = prev_res {
                        prep.prev_turn.mark_settled_from_result(&r, r.is_err() && prep.ag.client.is_closed());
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
                    merge_steering_returned(&mut h.returned, None, &[], &[], &rec_deferred);
                } else if let Some((msg, before_ids, after_ids)) = queued {
                    append_deferred_to_steering(h, Some(&msg.id), &rec_deferred);
                    if !flush_matching_steering(h, Some(&msg.id), Some(&msg)) {
                        merge_steering_returned(&mut h.returned, Some(&msg), &before_ids, &after_ids, &rec_deferred);
                    }
                } else {
                    flush_steering_returned(h, None);
                    merge_steering_returned(&mut h.returned, None, &[], &[], &rec_deferred);
                }
            }
        }
    }
    if failed_persist {
        note_queue_and_turn_locked(&sync, key, done_turn_mark);
    } else {
        note_queue_locked(&sync, key);
    }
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
    let recv_new_err = |mut prev_settled: Option<Result<Value>>| -> (anyhow::Error, bool, Option<Result<Value>>, Option<RollbackGuard>) {
        let wait_until = Instant::now() + Duration::from_secs(1);
        loop {
            let left = wait_until.saturating_duration_since(Instant::now());
            match prep.signal_rx.recv_timeout(left) {
                Ok(SteerSignal::NewSettled(NewSteerOutcome::Refused(e, guard))) => return (e, false, prev_settled, guard),
                Ok(SteerSignal::NewSettled(NewSteerOutcome::Uncertain(e, guard))) => {
                    return (anyhow!("Couldn't confirm Send now ({e:#}): it may have already reached the agent."), true, prev_settled, guard);
                }
                Ok(SteerSignal::PreviousSettled) => {
                    if prev_settled.is_none() {
                        prev_settled = prep.recovery.lock().unwrap_or_else(|e| e.into_inner()).prev_settled.take();
                    }
                }
                _ => return (anyhow!("The agent didn't take it into the turn."), false, prev_settled, None),
            }
        }
    };
    let mut _settled_guard: Option<RollbackGuard> = None;
    let mut wait_after_unsuccessful_prev = |prev_res: Result<Value>, why_uncertain: String| -> Option<Result<PromptSteerResult>> {
        let wait_until = Instant::now() + Duration::from_secs(1);
        loop {
            let left = wait_until.saturating_duration_since(Instant::now());
            match prep.signal_rx.recv_timeout(left) {
                Ok(SteerSignal::NewSettled(NewSteerOutcome::Ok(guard))) => {
                    _settled_guard = guard;
                    return None;
                }
                Ok(SteerSignal::NewSettled(NewSteerOutcome::Refused(e, _guard))) => {
                    return Some(rollback_prompt_steer(key, &prep, e, Some(prev_res), take_queued(), false));
                }
                Ok(SteerSignal::NewSettled(NewSteerOutcome::Uncertain(e, _guard))) => {
                    return Some(rollback_prompt_steer(
                        key,
                        &prep,
                        anyhow!("Couldn't confirm Send now ({e:#}): it may have already reached the agent."),
                        Some(prev_res),
                        take_queued(),
                        true,
                    ));
                }
                _ => {
                    let (st_before, steer_id, prev_rec) = {
                        let mut rec = prep.recovery.lock().unwrap_or_else(|e| e.into_inner());
                        match rec.state {
                            HandoffState::Pending => {
                                rec.prev_outcome = Some(SettledOutcome::from_result(&prev_res));
                                rec.state = HandoffState::HandedOff;
                                (HandoffState::Pending, rec.steer_id.clone(), rec.prev_recovery.take())
                            }
                            other => (other, None, None),
                        }
                    };
                    match st_before {
                        HandoffState::Pending => {
                            // Previous turn already settled unsuccessfully: transfer any queued
                            // `h.steering` into `h.steer_recovery` (`HandedOff` + `prev_outcome`)
                            // so live handover carries this account and its recovery payload while
                            // still reporting Uncertain to the caller.
                            let mut need_persist = had_queued;
                            {
                                let mut st = state();
                                if let Some(h) = st.sessions.get_mut(key) {
                                    if let Some((_, prev_rec)) = prev_rec {
                                        let prev_had_disk = recovery_had_disk_returned(&prev_rec);
                                        need_persist |= flush_recovery_chain_deferred(h, &prev_rec) || prev_had_disk;
                                    }
                                    need_persist |= transfer_steering_to_recovery(h, &prep.recovery, steer_id.as_deref());
                                }
                            }
                            if need_persist {
                                let _ = persist_after_delivery(key);
                            }
                            notify(Change::Board);
                            return Some(Ok(PromptSteerResult::Uncertain(why_uncertain)));
                        }
                        HandoffState::NewFailed => {
                            let (e, uncertain, prev_res, _guard) = recv_new_err(Some(prev_res));
                            return Some(rollback_prompt_steer(key, &prep, e, prev_res, take_queued(), uncertain));
                        }
                        HandoffState::HandedOff | HandoffState::TimedOut | HandoffState::FallbackSettled => return None,
                    }
                }
            }
        }
    };

    let mut clean_handoff = false;
    let mut handle_prev_settled = |prev_r: Result<Value>| -> Option<Result<PromptSteerResult>> {
        match prev_r {
            Ok(v) if is_clean_stop(&Ok(v.clone())) => {
                let failed_first = {
                    let mut rec = prep.recovery.lock().unwrap_or_else(|e| e.into_inner());
                    match rec.state {
                        HandoffState::Pending => {
                            rec.prev_outcome = Some(SettledOutcome::Ok(v.clone()));
                            rec.state = HandoffState::HandedOff;
                            false
                        }
                        HandoffState::NewFailed => true,
                        HandoffState::HandedOff | HandoffState::TimedOut | HandoffState::FallbackSettled => false,
                    }
                };
                if failed_first {
                    let (e, uncertain, prev_res, _guard) = recv_new_err(Some(Ok(v)));
                    return Some(rollback_prompt_steer(key, &prep, e, prev_res, take_queued(), uncertain));
                }
                clean_handoff = true;
                None
            }
            Ok(v) => {
                let stop_label = v.get("stopReason").and_then(Value::as_str).unwrap_or("stopped");
                let why = format!("Couldn't confirm Send now (previous turn ended with {stop_label}): it may have already reached the agent.");
                wait_after_unsuccessful_prev(Ok(v), why)
            }
            Err(prev_err) => {
                let why = format!("Couldn't confirm Send now ({prev_err:#}): it may have already reached the agent.");
                wait_after_unsuccessful_prev(Err(prev_err), why)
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
        Ok(SteerSignal::NewSettled(NewSteerOutcome::Ok(guard))) => {
            _settled_guard = guard;
        }
        Ok(SteerSignal::NewSettled(NewSteerOutcome::Refused(e, _guard))) => return rollback_prompt_steer(key, &prep, e, None, take_queued(), false),
        Ok(SteerSignal::NewSettled(NewSteerOutcome::Uncertain(e, _guard))) => {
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
                    HandoffState::HandedOff | HandoffState::TimedOut | HandoffState::FallbackSettled => TimeoutDecision::AlreadyHandedOff,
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
                    let (e, uncertain, prev_res, _guard) = recv_new_err(None);
                    return rollback_prompt_steer(key, &prep, e, prev_res, take_queued(), uncertain);
                }
                TimeoutDecision::AlreadyHandedOff => {}
            }
        }
    }

    let mut need_persist = had_queued;
    let fallback_under_lock = {
        let mut st = state();
        let (fallback, steer_id, prev_rec) = {
            let mut rec = prep.recovery.lock().unwrap_or_else(|e| e.into_inner());
            if rec.state == HandoffState::FallbackSettled {
                (true, None, None)
            } else {
                (false, rec.steer_id.clone(), rec.prev_recovery.take())
            }
        };
        if fallback {
            true
        } else {
            if let Some(h) = st.sessions.get_mut(key) {
                if let Some((_, prev_rec)) = prev_rec {
                    let prev_had_disk = recovery_had_disk_returned(&prev_rec);
                    need_persist |= flush_recovery_chain_deferred(h, &prev_rec) || prev_had_disk;
                }
                if clean_handoff && had_queued {
                    need_persist |= transfer_steering_to_recovery(h, &prep.recovery, steer_id.as_deref());
                } else {
                    need_persist |= flush_matching_steering(h, steer_id.as_deref(), None);
                }
                if h.superseded.as_ref().is_some_and(|s| s.matches(&prep.prev_turn, prep.prev_prompt_id)) {
                    h.superseded = None;
                }
            }
            false
        }
    };
    if fallback_under_lock {
        drop(_settled_guard);
        return Ok(PromptSteerResult::Uncertain("Couldn't confirm Send now (server restarted during handoff).".into()));
    }
    let warn = if need_persist { persist_after_delivery(key) } else { None };
    drop(_settled_guard);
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
    finish_prompt_steer_as(key, text, Some(QueueAuthor::User), prep, queued, timeout, images, files, None)
}

#[allow(clippy::too_many_arguments)]
pub(in crate::acp) fn finish_prompt_steer_as(
    key: &str,
    text: &str,
    direct_author: Option<QueueAuthor>,
    prep: PromptSteerPrep,
    queued: Option<(HeldPrompt, Vec<String>, Vec<String>)>,
    timeout: Duration,
    images: &Path,
    files: &Path,
    pre_write: Option<&dyn Fn() -> bool>,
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

    // Register the in-flight steer guard BEFORE preflight and RPC write so there is zero
    // registration gap if a refusal or pre-write abort lands while `hand_over_with` is draining.
    let rollback_guard = RollbackGuard::new(
        &prep.ag.account,
        key,
        queued.as_ref().map(|(msg, _, _)| msg.id.clone()),
        Some(prep.prev_turn.clone()),
        prep.prev_cancel_gen,
    );
    rollback_guard.attach_recovery(prep.new_turn.clone(), prep.recovery.clone());

    // Preflight and durably commit the in-flight transition to `hosted.json` before writing
    // `session/prompt` to the adapter pipe. Distinguish a rejected preflight from a session that
    // needs no disk write so a transient permission cannot let an uncommitted prompt fall through.
    enum Preflight {
        Rejected,
        Ready(Option<super::super::remember::QueueWrite>),
    }
    let preflight_ok = if !pre_write.is_none_or(|f| f()) { false } else {
        let sync = lock_turn_sync();
        let preflight = {
            let mut st = state();
            if HANDING_OVER.load(Ordering::SeqCst) || !prep.ag.client.pending_ids().contains(&prep.prev_prompt_id) {
                Preflight::Rejected
            } else if let Some(h) = st.sessions.get_mut(key) {
                let claim_ok = queued.as_ref().is_none_or(|(msg, _, _)| h.steering.as_ref().is_some_and(|s| s.msg.id == msg.id && !s.superseded));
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
                        rollback_guard.mark_finishing(FlightOutcome::NotDelivered);
                        return rollback_prompt_steer_locked(sync, key, &prep, anyhow!("Couldn't save queue state before sending: {e:#}"), None, queued, false);
                    }
                }
                true
            }
        }
    };

    let started = if preflight_ok {
        let queued_id = queued.as_ref().map(|(msg, _, _)| msg.id.as_str());
        let handle = rollback_guard.handle();
        let (new_turn_hook, prev_turn_hook, rec_hook) = (prep.new_turn.clone(), prep.prev_turn.clone(), prep.recovery.clone());
        prep.ag.client.try_start_request_if_watched(
            "session/prompt",
            json!({ "sessionId": prep.session_id, "prompt": prompt }),
            Some(deadline),
            Box::new(move |ans| {
                if ans.is_ok() {
                    new_turn_hook.mark_settled_from_answer(ans);
                } else if matches!(ans, Err(rpc::Failure::Refused(_))) {
                    let prev_done = prev_turn_hook.is_settled() || { let r = rec_hook.lock().unwrap_or_else(|e| e.into_inner()); r.prev_outcome.is_some() || r.prev_settled.is_some() };
                    if prev_done { if prev_turn_hook.is_cancelled() { new_turn_hook.mark_cancelled(); } new_turn_hook.mark_settled(); }
                }
                let outcome = match ans {
                    Ok(v) => FlightOutcome::Delivered(Some(v.clone())),
                    Err(rpc::Failure::Refused(_)) => FlightOutcome::NotDelivered,
                    Err(_) => FlightOutcome::Uncertain,
                };
                handle.on_reader_answer(outcome);
            }),
            || {
            if HANDING_OVER.load(Ordering::SeqCst) || !pre_write.is_none_or(|f| f()) || !prep.ag.client.pending_ids().contains(&prep.prev_prompt_id) {
                return false;
            }
            let st = state();
            !prep.new_turn.is_cancelled()
                && st.sessions.get(key).is_some_and(|h| {
                    let claim_ok = match queued_id {
                        Some(id) => h.steering.as_ref().is_some_and(|s| s.msg.id == id && s.written && !s.superseded),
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
            rollback_guard.mark_finishing(FlightOutcome::NotDelivered);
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
                                        flush_recovery_deferred(h, &prep.recovery);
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
                        let (ok, flushed) = {
                            let mut st = state();
                            if let Some(h) = st.sessions.get_mut(key) {
                                let still_ours = h.running && h.turn.as_ref().is_some_and(|t| t.is(&prep.new_turn));
                                if still_ours && !turn_stopped_or_failed(&Some(prep.prev_turn.clone()), prep.prev_cancel_gen, h) {
                                    clear_matching_recovery(h, &prep.new_turn);
                                    let flushed = flush_recovery_deferred(h, &prep.recovery);
                                    h.turn = Some(prep.prev_turn.clone());
                                    h.prompt_id = None;
                                    settle_prev = prev_res.take().map(|res| (prep.ag.0.clone(), prep.prev_turn.clone(), prep.prev_since, res));
                                    (true, flushed)
                                } else {
                                    (false, false)
                                }
                            } else {
                                (false, false)
                            }
                        };
                        if flushed {
                            note_queue_locked(&sync, key);
                        }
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
            let why = if state().sessions.get(key).is_some_and(|h| h.steering.as_ref().is_some_and(|sc| sc.superseded)) {
                "A newer review for that pull request already replaced it."
            } else if HANDING_OVER.load(Ordering::SeqCst) {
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
            rollback_guard.mark_finishing(if wrote_any { FlightOutcome::Uncertain } else { FlightOutcome::NotDelivered });
            let err = prep.ag.failure("session/prompt", e);
            let msg = if wrote_any { anyhow!("Couldn't confirm Send now ({err:#}): it may have already reached the agent.") } else { err };
            return rollback_prompt_steer(key, &prep, msg, None, queued, wrote_any);
        }
        Some(Ok((req_id, rx))) => {
            rollback_guard.set_rpc(prep.ag.0.clone(), req_id);
            (req_id, rx)
        }
    };
    let had_queued = queued.is_some();
    let steer_id = queued.as_ref().map(|(msg, _, _)| msg.id.clone());
    let queued = queued.map(|(msg, before_ids, after_ids)| {
        let (live_before, live_after) = state().sessions.get(key).map_or((before_ids.clone(), after_ids.clone()), |h| live_anchors(h, &before_ids, &after_ids));
        (msg, live_before, live_after)
    });
    {
        let mut st = state();
        if let Some(h) = st.sessions.get_mut(key).filter(|h| h.turn.as_ref().is_some_and(|t| t.is(&prep.new_turn))) {
            h.prompt_id = Some(req_id);
        }
        let mut rec = prep.recovery.lock().unwrap_or_else(|e| e.into_inner());
        rec.steer_id = steer_id;
        rec.queued = queued;
        // Direct steers record `rec.direct` and `rec.direct_before_ids` under `state()` at claim
        // time (`prep_prompt_steer_direct`); populate only as a fallback for direct callers in tests.
        if !had_queued && rec.direct.is_none() {
            rec.direct = Some(queue::make_as(text.to_string(), direct_author));
            rec.direct_before_ids = st.sessions.get(key).map(|h| h.priority_next.iter().chain(h.queue.iter()).map(|m| m.id.clone()).collect()).unwrap_or_default();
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
                rollback_guard: Some(rollback_guard),
            }),
        )),
    );
    finish_prompt_steer_after_write(key, prep, had_queued, deadline)
}

#[cfg(test)]
mod tests {
    use super::*;

    static ON_SETTLED_BEFORE_LOCK_HOOKS: std::sync::LazyLock<Mutex<std::collections::HashMap<String, Box<dyn FnOnce() + Send>>>> =
        std::sync::LazyLock::new(|| Mutex::new(std::collections::HashMap::new()));

    /// Installs a one-shot test hook keyed by session key that runs inside `SteerHandoff::on_settled`
    /// right after its initial `rec.state` read and before acquiring `TURN_SYNC`, so tests can
    /// deterministically park a waiter across a concurrent `persist_timed_out_rollbacks`.
    pub(in crate::acp) fn set_on_settled_before_lock_hook(key: impl Into<String>, hook: Option<Box<dyn FnOnce() + Send>>) {
        let mut map = ON_SETTLED_BEFORE_LOCK_HOOKS.lock().unwrap_or_else(|e| e.into_inner());
        match hook {
            Some(f) => {
                map.insert(key.into(), f);
            }
            None => {
                map.remove(&key.into());
            }
        }
    }

    pub(super) fn run_on_settled_before_lock_hook(key: &str) {
        let hook = ON_SETTLED_BEFORE_LOCK_HOOKS.lock().unwrap_or_else(|e| e.into_inner()).remove(key);
        if let Some(f) = hook {
            f();
        }
    }
}

