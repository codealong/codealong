//! Recovered-queue snapshots (`HandedRecoveredQueue`) and one-shot idle follow-up dispatch
//! carried across a server `exec` when a steering rollback, queue/turn write, or skipped adapter
//! couldn't flush or run in the previous build.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use serde::{Deserialize, Serialize};

use super::merge_returned;
use crate::acp::options::{AfterPromptSwitch, BoundSwitch};
use crate::acp::release::TearDown;
use crate::acp::{notify, queue, remember, state, Change, Claim, HeldPrompt, Hosted, TurnMark};
use crate::model::QueuedMessage;

/// Queue recovery snapshot carried across `exec` in `serve.rs::Handover` when a steering rollback
/// or queue persistence write couldn't flush to `hosted.json` before handover finished. Built from
/// `queue_write_for` so `starting_prompt`, live `h.steering`, and parked `h.steer_recovery` drafts
/// are preserved identically to what `hosted.json` would have held.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct HandedRecoveredQueue {
    pub(in crate::acp) key: String,
    pub(in crate::acp) account: String,
    pub(in crate::acp) id: String,
    pub(in crate::acp) cwd: String,
    #[serde(default)]
    pub(in crate::acp) queue: Vec<HeldPrompt>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(in crate::acp) priority_next: Vec<HeldPrompt>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(in crate::acp) priority_next_ids: Vec<String>,
    #[serde(default)]
    pub(in crate::acp) returned: Vec<QueuedMessage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in crate::acp) clear_turn_began: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in crate::acp) pending_turn_mark: Option<(i64, TurnMark)>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(in crate::acp) dispatch_idle_priority: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in crate::acp) pending_model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in crate::acp) pending_effort: Option<String>,
    /// Legacy single prompt ID written by PR #481; new snapshots write per-slot IDs below.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in crate::acp) after_prompt_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in crate::acp) after_prompt_model_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in crate::acp) after_prompt_effort_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in crate::acp) after_prompt_model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in crate::acp) after_prompt_effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in crate::acp) turn_switch_err: Option<String>,
}

impl HandedRecoveredQueue {
    #[allow(clippy::too_many_arguments)]
    pub(in crate::acp) fn from_queue_write(
        key: &str,
        account: String,
        id: String,
        cwd: String,
        w: &remember::QueueWrite,
        pending_turn_mark: Option<(i64, TurnMark)>,
        pending_model: Option<String>,
        pending_effort: Option<String>,
    ) -> Self {
        let clear_turn_began = match pending_turn_mark {
            Some((began, TurnMark::Done)) => Some(began),
            _ => None,
        };
        Self {
            key: key.to_string(),
            account,
            id,
            cwd,
            queue: w.queue.clone(),
            priority_next: Vec::new(),
            priority_next_ids: w.priority_next_ids.clone(),
            returned: w.returned.clone(),
            clear_turn_began,
            pending_turn_mark,
            dispatch_idle_priority: false,
            pending_model,
            pending_effort,
            after_prompt_id: None,
            after_prompt_model_id: None,
            after_prompt_effort_id: None,
            after_prompt_model: None,
            after_prompt_effort: None,
            turn_switch_err: None,
        }
    }
}

#[derive(Clone, Debug)]
enum DispatchPhase {
    /// Waiting for `acp::init` to install `NOTIFY`.
    WaitingInit,
    /// Waiting for an in-flight `session/close` (`TearDown::Closing`) to finish.
    WaitingClose,
    /// Waiting for a pending/unverified `ChildTree` cleanup on `account` to settle.
    WaitingCleanup,
    /// Active worker performing account lookup or claiming/running the recovered turn.
    Running { worker_id: u64, in_flight: bool, turn: Option<Claim> },
}

/// Single per-session dispatch record owning the phase, generation, handover carry flag, and
/// optional account lookup for any deferred or in-flight idle recovery dispatch.
struct IdleDispatch {
    account: String,
    cancel_gen: u64,
    queue_gen: u64,
    phase: DispatchPhase,
    carried_by_handover: bool,
    lookup: Option<queue::AccountLookup>,
}

pub(in crate::acp) struct LaunchSpec {
    key: String,
    account: String,
    cancel_gen: u64,
    queue_gen: u64,
    worker_id: u64,
    lookup: Option<queue::AccountLookup>,
    skip_loaded_check: bool,
}

static NEXT_WORKER_ID: AtomicU64 = AtomicU64::new(1);

fn next_worker_id() -> u64 {
    NEXT_WORKER_ID.fetch_add(1, Ordering::Relaxed)
}

/// Idle priority/follow-up/switch dispatches tracked from scheduling through `acp::init`,
/// `session/close`, cleanup settlement, account lookup, and `send_held` / switch-only load UNTIL
/// the turn actually starts (or switch finishes) under `TURN_SYNC`, so a second handover at any
/// point sees `any_running() == true` and carries the live state across `exec`.
static IDLE_DISPATCHES: OnceLock<Mutex<HashMap<String, IdleDispatch>>> = OnceLock::new();

fn idle_dispatches() -> &'static Mutex<HashMap<String, IdleDispatch>> {
    IDLE_DISPATCHES.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(super) fn has_any_active_idle_dispatch() -> bool {
    !idle_dispatches().lock().unwrap_or_else(|e| e.into_inner()).is_empty()
}

pub(super) fn mark_active_idle_for_handover(pick: &impl Fn(&str) -> bool, handed_live: &HashSet<String>) -> Vec<(String, u64)> {
    let mut map = idle_dispatches().lock().unwrap_or_else(|e| e.into_inner());
    map.iter_mut()
        .filter(|(k, d)| pick(&d.account) && !handed_live.contains(*k))
        .map(|(k, d)| {
            d.carried_by_handover = true;
            (k.clone(), d.cancel_gen)
        })
        .collect()
}

