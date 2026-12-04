//! ACP session `configOptions` (model, effort/`thought_level`, and mode): reading what an agent
//! offers, tuning a session at start or adoption, and switching options live or queued mid-turn.

use std::path::Path;

use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};

use super::modelless::{listed_again, lists_no_model};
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

/// Sets session `id`'s model to `model`, returning the updated options or None when the agent
/// doesn't offer it. Where the agent splits a compound `<model>-<level>` name across `model` and
/// `thought_level` (as `agy acp` does for `gemini-4-neon-xhigh`), both are set in turn; if the
/// target model doesn't take that level, the previous model is restored before returning None.
pub(super) fn set_model(ag: &Agent, id: &str, options: Value, model: &str) -> Result<Option<Value>> {
    let options = listed_again(ag, id, options);
    if let Some(config_id) = offered_option(&options, "model", model) {
        return Ok(Some(set_config(ag, id, options, &config_id, model)?));
    }
    let Some((base, level)) = model.rsplit_once('-') else { return Ok(None) };
    let Some(config_id) = offered_option(&options, "model", base) else { return Ok(None) };
    let prev = current_option(&options, "model");
    let changed = prev.as_deref() != Some(base);
    let next = if changed { set_config(ag, id, options, &config_id, base)? } else { options };
    if let Some(level_id) = offered_option(&next, "thought_level", level) {
        return Ok(Some(set_config(ag, id, next, &level_id, level)?));
    }
    if changed {
        if let Some(was) = prev.as_deref() {
            let _ = set_config(ag, id, next, &config_id, was);
        }
    }
    Ok(None)
}

/// Sets session `id`'s config option `config_id` to `value`. Returns its options as the agent
/// lists them after, or as they were (`options`) when its answer doesn't list them.
pub(super) fn set_config(ag: &Agent, id: &str, options: Value, config_id: &str, value: &str) -> Result<Value> {
    let got = ag.request("session/set_config_option", json!({ "sessionId": id, "configId": config_id, "value": value }), Some(REQUEST_TIMEOUT))?;
    Ok(got.get("configOptions").cloned().unwrap_or(options))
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
    if crate::harness::adapter(harness).efforts().is_empty() {
        let effort = current_option(options, "thought_level").filter(|e| e != "default");
        Some(match effort {
            Some(e) if !model.ends_with(&format!("-{e}")) => format!("{model}-{e}"),
            _ => model,
        })
    } else {
        Some(model)
    }
}

/// Switches a session Codealong runs to a model or an effort level (`send::switch_model`,
/// `switch_effort`). Between turns the agent switches at once; while a turn runs (including
/// while it waits on a permission), the switch is queued on the session and applied as soon as
/// that turn ends, before any queued prompt starts its turn.
pub fn switch(a: &AccountCfg, key: &str, to: Switch, fallback: Option<&Path>) -> Result<Switched> {
    in_app()?;
    let harness = Harness::from_config(&a.harness);
    let queued = {
        let mut st = state();
        let h = st.sessions.get_mut(key).ok_or_else(|| anyhow!("Codealong doesn't run that session."))?;
        if h.deleting {
            bail!("It's being archived.");
        }
        if h.running {
            let result = match to {
                Switch::Model(value) => {
                    if h.options.is_array() && !can_set_model(&h.options, value) {
                        bail!("{}'s agent doesn't offer {value}.", a.name);
                    }
                    if active_model(&h.options, harness).as_deref() == Some(value) {
                        h.pending_model = None;
                        if h.inherited_switch.0.as_deref().is_some_and(|m| m != value) {
                            if !h.inherited_applying {
                                h.inherited_switch.0 = None;
                                Switched::Unchanged
                            } else {
                                h.pending_model = Some(value.to_string());
                                Switched::Queued
                            }
                        } else {
                            Switched::Unchanged
                        }
                    } else if h.inherited_switch.0.as_deref() == Some(value) {
                        h.pending_model = None;
                        Switched::Unchanged
                    } else {
                        h.pending_model = Some(value.to_string());
                        Switched::Queued
                    }
                }
                Switch::Effort(value) => {
                    let has_pending_model = h.pending_model.is_some() || h.inherited_switch.0.is_some();
                    if h.options.is_array() && !has_pending_model && offered_option(&h.options, "thought_level", value).is_none() {
                        bail!("{}'s agent doesn't offer {value}.", a.name);
                    }
                    if !has_pending_model && current_option(&h.options, "thought_level").as_deref() == Some(value) {
                        h.pending_effort = None;
                        if h.inherited_switch.1.as_deref().is_some_and(|e| e != value) {
                            if !h.inherited_applying {
                                h.inherited_switch.1 = None;
                                Switched::Unchanged
                            } else {
                                h.pending_effort = Some(value.to_string());
                                Switched::Queued
                            }
                        } else {
                            Switched::Unchanged
                        }
                    } else if h.pending_model.is_none() && h.inherited_switch.1.as_deref() == Some(value) {
                        h.pending_effort = None;
                        Switched::Unchanged
                    } else {
                        h.pending_effort = Some(value.to_string());
                        Switched::Queued
                    }
                }
            };
            Some(result)
        } else {
            None
        }
    };
    if let Some(result) = queued {
        notify(Change::Board);
        return Ok(result);
    }
    match to {
        Switch::Model(value) => {
            let (ag, id, options) = ready_options(a, key, fallback)?;
            let res = set_model(&ag, &id, options, value);
            drop(ag);
            retire_if_stale(&a.name);
            let Some(options) = res? else {
                bail!("{}'s agent doesn't offer {value}.", a.name);
            };
            set(key, |h| (h.options, h.no_model) = (options, None));
            notify(Change::Board);
            Ok(Switched::Now)
        }
        Switch::Effort(value) => {
            set_option(a, key, "thought_level", value, fallback)?;
            Ok(Switched::Now)
        }
    }
}

