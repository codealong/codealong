//! A session whose agent listed no models as it began: `agy acp` lists only its modes while it
//! can't reach Google (1.5.20, 2026-11-30), and a session begun then is on no model, every prompt
//! to it ending "plan model not specified; you must specify a valid model", even once the agent
//! can reach Google again, until it's set on one. Codealong asks for its options again before a
//! model is set on it and before each prompt, and sets it on one as soon as they list models.
//! What they list doesn't say whether it's on one: once agy can reach Google, any option set (a
//! mode switch) is answered with every option, the session still on none. So a session begun or
//! picked up on none is marked so (`NoModel`) until a model or a level is set on it.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::options::{set_config_for, set_model_for, ConfigApply, ModelApply, SwitchGate, SwitchSlotKind};
use super::{current_option, notify, offered_option, set, state, Agent, Change, Claim};

/// A session its agent has on no model (`Hosted::no_model`), and the model asked for at its start,
/// which it's put on once its agent lists models, else on the agent's own (`ready_model`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct NoModel {
    pub(super) asked: Option<String>,
}

/// What a session begun or picked up with `options` is on: no model when they list none.
pub(super) fn no_model(options: &Value, asked: Option<&str>) -> Option<NoModel> {
    lists_no_model(options).then(|| NoModel { asked: asked.map(String::from) })
}

/// Whether a session's agent lists its config options but no model among them, as `agy acp`
/// does while it can't reach Google.
pub(super) fn lists_no_model(options: &Value) -> bool {
    options.as_array().is_some_and(|os| !os.iter().any(|o| o.get("category").and_then(Value::as_str) == Some("model")))
}

#[cfg(test)]
static BEFORE_MODELLESS_REFRESH_HOOK: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, Box<dyn FnOnce() + Send>>>> =
    std::sync::OnceLock::new();

#[cfg(test)]
pub(super) fn set_before_modelless_refresh_hook(key: String, hook: Option<Box<dyn FnOnce() + Send>>) {
    let mut map = BEFORE_MODELLESS_REFRESH_HOOK
        .get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    match hook {
        Some(f) => {
            map.insert(key, f);
        }
        None => {
            map.remove(&key);
        }
    }
}

/// A session's config options as its agent lists them now, where they list no model
/// (`lists_no_model`): `agy acp` says nothing when it can list its models again, but its answer
/// to any `session/set_config_option` lists them, so the mode is set to the one it's in. Guarded
/// by `SwitchSlotKind::ModeRefresh` so a newer mode switch or Stop invalidates the refresh before
/// it can write the older snapshotted mode back to the adapter.
pub(super) fn listed_again_for(ag: &Agent, key: &str, id: &str, options: Value, gate: &SwitchGate<'_>) -> ConfigApply {
    if !lists_no_model(&options) {
        return ConfigApply::Applied(options, 0);
    }
    let Some(mode) = current_option(&options, "mode") else { return ConfigApply::Applied(options, 0) };
    let Some(config_id) = offered_option(&options, "mode", &mode) else { return ConfigApply::Applied(options, 0) };
    #[cfg(test)]
    if let Some(f) = BEFORE_MODELLESS_REFRESH_HOOK
        .get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(key)
    {
        f();
    }
    match set_config_for(ag, key, id, options.clone(), &config_id, &mode, gate, SwitchSlotKind::ModeRefresh) {
        Ok(ConfigApply::Applied(next, seq)) => ConfigApply::Applied(next, seq),
        Ok(ConfigApply::ModeStale) => ConfigApply::ModeStale,
        Ok(ConfigApply::Stale) => ConfigApply::Stale,
        Err(_) => ConfigApply::Applied(options, 0),
    }
}

/// Puts session `id` on a model before a prompt goes, where its agent has it on none (`NoModel`,
/// or options from an older server that list none) and lists models now (`listed_again_for`): the
/// model it was asked to start on, else the one its agent says it's on. While the agent still
/// lists none, the prompt goes as it is, and the agent's answer says why it can't run.
pub(super) fn ready_model(ag: &Agent, key: &str, id: &str, turn: &Claim) {
    for _ in 0..4 {
        let Some((options, asked, owner, snap_mode_gen)) = state()
            .sessions
            .get(key)
            .filter(|h| h.no_model.is_some() || lists_no_model(&h.options))
            .map(|h| {
                (
                    h.options.clone(),
                    h.no_model.as_ref().and_then(|n| n.asked.clone()),
                    std::sync::Arc::clone(&h.config_owner.0),
                    h.config_owner.0.mode_gen(),
                )
            })
        else {
            return;
        };
        let gate = SwitchGate::Turn(turn, &owner, snap_mode_gen);
        let options = match listed_again_for(ag, key, id, options, &gate) {
            ConfigApply::Applied(v, _) => v,
            ConfigApply::ModeStale => {
                if owner.wait_mode_idle(super::REQUEST_TIMEOUT) {
                    continue;
                }
                return;
            }
            ConfigApply::Stale => return,
        };
        if lists_no_model(&options) {
            return;
        }
        let on = current_option(&options, "model");
        let mut chosen = None;
        let mut retry_mode = false;
        for m in asked.into_iter().chain(on) {
            match set_model_for(ag, key, id, options.clone(), &m, &gate) {
                Ok(ModelApply::Applied(next, seq) | ModelApply::PartialBase(next, seq)) => {
                    chosen = Some((next, seq));
                    break;
                }
                Ok(ModelApply::PartialErr(_, confirmed, seq)) => {
                    chosen = Some((confirmed, seq));
                    break;
                }
                Ok(ModelApply::ModeStale) => {
                    retry_mode = true;
                    break;
                }
                Ok(ModelApply::Stale) => return,
                Ok(ModelApply::NotOffered(_)) | Err(_) => {}
            }
        }
        if retry_mode {
            if owner.wait_mode_idle(super::REQUEST_TIMEOUT) {
                continue;
            }
            return;
        }
        let Some((next, seq)) = chosen else { return };
        set(key, |h| {
            if std::sync::Arc::ptr_eq(&h.config_owner.0, &owner) && owner.is_alive() && h.turn.as_ref().is_some_and(|t| t.is(turn)) {
                super::options::merge_into_hosted(h, next, seq, super::options::OptionSlots::All);
                h.no_model = None;
            }
        });
        notify(Change::Board);
        return;
    }
}