pub(in crate::acp) fn clear_active_idle_dispatch(key: &str) {
    idle_dispatches().lock().unwrap_or_else(|e| e.into_inner()).remove(key);
}

pub(in crate::acp) fn attach_idle_dispatch_turn(key: &str, turn: &Claim) {
    if let Some(d) = idle_dispatches().lock().unwrap_or_else(|e| e.into_inner()).get_mut(key) {
        match &mut d.phase {
            DispatchPhase::Running { turn: slot, .. } => *slot = Some(turn.clone()),
            _ => {
                d.phase = DispatchPhase::Running { worker_id: next_worker_id(), in_flight: true, turn: Some(turn.clone()) };
            }
        }
    }
}

pub(in crate::acp) fn clear_active_idle_dispatch_for_turn(key: &str, turn: &Claim) {
    let mut map = idle_dispatches().lock().unwrap_or_else(|e| e.into_inner());
    let matches = map.get(key).is_some_and(|d| matches!(&d.phase, DispatchPhase::Running { turn: Some(t), .. } if t.is(turn)));
    if matches {
        map.remove(key);
    }
}

pub(in crate::acp) fn clear_active_idle_dispatch_if(key: &str, cancel_gen: u64, queue_gen: u64) {
    let mut map = idle_dispatches().lock().unwrap_or_else(|e| e.into_inner());
    if map.get(key).is_some_and(|d| d.cancel_gen == cancel_gen && d.queue_gen == queue_gen) {
        map.remove(key);
    }
}

/// Registers (or replaces) the single `IdleDispatch` record for `key` and evaluates all three
/// preconditions (`closing`, `is_cleanup_blocked`, `notify_ready`) in one canonical place.
/// Returns `Some(LaunchSpec)` when ready to spawn immediately (call `launch_idle_dispatch` after
/// dropping locks), or `None` when parked in `WaitingClose`, `WaitingCleanup`, or `WaitingInit`.
#[allow(clippy::too_many_arguments)]
pub(in crate::acp) fn register_idle_dispatch(
    key: String,
    account: String,
    cancel_gen: u64,
    queue_gen: u64,
    closing: bool,
    notify_ready: bool,
    lookup: Option<queue::AccountLookup>,
    skip_loaded_check: bool,
) -> Option<LaunchSpec> {
    let (phase, stashed, launch_lookup) = if closing {
        (DispatchPhase::WaitingClose, lookup, None)
    } else if is_cleanup_blocked(&account) {
        (DispatchPhase::WaitingCleanup, lookup, None)
    } else if !notify_ready {
        (DispatchPhase::WaitingInit, lookup, None)
    } else {
        (DispatchPhase::Running { worker_id: next_worker_id(), in_flight: false, turn: None }, None, lookup)
    };
    let worker_id = match phase {
        DispatchPhase::Running { worker_id, .. } => Some(worker_id),
        _ => None,
    };
    idle_dispatches().lock().unwrap_or_else(|e| e.into_inner()).insert(
        key.clone(),
        IdleDispatch { account: account.clone(), cancel_gen, queue_gen, phase, carried_by_handover: false, lookup: stashed },
    );
    worker_id.map(|worker_id| LaunchSpec { key, account, cancel_gen, queue_gen, worker_id, lookup: launch_lookup, skip_loaded_check })
}

pub(super) fn schedule_idle_dispatch(key: String, account: String, cancel_gen: u64, queue_gen: u64, notify_ready: bool) {
    let closing = state().sessions.get(&key).is_some_and(|h| h.teardown == TearDown::Closing);
    if let Some(spec) = register_idle_dispatch(key, account, cancel_gen, queue_gen, closing, notify_ready, None, false) {
        launch_idle_dispatch(spec);
    }
}

pub(in crate::acp) fn is_idle_dispatch_carried(key: &str) -> bool {
    idle_dispatches()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(key)
        .is_some_and(|d| d.carried_by_handover)
}

#[cfg(test)]
static AFTER_COLD_IDLE_DEQUEUE_HOOK: OnceLock<Mutex<HashMap<String, Box<dyn FnOnce() + Send>>>> = OnceLock::new();

#[cfg(test)]
pub(in crate::acp) fn set_after_cold_idle_dequeue_hook(key: String, hook: Option<Box<dyn FnOnce() + Send>>) {
    let mut map = AFTER_COLD_IDLE_DEQUEUE_HOOK.get_or_init(|| Mutex::new(HashMap::new())).lock().unwrap_or_else(|e| e.into_inner());
    match hook {
        Some(h) => {
            map.insert(key, h);
        }
        None => {
            map.remove(&key);
        }
    }
}

#[cfg(test)]
fn run_after_cold_idle_dequeue_hook(key: &str) {
    let hook = AFTER_COLD_IDLE_DEQUEUE_HOOK
        .get()
        .and_then(|m| m.lock().unwrap_or_else(|e| e.into_inner()).remove(key));
    if let Some(h) = hook {
        h();
    }
}

/// Whether an idle session holds queued prompts, a claimed-but-unwritten idle steer, or queued
/// model/effort switches that must be dispatched/applied after a skipped-adapter recovery.
pub(in crate::acp) fn has_idle_work(h: &Hosted) -> bool {
    !h.priority_next.is_empty()
        || !h.queue.is_empty()
        || h.steering.as_ref().is_some_and(|s| !s.written && !s.superseded)
        || h.pending_model.is_some()
        || h.pending_effort.is_some()
}

