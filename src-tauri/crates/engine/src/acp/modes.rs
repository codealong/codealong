//! The mode a session Codealong runs was last switched to, kept so it's picked up in that one
//! again once its agent has let go of it: closed while it sat idle, ended with its agent or the
//! server, or lost (lost.rs). What an agent picks one up in doesn't say (`.claude/rules/acp.md`):
//! claude-agent-acp goes by the last prompt, which a mode picked since isn't written to, and
//! codex-acp and `agy acp` go by a default of their own. So a session switched from Bypass to
//! Manual ran its next message in Bypass, and a Codex one in Read Only went on in Auto review.
//!
//! It's noted as it's switched, by you (`Pick`) or by its agent, as when you take a plan (`said`),
//! in `State::modes`, which outlasts the session's own entry there (a hand-over makes that anew),
//! and in hosted.json. The pick-up puts the session back in it before anything is sent
//! (`put_back`, from `start_mode::picked_up`), and the board shows it meanwhile (`overlay`). A
//! prompt sent since has the mode it ran in itself, from a terminal too, where the agent goes by
//! that (`Acp::resumes_in_mode`), and it's forgotten then (`prompted`).

use std::path::Path;
use std::sync::Arc;

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::options::{set_config_for, ConfigApply, SwitchGate, SwitchSlotKind};
use super::remember::{hosted_file_of, Remembered, WHAT};
use super::{current_option, key_of, lock_turn_sync, offered_option, release, slot, state, Agent, Hosted, State, REQUEST_TIMEOUT};
use crate::model::{ModeKind, Session};
use crate::store;
use crate::util::now_ms;

/// How long after a switch a prompt may be written that was sent before it, in the mode before.
const WRITTEN_WITHIN_MS: i64 = 10_000;

/// A mode, by its agent's id for it, and when the session was switched to it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub(super) struct Picked {
    pub(super) mode: String,
    pub(super) at: i64,
}

/// A switch under way to a mode you picked: noted from the start, so a session that has to be
/// picked up first goes straight in it rather than back in the last one, which its agent may not
/// offer any more. As it was before unless it's kept.
pub(super) struct Pick<'a> {
    key: &'a str,
    ours: Picked,
    was: Option<Picked>,
}

impl<'a> Pick<'a> {
    pub(super) fn new(key: &'a str, mode: &str) -> Self {
        let ours = Picked { mode: mode.to_string(), at: now_ms() };
        let was = state().modes.insert(key.to_string(), ours.clone());
        Self { key, ours, was }
    }

    /// The switch went through, and the session is in `mode`, which its agent may have picked in
    /// place of yours.
    pub(super) fn keep(mut self, mode: &str) {
        self.was = Some(Picked { mode: mode.to_string(), at: self.ours.at });
        let key = self.key;
        drop(self);
        write(key);
    }
}

impl Drop for Pick<'_> {
    fn drop(&mut self) {
        let mut st = state();
        // One picked since stays.
        if st.modes.get(self.key) == Some(&self.ours) {
            match self.was.take() {
                Some(was) => st.modes.insert(self.key.to_string(), was),
                None => st.modes.remove(self.key),
            };
        }
    }
}

/// Notes the mode a session's agent says it's in now, where that's another than `before`. Not as
/// it's picked up: what it says then is what it picked it up in. True when there's one to write
/// (`write_soon`), once `state()` is let go of.
pub(super) fn said(st: &mut State, key: &str, before: Option<&str>) -> bool {
    let Some(mode) = st.sessions.get(key).filter(|h| h.loaded).and_then(|h| current_option(&h.options, "mode")) else { return false };
    if before == Some(mode.as_str()) || st.modes.get(key).is_some_and(|p| p.mode == mode) {
        return false;
    }
    st.modes.insert(key.to_string(), Picked { mode, at: now_ms() });
    true
}

