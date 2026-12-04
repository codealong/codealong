//! Per-`Hosted`-instance config ownership, per-slot write sequence ordering (`SlotSeq`),
//! field-scoped option merging (`merge_options`), confirmed in-flight mode write serialization
//! (`ModeWriteGuard`), and writer-lock gating (`SwitchGate`) for ACP `configOptions`.

use std::ops::Deref;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{current_option, owns_turn};

pub(in crate::acp) fn is_zero(v: &u64) -> bool {
    *v == 0
}

pub(in crate::acp) fn is_zero_pair(v: &(u64, u64)) -> bool {
    v.0 == 0 && v.1 == 0
}

/// A queued or inherited switch value paired with its monotonic selection order
/// (`ConfigOwner::next_id`), kept in one field so moving, clearing, reparking, or handing over
/// a slot can never drop or drift its ordering relative to the other slot.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::acp) struct OrderedSwitch {
    pub(in crate::acp) value: String,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub(in crate::acp) seq: u64,
}

impl OrderedSwitch {
    pub(in crate::acp) fn new(value: impl Into<String>, seq: u64) -> Self {
        Self { value: value.into(), seq }
    }

    pub(in crate::acp) fn from_wire(value: Option<String>, seq: u64) -> Option<Self> {
        value.map(|v| Self { value: v, seq })
    }

    pub(in crate::acp) fn wire_value(slot: &Option<Self>) -> Option<String> {
        slot.as_ref().map(|s| s.value.clone())
    }

    pub(in crate::acp) fn seq_of(slot: &Option<Self>) -> u64 {
        slot.as_ref().map_or(0, |s| s.seq)
    }
}

impl Deref for OrderedSwitch {
    type Target = str;

    fn deref(&self) -> &str {
        &self.value
    }
}

#[cfg(test)]
impl From<&str> for OrderedSwitch {
    fn from(value: &str) -> Self {
        Self::new(value, 0)
    }
}

#[cfg(test)]
impl From<String> for OrderedSwitch {
    fn from(value: String) -> Self {
        Self::new(value, 0)
    }
}