/// Whether `h` is mid-pickup (after `Begin::Start` or switch-only claim, before `session/prompt`
/// commits `TurnMark::Active`) with unwritten prompt or switch work that must survive handover.
pub(in crate::acp) fn has_uncommitted_pickup(h: &Hosted) -> bool {
    h.running
        && h.prompt_id.is_none()
        && h.cut_off.is_none()
        && h.unflushed_pause.is_none()
        && !h.turn.as_ref().is_some_and(|t| t.stopped() || t.is_cancelled() || t.is_sent())
        && (h.starting_prompt.as_ref().is_some_and(|sp| !sp.in_flight)
            || !h.priority_next.is_empty()
            || !h.queue.is_empty()
            || h.pending_model.is_some()
            || h.pending_effort.is_some()
            || h.inherited_switch.0.is_some()
            || h.inherited_switch.1.is_some()
            || h.turn_switch_err.is_some())
}

pub(in crate::acp) fn on_cleanup_settled(account: &str) {
    resume_unblocked_idle_dispatches(account);
    if !is_cleanup_blocked(account) {
        notify(Change::Board);
    }
}

pub(in crate::acp) fn is_cleanup_blocked(account: &str) -> bool {
    crate::procs::is_cleanup_blocked(account)
}

/// If `account` currently has a pending or unverifiable adapter cleanup and `h` holds idle work
/// behind no active cut/pause, marks `h.dispatch_idle = true` so cleanup settlement resumes it.
pub(in crate::acp) fn mark_idle_if_blocked(account: &str, h: &mut Hosted) {
    if is_cleanup_blocked(account) && h.cancelling == 0 && h.cut_off.is_none() && h.unflushed_pause.is_none() && has_idle_work(h) {
        h.dispatch_idle = true;
    }
}

/// Authoritative account-level gate consulted before claiming an idle turn or automatic cut-off
/// continuation (`acp::send_begin_under_lock`): blocks sends while this account is handing over,
/// while an idle dispatch is already carried across `exec`, or while `carry_on` is requested for
/// an account with a pending or unverifiable adapter cleanup.
pub(in crate::acp) fn check_send_allowed(account: &str, key: &str, handing_over: bool, has_held: bool, is_carry_on: bool) -> anyhow::Result<()> {
    if handing_over || super::is_handing_over_account(account) || (has_held && is_idle_dispatch_carried(key)) {
        anyhow::bail!("Codealong is updating its server.");
    }
    if is_carry_on && is_cleanup_blocked(account) {
        anyhow::bail!("Its previous agent is still stopping; waiting to verify it exited.");
    }
    Ok(())
}

/// Resumes any idle sessions on `account` whose queued prompts or model/effort switches were held
/// back with `dispatch_idle == true` while a verifiable `ChildTree` cleanup was pending in the
/// background orphan reaper, once that cleanup finishes verified and no other obligation remains.
pub(in crate::acp) fn resume_unblocked_idle_dispatches(account: &str) {
    resume_unblocked_idle_dispatches_with(account, crate::acp::NOTIFY.get().is_some());
}

pub(super) fn resume_unblocked_idle_dispatches_with(account: &str, notify_ready: bool) -> usize {
    if is_cleanup_blocked(account) || super::is_handing_over_account(account) {
        return 0;
    }
    let mut to_launch: Vec<LaunchSpec> = Vec::new();
    let (mut resumed, already_active) = {
        let mut map = idle_dispatches().lock().unwrap_or_else(|e| e.into_inner());
        let mut count = 0usize;
        for (k, d) in map.iter_mut() {
            if d.account == account && !d.carried_by_handover && matches!(d.phase, DispatchPhase::WaitingCleanup) {
                count += 1;
                if notify_ready {
                    let worker_id = next_worker_id();
                    d.phase = DispatchPhase::Running { worker_id, in_flight: false, turn: None };
                    to_launch.push(LaunchSpec {
                        key: k.clone(),
                        account: d.account.clone(),
                        cancel_gen: d.cancel_gen,
                        queue_gen: d.queue_gen,
                        worker_id,
                        lookup: d.lookup.take(),
                        skip_loaded_check: false,
                    });
                } else {
                    d.phase = DispatchPhase::WaitingInit;
                }
            }
        }
        let keys: HashSet<String> = map.keys().cloned().collect();
        (count, keys)
    };
    let ready: Vec<(String, u64, u64, bool)> = {
        let st = state();
        st.sessions
            .iter()
            .filter(|(k, h)| {
                h.account == account
                    && !already_active.contains(*k)
                    && !h.running
                    && !h.autonomous_busy
                    && h.dispatch_idle
                    && h.cut_off.is_none()
                    && h.unflushed_pause.is_none()
                    && has_idle_work(h)
            })
            .map(|(k, h)| (k.clone(), h.cancel_gen, h.queue_gen, h.teardown == TearDown::Closing))
            .collect()
    };
    for (key, cancel_gen, queue_gen, closing) in ready {
        resumed += 1;
        if let Some(spec) = register_idle_dispatch(key, account.to_string(), cancel_gen, queue_gen, closing, notify_ready, None, false) {
            to_launch.push(spec);
        }
    }
    for spec in to_launch {
        launch_idle_dispatch(spec);
    }
    resumed
}

/// Captures idle queued work / switches on every skipped account BEFORE draining unwritable
/// adapters so `let_go` does not discard queued non-user prompts or pending switches even if a
/// skipped adapter becomes unwritable after this snapshot.
pub(super) fn snapshot_skipped_idle(sync: &remember::SyncGuard, skipped_accounts: &HashSet<String>, handed_live: &HashSet<String>) -> Vec<HandedRecoveredQueue> {
    if skipped_accounts.is_empty() {
        return Vec::new();
    }
    let idle_keys: Vec<String> = {
        let st = state();
        st.sessions
            .iter()
            .filter(|(k, h)| {
                skipped_accounts.contains(&h.account)
                    && !handed_live.contains(*k)
                    && !h.autonomous_busy
                    && ((!h.running && h.cut_off.is_none() && h.unflushed_pause.is_none() && has_idle_work(h)) || has_uncommitted_pickup(h))
            })
            .map(|(k, _)| k.clone())
            .collect()
    };
    idle_keys.into_iter().filter_map(|key| remember::snapshot_live_idle_dispatch_locked(sync, &key)).collect()
}