/// Forgets the mode noted for `s` once a prompt since says which it's in, where its agent goes by
/// that. True when there was one, to write as `said`'s. A session with no prompt of yours (a bot's,
/// a schedule's) has the time it started for its last one's, which is anew each time it's picked up.
pub(super) fn prompted(st: &mut State, s: &Session) -> bool {
    let since = s.started_at != Some(s.last_prompt_at) && st.modes.get(&s.key).is_some_and(|p| s.last_prompt_at > p.at + WRITTEN_WITHIN_MS);
    since && slot::above().acp(s.harness).is_some_and(|a| a.resumes_in_mode()) && st.modes.remove(&s.key).is_some()
}

/// Has the board say the mode a session its agent doesn't hold will be picked up in.
pub(super) fn overlay(picked: &Picked, s: &mut Session, home: Option<&Path>) {
    let id = picked.mode.as_str();
    let named = s.modes.iter().find(|m| m.id == id).cloned().or_else(|| {
        let own = home.and_then(|p| slot::above().acp(s.harness)?.mode(p, id));
        own.or_else(|| slot::above().mode(s.harness, id)).map(|m| m.with_id(id))
    });
    if named.is_some() {
        s.mode = named;
    }
}

/// Puts session `key` (`id`), just picked up (`answer`) and its options published, back in the mode
/// noted for it. One that can't be put back is an error, which leaves it to be picked up, and put
/// back, by the next prompt or by a mode you pick for it. Returns what `start_mode::picked_up`
/// does, or None where no mode is noted.
pub(super) fn put_back(ag: &Agent, key: &str, id: &str, answer: &Value) -> Result<Option<(Value, Option<u64>)>> {
    // Its agent may say what mode it's in as it's picked up, and you may pick one: looked at again
    // then (`ConfigApply::ModeStale`), since neither says it's in this one.
    for _ in 0..4 {
        let noted = {
            let st = state();
            st.modes.get(key).zip(st.sessions.get(key)).map(|(p, h)| (p.mode.clone(), h.options.clone(), Arc::clone(&h.config_owner.0), h.config_owner.0.mode_gen()))
        };
        let Some((mode, options, owner, snap_mode_gen)) = noted else { return Ok(None) };
        let as_it_is = Ok(Some((answer.clone(), None)));
        let Some(now) = current_option(&options, "mode").filter(|now| *now != mode) else { return as_it_is };
        let Some(config_id) = offered_option(&options, "mode", &mode) else {
            goes_on_in(key, &now, &mode)?;
            return as_it_is;
        };
        match set_config_for(ag, key, id, options, &config_id, &mode, &SwitchGate::StartupMode { owner: &owner, snap_mode_gen }, SwitchSlotKind::ModeRefresh)? {
            ConfigApply::Applied(options, seq) => {
                goes_on_in(key, &current_option(&options, "mode").unwrap_or_default(), &mode)?;
                let mut answer = answer.clone();
                if let Some(o) = answer.as_object_mut() {
                    o.insert("configOptions".into(), options);
                }
                return Ok(Some((answer, Some(seq))));
            }
            ConfigApply::Stale => return as_it_is,
            ConfigApply::ModeStale if owner.wait_mode_idle(REQUEST_TIMEOUT) => {}
            ConfigApply::ModeStale => break,
        }
    }
    bail!("Its agent didn't go back into the mode it was in. Pick one for it, then send again.")
}

/// Whether session `key` may go on in `now`, the mode its agent has it in, when it was in `mode`:
/// an agent stops offering one (Auto, on a model that doesn't take it) and has another in its
/// place, which is no reason to hold the session up unless it would skip your permission prompts.
fn goes_on_in(key: &str, now: &str, mode: &str) -> Result<()> {
    let kind = release::harness_of(key).and_then(|h| slot::above().mode(h, now)).map(|m| m.kind);
    if now != mode && kind == Some(ModeKind::Skips) {
        bail!("Its agent doesn't go back into the mode it was in ({mode}), and would run everything without asking. Pick a mode for it, then send again.");
    }
    Ok(())
}

/// Writes the mode noted for `key` to hosted.json, or that there's none.
fn write(key: &str) {
    let _sync = lock_turn_sync();
    let (path, picked) = {
        let st = state();
        let Some(path) = st.sessions.get(key).filter(|h| h.remembered).and_then(hosted_file_of) else { return };
        (path, st.modes.get(key).cloned())
    };
    let _ = store::noted(&path, store::change(&path, WHAT, |all: &mut Vec<Remembered>| {
        let Some(r) = all.iter_mut().find(|r| key_of(r.harness, &r.account, &r.id) == key && r.mode != picked) else { return false };
        r.mode.clone_from(&picked);
        true
    }).map(|_| ()));
}