/// Switches a session Codealong runs to another of the modes its agent offers
/// (`send::switch_mode`): its config option in the category `mode`, which claude-agent-acp
/// passes on to its `claude` at once, mid-turn too, as Shift+Tab does in a terminal. Returns the
/// mode it's in now, as its agent says: claude-agent-acp offers Auto to a model that doesn't take
/// it, and puts the session in Accept edits instead.
pub fn switch_mode(a: &AccountCfg, key: &str, mode: &str, fallback: Option<&Path>) -> Result<String> {
    set_option(a, key, "mode", mode, fallback)?;
    let options = state().sessions.get(key).map(|h| h.options.clone()).unwrap_or_default();
    Ok(current_option(&options, "mode").unwrap_or_else(|| mode.to_string()))
}

/// Picks session `key` up in the account's process when needed and returns its leased agent, id
/// and current config options. Reserves `h.loading` ahead of `agent(a)` when unloaded (so
/// `release` can't drop the session while `initialize` runs), and re-checks `h.loaded` against
/// the leased adapter after `agent(a)` returns so a concurrent stale-adapter retirement on
/// another session always triggers `load` on the replacement process before `set_config_option`.
fn ready_options(a: &AccountCfg, key: &str, fallback: Option<&Path>) -> Result<(AgentLease, String, Value)> {
    in_app()?;
    retire_if_stale(&a.name);
    let initially_loaded = {
        let mut guard = state();
        let st = &mut *guard;
        let is_alive = alive(st, &a.name);
        let h = st.sessions.get_mut(key).ok_or_else(|| anyhow!("Codealong doesn't run that session."))?;
        if h.deleting { bail!("It's being archived."); }
        let loaded = h.loaded && is_alive;
        if !loaded { a.ensure_on()?; h.loading += 1; }
        loaded
    };
    let _loading = (!initially_loaded).then(|| Loading(key));
    let ag = agent(a)?;
    let checked = (|| -> Result<(String, String, bool)> {
        let mut guard = state();
        let st = &mut *guard;
        let is_current = current(st, &a.name, &ag.client);
        let h = st.sessions.get_mut(key).ok_or_else(|| anyhow!("Codealong doesn't run that session."))?;
        if h.deleting { bail!("It's being archived."); }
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
    let options = state().sessions.get(key).map(|h| h.options.clone()).unwrap_or_default();
    Ok((ag, id, options))
}

/// Sets a session's config option in `category` to `value`, one its agent offers, picking the
/// session up in the account's process first when that's new since.
fn set_option(a: &AccountCfg, key: &str, category: &str, value: &str, fallback: Option<&Path>) -> Result<()> {
    let (ag, id, options) = ready_options(a, key, fallback)?;
    let Some(config_id) = offered_option(&options, category, value) else {
        drop(ag);
        retire_if_stale(&a.name);
        bail!("{}'s agent doesn't offer {value}.", a.name);
    };
    let res = set_config(&ag, &id, options, &config_id, value);
    drop(ag);
    retire_if_stale(&a.name);
    let options = res?;
    set(key, |h| h.options = options);
    notify(Change::Board);
    Ok(())
}

/// Reserves a single-owner switch worker claim without resetting `h.error`, `h.since`, or
/// `h.close_after_turn` from the preceding turn (only promoting a prompt calls `begin(h)`).
pub(super) fn begin_switch_worker(h: &mut super::Hosted) -> super::Claim {
    let turn = super::Claim::default();
    h.running = true;
    h.autonomous_busy = false;
    h.turn = Some(turn.clone());
    h.prompt_id = None;
    h.dispatch_idle = false;
    h.switch_worker = true;
    turn
}

/// Atomically claims pending model/effort switches for `turn` into `h.inherited_switch` with
/// `h.inherited_applying = true` so `options::switch` sees the in-flight target while RPCs run.
pub(super) fn take_pending_switch(key: &str, turn: &super::Claim) -> Option<(Option<String>, Option<String>, Value)> {
    let mut st = state();
    let h = st.sessions.get_mut(key).filter(|h| h.turn.as_ref().is_some_and(|t| t.is(turn)))?;
    if h.pending_model.is_none() && h.pending_effort.is_none() {
        return None;
    }
    let model = h.pending_model.take();
    let effort = h.pending_effort.take();
    h.inherited_switch = (model.clone(), effort.clone());
    h.inherited_applying = true;
    Some((model, effort, h.options.clone()))
}

/// Applies one batch of queued model/effort switches for `key` while `h.running` is still true,
/// updating `h.options` only if `turn` still owns `key`. Returns `(error_note, model_ok,
/// effort_ok)` so pre-prompt inherited switches can retain succeeded components until prompt
/// commitment while recording any failure on `Hosted::turn_switch_err`.
#[allow(clippy::too_many_arguments)]
pub(super) fn apply_queued_switch(
    ag: &Agent,
    key: &str,
    id: &str,
    turn: &super::Claim,
    model: Option<String>,
    effort: Option<String>,
    mut options: Value,
    keep_succeeded_inherited: bool,
) -> (Option<String>, bool, bool) {
    let mut failed = Vec::new();
    let mut model_ok = model.is_some();
    let mut effort_ok = effort.is_some();
    if let Some(m) = model.as_deref() {
        match set_model(ag, id, options.clone(), m) {
            Ok(Some(next)) => options = next,
            Ok(None) => {
                model_ok = false;
                failed.push(format!("its agent doesn't offer {m}"));
            }
            Err(e) => {
                model_ok = false;
                failed.push(format!("{e:#}"));
            }
        }
    }
    if let Some(e) = effort.as_deref() {
        if let Some(config_id) = offered_option(&options, "thought_level", e) {
            match set_config(ag, id, options.clone(), &config_id, e) {
                Ok(next) => options = next,
                Err(e) => {
                    effort_ok = false;
                    failed.push(format!("{e:#}"));
                }
            }
        } else {
            effort_ok = false;
            failed.push(format!("its agent doesn't offer {e} effort"));
        }
    }
    let err = (!failed.is_empty()).then(|| format!("Queued switch failed: {}.", failed.join("; ")));
    set(key, |h| {
        if !h.turn.as_ref().is_some_and(|t| t.is(turn)) {
            return;
        }
        (h.options, h.no_model) = (options, h.no_model.take().filter(|_| !failed.is_empty()));
        h.inherited_applying = false;
        if keep_succeeded_inherited {
            if !model_ok {
                h.inherited_switch.0 = None;
            }
            if !effort_ok {
                h.inherited_switch.1 = None;
            }
            if let Some(se) = err.as_ref() {
                match h.turn_switch_err.as_mut() {
                    Some(ex) => {
                        ex.push(' ');
                        ex.push_str(se);
                    }
                    None => h.turn_switch_err = Some(se.clone()),
                }
            }
        } else {
            h.inherited_switch = (None, None);
            if h.pending_model.as_deref() == model.as_deref() {
                h.pending_model = None;
            }
            if h.pending_effort.as_deref() == effort.as_deref() {
                h.pending_effort = None;
            }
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
    let Some((model, effort, options)) = ({
        let mut st = state();
        st.sessions
            .get_mut(key)
            .filter(|h| h.turn.as_ref().is_some_and(|t| t.is(turn)))
            .and_then(|h| {
                // Reconcile selections queued during cold `session/resume` (while `h.options` was
                // null) against the freshly loaded `configOptions` before sending any RPC.
                if h.pending_model.as_deref().is_some_and(|m| active_model(&h.options, harness).as_deref() == Some(m)) {
                    h.pending_model = None;
                    h.inherited_switch.0 = None;
                }
                let has_model = h.pending_model.is_some() || h.inherited_switch.0.is_some();
                if !has_model && h.pending_effort.as_deref().is_some_and(|e| current_option(&h.options, "thought_level").as_deref() == Some(e)) {
                    h.pending_effort = None;
                    h.inherited_switch.1 = None;
                }
                if h.inherited_switch.0.is_none() && h.inherited_switch.1.is_none() {
                    return None;
                }
                h.inherited_applying = true;
                Some((h.inherited_switch.0.clone(), h.inherited_switch.1.clone(), h.options.clone()))
            })
    }) else {
        return;
    };
    let _ = apply_queued_switch(ag, key, id, turn, model, effort, options, true);
    #[cfg(test)]
    run_after_inherited_switch_hook(key);
}

fn append_err(slot: &mut Option<String>, msg: String) {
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
    Promote(String, super::Claim),
    Idle(Option<(std::sync::Arc<Agent>, String)>),
}

/// Settles one pass of `run_switch_worker_loop` under `TURN_SYNC` + `state()`: clears handover-
/// carried state, rechecks pending switches, promotes the next queued prompt atomically with
/// `TurnMark::Active`, or returns to idle (preserving prior error/since and honoring
/// `close_after_turn`).
fn settle_switch_worker_locked(
    key: &str,
    turn: &super::Claim,
    expected_gens: Option<(u64, u64)>,
    switch_err: &mut Option<String>,
) -> SwitchWorkerSettle {
    let sync = super::remember::lock_turn_sync();
    if super::handover::is_idle_dispatch_carried(key) {
        if let Some((cg, qg)) = expected_gens {
            super::handover::clear_active_idle_dispatch_if(key, cg, qg);
        } else {
            super::handover::clear_active_idle_dispatch_for_turn(key, turn);
        }
        let mut st = state();
        if let Some(h) = st.sessions.get_mut(key).filter(|h| h.turn.as_ref().is_some_and(|t| t.is(turn))) {
            (h.running, h.turn, h.prompt_id, h.switch_worker, h.inherited_applying) = (false, None, None, false, false);
        }
        return SwitchWorkerSettle::Carried;
    }
    let mut st = state();
    let Some(h) = st.sessions.get_mut(key).filter(|h| h.turn.as_ref().is_some_and(|t| t.is(turn))) else {
        drop(st);
        super::handover::clear_active_idle_dispatch_for_turn(key, turn);
        return SwitchWorkerSettle::Lost;
    };
    if !turn.stopped() && (h.pending_model.is_some() || h.pending_effort.is_some()) {
        return SwitchWorkerSettle::Continue;
    }
    if let Some(text) = (!h.deleting && !turn.stopped()).then(|| super::queue::take_next_for(h, None)).flatten() {
        let mut combined_err = h.turn_switch_err.take();
        if let Some(se) = switch_err.take() {
            append_err(&mut combined_err, se);
        }
        let next_claim = super::begin(h);
        (h.switch_worker, h.dispatch_idle, h.turn_switch_err) = (false, false, combined_err);
        if let Some(sp) = h.starting_prompt.as_mut() {
            sp.claim = Some(next_claim.clone());
        }
        let next_since = h.since;
        drop(st);
        super::handover::attach_idle_dispatch_turn(key, &next_claim);
        let w = state().sessions.get(key).and_then(|h| super::remember::queue_write_for(key, h, None, None));
        if let Some(w) = w {
            let _ = super::remember::commit_turn_start(&sync, key, &w, Some(next_since));
        } else {
            super::remember::note_turn_locked(&sync, key, next_since, super::TurnMark::Active);
        }
        return SwitchWorkerSettle::Promote(text, next_claim);
    }
    (h.running, h.turn, h.prompt_id, h.switch_worker, h.inherited_applying, h.dispatch_idle) = (false, None, None, false, false, false);
    if let Some(se) = switch_err.take() {
        append_err(&mut h.error, se);
    }
    let close = (h.loading == 0 && h.permissions.is_empty() && std::mem::take(&mut h.close_after_turn))
        .then(|| super::release::claim_close(&mut st, key))
        .flatten();
    drop(st);
    super::handover::clear_active_idle_dispatch_for_turn(key, turn);
    SwitchWorkerSettle::Idle(close)
}

/// Shared switch-worker drain loop used by both unloaded switch-only recovery and loaded
/// `flush_queued`: applies pending switches while tracking the in-flight target, rechecks pending
/// switches under the `TURN_SYNC` + `state()` lock before releasing or promoting a prompt,
/// commits `TurnMark::Active` atomically on prompt promotion, preserves prior `h.error`/`h.since`
/// when going idle, and honors any deferred `close_after_turn`.
pub(super) fn run_switch_worker_loop(
    ag: AgentLease,
    key: &str,
    id: &str,
    turn: super::Claim,
    expected_gens: Option<(u64, u64)>,
) {
    let account = ag.account.clone();
    let mut switch_err: Option<String> = None;
    let outcome = loop {
        if !turn.stopped() && !super::handover::is_idle_dispatch_carried(key) {
            if let Some((model, effort, options)) = take_pending_switch(key, &turn) {
                if let (Some(se), _, _) = apply_queued_switch(&ag, key, id, &turn, model, effort, options, false) {
                    append_err(&mut switch_err, se);
                }
                continue;
            }
        }
        #[cfg(test)]
        run_before_switch_worker_idle_hook(key);
        match settle_switch_worker_locked(key, &turn, expected_gens, &mut switch_err) {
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
    let _loading = (!already_loaded).then(|| Loading(key));
    let finish_handover_abort = |captured: bool, in_progress: bool| {
        let _sync = super::remember::lock_turn_sync();
        if captured {
            super::handover::clear_active_idle_dispatch_if(key, expected_cancel_gen, expected_queue_gen);
        }
        let mut st = state();
        if let Some(h) = st.sessions.get_mut(key).filter(|h| h.turn.as_ref().is_some_and(|t| t.is(&turn))) {
            (h.running, h.turn, h.prompt_id, h.switch_worker, h.inherited_applying) = (false, None, None, false, false);
            if in_progress {
                h.dispatch_idle = true;
            }
        }
    };
    if super::handover::is_idle_dispatch_carried(key) {
        finish_handover_abort(true, false);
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
            if h.deleting {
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
                drop(_loading);
                return;
            }
            let sync = super::remember::lock_turn_sync();
            super::handover::clear_active_idle_dispatch(key);
            let deferred_close = {
                let mut st = state();
                if let Some(h) = st.sessions.get_mut(key).filter(|h| h.turn.as_ref().is_some_and(|t| t.is(&turn))) {
                    (h.running, h.turn, h.prompt_id, h.switch_worker, h.pending_model, h.pending_effort, h.dispatch_idle) = (false, None, None, false, None, None, false);
                    let _ = super::queue::return_on_error(h);
                    let msg = format!("Couldn't apply queued switch after restart: {e:#}");
                    match h.error.as_mut() {
                        Some(ex) => {
                            ex.push(' ');
                            ex.push_str(&msg);
                        }
                        None => h.error = Some(msg),
                    }
                    if h.loading <= usize::from(!already_loaded) && h.permissions.is_empty() && std::mem::take(&mut h.close_after_turn) {
                        super::release::claim_close(&mut st, key)
                    } else {
                        None
                    }
                } else {
                    None
                }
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

/// The id of a session's config option in `category` (ACP's `model`, `thought_level`) when it
/// offers `value`.
pub(super) fn offered_option(options: &Value, category: &str, value: &str) -> Option<String> {
    let o = options.as_array()?.iter().find(|o| o.get("category").and_then(Value::as_str) == Some(category))?;
    let id = o.get("id")?.as_str()?.to_string();
    o.get("options")?.as_array()?.iter().any(|x| x.get("value").and_then(Value::as_str) == Some(value)).then_some(id)
}

/// The modes a session's agent offers (its config option in the category `mode`), in its order,
/// each named as its harness names it, or in the agent's own words where the harness doesn't
/// know it, and with its id for a switch.
pub(super) fn modes_offered(options: &Value, harness: Harness) -> Vec<SessionMode> {
    let Some(o) = options.as_array().and_then(|os| os.iter().find(|o| o.get("category").and_then(Value::as_str) == Some("mode"))) else { return Vec::new() };
    let adapter = crate::harness::adapter(harness);
    let said = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    o.get("options").and_then(Value::as_array).into_iter().flatten().filter_map(|v| {
        let id = v.get("value")?.as_str()?;
        let named = adapter.mode(id).unwrap_or_else(|| SessionMode::new(ModeKind::Other, &said(v, "name"), &said(v, "description")));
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

/// The value a session's config option in `category` is set to (`currentValue`).
pub(super) fn current_option(options: &Value, category: &str) -> Option<String> {
    let o = options.as_array()?.iter().find(|o| o.get("category").and_then(Value::as_str) == Some(category))?;
    o.get("currentValue")?.as_str().filter(|v| !v.is_empty()).map(String::from)
}