/// Builds `recovered` from the final post-detach `UNFLUSHED_QUEUES` state and remaining idle
/// dispatches, then overlays `pre_detach_idle` for idle sessions whose work was captured before
/// `let_go` (skipping any session that received a recovery-block pause during detach).
pub(super) fn collect_final_recovered(
    sync: &remember::SyncGuard,
    pick: &impl Fn(&str) -> bool,
    handed_live: &HashSet<String>,
    skipped_accounts: &HashSet<String>,
    pre_detach_idle: Vec<HandedRecoveredQueue>,
) -> Vec<HandedRecoveredQueue> {
    let mut recovered: Vec<HandedRecoveredQueue> = remember::snapshot_unflushed_queues(pick).into_iter().filter(|q| !handed_live.contains(&q.key)).collect();
    let active_idle: HashMap<String, u64> = mark_active_idle_for_handover(pick, handed_live).into_iter().collect();
    let idle_keys: Vec<String> = {
        let st = state();
        st.sessions
            .iter()
            .filter(|(k, h)| {
                pick(&h.account)
                    && !handed_live.contains(*k)
                    && !h.autonomous_busy
                    && (((!h.running && h.cut_off.is_none() && h.unflushed_pause.is_none() && has_idle_work(h))
                        && (h.dispatch_idle || skipped_accounts.contains(&h.account) || active_idle.get(*k).is_some_and(|&cg| h.cancel_gen == cg)))
                        || super::has_uncommitted_pickup(h))
            })
            .map(|(k, _)| k.clone())
            .collect()
    };
    let upsert = |list: &mut Vec<HandedRecoveredQueue>, snap: HandedRecoveredQueue| {
        if let Some(existing) = list.iter_mut().find(|q| q.key == snap.key) {
            *existing = snap;
        } else {
            list.push(snap);
        }
    };
    for key in idle_keys {
        if let Some(snap) = remember::snapshot_live_idle_dispatch_locked(sync, &key) {
            upsert(&mut recovered, snap);
        }
    }
    let blocked_keys: HashSet<String> = {
        let st = state();
        pre_detach_idle
            .iter()
            .filter(|snap| st.sessions.get(&snap.key).is_some_and(|h| h.unflushed_pause.is_some() || h.cut_off.is_some() || h.not_cut_off.is_some()))
            .map(|snap| snap.key.clone())
            .collect()
    };
    for snap in pre_detach_idle {
        if !blocked_keys.contains(&snap.key) {
            upsert(&mut recovered, snap);
        }
    }
    recovered
}

/// Runs any idle priority/follow-up dispatches deferred during `serve::start` until `acp::init`
/// installed `NOTIFY`, keeping each entry active until its worker claims the prompt. Registers
/// the background orphan-reaper settlement hook FIRST and then reconciles any `WaitingCleanup`
/// or held `dispatch_idle` sessions whose pending cleanup already settled before `acp::init` ran.
pub(in crate::acp) fn flush_deferred_idle_dispatches() {
    crate::procs::set_on_cleanup_settled(on_cleanup_settled);
    let to_launch = take_ready_deferred(|_| true, None);
    for spec in to_launch {
        launch_idle_dispatch(spec);
    }
}

type SharedLookup = Arc<dyn Fn(&str, &str) -> anyhow::Result<crate::config::AccountCfg> + Send + Sync>;

fn take_ready_deferred(pick: impl Fn(&str) -> bool, override_lookup: Option<SharedLookup>) -> Vec<LaunchSpec> {
    let mut to_launch = Vec::new();
    let already_active: HashSet<String> = {
        let mut map = idle_dispatches().lock().unwrap_or_else(|e| e.into_inner());
        for (k, d) in map.iter_mut() {
            if d.carried_by_handover || !pick(&d.account) || super::is_handing_over_account(&d.account) {
                continue;
            }
            let ready = matches!(d.phase, DispatchPhase::WaitingInit | DispatchPhase::WaitingCleanup) && !is_cleanup_blocked(&d.account);
            if !ready {
                continue;
            }
            let worker_id = next_worker_id();
            d.phase = DispatchPhase::Running { worker_id, in_flight: false, turn: None };
            let lookup = d.lookup.take().or_else(|| {
                override_lookup.as_ref().map(|f| {
                    let f = f.clone();
                    Box::new(move |key: &str, acct: &str| f(key, acct)) as queue::AccountLookup
                })
            });
            to_launch.push(LaunchSpec {
                key: k.clone(),
                account: d.account.clone(),
                cancel_gen: d.cancel_gen,
                queue_gen: d.queue_gen,
                worker_id,
                lookup,
                skip_loaded_check: false,
            });
        }
        map.keys().cloned().collect()
    };
    // Reconcile any `h.dispatch_idle` sessions whose cleanup settled before `acp::init` installed
    // `on_cleanup_settled` (e.g. a clean sibling restored while another adapter on the account was
    // cleanup-blocked).
    let stragglers: Vec<(String, String, u64, u64, bool)> = {
        let st = state();
        st.sessions
            .iter()
            .filter(|(k, h)| {
                pick(&h.account)
                    && !super::is_handing_over_account(&h.account)
                    && !already_active.contains(*k)
                    && !h.running
                    && !h.autonomous_busy
                    && h.dispatch_idle
                    && h.cut_off.is_none()
                    && h.unflushed_pause.is_none()
                    && !is_cleanup_blocked(&h.account)
                    && has_idle_work(h)
            })
            .map(|(k, h)| (k.clone(), h.account.clone(), h.cancel_gen, h.queue_gen, h.teardown == TearDown::Closing))
            .collect()
    };
    for (key, account, cancel_gen, queue_gen, closing) in stragglers {
        let lookup = override_lookup.as_ref().map(|f| {
            let f = f.clone();
            Box::new(move |k: &str, a: &str| f(k, a)) as queue::AccountLookup
        });
        if let Some(spec) = register_idle_dispatch(key, account, cancel_gen, queue_gen, closing, true, lookup, false) {
            to_launch.push(spec);
        }
    }
    to_launch
}

