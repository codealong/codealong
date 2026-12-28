//! What a session Codealong runs is opened with and put in, by its harness, as it starts and as
//! it's picked up again: the options its adapter takes from the client in `_meta`
//! (`Acp::session_meta`: Claude Code's `perTaskStopAffordance`), the mode, where its
//! agent starts every session in a default of its own whatever the account's settings start its
//! terminal UI in (`Acp::start_mode`: Antigravity's `agentMode`, which `agy acp`'s
//! `session/new` passes over and `session/resume` puts back to `default`), and the model, where
//! its agent starts every session on a default of its own whatever the settings start the terminal
//! UI on (`Acp::start_model`: Antigravity's saved `/model`) or picks every session up on one
//! whatever it ran on (`Acp::resumed_model`: Antigravity's level, which `agy acp`'s
//! `session/resume` puts back to its default). And the title a new session goes by from its start,
//! where its agent takes one (`entitle`).

use std::sync::Arc;

use anyhow::Result;
use serde_json::Value;

use super::modelless::lists_no_model;
use super::options::{active_model, modes_offered, set_config_for, tune_adopted, ConfigApply, ConfigOwner, SwitchGate, SwitchSlotKind};
use super::{client_capabilities, current_option, offered_option, state, Agent};
use crate::model::{Harness, ModeKind};

/// What Codealong tells an adapter of `harness`, which it goes by for as long as it runs
/// (`Agent::told`): its `initialize`'s `clientCapabilities`, with the `_meta` every session it
/// opens carries (`with_session_meta`) where its harness gives one, and for a managed launch
/// (`launched`, i.e. `Acp::launch` ran rather than a custom `acp` command) its harness's
/// `Acp::launch_stamp`, so an adapter started by a build that launched or opened sessions
/// otherwise is restarted once it's idle.
pub(super) fn told_for(harness: Option<Harness>, launched: bool) -> Value {
    let caps = client_capabilities();
    let sessions = harness.and_then(|h| super::slot::above().acp(h).and_then(|a| a.session_meta()));
    let launch = launched.then(|| harness.and_then(|h| super::slot::above().acp(h).and_then(|a| a.launch_stamp()))).flatten();
    match (sessions, launch) {
        (None, None) => caps,
        (sessions, launch) => {
            let mut obj = serde_json::Map::new();
            obj.insert("clientCapabilities".into(), caps);
            if let Some(s) = sessions {
                obj.insert("sessions".into(), s);
            }
            if let Some(l) = launch {
                obj.insert("launch".into(), l);
            }
            Value::Object(obj)
        }
    }
}

