//! Releasing a hosted session from Codealong's ACP adapter so it can go on somewhere else (a
//! terminal, a background job or its harness's app: `start::switch_place`).
//!
//! When the session is loaded in an adapter that advertises `sessionCapabilities.close`
//! (`claude-agent-acp`, `agy acp`), `session/close` tears down its in-process query and subprocess
//! while leaving the harness's on-disk transcript intact. The session is then dropped from
//! Codealong's in-memory hosted map and `hosted.json` so `acp::overlay` stops marking it hosted,
//! and the caller resumes the same session ID in the new place.

use std::path::Path;

use anyhow::{bail, Result};
use serde_json::json;

use super::{alive, check_not_handing_over, notify, remembered_path, set, state, Change, Hosted, Remembered, State, REQUEST_TIMEOUT, WHAT};
use crate::model::Harness;
use crate::store;

/// Checks whether `h` can be released from Codealong right now: not being archived, not mid-turn
/// or waiting on a permission/form, and not held by an adapter that keeps its on-disk lock after
/// `session/close` (Codex's `codex-acp`).
fn check_releasable(st: &State, h: &Hosted, harness: Harness) -> Result<()> {
    if h.deleting {
        bail!("It's being archived.");
    }
    if h.running || !h.permissions.is_empty() {
        bail!("It's taking a turn in Codealong: stop it first.");
    }
    if h.held && alive(st, &h.account) && crate::harness::adapter(harness).acp_holds_lock_after_close() {
        bail!("{}'s Codealong agent holds this session's lock while it runs, so another terminal or its app can't write to it.", harness.word());
    }
    Ok(())
}

/// Checks whether session `key` can be released from Codealong right now without modifying state.
/// Returns `Ok(())` when the session isn't hosted here.
pub fn can_release(key: &str, harness: Harness) -> Result<()> {
    check_not_handing_over()?;
    let st = state();
    let Some(h) = st.sessions.get(key) else { return Ok(()) };
    check_releasable(&st, h, harness)
}

/// Closes session `key` in its ACP adapter (where loaded and supported), drops it from Codealong's
/// hosted map, and removes it from `hosted.json`. Returns whether the session was hosted here.
pub fn release(key: &str, harness: Harness) -> Result<bool> {
    check_not_handing_over()?;
    let (ag, account, id, remembered) = {
        let mut guard = state();
        let st = &mut *guard;
        let Some(h) = st.sessions.get(key) else { return Ok(false) };
        check_releasable(st, h, harness)?;
        let account = h.account.clone();
        let id = h.id.clone();
        let remembered = h.remembered;
        // Gate on `h.held` (as `delete_held` does), not `h.loaded`: a failed `session/close` or
        // `delete_held` clears `loaded` while keeping `held = true`, so a retry still closes the
        // session in the adapter instead of dropping it locally while the adapter holds it.
        let close = if h.held { st.agents.get(&account).filter(|a| !a.client.is_closed() && a.can("close")).cloned() } else { None };
        if close.is_some() {
            // Taken out of the process under the same lock a send or delete takes, so nothing
            // races into the session while `session/close` is in flight.
            if let Some(h) = st.sessions.get_mut(key) {
                h.loaded = false;
                h.deleting = true;
            }
        } else {
            st.sessions.remove(key);
        }
        (close, account, id, remembered)
    };

    if let Some(ag) = ag {
        let closed = ag.request("session/close", json!({ "sessionId": id }), Some(REQUEST_TIMEOUT));
        // A session already evicted by the adapter, or an adapter that exited meanwhile, is closed.
        let already_gone = match &closed {
            Ok(_) => true,
            Err(_) if ag.client.is_closed() => true,
            Err(e) => e.to_string().to_ascii_lowercase().contains("session not found"),
        };
        if !already_gone {
            set(key, |h| h.deleting = false);
            notify(Change::Board);
            closed?;
        }
        state().sessions.remove(key);
    }

    if remembered {
        unremember(harness, &account, &id);
    }
    notify(Change::Board);
    Ok(true)
}

fn unremember(harness: Harness, account: &str, id: &str) {
    let path = remembered_path();
    let _ = store::noted(&path, unremember_in(&path, harness, account, id));
}

