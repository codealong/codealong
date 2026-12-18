//! Recovered-queue snapshots (`HandedRecoveredQueue`) and one-shot idle follow-up dispatch
//! carried across a server `exec` when a steering rollback, queue/turn write, or skipped adapter
//! couldn't flush or run in the previous build.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use serde::{Deserialize, Serialize};

use super::merge_returned;
use crate::acp::options::{is_zero_pair, AfterPromptSwitch, BoundSwitch, OrderedSwitch};
use crate::acp::release::TearDown;
use crate::acp::{current, notify, queue, remember, state, steer, Agent, Change, Claim, HeldPrompt, Hosted, Phase, State, TurnMark};
use crate::model::QueuedMessage;
use crate::rpc;
use crate::util::now_ms;

/// Post-overlay idle wakes collected while composing a board so stale queued reviews can be
/// evicted against the composed board before parked dispatch workers wake.
#[derive(Default)]
pub(crate) struct OverlayWakes {
    resume_accounts: Vec<String>,
    recheck_keys: Vec<String>,
}

impl OverlayWakes {
    pub(in crate::acp) fn record(&mut self, account: String, resume_idle: bool, close_key: Option<String>) {
        if resume_idle && !self.resume_accounts.contains(&account) {
            self.resume_accounts.push(account);
        }
        if let Some(key) = close_key {
            if !self.recheck_keys.contains(&key) {
                self.recheck_keys.push(key);
            }
        }
    }

    pub(crate) fn flush(&mut self) {
        for account in self.resume_accounts.drain(..) {
            resume_unblocked_idle_dispatches(&account);
        }
        for key in self.recheck_keys.drain(..) {
            schedule_idle_recheck(key);
        }
    }
}

impl Drop for OverlayWakes {
    fn drop(&mut self) {
        self.flush();
    }
}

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
    #[serde(default, skip_serializing_if = "is_zero_pair")]
    pub(in crate::acp) pending_switch_order: (u64, u64),
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in crate::acp) after_prompt_model_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in crate::acp) after_prompt_effort_id: Option<String>,
    /// Released v0.41.0 handover format carried `after_prompt_model` / `after_prompt_effort`
    /// without prompt IDs; kept at the handover wire boundary for upgrade compatibility.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in crate::acp) after_prompt_model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in crate::acp) after_prompt_effort: Option<String>,
    #[serde(default, skip_serializing_if = "is_zero_pair")]
    pub(in crate::acp) after_prompt_order: (u64, u64),
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in crate::acp) fallback_model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in crate::acp) fallback_effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in crate::acp) turn_switch_err: Option<String>,
    /// True when this snapshot carries an unflushed `hosted.json` queue/returned write (including
    /// an empty queue/returned list after clearing the last delivered draft) that must still be
    /// flushed on takeover even when suppression strips all runnable work.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(in crate::acp) queue_dirty: bool,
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
        pending_model: Option<OrderedSwitch>,
        pending_effort: Option<OrderedSwitch>,
    ) -> Self {
        let clear_turn_began = match pending_turn_mark {
            Some((began, TurnMark::Done)) => Some(began),
            _ => None,
        };
        let pending_switch_order = (OrderedSwitch::seq_of(&pending_model), OrderedSwitch::seq_of(&pending_effort));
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
            pending_model: OrderedSwitch::wire_value(&pending_model),
            pending_effort: OrderedSwitch::wire_value(&pending_effort),
            pending_switch_order,
            ..Default::default()
        }
    }
}

#[derive(Clone, Debug)]
enum DispatchPhase {
    /// Parked until all live preconditions clear (`acp::init`, `TearDown::Closing`, cleanup
    /// settlement, `loading == 0`, `cancelling == 0`, and no pending permissions).
    Waiting,
    /// Active worker owning this session's idle dispatch (loaded switch worker or cold worker).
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
    notify_ready_override: Option<bool>,
}

