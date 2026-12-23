//! A session whose agent listed no models as it began: `agy acp` lists only its modes while it
//! can't reach Google (1.5.20, 2026-11-30), and a session begun then is on no model, every prompt
//! to it ending "plan model not specified; you must specify a valid model", even once the agent
//! can reach Google again, until it's set on one. Codealong asks for its options again before a
//! model is set on it and before each prompt, and sets it on one as soon as they list models. A
//! prompt waits a while for them (`Acp::waits_for_models`), since it can only fail without.
//! What they list doesn't say whether it's on one: once agy can reach Google, any option set (a
//! mode switch) is answered with every option, the session still on none. So a session begun or
//! picked up on none is marked so (`NoModel`) until a model or a level is set on it.

use std::time::{Duration, Instant};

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

/// What an agent that lists `options` is asked for them again by: its mode's option, and the mode
/// it's in. None where it lists no mode, and so can't be asked.
fn asked_by(options: &Value) -> Option<(String, String)> {
    let mode = current_option(options, "mode")?;
    Some((offered_option(options, "mode", &mode)?, mode))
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
    let Some((config_id, mode)) = asked_by(&options) else { return ConfigApply::Applied(options, 0) };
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

/// How long after an agent listed no models it's asked for them again (`ready_model`).
const ASK_AGAIN: Duration = Duration::from_secs(5);

/// How often a prompt waiting for its agent to list models looks for a reason not to (`waited`).
const TICK: Duration = Duration::from_millis(100);

/// Puts session `id` on a model before a prompt goes (`put_on_model`), asking its agent for its
/// models again every few seconds while it lists none, for as long as its adapter waits for them
/// (`Acp::waits_for_models`). It isn't asked anew past that, but an ask begun before is let finish
/// (`REQUEST_TIMEOUT`), since the prompt can only fail without its answer. Then the prompt goes as
/// it is, and the agent's answer says why it can't run.
pub(super) fn ready_model(ag: &Agent, key: &str, id: &str, turn: &Claim) {
    let adapter = ag.who.as_ref().and_then(|(harness, _)| super::slot::above().acp(*harness));
    ready_model_within(ag, key, id, turn, adapter.and_then(|a| a.waits_for_models()).unwrap_or_default(), ASK_AGAIN);
}

fn ready_model_within(ag: &Agent, key: &str, id: &str, turn: &Claim, wait: Duration, every: Duration) {
    let until = Instant::now() + wait;
    while !put_on_model(ag, key, id, turn) {
        let next = Instant::now() + every;
        if next > until || !waited(ag, turn, next) {
            return;
        }
    }
}

/// Waits until `next`, or says no as soon as there's no use: the turn was stopped, the agent is
/// gone, or the server is handing its agents to its next build, which leaves out an account with
/// a prompt still to send and so would cut off every other turn on it (`has_control_in_flight`).
fn waited(ag: &Agent, turn: &Claim, next: Instant) -> bool {
    while Instant::now() < next {
        if turn.stopped() || !ag.client.is_writable() || super::handover::is_handing_over_account(&ag.account) {
            return false;
        }
        std::thread::sleep(TICK);
    }
    true
}

/// Puts session `id` on a model where its agent has it on none (`NoModel`, or options from an
/// older server that list none) and lists models now (`listed_again_for`): the model it was asked
/// to start on, else the one its agent says it's on. False while the agent still lists none and
/// can be asked again (`asked_by`); true when there's nothing more to do here.
fn put_on_model(ag: &Agent, key: &str, id: &str, turn: &Claim) -> bool {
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
            return true;
        };
        let gate = SwitchGate::Turn(turn, &owner, snap_mode_gen);
        let options = match listed_again_for(ag, key, id, options, &gate) {
            ConfigApply::Applied(v, _) => v,
            ConfigApply::ModeStale => {
                if owner.wait_mode_idle(super::REQUEST_TIMEOUT) {
                    continue;
                }
                return true;
            }
            ConfigApply::Stale => return true,
        };
        if lists_no_model(&options) {
            return asked_by(&options).is_none();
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
                Ok(ModelApply::Stale) => return true,
                Ok(ModelApply::NotOffered(_)) | Err(_) => {}
            }
        }
        if retry_mode {
            if owner.wait_mode_idle(super::REQUEST_TIMEOUT) {
                continue;
            }
            return true;
        }
        let Some((next, seq)) = chosen else { return true };
        set(key, |h| {
            if std::sync::Arc::ptr_eq(&h.config_owner.0, &owner) && owner.is_alive() && h.turn.as_ref().is_some_and(|t| t.is(turn)) {
                super::options::merge_into_hosted(h, next, seq, super::options::OptionSlots::All);
                h.no_model = None;
            }
        });
        notify(Change::Board);
        return true;
    }
    true
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    use serde_json::json;

    use super::super::tests::{heard, stand_in_sh, wait_until};
    use super::super::{connect_as, init, key_of, send, Hosted};
    use super::*;
    use crate::config::AccountCfg;
    use crate::model::Harness;

    /// Long enough that no test here comes to its end.
    const LONG: Duration = Duration::from_secs(600);
    const OFTEN: Duration = Duration::from_millis(20);

    /// A stand-in for `agy acp`, with session `s1` begun on no model while it couldn't list any:
    /// it lists them once there's a file `online` in `dir`, and answers a prompt at once.
    fn begun_on_none(account: &str, dir: &Path) -> (Arc<Agent>, String) {
        init(|_| {});
        let mode = json!({ "id": "mode", "category": "mode", "currentValue": "default", "options": [{ "value": "default" }] });
        let model = json!({ "id": "model", "category": "model", "currentValue": "gemini-4-neon", "options": [{ "value": "gemini-4-neon" }, { "value": "gemini-4-carbon" }] });
        std::fs::write(dir.join("none"), json!([mode]).to_string()).unwrap();
        std::fs::write(dir.join("listed"), json!([model, mode]).to_string()).unwrap();
        let script = format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); if [ -f '{online}' ]; then opts='{listed}'; else opts='{none}'; fi; case "$line" in *'"method":"session/set_config_option"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":$(cat "$opts")}}}}";; *'"method":"session/prompt"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            online = dir.join("online").display(),
            listed = dir.join("listed").display(),
            none = dir.join("none").display(),
        );
        let mut cmd = stand_in_sh(&script);
        cmd.arg(dir.join("heard"));
        let ag = connect_as(account, Some((Harness::Antigravity, PathBuf::from("/h"))), None, cmd, std::fs::File::create(dir.join("log")).unwrap()).unwrap();
        let key = key_of(Harness::Antigravity, account, "s1");
        state().agents.insert(account.into(), ag.clone());
        let hosted = Hosted { account: account.into(), id: "s1".into(), cwd: "/w".into(), loaded: true, options: json!([mode]), no_model: Some(NoModel { asked: Some("gemini-4-carbon".into()) }), ..Default::default() };
        state().sessions.insert(key.clone(), hosted);
        (ag, key)
    }

    fn done_with(account: &str, key: &str, dir: &Path) {
        state().sessions.remove(key);
        state().agents.remove(account);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// What the agent was asked, in order: a prompt's text, or the option set and to what.
    fn asked(dir: &Path) -> Vec<String> {
        let of = |l: &String| {
            let v: Value = serde_json::from_str(l).unwrap();
            let p = &v["params"];
            [&p["configId"], &p["value"], &p["prompt"][0]["text"]].iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(" ")
        };
        heard(dir).iter().map(of).collect()
    }

    /// Google answered nothing for a minute and then a 503 as a session began (2026-12-23), and
    /// the review it was started for ended there on "plan model not specified", though Google
    /// answered again 39 seconds later: the prompt waits for the agent to list its models, and
    /// goes once, on the model asked for.
    #[test]
    fn a_prompt_waits_for_the_agent_to_list_its_models() {
        let (account, dir) = ("test-models-waited-for", crate::store::test_dir("acp-models-waited-for"));
        let (_ag, key) = begun_on_none(account, &dir);
        let a: AccountCfg = serde_json::from_value(json!({ "name": account, "harness": "antigravity", "home": "/h" })).unwrap();

        assert_eq!(send(&a, &key, "Review it", None).unwrap().message, "Sent.");
        wait_until("it's asked for its models again", 60, || asked(&dir).len() >= 2);
        assert!(asked(&dir).iter().all(|a| a == "mode default"), "no prompt goes while it lists none");
        assert!(state().sessions[&key].running);

        std::fs::write(dir.join("online"), "").unwrap();
        wait_until("the turn to end", 60, || !state().sessions[&key].running);
        let asked = asked(&dir);
        assert_eq!(asked[asked.len() - 2..], ["model gemini-4-carbon", "Review it"]);
        assert_eq!(state().sessions[&key].no_model, None);
        done_with(account, &key, &dir);
    }

    /// The wait ends where it can't help: at its limit, when the turn is stopped, and when the
    /// server hands its agents over, which an account with a prompt still to send is left out of.
    /// There's none for an agent that lists no mode either, which can't be asked again.
    #[test]
    fn the_wait_for_models_ends_when_it_cant_help() {
        let (account, dir) = ("test-models-wait-ends", crate::store::test_dir("acp-models-wait-ends"));
        let (ag, key) = begun_on_none(account, &dir);
        let turn = Claim::default();
        state().sessions.get_mut(&key).unwrap().turn = Some(turn.clone());
        let waiting = |wait: Duration| {
            let (ag, key, turn, before) = (ag.clone(), key.clone(), turn.clone(), asked(&dir).len());
            let t = std::thread::spawn(move || ready_model_within(&ag, &key, "s1", &turn, wait, OFTEN));
            wait_until("it asks for the models", 60, || asked(&dir).len() > before);
            t
        };

        waiting(Duration::ZERO).join().unwrap();
        assert_eq!(asked(&dir), ["mode default"], "with no wait it's asked once");

        // Only that it ends: on a busy machine one ask can take all of a wait this short.
        waiting(OFTEN * 10).join().unwrap();

        let before = asked(&dir).len();
        let listed = std::mem::replace(&mut state().sessions.get_mut(&key).unwrap().options, json!([]));
        ready_model_within(&ag, &key, "s1", &turn, LONG, OFTEN);
        assert_eq!(asked(&dir).len(), before);
        state().sessions.get_mut(&key).unwrap().options = listed;

        let t = waiting(LONG);
        let handing = super::super::handover::enter_handing_over_account_for_test(account);
        t.join().unwrap();
        drop(handing);

        let t = waiting(LONG);
        assert!(turn.stop());
        t.join().unwrap();
        assert!(state().sessions[&key].no_model.is_some());
        done_with(account, &key, &dir);
    }
}