#[cfg(test)]
pub(in crate::acp) fn flush_deferred_idle_dispatches_with(
    pick: impl Fn(&str) -> bool,
    lookup: impl Fn(&str, &str) -> anyhow::Result<crate::config::AccountCfg> + Send + Sync + 'static,
) -> usize {
    let to_launch = take_ready_deferred(pick, Some(Arc::new(lookup)));
    let n = to_launch.len();
    for spec in to_launch {
        launch_idle_dispatch(spec);
    }
    n
}

#[cfg(test)]
pub(in crate::acp) fn pending_idle_dispatch_keys(pick: impl Fn(&str) -> bool) -> Vec<String> {
    idle_dispatches()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .filter(|(_, d)| matches!(d.phase, DispatchPhase::WaitingInit) && !d.carried_by_handover && pick(&d.account))
        .map(|(k, _)| k.clone())
        .collect()
}

pub(in crate::acp) fn has_active_idle_dispatch(key: &str) -> bool {
    idle_dispatches()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(key)
        .is_some_and(|d| !d.carried_by_handover)
}

/// Applies `HandedRecoveredQueue` snapshots carried across `exec` when a steering rollback,
/// queue/turn persistence write, or idle runnable-queue dispatch couldn't flush/run in the
/// previous build, restoring them into `state()`, retrying a checked write to `hosted.json`, and
/// arranging a one-shot dispatch for any carried idle runnable prompt (deferred until `acp::init`
/// installs `NOTIFY` and retained until claimed). If `hosted.json` is still unwritable, the
/// carried snapshot stays in `UNFLUSHED_QUEUES` so a subsequent handover carries it again.
pub fn take_over_recovered_queues(recovered: Vec<HandedRecoveredQueue>) -> usize {
    take_over_recovered_queues_with(recovered, crate::acp::NOTIFY.get().is_some())
}

/// Resolves one recovered after-prompt switch slot (`model` or `effort`):
/// - When the snapshot explicitly named a prompt ID (`explicit_id.is_some()`), keep the binding
///   ONLY if that prompt still exists in `priority_next` or `queue`; if the prompt was removed or
///   superseded before handover, promote the switch into `pending_*` so it is never silently
///   rebound to an unrelated queue head.
/// - Legacy head inference (`priority_next.first().or_else(|| queue.first())`) applies ONLY when
///   the snapshot omitted all prompt IDs (pre-PR-#481 builds); retire that fallback once upgrades
///   from pre-PR-#481 servers are no longer supported.
fn resolve_after_slot(entry: &Hosted, explicit_id: Option<&str>, value: Option<&str>) -> (Option<BoundSwitch>, Option<String>) {
    let Some(val) = value else { return (None, None) };
    let exists = |id: &str| entry.priority_next.iter().any(|m| m.id == id) || entry.queue.iter().any(|m| m.id == id);
    let bound = match explicit_id {
        Some(id) => exists(id).then(|| id.to_string()),
        None => entry.priority_next.first().or_else(|| entry.queue.first()).map(|m| m.id.clone()),
    };
    match bound {
        Some(prompt_id) => (Some(BoundSwitch { prompt_id, value: val.to_string() }), None),
        None => (None, Some(val.to_string())),
    }
}

fn apply_recovered_switches(entry: &mut Hosted, r: &HandedRecoveredQueue) {
    if r.pending_model.is_some() {
        entry.pending_model = r.pending_model.clone();
    }
    if r.pending_effort.is_some() {
        entry.pending_effort = r.pending_effort.clone();
    }
    let model_id = r.after_prompt_model_id.as_deref().or(r.after_prompt_id.as_deref());
    let effort_id = r.after_prompt_effort_id.as_deref().or(r.after_prompt_id.as_deref());
    let (model_bound, promote_model) = resolve_after_slot(entry, model_id, r.after_prompt_model.as_deref());
    let (effort_bound, promote_effort) = resolve_after_slot(entry, effort_id, r.after_prompt_effort.as_deref());
    if let Some(m) = promote_model {
        entry.pending_model = Some(m);
    }
    if let Some(e) = promote_effort {
        entry.pending_effort = Some(e);
    }
    entry.after_prompt_switch = AfterPromptSwitch::from_slots(model_bound, effort_bound);
    if let Some(err) = r.turn_switch_err.clone() {
        if has_idle_work(entry) {
            entry.turn_switch_err = Some(err);
        } else {
            crate::acp::options::append_err(&mut entry.error, err);
            entry.turn_switch_err = None;
        }
    }
}