pub(in crate::acp) enum IdleAction {
    Loaded { ag: Arc<Agent>, key: String, id: String, turn: Claim },
    Cold(LaunchSpec),
    None,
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

pub(in crate::acp) fn clear_active_idle_dispatch_for_turn(key: &str, turn: &Claim) -> bool {
    let mut map = idle_dispatches().lock().unwrap_or_else(|e| e.into_inner());
    let matches = map.get(key).is_some_and(|d| matches!(&d.phase, DispatchPhase::Running { turn: Some(t), .. } if t.is(turn)));
    if matches {
        map.remove(key);
    }
    matches
}

pub(in crate::acp) fn has_waiting_idle_dispatch(key: &str) -> bool {
    idle_dispatches()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(key)
        .is_some_and(|d| !d.carried_by_handover && matches!(d.phase, DispatchPhase::Waiting))
}

fn has_explicit_idle_switch(h: &Hosted) -> bool {
    h.idle_switch_target.0.is_some() || h.idle_switch_target.1.is_some()
}

/// Synchronizes `h.dispatch_idle` and `IDLE_DISPATCHES` under `state()` when idle work is mutated:
/// if `!has_idle_work(h)`, clears `h.dispatch_idle` and retires any non-carried `Waiting` record
/// so a stale waiting entry cannot trap a later explicit `options::switch` in `Switched::Queued`.
pub(in crate::acp) fn clear_idle_if_empty_locked(key: &str, h: &mut Hosted) {
    if !has_idle_work(h) {
        h.dispatch_idle = false;
        let mut map = idle_dispatches().lock().unwrap_or_else(|e| e.into_inner());
        if map.get(key).is_some_and(|d| !d.carried_by_handover && matches!(d.phase, DispatchPhase::Waiting)) {
            map.remove(key);
        }
    }
}

#[cfg(test)]
static ON_IDLE_RECHECK_HOOK: OnceLock<Mutex<HashMap<String, Box<dyn FnOnce() + Send>>>> = OnceLock::new();

#[cfg(test)]
pub(in crate::acp) fn set_on_idle_recheck_hook(key: String, hook: Option<Box<dyn FnOnce() + Send>>) {
    let mut map = ON_IDLE_RECHECK_HOOK.get_or_init(|| Mutex::new(HashMap::new())).lock().unwrap_or_else(|e| e.into_inner());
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
static AFTER_IDLE_RECHECK_EVAL_HOOK: OnceLock<Mutex<HashMap<String, Box<dyn FnOnce() + Send>>>> = OnceLock::new();

#[cfg(test)]
pub(in crate::acp) fn set_after_idle_recheck_eval_hook(key: String, hook: Option<Box<dyn FnOnce() + Send>>) {
    let mut map = AFTER_IDLE_RECHECK_EVAL_HOOK
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    match hook {
        Some(h) => {
            map.insert(key, h);
        }
        None => {
            map.remove(&key);
        }
    }
}

/// Coalesces off-reader idle-dispatch re-evaluations by session key through `throttle::background`
/// so repeated permission withdrawals never spawn unbounded OS threads, never drop a wake arriving
/// while the active key is being evaluated, bound panic retries per key (never starving unrelated
/// keys behind a panicking key), and keep the active key recoverable until completion.
pub(in crate::acp) fn schedule_idle_recheck(key: String) {
    struct RecheckEntry {
        key: String,
        retries: u8,
        recheck: bool,
    }
    struct RecheckQueue {
        active: Option<RecheckEntry>,
        pending: std::collections::VecDeque<RecheckEntry>,
        running: bool,
    }
    static QUEUE: OnceLock<Mutex<RecheckQueue>> = OnceLock::new();
    const MAX_RETRIES: u8 = 1;
    const MAX_SPAWN_FAILS: u8 = 2;

    fn kick(q: &'static Mutex<RecheckQueue>, spawn_fails_left: u8) {
        let should_spawn = {
            let mut g = q.lock().unwrap_or_else(|e| e.into_inner());
            if g.running || g.pending.is_empty() {
                false
            } else {
                g.running = true;
                true
            }
        };
        if !should_spawn {
            return;
        }
        crate::throttle::background(
            "codealong-acp-idle-recheck",
            move || loop {
                let next = {
                    let mut g = q.lock().unwrap_or_else(|e| e.into_inner());
                    match g.pending.pop_front() {
                        Some(entry) => {
                            let k = entry.key.clone();
                            g.active = Some(entry);
                            k
                        }
                        None => {
                            g.running = false;
                            return;
                        }
                    }
                };
                #[cfg(test)]
                if let Some(f) = ON_IDLE_RECHECK_HOOK
                    .get()
                    .and_then(|m| m.lock().unwrap_or_else(|e| e.into_inner()).remove(&next))
                {
                    f();
                }
                on_close_finished(&next);
                #[cfg(test)]
                if let Some(f) = AFTER_IDLE_RECHECK_EVAL_HOOK
                    .get()
                    .and_then(|m| m.lock().unwrap_or_else(|e| e.into_inner()).remove(&next))
                {
                    f();
                }
                let mut g = q.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(entry) = g.active.take() {
                    if entry.recheck {
                        g.pending.push_back(RecheckEntry { key: entry.key, retries: 0, recheck: false });
                    }
                }
            },
            move |res| {
                if res.is_none() {
                    let (retry_more, next_budget) = {
                        let mut g = q.lock().unwrap_or_else(|e| e.into_inner());
                        let next_budget = if let Some(mut entry) = g.active.take() {
                            if entry.retries < MAX_RETRIES {
                                entry.retries += 1;
                                entry.recheck = false;
                                g.pending.push_front(entry);
                            }
                            MAX_SPAWN_FAILS
                        } else {
                            spawn_fails_left.saturating_sub(1)
                        };
                        g.running = false;
                        (!g.pending.is_empty(), next_budget)
                    };
                    if retry_more && next_budget > 0 {
                        kick(q, next_budget);
                    }
                }
            },
        );
    }

    let q = QUEUE.get_or_init(|| Mutex::new(RecheckQueue { active: None, pending: std::collections::VecDeque::new(), running: false }));
    {
        let mut g = q.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(active) = g.active.as_mut().filter(|e| e.key == key) {
            active.recheck = true;
        } else if !g.pending.iter().any(|e| e.key == key) {
            g.pending.push_back(RecheckEntry { key, retries: 0, recheck: false });
        }
    }
    kick(q, MAX_SPAWN_FAILS);
}

/// Transitions `key`'s dispatch record to `DispatchPhase::Waiting` while holding `state()`
/// (used when a loaded switch worker finishes options while an autonomous turn or permission holds
/// a remaining queued prompt).
pub(in crate::acp) fn park_waiting_idle_dispatch_locked(key: &str, h: &mut Hosted, lookup: Option<queue::AccountLookup>) {
    let mut map = idle_dispatches().lock().unwrap_or_else(|e| e.into_inner());
    if !map.get(key).is_some_and(|d| d.carried_by_handover) {
        park_waiting_dispatch(&mut map, key, h, lookup);
    }
}

pub(in crate::acp) fn clear_active_idle_dispatch_if(key: &str, cancel_gen: u64, queue_gen: u64) {
    let mut map = idle_dispatches().lock().unwrap_or_else(|e| e.into_inner());
    if map.get(key).is_some_and(|d| d.cancel_gen == cancel_gen && d.queue_gen == queue_gen) {
        map.remove(key);
    }
}

fn park_waiting_dispatch(
    map: &mut HashMap<String, IdleDispatch>,
    key: &str,
    h: &mut Hosted,
    lookup: Option<queue::AccountLookup>,
) {
    h.dispatch_idle = true;
    if let Some(d) = map.get_mut(key) {
        d.account = h.account.clone();
        d.cancel_gen = h.cancel_gen;
        d.queue_gen = h.queue_gen;
        d.phase = DispatchPhase::Waiting;
        if d.lookup.is_none() {
            d.lookup = lookup;
        }
    } else {
        map.insert(
            key.to_string(),
            IdleDispatch {
                account: h.account.clone(),
                cancel_gen: h.cancel_gen,
                queue_gen: h.queue_gen,
                phase: DispatchPhase::Waiting,
                carried_by_handover: false,
                lookup,
            },
        );
    }
}

/// Single canonical per-session readiness check and claim under `TURN_SYNC` -> `state()` ->
/// `IDLE_DISPATCHES`. Used by initialization, cleanup settlement, close completion, Stop,
/// `Loading::drop`, handover takeover, and `flush_queued`:
/// - Never replaces an already-`Running` or handover-carried dispatch (vacancy check under lock).
/// - Verifies live adapter identity in `st.agents` and transfers idle ownership off an unwritable
///   current adapter BEFORE checking cleanup/init gates so stdout EOF (`let_go`) preserves parked
///   automated prompts and switches.
/// - Re-evaluates all live blockers (`TearDown::Closing`, `is_cleanup_blocked`, `NOTIFY`,
///   `loading`, `cancelling`, permissions) atomically and either parks in `Waiting`, claims a
///   loaded switch worker on the current writable adapter, or claims a cold lookup worker.
fn evaluate_idle_dispatch_locked(
    st: &mut State,
    map: &mut HashMap<String, IdleDispatch>,
    key: &str,
    notify_override: Option<bool>,
    mut lookup: Option<queue::AccountLookup>,
    only_if_marked: bool,
    replace_carried: bool,
) -> IdleAction {
    if map.get(key).is_some_and(|d| {
        if d.carried_by_handover {
            !replace_carried
        } else {
            matches!(d.phase, DispatchPhase::Running { .. })
        }
    }) {
        return IdleAction::None;
    }
    if replace_carried && map.get(key).is_some_and(|d| d.carried_by_handover) {
        map.remove(key);
    }
    let Some(account) = st.sessions.get(key).map(|h| h.account.clone()) else {
        map.remove(key);
        return IdleAction::None;
    };
    if super::is_handing_over_account(&account) {
        return IdleAction::None;
    }
    let cur_ag = st.agents.get(&account).cloned();
    let cur_writable = cur_ag.as_ref().is_some_and(|a| a.client.is_writable());
    let Some(h) = st.sessions.get_mut(key) else {
        map.remove(key);
        return IdleAction::None;
    };
    if h.running || h.cut_off.is_some() || h.unflushed_pause.is_some() || !has_idle_work(h) {
        if !h.running && !has_idle_work(h) {
            h.dispatch_idle = false;
        }
        map.remove(key);
        return IdleAction::None;
    }
    if only_if_marked && !map.contains_key(key) && !h.dispatch_idle {
        return IdleAction::None;
    }
    if h.teardown.is_active() {
        if h.teardown == TearDown::Closing {
            park_waiting_dispatch(map, key, h, lookup);
        } else {
            map.remove(key);
        }
        return IdleAction::None;
    }
    if !cur_writable && (h.loaded || h.held) && !h.autonomous_busy && h.permissions.is_empty() {
        (h.loaded, h.held, h.close_after_turn) = (false, false, false);
    }
    let has_pending_switch = h.pending_model.is_some() || h.pending_effort.is_some();
    let autonomous_or_perm_blocks = (h.autonomous_busy || !h.permissions.is_empty())
        && (!h.loaded || !cur_writable || !has_pending_switch);
    let notify_ready = notify_override.unwrap_or_else(|| crate::acp::NOTIFY.get().is_some());
    if autonomous_or_perm_blocks
        || has_explicit_idle_switch(h)
        || h.loading > 0
        || h.cancelling > 0
        || is_cleanup_blocked(&account)
        || !notify_ready
    {
        park_waiting_dispatch(map, key, h, lookup);
        return IdleAction::None;
    }
    let worker_id = next_worker_id();
    let (cancel_gen, queue_gen) = (h.cancel_gen, h.queue_gen);
    if h.loaded && cur_writable {
        let ag = cur_ag.expect("cur_writable implies cur_ag is Some");
        let turn = crate::acp::options::begin_switch_worker(h);
        map.insert(
            key.to_string(),
            IdleDispatch {
                account,
                cancel_gen,
                queue_gen,
                phase: DispatchPhase::Running { worker_id, in_flight: true, turn: Some(turn.clone()) },
                carried_by_handover: false,
                lookup: None,
            },
        );
        return IdleAction::Loaded { ag, key: key.to_string(), id: h.id.clone(), turn };
    }
    let existing_lookup = map.get_mut(key).and_then(|d| d.lookup.take());
    let chosen_lookup = existing_lookup.or_else(|| lookup.take());
    h.dispatch_idle = true;
    map.insert(
        key.to_string(),
        IdleDispatch {
            account: account.clone(),
            cancel_gen,
            queue_gen,
            phase: DispatchPhase::Running { worker_id, in_flight: false, turn: None },
            carried_by_handover: false,
            lookup: None,
        },
    );
    IdleAction::Cold(LaunchSpec {
        key: key.to_string(),
        account,
        cancel_gen,
        queue_gen,
        worker_id,
        lookup: chosen_lookup,
        notify_ready_override: notify_override,
    })
}

pub(in crate::acp) fn execute_idle_action(action: IdleAction) {
    match action {
        IdleAction::Loaded { ag, key, id, turn } => {
            let lease = ag.lease();
            drop(ag);
            std::thread::spawn(move || {
                crate::acp::options::run_switch_worker_loop(lease, &key, &id, turn, None);
            });
        }
        IdleAction::Cold(spec) => spawn_cold_worker(spec),
        IdleAction::None => {}
    }
}

/// Evaluates and dispatches (or parks) idle work for `key` under `TURN_SYNC` -> `state()` ->
/// `IDLE_DISPATCHES`, returning whether a loaded or cold worker was launched.
pub(in crate::acp) fn dispatch_idle_session(key: &str, notify_override: Option<bool>, lookup: Option<queue::AccountLookup>) -> bool {
    let action = {
        let _sync = remember::lock_turn_sync();
        let mut st = state();
        let mut map = idle_dispatches().lock().unwrap_or_else(|e| e.into_inner());
        evaluate_idle_dispatch_locked(&mut st, &mut map, key, notify_override, lookup, false, false)
    };
    let launched = !matches!(action, IdleAction::None);
    execute_idle_action(action);
    launched
}

pub(in crate::acp) fn is_idle_dispatch_carried(key: &str) -> bool {
    idle_dispatches()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(key)
        .is_some_and(|d| d.carried_by_handover)
}

#[cfg(test)]
pub(super) fn set_idle_dispatch_lookup(key: &str, lookup: queue::AccountLookup) {
    if let Some(d) = idle_dispatches().lock().unwrap_or_else(|e| e.into_inner()).get_mut(key) {
        d.lookup = Some(lookup);
    }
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

/// Whether a non-running verified-cut session carries pending switch state (`pending_model`,
/// `pending_effort`, or `after_prompt_switch`) that `hosted.json` cannot persist and therefore
/// must travel across `exec` in `HandedRecoveredQueue`.
pub(super) fn has_cut_switches(h: &Hosted) -> bool {
    !h.running
        && h.cut_off.is_some()
        && h.unflushed_pause.is_none()
        && (h.pending_model.is_some() || h.pending_effort.is_some() || h.after_prompt_switch.is_some())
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

/// Records queued work held back at turn completion when `cleanup_blocked` prevented dispatch
/// under `state()`, registering it in the single `IdleDispatch` phase machine (`WaitingClose`
/// if `claim_close` just started a `session/close`, `WaitingCleanup` while cleanup is still
/// pending, `WaitingInit` before `acp::init`, or `Running` if cleanup already settled in the
/// meantime so the caller launches it immediately after dropping locks).
pub(in crate::acp) fn defer_blocked_turn_followup(st: &mut crate::acp::State, key: &str, cleanup_blocked: bool) -> IdleAction {
    if !cleanup_blocked || st.sessions.get(key).is_none_or(|h| h.cancelling > 0) {
        return IdleAction::None;
    }
    let mut map = idle_dispatches().lock().unwrap_or_else(|e| e.into_inner());
    evaluate_idle_dispatch_locked(st, &mut map, key, None, None, false, false)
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
/// back while a verifiable `ChildTree` cleanup was pending in the background orphan reaper or an
/// autonomous turn was active, once unblocked.
pub(in crate::acp) fn resume_unblocked_idle_dispatches(account: &str) {
    for action in advance_matching_idle_dispatches(|a| a == account, None, None) {
        execute_idle_action(action);
    }
}

#[cfg(test)]
pub(super) fn resume_unblocked_idle_dispatches_with(account: &str, notify_ready: bool) -> usize {
    let actions = advance_matching_idle_dispatches(|a| a == account, (!notify_ready).then_some(false), None);
    let n = actions.len();
    for action in actions {
        execute_idle_action(action);
    }
    n
}

/// Handles a pickup failure in `send_or_carry_on` that occurred because a server handover started
/// or already captured this idle dispatch: when handover has not captured it yet, restores the
/// unwritten `starting_prompt` and `inherited_switch` back into idle state with `dispatch_idle`
/// set so `hand_over_with` captures them intact; when already captured, clears the old turn cleanly
/// without returning or dropping the carried prompt. Returns `true` if handled.
pub(in crate::acp) fn abort_pickup_for_handover(key: &str, account: &str, turn: &Claim) -> bool {
    let captured = is_idle_dispatch_carried(key);
    let in_progress = !captured && super::is_handing_over_account(account);
    if !captured && !in_progress {
        return false;
    }
    let _sync = remember::lock_turn_sync();
    if captured {
        clear_active_idle_dispatch_for_turn(key, turn);
    }
    let mut st = state();
    if let Some(h) = st.sessions.get_mut(key).filter(|h| h.turn.as_ref().is_some_and(|t| t.is(turn))) {
        h.set_phase(Phase::Idle);
        (h.turn, h.prompt_id, h.inherited_applying) = (None, None, false);
        if in_progress {
            if h.starting_prompt.as_ref().is_some_and(|s| s.in_flight) {
                if h.pending_model.is_none() {
                    h.pending_model = h.inherited_switch.0.take();
                }
                if h.pending_effort.is_none() {
                    h.pending_effort = h.inherited_switch.1.take();
                }
                h.inherited_switch = (None, None);
            } else {
                queue::dispose_unwritten_prompt_locked(key, h, queue::UnwrittenDisposition::RestoreOnly);
            }
            h.dispatch_idle = true;
        } else {
            (h.starting_prompt, h.inherited_switch, h.succeeded_switch, h.after_prompt_switch) = (None, (None, None), (None, None), None);
        }
    }
    true
}

/// Captures a session's explicit phase, active turn claim, and autonomous flag atomically under
/// `state()` so detach, persistence, and handover recovery agree on one record.
pub(super) struct DetachClaim {
    key: String,
    turn: Option<Claim>,
    was_autonomous: bool,
    phase: Phase,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum DetachDisposition {
    Preserve,
    FallbackToPreDetach,
    Suppress,
}

struct DetachOutcome {
    key: String,
    mark: Option<(i64, TurnMark)>,
    queue_changed: bool,
    disposition: DetachDisposition,
}

fn has_out_of_turn_permission(h: &Hosted) -> bool {
    h.permissions.iter().any(|p| super::super::permissions::is_out_of_turn(h, p.asked_at))
}

fn claim_detach(key: String, h: &mut Hosted) -> DetachClaim {
    DetachClaim {
        key,
        turn: h.turn.take(),
        was_autonomous: h.autonomous_busy || has_out_of_turn_permission(h),
        phase: h.phase(),
    }
}

/// Claims adapter and session detach records under `state()` before aborting a skipped adapter
/// during handover so waking RPC waiters cannot mutate or drain state ahead of detach.
pub(super) fn claim_for_handover_abort(account: &str, link: &rpc::Link) -> Option<Vec<DetachClaim>> {
    let mut st = state();
    if !current(&st, account, link) {
        return None;
    }
    st.agents.remove(account);
    Some(
        st.sessions
            .iter_mut()
            .filter(|(_, h)| h.account == account && (h.loaded || h.held || !h.permissions.is_empty() || h.autonomous_busy))
            .map(|(k, h)| claim_detach(k.clone(), h))
            .collect(),
    )
}

/// Completes detaching `claimed` sessions after a skipped adapter aborts during handover,
/// persisting turn/queue changes and returning each session's `DetachDisposition` so
/// `collect_final_recovered` applies one consistent recovery rule across live, cached, and
/// pre-detach snapshots.
pub(super) fn finish_handover_abort(claimed: Vec<DetachClaim>, verified: bool, preserve_cut_queue: bool) -> HashMap<String, DetachDisposition> {
    let mut dispositions = HashMap::new();
    let detached: Vec<_> = {
        let mut st = state();
        claimed
            .into_iter()
            .filter_map(|c| st.sessions.get_mut(&c.key).map(|h| let_go_session_with_turn(h, c, verified, preserve_cut_queue)))
            .map(|o| {
                dispositions.insert(o.key.clone(), o.disposition);
                (o.key, o.mark, o.queue_changed)
            })
            .collect()
    };
    remember::persist_let_go(detached);
    notify(Change::Board);
    dispositions
}

/// Forgets the account's process and stops its sessions, returning `(key, turn_mark, queue_changed)`.
pub(in crate::acp) fn let_go(st: &mut State, account: &str) -> Vec<(String, Option<(i64, TurnMark)>, bool)> {
    let verified = st.agents.get(account).is_none_or(|a| a.client.workers_verified());
    st.agents.remove(account);
    st.sessions
        .iter_mut()
        .filter(|(_, h)| h.account == account && (h.loaded || h.held || !h.permissions.is_empty() || h.autonomous_busy))
        .map(|(k, h)| {
            let c = claim_detach(k.clone(), h);
            let o = let_go_session_with_turn(h, c, verified, false);
            (o.key, o.mark, o.queue_changed)
        })
        .collect()
}

fn detach_running_turn(h: &mut Hosted, turn: Claim, waiting: bool, verified: bool, preserve: bool, now: i64) -> (bool, Option<(i64, TurnMark)>, bool, bool) {
    if turn.stop() {
        if let Some(cut) = h.recovering_cut.take() {
            (h.cut_off, h.cut_off_shown, h.claimed_cut, h.claimed_cut_turn, h.carry_on_aborted) = (Some(cut), None, None, None, true);
        }
        return (true, None, false, false);
    }
    if !waiting && !turn.is_cancelled() && !turn.is_settled() {
        if verified {
            h.recovering_cut = None;
            (h.cut_off, h.cut_off_shown, h.not_cut_off, h.claimed_cut, h.claimed_cut_turn) = (Some(h.since), None, None, None, None);
            return (false, preserve.then_some((h.since, TurnMark::Active)), preserve, false);
        }
        let (bid, bat) = super::apply_recovery_block(h, now);
        return (false, Some((bid, TurnMark::Paused(bat))), false, true);
    }
    let mark = turn.is_settled().then_some((h.since, TurnMark::Done));
    h.recovering_cut = None;
    if verified && preserve && !waiting && !turn.is_cancelled() && turn.is_settled_ok() {
        return (false, mark, true, true);
    }
    h.not_cut_off = Some(h.not_cut_off.map_or(now, |was| was.max(now)));
    (false, mark, false, false)
}

fn detach_queue_disposition(key: &str, h: &mut Hosted, stopped_before_send: bool, keep_work: bool) -> bool {
    if stopped_before_send {
        let disp = if keep_work { queue::UnwrittenDisposition::RestoreOnly } else { queue::UnwrittenDisposition::ReturnAll };
        return queue::dispose_unwritten_prompt_locked(key, h, disp).0;
    }
    if h.starting_prompt.as_ref().is_some_and(|sp| sp.claim.is_none()) {
        h.starting_prompt = None;
    }
    if keep_work {
        !h.queue.is_empty() || !h.priority_next.is_empty()
    } else {
        queue::return_waiting(h, queue::unread::Ended::Failed).0
    }
}

fn let_go_session_with_turn(h: &mut Hosted, claim: DetachClaim, verified: bool, preserve_cut_queue: bool) -> DetachOutcome {
    let was_autonomous = claim.was_autonomous || h.autonomous_busy || has_out_of_turn_permission(h);
    let phase = if claim.phase == Phase::Idle { h.phase() } else { claim.phase };
    (h.loaded, h.held, h.close_after_turn, h.autonomous_busy, h.background_waiting, h.autonomous_at) = (false, false, false, false, false, 0);
    let waiting = !h.permissions.is_empty();
    let (mut stopped_before_send, mut mark, mut keep_cut_queue) = (false, None, false);
    let mut queue_changed = h.unflushed_queue | remember::has_unflushed_queue(&claim.key) | steer::flush_steer_recovery(h);
    let timed_out_steer_id = match phase {
        Phase::PromptTurn | Phase::PostTurnSwitch => {
            let (now, mut suppress_err) = (now_ms(), false);
            if let Some(turn) = claim.turn {
                clear_active_idle_dispatch_for_turn(&claim.key, &turn);
                (stopped_before_send, mark, keep_cut_queue, suppress_err) = detach_running_turn(h, turn, waiting, verified, preserve_cut_queue, now);
            }
            if !verified && was_autonomous && !matches!(mark, Some((_, TurnMark::Paused(_)))) {
                let (bid, bat) = super::apply_recovery_block(h, now);
                mark = Some((bid, TurnMark::Paused(bat)));
                (keep_cut_queue, suppress_err) = (false, true);
            }
            let timed_out = h.superseded.take().and_then(|s| s.timed_out_steer_id());
            h.set_phase(Phase::Idle);
            (h.prompt_id, h.since) = (None, now);
            if !suppress_err {
                h.error = Some("Its agent stopped.".into());
            }
            timed_out
        }
        Phase::SwitchWorker | Phase::Idle => {
            if phase == Phase::SwitchWorker {
                if let Some(t) = claim.turn {
                    clear_active_idle_dispatch_for_turn(&claim.key, &t);
                    t.stop();
                }
                h.set_phase(Phase::Idle);
                h.prompt_id = None;
            }
            let not_blocked = h.unflushed_pause.is_none() && (h.cut_off.is_some() || h.not_cut_off.is_none());
            if !verified && (h.cut_off.is_some() || was_autonomous) {
                let (bid, bat) = super::apply_recovery_block(h, now_ms());
                mark = Some((bid, TurnMark::Paused(bat)));
            } else if verified && preserve_cut_queue && !waiting && not_blocked {
                keep_cut_queue = true;
            }
            h.superseded.take().and_then(|s| s.timed_out_steer_id())
        }
    };
    h.permissions.clear();
    h.permission_owners.clear();
    h.sync_prompt_blocked();
    let keep_work = keep_cut_queue || (!h.running && !was_autonomous && !waiting && h.cut_off.is_none() && h.unflushed_pause.is_none() && has_waiting_idle_dispatch(&claim.key));
    let disposition = if keep_work {
        DetachDisposition::Preserve
    } else if waiting || h.unflushed_pause.is_some() || h.cut_off.is_some() || h.not_cut_off.is_some() || was_autonomous {
        DetachDisposition::Suppress
    } else {
        DetachDisposition::FallbackToPreDetach
    };
    queue_changed |= detach_queue_disposition(&claim.key, h, stopped_before_send, keep_work);
    if phase != Phase::PromptTurn && disposition == DetachDisposition::Suppress {
        if let Some(sc) = h.steering.take_if(|s| !s.written && !s.superseded) {
            queue::unread::note(h, [&sc.msg], queue::unread::Ended::Failed);
            queue::return_from(&mut h.returned, vec![sc.msg]);
            merge_returned(&mut h.returned, sc.deferred_returned);
            h.queue_gen = h.queue_gen.wrapping_add(1);
            queue_changed = true;
        }
    }
    if let Some(steer_id) = timed_out_steer_id {
        queue_changed |= steer::flush_matching_steering(h, steer_id.as_deref(), None);
    }
    let (inh_m, inh_e) = std::mem::take(&mut h.inherited_switch);
    (h.inherited_applying, h.idle_switch_target) = (false, (None, None));
    if keep_work {
        (h.pending_model, h.pending_effort) = (h.pending_model.take().or(inh_m), h.pending_effort.take().or(inh_e));
        if keep_cut_queue && h.cut_off.is_none() && has_idle_work(h) {
            h.dispatch_idle = true;
        }
    } else {
        h.dispatch_idle = false;
        (h.pending_model, h.pending_effort, h.succeeded_switch, h.after_prompt_switch, h.turn_switch_err) = (None, None, (None, None), None, None);
    }
    DetachOutcome { key: claim.key, mark, queue_changed, disposition }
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
                    && h.permissions.is_empty()
                    && ((!h.running && h.cut_off.is_none() && h.unflushed_pause.is_none() && has_idle_work(h)) || has_uncommitted_pickup(h))
            })
            .map(|(k, _)| k.clone())
            .collect()
    };
    idle_keys.into_iter().filter_map(|key| remember::snapshot_live_idle_dispatch_locked(sync, &key)).collect()
}

fn live_is_suppressed(h: &Hosted) -> bool {
    !h.permissions.is_empty()
        || h.autonomous_busy
        || h.unflushed_pause.is_some()
        || (h.cut_off.is_none() && h.not_cut_off.is_some())
}

fn live_has_recoverable_work(h: &Hosted, skipped_accounts: &HashSet<String>, active_idle_cg: Option<u64>) -> bool {
    ((!h.running && h.cut_off.is_none() && has_idle_work(h))
        && (h.dispatch_idle || skipped_accounts.contains(&h.account) || active_idle_cg.is_some_and(|cg| h.cancel_gen == cg)))
        || (!h.running && h.cut_off.is_none() && h.turn_switch_err.is_some())
        || super::has_uncommitted_pickup(h)
        || has_cut_switches(h)
}

fn scrub_suppressed(q: &mut HandedRecoveredQueue) -> bool {
    let mut drained = std::mem::take(&mut q.priority_next);
    drained.append(&mut q.queue);
    // Another agent's message is noted for its sender, told by the next build (serve.rs
    // `hand_over`).
    queue::unread::return_from_key(&q.key, &mut q.returned, drained, queue::unread::Ended::Restarted);
    q.priority_next_ids.clear();
    q.dispatch_idle_priority = false;
    (q.pending_model, q.pending_effort, q.pending_switch_order, q.after_prompt_model_id, q.after_prompt_effort_id) = (None, None, (0, 0), None, None);
    (q.after_prompt_model, q.after_prompt_effort, q.after_prompt_order, q.fallback_model, q.fallback_effort, q.turn_switch_err) = (None, None, (0, 0), None, None, None);
    q.queue_dirty || !q.returned.is_empty() || q.pending_turn_mark.is_some() || q.clear_turn_began.is_some()
}

enum RecoveryChoice {
    Live { key: String, dirty: bool },
    PreDetach(HandedRecoveredQueue),
    Cached(HandedRecoveredQueue),
    Suppressed(HandedRecoveredQueue),
}

/// Builds `recovered` by resolving ONE authoritative source per session key from its carried
/// `DetachDisposition` across live state, `UNFLUSHED_QUEUES`, and `pre_detach_idle`, keeping
/// `queue_dirty` independent of whether runnable work survives suppression.
pub(super) fn collect_final_recovered(
    sync: &remember::SyncGuard,
    pick: &impl Fn(&str) -> bool,
    handed_live: &HashSet<String>,
    skipped_accounts: &HashSet<String>,
    pre_detach_idle: Vec<HandedRecoveredQueue>,
    dispositions: &HashMap<String, DetachDisposition>,
) -> Vec<HandedRecoveredQueue> {
    let mut cached: HashMap<String, HandedRecoveredQueue> = remember::snapshot_unflushed_queues(pick)
        .into_iter()
        .filter(|q| !handed_live.contains(&q.key))
        .map(|q| (q.key.clone(), q))
        .collect();
    let mut pre_detach: HashMap<String, HandedRecoveredQueue> = pre_detach_idle
        .into_iter()
        .filter(|q| !handed_live.contains(&q.key))
        .map(|q| (q.key.clone(), q))
        .collect();
    let active_idle: HashMap<String, u64> = mark_active_idle_for_handover(pick, handed_live).into_iter().collect();
    let choices: Vec<RecoveryChoice> = {
        let st = state();
        let mut keys: HashSet<String> = cached.keys().chain(pre_detach.keys()).chain(dispositions.keys()).cloned().collect();
        for (k, h) in &st.sessions {
            if pick(&h.account) && !handed_live.contains(k) {
                keys.insert(k.clone());
            }
        }
        keys.into_iter()
            .filter(|k| !handed_live.contains(k))
            .filter_map(|key| {
                let h = st.sessions.get(&key).filter(|h| pick(&h.account));
                let disp = match dispositions.get(&key).copied() {
                    Some(DetachDisposition::Suppress) => Some(DetachDisposition::Suppress),
                    _ if h.is_some_and(live_is_suppressed) => Some(DetachDisposition::Suppress),
                    other => other,
                };
                let cached_entry = cached.remove(&key);
                let pre_entry = pre_detach.remove(&key);
                let dirty = cached_entry.as_ref().is_some_and(|q| q.queue_dirty);
                match disp {
                    Some(DetachDisposition::Suppress) => {
                        let mut q = cached_entry.or_else(|| {
                            h.filter(|h| !h.remembered && !h.returned.is_empty()).map(|h| HandedRecoveredQueue {
                                key: key.clone(),
                                account: h.account.clone(),
                                id: h.id.clone(),
                                cwd: h.cwd.clone(),
                                returned: h.returned.clone(),
                                ..Default::default()
                            })
                        })?;
                        scrub_suppressed(&mut q).then_some(RecoveryChoice::Suppressed(q))
                    }
                    Some(DetachDisposition::FallbackToPreDetach) => {
                        if let Some(mut snap) = pre_entry.filter(|_| h.is_none_or(|h| h.cut_off.is_none())) {
                            snap.queue_dirty |= dirty;
                            Some(RecoveryChoice::PreDetach(snap))
                        } else {
                            cached_entry.map(RecoveryChoice::Cached)
                        }
                    }
                    Some(DetachDisposition::Preserve) | None => {
                        if h.is_some_and(|h| live_has_recoverable_work(h, skipped_accounts, active_idle.get(&key).copied())) {
                            Some(RecoveryChoice::Live { key, dirty })
                        } else if disp.is_none() {
                            if let Some(mut snap) = pre_entry.filter(|_| h.is_none_or(|h| h.cut_off.is_none())) {
                                snap.queue_dirty |= dirty;
                                Some(RecoveryChoice::PreDetach(snap))
                            } else {
                                cached_entry.map(RecoveryChoice::Cached)
                            }
                        } else {
                            cached_entry.map(RecoveryChoice::Cached)
                        }
                    }
                }
            })
            .collect()
    };
    let mut recovered = Vec::with_capacity(choices.len());
    for choice in choices {
        match choice {
            RecoveryChoice::Live { key, dirty } => {
                if let Some(mut snap) = remember::snapshot_live_idle_dispatch_locked(sync, &key) {
                    snap.queue_dirty |= dirty;
                    recovered.push(snap);
                }
            }
            RecoveryChoice::PreDetach(snap) | RecoveryChoice::Cached(snap) | RecoveryChoice::Suppressed(snap) => {
                recovered.push(snap);
            }
        }
    }
    recovered
}

/// Runs any idle priority/follow-up dispatches deferred during `serve::start` until `acp::init`
/// installed `NOTIFY`, keeping each entry active until its worker claims the prompt. Registers
/// the background orphan-reaper settlement hook FIRST and then reconciles all waiting or
/// `dispatch_idle`-marked sessions under `TURN_SYNC` -> `state()` -> `IDLE_DISPATCHES`.
pub(in crate::acp) fn flush_deferred_idle_dispatches() {
    crate::procs::set_on_cleanup_settled(on_cleanup_settled);
    for action in advance_matching_idle_dispatches(|_| true, Some(true), None) {
        execute_idle_action(action);
    }
}

type SharedLookup = Arc<dyn Fn(&str, &str) -> anyhow::Result<crate::config::AccountCfg> + Send + Sync>;

fn advance_matching_idle_dispatches(
    pick: impl Fn(&str) -> bool,
    notify_override: Option<bool>,
    override_lookup: Option<SharedLookup>,
) -> Vec<IdleAction> {
    let _sync = remember::lock_turn_sync();
    let mut st = state();
    let mut map = idle_dispatches().lock().unwrap_or_else(|e| e.into_inner());
    let mut keys: Vec<String> = map
        .iter()
        .filter(|(_, d)| !d.carried_by_handover && pick(&d.account))
        .map(|(k, _)| k.clone())
        .collect();
    for (k, h) in &st.sessions {
        if pick(&h.account) && h.dispatch_idle && !map.contains_key(k) {
            keys.push(k.clone());
        }
    }
    let mut actions = Vec::new();
    for key in keys {
        let lookup = override_lookup.as_ref().map(|f| {
            let f = f.clone();
            Box::new(move |k: &str, a: &str| f(k, a)) as queue::AccountLookup
        });
        let action = evaluate_idle_dispatch_locked(&mut st, &mut map, &key, notify_override, lookup, true, false);
        if !matches!(action, IdleAction::None) {
            actions.push(action);
        }
    }
    actions
}

#[cfg(test)]
pub(in crate::acp) fn flush_deferred_idle_dispatches_with(
    pick: impl Fn(&str) -> bool,
    lookup: impl Fn(&str, &str) -> anyhow::Result<crate::config::AccountCfg> + Send + Sync + 'static,
) -> usize {
    let actions = advance_matching_idle_dispatches(pick, Some(true), Some(Arc::new(lookup)));
    let n = actions.len();
    for action in actions {
        execute_idle_action(action);
    }
    n
}

#[cfg(test)]
pub(in crate::acp) fn pending_idle_dispatch_keys(pick: impl Fn(&str) -> bool) -> Vec<String> {
    let st = state();
    let map = idle_dispatches().lock().unwrap_or_else(|e| e.into_inner());
    map.iter()
        .filter(|(k, d)| {
            matches!(d.phase, DispatchPhase::Waiting)
                && !d.carried_by_handover
                && pick(&d.account)
                && !is_cleanup_blocked(&d.account)
                && st
                    .sessions
                    .get(*k)
                    .is_some_and(|h| !h.teardown.is_active() && !h.autonomous_busy && h.permissions.is_empty() && !has_explicit_idle_switch(h))
        })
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

/// Resolves a live `AfterPromptSwitch` against the surviving `(pnext, queue)` prompts: keeps each
/// slot whose bound prompt still exists, and promotes any orphaned slot (whose bound prompt was
/// removed) into `pending_model` / `pending_effort` so the switch applies before the next
/// surviving prompt identically across `take_over_recovered_queues` and failed reattachment.
pub(super) fn resolve_after_prompt_switch(
    pnext: &[HeldPrompt],
    queue: &[HeldPrompt],
    after: Option<AfterPromptSwitch>,
    pending_model: &mut Option<OrderedSwitch>,
    pending_effort: &mut Option<OrderedSwitch>,
) -> Option<AfterPromptSwitch> {
    crate::acp::options::resolve_after_prompt_slots(
        after,
        |id| pnext.iter().any(|m| m.id == id) || queue.iter().any(|m| m.id == id),
        pending_model,
        pending_effort,
    )
}

/// Resolves one recovered after-prompt switch slot (`model` or `effort`) at the handover wire
/// boundary:
/// - When the snapshot explicitly named a prompt ID (`explicit_id.is_some()`), keep the binding
///   ONLY if that prompt still exists in `priority_next` or `queue`; if the prompt was removed or
///   superseded before handover, promote the switch into `pending_*` so it is never silently
///   rebound to an unrelated queue head.
/// - Released v0.41.0 snapshots omitted prompt IDs (`explicit_id.is_none()`), so bind to the
///   surviving queue head (`priority_next.first().or_else(|| queue.first())`) when present.
fn resolve_after_slot(entry: &Hosted, explicit_id: Option<&str>, value: Option<&str>, seq: u64) -> (Option<BoundSwitch>, Option<OrderedSwitch>) {
    let Some(val) = value else { return (None, None) };
    let exists = |id: &str| entry.priority_next.iter().any(|m| m.id == id) || entry.queue.iter().any(|m| m.id == id);
    let bound = match explicit_id {
        Some(id) => exists(id).then(|| id.to_string()),
        None => entry.priority_next.first().or_else(|| entry.queue.first()).map(|m| m.id.clone()),
    };
    match bound {
        Some(prompt_id) => (Some(BoundSwitch { prompt_id, value: val.to_string(), seq }), None),
        None => (None, Some(OrderedSwitch::new(val, seq))),
    }
}

fn apply_recovered_switches(entry: &mut Hosted, r: &HandedRecoveredQueue) {
    if r.pending_model.is_some() {
        entry.pending_model = OrderedSwitch::from_wire(r.pending_model.clone(), r.pending_switch_order.0);
    }
    if r.pending_effort.is_some() {
        entry.pending_effort = OrderedSwitch::from_wire(r.pending_effort.clone(), r.pending_switch_order.1);
    }
    if r.fallback_model.is_some() {
        entry.succeeded_switch.0 = r.fallback_model.clone();
    }
    if r.fallback_effort.is_some() {
        entry.succeeded_switch.1 = r.fallback_effort.clone();
    }
    let (model_bound, promote_model) = resolve_after_slot(entry, r.after_prompt_model_id.as_deref(), r.after_prompt_model.as_deref(), r.after_prompt_order.0);
    let (effort_bound, promote_effort) = resolve_after_slot(entry, r.after_prompt_effort_id.as_deref(), r.after_prompt_effort.as_deref(), r.after_prompt_order.1);
    if let Some(m) = promote_model {
        entry.pending_model = Some(m);
    }
    if let Some(e) = promote_effort {
        entry.pending_effort = Some(e);
    }
    entry.after_prompt_switch = AfterPromptSwitch::from_slots(model_bound, effort_bound);
    crate::acp::options::ConfigOwner::sync_from_hosted(entry);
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
    let notify_override = (!notify_ready).then_some(false);
    if recovered.is_empty() {
        return 0;
    }
    let sync = remember::lock_turn_sync();
    let mut restored = 0;
    let mut actions: Vec<IdleAction> = Vec::new();
    for r in recovered {
        let mut applied = false;
        let turn_mark = r.pending_turn_mark.or_else(|| r.clear_turn_began.map(|b| (b, TurnMark::Done)));
        let key = r.key.clone();
        let account = r.account.clone();
        let id = r.id.clone();
        let cwd = r.cwd.clone();
        let mut queue = r.queue.clone();
        let priority_next = queue::split_priority_next(r.priority_next.clone(), &r.priority_next_ids, &mut queue);
        let mut should_dispatch = false;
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
                    if r.queue_dirty {
                        entry.returned = r.returned.clone();
                    } else {
                        merge_returned(&mut entry.returned, r.returned.clone());
                    }
                    let mut all_q = priority_next;
                    all_q.extend(queue);
                    queue::unread::return_from_key(&key, &mut entry.returned, all_q, queue::unread::Ended::handed_over(entry.unflushed_pause.is_some()));
                    entry.queue.clear();
                    entry.priority_next.clear();
                    (entry.pending_model, entry.pending_effort, entry.succeeded_switch, entry.after_prompt_switch, entry.turn_switch_err) = (None, None, (None, None), None, None);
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
                    should_dispatch = true;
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
                    kept.queue_dirty = true;
                    if should_dispatch {
                        kept.dispatch_idle_priority = false;
                    }
                    remember::record_unflushed_queue(kept);
                }
            }
            if should_dispatch {
                let mut st = state();
                let mut map = idle_dispatches().lock().unwrap_or_else(|e| e.into_inner());
                let action = evaluate_idle_dispatch_locked(&mut st, &mut map, &key, notify_override, None, false, true);
                if !matches!(action, IdleAction::None) {
                    actions.push(action);
                }
            }
        }
    }
    drop(sync);
    if restored > 0 {
        notify(Change::Board);
    }
    for action in actions {
        execute_idle_action(action);
    }
    restored
}

/// Resumes any idle dispatch parked for `key` once `finish_close` clears `TearDown::Closing`.
pub(in crate::acp) fn on_close_finished(key: &str) {
    let (action, deferred_close) = {
        let _sync = remember::lock_turn_sync();
        let mut st = state();
        let mut map = idle_dispatches().lock().unwrap_or_else(|e| e.into_inner());
        let action = evaluate_idle_dispatch_locked(&mut st, &mut map, key, None, None, true, false);
        let close = if matches!(action, IdleAction::None) && !map.contains_key(key) {
            crate::acp::release::claim_deferred_close(&mut st, key, 0)
        } else {
            None
        };
        (action, close)
    };
    if let Some((ag, id)) = deferred_close {
        let pending = Arc::new(Mutex::new(Some((ag, key.to_string(), id))));
        let pending_w = Arc::clone(&pending);
        crate::throttle::background(
            "codealong-acp-deferred-close",
            move || {
                if let Some((ag, k, id)) = pending_w.lock().unwrap_or_else(|e| e.into_inner()).take() {
                    if let Err(e) = crate::acp::release::finish_close(&ag, &k, &id) {
                        eprintln!("codealong: couldn't close {k} after blocker cleared: {e:#}");
                    }
                }
            },
            move |res| {
                if res.is_none() {
                    if let Some((ag, k, id)) = pending.lock().unwrap_or_else(|e| e.into_inner()).take() {
                        if let Err(e) = crate::acp::release::finish_close(&ag, &k, &id) {
                            eprintln!("codealong: couldn't close {k} after blocker cleared: {e:#}");
                        }
                    }
                }
            },
        );
    } else {
        execute_idle_action(action);
    }
}

fn default_account_lookup(key: &str, acct: &str) -> anyhow::Result<crate::config::AccountCfg> {
    let harness = crate::acp::release::harness_of(key).ok_or_else(|| anyhow::anyhow!("unknown harness for `{key}`"))?;
    let cfg = crate::config::current()?;
    crate::acp::slot::above().accounts_of(&cfg, harness)
        .into_iter()
        .find(|a| a.name == acct)
        .ok_or_else(|| anyhow::anyhow!("account `{acct}` is not configured"))
}

enum ClaimedWork {
    Prompt(HeldPrompt, Vec<HeldPrompt>),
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

#[allow(clippy::too_many_arguments)]
fn claim_cold_work(
    key: &str,
    account: &str,
    expected_cancel_gen: u64,
    expected_queue_gen: u64,
    worker_id: u64,
    notify_ready_override: Option<bool>,
    acct_cfg: &crate::config::AccountCfg,
    mut orig_lookup: Option<queue::AccountLookup>,
) -> (Option<ClaimedWork>, bool, Option<queue::AccountLookup>) {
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
        return (None, false, None);
    }
    // Re-check preconditions under `state()` so a close, cleanup block, or missing `NOTIFY`
    // parks this record cleanly without caching a stale `AccountCfg` snapshot (preserving only
    // an explicit test lookup closure when provided, so production retries re-read live config).
    let notify_ready = notify_ready_override.unwrap_or_else(|| crate::acp::NOTIFY.get().is_some());
    let should_park = st.sessions.get(key).is_some_and(|h| {
        h.cut_off.is_none()
            && h.unflushed_pause.is_none()
            && !h.running
            && (h.teardown == TearDown::Closing
                || h.autonomous_busy
                || !h.permissions.is_empty()
                || has_explicit_idle_switch(h)
                || h.loading > 0
                || h.cancelling > 0)
    }) || is_cleanup_blocked(account)
        || !notify_ready;
    if should_park {
        if let Some(d) = map.get_mut(key) {
            d.phase = DispatchPhase::Waiting;
            if d.lookup.is_none() {
                d.lookup = orig_lookup.take();
            }
        }
        return (None, false, None);
    }
    let work = st.sessions.get_mut(key).and_then(|h| {
        if h.running
            || h.autonomous_busy
            || !h.permissions.is_empty()
            || has_explicit_idle_switch(h)
            || h.cancelling > 0
            || h.teardown.is_active()
            || h.cut_off.is_some()
            || h.unflushed_pause.is_some()
            || h.cancel_gen != expected_cancel_gen
        {
            return None;
        }
        if let Some((msg, parts, priority)) = queue::take_next_prompt(h) {
            h.steering = Some(crate::acp::steer::SteerClaim::new(msg.clone(), Vec::new(), Vec::new()).with_priority(priority));
            Some(ClaimedWork::Prompt(msg, parts))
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
                ClaimedWork::Prompt(..) => None,
            };
            d.phase = DispatchPhase::Running { worker_id, in_flight: true, turn };
        }
    } else {
        map.remove(key);
    }
    (work, notify_disabled, orig_lookup)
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
        queue::unread::note(h, [&msg], queue::unread::Ended::Failed);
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
    let LaunchSpec { key, account, cancel_gen: expected_cancel_gen, queue_gen: expected_queue_gen, worker_id, mut lookup, notify_ready_override } = spec;
    let _ = std::thread::Builder::new().name("codealong-acp-idle-priority".into()).spawn(move || {
        let acct_cfg = match match lookup.as_mut() {
            Some(f) => f(&key, &account),
            None => default_account_lookup(&key, &account),
        } {
            Ok(cfg) => cfg,
            Err(e) => {
                handle_lookup_error(&key, &account, expected_cancel_gen, expected_queue_gen, worker_id, e);
                return;
            }
        };
        let (claimed, notify_disabled, retry_lookup) =
            claim_cold_work(&key, &account, expected_cancel_gen, expected_queue_gen, worker_id, notify_ready_override, &acct_cfg, lookup);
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
            ClaimedWork::Prompt(msg, parts) => {
                if let Err(e) = crate::acp::send_held_parts(&acct_cfg, &key, msg.clone(), parts, expected_cancel_gen, None) {
                    handle_cold_prompt_error(&key, &account, expected_cancel_gen, expected_queue_gen, msg, e);
                } else if let Some(f) = retry_lookup {
                    // Restore only the dynamic test lookup closure (never a frozen `AccountCfg`)
                    // if `send_held` reparked into `Waiting`, so cold retries re-read live config.
                    let mut map = idle_dispatches().lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(d) = map.get_mut(&key).filter(|d| matches!(d.phase, DispatchPhase::Waiting) && d.lookup.is_none()) {
                        d.lookup = Some(f);
                    }
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::acp::queue::unread::{dropped_for, from_agent, Ended};
    use crate::acp::queue::QueueAuthor;

    fn agent(from: &str, said: &str) -> HeldPrompt {
        queue::make_as(from_agent(from, said), Some(QueueAuthor::Agent))
    }

    fn sorted(mut d: Vec<(String, Ended)>) -> Vec<(String, Ended)> {
        d.sort_by(|a, b| a.0.cmp(&b.0));
        d
    }

    #[test]
    fn a_suppressed_queue_a_hand_over_drops_tells_its_senders() {
        let yours = queue::make_as("Check the tests.".into(), Some(QueueAuthor::User));
        let mut q = HandedRecoveredQueue { key: "claude:work:recovered-scrub".into(), queue: vec![agent("claude:work:helper", "Approve?"), yours.clone()], ..Default::default() };
        scrub_suppressed(&mut q);
        assert_eq!(q.returned.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![yours.id.as_str()]);
        assert_eq!(dropped_for("claude:work:recovered-scrub"), vec![("claude:work:helper".to_string(), Ended::Restarted)]);
    }

    #[test]
    fn an_adapter_let_go_under_a_turn_tells_the_senders_of_its_unsent_steer_and_queue() {
        let mut h = Hosted { account: "work".into(), id: "recovered-let-go".into(), not_cut_off: Some(1), ..Hosted::default() };
        queue::enqueue(&mut h, from_agent("codex:work:docs", "Docs done."), Some(QueueAuthor::Agent));
        h.steering = Some(steer::SteerClaim::new(agent("claude:work:helper", "Deploy atlas?"), Vec::new(), Vec::new()));
        let claim = DetachClaim { key: "claude:work:recovered-let-go".into(), turn: None, was_autonomous: false, phase: Phase::Idle };
        let out = let_go_session_with_turn(&mut h, claim, true, false);
        assert!(out.disposition == DetachDisposition::Suppress);
        assert_eq!(sorted(dropped_for("recovered-let-go")), vec![("claude:work:helper".to_string(), Ended::Failed), ("codex:work:docs".to_string(), Ended::Failed)]);
    }

    #[test]
    fn a_recovered_prompt_that_couldnt_go_after_a_restart_tells_its_sender() {
        let key = "claude:test-recovered-cold:recovered-cold";
        let msg = agent("claude:work:helper", "Deploy atlas?");
        let steering = Some(steer::SteerClaim::new(msg.clone(), Vec::new(), Vec::new()));
        state().sessions.insert(key.into(), Hosted { account: "test-recovered-cold".into(), id: "recovered-cold".into(), steering, ..Hosted::default() });
        handle_cold_prompt_error(key, "test-recovered-cold", 0, 0, msg, anyhow::anyhow!("its adapter didn't start"));
        state().sessions.remove(key);
        assert_eq!(dropped_for("recovered-cold"), vec![("claude:work:helper".to_string(), Ended::Failed)]);
    }
}