/// `write` on a thread of its own, for a caller reading the agent's output or composing the board.
pub(super) fn write_soon(key: &str) {
    let key = key.to_string();
    std::thread::spawn(move || write(&key));
}

/// Takes in hosted.json's sessions (`rows`) as the server starts: each as it was left, and the mode
/// it was last switched to.
pub(super) fn take_in(st: &mut State, rows: Vec<Remembered>, now: i64) {
    for r in rows {
        let key = key_of(r.harness, &r.account, &r.id);
        if let Some(picked) = r.mode.clone() {
            st.modes.entry(key.clone()).or_insert(picked);
        }
        st.sessions.entry(key).or_insert_with(|| -> Hosted { r.into_hosted(now) });
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::super::lost::tests::{adapter, asked, ends, hosted, picks_up_in, say};
    use super::super::remember::load_remembered_in;
    use super::super::tests::{cleanup_session, stand_in, test_account, wait_until};
    use super::super::{close, on_update, overlay_at, switch_mode};
    use super::*;
    use crate::model::Harness;

    fn mode_of(key: &str) -> Option<String> {
        current_option(&state().sessions[key].options, "mode")
    }

    fn noted(key: &str) -> Option<String> {
        state().modes.get(key).map(|p| p.mode.clone())
    }

    fn on_disk(dir: &Path) -> Vec<Remembered> {
        load_remembered_in(&dir.join("hosted.json"), now_ms())
    }

    /// Session s1 in Bypass by its last prompt, switched since to one that asks (Plan here).
    fn switched(account: &str) -> (std::path::PathBuf, String) {
        let (dir, key, ag) = hosted(account, &adapter(false, &picks_up_in("bypassPermissions")));
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {}, "close": {} } });
        assert_eq!(switch_mode(&test_account(account, "claude"), &key, "plan", None).unwrap(), "plan");
        assert_eq!((noted(&key).as_deref(), on_disk(&dir)[0].mode.as_ref().map(|p| p.mode.as_str())), (Some("plan"), Some("plan")));
        (dir, key)
    }

    /// Closed while it sat idle, as Codealong does by itself, a session comes back in the mode you
    /// picked and not in its last prompt's: it ran the next message in Bypass once you'd left it.
    #[test]
    fn a_closed_session_comes_back_in_the_mode_you_picked() {
        let account = "test-mode-closed";
        let (dir, key) = switched(account);
        assert!(close(&key, Harness::Claude).unwrap());
        say(account, &key, "go on");
        assert_eq!(ends(&key).error, None);
        assert_eq!(asked(&dir), ["set_config_option", "close", "resume", "set_config_option", "prompt go on"]);
        assert_eq!(mode_of(&key).as_deref(), Some("plan"));
        cleanup_session(account, &key, &dir);
    }

    /// And so does one whose agent and server have both ended since, from hosted.json.
    #[test]
    fn a_session_comes_back_in_the_mode_you_picked_after_the_server_restarts() {
        let account = "test-mode-restart";
        let (dir, key) = switched(account);
        let rows = on_disk(&dir);
        {
            let mut st = state();
            (st.sessions.remove(&key), st.modes.remove(&key));
            take_in(&mut st, rows, now_ms());
            st.sessions.get_mut(&key).unwrap().remembered_file = Some(dir.join("hosted.json"));
        }
        // The board says so before it's picked up, over what its last prompt ran in.
        let bypass = slot::above().mode(Harness::Claude, "bypassPermissions");
        let mut s = Session { live: false, mode: bypass, ..crate::fixtures::session(&key) };
        overlay_at(&mut s, 0, now_ms());
        assert_eq!(s.mode.map(|m| (m.id, m.kind)), Some(("plan".to_string(), ModeKind::Plan)));

        let old = state().agents.remove(account).unwrap();
        old.client.abort();
        let ag = stand_in(account, &adapter(true, &picks_up_in("bypassPermissions")), &dir);
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "resume": {} } });
        let before = asked(&dir).len();
        say(account, &key, "go on");
        assert_eq!(ends(&key).error, None);
        assert_eq!(asked(&dir)[before..], ["resume", "set_config_option", "prompt go on"]);
        cleanup_session(account, &key, &dir);
    }

    /// A prompt sent since, from a terminal say, ran in a mode of its own, which Claude Code picks
    /// the session up in. Codex and Antigravity pick one up in a default whatever it ran in, so
    /// there it stays.
    #[test]
    fn a_later_prompt_says_the_mode_where_its_agent_goes_by_it() {
        for (harness, stays) in [(Harness::Claude, false), (Harness::Codex, true), (Harness::Antigravity, true)] {
            let key = key_of(harness, "test-mode-later", "s1");
            let mut st = state();
            st.modes.insert(key.clone(), Picked { mode: "plan".into(), at: 100_000 });
            let at = |last_prompt_at: i64| Session { last_prompt_at, harness, ..crate::fixtures::session(&key) };
            assert!(!prompted(&mut st, &at(99_000)) && !prompted(&mut st, &at(100_000 + WRITTEN_WITHIN_MS)), "{harness:?}: one sent before it, or as it was picked");
            assert!(!prompted(&mut st, &Session { started_at: Some(200_000), ..at(200_000) }), "{harness:?}: picked up since, and never prompted by you");
            assert_eq!(prompted(&mut st, &at(200_000)), !stays, "{harness:?}");
            assert_eq!(st.modes.remove(&key).is_some(), stays, "{harness:?}");
        }
    }

    /// What its agent switches it to by itself counts too, but not what it says as it picks the
    /// session up, which is only what it picked it up in.
    #[test]
    fn a_mode_its_agent_goes_into_is_noted_and_the_one_it_picks_it_up_in_isnt() {
        let account = "test-mode-said";
        let (dir, key, ag) = hosted(account, &adapter(false, &picks_up_in("default")));
        let says = |mode: &str| on_update(account, &ag.client.link(), &json!({ "sessionId": "s1", "update": { "sessionUpdate": "current_mode_update", "currentModeId": mode } }));
        says("default");
        assert_eq!(noted(&key), None, "it was in it already");
        says("plan");
        assert_eq!(noted(&key).as_deref(), Some("plan"));
        wait_until("it to be written", 30, || on_disk(&dir)[0].mode.is_some());
        state().sessions.get_mut(&key).unwrap().loaded = false;
        says("default");
        assert_eq!(noted(&key).as_deref(), Some("plan"));
        cleanup_session(account, &key, &dir);
    }

    /// A switch that fails leaves the mode noted before it: you were told it didn't go through.
    #[test]
    fn a_switch_that_fails_is_not_kept() {
        let account = "test-mode-refused";
        let (dir, key) = switched(account);
        assert!(switch_mode(&test_account(account, "claude"), &key, "nonesuch", None).is_err());
        assert_eq!(noted(&key).as_deref(), Some("plan"));
        cleanup_session(account, &key, &dir);
    }

    /// One its agent no longer offers holds the session up only where it would skip your prompts.
    #[test]
    fn a_mode_not_offered_any_more_holds_nothing_up_but_bypass() {
        let account = "test-mode-gone";
        let start = |resumed: &str| {
            let (dir, key, _ag) = hosted(account, &adapter(true, &picks_up_in(resumed)));
            state().modes.insert(key.clone(), Picked { mode: "gone".into(), at: now_ms() });
            say(account, &key, "go on");
            (dir, ends(&key).error, key)
        };
        let (dir, error, key) = start("default");
        assert_eq!((error, asked(&dir)), (None, ["prompt go on", "resume", "prompt go on"].map(String::from).to_vec()));
        cleanup_session(account, &key, &dir);
        let (dir, error, key) = start("bypassPermissions");
        assert!(error.is_some_and(|e| e.contains("(gone)") && e.contains("without asking")));
        assert_eq!(asked(&dir), ["prompt go on", "resume"]);
        cleanup_session(account, &key, &dir);
    }
}
