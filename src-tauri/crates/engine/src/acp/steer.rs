//! A message put into the turn a session Codealong runs is taking, where its agent takes that:
//! `_session/steering {sessionId, prompt, _meta}` (`claude-agent-acp` 0.114.0 and `codex-acp`
//! 1.13.1), advertised in `initialize`'s answer as `_meta.steering.supported`, which answers
//! `injected`, `promptRequired` when the turn had already settled (opt-in via
//! `_meta.steering.idleBehavior`), `startedNewTurn`, or `failed`.
//!
//! Hosted Send now (`can_steer`, `steer_now`, `steer_queued`) requires an adapter that honors
//! `_meta.steering.idleBehavior = "promptRequired"` (`steer_prompt_required`, currently
//! `claude-agent-acp`), because `codex-acp` 1.13.1 drops `_meta` and starts an untracked detached
//! turn if the active turn ended before injection. `steer` remains available for Codex async-aside
//! answers (`actions/aside.rs`).

use std::path::Path;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};

use super::queue::HeldPrompt;
use super::remember::{lock_turn_sync, note_queue_locked, try_note_queue};
use super::{check_not_handing_over, mark_autonomous, note_queue, notify, prompt_blocks_in, queue, retire_if_stale, send_as, set, state, Agent, Change, Claim, Hosted, HANDING_OVER, REQUEST_TIMEOUT};
use crate::config::AccountCfg;
use crate::rpc;

/// In-flight steered prompt owned by `steer_queued` on `Hosted::steering`.
/// While `!written`, `hosted.json` persistence (`queue_write_for`) keeps it in the durable queue
/// so a crash or concurrent save never drops it; once the writer-locked predicate commits
/// `written = true` right before bytes reach the adapter pipe, it is excluded from automatic
/// replay on restart.
#[derive(Clone, Debug)]
pub(super) struct SteerClaim {
    pub(super) msg: HeldPrompt,
    pub(super) written: bool,
}

/// Outcome of `steer_queued`: the user-facing status line and whether steering actually
/// interrupted a running step (`true` only on `injected`, so `stops::noted_if` doesn't record a
/// completed stop on `promptRequired`).
#[derive(Debug, PartialEq, Eq)]
pub struct Steered {
    pub message: String,
    pub interrupted: bool,
}

enum SteerOutcome {
    Injected,
    StartedNewTurn,
    PromptRequired,
    Failed,
}

enum SteerWire {
    Outcome(SteerOutcome),
    PreWriteAborted,
    Refused(anyhow::Error),
    Uncertain(anyhow::Error),
}

fn same_turn(orig: &Option<Claim>, cur: &Option<Claim>) -> bool {
    match (orig, cur) {
        (Some(a), Some(b)) => a.is(b),
        (None, None) => true,
        _ => false,
    }
}

fn turn_stopped_or_failed(orig: &Option<Claim>, h: &Hosted) -> bool {
    orig.as_ref().is_some_and(|c| c.is_cancelled() || c.stopped()) || h.cancelling > 0 || h.error.is_some() || h.deleting
}

fn can_steer_hosted(h: &Hosted, ag: Option<&Agent>, require_prompt_required: bool) -> bool {
    h.running
        && h.loaded
        && !h.deleting
        && !h.adopting
        && h.cancelling == 0
        && h.permissions.is_empty()
        && h.steering.is_none()
        && !h.turn.as_ref().is_some_and(Claim::is_cancelled)
        && ag.is_some_and(|a| !a.client.is_closed() && a.can("steer") && (!require_prompt_required || a.can("steer_prompt_required")))
}

/// Whether the hosted session `key` is in a running turn whose ACP adapter supports safe mid-turn
/// steering (`_meta.steering.supported` with `idleBehavior: "promptRequired"`).
pub fn can_steer(key: &str) -> bool {
    let st = state();
    st.sessions.get(key).is_some_and(|h| can_steer_hosted(h, st.agents.get(&h.account).map(AsRef::as_ref), true))
}

