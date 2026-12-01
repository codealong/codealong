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

use super::{current_option, notify, offered_option, set, set_config, set_model, state, Agent, Change};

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

/// A session's config options as its agent lists them now, where they list no model
/// (`lists_no_model`): `agy acp` says nothing when it can list its models again, but its answer
/// to any `session/set_config_option` lists them, so the mode is set to the one it's in. As they
/// were when they list a model, have no mode to set, or the agent doesn't answer: what's asked of
/// the session next says why.
pub(super) fn listed_again(ag: &Agent, id: &str, options: Value) -> Value {
    if !lists_no_model(&options) {
        return options;
    }
    let Some(mode) = current_option(&options, "mode") else { return options };
    let Some(config_id) = offered_option(&options, "mode", &mode) else { return options };
    set_config(ag, id, options.clone(), &config_id, &mode).unwrap_or(options)
}

/// Puts session `id` on a model before a prompt goes, where its agent has it on none (`NoModel`,
/// or options from an older server that list none) and lists models now (`listed_again`): the
/// model it was asked to start on, else the one its agent says it's on. While the agent still
/// lists none, the prompt goes as it is, and the agent's answer says why it can't run.
pub(super) fn ready_model(ag: &Agent, key: &str, id: &str) {
    let Some((options, asked)) = state().sessions.get(key).filter(|h| h.no_model.is_some() || lists_no_model(&h.options)).map(|h| (h.options.clone(), h.no_model.as_ref().and_then(|n| n.asked.clone()))) else { return };
    let options = listed_again(ag, id, options);
    if lists_no_model(&options) {
        return;
    }
    let on = current_option(&options, "model");
    let Some(next) = asked.into_iter().chain(on).find_map(|m| set_model(ag, id, options.clone(), &m).ok().flatten()) else { return };
    set(key, |h| {
        h.options = next;
        h.no_model = None;
    });
    notify(Change::Board);
}