pub(in crate::acp) fn take_over_recovered_queues_with(recovered: Vec<HandedRecoveredQueue>, notify_ready: bool) -> usize {
    if recovered.is_empty() {
        return 0;
    }
    let sync = remember::lock_turn_sync();
    let mut restored = 0;
    let mut to_launch: Vec<LaunchSpec> = Vec::new();
    for r in recovered {
        let mut applied = false;
        let turn_mark = r.pending_turn_mark.or_else(|| r.clear_turn_began.map(|b| (b, TurnMark::Done)));
        let key = r.key.clone();
        let account = r.account.clone();
        let id = r.id.clone();
        let cwd = r.cwd.clone();
        let mut queue = r.queue.clone();
        let priority_next = queue::split_priority_next(r.priority_next.clone(), &r.priority_next_ids, &mut queue);
        let mut dispatch_spec: Option<(u64, u64, bool)> = None;
        let mut disk_turn_mark = turn_mark;
        let mut flush_unflushed_pause: Option<(i64, i64)> = None;
        {
            let mut st = state();
            let entry = st.sessions.entry(key.clone()).or_insert_with(|| Hosted {
                account: account.clone(),
                id: id.clone(),
                cwd: cwd.clone(),
                remembered: true,
                ..Default::default()
            });
            if !entry.running {
                let latest = entry.note_seq.max(entry.cut_off.unwrap_or(0));
                let has_pause = entry.cut_off.is_none() && (entry.not_cut_off.is_some() || entry.unflushed_pause.is_some());
                // Apply the same monotonic turn-order guard as `remember::apply_turn_mark` using
                // `entry.note_seq` (which carries any cold-loaded `paused_turn` or failed-termination
                // recovery block) so an older or same-timestamp `RestoreActive` / `Active` can never
                // revive a cut over a newer pause/block in memory or on disk.
                match turn_mark {
                    Some((began, TurnMark::Done)) => {
                        if entry.cut_off == Some(began) {
                            entry.cut_off = None;
                        }
                        if entry.cut_off.is_none() && (entry.note_seq == began || entry.note_seq == 0) {
                            entry.not_cut_off = None;
                        }
                    }
                    Some((_, TurnMark::RestoreActive { expected, restore })) => {
                        if latest < expected || (latest == expected && !has_pause) {
                            entry.cut_off = Some(restore);
                            entry.not_cut_off = None;
                        } else if has_pause {
                            disk_turn_mark = None;
                        }
                    }
                    Some((began, TurnMark::Active)) => {
                        if latest < began || (latest == began && !has_pause) {
                            entry.cut_off = Some(began);
                            entry.not_cut_off = None;
                            entry.note_seq = entry.note_seq.max(began);
                        } else if has_pause {
                            disk_turn_mark = None;
                        }
                    }
                    Some((began, TurnMark::Paused(at))) => {
                        if latest <= began {
                            entry.cut_off = None;
                            entry.not_cut_off = Some(entry.not_cut_off.map_or(at, |w| w.max(at)));
                            entry.note_seq = entry.note_seq.max(began);
                        } else if entry.cut_off == Some(began) {
                            entry.cut_off = None;
                        }
                    }
                    None => {}
                }
                let blocked = entry.cut_off.is_none() && (entry.not_cut_off.is_some() || entry.unflushed_pause.is_some());
                if blocked {
                    // A winning pause/recovery-block stays in force regardless of whether the
                    // incoming recovered-queue snapshot carries Active, RestoreActive, an older
                    // Done, Paused, or no turn mark at all: preserve existing drafts, move any
                    // carryover prompts into `returned`, keep runnable queues empty, clear stale
                    // recovered switches/errors, and never arm `dispatch_idle_priority`.
                    merge_returned(&mut entry.returned, r.returned.clone());
                    let mut all_q = priority_next;
                    all_q.extend(queue);
                    queue::return_from(&mut entry.returned, all_q);
                    entry.queue.clear();
                    entry.priority_next.clear();
                    (entry.pending_model, entry.pending_effort, entry.after_prompt_switch, entry.turn_switch_err) = (None, None, None, None);
                    if let Some((cid, at)) = entry.unflushed_pause {
                        disk_turn_mark = Some((cid, TurnMark::Paused(at)));
                        flush_unflushed_pause = Some((cid, at));
                    }
                } else {
                    entry.queue = queue;
                    entry.priority_next = priority_next;
                    entry.steering = None;
                    entry.returned = r.returned.clone();
                    apply_recovered_switches(entry, &r);
                }
                entry.queue_gen = entry.queue_gen.wrapping_add(1);
                if r.dispatch_idle_priority && !blocked && entry.cut_off.is_none() && has_idle_work(entry) {
                    entry.dispatch_idle = true;
                    dispatch_spec = Some((entry.cancel_gen, entry.queue_gen, entry.teardown == TearDown::Closing));
                } else {
                    entry.dispatch_idle = false;
                }
                applied = true;
            }
        }
        if applied {
            restored += 1;
            let persisted = match disk_turn_mark {
                Some(mark) => remember::try_note_queue_and_turn_locked(&sync, &key, Some(mark)),
                None => remember::try_note_queue_locked(&sync, &key),
            };
            if persisted.is_ok() {
                if let Some(p) = flush_unflushed_pause {
                    crate::acp::set(&key, |h| {
                        if h.unflushed_pause == Some(p) {
                            h.unflushed_pause = None;
                        }
                    });
                }
            }
            if persisted.is_err() {
                // `try_note_queue_*` already records the latest `QueueWrite` when `remembered`;
                // ensure `r` is still retained even if the session wasn't marked remembered yet
                // (without re-arming `dispatch_idle_priority` once handed off for dispatch).
                if !remember::snapshot_unflushed_queues(|a| a == account).iter().any(|q| q.key == key) {
                    let mut kept = r;
                    if dispatch_spec.is_some() {
                        kept.dispatch_idle_priority = false;
                    }
                    remember::record_unflushed_queue(kept);
                }
            }
            if let Some((cancel_gen, queue_gen, closing)) = dispatch_spec {
                if let Some(spec) = register_idle_dispatch(key, account, cancel_gen, queue_gen, closing, notify_ready, None, false) {
                    to_launch.push(spec);
                }
            }
        }
    }
    drop(sync);
    if restored > 0 {
        notify(Change::Board);
    }
    for spec in to_launch {
        launch_idle_dispatch(spec);
    }
    restored
}

