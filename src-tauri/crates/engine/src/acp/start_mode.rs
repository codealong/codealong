//! What a session Codealong runs is opened with and put in, by its harness, as it starts and as
//! it's picked up again: the options its adapter takes from the client in `_meta`
//! (`Acp::session_meta`: Claude Code's `perTaskStopAffordance`), and the mode, where its
//! agent starts every session in a default of its own whatever the account's settings start its
//! terminal UI in (`Acp::start_mode`: Antigravity's `agentMode`, which `agy acp`'s
//! `session/new` passes over and `session/resume` puts back to `default`).

use anyhow::Result;
use serde_json::Value;

use super::options::{set_config_for, ConfigApply, SwitchGate, SwitchSlotKind};
use super::{client_capabilities, current_option, offered_option, Agent};
use crate::model::Harness;

/// What Codealong tells an adapter of `harness`, which it goes by for as long as it runs
/// (`Agent::told`): its `initialize`'s `clientCapabilities`, with the `_meta` every session it
/// opens carries (`with_session_meta`) where its harness gives one, so an adapter started by a
/// build that opened sessions otherwise is restarted once it's idle and its sessions are opened
/// again as this build opens them.
pub(super) fn told_for(harness: Option<Harness>) -> Value {
    let caps = client_capabilities();
    match harness.and_then(|h| crate::harness::adapter(h).acp().and_then(|a| a.session_meta())) {
        Some(sessions) => serde_json::json!({ "clientCapabilities": caps, "sessions": sessions }),
        None => caps,
    }
}

/// `params` for a session `ag` opens, with the `_meta` its harness opens every session with
/// (`Acp::session_meta`).
pub(super) fn with_session_meta(ag: &Agent, mut params: Value) -> Value {
    if let Some(meta) = ag.who.as_ref().and_then(|(h, _)| crate::harness::adapter(*h).acp().and_then(|a| a.session_meta())) {
        add_meta(&mut params, meta);
    }
    params
}

/// Adds what `more` holds to `params`' `_meta`, keeping what's there under other keys: a fork
/// from a message (acp.rs `fork_point`) is still opened with its harness's options.
pub(super) fn add_meta(params: &mut Value, more: Value) {
    match (params.get_mut("_meta").and_then(Value::as_object_mut), more) {
        (Some(meta), Value::Object(more)) => meta.extend(more),
        (_, more) => params["_meta"] = more,
    }
}

/// Puts session `id` in the mode its account's settings start a session in, as its agent offers
/// it and when it isn't in it already, gated and sequenced at the adapter writer lock by `gate`.
/// Returns `(answer, Some(write_seq))` when the startup-mode RPC actually wrote to the adapter,
/// or `(answer, None)` when already in mode, not offered, or superseded by a newer mode switch.
pub(super) fn start_mode_for(ag: &Agent, key: &str, id: &str, mut answer: Value, gate: &SwitchGate<'_>) -> Result<(Value, Option<u64>)> {
    let Some((harness, home)) = &ag.who else { return Ok((answer, None)) };
    let Some(mode) = crate::harness::adapter(*harness).acp().and_then(|a| a.start_mode(home)) else { return Ok((answer, None)) };
    let options = answer.get("configOptions").cloned().unwrap_or(Value::Null);
    if current_option(&options, "mode").as_deref() == Some(mode.as_str()) {
        return Ok((answer, None));
    }
    let Some(config_id) = offered_option(&options, "mode", &mode) else { return Ok((answer, None)) };
    match set_config_for(ag, key, id, options, &config_id, &mode, gate, SwitchSlotKind::ModeRefresh)? {
        ConfigApply::Applied(options, seq) => {
            if let Some(o) = answer.as_object_mut() {
                o.insert("configOptions".into(), options);
            }
            Ok((answer, Some(seq)))
        }
        ConfigApply::Stale | ConfigApply::ModeStale => Ok((answer, None)),
    }
}

/// Puts session `id` in the mode its account's settings start a session in, as its agent offers
/// it and when it isn't in it already. Returns the agent's answer about the session (`answer`,
/// from `session/new` or a pick-up) with the options it lists after.
pub(super) fn start_mode(ag: &Agent, id: &str, answer: Value) -> Result<Value> {
    start_mode_for(ag, "", id, answer, &SwitchGate::None).map(|(v, _)| v)
}