/// Per-option-category write sequence numbers on `Hosted` so field-scoped notifications
/// (`current_mode_update`) and full `configOptions` replies merge cleanly without discarding
/// newer updates in unrelated slots.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::acp) struct SlotSeq {
    pub(super) model: u64,
    pub(super) effort: u64,
    pub(super) mode: u64,
    pub(super) other: u64,
}
impl SlotSeq {
    pub(super) fn max_seq(&self) -> u64 {
        self.model.max(self.effort).max(self.mode).max(self.other)
    }
    fn get(&self, cat: &str) -> u64 {
        match cat {
            "model" => self.model,
            "thought_level" => self.effort,
            "mode" => self.mode,
            _ => self.other,
        }
    }
    fn advance_all(&mut self, incoming: u64) {
        self.model = self.model.max(incoming);
        self.effort = self.effort.max(incoming);
        self.mode = self.mode.max(incoming);
        self.other = self.other.max(incoming);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::acp) enum OptionSlots {
    All,
    ModeOnly,
}

fn option_category(opt: &Value) -> &str {
    opt.get("category").and_then(Value::as_str).unwrap_or("")
}

/// Merges `incoming` config options into `current` using per-slot sequence ordering `seq`,
/// keeping newer categories in `current` when an older full reply arrives after a field-scoped
/// notification (e.g. `current_mode_update`). Returns `(merged, changed)`.
pub(super) fn merge_options(current: &Value, incoming: &Value, seq: &mut SlotSeq, incoming_seq: u64, slots: OptionSlots) -> (Value, bool) {
    let Some(inc_arr) = incoming.as_array() else { return (current.clone(), false) };
    let Some(cur_arr) = current.as_array() else {
        if slots == OptionSlots::All {
            seq.advance_all(incoming_seq);
            return (incoming.clone(), true);
        }
        return (current.clone(), false);
    };
    if slots == OptionSlots::ModeOnly {
        if incoming_seq < seq.mode {
            return (current.clone(), false);
        }
        let Some(inc_mode) = inc_arr.iter().find(|o| option_category(o) == "mode") else {
            return (current.clone(), false);
        };
        seq.mode = incoming_seq;
        let mut out = cur_arr.clone();
        match out.iter().position(|o| option_category(o) == "mode") {
            Some(pos) => out[pos] = inc_mode.clone(),
            None => out.push(inc_mode.clone()),
        }
        return (Value::Array(out), true);
    }
    let (mut out, mut seen_cats, mut changed) = (Vec::with_capacity(inc_arr.len().max(cur_arr.len())), Vec::with_capacity(inc_arr.len()), false);
    for inc_opt in inc_arr {
        let cat = option_category(inc_opt);
        if !cat.is_empty() {
            seen_cats.push(cat);
        }
        if incoming_seq >= seq.get(cat) {
            out.push(inc_opt.clone());
            changed = true;
        } else if let Some(cur_opt) = cur_arr.iter().find(|o| !cat.is_empty() && option_category(o) == cat) {
            out.push(cur_opt.clone());
        } else {
            out.push(inc_opt.clone());
            changed = true;
        }
    }
    for cur_opt in cur_arr {
        let cat = option_category(cur_opt);
        if !cat.is_empty() && !seen_cats.contains(&cat) && incoming_seq < seq.get(cat) {
            out.push(cur_opt.clone());
        }
    }
    seq.advance_all(incoming_seq);
    (Value::Array(out), changed)
}

pub(in crate::acp) fn merge_into_hosted(h: &mut crate::acp::Hosted, incoming: Value, seq: u64, slots: OptionSlots) -> bool {
    let (merged, changed) = merge_options(&h.options, &incoming, &mut h.applied_seq, seq, slots);
    if changed {
        h.options = merged;
    }
    changed
}

/// Handles `config_option_update` and `current_mode_update` notifications on `h`, advancing
/// `ConfigOwner`'s sequence and merging at field scope for `current_mode_update`.
pub(in crate::acp) fn on_options_notification(h: &mut crate::acp::Hosted, kind: &str, update: &Value) -> bool {
    let (options, slots, bumps_mode) = match kind {
        "config_option_update" => {
            let Some(opts) = update.get("configOptions").cloned() else { return false };
            let bumps = current_option(&opts, "mode") != current_option(&h.options, "mode");
            (opts, OptionSlots::All, bumps)
        }
        "current_mode_update" => {
            let Some(opts) = update.get("currentModeId").and_then(Value::as_str).and_then(|m| crate::acp::with_current(&h.options, "mode", m)) else {
                return false;
            };
            (opts, OptionSlots::ModeOnly, true)
        }
        _ => return false,
    };
    let seq = h.config_owner.0.advance_for_notification(bumps_mode);
    merge_into_hosted(h, options, seq, slots);
    true
}

/// Publishes `load` / `start_mode_for` options onto `h` only if `load_owner` still identifies the
/// live `Hosted` instance and per-slot sequence allows each category.
pub(in crate::acp) fn publish_load_options(
    h: &mut crate::acp::Hosted,
    load_owner: Option<&(Arc<ConfigOwner>, u64)>,
    options: Value,
    asked_model: Option<&str>,
) {
    let Some((owner, seq)) = load_owner else {
        (h.no_model, h.options) = (h.no_model.take().or_else(|| crate::acp::no_model(&options, asked_model)), options);
        return;
    };
    if Arc::ptr_eq(&h.config_owner.0, owner) && owner.is_alive() && merge_into_hosted(h, options, *seq, OptionSlots::All) {
        h.no_model = h.no_model.take().or_else(|| crate::acp::no_model(&h.options, asked_model));
    }
}

/// Per-`Hosted`-instance owner for config-option generations, wire-write ordering, in-flight mode
/// write serialization, and live-instance identity.
#[derive(Debug)]
pub(in crate::acp) struct ConfigOwner {
    alive: AtomicBool,
    next_gen: AtomicU64,
    model_gen: AtomicU64,
    effort_gen: AtomicU64,
    effort_order: AtomicU64,
    mode_gen: AtomicU64,
    mode_inflight: AtomicUsize,
    mode_wait: Mutex<()>,
    mode_idle_cv: Condvar,
    write_seq: AtomicU64,
}
impl Default for ConfigOwner {
    fn default() -> Self {
        Self::new()
    }
}

pub(super) struct ModeWriteGuard {
    owner: Arc<ConfigOwner>,
    active: bool,
}
impl ModeWriteGuard {
    pub(super) fn finish(&mut self) {
        if std::mem::take(&mut self.active) {
            self.owner.finish_mode_write();
        }
    }
}
impl Drop for ModeWriteGuard {
    fn drop(&mut self) {
        self.finish();
    }
}

impl ConfigOwner {
    pub(in crate::acp) fn new() -> Self {
        Self {
            alive: AtomicBool::new(true),
            next_gen: AtomicU64::new(0),
            model_gen: AtomicU64::new(0),
            effort_gen: AtomicU64::new(0),
            effort_order: AtomicU64::new(0),
            mode_gen: AtomicU64::new(0),
            mode_inflight: AtomicUsize::new(0),
            mode_wait: Mutex::new(()),
            mode_idle_cv: Condvar::new(),
            write_seq: AtomicU64::new(0),
        }
    }
    pub(in crate::acp) fn invalidate(&self) {
        self.alive.store(false, Ordering::SeqCst);
        let _g = self.mode_wait.lock().unwrap_or_else(|e| e.into_inner());
        self.mode_idle_cv.notify_all();
    }
    pub(in crate::acp) fn is_alive(&self) -> bool {
        self.alive.load(Ordering::SeqCst)
    }
    pub(super) fn next_id(&self) -> u64 {
        self.next_gen.fetch_add(1, Ordering::SeqCst) + 1
    }
    pub(in crate::acp) fn advance_past(&self, seq: u64) {
        if seq > 0 {
            self.next_gen.fetch_max(seq, Ordering::SeqCst);
        }
    }
    pub(in crate::acp) fn sync_from_hosted(h: &crate::acp::Hosted) {
        let mut max_seq = OrderedSwitch::seq_of(&h.pending_model)
            .max(OrderedSwitch::seq_of(&h.pending_effort))
            .max(OrderedSwitch::seq_of(&h.inherited_switch.0))
            .max(OrderedSwitch::seq_of(&h.inherited_switch.1));
        if let Some(a) = &h.after_prompt_switch {
            if let Some(b) = &a.model_bound {
                max_seq = max_seq.max(b.seq);
            }
            if let Some(b) = &a.effort_bound {
                max_seq = max_seq.max(b.seq);
            }
        }
        h.config_owner.0.advance_past(max_seq);
    }
    pub(in crate::acp) fn mode_gen(&self) -> u64 {
        self.mode_gen.load(Ordering::SeqCst)
    }
    pub(in crate::acp) fn mode_inflight(&self) -> usize {
        self.mode_inflight.load(Ordering::SeqCst)
    }
    pub(in crate::acp) fn bump_mode_gen(&self) -> u64 {
        let g = self.next_id();
        self.mode_gen.store(g, Ordering::SeqCst);
        g
    }
    pub(super) fn begin_mode_write(self: &Arc<Self>) -> ModeWriteGuard {
        let _g = self.mode_wait.lock().unwrap_or_else(|e| e.into_inner());
        self.mode_inflight.fetch_add(1, Ordering::SeqCst);
        self.bump_mode_gen();
        ModeWriteGuard { owner: Arc::clone(self), active: true }
    }
    fn finish_mode_write(&self) {
        let _g = self.mode_wait.lock().unwrap_or_else(|e| e.into_inner());
        self.bump_mode_gen();
        self.mode_inflight.fetch_sub(1, Ordering::SeqCst);
        self.mode_idle_cv.notify_all();
    }
    pub(in crate::acp) fn wait_mode_idle(&self, timeout: Duration) -> bool {
        if !self.is_alive() {
            return false;
        }
        if self.mode_inflight() == 0 {
            return true;
        }
        let deadline = Instant::now() + timeout;
        let mut g = self.mode_wait.lock().unwrap_or_else(|e| e.into_inner());
        while self.is_alive() && self.mode_inflight() > 0 {
            let Some(left) = deadline.checked_duration_since(Instant::now()) else { return false };
            let (next_g, res) = self.mode_idle_cv.wait_timeout(g, left).unwrap_or_else(|e| e.into_inner());
            g = next_g;
            if res.timed_out() {
                break;
            }
        }
        self.is_alive() && self.mode_inflight() == 0
    }
    pub(in crate::acp) fn advance_for_notification(&self, bumps_mode: bool) -> u64 {
        if bumps_mode {
            self.bump_mode_gen();
        }
        self.next_write_seq()
    }
    pub(in crate::acp) fn reserve(&self, is_model: bool, also_effort: bool) -> u64 {
        let g = self.next_id();
        if is_model {
            self.model_gen.store(g, Ordering::SeqCst);
            if also_effort {
                self.effort_order.fetch_max(g, Ordering::SeqCst);
                self.effort_gen.store(g, Ordering::SeqCst);
            }
        } else {
            self.effort_order.fetch_max(g, Ordering::SeqCst);
            self.effort_gen.store(g, Ordering::SeqCst);
        }
        g
    }
    pub(super) fn promote_deferred(&self, is_model: bool, also_effort: bool, order: u64) -> u64 {
        let g = self.next_id();
        if is_model {
            self.model_gen.store(g, Ordering::SeqCst);
            if also_effort && self.try_advance_effort_order(order) {
                self.effort_gen.store(g, Ordering::SeqCst);
            }
        } else {
            self.effort_order.fetch_max(order, Ordering::SeqCst);
            self.effort_gen.store(g, Ordering::SeqCst);
        }
        g
    }
    fn try_advance_effort_order(&self, order: u64) -> bool {
        let mut cur = self.effort_order.load(Ordering::SeqCst);
        while cur < order {
            match self.effort_order.compare_exchange_weak(cur, order, Ordering::SeqCst, Ordering::SeqCst) {
                Ok(_) => return true,
                Err(a) => cur = a,
            }
        }
        cur == order
    }
    pub(in crate::acp) fn is_current(&self, is_model: bool, gen: u64) -> bool {
        (if is_model { &self.model_gen } else { &self.effort_gen }).load(Ordering::SeqCst) == gen
    }
    fn is_current_compound_level(&self, gen: u64, order: u64) -> bool {
        self.model_gen.load(Ordering::SeqCst) == gen && self.effort_order.load(Ordering::SeqCst) <= order
    }
    fn claim_compound_level(&self, gen: u64, order: u64) -> bool {
        self.model_gen.load(Ordering::SeqCst) == gen && self.try_advance_effort_order(order) && self.model_gen.load(Ordering::SeqCst) == gen
    }
    fn mode_stable(&self, snap_mode_gen: u64) -> bool {
        self.mode_inflight() == 0 && self.mode_gen() == snap_mode_gen
    }
    pub(in crate::acp) fn next_write_seq(&self) -> u64 {
        self.write_seq.fetch_add(1, Ordering::SeqCst) + 1
    }
}

/// Owns a `Hosted` session's `ConfigOwner` lifetime: dropping `Hosted` (via `release`, removal,
/// or handover replacement) automatically invalidates `alive = false`.
#[derive(Debug)]
pub(in crate::acp) struct ConfigOwnerGuard(pub(in crate::acp) Arc<ConfigOwner>);

impl Default for ConfigOwnerGuard {
    fn default() -> Self {
        Self(Arc::new(ConfigOwner::new()))
    }
}

/// Cloned `Hosted` snapshots receive a fresh inert owner so dropping a snapshot never invalidates
/// the live hosted session's `ConfigOwner`.
impl Clone for ConfigOwnerGuard {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl Drop for ConfigOwnerGuard {
    fn drop(&mut self) {
        self.0.invalidate();
    }
}

#[derive(Clone, Copy)]
pub(in crate::acp) enum SwitchSlotKind {
    Model,
    Effort,
    CompoundLevel,
    ModeRefresh,
}

pub(in crate::acp) enum SwitchGate<'a> {
    None,
    Turn(&'a crate::acp::Claim, &'a ConfigOwner, u64),
    Adopt { owner: &'a ConfigOwner, turn: Option<&'a crate::acp::Claim>, snap_mode_gen: u64 },
    Mode(&'a ConfigOwner),
    StartupMode { owner: &'a ConfigOwner, snap_mode_gen: u64 },
    Idle { owner: &'a ConfigOwner, gen: u64, order: u64, snap_mode_gen: u64 },
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum GateOutcome {
    Allow(u64),
    ModeStale,
    Lost,
}

impl SwitchGate<'_> {
    pub(super) fn owner(&self) -> Option<&ConfigOwner> {
        match self {
            Self::None => None,
            Self::Turn(_, owner, _)
            | Self::Adopt { owner, .. }
            | Self::Mode(owner)
            | Self::StartupMode { owner, .. }
            | Self::Idle { owner, .. } => Some(owner),
        }
    }
    fn eval(&self, precheck_key: Option<&str>, slot: SwitchSlotKind, commit: bool) -> GateOutcome {
        let check_mode = |owner: &ConfigOwner, snap: u64, bump: bool| {
            if !owner.mode_stable(snap) {
                return GateOutcome::ModeStale;
            }
            if commit && bump {
                owner.bump_mode_gen();
            }
            GateOutcome::Allow(if commit { owner.next_write_seq() } else { 0 })
        };
        match self {
            Self::None => GateOutcome::Allow(0),
            Self::Turn(t, owner, snap) => {
                let alive = owner.is_alive() && precheck_key.map_or_else(|| !t.stopped(), |k| owns_turn(k, t));
                if !alive {
                    return GateOutcome::Lost;
                }
                if matches!(slot, SwitchSlotKind::ModeRefresh) {
                    return check_mode(owner, *snap, false);
                }
                GateOutcome::Allow(if commit { owner.next_write_seq() } else { 0 })
            }
            Self::Adopt { owner, turn, snap_mode_gen } => {
                if !owner.is_alive() || turn.is_some_and(|t| t.stopped()) {
                    return GateOutcome::Lost;
                }
                if matches!(slot, SwitchSlotKind::ModeRefresh) {
                    return check_mode(owner, *snap_mode_gen, false);
                }
                GateOutcome::Allow(if commit { owner.next_write_seq() } else { 0 })
            }
            Self::Mode(owner) => if owner.is_alive() { GateOutcome::Allow(if commit { owner.next_write_seq() } else { 0 }) } else { GateOutcome::Lost },
            Self::StartupMode { owner, snap_mode_gen } => {
                if !owner.is_alive() {
                    GateOutcome::Lost
                } else {
                    check_mode(owner, *snap_mode_gen, true)
                }
            }
            Self::Idle { owner, gen, order, snap_mode_gen } => {
                if !owner.is_alive() {
                    return GateOutcome::Lost;
                }
                let slot_ok = match slot {
                    SwitchSlotKind::Model | SwitchSlotKind::ModeRefresh => owner.is_current(true, *gen),
                    SwitchSlotKind::Effort => owner.is_current(false, *gen),
                    SwitchSlotKind::CompoundLevel => {
                        if commit {
                            owner.claim_compound_level(*gen, *order)
                        } else {
                            owner.is_current_compound_level(*gen, *order)
                        }
                    }
                };
                if !slot_ok {
                    return GateOutcome::Lost;
                }
                if matches!(slot, SwitchSlotKind::ModeRefresh) {
                    return check_mode(owner, *snap_mode_gen, false);
                }
                GateOutcome::Allow(if commit { owner.next_write_seq() } else { 0 })
            }
        }
    }
    pub(super) fn precheck(&self, key: &str, slot: SwitchSlotKind) -> GateOutcome {
        self.eval(Some(key), slot, false)
    }
    pub(super) fn claim_write_seq(&self, slot: SwitchSlotKind) -> GateOutcome {
        self.eval(None, slot, true)
    }
}