/// Removes a session from `hosted.json`, under the file's lock, leaving every other entry intact.
/// An unreadable file is an error and is never overwritten.
fn unremember_in(path: &Path, harness: Harness, account: &str, id: &str) -> Result<()> {
    if !path.exists() {
        return Ok(());
    }
    store::change(path, WHAT, |all: &mut Vec<Remembered>| {
        let before = all.len();
        all.retain(|x| !(x.harness == harness && x.account == account && x.id == id));
        all.len() != before
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::acp::{remember_in, Agent, Permission};
    use crate::rpc;
    use std::sync::{Arc, Mutex};

    fn fake_agent(account: &str, caps: serde_json::Value, script: &str) -> Arc<Agent> {
        let mut cmd = std::process::Command::new(crate::procs::posix_tool("sh"));
        cmd.args(["-c", script]);
        // A folder each: `test_dir` empties its folder, under another test writing its log there.
        let log = std::fs::File::create(store::test_dir(&format!("acp-release-log-{account}")).join("log")).unwrap();
        let client = rpc::Client::spawn(cmd, rpc::Stderr::Log(log), rpc::Wire::JsonRpc2, |_, _| {}).unwrap();
        Arc::new(Agent { account: account.into(), who: None, packages: None, client, caps: Mutex::new(caps) })
    }

    #[test]
    fn unremember_removes_only_matching_entry_and_leaves_unreadable_files_alone() {
        let dir = store::test_dir("acp-unremember");
        let path = dir.join("hosted.json");
        let a = Remembered { harness: Harness::Claude, account: "claude".into(), id: "s1".into(), cwd: "/w".into(), turn: None };
        let b = Remembered { harness: Harness::Claude, account: "claude".into(), id: "s2".into(), cwd: "/w".into(), turn: None };
        remember_in(&path, a.clone()).unwrap();
        remember_in(&path, b.clone()).unwrap();

        unremember_in(&path, Harness::Claude, "claude", "s1").unwrap();
        let left: Vec<Remembered> = store::read_or_default(&path);
        assert_eq!(left, vec![b]);

        // Unreadable file is refused and kept intact.
        let bad = dir.join("bad.json");
        std::fs::write(&bad, "{not json").unwrap();
        assert!(unremember_in(&bad, Harness::Claude, "claude", "s1").is_err());
        assert_eq!(std::fs::read_to_string(&bad).unwrap(), "{not json");
    }

    #[test]
    fn release_drops_unloaded_hosted_session_and_refuses_busy_ones() {
        let key_idle = "claude:test-rel-acct:idle-1";
        let key_run = "claude:test-rel-acct:run-1";
        let key_perm = "claude:test-rel-acct:perm-1";
        let key_del = "claude:test-rel-acct:del-1";

        {
            let mut st = state();
            st.sessions.insert(key_idle.into(), Hosted { account: "test-rel-acct".into(), id: "idle-1".into(), cwd: "/w".into(), ..Default::default() });
            st.sessions.insert(key_run.into(), Hosted { account: "test-rel-acct".into(), id: "run-1".into(), cwd: "/w".into(), running: true, ..Default::default() });
            st.sessions.insert(
                key_perm.into(),
                Hosted {
                    account: "test-rel-acct".into(),
                    id: "perm-1".into(),
                    cwd: "/w".into(),
                    permissions: vec![Permission { rpc: json!(1), tool_call: "t1".into(), label: "Bash".into(), input: None, options: vec![], plan: false, answering: false, asked_at: 1, form: None }],
                    ..Default::default()
                },
            );
            st.sessions.insert(key_del.into(), Hosted { account: "test-rel-acct".into(), id: "del-1".into(), cwd: "/w".into(), deleting: true, ..Default::default() });
        }

        assert!(release(key_idle, Harness::Claude).unwrap());
        assert!(!state().sessions.contains_key(key_idle));
        assert!(!release(key_idle, Harness::Claude).unwrap(), "releasing a non-hosted key is a no-op");

        assert!(can_release(key_run, Harness::Claude).unwrap_err().to_string().contains("taking a turn"));
        assert!(release(key_run, Harness::Claude).unwrap_err().to_string().contains("taking a turn"));
        assert!(can_release(key_perm, Harness::Claude).unwrap_err().to_string().contains("taking a turn"));
        assert!(can_release(key_del, Harness::Claude).unwrap_err().to_string().contains("archived"));

        let mut st = state();
        st.sessions.remove(key_run);
        st.sessions.remove(key_perm);
        st.sessions.remove(key_del);
    }

    #[test]
    fn release_calls_session_close_on_loaded_claude_adapter() {
        let acct = "test-rel-close-claude";
        let key = "claude:test-rel-close-claude:c1";
        let ag = fake_agent(
            acct,
            json!({ "sessionCapabilities": { "close": {} } }),
            // Reads one JSON-RPC request line and replies with an empty result matching its id.
            r#"read line; id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p'); printf '{"jsonrpc":"2.0","id":%s,"result":{}}\n' "$id"; sleep 5"#,
        );
        {
            let mut st = state();
            st.agents.insert(acct.into(), ag.clone());
            st.sessions.insert(key.into(), Hosted { account: acct.into(), id: "c1".into(), cwd: "/w".into(), loaded: true, held: true, ..Default::default() });
        }

        assert!(release(key, Harness::Claude).unwrap());
        assert!(!state().sessions.contains_key(key));

        state().agents.remove(acct);
        drop(ag);
    }

    #[test]
    fn release_retries_session_close_after_transient_failure() {
        let acct = "test-rel-retry-claude";
        let key = "claude:test-rel-retry-claude:r1";
        let log_dir = store::test_dir("acp-release-retry");
        let calls = log_dir.join("calls.log");
        let script = format!(
            r#"n=0; while read line; do n=$((n+1)); printf '%s\n' "$line" >> '{}'; id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p'); if [ "$n" -eq 1 ]; then printf '{{"jsonrpc":"2.0","id":%s,"error":{{"code":-32000,"message":"temporary busy"}}}}\n' "$id"; else printf '{{"jsonrpc":"2.0","id":%s,"result":{{}}}}\n' "$id"; fi; done"#,
            calls.display()
        );
        let ag = fake_agent(acct, json!({ "sessionCapabilities": { "close": {} } }), &script);
        {
            let mut st = state();
            st.agents.insert(acct.into(), ag.clone());
            st.sessions.insert(key.into(), Hosted { account: acct.into(), id: "r1".into(), cwd: "/w".into(), loaded: true, held: true, ..Default::default() });
        }

        // First attempt fails: session stays in map with held = true and deleting = false.
        let err = release(key, Harness::Claude).unwrap_err().to_string();
        assert!(err.contains("temporary busy"), "{err}");
        {
            let st = state();
            let h = st.sessions.get(key).expect("session stays hosted after failed close");
            assert!(h.held);
            assert!(!h.deleting);
        }

        // Second attempt must still send `session/close` and succeed.
        assert!(release(key, Harness::Claude).unwrap());
        assert!(!state().sessions.contains_key(key));
        let sent = std::fs::read_to_string(&calls).unwrap();
        assert_eq!(sent.lines().filter(|l| l.contains("\"session/close\"")).count(), 2, "{sent}");

        state().agents.remove(acct);
        drop(ag);
    }

    #[test]
    fn release_refuses_loaded_codex_session_while_allowing_unloaded_one() {
        let acct = "test-rel-codex";
        let held_key = "codex:test-rel-codex:t-held";
        let unloaded_key = "codex:test-rel-codex:t-unloaded";
        let ag = fake_agent(acct, json!({ "sessionCapabilities": { "close": {} } }), "sleep 5");
        {
            let mut st = state();
            st.agents.insert(acct.into(), ag.clone());
            st.sessions.insert(held_key.into(), Hosted { account: acct.into(), id: "t-held".into(), cwd: "/w".into(), loaded: true, held: true, ..Default::default() });
            st.sessions.insert(unloaded_key.into(), Hosted { account: acct.into(), id: "t-unloaded".into(), cwd: "/w".into(), loaded: false, held: false, ..Default::default() });
        }

        let err = can_release(held_key, Harness::Codex).unwrap_err().to_string();
        assert!(err.contains("lock"), "{err}");
        assert!(release(held_key, Harness::Codex).is_err());
        assert!(state().sessions.contains_key(held_key), "held Codex session stays hosted");

        // Unloaded Codex session (not picked up in this adapter process) releases cleanly.
        assert!(can_release(unloaded_key, Harness::Codex).is_ok());
        assert!(release(unloaded_key, Harness::Codex).unwrap());
        assert!(!state().sessions.contains_key(unloaded_key));

        let mut st = state();
        st.sessions.remove(held_key);
        st.agents.remove(acct);
        drop(st);
        drop(ag);
    }
}
