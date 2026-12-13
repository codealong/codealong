//! Recovery-chain state (`HandoffRecovery`, `SteerRecoverySnapshot`) and disk/draft projection
//! helpers for concurrent `session/prompt` steering (`acp/steer/prompt.rs`).

use std::sync::{Arc, Mutex};

use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::super::queue::HeldPrompt;
use super::super::{queue, Claim, Hosted};
use super::{flush_matching_steering, flush_steering_returned, merge_steering_returned};
use crate::model::QueuedMessage;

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
    pub(super) fn from_result(r: &Result<Value>) -> Self {
        match r {
            Ok(v) => Self::Ok(v.clone()),
            Err(e) => Self::Err(format!("{e:#}")),
        }
    }

    pub(super) fn into_result(self) -> Result<Value> {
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
    /// Timestamp (`now_ms`) when a queued `bot_voice` prompt went on the wire, carried across
    /// handover so `SteerHandoff::on_settled(Ok)` emits `Change::UserSent` once delivered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in crate::acp) user_sent_at: Option<i64>,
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
    /// Queued user-authored bot prompt `(msg, sent_at)` awaiting at-most-once `Change::UserSent`
    /// emission once the replacement `session/prompt` hands off or settles cleanly.
    pub(in crate::acp) user_sent: Option<(HeldPrompt, i64)>,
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
            user_sent_at: r.user_sent.as_ref().map(|(_, at)| *at),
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

pub(super) fn live_claim_superseded(h: &Hosted, steer_id: Option<&str>) -> bool {
    steer_id.is_some_and(|id| h.steering.as_ref().is_some_and(|sc| sc.msg.id == id && sc.superseded))
}

pub(super) fn flush_recovery_chain_deferred(h: &mut Hosted, rec: &Arc<Mutex<HandoffRecovery>>) -> bool {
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

pub(super) fn flush_recovery_deferred(h: &mut Hosted, rec: &Arc<Mutex<HandoffRecovery>>) -> bool {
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
pub(super) fn transfer_steering_to_recovery(h: &mut Hosted, recovery: &Arc<Mutex<HandoffRecovery>>, steer_id: Option<&str>) -> bool {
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