/// Resumes (or advances phase of) any idle dispatch parked in `WaitingClose` once `finish_close`
/// clears `deleting`/`TearDown::Closing`.
pub(in crate::acp) fn on_close_finished(key: &str) {
    let notify_ready = crate::acp::NOTIFY.get().is_some();
    let spec = {
        let mut map = idle_dispatches().lock().unwrap_or_else(|e| e.into_inner());
        map.get_mut(key).and_then(|d| {
            if d.carried_by_handover || !matches!(d.phase, DispatchPhase::WaitingClose) {
                return None;
            }
            if is_cleanup_blocked(&d.account) {
                d.phase = DispatchPhase::WaitingCleanup;
                return None;
            }
            if !notify_ready {
                d.phase = DispatchPhase::WaitingInit;
                return None;
            }
            let worker_id = next_worker_id();
            d.phase = DispatchPhase::Running { worker_id, in_flight: false, turn: None };
            Some(LaunchSpec {
                key: key.to_string(),
                account: d.account.clone(),
                cancel_gen: d.cancel_gen,
                queue_gen: d.queue_gen,
                worker_id,
                lookup: d.lookup.take(),
                skip_loaded_check: false,
            })
        })
    };
    if let Some(spec) = spec {
        launch_idle_dispatch(spec);
    }
}

fn default_account_lookup(key: &str, acct: &str) -> anyhow::Result<crate::config::AccountCfg> {
    let harness = crate::acp::release::harness_of(key).ok_or_else(|| anyhow::anyhow!("unknown harness for `{key}`"))?;
    let cfg = crate::config::current()?;
    crate::harness::accounts_of(&cfg, harness)
        .into_iter()
        .find(|a| a.name == acct)
        .ok_or_else(|| anyhow::anyhow!("account `{acct}` is not configured"))
}

/// Launches a registered `Running` idle dispatch: flushes directly when the session is already
/// loaded in a writable adapter (unless called from `flush_queued`'s fallback); otherwise runs
/// the cold account-lookup + claim worker on a background thread.
pub(in crate::acp) fn launch_idle_dispatch(spec: LaunchSpec) {
    if !spec.skip_loaded_check {
        let loaded_agent = {
            let st = state();
            let loaded = st.sessions.get(&spec.key).is_some_and(|h| h.loaded && !h.deleting);
            if loaded {
                st.agents.get(&spec.account).filter(|a| a.client.is_writable()).cloned()
            } else {
                None
            }
        };
        if let Some(ag) = loaded_agent {
            queue::flush_queued_with_lookup(ag, spec.key, spec.lookup);
            return;
        }
    }
    spawn_cold_worker(spec);
}

enum ClaimedWork {
    Prompt(HeldPrompt),
    SwitchOnly { id: String, cwd: String, already_loaded: bool, turn: Claim },
}

fn handle_lookup_error(key: &str, account: &str, expected_cancel_gen: u64, expected_queue_gen: u64, worker_id: u64, e: anyhow::Error) {
    eprintln!("codealong: couldn't look up account `{account}` to dispatch recovered work for {key}: {e:#}");
    let sync = remember::lock_turn_sync();
    let still_ours = {
        let mut map = idle_dispatches().lock().unwrap_or_else(|e| e.into_inner());
        let matches = map.get(key).is_some_and(|d| {
            d.cancel_gen == expected_cancel_gen
                && d.queue_gen == expected_queue_gen
                && !d.carried_by_handover
                && matches!(d.phase, DispatchPhase::Running { worker_id: w, .. } if w == worker_id)
        });
        if matches {
            map.remove(key);
        }
        matches
    };
    if still_ours {
        let has_work = {
            let mut st = state();
            st.sessions.get_mut(key).is_some_and(|h| {
                let valid = !h.running && h.cancel_gen == expected_cancel_gen && h.cut_off.is_none() && h.unflushed_pause.is_none() && has_idle_work(h);
                if valid {
                    h.dispatch_idle = true;
                    let what = if !h.priority_next.is_empty() || !h.queue.is_empty() { "resume queued prompt" } else { "apply queued switch" };
                    h.error = Some(format!("Couldn't {what} after restart: {e:#}"));
                } else {
                    h.dispatch_idle = false;
                }
                valid
            })
        };
        if has_work {
            remember::mark_idle_priority_dispatch_locked(&sync, key);
        }
    }
    drop(sync);
    notify(Change::Board);
}

