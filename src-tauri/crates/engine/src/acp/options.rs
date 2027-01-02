//! ACP session `configOptions` (model, effort/`thought_level`, and mode): reading what an agent
//! offers, tuning a session at start or adoption, and switching options live or queued mid-turn.

use std::path::Path;
use std::sync::Arc;

use anyhow::{anyhow, bail, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

mod owner;
pub(in crate::acp) use owner::{
    is_zero, is_zero_pair, merge_into_hosted, on_options_notification, publish_load_options, ConfigOwner, ConfigOwnerGuard, OptionSlots, OrderedSwitch, SlotSeq, SwitchGate, SwitchSlotKind,
};
use owner::GateOutcome;

use super::modelless::{listed_again_for, lists_no_model};
use super::{agent, alive, current, in_app, load, notify, resume_cwd, retire_if_stale, set, state, Agent, AgentLease, Change, Loading, REQUEST_TIMEOUT};
use crate::config::AccountCfg;
use crate::harness::Switch;
use crate::model::{Harness, ModeKind, SessionMode};

/// Asks for `model` and `effort` of session `id`, where the agent's answer about the session
/// (`answer`, which lists its `configOptions`) offers them: Claude Code's aliases (opus,
/// sonnet…) are among its models, and a compound `<model>-<level>` name (Antigravity's
/// `gemini-4-neon-xhigh`) splits across `model` and `thought_level` (`set_model`). The effort
/// levels are the model's, so they're looked up in the options the model's answer lists. Returns
/// the options as the agent lists them after.
pub(super) fn tune(ag: &Agent, id: &str, answer: &Value, model: Option<&str>, effort: Option<&str>) -> Result<Value> {
    let mut options = answer.get("configOptions").cloned().unwrap_or(Value::Null);
    if let Some(m) = model {
        if let Some(next) = set_model(ag, id, options.clone(), m)? {
            options = next;
        }
    }
    if let Some((v, config_id)) = effort.and_then(|v| Some((v, offered_option(&options, "thought_level", v)?))) {
        options = set_config(ag, id, options, &config_id, v)?;
    }
    Ok(options)
}

/// A single model or effort switch bound to a specific prompt ID so it activates only when that
/// prompt actually starts (`commit_prompt_started`), retaining its original selection order `seq`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct BoundSwitch {
    pub(super) prompt_id: String,
    pub(super) value: String,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub(super) seq: u64,
}

impl BoundSwitch {
    pub(super) fn from_ordered(prompt_id: String, sw: OrderedSwitch) -> Self {
        Self { prompt_id, value: sw.value, seq: sw.seq }
    }

    pub(super) fn into_ordered(self) -> OrderedSwitch {
        OrderedSwitch::new(self.value, self.seq)
    }
}

/// After-prompt model/effort switches restored from handover, with independent prompt bindings per
/// slot (`model_bound`, `effort_bound`) so a switch queued during prompt X never collides with a
/// switch bound to a later prompt A.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct AfterPromptSwitch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) model_bound: Option<BoundSwitch>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) effort_bound: Option<BoundSwitch>,
}

impl AfterPromptSwitch {
    pub(super) fn from_slots(model_bound: Option<BoundSwitch>, effort_bound: Option<BoundSwitch>) -> Option<Self> {
        (model_bound.is_some() || effort_bound.is_some()).then_some(Self { model_bound, effort_bound })
    }

    pub(super) fn model_target(&self) -> Option<(&str, &str)> {
        self.model_bound.as_ref().map(|b| (b.prompt_id.as_str(), b.value.as_str()))
    }

    pub(super) fn effort_target(&self) -> Option<(&str, &str)> {
        self.effort_bound.as_ref().map(|b| (b.prompt_id.as_str(), b.value.as_str()))
    }

    pub(super) fn matches_prompt(&self, id: &str) -> bool {
        self.model_target().is_some_and(|(p, _)| p == id) || self.effort_target().is_some_and(|(p, _)| p == id)
    }

    pub(super) fn is_empty(&self) -> bool {
        self.model_bound.is_none() && self.effort_bound.is_none()
    }

    pub(super) fn take_for_prompt(&mut self, id: &str) -> (Option<OrderedSwitch>, Option<OrderedSwitch>) {
        let m = self.model_bound.take_if(|b| b.prompt_id == id).map(BoundSwitch::into_ordered);
        let e = self.effort_bound.take_if(|b| b.prompt_id == id).map(BoundSwitch::into_ordered);
        (m, e)
    }
}

pub(super) enum ConfigApply {
    Applied(Value, u64),
    /// A mode change is in flight or completed after our snapshot while we still own the turn/slot.
    ModeStale,
    Stale,
}

pub(super) enum ModelApply {
    Applied(Value, u64),
    /// Base model write succeeded (`options`, `seq`), then a newer effort switch superseded the
    /// compound `thought_level` write; caller publishes base state and clears `pending_model`.
    PartialBase(Value, u64),
    /// Base model write succeeded (`options`, `seq`), then the compound `thought_level` RPC failed;
    /// caller publishes confirmed base state in sequence before surfacing the error.
    PartialErr(anyhow::Error, Value, u64),
    /// Target model/level was not offered; carries confirmed `(options, seq)` (rollback state if
    /// rollback succeeded, else confirmed base model state if rollback failed).
    NotOffered(Option<(Value, u64)>),
    /// Modelless refresh hit a concurrent/newer mode change while caller still owns the turn/slot.
    ModeStale,
    Stale,
}

fn owns_turn(key: &str, turn: &super::Claim) -> bool {
    !turn.stopped() && state().sessions.get(key).is_some_and(|h| h.turn.as_ref().is_some_and(|t| t.is(turn)))
}

fn is_compound_model(options: &Value, model: &str) -> bool {
    if !options.is_array() || lists_no_model(options) || offered_option(options, "model", model).is_some() {
        return false;
    }
    model.rsplit_once('-').is_some_and(|(base, _)| offered_option(options, "model", base).is_some())
}

pub(super) fn set_model_for(ag: &Agent, key: &str, id: &str, options: Value, model: &str, gate: &SwitchGate<'_>) -> Result<ModelApply> {
    match gate.precheck(key, SwitchSlotKind::Model) {
        GateOutcome::Allow(_) => {}
        GateOutcome::ModeStale => return Ok(ModelApply::ModeStale),
        GateOutcome::Lost => return Ok(ModelApply::Stale),
    }
    let options = match listed_again_for(ag, key, id, options, gate) {
        ConfigApply::Applied(v, _) => v,
        ConfigApply::ModeStale => return Ok(ModelApply::ModeStale),
        ConfigApply::Stale => return Ok(ModelApply::Stale),
    };
    if let Some(config_id) = offered_option(&options, "model", model) {
        return Ok(match set_config_for(ag, key, id, options, &config_id, model, gate, SwitchSlotKind::Model)? {
            ConfigApply::Applied(v, seq) => ModelApply::Applied(v, seq),
            ConfigApply::ModeStale => ModelApply::ModeStale,
            ConfigApply::Stale => ModelApply::Stale,
        });
    }
    let Some((base, level)) = model.rsplit_once('-') else { return Ok(ModelApply::NotOffered(None)) };
    let Some(config_id) = offered_option(&options, "model", base) else { return Ok(ModelApply::NotOffered(None)) };
    let prev = current_option(&options, "model");
    let changed = prev.as_deref() != Some(base);
    let (mut next, mut base_seq) = if changed {
        match set_config_for(ag, key, id, options, &config_id, base, gate, SwitchSlotKind::Model)? {
            ConfigApply::Applied(v, seq) => (v, seq),
            ConfigApply::ModeStale => return Ok(ModelApply::ModeStale),
            ConfigApply::Stale => return Ok(ModelApply::Stale),
        }
    } else {
        (options, 0)
    };
    if let Some(owner) = gate.owner() {
        (next, base_seq) = latest_options(key, owner, next, base_seq);
    }
    if let Some(level_id) = offered_option(&next, "thought_level", level) {
        return match set_config_for(ag, key, id, next.clone(), &level_id, level, gate, SwitchSlotKind::CompoundLevel) {
            Ok(ConfigApply::Applied(v, seq)) => Ok(ModelApply::Applied(v, base_seq.max(seq))),
            Ok(ConfigApply::Stale | ConfigApply::ModeStale) => Ok(if changed { ModelApply::PartialBase(next, base_seq) } else { ModelApply::Stale }),
            Err(e) => {
                if changed {
                    Ok(ModelApply::PartialErr(e, next, base_seq))
                } else {
                    Err(e)
                }
            }
        };
    }
    let mut confirmed = None;
    if changed {
        if let Some(was) = prev.as_deref() {
            if let Ok(ConfigApply::Applied(restored, seq)) = set_config_for(ag, key, id, next.clone(), &config_id, was, gate, SwitchSlotKind::Model) {
                confirmed = Some((restored, base_seq.max(seq)));
            }
        }
        if confirmed.is_none() {
            confirmed = Some((next, base_seq));
        }
    }
    Ok(ModelApply::NotOffered(confirmed))
}

/// Sets session `id`'s model to `model`, returning the updated options or None when the agent
/// doesn't offer it. Where the agent splits a compound `<model>-<level>` name across `model` and
/// `thought_level` (as `agy acp` does for `gemini-4-neon-xhigh`), both are set in turn; if the
/// target model doesn't take that level, the previous model is restored before returning None.
pub(super) fn set_model(ag: &Agent, id: &str, options: Value, model: &str) -> Result<Option<Value>> {
    match set_model_for(ag, "", id, options, model, &SwitchGate::None)? {
        ModelApply::Applied(v, _) | ModelApply::PartialBase(v, _) => Ok(Some(v)),
        ModelApply::PartialErr(e, _, _) => Err(e),
        ModelApply::NotOffered(_) | ModelApply::Stale | ModelApply::ModeStale => Ok(None),
    }
}

pub(super) fn set_config_for(
    ag: &Agent,
    key: &str,
    id: &str,
    options: Value,
    config_id: &str,
    value: &str,
    gate: &SwitchGate<'_>,
    slot: SwitchSlotKind,
) -> Result<ConfigApply> {
    let params = json!({ "sessionId": id, "configId": config_id, "value": value });
    let (got, stamped) = match gate {
        SwitchGate::None => (ag.request("session/set_config_option", params, Some(REQUEST_TIMEOUT))?, 0),
        SwitchGate::Turn(..) | SwitchGate::Adopt { .. } | SwitchGate::Mode(_) | SwitchGate::StartupMode { .. } | SwitchGate::Idle { .. } => {
            match gate.precheck(key, slot) {
                GateOutcome::Allow(_) => {}
                GateOutcome::ModeStale => return Ok(ConfigApply::ModeStale),
                GateOutcome::Lost => return Ok(ConfigApply::Stale),
            }
            let mut outcome = GateOutcome::Lost;
            let res = ag.request_if("session/set_config_option", params, Some(REQUEST_TIMEOUT), || {
                outcome = gate.claim_write_seq(slot);
                matches!(outcome, GateOutcome::Allow(_))
            });
            match res {
                Some(r) => {
                    let GateOutcome::Allow(seq) = outcome else { unreachable!() };
                    (r?, seq)
                }
                None => {
                    return Ok(match outcome {
                        GateOutcome::ModeStale => ConfigApply::ModeStale,
                        _ => ConfigApply::Stale,
                    });
                }
            }
        }
    };
    Ok(ConfigApply::Applied(got.get("configOptions").cloned().unwrap_or(options), stamped))
}

/// Sets session `id`'s config option `config_id` to `value`. Returns its options as the agent
/// lists them after, or as they were (`options`) when its answer doesn't list them.
pub(super) fn set_config(ag: &Agent, id: &str, options: Value, config_id: &str, value: &str) -> Result<Value> {
    match set_config_for(ag, "", id, options, config_id, value, &SwitchGate::None, SwitchSlotKind::Effort)? {
        ConfigApply::Applied(v, _) => Ok(v),
        ConfigApply::Stale | ConfigApply::ModeStale => unreachable!("ungated set_config cannot be stale"),
    }
}

/// Runs `set_model_for`, retrying against confirmed options whenever a concurrent/newer mode
/// switch invalidates a modelless refresh while the caller still owns its turn/slot.
#[allow(clippy::too_many_arguments)]
fn set_model_with_mode_retry<'a>(
    ag: &Agent,
    key: &str,
    id: &str,
    mut options: Value,
    model: &str,
    owner: &'a ConfigOwner,
    mut snap_mode_gen: u64,
    mut make_gate: impl FnMut(u64) -> SwitchGate<'a>,
    mut reload: impl FnMut() -> Option<(Value, u64)>,
) -> Result<(ModelApply, Value, u64)> {
    for _ in 0..4 {
        let gate = make_gate(snap_mode_gen);
        match set_model_for(ag, key, id, options.clone(), model, &gate)? {
            ModelApply::ModeStale => {
                if !owner.wait_mode_idle(REQUEST_TIMEOUT) {
                    return Ok((ModelApply::Stale, options, snap_mode_gen));
                }
                let Some((fresh_opts, fresh_gen)) = reload() else {
                    return Ok((ModelApply::Stale, options, snap_mode_gen));
                };
                options = fresh_opts;
                snap_mode_gen = fresh_gen;
            }
            other => return Ok((other, options, snap_mode_gen)),
        }
    }
    Ok((ModelApply::Stale, options, snap_mode_gen))
}

fn reload_snapshot(key: &str, owner: &Arc<ConfigOwner>, extra: impl FnOnce(&super::Hosted) -> bool) -> Option<(Value, u64)> {
    state()
        .sessions
        .get(key)
        .filter(|h| Arc::ptr_eq(&h.config_owner.0, owner) && owner.is_alive() && extra(h))
        .map(|h| (h.options.clone(), h.config_owner.0.mode_gen()))
}

/// Tunes an adopted session's optional `model`/`effort` through its `ConfigOwner` sequence so
/// adoption never overwrites a newer `config_option_update` / `current_mode_update` notification.
pub(super) fn tune_adopted(ag: &Agent, key: &str, id: &str, meta: Option<(Arc<ConfigOwner>, u64)>, turn: Option<&super::Claim>, model: Option<&str>, effort: Option<&str>) -> Result<()> {
    if model.is_none() && effort.is_none() { return Ok(()); }
    let Some((owner, _)) = meta else { return Ok(()) };
    let Some((mut options, mut snap_mode_gen)) = reload_snapshot(key, &owner, |_| true) else { return Ok(()) };
    let mut last_seq = 0u64;
    if let Some(m) = model {
        let (applied, opts_after, gen_after) = set_model_with_mode_retry(
            ag, key, id, options, m, &owner, snap_mode_gen,
            |mg| SwitchGate::Adopt { owner: &owner, turn, snap_mode_gen: mg },
            || reload_snapshot(key, &owner, |_| turn.is_none_or(|t| !t.stopped())),
        )?;
        (options, snap_mode_gen) = (opts_after, gen_after);
        match applied {
            ModelApply::Applied(v, seq) | ModelApply::PartialBase(v, seq) => { options = v; last_seq = last_seq.max(seq); }
            ModelApply::PartialErr(e, confirmed, seq) => { publish_config_options(key, &owner, confirmed, seq, true); return Err(e); }
            ModelApply::NotOffered(Some((confirmed, seq))) => { options = confirmed; last_seq = last_seq.max(seq); }
            ModelApply::NotOffered(None) | ModelApply::Stale | ModelApply::ModeStale => {}
        }
    }
    if let Some((v, config_id)) = effort.and_then(|v| Some((v, offered_option(&options, "thought_level", v)?))) {
        let gate = SwitchGate::Adopt { owner: &owner, turn, snap_mode_gen };
        if let ConfigApply::Applied(next, seq) = set_config_for(ag, key, id, options.clone(), &config_id, v, &gate, SwitchSlotKind::Effort)? {
            options = next;
            last_seq = last_seq.max(seq);
        }
    }
    if last_seq > 0 {
        set(key, |h| {
            if Arc::ptr_eq(&h.config_owner.0, &owner) && owner.is_alive() && merge_into_hosted(h, options, last_seq, OptionSlots::All) {
                h.no_model = super::no_model(&h.options, model);
            }
        });
    }
    Ok(())
}

/// How a model or effort switch on a hosted session went (`switch`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Switched {
    /// Applied to the agent right away (between turns).
    Now,
    /// Queued while a turn runs; applied as soon as it ends, before any queued prompt.
    Queued,
    /// Already on that model or effort (cancelling any queued switch).
    Unchanged,
    /// Superseded by a newer selection or session release before taking effect.
    Superseded,
}

/// Whether `options` can be switched to `model` directly or by splitting a compound
/// `<model>-<level>` name (as `set_model` does). When `base` differs from the current model,
/// its available `thought_level` values aren't known until `model` switches, so `set_model`
/// verifies the level when applied. Options listing no model can't say (`listed_again`).
pub(super) fn can_set_model(options: &Value, model: &str) -> bool {
    if lists_no_model(options) || offered_option(options, "model", model).is_some() {
        return true;
    }
    let Some((base, level)) = model.rsplit_once('-') else { return false };
    if offered_option(options, "model", base).is_none() {
        return false;
    }
    if current_option(options, "model").as_deref() == Some(base) {
        return offered_option(options, "thought_level", level).is_some();
    }
    true
}

/// The model `options` currently reports, combined with `thought_level` for harnesses without a
/// separate effort picker (like Antigravity's `gemini-4-neon-high`).
pub(super) fn active_model(options: &Value, harness: Harness) -> Option<String> {
    let model = current_option(options, "model")?;
    if !super::slot::above().picks_effort(harness) {
        let effort = current_option(options, "thought_level").filter(|e| e != "default");
        Some(match effort {
            Some(e) if !model.ends_with(&format!("-{e}")) => format!("{model}-{e}"),
            _ => model,
        })
    } else {
        Some(model)
    }
}

struct IdleSwitchGuard<'a> {
    key: &'a str,
    owner: Arc<ConfigOwner>,
    is_model: bool,
    gen: u64,
    recheck_idle: bool,
}

impl Drop for IdleSwitchGuard<'_> {
    fn drop(&mut self) {
        let should_dispatch = {
            let mut st = state();
            st.sessions.get_mut(self.key).is_some_and(|h| {
                if !Arc::ptr_eq(&h.config_owner.0, &self.owner) {
                    return false;
                }
                let slot = if self.is_model { &mut h.idle_switch_target.0 } else { &mut h.idle_switch_target.1 };
                if slot.as_ref().is_some_and(|(g, _)| *g == self.gen) {
                    *slot = None;
                }
                (self.recheck_idle || super::handover::has_waiting_idle_dispatch(self.key))
                    && h.idle_switch_target == (None, None)
                    && h.dispatch_idle
                    && !h.running
                    && h.loading == 0
                    && h.cancelling == 0
                    && !h.teardown.is_active()
                    && super::handover::has_idle_work(h)
            })
        };
        if should_dispatch {
            super::handover::dispatch_idle_session(self.key, None, None);
        }
    }
}

fn queue_switch_locked(h: &mut super::Hosted, account_name: &str, harness: Harness, live_loaded: bool, to: Switch) -> Result<Switched> {
    match to {
        Switch::Model(value) => {
            if live_loaded && h.options.is_array() && !can_set_model(&h.options, value) {
                bail!("{account_name}'s agent doesn't offer {value}.");
            }
            let compound = is_compound_model(&h.options, value);
            let g = h.config_owner.0.reserve(true, compound);
            clear_after_prompt_slot(&mut h.after_prompt_switch, true);
            if compound {
                // Compound `<model>-<level>` sets both model and effort, superseding any older
                // queued effort so `apply_queued_switch` does not overwrite the compound level.
                h.pending_effort = None;
                clear_after_prompt_slot(&mut h.after_prompt_switch, false);
            }
            let idle_differs = h.idle_switch_target.0.as_ref().is_some_and(|(_, cur)| cur != value);
            if live_loaded && active_model(&h.options, harness).as_deref() == Some(value) {
                if idle_differs {
                    h.pending_model = Some(OrderedSwitch::new(value, g));
                    return Ok(Switched::Queued);
                }
                h.pending_model = None;
                return Ok(reconcile_in_flight_slot(&mut h.inherited_switch.0, &mut h.pending_model, h.inherited_applying, value, g));
            }
            if !idle_differs && h.inherited_switch.0.as_deref() == Some(value) {
                h.pending_model = None;
                return Ok(Switched::Unchanged);
            }
            h.pending_model = Some(OrderedSwitch::new(value, g));
            Ok(Switched::Queued)
        }
        Switch::Effort(value) => {
            let has_pending_model = h.pending_model.is_some() || h.inherited_switch.0.is_some() || h.idle_switch_target.0.is_some();
            if live_loaded && h.options.is_array() && !has_pending_model && offered_option(&h.options, "thought_level", value).is_none() {
                bail!("{account_name}'s agent doesn't offer {value}.");
            }
            let g = h.config_owner.0.reserve(false, false);
            clear_after_prompt_slot(&mut h.after_prompt_switch, false);
            let idle_differs = h.idle_switch_target.1.as_ref().is_some_and(|(_, cur)| cur != value);
            if live_loaded && !has_pending_model && current_option(&h.options, "thought_level").as_deref() == Some(value) {
                if idle_differs {
                    h.pending_effort = Some(OrderedSwitch::new(value, g));
                    return Ok(Switched::Queued);
                }
                h.pending_effort = None;
                return Ok(reconcile_in_flight_slot(&mut h.inherited_switch.1, &mut h.pending_effort, h.inherited_applying, value, g));
            }
            if !idle_differs && h.pending_model.is_none() && h.inherited_switch.1.as_deref() == Some(value) {
                h.pending_effort = None;
                return Ok(Switched::Unchanged);
            }
            h.pending_effort = Some(OrderedSwitch::new(value, g));
            Ok(Switched::Queued)
        }
    }
}

fn reconcile_in_flight_slot(
    inherited: &mut Option<OrderedSwitch>,
    pending: &mut Option<OrderedSwitch>,
    applying: bool,
    value: &str,
    seq: u64,
) -> Switched {
    if !inherited.as_deref().is_some_and(|cur| cur != value) {
        return Switched::Unchanged;
    }
    if !applying {
        *inherited = None;
        Switched::Unchanged
    } else {
        *pending = Some(OrderedSwitch::new(value, seq));
        Switched::Queued
    }
}

#[cfg(test)]
static BEFORE_IDLE_SWITCH_WRITE_HOOK: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<(String, u64), Box<dyn FnOnce() + Send>>>> =
    std::sync::OnceLock::new();

#[cfg(test)]
pub(super) fn set_before_idle_switch_write_hook(key: String, gen: u64, hook: Option<Box<dyn FnOnce() + Send>>) {
    let mut map = BEFORE_IDLE_SWITCH_WRITE_HOOK
        .get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    match hook {
        Some(h) => {
            map.insert((key, gen), h);
        }
        None => {
            map.remove(&(key, gen));
        }
    }
}

#[cfg(test)]
fn run_before_idle_switch_write_hook(key: &str, gen: u64) {
    let hook = BEFORE_IDLE_SWITCH_WRITE_HOOK
        .get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&(key.to_string(), gen));
    if let Some(f) = hook {
        f();
    }
}

/// Publishes `options` onto `key` ONLY if `owner` still identifies the live `Hosted` instance
/// and merges per-slot against `h.applied_seq`.
fn publish_config_options(key: &str, owner: &Arc<ConfigOwner>, options: Value, seq: u64, clear_no_model: bool) {
    set(key, |h| {
        if Arc::ptr_eq(&h.config_owner.0, owner) && owner.is_alive() {
            if merge_into_hosted(h, options, seq, OptionSlots::All) && clear_no_model {
                h.no_model = None;
            }
        }
    });
}

enum SwitchPlan {
    Queued(Switched),
    Idle { target_id: u64, reserved_gen: u64, owner: Arc<ConfigOwner> },
}

fn plan_switch(a: &AccountCfg, key: &str, harness: Harness, to: Switch) -> Result<SwitchPlan> {
    let sync = super::remember::lock_turn_sync();
    let plan = {
        let mut st = state();
        let is_alive = alive(&st, &a.name);
        let h = st.sessions.get_mut(key).ok_or_else(|| anyhow!("Codealong doesn't run that session."))?;
        if h.teardown.is_active() {
            bail!("It's being archived.");
        }
        let live_loaded = h.loaded && is_alive;
        let has_recovery = super::handover::has_active_idle_dispatch(key);
        if h.running || h.cancelling > 0 || has_recovery {
            let sw = queue_switch_locked(h, &a.name, harness, live_loaded, to)?;
            super::handover::clear_idle_if_empty_locked(key, h);
            SwitchPlan::Queued(sw)
        } else {
            // Validate against live options BEFORE reserving a slot generation so an invalid
            // request never supersedes a valid in-flight idle switch.
            let (target_id, reserved_gen) = reserve_idle_target_locked(h, &a.name, live_loaded, to)?;
            match to {
                Switch::Model(v) => h.idle_switch_target.0 = Some((target_id, v.to_string())),
                Switch::Effort(v) => h.idle_switch_target.1 = Some((target_id, v.to_string())),
            }
            SwitchPlan::Idle { target_id, reserved_gen, owner: Arc::clone(&h.config_owner.0) }
        }
    };
    if matches!(plan, SwitchPlan::Queued(_)) {
        super::remember::reconcile_unflushed_switches_locked(&sync, key);
    }
    Ok(plan)
}

fn reserve_idle_target_locked(h: &super::Hosted, account_name: &str, live_loaded: bool, to: Switch) -> Result<(u64, u64)> {
    if !(live_loaded && h.options.is_array()) {
        return Ok((h.config_owner.0.next_id(), 0));
    }
    match to {
        Switch::Model(v) => {
            if !can_set_model(&h.options, v) {
                bail!("{account_name}'s agent doesn't offer {v}.");
            }
            let g = h.config_owner.0.reserve(true, is_compound_model(&h.options, v));
            Ok((g, g))
        }
        Switch::Effort(v) => {
            if offered_option(&h.options, "thought_level", v).is_some() {
                let g = h.config_owner.0.reserve(false, false);
                return Ok((g, g));
            }
            let has_pending_model = h.pending_model.is_some() || h.idle_switch_target.0.is_some();
            if !has_pending_model {
                bail!("{account_name}'s agent doesn't offer {v}.");
            }
            // Defer slot reservation until live options reflect the target model so an unavailable
            // effort never supersedes a valid compound model's level write.
            Ok((h.config_owner.0.next_id(), 0))
        }
    }
}

fn resolve_idle_start_gen(
    a: &AccountCfg,
    key: &str,
    to: Switch,
    options: &Value,
    reserved_gen: u64,
    owner: &Arc<ConfigOwner>,
    guard: &mut IdleSwitchGuard<'_>,
) -> Result<Option<u64>> {
    if reserved_gen != 0 {
        return Ok(Some(reserved_gen));
    }
    let valid = match to {
        Switch::Model(v) => !options.is_array() || can_set_model(options, v),
        Switch::Effort(v) => offered_option(options, "thought_level", v).is_some(),
    };
    if !valid {
        bail!("{}'s agent doesn't offer {}.", a.name, to.value());
    }
    let is_model = matches!(to, Switch::Model(_));
    let also_effort = matches!(to, Switch::Model(v) if is_compound_model(options, v));
    let old_tid = guard.gen;
    let promoted = {
        let mut st = state();
        st.sessions.get_mut(key).and_then(|h| {
            if !Arc::ptr_eq(&h.config_owner.0, owner) || !owner.is_alive() {
                return None;
            }
            let slot = if is_model { &mut h.idle_switch_target.0 } else { &mut h.idle_switch_target.1 };
            let (cur_id, _) = slot.as_mut().filter(|(id, _)| *id == old_tid)?;
            let g = owner.promote_deferred(is_model, also_effort, old_tid);
            *cur_id = g;
            Some(g)
        })
    };
    if let Some(g) = promoted {
        guard.gen = g;
    }
    Ok(promoted)
}

#[allow(clippy::too_many_arguments)]
fn execute_idle_rpc(
    ag: &AgentLease,
    a: &AccountCfg,
    key: &str,
    id: &str,
    options: Value,
    to: Switch,
    owner: &Arc<ConfigOwner>,
    start_gen: u64,
    order: u64,
    snap_mode_gen: u64,
) -> Result<(Option<(Value, u64)>, bool)> {
    match to {
        Switch::Model(value) => {
            let (applied, _, _) = set_model_with_mode_retry(
                ag, key, id, options, value, owner, snap_mode_gen,
                |mg| SwitchGate::Idle { owner, gen: start_gen, order, snap_mode_gen: mg },
                || reload_snapshot(key, owner, |_| owner.is_current(true, start_gen)),
            )?;
            match applied {
                ModelApply::Applied(options, seq) => Ok((Some((options, seq)), false)),
                ModelApply::PartialBase(options, seq) => Ok((Some((options, seq)), true)),
                ModelApply::PartialErr(e, confirmed, seq) => {
                    publish_config_options(key, owner, confirmed, seq, true);
                    notify(Change::Board);
                    Err(e)
                }
                ModelApply::Stale | ModelApply::ModeStale => Ok((None, true)),
                ModelApply::NotOffered(confirmed) => {
                    if let Some((opts, seq)) = confirmed {
                        publish_config_options(key, owner, opts, seq, false);
                        notify(Change::Board);
                    }
                    bail!("{}'s agent doesn't offer {value}.", a.name);
                }
            }
        }
        Switch::Effort(value) => {
            let Some(config_id) = offered_option(&options, "thought_level", value) else {
                bail!("{}'s agent doesn't offer {value}.", a.name);
            };
            let gate = SwitchGate::Idle { owner, gen: start_gen, order, snap_mode_gen };
            match set_config_for(ag, key, id, options, &config_id, value, &gate, SwitchSlotKind::Effort)? {
                ConfigApply::Applied(options, seq) => Ok((Some((options, seq)), false)),
                ConfigApply::Stale | ConfigApply::ModeStale => Ok((None, true)),
            }
        }
    }
}

/// Switches a session Codealong runs to a model or an effort level (`send::switch_model`,
/// `switch_effort`). Between turns the agent switches at once; while a turn runs (including
/// while it waits on a permission), the switch is queued on the session and applied as soon as
/// that turn ends, before any queued prompt starts its turn. A session its agent turns out not to
/// hold any more is picked up again and switched then (`lost.rs`).
pub fn switch(a: &AccountCfg, key: &str, to: Switch, fallback: Option<&Path>) -> Result<Switched> {
    super::lost::again(|| switch_once(a, key, to, fallback))
}

fn switch_once(a: &AccountCfg, key: &str, to: Switch, fallback: Option<&Path>) -> Result<Switched> {
    in_app()?;
    let harness = Harness::from_config(&a.harness);
    let is_model = matches!(to, Switch::Model(_));
    let (target_id, reserved_gen, owner) = match plan_switch(a, key, harness, to)? {
        SwitchPlan::Queued(result) => {
            notify(Change::Board);
            return Ok(result);
        }
        SwitchPlan::Idle { target_id, reserved_gen, owner } => (target_id, reserved_gen, owner),
    };
    let mut idle_guard = IdleSwitchGuard { key, owner: Arc::clone(&owner), is_model, gen: target_id, recheck_idle: false };
    let (ag, id, options, snap_mode_gen) = ready_options(a, key, fallback, Some(&owner))?;
    idle_guard.recheck_idle = true;
    if !owner.is_alive() {
        drop(ag);
        retire_if_stale(&a.name);
        return Ok(Switched::Superseded);
    }
    let start_gen = match resolve_idle_start_gen(a, key, to, &options, reserved_gen, &owner, &mut idle_guard) {
        Ok(Some(g)) => g,
        Ok(None) => {
            drop(ag);
            retire_if_stale(&a.name);
            return Ok(Switched::Superseded);
        }
        Err(e) => {
            drop(ag);
            retire_if_stale(&a.name);
            return Err(e);
        }
    };
    #[cfg(test)]
    run_before_idle_switch_write_hook(key, start_gen);
    let rpc_res = execute_idle_rpc(&ag, a, key, &id, options, to, &owner, start_gen, target_id, snap_mode_gen);
    drop(ag);
    retire_if_stale(&a.name);
    let (Some((options, seq)), partial_superseded) = rpc_res? else {
        return Ok(Switched::Superseded);
    };
    let still_current = finish_idle_switch(key, &owner, is_model, start_gen, options, seq);
    notify(Change::Board);
    Ok(if !partial_superseded && still_current && owner.is_alive() { Switched::Now } else { Switched::Superseded })
}

fn finish_idle_switch(key: &str, owner: &Arc<ConfigOwner>, is_model: bool, start_gen: u64, options: Value, seq: u64) -> bool {
    let sync = super::remember::lock_turn_sync();
    let mut current_slot = false;
    set(key, |h| {
        if !Arc::ptr_eq(&h.config_owner.0, owner) || !owner.is_alive() {
            return;
        }
        if merge_into_hosted(h, options, seq, OptionSlots::All) && is_model {
            h.no_model = None;
        }
        if owner.is_current(is_model, start_gen) {
            current_slot = true;
            if is_model {
                h.pending_model = None;
            } else {
                h.pending_effort = None;
            }
            clear_after_prompt_slot(&mut h.after_prompt_switch, is_model);
            super::handover::clear_idle_if_empty_locked(key, h);
        }
    });
    super::remember::reconcile_unflushed_switches_locked(&sync, key);
    current_slot
}

/// Switches a session Codealong runs to another of the modes its agent offers
/// (`send::switch_mode`): its config option in the category `mode`, which claude-agent-acp
/// passes on to its `claude` at once, mid-turn too, as Shift+Tab does in a terminal. Returns the
/// mode it's in now, as its agent says: claude-agent-acp offers Auto to a model that doesn't take
/// it, and puts the session in Accept edits instead. It's picked up in that one from then on
/// (`modes.rs`).
pub fn switch_mode(a: &AccountCfg, key: &str, mode: &str, fallback: Option<&Path>) -> Result<String> {
    let pick = super::modes::Pick::new(key, mode);
    let (owner, confirmed) = super::lost::again(|| set_option(a, key, "mode", mode, fallback))?;
    let options = state()
        .sessions
        .get(key)
        .filter(|h| Arc::ptr_eq(&h.config_owner.0, &owner))
        .map(|h| h.options.clone())
        .ok_or_else(|| anyhow!("Codealong doesn't run that session."))?;
    let mode = current_option(&options, "mode").or_else(|| current_option(&confirmed, "mode")).unwrap_or_else(|| mode.to_string());
    pick.keep(&mode);
    Ok(mode)
}

/// Picks session `key` up in the account's process when needed and returns its leased agent, id,
/// current config options, and mode generation captured under the same `state()` lock.
fn ready_options(a: &AccountCfg, key: &str, fallback: Option<&Path>, owner: Option<&Arc<ConfigOwner>>) -> Result<(AgentLease, String, Value, u64)> {
    in_app()?;
    retire_if_stale(&a.name);
    let initially_loaded = {
        let mut guard = state();
        let st = &mut *guard;
        let is_alive = alive(st, &a.name);
        let h = st.sessions.get_mut(key).ok_or_else(|| anyhow!("Codealong doesn't run that session."))?;
        if owner.is_some_and(|o| !Arc::ptr_eq(&h.config_owner.0, o)) {
            bail!("Codealong doesn't run that session.");
        }
        if h.teardown.is_active() { bail!("It's being archived."); }
        let loaded = h.loaded && is_alive;
        if !loaded { a.ensure_on()?; h.loading += 1; }
        loaded
    };
    let _loading = (!initially_loaded).then(|| Loading::new(key));
    let ag = agent(a)?;
    let checked = (|| -> Result<(String, String, bool)> {
        let mut guard = state();
        let st = &mut *guard;
        let is_current = current(st, &a.name, &ag.client);
        let h = st.sessions.get_mut(key).ok_or_else(|| anyhow!("Codealong doesn't run that session."))?;
        if owner.is_some_and(|o| !Arc::ptr_eq(&h.config_owner.0, o)) {
            bail!("Codealong doesn't run that session.");
        }
        if h.teardown.is_active() { bail!("It's being archived."); }
        let loaded = h.loaded && is_current;
        if !loaded && initially_loaded { a.ensure_on()?; }
        Ok((h.id.clone(), h.cwd.clone(), loaded))
    })();
    let (id, cwd, loaded) = match checked {
        Ok(v) => v,
        Err(e) => {
            drop(ag);
            drop(_loading);
            retire_if_stale(&a.name);
            return Err(e);
        }
    };
    if !loaded {
        if let Err(e) = resume_cwd(&cwd, fallback).and_then(|c| load(&ag, key, &id, &c)) {
            drop(ag);
            drop(_loading);
            retire_if_stale(&a.name);
            return Err(e);
        }
    }
    let Some((options, snap_mode_gen)) = state()
        .sessions
        .get(key)
        .filter(|h| owner.is_none_or(|o| Arc::ptr_eq(&h.config_owner.0, o)))
        .map(|h| (h.options.clone(), h.config_owner.0.mode_gen()))
    else {
        drop(ag);
        drop(_loading);
        retire_if_stale(&a.name);
        bail!("Codealong doesn't run that session.");
    };
    Ok((ag, id, options, snap_mode_gen))
}

/// Sets a session's config option in `category` to `value`, one its agent offers, picking the
/// session up in the account's process first when that's new since. Ordered through the session's
/// `ConfigOwner` write sequence so mode switches never race model/effort replies, and fails if
/// release invalidates the hosted instance before the RPC is confirmed.
fn set_option(a: &AccountCfg, key: &str, category: &str, value: &str, fallback: Option<&Path>) -> Result<(Arc<ConfigOwner>, Value)> {
    let owner = state().sessions.get(key).map(|h| Arc::clone(&h.config_owner.0)).ok_or_else(|| anyhow!("Codealong doesn't run that session."))?;
    let (ag, id, options, _) = ready_options(a, key, fallback, Some(&owner))?;
    let Some(config_id) = offered_option(&options, category, value) else {
        drop(ag);
        retire_if_stale(&a.name);
        bail!("{}'s agent doesn't offer {value}.", a.name);
    };
    let mut mode_guard = (category == "mode").then(|| owner.begin_mode_write());
    let gate = SwitchGate::Mode(&owner);
    let res = set_config_for(&ag, key, &id, options, &config_id, value, &gate, SwitchSlotKind::Effort);
    drop(ag);
    retire_if_stale(&a.name);
    let ConfigApply::Applied(options, seq) = res? else {
        bail!("Codealong doesn't run that session.");
    };
    let still_live = {
        let mut live = false;
        set(key, |h| {
            if Arc::ptr_eq(&h.config_owner.0, &owner) && owner.is_alive() {
                live = true;
                merge_into_hosted(h, options.clone(), seq, OptionSlots::All);
            }
            if let Some(g) = mode_guard.as_mut() {
                g.finish();
            }
        });
        live
    };
    if !still_live {
        bail!("Codealong doesn't run that session.");
    }
    notify(Change::Board);
    Ok((owner, options))
}

/// Keeps each `AfterPromptSwitch` slot whose bound prompt satisfies `exists`, promoting any
/// orphaned slot into `pending_model` / `pending_effort` identically across live queue/steer
/// reconciliation and handover recovery.
pub(super) fn resolve_after_prompt_slots(
    after: Option<AfterPromptSwitch>,
    exists: impl Fn(&str) -> bool,
    pending_model: &mut Option<OrderedSwitch>,
    pending_effort: &mut Option<OrderedSwitch>,
) -> Option<AfterPromptSwitch> {
    let after = after?;
    let model_bound = after.model_bound.and_then(|b| {
        if exists(&b.prompt_id) {
            Some(b)
        } else {
            *pending_model = Some(b.into_ordered());
            None
        }
    });
    let effort_bound = after.effort_bound.and_then(|b| {
        if exists(&b.prompt_id) {
            Some(b)
        } else {
            *pending_effort = Some(b.into_ordered());
            None
        }
    });
    AfterPromptSwitch::from_slots(model_bound, effort_bound)
}

/// Reconciles `h.after_prompt_switch` against the prompts still alive on `h` (`starting_prompt`,
/// non-superseded `steering`, `priority_next`, `queue`): keeps each slot whose bound prompt still
/// exists, and promotes any orphaned slot whose bound prompt was removed/superseded into
/// `h.pending_model` / `h.pending_effort`.
pub(super) fn reconcile_after_prompt_switch(h: &mut super::Hosted) {
    let after = h.after_prompt_switch.take();
    let (mut pm, mut pe) = (h.pending_model.take(), h.pending_effort.take());
    let kept = resolve_after_prompt_slots(
        after,
        |id| {
            h.starting_prompt.as_ref().is_some_and(|sp| sp.msg.id == id)
                || h.steering.as_ref().is_some_and(|sc| !sc.superseded && sc.msg.id == id)
                || super::steer::recovery_has_live_prompt(h, id)
                || h.priority_next.iter().any(|m| m.id == id)
                || h.queue.iter().any(|m| m.id == id)
        },
        &mut pm,
        &mut pe,
    );
    h.pending_model = pm;
    h.pending_effort = pe;
    h.after_prompt_switch = kept;
    ConfigOwner::sync_from_hosted(h);
}

fn clear_after_prompt_slot(slot: &mut Option<AfterPromptSwitch>, is_model: bool) {
    if let Some(a) = slot.as_mut() {
        if is_model {
            a.model_bound = None;
        } else {
            a.effort_bound = None;
        }
        if a.is_empty() {
            *slot = None;
        }
    }
}

/// Clears pre-prompt `inherited_switch` once `session/prompt` commits `TurnMark::Active`, and
/// activates any `after_prompt_switch` slot(s) bound to the committed prompt's ID into
/// `pending_model` / `pending_effort` (leaving any newer live user selection and any other
/// prompt's bound slot intact).
pub(super) fn commit_prompt_started(h: &mut super::Hosted) {
    h.inherited_switch = (None, None);
    h.succeeded_switch = (None, None);
    h.inherited_applying = false;
    let Some(starting_id) = h.starting_prompt.as_ref().map(|sp| sp.msg.id.clone()) else { return };
    if let Some(after) = h.after_prompt_switch.as_mut() {
        let (m, e) = after.take_for_prompt(&starting_id);
        if h.pending_model.is_none() {
            h.pending_model = m;
        }
        if h.pending_effort.is_none() {
            h.pending_effort = e;
        }
        if after.is_empty() {
            h.after_prompt_switch = None;
        }
    }
}

/// Reserves a single-owner switch worker claim without resetting `h.error`, `h.since`,
/// `h.autonomous_busy`, or `h.close_after_turn` from the preceding turn (only promoting a prompt
/// calls `begin(h)`).
pub(super) fn begin_switch_worker(h: &mut super::Hosted) -> super::Claim {
    let turn = super::Claim::default();
    h.set_phase(super::Phase::SwitchWorker);
    h.turn = Some(turn.clone());
    h.prompt_id = None;
    h.dispatch_idle = false;
    turn
}

pub(super) struct PendingSwitch {
    pub(super) model: Option<OrderedSwitch>,
    pub(super) effort: Option<OrderedSwitch>,
    pub(super) prev_inherited: (Option<String>, Option<String>),
    pub(super) options: Value,
}

/// Atomically claims pending model/effort switches for `turn` into `h.inherited_switch` with
/// `h.inherited_applying = true` so `options::switch` and the board overlay see the in-flight
/// target while RPCs run.
pub(super) fn take_pending_switch(key: &str, turn: &super::Claim) -> Option<PendingSwitch> {
    let mut st = state();
    let h = st.sessions.get_mut(key).filter(|h| h.turn.as_ref().is_some_and(|t| t.is(turn)))?;
    if h.pending_model.is_none() && h.pending_effort.is_none() {
        return None;
    }
    let prev_inherited = (OrderedSwitch::wire_value(&h.inherited_switch.0), OrderedSwitch::wire_value(&h.inherited_switch.1));
    let model = h.pending_model.take();
    let effort = h.pending_effort.take();
    if let Some(m) = model.as_ref() {
        h.inherited_switch.0 = Some(m.clone());
    }
    if let Some(e) = effort.as_ref() {
        h.inherited_switch.1 = Some(e.clone());
    }
    h.inherited_applying = true;
    Some(PendingSwitch { model, effort, prev_inherited, options: h.options.clone() })
}

#[allow(clippy::too_many_arguments)]
fn commit_model_result(
    key: &str,
    owner: &Arc<ConfigOwner>,
    turn: &super::Claim,
    options: Value,
    seq: u64,
    model_ok: bool,
    resolved: Option<&str>,
    has_explicit_effort: bool,
    err: Option<String>,
) -> Option<(Value, u64, Option<String>)> {
    let mut st = state();
    let h = st
        .sessions
        .get_mut(key)
        .filter(|h| Arc::ptr_eq(&h.config_owner.0, owner) && owner.is_alive() && h.turn.as_ref().is_some_and(|t| t.is(turn)))?;
    if seq > 0 {
        merge_into_hosted(h, options, seq, OptionSlots::All);
    }
    if model_ok {
        h.succeeded_switch.0 = resolved.map(str::to_string);
    } else {
        let m_seq = OrderedSwitch::seq_of(&h.inherited_switch.0);
        h.inherited_switch.0 = resolved.map(|v| OrderedSwitch::new(v, m_seq));
        h.succeeded_switch.0 = resolved.map(str::to_string);
    }
    let compound_level = resolved
        .filter(|m| offered_option(&h.options, "model", m).is_none())
        .and_then(|m| m.rsplit_once('-').map(|(_, lvl)| lvl.to_string()));
    if let Some(lvl) = compound_level.as_ref() {
        if has_explicit_effort {
            h.succeeded_switch.1 = Some(lvl.clone());
        } else {
            (h.inherited_switch.1, h.succeeded_switch.1) = (None, None);
        }
    }
    if let Some(se) = err {
        append_err(&mut h.turn_switch_err, se);
    }
    Some((h.options.clone(), h.applied_seq.max_seq(), compound_level))
}

fn latest_options(key: &str, owner: &ConfigOwner, options: Value, last_seq: u64) -> (Value, u64) {
    state()
        .sessions
        .get(key)
        .filter(|h| std::ptr::eq(Arc::as_ptr(&h.config_owner.0), owner) && owner.is_alive() && h.applied_seq.max_seq() > last_seq)
        .map_or((options, last_seq), |h| (h.options.clone(), h.applied_seq.max_seq()))
}

#[allow(clippy::too_many_arguments)]
fn apply_model_with_fallback(
    ag: &Agent,
    key: &str,
    id: &str,
    owner: &Arc<ConfigOwner>,
    turn: &super::Claim,
    snap_mode_gen: &mut u64,
    mut options: Value,
    mut last_seq: u64,
    model: &str,
    fallback_model: Option<&str>,
    failed: &mut Vec<String>,
) -> Option<(Value, u64, bool, Option<String>)> {
    let harness = super::release::harness_of(key).unwrap_or(Harness::Claude);
    match set_model_with_mode_retry(
        ag, key, id, options.clone(), model, owner, *snap_mode_gen,
        |mg| SwitchGate::Turn(turn, owner, mg),
        || reload_snapshot(key, owner, |h| h.turn.as_ref().is_some_and(|t| t.is(turn))),
    ) {
        Ok((ModelApply::Applied(next, seq) | ModelApply::PartialBase(next, seq), _, g)) => {
            *snap_mode_gen = g;
            return Some((next, last_seq.max(seq), true, Some(model.to_string())));
        }
        Ok((ModelApply::PartialErr(e, confirmed, seq), _, g)) => {
            *snap_mode_gen = g;
            options = confirmed;
            last_seq = last_seq.max(seq);
            failed.push(format!("{e:#}"));
        }
        Ok((ModelApply::Stale | ModelApply::ModeStale, _, _)) => return None,
        Ok((ModelApply::NotOffered(rollback), _, g)) => {
            *snap_mode_gen = g;
            if let Some((restored, rb_seq)) = rollback {
                options = restored;
                last_seq = last_seq.max(rb_seq);
            }
            failed.push(format!("its agent doesn't offer {model}"));
        }
        Err(e) => failed.push(format!("{e:#}")),
    }
    (options, last_seq) = latest_options(key, owner, options, last_seq);
    let Some(fb) = fallback_model.filter(|fb| *fb != model) else {
        return Some((options, last_seq, false, None));
    };
    if active_model(&options, harness).as_deref() == Some(fb) {
        return Some((options, last_seq, false, Some(fb.to_string())));
    }
    match set_model_with_mode_retry(
        ag, key, id, options.clone(), fb, owner, *snap_mode_gen,
        |mg| SwitchGate::Turn(turn, owner, mg),
        || reload_snapshot(key, owner, |h| h.turn.as_ref().is_some_and(|t| t.is(turn))),
    ) {
        Ok((ModelApply::Applied(next, seq) | ModelApply::PartialBase(next, seq), _, g)) => {
            *snap_mode_gen = g;
            Some((next, last_seq.max(seq), false, Some(fb.to_string())))
        }
        Ok((ModelApply::PartialErr(e, confirmed, seq), _, g)) => {
            *snap_mode_gen = g;
            options = confirmed;
            last_seq = last_seq.max(seq);
            let cur = active_model(&options, harness).unwrap_or_else(|| "default".into());
            failed.push(format!("fallback {fb} failed ({e:#}); staying on {cur}"));
            Some((options, last_seq, false, None))
        }
        Ok((ModelApply::Stale | ModelApply::ModeStale, _, _)) => None,
        Ok((ModelApply::NotOffered(rollback), _, g)) => {
            *snap_mode_gen = g;
            if let Some((restored, rb_seq)) = rollback {
                options = restored;
                last_seq = last_seq.max(rb_seq);
            }
            let cur = active_model(&options, harness).unwrap_or_else(|| "default".into());
            failed.push(format!("fallback {fb} isn't offered either; staying on {cur}"));
            Some((options, last_seq, false, None))
        }
        Err(e) => {
            let cur = active_model(&options, harness).unwrap_or_else(|| "default".into());
            failed.push(format!("fallback {fb} failed ({e:#}); staying on {cur}"));
            Some((options, last_seq, false, None))
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_effort_with_fallback(
    ag: &Agent,
    key: &str,
    id: &str,
    turn: &super::Claim,
    gate: &SwitchGate<'_>,
    options: Value,
    mut last_seq: u64,
    effort: &str,
    fallback_effort: Option<&str>,
    failed: &mut Vec<String>,
) -> Option<(Value, u64, bool, Option<String>)> {
    if !owns_turn(key, turn) {
        return None;
    }
    if let Some(config_id) = offered_option(&options, "thought_level", effort) {
        match set_config_for(ag, key, id, options.clone(), &config_id, effort, gate, SwitchSlotKind::Effort) {
            Ok(ConfigApply::Applied(next, seq)) => {
                last_seq = last_seq.max(seq);
                return Some((next, last_seq, true, Some(effort.to_string())));
            }
            Ok(ConfigApply::Stale | ConfigApply::ModeStale) => return None,
            Err(e) => failed.push(format!("{e:#}")),
        }
    } else {
        failed.push(format!("its agent doesn't offer {effort} effort"));
    }
    let Some(fb) = fallback_effort.filter(|fb| *fb != effort) else {
        return Some((options, last_seq, false, None));
    };
    if current_option(&options, "thought_level").as_deref() == Some(fb) {
        return Some((options, last_seq, false, Some(fb.to_string())));
    }
    if let Some(config_id) = offered_option(&options, "thought_level", fb) {
        match set_config_for(ag, key, id, options.clone(), &config_id, fb, gate, SwitchSlotKind::Effort) {
            Ok(ConfigApply::Applied(next, seq)) => {
                last_seq = last_seq.max(seq);
                Some((next, last_seq, false, Some(fb.to_string())))
            }
            Ok(ConfigApply::Stale | ConfigApply::ModeStale) => None,
            Err(e) => {
                let cur = current_option(&options, "thought_level").unwrap_or_else(|| "default".into());
                failed.push(format!("fallback {fb} effort failed ({e:#}); staying on {cur}"));
                Some((options, last_seq, false, None))
            }
        }
    } else {
        let cur = current_option(&options, "thought_level").unwrap_or_else(|| "default".into());
        failed.push(format!("fallback {fb} effort isn't offered either; staying on {cur}"));
        Some((options, last_seq, false, None))
    }
}

/// Applies one batch of queued model/effort switches for `key` while `h.running` is still true:
/// resolves and commits model (including fallback, rejection error, compound effort clearing,
/// modelless mode-refresh retry, cold selection ordering, and any newer notification options)
/// BEFORE evaluating effort against the winning options.
pub(super) fn apply_queued_switch(ag: &Agent, key: &str, id: &str, turn: &super::Claim, pending: PendingSwitch) -> (Option<String>, bool, bool) {
    let PendingSwitch { model, mut effort, prev_inherited, options } = pending;
    let model_seq = OrderedSwitch::seq_of(&model);
    let effort_seq = OrderedSwitch::seq_of(&effort);
    let (owner, mut options, mut snap_mode_gen, saved_fallback) = state()
        .sessions
        .get(key)
        .map(|h| (Arc::clone(&h.config_owner.0), h.options.clone(), h.config_owner.0.mode_gen(), h.succeeded_switch.clone()))
        .unwrap_or_else(|| (Arc::default(), options, 0, (None, None)));
    let mut fallback = (saved_fallback.0.or(prev_inherited.0), saved_fallback.1.or(prev_inherited.1));
    let mut model_failed = Vec::new();
    let mut effort_failed = Vec::new();
    let mut model_ok = false;
    let mut model_resolved: Option<String> = None;
    let mut effort_ok = false;
    let mut effort_resolved: Option<String> = None;
    let mut effort_touched = effort.is_some();
    let mut last_seq = 0u64;
    if let Some(m) = model.as_deref() {
        let Some((next_opts, next_seq, ok, resolved)) = apply_model_with_fallback(
            ag,
            key,
            id,
            &owner,
            turn,
            &mut snap_mode_gen,
            options,
            last_seq,
            m,
            fallback.0.as_deref(),
            &mut model_failed,
        ) else {
            return (None, false, false);
        };
        if effort.is_some() && model_seq > effort_seq && is_compound_model(&next_opts, m) {
            effort = None;
            effort_touched = false;
        }
        let model_err = (!model_failed.is_empty()).then(|| format!("Queued switch failed: {}.", model_failed.join("; ")));
        let Some((winning_opts, winning_seq, compound_level)) = commit_model_result(
            key,
            &owner,
            turn,
            next_opts,
            next_seq,
            ok,
            resolved.as_deref(),
            effort.is_some(),
            model_err,
        ) else {
            return (None, false, false);
        };
        if let Some(lvl) = compound_level {
            fallback.1 = Some(lvl);
        }
        (options, last_seq, model_ok, model_resolved) = (winning_opts, winning_seq, ok, resolved);
    }
    let gate = SwitchGate::Turn(turn, &owner, snap_mode_gen);
    if let Some(e) = effort.as_deref() {
        let Some((next_opts, next_seq, ok, resolved)) = apply_effort_with_fallback(
            ag,
            key,
            id,
            turn,
            &gate,
            options,
            last_seq,
            e,
            fallback.1.as_deref(),
            &mut effort_failed,
        ) else {
            return (None, false, false);
        };
        (options, last_seq, effort_ok, effort_resolved) = (next_opts, next_seq, ok, resolved);
    } else if model.is_some() && model_resolved.as_deref().is_none_or(|m| offered_option(&options, "model", m).is_some()) {
        if let Some(prev_e) = fallback.1.as_deref().filter(|pe| current_option(&options, "thought_level").as_deref() != Some(*pe)) {
            effort_touched = true;
            if let Some(config_id) = offered_option(&options, "thought_level", prev_e) {
                match set_config_for(ag, key, id, options.clone(), &config_id, prev_e, &gate, SwitchSlotKind::Effort) {
                    Ok(ConfigApply::Applied(next, seq)) => {
                        options = next;
                        last_seq = last_seq.max(seq);
                        effort_resolved = Some(prev_e.to_string());
                    }
                    Ok(ConfigApply::Stale | ConfigApply::ModeStale) => return (None, false, false),
                    Err(e) => {
                        let cur = current_option(&options, "thought_level").unwrap_or_else(|| "default".into());
                        effort_failed.push(format!("restoring {prev_e} effort failed ({e:#}); staying on {cur}"));
                    }
                }
            } else {
                let cur = current_option(&options, "thought_level").unwrap_or_else(|| "default".into());
                effort_failed.push(format!("previous {prev_e} effort isn't offered after model switch; staying on {cur}"));
            }
        }
    }
    let effort_err = (!effort_failed.is_empty()).then(|| format!("Queued switch failed: {}.", effort_failed.join("; ")));
    let mut all_failed = model_failed;
    all_failed.extend(effort_failed);
    let err = (!all_failed.is_empty()).then(|| format!("Queued switch failed: {}.", all_failed.join("; ")));
    set(key, |h| {
        if !Arc::ptr_eq(&h.config_owner.0, &owner) || !owner.is_alive() || !h.turn.as_ref().is_some_and(|t| t.is(turn)) {
            return;
        }
        if last_seq > 0 {
            merge_into_hosted(h, options, last_seq, OptionSlots::All);
        }
        h.no_model = h.no_model.take().filter(|_| !all_failed.is_empty());
        h.inherited_applying = false;
        if effort_touched {
            if effort_ok {
                h.succeeded_switch.1 = OrderedSwitch::wire_value(&effort);
            } else {
                let e_seq = OrderedSwitch::seq_of(&h.inherited_switch.1);
                h.inherited_switch.1 = effort_resolved.clone().map(|v| OrderedSwitch::new(v, e_seq));
                h.succeeded_switch.1 = effort_resolved;
            }
        }
        if let Some(se) = effort_err {
            append_err(&mut h.turn_switch_err, se);
        }
    });
    (err, model_ok, effort_ok)
}

#[cfg(test)]
static BEFORE_SWITCH_ONLY_AGENT_HOOK: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, Box<dyn FnOnce() + Send>>>> = std::sync::OnceLock::new();

#[cfg(test)]
pub(super) fn set_before_switch_only_agent_hook(key: String, hook: Option<Box<dyn FnOnce() + Send>>) {
    let mut map = BEFORE_SWITCH_ONLY_AGENT_HOOK
        .get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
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

#[cfg(test)]
fn run_before_switch_only_agent_hook(key: &str) {
    let hook = BEFORE_SWITCH_ONLY_AGENT_HOOK
        .get()
        .and_then(|m| m.lock().unwrap_or_else(|e| e.into_inner()).remove(key));
    if let Some(h) = hook {
        h();
    }
}

#[cfg(test)]
static AFTER_INHERITED_SWITCH_HOOK: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, Box<dyn FnOnce() + Send>>>> = std::sync::OnceLock::new();

#[cfg(test)]
pub(super) fn set_after_inherited_switch_hook(key: String, hook: Option<Box<dyn FnOnce() + Send>>) {
    let mut map = AFTER_INHERITED_SWITCH_HOOK
        .get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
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

#[cfg(test)]
fn run_after_inherited_switch_hook(key: &str) {
    let hook = AFTER_INHERITED_SWITCH_HOOK
        .get()
        .and_then(|m| m.lock().unwrap_or_else(|e| e.into_inner()).remove(key));
    if let Some(h) = hook {
        h();
    }
}

#[cfg(test)]
static BEFORE_SWITCH_WORKER_IDLE_HOOK: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, Box<dyn FnOnce() + Send>>>> = std::sync::OnceLock::new();

#[cfg(test)]
pub(super) fn set_before_switch_worker_idle_hook(key: String, hook: Option<Box<dyn FnOnce() + Send>>) {
    let mut map = BEFORE_SWITCH_WORKER_IDLE_HOOK
        .get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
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

#[cfg(test)]
fn run_before_switch_worker_idle_hook(key: &str) {
    let hook = BEFORE_SWITCH_WORKER_IDLE_HOOK
        .get()
        .and_then(|m| m.lock().unwrap_or_else(|e| e.into_inner()).remove(key));
    if let Some(h) = hook {
        h();
    }
}

/// Applies inherited `(model, effort)` switches stored in `Hosted::inherited_switch` right after
/// `load` and before sending `session/prompt`, reconciling any selection queued while cold
/// `h.options` was null, keeping succeeded selections recoverable until `mark_starting_in_flight`,
/// and verifying `turn` ownership before mutating state.
pub(super) fn apply_inherited_before_prompt(ag: &Agent, key: &str, id: &str, turn: &super::Claim) {
    let harness = super::release::harness_of(key).unwrap_or(Harness::Claude);
    let Some(pending) = ({
        let mut st = state();
        st.sessions
            .get_mut(key)
            .filter(|h| h.turn.as_ref().is_some_and(|t| t.is(turn)))
            .and_then(|h| {
                // Reconcile selections queued during cold `session/resume` (while `h.options` was
                // null) against the freshly loaded `configOptions` before sending any RPC.
                if h.pending_model.as_deref().is_some_and(|m| active_model(&h.options, harness).as_deref() == Some(m)) {
                    let sup_eff = h.pending_model.as_deref().is_some_and(|m| is_compound_model(&h.options, m))
                        && OrderedSwitch::seq_of(&h.pending_model) > OrderedSwitch::seq_of(&h.pending_effort);
                    (h.pending_model, h.inherited_switch.0, h.succeeded_switch.0) = (None, None, None);
                    if sup_eff {
                        (h.pending_effort, h.inherited_switch.1, h.succeeded_switch.1) = (None, None, None);
                    }
                }
                let has_model = h.pending_model.is_some() || h.inherited_switch.0.is_some();
                if !has_model && h.pending_effort.as_deref().is_some_and(|e| current_option(&h.options, "thought_level").as_deref() == Some(e)) {
                    (h.pending_effort, h.inherited_switch.1, h.succeeded_switch.1) = (None, None, None);
                }
                if h.inherited_switch.0.is_none() && h.inherited_switch.1.is_none() {
                    return None;
                }
                h.inherited_applying = true;
                Some(PendingSwitch {
                    model: h.inherited_switch.0.clone(),
                    effort: h.inherited_switch.1.clone(),
                    prev_inherited: (None, None),
                    options: h.options.clone(),
                })
            })
    }) else {
        return;
    };
    let _ = apply_queued_switch(ag, key, id, turn, pending);
    #[cfg(test)]
    run_after_inherited_switch_hook(key);
}

pub(super) fn append_err(slot: &mut Option<String>, msg: String) {
    match slot.as_mut() {
        Some(ex) => {
            ex.push(' ');
            ex.push_str(&msg);
        }
        None => *slot = Some(msg),
    }
}

enum SwitchWorkerSettle {
    Continue,
    Carried,
    Lost,
    LostAndAdvance,
    Promote(String, super::Claim),
    Idle(Option<(std::sync::Arc<Agent>, String)>),
}

/// Settles one pass of `run_switch_worker_loop` under `TURN_SYNC` + `state()`: clears handover-
/// carried state, rechecks pending switches, promotes the next queued prompt atomically with
/// `TurnMark::Active` (keeping `inherited_switch`, `turn_switch_err`, and `close_after_turn`), or
/// returns to idle (flushing `turn_switch_err` into `h.error`, preserving prior error/since, and
/// honoring `close_after_turn`).
fn settle_switch_worker_locked(key: &str, turn: &super::Claim, expected_gens: Option<(u64, u64)>) -> SwitchWorkerSettle {
    let sync = super::remember::lock_turn_sync();
    if super::handover::is_idle_dispatch_carried(key) {
        if let Some((cg, qg)) = expected_gens {
            super::handover::clear_active_idle_dispatch_if(key, cg, qg);
        } else {
            super::handover::clear_active_idle_dispatch_for_turn(key, turn);
        }
        let mut st = state();
        if let Some(h) = st.sessions.get_mut(key).filter(|h| h.turn.as_ref().is_some_and(|t| t.is(turn))) {
            h.set_phase(super::Phase::Idle);
            (h.turn, h.prompt_id, h.inherited_switch, h.succeeded_switch, h.inherited_applying, h.turn_switch_err) = (None, None, (None, None), (None, None), false, None);
        }
        return SwitchWorkerSettle::Carried;
    }
    let mut st = state();
    let Some(h) = st.sessions.get_mut(key).filter(|h| h.turn.as_ref().is_some_and(|t| t.is(turn))) else {
        let removed = super::handover::clear_active_idle_dispatch_for_turn(key, turn);
        let recheck = removed
            && st.sessions.get(key).is_some_and(|h| {
                !h.running && h.loading == 0 && h.cancelling == 0 && !h.teardown.is_active() && super::handover::has_idle_work(h)
            });
        drop(st);
        return if recheck { SwitchWorkerSettle::LostAndAdvance } else { SwitchWorkerSettle::Lost };
    };
    if !turn.stopped() && (h.pending_model.is_some() || h.pending_effort.is_some()) {
        return SwitchWorkerSettle::Continue;
    }
    if let Some(text) = (!h.teardown.is_active() && h.cancelling == 0 && !h.autonomous_busy && h.permissions.is_empty() && !turn.stopped())
        .then(|| super::queue::take_next_for(h, None))
        .flatten()
    {
        let carried_err = h.turn_switch_err.take();
        let was_close = h.close_after_turn;
        let next_claim = super::begin(h);
        (h.dispatch_idle, h.turn_switch_err, h.close_after_turn) = (false, carried_err, was_close);
        if let Some(sp) = h.starting_prompt.as_mut() {
            sp.claim = Some(next_claim.clone());
        }
        let next_since = h.since;
        drop(st);
        super::handover::attach_idle_dispatch_turn(key, &next_claim);
        let w = state().sessions.get(key).and_then(|h| super::remember::queue_write_for(key, h, None, None));
        let _ = super::remember::commit_turn_start(&sync, key, w.as_ref(), Some(next_since));
        return SwitchWorkerSettle::Promote(text, next_claim);
    }
    let park_remaining = !turn.stopped() && !h.teardown.is_active() && h.cut_off.is_none() && h.unflushed_pause.is_none() && super::handover::has_idle_work(h);
    h.set_phase(super::Phase::Idle);
    (h.turn, h.prompt_id, h.inherited_switch, h.succeeded_switch, h.inherited_applying, h.dispatch_idle) = (None, None, (None, None), (None, None), false, park_remaining);
    if let Some(se) = h.turn_switch_err.take() {
        append_err(&mut h.error, se);
    }
    if park_remaining {
        super::handover::park_waiting_idle_dispatch_locked(key, h, None);
    }
    let close = super::release::claim_deferred_close(&mut st, key, 0);
    drop(st);
    if !park_remaining {
        super::handover::clear_active_idle_dispatch_for_turn(key, turn);
    }
    SwitchWorkerSettle::Idle(close)
}

/// Shared switch-worker drain loop used by both unloaded switch-only recovery and loaded
/// `flush_queued`: applies pending switches while keeping succeeded targets and errors on `Hosted`
/// until promotion/idle, rechecks pending switches under `TURN_SYNC` + `state()` before releasing
/// or promoting a prompt, commits `TurnMark::Active` atomically on promotion, preserves prior
/// `h.error`/`h.since` when going idle, and honors any deferred `close_after_turn`.
pub(super) fn run_switch_worker_loop(
    ag: AgentLease,
    key: &str,
    id: &str,
    turn: super::Claim,
    expected_gens: Option<(u64, u64)>,
) {
    let account = ag.account.clone();
    let outcome = loop {
        if !turn.stopped() && !super::handover::is_idle_dispatch_carried(key) {
            if let Some(pending) = take_pending_switch(key, &turn) {
                let _ = apply_queued_switch(&ag, key, id, &turn, pending);
                continue;
            }
        }
        #[cfg(test)]
        run_before_switch_worker_idle_hook(key);
        match settle_switch_worker_locked(key, &turn, expected_gens) {
            SwitchWorkerSettle::Continue => continue,
            other => break other,
        }
    };
    match outcome {
        SwitchWorkerSettle::Carried => drop(ag),
        SwitchWorkerSettle::Lost => {
            drop(ag);
            retire_if_stale(&account);
        }
        SwitchWorkerSettle::LostAndAdvance => {
            drop(ag);
            if !super::handover::dispatch_idle_session(key, None, None) {
                retire_if_stale(&account);
            }
        }
        SwitchWorkerSettle::Promote(text, next_claim) => {
            notify(Change::Board);
            super::run_turn_as(ag.into_arc(), key.to_string(), text, None, next_claim);
        }
        SwitchWorkerSettle::Idle(deferred_close) => {
            notify(Change::Board);
            drop(ag);
            if let Some((ag_close, cid)) = deferred_close {
                if let Err(e) = super::release::finish_close(&ag_close, key, &cid) {
                    eprintln!("codealong: couldn't close {key} after switch worker: {e:#}");
                }
            } else {
                retire_if_stale(&account);
            }
        }
        SwitchWorkerSettle::Continue => unreachable!(),
    }
}

/// Loads an unloaded session under single-owner switch-worker claim for a switch-only recovery
/// (no queued prompt), verifies disabled-account and handover boundaries, then runs the shared
/// switch-worker loop to apply options and drain any prompt queued concurrently during pickup.
#[allow(clippy::too_many_arguments)]
pub(super) fn apply_recovered_switch_only(
    a: &AccountCfg,
    key: &str,
    id: &str,
    cwd: &str,
    already_loaded: bool,
    turn: super::Claim,
    expected_cancel_gen: u64,
    expected_queue_gen: u64,
) {
    let mut _loading = (!already_loaded).then(|| Loading::new(key));
    let finish_handover_abort = |captured: bool, in_progress: bool| {
        let _sync = super::remember::lock_turn_sync();
        if captured {
            super::handover::clear_active_idle_dispatch_if(key, expected_cancel_gen, expected_queue_gen);
        }
        let mut st = state();
        if let Some(h) = st.sessions.get_mut(key).filter(|h| h.turn.as_ref().is_some_and(|t| t.is(&turn))) {
            h.set_phase(super::Phase::Idle);
            (h.turn, h.prompt_id, h.inherited_applying) = (None, None, false);
            if in_progress {
                h.dispatch_idle = true;
            }
        }
    };
    if super::handover::is_idle_dispatch_carried(key) {
        finish_handover_abort(true, false);
        if let Some(l) = _loading.as_mut() {
            l.disarm_dispatch();
        }
        drop(_loading);
        return;
    }
    #[cfg(test)]
    run_before_switch_only_agent_hook(key);
    let ag = match (|| -> Result<AgentLease> {
        if super::handover::is_idle_dispatch_carried(key) || super::handover::is_handing_over_account(&a.name) {
            bail!("Codealong is updating its server.");
        }
        let ag = agent(a)?;
        let (loaded, cwd_live) = {
            let mut guard = state();
            let st = &mut *guard;
            let is_current = current(st, &a.name, &ag.client);
            let h = st.sessions.get_mut(key).filter(|h| h.turn.as_ref().is_some_and(|t| t.is(&turn))).ok_or_else(|| anyhow!("Stopped before it was sent."))?;
            if h.teardown.is_active() {
                bail!("It's being archived.");
            }
            let loaded = h.loaded && is_current;
            if !loaded && already_loaded {
                a.ensure_on()?;
            }
            (loaded, h.cwd.clone())
        };
        if !loaded {
            if let Err(e) = resume_cwd(&cwd_live, None).and_then(|c| load(&ag, key, id, &c)) {
                drop(ag);
                return Err(e);
            }
        }
        Ok(ag)
    })() {
        Ok(ag) => ag,
        Err(e) => {
            let captured = super::handover::is_idle_dispatch_carried(key);
            let in_progress = !captured && super::handover::is_handing_over_account(&a.name);
            if captured || in_progress {
                finish_handover_abort(captured, in_progress);
                if let Some(l) = _loading.as_mut() {
                    l.disarm_dispatch();
                }
                drop(_loading);
                return;
            }
            let sync = super::remember::lock_turn_sync();
            super::handover::clear_active_idle_dispatch(key);
            let expected_loading = usize::from(!already_loaded);
            let deferred_close = {
                let mut st = state();
                let mut matched = false;
                if let Some(h) = st.sessions.get_mut(key).filter(|h| h.turn.as_ref().is_some_and(|t| t.is(&turn))) {
                    h.set_phase(super::Phase::Idle);
                    (h.turn, h.prompt_id, h.pending_model, h.pending_effort, h.succeeded_switch, h.dispatch_idle) = (None, None, None, None, (None, None), false);
                    let _ = super::queue::return_on_error(h);
                    let msg = format!("Couldn't apply queued switch after restart: {e:#}");
                    match h.error.as_mut() {
                        Some(ex) => {
                            ex.push(' ');
                            ex.push_str(&msg);
                        }
                        None => h.error = Some(msg),
                    }
                    matched = true;
                }
                matched.then(|| super::release::claim_deferred_close(&mut st, key, expected_loading)).flatten()
            };
            super::remember::note_queue_locked(&sync, key);
            drop(sync);
            drop(_loading);
            notify(Change::Board);
            if let Some((ag_close, cid)) = deferred_close {
                let _ = super::release::finish_close(&ag_close, key, &cid);
            } else {
                retire_if_stale(&a.name);
            }
            return;
        }
    };
    drop(_loading);
    let _ = cwd;
    run_switch_worker_loop(ag, key, id, turn, Some((expected_cancel_gen, expected_queue_gen)));
}

/// Flattens ACP `SessionConfigSelectOption` entries and `SessionConfigSelectGroup` groups
/// (`{ group, name, options: [...] }`, as `codex-acp` >= 2.x emits when custom permission
/// profiles exist) in their listed order.
fn select_options(option: &Value) -> Vec<&Value> {
    let mut out = Vec::new();
    for entry in option.get("options").and_then(Value::as_array).into_iter().flatten() {
        if let Some(grouped) = entry.get("options").and_then(Value::as_array) {
            out.extend(grouped.iter());
        } else {
            out.push(entry);
        }
    }
    out
}

/// The id of a session's config option in `category` (ACP's `model`, `thought_level`) when it
/// offers `value`.
pub(super) fn offered_option(options: &Value, category: &str, value: &str) -> Option<String> {
    let o = options.as_array()?.iter().find(|o| o.get("category").and_then(Value::as_str) == Some(category))?;
    let id = o.get("id")?.as_str()?.to_string();
    select_options(o).into_iter().any(|x| x.get("value").and_then(Value::as_str) == Some(value)).then_some(id)
}

/// The modes a session's agent offers (its config option in the category `mode`), in its order,
/// each named as its harness names it (with `home` when the account's settings qualify a mode,
/// such as Antigravity's `default`), or in the agent's own words where the harness doesn't know
/// it, and with its id for a switch.
pub(super) fn modes_offered(options: &Value, harness: Harness, home: Option<&Path>) -> Vec<SessionMode> {
    let Some(o) = options.as_array().and_then(|os| os.iter().find(|o| o.get("category").and_then(Value::as_str) == Some("mode"))) else { return Vec::new() };
    let said = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let acp = home.and_then(|_| super::slot::above().acp(harness));
    select_options(o).into_iter().filter_map(|v| {
        let id = v.get("value")?.as_str()?;
        let named = home
            .and_then(|p| acp.and_then(|a| a.mode(p, id)))
            .or_else(|| super::slot::above().mode(harness, id))
            .unwrap_or_else(|| SessionMode::new(ModeKind::Other, &said(v, "name"), &said(v, "description")));
        Some(named.with_id(id))
    }).collect()
}

/// A session's config options with the one in `category` set to `value`; None when it has none.
pub(super) fn with_current(options: &Value, category: &str, value: &str) -> Option<Value> {
    let mut options = options.clone();
    let o = options.as_array_mut()?.iter_mut().find(|o| o.get("category").and_then(Value::as_str) == Some(category))?;
    o["currentValue"] = json!(value);
    Some(options)
}

/// Overlays a hosted session's current, in-flight, and queued model, effort, and mode onto `s`
/// for the board (`acp.rs::apply_hosted_overlay`).
///
/// Its agent says the model and effort it's on as soon as they're switched (and a switch queued
/// mid-turn or currently applying shows right away, with newer queued selections taking precedence
/// over in-flight targets); its record says so only once the next turn starts. A harness with no
/// separate effort picker (`efforts` empty, like Antigravity) embeds the thinking level in its
/// model id (`gemini-4-neon-high`), where its ACP server splits them across `model` and
/// `thought_level`. For Claude/Codex, `default` is the account's own level, which only a reply names.
pub(super) fn overlay(h: &super::Hosted, s: &mut crate::model::Session, home: Option<&Path>) {
    if let Some(m) = h.pending_model.as_deref().or(h.inherited_switch.0.as_deref()).map(str::to_string).or_else(|| active_model(&h.options, s.harness)) {
        s.model = Some(m);
    }
    if super::slot::above().picks_effort(s.harness) {
        let effort = h
            .pending_effort
            .as_deref()
            .or(h.inherited_switch.1.as_deref())
            .filter(|e| *e != "default")
            .map(str::to_string)
            .or_else(|| current_option(&h.options, "thought_level").filter(|e| e != "default"));
        if let Some(e) = effort {
            s.effort = Some(e);
        }
    }
    // Only while its agent holds it: what it listed then is kept after, and the session may have run
    // in another mode since, or be picked up in one (`offered.rs`, `modes.rs`).
    s.modes = if h.loaded { modes_offered(&h.options, s.harness, home) } else { Vec::new() };
    if let Some(m) = current_option(&h.options, "mode").and_then(|m| s.modes.iter().find(|o| o.id == m)) {
        s.mode = Some(m.clone());
    }
}

/// The value a session's config option in `category` is set to (`currentValue`).
pub(super) fn current_option(options: &Value, category: &str) -> Option<String> {
    let o = options.as_array()?.iter().find(|o| o.get("category").and_then(Value::as_str) == Some(category))?;
    o.get("currentValue")?.as_str().filter(|v| !v.is_empty()).map(String::from)
}

/// Live ACP `(loaded, mode_option)` state for `key`: distinguishes a loaded worker that reported
/// no `"mode"` option (`Some((true, None))`) from an unloaded remembered session, which has the one
/// it was last switched to (`modes.rs`), and none (`Some((false, None))`) where it never was.
pub fn mode_state(key: &str) -> Option<(bool, Option<String>)> {
    let st = state();
    let h = st.sessions.get(key)?;
    Some((h.loaded, if h.loaded { current_option(&h.options, "mode") } else { st.modes.get(key).map(|p| p.mode.clone()) }))
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{mpsc, Arc};
    use std::time::Duration;

    use super::*;
    use crate::acp::handover::{self, Handed, HandedRecoveredQueue};
    use crate::acp::permissions::Permission;
    use crate::acp::queue::{self, QueueAuthor};
    use crate::acp::remember::{load_remembered_in, remember_in, Remembered};
    use crate::acp::tests::{cleanup_session as cleanup, stand_in, test_account as account, wait_until};
    use crate::acp::{cancel, key_of, send, send_as, take_over, Claim, Hosted, NoModel};
    use crate::store;

    #[test]
    fn second_handover_preserves_before_prompt_and_after_prompt_switch_order() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-handover-before-and-after-switch-order";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");
        let rem = Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned());
        remember_in(&hosted_path, rem).unwrap();

        let auto_msg = queue::make_as(crate::send::by_codealong("Prompt between switches A and B"), Some(QueueAuthor::Codealong));
        let carried = HandedRecoveredQueue {
            key: key.clone(),
            account: acct.into(),
            id: "s1".into(),
            cwd: dir.to_string_lossy().into_owned(),
            queue: vec![auto_msg],
            dispatch_idle_priority: true,
            pending_model: Some("opus".into()),
            pending_effort: Some("high".into()),
            ..Default::default()
        };

        let saw_resume = dir.join("saw_resume");
        let resume_gate = dir.join("resume_gate");
        // Replacement adapter defaults to sonnet/medium on session/resume, matching the explicit
        // after-prompt selection below so cold-resume reconciliation must NOT cancel opus/high.
        let opts_default = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"},{"value":"haiku"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"low"},{"value":"medium"},{"value":"high"}]}]"#;
        let script1 = format!(
            r#"
parent=$$
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/resume"'*)
            : > '{saw}'
            while [ ! -f '{gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts}}}}}"
            ;;
    esac
done
"#,
            saw = saw_resume.display(),
            gate = resume_gate.display(),
            opts = opts_default.replace('"', r#"\""#),
        );
        let ag1 = stand_in(acct, &script1, &dir);
        *ag1.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let cold = load_remembered_in(&hosted_path, 2000)[0].clone().into_hosted(2000);
        state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold });
        let a_cfg = account(acct, "antigravity");
        let a_first = a_cfg.clone();
        assert_eq!(handover::take_over_recovered_queues_with(vec![carried], false), 1);
        assert_eq!(handover::flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_first.clone())), 1);
        wait_until("pickup parked in resume with inherited opus/high", 5, || saw_resume.exists());

        // User queues sonnet/medium (matching the replacement adapter's default!) DURING resume ->
        // expected order after second handover is still opus/high -> prompt -> sonnet/medium.
        assert_eq!(switch(&a_cfg, &key, Switch::Model("sonnet"), None).unwrap(), Switched::Queued);
        assert_eq!(switch(&a_cfg, &key, Switch::Effort("medium"), None).unwrap(), Switched::Queued);

        let (_handed2, recovered2) = handover::hand_over_with(|a| a == acct);
        assert_eq!(recovered2.len(), 1);
        assert_eq!(recovered2[0].pending_model.as_deref(), Some("opus"));
        assert_eq!(recovered2[0].pending_effort.as_deref(), Some("high"));
        assert_eq!(recovered2[0].after_prompt_model.as_deref(), Some("sonnet"));
        assert_eq!(recovered2[0].after_prompt_effort.as_deref(), Some("medium"));

        std::fs::write(&resume_gate, "go").unwrap();
        ag1.client.abort();
        wait_until("first pickup exited", 5, || !state().sessions[&key].running && state().sessions[&key].loading == 0);
        drop(ag1);
        state().agents.remove(acct);

        let log2 = dir.join("order.log");
        let script2 = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) printf 'RESUME\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/set_config_option"'*) printf 'SET:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            log2.display(),
            opts_default.replace('"', r#"\""#),
            log2.display(),
            opts_default.replace('"', r#"\""#),
            log2.display(),
        );
        let ag2 = stand_in(acct, &script2, &dir);
        *ag2.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let cold2 = load_remembered_in(&hosted_path, 3000)[0].clone().into_hosted(3000);
        state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold2 });
        let round_tripped: Vec<HandedRecoveredQueue> = serde_json::from_str(&serde_json::to_string(&recovered2).unwrap()).unwrap();
        assert_eq!(handover::take_over_recovered_queues_with(round_tripped, false), 1);
        assert_eq!(handover::flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_cfg.clone())), 1);
        wait_until("opus/high, prompt, sonnet/medium all executed", 5, || {
            !state().sessions[&key].running && std::fs::read_to_string(&log2).is_ok_and(|s| s.lines().count() >= 6)
        });
        let lines: Vec<String> = std::fs::read_to_string(&log2).unwrap().lines().map(str::to_string).collect();
        assert_eq!(lines.len(), 6, "expected RESUME, SET opus, SET high, PROMPT, SET sonnet, SET medium: {lines:?}");
        assert_eq!(lines[0], "RESUME");
        assert!(lines[1].starts_with("SET:") && lines[1].contains("\"value\":\"opus\""));
        assert!(lines[2].starts_with("SET:") && lines[2].contains("\"value\":\"high\""));
        assert!(lines[3].starts_with("PROMPT:"));
        assert!(lines[4].starts_with("SET:") && lines[4].contains("\"value\":\"sonnet\""));
        assert!(lines[5].starts_with("SET:") && lines[5].contains("\"value\":\"medium\""));
        drop(ag2);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn handover_after_inherited_switch_before_prompt_commit_preserves_model_and_error() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let opts = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;

        // Part A: inherited switch SUCCEEDED, handover fires before `mark_starting_in_flight`.
        {
            let acct = "test-handover-after-inherited-ok";
            let dir = store::test_dir(acct);
            let hosted_path = dir.join("hosted.json");
            let key = key_of(Harness::Antigravity, acct, "s1");
            remember_in(&hosted_path, Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned())).unwrap();
            let auto_msg = queue::make_as(crate::send::by_codealong("Prompt after succeeded inherited switch"), Some(QueueAuthor::Codealong));
            let carried = HandedRecoveredQueue {
                key: key.clone(),
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                queue: vec![auto_msg],
                dispatch_idle_priority: true,
                pending_model: Some("opus".into()),
                ..Default::default()
            };
            let script1 = format!(
                r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*|*'"method":"session/set_config_option"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/prompt"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
                opts.replace('"', r#"\""#),
            );
            let ag1 = stand_in(acct, &script1, &dir);
            *ag1.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
            let cold = load_remembered_in(&hosted_path, 2000)[0].clone().into_hosted(2000);
            state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold });
            let (parked_tx, parked_rx) = mpsc::channel();
            let (release_tx, release_rx) = mpsc::channel();
            set_after_inherited_switch_hook(
                key.clone(),
                Some(Box::new(move || {
                    let _ = parked_tx.send(());
                    let _ = release_rx.recv_timeout(Duration::from_secs(5));
                })),
            );
            let a_cfg = account(acct, "antigravity");
            let a_first = a_cfg.clone();
            assert_eq!(handover::take_over_recovered_queues_with(vec![carried], false), 1);
            assert_eq!(handover::flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_first.clone())), 1);
            parked_rx.recv_timeout(Duration::from_secs(5)).expect("parked between apply_inherited_before_prompt and mark_starting_in_flight");

            let (_handed2, recovered2) = handover::hand_over_with(|a| a == acct);
            assert_eq!(recovered2.len(), 1);
            assert_eq!(recovered2[0].pending_model.as_deref(), Some("opus"), "succeeded inherited switch must stay recoverable until prompt commit");
            let _ = release_tx.send(());
            wait_until("old worker aborted at mark_starting_in_flight", 5, || state().sessions[&key].loading == 0);
            drop(ag1);
            state().agents.remove(acct);

            let log2 = dir.join("reapplied.log");
            let script2 = format!(
                r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) printf 'RESUME\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/set_config_option"'*) printf 'SET:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
                log2.display(),
                opts.replace('"', r#"\""#),
                log2.display(),
                opts.replace('"', r#"\""#),
                log2.display(),
            );
            let ag2 = stand_in(acct, &script2, &dir);
            *ag2.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
            let cold2 = load_remembered_in(&hosted_path, 3000)[0].clone().into_hosted(3000);
            state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold2 });
            let rt: Vec<HandedRecoveredQueue> = serde_json::from_str(&serde_json::to_string(&recovered2).unwrap()).unwrap();
            assert_eq!(handover::take_over_recovered_queues_with(rt, false), 1);
            assert_eq!(handover::flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_cfg.clone())), 1);
            wait_until("replacement re-applied opus and sent prompt", 5, || {
                !state().sessions[&key].running && std::fs::read_to_string(&log2).is_ok_and(|s| s.lines().count() >= 3)
            });
            let lines: Vec<String> = std::fs::read_to_string(&log2).unwrap().lines().map(str::to_string).collect();
            assert_eq!(lines[0], "RESUME");
            assert!(lines[1].starts_with("SET:") && lines[1].contains("\"value\":\"opus\""));
            assert!(lines[2].starts_with("PROMPT:"));
            drop(ag2);
            cleanup(acct, &key, &dir);
        }

        // Part B: inherited switch FAILED, handover fires before `mark_starting_in_flight`.
        {
            let acct = "test-handover-after-inherited-err";
            let dir = store::test_dir(acct);
            let hosted_path = dir.join("hosted.json");
            let key = key_of(Harness::Antigravity, acct, "s1");
            remember_in(&hosted_path, Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned())).unwrap();
            let auto_msg = queue::make_as(crate::send::by_codealong("Prompt after failed inherited switch"), Some(QueueAuthor::Codealong));
            let carried = HandedRecoveredQueue {
                key: key.clone(),
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                queue: vec![auto_msg],
                dispatch_idle_priority: true,
                pending_model: Some("opus".into()),
                ..Default::default()
            };
            let script1 = format!(
                r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/set_config_option"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{{\"code\":-32603,\"message\":\"rejected before commit\"}}}}";; esac; done"#,
                opts.replace('"', r#"\""#),
            );
            let ag1 = stand_in(acct, &script1, &dir);
            *ag1.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
            let cold = load_remembered_in(&hosted_path, 2000)[0].clone().into_hosted(2000);
            state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold });
            let (parked_tx, parked_rx) = mpsc::channel();
            let (release_tx, release_rx) = mpsc::channel();
            set_after_inherited_switch_hook(
                key.clone(),
                Some(Box::new(move || {
                    let _ = parked_tx.send(());
                    let _ = release_rx.recv_timeout(Duration::from_secs(5));
                })),
            );
            let a_cfg = account(acct, "antigravity");
            let a_first = a_cfg.clone();
            assert_eq!(handover::take_over_recovered_queues_with(vec![carried], false), 1);
            assert_eq!(handover::flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_first.clone())), 1);
            parked_rx.recv_timeout(Duration::from_secs(5)).expect("parked after failed inherited switch");

            let (_handed2, recovered2) = handover::hand_over_with(|a| a == acct);
            assert_eq!(recovered2.len(), 1);
            assert!(recovered2[0].turn_switch_err.as_deref().is_some_and(|e| e.contains("rejected before commit")));
            let _ = release_tx.send(());
            wait_until("old worker aborted", 5, || state().sessions[&key].loading == 0);
            drop(ag1);
            state().agents.remove(acct);

            let log2 = dir.join("after-err.log");
            let script2 = format!(
                r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/prompt"'*) printf 'PROMPT\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
                opts.replace('"', r#"\""#),
                log2.display(),
            );
            let ag2 = stand_in(acct, &script2, &dir);
            *ag2.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
            let cold2 = load_remembered_in(&hosted_path, 3000)[0].clone().into_hosted(3000);
            state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold2 });
            let rt: Vec<HandedRecoveredQueue> = serde_json::from_str(&serde_json::to_string(&recovered2).unwrap()).unwrap();
            assert_eq!(handover::take_over_recovered_queues_with(rt, false), 1);
            assert_eq!(handover::flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_cfg.clone())), 1);
            wait_until("replacement prompt finished with carried switch error", 5, || {
                !state().sessions[&key].running && std::fs::read_to_string(&log2).is_ok_and(|s| s.contains("PROMPT"))
            });
            assert!(
                state().sessions[&key].error.as_deref().is_some_and(|e| e.contains("Queued switch failed") && e.contains("rejected before commit")),
                "carried switch error must appear on h.error: {:?}",
                state().sessions[&key].error
            );
            drop(ag2);
            cleanup(acct, &key, &dir);
        }
    }

    #[test]
    fn late_inherited_switch_reply_after_stop_does_not_clobber_successor_turn() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));

        // Part A: model + effort batch where Stop replaces the claim while the model RPC is
        // blocked — the old worker must NOT send its subsequent effort RPC to the adapter or
        // clobber the successor turn's state.
        {
            let acct = "test-late-inherited-reply-after-stop";
            let dir = store::test_dir(acct);
            let key = key_of(Harness::Antigravity, acct, "s1");

            let log = dir.join("late-model-effort.log");
            let saw_set = dir.join("saw_set");
            let set_gate = dir.join("set_gate");
            let opts = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"},{"value":"haiku"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"medium"},{"value":"high"}]}]"#;
            let script = format!(
                r#"
parent=$$
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/set_config_option"'*)
            printf 'SET:%s\n' "$line" >> '{log}'
            : > '{saw}'
            while [ ! -f '{gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts}}}}}"
            ;;
    esac
done
"#,
                log = log.display(),
                saw = saw_set.display(),
                gate = set_gate.display(),
                opts = opts.replace('"', r#"\""#),
            );
            let ag = stand_in(acct, &script, &dir);
            let turn1 = Claim::default();
            state().sessions.insert(
                key.clone(),
                Hosted {
                    account: acct.into(),
                    id: "s1".into(),
                    cwd: dir.to_string_lossy().into_owned(),
                    loaded: true,
                    held: true,
                    running: true,
                    turn: Some(turn1.clone()),
                    inherited_switch: (Some("opus".into()), Some("high".into())),
                    options: serde_json::from_str(opts).unwrap(),
                    ..Default::default()
                },
            );
            let (ag_bg, key_bg, turn1_bg) = (ag.clone(), key.clone(), turn1.clone());
            let old_worker = std::thread::spawn(move || {
                apply_inherited_before_prompt(&ag_bg, &key_bg, "s1", &turn1_bg);
            });
            wait_until("turn 1 model set_config_option in flight", 5, || saw_set.exists());

            cancel(&key).unwrap();
            let turn2 = Claim::default();
            {
                let mut st = state();
                let h = st.sessions.get_mut(&key).unwrap();
                h.running = true;
                h.turn = Some(turn2.clone());
                h.inherited_switch = (Some("haiku".into()), None);
                h.inherited_applying = false;
                h.turn_switch_err = None;
            }

            std::fs::write(&set_gate, "go").unwrap();
            old_worker.join().unwrap();
            let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
            assert_eq!(lines.len(), 1, "old worker must NOT send effort RPC after Stop replaced the claim: {lines:?}");
            assert!(lines[0].contains("\"value\":\"opus\""));
            {
                let h = &state().sessions[&key];
                assert_eq!(h.inherited_switch.0.as_deref(), Some("haiku"));
                assert_eq!(h.turn_switch_err, None);
            }
            drop(ag);
            cleanup(acct, &key, &dir);
        }

        // Part B: compound model (`gemini-4-neon-xhigh`) splits across base model + thought_level;
        // Stop during the base model RPC must prevent the second `thought_level` RPC from being sent.
        {
            let acct = "test-late-compound-switch-after-stop";
            let dir = store::test_dir(acct);
            let key = key_of(Harness::Antigravity, acct, "s1");

            let log = dir.join("late-compound.log");
            let saw_set = dir.join("saw_set");
            let set_gate = dir.join("set_gate");
            let opts = r#"[{"id":"model","category":"model","currentValue":"gemini-3","options":[{"value":"gemini-3"},{"value":"gemini-4-neon"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"medium"},{"value":"xhigh"}]}]"#;
            let script = format!(
                r#"
parent=$$
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/set_config_option"'*)
            printf 'SET:%s\n' "$line" >> '{log}'
            : > '{saw}'
            while [ ! -f '{gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts}}}}}"
            ;;
    esac
done
"#,
                log = log.display(),
                saw = saw_set.display(),
                gate = set_gate.display(),
                opts = opts.replace('"', r#"\""#),
            );
            let ag = stand_in(acct, &script, &dir);
            let turn1 = Claim::default();
            state().sessions.insert(
                key.clone(),
                Hosted {
                    account: acct.into(),
                    id: "s1".into(),
                    cwd: dir.to_string_lossy().into_owned(),
                    loaded: true,
                    held: true,
                    running: true,
                    turn: Some(turn1.clone()),
                    inherited_switch: (Some("gemini-4-neon-xhigh".into()), None),
                    options: serde_json::from_str(opts).unwrap(),
                    ..Default::default()
                },
            );
            let (ag_bg, key_bg, turn1_bg) = (ag.clone(), key.clone(), turn1.clone());
            let old_worker = std::thread::spawn(move || {
                apply_inherited_before_prompt(&ag_bg, &key_bg, "s1", &turn1_bg);
            });
            wait_until("turn 1 compound base model RPC in flight", 5, || saw_set.exists());

            cancel(&key).unwrap();
            let turn2 = Claim::default();
            {
                let mut st = state();
                let h = st.sessions.get_mut(&key).unwrap();
                h.running = true;
                h.turn = Some(turn2);
            }

            std::fs::write(&set_gate, "go").unwrap();
            old_worker.join().unwrap();
            let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
            assert_eq!(lines.len(), 1, "compound model must NOT send thought_level RPC after Stop replaced claim: {lines:?}");
            assert!(lines[0].contains("\"value\":\"gemini-4-neon\""));
            drop(ag);
            cleanup(acct, &key, &dir);
        }
    }

    #[test]
    fn reselecting_current_model_during_switch_only_rpc_queues_restore_switch() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-reselect-current-during-switch-only";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");
        remember_in(&hosted_path, Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned())).unwrap();

        let log = dir.join("reselect.log");
        let saw_first_set = dir.join("saw_first_set");
        let set_gate = dir.join("set_gate");
        let opts_sonnet = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;
        let opts_opus = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;
        let script = format!(
            r#"
parent=$$
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/resume"'*)
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts_sonnet}}}}}"
            ;;
        *'"method":"session/set_config_option"'*)
            printf 'SET:%s\n' "$line" >> '{log}'
            case "$line" in
                *'"value":"opus"'*)
                    : > '{saw}'
                    while [ ! -f '{gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
                    echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts_opus}}}}}"
                    ;;
                *)
                    echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts_sonnet}}}}}"
                    ;;
            esac
            ;;
    esac
done
"#,
            log = log.display(),
            saw = saw_first_set.display(),
            gate = set_gate.display(),
            opts_sonnet = opts_sonnet.replace('"', r#"\""#),
            opts_opus = opts_opus.replace('"', r#"\""#),
        );
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let cold = load_remembered_in(&hosted_path, 2000)[0].clone().into_hosted(2000);
        state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold });
        let carried = HandedRecoveredQueue {
            key: key.clone(),
            account: acct.into(),
            id: "s1".into(),
            cwd: dir.to_string_lossy().into_owned(),
            dispatch_idle_priority: true,
            pending_model: Some("opus".into()),
            ..Default::default()
        };
        let a_cfg = account(acct, "antigravity");
        let a_first = a_cfg.clone();
        assert_eq!(handover::take_over_recovered_queues_with(vec![carried], false), 1);
        assert_eq!(handover::flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_first.clone())), 1);
        wait_until("switch-only opus RPC in flight", 5, || saw_first_set.exists());

        let sw = switch(&a_cfg, &key, Switch::Model("sonnet"), None).unwrap();
        assert_eq!(sw, Switched::Queued, "reselecting current model while switch RPC is in flight must queue restore");

        std::fs::write(&set_gate, "go").unwrap();
        wait_until("restore switch completes", 5, || {
            !state().sessions[&key].running && std::fs::read_to_string(&log).is_ok_and(|s| s.lines().count() >= 2)
        });
        let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
        assert_eq!(lines.len(), 2, "expected SET opus then SET sonnet: {lines:?}");
        assert!(lines[0].contains("\"value\":\"opus\"") && lines[1].contains("\"value\":\"sonnet\""));
        assert_eq!(current_option(&state().sessions[&key].options, "model").as_deref(), Some("sonnet"));
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn switch_queued_right_before_switch_worker_idle_lock_is_rechecked_and_applied() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-switch-worker-rechecks-before-idle";
        let dir = store::test_dir(acct);
        let key = key_of(Harness::Antigravity, acct, "s1");

        let log = dir.join("recheck.log");
        let opts = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"},{"value":"haiku"}]}]"#;
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/set_config_option"'*) printf 'SET:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; esac; done"#,
            log.display(),
            opts.replace('"', r#"\""#),
        );
        let ag = stand_in(acct, &script, &dir);
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                pending_model: Some("opus".into()),
                options: serde_json::from_str(opts).unwrap(),
                ..Default::default()
            },
        );
        let a_cfg = account(acct, "antigravity");
        let (a_hook, key_hook) = (a_cfg.clone(), key.clone());
        set_before_switch_worker_idle_hook(
            key.clone(),
            Some(Box::new(move || {
                let sw = switch(&a_hook, &key_hook, Switch::Model("haiku"), None).unwrap();
                assert_eq!(sw, Switched::Queued);
            })),
        );
        queue::flush_queued(ag.clone(), key.clone());
        wait_until("both opus and rechecked haiku applied", 5, || {
            !state().sessions[&key].running && std::fs::read_to_string(&log).is_ok_and(|s| s.lines().count() >= 2)
        });
        let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
        assert_eq!(lines.len(), 2, "expected opus then rechecked haiku: {lines:?}");
        assert!(lines[0].contains("\"value\":\"opus\"") && lines[1].contains("\"value\":\"haiku\""));
        assert!(state().sessions[&key].pending_model.is_none());
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn priority_prompt_retains_priority_if_ordinary_send_wins_between_cold_dequeue_and_send_held() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-priority-retained-when-send-races-cold-dequeue";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");
        remember_in(&hosted_path, Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned())).unwrap();

        // Two priority entries [A, B] + waiting user C + before=opus + after=sonnet (for A).
        let prio_a = queue::make_as("Recovered priority A".into(), Some(QueueAuthor::User));
        let prio_b = queue::make_as("Recovered priority B".into(), Some(QueueAuthor::User));
        let user_c = queue::make_as("Waiting user C".into(), Some(QueueAuthor::User));
        let carried = HandedRecoveredQueue {
            key: key.clone(),
            account: acct.into(),
            id: "s1".into(),
            cwd: dir.to_string_lossy().into_owned(),
            queue: vec![prio_a.clone(), prio_b.clone(), user_c.clone()],
            priority_next_ids: vec![prio_a.id.clone(), prio_b.id.clone()],
            dispatch_idle_priority: true,
            pending_model: Some("opus".into()),
            after_prompt_model: Some("sonnet".into()),
            ..Default::default()
        };

        let log = dir.join("race-priority.log");
        let saw_turn1 = dir.join("saw_turn1");
        let turn1_gate = dir.join("turn1_gate");
        let opts = r#"[{"id":"model","category":"model","currentValue":"haiku","options":[{"value":"haiku"},{"value":"opus"},{"value":"sonnet"}]}]"#;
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
            printf 'SET:%s\n' "$line" >> '{log}'
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts}}}}}"
            ;;
        *'"method":"session/prompt"'*)
            printf 'PROMPT:%s\n' "$line" >> '{log}'
            case "$line" in
                *'Ordinary Turn 1'*)
                    : > '{saw}'
                    while [ ! -f '{gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
                    ;;
            esac
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
            ;;
    esac
done
"#,
            log = log.display(),
            saw = saw_turn1.display(),
            gate = turn1_gate.display(),
            opts = opts.replace('"', r#"\""#),
        );
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let cold = load_remembered_in(&hosted_path, 2000)[0].clone().into_hosted(2000);
        state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold });
        assert_eq!(handover::take_over_recovered_queues_with(vec![carried], false), 1);

        let (parked_tx, parked_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        handover::set_after_cold_idle_dequeue_hook(
            key.clone(),
            Some(Box::new(move || {
                let _ = parked_tx.send(());
                let _ = release_rx.recv_timeout(Duration::from_secs(5));
            })),
        );
        let a_cfg = account(acct, "antigravity");
        let a_first = a_cfg.clone();
        assert_eq!(handover::flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_first.clone())), 1);
        parked_rx.recv_timeout(Duration::from_secs(5)).expect("cold worker parked after dequeuing priority A");

        // Ordinary `send` starts Turn 1 while cold worker is parked between dequeue and `send_held`.
        // It must NOT steal A's `after_prompt_switch` ("sonnet").
        let s1 = send(&a_cfg, &key, "Ordinary Turn 1", None).unwrap();
        assert!(s1.queued.is_none());
        wait_until("Turn 1 active", 5, || saw_turn1.exists());

        // Release cold worker: `send_held` re-queues A to the FRONT of `priority_next` -> `[A, B]`
        // in both memory and on disk!
        let _ = release_tx.send(());
        wait_until("cold worker re-queued priority A at head of priority_next", 5, || {
            state().sessions[&key].steering.is_none() && state().sessions[&key].priority_next.first().is_some_and(|m| m.id == prio_a.id)
        });
        {
            let h = &state().sessions[&key];
            let mem_prio: Vec<&str> = h.priority_next.iter().map(|m| m.id.as_str()).collect();
            assert_eq!(mem_prio, vec![prio_a.id.as_str(), prio_b.id.as_str()], "A must be restored ahead of B in memory");
        }
        let disk = load_remembered_in(&hosted_path, 3000);
        assert_eq!(
            disk[0].priority_next_ids,
            vec![prio_a.id.clone(), prio_b.id.clone()],
            "A must be restored ahead of B on disk"
        );
        let disk_q_ids: Vec<&str> = disk[0].queue.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(disk_q_ids, vec![prio_a.id.as_str(), prio_b.id.as_str(), user_c.id.as_str()]);

        std::fs::write(&turn1_gate, "go").unwrap();
        wait_until("Ordinary, A, sonnet switch, B, and C all complete", 5, || {
            !state().sessions[&key].running && std::fs::read_to_string(&log).is_ok_and(|s| s.lines().count() >= 6)
        });
        let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
        assert_eq!(lines.len(), 6, "expected SET opus, PROMPT Ordinary, PROMPT A, SET sonnet, PROMPT B, PROMPT C: {lines:?}");
        assert!(lines[0].starts_with("SET:") && lines[0].contains("\"value\":\"opus\""));
        assert!(lines[1].starts_with("PROMPT:") && lines[1].contains("Ordinary Turn 1"));
        assert!(lines[2].starts_with("PROMPT:") && lines[2].contains("Recovered priority A"), "A must run on opus before sonnet switch: {lines:?}");
        assert!(lines[3].starts_with("SET:") && lines[3].contains("\"value\":\"sonnet\""), "after-prompt sonnet must run AFTER A: {lines:?}");
        assert!(lines[4].starts_with("PROMPT:") && lines[4].contains("Recovered priority B"));
        assert!(lines[5].starts_with("PROMPT:") && lines[5].contains("Waiting user C"));
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn archiving_during_switch_only_resume_runs_deferred_close_when_going_idle() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-archive-during-switch-only-resume";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");
        remember_in(&hosted_path, Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned())).unwrap();

        let log = dir.join("deferred-close.log");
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
            printf 'SET\n' >> '{log}'
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts}}}}}"
            ;;
        *'"method":"session/close"'*)
            printf 'CLOSE\n' >> '{log}'
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{}}}}"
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
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {}, "close": {} } });
        let cold = load_remembered_in(&hosted_path, 2000)[0].clone().into_hosted(2000);
        state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold });
        let carried = HandedRecoveredQueue {
            key: key.clone(),
            account: acct.into(),
            id: "s1".into(),
            cwd: dir.to_string_lossy().into_owned(),
            dispatch_idle_priority: true,
            pending_model: Some("opus".into()),
            ..Default::default()
        };
        let a_cfg = account(acct, "antigravity");
        assert_eq!(handover::take_over_recovered_queues_with(vec![carried], false), 1);
        assert_eq!(handover::flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_cfg.clone())), 1);
        wait_until("switch-only resume parked", 5, || saw_resume.exists());

        super::super::release::close_when_idle(&key);
        assert!(state().sessions[&key].close_after_turn);

        std::fs::write(&resume_gate, "go").unwrap();
        wait_until("switch worker finishes and runs deferred session/close", 5, || {
            !state().sessions[&key].running
                && !state().sessions[&key].held
                && std::fs::read_to_string(&log).is_ok_and(|s| s.contains("CLOSE"))
        });
        let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
        assert_eq!(lines, vec!["RESUME", "SET", "CLOSE"]);
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn archiving_during_switch_recovery_before_promotion_closes_after_promoted_prompt() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-archive-during-switch-before-promotion";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");
        remember_in(&hosted_path, Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned())).unwrap();

        let log = dir.join("close-after-promote.log");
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
            printf 'SET\n' >> '{log}'
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts}}}}}"
            ;;
        *'"method":"session/prompt"'*)
            printf 'PROMPT\n' >> '{log}'
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
            ;;
        *'"method":"session/close"'*)
            printf 'CLOSE\n' >> '{log}'
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{}}}}"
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
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {}, "close": {} } });
        let cold = load_remembered_in(&hosted_path, 2000)[0].clone().into_hosted(2000);
        state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold });
        let carried = HandedRecoveredQueue {
            key: key.clone(),
            account: acct.into(),
            id: "s1".into(),
            cwd: dir.to_string_lossy().into_owned(),
            dispatch_idle_priority: true,
            pending_model: Some("opus".into()),
            ..Default::default()
        };
        let a_cfg = account(acct, "antigravity");
        let a_first = a_cfg.clone();
        assert_eq!(handover::take_over_recovered_queues_with(vec![carried], false), 1);
        assert_eq!(handover::flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_first.clone())), 1);
        wait_until("switch recovery resume parked", 5, || saw_resume.exists());

        // Queue a prompt during switch recovery, then archive BEFORE promotion.
        assert!(send(&a_cfg, &key, "Queued before archive", None).unwrap().queued.is_some());
        super::super::release::close_when_idle(&key);
        assert!(state().sessions[&key].close_after_turn);

        std::fs::write(&resume_gate, "go").unwrap();
        wait_until("promoted prompt completes and closes session", 5, || {
            !state().sessions[&key].running
                && !state().sessions[&key].held
                && std::fs::read_to_string(&log).is_ok_and(|s| s.contains("CLOSE"))
        });
        let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
        assert_eq!(lines, vec!["RESUME", "SET", "PROMPT", "CLOSE"], "session/close must follow the promoted prompt");
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn switch_only_promotion_commits_active_turn_on_disk_before_dispatch() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-switch-only-promotion-commits-turn";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");
        remember_in(&hosted_path, Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned())).unwrap();

        let saw_resume = dir.join("saw_resume");
        let resume_gate = dir.join("resume_gate");
        let saw_opus = dir.join("saw_opus");
        let saw_ready_model = dir.join("saw_ready_model");
        let ready_gate = dir.join("ready_gate");
        let opts_with_model = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]},{"id":"mode","category":"mode","currentValue":"default","options":[{"value":"default"}]}]"#;
        let opts_no_model = r#"[{"id":"mode","category":"mode","currentValue":"default","options":[{"value":"default"}]}]"#;
        let script = format!(
            r#"
parent=$$
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/resume"'*)
            : > '{saw_res}'
            while [ ! -f '{res_gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts_model}}}}}"
            ;;
        *'"method":"session/set_config_option"'*)
            case "$line" in
                *'"value":"opus"'*)
                    : > '{saw_op}'
                    echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts_nomodel}}}}}"
                    ;;
                *'"value":"default"'*)
                    if [ -f '{saw_op}' ]; then
                        : > '{saw_rm}'
                        while [ ! -f '{rm_gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
                    fi
                    echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts_nomodel}}}}}"
                    ;;
                *)
                    echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts_model}}}}}"
                    ;;
            esac
            ;;
        *'"method":"session/prompt"'*)
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
            ;;
    esac
done
"#,
            saw_res = saw_resume.display(),
            res_gate = resume_gate.display(),
            saw_op = saw_opus.display(),
            saw_rm = saw_ready_model.display(),
            rm_gate = ready_gate.display(),
            opts_model = opts_with_model.replace('"', r#"\""#),
            opts_nomodel = opts_no_model.replace('"', r#"\""#),
        );
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let cold = load_remembered_in(&hosted_path, 2000)[0].clone().into_hosted(2000);
        state().sessions.insert(
            key.clone(),
            Hosted {
                loaded: false,
                held: false,
                no_model: Some(NoModel { asked: Some("default".into()) }),
                remembered_file: Some(hosted_path.clone()),
                ..cold
            },
        );
        let carried = HandedRecoveredQueue {
            key: key.clone(),
            account: acct.into(),
            id: "s1".into(),
            cwd: dir.to_string_lossy().into_owned(),
            dispatch_idle_priority: true,
            pending_model: Some("opus".into()),
            ..Default::default()
        };
        let a_cfg = account(acct, "antigravity");
        let a_first = a_cfg.clone();
        assert_eq!(handover::take_over_recovered_queues_with(vec![carried], false), 1);
        assert_eq!(handover::flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_first.clone())), 1);
        wait_until("switch-only resume parked", 5, || saw_resume.exists());

        let auto_text = crate::send::by_codealong("Automated prompt promoted from switch worker");
        assert!(send_as(&a_cfg, &key, &auto_text, None, Some(QueueAuthor::Codealong)).unwrap().queued.is_some());

        std::fs::write(&resume_gate, "go").unwrap();
        wait_until("promoted prompt parked in ready_model before mark_starting_in_flight", 5, || saw_ready_model.exists());

        let saved = load_remembered_in(&hosted_path, 4000);
        assert!(saved[0].turn.is_some(), "switch-only promotion must commit TurnMark::Active on disk before dispatch");
        let cold_reloaded = saved[0].clone().into_hosted(4000);
        assert_eq!(cold_reloaded.queue.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec![auto_text.as_str()]);

        std::fs::write(&ready_gate, "go").unwrap();
        wait_until("promoted prompt completes", 5, || !state().sessions[&key].running);
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn switch_only_recovery_preserves_prior_turn_error_and_since_when_no_prompt_runs() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-switch-only-preserves-prior-error";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");
        remember_in(&hosted_path, Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned())).unwrap();

        let log = dir.join("preserve-err.log");
        let opts = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/set_config_option"'*) printf 'SET\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; esac; done"#,
            opts.replace('"', r#"\""#),
            log.display(),
            opts.replace('"', r#"\""#),
        );
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let cold = load_remembered_in(&hosted_path, 2000)[0].clone().into_hosted(2000);
        state().sessions.insert(
            key.clone(),
            Hosted {
                loaded: false,
                held: false,
                since: 12345,
                error: Some("The reply ran out of room.".into()),
                remembered_file: Some(hosted_path.clone()),
                ..cold
            },
        );
        let carried = HandedRecoveredQueue {
            key: key.clone(),
            account: acct.into(),
            id: "s1".into(),
            cwd: dir.to_string_lossy().into_owned(),
            dispatch_idle_priority: true,
            pending_model: Some("opus".into()),
            ..Default::default()
        };
        let a_cfg = account(acct, "antigravity");
        assert_eq!(handover::take_over_recovered_queues_with(vec![carried], false), 1);
        assert_eq!(handover::flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_cfg.clone())), 1);

        wait_until("switch-only finishes without running prompt", 5, || {
            !handover::has_active_idle_dispatch(&key)
                && !state().sessions[&key].running
                && std::fs::read_to_string(&log).is_ok_and(|s| s.contains("SET"))
        });
        {
            let h = &state().sessions[&key];
            assert_eq!(h.error.as_deref(), Some("The reply ran out of room."));
            assert_eq!(h.since, 12345);
        }
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn switch_only_claim_preserves_autonomous_busy_against_stale_adapter_retirement() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-switch-only-preserves-autonomous-busy";
        let dir = store::test_dir(acct);
        let key = key_of(Harness::Antigravity, acct, "s1");

        let log = dir.join("auto-busy.log");
        let saw_set = dir.join("saw_set");
        let set_gate = dir.join("set_gate");
        let opts = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;
        let opts_opus = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/set_config_option"'*) : > '{}'; while [ ! -f '{}' ]; do sleep 0.02; done; printf 'SET\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; esac; done"#,
            saw_set.display(),
            set_gate.display(),
            log.display(),
            opts_opus.replace('"', r#"\""#),
        );
        let cmd = crate::acp::tests::stand_in_sh(&script);
        let client = crate::rpc::Client::spawn_grouped(cmd, crate::rpc::Stderr::Tail, crate::rpc::Wire::JsonRpc2, |_, _| {}).unwrap();
        // Capability-stale adapter (`told` differs from `client_capabilities()`).
        let stale_ag = std::sync::Arc::new(Agent {
            account: acct.into(),
            who: None,
            packages: None,
            told: Some(json!({ "old": true })),
            client,
            caps: std::sync::Mutex::new(json!({})),
            leases: std::sync::atomic::AtomicUsize::new(0),
        });
        assert!(stale_ag.caps_stale());
        state().agents.insert(acct.into(), stale_ag.clone());
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                pending_model: Some("opus".into()),
                options: serde_json::from_str(opts).unwrap(),
                ..Default::default()
            },
        );

        queue::flush_queued(stale_ag.clone(), key.clone());
        wait_until("switch worker RPC in flight", 5, || saw_set.exists());
        set(&key, |h| h.autonomous_busy = true);
        std::fs::write(&set_gate, "go").unwrap();
        wait_until("switch worker finishes on capability-stale adapter", 5, || {
            !state().sessions[&key].running && std::fs::read_to_string(&log).is_ok_and(|s| s.contains("SET"))
        });
        {
            let st = state();
            let h = &st.sessions[&key];
            assert!(h.autonomous_busy, "switch-only claim must preserve autonomous_busy");
            assert_eq!(current_option(&h.options, "model").as_deref(), Some("opus"));
            assert!(st.agents.contains_key(acct), "capability-stale adapter must NOT be retired while autonomous_busy is true");
        }
        assert!(stale_ag.client.is_writable(), "stale adapter process must stay alive for autonomous work");
        drop(stale_ag);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn handover_at_before_switch_worker_idle_hook_carries_succeeded_model_and_switch_error() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-ho-at-switch-worker-idle-hook";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");
        remember_in(&hosted_path, Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned())).unwrap();

        let opts_sonnet = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"medium"}]}]"#;
        let opts_opus = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"sonnet"},{"value":"opus"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"medium"}]}]"#;
        let script1 = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/set_config_option"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; esac; done"#,
            opts_opus.replace('"', r#"\""#),
        );
        let ag1 = stand_in(acct, &script1, &dir);
        let auto_q = queue::make_as(crate::send::by_codealong("Prompt waiting on switch worker"), Some(QueueAuthor::Codealong));
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                pending_model: Some("opus".into()),
                pending_effort: Some("bogus".into()),
                queue: vec![auto_q],
                options: serde_json::from_str(opts_sonnet).unwrap(),
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );

        let (parked_tx, parked_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        set_before_switch_worker_idle_hook(
            key.clone(),
            Some(Box::new(move || {
                let _ = parked_tx.send(());
                let _ = release_rx.recv_timeout(Duration::from_secs(5));
            })),
        );
        queue::flush_queued(ag1.clone(), key.clone());
        parked_rx.recv_timeout(Duration::from_secs(5)).expect("parked at BEFORE_SWITCH_WORKER_IDLE_HOOK");

        // Handover fires after `opus` succeeded and `bogus` failed, BEFORE promotion: both the
        // succeeded model target and the switch error must be captured in `recovered`.
        let (_handed, recovered) = handover::hand_over_with(|a| a == acct);
        assert_eq!(recovered.len(), 1);
        assert_eq!(recovered[0].pending_model.as_deref(), Some("opus"), "succeeded model switch must stay recoverable until promotion");
        assert!(
            recovered[0].turn_switch_err.as_deref().is_some_and(|e| e.contains("bogus")),
            "failed effort switch error must be carried on handover: {:?}",
            recovered[0].turn_switch_err
        );

        let _ = release_tx.send(());
        wait_until("old switch worker exits", 5, || !state().sessions[&key].running);
        drop(ag1);
        state().agents.remove(acct);

        // Replacement adapter resets model to "sonnet" on `session/resume`: must re-apply "opus"
        // before running the prompt and surface the carried switch error in `h.error`.
        let log2 = dir.join("repl-switch-worker.log");
        let script2 = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) printf 'RESUME\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/set_config_option"'*) printf 'SET:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            log2.display(),
            opts_sonnet.replace('"', r#"\""#),
            log2.display(),
            opts_opus.replace('"', r#"\""#),
            log2.display(),
        );
        let ag2 = stand_in(acct, &script2, &dir);
        *ag2.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let cold2 = load_remembered_in(&hosted_path, 3000)[0].clone().into_hosted(3000);
        state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold2 });
        let a_cfg = account(acct, "antigravity");
        let rt: Vec<HandedRecoveredQueue> = serde_json::from_str(&serde_json::to_string(&recovered).unwrap()).unwrap();
        assert_eq!(handover::take_over_recovered_queues_with(rt, false), 1);
        assert_eq!(handover::flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_cfg.clone())), 1);
        wait_until("replacement re-applied opus and finished prompt", 5, || {
            !state().sessions[&key].running && std::fs::read_to_string(&log2).is_ok_and(|s| s.lines().count() >= 3)
        });
        let lines: Vec<String> = std::fs::read_to_string(&log2).unwrap().lines().map(str::to_string).collect();
        assert_eq!(lines[0], "RESUME");
        assert!(lines[1].starts_with("SET:") && lines[1].contains("\"value\":\"opus\""));
        assert!(lines[2].starts_with("PROMPT:"));
        assert!(state().sessions[&key].error.as_deref().is_some_and(|e| e.contains("bogus")));
        drop(ag2);
        cleanup(acct, &key, &dir);
    }

    /// PR #503 review #4: Same succeeded-model / rejected-effort switch worker handover, but with
    /// `autonomous_busy = true` (so `snapshot_skipped_idle` excludes it and `collect_final_recovered`
    /// relies on `let_go_session_with_turn` preserving `turn_switch_err` when `keep_work` is true).
    #[test]
    fn pr503_autonomous_busy_switch_worker_handover_preserves_succeeded_model_and_switch_error() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-503-auto-sw-err-handover";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");
        remember_in(&hosted_path, Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned())).unwrap();

        let opts_sonnet = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"medium"}]}]"#;
        let opts_opus = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"sonnet"},{"value":"opus"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"medium"}]}]"#;
        let script1 = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/set_config_option"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; esac; done"#,
            opts_opus.replace('"', r#"\""#),
        );
        let ag1 = stand_in(acct, &script1, &dir);
        let auto_q = queue::make_as(crate::send::by_codealong("Follow-up after autonomous switch err"), Some(QueueAuthor::Codealong));
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                autonomous_busy: true,
                autonomous_at: 1000,
                pending_model: Some("opus".into()),
                pending_effort: Some("bogus".into()),
                queue: vec![auto_q],
                options: serde_json::from_str(opts_sonnet).unwrap(),
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );

        let (parked_tx, parked_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        set_before_switch_worker_idle_hook(
            key.clone(),
            Some(Box::new(move || {
                let _ = parked_tx.send(());
                let _ = release_rx.recv_timeout(Duration::from_secs(5));
            })),
        );
        queue::flush_queued(ag1.clone(), key.clone());
        parked_rx.recv_timeout(Duration::from_secs(5)).expect("parked at BEFORE_SWITCH_WORKER_IDLE_HOOK");

        let (_handed, recovered) = handover::hand_over_with(|a| a == acct);
        assert_eq!(recovered.len(), 1);
        assert_eq!(recovered[0].pending_model.as_deref(), Some("opus"), "succeeded model must survive autonomous switch-worker detach");
        assert!(
            recovered[0].turn_switch_err.as_deref().is_some_and(|e| e.contains("bogus")),
            "failed effort switch error must survive autonomous switch-worker detach: {:?}",
            recovered[0].turn_switch_err
        );

        let _ = release_tx.send(());
        wait_until("old autonomous switch worker exits", 5, || !state().sessions[&key].running);
        drop(ag1);
        state().agents.remove(acct);

        let log2 = dir.join("repl-auto-sw-err.log");
        let script2 = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) printf 'RESUME\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/set_config_option"'*) printf 'SET:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            log2.display(),
            opts_sonnet.replace('"', r#"\""#),
            log2.display(),
            opts_opus.replace('"', r#"\""#),
            log2.display(),
        );
        let ag2 = stand_in(acct, &script2, &dir);
        *ag2.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let cold2 = load_remembered_in(&hosted_path, 3000)[0].clone().into_hosted(3000);
        state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold2 });
        let a_cfg = account(acct, "antigravity");
        let rt: Vec<HandedRecoveredQueue> = serde_json::from_str(&serde_json::to_string(&recovered).unwrap()).unwrap();
        assert_eq!(handover::take_over_recovered_queues_with(rt, false), 1);
        assert_eq!(handover::flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_cfg.clone())), 1);
        wait_until("replacement re-applied opus and finished prompt with error", 5, || {
            !state().sessions[&key].running && std::fs::read_to_string(&log2).is_ok_and(|s| s.lines().count() >= 3)
        });
        let lines: Vec<String> = std::fs::read_to_string(&log2).unwrap().lines().map(str::to_string).collect();
        assert_eq!(lines[0], "RESUME");
        assert!(lines[1].starts_with("SET:") && lines[1].contains("\"value\":\"opus\""));
        assert!(lines[2].starts_with("PROMPT:"));
        assert!(state().sessions[&key].error.as_deref().is_some_and(|e| e.contains("bogus")));
        drop(ag2);
        cleanup(acct, &key, &dir);
    }

    /// PR #506 review #4: Two batches changing the same model slot (sonnet -> opus succeeds, then
    /// opus -> titan is interrupted by handover). When the replacement resets to sonnet on resume
    /// and refuses titan, it must restore opus (last successful selection) before sending the follow-up
    /// while still surfacing the titan failure.
    #[test]
    fn pr506_two_batches_same_model_option_fallback_restores_last_succeeded_model() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-506-same-slot-fallback";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");
        remember_in(&hosted_path, Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned())).unwrap();

        let opts_all_sonnet = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"},{"value":"titan"}]}]"#;
        let opts_all_opus = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"sonnet"},{"value":"opus"},{"value":"titan"}]}]"#;
        let opts_repl_sonnet = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;
        let opts_repl_opus = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;

        let saw_opus = dir.join("saw_opus");
        let opus_gate = dir.join("opus_gate");
        let saw_titan = dir.join("saw_titan");
        let titan_gate = dir.join("titan_gate");
        let script1 = format!(
            r#"
parent=$$
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/set_config_option"'*'"value":"opus"'*)
            : > '{saw_o}'
            while [ ! -f '{gate_o}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts_o}}}}}"
            ;;
        *'"method":"session/set_config_option"'*'"value":"titan"'*)
            : > '{saw_t}'
            while [ ! -f '{gate_t}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts_o}}}}}"
            ;;
    esac
done
"#,
            saw_o = saw_opus.display(),
            gate_o = opus_gate.display(),
            opts_o = opts_all_opus.replace('"', r#"\""#),
            saw_t = saw_titan.display(),
            gate_t = titan_gate.display(),
        );
        let ag1 = stand_in(acct, &script1, &dir);
        let follow_up = queue::make_as(crate::send::by_codealong("Follow-up expects opus fallback"), Some(QueueAuthor::Codealong));
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                pending_model: Some("opus".into()),
                queue: vec![follow_up],
                options: serde_json::from_str(opts_all_sonnet).unwrap(),
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        queue::flush_queued(ag1.clone(), key.clone());
        wait_until("batch 1 opus in flight", 5, || saw_opus.exists());
        // Queue second model switch ("titan") while batch 1 ("opus") is in flight, then let opus succeed.
        state().sessions.get_mut(&key).unwrap().pending_model = Some("titan".into());
        std::fs::write(&opus_gate, "go").unwrap();
        wait_until("batch 2 titan in flight", 5, || saw_titan.exists());

        // Handover interrupts batch 2: must carry pending_model = titan AND fallback_model = opus.
        let (_handed, recovered) = handover::hand_over_with(|a| a == acct);
        assert_eq!(recovered.len(), 1);
        assert_eq!(recovered[0].pending_model.as_deref(), Some("titan"));
        assert_eq!(recovered[0].fallback_model.as_deref(), Some("opus"), "last succeeded selection must be carried alongside newer model request");
        drop(ag1);
        state().agents.remove(acct);
        state().sessions.remove(&key);

        // Replacement adapter resets to sonnet on resume and does NOT offer titan: must apply opus fallback.
        let log2 = dir.join("same-slot-repl.log");
        let script2 = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) printf 'RESUME\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/set_config_option"'*) printf 'SET:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            log2.display(),
            opts_repl_sonnet.replace('"', r#"\""#),
            log2.display(),
            opts_repl_opus.replace('"', r#"\""#),
            log2.display(),
        );
        let ag2 = stand_in(acct, &script2, &dir);
        *ag2.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let cold2 = load_remembered_in(&hosted_path, 3000)[0].clone().into_hosted(3000);
        state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold2 });
        let a_cfg = account(acct, "antigravity");
        let rt: Vec<HandedRecoveredQueue> = serde_json::from_str(&serde_json::to_string(&recovered).unwrap()).unwrap();
        assert_eq!(handover::take_over_recovered_queues_with(rt, false), 1);
        assert_eq!(handover::flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_cfg.clone())), 1);
        wait_until("replacement applied opus fallback and ran follow-up", 5, || {
            !state().sessions[&key].running && std::fs::read_to_string(&log2).is_ok_and(|s| s.lines().count() >= 3)
        });
        let lines: Vec<String> = std::fs::read_to_string(&log2).unwrap().lines().map(str::to_string).collect();
        assert_eq!(lines[0], "RESUME");
        assert!(lines[1].starts_with("SET:") && lines[1].contains("\"value\":\"opus\""), "must restore opus fallback: {lines:?}");
        assert!(lines[2].contains("Follow-up expects opus fallback"));
        assert!(
            state().sessions[&key].error.as_deref().is_some_and(|e| e.contains("titan")),
            "failed second selection error must still surface: {:?}",
            state().sessions[&key].error
        );
        drop(ag2);
        cleanup(acct, &key, &dir);
    }

    /// PR #506 review #5: When an autonomous switch worker's ONLY selection fails and there is NO
    /// queued prompt, verified detach retains `turn_switch_err` and `collect_final_recovered` must
    /// emit an error-only snapshot so takeover displays the failure without launching a prompt.
    #[test]
    fn pr506_autonomous_switch_worker_error_only_without_prompt_emits_recovery_snapshot() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-506-auto-sw-err-only";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");
        remember_in(&hosted_path, Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned())).unwrap();

        let opts = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"medium"}]}]"#;
        let ag1 = stand_in(acct, "while IFS= read -r _; do :; done", &dir);
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                autonomous_busy: true,
                autonomous_at: 1000,
                pending_effort: Some("bogus".into()),
                options: serde_json::from_str(opts).unwrap(),
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        let (parked_tx, parked_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        set_before_switch_worker_idle_hook(
            key.clone(),
            Some(Box::new(move || {
                let _ = parked_tx.send(());
                let _ = release_rx.recv_timeout(Duration::from_secs(5));
            })),
        );
        queue::flush_queued(ag1.clone(), key.clone());
        parked_rx.recv_timeout(Duration::from_secs(5)).expect("parked after bogus effort failed");

        let (_handed, recovered) = handover::hand_over_with(|a| a == acct);
        assert_eq!(recovered.len(), 1, "error-only autonomous switch worker must emit a recovery snapshot: {recovered:?}");
        assert!(
            recovered[0].turn_switch_err.as_deref().is_some_and(|e| e.contains("bogus")),
            "error-only snapshot must carry turn_switch_err: {:?}",
            recovered[0].turn_switch_err
        );
        assert!(!recovered[0].dispatch_idle_priority, "error-only snapshot must NOT arm idle dispatch");
        assert!(recovered[0].queue.is_empty() && recovered[0].priority_next.is_empty());

        let _ = release_tx.send(());
        wait_until("old error-only switch worker exits", 5, || !state().sessions[&key].running);
        drop(ag1);
        state().agents.remove(acct);
        state().sessions.remove(&key);

        let cold2 = load_remembered_in(&hosted_path, 3000)[0].clone().into_hosted(3000);
        state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold2 });
        let rt: Vec<HandedRecoveredQueue> = serde_json::from_str(&serde_json::to_string(&recovered).unwrap()).unwrap();
        assert_eq!(handover::take_over_recovered_queues_with(rt, false), 1);
        assert!(
            state().sessions[&key].error.as_deref().is_some_and(|e| e.contains("bogus")),
            "takeover must surface error-only switch failure in h.error: {:?}",
            state().sessions[&key].error
        );
        assert!(!state().sessions[&key].dispatch_idle);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn new_model_with_same_effort_queued_during_apply_is_not_erased() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-new-model-same-effort-not-erased";
        let dir = store::test_dir(acct);
        let key = key_of(Harness::Antigravity, acct, "s1");

        let log = dir.join("same-effort.log");
        let saw_opus = dir.join("saw_opus");
        let opus_gate = dir.join("opus_gate");
        let opts_init = r#"[{"id":"model","category":"model","currentValue":"haiku","options":[{"value":"haiku"},{"value":"opus"},{"value":"sonnet"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"medium"},{"value":"high"}]}]"#;
        let opts_opus = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"haiku"},{"value":"opus"},{"value":"sonnet"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"medium"},{"value":"high"}]}]"#;
        let opts_sonnet = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"haiku"},{"value":"opus"},{"value":"sonnet"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"medium"},{"value":"high"}]}]"#;
        let script = format!(
            r#"
parent=$$
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/set_config_option"'*)
            printf 'SET:%s\n' "$line" >> '{log}'
            case "$line" in
                *'"value":"opus"'*)
                    : > '{saw}'
                    while [ ! -f '{gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
                    echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts_opus}}}}}"
                    ;;
                *'"value":"sonnet"'*)
                    echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts_sonnet}}}}}"
                    ;;
                *)
                    echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts_sonnet}}}}}"
                    ;;
            esac
            ;;
    esac
done
"#,
            log = log.display(),
            saw = saw_opus.display(),
            gate = opus_gate.display(),
            opts_opus = opts_opus.replace('"', r#"\""#),
            opts_sonnet = opts_sonnet.replace('"', r#"\""#),
        );
        let ag = stand_in(acct, &script, &dir);
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                pending_model: Some("opus".into()),
                pending_effort: Some("high".into()),
                options: serde_json::from_str(opts_init).unwrap(),
                ..Default::default()
            },
        );
        let a_cfg = account(acct, "antigravity");
        queue::flush_queued(ag.clone(), key.clone());
        wait_until("first batch opus RPC in flight", 5, || saw_opus.exists());

        // While (opus, high) is applying, user selects (sonnet, high): the new model's `high`
        // effort request must NOT be erased when the old (opus, high) batch finishes.
        assert_eq!(switch(&a_cfg, &key, Switch::Model("sonnet"), None).unwrap(), Switched::Queued);
        assert_eq!(switch(&a_cfg, &key, Switch::Effort("high"), None).unwrap(), Switched::Queued);

        std::fs::write(&opus_gate, "go").unwrap();
        wait_until("both (opus, high) and (sonnet, high) complete", 5, || {
            !state().sessions[&key].running && std::fs::read_to_string(&log).is_ok_and(|s| s.lines().count() >= 4)
        });
        let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
        assert_eq!(lines.len(), 4, "expected SET opus, SET high, SET sonnet, SET high: {lines:?}");
        assert!(lines[0].contains("\"value\":\"opus\""));
        assert!(lines[1].contains("\"value\":\"high\""));
        assert!(lines[2].contains("\"value\":\"sonnet\""));
        assert!(lines[3].contains("\"value\":\"high\""), "new model's high effort must not be erased: {lines:?}");
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn board_overlay_shows_in_flight_switch_target_and_gives_newer_queued_selection_precedence() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-overlay-in-flight-switch-target";
        let dir = store::test_dir(acct);
        let key = key_of(Harness::Claude, acct, "s1");

        let saw_set = dir.join("saw_set");
        let set_gate = dir.join("set_gate");
        let opts_init = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"},{"value":"haiku"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"medium"},{"value":"high"},{"value":"xhigh"}]}]"#;
        let opts_done = r#"[{"id":"model","category":"model","currentValue":"haiku","options":[{"value":"sonnet"},{"value":"opus"},{"value":"haiku"}]},{"id":"thought_level","category":"thought_level","currentValue":"xhigh","options":[{"value":"medium"},{"value":"high"},{"value":"xhigh"}]}]"#;
        let script = format!(
            r#"
parent=$$
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/set_config_option"'*)
            : > '{saw}'
            while [ ! -f '{gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts_done}}}}}"
            ;;
    esac
done
"#,
            saw = saw_set.display(),
            gate = set_gate.display(),
            opts_done = opts_done.replace('"', r#"\""#),
        );
        let ag = stand_in(acct, &script, &dir);
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                pending_model: Some("opus".into()),
                pending_effort: Some("high".into()),
                options: serde_json::from_str(opts_init).unwrap(),
                ..Default::default()
            },
        );
        let a_cfg = account(acct, "claude");
        queue::flush_queued(ag.clone(), key.clone());
        wait_until("switch RPC gated in flight", 5, || saw_set.exists());

        // While (opus, high) is in flight (`pending_*` was taken into `inherited_switch`),
        // `apply_hosted_overlay` must still display `opus` and `high`, not revert to `sonnet`/`medium`.
        let mut s = crate::model::Session::new(Harness::Claude, acct, "s1");
        {
            let st = state();
            let h = &st.sessions[&key];
            assert!(h.pending_model.is_none() && h.pending_effort.is_none(), "in-flight target moved out of pending_*");
            super::super::apply_hosted_overlay(&mut s, h, None, false, true, false, 0);
        }
        assert_eq!(s.model.as_deref(), Some("opus"), "board overlay must show in-flight model target");
        assert_eq!(s.effort.as_deref(), Some("high"), "board overlay must show in-flight effort target");

        // Queue a newer selection (haiku, xhigh) while (opus, high) is still gated ->
        // the newer queued selection must take precedence over the in-flight target.
        assert_eq!(switch(&a_cfg, &key, Switch::Model("haiku"), None).unwrap(), Switched::Queued);
        assert_eq!(switch(&a_cfg, &key, Switch::Effort("xhigh"), None).unwrap(), Switched::Queued);
        let mut s2 = crate::model::Session::new(Harness::Claude, acct, "s1");
        {
            let st = state();
            super::super::apply_hosted_overlay(&mut s2, &st.sessions[&key], None, false, true, false, 0);
        }
        assert_eq!(s2.model.as_deref(), Some("haiku"), "newer queued model must take precedence over in-flight target");
        assert_eq!(s2.effort.as_deref(), Some("xhigh"), "newer queued effort must take precedence over in-flight target");

        std::fs::write(&set_gate, "go").unwrap();
        wait_until("gated switches finish", 5, || !state().sessions[&key].running);
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn stop_during_switch_worker_cancels_autonomous_busy_and_open_permissions() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-stop-during-switch-cancels-auto-and-perms";
        let dir = store::test_dir(acct);
        let key = key_of(Harness::Antigravity, acct, "s1");

        let log = dir.join("cancel-auto.log");
        let saw_set = dir.join("saw_set");
        let set_gate = dir.join("set_gate");
        let opts = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;
        let script = format!(
            r#"
parent=$$
while IFS= read -r line; do
    printf 'RX:%s\n' "$line" >> '{log}'
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/set_config_option"'*)
            : > '{saw}'
            (
                while [ ! -f '{gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
                echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts}}}}}"
            ) &
            ;;
    esac
done
"#,
            log = log.display(),
            saw = saw_set.display(),
            gate = set_gate.display(),
            opts = opts.replace('"', r#"\""#),
        );
        let ag = stand_in(acct, &script, &dir);
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                pending_model: Some("opus".into()),
                options: serde_json::from_str(opts).unwrap(),
                ..Default::default()
            },
        );
        queue::flush_queued(ag.clone(), key.clone());
        wait_until("switch worker RPC in flight", 5, || saw_set.exists());
        set(&key, |h| {
            h.autonomous_busy = true;
            h.permissions.push(Permission {
                rpc: json!(99),
                tool_call: "tc1".into(),
                label: "Bash".into(),
                input: None,
                options: vec![],
                plan: false,
                answering: false,
                asked_at: 1000,
                form: None,
                link: None,
            });
        });

        cancel(&key).unwrap();
        wait_until("adapter receives permission cancellation and session/cancel", 5, || {
            std::fs::read_to_string(&log).is_ok_and(|s| s.contains(r#""id":99"#) && s.contains(r#""outcome":"cancelled""#) && s.contains(r#""method":"session/cancel""#))
        });
        {
            let h = &state().sessions[&key];
            assert!(!h.autonomous_busy, "Stop during switch worker must clear autonomous_busy");
            assert!(h.permissions.is_empty(), "Stop during switch worker must cancel open permissions");
            assert!(!h.running);
        }

        std::fs::write(&set_gate, "go").unwrap();
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn stop_while_modelless_refresh_waits_for_stdin_blocks_stale_mode_write() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let opts_no_model = r#"[{"id":"mode","category":"mode","currentValue":"default","options":[{"value":"default"}]}]"#;

        // Part A: direct `listed_again_for` with a stopped turn claim returns `Stale` and writes nothing.
        {
            let acct = "test-modelless-refresh-stopped-direct";
            let dir = store::test_dir(acct);
            let key = key_of(Harness::Antigravity, acct, "s1");
            let log = dir.join("direct.log");
            let script = format!(
                r#"while IFS= read -r line; do printf '%s\n' "$line" >> '{}'; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{}}}}"; done"#,
                log.display(),
            );
            let ag = stand_in(acct, &script, &dir);
            let turn1 = Claim::default();
            state().sessions.insert(
                key.clone(),
                Hosted {
                    account: acct.into(),
                    id: "s1".into(),
                    cwd: dir.to_string_lossy().into_owned(),
                    loaded: true,
                    held: true,
                    running: true,
                    turn: Some(turn1.clone()),
                    options: serde_json::from_str(opts_no_model).unwrap(),
                    ..Default::default()
                },
            );
            cancel(&key).unwrap();
            let owner = ConfigOwner::new();
            let res = crate::acp::modelless::listed_again_for(&ag, &key, "s1", serde_json::from_str(opts_no_model).unwrap(), &SwitchGate::Turn(&turn1, &owner, 0));
            assert!(matches!(res, ConfigApply::Stale), "stopped turn must not issue modelless mode refresh");
            assert!(!log.exists(), "stopped turn must write zero RPCs to adapter");
            drop(ag);
            cleanup(acct, &key, &dir);
        }

        // Part B: stdin writer lock occupied by a sibling write while `apply_inherited_before_prompt`
        // enters `listed_again_for`; Stop wins before writer becomes free -> zero `set_config_option` writes.
        {
            let acct = "test-modelless-refresh-blocked-stdin-stop";
            let dir = store::test_dir(acct);
            let key = key_of(Harness::Antigravity, acct, "s1");
            let log = dir.join("blocked-stdin.log");
            let read_gate = dir.join("read_gate");
            let script = format!(
                r#"
parent=$$
while [ ! -f '{gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
while IFS= read -r line; do
    case "$line" in
        *'"method":"session/set_config_option"'*) printf 'SET:%s\n' "$line" >> '{log}' ;;
    esac
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    if [ -n "$id" ]; then echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{}}}}"; fi
done
"#,
                gate = read_gate.display(),
                log = log.display(),
            );
            let ag = stand_in(acct, &script, &dir);
            let link = ag.client.link();
            let entered = Arc::new(AtomicBool::new(false));
            let entered_c = entered.clone();
            let holder = std::thread::spawn(move || {
                link.start_request_if("session/prompt", json!({ "pad": "x".repeat(1 << 20) }), None, || {
                    entered_c.store(true, Ordering::SeqCst);
                    true
                })
            });
            wait_until("sibling write holds stdin writer", 10, || entered.load(Ordering::SeqCst));

            let turn1 = Claim::default();
            state().sessions.insert(
                key.clone(),
                Hosted {
                    account: acct.into(),
                    id: "s1".into(),
                    cwd: dir.to_string_lossy().into_owned(),
                    loaded: true,
                    held: true,
                    running: true,
                    turn: Some(turn1.clone()),
                    inherited_switch: (Some("opus".into()), None),
                    options: serde_json::from_str(opts_no_model).unwrap(),
                    ..Default::default()
                },
            );
            let (ag_bg, key_bg, turn1_bg) = (ag.clone(), key.clone(), turn1.clone());
            let old_worker = std::thread::spawn(move || {
                apply_inherited_before_prompt(&ag_bg, &key_bg, "s1", &turn1_bg);
            });
            wait_until("old worker claimed inherited_applying", 5, || state().sessions[&key].inherited_applying);
            std::thread::sleep(Duration::from_millis(50));

            cancel(&key).unwrap();
            let turn2 = Claim::default();
            {
                let mut st = state();
                let h = st.sessions.get_mut(&key).unwrap();
                h.running = true;
                h.turn = Some(turn2);
            }

            std::fs::write(&read_gate, "go").unwrap();
            old_worker.join().unwrap();
            let _ = holder.join();
            let logged = std::fs::read_to_string(&log).unwrap_or_default();
            assert!(logged.is_empty(), "stopped modelless refresh must NOT write session/set_config_option once stdin frees: {logged:?}");
            drop(ag);
            cleanup(acct, &key, &dir);
        }
    }

    #[test]
    fn bound_after_prompt_switch_survives_clean_and_recovered_handover() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let opts = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"opus"},{"value":"sonnet"}]}]"#;

        // Part A: clean `HandedSession` handover preserves `after_prompt_switch` bound to `A.id`
        // while an ordinary turn runs ahead of `[A, B]`.
        {
            let acct = "test-after-prompt-survives-clean-handover";
            let dir = store::test_dir(acct);
            let key = key_of(Harness::Antigravity, acct, "s1");
            let log = dir.join("clean-ho.log");
            let saw_turn1 = dir.join("saw_turn1");
            let turn1_gate = dir.join("turn1_gate");
            let script = format!(
                r#"
parent=$$
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/set_config_option"'*)
            printf 'SET:%s\n' "$line" >> '{log}'
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts}}}}}"
            ;;
        *'"method":"session/prompt"'*)
            printf 'PROMPT:%s\n' "$line" >> '{log}'
            case "$line" in
                *'Ordinary Turn 1'*)
                    : > '{saw}'
                    while [ ! -f '{gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
                    ;;
            esac
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
            ;;
    esac
done
"#,
                log = log.display(),
                saw = saw_turn1.display(),
                gate = turn1_gate.display(),
                opts = opts.replace('"', r#"\""#),
            );
            let ag = stand_in(acct, &script, &dir);
            let prio_a = queue::make_as("Priority A".into(), Some(QueueAuthor::User));
            let prio_b = queue::make_as("Priority B".into(), Some(QueueAuthor::User));
            state().sessions.insert(
                key.clone(),
                Hosted {
                    account: acct.into(),
                    id: "s1".into(),
                    cwd: dir.to_string_lossy().into_owned(),
                    loaded: true,
                    held: true,
                    options: serde_json::from_str(opts).unwrap(),
                    ..Default::default()
                },
            );
            let a_cfg = account(acct, "antigravity");
            assert!(send(&a_cfg, &key, "Ordinary Turn 1", None).unwrap().queued.is_none());
            wait_until("Ordinary Turn 1 active", 5, || saw_turn1.exists() && state().sessions[&key].prompt_id.is_some());
            {
                let mut st = state();
                let h = st.sessions.get_mut(&key).unwrap();
                h.priority_next = vec![prio_a.clone(), prio_b.clone()];
                h.after_prompt_switch = AfterPromptSwitch::from_slots(Some(BoundSwitch { prompt_id: prio_a.id.clone(), value: "sonnet".into(), seq: 0 }), None);
            }
            drop(ag);

            let (handed, _recovered) = handover::hand_over_with(|a| a == acct);
            assert_eq!(handed.len(), 1);
            let raw = serde_json::to_value(&handed).unwrap();
            assert_eq!(raw[0]["sessions"][0]["after_prompt_switch"]["model_bound"]["prompt_id"].as_str(), Some(prio_a.id.as_str()));
            let rt_check: Vec<Handed> = serde_json::from_value(raw).unwrap();
            assert_eq!(
                serde_json::to_value(&rt_check).unwrap()[0]["sessions"][0]["after_prompt_switch"]["model_bound"]["prompt_id"].as_str(),
                Some(prio_a.id.as_str())
            );
            state().sessions.remove(&key);
            take_over(handed);

            std::fs::write(&turn1_gate, "go").unwrap();
            wait_until("Ordinary, A, sonnet switch, and B all complete after clean handover", 5, || {
                !state().sessions[&key].running && std::fs::read_to_string(&log).is_ok_and(|s| s.lines().count() >= 4)
            });
            let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
            assert_eq!(lines.len(), 4, "expected Ordinary, A, SET sonnet, B: {lines:?}");
            assert!(lines[0].contains("Ordinary Turn 1"));
            assert!(lines[1].contains("Priority A"));
            assert!(lines[2].starts_with("SET:") && lines[2].contains("\"value\":\"sonnet\""));
            assert!(lines[3].contains("Priority B"));
            cleanup(acct, &key, &dir);
        }

        // Part B: `HandedRecoveredQueue` carries explicit `after_prompt_id` so a prompt `X` ahead
        // of `A` in `priority_next` does NOT steal `A`'s after-prompt switch.
        {
            let acct = "test-after-prompt-id-survives-recovered-handover";
            let dir = store::test_dir(acct);
            let hosted_path = dir.join("hosted.json");
            let key = key_of(Harness::Antigravity, acct, "s1");
            remember_in(&hosted_path, Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned())).unwrap();

            let prio_x = queue::make_as("Earlier priority X".into(), Some(QueueAuthor::User));
            let prio_a = queue::make_as("Bound priority A".into(), Some(QueueAuthor::User));
            let prio_b = queue::make_as("Trailing priority B".into(), Some(QueueAuthor::User));
            let carried = HandedRecoveredQueue {
                key: key.clone(),
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                queue: vec![prio_x.clone(), prio_a.clone(), prio_b.clone()],
                priority_next_ids: vec![prio_x.id.clone(), prio_a.id.clone(), prio_b.id.clone()],
                dispatch_idle_priority: true,
                after_prompt_model_id: Some(prio_a.id.clone()),
                after_prompt_model: Some("sonnet".into()),
                ..Default::default()
            };
            let rt: Vec<HandedRecoveredQueue> = serde_json::from_str(&serde_json::to_string(&vec![carried]).unwrap()).unwrap();

            let log = dir.join("rec-ho.log");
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
            let a_cfg = account(acct, "antigravity");
            assert_eq!(handover::take_over_recovered_queues_with(rt, false), 1);
            assert_eq!(
                state().sessions[&key].after_prompt_switch.as_ref().and_then(|a| a.model_target()).map(|(p, _)| p),
                Some(prio_a.id.as_str()),
                "after_prompt_switch must stay bound to A.id, not rebind to X.id"
            );
            assert_eq!(handover::flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_cfg.clone())), 1);
            wait_until("X, A, sonnet switch, and B all complete", 5, || {
                !state().sessions[&key].running && std::fs::read_to_string(&log).is_ok_and(|s| s.lines().count() >= 5)
            });
            let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
            assert_eq!(lines.len(), 5, "expected RESUME, X, A, SET sonnet, B: {lines:?}");
            assert_eq!(lines[0], "RESUME");
            assert!(lines[1].contains("Earlier priority X"));
            assert!(lines[2].contains("Bound priority A"));
            assert!(lines[3].starts_with("SET:") && lines[3].contains("\"value\":\"sonnet\""));
            assert!(lines[4].contains("Trailing priority B"));
            drop(ag);
            cleanup(acct, &key, &dir);
        }
    }

    #[test]
    fn codealong_batch_ends_at_prompt_bound_to_after_prompt_switch() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-codealong-batch-stops-at-after-prompt";
        let dir = store::test_dir(acct);
        let key = key_of(Harness::Antigravity, acct, "s1");

        let log = dir.join("batch-bound.log");
        let opts = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"opus"},{"value":"sonnet"}]}]"#;
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/set_config_option"'*) printf 'SET:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            log.display(),
            opts.replace('"', r#"\""#),
            log.display(),
        );
        let ag = stand_in(acct, &script, &dir);
        let msg_a = queue::make_as(crate::send::by_codealong("Codealong A on opus"), Some(QueueAuthor::Codealong));
        let msg_b = queue::make_as(crate::send::by_codealong("Codealong B on sonnet"), Some(QueueAuthor::Codealong));
        let msg_c = queue::make_as(crate::send::by_codealong("Codealong C on sonnet"), Some(QueueAuthor::Codealong));
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                queue: vec![msg_a.clone(), msg_b, msg_c],
                after_prompt_switch: AfterPromptSwitch::from_slots(Some(BoundSwitch { prompt_id: msg_a.id.clone(), value: "sonnet".into(), seq: 0 }), None),
                options: serde_json::from_str(opts).unwrap(),
                ..Default::default()
            },
        );

        queue::flush_queued(ag.clone(), key.clone());
        wait_until("A unbatched, SET sonnet, then B+C batched complete", 5, || {
            !state().sessions[&key].running && std::fs::read_to_string(&log).is_ok_and(|s| s.lines().count() >= 3)
        });
        let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
        assert_eq!(lines.len(), 3, "expected PROMPT A, SET sonnet, PROMPT B+C: {lines:?}");
        assert!(lines[0].contains("Codealong A on opus") && !lines[0].contains("Codealong B"), "A must NOT be batched with B: {lines:?}");
        assert!(lines[1].starts_with("SET:") && lines[1].contains("\"value\":\"sonnet\""));
        assert!(lines[2].contains("Codealong B on sonnet") && lines[2].contains("Codealong C on sonnet"));
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn user_switch_during_deferred_account_lookup_supersedes_recovered_after_prompt_switch() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-switch-during-deferred-lookup-supersedes-after";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");
        remember_in(&hosted_path, Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned())).unwrap();

        let msg_p = queue::make_as(crate::send::by_codealong("Recovered prompt P"), Some(QueueAuthor::Codealong));
        let carried = HandedRecoveredQueue {
            key: key.clone(),
            account: acct.into(),
            id: "s1".into(),
            cwd: dir.to_string_lossy().into_owned(),
            queue: vec![msg_p.clone()],
            dispatch_idle_priority: true,
            pending_model: Some("opus".into()),
            after_prompt_model_id: Some(msg_p.id.clone()),
            after_prompt_model: Some("sonnet".into()),
            ..Default::default()
        };

        let log = dir.join("deferred-lookup.log");
        let opts = r#"[{"id":"model","category":"model","currentValue":"default","options":[{"value":"default"},{"value":"opus"},{"value":"sonnet"},{"value":"haiku"}]}]"#;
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
        assert_eq!(handover::take_over_recovered_queues_with(vec![carried], false), 1);

        let a_cfg = account(acct, "antigravity");
        let a_lookup = a_cfg.clone();
        let (lookup_entered_tx, lookup_entered_rx) = mpsc::channel();
        let (lookup_release_tx, lookup_release_rx) = mpsc::channel();
        let lookup_release_rx = std::sync::Mutex::new(lookup_release_rx);
        assert_eq!(
            handover::flush_deferred_idle_dispatches_with(
                |a| a == acct,
                move |_, _| {
                    let _ = lookup_entered_tx.send(());
                    let _ = lookup_release_rx.lock().unwrap().recv_timeout(Duration::from_secs(5));
                    Ok(a_lookup.clone())
                },
            ),
            1
        );
        lookup_entered_rx.recv_timeout(Duration::from_secs(5)).expect("deferred worker parked inside account lookup");

        // While lookup is blocked (`!h.running` yet), user switches to `haiku`: must queue instead
        // of bypassing the active idle dispatch, and must supersede the older `sonnet` after-prompt switch.
        let sw = switch(&a_cfg, &key, Switch::Model("haiku"), None).unwrap();
        assert_eq!(sw, Switched::Queued);
        assert!(state().sessions[&key].after_prompt_switch.is_none(), "user switch during deferred lookup must clear superseded after_prompt_switch");

        let _ = lookup_release_tx.send(());
        wait_until("haiku switch and prompt P complete", 5, || {
            !state().sessions[&key].running && std::fs::read_to_string(&log).is_ok_and(|s| s.lines().count() >= 3)
        });
        let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
        assert_eq!(lines.len(), 3, "expected RESUME, SET haiku, PROMPT P (no stale sonnet): {lines:?}");
        assert_eq!(lines[0], "RESUME");
        assert!(lines[1].starts_with("SET:") && lines[1].contains("\"value\":\"haiku\""));
        assert!(lines[2].contains("Recovered prompt P"));
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn archive_followed_by_stop_during_loaded_switch_closes_session() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-archive-then-stop-during-loaded-switch";
        let dir = store::test_dir(acct);
        let key = key_of(Harness::Antigravity, acct, "s1");

        let log = dir.join("archive-stop.log");
        let saw_set = dir.join("saw_set");
        let set_gate = dir.join("set_gate");
        let opts = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;
        let script = format!(
            r#"
parent=$$
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/set_config_option"'*)
            printf 'SET\n' >> '{log}'
            : > '{saw}'
            (
                while [ ! -f '{gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
                echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts}}}}}"
            ) &
            ;;
        *'"method":"session/close"'*)
            printf 'CLOSE\n' >> '{log}'
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{}}}}"
            ;;
    esac
done
"#,
            log = log.display(),
            saw = saw_set.display(),
            gate = set_gate.display(),
            opts = opts.replace('"', r#"\""#),
        );
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "close": {} } });
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                pending_model: Some("opus".into()),
                options: serde_json::from_str(opts).unwrap(),
                ..Default::default()
            },
        );
        queue::flush_queued(ag.clone(), key.clone());
        wait_until("loaded switch RPC in flight", 5, || saw_set.exists());

        super::super::release::close_when_idle(&key);
        assert!(state().sessions[&key].close_after_turn);

        // Stop while the switch RPC is still blocked: session goes idle immediately so deferred
        // `session/close` must run right away without waiting for the abandoned switch worker.
        cancel(&key).unwrap();
        wait_until("deferred session/close ran on Stop", 5, || {
            !state().sessions[&key].held && std::fs::read_to_string(&log).is_ok_and(|s| s.contains("CLOSE"))
        });
        assert!(!state().sessions[&key].close_after_turn);

        std::fs::write(&set_gate, "go").unwrap();
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn stop_reserves_session_until_cancel_written_so_next_prompt_arrives_after_cancel() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-stop-reserves-until-cancel-written";
        let dir = store::test_dir(acct);
        let key = key_of(Harness::Antigravity, acct, "s1");

        let log = dir.join("cancel-order.log");
        let saw_set = dir.join("saw_set");
        let read_gate = dir.join("read_gate");
        let opts = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;
        let script = format!(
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
        *'"method":"test/pad"'*)
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{}}}}"
            ;;
        *'"id":99,'*|*'"id":99}}'*)
            printf 'PERM_CANCEL\n' >> '{log}'
            ;;
        *'"method":"session/cancel"'*)
            printf 'CANCEL\n' >> '{log}'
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
            gate = read_gate.display(),
            opts = opts.replace('"', r#"\""#),
        );
        let ag = stand_in(acct, &script, &dir);
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                pending_model: Some("opus".into()),
                options: serde_json::from_str(opts).unwrap(),
                ..Default::default()
            },
        );
        queue::flush_queued(ag.clone(), key.clone());
        wait_until("switch worker parked in adapter before read_gate", 5, || saw_set.exists());
        set(&key, |h| {
            h.autonomous_busy = true;
            h.permissions.push(Permission {
                rpc: json!(99),
                tool_call: "tc1".into(),
                label: "Bash".into(),
                input: None,
                options: vec![],
                plan: false,
                answering: false,
                asked_at: 1000,
                form: None,
                link: None,
            });
        });

        // Hold the adapter's stdin writer lock with a 1 MiB write while `cancel(&key)` tries to
        // write the permission cancellation + `session/cancel`.
        let link = ag.client.link();
        let entered = Arc::new(AtomicBool::new(false));
        let entered_c = entered.clone();
        let holder = std::thread::spawn(move || {
            link.start_request_if("test/pad", json!({ "pad": "x".repeat(1 << 20) }), None, || {
                entered_c.store(true, Ordering::SeqCst);
                true
            })
        });
        wait_until("holder occupies stdin writer", 10, || entered.load(Ordering::SeqCst));

        let key_stop = key.clone();
        let stopper = std::thread::spawn(move || cancel(&key_stop));
        wait_until("cancel_begin incremented cancelling while cancel_finish waits on stdin", 5, || {
            state().sessions[&key].cancelling > 0
        });

        // A successor `send` arriving while Stop is still answering permissions/cancelling must
        // queue instead of starting a new prompt ahead of `session/cancel`.
        let a_cfg = account(acct, "antigravity");
        let sent = send(&a_cfg, &key, "Successor prompt after Stop", None).unwrap();
        assert!(sent.queued.is_some(), "send while cancelling > 0 must queue behind Stop");

        std::fs::write(&read_gate, "go").unwrap();
        let _ = holder.join();
        stopper.join().unwrap().unwrap();
        wait_until("successor prompt completes after cancel", 5, || {
            !state().sessions[&key].running
                && state().sessions[&key].cancelling == 0
                && std::fs::read_to_string(&log).is_ok_and(|s| s.lines().count() >= 3)
        });
        let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
        assert_eq!(lines.len(), 3, "expected PERM_CANCEL, CANCEL, PROMPT in order: {lines:?}");
        assert_eq!(lines[0], "PERM_CANCEL");
        assert_eq!(lines[1], "CANCEL");
        assert!(lines[2].contains("Successor prompt after Stop"));
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn failed_pause_write_during_carry_on_stop_still_finishes_cancel_and_close_and_keeps_retry() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-failed-pause-write-still-finishes-cancel-close";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");

        // Make `hosted.json` unwritable by placing a directory at its path.
        std::fs::create_dir_all(&hosted_path).unwrap();

        let log = dir.join("failed-pause.log");
        let script = format!(
            r#"
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"id":77,'*|*'"id":77}}'*) printf 'PERM_CANCEL\n' >> '{log}' ;;
        *'"method":"session/cancel"'*) printf 'CANCEL\n' >> '{log}' ;;
        *'"method":"session/close"'*)
            printf 'CLOSE\n' >> '{log}'
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{}}}}"
            ;;
    esac
done
"#,
            log = log.display(),
        );
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "close": {} } });
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                running: true,
                autonomous_busy: true,
                close_after_turn: true,
                recovering_cut: Some(1000),
                turn: Some(Claim::default()),
                permissions: vec![Permission {
                    rpc: json!(77),
                    tool_call: "tc77".into(),
                    label: "Bash".into(),
                    input: None,
                    options: vec![],
                    plan: false,
                    answering: false,
                    asked_at: 1000,
                    form: None,
                    link: None,
                }],
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );

        // First `cancel` returns Err because `hosted.json` is unwritable, yet must STILL answer
        // the permission, send `session/cancel`, run deferred `session/close`, clear `cancelling`
        // & `deleting`, and retain `unflushed_pause` for retry!
        assert!(cancel(&key).is_err(), "unwritable hosted.json must report pause write error");
        wait_until("permission cancel, session/cancel, and session/close all sent", 5, || {
            std::fs::read_to_string(&log).is_ok_and(|s| s.lines().count() >= 3)
        });
        let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
        assert_eq!(lines, vec!["PERM_CANCEL", "CANCEL", "CLOSE"]);
        {
            let h = &state().sessions[&key];
            assert_eq!(h.cancelling, 0, "cancelling must not leak on failed pause write");
            assert!(!h.teardown.is_active(), "teardown must not leak on failed pause write");
            assert!(!h.held, "deferred close must complete despite failed pause write");
            assert!(h.permissions.is_empty());
            assert!(h.unflushed_pause.is_some(), "unflushed_pause must be retained for retry");
        }

        // Repair `hosted.json` and retry `cancel(&key)` -> flushes the retained pause cleanly!
        std::fs::remove_dir_all(&hosted_path).unwrap();
        remember_in(&hosted_path, Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned())).unwrap();
        cancel(&key).unwrap();
        assert_eq!(state().sessions[&key].unflushed_pause, None, "retrying Stop after repair clears unflushed_pause");
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn autonomous_chunk_arriving_during_switch_worker_is_cancelled_on_stop() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-autonomous-chunk-during-switch-cancelled";
        let dir = store::test_dir(acct);
        let key = key_of(Harness::Antigravity, acct, "s1");

        let log = dir.join("auto-chunk.log");
        let set_gate = dir.join("set_gate");
        let opts = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;
        let script = format!(
            r#"
parent=$$
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/set_config_option"'*)
            echo '{{"jsonrpc":"2.0","method":"session/update","params":{{"sessionId":"s1","update":{{"sessionUpdate":"agent_message_chunk","content":{{"type":"text","text":"autonomous update"}}}}}}}}'
            (
                while [ ! -f '{gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
                echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts}}}}}"
            ) &
            ;;
        *'"method":"session/cancel"'*)
            printf 'CANCEL\n' >> '{log}'
            ;;
    esac
done
"#,
            log = log.display(),
            gate = set_gate.display(),
            opts = opts.replace('"', r#"\""#),
        );
        let ag = stand_in(acct, &script, &dir);
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                autonomous_busy: false,
                pending_model: Some("opus".into()),
                options: serde_json::from_str(opts).unwrap(),
                ..Default::default()
            },
        );
        queue::flush_queued(ag.clone(), key.clone());
        wait_until("agent_message_chunk during switch worker marks autonomous_busy", 5, || {
            state().sessions[&key].is_switch_worker() && state().sessions[&key].autonomous_busy
        });

        cancel(&key).unwrap();
        wait_until("adapter receives session/cancel for autonomous turn started during switch", 5, || {
            std::fs::read_to_string(&log).is_ok_and(|s| s.contains("CANCEL"))
        });

        std::fs::write(&set_gate, "go").unwrap();
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn idle_switch_reply_does_not_erase_newer_model_or_effort_queued_during_prompt() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let opts = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"},{"value":"haiku"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"low"},{"value":"medium"},{"value":"high"}]}]"#;

        // Part A: Model race (idle `opus` reply must not erase newer queued `haiku`).
        {
            let acct = "test-idle-model-reply-keeps-newer-queued";
            let dir = store::test_dir(acct);
            let key = key_of(Harness::Antigravity, acct, "s1");
            let log = dir.join("model-race.log");
            let saw_opus = dir.join("saw_opus");
            let opus_gate = dir.join("opus_gate");
            let saw_prompt = dir.join("saw_prompt");
            let prompt_gate = dir.join("prompt_gate");
            let script = format!(
                r#"
parent=$$
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/set_config_option"'*)
            printf 'SET:%s\n' "$line" >> '{log}'
            case "$line" in
                *'"value":"opus"'*)
                    : > '{saw_op}'
                    (
                        while [ ! -f '{op_gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
                        echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts}}}}}"
                    ) &
                    ;;
                *)
                    echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts}}}}}"
                    ;;
            esac
            ;;
        *'"method":"session/prompt"'*)
            printf 'PROMPT\n' >> '{log}'
            : > '{saw_p}'
            (
                while [ ! -f '{p_gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
                echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
            ) &
            ;;
    esac
done
"#,
                log = log.display(),
                saw_op = saw_opus.display(),
                op_gate = opus_gate.display(),
                saw_p = saw_prompt.display(),
                p_gate = prompt_gate.display(),
                opts = opts.replace('"', r#"\""#),
            );
            let ag = stand_in(acct, &script, &dir);
            state().sessions.insert(
                key.clone(),
                Hosted {
                    account: acct.into(),
                    id: "s1".into(),
                    cwd: dir.to_string_lossy().into_owned(),
                    loaded: true,
                    held: true,
                    options: serde_json::from_str(opts).unwrap(),
                    ..Default::default()
                },
            );
            let a_cfg = account(acct, "antigravity");
            let (a_bg, k_bg) = (a_cfg.clone(), key.clone());
            let idle_sw = std::thread::spawn(move || switch(&a_bg, &k_bg, Switch::Model("opus"), None));
            wait_until("first idle model switch in flight", 5, || saw_opus.exists());

            assert!(send(&a_cfg, &key, "Turn 1", None).unwrap().queued.is_none());
            wait_until("Turn 1 active", 5, || saw_prompt.exists());
            assert_eq!(switch(&a_cfg, &key, Switch::Model("haiku"), None).unwrap(), Switched::Queued);

            std::fs::write(&opus_gate, "go").unwrap();
            assert_eq!(idle_sw.join().unwrap().unwrap(), Switched::Superseded);
            assert_eq!(state().sessions[&key].pending_model.as_deref(), Some("haiku"), "older idle switch reply must not erase newer queued model");

            std::fs::write(&prompt_gate, "go").unwrap();
            wait_until("newer haiku model applied after Turn 1", 5, || {
                !state().sessions[&key].running && std::fs::read_to_string(&log).is_ok_and(|s| s.contains("\"value\":\"haiku\""))
            });
            drop(ag);
            cleanup(acct, &key, &dir);
        }

        // Part B: Effort race (idle `high` reply must not erase newer queued `low`).
        {
            let acct = "test-idle-effort-reply-keeps-newer-queued";
            let dir = store::test_dir(acct);
            let key = key_of(Harness::Antigravity, acct, "s1");
            let log = dir.join("effort-race.log");
            let saw_high = dir.join("saw_high");
            let high_gate = dir.join("high_gate");
            let saw_prompt = dir.join("saw_prompt");
            let prompt_gate = dir.join("prompt_gate");
            let script = format!(
                r#"
parent=$$
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/set_config_option"'*)
            printf 'SET:%s\n' "$line" >> '{log}'
            case "$line" in
                *'"value":"high"'*)
                    : > '{saw_hi}'
                    (
                        while [ ! -f '{hi_gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
                        echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts}}}}}"
                    ) &
                    ;;
                *)
                    echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts}}}}}"
                    ;;
            esac
            ;;
        *'"method":"session/prompt"'*)
            printf 'PROMPT\n' >> '{log}'
            : > '{saw_p}'
            (
                while [ ! -f '{p_gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
                echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
            ) &
            ;;
    esac
done
"#,
                log = log.display(),
                saw_hi = saw_high.display(),
                hi_gate = high_gate.display(),
                saw_p = saw_prompt.display(),
                p_gate = prompt_gate.display(),
                opts = opts.replace('"', r#"\""#),
            );
            let ag = stand_in(acct, &script, &dir);
            state().sessions.insert(
                key.clone(),
                Hosted {
                    account: acct.into(),
                    id: "s1".into(),
                    cwd: dir.to_string_lossy().into_owned(),
                    loaded: true,
                    held: true,
                    options: serde_json::from_str(opts).unwrap(),
                    ..Default::default()
                },
            );
            let a_cfg = account(acct, "antigravity");
            let (a_bg, k_bg) = (a_cfg.clone(), key.clone());
            let idle_sw = std::thread::spawn(move || switch(&a_bg, &k_bg, Switch::Effort("high"), None));
            wait_until("first idle effort switch in flight", 5, || saw_high.exists());

            assert!(send(&a_cfg, &key, "Turn 1", None).unwrap().queued.is_none());
            wait_until("Turn 1 active", 5, || saw_prompt.exists());
            assert_eq!(switch(&a_cfg, &key, Switch::Effort("low"), None).unwrap(), Switched::Queued);

            std::fs::write(&high_gate, "go").unwrap();
            assert_eq!(idle_sw.join().unwrap().unwrap(), Switched::Superseded);
            assert_eq!(state().sessions[&key].pending_effort.as_deref(), Some("low"), "older idle effort reply must not erase newer queued effort");

            std::fs::write(&prompt_gate, "go").unwrap();
            wait_until("newer low effort applied after Turn 1", 5, || {
                !state().sessions[&key].running && std::fs::read_to_string(&log).is_ok_and(|s| s.contains("\"value\":\"low\""))
            });
            drop(ag);
            cleanup(acct, &key, &dir);
        }
    }

    #[test]
    fn explicit_switch_after_failed_lookup_and_account_repair_applies_immediately() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-switch-after-failed-lookup-repair";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");
        remember_in(&hosted_path, Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned())).unwrap();

        let cold = load_remembered_in(&hosted_path, 2000)[0].clone().into_hosted(2000);
        state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold });
        let carried = HandedRecoveredQueue {
            key: key.clone(),
            account: acct.into(),
            id: "s1".into(),
            cwd: dir.to_string_lossy().into_owned(),
            dispatch_idle_priority: true,
            pending_model: Some("opus".into()),
            ..Default::default()
        };
        assert_eq!(handover::take_over_recovered_queues_with(vec![carried], false), 1);

        // Account lookup fails -> worker removes itself while leaving `h.dispatch_idle = true`.
        assert_eq!(
            handover::flush_deferred_idle_dispatches_with(|a| a == acct, |_, _| Err(anyhow!("account temporarily missing"))),
            1
        );
        wait_until("failed lookup removed worker and kept dispatch_idle", 5, || {
            !handover::has_active_idle_dispatch(&key) && state().sessions[&key].error.is_some()
        });
        assert!(state().sessions[&key].dispatch_idle);

        // Seed an outstanding `pending_turn_mark` alongside the failed-lookup snapshot so we can
        // verify explicit switch reconciles stale switches in `UNFLUSHED_QUEUES` while preserving
        // any unflushed turn mark across close and a second handover.
        {
            let mut snap = super::super::remember::snapshot_unflushed_queues(|a| a == acct).into_iter().next().expect("failed lookup recorded unflushed snapshot");
            snap.pending_turn_mark = Some((2000, super::super::TurnMark::Done));
            snap.clear_turn_began = Some(2000);
            super::super::remember::record_unflushed_queue(snap);
        }

        // User repairs account and switches model -> must apply immediately (`Switched::Now`), NOT
        // return `Switched::Queued` with nobody left to apply it!
        let log = dir.join("repaired-switch.log");
        let opts = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"},{"value":"haiku"}]}]"#;
        let opts_haiku = r#"[{"id":"model","category":"model","currentValue":"haiku","options":[{"value":"sonnet"},{"value":"opus"},{"value":"haiku"}]}]"#;
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/set_config_option"'*) printf 'SET:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/close"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{}}}}";; esac; done"#,
            opts.replace('"', r#"\""#),
            log.display(),
            opts_haiku.replace('"', r#"\""#),
        );
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {}, "close": {} } });
        let a_cfg = account(acct, "antigravity");
        assert_eq!(switch(&a_cfg, &key, Switch::Model("haiku"), None).unwrap(), Switched::Now);
        assert!(std::fs::read_to_string(&log).unwrap().contains("\"value\":\"haiku\""));
        assert!(!state().sessions[&key].dispatch_idle);

        // Close session and run a second handover: the reconciled snapshot must preserve the
        // outstanding `TurnMark::Done`, must NOT carry stale `"opus"`, and must NOT arm idle dispatch.
        assert!(super::super::release::close(&key, Harness::Antigravity).unwrap());
        let (_handed, recovered2) = handover::hand_over_with(|a| a == acct);
        assert_eq!(recovered2.len(), 1, "preserved turn mark stays carried across handover");
        assert_eq!(recovered2[0].pending_turn_mark, Some((2000, super::super::TurnMark::Done)));
        assert_eq!(recovered2[0].pending_model, None, "superseded opus selection must NOT survive in UNFLUSHED_QUEUES");
        assert!(!recovered2[0].dispatch_idle_priority, "reconciled snapshot must NOT re-arm idle dispatch");

        // When no turn mark or queue remains, explicit switch removes the UNFLUSHED_QUEUES entry completely.
        let ag2 = stand_in(acct, &script, &dir);
        *ag2.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {}, "close": {} } });
        {
            let mut snap = recovered2[0].clone();
            snap.pending_turn_mark = None;
            snap.clear_turn_began = None;
            snap.pending_model = Some("opus".into());
            snap.dispatch_idle_priority = true;
            super::super::remember::record_unflushed_queue(snap);
        }
        assert_eq!(switch(&a_cfg, &key, Switch::Model("sonnet"), None).unwrap(), Switched::Now);
        assert!(super::super::remember::snapshot_unflushed_queues(|a| a == acct).is_empty(), "empty reconciled snapshot must be removed");
        drop((ag, ag2));
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn unloaded_cached_non_default_model_reselected_during_lookup_is_queued_and_reapplied() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-unloaded-cached-model-reselected-during-lookup";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");
        remember_in(&hosted_path, Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned())).unwrap();

        let opts_cached_opus = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;
        let opts_resumed_default = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;
        let log = dir.join("cached-reselect.log");
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) printf 'RESUME\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/set_config_option"'*) printf 'SET:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            log.display(),
            opts_resumed_default.replace('"', r#"\""#),
            log.display(),
            opts_cached_opus.replace('"', r#"\""#),
            log.display(),
        );
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let cold = load_remembered_in(&hosted_path, 2000)[0].clone().into_hosted(2000);
        // Unloaded session retains stale cached `currentValue: "opus"` from previous adapter.
        state().sessions.insert(
            key.clone(),
            Hosted {
                loaded: false,
                held: false,
                options: serde_json::from_str(opts_cached_opus).unwrap(),
                remembered_file: Some(hosted_path.clone()),
                ..cold
            },
        );
        let msg = queue::make_as(crate::send::by_codealong("Prompt needing opus"), Some(QueueAuthor::Codealong));
        let carried = HandedRecoveredQueue {
            key: key.clone(),
            account: acct.into(),
            id: "s1".into(),
            cwd: dir.to_string_lossy().into_owned(),
            queue: vec![msg],
            dispatch_idle_priority: true,
            ..Default::default()
        };
        assert_eq!(handover::take_over_recovered_queues_with(vec![carried], false), 1);

        let a_cfg = account(acct, "antigravity");
        let a_lookup = a_cfg.clone();
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let release_rx = std::sync::Mutex::new(release_rx);
        assert_eq!(
            handover::flush_deferred_idle_dispatches_with(
                |a| a == acct,
                move |_, _| {
                    let _ = entered_tx.send(());
                    let _ = release_rx.lock().unwrap().recv_timeout(Duration::from_secs(5));
                    Ok(a_lookup.clone())
                },
            ),
            1
        );
        entered_rx.recv_timeout(Duration::from_secs(5)).expect("lookup entered");

        // Selecting cached non-default `"opus"` while unloaded must return `Queued` (not `Unchanged`),
        // so after `session/resume` resets to default `"sonnet"`, `"opus"` is explicitly re-applied.
        assert_eq!(switch(&a_cfg, &key, Switch::Model("opus"), None).unwrap(), Switched::Queued);

        let _ = release_tx.send(());
        wait_until("opus re-applied before prompt after resume", 5, || {
            !state().sessions[&key].running && std::fs::read_to_string(&log).is_ok_and(|s| s.lines().count() >= 3)
        });
        let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
        assert_eq!(lines.len(), 3, "expected RESUME, SET opus, PROMPT: {lines:?}");
        assert_eq!(lines[0], "RESUME");
        assert!(lines[1].starts_with("SET:") && lines[1].contains("\"value\":\"opus\""));
        assert!(lines[2].contains("Prompt needing opus"));
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn per_slot_after_prompt_ids_preserve_separate_model_and_effort_boundaries_across_handover() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-per-slot-after-prompt-boundaries";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");
        remember_in(&hosted_path, Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned())).unwrap();

        let opts = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"opus"},{"value":"sonnet"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"medium"},{"value":"high"}]}]"#;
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
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts}}}}}"
            ;;
    esac
done
"#,
            saw = saw_resume.display(),
            gate = resume_gate.display(),
            opts = opts.replace('"', r#"\""#),
        );
        let ag1 = stand_in(acct, &script1, &dir);
        *ag1.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let cold = load_remembered_in(&hosted_path, 2000)[0].clone().into_hosted(2000);
        state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold });

        // `[X, A, B]` where A has a bound model switch -> `"sonnet"`.
        let prio_x = queue::make_as("Prompt X".into(), Some(QueueAuthor::User));
        let prio_a = queue::make_as("Prompt A".into(), Some(QueueAuthor::User));
        let prio_b = queue::make_as("Prompt B".into(), Some(QueueAuthor::User));
        let carried = HandedRecoveredQueue {
            key: key.clone(),
            account: acct.into(),
            id: "s1".into(),
            cwd: dir.to_string_lossy().into_owned(),
            queue: vec![prio_x.clone(), prio_a.clone(), prio_b.clone()],
            priority_next_ids: vec![prio_x.id.clone(), prio_a.id.clone(), prio_b.id.clone()],
            dispatch_idle_priority: true,
            after_prompt_model_id: Some(prio_a.id.clone()),
            after_prompt_model: Some("sonnet".into()),
            ..Default::default()
        };
        let a_cfg = account(acct, "antigravity");
        let a_first = a_cfg.clone();
        assert_eq!(handover::take_over_recovered_queues_with(vec![carried], false), 1);
        assert_eq!(handover::flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_first.clone())), 1);
        wait_until("X parked in session/resume", 5, || saw_resume.exists());

        // While X is being picked up, user selects effort `"high"` (must apply after X, BEFORE A!).
        assert_eq!(switch(&a_cfg, &key, Switch::Effort("high"), None).unwrap(), Switched::Queued);

        // Second handover must preserve BOTH distinct prompt IDs (`A` for model, `X` for effort)!
        let (_handed2, recovered2) = handover::hand_over_with(|a| a == acct);
        assert_eq!(recovered2.len(), 1);
        assert_eq!(recovered2[0].after_prompt_model_id.as_deref(), Some(prio_a.id.as_str()));
        assert_eq!(recovered2[0].after_prompt_model.as_deref(), Some("sonnet"));
        assert_eq!(recovered2[0].after_prompt_effort_id.as_deref(), Some(prio_x.id.as_str()));
        assert_eq!(recovered2[0].after_prompt_effort.as_deref(), Some("high"));

        std::fs::write(&resume_gate, "go").unwrap();
        ag1.client.abort();
        wait_until("first pickup exited", 5, || !state().sessions[&key].running && state().sessions[&key].loading == 0);
        drop(ag1);
        state().agents.remove(acct);

        // Replacement adapter must execute: RESUME, X, SET high, A, SET sonnet, B!
        let log2 = dir.join("per-slot.log");
        let script2 = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) printf 'RESUME\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/set_config_option"'*) printf 'SET:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            log2.display(),
            opts.replace('"', r#"\""#),
            log2.display(),
            opts.replace('"', r#"\""#),
            log2.display(),
        );
        let ag2 = stand_in(acct, &script2, &dir);
        *ag2.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let cold2 = load_remembered_in(&hosted_path, 3000)[0].clone().into_hosted(3000);
        state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold2 });
        let rt: Vec<HandedRecoveredQueue> = serde_json::from_str(&serde_json::to_string(&recovered2).unwrap()).unwrap();
        assert_eq!(handover::take_over_recovered_queues_with(rt, false), 1);
        assert_eq!(handover::flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_cfg.clone())), 1);
        wait_until("X, high, A, sonnet, B all complete", 5, || {
            !state().sessions[&key].running && std::fs::read_to_string(&log2).is_ok_and(|s| s.lines().count() >= 6)
        });
        let lines: Vec<String> = std::fs::read_to_string(&log2).unwrap().lines().map(str::to_string).collect();
        assert_eq!(lines.len(), 6, "expected RESUME, X, SET high, A, SET sonnet, B: {lines:?}");
        assert_eq!(lines[0], "RESUME");
        assert!(lines[1].contains("Prompt X"));
        assert!(lines[2].starts_with("SET:") && lines[2].contains("\"value\":\"high\""));
        assert!(lines[3].contains("Prompt A"));
        assert!(lines[4].starts_with("SET:") && lines[4].contains("\"value\":\"sonnet\""));
        assert!(lines[5].contains("Prompt B"));
        drop(ag2);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn send_queued_during_stop_while_resume_in_flight_runs_when_resume_finishes() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-send-queued-during-stop-while-resume-in-flight";
        let dir = store::test_dir(acct);
        let key = key_of(Harness::Antigravity, acct, "s1");

        let saw_resume = dir.join("saw-resume");
        let resume_gate = dir.join("resume.gate");
        let log = dir.join("stop-resume.log");
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) : > '{}'; (while [ ! -f '{}' ]; do sleep 0.02; done; printf 'RESUME\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":[]}}}}") & ;; *'"method":"session/cancel"'*) printf 'CANCEL\n' >> '{}';; *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            saw_resume.display(),
            resume_gate.display(),
            log.display(),
            log.display(),
            log.display(),
        );
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        // Unloaded session with autonomous work active so Stop while `session/resume` runs will
        // send `session/cancel` (`h.cancelling > 0`) after clearing the resuming turn.
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: false,
                held: false,
                autonomous_busy: true,
                ..Default::default()
            },
        );
        let a_cfg = account(acct, "antigravity");
        let a_bg = a_cfg.clone();
        let key_bg = key.clone();
        let first_send = std::thread::spawn(move || super::super::send(&a_bg, &key_bg, "Cancelled during resume", None));
        wait_until("first send parked in session/resume", 5, || saw_resume.exists() && state().sessions[&key].loading > 0);

        // Simulate an out-of-turn permission / autonomous activity present when Stop runs during
        // `session/resume` so Stop writes `session/cancel` (`h.cancelling > 0`), and a successor
        // send arrives while Stop is running (`h.loading > 0`).
        set(&key, |h| h.autonomous_busy = true);
        super::super::cancel(&key).unwrap();
        wait_until("session/cancel written while resume still held", 5, || {
            state().sessions[&key].cancelling == 0 && std::fs::read_to_string(&log).is_ok_and(|s| s.contains("CANCEL"))
        });
        // Queue successor as if accepted while `h.cancelling > 0` before `session/resume` finished.
        set(&key, |h| {
            assert!(h.loading > 0 && !h.running);
            queue::enqueue(h, "Successor accepted during Stop".into(), Some(QueueAuthor::User));
        });

        // Release `session/resume`: first send aborts (`Stopped before it was sent.`), drops its
        // final `Loading` guard, and `Loading::drop` dispatches the queued successor!
        std::fs::write(&resume_gate, "go").unwrap();
        assert!(first_send.join().unwrap().is_err());
        wait_until("queued successor delivered after resume finishes", 5, || {
            !state().sessions[&key].running && std::fs::read_to_string(&log).is_ok_and(|s| s.contains("Successor accepted during Stop"))
        });
        let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
        assert!(lines.iter().any(|l| l == "CANCEL"));
        assert!(lines.iter().any(|l| l == "RESUME"));
        assert!(lines.iter().any(|l| l.contains("Successor accepted during Stop")));
        assert!(!lines.iter().any(|l| l.contains("Cancelled during resume")));
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn reselecting_original_model_and_effort_while_idle_switch_pending_queues_and_restores() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));

        // Part A: Model Sonnet -> Opus (held), prompt starts, reselect Sonnet -> must queue and restore Sonnet!
        {
            let acct = "test-reselect-original-model-during-idle-rpc";
            let dir = store::test_dir(acct);
            let key = key_of(Harness::Antigravity, acct, "s1");

            let saw_opus = dir.join("saw-opus");
            let opus_gate = dir.join("opus.gate");
            let saw_prompt = dir.join("saw-prompt");
            let prompt_gate = dir.join("prompt.gate");
            let log = dir.join("model-reselect.log");
            let opts_sonnet = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;
            let opts_opus = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;
            let script = format!(
                r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"value":"opus"'*) : > '{}'; printf 'SET:opus\n' >> '{}'; (while [ ! -f '{}' ]; do sleep 0.02; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}") & ;; *'"value":"sonnet"'*) printf 'SET:sonnet\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/prompt"'*) : > '{}'; printf 'PROMPT\n' >> '{}'; (while [ ! -f '{}' ]; do sleep 0.02; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}") & ;; esac; done"#,
                saw_opus.display(),
                log.display(),
                opus_gate.display(),
                opts_opus.replace('"', r#"\""#),
                log.display(),
                opts_sonnet.replace('"', r#"\""#),
                saw_prompt.display(),
                log.display(),
                prompt_gate.display(),
            );
            let ag = stand_in(acct, &script, &dir);
            state().sessions.insert(
                key.clone(),
                Hosted {
                    account: acct.into(),
                    id: "s1".into(),
                    cwd: dir.to_string_lossy().into_owned(),
                    loaded: true,
                    held: true,
                    options: serde_json::from_str(opts_sonnet).unwrap(),
                    ..Default::default()
                },
            );
            let a_cfg = account(acct, "antigravity");
            let a_idle = a_cfg.clone();
            let key_idle = key.clone();
            let idle_thread = std::thread::spawn(move || switch(&a_idle, &key_idle, Switch::Model("opus"), None));
            wait_until("idle opus RPC in flight", 5, || saw_opus.exists());

            // Start a running prompt while the idle Opus RPC is still pending, then reselect Sonnet.
            super::super::send(&a_cfg, &key, "Turn during pending idle switch", None).unwrap();
            wait_until("prompt running while opus still pending", 5, || saw_prompt.exists() && state().sessions[&key].running);
            assert_eq!(
                switch(&a_cfg, &key, Switch::Model("sonnet"), None).unwrap(),
                Switched::Queued,
                "reselecting original Sonnet while idle Opus RPC is pending must return Queued, not Unchanged"
            );

            // Release Opus reply first, then let the prompt finish -> queued Sonnet must win!
            std::fs::write(&opus_gate, "go").unwrap();
            assert_eq!(idle_thread.join().unwrap().unwrap(), Switched::Superseded);
            assert_eq!(state().sessions[&key].pending_model.as_deref(), Some("sonnet"));
            std::fs::write(&prompt_gate, "go").unwrap();
            wait_until("turn finishes and restores sonnet", 5, || {
                !state().sessions[&key].running && current_option(&state().sessions[&key].options, "model").as_deref() == Some("sonnet")
            });
            assert_eq!(state().sessions[&key].pending_model, None);
            assert_eq!(state().sessions[&key].idle_switch_target.0, None);
            drop(ag);
            cleanup(acct, &key, &dir);
        }

        // Part B: Effort medium -> high (held), prompt starts, reselect medium -> must queue and restore medium!
        {
            let acct = "test-reselect-original-effort-during-idle-rpc";
            let dir = store::test_dir(acct);
            let key = key_of(Harness::Antigravity, acct, "s1");

            let saw_high = dir.join("saw-high");
            let high_gate = dir.join("high.gate");
            let saw_prompt = dir.join("saw-prompt");
            let prompt_gate = dir.join("prompt.gate");
            let opts_med = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"medium"},{"value":"high"}]}]"#;
            let opts_high = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"}]},{"id":"thought_level","category":"thought_level","currentValue":"high","options":[{"value":"medium"},{"value":"high"}]}]"#;
            let script = format!(
                r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"value":"high"'*) : > '{}'; (while [ ! -f '{}' ]; do sleep 0.02; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}") & ;; *'"value":"medium"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/prompt"'*) : > '{}'; (while [ ! -f '{}' ]; do sleep 0.02; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}") & ;; esac; done"#,
                saw_high.display(),
                high_gate.display(),
                opts_high.replace('"', r#"\""#),
                opts_med.replace('"', r#"\""#),
                saw_prompt.display(),
                prompt_gate.display(),
            );
            let ag = stand_in(acct, &script, &dir);
            state().sessions.insert(
                key.clone(),
                Hosted {
                    account: acct.into(),
                    id: "s1".into(),
                    cwd: dir.to_string_lossy().into_owned(),
                    loaded: true,
                    held: true,
                    options: serde_json::from_str(opts_med).unwrap(),
                    ..Default::default()
                },
            );
            let a_cfg = account(acct, "antigravity");
            let a_idle = a_cfg.clone();
            let key_idle = key.clone();
            let idle_thread = std::thread::spawn(move || switch(&a_idle, &key_idle, Switch::Effort("high"), None));
            wait_until("idle high effort RPC in flight", 5, || saw_high.exists());

            super::super::send(&a_cfg, &key, "Turn during pending idle effort", None).unwrap();
            wait_until("prompt running while high effort still pending", 5, || saw_prompt.exists() && state().sessions[&key].running);
            assert_eq!(
                switch(&a_cfg, &key, Switch::Effort("medium"), None).unwrap(),
                Switched::Queued,
                "reselecting original medium effort while idle high RPC is pending must return Queued"
            );

            std::fs::write(&high_gate, "go").unwrap();
            assert_eq!(idle_thread.join().unwrap().unwrap(), Switched::Superseded);
            assert_eq!(state().sessions[&key].pending_effort.as_deref(), Some("medium"));
            std::fs::write(&prompt_gate, "go").unwrap();
            wait_until("turn finishes and restores medium effort", 5, || {
                !state().sessions[&key].running && current_option(&state().sessions[&key].options, "thought_level").as_deref() == Some("medium")
            });
            assert_eq!(state().sessions[&key].pending_effort, None);
            assert_eq!(state().sessions[&key].idle_switch_target.1, None);
            drop(ag);
            cleanup(acct, &key, &dir);
        }
    }

    #[test]
    fn unloaded_session_defers_model_and_effort_validation_until_resume() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-unloaded-defers-validation-until-resume";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");
        remember_in(&hosted_path, Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned())).unwrap();

        // Stale cached options only list `sonnet` / `medium`, whereas the replacement adapter
        // offers `gpt-6-new` and `xhigh` upon `session/resume`.
        let stale_opts = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"medium"}]}]"#;
        let resumed_opts = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"gpt-6-new"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"medium"},{"value":"xhigh"}]}]"#;
        let opts_after_model = r#"[{"id":"model","category":"model","currentValue":"gpt-6-new","options":[{"value":"sonnet"},{"value":"gpt-6-new"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"medium"},{"value":"xhigh"}]}]"#;
        let opts_after_effort = r#"[{"id":"model","category":"model","currentValue":"gpt-6-new","options":[{"value":"sonnet"},{"value":"gpt-6-new"}]},{"id":"thought_level","category":"thought_level","currentValue":"xhigh","options":[{"value":"medium"},{"value":"xhigh"}]}]"#;

        let log = dir.join("deferred-validate.log");
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) printf 'RESUME\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"value":"gpt-6-new"'*) printf 'SET:gpt-6-new\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"value":"xhigh"'*) printf 'SET:xhigh\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/prompt"'*) printf 'PROMPT\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            log.display(),
            resumed_opts.replace('"', r#"\""#),
            log.display(),
            opts_after_model.replace('"', r#"\""#),
            log.display(),
            opts_after_effort.replace('"', r#"\""#),
            log.display(),
        );
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let cold = load_remembered_in(&hosted_path, 2000)[0].clone().into_hosted(2000);
        state().sessions.insert(
            key.clone(),
            Hosted {
                loaded: false,
                held: false,
                options: serde_json::from_str(stale_opts).unwrap(),
                remembered_file: Some(hosted_path.clone()),
                ..cold
            },
        );
        let msg = queue::make_as(crate::send::by_codealong("Prompt after replacement resume"), Some(QueueAuthor::Codealong));
        let carried = HandedRecoveredQueue {
            key: key.clone(),
            account: acct.into(),
            id: "s1".into(),
            cwd: dir.to_string_lossy().into_owned(),
            queue: vec![msg],
            dispatch_idle_priority: true,
            ..Default::default()
        };
        assert_eq!(handover::take_over_recovered_queues_with(vec![carried], false), 1);

        let a_cfg = account(acct, "antigravity");
        // While unloaded and parked in recovery, BOTH an effort AND a model offered only by the
        // replacement adapter must queue without rejecting against stale cached `h.options`!
        assert_eq!(switch(&a_cfg, &key, Switch::Effort("xhigh"), None).unwrap(), Switched::Queued);
        assert_eq!(switch(&a_cfg, &key, Switch::Model("gpt-6-new"), None).unwrap(), Switched::Queued);

        assert_eq!(handover::flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_cfg.clone())), 1);
        wait_until("replacement resumes and applies new model + effort before prompt", 5, || {
            !state().sessions[&key].running && std::fs::read_to_string(&log).is_ok_and(|s| s.lines().count() >= 4)
        });
        let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
        assert_eq!(lines, vec!["RESUME", "SET:gpt-6-new", "SET:xhigh", "PROMPT"]);
        assert_eq!(current_option(&state().sessions[&key].options, "model").as_deref(), Some("gpt-6-new"));
        assert_eq!(current_option(&state().sessions[&key].options, "thought_level").as_deref(), Some("xhigh"));
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn reselecting_model_preserves_unflushed_empty_snapshot_so_stale_disk_draft_does_not_reappear() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-reselect-keeps-unflushed-empty-snapshot";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");

        // Disk still has a stale transient `returned` draft for an already-delivered prompt.
        let mut r = Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned());
        let stale_draft = crate::model::QueuedMessage::new("delivered-1", 1500, "Already delivered prompt");
        r.returned = vec![stale_draft.clone()];
        remember_in(&hosted_path, r).unwrap();

        let opts = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/set_config_option"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; esac; done"#,
            opts.replace('"', r#"\""#),
        );
        let ag = stand_in(acct, &script, &dir);
        // Simulate `resolve_starting_sent` having cleared `h.returned` in memory while its disk
        // write failed (`h.unflushed_queue == true` and empty snapshot in `UNFLUSHED_QUEUES`).
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                unflushed_queue: true,
                options: serde_json::from_str(opts).unwrap(),
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        super::super::remember::record_unflushed_queue(HandedRecoveredQueue {
            key: key.clone(),
            account: acct.into(),
            id: "s1".into(),
            cwd: dir.to_string_lossy().into_owned(),
            ..Default::default()
        });

        // Reselecting the current model reconciles switches but MUST keep the empty dirty snapshot!
        let a_cfg = account(acct, "antigravity");
        assert_eq!(switch(&a_cfg, &key, Switch::Model("sonnet"), None).unwrap(), Switched::Now);
        assert!(
            super::super::remember::has_unflushed_queue(&key),
            "empty snapshot with h.unflushed_queue == true must NOT be erased by reconcile_unflushed_switches_locked"
        );

        // Detach the adapter without flushing (e.g. adapter exited while disk was unwritable):
        // handover must carry the empty `UNFLUSHED_QUEUES` snapshot in `recovered`, and takeover
        // against the stale disk file clears the stale draft in memory and on disk.
        state().agents.remove(acct);
        set(&key, |h| {
            h.loaded = false;
            h.held = false;
        });
        drop(ag);
        let (_handed, recovered) = handover::hand_over_with(|a| a == acct);
        assert_eq!(recovered.len(), 1);
        assert!(recovered[0].returned.is_empty());

        let cold = load_remembered_in(&hosted_path, 2000)[0].clone().into_hosted(2000);
        assert_eq!(cold.returned.len(), 1, "disk still held the stale draft before recovered takeover");
        state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold });
        assert_eq!(handover::take_over_recovered_queues_with(recovered, false), 1);
        assert!(state().sessions[&key].returned.is_empty(), "recovered empty snapshot must clear stale draft");
        let disk_after = load_remembered_in(&hosted_path, 2500);
        assert!(disk_after[0].returned.is_empty(), "checked write must clear stale draft on hosted.json too");
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn stop_during_loaded_switch_worker_retires_claim_so_new_model_applies_without_prompt() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-stop-switch-worker-retires-claim-for-new-model";
        let dir = store::test_dir(acct);
        let key = key_of(Harness::Antigravity, acct, "s1");

        let saw_opus = dir.join("saw_opus");
        let opus_gate = dir.join("opus.gate");
        let log = dir.join("stop-switch.log");
        let opts_sonnet = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"},{"value":"haiku"}]}]"#;
        let opts_opus = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"sonnet"},{"value":"opus"},{"value":"haiku"}]}]"#;
        let opts_haiku = r#"[{"id":"model","category":"model","currentValue":"haiku","options":[{"value":"sonnet"},{"value":"opus"},{"value":"haiku"}]}]"#;
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"value":"opus"'*) : > '{}'; (while [ ! -f '{}' ]; do sleep 0.02; done; printf 'OPUS_DONE\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}") & ;; *'"value":"haiku"'*) printf 'SET:haiku\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; esac; done"#,
            saw_opus.display(),
            opus_gate.display(),
            log.display(),
            opts_opus.replace('"', r#"\""#),
            log.display(),
            opts_haiku.replace('"', r#"\""#),
        );
        let ag = stand_in(acct, &script, &dir);
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                pending_model: Some("opus".into()),
                options: serde_json::from_str(opts_sonnet).unwrap(),
                ..Default::default()
            },
        );
        queue::flush_queued(ag.clone(), key.clone());
        wait_until("loaded switch worker blocked in opus RPC", 5, || saw_opus.exists());

        // Stop the switch worker while its opus RPC is still held -> retires the stopped claim.
        super::super::cancel(&key).unwrap();
        assert!(!handover::has_active_idle_dispatch(&key), "Stop must retire stopped worker's IDLE_DISPATCHES record");

        // Select haiku BEFORE opus replies -> must take effect immediately without another prompt!
        let a_cfg = account(acct, "antigravity");
        assert_eq!(switch(&a_cfg, &key, Switch::Model("haiku"), None).unwrap(), Switched::Now);
        assert_eq!(current_option(&state().sessions[&key].options, "model").as_deref(), Some("haiku"));
        assert_eq!(state().sessions[&key].pending_model, None);

        // Now release the old opus reply -> old worker settles as Lost and must NOT clobber haiku!
        std::fs::write(&opus_gate, "go").unwrap();
        wait_until("old opus reply drained", 5, || std::fs::read_to_string(&log).is_ok_and(|s| s.contains("OPUS_DONE")));
        std::thread::sleep(Duration::from_millis(60));
        assert_eq!(current_option(&state().sessions[&key].options, "model").as_deref(), Some("haiku"));
        assert_eq!(state().sessions[&key].pending_model, None);
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn reversed_reply_order_stale_idle_model_and_effort_do_not_clobber_newer_queued_switch() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));

        // Part A: Queued Sonnet applies BEFORE delayed idle Opus reply returns -> board stays Sonnet!
        {
            let acct = "test-reversed-reply-order-model";
            let dir = store::test_dir(acct);
            let key = key_of(Harness::Antigravity, acct, "s1");

            let saw_opus = dir.join("saw-opus");
            let opus_gate = dir.join("opus.gate");
            let saw_prompt = dir.join("saw-prompt");
            let prompt_gate = dir.join("prompt.gate");
            let opts_sonnet = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;
            let opts_opus = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;
            let script = format!(
                r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"value":"opus"'*) : > '{}'; (while [ ! -f '{}' ]; do sleep 0.02; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}") & ;; *'"value":"sonnet"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/prompt"'*) : > '{}'; (while [ ! -f '{}' ]; do sleep 0.02; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}") & ;; esac; done"#,
                saw_opus.display(),
                opus_gate.display(),
                opts_opus.replace('"', r#"\""#),
                opts_sonnet.replace('"', r#"\""#),
                saw_prompt.display(),
                prompt_gate.display(),
            );
            let ag = stand_in(acct, &script, &dir);
            state().sessions.insert(
                key.clone(),
                Hosted {
                    account: acct.into(),
                    id: "s1".into(),
                    cwd: dir.to_string_lossy().into_owned(),
                    loaded: true,
                    held: true,
                    options: serde_json::from_str(opts_sonnet).unwrap(),
                    ..Default::default()
                },
            );
            let a_cfg = account(acct, "antigravity");
            let a_idle = a_cfg.clone();
            let key_idle = key.clone();
            let idle_thread = std::thread::spawn(move || switch(&a_idle, &key_idle, Switch::Model("opus"), None));
            wait_until("idle opus in flight", 5, || saw_opus.exists());

            super::super::send(&a_cfg, &key, "Turn before reversed reply", None).unwrap();
            wait_until("prompt running", 5, || saw_prompt.exists() && state().sessions[&key].running);
            assert_eq!(switch(&a_cfg, &key, Switch::Model("sonnet"), None).unwrap(), Switched::Queued);

            // Let prompt finish and queued Sonnet succeed FIRST, BEFORE releasing old Opus reply!
            std::fs::write(&prompt_gate, "go").unwrap();
            wait_until("queued sonnet applied", 5, || !state().sessions[&key].running && state().sessions[&key].pending_model.is_none());
            assert_eq!(current_option(&state().sessions[&key].options, "model").as_deref(), Some("sonnet"));

            std::fs::write(&opus_gate, "go").unwrap();
            assert_eq!(idle_thread.join().unwrap().unwrap(), Switched::Superseded);
            assert_eq!(
                current_option(&state().sessions[&key].options, "model").as_deref(),
                Some("sonnet"),
                "stale idle Opus reply must NOT overwrite newer applied Sonnet options"
            );
            drop(ag);
            cleanup(acct, &key, &dir);
        }

        // Part B: Queued medium effort applies BEFORE delayed idle high reply returns -> board stays medium!
        {
            let acct = "test-reversed-reply-order-effort";
            let dir = store::test_dir(acct);
            let key = key_of(Harness::Antigravity, acct, "s1");

            let saw_high = dir.join("saw-high");
            let high_gate = dir.join("high.gate");
            let saw_prompt = dir.join("saw-prompt");
            let prompt_gate = dir.join("prompt.gate");
            let opts_med = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"medium"},{"value":"high"}]}]"#;
            let opts_high = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"}]},{"id":"thought_level","category":"thought_level","currentValue":"high","options":[{"value":"medium"},{"value":"high"}]}]"#;
            let script = format!(
                r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"value":"high"'*) : > '{}'; (while [ ! -f '{}' ]; do sleep 0.02; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}") & ;; *'"value":"medium"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/prompt"'*) : > '{}'; (while [ ! -f '{}' ]; do sleep 0.02; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}") & ;; esac; done"#,
                saw_high.display(),
                high_gate.display(),
                opts_high.replace('"', r#"\""#),
                opts_med.replace('"', r#"\""#),
                saw_prompt.display(),
                prompt_gate.display(),
            );
            let ag = stand_in(acct, &script, &dir);
            state().sessions.insert(
                key.clone(),
                Hosted {
                    account: acct.into(),
                    id: "s1".into(),
                    cwd: dir.to_string_lossy().into_owned(),
                    loaded: true,
                    held: true,
                    options: serde_json::from_str(opts_med).unwrap(),
                    ..Default::default()
                },
            );
            let a_cfg = account(acct, "antigravity");
            let a_idle = a_cfg.clone();
            let key_idle = key.clone();
            let idle_thread = std::thread::spawn(move || switch(&a_idle, &key_idle, Switch::Effort("high"), None));
            wait_until("idle high effort in flight", 5, || saw_high.exists());

            super::super::send(&a_cfg, &key, "Turn before reversed effort reply", None).unwrap();
            wait_until("prompt running", 5, || saw_prompt.exists() && state().sessions[&key].running);
            assert_eq!(switch(&a_cfg, &key, Switch::Effort("medium"), None).unwrap(), Switched::Queued);

            std::fs::write(&prompt_gate, "go").unwrap();
            wait_until("queued medium applied", 5, || !state().sessions[&key].running && state().sessions[&key].pending_effort.is_none());
            assert_eq!(current_option(&state().sessions[&key].options, "thought_level").as_deref(), Some("medium"));

            std::fs::write(&high_gate, "go").unwrap();
            assert_eq!(idle_thread.join().unwrap().unwrap(), Switched::Superseded);
            assert_eq!(
                current_option(&state().sessions[&key].options, "thought_level").as_deref(),
                Some("medium"),
                "stale idle high effort reply must NOT overwrite newer applied medium options"
            );
            drop(ag);
            cleanup(acct, &key, &dir);
        }
    }

    #[test]
    fn explicit_switch_after_failed_lookup_repair_dispatches_remaining_queued_prompt() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-repair-switch-dispatches-remaining-prompt";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");
        remember_in(&hosted_path, Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned())).unwrap();

        let cold = load_remembered_in(&hosted_path, 2000)[0].clone().into_hosted(2000);
        state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold });
        let msg = queue::make_as(crate::send::by_codealong("Queued prompt waiting after account repair"), Some(QueueAuthor::Codealong));
        let carried = HandedRecoveredQueue {
            key: key.clone(),
            account: acct.into(),
            id: "s1".into(),
            cwd: dir.to_string_lossy().into_owned(),
            queue: vec![msg],
            dispatch_idle_priority: true,
            pending_model: Some("opus".into()),
            ..Default::default()
        };
        assert_eq!(handover::take_over_recovered_queues_with(vec![carried], false), 1);

        // Cold account lookup fails while BOTH `pending_model` and the queued prompt remain.
        assert_eq!(
            handover::flush_deferred_idle_dispatches_with(|a| a == acct, |_, _| Err(anyhow!("account missing"))),
            1
        );
        wait_until("failed lookup exits keeping dispatch_idle", 5, || {
            !handover::has_active_idle_dispatch(&key) && state().sessions[&key].error.is_some()
        });
        assert!(state().sessions[&key].dispatch_idle);

        // Repair account and run explicit model switch -> resumes, switches to haiku, AND then
        // `IdleSwitchGuard::drop` dispatches the remaining queued prompt on haiku!
        let log = dir.join("repair-with-prompt.log");
        let opts = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"},{"value":"haiku"}]}]"#;
        let opts_haiku = r#"[{"id":"model","category":"model","currentValue":"haiku","options":[{"value":"sonnet"},{"value":"opus"},{"value":"haiku"}]}]"#;
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) printf 'RESUME\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/set_config_option"'*) printf 'SET:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            log.display(),
            opts.replace('"', r#"\""#),
            log.display(),
            opts_haiku.replace('"', r#"\""#),
            log.display(),
        );
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let a_cfg = account(acct, "antigravity");
        assert_eq!(switch(&a_cfg, &key, Switch::Model("haiku"), None).unwrap(), Switched::Now);

        wait_until("queued prompt dispatched after explicit repair switch", 5, || {
            !state().sessions[&key].running && std::fs::read_to_string(&log).is_ok_and(|s| s.lines().count() >= 3)
        });
        let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
        assert_eq!(lines.len(), 3, "expected RESUME, SET haiku, PROMPT: {lines:?}");
        assert_eq!(lines[0], "RESUME");
        assert!(lines[1].starts_with("SET:") && lines[1].contains("\"value\":\"haiku\""));
        assert!(lines[2].contains("Queued prompt waiting after account repair"));
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    /// PR #501 review #1: Answering an out-of-turn permission while a loaded switch-only worker
    /// holds `h.running = true` must still call `mark_autonomous(h)` so `settle_switch_worker_locked`
    /// parks the queued prompt until `overlay_at` observes the harness idle.
    #[test]
    fn permission_answered_during_switch_worker_marks_autonomous_and_parks_queued_prompt() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-perm-during-switch-worker-marks-auto";
        let dir = store::test_dir(acct);
        let key = key_of(Harness::Antigravity, acct, "s1");

        let saw_opus = dir.join("saw_opus");
        let opus_gate = dir.join("opus.gate");
        let log = dir.join("perm-switch.log");
        let opts_sonnet = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;
        let opts_opus = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"value":"opus"'*) : > '{}'; (while [ ! -f '{}' ]; do sleep 0.02; done; printf 'SET:opus\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}") & ;; *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            saw_opus.display(),
            opus_gate.display(),
            log.display(),
            opts_opus.replace('"', r#"\""#),
            log.display(),
        );
        let ag = stand_in(acct, &script, &dir);
        let msg = queue::make_as(crate::send::by_codealong("Prompt waits for autonomous idle after switch+perm"), Some(queue::QueueAuthor::Codealong));
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                options: serde_json::from_str(opts_sonnet).unwrap(),
                pending_model: Some("opus".into()),
                queue: vec![msg],
                permissions: vec![super::super::Permission {
                    rpc: json!(55),
                    tool_call: "tc-55".into(),
                    label: "Approve command".into(),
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

        queue::flush_queued(ag.clone(), key.clone());
        wait_until("switch worker reached opus RPC", 5, || saw_opus.exists());
        assert!(state().sessions[&key].running && state().sessions[&key].is_switch_worker());

        // Answer out-of-turn permission while the switch worker is still holding the RPC open.
        super::super::permissions::answer(&key, "tc-55", codealong_peer::api::Answer::Allow).unwrap();
        {
            let h = &state().sessions[&key];
            assert!(h.permissions.is_empty());
            assert!(h.autonomous_busy, "answering out-of-turn permission during switch worker must mark autonomous_busy");
        }

        // Release the switch RPC -> switch completes, but queued prompt stays parked until idle!
        std::fs::write(&opus_gate, "go").unwrap();
        wait_until("switch worker settled idle with prompt parked", 5, || {
            !state().sessions[&key].running && std::fs::read_to_string(&log).is_ok_and(|l| l.contains("SET:opus"))
        });
        std::thread::sleep(Duration::from_millis(80));
        assert!(
            !std::fs::read_to_string(&log).unwrap_or_default().contains("PROMPT:"),
            "queued prompt must NOT send before autonomous turn goes idle"
        );
        assert!(handover::has_waiting_idle_dispatch(&key));

        // Overlay observes harness idle -> prompt now sends once!
        let mut s = crate::fixtures::session("s1");
        s.key = key.clone();
        s.account = acct.into();
        s.status = crate::model::Status::Idle;
        s.turn_open = false;
        let scan_after = state().sessions[&key].autonomous_at + 10;
        super::super::overlay_at(&mut s, scan_after, scan_after);
        wait_until("queued prompt sent once after autonomous idle", 5, || {
            !state().sessions[&key].running
                && std::fs::read_to_string(&log).is_ok_and(|l| l.contains("Prompt waits for autonomous idle after switch+perm"))
        });
        let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
        assert_eq!(lines.len(), 2, "expected SET:opus then PROMPT: {lines:?}");
        assert_eq!(lines[0], "SET:opus");
        assert!(lines[1].starts_with("PROMPT:"));
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    /// PR #501 review #3: Waking a sibling session via `resume_unblocked_idle_dispatches` while an
    /// explicit `options::switch` holds `set_config_option` open must NOT race and apply the old
    /// `pending_model` or send the queued prompt until the explicit switch finishes.
    #[test]
    fn sibling_wakeup_during_explicit_switch_repair_waits_for_explicit_switch_before_prompt() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-sibling-wakeup-honors-explicit-switch";
        let dir = store::test_dir(acct);
        let key = key_of(Harness::Antigravity, acct, "s1");

        let saw_haiku = dir.join("saw_haiku");
        let haiku_gate = dir.join("haiku.gate");
        let log = dir.join("sibling-race.log");
        let opts_sonnet = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"},{"value":"haiku"}]}]"#;
        let opts_haiku = r#"[{"id":"model","category":"model","currentValue":"haiku","options":[{"value":"sonnet"},{"value":"opus"},{"value":"haiku"}]}]"#;
        let opts_opus = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"sonnet"},{"value":"opus"},{"value":"haiku"}]}]"#;
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"value":"haiku"'*) : > '{}'; (while [ ! -f '{}' ]; do sleep 0.02; done; printf 'SET:haiku\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}") & ;; *'"value":"opus"'*) printf 'SET:opus\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            saw_haiku.display(),
            haiku_gate.display(),
            log.display(),
            opts_haiku.replace('"', r#"\""#),
            log.display(),
            opts_opus.replace('"', r#"\""#),
            log.display(),
        );
        let ag = stand_in(acct, &script, &dir);
        let msg = queue::make_as(crate::send::by_codealong("Prompt runs on haiku after explicit switch"), Some(queue::QueueAuthor::Codealong));
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                dispatch_idle: true,
                pending_model: Some("opus".into()),
                queue: vec![msg],
                options: serde_json::from_str(opts_sonnet).unwrap(),
                ..Default::default()
            },
        );

        // Start explicit switch to haiku and hold its RPC open.
        let a_cfg = account(acct, "antigravity");
        let k_bg = key.clone();
        let sw_thread = std::thread::spawn(move || switch(&a_cfg, &k_bg, Switch::Model("haiku"), None));
        wait_until("explicit haiku RPC reached adapter", 5, || saw_haiku.exists());

        // Sibling becoming idle triggers account-wide `resume_unblocked_idle_dispatches` while
        // `haiku` is still in flight -> MUST park behind `idle_switch_target`, not apply `opus`!
        handover::resume_unblocked_idle_dispatches(acct);
        std::thread::sleep(Duration::from_millis(80));
        assert!(!log.exists(), "sibling wakeup must NOT apply old pending opus or send prompt during explicit switch");

        // Release explicit switch -> haiku applies, old pending opus is cleared, and prompt runs!
        std::fs::write(&haiku_gate, "go").unwrap();
        assert_eq!(sw_thread.join().unwrap().unwrap(), Switched::Now);
        wait_until("prompt runs after explicit haiku switch finishes", 5, || {
            !state().sessions[&key].running
                && std::fs::read_to_string(&log).is_ok_and(|l| l.contains("Prompt runs on haiku after explicit switch"))
        });
        let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
        assert_eq!(lines.len(), 2, "expected SET:haiku then PROMPT (no stale SET:opus): {lines:?}");
        assert_eq!(lines[0], "SET:haiku");
        assert!(lines[1].starts_with("PROMPT:"));
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    /// PR #501 review #4: Overlapping explicit Model + Effort switches use independent per-slot
    /// identities so a concurrent Effort request does not keep the completing Model switch from
    /// clearing a stale `pending_model` before the queued prompt dispatches.
    #[test]
    fn overlapping_explicit_model_and_effort_switches_clear_stale_pending_model_before_queued_prompt() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-overlap-model-effort-clears-pending";
        let dir = store::test_dir(acct);
        let key = key_of(Harness::Antigravity, acct, "s1");

        let saw_haiku = dir.join("saw_haiku");
        let haiku_gate = dir.join("haiku.gate");
        let log = dir.join("overlap-model-effort.log");
        let opts_sonnet = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"},{"value":"haiku"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"medium"},{"value":"high"}]}]"#;
        let opts_haiku = r#"[{"id":"model","category":"model","currentValue":"haiku","options":[{"value":"sonnet"},{"value":"opus"},{"value":"haiku"}]},{"id":"thought_level","category":"thought_level","currentValue":"high","options":[{"value":"medium"},{"value":"high"}]}]"#;
        let opts_opus = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"sonnet"},{"value":"opus"},{"value":"haiku"}]},{"id":"thought_level","category":"thought_level","currentValue":"high","options":[{"value":"medium"},{"value":"high"}]}]"#;
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"value":"haiku"'*) : > '{}'; (while [ ! -f '{}' ]; do sleep 0.02; done; printf 'SET:haiku\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}") & ;; *'"value":"high"'*) printf 'SET:high\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"value":"opus"'*) printf 'SET:opus\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            saw_haiku.display(),
            haiku_gate.display(),
            log.display(),
            opts_haiku.replace('"', r#"\""#),
            log.display(),
            opts_haiku.replace('"', r#"\""#),
            log.display(),
            opts_opus.replace('"', r#"\""#),
            log.display(),
        );
        let ag = stand_in(acct, &script, &dir);
        let msg = queue::make_as(crate::send::by_codealong("Prompt runs on haiku+high without stale opus"), Some(queue::QueueAuthor::Codealong));
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                dispatch_idle: true,
                pending_model: Some("opus".into()),
                queue: vec![msg],
                options: serde_json::from_str(opts_sonnet).unwrap(),
                ..Default::default()
            },
        );

        let a_cfg = account(acct, "antigravity");
        let a_m = a_cfg.clone();
        let k_m = key.clone();
        let model_thread = std::thread::spawn(move || switch(&a_m, &k_m, Switch::Model("haiku"), None));
        wait_until("model switch reached adapter", 5, || saw_haiku.exists());

        // Concurrent explicit Effort request completes while Model switch is still awaiting reply.
        assert_eq!(switch(&a_cfg, &key, Switch::Effort("high"), None).unwrap(), Switched::Now);

        // Release Model switch -> stale `pending_model: opus` must be cleared and prompt dispatched!
        std::fs::write(&haiku_gate, "go").unwrap();
        assert_eq!(model_thread.join().unwrap().unwrap(), Switched::Now);
        wait_until("prompt dispatched after both overlapping switches finished", 5, || {
            !state().sessions[&key].running
                && std::fs::read_to_string(&log).is_ok_and(|l| l.contains("Prompt runs on haiku+high without stale opus"))
        });
        let log_txt = std::fs::read_to_string(&log).unwrap();
        assert!(!log_txt.contains("SET:opus"), "stale pending_model opus must NOT be applied: {log_txt}");
        assert!(log_txt.contains("SET:haiku") && log_txt.contains("SET:high"));
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    /// PR #501 review #5: Reversed write order on idle switches rejects superseded RPC writes at
    /// dispatch (`ag.request_if`), including the second RPC (`thought_level`) of a compound
    /// `<model>-<level>` switch.
    #[test]
    fn reversed_write_order_and_compound_model_reject_superseded_idle_writes_at_dispatch() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));

        // Part A: Plain same-slot reversed write order (gen 1 paused before write; gen 2 finishes first).
        {
            let acct = "test-reversed-write-order-plain";
            let dir = store::test_dir(acct);
            let key = key_of(Harness::Antigravity, acct, "s1");
            let log = dir.join("rev-plain.log");
            let opts_sonnet = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"},{"value":"haiku"}]}]"#;
            let opts_haiku = r#"[{"id":"model","category":"model","currentValue":"haiku","options":[{"value":"sonnet"},{"value":"opus"},{"value":"haiku"}]}]"#;
            let opts_opus = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"sonnet"},{"value":"opus"},{"value":"haiku"}]}]"#;
            let script = format!(
                r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"value":"haiku"'*) printf 'SET:haiku\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"value":"opus"'*) printf 'SET:opus\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; esac; done"#,
                log.display(),
                opts_haiku.replace('"', r#"\""#),
                log.display(),
                opts_opus.replace('"', r#"\""#),
            );
            let ag = stand_in(acct, &script, &dir);
            state().sessions.insert(
                key.clone(),
                Hosted {
                    account: acct.into(),
                    id: "s1".into(),
                    cwd: dir.to_string_lossy().into_owned(),
                    loaded: true,
                    held: true,
                    options: serde_json::from_str(opts_sonnet).unwrap(),
                    ..Default::default()
                },
            );

            let (paused_tx, paused_rx) = std::sync::mpsc::channel();
            let (release_tx, release_rx) = std::sync::mpsc::channel();
            set_before_idle_switch_write_hook(
                key.clone(),
                1,
                Some(Box::new(move || {
                    let _ = paused_tx.send(());
                    let _ = release_rx.recv_timeout(Duration::from_secs(5));
                })),
            );

            let a_cfg = account(acct, "antigravity");
            let a_old = a_cfg.clone();
            let k_old = key.clone();
            let old_thread = std::thread::spawn(move || switch(&a_old, &k_old, Switch::Model("opus"), None));
            paused_rx.recv_timeout(Duration::from_secs(5)).expect("gen 1 paused before write");

            // Gen 2 runs and finishes first.
            assert_eq!(switch(&a_cfg, &key, Switch::Model("haiku"), None).unwrap(), Switched::Now);
            assert_eq!(current_option(&state().sessions[&key].options, "model").as_deref(), Some("haiku"));

            // Release gen 1 -> MUST be rejected at dispatch without writing `SET:opus`!
            let _ = release_tx.send(());
            assert_eq!(old_thread.join().unwrap().unwrap(), Switched::Superseded);
            let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
            assert_eq!(lines, vec!["SET:haiku"], "superseded gen 1 must write zero RPCs: {lines:?}");
            assert_eq!(current_option(&state().sessions[&key].options, "model").as_deref(), Some("haiku"));
            drop(ag);
            cleanup(acct, &key, &dir);
        }

        // Part B: Compound `<model>-<level>` switch superseded between its 1st (`model`) and 2nd
        // (`thought_level`) RPC must NOT write the 2nd RPC.
        {
            let acct = "test-reversed-write-order-compound";
            let dir = store::test_dir(acct);
            let key = key_of(Harness::Antigravity, acct, "s1");
            let saw_base = dir.join("saw_base");
            let base_gate = dir.join("base.gate");
            let log = dir.join("rev-compound.log");
            let opts_init = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"gemini-4-neon"},{"value":"haiku"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"medium"},{"value":"xhigh"}]}]"#;
            let opts_base = r#"[{"id":"model","category":"model","currentValue":"gemini-4-neon","options":[{"value":"sonnet"},{"value":"gemini-4-neon"},{"value":"haiku"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"medium"},{"value":"xhigh"}]}]"#;
            let opts_haiku = r#"[{"id":"model","category":"model","currentValue":"haiku","options":[{"value":"sonnet"},{"value":"gemini-4-neon"},{"value":"haiku"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"medium"},{"value":"xhigh"}]}]"#;
            let script = format!(
                r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"value":"gemini-4-neon"'*) : > '{}'; (while [ ! -f '{}' ]; do sleep 0.02; done; printf 'SET:base\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}") & ;; *'"value":"xhigh"'*) printf 'SET:xhigh\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"value":"haiku"'*) printf 'SET:haiku\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; esac; done"#,
                saw_base.display(),
                base_gate.display(),
                log.display(),
                opts_base.replace('"', r#"\""#),
                log.display(),
                opts_base.replace('"', r#"\""#),
                log.display(),
                opts_haiku.replace('"', r#"\""#),
            );
            let ag = stand_in(acct, &script, &dir);
            state().sessions.insert(
                key.clone(),
                Hosted {
                    account: acct.into(),
                    id: "s1".into(),
                    cwd: dir.to_string_lossy().into_owned(),
                    loaded: true,
                    held: true,
                    options: serde_json::from_str(opts_init).unwrap(),
                    ..Default::default()
                },
            );

            let a_cfg = account(acct, "antigravity");
            let a_c = a_cfg.clone();
            let k_c = key.clone();
            let compound_thread = std::thread::spawn(move || switch(&a_c, &k_c, Switch::Model("gemini-4-neon-xhigh"), None));
            wait_until("compound 1st RPC reached adapter", 5, || saw_base.exists());

            // Newer Model("haiku") runs and finishes while compound 1st RPC is still held.
            assert_eq!(switch(&a_cfg, &key, Switch::Model("haiku"), None).unwrap(), Switched::Now);
            assert_eq!(current_option(&state().sessions[&key].options, "model").as_deref(), Some("haiku"));

            // Release compound 1st RPC reply -> 2nd RPC (`xhigh`) MUST be skipped as Stale!
            std::fs::write(&base_gate, "go").unwrap();
            assert_eq!(compound_thread.join().unwrap().unwrap(), Switched::Superseded);
            let log_txt = std::fs::read_to_string(&log).unwrap();
            assert!(!log_txt.contains("SET:xhigh"), "superseded compound 2nd RPC must NOT write: {log_txt}");
            assert_eq!(current_option(&state().sessions[&key].options, "model").as_deref(), Some("haiku"));
            drop(ag);
            cleanup(acct, &key, &dir);
        }
    }

    /// PR #505 review #1: Once `session/prompt` settles and `run_turn_loop` runs post-turn config
    /// switches, `in_prompt_turn()` is already false:
    /// - Part A: An out-of-turn permission arriving during the post-turn switch survives
    ///   `finish_turn_fields`, blocks promoting the next queued prompt, and blocks `close_after_turn`.
    /// - Part B: Answering that permission during the post-turn switch marks `autonomous_busy = true`
    ///   and keeps the next queued prompt parked until `overlay_at` observes idle.
    #[test]
    fn out_of_turn_permission_during_post_turn_switch_survives_finish_and_marks_autonomous() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let opts_sonnet = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;
        let opts_opus = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;

        for answer_during_switch in [false, true] {
            let tag = if answer_during_switch { "answered" } else { "open" };
            let acct = format!("test-505-post-turn-perm-{tag}");
            let dir = store::test_dir(&acct);
            let key = key_of(Harness::Antigravity, &acct, "s1");

            let saw_prompt1 = dir.join("saw_p1");
            let prompt1_gate = dir.join("p1.gate");
            let saw_opus = dir.join("saw_opus");
            let opus_gate = dir.join("opus.gate");
            let log = dir.join("post-turn-perm.log");
            let script = format!(
                r#"
parent=$$
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/prompt"'*)
            printf 'PROMPT:%s\n' "$line" >> '{log}'
            case "$line" in
                *'Turn 1'*)
                    : > '{saw_p1}'
                    (
                        while [ ! -f '{p1_gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
                        echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
                    ) &
                    ;;
                *)
                    echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
                    ;;
            esac
            ;;
        *'"value":"opus"'*)
            printf 'SET:opus\n' >> '{log}'
            : > '{saw_op}'
            echo '{{"jsonrpc":"2.0","id":77,"method":"session/request_permission","params":{{"sessionId":"s1","toolCall":{{"toolCallId":"tc-77","title":"Out-of-turn approval"}},"options":[{{"optionId":"allow","kind":"allow_once","name":"Allow"}}]}}}}'
            (
                while [ ! -f '{op_gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
                echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts_opus}}}}}"
            ) &
            ;;
        *'"method":"session/close"'*)
            printf 'CLOSE\n' >> '{log}'
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{}}}}"
            ;;
    esac
done
"#,
                log = log.display(),
                saw_p1 = saw_prompt1.display(),
                p1_gate = prompt1_gate.display(),
                saw_op = saw_opus.display(),
                op_gate = opus_gate.display(),
                opts_opus = opts_opus.replace('"', r#"\""#),
            );
            let ag = stand_in(&acct, &script, &dir);
            *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "close": {} } });
            state().sessions.insert(
                key.clone(),
                Hosted {
                    account: acct.clone(),
                    id: "s1".into(),
                    cwd: dir.to_string_lossy().into_owned(),
                    loaded: true,
                    held: true,
                    options: serde_json::from_str(opts_sonnet).unwrap(),
                    ..Default::default()
                },
            );

            let a_cfg = account(&acct, "antigravity");
            assert!(send(&a_cfg, &key, "Turn 1", None).unwrap().queued.is_none());
            wait_until("Turn 1 in flight", 5, || saw_prompt1.exists());
            assert_eq!(switch(&a_cfg, &key, Switch::Model("opus"), None).unwrap(), Switched::Queued);
            let next_prompt = queue::make_as(crate::send::by_codealong("Queued Turn 2"), Some(QueueAuthor::Codealong));
            set(&key, |h| {
                h.queue.push(next_prompt);
                if !answer_during_switch {
                    h.close_after_turn = true;
                }
            });

            // Release Turn 1 -> post-turn `opus` switch runs and emits out-of-turn permission tc-77.
            std::fs::write(&prompt1_gate, "go").unwrap();
            wait_until("post-turn switch reached adapter and tc-77 arrived", 5, || {
                saw_opus.exists() && state().sessions[&key].permissions.iter().any(|p| p.tool_call == "tc-77")
            });
            assert!(!state().sessions[&key].in_prompt_turn(), "settled prompt during post-turn switch must not satisfy in_prompt_turn()");

            if answer_during_switch {
                super::super::permissions::answer(&key, "tc-77", codealong_peer::api::Answer::Allow).unwrap();
                assert!(state().sessions[&key].autonomous_busy, "answering out-of-turn permission during post-turn switch must mark autonomous_busy");
            }

            std::fs::write(&opus_gate, "go").unwrap();
            wait_until("turn loop settled idle after post-turn switch", 5, || !state().sessions[&key].running);
            std::thread::sleep(Duration::from_millis(80));
            let log_now = std::fs::read_to_string(&log).unwrap_or_default();
            assert!(!log_now.contains("Queued Turn 2"), "{tag}: queued Turn 2 must NOT run while out-of-turn work is active: {log_now}");
            assert!(!log_now.contains("CLOSE"), "{tag}: close_after_turn must NOT close while out-of-turn permission is open: {log_now}");
            assert!(handover::has_waiting_idle_dispatch(&key));

            if !answer_during_switch {
                assert!(
                    state().sessions[&key].permissions.iter().any(|p| p.tool_call == "tc-77"),
                    "finish_turn_fields must preserve out-of-turn permission arriving during post-turn switch"
                );
                assert!(state().sessions[&key].close_after_turn, "deferred close_after_turn must remain set");
            } else {
                // Once overlay observes harness idle, queued Turn 2 runs once.
                let mut s = crate::fixtures::session("s1");
                s.key = key.clone();
                s.account = acct.clone();
                s.status = crate::model::Status::Idle;
                s.turn_open = false;
                let scan_after = state().sessions[&key].autonomous_at + 10;
                super::super::overlay_at(&mut s, scan_after, scan_after);
                wait_until("queued Turn 2 ran after autonomous idle", 5, || {
                    !state().sessions[&key].running && std::fs::read_to_string(&log).is_ok_and(|l| l.contains("Queued Turn 2"))
                });
            }

            drop(ag);
            cleanup(&acct, &key, &dir);
        }
    }

    /// PR #505 review #2: `switch_mode` writes through the session's `ConfigOwner` write sequence so
    /// an older model switch reply with a stale permissive mode cannot overwrite a newer restrictive
    /// mode (which `on_permission` / `Acp::auto_allows` read from `h.options`).
    #[test]
    fn switch_mode_ordered_through_config_owner_prevents_stale_model_reply_from_clobbering_mode() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-505-switch-mode-write-seq";
        let dir = store::test_dir(acct);
        let key = key_of(Harness::Antigravity, acct, "s1");

        let saw_opus = dir.join("saw_opus");
        let opus_gate = dir.join("opus.gate");
        let opts_init = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]},{"id":"mode","category":"mode","currentValue":"bypassPermissions","options":[{"value":"default"},{"value":"bypassPermissions"}]}]"#;
        let opts_opus_old_mode = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"sonnet"},{"value":"opus"}]},{"id":"mode","category":"mode","currentValue":"bypassPermissions","options":[{"value":"default"},{"value":"bypassPermissions"}]}]"#;
        let opts_default_mode = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"sonnet"},{"value":"opus"}]},{"id":"mode","category":"mode","currentValue":"default","options":[{"value":"default"},{"value":"bypassPermissions"}]}]"#;
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"value":"opus"'*) : > '{}'; (while [ ! -f '{}' ]; do sleep 0.02; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}") & ;; *'"value":"default"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; esac; done"#,
            saw_opus.display(),
            opus_gate.display(),
            opts_opus_old_mode.replace('"', r#"\""#),
            opts_default_mode.replace('"', r#"\""#),
        );
        let ag = stand_in(acct, &script, &dir);
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                options: serde_json::from_str(opts_init).unwrap(),
                ..Default::default()
            },
        );

        let a_cfg = account(acct, "antigravity");
        let (a_bg, k_bg) = (a_cfg.clone(), key.clone());
        let model_thread = std::thread::spawn(move || switch(&a_bg, &k_bg, Switch::Model("opus"), None));
        wait_until("opus switch in flight", 5, || saw_opus.exists());

        // Newer restrictive mode switch completes BEFORE the older model reply returns.
        assert_eq!(switch_mode(&a_cfg, &key, "default", None).unwrap(), "default");
        assert_eq!(current_option(&state().sessions[&key].options, "mode").as_deref(), Some("default"));

        // Release older opus reply carrying `bypassPermissions` -> lower write_seq must NOT clobber `default`!
        std::fs::write(&opus_gate, "go").unwrap();
        let _ = model_thread.join().unwrap().unwrap();
        assert_eq!(
            current_option(&state().sessions[&key].options, "mode").as_deref(),
            Some("default"),
            "stale model reply must NOT revert newer restrictive mode"
        );
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    /// PR #505 review #4: `ConfigOwner` is per-`Hosted` instance and invalidated on `release` or drop:
    /// - Part A: A delayed reply from an earlier hosted instance cannot overwrite a re-adopted
    ///   instance's `h.options` or `applied_switch_seq` on the same session key.
    /// - Part B: A switch paused before write cannot send `session/set_config_option` after `release`.
    #[test]
    fn release_and_readopt_isolates_old_config_owner_from_stale_reply_and_prewrite_switch() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let opts_sonnet = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;
        let opts_opus = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;

        // Part A: Stale reply across removal + re-adoption of same key.
        {
            let acct = "test-505-config-owner-readopt";
            let dir = store::test_dir(acct);
            let key = key_of(Harness::Antigravity, acct, "s1");
            let saw_opus = dir.join("saw_opus");
            let opus_gate = dir.join("opus.gate");
            let script = format!(
                r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"value":"opus"'*) : > '{}'; (while [ ! -f '{}' ]; do sleep 0.02; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}") & ;; esac; done"#,
                saw_opus.display(),
                opus_gate.display(),
                opts_opus.replace('"', r#"\""#),
            );
            let ag = stand_in(acct, &script, &dir);
            state().sessions.insert(
                key.clone(),
                Hosted {
                    account: acct.into(),
                    id: "s1".into(),
                    cwd: dir.to_string_lossy().into_owned(),
                    loaded: true,
                    held: true,
                    options: serde_json::from_str(opts_sonnet).unwrap(),
                    ..Default::default()
                },
            );

            let a_cfg = account(acct, "antigravity");
            let (a_bg, k_bg) = (a_cfg.clone(), key.clone());
            let old_sw = std::thread::spawn(move || switch(&a_bg, &k_bg, Switch::Model("opus"), None));
            wait_until("old instance opus switch in flight", 5, || saw_opus.exists());

            // Simulate release + fresh re-adopt on the same key (drops old `ConfigOwnerGuard` -> alive=false).
            state().sessions.insert(
                key.clone(),
                Hosted {
                    account: acct.into(),
                    id: "s1".into(),
                    cwd: dir.to_string_lossy().into_owned(),
                    loaded: true,
                    held: true,
                    options: serde_json::from_str(opts_sonnet).unwrap(),
                    ..Default::default()
                },
            );

            std::fs::write(&opus_gate, "go").unwrap();
            assert_eq!(old_sw.join().unwrap().unwrap(), Switched::Superseded);
            {
                let h = &state().sessions[&key];
                assert_eq!(current_option(&h.options, "model").as_deref(), Some("sonnet"), "re-adopted instance must keep its options");
                assert_eq!(h.applied_seq.max_seq(), 0, "re-adopted instance must not inherit old instance's applied_seq");
            }
            drop(ag);
            cleanup(acct, &key, &dir);
        }

        // Part B: Pre-write paused switch invalidated by `release` writes zero RPCs.
        {
            let acct = "test-505-config-owner-release-prewrite";
            let dir = store::test_dir(acct);
            let key = key_of(Harness::Antigravity, acct, "s1");
            let log = dir.join("prewrite-release.log");
            let script = format!(
                r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/set_config_option"'*) printf 'SET\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/close"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{}}}}";; esac; done"#,
                log.display(),
                opts_opus.replace('"', r#"\""#),
            );
            let ag = stand_in(acct, &script, &dir);
            *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "close": {} } });
            state().sessions.insert(
                key.clone(),
                Hosted {
                    account: acct.into(),
                    id: "s1".into(),
                    cwd: dir.to_string_lossy().into_owned(),
                    loaded: true,
                    held: true,
                    options: serde_json::from_str(opts_sonnet).unwrap(),
                    ..Default::default()
                },
            );

            let (paused_tx, paused_rx) = std::sync::mpsc::channel();
            let (release_tx, release_rx) = std::sync::mpsc::channel();
            set_before_idle_switch_write_hook(
                key.clone(),
                1,
                Some(Box::new(move || {
                    let _ = paused_tx.send(());
                    let _ = release_rx.recv_timeout(Duration::from_secs(5));
                })),
            );

            let a_cfg = account(acct, "antigravity");
            let (a_bg, k_bg) = (a_cfg.clone(), key.clone());
            let sw = std::thread::spawn(move || switch(&a_bg, &k_bg, Switch::Model("opus"), None));
            paused_rx.recv_timeout(Duration::from_secs(5)).expect("switch paused before write");

            super::super::release(&key, Harness::Antigravity).unwrap();
            let _ = release_tx.send(());
            assert_eq!(sw.join().unwrap().unwrap(), Switched::Superseded);
            assert!(!log.exists(), "invalidated switch must write zero config RPCs after release");
            drop(ag);
            cleanup(acct, &key, &dir);
        }
    }

    /// PR #505 review #5 & #6:
    /// - #5a (PartialBase): When a compound `<model>-<level>` switch applies its base model and a
    ///   newer `Switch::Effort` supersedes its `thought_level` step, the base model is published,
    ///   stale `pending_model` is cleared, `thought_level` stays at the newer effort, and the
    ///   compound call returns `Switched::Superseded`.
    /// - #5b (NotOffered rollback): When a compound switch's `thought_level` isn't offered and rolls
    ///   back the base model, the rollback options and sequence are published on `Hosted`.
    /// - #6 (Compound owns `effort_gen`): A newer compound `<model>-<level>` reserves BOTH
    ///   `model_gen` and `effort_gen`, blocking a paused older `Switch::Effort` at dispatch.
    #[test]
    fn compound_model_switch_partial_base_rollback_seq_and_effort_slot_ownership() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));

        // Part A (#5a): PartialBase clears stale `pending_model` and returns `Superseded`.
        {
            let acct = "test-505-compound-partial-base";
            let dir = store::test_dir(acct);
            let key = key_of(Harness::Antigravity, acct, "s1");
            let saw_base = dir.join("saw_base");
            let base_gate = dir.join("base.gate");
            let log = dir.join("partial-base.log");
            let opts_init = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"gemini-4-neon"},{"value":"haiku"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"low"},{"value":"medium"},{"value":"xhigh"}]}]"#;
            let opts_base = r#"[{"id":"model","category":"model","currentValue":"gemini-4-neon","options":[{"value":"sonnet"},{"value":"gemini-4-neon"},{"value":"haiku"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"low"},{"value":"medium"},{"value":"xhigh"}]}]"#;
            let opts_low = r#"[{"id":"model","category":"model","currentValue":"gemini-4-neon","options":[{"value":"sonnet"},{"value":"gemini-4-neon"},{"value":"haiku"}]},{"id":"thought_level","category":"thought_level","currentValue":"low","options":[{"value":"low"},{"value":"medium"},{"value":"xhigh"}]}]"#;
            let script = format!(
                r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"value":"gemini-4-neon"'*) : > '{}'; (while [ ! -f '{}' ]; do sleep 0.02; done; printf 'SET:base\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}") & ;; *'"value":"low"'*) printf 'SET:low\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"value":"xhigh"'*) printf 'SET:xhigh\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; esac; done"#,
                saw_base.display(),
                base_gate.display(),
                log.display(),
                opts_base.replace('"', r#"\""#),
                log.display(),
                opts_low.replace('"', r#"\""#),
                log.display(),
                opts_base.replace('"', r#"\""#),
            );
            let ag = stand_in(acct, &script, &dir);
            state().sessions.insert(
                key.clone(),
                Hosted {
                    account: acct.into(),
                    id: "s1".into(),
                    cwd: dir.to_string_lossy().into_owned(),
                    loaded: true,
                    held: true,
                    pending_model: Some("haiku".into()),
                    options: serde_json::from_str(opts_init).unwrap(),
                    ..Default::default()
                },
            );

            let a_cfg = account(acct, "antigravity");
            let (a_c, k_c) = (a_cfg.clone(), key.clone());
            let compound = std::thread::spawn(move || switch(&a_c, &k_c, Switch::Model("gemini-4-neon-xhigh"), None));
            wait_until("compound base RPC reached adapter", 5, || saw_base.exists());

            // Newer Effort("low") supersedes the compound `xhigh` step (but NOT its model slot!).
            assert_eq!(switch(&a_cfg, &key, Switch::Effort("low"), None).unwrap(), Switched::Now);

            std::fs::write(&base_gate, "go").unwrap();
            assert_eq!(compound.join().unwrap().unwrap(), Switched::Superseded);
            let log_txt = std::fs::read_to_string(&log).unwrap();
            assert!(!log_txt.contains("SET:xhigh"), "superseded compound level must not write: {log_txt}");
            {
                let h = &state().sessions[&key];
                assert_eq!(h.pending_model, None, "PartialBase must still clear stale pending_model");
                assert_eq!(current_option(&h.options, "model").as_deref(), Some("gemini-4-neon"));
                assert_eq!(current_option(&h.options, "thought_level").as_deref(), Some("low"));
            }
            drop(ag);
            cleanup(acct, &key, &dir);
        }

        // Part B (#5b): Compound `NotOffered` rollback publishes restored options & write_seq.
        {
            let acct = "test-505-compound-rollback-seq";
            let dir = store::test_dir(acct);
            let key = key_of(Harness::Antigravity, acct, "s1");
            let opts_init = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"gemini-4-neon"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"medium"},{"value":"xhigh"}]}]"#;
            // After switching to `gemini-4-neon`, adapter does NOT offer `xhigh` (only `medium`)!
            let opts_base_no_xhigh = r#"[{"id":"model","category":"model","currentValue":"gemini-4-neon","options":[{"value":"sonnet"},{"value":"gemini-4-neon"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"medium"}]}]"#;
            let script = format!(
                r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"value":"gemini-4-neon"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"value":"sonnet"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; esac; done"#,
                opts_base_no_xhigh.replace('"', r#"\""#),
                opts_init.replace('"', r#"\""#),
            );
            let ag = stand_in(acct, &script, &dir);
            state().sessions.insert(
                key.clone(),
                Hosted {
                    account: acct.into(),
                    id: "s1".into(),
                    cwd: dir.to_string_lossy().into_owned(),
                    loaded: true,
                    held: true,
                    options: serde_json::from_str(opts_init).unwrap(),
                    ..Default::default()
                },
            );
            let a_cfg = account(acct, "antigravity");
            assert!(switch(&a_cfg, &key, Switch::Model("gemini-4-neon-xhigh"), None).is_err());
            {
                let h = &state().sessions[&key];
                assert_eq!(current_option(&h.options, "model").as_deref(), Some("sonnet"), "rollback must restore sonnet");
                assert!(h.applied_seq.max_seq() >= 2, "rollback must publish rollback write_seq ({:?})", h.applied_seq);
            }
            drop(ag);
            cleanup(acct, &key, &dir);
        }

        // Part C (#6): Newer compound model reserves `effort_gen` and rejects paused older Effort at dispatch.
        {
            let acct = "test-505-compound-owns-effort-gen";
            let dir = store::test_dir(acct);
            let key = key_of(Harness::Antigravity, acct, "s1");
            let log = dir.join("compound-effort-gen.log");
            let opts_init = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"gemini-4-neon"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"low"},{"value":"medium"},{"value":"xhigh"}]}]"#;
            let opts_base = r#"[{"id":"model","category":"model","currentValue":"gemini-4-neon","options":[{"value":"sonnet"},{"value":"gemini-4-neon"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"low"},{"value":"medium"},{"value":"xhigh"}]}]"#;
            let opts_xhigh = r#"[{"id":"model","category":"model","currentValue":"gemini-4-neon","options":[{"value":"sonnet"},{"value":"gemini-4-neon"}]},{"id":"thought_level","category":"thought_level","currentValue":"xhigh","options":[{"value":"low"},{"value":"medium"},{"value":"xhigh"}]}]"#;
            let script = format!(
                r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"value":"gemini-4-neon"'*) printf 'SET:base\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"value":"xhigh"'*) printf 'SET:xhigh\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"value":"low"'*) printf 'SET:low\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; esac; done"#,
                log.display(),
                opts_base.replace('"', r#"\""#),
                log.display(),
                opts_xhigh.replace('"', r#"\""#),
                log.display(),
                opts_base.replace('"', r#"\""#),
            );
            let ag = stand_in(acct, &script, &dir);
            state().sessions.insert(
                key.clone(),
                Hosted {
                    account: acct.into(),
                    id: "s1".into(),
                    cwd: dir.to_string_lossy().into_owned(),
                    loaded: true,
                    held: true,
                    options: serde_json::from_str(opts_init).unwrap(),
                    ..Default::default()
                },
            );

            let (paused_tx, paused_rx) = std::sync::mpsc::channel();
            let (release_tx, release_rx) = std::sync::mpsc::channel();
            set_before_idle_switch_write_hook(
                key.clone(),
                1,
                Some(Box::new(move || {
                    let _ = paused_tx.send(());
                    let _ = release_rx.recv_timeout(Duration::from_secs(5));
                })),
            );

            let a_cfg = account(acct, "antigravity");
            let (a_e, k_e) = (a_cfg.clone(), key.clone());
            let old_effort = std::thread::spawn(move || switch(&a_e, &k_e, Switch::Effort("low"), None));
            paused_rx.recv_timeout(Duration::from_secs(5)).expect("older Effort paused before write");

            // Newer compound switch completes both model + xhigh and reserves effort_gen = 2.
            assert_eq!(switch(&a_cfg, &key, Switch::Model("gemini-4-neon-xhigh"), None).unwrap(), Switched::Now);
            assert_eq!(current_option(&state().sessions[&key].options, "thought_level").as_deref(), Some("xhigh"));

            // Release older Effort("low") -> MUST be rejected at dispatch without writing `SET:low`!
            let _ = release_tx.send(());
            assert_eq!(old_effort.join().unwrap().unwrap(), Switched::Superseded);
            let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
            assert_eq!(lines, vec!["SET:base", "SET:xhigh"], "older Effort must not write after compound model switch: {lines:?}");
            assert_eq!(current_option(&state().sessions[&key].options, "thought_level").as_deref(), Some("xhigh"));
            drop(ag);
            cleanup(acct, &key, &dir);
        }
    }

    /// PR #505 review #7: Invalid model/effort selections are validated BEFORE reserving a slot
    /// generation (on both the idle path and the queued mid-turn path), so a rejected request never
    /// supersedes a valid in-flight idle switch.
    #[test]
    fn invalid_switch_request_does_not_supersede_inflight_idle_switch() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let opts_sonnet = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;
        let opts_opus = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;

        for mid_turn in [false, true] {
            let tag = if mid_turn { "queued" } else { "idle" };
            let acct = format!("test-505-invalid-switch-no-supersede-{tag}");
            let dir = store::test_dir(&acct);
            let key = key_of(Harness::Antigravity, &acct, "s1");
            let log = dir.join("invalid-no-supersede.log");
            let script = format!(
                r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"value":"opus"'*) printf 'SET:opus\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; esac; done"#,
                log.display(),
                opts_opus.replace('"', r#"\""#),
            );
            let ag = stand_in(&acct, &script, &dir);
            state().sessions.insert(
                key.clone(),
                Hosted {
                    account: acct.clone(),
                    id: "s1".into(),
                    cwd: dir.to_string_lossy().into_owned(),
                    loaded: true,
                    held: true,
                    options: serde_json::from_str(opts_sonnet).unwrap(),
                    ..Default::default()
                },
            );

            let (paused_tx, paused_rx) = std::sync::mpsc::channel();
            let (release_tx, release_rx) = std::sync::mpsc::channel();
            set_before_idle_switch_write_hook(
                key.clone(),
                1,
                Some(Box::new(move || {
                    let _ = paused_tx.send(());
                    let _ = release_rx.recv_timeout(Duration::from_secs(5));
                })),
            );

            let a_cfg = account(&acct, "antigravity");
            let (a_bg, k_bg) = (a_cfg.clone(), key.clone());
            let valid_sw = std::thread::spawn(move || switch(&a_bg, &k_bg, Switch::Model("opus"), None));
            paused_rx.recv_timeout(Duration::from_secs(5)).expect("valid opus switch paused before write");

            if mid_turn {
                set(&key, |h| h.running = true);
            }
            assert!(switch(&a_cfg, &key, Switch::Model("not-a-real-model"), None).is_err());
            if mid_turn {
                set(&key, |h| h.running = false);
            }

            let _ = release_tx.send(());
            assert_eq!(valid_sw.join().unwrap().unwrap(), Switched::Now, "{tag}: invalid switch must not supersede valid switch");
            assert_eq!(current_option(&state().sessions[&key].options, "model").as_deref(), Some("opus"));
            assert_eq!(std::fs::read_to_string(&log).unwrap().trim(), "SET:opus");
            drop(ag);
            cleanup(&acct, &key, &dir);
        }
    }

    /// PR #505 review #9: When `queue_switch_locked` clears the last pending switch on an idle
    /// session parked in `IDLE_DISPATCHES` (`Waiting` with no queued prompts), the empty `Waiting`
    /// entry is retired immediately so a subsequent explicit `options::switch` runs as `Switched::Now`.
    #[test]
    fn reselecting_current_model_clearing_last_pending_switch_retires_empty_waiting_entry() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-505-reselect-retires-waiting";
        let dir = store::test_dir(acct);
        let key = key_of(Harness::Antigravity, acct, "s1");

        let opts_sonnet = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"},{"value":"haiku"}]}]"#;
        let opts_haiku = r#"[{"id":"model","category":"model","currentValue":"haiku","options":[{"value":"sonnet"},{"value":"opus"},{"value":"haiku"}]}]"#;
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"value":"haiku"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; esac; done"#,
            opts_haiku.replace('"', r#"\""#),
        );
        let ag = stand_in(acct, &script, &dir);
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                pending_model: Some("opus".into()),
                options: serde_json::from_str(opts_sonnet).unwrap(),
                ..Default::default()
            },
        );

        // Park a switch-only `Waiting` entry behind a cleanup block.
        crate::procs::set_cleanup_blocked_for_test(acct, true);
        queue::flush_queued(ag.clone(), key.clone());
        assert!(handover::has_waiting_idle_dispatch(&key));

        // Reselect current model ("sonnet") -> clears `pending_model` AND retires empty `Waiting` entry!
        let a_cfg = account(acct, "antigravity");
        assert_eq!(switch(&a_cfg, &key, Switch::Model("sonnet"), None).unwrap(), Switched::Unchanged);
        assert_eq!(state().sessions[&key].pending_model, None);
        assert!(!state().sessions[&key].dispatch_idle);
        assert!(!handover::has_active_idle_dispatch(&key), "clearing last pending switch must retire empty Waiting entry");

        // Clear cleanup block -> subsequent explicit switch runs immediately (`Switched::Now`).
        crate::procs::set_cleanup_blocked_for_test(acct, false);
        assert_eq!(switch(&a_cfg, &key, Switch::Model("haiku"), None).unwrap(), Switched::Now);
        assert_eq!(current_option(&state().sessions[&key].options, "model").as_deref(), Some("haiku"));
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    /// PR #509 review #1: A modelless refresh (`listed_again_for`) paused before its write must be
    /// invalidated by a newer `switch_mode` so it never writes the older snapshotted mode back to
    /// the adapter.
    #[test]
    fn modelless_refresh_paused_before_write_is_invalidated_by_newer_switch_mode() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-509-modelless-refresh-mode-invalidation";
        let dir = store::test_dir(acct);
        let key = key_of(Harness::Antigravity, acct, "s1");

        let log = dir.join("mode-refresh.log");
        let opts_no_model = r#"[{"id":"mode","category":"mode","currentValue":"default","options":[{"value":"default"},{"value":"plan"}]}]"#;
        let opts_plan_with_model = r#"[{"id":"mode","category":"mode","currentValue":"plan","options":[{"value":"default"},{"value":"plan"}]},{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"}]}]"#;
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"value":"plan"'*) printf 'SET:plan\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"value":"default"'*) printf 'SET:default\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"value":"sonnet"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; esac; done"#,
            log.display(),
            opts_plan_with_model.replace('"', r#"\""#),
            log.display(),
            opts_no_model.replace('"', r#"\""#),
            opts_plan_with_model.replace('"', r#"\""#),
        );
        let ag = stand_in(acct, &script, &dir);
        let turn = Claim::default();
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                running: true,
                turn: Some(turn.clone()),
                options: serde_json::from_str(opts_no_model).unwrap(),
                no_model: Some(super::super::NoModel { asked: Some("sonnet".into()) }),
                ..Default::default()
            },
        );

        let (paused_tx, paused_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        super::super::modelless::set_before_modelless_refresh_hook(
            key.clone(),
            Some(Box::new(move || {
                let _ = paused_tx.send(());
                let _ = release_rx.recv_timeout(Duration::from_secs(5));
            })),
        );

        let ag_bg = ag.clone();
        let k_bg = key.clone();
        let t_bg = turn.clone();
        let refresh = std::thread::spawn(move || super::super::modelless::ready_model(&ag_bg, &k_bg, "s1", &t_bg));
        paused_rx.recv_timeout(Duration::from_secs(5)).expect("modelless refresh paused before write");

        // User switches mode from `default` to `plan` while the refresh is paused.
        let a_cfg = account(acct, "antigravity");
        assert_eq!(switch_mode(&a_cfg, &key, "plan", None).unwrap(), "plan");

        // Release paused refresh -> must see stale `mode_gen` and write zero `default` RPCs!
        let _ = release_tx.send(());
        refresh.join().unwrap();
        let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
        assert_eq!(lines, vec!["SET:plan"], "stale modelless refresh must not write default back: {lines:?}");
        assert_eq!(current_option(&state().sessions[&key].options, "mode").as_deref(), Some("plan"));
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    /// PR #509 review #2: `on_update` (`current_mode_update` / `config_option_update`) advances
    /// `applied_switch_seq` through `ConfigOwner` so a paused older model reply carrying a
    /// permissive mode cannot overwrite a later restrictive mode notification.
    #[test]
    fn mode_update_notification_advances_seq_and_blocks_stale_model_reply_overwrite() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-509-mode-notification-write-seq";
        let dir = store::test_dir(acct);
        let key = key_of(Harness::Antigravity, acct, "s1");

        let saw_opus = dir.join("saw_opus");
        let opus_gate = dir.join("opus.gate");
        let opts_init = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]},{"id":"mode","category":"mode","currentValue":"bypassPermissions","options":[{"value":"default"},{"value":"bypassPermissions"}]}]"#;
        let opts_opus_permissive = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"sonnet"},{"value":"opus"}]},{"id":"mode","category":"mode","currentValue":"bypassPermissions","options":[{"value":"default"},{"value":"bypassPermissions"}]}]"#;
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"value":"opus"'*) : > '{}'; (while [ ! -f '{}' ]; do sleep 0.02; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}") & ;; esac; done"#,
            saw_opus.display(),
            opus_gate.display(),
            opts_opus_permissive.replace('"', r#"\""#),
        );
        let ag = stand_in(acct, &script, &dir);
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                options: serde_json::from_str(opts_init).unwrap(),
                ..Default::default()
            },
        );

        let a_cfg = account(acct, "antigravity");
        let (a_bg, k_bg) = (a_cfg.clone(), key.clone());
        let sw = std::thread::spawn(move || switch(&a_bg, &k_bg, Switch::Model("opus"), None));
        wait_until("opus switch in flight", 5, || saw_opus.exists());

        // Restrictive `current_mode_update` arrives BEFORE the older opus reply finishes publishing.
        super::super::on_update(
            acct,
            &ag.client,
            &json!({ "sessionId": "s1", "update": { "sessionUpdate": "current_mode_update", "currentModeId": "default" } }),
        );
        assert_eq!(current_option(&state().sessions[&key].options, "mode").as_deref(), Some("default"));

        std::fs::write(&opus_gate, "go").unwrap();
        let _ = sw.join().unwrap().unwrap();
        assert_eq!(
            current_option(&state().sessions[&key].options, "mode").as_deref(),
            Some("default"),
            "older model reply must NOT overwrite later restrictive mode notification"
        );
        assert_eq!(
            current_option(&state().sessions[&key].options, "model").as_deref(),
            Some("opus"),
            "field-scoped current_mode_update must preserve confirmed model update from reply"
        );
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    /// PR #509 review #9: When `release` fails (`session/close` refused) with an idle switch in
    /// flight, resetting `config_owner` also resets `applied_switch_seq` and `idle_switch_target`
    /// so later switches publish normally and idle dispatch is not permanently blocked.
    #[test]
    fn refused_release_resets_config_owner_seq_and_idle_target_allowing_later_switches() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-509-refused-release-resets-owner";
        let dir = store::test_dir(acct);
        let key = key_of(Harness::Antigravity, acct, "s1");

        let log = dir.join("refused-release.log");
        let opts_sonnet = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"},{"value":"haiku"}]}]"#;
        let opts_opus = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"sonnet"},{"value":"opus"},{"value":"haiku"}]}]"#;
        let opts_haiku = r#"[{"id":"model","category":"model","currentValue":"haiku","options":[{"value":"sonnet"},{"value":"opus"},{"value":"haiku"}]}]"#;
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/close"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{{\"code\":-32603,\"message\":\"close refused\"}}}}";; *'"method":"session/resume"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"value":"opus"'*) printf 'SET:opus\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"value":"haiku"'*) printf 'SET:haiku\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; esac; done"#,
            opts_sonnet.replace('"', r#"\""#),
            log.display(),
            opts_opus.replace('"', r#"\""#),
            log.display(),
            opts_haiku.replace('"', r#"\""#),
        );
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {}, "close": {} } });
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                applied_seq: SlotSeq { model: 5, effort: 5, mode: 5, other: 5 },
                options: serde_json::from_str(opts_sonnet).unwrap(),
                ..Default::default()
            },
        );

        let (paused_tx, paused_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        set_before_idle_switch_write_hook(
            key.clone(),
            1,
            Some(Box::new(move || {
                let _ = paused_tx.send(());
                let _ = release_rx.recv_timeout(Duration::from_secs(5));
            })),
        );

        let a_cfg = account(acct, "antigravity");
        let (a_bg, k_bg) = (a_cfg.clone(), key.clone());
        let old_sw = std::thread::spawn(move || switch(&a_bg, &k_bg, Switch::Model("opus"), None));
        paused_rx.recv_timeout(Duration::from_secs(5)).expect("opus switch paused before write");

        // Refused `release` fails `session/close` and rolls back with a fresh `ConfigOwner` + reset seq/targets.
        assert!(super::super::release(&key, Harness::Antigravity).is_err());
        {
            let h = &state().sessions[&key];
            assert_eq!(h.applied_seq.max_seq(), 0, "refused release must reset applied_seq");
            assert_eq!(h.idle_switch_target, (None, None), "refused release must clear stale idle_switch_target");
        }

        // Release old switch -> invalidated owner writes zero RPCs; new switch (`haiku`, seq 1) succeeds and publishes!
        let _ = release_tx.send(());
        assert_eq!(old_sw.join().unwrap().unwrap(), Switched::Superseded);
        assert_eq!(switch(&a_cfg, &key, Switch::Model("haiku"), None).unwrap(), Switched::Now);
        assert_eq!(current_option(&state().sessions[&key].options, "model").as_deref(), Some("haiku"));
        assert_eq!(std::fs::read_to_string(&log).unwrap().trim(), "SET:haiku");
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    /// PR #509 review #10: When an older unloaded switch finishes `ready_options` AFTER a newer
    /// switch replaced `idle_switch_target`, it must return `Switched::Superseded` without
    /// reserving a newer generation or writing its stale selection onto the wire.
    #[test]
    fn unloaded_switch_finishing_ready_options_last_returns_superseded_without_writing() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-509-unloaded-switch-stale-target";
        let dir = store::test_dir(acct);
        let key = key_of(Harness::Antigravity, acct, "s1");

        let saw_resume = dir.join("saw_resume");
        let resume_gate = dir.join("resume.gate");
        let log = dir.join("unloaded-race.log");
        let opts_sonnet = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"},{"value":"haiku"}]}]"#;
        let opts_opus = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"sonnet"},{"value":"opus"},{"value":"haiku"}]}]"#;
        let opts_haiku = r#"[{"id":"model","category":"model","currentValue":"haiku","options":[{"value":"sonnet"},{"value":"opus"},{"value":"haiku"}]}]"#;
        let script = format!(
            r#"
parent=$$
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/resume"'*)
            if [ ! -f '{saw}' ]; then
                : > '{saw}'
                (
                    while [ ! -f '{gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
                    echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts_s}}}}}"
                ) &
            else
                echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts_s}}}}}"
            fi
            ;;
        *'"value":"opus"'*)
            printf 'SET:opus\n' >> '{log}'
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts_o}}}}}"
            ;;
        *'"value":"haiku"'*)
            printf 'SET:haiku\n' >> '{log}'
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts_h}}}}}"
            ;;
    esac
done
"#,
            saw = saw_resume.display(),
            gate = resume_gate.display(),
            opts_s = opts_sonnet.replace('"', r#"\""#),
            opts_o = opts_opus.replace('"', r#"\""#),
            opts_h = opts_haiku.replace('"', r#"\""#),
            log = log.display(),
        );
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: false,
                held: false,
                options: Value::Null,
                ..Default::default()
            },
        );

        let a_cfg = account(acct, "antigravity");
        let (a_old, k_old) = (a_cfg.clone(), key.clone());
        let old_sw = std::thread::spawn(move || switch(&a_old, &k_old, Switch::Model("opus"), None));
        wait_until("first unloaded switch blocked in session/resume", 5, || saw_resume.exists());

        // Newer switch (`haiku`) replaces `idle_switch_target.0`, resumes immediately, and completes!
        assert_eq!(switch(&a_cfg, &key, Switch::Model("haiku"), None).unwrap(), Switched::Now);
        assert_eq!(current_option(&state().sessions[&key].options, "model").as_deref(), Some("haiku"));

        // Release first switch's `session/resume` -> must see target mismatch and write zero `opus` RPCs!
        std::fs::write(&resume_gate, "go").unwrap();
        assert_eq!(old_sw.join().unwrap().unwrap(), Switched::Superseded);
        assert_eq!(std::fs::read_to_string(&log).unwrap().trim(), "SET:haiku");
        assert_eq!(current_option(&state().sessions[&key].options, "model").as_deref(), Some("haiku"));
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    /// PR #509 review #11: An unavailable `Switch::Effort` requested while a compound model switch
    /// is pending must be rejected BEFORE advancing `effort_gen`, leaving the compound model's
    /// `thought_level` write intact.
    #[test]
    fn unavailable_effort_while_compound_model_pending_does_not_supersede_compound_level() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-509-unavail-effort-keeps-compound";
        let dir = store::test_dir(acct);
        let key = key_of(Harness::Antigravity, acct, "s1");

        let saw_base = dir.join("saw_base");
        let base_gate = dir.join("base.gate");
        let log = dir.join("unavail-effort.log");
        let opts_init = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"gemini-4-neon"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"medium"},{"value":"xhigh"}]}]"#;
        let opts_base = r#"[{"id":"model","category":"model","currentValue":"gemini-4-neon","options":[{"value":"sonnet"},{"value":"gemini-4-neon"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"medium"},{"value":"xhigh"}]}]"#;
        let opts_xhigh = r#"[{"id":"model","category":"model","currentValue":"gemini-4-neon","options":[{"value":"sonnet"},{"value":"gemini-4-neon"}]},{"id":"thought_level","category":"thought_level","currentValue":"xhigh","options":[{"value":"medium"},{"value":"xhigh"}]}]"#;
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"value":"gemini-4-neon"'*) : > '{}'; (while [ ! -f '{}' ]; do sleep 0.02; done; printf 'SET:base\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}") & ;; *'"value":"xhigh"'*) printf 'SET:xhigh\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; esac; done"#,
            saw_base.display(),
            base_gate.display(),
            log.display(),
            opts_base.replace('"', r#"\""#),
            log.display(),
            opts_xhigh.replace('"', r#"\""#),
        );
        let ag = stand_in(acct, &script, &dir);
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                options: serde_json::from_str(opts_init).unwrap(),
                ..Default::default()
            },
        );

        let a_cfg = account(acct, "antigravity");
        let (a_c, k_c) = (a_cfg.clone(), key.clone());
        let compound = std::thread::spawn(move || switch(&a_c, &k_c, Switch::Model("gemini-4-neon-xhigh"), None));
        wait_until("compound base RPC reached adapter", 5, || saw_base.exists());

        // Unavailable effort must return Err WITHOUT superseding the compound switch's `effort_gen`!
        assert!(switch(&a_cfg, &key, Switch::Effort("nonexistent-effort"), None).is_err());

        std::fs::write(&base_gate, "go").unwrap();
        assert_eq!(compound.join().unwrap().unwrap(), Switched::Now);
        let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
        assert_eq!(lines, vec!["SET:base", "SET:xhigh"], "rejected effort must not block compound level write: {lines:?}");
        assert_eq!(current_option(&state().sessions[&key].options, "thought_level").as_deref(), Some("xhigh"));
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    /// PR #509 review #12: Queued switches during a running turn preserve selection order for both
    /// orderings of explicit `Switch::Effort` and compound `Switch::Model("<base>-<level>")`.
    #[test]
    fn queued_compound_model_and_effort_preserve_selection_order_both_ways() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let opts_init = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"gemini-4-neon"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"low"},{"value":"medium"},{"value":"xhigh"}]}]"#;
        let opts_base = r#"[{"id":"model","category":"model","currentValue":"gemini-4-neon","options":[{"value":"sonnet"},{"value":"gemini-4-neon"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"low"},{"value":"medium"},{"value":"xhigh"}]}]"#;
        let opts_xhigh = r#"[{"id":"model","category":"model","currentValue":"gemini-4-neon","options":[{"value":"sonnet"},{"value":"gemini-4-neon"}]},{"id":"thought_level","category":"thought_level","currentValue":"xhigh","options":[{"value":"low"},{"value":"medium"},{"value":"xhigh"}]}]"#;
        let opts_low = r#"[{"id":"model","category":"model","currentValue":"gemini-4-neon","options":[{"value":"sonnet"},{"value":"gemini-4-neon"}]},{"id":"thought_level","category":"thought_level","currentValue":"low","options":[{"value":"low"},{"value":"medium"},{"value":"xhigh"}]}]"#;

        for (tag, effort_first, expected_level) in [("effort-then-compound", true, "xhigh"), ("compound-then-effort", false, "low")] {
            let acct = format!("test-509-queued-compound-order-{tag}");
            let dir = store::test_dir(&acct);
            let key = key_of(Harness::Antigravity, &acct, "s1");
            let saw_prompt = dir.join("saw_p");
            let prompt_gate = dir.join("p.gate");
            let script = format!(
                r#"
parent=$$
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/prompt"'*)
            : > '{saw}'
            (while [ ! -f '{gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}") &
            ;;
        *'"value":"gemini-4-neon"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts_b}}}}}" ;;
        *'"value":"xhigh"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts_x}}}}}" ;;
        *'"value":"low"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts_l}}}}}" ;;
    esac
done
"#,
                saw = saw_prompt.display(),
                gate = prompt_gate.display(),
                opts_b = opts_base.replace('"', r#"\""#),
                opts_x = opts_xhigh.replace('"', r#"\""#),
                opts_l = opts_low.replace('"', r#"\""#),
            );
            let ag = stand_in(&acct, &script, &dir);
            state().sessions.insert(
                key.clone(),
                Hosted {
                    account: acct.clone(),
                    id: "s1".into(),
                    cwd: dir.to_string_lossy().into_owned(),
                    loaded: true,
                    held: true,
                    options: serde_json::from_str(opts_init).unwrap(),
                    ..Default::default()
                },
            );

            let a_cfg = account(&acct, "antigravity");
            assert!(send(&a_cfg, &key, "Active turn", None).unwrap().queued.is_none());
            wait_until("turn active", 5, || saw_prompt.exists());

            if effort_first {
                assert_eq!(switch(&a_cfg, &key, Switch::Effort("low"), None).unwrap(), Switched::Queued);
                assert_eq!(switch(&a_cfg, &key, Switch::Model("gemini-4-neon-xhigh"), None).unwrap(), Switched::Queued);
            } else {
                assert_eq!(switch(&a_cfg, &key, Switch::Model("gemini-4-neon-xhigh"), None).unwrap(), Switched::Queued);
                assert_eq!(switch(&a_cfg, &key, Switch::Effort("low"), None).unwrap(), Switched::Queued);
            }

            std::fs::write(&prompt_gate, "go").unwrap();
            wait_until("turn and queued switches finished", 5, || !state().sessions[&key].running);
            {
                let h = &state().sessions[&key];
                assert_eq!(current_option(&h.options, "model").as_deref(), Some("gemini-4-neon"));
                assert_eq!(current_option(&h.options, "thought_level").as_deref(), Some(expected_level), "{tag}: wrong final thought_level");
            }
            drop(ag);
            cleanup(&acct, &key, &dir);
        }
    }

    /// PR #509 review #13: When a compound `<model>-<level>` base write succeeds and either the
    /// `thought_level` RPC is refused OR rollback after an unavailable level is refused, the last
    /// confirmed options and write sequence are published before returning the error.
    #[test]
    fn compound_level_rpc_refusal_and_failed_rollback_publish_confirmed_base_options() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));

        // Part A: Base model succeeds, `thought_level` RPC returns error -> base model published.
        {
            let acct = "test-509-compound-level-refused";
            let dir = store::test_dir(acct);
            let key = key_of(Harness::Antigravity, acct, "s1");
            let opts_init = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"gemini-4-neon"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"medium"},{"value":"xhigh"}]}]"#;
            let opts_base = r#"[{"id":"model","category":"model","currentValue":"gemini-4-neon","options":[{"value":"sonnet"},{"value":"gemini-4-neon"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"medium"},{"value":"xhigh"}]}]"#;
            let script = format!(
                r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"value":"gemini-4-neon"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"value":"xhigh"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{{\"code\":-32603,\"message\":\"level refused\"}}}}";; esac; done"#,
                opts_base.replace('"', r#"\""#),
            );
            let ag = stand_in(acct, &script, &dir);
            state().sessions.insert(
                key.clone(),
                Hosted {
                    account: acct.into(),
                    id: "s1".into(),
                    cwd: dir.to_string_lossy().into_owned(),
                    loaded: true,
                    held: true,
                    options: serde_json::from_str(opts_init).unwrap(),
                    ..Default::default()
                },
            );
            let a_cfg = account(acct, "antigravity");
            assert!(switch(&a_cfg, &key, Switch::Model("gemini-4-neon-xhigh"), None).is_err());
            {
                let h = &state().sessions[&key];
                assert_eq!(current_option(&h.options, "model").as_deref(), Some("gemini-4-neon"), "confirmed base model must be published on level RPC refusal");
                assert!(h.applied_seq.max_seq() >= 1);
            }
            drop(ag);
            cleanup(acct, &key, &dir);
        }

        // Part B: Base model succeeds without offering `xhigh`, rollback RPC fails -> base model published.
        {
            let acct = "test-509-compound-rollback-refused";
            let dir = store::test_dir(acct);
            let key = key_of(Harness::Antigravity, acct, "s1");
            let opts_init = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"gemini-4-neon"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"medium"},{"value":"xhigh"}]}]"#;
            let opts_base_no_xhigh = r#"[{"id":"model","category":"model","currentValue":"gemini-4-neon","options":[{"value":"sonnet"},{"value":"gemini-4-neon"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"medium"}]}]"#;
            let script = format!(
                r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"value":"gemini-4-neon"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"value":"sonnet"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{{\"code\":-32603,\"message\":\"rollback refused\"}}}}";; esac; done"#,
                opts_base_no_xhigh.replace('"', r#"\""#),
            );
            let ag = stand_in(acct, &script, &dir);
            state().sessions.insert(
                key.clone(),
                Hosted {
                    account: acct.into(),
                    id: "s1".into(),
                    cwd: dir.to_string_lossy().into_owned(),
                    loaded: true,
                    held: true,
                    options: serde_json::from_str(opts_init).unwrap(),
                    ..Default::default()
                },
            );
            let a_cfg = account(acct, "antigravity");
            assert!(switch(&a_cfg, &key, Switch::Model("gemini-4-neon-xhigh"), None).is_err());
            {
                let h = &state().sessions[&key];
                assert_eq!(current_option(&h.options, "model").as_deref(), Some("gemini-4-neon"), "confirmed base model must be published when rollback fails");
                assert!(h.applied_seq.max_seq() >= 1);
            }
            drop(ag);
            cleanup(acct, &key, &dir);
        }
    }

    /// PR #509 review #14: When an out-of-turn permission blocks `close_after_turn` and there is
    /// no queued prompt or switch, withdrawing that final permission must trigger `session/close`
    /// exactly once.
    #[test]
    fn withdrawing_last_permission_runs_deferred_close_after_turn_without_queued_work() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-509-withdraw-perm-runs-deferred-close";
        let dir = store::test_dir(acct);
        let key = key_of(Harness::Antigravity, acct, "s1");

        let log = dir.join("deferred-close.log");
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/close"'*) printf 'CLOSE\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{}}}}";; esac; done"#,
            log.display(),
        );
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "close": {} } });
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                close_after_turn: true,
                permissions: vec![super::super::Permission {
                    rpc: json!(94),
                    tool_call: "tc-94".into(),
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

        // Withdrawing the last blocking permission must trigger exactly one `session/close`!
        super::super::permissions::on_withdrawn(acct, &ag.client, &json!(94));
        wait_until("deferred session/close sent after permission withdrawal", 5, || {
            !state().sessions[&key].close_after_turn && !state().sessions[&key].loaded && std::fs::read_to_string(&log).is_ok_and(|l| l.contains("CLOSE"))
        });
        assert_eq!(std::fs::read_to_string(&log).unwrap().lines().count(), 1, "expected exactly one session/close");
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    /// PR #509 review #16: A permission arriving in transit BETWEEN Stop (`Claim::CANCELLED`) and
    /// the adapter's cancelled `session/prompt` reply must still be owned by that prompt turn and
    /// cleared by `finish_turn_fields` instead of lingering as an autonomous permission.
    #[test]
    fn permission_arriving_between_stop_and_cancelled_prompt_reply_is_owned_by_turn_and_cleared() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-509-perm-during-cancel";
        let dir = store::test_dir(acct);
        let key = key_of(Harness::Antigravity, acct, "s1");

        let saw_prompt = dir.join("saw_prompt");
        let saw_cancel = dir.join("saw_cancel");
        let reply_gate = dir.join("reply.gate");
        let script = format!(
            r#"
parent=$$
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/prompt"'*)
            : > '{saw_p}'
            (
                while [ ! -f '{gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
                echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"cancelled\"}}}}"
            ) &
            ;;
        *'"method":"session/cancel"'*)
            : > '{saw_c}'
            echo '{{"jsonrpc":"2.0","id":81,"method":"session/request_permission","params":{{"sessionId":"s1","toolCall":{{"toolCallId":"tc-81","title":"In-transit permission"}},"options":[{{"optionId":"allow","kind":"allow_once","name":"Allow"}}]}}}}'
            ;;
    esac
done
"#,
            saw_p = saw_prompt.display(),
            saw_c = saw_cancel.display(),
            gate = reply_gate.display(),
        );
        let ag = stand_in(acct, &script, &dir);
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                ..Default::default()
            },
        );

        let a_cfg = account(acct, "antigravity");
        assert!(send(&a_cfg, &key, "Turn being stopped", None).unwrap().queued.is_none());
        wait_until("prompt in flight", 5, || saw_prompt.exists() && state().sessions[&key].prompt_id.is_some());

        // Stop marks the sent claim `CANCELLED`; adapter emits tc-81 before replying `cancelled`.
        super::super::cancel(&key).unwrap();
        wait_until("in-transit permission recorded while cancelling", 5, || {
            saw_cancel.exists() && state().sessions[&key].permissions.iter().any(|p| p.tool_call == "tc-81")
        });
        assert!(state().sessions[&key].in_prompt_turn(), "sent+cancelled unsettled prompt must still satisfy in_prompt_turn()");

        std::fs::write(&reply_gate, "go").unwrap();
        wait_until("cancelled turn settled and cleared its in-transit permission", 5, || !state().sessions[&key].running);
        assert!(state().sessions[&key].permissions.is_empty(), "in-transit permission owned by cancelled turn must be cleared");
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    /// PR #509 review #17: If the adapter settles `session/prompt` immediately after receiving a
    /// permission answer (before `reply_to_instance_with` reacquires `state()`), `is_out_of_turn`
    /// uses the recorded prompt owner so it does NOT mark `autonomous_busy = true` or stall Turn 2.
    #[test]
    fn fast_prompt_settlement_after_permission_reply_does_not_mark_autonomous_busy() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-509-fast-settle-perm-owner";
        let dir = store::test_dir(acct);
        let key = key_of(Harness::Antigravity, acct, "s1");

        let log = dir.join("fast-settle.log");
        let script = format!(
            r#"
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/prompt"'*)
            printf 'PROMPT:%s\n' "$line" >> '{log}'
            case "$line" in
                *'Turn 1'*)
                    p1_id="$id"
                    echo '{{"jsonrpc":"2.0","id":82,"method":"session/request_permission","params":{{"sessionId":"s1","toolCall":{{"toolCallId":"tc-82","title":"Fast settle"}},"options":[{{"optionId":"allow","kind":"allow_once","name":"Allow"}}]}}}}'
                    ;;
                *)
                    echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
                    ;;
            esac
            ;;
        *'"id":82'*)
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$p1_id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
            ;;
    esac
done
"#,
            log = log.display(),
        );
        let ag = stand_in(acct, &script, &dir);
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                ..Default::default()
            },
        );

        let a_cfg = account(acct, "antigravity");
        assert!(send(&a_cfg, &key, "Turn 1", None).unwrap().queued.is_none());
        wait_until("permission tc-82 open", 5, || state().sessions[&key].permissions.iter().any(|p| p.tool_call == "tc-82"));
        assert!(send(&a_cfg, &key, "Turn 2 queued", None).unwrap().queued.is_some());

        // Answer tc-82; adapter settles Turn 1 immediately. Verify `is_out_of_turn` stays false
        // even when `turn` is already settled, and Turn 2 runs right away without waiting on an idle scan!
        {
            let h = &state().sessions[&key];
            let asked_at = h.permissions[0].asked_at;
            h.turn.as_ref().unwrap().mark_settled();
            assert!(!super::super::permissions::is_out_of_turn(h, asked_at), "recorded turn owner must not flip to autonomous on fast settlement");
        }
        // Reset settled bit for real Turn 1 settlement and answer for real.
        let fresh_turn = Claim::already_sent();
        set(&key, |h| {
            let asked_at = h.permissions[0].asked_at;
            h.permission_owners.insert(asked_at, Some(h.turn.clone().unwrap_or(fresh_turn)));
        });
        super::super::permissions::answer(&key, "tc-82", codealong_peer::api::Answer::Allow).unwrap();
        wait_until("Turn 2 ran immediately without autonomous_busy stall", 5, || {
            !state().sessions[&key].running && std::fs::read_to_string(&log).is_ok_and(|l| l.contains("Turn 2 queued"))
        });
        assert!(!state().sessions[&key].autonomous_busy);
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    /// PR #509 review #18: If `release` invalidates `ConfigOwner` before `switch_mode`'s RPC is
    /// written (`ConfigApply::Stale`), `switch_mode` must return an error instead of falsely
    /// confirming that the requested mode took effect.
    #[test]
    fn switch_mode_returns_error_when_release_invalidates_owner_before_write() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-509-switch-mode-stale-error";
        let dir = store::test_dir(acct);
        let key = key_of(Harness::Antigravity, acct, "s1");

        let saw_resume = dir.join("saw_resume");
        let resume_gate = dir.join("resume.gate");
        let log = dir.join("mode-stale.log");
        let opts_perm = r#"[{"id":"mode","category":"mode","currentValue":"bypassPermissions","options":[{"value":"default"},{"value":"bypassPermissions"}]}]"#;
        let script = format!(
            r#"
parent=$$
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/resume"'*)
            : > '{saw}'
            (while [ ! -f '{gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts}}}}}") &
            ;;
        *'"method":"session/set_config_option"'*)
            printf 'SET_MODE\n' >> '{log}'
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts}}}}}"
            ;;
    esac
done
"#,
            saw = saw_resume.display(),
            gate = resume_gate.display(),
            opts = opts_perm.replace('"', r#"\""#),
            log = log.display(),
        );
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: false,
                held: false,
                options: serde_json::from_str(opts_perm).unwrap(),
                ..Default::default()
            },
        );

        let a_cfg = account(acct, "antigravity");
        let (a_bg, k_bg) = (a_cfg.clone(), key.clone());
        let mode_sw = std::thread::spawn(move || switch_mode(&a_bg, &k_bg, "default", None));
        wait_until("switch_mode blocked in session/resume", 5, || saw_resume.exists());

        // Remove the session (invalidating `ConfigOwnerGuard`) while `switch_mode` is waiting!
        state().sessions.remove(&key);
        std::fs::write(&resume_gate, "go").unwrap();
        assert!(mode_sw.join().unwrap().is_err(), "switch_mode must fail when owner was invalidated by release");
        assert!(!log.exists(), "invalidated switch_mode must write zero config RPCs");
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    /// PR #511 review #5: `apply_queued_switch` resolves model (and any model fallback) FIRST
    /// before evaluating effort against the resolved model's `configOptions`, and restores a
    /// previously succeeded effort if a model switch resets `thought_level`.
    #[test]
    fn pr511_effort_evaluated_after_model_fallback_and_restored_after_model_switch() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));

        // Part A: Replacement resumes on `sonnet` (offering only `medium`), refuses `titan`,
        // restores fallback `opus` (whose options offer `high`), then applies `high` effort.
        {
            let acct = "test-511-effort-after-model-fallback";
            let dir = store::test_dir(acct);
            let hosted_path = dir.join("hosted.json");
            let key = key_of(Harness::Antigravity, acct, "s1");
            remember_in(&hosted_path, Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned())).unwrap();

            let opts_sonnet = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"medium"}]}]"#;
            let opts_opus = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"sonnet"},{"value":"opus"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"medium"},{"value":"high"}]}]"#;
            let opts_opus_high = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"sonnet"},{"value":"opus"}]},{"id":"thought_level","category":"thought_level","currentValue":"high","options":[{"value":"medium"},{"value":"high"}]}]"#;
            let log = dir.join("fallback-effort.log");
            let script = format!(
                r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) printf 'RESUME\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/set_config_option"'*'"value":"opus"'*) printf 'SET:opus\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/set_config_option"'*'"value":"high"'*) printf 'SET:high\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
                log.display(),
                opts_sonnet.replace('"', r#"\""#),
                log.display(),
                opts_opus.replace('"', r#"\""#),
                log.display(),
                opts_opus_high.replace('"', r#"\""#),
                log.display(),
            );
            let ag = stand_in(acct, &script, &dir);
            *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
            let cold = load_remembered_in(&hosted_path, 2000)[0].clone().into_hosted(2000);
            state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold });

            let follow_up = queue::make_as(crate::send::by_codealong("Follow-up after opus+high"), Some(QueueAuthor::Codealong));
            let carried = HandedRecoveredQueue {
                key: key.clone(),
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                queue: vec![follow_up],
                dispatch_idle_priority: true,
                pending_model: Some("titan".into()),
                fallback_model: Some("opus".into()),
                pending_effort: Some("high".into()),
                ..Default::default()
            };
            let a_cfg = account(acct, "antigravity");
            assert_eq!(handover::take_over_recovered_queues_with(vec![carried], false), 1);
            assert_eq!(handover::flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_cfg.clone())), 1);
            wait_until("fallback opus, high effort, and follow-up executed", 5, || {
                !state().sessions[&key].running && std::fs::read_to_string(&log).is_ok_and(|l| l.contains("Follow-up after opus+high"))
            });
            let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
            assert_eq!(lines.len(), 4, "expected RESUME, SET:opus, SET:high, PROMPT: {lines:?}");
            assert_eq!(lines[0], "RESUME");
            assert_eq!(lines[1], "SET:opus");
            assert_eq!(lines[2], "SET:high");
            assert!(lines[3].contains("Follow-up after opus+high"));
            {
                let h = &state().sessions[&key];
                assert_eq!(current_option(&h.options, "model").as_deref(), Some("opus"));
                assert_eq!(current_option(&h.options, "thought_level").as_deref(), Some("high"));
            }
            drop(ag);
            cleanup(acct, &key, &dir);
        }

        // Part B: Switching model resets `thought_level` to `medium`, so `apply_queued_switch`
        // restores the previously succeeded `high` effort against the new model's options.
        {
            let acct = "test-511-restore-effort-after-model-switch";
            let dir = store::test_dir(acct);
            let key = key_of(Harness::Antigravity, acct, "s1");
            let opts_sonnet_high = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]},{"id":"thought_level","category":"thought_level","currentValue":"high","options":[{"value":"medium"},{"value":"high"}]}]"#;
            let opts_opus_reset = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"sonnet"},{"value":"opus"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"medium"},{"value":"high"}]}]"#;
            let opts_opus_high = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"sonnet"},{"value":"opus"}]},{"id":"thought_level","category":"thought_level","currentValue":"high","options":[{"value":"medium"},{"value":"high"}]}]"#;
            let log = dir.join("restore-effort.log");
            let script = format!(
                r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"value":"opus"'*) printf 'SET:opus\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"value":"high"'*) printf 'SET:high\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; esac; done"#,
                log.display(),
                opts_opus_reset.replace('"', r#"\""#),
                log.display(),
                opts_opus_high.replace('"', r#"\""#),
            );
            let ag = stand_in(acct, &script, &dir);
            let turn = Claim::default();
            state().sessions.insert(
                key.clone(),
                Hosted {
                    account: acct.into(),
                    id: "s1".into(),
                    cwd: dir.to_string_lossy().into_owned(),
                    loaded: true,
                    held: true,
                    running: true,
                    turn: Some(turn.clone()),
                    succeeded_switch: (None, Some("high".into())),
                    options: serde_json::from_str(opts_sonnet_high).unwrap(),
                    ..Default::default()
                },
            );
            let (err, model_ok, _effort_ok) = apply_queued_switch(
                &ag,
                &key,
                "s1",
                &turn,
                PendingSwitch {
                    model: Some(OrderedSwitch::new("opus", 1)),
                    effort: None,
                    prev_inherited: (None, Some("high".into())),
                    options: serde_json::from_str(opts_sonnet_high).unwrap(),
                },
            );
            assert_eq!(err, None, "restoring previous effort should succeed cleanly");
            assert!(model_ok);
            let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
            assert_eq!(lines, vec!["SET:opus", "SET:high"]);
            {
                let h = &state().sessions[&key];
                assert_eq!(current_option(&h.options, "model").as_deref(), Some("opus"));
                assert_eq!(current_option(&h.options, "thought_level").as_deref(), Some("high"));
                assert_eq!(h.succeeded_switch, (Some("opus".into()), Some("high".into())));
            }
            drop(ag);
            cleanup(acct, &key, &dir);
        }
    }

    /// PR #511 review #6: A succeeded model RPC commits `h.succeeded_switch.0` immediately BEFORE
    /// the subsequent effort RPC runs, so a handover interrupting a stalled effort after a newer
    /// model (`titan`) is queued carries `fallback_model = Some("opus")` and restores `opus` when
    /// the replacement rejects `titan`.
    #[test]
    fn pr511_succeeded_model_committed_before_stalled_effort_survives_newer_model_handover() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-511-commit-model-before-effort";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");
        remember_in(&hosted_path, Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned())).unwrap();

        let opts_sonnet = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"medium"},{"value":"high"}]}]"#;
        let opts_opus = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"sonnet"},{"value":"opus"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"medium"},{"value":"high"}]}]"#;
        let opts_opus_high = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"sonnet"},{"value":"opus"}]},{"id":"thought_level","category":"thought_level","currentValue":"high","options":[{"value":"medium"},{"value":"high"}]}]"#;

        let saw_effort = dir.join("saw_effort");
        let effort_gate = dir.join("effort_gate");
        let script1 = format!(
            r#"
parent=$$
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/set_config_option"'*'"value":"opus"'*)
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
            opts_m = opts_opus.replace('"', r#"\""#),
            saw_e = saw_effort.display(),
            gate_e = effort_gate.display(),
            opts_e = opts_opus_high.replace('"', r#"\""#),
        );
        let ag1 = stand_in(acct, &script1, &dir);
        let follow_up = queue::make_as(crate::send::by_codealong("Follow-up after mid-batch handover"), Some(QueueAuthor::Codealong));
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                pending_model: Some("opus".into()),
                pending_effort: Some("high".into()),
                queue: vec![follow_up],
                options: serde_json::from_str(opts_sonnet).unwrap(),
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        queue::flush_queued(ag1.clone(), key.clone());
        wait_until("model opus committed and effort high stalled", 5, || {
            saw_effort.exists() && state().sessions[&key].succeeded_switch.0.as_deref() == Some("opus")
        });

        // Queue a newer model `titan` while the effort RPC is still stalled, then hand over.
        state().sessions.get_mut(&key).unwrap().pending_model = Some("titan".into());
        let (_handed, recovered) = handover::hand_over_with(|a| a == acct);
        let rec = recovered.iter().find(|r| r.key == key).expect("mid-batch handover must recover switch state");
        assert_eq!(rec.pending_model.as_deref(), Some("titan"));
        assert_eq!(rec.fallback_model.as_deref(), Some("opus"), "committed model opus must survive as fallback_model");
        assert_eq!(rec.pending_effort.as_deref(), Some("high"));

        drop(ag1);
        state().agents.remove(acct);
        state().sessions.remove(&key);

        // Replacement adapter resumes on `sonnet`, does not offer `titan`, restores `opus`, then sets `high`.
        let log2 = dir.join("repl-commit-model.log");
        let script2 = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) printf 'RESUME\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/set_config_option"'*'"value":"opus"'*) printf 'SET:opus\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/set_config_option"'*'"value":"high"'*) printf 'SET:high\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            log2.display(),
            opts_sonnet.replace('"', r#"\""#),
            log2.display(),
            opts_opus.replace('"', r#"\""#),
            log2.display(),
            opts_opus_high.replace('"', r#"\""#),
            log2.display(),
        );
        let ag2 = stand_in(acct, &script2, &dir);
        *ag2.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let cold2 = load_remembered_in(&hosted_path, 3000)[0].clone().into_hosted(3000);
        state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold2 });
        let a_cfg = account(acct, "antigravity");
        let rt: Vec<HandedRecoveredQueue> = serde_json::from_str(&serde_json::to_string(&recovered).unwrap()).unwrap();
        assert_eq!(handover::take_over_recovered_queues_with(rt, false), 1);
        assert_eq!(handover::flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_cfg.clone())), 1);
        wait_until("replacement restored opus, applied high, and sent follow-up", 5, || {
            !state().sessions[&key].running && std::fs::read_to_string(&log2).is_ok_and(|l| l.contains("Follow-up after mid-batch handover"))
        });
        let lines: Vec<String> = std::fs::read_to_string(&log2).unwrap().lines().map(str::to_string).collect();
        assert_eq!(lines[0], "RESUME");
        assert_eq!(lines[1], "SET:opus");
        assert_eq!(lines[2], "SET:high");
        assert!(lines[3].contains("Follow-up after mid-batch handover"));
        drop(ag2);
        cleanup(acct, &key, &dir);
    }

    /// PR #511 review #10: When BOTH the primary model (`titan`) and fallback model (`opus`) fail,
    /// `apply_queued_switch` reports both failures plus the active model (`sonnet`) and clears
    /// `h.inherited_switch.0` / `h.succeeded_switch.0` so the board overlay reflects `sonnet`.
    #[test]
    fn pr511_rejected_model_and_fallback_reports_both_and_clears_inherited_switch() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-511-both-model-and-fallback-fail";
        let dir = store::test_dir(acct);
        let key = key_of(Harness::Antigravity, acct, "s1");
        let opts_sonnet = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"titan"},{"value":"opus"}]}]"#;
        let script = r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/set_config_option"'*'"value":"titan"'*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{\"code\":-32603,\"message\":\"titan unavailable\"}}";; *'"method":"session/set_config_option"'*'"value":"opus"'*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{\"code\":-32603,\"message\":\"opus quota exceeded\"}}";; esac; done"#;
        let ag = stand_in(acct, script, &dir);
        let turn = Claim::default();
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                running: true,
                turn: Some(turn.clone()),
                inherited_switch: (Some("titan".into()), None),
                succeeded_switch: (Some("opus".into()), None),
                options: serde_json::from_str(opts_sonnet).unwrap(),
                ..Default::default()
            },
        );
        let (err, model_ok, _effort_ok) = apply_queued_switch(
            &ag,
            &key,
            "s1",
            &turn,
            PendingSwitch {
                model: Some(OrderedSwitch::new("titan", 1)),
                effort: None,
                prev_inherited: (Some("opus".into()), None),
                options: serde_json::from_str(opts_sonnet).unwrap(),
            },
        );
        assert!(!model_ok);
        let msg = err.expect("failed primary + fallback must return an error message");
        assert!(msg.contains("titan unavailable"), "error must include primary failure: {msg}");
        assert!(msg.contains("opus") && msg.contains("opus quota exceeded"), "error must include fallback failure: {msg}");
        assert!(msg.contains("staying on sonnet"), "error must report remaining active model: {msg}");
        {
            let h = &state().sessions[&key];
            assert_eq!(h.inherited_switch.0, None, "rejected fallback must NOT remain in inherited_switch");
            assert_eq!(h.succeeded_switch.0, None, "rejected fallback must NOT remain in succeeded_switch");
            let mut s = crate::fixtures::session(&key);
            overlay(h, &mut s, None);
            assert_eq!(s.model.as_deref(), Some("sonnet"), "overlay must show active model sonnet, not rejected fallback");
        }
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    /// PR #515 review #3: When primary `titan` is rejected and fallback `opus` succeeds BEFORE
    /// a stalled effort RPC, `commit_model_result` immediately updates `inherited_switch.0` to
    /// `opus` and appends the `titan` rejection to `turn_switch_err`, so handover during the
    /// stalled effort exports `opus` + the error and never retries `titan`.
    #[test]
    fn pr515_fallback_model_and_rejection_error_committed_before_stalled_effort_handover() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-515-fallback-commit-before-effort";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");
        remember_in(&hosted_path, Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned())).unwrap();

        let opts_sonnet = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"medium"},{"value":"high"}]}]"#;
        let opts_opus = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"sonnet"},{"value":"opus"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"medium"},{"value":"high"}]}]"#;
        let opts_opus_high = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"sonnet"},{"value":"opus"}]},{"id":"thought_level","category":"thought_level","currentValue":"high","options":[{"value":"medium"},{"value":"high"}]}]"#;

        let saw_effort = dir.join("saw_effort");
        let effort_gate = dir.join("effort_gate");
        let script1 = format!(
            r#"
parent=$$
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/set_config_option"'*'"value":"opus"'*)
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
            opts_m = opts_opus.replace('"', r#"\""#),
            saw_e = saw_effort.display(),
            gate_e = effort_gate.display(),
            opts_e = opts_opus_high.replace('"', r#"\""#),
        );
        let ag1 = stand_in(acct, &script1, &dir);
        let follow_up = queue::make_as(crate::send::by_codealong("Follow-up after fallback model handover"), Some(QueueAuthor::Codealong));
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                pending_model: Some("titan".into()),
                pending_effort: Some("high".into()),
                succeeded_switch: (Some("opus".into()), None),
                queue: vec![follow_up],
                options: serde_json::from_str(opts_sonnet).unwrap(),
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        queue::flush_queued(ag1.clone(), key.clone());
        wait_until("fallback opus and titan rejection committed before stalled effort", 5, || {
            saw_effort.exists()
                && state().sessions[&key].inherited_switch.0.as_deref() == Some("opus")
                && state().sessions[&key].turn_switch_err.as_deref().is_some_and(|e| e.contains("titan"))
        });

        let (_handed, recovered) = handover::hand_over_with(|a| a == acct);
        let rec = recovered.iter().find(|r| r.key == key).expect("handover during stalled effort must recover state");
        assert_eq!(rec.pending_model.as_deref(), Some("opus"), "resolved fallback opus must replace rejected titan");
        assert_eq!(rec.pending_effort.as_deref(), Some("high"));
        assert!(rec.turn_switch_err.as_deref().is_some_and(|e| e.contains("titan")), "titan rejection error must survive handover: {:?}", rec.turn_switch_err);

        drop(ag1);
        state().agents.remove(acct);
        state().sessions.remove(&key);

        let log2 = dir.join("repl-fallback.log");
        let script2 = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) printf 'RESUME\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/set_config_option"'*'"value":"titan"'*) printf 'SET:titan\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{{\"code\":-32603,\"message\":\"should not retry\"}}}}";; *'"method":"session/set_config_option"'*'"value":"opus"'*) printf 'SET:opus\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/set_config_option"'*'"value":"high"'*) printf 'SET:high\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            log2.display(),
            opts_sonnet.replace('"', r#"\""#),
            log2.display(),
            log2.display(),
            opts_opus.replace('"', r#"\""#),
            log2.display(),
            opts_opus_high.replace('"', r#"\""#),
            log2.display(),
        );
        let ag2 = stand_in(acct, &script2, &dir);
        *ag2.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let cold2 = load_remembered_in(&hosted_path, 3000)[0].clone().into_hosted(3000);
        state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold2 });
        let a_cfg = account(acct, "antigravity");
        let rt: Vec<HandedRecoveredQueue> = serde_json::from_str(&serde_json::to_string(&recovered).unwrap()).unwrap();
        assert_eq!(handover::take_over_recovered_queues_with(rt, false), 1);
        assert_eq!(handover::flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_cfg.clone())), 1);
        wait_until("replacement applied opus + high without retrying titan", 5, || {
            !state().sessions[&key].running && std::fs::read_to_string(&log2).is_ok_and(|l| l.contains("Follow-up after fallback model handover"))
        });
        let lines: Vec<String> = std::fs::read_to_string(&log2).unwrap().lines().map(str::to_string).collect();
        assert!(!lines.iter().any(|l| l.contains("SET:titan")), "replacement must NEVER retry rejected titan: {lines:?}");
        assert_eq!(lines[0], "RESUME");
        assert_eq!(lines[1], "SET:opus");
        assert_eq!(lines[2], "SET:high");
        assert!(state().sessions[&key].error.as_deref().is_some_and(|e| e.contains("titan")), "carried titan rejection error must surface: {:?}", state().sessions[&key].error);
        drop(ag2);
        cleanup(acct, &key, &dir);
    }

    /// PR #515 review #4: If batch 1 succeeds with `effort = "high"` and batch 2 succeeds with
    /// compound model `opus-low`, the effort slots (`inherited_switch.1`, `succeeded_switch.1`)
    /// are cleared so handover before prompt start replays `opus-low` without replaying stale `high`.
    #[test]
    fn pr515_compound_model_in_second_batch_clears_earlier_effort_across_handover() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-515-compound-clears-earlier-effort";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, acct, "s1");
        remember_in(&hosted_path, Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned())).unwrap();

        let opts_init = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"low"},{"value":"medium"},{"value":"high"}]}]"#;
        let opts_high = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]},{"id":"thought_level","category":"thought_level","currentValue":"high","options":[{"value":"low"},{"value":"medium"},{"value":"high"}]}]"#;
        let opts_opus = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"sonnet"},{"value":"opus"}]},{"id":"thought_level","category":"thought_level","currentValue":"high","options":[{"value":"low"},{"value":"medium"},{"value":"high"}]}]"#;
        let opts_opus_low = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"sonnet"},{"value":"opus"}]},{"id":"thought_level","category":"thought_level","currentValue":"low","options":[{"value":"low"},{"value":"medium"},{"value":"high"}]}]"#;

        let script1 = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"value":"high"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"value":"opus"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"value":"low"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; esac; done"#,
            opts_high.replace('"', r#"\""#),
            opts_opus.replace('"', r#"\""#),
            opts_opus_low.replace('"', r#"\""#),
        );
        let ag1 = stand_in(acct, &script1, &dir);
        let follow_up = queue::make_as(crate::send::by_codealong("Follow-up must stay opus-low"), Some(QueueAuthor::Codealong));
        let turn = Claim::default();
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                running: true,
                phase: super::super::Phase::SwitchWorker,
                turn: Some(turn.clone()),
                pending_effort: Some("high".into()),
                queue: vec![follow_up],
                options: serde_json::from_str(opts_init).unwrap(),
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );

        // Batch 1: effort = "high" succeeds.
        let p1 = take_pending_switch(&key, &turn).unwrap();
        let (err1, _, ok1) = apply_queued_switch(&ag1, &key, "s1", &turn, p1);
        assert_eq!(err1, None);
        assert!(ok1);
        assert_eq!(state().sessions[&key].succeeded_switch.1.as_deref(), Some("high"));

        // Batch 2: compound model = "opus-low" succeeds -> must clear stale `high` effort slots!
        state().sessions.get_mut(&key).unwrap().pending_model = Some("opus-low".into());
        let p2 = take_pending_switch(&key, &turn).unwrap();
        let (err2, ok2, _) = apply_queued_switch(&ag1, &key, "s1", &turn, p2);
        assert_eq!(err2, None);
        assert!(ok2);
        {
            let h = &state().sessions[&key];
            assert_eq!(h.inherited_switch, (Some("opus-low".into()), None), "compound model must clear inherited_switch.1");
            assert_eq!(h.succeeded_switch, (Some("opus-low".into()), None), "compound model must clear succeeded_switch.1");
        }

        // Handover before prompt starts -> must export `opus-low` with NO stale `high` effort.
        let (_handed, recovered) = handover::hand_over_with(|a| a == acct);
        let rec = recovered.iter().find(|r| r.key == key).expect("handover must carry opus-low");
        assert_eq!(rec.pending_model.as_deref(), Some("opus-low"));
        assert_eq!(rec.pending_effort, None, "handover must NOT replay stale high effort after opus-low");

        drop(ag1);
        state().agents.remove(acct);
        state().sessions.remove(&key);

        let log2 = dir.join("compound-repl.log");
        let script2 = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) printf 'RESUME\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/set_config_option"'*'"value":"opus"'*) printf 'SET:opus\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/set_config_option"'*'"value":"low"'*) printf 'SET:low\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/set_config_option"'*'"value":"high"'*) printf 'SET:high\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            log2.display(),
            opts_init.replace('"', r#"\""#),
            log2.display(),
            opts_opus.replace('"', r#"\""#),
            log2.display(),
            opts_opus_low.replace('"', r#"\""#),
            log2.display(),
            opts_high.replace('"', r#"\""#),
            log2.display(),
        );
        let ag2 = stand_in(acct, &script2, &dir);
        *ag2.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let cold2 = load_remembered_in(&hosted_path, 3000)[0].clone().into_hosted(3000);
        state().sessions.insert(key.clone(), Hosted { loaded: false, held: false, remembered_file: Some(hosted_path.clone()), ..cold2 });
        let a_cfg = account(acct, "antigravity");
        let rt: Vec<HandedRecoveredQueue> = serde_json::from_str(&serde_json::to_string(&recovered).unwrap()).unwrap();
        assert_eq!(handover::take_over_recovered_queues_with(rt, false), 1);
        assert_eq!(handover::flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_cfg.clone())), 1);
        wait_until("replacement applied opus-low without replaying high", 5, || {
            !state().sessions[&key].running && std::fs::read_to_string(&log2).is_ok_and(|l| l.contains("Follow-up must stay opus-low"))
        });
        let lines: Vec<String> = std::fs::read_to_string(&log2).unwrap().lines().map(str::to_string).collect();
        assert!(!lines.iter().any(|l| l == "SET:high"), "replacement must NEVER replay stale high effort: {lines:?}");
        assert_eq!(lines[0], "RESUME");
        assert_eq!(lines[1], "SET:opus");
        assert_eq!(lines[2], "SET:low");
        drop(ag2);
        cleanup(acct, &key, &dir);
    }

    /// PR #515 review #8: When a `config_option_update` notification publishes newer options
    /// (adding `high` effort) while a model RPC (primary or fallback) is in flight, the effort
    /// step must evaluate against the sequence-winning notification options rather than the stale
    /// model reply that omitted `high`.
    #[test]
    fn pr515_config_option_update_during_model_rpc_wins_options_for_effort_step() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));

        for use_fallback in [false, true] {
            let tag = if use_fallback { "fallback" } else { "primary" };
            let acct = format!("test-515-notify-wins-effort-{tag}");
            let dir = store::test_dir(&acct);
            let key = key_of(Harness::Antigravity, &acct, "s1");

            let opts_init = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"medium"}]}]"#;
            let opts_opus_stale = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"sonnet"},{"value":"opus"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"medium"}]}]"#;
            let opts_opus_notify = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"sonnet"},{"value":"opus"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"medium"},{"value":"high"}]}]"#;
            let opts_opus_high = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"sonnet"},{"value":"opus"}]},{"id":"thought_level","category":"thought_level","currentValue":"high","options":[{"value":"medium"},{"value":"high"}]}]"#;

            let log = dir.join("notify-wins.log");
            let saw_opus = dir.join("saw_opus");
            let opus_gate = dir.join("opus_gate");
            let script = format!(
                r#"
parent=$$
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/set_config_option"'*'"value":"opus"'*)
            printf 'SET:opus\n' >> '{log}'
            : > '{saw}'
            while [ ! -f '{gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts_stale}}}}}"
            ;;
        *'"method":"session/set_config_option"'*'"value":"high"'*)
            printf 'SET:high\n' >> '{log}'
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts_high}}}}}"
            ;;
    esac
done
"#,
                log = log.display(),
                saw = saw_opus.display(),
                gate = opus_gate.display(),
                opts_stale = opts_opus_stale.replace('"', r#"\""#),
                opts_high = opts_opus_high.replace('"', r#"\""#),
            );
            let ag = stand_in(&acct, &script, &dir);
            let turn = Claim::default();
            state().sessions.insert(
                key.clone(),
                Hosted {
                    account: acct.clone(),
                    id: "s1".into(),
                    cwd: dir.to_string_lossy().into_owned(),
                    loaded: true,
                    held: true,
                    running: true,
                    turn: Some(turn.clone()),
                    inherited_switch: (Some(if use_fallback { "titan" } else { "opus" }.into()), Some("high".into())),
                    succeeded_switch: (use_fallback.then(|| "opus".into()), None),
                    options: serde_json::from_str(opts_init).unwrap(),
                    ..Default::default()
                },
            );
            let (ag_bg, key_bg, turn_bg) = (ag.clone(), key.clone(), turn.clone());
            let opts_bg: Value = serde_json::from_str(opts_init).unwrap();
            let req_model = if use_fallback { "titan" } else { "opus" }.to_string();
            let prev_inh = (use_fallback.then(|| "opus".into()), None);
            let worker = std::thread::spawn(move || {
                apply_queued_switch(
                    &ag_bg,
                    &key_bg,
                    "s1",
                    &turn_bg,
                    PendingSwitch { model: Some(OrderedSwitch::new(req_model, 1)), effort: Some(OrderedSwitch::new("high", 2)), prev_inherited: prev_inh, options: opts_bg },
                )
            });

            wait_until("opus RPC in flight", 5, || saw_opus.exists());
            // Deliver a newer `config_option_update` adding `high` BEFORE the stale `opus` reply arrives.
            let notify_opts: Value = serde_json::from_str(opts_opus_notify).unwrap();
            super::super::hear(
                &acct,
                &ag.client,
                &json!({
                    "jsonrpc": "2.0",
                    "method": "session/update",
                    "params": {
                        "sessionId": "s1",
                        "update": { "sessionUpdate": "config_option_update", "configOptions": notify_opts }
                    }
                }),
            );
            std::fs::write(&opus_gate, "go").unwrap();

            let (err, model_ok, effort_ok) = worker.join().unwrap();
            assert_eq!(model_ok, !use_fallback);
            assert!(effort_ok, "{tag}: effort step must see newer config_option_update options and succeed (err={err:?})");
            let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
            assert_eq!(lines, vec!["SET:opus", "SET:high"], "{tag}: effort RPC must be sent using notification options");
            assert_eq!(current_option(&state().sessions[&key].options, "thought_level").as_deref(), Some("high"));
            drop(ag);
            cleanup(&acct, &key, &dir);
        }
    }

    /// PR #521 review #6: After `high` succeeded in an earlier batch, queuing compound `opus-low`
    /// plus a refused explicit effort `xhigh` must record `low` as the confirmed fallback BEFORE
    /// trying `xhigh`, so refusing `xhigh` stays on `low` (never restoring stale `high`), and a
    /// handover during a stalled `xhigh` carries `pending_effort = xhigh` + `fallback_effort = low`.
    #[test]
    fn pr521_compound_model_with_refused_explicit_effort_keeps_compound_level_instead_of_stale_effort() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));

        // Part A: `opus-low` succeeds, then explicit `xhigh` is refused -> must stay on `low`!
        {
            let acct = "test-521-compound-then-refused-effort";
            let dir = store::test_dir(acct);
            let key = key_of(Harness::Antigravity, acct, "s1");
            let log = dir.join("compound-refused-effort.log");

            let opts_init = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]},{"id":"thought_level","category":"thought_level","currentValue":"high","options":[{"value":"low"},{"value":"medium"},{"value":"high"},{"value":"xhigh"}]}]"#;
            let opts_opus = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"sonnet"},{"value":"opus"}]},{"id":"thought_level","category":"thought_level","currentValue":"high","options":[{"value":"low"},{"value":"medium"},{"value":"high"},{"value":"xhigh"}]}]"#;
            let opts_opus_low = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"sonnet"},{"value":"opus"}]},{"id":"thought_level","category":"thought_level","currentValue":"low","options":[{"value":"low"},{"value":"medium"},{"value":"high"},{"value":"xhigh"}]}]"#;
            let script = format!(
                r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"value":"opus"'*) printf 'SET:opus\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"value":"low"'*) printf 'SET:low\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"value":"xhigh"'*) printf 'SET:xhigh\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{{\"code\":-32603,\"message\":\"xhigh refused\"}}}}";; *'"value":"high"'*) printf 'SET:high\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; esac; done"#,
                log.display(),
                opts_opus.replace('"', r#"\""#),
                log.display(),
                opts_opus_low.replace('"', r#"\""#),
                log.display(),
                log.display(),
                opts_opus.replace('"', r#"\""#),
            );
            let ag = stand_in(acct, &script, &dir);
            let turn = Claim::default();
            state().sessions.insert(
                key.clone(),
                Hosted {
                    account: acct.into(),
                    id: "s1".into(),
                    cwd: dir.to_string_lossy().into_owned(),
                    loaded: true,
                    held: true,
                    running: true,
                    turn: Some(turn.clone()),
                    inherited_switch: (Some("opus-low".into()), Some("xhigh".into())),
                    succeeded_switch: (None, Some("high".into())),
                    options: serde_json::from_str(opts_init).unwrap(),
                    ..Default::default()
                },
            );
            let (err, model_ok, effort_ok) = apply_queued_switch(
                &ag,
                &key,
                "s1",
                &turn,
                PendingSwitch {
                    model: Some(OrderedSwitch::new("opus-low", 1)),
                    effort: Some(OrderedSwitch::new("xhigh", 2)),
                    prev_inherited: (None, Some("high".into())),
                    options: serde_json::from_str(opts_init).unwrap(),
                },
            );
            assert!(model_ok);
            assert!(!effort_ok);
            assert!(err.as_deref().is_some_and(|e| e.contains("xhigh refused")));
            let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
            assert!(!lines.iter().any(|l| l == "SET:high"), "must NOT restore stale high over opus-low: {lines:?}");
            assert_eq!(lines, vec!["SET:opus", "SET:low", "SET:xhigh"]);
            {
                let h = &state().sessions[&key];
                assert_eq!(current_option(&h.options, "thought_level").as_deref(), Some("low"));
                assert_eq!(h.succeeded_switch, (Some("opus-low".into()), Some("low".into())));
            }
            drop(ag);
            cleanup(acct, &key, &dir);
        }

        // Part B: Handover while explicit `xhigh` is stalled after `opus-low` succeeded carries
        // `pending_effort = xhigh` and `fallback_effort = low` (NOT stale `high`).
        {
            let acct = "test-521-compound-stalled-effort-handover";
            let dir = store::test_dir(acct);
            let key = key_of(Harness::Antigravity, acct, "s1");
            let saw_xhigh = dir.join("saw_xhigh");
            let xhigh_gate = dir.join("xhigh_gate");
            let opts_init = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]},{"id":"thought_level","category":"thought_level","currentValue":"high","options":[{"value":"low"},{"value":"medium"},{"value":"high"},{"value":"xhigh"}]}]"#;
            let opts_opus = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"sonnet"},{"value":"opus"}]},{"id":"thought_level","category":"thought_level","currentValue":"high","options":[{"value":"low"},{"value":"medium"},{"value":"high"},{"value":"xhigh"}]}]"#;
            let opts_opus_low = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"sonnet"},{"value":"opus"}]},{"id":"thought_level","category":"thought_level","currentValue":"low","options":[{"value":"low"},{"value":"medium"},{"value":"high"},{"value":"xhigh"}]}]"#;
            let script = format!(
                r#"
parent=$$
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"value":"opus"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts_o}}}}}" ;;
        *'"value":"low"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts_l}}}}}" ;;
        *'"value":"xhigh"'*)
            : > '{saw}'
            while [ ! -f '{gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{{\"code\":-32603,\"message\":\"xhigh refused\"}}}}"
            ;;
    esac
done
"#,
                opts_o = opts_opus.replace('"', r#"\""#),
                opts_l = opts_opus_low.replace('"', r#"\""#),
                saw = saw_xhigh.display(),
                gate = xhigh_gate.display(),
            );
            let ag = stand_in(acct, &script, &dir);
            state().sessions.insert(
                key.clone(),
                Hosted {
                    account: acct.into(),
                    id: "s1".into(),
                    cwd: dir.to_string_lossy().into_owned(),
                    loaded: true,
                    held: true,
                    pending_model: Some("opus-low".into()),
                    pending_effort: Some("xhigh".into()),
                    succeeded_switch: (None, Some("high".into())),
                    options: serde_json::from_str(opts_init).unwrap(),
                    ..Default::default()
                },
            );
            queue::flush_queued(ag.clone(), key.clone());
            wait_until("opus-low committed fallback low and xhigh stalled", 5, || {
                saw_xhigh.exists() && state().sessions[&key].succeeded_switch.1.as_deref() == Some("low")
            });
            let (_handed, recovered) = handover::hand_over_with(|a| a == acct);
            let rec = recovered.iter().find(|r| r.key == key).expect("handover during stalled xhigh must recover");
            assert_eq!(rec.pending_model.as_deref(), Some("opus-low"));
            assert_eq!(rec.pending_effort.as_deref(), Some("xhigh"), "explicit xhigh must stay pending for handover");
            assert_eq!(rec.fallback_effort.as_deref(), Some("low"), "compound level low must replace stale high as fallback_effort");
            drop(ag);
            cleanup(acct, &key, &dir);
        }
    }

    /// PR #521 review #7: A `config_option_update` arriving during the base RPC of a compound
    /// model (`opus-low`) that adds `low` must win over a stale base reply omitting `low`, so
    /// `set_model_for` sends `SET:low` instead of rolling back `opus`.
    #[test]
    fn pr521_config_option_update_during_compound_base_rpc_enables_level_without_rollback() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-521-compound-notify-between-rpcs";
        let dir = store::test_dir(acct);
        let key = key_of(Harness::Antigravity, acct, "s1");

        let opts_init = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"medium"}]}]"#;
        let opts_opus_stale = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"sonnet"},{"value":"opus"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"medium"}]}]"#;
        let opts_opus_notify = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"sonnet"},{"value":"opus"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"low"},{"value":"medium"}]}]"#;
        let opts_opus_low = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"sonnet"},{"value":"opus"}]},{"id":"thought_level","category":"thought_level","currentValue":"low","options":[{"value":"low"},{"value":"medium"}]}]"#;

        let log = dir.join("compound-notify.log");
        let saw_base = dir.join("saw_base");
        let base_gate = dir.join("base_gate");
        let script = format!(
            r#"
parent=$$
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/set_config_option"'*'"value":"opus"'*)
            printf 'SET:opus\n' >> '{log}'
            : > '{saw}'
            while [ ! -f '{gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts_stale}}}}}"
            ;;
        *'"method":"session/set_config_option"'*'"value":"low"'*)
            printf 'SET:low\n' >> '{log}'
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts_low}}}}}"
            ;;
        *'"method":"session/set_config_option"'*'"value":"sonnet"'*)
            printf 'ROLLBACK:sonnet\n' >> '{log}'
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts_init}}}}}"
            ;;
    esac
done
"#,
            log = log.display(),
            saw = saw_base.display(),
            gate = base_gate.display(),
            opts_stale = opts_opus_stale.replace('"', r#"\""#),
            opts_low = opts_opus_low.replace('"', r#"\""#),
            opts_init = opts_init.replace('"', r#"\""#),
        );
        let ag = stand_in(acct, &script, &dir);
        let turn = Claim::default();
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                running: true,
                turn: Some(turn.clone()),
                inherited_switch: (Some("opus-low".into()), None),
                options: serde_json::from_str(opts_init).unwrap(),
                ..Default::default()
            },
        );
        let (ag_bg, key_bg, turn_bg) = (ag.clone(), key.clone(), turn.clone());
        let opts_bg: Value = serde_json::from_str(opts_init).unwrap();
        let worker = std::thread::spawn(move || {
            apply_queued_switch(
                &ag_bg,
                &key_bg,
                "s1",
                &turn_bg,
                PendingSwitch { model: Some(OrderedSwitch::new("opus-low", 1)), effort: None, prev_inherited: (None, None), options: opts_bg },
            )
        });

        wait_until("compound base opus RPC in flight", 5, || saw_base.exists());
        let notify_opts: Value = serde_json::from_str(opts_opus_notify).unwrap();
        super::super::hear(
            acct,
            &ag.client,
            &json!({
                "jsonrpc": "2.0",
                "method": "session/update",
                "params": {
                    "sessionId": "s1",
                    "update": { "sessionUpdate": "config_option_update", "configOptions": notify_opts }
                }
            }),
        );
        std::fs::write(&base_gate, "go").unwrap();

        let (err, model_ok, _) = worker.join().unwrap();
        assert_eq!(err, None, "compound opus-low must succeed using notification options: {err:?}");
        assert!(model_ok);
        let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
        assert_eq!(lines, vec!["SET:opus", "SET:low"], "must send SET:low without rolling back opus: {lines:?}");
        assert_eq!(current_option(&state().sessions[&key].options, "model").as_deref(), Some("opus"));
        assert_eq!(current_option(&state().sessions[&key].options, "thought_level").as_deref(), Some("low"));
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    /// PR #514 review #3: Starting a modelless refresh while an explicit `switch_mode("default")`
    /// reply is still in flight must NOT snapshot the new `mode_gen` alongside the old
    /// `bypassPermissions` mode and write `bypassPermissions` back after `default`.
    #[test]
    fn modelless_refresh_started_while_explicit_mode_reply_is_in_flight_never_reverses_mode() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-514-refresh-during-inflight-mode";
        let dir = store::test_dir(acct);
        let key = key_of(Harness::Antigravity, acct, "s1");

        let log = dir.join("mode-refresh.log");
        let saw_mode = dir.join("saw_mode");
        let mode_gate = dir.join("mode.gate");
        let opts_modelless_perm = r#"[{"id":"mode","category":"mode","currentValue":"bypassPermissions","options":[{"value":"default"},{"value":"bypassPermissions"}]}]"#;
        let opts_default_full = r#"[{"id":"mode","category":"mode","currentValue":"default","options":[{"value":"default"},{"value":"bypassPermissions"}]},{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;
        let opts_default_opus = r#"[{"id":"mode","category":"mode","currentValue":"default","options":[{"value":"default"},{"value":"bypassPermissions"}]},{"id":"model","category":"model","currentValue":"opus","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"configId":"mode"'*'"value":"default"'*) printf 'MODE:default\n' >> '{}'; : > '{}'; (while [ ! -f '{}' ]; do sleep 0.02; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}") & ;; *'"configId":"mode"'*'"value":"bypassPermissions"'*) printf 'MODE:bypassPermissions\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"configId":"model"'*'"value":"opus"'*) printf 'MODEL:opus\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; esac; done"#,
            log.display(),
            saw_mode.display(),
            mode_gate.display(),
            opts_default_full.replace('"', r#"\""#),
            log.display(),
            opts_modelless_perm.replace('"', r#"\""#),
            log.display(),
            opts_default_opus.replace('"', r#"\""#),
        );
        let ag = stand_in(acct, &script, &dir);
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                options: serde_json::from_str(opts_modelless_perm).unwrap(),
                no_model: Some(super::super::NoModel { asked: None }),
                ..Default::default()
            },
        );

        let a_cfg = account(acct, "antigravity");
        let (a_m, k_m) = (a_cfg.clone(), key.clone());
        let mode_sw = std::thread::spawn(move || switch_mode(&a_m, &k_m, "default", None));
        wait_until("explicit switch_mode in flight", 5, || saw_mode.exists());

        // Start a modelless model switch AFTER `mode_gen` was bumped and BEFORE `switch_mode`
        // publishes its reply: it sees old `bypassPermissions` in `h.options` and must wait for
        // `switch_mode` to publish rather than writing `bypassPermissions`.
        let (a_s, k_s) = (a_cfg.clone(), key.clone());
        let model_sw = std::thread::spawn(move || switch(&a_s, &k_s, Switch::Model("opus"), None));
        std::thread::sleep(Duration::from_millis(80));
        assert!(
            !std::fs::read_to_string(&log).unwrap_or_default().contains("MODE:bypassPermissions"),
            "refresh must NOT write old bypassPermissions while explicit switch_mode is in flight"
        );

        std::fs::write(&mode_gate, "go").unwrap();
        assert_eq!(mode_sw.join().unwrap().unwrap(), "default");
        assert_eq!(model_sw.join().unwrap().unwrap(), Switched::Now);

        let events = std::fs::read_to_string(&log).unwrap();
        assert!(!events.contains("MODE:bypassPermissions"), "refresh must NEVER reverse mode back to bypassPermissions: {events}");
        assert!(events.contains("MODEL:opus"), "model switch must succeed after retrying against confirmed mode: {events}");
        {
            let h = &state().sessions[&key];
            assert_eq!(current_option(&h.options, "mode").as_deref(), Some("default"));
            assert_eq!(current_option(&h.options, "model").as_deref(), Some("opus"));
        }
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    /// PR #514 review #5: Overlapping pickups with a configured startup mode (`agentMode = "auto"`)
    /// gate and sequence `start_mode_for` at the writer lock so a superseded pickup cannot write
    /// `auto` after a newer explicit `switch_mode("default")`.
    #[test]
    fn overlapping_pickups_with_startup_mode_gate_and_sequence_start_mode_at_writer() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-514-overlap-pickup-start-mode";
        let dir = store::test_dir(acct);
        let app_home = dir.join("antigravity");
        let cli_home = dir.join("antigravity-cli");
        std::fs::create_dir_all(&app_home).unwrap();
        std::fs::create_dir_all(&cli_home).unwrap();
        std::fs::write(cli_home.join("settings.json"), json!({ "agentMode": "auto" }).to_string()).unwrap();

        let key = key_of(Harness::Antigravity, acct, "s1");
        let log = dir.join("start-mode.log");
        let saw_r1 = dir.join("saw_r1");
        let gate_r1 = dir.join("gate_r1");
        let opts_def = r#"[{"id":"mode","category":"mode","currentValue":"default","options":[{"value":"default"},{"value":"auto"}]}]"#;
        let opts_auto = r#"[{"id":"mode","category":"mode","currentValue":"auto","options":[{"value":"default"},{"value":"auto"}]}]"#;
        let script = format!(
            r#"n=0; while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) n=$((n+1)); if [ "$n" -eq 1 ]; then : > '{}'; (while [ ! -f '{}' ]; do sleep 0.02; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}") & else echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}"; fi ;; *'"configId":"mode"'*'"value":"auto"'*) printf 'SET:auto\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"configId":"mode"'*'"value":"default"'*) printf 'SET:default\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; esac; done"#,
            saw_r1.display(),
            gate_r1.display(),
            opts_def.replace('"', r#"\""#),
            opts_def.replace('"', r#"\""#),
            log.display(),
            opts_auto.replace('"', r#"\""#),
            log.display(),
            opts_def.replace('"', r#"\""#),
        );
        let ag = super::super::connect_as(
            acct,
            Some((Harness::Antigravity, app_home)),
            None,
            super::super::tests::stand_in_sh(&script),
            std::fs::File::create(dir.join("log")).unwrap(),
        )
        .unwrap();
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        state().agents.insert(acct.into(), ag.clone());
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: false,
                held: false,
                ..Default::default()
            },
        );

        // Pickup #1 starts and blocks inside `session/resume`.
        let (ag1, k1, cwd1) = (ag.clone(), key.clone(), dir.to_string_lossy().into_owned());
        let p1 = std::thread::spawn(move || super::super::load(&ag1, &k1, "s1", &cwd1));
        wait_until("pickup #1 paused in session/resume", 5, || saw_r1.exists());

        // Pickup #2 runs to completion (applying startup mode `auto`), then user explicitly sets `default`.
        super::super::load(&ag, &key, "s1", &dir.to_string_lossy()).unwrap();
        assert_eq!(current_option(&state().sessions[&key].options, "mode").as_deref(), Some("auto"));
        let a_cfg = account(acct, "antigravity");
        assert_eq!(switch_mode(&a_cfg, &key, "default", None).unwrap(), "default");

        // Now release Pickup #1: its stale `start_mode_for` must NOT write `auto` after `default`!
        std::fs::write(&gate_r1, "go").unwrap();
        p1.join().unwrap().unwrap();
        let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
        assert_eq!(lines, vec!["SET:auto", "SET:default"], "superseded pickup must NOT write startup mode after explicit default: {lines:?}");
        assert_eq!(current_option(&state().sessions[&key].options, "mode").as_deref(), Some("default"));
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    /// PR #514 review #6: Public `adopt_as` with `model: None, effort: None` carries owner/sequence
    /// through `load_with_meta` -> `tune_adopted` so a newer `config_option_update` arriving during
    /// `session/resume` is never overwritten by the stale resume response.
    #[test]
    fn adopt_without_model_or_effort_preserves_newer_config_notification() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-514-adopt-preserves-notif";
        let dir = store::test_dir(acct);
        let key = key_of(Harness::Antigravity, acct, "s1");

        let saw_resume = dir.join("saw_resume");
        let resume_gate = dir.join("resume.gate");
        let opts_stale = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]},{"id":"mode","category":"mode","currentValue":"bypassPermissions","options":[{"value":"default"},{"value":"bypassPermissions"}]}]"#;
        let opts_newer = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"sonnet"},{"value":"opus"}]},{"id":"mode","category":"mode","currentValue":"default","options":[{"value":"default"},{"value":"bypassPermissions"}]}]"#;
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) : > '{}'; (while [ ! -f '{}' ]; do sleep 0.02; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}") & ;; esac; done"#,
            saw_resume.display(),
            resume_gate.display(),
            opts_stale.replace('"', r#"\""#),
        );
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });

        let a_cfg = account(acct, "antigravity");
        let (a_bg, d_bg) = (a_cfg.clone(), dir.clone());
        let adopt_th = std::thread::spawn(move || super::super::adopt_as(&a_bg, "s1", &d_bg, "", None, None, None));
        wait_until("adopt paused in session/resume", 5, || saw_resume.exists());

        // Newer `config_option_update` arrives before `session/resume` returns.
        super::super::on_update(
            acct,
            &ag.client,
            &json!({ "sessionId": "s1", "update": { "sessionUpdate": "config_option_update", "configOptions": serde_json::from_str::<Value>(opts_newer).unwrap() } }),
        );
        std::fs::write(&resume_gate, "go").unwrap();
        assert_eq!(adopt_th.join().unwrap().unwrap(), key);
        {
            let h = &state().sessions[&key];
            assert_eq!(current_option(&h.options, "model").as_deref(), Some("opus"), "adopt must NOT overwrite newer model notification");
            assert_eq!(current_option(&h.options, "mode").as_deref(), Some("default"), "adopt must NOT overwrite newer mode notification");
        }
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    /// PR #514 review #9: When `release` invalidates `ConfigOwner` and keeps the same `Arc` on
    /// `Hosted` while `session/close` is in flight, a `switch_mode` reply arriving in that interval
    /// must fail and must NOT publish its options onto `Hosted`.
    #[test]
    fn switch_mode_reply_during_in_flight_release_returns_err_and_does_not_publish() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-514-mode-reply-during-release";
        let dir = store::test_dir(acct);
        let key = key_of(Harness::Antigravity, acct, "s1");

        let saw_mode = dir.join("saw_mode");
        let mode_gate = dir.join("mode.gate");
        let saw_close = dir.join("saw_close");
        let close_gate = dir.join("close.gate");
        let opts_perm = r#"[{"id":"mode","category":"mode","currentValue":"bypassPermissions","options":[{"value":"default"},{"value":"bypassPermissions"}]}]"#;
        let opts_def = r#"[{"id":"mode","category":"mode","currentValue":"default","options":[{"value":"default"},{"value":"bypassPermissions"}]}]"#;
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"configId":"mode"'*'"value":"default"'*) : > '{}'; (while [ ! -f '{}' ]; do sleep 0.02; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}") & ;; *'"method":"session/close"'*) : > '{}'; (while [ ! -f '{}' ]; do sleep 0.02; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{}}}}") & ;; esac; done"#,
            saw_mode.display(),
            mode_gate.display(),
            opts_def.replace('"', r#"\""#),
            saw_close.display(),
            close_gate.display(),
        );
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "close": {} } });
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                options: serde_json::from_str(opts_perm).unwrap(),
                ..Default::default()
            },
        );

        let a_cfg = account(acct, "antigravity");
        let (a_m, k_m) = (a_cfg.clone(), key.clone());
        let mode_sw = std::thread::spawn(move || switch_mode(&a_m, &k_m, "default", None));
        wait_until("switch_mode RPC in flight", 5, || saw_mode.exists());

        // Start `release`: invalidates `ConfigOwner` while keeping the same `Arc` in `state().sessions`
        // until `session/close` completes!
        let k_rel = key.clone();
        let rel_th = std::thread::spawn(move || super::super::release(&k_rel, Harness::Antigravity));
        wait_until("release session/close in flight", 5, || saw_close.exists());
        assert!(state().sessions.contains_key(&key), "Hosted must still exist while session/close is in flight");

        // Release `switch_mode` reply during `session/close`: MUST return Err and NOT publish `default`.
        std::fs::write(&mode_gate, "go").unwrap();
        assert!(mode_sw.join().unwrap().is_err(), "switch_mode reply arriving after release invalidated owner must fail");
        assert_eq!(
            current_option(&state().sessions[&key].options, "mode").as_deref(),
            Some("bypassPermissions"),
            "invalidated switch_mode must NOT publish onto closing Hosted"
        );

        std::fs::write(&close_gate, "go").unwrap();
        rel_th.join().unwrap().unwrap();
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    /// PR #514 review #10: While cold `session/resume` is paused (`h.options == Value::Null`),
    /// queuing `Effort("low")` then `Model("gemini-4-neon-xhigh")` must preserve selection order
    /// (ending on `xhigh`), while queuing `Model("gemini-4-neon-xhigh")` then `Effort("low")` must
    /// end on `low`.
    #[test]
    fn cold_queued_compound_model_and_effort_preserve_selection_order_while_resume_paused() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));

        for (tag, effort_first, expected_level) in [
            ("effort-then-compound", true, "xhigh"),
            ("compound-then-effort", false, "low"),
        ] {
            let acct = format!("test-514-cold-order-{tag}");
            let dir = store::test_dir(&acct);
            let key = key_of(Harness::Antigravity, &acct, "s1");

            let saw_resume = dir.join("saw_resume");
            let resume_gate = dir.join("resume.gate");
            let log = dir.join("order.log");
            let opts_init = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"gemini-4-neon"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"low"},{"value":"medium"},{"value":"xhigh"}]}]"#;
            let opts_neon = r#"[{"id":"model","category":"model","currentValue":"gemini-4-neon","options":[{"value":"sonnet"},{"value":"gemini-4-neon"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"low"},{"value":"medium"},{"value":"xhigh"}]}]"#;
            let opts_xhigh = r#"[{"id":"model","category":"model","currentValue":"gemini-4-neon","options":[{"value":"sonnet"},{"value":"gemini-4-neon"}]},{"id":"thought_level","category":"thought_level","currentValue":"xhigh","options":[{"value":"low"},{"value":"medium"},{"value":"xhigh"}]}]"#;
            let opts_low = r#"[{"id":"model","category":"model","currentValue":"gemini-4-neon","options":[{"value":"sonnet"},{"value":"gemini-4-neon"}]},{"id":"thought_level","category":"thought_level","currentValue":"low","options":[{"value":"low"},{"value":"medium"},{"value":"xhigh"}]}]"#;
            let script = format!(
                r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) : > '{}'; (while [ ! -f '{}' ]; do sleep 0.02; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}") & ;; *'"value":"gemini-4-neon"'*) printf 'MODEL:neon\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"value":"xhigh"'*) printf 'EFFORT:xhigh\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"value":"low"'*) printf 'EFFORT:low\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/prompt"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
                saw_resume.display(),
                resume_gate.display(),
                opts_init.replace('"', r#"\""#),
                log.display(),
                opts_neon.replace('"', r#"\""#),
                log.display(),
                opts_xhigh.replace('"', r#"\""#),
                log.display(),
                opts_low.replace('"', r#"\""#),
            );
            let ag = stand_in(&acct, &script, &dir);
            *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
            state().sessions.insert(
                key.clone(),
                Hosted {
                    account: acct.clone(),
                    id: "s1".into(),
                    cwd: dir.to_string_lossy().into_owned(),
                    loaded: false,
                    held: false,
                    options: Value::Null,
                    ..Default::default()
                },
            );

            let a_cfg = account(&acct, "antigravity");
            let (a_s, k_s) = (a_cfg.clone(), key.clone());
            let send_th = std::thread::spawn(move || super::super::send(&a_s, &k_s, "Cold prompt", None));
            wait_until("cold send paused in session/resume", 5, || saw_resume.exists());

            if effort_first {
                assert_eq!(switch(&a_cfg, &key, Switch::Effort("low"), None).unwrap(), Switched::Queued);
                assert_eq!(switch(&a_cfg, &key, Switch::Model("gemini-4-neon-xhigh"), None).unwrap(), Switched::Queued);
            } else {
                assert_eq!(switch(&a_cfg, &key, Switch::Model("gemini-4-neon-xhigh"), None).unwrap(), Switched::Queued);
                assert_eq!(switch(&a_cfg, &key, Switch::Effort("low"), None).unwrap(), Switched::Queued);
            }

            std::fs::write(&resume_gate, "go").unwrap();
            send_th.join().unwrap().unwrap();
            wait_until("cold turn and queued switches settled", 5, || !state().sessions[&key].running);
            {
                let h = &state().sessions[&key];
                assert_eq!(current_option(&h.options, "model").as_deref(), Some("gemini-4-neon"), "{tag}");
                assert_eq!(current_option(&h.options, "thought_level").as_deref(), Some(expected_level), "{tag}: log={:?}", std::fs::read_to_string(&log));
            }
            drop(ag);
            cleanup(&acct, &key, &dir);
        }
    }

    /// PR #514 review #11: A delayed cold idle compound-model request (`order = 1`) must NOT
    /// overwrite a newer explicit `Switch::Effort("low")` (`order = 2`) that succeeded during resume.
    #[test]
    fn delayed_cold_compound_model_preserves_newer_effort_completed_during_resume() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-514-cold-compound-keeps-newer-effort";
        let dir = store::test_dir(acct);
        let key = key_of(Harness::Antigravity, acct, "s1");

        let saw_r1 = dir.join("saw_r1");
        let gate_r1 = dir.join("gate_r1");
        let log = dir.join("cold-compound.log");
        let opts_init = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"gemini-4-neon"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"low"},{"value":"medium"},{"value":"xhigh"}]}]"#;
        let opts_low = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"gemini-4-neon"}]},{"id":"thought_level","category":"thought_level","currentValue":"low","options":[{"value":"low"},{"value":"medium"},{"value":"xhigh"}]}]"#;
        let opts_neon_low = r#"[{"id":"model","category":"model","currentValue":"gemini-4-neon","options":[{"value":"sonnet"},{"value":"gemini-4-neon"}]},{"id":"thought_level","category":"thought_level","currentValue":"low","options":[{"value":"low"},{"value":"medium"},{"value":"xhigh"}]}]"#;
        let opts_neon_xhigh = r#"[{"id":"model","category":"model","currentValue":"gemini-4-neon","options":[{"value":"sonnet"},{"value":"gemini-4-neon"}]},{"id":"thought_level","category":"thought_level","currentValue":"xhigh","options":[{"value":"low"},{"value":"medium"},{"value":"xhigh"}]}]"#;
        let script = format!(
            r#"n=0; while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) n=$((n+1)); if [ "$n" -eq 1 ]; then : > '{}'; (while [ ! -f '{}' ]; do sleep 0.02; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}") & else echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}"; fi ;; *'"value":"low"'*) printf 'EFFORT:low\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"value":"gemini-4-neon"'*) printf 'MODEL:neon\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"value":"xhigh"'*) printf 'EFFORT:xhigh\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; esac; done"#,
            saw_r1.display(),
            gate_r1.display(),
            opts_init.replace('"', r#"\""#),
            opts_init.replace('"', r#"\""#),
            log.display(),
            opts_low.replace('"', r#"\""#),
            log.display(),
            opts_neon_low.replace('"', r#"\""#),
            log.display(),
            opts_neon_xhigh.replace('"', r#"\""#),
        );
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: false,
                held: false,
                options: Value::Null,
                ..Default::default()
            },
        );

        let a_cfg = account(acct, "antigravity");
        let (a_m, k_m) = (a_cfg.clone(), key.clone());
        let compound_sw = std::thread::spawn(move || switch(&a_m, &k_m, Switch::Model("gemini-4-neon-xhigh"), None));
        wait_until("compound model paused in cold session/resume", 5, || saw_r1.exists());

        // Newer explicit effort arrives and completes while older compound model's resume is still paused!
        assert_eq!(switch(&a_cfg, &key, Switch::Effort("low"), None).unwrap(), Switched::Now);
        assert_eq!(current_option(&state().sessions[&key].options, "thought_level").as_deref(), Some("low"));

        // Release older compound model: base model applies, but `xhigh` MUST NOT overwrite `low`!
        std::fs::write(&gate_r1, "go").unwrap();
        assert_eq!(compound_sw.join().unwrap().unwrap(), Switched::Superseded);
        let events = std::fs::read_to_string(&log).unwrap();
        assert!(!events.contains("EFFORT:xhigh"), "delayed cold compound model must NOT write xhigh over newer low effort: {events}");
        assert!(events.contains("MODEL:neon"), "base model must still apply: {events}");
        {
            let h = &state().sessions[&key];
            assert_eq!(current_option(&h.options, "model").as_deref(), Some("gemini-4-neon"));
            assert_eq!(current_option(&h.options, "thought_level").as_deref(), Some("low"));
        }
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    /// PR #514 review #14: When a concurrent `switch_mode` changes mode during a modelless refresh
    /// inside `apply_queued_switch`, the worker still owns the turn and must retry against the
    /// confirmed mode rather than returning early and silently losing both model and effort.
    #[test]
    fn queued_switch_retries_modelless_refresh_against_confirmed_mode_without_losing_selections() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-514-queued-switch-mode-retry";
        let dir = store::test_dir(acct);
        let key = key_of(Harness::Antigravity, acct, "s1");

        let log = dir.join("queued-retry.log");
        let opts_modelless_perm = r#"[{"id":"mode","category":"mode","currentValue":"bypassPermissions","options":[{"value":"default"},{"value":"bypassPermissions"}]}]"#;
        let opts_modelless_def = r#"[{"id":"mode","category":"mode","currentValue":"default","options":[{"value":"default"},{"value":"bypassPermissions"}]}]"#;
        let opts_def_full = r#"[{"id":"mode","category":"mode","currentValue":"default","options":[{"value":"default"},{"value":"bypassPermissions"}]},{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"medium"},{"value":"high"}]}]"#;
        let opts_def_opus = r#"[{"id":"mode","category":"mode","currentValue":"default","options":[{"value":"default"},{"value":"bypassPermissions"}]},{"id":"model","category":"model","currentValue":"opus","options":[{"value":"sonnet"},{"value":"opus"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"medium"},{"value":"high"}]}]"#;
        let opts_def_opus_high = r#"[{"id":"mode","category":"mode","currentValue":"default","options":[{"value":"default"},{"value":"bypassPermissions"}]},{"id":"model","category":"model","currentValue":"opus","options":[{"value":"sonnet"},{"value":"opus"}]},{"id":"thought_level","category":"thought_level","currentValue":"high","options":[{"value":"medium"},{"value":"high"}]}]"#;
        let script = format!(
            r#"def_calls=0; while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"configId":"mode"'*'"value":"bypassPermissions"'*) printf 'MODE:bypassPermissions\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"configId":"mode"'*'"value":"default"'*) def_calls=$((def_calls+1)); printf 'MODE:default#%s\n' "$def_calls" >> '{}'; if [ "$def_calls" -eq 1 ]; then echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}"; else echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}"; fi ;; *'"configId":"model"'*'"value":"opus"'*) printf 'MODEL:opus\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"configId":"thought_level"'*'"value":"high"'*) printf 'EFFORT:high\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; esac; done"#,
            log.display(),
            opts_modelless_perm.replace('"', r#"\""#),
            log.display(),
            opts_modelless_def.replace('"', r#"\""#),
            opts_def_full.replace('"', r#"\""#),
            log.display(),
            opts_def_opus.replace('"', r#"\""#),
            log.display(),
            opts_def_opus_high.replace('"', r#"\""#),
        );
        let ag = stand_in(acct, &script, &dir);
        let turn = super::super::Claim::default();
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                running: true,
                phase: super::super::Phase::PostTurnSwitch,
                turn: Some(turn.clone()),
                pending_model: Some("opus".into()),
                pending_effort: Some("high".into()),
                options: serde_json::from_str(opts_modelless_perm).unwrap(),
                no_model: Some(super::super::NoModel { asked: None }),
                ..Default::default()
            },
        );

        let a_cfg = account(acct, "antigravity");
        let (a_hook, k_hook) = (a_cfg.clone(), key.clone());
        super::super::modelless::set_before_modelless_refresh_hook(
            key.clone(),
            Some(Box::new(move || {
                // Explicit mode switch runs right before the first refresh writes!
                assert_eq!(switch_mode(&a_hook, &k_hook, "default", None).unwrap(), "default");
            })),
        );

        let pending = take_pending_switch(&key, &turn).expect("pending switch claimed");
        let (err, model_ok, effort_ok) = apply_queued_switch(&ag, &key, "s1", &turn, pending);
        assert_eq!(err, None, "retry against confirmed mode must succeed cleanly");
        assert!(model_ok && effort_ok, "both model and effort must apply after mode refresh retry");
        let events = std::fs::read_to_string(&log).unwrap();
        assert!(!events.contains("MODE:bypassPermissions"), "stale refresh must never write old mode: {events}");
        assert!(events.contains("MODEL:opus") && events.contains("EFFORT:high"), "both model and effort must run: {events}");
        {
            let h = &state().sessions[&key];
            assert_eq!(current_option(&h.options, "mode").as_deref(), Some("default"));
            assert_eq!(current_option(&h.options, "model").as_deref(), Some("opus"));
            assert_eq!(current_option(&h.options, "thought_level").as_deref(), Some("high"));
        }
        drop(ag);
        cleanup(acct, &key, &dir);
    }

    /// PR #529 review #1 (repark variant): When a cold session queues effort then a compound model
    /// (`OrderedSwitch` carries `seq` inside the slot) and a held starting prompt is reparked behind
    /// an out-of-turn permission, repark must preserve `pending_model.seq > pending_effort.seq` so
    /// the compound model still wins on resume (both in `apply_queued_switch` and in
    /// `apply_inherited_before_prompt`'s `sup_eff` reconciliation).
    #[test]
    fn cold_queued_compound_model_and_effort_preserve_selection_order_across_repark() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        for (tag, already_on_compound) in [("apply-compound", false), ("reconcile-sup-eff", true)] {
            let acct = format!("test-529-cold-order-repark-{tag}");
            let dir = store::test_dir(&acct);
            let key = key_of(Harness::Antigravity, &acct, "s1");

            let log = dir.join("repark-order.log");
            let opts_init = if already_on_compound {
                r#"[{"id":"model","category":"model","currentValue":"gemini-4-neon","options":[{"value":"sonnet"},{"value":"gemini-4-neon"}]},{"id":"thought_level","category":"thought_level","currentValue":"xhigh","options":[{"value":"low"},{"value":"medium"},{"value":"xhigh"}]}]"#
            } else {
                r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"gemini-4-neon"}]},{"id":"thought_level","category":"thought_level","currentValue":"medium","options":[{"value":"low"},{"value":"medium"},{"value":"xhigh"}]}]"#
            };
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
            let ag = stand_in(&acct, &script, &dir);
            *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
            state().sessions.insert(
                key.clone(),
                Hosted {
                    account: acct.clone(),
                    id: "s1".into(),
                    cwd: dir.to_string_lossy().into_owned(),
                    loaded: false,
                    held: false,
                    cancelling: 1,
                    options: Value::Null,
                    ..Default::default()
                },
            );

            let a_cfg = account(&acct, "antigravity");
            assert_eq!(switch(&a_cfg, &key, Switch::Effort("low"), None).unwrap(), Switched::Queued);
            assert_eq!(switch(&a_cfg, &key, Switch::Model("gemini-4-neon-xhigh"), None).unwrap(), Switched::Queued);

            // Simulate `send_begin_under_lock` claiming the switches onto `inherited_switch` with a
            // held starting prompt, then reparking behind an out-of-turn permission.
            let held_msg = queue::make_as(crate::send::by_codealong("Reparked prompt"), Some(QueueAuthor::Codealong));
            let perm = Permission {
                rpc: json!(77),
                tool_call: "tc-77".into(),
                label: "Approve".into(),
                input: None,
                options: vec![super::super::Offered { id: "allow".into(), kind: "allow_once".into(), name: "Allow".into() }],
                plan: false,
                answering: false,
                asked_at: 1000,
                form: None,
                link: None,
            };
            {
                let mut st = state();
                let h = st.sessions.get_mut(&key).unwrap();
                h.cancelling = 0;
                let turn = Claim::default();
                h.set_phase(super::super::Phase::PromptTurn);
                h.turn = Some(turn.clone());
                h.inherited_switch = (h.pending_model.take(), h.pending_effort.take());
                h.starting_prompt = Some(queue::StartingPrompt { held: true, ..queue::StartingPrompt::new(held_msg, Some(turn)) });
                h.permissions.push(perm);
                let (changed, should_wake) = queue::dispose_unwritten_prompt_locked(&key, h, queue::UnwrittenDisposition::Repark);
                assert!(changed && !should_wake);
                assert!(
                    OrderedSwitch::seq_of(&h.pending_model) > OrderedSwitch::seq_of(&h.pending_effort),
                    "{tag}: repark must preserve pending_model.seq > pending_effort.seq: m={:?} e={:?}",
                    h.pending_model,
                    h.pending_effort
                );
                assert_eq!(h.inherited_switch, (None, None));
                h.permissions.clear();
            }

            // Now resume the reparked session and verify compound `xhigh` wins over older `low`.
            let a_d = a_cfg.clone();
            assert!(super::super::handover::dispatch_idle_session(&key, Some(true), Some(Box::new(move |_, _| Ok(a_d.clone())))));
            wait_until("reparked cold session resumed and settled", 5, || {
                !state().sessions[&key].running
                    && state().sessions[&key].loaded
                    && std::fs::read_to_string(&log).is_ok_and(|s| s.contains("PROMPT"))
            });
            let events = std::fs::read_to_string(&log).unwrap_or_default();
            assert!(!events.contains("EFFORT:low"), "{tag}: stale low effort must NOT overwrite compound model after repark: {events}");
            {
                let h = &state().sessions[&key];
                assert_eq!(current_option(&h.options, "model").as_deref(), Some("gemini-4-neon"), "{tag}");
                assert_eq!(current_option(&h.options, "thought_level").as_deref(), Some("xhigh"), "{tag}: log={events}");
            }
            drop(ag);
            cleanup(&acct, &key, &dir);
        }
    }

    /// PR #529 review #1 (handover variant): Selection order between cold queued effort and
    /// compound model survives both `HandedRecoveredQueue` JSON round-trip and `take_over` handover,
    /// and `ConfigOwner::advance_past` ensures a new explicit effort selected *after* handover gets
    /// a strictly higher `seq` and overrides the carried compound model.
    #[test]
    fn cold_queued_compound_model_and_effort_preserve_selection_order_across_handover() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        for (tag, select_low_after_handover, expected_level) in [
            ("compound-wins-after-handover", false, "xhigh"),
            ("newer-effort-after-handover-wins", true, "low"),
        ] {
            let acct = format!("test-529-cold-order-handover-{tag}");
            let dir = store::test_dir(&acct);
            let key = key_of(Harness::Antigravity, &acct, "s1");

            let log = dir.join("handover-order.log");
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
            let ag = stand_in(&acct, &script, &dir);
            *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
            let msg = queue::make_as(crate::send::by_codealong("Post-handover prompt"), Some(QueueAuthor::Codealong));
            state().sessions.insert(
                key.clone(),
                Hosted {
                    account: acct.clone(),
                    id: "s1".into(),
                    cwd: dir.to_string_lossy().into_owned(),
                    loaded: false,
                    held: false,
                    cancelling: 1,
                    queue: vec![msg],
                    options: Value::Null,
                    ..Default::default()
                },
            );

            let a_cfg = account(&acct, "antigravity");
            assert_eq!(switch(&a_cfg, &key, Switch::Effort("low"), None).unwrap(), Switched::Queued);
            assert_eq!(switch(&a_cfg, &key, Switch::Model("gemini-4-neon-xhigh"), None).unwrap(), Switched::Queued);
            state().sessions.get_mut(&key).unwrap().cancelling = 0;

            // Snapshot across server `exec` via `HandedRecoveredQueue` JSON round-trip.
            let snap = {
                let sync = super::super::remember::lock_turn_sync();
                super::super::remember::snapshot_live_idle_dispatch_locked(&sync, &key).expect("snapshot")
            };
            assert!(snap.pending_switch_order.0 > snap.pending_switch_order.1, "{tag}: snapshot must carry order: {snap:?}");
            let wire: HandedRecoveredQueue = serde_json::from_slice(&serde_json::to_vec(&snap).unwrap()).unwrap();
            assert_eq!(wire.pending_switch_order, snap.pending_switch_order);

            // Restore on a fresh server state (brand new `ConfigOwner`).
            state().sessions.remove(&key);
            assert_eq!(handover::take_over_recovered_queues_with(vec![wire], false), 1);
            {
                let h = &state().sessions[&key];
                assert!(
                    OrderedSwitch::seq_of(&h.pending_model) > OrderedSwitch::seq_of(&h.pending_effort),
                    "{tag}: takeover must preserve model.seq > effort.seq"
                );
            }
            if select_low_after_handover {
                // Selecting `low` AFTER handover must get a strictly higher seq than carried model!
                state().sessions.get_mut(&key).unwrap().cancelling = 1;
                assert_eq!(switch(&a_cfg, &key, Switch::Effort("low"), None).unwrap(), Switched::Queued);
                let mut st = state();
                let h = st.sessions.get_mut(&key).unwrap();
                h.cancelling = 0;
                assert!(
                    OrderedSwitch::seq_of(&h.pending_effort) > OrderedSwitch::seq_of(&h.pending_model),
                    "{tag}: post-handover selection must outrank carried seq: m={:?} e={:?}",
                    h.pending_model,
                    h.pending_effort
                );
            }

            let a_d = a_cfg.clone();
            assert!(super::super::handover::dispatch_idle_session(&key, Some(true), Some(Box::new(move |_, _| Ok(a_d.clone())))));
            wait_until("handed-over cold session resumed and settled", 5, || {
                !state().sessions[&key].running
                    && state().sessions[&key].loaded
                    && std::fs::read_to_string(&log).is_ok_and(|s| s.contains("PROMPT"))
            });
            {
                let h = &state().sessions[&key];
                assert_eq!(current_option(&h.options, "model").as_deref(), Some("gemini-4-neon"), "{tag}");
                assert_eq!(
                    current_option(&h.options, "thought_level").as_deref(),
                    Some(expected_level),
                    "{tag}: log={:?}",
                    std::fs::read_to_string(&log)
                );
            }
            drop(ag);
            cleanup(&acct, &key, &dir);
        }
    }

    #[test]
    fn grouped_config_options_flatten_modes_and_lookup() {
        let grouped = json!([{
            "id": "mode",
            "category": "mode",
            "type": "select",
            "currentValue": "agent",
            "options": [
                {
                    "group": "sandbox-modes",
                    "name": "Sandbox Modes",
                    "options": [
                        { "value": "read-only", "name": "Read-only", "description": "Requires approval." },
                        { "value": "workspace-write", "name": "Workspace access", "description": "Edit workspace files." },
                        { "value": "agent", "name": "Auto review", "description": "Only ask for unsafe actions." },
                        { "value": "agent-full-access", "name": "Full access", "description": "Unrestricted." }
                    ]
                },
                {
                    "group": "permission-profiles",
                    "name": "Permission Profiles",
                    "options": [
                        { "value": "permission-profile:dev", "name": "dev", "description": "Custom dev profile." }
                    ]
                }
            ]
        }]);
        assert_eq!(offered_option(&grouped, "mode", "agent").as_deref(), Some("mode"));
        assert_eq!(offered_option(&grouped, "mode", "permission-profile:dev").as_deref(), Some("mode"));
        assert_eq!(offered_option(&grouped, "mode", "missing"), None);
        let modes = modes_offered(&grouped, Harness::Codex, None);
        let ids: Vec<&str> = modes.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, vec!["read-only", "workspace-write", "agent", "agent-full-access", "permission-profile:dev"]);
        assert_eq!(modes[2].label, "Auto review");
        assert_eq!(modes[4].label, "dev");
    }
}
