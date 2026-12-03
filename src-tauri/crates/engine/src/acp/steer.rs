//! A message put into the turn a session Codealong runs is taking, where its agent takes that:
//! `_session/steering {sessionId, prompt, _meta}` (`claude-agent-acp` 0.114.0 and `codex-acp`
//! 1.13.1), advertised in `initialize`'s answer as `_meta.steering.supported`, which answers
//! `injected`, `promptRequired` when the turn had already settled (opt-in via
//! `_meta.steering.idleBehavior`), `startedNewTurn`, or `failed`. Used by Send now from the
//! reply box (`send.rs`), Send now on a queued hosted prompt (`steer_queued`), and answers to
//! questions asked aside (`actions/aside.rs`).

use std::path::Path;

use std::sync::atomic::Ordering;

use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};

use super::remember::{lock_turn_sync, note_queue_locked};
use super::{check_not_handing_over, note_queue, notify, prompt_blocks_in, queue, retire_if_stale, send_as, state, Agent, Change, Hosted, HANDING_OVER, REQUEST_TIMEOUT};
use crate::config::AccountCfg;

enum SteerOutcome {
    Injected,
    StartedNewTurn,
    PromptRequired,
    Failed,
}

fn can_steer_hosted(h: &Hosted, ag: Option<&Agent>) -> bool {
    h.running
        && h.loaded
        && !h.deleting
        && !h.adopting
        && h.cancelling == 0
        && h.permissions.is_empty()
        && ag.is_some_and(|a| !a.client.is_closed() && a.can("steer"))
}

/// Whether the hosted session `key` is in a running turn whose ACP adapter supports
/// `_session/steering` (`_meta.steering.supported`).
pub fn can_steer(key: &str) -> bool {
    let st = state();
    st.sessions.get(key).is_some_and(|h| can_steer_hosted(h, st.agents.get(&h.account).map(AsRef::as_ref)))
}

fn send_steer(ag: &Agent, id: &str, text: &str) -> Result<SteerOutcome> {
    let prompt = prompt_blocks_in(text, ag.can("image"), &crate::attachments::images_dir(), &crate::attachments::files_dir());
    let answer = ag.request(
        "_session/steering",
        json!({
            "sessionId": id,
            "prompt": prompt,
            "_meta": { "steering": { "idleBehavior": "promptRequired" } }
        }),
        Some(REQUEST_TIMEOUT),
    )?;
    Ok(match answer.get("outcome").and_then(Value::as_str) {
        Some("injected") => SteerOutcome::Injected,
        Some("startedNewTurn") => SteerOutcome::StartedNewTurn,
        Some("promptRequired") => SteerOutcome::PromptRequired,
        _ => SteerOutcome::Failed,
    })
}

/// Puts `text` into the turn the session `key` is taking, and says how that went; None when it
/// isn't taking one, its agent doesn't take that, or the agent couldn't, for the caller to send
/// it as its next prompt instead. A turn started with it (`startedNewTurn`) is one its agent
/// took by itself, which its record shows running (acp.rs `overlay`).
pub fn steer(key: &str, text: &str) -> Result<Option<String>> {
    check_not_handing_over()?;
    let (ag, id) = {
        let mut st = state();
        let Some(account) = st.sessions.get(key).map(|h| h.account.clone()) else { return Ok(None) };
        let ag = st.agents.get(&account).cloned();
        let Some(h) = st.sessions.get_mut(key) else { return Ok(None) };
        if !can_steer_hosted(h, ag.as_deref()) {
            return Ok(None);
        }
        h.close_after_turn = false;
        (ag.unwrap(), h.id.clone())
    };
    let account = ag.account.clone();
    let res = send_steer(&ag, &id, text);
    drop(ag);
    retire_if_stale(&account);
    Ok(match res? {
        SteerOutcome::Injected => Some("Sent into the turn it's taking.".into()),
        SteerOutcome::StartedNewTurn => Some("Sent: its turn had just ended, so it starts another with it.".into()),
        SteerOutcome::PromptRequired | SteerOutcome::Failed => None,
    })
}