/// `params` for a session `ag` opens, with the `_meta` its harness opens every session with
/// (`Acp::session_meta`).
pub(super) fn with_session_meta(ag: &Agent, mut params: Value) -> Value {
    if let Some(meta) = ag.who.as_ref().and_then(|(h, _)| super::slot::above().acp(*h).and_then(|a| a.session_meta())) {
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

/// The mode of its agent's that asks before it changes anything, for a bot set to
/// (`Bot::asks_first`): the first that asks, else one that only reads (Codex's Read Only, which
/// asks before it edits or runs what isn't safe). An error where its agent offers neither, since
/// the session would go on in whatever mode it's in.
fn asking_mode(harness: Harness, options: &Value) -> Result<String> {
    let offered = modes_offered(options, harness, None);
    [ModeKind::Asks, ModeKind::ReadOnly].iter().find_map(|k| offered.iter().find(|m| m.kind == *k)).map(|m| m.id.clone())
        .ok_or_else(|| anyhow::anyhow!("{}'s agent offers no mode that asks first, and this bot asks before it changes anything. Pick another account for it in its settings.", harness.word()))
}

/// Puts session `id` in the mode its account's settings start a session in, or in the one that asks
/// for a bot that `asks_first`, as its agent offers it and when it isn't in it already, gated and sequenced at the adapter writer lock by `gate`.
/// Returns `(answer, Some(write_seq))` when the startup-mode RPC actually wrote to the adapter,
/// or `(answer, None)` when already in mode, not offered, or superseded by a newer mode switch.
pub(super) fn start_mode_for(ag: &Agent, key: &str, id: &str, mut answer: Value, gate: &SwitchGate<'_>, asks_first: bool) -> Result<(Value, Option<u64>)> {
    let Some((harness, home)) = &ag.who else { return Ok((answer, None)) };
    let options = answer.get("configOptions").cloned().unwrap_or(Value::Null);
    let mode = match asks_first {
        true => asking_mode(*harness, &options)?,
        false => match super::slot::above().acp(*harness).and_then(|a| a.start_mode(home)) {
            Some(mode) => mode,
            None => return Ok((answer, None)),
        },
    };
    if current_option(&options, "mode").as_deref() == Some(mode.as_str()) {
        return Ok((answer, None));
    }
    let Some(config_id) = offered_option(&options, "mode", &mode) else { return Ok((answer, None)) };
    match set_config_for(ag, key, id, options, &config_id, &mode, gate, SwitchSlotKind::ModeRefresh)? {
        ConfigApply::Applied(options, seq) => {
            if asks_first && current_option(&options, "mode").as_deref() != Some(mode.as_str()) {
                anyhow::bail!("{}'s agent didn't go into the mode that asks first, and this bot asks before it changes anything.", harness.word());
            }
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
pub(super) fn start_mode(ag: &Agent, id: &str, answer: Value, asks_first: bool) -> Result<Value> {
    start_mode_for(ag, "", id, answer, &SwitchGate::None, asks_first).map(|(v, _)| v)
}

/// How long a new session's start waits on its agent to take its title: it goes on without one,
/// named later (`entitle`), rather than hold the first prompt.
const TITLE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);

/// Gives session `id`, just opened and not yet prompted, `name` as its title, where its agent
/// says it takes one (`sessionCapabilities.title`, ACP's `session/set_title`): a schedule's or a
/// bot's session goes by its name from its start. codex-acp 2.14.1 titles a session itself as its
/// first prompt is recorded (`TitleGenerator`, on the first prompt only, and only while it has no
/// title set), so without this a bot's new Codex session showed a title made up from its standing
/// prompt until it was named half a minute in. Codex 0.177.3's `thread/name/set`, which codex-acp's
/// `session/set_title` comes to, names a thread with no turn yet and writes its thread index line at
/// once (checked 2026-12-17). claude-agent-acp 0.114.0 doesn't offer it. Whether it took: one that
/// didn't is named once it's had a prompt (schedules/runner.rs `Launched::named`).
pub(super) fn entitle(ag: &Agent, id: &str, name: Option<&str>) -> bool {
    let Some(name) = name.map(str::trim).filter(|n| !n.is_empty()) else { return false };
    if !ag.can("title") {
        return false;
    }
    match ag.request("session/set_title", serde_json::json!({ "sessionId": id, "title": name }), Some(TITLE_TIMEOUT)) {
        Ok(_) => true,
        // Named later, as where its agent takes no title.
        Err(e) => {
            eprintln!("codealong: couldn't title {id} {name:?} as it started: {e:#}");
            false
        }
    }
}

/// Puts session `key` (`id`), just picked up (`answer`) and its options published, in its start
/// mode (`start_mode_for`), or back in the one it was in where its agent had lost it
/// (`put_back_in`), and, with no model asked for (`asked`), back on the model it ran on
/// (`put_back_on`). Returns what `start_mode_for` does, the answer listing the options as they
/// stand once it's back on that model: they're published again after, with an older sequence,
/// and the options it was picked up with would bring back an option the model it's back on
/// doesn't have (`merge_options`: a level, put back on a model without levels).
pub(super) fn picked_up(ag: &Agent, key: &str, id: &str, answer: Value, gate: &SwitchGate<'_>, meta: Option<(Arc<ConfigOwner>, u64)>, asked: Option<&str>, asks_first: bool) -> Result<(Value, Option<u64>)> {
    // A bot set to ask first asks each time its session goes on, whatever mode that was in.
    let lost = !asks_first && state().sessions.get(key).is_some_and(|h| h.mode_back.is_some());
    let (mut answer, mode_seq) = if lost { put_back_in(ag, key, id, answer)? } else { start_mode_for(ag, key, id, answer, gate, asks_first)? };
    let back_on = asked.is_none().then(|| resumed_model(ag, id)).flatten().and_then(|model| put_back_on(ag, key, id, meta, &model));
    if let (Some(options), Some(o)) = (back_on, answer.as_object_mut()) {
        o.insert("configOptions".into(), options);
    }
    Ok((answer, mode_seq))
}

/// Puts session `key` (`id`) back in the mode it was in when its agent lost it
/// (`Hosted::mode_back`). An agent picks one up in the mode of its last prompt, which doesn't say of
/// a mode picked since (`.claude/rules/claude-asks.md`): the next prompt would run in Bypass though
/// you'd switched to a mode that asks. So one that can't be put back is an error, which leaves it to
/// be picked up, and put back, by the next prompt, or by a mode you pick for it. Returns what
/// `start_mode_for` does.
fn put_back_in(ag: &Agent, key: &str, id: &str, mut answer: Value) -> Result<(Value, Option<u64>)> {
    // Its agent may say what mode it's in as it's picked up, and you may pick one: looked at again
    // then (`ConfigApply::ModeStale`), since neither says it's in this one.
    for _ in 0..4 {
        let Some((options, mode, owner, snap_mode_gen)) = state().sessions.get(key).and_then(|h| Some((h.options.clone(), h.mode_back.clone()?, Arc::clone(&h.config_owner.0), h.config_owner.0.mode_gen()))) else { return Ok((answer, None)) };
        if current_option(&options, "mode").is_none_or(|now| now == mode) {
            return Ok((answer, None));
        }
        let Some(config_id) = offered_option(&options, "mode", &mode) else {
            anyhow::bail!("Its agent doesn't offer the mode it was in any more ({mode}). Pick one for it, then send again.");
        };
        match set_config_for(ag, key, id, options, &config_id, &mode, &SwitchGate::StartupMode { owner: &owner, snap_mode_gen }, SwitchSlotKind::ModeRefresh)? {
            ConfigApply::Applied(options, seq) => {
                if current_option(&options, "mode").as_deref() != Some(mode.as_str()) {
                    break;
                }
                if let Some(o) = answer.as_object_mut() {
                    o.insert("configOptions".into(), options);
                }
                return Ok((answer, Some(seq)));
            }
            ConfigApply::Stale => return Ok((answer, None)),
            ConfigApply::ModeStale if owner.wait_mode_idle(super::REQUEST_TIMEOUT) => {}
            ConfigApply::ModeStale => break,
        }
    }
    anyhow::bail!("Its agent didn't go back into the mode it was in. Pick one for it, then send again.")
}

/// The model a new session of `a`'s starts on: `asked`, else the one its account's settings
/// start the terminal UI on, where its harness's agent starts every session on a default of its
/// own (`Acp::start_model`: Antigravity's saved `/model`, which `agy acp` passes over).
pub(super) fn start_model(a: &crate::config::AccountCfg, asked: Option<&str>) -> Option<String> {
    match asked {
        Some(m) => Some(m.to_string()),
        None => super::slot::above().acp(Harness::from_config(&a.harness))?.start_model(a),
    }
}

/// The model `ag` puts session `id` back on as it picks it up with none asked for, where its
/// harness's agent picks every session up on a default of its own (`Acp::resumed_model`).
fn resumed_model(ag: &Agent, id: &str) -> Option<String> {
    let (harness, home) = ag.who.as_ref()?;
    super::slot::above().acp(*harness)?.resumed_model(home, id)
}

/// Puts session `key` (`id`) back on `model` where the options its agent picked it up with say
/// it's on another, through its `ConfigOwner` (`meta`), as a model asked for at a pick-up is
/// (acp.rs `adopt`): what comes of it outlasts the options published after with an older
/// sequence, and a switch asked for meanwhile comes after (`apply_inherited_before_prompt`). One
/// picked up on no model is put on it once its agent lists models (`NoModel::asked`), and one
/// that can't go back on it goes on with what its agent picked it up on, as it did before.
/// Returns its options after, when it was put back on it.
fn put_back_on(ag: &Agent, key: &str, id: &str, meta: Option<(Arc<ConfigOwner>, u64)>, model: &str) -> Option<Value> {
    let (harness, _) = ag.who.as_ref()?;
    let on = {
        let mut st = state();
        let h = st.sessions.get_mut(key)?;
        if let Some(none) = h.no_model.as_mut() {
            none.asked.get_or_insert_with(|| model.to_string());
        }
        h.options.clone()
    };
    if lists_no_model(&on) || active_model(&on, *harness).as_deref() == Some(model) {
        return None;
    }
    if let Err(e) = tune_adopted(ag, key, id, meta, None, Some(model), None) {
        eprintln!("codealong: couldn't put {key} back on {model} as it was picked up: {e:#}");
        return None;
    }
    state().sessions.get(key).map(|h| h.options.clone()).filter(|now| active_model(now, *harness).as_deref() == Some(model))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn modes(ids: &[&str]) -> Value {
        let options: Vec<Value> = ids.iter().map(|id| serde_json::json!({ "value": id, "name": id })).collect();
        serde_json::json!([{ "id": "mode", "category": "mode", "currentValue": ids[0], "options": options }])
    }

    #[test]
    fn a_bot_that_asks_first_is_put_in_its_agents_mode_that_asks() {
        // codex-acp's own list, Agent first as it starts a session.
        assert_eq!(asking_mode(Harness::Codex, &modes(&["agent", "read-only", "workspace-write", "agent-full-access"])).unwrap(), "read-only");
        assert_eq!(asking_mode(Harness::Claude, &modes(&["bypassPermissions", "acceptEdits", "default", "plan"])).unwrap(), "default");
        assert_eq!(asking_mode(Harness::Antigravity, &modes(&["auto", "default"])).unwrap(), "default");
        assert!(asking_mode(Harness::Opencode, &modes(&["build", "plan"])).is_err());
    }

    /// A bot set to ask first while its session ran in Bypass asks once the session is picked up,
    /// its agent having lost it: what the session was in is only put back for one that isn't.
    #[test]
    fn a_lost_session_goes_back_to_its_mode_unless_its_bot_asks_first() {
        use super::super::tests::{cleanup_session, heard, stand_in_sh};
        use super::super::{connect_as, key_of, Hosted};
        let account = "test-lost-asks-first";
        let dir = crate::store::test_dir(account);
        let key = key_of(Harness::Claude, account, "s1");
        let ids = ["bypassPermissions", "acceptEdits", "default"];
        let listed = |now: &str| { let mut m = modes(&ids); m[0]["currentValue"] = now.into(); m };
        for m in ids { std::fs::write(dir.join(m), listed(m).to_string()).unwrap(); }
        // Lists the session's modes, in the one it's set to.
        let script = format!(r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); mode=$(printf '%s' "$line" | sed -n 's/.*"value":"\([a-zA-Z]*\)".*/\1/p'); printf '{{"jsonrpc":"2.0","id":%s,"result":{{"configOptions":%s}}}}\n' "$id" "$(cat "{}/$mode")"; done"#, dir.display());
        let mut cmd = stand_in_sh(&script);
        cmd.arg(dir.join("heard"));
        let ag = connect_as(account, Some((Harness::Claude, dir.clone())), None, cmd, std::fs::File::create(dir.join("log")).unwrap()).unwrap();
        state().agents.insert(account.into(), ag.clone());
        for (asks_first, resumed, ends_in, sets) in [(true, "bypassPermissions", "default", 1), (true, "default", "default", 1), (false, "acceptEdits", "bypassPermissions", 2)] {
            state().sessions.insert(key.clone(), Hosted { account: account.into(), id: "s1".into(), cwd: "/w".into(), options: listed(resumed), mode_back: Some("bypassPermissions".into()), ..Default::default() });
            let (answer, _) = picked_up(&ag, &key, "s1", serde_json::json!({ "configOptions": listed(resumed) }), &SwitchGate::None, None, None, asks_first).unwrap();
            assert_eq!(current_option(&answer["configOptions"], "mode").as_deref(), Some(ends_in), "{asks_first} {resumed}");
            assert_eq!(heard(&dir).len(), sets, "{asks_first} {resumed}");
        }
        cleanup_session(account, &key, &dir);
    }

    #[test]
    fn nothing_is_answered_for_a_bot_that_asks_first() {
        let root = crate::store::test_dir("acp-asks-first");
        let (app, cli) = (root.join("antigravity"), root.join("antigravity-cli"));
        for d in [&app, &cli] { std::fs::create_dir_all(d).unwrap(); }
        std::fs::write(cli.join("settings.json"), r#"{"toolPermission":"always-proceed"}"#).unwrap();
        let call = serde_json::json!({ "name": "run_command", "kind": "execute" });
        let answers = |asks_first: bool| super::super::permissions::answers_itself(Harness::Antigravity, &app, Some("default"), &call, || asks_first);
        assert!(answers(false) && !answers(true));
    }
}