fn claim_cold_work(
    key: &str,
    account: &str,
    expected_cancel_gen: u64,
    expected_queue_gen: u64,
    worker_id: u64,
    acct_cfg: &crate::config::AccountCfg,
) -> (Option<ClaimedWork>, bool) {
    let mut notify_disabled = false;
    let _sync = remember::lock_turn_sync();
    let mut st = state();
    let is_alive = crate::acp::alive(&st, account);
    let mut map = idle_dispatches().lock().unwrap_or_else(|e| e.into_inner());
    let still_ours = map.get(key).is_some_and(|d| {
        !super::is_handing_over_account(account)
            && d.cancel_gen == expected_cancel_gen
            && d.queue_gen == expected_queue_gen
            && !d.carried_by_handover
            && matches!(d.phase, DispatchPhase::Running { worker_id: w, in_flight: false, .. } if w == worker_id)
    });
    if !still_ours {
        return (None, false);
    }
    // Re-check preconditions under `state()` so a close, cleanup block, or missing `NOTIFY`
    // parks this record cleanly with the already-resolved `AccountCfg` instead of dropping it.
    let park_phase = if st.sessions.get(key).is_some_and(|h| h.teardown == TearDown::Closing && h.cut_off.is_none() && h.unflushed_pause.is_none()) {
        Some(DispatchPhase::WaitingClose)
    } else if is_cleanup_blocked(account) {
        Some(DispatchPhase::WaitingCleanup)
    } else if crate::acp::NOTIFY.get().is_none() {
        Some(DispatchPhase::WaitingInit)
    } else {
        None
    };
    if let Some(phase) = park_phase {
        if let Some(d) = map.get_mut(key) {
            let resolved = acct_cfg.clone();
            d.phase = phase;
            d.lookup = Some(Box::new(move |_, _| Ok(resolved)));
        }
        return (None, false);
    }
    let work = st.sessions.get_mut(key).and_then(|h| {
        if h.running || h.cancelling > 0 || h.deleting || h.cut_off.is_some() || h.unflushed_pause.is_some() || h.cancel_gen != expected_cancel_gen {
            return None;
        }
        if let Some((msg, priority)) = queue::take_next_prompt(h) {
            h.steering = Some(crate::acp::steer::SteerClaim::new(msg.clone(), Vec::new(), Vec::new()).with_priority(priority));
            Some(ClaimedWork::Prompt(msg))
        } else if h.pending_model.is_some() || h.pending_effort.is_some() {
            let already_loaded = h.loaded && is_alive;
            if !already_loaded {
                if let Err(e) = acct_cfg.ensure_on() {
                    (h.pending_model, h.pending_effort, h.dispatch_idle) = (None, None, false);
                    crate::acp::options::append_err(&mut h.error, format!("Couldn't apply queued switch after restart: {e:#}"));
                    notify_disabled = true;
                    return None;
                }
            }
            let turn = crate::acp::options::begin_switch_worker(h);
            if !already_loaded {
                if !is_alive {
                    (h.loaded, h.held) = (false, false);
                }
                h.loading += 1;
            }
            Some(ClaimedWork::SwitchOnly { id: h.id.clone(), cwd: h.cwd.clone(), already_loaded, turn })
        } else {
            h.dispatch_idle = false;
            None
        }
    });
    if let Some(ref w) = work {
        if let Some(d) = map.get_mut(key) {
            let turn = match w {
                ClaimedWork::SwitchOnly { turn, .. } => Some(turn.clone()),
                ClaimedWork::Prompt(_) => None,
            };
            d.phase = DispatchPhase::Running { worker_id, in_flight: true, turn };
        }
    } else {
        map.remove(key);
    }
    (work, notify_disabled)
}

fn handle_cold_prompt_error(key: &str, account: &str, expected_cancel_gen: u64, expected_queue_gen: u64, msg: HeldPrompt, e: anyhow::Error) {
    let sync = remember::lock_turn_sync();
    let (captured, in_progress) = {
        let mut map = idle_dispatches().lock().unwrap_or_else(|e| e.into_inner());
        let captured = map.get(key).is_some_and(|d| d.carried_by_handover);
        let in_progress = !captured && super::is_handing_over_account(account);
        if !in_progress && map.get(key).is_some_and(|d| d.cancel_gen == expected_cancel_gen && d.queue_gen == expected_queue_gen) {
            map.remove(key);
        }
        (captured, in_progress)
    };
    if in_progress {
        crate::acp::set(key, |h| {
            if h.steering.as_ref().is_some_and(|s| s.msg.id == msg.id) {
                h.dispatch_idle = true;
            }
        });
        return;
    }
    if captured {
        crate::acp::set(key, |h| {
            if h.steering.as_ref().is_some_and(|s| s.msg.id == msg.id) {
                h.steering = None;
            }
        });
        return;
    }
    eprintln!("codealong: couldn't dispatch recovered priority prompt for {key}: {e:#}");
    crate::acp::set(key, |h| {
        if !h.steering.as_ref().is_some_and(|s| s.msg.id == msg.id) {
            return;
        }
        let deferred = h.steering.take().map(|s| s.deferred_returned).unwrap_or_default();
        if queue::is_user(&msg) && !h.returned.iter().any(|m| m.id == msg.id) {
            h.returned.push(msg.into_wire());
        }
        merge_returned(&mut h.returned, deferred);
        h.error = Some(format!("Couldn't resume queued prompt after restart: {e:#}"));
        h.queue_gen = h.queue_gen.wrapping_add(1);
        if !has_idle_work(h) {
            h.dispatch_idle = false;
        }
    });
    remember::note_queue_locked(&sync, key);
    drop(sync);
    notify(Change::Board);
}

fn spawn_cold_worker(spec: LaunchSpec) {
    let LaunchSpec { key, account, cancel_gen: expected_cancel_gen, queue_gen: expected_queue_gen, worker_id, lookup, .. } = spec;
    let _ = std::thread::Builder::new().name("codealong-acp-idle-priority".into()).spawn(move || {
        let acct_cfg = match match lookup {
            Some(f) => f(&key, &account),
            None => default_account_lookup(&key, &account),
        } {
            Ok(cfg) => cfg,
            Err(e) => {
                handle_lookup_error(&key, &account, expected_cancel_gen, expected_queue_gen, worker_id, e);
                return;
            }
        };
        let (claimed, notify_disabled) = claim_cold_work(&key, &account, expected_cancel_gen, expected_queue_gen, worker_id, &acct_cfg);
        if notify_disabled {
            notify(Change::Board);
        }
        let Some(work) = claimed else { return };
        #[cfg(test)]
        run_after_cold_idle_dequeue_hook(&key);
        match work {
            ClaimedWork::SwitchOnly { id, cwd, already_loaded, turn } => {
                crate::acp::options::apply_recovered_switch_only(&acct_cfg, &key, &id, &cwd, already_loaded, turn, expected_cancel_gen, expected_queue_gen);
            }
            ClaimedWork::Prompt(msg) => {
                if let Err(e) = crate::acp::send_held(&acct_cfg, &key, msg.clone(), expected_cancel_gen, None) {
                    handle_cold_prompt_error(&key, &account, expected_cancel_gen, expected_queue_gen, msg, e);
                }
            }
        }
    });
}
