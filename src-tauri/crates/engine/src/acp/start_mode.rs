//! The mode a session Codealong runs is put in as it starts and as it's picked up again, where
//! its agent starts every session in a default of its own whatever the account's settings start
//! its terminal UI in (`Adapter::acp_start_mode`: Antigravity's `agentMode`, which `agy acp`'s
//! `session/new` passes over and `session/resume` puts back to `default`).

use anyhow::Result;
use serde_json::Value;

use super::options::{set_config_for, ConfigApply, SwitchGate, SwitchSlotKind};
use super::{current_option, offered_option, Agent};

/// Puts session `id` in the mode its account's settings start a session in, as its agent offers
/// it and when it isn't in it already, gated and sequenced at the adapter writer lock by `gate`.
/// Returns `(answer, Some(write_seq))` when the startup-mode RPC actually wrote to the adapter,
/// or `(answer, None)` when already in mode, not offered, or superseded by a newer mode switch.
pub(super) fn start_mode_for(ag: &Agent, key: &str, id: &str, mut answer: Value, gate: &SwitchGate<'_>) -> Result<(Value, Option<u64>)> {
    let Some((harness, home)) = &ag.who else { return Ok((answer, None)) };
    let Some(mode) = crate::harness::adapter(*harness).acp_start_mode(home) else { return Ok((answer, None)) };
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