/// Sends a message Codealong holds in `Hosted::queue` (`id`) into the running turn now via
/// `_session/steering`, leaving any other queued messages waiting in order. If the turn settled
/// just before steering arrived (`promptRequired`), starts a normal turn or puts it at the front
/// of the queue for the settling turn to pick up next; if steering fails, restores the message.
pub fn steer_queued(a: &AccountCfg, key: &str, id: &str, fallback: Option<&Path>) -> Result<String> {
    check_not_handing_over()?;
    let (ag, session_id, pos, msg, turn) = {
        let _sync = lock_turn_sync();
        let mut st = state();
        if HANDING_OVER.load(Ordering::SeqCst) {
            bail!("Codealong is updating its server.");
        }
        let account = st.sessions.get(key).ok_or_else(|| anyhow!("Codealong doesn't run that session."))?.account.clone();
        let ag = st.agents.get(&account).cloned();
        let h = st.sessions.get_mut(key).ok_or_else(|| anyhow!("Codealong doesn't run that session."))?;
        if h.deleting {
            bail!("It's being archived.");
        }
        let Some(pos) = h.queue.iter().position(|m| m.id == id) else {
            bail!("Codealong doesn't hold that message any more: its turn has already started.");
        };
        if !h.running {
            bail!("Its turn has already ended, so it takes what's held next.");
        }
        if !h.loaded || h.adopting {
            bail!("It's still being picked up in Codealong: try again in a moment.");
        }
        if h.cancelling > 0 {
            bail!("Its turn is already stopping.");
        }
        if !h.permissions.is_empty() {
            bail!("It's waiting on you: answer it first.");
        }
        let Some(ag) = ag.filter(|ag| !ag.client.is_closed() && ag.can("steer")) else {
            bail!("This agent doesn't take messages into a running turn.");
        };
        let msg = h.queue.remove(pos);
        h.queue_gen = h.queue_gen.wrapping_add(1);
        h.close_after_turn = false;
        (ag, h.id.clone(), pos, msg, h.turn.clone())
    };
    let restore = |msg: queue::HeldPrompt, at_pos: usize| {
        let sync = lock_turn_sync();
        {
            let mut st = state();
            if let Some(h) = st.sessions.get_mut(key) {
                if h.running {
                    h.queue.insert(at_pos.min(h.queue.len()), msg);
                    h.queue_gen = h.queue_gen.wrapping_add(1);
                } else if queue::is_user(&msg) {
                    h.returned.push(msg.into_wire());
                }
            }
        }
        note_queue_locked(&sync, key);
        drop(sync);
        notify(Change::Board);
    };
    let account = ag.account.clone();
    let steered = send_steer(&ag, &session_id, &msg.text);
    drop(ag);
    retire_if_stale(&account);
    match steered {
        Ok(SteerOutcome::Injected) => {
            note_queue(key);
            notify(Change::Board);
            Ok("Sent into the turn it's taking.".into())
        }
        Ok(SteerOutcome::StartedNewTurn) => {
            note_queue(key);
            notify(Change::Board);
            Ok("Sent: its turn had just ended, so it starts another with it.".into())
        }
        Ok(SteerOutcome::PromptRequired) => {
            enum Next {
                SendNow,
                QueuedFront,
                OtherTurnStarted,
            }
            let next = {
                let sync = lock_turn_sync();
                let next = {
                    let mut st = state();
                    let Some(h) = st.sessions.get_mut(key) else {
                        bail!("Codealong doesn't run that session.");
                    };
                    if !h.running {
                        Next::SendNow
                    } else {
                        let same_turn = match (&turn, &h.turn) {
                            (Some(a), Some(b)) => a.is(b),
                            (None, None) => true,
                            _ => false,
                        };
                        if same_turn {
                            h.queue.insert(0, msg.clone());
                            h.queue_gen = h.queue_gen.wrapping_add(1);
                            Next::QueuedFront
                        } else {
                            h.queue.insert(pos.min(h.queue.len()), msg.clone());
                            h.queue_gen = h.queue_gen.wrapping_add(1);
                            Next::OtherTurnStarted
                        }
                    }
                };
                note_queue_locked(&sync, key);
                next
            };
            notify(Change::Board);
            match next {
                Next::SendNow => {
                    send_as(a, key, &msg.text, fallback, msg.author)?;
                    Ok("Sent: its turn had just ended, so it starts another with it.".into())
                }
                Next::QueuedFront => Ok("Sent: its turn had just ended, so it goes next.".into()),
                Next::OtherTurnStarted => bail!("Its turn ended and another started; it's still queued."),
            }
        }
        Ok(SteerOutcome::Failed) => {
            restore(msg, pos);
            bail!("The agent didn't take it into the turn.");
        }
        Err(e) => {
            restore(msg, pos);
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::super::{begin, key_of, queue, state, Hosted, STEERS};
    use super::*;
    use crate::model::Harness;
    use crate::{rpc, store};

    fn fake_agent(account: &str, caps: Value, script: &str) -> Arc<Agent> {
        let mut cmd = std::process::Command::new(crate::procs::posix_tool("sh"));
        cmd.args(["-c", script]);
        let log = std::fs::File::create(store::test_dir(&format!("acp-steer-log-{account}")).join("log")).unwrap();
        let client = rpc::Client::spawn(cmd, rpc::Stderr::Log(log), rpc::Wire::JsonRpc2, |_, _| {}).unwrap();
        Arc::new(Agent { account: account.into(), who: None, packages: None, told: Some(super::super::client_capabilities()), client, caps: Mutex::new(caps) })
    }

    fn account(name: &str, harness: &str) -> AccountCfg {
        serde_json::from_value(json!({ "name": name, "harness": harness, "home": "/h" })).unwrap()
    }

    fn steer_script(outcome: &str) -> String {
        format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"_session/steering"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"outcome\":\"{outcome}\"}}}}";; *'"method":"session/prompt"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#
        )
    }

    fn heard(dir: &Path) -> Vec<String> {
        std::fs::read_to_string(dir.join("heard")).unwrap_or_default().lines().map(String::from).collect()
    }

    fn setup(account_name: &str, harness: Harness, script: &str, caps: Value) -> (std::path::PathBuf, String) {
        let dir = store::test_dir(account_name);
        let key = key_of(harness, account_name, "s1");
        let ag = fake_agent(account_name, caps, script);
        state().agents.insert(account_name.into(), ag);
        state().sessions.insert(key.clone(), Hosted { account: account_name.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, running: true, ..Default::default() });
        (dir, key)
    }

    fn setup_logged(account_name: &str, harness: Harness, outcome: &str, caps: Value) -> (std::path::PathBuf, String) {
        let dir = store::test_dir(account_name);
        let log = dir.join("heard");
        let script = steer_script(outcome).replace("\"$1\"", &format!("'{}'", log.display()));
        let key = key_of(harness, account_name, "s1");
        let ag = fake_agent(account_name, caps, &script);
        state().agents.insert(account_name.into(), ag);
        state().sessions.insert(key.clone(), Hosted { account: account_name.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, running: true, ..Default::default() });
        (dir, key)
    }

    fn cleanup(account_name: &str, key: &str, dir: &Path) {
        state().sessions.remove(key);
        state().agents.remove(account_name);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn can_steer_checks_running_loaded_and_adapter_capability() {
        let acct = "test-can-steer";
        let (dir, key) = setup(acct, Harness::Claude, "while IFS= read -r _; do :; done", json!({ STEERS: true }));
        assert!(can_steer(&key));
        state().sessions.get_mut(&key).unwrap().running = false;
        assert!(!can_steer(&key));
        state().sessions.get_mut(&key).unwrap().running = true;
        state().sessions.get_mut(&key).unwrap().adopting = true;
        assert!(!can_steer(&key));
        state().sessions.get_mut(&key).unwrap().adopting = false;
        *state().agents[acct].caps.lock().unwrap() = json!({});
        assert!(!can_steer(&key));
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn steer_queued_pops_chosen_message_and_keeps_others_queued() {
        let acct = "test-steer-queued-injected";
        let (dir, key) = setup_logged(acct, Harness::Claude, "injected", json!({ STEERS: true }));
        let (q1, q2) = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            (queue::enqueue(h, "first queued".into(), Some(queue::QueueAuthor::User)), queue::enqueue(h, "second queued".into(), Some(queue::QueueAuthor::User)))
        };
        let said = steer_queued(&account(acct, "claude"), &key, &q2.id, None).unwrap();
        assert_eq!(said, "Sent into the turn it's taking.");
        let remaining: Vec<String> = state().sessions[&key].queue.iter().map(|m| m.text.clone()).collect();
        assert_eq!(remaining, vec!["first queued".to_string()]);
        let lines = heard(&dir);
        assert_eq!(lines.len(), 1);
        assert!(lines[0].contains(r#""method":"_session/steering""#), "{}", lines[0]);
        assert!(lines[0].contains(r#""text":"second queued""#), "{}", lines[0]);
        assert!(lines[0].contains(r#""idleBehavior":"promptRequired""#), "{}", lines[0]);
        // Unknown id fails cleanly without disturbing q1.
        assert!(steer_queued(&account(acct, "claude"), &key, &q2.id, None).is_err());
        assert_eq!(state().sessions[&key].queue.len(), 1);
        assert_eq!(state().sessions[&key].queue[0].id, q1.id);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn steer_queued_restores_message_when_adapter_rejects_or_fails() {
        let acct = "test-steer-queued-failed";
        let (dir, key) = setup_logged(acct, Harness::Claude, "failed", json!({ STEERS: true }));
        let (q1, q2) = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            (queue::enqueue(h, "first".into(), Some(queue::QueueAuthor::User)), queue::enqueue(h, "second".into(), Some(queue::QueueAuthor::User)))
        };
        let err = steer_queued(&account(acct, "claude"), &key, &q1.id, None).unwrap_err().to_string();
        assert!(err.contains("didn't take it"), "{err}");
        let ids: Vec<String> = state().sessions[&key].queue.iter().map(|m| m.id.clone()).collect();
        assert_eq!(ids, vec![q1.id, q2.id]);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn steer_queued_handles_prompt_required_for_same_turn_and_new_turn() {
        let acct = "test-steer-queued-prompt-required";
        let (dir, key) = setup_logged(acct, Harness::Claude, "promptRequired", json!({ STEERS: true }));
        let (q1, q2) = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            let _ = begin(h);
            (queue::enqueue(h, "first".into(), Some(queue::QueueAuthor::User)), queue::enqueue(h, "second".into(), Some(queue::QueueAuthor::User)))
        };
        // Same turn still settling: q2 moves to index 0 so the settling turn runs it next.
        let said = steer_queued(&account(acct, "claude"), &key, &q2.id, None).unwrap();
        assert!(said.contains("goes next"), "{said}");
        let ids: Vec<String> = state().sessions[&key].queue.iter().map(|m| m.id.clone()).collect();
        assert_eq!(ids, vec![q2.id.clone(), q1.id.clone()]);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn steer_sends_image_blocks_when_agent_supports_images() {
        let acct = "test-steer-image";
        let (dir, key) = setup_logged(acct, Harness::Claude, "injected", json!({ STEERS: true, "promptCapabilities": { "image": true } }));
        let png: &[u8] = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00\x00\x01\x00\x00\x00\x01\x08\x06\x00\x00\x00\x1f\x15\xc4\x89";
        let shot = crate::attachments::keep_in(&crate::attachments::images_dir(), &crate::attachments::files_dir(), png, "shot.png").unwrap();
        let text = format!("Look at this\n![image]({})", shot.path);
        let said = steer(&key, &text).unwrap();
        assert_eq!(said.as_deref(), Some("Sent into the turn it's taking."));
        let lines = heard(&dir);
        assert_eq!(lines.len(), 1);
        let sent: Value = serde_json::from_str(&lines[0]).unwrap();
        let blocks = sent.pointer("/params/prompt").and_then(Value::as_array).unwrap();
        assert_eq!(blocks.len(), 2, "{blocks:?}");
        assert_eq!(blocks[0], json!({ "type": "text", "text": "Look at this" }));
        assert_eq!(blocks[1]["type"], "image");
        assert_eq!(blocks[1]["mimeType"], "image/png");
        if let Some(rel) = shot.path.strip_prefix("images/") {
            let _ = std::fs::remove_file(crate::attachments::images_dir().join(rel));
        }
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn harness_steerable_tracks_hosted_acp_capability_even_when_waiting_on_background_agent() {
        let acct = "test-hosted-steerable";
        let (dir, key) = setup(acct, Harness::Claude, "while IFS= read -r _; do :; done", json!({ STEERS: true }));
        let cfg = account(acct, "claude");
        let mut s = crate::fixtures::session(&key);
        s.hosted = true;
        s.live = true;
        s.status = crate::model::Status::Working;
        assert!(crate::harness::steerable(&s, Some(&cfg)));
        // A hosted Claude turn held open waiting on a background subagent is still steerable.
        s.agents = vec!["Study Codealong's model and effort picker".into()];
        assert!(s.left_running());
        assert!(crate::harness::steerable(&s, Some(&cfg)));
        // An adapter without `_meta.steering.supported` is not steerable.
        *state().agents[acct].caps.lock().unwrap() = json!({});
        assert!(!crate::harness::steerable(&s, Some(&cfg)));
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn send_with_now_steers_hosted_session_instead_of_queuing() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-send-now-hosted";
        let (dir, key) = setup_logged(acct, Harness::Claude, "injected", json!({ STEERS: true }));
        let a = account(acct, "claude");
        let cfg = crate::config::Config { accounts: vec![a], ..Default::default() };
        let mut s = crate::fixtures::session(&key);
        s.harness = Harness::Claude;
        s.account = acct.into();
        s.hosted = true;
        s.live = true;
        s.status = crate::model::Status::Working;
        let lane = crate::fixtures::lane("/work/r", vec![s]);
        let board = crate::model::Board { lanes: vec![lane], ..Default::default() };

        let steered = crate::send::send(&board, &cfg, &key, "steer me now", crate::send::Sender::You, true).unwrap();
        assert_eq!(steered.message, "Sent into the turn it's taking.");
        assert_eq!(steered.queued, None);
        assert!(state().sessions[&key].queue.is_empty());

        let queued = crate::send::send(&board, &cfg, &key, "wait for turn end", crate::send::Sender::You, false).unwrap();
        assert!(queued.queued.is_some());
        assert_eq!(state().sessions[&key].queue.len(), 1);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn steer_queued_advances_queue_gen_so_concurrent_enqueue_never_reinjects_steered_prompt() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-steer-queue-gen";
        let (dir, key) = setup_logged(acct, Harness::Claude, "injected", json!({ STEERS: true }));
        let a = account(acct, "claude");
        let qa = {
            let mut st = state();
            queue::enqueue(st.sessions.get_mut(&key).unwrap(), "Prompt A".into(), Some(queue::QueueAuthor::User))
        };
        // Concurrent enqueue snapshots `[A]` before Send now runs.
        let (_, gen_before, _, _, _) = {
            let st = state();
            queue::prepare_enqueue(&st, &key, "Prompt B".into(), Some(queue::QueueAuthor::User), false).unwrap()
        };

        let said = steer_queued(&a, &key, &qa.id, None).unwrap();
        assert_eq!(said, "Sent into the turn it's taking.");
        {
            let st = state();
            let h = &st.sessions[&key];
            assert!(h.queue.is_empty());
            assert_ne!(h.queue_gen, gen_before, "steer_queued must advance queue_gen so stale enqueue cannot re-insert A");
        }
        // Only one steering RPC carrying Prompt A reached the adapter.
        let lines = heard(&dir);
        assert_eq!(lines.len(), 1);
        assert!(lines[0].contains("Prompt A"));
        cleanup(acct, &key, &dir);
    }
}