fn persist_after_delivery(key: &str) -> Option<String> {
    match try_note_queue(key).or_else(|_| try_note_queue(key)) {
        Ok(()) => None,
        Err(e) => {
            eprintln!("codealong: steered prompt for {key} delivered, but couldn't update hosted.json: {e:#}");
            Some(format!("{e}"))
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn send_steer_guarded(
    ag: &Agent,
    key: &str,
    session_id: &str,
    text: &str,
    orig_turn: &Option<Claim>,
    orig_prompt_id: Option<u64>,
    steer_id: Option<&str>,
    use_prompt_required: bool,
    timeout: Duration,
    images: &Path,
    files: &Path,
) -> SteerWire {
    let prompt = prompt_blocks_in(text, ag.can("image"), images, files);
    let params = if use_prompt_required {
        json!({
            "sessionId": session_id,
            "prompt": prompt,
            "_meta": { "steering": { "idleBehavior": "promptRequired" } }
        })
    } else {
        json!({
            "sessionId": session_id,
            "prompt": prompt,
        })
    };
    let deadline = Instant::now() + timeout;
    let mut predicate_passed = false;
    let started = ag.client.start_request_if("_session/steering", params, Some(deadline), || {
        if HANDING_OVER.load(Ordering::SeqCst) {
            return false;
        }
        if let Some(pid) = orig_prompt_id {
            if !ag.client.pending_ids().contains(&pid) {
                return false;
            }
        }
        let mut st = state();
        let Some(h) = st.sessions.get_mut(key) else { return false };
        let claim_ok = match steer_id {
            Some(id) => h.steering.as_ref().is_some_and(|s| s.msg.id == id && !s.written),
            None => h.steering.is_none(),
        };
        let ok = h.running
            && h.loaded
            && !h.deleting
            && !h.adopting
            && h.cancelling == 0
            && h.permissions.is_empty()
            && same_turn(orig_turn, &h.turn)
            && h.prompt_id == orig_prompt_id
            && !h.turn.as_ref().is_some_and(Claim::is_cancelled)
            && claim_ok;
        if ok {
            h.close_after_turn = false;
            if let Some(s) = h.steering.as_mut() {
                s.written = true;
            }
            predicate_passed = true;
        }
        ok
    });
    let (req_id, rx) = match started {
        None => return SteerWire::PreWriteAborted,
        Some(Ok(pair)) => pair,
        Some(Err(e)) => {
            let err = ag.failure("_session/steering", e);
            return if predicate_passed { SteerWire::Uncertain(err) } else { SteerWire::Refused(err) };
        }
    };
    match ag.client.finish_request(req_id, rx, Some(deadline)) {
        Ok(answer) => SteerWire::Outcome(match answer.get("outcome").and_then(Value::as_str) {
            Some("injected") => SteerOutcome::Injected,
            Some("startedNewTurn") => SteerOutcome::StartedNewTurn,
            Some("promptRequired") => SteerOutcome::PromptRequired,
            _ => SteerOutcome::Failed,
        }),
        Err(rpc::Failure::Refused(v)) => SteerWire::Refused(ag.failure("_session/steering", rpc::Failure::Refused(v))),
        Err(e) => SteerWire::Uncertain(ag.failure("_session/steering", e)),
    }
}

fn steer_direct(key: &str, text: &str, require_prompt_required: bool, timeout: Duration, images: &Path, files: &Path) -> Result<Option<String>> {
    check_not_handing_over()?;
    let (ag, id, orig_turn, orig_prompt_id, use_prompt_required) = {
        let st = state();
        let Some(h) = st.sessions.get(key) else { return Ok(None) };
        let ag = st.agents.get(&h.account).cloned();
        if !can_steer_hosted(h, ag.as_deref(), require_prompt_required) {
            return Ok(None);
        }
        let ag = ag.unwrap();
        let use_pr = ag.can("steer_prompt_required");
        (ag.lease(), h.id.clone(), h.turn.clone(), h.prompt_id, use_pr)
    };
    let account = ag.account.clone();
    let wire = send_steer_guarded(&ag, key, &id, text, &orig_turn, orig_prompt_id, None, use_prompt_required, timeout, images, files);
    if matches!(wire, SteerWire::Outcome(SteerOutcome::StartedNewTurn)) {
        set(key, mark_autonomous);
    }
    drop(ag);
    retire_if_stale(&account);
    match wire {
        SteerWire::Outcome(SteerOutcome::Injected) => Ok(Some("Sent into the turn it's taking.".into())),
        SteerWire::Outcome(SteerOutcome::StartedNewTurn) => Ok(Some("Sent: its turn had just ended, so it starts another with it.".into())),
        SteerWire::Outcome(SteerOutcome::PromptRequired | SteerOutcome::Failed) | SteerWire::PreWriteAborted => Ok(None),
        SteerWire::Refused(e) => Err(e),
        SteerWire::Uncertain(e) => bail!("Couldn't confirm Send now ({e:#}): it may have already reached the agent."),
    }
}

/// Puts `text` into the turn the session `key` is taking, and says how that went; None when it
/// isn't taking one, its agent doesn't take that, or the agent couldn't, for the caller to send
/// it as its next prompt instead. Used for Codex aside answers (`actions/aside.rs`), which accept
/// `startedNewTurn` too.
pub fn steer(key: &str, text: &str) -> Result<Option<String>> {
    steer_direct(key, text, false, REQUEST_TIMEOUT, &crate::attachments::images_dir(), &crate::attachments::files_dir())
}

/// Puts `text` into the turn a hosted session is taking (Send now from the reply box, `send.rs`),
/// only when its ACP adapter honors `idleBehavior: "promptRequired"` so it cannot start an
/// untracked detached turn over queued follow-ups.
pub fn steer_now(key: &str, text: &str) -> Result<Option<String>> {
    steer_direct(key, text, true, REQUEST_TIMEOUT, &crate::attachments::images_dir(), &crate::attachments::files_dir())
}

/// Sends a message Codealong holds in `Hosted::queue` (`id`) into the running turn now via
/// `_session/steering`, leaving any other queued messages waiting in order.
pub fn steer_queued(a: &AccountCfg, key: &str, id: &str, fallback: Option<&Path>) -> Result<Steered> {
    steer_queued_with(a, key, id, fallback, REQUEST_TIMEOUT, &crate::attachments::images_dir(), &crate::attachments::files_dir())
}

fn steer_queued_with(a: &AccountCfg, key: &str, id: &str, fallback: Option<&Path>, timeout: Duration, images: &Path, files: &Path) -> Result<Steered> {
    check_not_handing_over()?;
    let (ag, session_id, msg, after_ids, orig_turn, orig_prompt_id) = {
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
        if h.steering.is_some() {
            bail!("Another message is already being sent now.");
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
        if h.cancelling > 0 || h.turn.as_ref().is_some_and(Claim::is_cancelled) {
            bail!("Its turn is already stopping.");
        }
        if !h.permissions.is_empty() {
            bail!("It's waiting on you: answer it first.");
        }
        let Some(ag) = ag.filter(|ag| !ag.client.is_closed() && ag.can("steer") && ag.can("steer_prompt_required")) else {
            bail!("This agent doesn't take messages into a running turn.");
        };
        let after_ids: Vec<String> = h.queue[pos + 1..].iter().map(|m| m.id.clone()).collect();
        let msg = h.queue.remove(pos);
        h.queue_gen = h.queue_gen.wrapping_add(1);
        h.close_after_turn = false;
        h.steering = Some(SteerClaim { msg: msg.clone(), written: false });
        (ag.lease(), h.id.clone(), msg, after_ids, h.turn.clone(), h.prompt_id)
    };
    let restore_non_delivered = |msg: HeldPrompt, after_ids: &[String], orig_turn: &Option<Claim>| {
        let sync = lock_turn_sync();
        {
            let mut st = state();
            if let Some(h) = st.sessions.get_mut(key) {
                h.steering = None;
                h.queue_gen = h.queue_gen.wrapping_add(1);
                if h.running && !turn_stopped_or_failed(orig_turn, h) {
                    queue::restore_relative(&mut h.queue, msg, after_ids);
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
    let wire = send_steer_guarded(&ag, key, &session_id, &msg.text, &orig_turn, orig_prompt_id, Some(&msg.id), true, timeout, images, files);
    if matches!(wire, SteerWire::Outcome(SteerOutcome::StartedNewTurn)) {
        set(key, mark_autonomous);
    }
    drop(ag);
    retire_if_stale(&account);
    match wire {
        SteerWire::Outcome(SteerOutcome::Injected) => {
            {
                let mut st = state();
                if let Some(h) = st.sessions.get_mut(key) {
                    h.steering = None;
                }
            }
            let warn = persist_after_delivery(key);
            notify(Change::Board);
            let message = match warn {
                Some(w) => format!("Sent into the turn it's taking (couldn't save queue state: {w})."),
                None => "Sent into the turn it's taking.".into(),
            };
            Ok(Steered { message, interrupted: true })
        }
        SteerWire::Outcome(SteerOutcome::StartedNewTurn) => {
            {
                let mut st = state();
                if let Some(h) = st.sessions.get_mut(key) {
                    h.steering = None;
                }
            }
            let _ = persist_after_delivery(key);
            notify(Change::Board);
            Ok(Steered { message: "Sent: its turn had just ended, so it starts another with it.".into(), interrupted: false })
        }
        SteerWire::Outcome(SteerOutcome::PromptRequired) | SteerWire::PreWriteAborted => {
            let prompt_required = matches!(wire, SteerWire::Outcome(SteerOutcome::PromptRequired));
            enum Next {
                Stopped(bool),
                SendNow,
                PriorityNext,
                Restored(&'static str),
            }
            let next = {
                let sync = lock_turn_sync();
                let next = {
                    let mut st = state();
                    let Some(h) = st.sessions.get_mut(key) else {
                        bail!("Codealong doesn't run that session.");
                    };
                    if turn_stopped_or_failed(&orig_turn, h) {
                        h.steering = None;
                        let returned = queue::is_user(&msg);
                        if returned {
                            h.returned.push(msg.clone().into_wire());
                        }
                        Next::Stopped(returned)
                    } else if !h.running {
                        // Keep `h.steering` marked unwritten while `send_as` loads/starts so a crash or
                        // failed resume never drops the prompt.
                        h.steering = Some(SteerClaim { msg: msg.clone(), written: false });
                        Next::SendNow
                    } else if prompt_required && same_turn(&orig_turn, &h.turn) {
                        h.steering = None;
                        h.queue_gen = h.queue_gen.wrapping_add(1);
                        h.priority_next.push(msg.clone());
                        Next::PriorityNext
                    } else {
                        h.steering = None;
                        h.queue_gen = h.queue_gen.wrapping_add(1);
                        queue::restore_relative(&mut h.queue, msg.clone(), &after_ids);
                        let why = if HANDING_OVER.load(Ordering::SeqCst) {
                            "Codealong is updating its server."
                        } else if !h.permissions.is_empty() {
                            "It's waiting on you: answer it first."
                        } else {
                            "Its turn ended and another started; it's still queued."
                        };
                        Next::Restored(why)
                    }
                };
                if !matches!(next, Next::SendNow) {
                    note_queue_locked(&sync, key);
                }
                next
            };
            match next {
                Next::Stopped(returned) => {
                    notify(Change::Board);
                    if returned {
                        bail!("Its turn was stopped; it was put back in the reply box.");
                    }
                    bail!("Its turn was stopped; it wasn't sent.");
                }
                Next::PriorityNext => {
                    notify(Change::Board);
                    Ok(Steered { message: "Sent: its turn had just ended, so it goes next.".into(), interrupted: false })
                }
                Next::Restored(why) => {
                    notify(Change::Board);
                    bail!("{why}");
                }
                Next::SendNow => match send_as(a, key, &msg.text, fallback, msg.author) {
                    Ok(_) => {
                        {
                            let mut st = state();
                            if let Some(h) = st.sessions.get_mut(key) {
                                h.steering = None;
                            }
                        }
                        let _ = persist_after_delivery(key);
                        notify(Change::Board);
                        Ok(Steered { message: "Sent: its turn had just ended, so it starts another with it.".into(), interrupted: false })
                    }
                    Err(e) => {
                        restore_non_delivered(msg, &after_ids, &orig_turn);
                        Err(e)
                    }
                },
            }
        }
        SteerWire::Outcome(SteerOutcome::Failed) => {
            restore_non_delivered(msg, &after_ids, &orig_turn);
            bail!("The agent didn't take it into the turn.");
        }
        SteerWire::Refused(e) => {
            restore_non_delivered(msg, &after_ids, &orig_turn);
            Err(e)
        }
        SteerWire::Uncertain(e) => {
            {
                let mut st = state();
                if let Some(h) = st.sessions.get_mut(key) {
                    h.steering = None;
                }
            }
            note_queue(key);
            notify(Change::Board);
            bail!("Couldn't confirm Send now ({e:#}): it may have already reached the agent, so it wasn't put back in the queue.");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::queue::QueueAuthor;
    use super::super::remember::queue_write_for;
    use super::super::tests::{heard, stand_in};
    use super::super::{begin, cancel, init_caps, key_of, queue, state, Hosted, CLAUDE_AGENT_ACP_NAME, STEERS, STEERS_PROMPT_REQUIRED};
    use super::*;
    use crate::model::Harness;
    use crate::store;

    fn account(name: &str, harness: &str) -> AccountCfg {
        serde_json::from_value(json!({ "name": name, "harness": harness, "home": "/h" })).unwrap()
    }

    fn steer_script(outcome: &str) -> String {
        format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"_session/steering"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"outcome\":\"{outcome}\"}}}}";; *'"method":"session/prompt"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#
        )
    }

    fn claude_steer_caps() -> Value {
        json!({ STEERS: true, STEERS_PROMPT_REQUIRED: true })
    }

    fn setup(account_name: &str, harness: Harness, script: &str, caps: Value) -> (std::path::PathBuf, String) {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let dir = store::test_dir(account_name);
        let key = key_of(harness, account_name, "s1");
        let ag = stand_in(account_name, script, &dir);
        *ag.caps.lock().unwrap() = caps;
        state().sessions.insert(key.clone(), Hosted { account: account_name.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, running: true, ..Default::default() });
        (dir, key)
    }

    fn cleanup(account_name: &str, key: &str, dir: &Path) {
        state().sessions.remove(key);
        state().agents.remove(account_name);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn init_caps_gates_hosted_send_now_on_prompt_required_support() {
        let claude_init = json!({
            "agentInfo": { "name": CLAUDE_AGENT_ACP_NAME, "version": "0.114.0" },
            "_meta": { "steering": { "supported": true } }
        });
        let codex_init = json!({
            "agentInfo": { "name": "@agentclientprotocol/codex-acp", "version": "1.13.1" },
            "_meta": { "steering": { "supported": true } }
        });
        let claude_caps = init_caps(&claude_init);
        let codex_caps = init_caps(&codex_init);
        assert_eq!(claude_caps.get(STEERS), Some(&Value::Bool(true)));
        assert_eq!(claude_caps.get(STEERS_PROMPT_REQUIRED), Some(&Value::Bool(true)));
        assert_eq!(codex_caps.get(STEERS), Some(&Value::Bool(true)));
        assert_eq!(codex_caps.get(STEERS_PROMPT_REQUIRED), None);

        // Codex with a second prompt waiting must not be steerable via hosted Send now (it would
        // ignore idleBehavior and start an untracked detached turn), while aside `steer` still works.
        let acct = "test-codex-gate";
        let (dir, key) = setup(acct, Harness::Codex, &steer_script("startedNewTurn"), codex_caps);
        let (q1, _q2) = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            (queue::enqueue(h, "first".into(), Some(QueueAuthor::User)), queue::enqueue(h, "second".into(), Some(QueueAuthor::User)))
        };
        assert!(!can_steer(&key));
        assert!(steer_queued(&account(acct, "codex"), &key, &q1.id, None).is_err());
        assert_eq!(state().sessions[&key].queue.len(), 2, "both queued prompts stay untouched");
        assert!(heard(&dir).is_empty(), "codex-acp must not receive _session/steering from hosted Send now");
        // Aside `steer()` still works on codex-acp without sending `_meta`.
        assert!(steer(&key, "aside answer").unwrap().is_some());
        assert_eq!(heard(&dir).len(), 1);
        assert!(!heard(&dir)[0].contains("idleBehavior"), "{}", heard(&dir)[0]);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn can_steer_checks_running_loaded_and_adapter_capability() {
        let acct = "test-can-steer";
        let (dir, key) = setup(acct, Harness::Claude, "while IFS= read -r _; do :; done", claude_steer_caps());
        assert!(can_steer(&key));
        state().sessions.get_mut(&key).unwrap().running = false;
        assert!(!can_steer(&key));
        state().sessions.get_mut(&key).unwrap().running = true;
        state().sessions.get_mut(&key).unwrap().adopting = true;
        assert!(!can_steer(&key));
        state().sessions.get_mut(&key).unwrap().adopting = false;
        *state().agents[acct].caps.lock().unwrap() = json!({ STEERS: true });
        assert!(!can_steer(&key));
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn steer_queued_pops_chosen_message_and_keeps_others_queued() {
        let acct = "test-steer-queued-injected";
        let (dir, key) = setup(acct, Harness::Claude, &steer_script("injected"), claude_steer_caps());
        let (q1, q2) = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            (queue::enqueue(h, "first queued".into(), Some(QueueAuthor::User)), queue::enqueue(h, "second queued".into(), Some(QueueAuthor::User)))
        };
        let steered = steer_queued(&account(acct, "claude"), &key, &q2.id, None).unwrap();
        assert_eq!(steered, Steered { message: "Sent into the turn it's taking.".into(), interrupted: true });
        assert!(state().sessions[&key].steering.is_none());
        let remaining: Vec<String> = state().sessions[&key].queue.iter().map(|m| m.text.clone()).collect();
        assert_eq!(remaining, vec!["first queued".to_string()]);
        let lines = heard(&dir);
        assert_eq!(lines.len(), 1);
        assert!(lines[0].contains(r#""method":"_session/steering""#), "{}", lines[0]);
        assert!(lines[0].contains(r#""text":"second queued""#), "{}", lines[0]);
        assert!(lines[0].contains(r#""idleBehavior":"promptRequired""#), "{}", lines[0]);
        assert!(steer_queued(&account(acct, "claude"), &key, &q2.id, None).is_err());
        assert_eq!(state().sessions[&key].queue.len(), 1);
        assert_eq!(state().sessions[&key].queue[0].id, q1.id);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn steer_queued_restores_message_when_adapter_rejects_or_fails() {
        let acct = "test-steer-queued-failed";
        let (dir, key) = setup(acct, Harness::Claude, &steer_script("failed"), claude_steer_caps());
        let (q1, q2) = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            (queue::enqueue(h, "first".into(), Some(QueueAuthor::User)), queue::enqueue(h, "second".into(), Some(QueueAuthor::User)))
        };
        let err = steer_queued(&account(acct, "claude"), &key, &q1.id, None).unwrap_err().to_string();
        assert!(err.contains("didn't take it"), "{err}");
        let ids: Vec<String> = state().sessions[&key].queue.iter().map(|m| m.id.clone()).collect();
        assert_eq!(ids, vec![q1.id, q2.id]);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn steer_queued_prompt_required_claims_priority_next_alone_with_mixed_authors() {
        let acct = "test-steer-priority-mixed";
        let (dir, key) = setup(acct, Harness::Claude, &steer_script("promptRequired"), claude_steer_caps());
        let (_u1, r1, _r2) = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            let _ = begin(h);
            let u1 = queue::enqueue(h, "User follow-up".into(), Some(QueueAuthor::User));
            let r1 = queue::enqueue(h, crate::send::by_codealong("Review 1"), Some(QueueAuthor::Codealong));
            let r2 = queue::enqueue(h, crate::send::by_codealong("Review 2"), Some(QueueAuthor::Codealong));
            (u1, r1, r2)
        };
        // Selecting Codealong review r1 while a user prompt and a second review wait must run r1
        // next and alone, without being bypassed by u1 or batched with r2.
        let steered = steer_queued(&account(acct, "claude"), &key, &r1.id, None).unwrap();
        assert!(!steered.interrupted, "promptRequired did not interrupt a running step");
        assert!(steered.message.contains("goes next"), "{}", steered.message);
        let next = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            queue::take_next(h).unwrap()
        };
        assert_eq!(next, crate::send::by_codealong("Review 1"));
        assert!(!next.contains("Review 2"));
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn steer_queued_prompt_required_restores_relative_order_when_other_turn_started() {
        let acct = "test-steer-relative-restore";
        let dir = store::test_dir(acct);
        let release = dir.join("release");
        let saw = dir.join("saw");
        let script = format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"_session/steering"'*) : > '{}'; while [ ! -f '{}' ]; do sleep 0.02; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"outcome\":\"promptRequired\"}}}}";; esac; done"#,
            saw.display(),
            release.display(),
        );
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let key = key_of(Harness::Claude, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = claude_steer_caps();
        let (a_msg, b_msg, c_msg) = {
            let mut st = state();
            let mut h = Hosted { account: acct.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, running: true, ..Default::default() };
            let _ = begin(&mut h);
            let a = queue::enqueue(&mut h, "A".into(), Some(QueueAuthor::User));
            let b = queue::enqueue(&mut h, "B".into(), Some(QueueAuthor::User));
            let c = queue::enqueue(&mut h, "C".into(), Some(QueueAuthor::User));
            st.sessions.insert(key.clone(), h);
            (a, b, c)
        };
        let key_t = key.clone();
        let b_id = b_msg.id.clone();
        let handle = std::thread::spawn(move || steer_queued(&account(acct, "claude"), &key_t, &b_id, None));
        let deadline = Instant::now() + Duration::from_secs(5);
        while !saw.exists() {
            assert!(Instant::now() < deadline, "steering request was not written");
            std::thread::sleep(Duration::from_millis(20));
        }
        // While steering B is in flight, A drains and starts a new turn, leaving [C] in queue.
        {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            assert_eq!(h.queue.remove(0).id, a_msg.id);
            let _ = begin(h);
        }
        std::fs::write(&release, b"go").unwrap();
        let err = handle.join().unwrap().unwrap_err().to_string();
        assert!(err.contains("another started"), "{err}");
        let ids: Vec<String> = state().sessions[&key].queue.iter().map(|m| m.id.clone()).collect();
        assert_eq!(ids, vec![b_msg.id, c_msg.id], "B must restore ahead of C, not after C");
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn steer_queued_prompt_required_when_idle_starts_new_turn_and_recovers_on_send_failure() {
        let acct = "test-steer-idle-fallback";
        let dir = store::test_dir(acct);
        let release = dir.join("release");
        let saw = dir.join("saw");
        let script = format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"_session/steering"'*) : > '{}'; while [ ! -f '{}' ]; do sleep 0.02; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"outcome\":\"promptRequired\"}}}}";; *'"method":"session/prompt"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            saw.display(),
            release.display(),
        );
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let key = key_of(Harness::Claude, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = claude_steer_caps();
        let q1 = {
            let mut st = state();
            let mut h = Hosted { account: acct.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, running: true, ..Default::default() };
            let _ = begin(&mut h);
            let q = queue::enqueue(&mut h, "Run after idle".into(), Some(QueueAuthor::User));
            st.sessions.insert(key.clone(), h);
            q
        };
        let key_t = key.clone();
        let q1_id = q1.id.clone();
        let handle = std::thread::spawn(move || steer_queued(&account(acct, "claude"), &key_t, &q1_id, None));
        let deadline = Instant::now() + Duration::from_secs(5);
        while !saw.exists() {
            assert!(Instant::now() < deadline, "steering request was not written");
            std::thread::sleep(Duration::from_millis(20));
        }
        // Original turn settles cleanly and goes idle before `promptRequired` arrives.
        {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            h.running = false;
            h.turn = None;
        }
        std::fs::write(&release, b"go").unwrap();
        let steered = handle.join().unwrap().unwrap();
        assert!(!steered.interrupted);
        assert!(steered.message.contains("starts another"), "{}", steered.message);
        let deadline = Instant::now() + Duration::from_secs(5);
        while !heard(&dir).iter().any(|l| l.contains(r#""method":"session/prompt""#)) {
            assert!(Instant::now() < deadline, "fallback session/prompt did not run");
            std::thread::sleep(Duration::from_millis(20));
        }

        // Now verify failed fallback `send_as` (disabled account when unloaded) recovers the prompt
        // into `h.returned` instead of dropping it.
        let _ = std::fs::remove_file(&saw);
        let _ = std::fs::remove_file(&release);
        let q2 = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            h.running = true;
            h.loaded = true;
            let _ = begin(h);
            queue::enqueue(h, "Must not be lost".into(), Some(QueueAuthor::User))
        };
        let mut disabled = account(acct, "claude");
        disabled.disabled = true;
        let key_t2 = key.clone();
        let q2_id = q2.id.clone();
        let handle2 = std::thread::spawn(move || steer_queued(&disabled, &key_t2, &q2_id, None));
        let deadline = Instant::now() + Duration::from_secs(5);
        while !saw.exists() {
            assert!(Instant::now() < deadline, "second steering request was not written");
            std::thread::sleep(Duration::from_millis(20));
        }
        {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            h.running = false;
            h.loaded = false;
            h.turn = None;
        }
        std::fs::write(&release, b"go").unwrap();
        assert!(handle2.join().unwrap().is_err(), "disabled account fallback must fail");
        assert!(state().sessions[&key].steering.is_none());
        assert_eq!(state().sessions[&key].returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["Must not be lost"]);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn steer_queued_does_not_restart_stopped_session_on_prompt_required() {
        let acct = "test-steer-stop-race";
        let dir = store::test_dir(acct);
        let release = dir.join("release");
        let saw = dir.join("saw");
        let script = format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"_session/steering"'*) : > '{}'; while [ ! -f '{}' ]; do sleep 0.02; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"outcome\":\"promptRequired\"}}}}";; esac; done"#,
            saw.display(),
            release.display(),
        );
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let key = key_of(Harness::Claude, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = claude_steer_caps();
        let q = {
            let mut st = state();
            let mut h = Hosted { account: acct.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, running: true, ..Default::default() };
            let turn = begin(&mut h);
            assert!(turn.send());
            let q = queue::enqueue(&mut h, "Return me on stop".into(), Some(QueueAuthor::User));
            st.sessions.insert(key.clone(), h);
            q
        };
        let key_t = key.clone();
        let q_id = q.id.clone();
        let handle = std::thread::spawn(move || steer_queued(&account(acct, "claude"), &key_t, &q_id, None));
        let deadline = Instant::now() + Duration::from_secs(5);
        while !saw.exists() {
            assert!(Instant::now() < deadline, "steering request was not written");
            std::thread::sleep(Duration::from_millis(20));
        }
        // User hits Stop while steering is in flight; original turn ends.
        cancel(&key).unwrap();
        {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            h.running = false;
            h.turn = None;
        }
        std::fs::write(&release, b"go").unwrap();
        let err = handle.join().unwrap().unwrap_err().to_string();
        assert!(err.contains("stopped"), "{err}");
        assert!(!state().sessions[&key].running, "stopped session must NOT be restarted");
        assert!(state().sessions[&key].steering.is_none());
        assert_eq!(state().sessions[&key].returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["Return me on stop"]);
        assert!(!heard(&dir).iter().any(|l| l.contains(r#""method":"session/prompt""#)));
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn steer_queued_timeout_does_not_requeue_uncertain_delivery() {
        let acct = "test-steer-timeout";
        // Adapter reads the steering request and withholds its reply.
        let (dir, key) = setup(acct, Harness::Claude, r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; done"#, claude_steer_caps());
        let q = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            queue::enqueue(h, "Uncertain delivery".into(), Some(QueueAuthor::User))
        };
        let err = steer_queued_with(&account(acct, "claude"), &key, &q.id, None, Duration::from_millis(120), &dir, &dir).unwrap_err().to_string();
        assert!(err.contains("wasn't put back in the queue"), "{err}");
        assert!(state().sessions[&key].queue.is_empty(), "uncertain post-write timeout must not auto-requeue");
        assert!(state().sessions[&key].steering.is_none());
        assert_eq!(heard(&dir).len(), 1);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn pre_write_turn_change_aborts_steering_before_writing_to_adapter() {
        let acct = "test-steer-prewrite-race";
        let (dir, key) = setup(acct, Harness::Claude, &steer_script("injected"), claude_steer_caps());
        let orig_turn = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            begin(h)
        };
        // Simulate the turn finishing and a NEW turn starting before `start_request_if` writes.
        {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            let _ = begin(h);
        }
        let ag = state().agents[acct].clone();
        let wire = send_steer_guarded(&ag, &key, "s1", "stale steer", &Some(orig_turn), None, None, true, Duration::from_secs(2), &dir, &dir);
        assert!(matches!(wire, SteerWire::PreWriteAborted));
        assert!(heard(&dir).is_empty(), "must not write _session/steering into a newer turn");
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn unwritten_steering_is_persisted_in_hosted_json_and_blocks_handover() {
        let acct = "test-steer-recoverable";
        let (dir, key) = setup(acct, Harness::Claude, "while IFS= read -r _; do :; done", claude_steer_caps());
        let held = queue::make_as("Recover me".into(), Some(QueueAuthor::User));
        {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            h.remembered = true;
            h.remembered_file = Some(dir.join("hosted.json"));
            h.steering = Some(SteerClaim { msg: held.clone(), written: false });
        }
        let w = queue_write_for(&key, &state().sessions[&key], None, None).unwrap();
        assert_eq!(w.queue, vec![held.clone()], "unwritten steering must stay persisted in hosted.json");
        // Once written to the adapter pipe, it must drop from persisted runnable queue.
        state().sessions.get_mut(&key).unwrap().steering.as_mut().unwrap().written = true;
        let w2 = queue_write_for(&key, &state().sessions[&key], None, None).unwrap();
        assert!(w2.queue.is_empty(), "written steering must not stay in runnable hosted.json queue");
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn steer_sends_image_blocks_using_scratch_attachment_dirs() {
        let acct = "test-steer-image";
        let (dir, key) = setup(acct, Harness::Claude, &steer_script("injected"), json!({ STEERS: true, STEERS_PROMPT_REQUIRED: true, "promptCapabilities": { "image": true } }));
        let images = dir.join("images");
        let files = dir.join("files");
        let png: &[u8] = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00\x00\x01\x00\x00\x00\x01\x08\x06\x00\x00\x00\x1f\x15\xc4\x89";
        let shot = crate::attachments::keep_in(&images, &files, png, "shot.png").unwrap();
        let text = format!("Look at this\n![image]({})", shot.path);
        let said = steer_direct(&key, &text, true, REQUEST_TIMEOUT, &images, &files).unwrap();
        assert_eq!(said.as_deref(), Some("Sent into the turn it's taking."));
        let lines = heard(&dir);
        assert_eq!(lines.len(), 1);
        let sent: Value = serde_json::from_str(&lines[0]).unwrap();
        let blocks = sent.pointer("/params/prompt").and_then(Value::as_array).unwrap();
        assert_eq!(blocks.len(), 2, "{blocks:?}");
        assert_eq!(blocks[0], json!({ "type": "text", "text": "Look at this" }));
        assert_eq!(blocks[1]["type"], "image");
        assert_eq!(blocks[1]["mimeType"], "image/png");
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn harness_steerable_tracks_hosted_acp_capability_even_when_waiting_on_background_agent() {
        let acct = "test-hosted-steerable";
        let (dir, key) = setup(acct, Harness::Claude, "while IFS= read -r _; do :; done", claude_steer_caps());
        let cfg = account(acct, "claude");
        let mut s = crate::fixtures::session(&key);
        s.hosted = true;
        s.live = true;
        s.status = crate::model::Status::Working;
        assert!(crate::harness::steerable(&s, Some(&cfg)));
        s.agents = vec!["Study Codealong's model and effort picker".into()];
        assert!(s.left_running());
        assert!(crate::harness::steerable(&s, Some(&cfg)));
        *state().agents[acct].caps.lock().unwrap() = json!({ STEERS: true });
        assert!(!crate::harness::steerable(&s, Some(&cfg)));
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn send_with_now_steers_hosted_session_instead_of_queuing() {
        let acct = "test-send-now-hosted";
        let (dir, key) = setup(acct, Harness::Claude, &steer_script("injected"), claude_steer_caps());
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
        let (dir, key) = setup(acct, Harness::Claude, &steer_script("injected"), claude_steer_caps());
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
        assert_eq!(said.message, "Sent into the turn it's taking.");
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
