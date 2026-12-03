//! A message put into the turn a session Codealong runs is taking, where its agent takes that:
//! - `_session/steering {sessionId, prompt, _meta}` (`claude-agent-acp` >= 0.81.2 and `codex-acp`
//!   1.13.1), advertised in `initialize`'s answer as `_meta.steering.supported`, which answers
//!   `injected`, `promptRequired` when the turn had already settled (opt-in via
//!   `_meta.steering.idleBehavior`), `startedNewTurn`, or `failed`; or
//! - a concurrent `session/prompt` (`agy acp`, since 1.5.0), which injects the prompt into the
//!   running turn, supersedes the prior in-flight `session/prompt` (which settles immediately with
//!   `end_turn`), and keeps the new `session/prompt` open as the turn owner (or returns JSON-RPC
//!   `-32603` without superseding the prior prompt if injection fails).
//!
//! Hosted Send now (`can_steer`, `steer_now`, `steer_queued`) requires either an adapter that
//! honors `_meta.steering.idleBehavior = "promptRequired"` (`steer_prompt_required`:
//! `claude-agent-acp` >= 0.81.2 or explicit `_meta.steering.promptRequired: true`) or concurrent
//! `session/prompt` steering (`steer_prompt`, `agy acp`), because older `claude-agent-acp` (e.g.
//! v0.63.0) and `codex-acp` 1.13.1 drop `_meta` and start an untracked detached turn if the
//! active turn ended before injection. `steer` remains available for Codex async-aside answers
//! (`actions/aside.rs`).

use std::path::Path;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};

use super::handover::AgentLease;
use super::queue::HeldPrompt;
use super::remember::{lock_turn_sync, note_queue_locked, queue_write_for, try_note_queue, write_queue};
use super::{
    check_not_handing_over, mark_autonomous, note_queue, notify, prompt_blocks_in, queue, retire_if_stale, run_turn_loop, send_held, set, state, Agent, Change, Claim, Hosted, TurnStart,
    HANDING_OVER, REQUEST_TIMEOUT, STEERS, STEERS_PROMPT_REQUIRED,
};
use crate::config::AccountCfg;
use crate::model::{Harness, QueuedMessage};
use crate::rpc;

/// Managed Claude ACP adapter name in `initialize`'s `agentInfo.name`.
const CLAUDE_AGENT_ACP_NAME: &str = "@agentclientprotocol/claude-agent-acp";
/// Minimum `claude-agent-acp` semver verified to honor `_meta.steering.idleBehavior =
/// "promptRequired"` (v0.63.0 ignores `_meta` and starts a detached turn when idle).
const CLAUDE_PROMPT_REQUIRED_MIN: (u64, u64, u64) = (0, 81, 2);
/// Synthetic marker recording that `STEERS_PROMPT_REQUIRED` was validated by the version gate
/// (or explicit `_meta.steering.promptRequired`), distinguishing it on handover from unchecked
/// `STEERS_PROMPT_REQUIRED: true` cached by older builds.
const STEERS_PROMPT_REQUIRED_VERIFIED: &str = "_steering_prompt_required_verified";

/// Strict SemVer 2.0.0 precedence check against a release tuple `min`:
/// - Requires exactly three numeric components (`MAJOR.MINOR.PATCH`).
/// - Rejects empty prerelease (`-`) or build (`+`) suffixes.
/// - Treats a prerelease (`0.81.2-rc.1`) as lower precedence than its release (`0.81.2`), while
///   build metadata (`0.81.2+build`) does not lower precedence.
fn semver_at_least(version: &str, min: (u64, u64, u64)) -> bool {
    let s = version.trim().trim_start_matches('v');
    let before_build = match s.split_once('+') {
        Some((head, build)) if !build.is_empty() => head,
        Some(_) => return false,
        None => s,
    };
    let (core, has_pre) = match before_build.split_once('-') {
        Some((head, pre)) if !pre.is_empty() => (head, true),
        Some(_) => return false,
        None => (before_build, false),
    };
    let mut parts = core.split('.');
    let (Some(maj), Some(min_v), Some(pat), None) = (
        parts.next().and_then(|p| p.parse::<u64>().ok()),
        parts.next().and_then(|p| p.parse::<u64>().ok()),
        parts.next().and_then(|p| p.parse::<u64>().ok()),
        parts.next(),
    ) else {
        return false;
    };
    let tuple = (maj, min_v, pat);
    tuple > min || (tuple == min && !has_pre)
}

/// Records synthetic steering capability flags (`STEERS`, `STEERS_PROMPT_REQUIRED`,
/// `STEERS_PROMPT_REQUIRED_VERIFIED`) on `caps` from an adapter's `initialize` response.
pub(super) fn init_steering_caps(init: &Value, caps: &mut Value) {
    let steers = init.pointer("/_meta/steering/supported").and_then(Value::as_bool) == Some(true);
    let agent_name = init.pointer("/agentInfo/name").and_then(Value::as_str);
    let agent_version = init.pointer("/agentInfo/version").and_then(Value::as_str);
    let claude_verified = agent_name == Some(CLAUDE_AGENT_ACP_NAME) && agent_version.is_some_and(|v| semver_at_least(v, CLAUDE_PROMPT_REQUIRED_MIN));
    let steers_prompt_required = steers && (claude_verified || init.pointer("/_meta/steering/promptRequired").and_then(Value::as_bool) == Some(true));
    if !steers_prompt_required {
        if let Some(c) = caps.as_object_mut() {
            c.remove(STEERS_PROMPT_REQUIRED);
            c.remove(STEERS_PROMPT_REQUIRED_VERIFIED);
        }
    }
    if steers {
        if !caps.is_object() {
            *caps = json!({});
        }
        if let Some(c) = caps.as_object_mut() {
            c.insert(STEERS.into(), Value::Bool(true));
            if steers_prompt_required {
                c.insert(STEERS_PROMPT_REQUIRED.into(), Value::Bool(true));
                c.insert(STEERS_PROMPT_REQUIRED_VERIFIED.into(), Value::Bool(true));
            }
        }
    }
}

/// Revalidates and upgrades cached steering capabilities handed over from an older server build:
/// - Preserves flags already stamped `STEERS_PROMPT_REQUIRED_VERIFIED` by a version-gated build.
/// - Strips unchecked legacy `STEERS_PROMPT_REQUIRED` flags (e.g. from PR #367 on Claude 0.63.0).
/// - Grants `STEERS_PROMPT_REQUIRED` only when `STEERS` is true and the managed package stamp
///   proves `claude-agent-acp >= 0.81.2`.
pub(super) fn migrate_handed_caps(caps: &mut Value, packages: Option<&str>, harness: Option<Harness>, session_keys: &[&str]) {
    if caps.get(STEERS_PROMPT_REQUIRED_VERIFIED).and_then(Value::as_bool) == Some(true) {
        return;
    }
    if let Some(c) = caps.as_object_mut() {
        c.remove(STEERS_PROMPT_REQUIRED);
    }
    if caps.get(STEERS).and_then(Value::as_bool) != Some(true) {
        return;
    }
    let is_claude = harness == Some(Harness::Claude) || session_keys.iter().any(|k| k.starts_with("claude:"));
    if !is_claude {
        return;
    }
    let prefix = format!("{CLAUDE_AGENT_ACP_NAME}@");
    let verified_pkg = packages.is_some_and(|stamp| {
        stamp
            .split(',')
            .filter_map(|p| p.trim().strip_prefix(&prefix))
            .any(|v| semver_at_least(v, CLAUDE_PROMPT_REQUIRED_MIN))
    });
    if verified_pkg {
        if let Some(c) = caps.as_object_mut() {
            c.insert(STEERS_PROMPT_REQUIRED.into(), Value::Bool(true));
            c.insert(STEERS_PROMPT_REQUIRED_VERIFIED.into(), Value::Bool(true));
        }
    }
}

/// Where an agent's capabilities note that a concurrent `session/prompt` steers the running turn
/// and supersedes the prior `session/prompt` (`agy acp`, since 1.5.0).
pub(super) const STEER_PROMPT: &str = "_steer_prompt";
const AGY_ACP_AGENT_NAME: &str = "Antigravity ACP Server";

/// Records synthetic steering capability flags (`STEERS`, `STEERS_PROMPT_REQUIRED`,
/// `STEER_PROMPT`) on `caps` from an adapter's `initialize` response, stripping untrusted flags.
pub(super) fn apply_init_caps(init: &Value, caps: &mut Value) {
    init_steering_caps(init, caps);
    let steer_prompt = init.pointer("/agentInfo/name").and_then(Value::as_str) == Some(AGY_ACP_AGENT_NAME) || caps.pointer("/_meta/antigravity").is_some();
    if !steer_prompt {
        if let Some(c) = caps.as_object_mut() {
            c.remove(STEER_PROMPT);
        }
        return;
    }
    if !caps.is_object() {
        *caps = json!({});
    }
    if let Some(c) = caps.as_object_mut() {
        c.insert(STEER_PROMPT.into(), Value::Bool(true));
    }
}

/// Whether `caps` indicates an adapter supporting concurrent `session/prompt` steering (including
/// already-running `agy acp` processes handed over with `_meta.antigravity`).
pub(super) fn can_steer_prompt(caps: &Value) -> bool {
    caps.get(STEER_PROMPT).and_then(Value::as_bool).unwrap_or(false) || caps.pointer("/_meta/antigravity").is_some()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SteerMode {
    /// `_session/steering` extension RPC (`claude-agent-acp`, `codex-acp`).
    Extension,
    /// Concurrent `session/prompt` that supersedes the active prompt (`agy acp`).
    Prompt,
}

pub(super) enum SteerSignal {
    PreviousSettled(Result<Value>),
    NewSettled(Result<()>),
}

const STEER_PENDING: u8 = 0;
const STEER_HANDED_OFF: u8 = 1;
const STEER_NEW_FAILED: u8 = 2;

/// Coordinates ownership of a prompt-based steer's `session/prompt` between `finish_prompt_steer`
/// and the `run_turn_loop` thread awaiting its response.
pub(super) struct SteerHandoff {
    state: Arc<AtomicU8>,
    tx: mpsc::Sender<SteerSignal>,
}

impl SteerHandoff {
    /// Called by `run_turn_loop` when the steering `session/prompt` settles. Returns `Some(r)` to
    /// run normal end-of-turn cleanup, or `None` when an early error won the race before handoff
    /// so `finish_prompt_steer` rolls back to the still-running previous prompt.
    pub(super) fn on_settled(self, r: Result<Value>) -> Option<Result<Value>> {
        match r {
            Ok(v) => {
                if self.state.compare_exchange(STEER_PENDING, STEER_HANDED_OFF, Ordering::SeqCst, Ordering::SeqCst).is_ok() {
                    let _ = self.tx.send(SteerSignal::NewSettled(Ok(())));
                }
                Some(Ok(v))
            }
            Err(e) => {
                if self.state.compare_exchange(STEER_PENDING, STEER_NEW_FAILED, Ordering::SeqCst, Ordering::SeqCst).is_ok() {
                    let _ = self.tx.send(SteerSignal::NewSettled(Err(e)));
                    None
                } else {
                    Some(Err(e))
                }
            }
        }
    }
}

/// Called by a superseded `run_turn_loop` under `state()` when its `session/prompt` settles:
/// sends `PreviousSettled(r)` while holding `state()` so any concurrent rollback sees it at once.
pub(super) fn notify_superseded(h: &mut Hosted, req_id: Option<u64>, r: Result<Value>) {
    if let Some(prev_id) = req_id {
        if h.superseded.as_ref().is_some_and(|(id, _)| *id == prev_id) {
            if let Some((_, tx)) = h.superseded.take() {
                let _ = tx.send(SteerSignal::PreviousSettled(r));
            }
        }
    }
}

/// In-flight steered prompt owned by `steer_queued` on `Hosted::steering`.
/// While `!written`, `hosted.json` persistence (`queue_write_for`) keeps it in the durable queue
/// so a crash or concurrent save never drops it; before the RPC bytes are written to the adapter
/// pipe, `written` transitions to `true` and is durably persisted to `hosted.json` (moving the
/// user prompt out of runnable `queue` into rollback-safe `returned`) so a crash after injection
/// cannot replay it. Any later prompts drained by a concurrent Stop wait in `deferred_returned`
/// until this claim resolves so FIFO order is preserved.
#[derive(Clone, Debug)]
pub(super) struct SteerClaim {
    pub(super) msg: HeldPrompt,
    pub(super) written: bool,
    /// Queue IDs that sat after `msg` when claimed, so Stop and recovery snapshots merge `msg`
    /// back at its original relative position among `deferred_returned`.
    pub(super) after_ids: Vec<String>,
    pub(super) deferred_returned: Vec<QueuedMessage>,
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

fn turn_stopped_or_failed(orig: &Option<Claim>, orig_cancel_gen: u64, h: &Hosted) -> bool {
    orig.as_ref().is_some_and(|c| c.is_cancelled() || c.stopped()) || h.cancel_gen != orig_cancel_gen || h.cancelling > 0 || h.error.is_some() || h.deleting
}

fn steer_mode(ag: &Agent, require_prompt_required: bool) -> Option<SteerMode> {
    if ag.can("steer") && (!require_prompt_required || ag.can("steer_prompt_required")) {
        Some(SteerMode::Extension)
    } else if ag.can("steer_prompt") {
        Some(SteerMode::Prompt)
    } else {
        None
    }
}

fn can_steer_hosted(h: &Hosted, ag: Option<&Agent>, require_prompt_required: bool) -> bool {
    let Some(mode) = ag.filter(|a| !a.client.is_closed()).and_then(|a| steer_mode(a, require_prompt_required)) else {
        return false;
    };
    let ready = match mode {
        SteerMode::Extension => true,
        SteerMode::Prompt => h.prompt_id.is_some(),
    };
    h.running
        && h.loaded
        && !h.deleting
        && !h.adopting
        && h.cancelling == 0
        && h.permissions.is_empty()
        && h.steering.is_none()
        && h.superseded.is_none()
        && !h.turn.as_ref().is_some_and(Claim::is_cancelled)
        && ready
}

/// Whether the hosted session `key` is in a running turn whose ACP adapter supports safe mid-turn
/// steering (`_session/steering` with `idleBehavior: "promptRequired"` or `agy acp`'s concurrent
/// `session/prompt`).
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

/// Merges `deferred` (and an optional unsent/uncertain user `msg`, placed ahead of the first
/// surviving item whose ID is in `after_ids`) into `target`, preserving original queue order
/// without duplicating IDs already present in `target`.
pub(super) fn merge_steering_returned(target: &mut Vec<QueuedMessage>, msg: Option<&HeldPrompt>, after_ids: &[String], deferred: &[QueuedMessage]) {
    let mut batch: Vec<QueuedMessage> = deferred.iter().filter(|d| !target.iter().any(|r| r.id == d.id)).cloned().collect();
    if let Some(m) = msg.filter(|m| queue::is_user(m)) {
        if !target.iter().any(|r| r.id == m.id) && !batch.iter().any(|r| r.id == m.id) {
            let pos = batch.iter().position(|d| after_ids.iter().any(|id| id == &d.id)).unwrap_or(batch.len());
            batch.insert(pos, m.to_wire());
        }
    }
    target.append(&mut batch);
}

/// Clears `h.steering` and flushes any `deferred_returned` prompts into `h.returned`, placing
/// `returned_user` (if the steered prompt itself was not delivered and is user-authored) at its
/// original relative position among the deferred entries.
pub(super) fn flush_steering_returned(h: &mut Hosted, returned_user: Option<&HeldPrompt>) {
    let (after_ids, deferred) = h.steering.take().map(|sc| (sc.after_ids, sc.deferred_returned)).unwrap_or_default();
    merge_steering_returned(&mut h.returned, returned_user, &after_ids, &deferred);
}

#[allow(clippy::too_many_arguments)]
fn send_steer_guarded(
    ag: &Agent,
    key: &str,
    session_id: &str,
    text: &str,
    orig_turn: &Option<Claim>,
    orig_prompt_id: Option<u64>,
    orig_cancel_gen: u64,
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
            Some(id) => h.steering.as_ref().is_some_and(|s| s.msg.id == id && s.written),
            None => h.steering.is_none(),
        };
        let ok = h.running
            && h.loaded
            && !h.deleting
            && !h.adopting
            && h.cancelling == 0
            && h.cancel_gen == orig_cancel_gen
            && h.permissions.is_empty()
            && same_turn(orig_turn, &h.turn)
            && h.prompt_id == orig_prompt_id
            && !h.turn.as_ref().is_some_and(Claim::is_cancelled)
            && claim_ok;
        if ok {
            h.close_after_turn = false;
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

struct PromptSteerPrep {
    ag: AgentLease,
    session_id: String,
    prev_turn: Claim,
    prev_prompt_id: u64,
    prev_since: i64,
    prev_cancel_gen: u64,
    new_turn: Claim,
    signal_tx: mpsc::Sender<SteerSignal>,
    signal_rx: mpsc::Receiver<SteerSignal>,
}

/// Swaps turn ownership on `h` to a fresh `Claim::already_sent()` and registers `h.superseded`
/// for `prev_prompt_id` so the old `run_turn_loop` hands off quietly when `agy acp` supersedes it.
fn prep_prompt_steer(h: &mut Hosted, ag: AgentLease) -> Option<PromptSteerPrep> {
    let prev_prompt_id = h.prompt_id?;
    let prev_turn = h.turn.clone()?;
    let prev_since = h.since;
    let prev_cancel_gen = h.cancel_gen;
    let new_turn = Claim::already_sent();
    let (signal_tx, signal_rx) = mpsc::channel();
    h.close_after_turn = false;
    h.superseded = Some((prev_prompt_id, signal_tx.clone()));
    h.turn = Some(new_turn.clone());
    h.prompt_id = None;
    Some(PromptSteerPrep { ag, session_id: h.id.clone(), prev_turn, prev_prompt_id, prev_since, prev_cancel_gen, new_turn, signal_tx, signal_rx })
}

fn finish_prompt_steer(
    key: &str,
    text: &str,
    prep: PromptSteerPrep,
    queued: Option<(HeldPrompt, Vec<String>)>,
    timeout: Duration,
    images: &Path,
    files: &Path,
) -> Result<Steered> {
    struct RetireOnDrop(String);
    impl Drop for RetireOnDrop {
        fn drop(&mut self) {
            retire_if_stale(&self.0);
        }
    }
    let _retire = RetireOnDrop(prep.ag.account.clone());
    let prep = prep;
    let rollback = |err: anyhow::Error, prev_settled: Option<Result<Value>>, queued: Option<(HeldPrompt, Vec<String>)>| -> Result<Steered> {
        let mut settle_prev: Option<(Arc<Agent>, Claim, i64, Result<Value>)> = None;
        let sync = lock_turn_sync();
        {
            let mut st = state();
            if let Some(h) = st.sessions.get_mut(key) {
                let still_ours = h.running && h.turn.as_ref().is_some_and(|t| t.is(&prep.new_turn));
                let prev_still_pending = h.superseded.as_ref().is_some_and(|(id, _)| *id == prep.prev_prompt_id);
                if prev_still_pending {
                    h.superseded = None;
                }
                if still_ours {
                    if prep.new_turn.is_cancelled() {
                        prep.prev_turn.mark_cancelled();
                    }
                    if prev_still_pending {
                        h.turn = Some(prep.prev_turn.clone());
                        h.prompt_id = Some(prep.prev_prompt_id);
                        if let Some((msg, after_ids)) = queued {
                            h.queue_gen = h.queue_gen.wrapping_add(1);
                            if !turn_stopped_or_failed(&Some(prep.prev_turn.clone()), prep.prev_cancel_gen, h) {
                                flush_steering_returned(h, None);
                                queue::restore_relative(&mut h.queue, msg, &after_ids);
                            } else {
                                flush_steering_returned(h, Some(&msg));
                            }
                        } else {
                            flush_steering_returned(h, None);
                        }
                    } else {
                        let prev_res = prev_settled.or_else(|| {
                            while let Ok(sig) = prep.signal_rx.try_recv() {
                                if let SteerSignal::PreviousSettled(r) = sig {
                                    return Some(r);
                                }
                            }
                            None
                        });
                        let prev_clean = prev_res.as_ref().is_some_and(|r| {
                            r.as_ref().is_ok_and(|v| !matches!(v.get("stopReason").and_then(Value::as_str), Some("cancelled" | "refusal" | "max_tokens")))
                        });
                        if let Some((msg, after_ids)) = queued {
                            h.queue_gen = h.queue_gen.wrapping_add(1);
                            if prev_clean {
                                flush_steering_returned(h, Some(&msg));
                            } else {
                                flush_steering_returned(h, None);
                                queue::restore_relative(&mut h.queue, msg, &after_ids);
                            }
                        } else {
                            flush_steering_returned(h, None);
                        }
                        h.turn = Some(prep.prev_turn.clone());
                        h.prompt_id = None;
                        if let Some(r) = prev_res {
                            settle_prev = Some((prep.ag.0.clone(), prep.prev_turn.clone(), prep.prev_since, r));
                        } else {
                            h.running = false;
                            h.turn = None;
                        }
                    }
                } else if let Some((msg, _)) = queued {
                    h.queue_gen = h.queue_gen.wrapping_add(1);
                    flush_steering_returned(h, Some(&msg));
                } else {
                    flush_steering_returned(h, None);
                }
            }
        }
        note_queue_locked(&sync, key);
        drop(sync);
        notify(Change::Board);
        if let Some((ag, turn, began, r)) = settle_prev {
            run_turn_loop(ag, key.to_string(), Some(TurnStart::Settled(turn, began, r)));
        }
        Err(err)
    };

    let prompt = prompt_blocks_in(text, prep.ag.can("image"), images, files);
    let started = prep.ag.client.start_request_if("session/prompt", json!({ "sessionId": prep.session_id, "prompt": prompt }), None, || {
        let mut st = state();
        let ok = !HANDING_OVER.load(Ordering::SeqCst)
            && !prep.new_turn.is_cancelled()
            && st.sessions.get(key).is_some_and(|h| {
                h.running && h.turn.as_ref().is_some_and(|t| t.is(&prep.new_turn)) && h.cancelling == 0 && h.cancel_gen == prep.prev_cancel_gen && h.permissions.is_empty()
            });
        if ok {
            if let Some(h) = st.sessions.get_mut(key) {
                if let Some(claim) = h.steering.as_mut() {
                    claim.written = true;
                }
            }
        }
        ok
    });
    let (req_id, rx) = match started {
        None => return rollback(anyhow!("Its turn is already stopping."), None, queued),
        Some(Err(e)) => return rollback(prep.ag.failure("session/prompt", e), None, queued),
        Some(Ok(pair)) => pair,
    };
    {
        let mut st = state();
        if let Some(h) = st.sessions.get_mut(key).filter(|h| h.turn.as_ref().is_some_and(|t| t.is(&prep.new_turn))) {
            h.prompt_id = Some(req_id);
        }
    }
    let handoff_state = Arc::new(AtomicU8::new(STEER_PENDING));
    run_turn_loop(
        prep.ag.0.clone(),
        key.to_string(),
        Some(TurnStart::Resumed(prep.new_turn.clone(), req_id, rx, prep.prev_since, Some(SteerHandoff { state: handoff_state.clone(), tx: prep.signal_tx.clone() }))),
    );

    let recv_new_err = |mut prev_settled: Option<Result<Value>>| -> (anyhow::Error, Option<Result<Value>>) {
        let deadline = Instant::now() + Duration::from_secs(1);
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match prep.signal_rx.recv_timeout(left) {
                Ok(SteerSignal::NewSettled(Err(e))) => return (e, prev_settled),
                Ok(SteerSignal::PreviousSettled(r)) => prev_settled = Some(r),
                _ => return (anyhow!("The agent didn't take it into the turn."), prev_settled),
            }
        }
    };

    match prep.signal_rx.recv_timeout(timeout) {
        Ok(SteerSignal::PreviousSettled(prev_res)) => {
            if matches!(handoff_state.compare_exchange(STEER_PENDING, STEER_HANDED_OFF, Ordering::SeqCst, Ordering::SeqCst), Err(STEER_NEW_FAILED)) {
                let (e, prev_res) = recv_new_err(Some(prev_res));
                return rollback(e, prev_res, queued);
            }
        }
        Ok(SteerSignal::NewSettled(Ok(()))) => {}
        Ok(SteerSignal::NewSettled(Err(e))) => return rollback(e, None, queued),
        Err(_) => {
            if matches!(handoff_state.compare_exchange(STEER_PENDING, STEER_HANDED_OFF, Ordering::SeqCst, Ordering::SeqCst), Err(STEER_NEW_FAILED)) {
                let (e, prev_res) = recv_new_err(None);
                return rollback(e, prev_res, queued);
            }
        }
    }

    {
        let mut st = state();
        if let Some(h) = st.sessions.get_mut(key) {
            flush_steering_returned(h, None);
            if h.superseded.as_ref().is_some_and(|(id, _)| *id == prep.prev_prompt_id) {
                h.superseded = None;
            }
        }
    }
    let warn = if queued.is_some() { persist_after_delivery(key) } else { None };
    notify(Change::Board);
    let message = match warn {
        Some(w) => format!("Sent into the turn it's taking (couldn't save queue state: {w})."),
        None => "Sent into the turn it's taking.".into(),
    };
    Ok(Steered { message, interrupted: true })
}

fn steer_direct(key: &str, text: &str, require_prompt_required: bool, timeout: Duration, images: &Path, files: &Path) -> Result<Option<crate::send::Sent>> {
    check_not_handing_over()?;
    enum Ready {
        Extension(AgentLease, String, Option<Claim>, Option<u64>, u64, bool),
        Prompt(PromptSteerPrep),
    }
    let ready = {
        let _sync = lock_turn_sync();
        let mut st = state();
        if HANDING_OVER.load(Ordering::SeqCst) {
            bail!("Codealong is updating its server.");
        }
        let Some(account) = st.sessions.get(key).map(|h| h.account.clone()) else { return Ok(None) };
        let ag = st.agents.get(&account).cloned();
        let Some(h) = st.sessions.get_mut(key) else { return Ok(None) };
        if !can_steer_hosted(h, ag.as_deref(), require_prompt_required) {
            return Ok(None);
        }
        let ag = ag.unwrap();
        match steer_mode(&ag, require_prompt_required) {
            Some(SteerMode::Extension) => {
                let use_pr = ag.can("steer_prompt_required");
                Ready::Extension(ag.lease(), h.id.clone(), h.turn.clone(), h.prompt_id, h.cancel_gen, use_pr)
            }
            Some(SteerMode::Prompt) => {
                let Some(prep) = prep_prompt_steer(h, ag.lease()) else { return Ok(None) };
                Ready::Prompt(prep)
            }
            None => return Ok(None),
        }
    };
    match ready {
        Ready::Extension(ag, id, orig_turn, orig_prompt_id, orig_cancel_gen, use_prompt_required) => {
            let account = ag.account.clone();
            let wire = send_steer_guarded(&ag, key, &id, text, &orig_turn, orig_prompt_id, orig_cancel_gen, None, use_prompt_required, timeout, images, files);
            if matches!(wire, SteerWire::Outcome(SteerOutcome::StartedNewTurn)) {
                set(key, mark_autonomous);
            }
            drop(ag);
            retire_if_stale(&account);
            match wire {
                SteerWire::Outcome(SteerOutcome::Injected) => Ok(Some(crate::send::sent("Sent into the turn it's taking.".into()))),
                SteerWire::Outcome(SteerOutcome::StartedNewTurn) => Ok(Some(crate::send::sent("Sent: its turn had just ended, so it starts another with it.".into()))),
                SteerWire::Outcome(SteerOutcome::PromptRequired | SteerOutcome::Failed) | SteerWire::PreWriteAborted => {
                    if require_prompt_required && state().sessions.get(key).is_some_and(|h| turn_stopped_or_failed(&orig_turn, orig_cancel_gen, h)) {
                        bail!("Its turn was stopped, so nothing was sent.");
                    }
                    Ok(None)
                }
                SteerWire::Refused(e) => Err(e),
                SteerWire::Uncertain(e) => Ok(Some(crate::send::Sent {
                    uncertain: true,
                    ..crate::send::sent(format!("Couldn't confirm Send now ({e:#}): it may have already reached the agent, so look there before sending it again."))
                })),
            }
        }
        Ready::Prompt(prep) => finish_prompt_steer(key, text, prep, None, timeout, images, files).map(|s| Some(crate::send::sent(s.message))),
    }
}

/// Puts `text` into the turn the session `key` is taking, and says how that went; None when it
/// isn't taking one, its agent doesn't take that, or the agent couldn't, for the caller to send
/// it as its next prompt instead. Used for Codex aside answers (`actions/aside.rs`), which accept
/// `startedNewTurn` too.
pub fn steer(key: &str, text: &str) -> Result<Option<String>> {
    Ok(steer_direct(key, text, false, REQUEST_TIMEOUT, &crate::attachments::images_dir(), &crate::attachments::files_dir())?.map(|s| s.message))
}

/// Puts `text` into the turn a hosted session is taking (Send now from the reply box, `send.rs`),
/// only when its ACP adapter honors `idleBehavior: "promptRequired"` so it cannot start an
/// untracked detached turn over queued follow-ups. Returns `Sent { uncertain: true }` on post-write
/// timeout so the reply box does not restore the draft for duplicate retry, and errors instead of
/// falling through if the running turn was stopped while steering was in flight.
pub fn steer_now(key: &str, text: &str) -> Result<Option<crate::send::Sent>> {
    steer_direct(key, text, true, REQUEST_TIMEOUT, &crate::attachments::images_dir(), &crate::attachments::files_dir())
}

/// Sends a message Codealong holds in `Hosted::queue` (`id`) into the running turn now via
/// `_session/steering`, leaving any other queued messages waiting in order.
pub fn steer_queued(a: &AccountCfg, key: &str, id: &str, fallback: Option<&Path>) -> Result<Steered> {
    steer_queued_with(a, key, id, fallback, REQUEST_TIMEOUT, &crate::attachments::images_dir(), &crate::attachments::files_dir())
}

fn steer_queued_with(a: &AccountCfg, key: &str, id: &str, fallback: Option<&Path>, timeout: Duration, images: &Path, files: &Path) -> Result<Steered> {
    check_not_handing_over()?;
    enum Ready {
        Extension { ag: AgentLease, session_id: String, msg: HeldPrompt, after_ids: Vec<String>, orig_turn: Option<Claim>, orig_prompt_id: Option<u64>, orig_cancel_gen: u64 },
        Prompt { prep: PromptSteerPrep, msg: HeldPrompt, after_ids: Vec<String> },
        PriorityNext,
    }
    let ready = {
        let sync = lock_turn_sync();
        enum Claimed {
            Extension {
                ag: Arc<Agent>,
                session_id: String,
                msg: HeldPrompt,
                after_ids: Vec<String>,
                orig_turn: Option<Claim>,
                orig_prompt_id: Option<u64>,
                orig_cancel_gen: u64,
                write: Option<super::remember::QueueWrite>,
            },
            Prompt { prep: PromptSteerPrep, msg: HeldPrompt, after_ids: Vec<String> },
            PriorityNext { msg_id: String, after_ids: Vec<String>, write: Option<super::remember::QueueWrite> },
        }
        let claimed = {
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
            if h.steering.is_some() || h.superseded.is_some() {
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
            let Some((ag, mode)) = ag.filter(|ag| !ag.client.is_closed()).and_then(|ag| steer_mode(&ag, true).map(|m| (ag, m))) else {
                bail!("This agent doesn't take messages into a running turn.");
            };
            match mode {
                SteerMode::Extension => {
                    let after_ids: Vec<String> = h.queue[pos + 1..].iter().map(|m| m.id.clone()).collect();
                    let msg = h.queue.remove(pos);
                    h.queue_gen = h.queue_gen.wrapping_add(1);
                    h.close_after_turn = false;
                    // Mark `written = true` and persist `hosted.json` BEFORE writing `_session/steering`
                    // so a crash after injection cannot replay the prompt from runnable `queue` while
                    // keeping user text recoverable in `returned`.
                    h.steering = Some(SteerClaim { msg: msg.clone(), written: true, after_ids: after_ids.clone(), deferred_returned: Vec::new() });
                    let write = queue_write_for(key, h, None, None);
                    Claimed::Extension { ag, session_id: h.id.clone(), msg, after_ids, orig_turn: h.turn.clone(), orig_prompt_id: h.prompt_id, orig_cancel_gen: h.cancel_gen, write }
                }
                SteerMode::Prompt => {
                    if h.prompt_id.is_none() {
                        if h.turn.as_ref().is_some_and(Claim::is_sent) {
                            let after_ids: Vec<String> = h.queue[pos + 1..].iter().map(|m| m.id.clone()).collect();
                            let msg = h.queue.remove(pos);
                            let msg_id = msg.id.clone();
                            h.queue_gen = h.queue_gen.wrapping_add(1);
                            h.close_after_turn = false;
                            h.priority_next.push(msg);
                            let write = queue_write_for(key, h, None, None);
                            Claimed::PriorityNext { msg_id, after_ids, write }
                        } else {
                            bail!("Its turn is still starting: try again in a moment.");
                        }
                    } else {
                        let prep = prep_prompt_steer(h, ag.lease()).ok_or_else(|| anyhow!("Its turn is still starting: try again in a moment."))?;
                        let after_ids: Vec<String> = h.queue[pos + 1..].iter().map(|m| m.id.clone()).collect();
                        let msg = h.queue.remove(pos);
                        h.queue_gen = h.queue_gen.wrapping_add(1);
                        h.steering = Some(SteerClaim { msg: msg.clone(), written: false, after_ids: after_ids.clone(), deferred_returned: Vec::new() });
                        Claimed::Prompt { prep, msg, after_ids }
                    }
                }
            }
        };
        match claimed {
            Claimed::PriorityNext { msg_id, after_ids, write } => {
                if let Some(w) = write.as_ref() {
                    if let Err(e) = write_queue(&sync, key, w) {
                        {
                            let mut st = state();
                            if let Some(h) = st.sessions.get_mut(key) {
                                if let Some(p) = h.priority_next.iter().position(|m| m.id == msg_id) {
                                    let msg = h.priority_next.remove(p);
                                    queue::restore_relative(&mut h.queue, msg, &after_ids);
                                    h.queue_gen = h.queue_gen.wrapping_add(1);
                                }
                            }
                        }
                        drop(sync);
                        notify(Change::Board);
                        bail!("Couldn't save queue state before sending: {e:#}");
                    }
                }
                Ready::PriorityNext
            }
            Claimed::Prompt { prep, msg, after_ids } => Ready::Prompt { prep, msg, after_ids },
            Claimed::Extension { ag, session_id, msg, after_ids, orig_turn, orig_prompt_id, orig_cancel_gen, write } => {
                if let Some(w) = write.as_ref() {
                    if let Err(e) = write_queue(&sync, key, w) {
                        {
                            let mut st = state();
                            if let Some(h) = st.sessions.get_mut(key) {
                                if h.running && !turn_stopped_or_failed(&orig_turn, orig_cancel_gen, h) {
                                    flush_steering_returned(h, None);
                                    queue::restore_relative(&mut h.queue, msg, &after_ids);
                                } else {
                                    flush_steering_returned(h, Some(&msg));
                                }
                                h.queue_gen = h.queue_gen.wrapping_add(1);
                            }
                        }
                        note_queue_locked(&sync, key);
                        drop(sync);
                        notify(Change::Board);
                        bail!("Couldn't save queue state before sending: {e:#}");
                    }
                }
                Ready::Extension { ag: ag.lease(), session_id, msg, after_ids, orig_turn, orig_prompt_id, orig_cancel_gen }
            }
        }
    };
    let (ag, session_id, msg, after_ids, orig_turn, orig_prompt_id, orig_cancel_gen) = match ready {
        Ready::PriorityNext => {
            notify(Change::Board);
            return Ok(Steered { message: "Sent: its turn had just ended, so it goes next.".into(), interrupted: false });
        }
        Ready::Prompt { prep, msg, after_ids } => {
            let text = msg.text.clone();
            return finish_prompt_steer(key, &text, prep, Some((msg, after_ids)), timeout, images, files);
        }
        Ready::Extension { ag, session_id, msg, after_ids, orig_turn, orig_prompt_id, orig_cancel_gen } => {
            (ag, session_id, msg, after_ids, orig_turn, orig_prompt_id, orig_cancel_gen)
        }
    };

    let restore_non_delivered = |msg: HeldPrompt, after_ids: &[String], orig_turn: &Option<Claim>| {
        let sync = lock_turn_sync();
        {
            let mut st = state();
            if let Some(h) = st.sessions.get_mut(key) {
                h.queue_gen = h.queue_gen.wrapping_add(1);
                if h.running && !turn_stopped_or_failed(orig_turn, orig_cancel_gen, h) {
                    flush_steering_returned(h, None);
                    queue::restore_relative(&mut h.queue, msg, after_ids);
                } else {
                    flush_steering_returned(h, Some(&msg));
                }
            }
        }
        note_queue_locked(&sync, key);
        drop(sync);
        notify(Change::Board);
    };

    let account = ag.account.clone();
    let wire = send_steer_guarded(&ag, key, &session_id, &msg.text, &orig_turn, orig_prompt_id, orig_cancel_gen, Some(&msg.id), true, timeout, images, files);
    if matches!(wire, SteerWire::Outcome(SteerOutcome::StartedNewTurn)) {
        set(key, mark_autonomous);
    }
    let prompt_settled = orig_prompt_id.is_some_and(|pid| !ag.client.pending_ids().contains(&pid));
    drop(ag);
    retire_if_stale(&account);
    match wire {
        SteerWire::Outcome(SteerOutcome::Injected) => {
            {
                let mut st = state();
                if let Some(h) = st.sessions.get_mut(key) {
                    flush_steering_returned(h, None);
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
                    flush_steering_returned(h, None);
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
                PriorityNext(Option<super::remember::QueueWrite>),
                Restored(&'static str),
            }
            let next = {
                let sync = lock_turn_sync();
                let next = {
                    let mut st = state();
                    let Some(h) = st.sessions.get_mut(key) else {
                        bail!("Codealong doesn't run that session.");
                    };
                    if turn_stopped_or_failed(&orig_turn, orig_cancel_gen, h) {
                        let returned = queue::is_user(&msg);
                        flush_steering_returned(h, Some(&msg));
                        Next::Stopped(returned)
                    } else if !h.running {
                        // Flip `written = false` so `hosted.json` keeps `msg` recoverable while
                        // `send_held` claims it into `h.starting_prompt`.
                        if let Some(sc) = h.steering.as_mut() {
                            sc.written = false;
                        }
                        Next::SendNow
                    } else if same_turn(&orig_turn, &h.turn)
                        && (prompt_required || ((h.prompt_id.is_none() || prompt_settled) && !HANDING_OVER.load(Ordering::SeqCst) && h.permissions.is_empty()))
                    {
                        flush_steering_returned(h, None);
                        h.queue_gen = h.queue_gen.wrapping_add(1);
                        h.priority_next.push(msg.clone());
                        Next::PriorityNext(queue_write_for(key, h, None, None))
                    } else {
                        flush_steering_returned(h, None);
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
                match next {
                    Next::PriorityNext(write) => {
                        if let Some(w) = write.as_ref() {
                            if let Err(e) = write_queue(&sync, key, w) {
                                {
                                    let mut st = state();
                                    if let Some(h) = st.sessions.get_mut(key) {
                                        if let Some(p) = h.priority_next.iter().position(|m| m.id == msg.id) {
                                            let msg = h.priority_next.remove(p);
                                            if h.running && !turn_stopped_or_failed(&orig_turn, orig_cancel_gen, h) {
                                                queue::restore_relative(&mut h.queue, msg, &after_ids);
                                            } else if queue::is_user(&msg) && !h.returned.iter().any(|r| r.id == msg.id) {
                                                h.returned.push(msg.into_wire());
                                            }
                                            h.queue_gen = h.queue_gen.wrapping_add(1);
                                        }
                                    }
                                }
                                drop(sync);
                                notify(Change::Board);
                                bail!("Couldn't save queue state for next turn: {e:#}");
                            }
                        }
                        Next::PriorityNext(None)
                    }
                    other => {
                        note_queue_locked(&sync, key);
                        other
                    }
                }
            };
            match next {
                Next::Stopped(returned) => {
                    notify(Change::Board);
                    if returned {
                        bail!("Its turn was stopped; it was put back in the reply box.");
                    }
                    bail!("Its turn was stopped; it wasn't sent.");
                }
                Next::PriorityNext(_) => {
                    notify(Change::Board);
                    Ok(Steered { message: "Sent: its turn had just ended, so it goes next.".into(), interrupted: false })
                }
                Next::Restored(why) => {
                    notify(Change::Board);
                    bail!("{why}");
                }
                Next::SendNow => match send_held(a, key, msg.clone(), orig_cancel_gen, fallback) {
                    Ok(_) => Ok(Steered { message: "Sent: its turn had just ended, so it starts another with it.".into(), interrupted: false }),
                    Err(e) => {
                        // `send_held` transfers `h.steering` -> `h.starting_prompt` before loading,
                        // so `abandon` already recovered it if `load` failed; if `send_held` failed
                        // before starting a turn (e.g. disabled account or intervening Stop),
                        // `h.steering` is still present and we recover it here.
                        let still_held = state().sessions.get(key).is_some_and(|h| h.steering.is_some());
                        if still_held {
                            restore_non_delivered(msg, &after_ids, &orig_turn);
                        }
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
                    flush_steering_returned(h, None);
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
    use super::super::remember::{load_remembered_in, queue_write_for, Remembered};
    use super::super::tests::{heard, stand_in};
    use super::super::{begin, cancel, init_caps, key_of, queue, send, state, Hosted, STEERS, STEERS_PROMPT_REQUIRED};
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
        let _removed = {
            let mut st = state();
            st.sessions.remove(key);
            st.agents.remove(account_name)
        };
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn init_caps_gates_hosted_send_now_on_verified_version_or_explicit_capability() {
        let claude_0114 = json!({
            "agentInfo": { "name": CLAUDE_AGENT_ACP_NAME, "version": "0.114.0" },
            "_meta": { "steering": { "supported": true } }
        });
        let claude_063 = json!({
            "agentInfo": { "name": CLAUDE_AGENT_ACP_NAME, "version": "0.63.0" },
            "_meta": { "steering": { "supported": true } }
        });
        let codex_init = json!({
            "agentInfo": { "name": "@agentclientprotocol/codex-acp", "version": "1.13.1" },
            "_meta": { "steering": { "supported": true } }
        });
        let explicit_init = json!({
            "agentInfo": { "name": "custom-acp", "version": "1.0.0" },
            "_meta": { "steering": { "supported": true, "promptRequired": true } }
        });
        let claude_caps = init_caps(&claude_0114);
        let old_claude_caps = init_caps(&claude_063);
        let codex_caps = init_caps(&codex_init);
        let explicit_caps = init_caps(&explicit_init);
        assert_eq!(claude_caps.get(STEERS_PROMPT_REQUIRED), Some(&Value::Bool(true)));
        assert_eq!(claude_caps.get(STEERS_PROMPT_REQUIRED_VERIFIED), Some(&Value::Bool(true)));
        assert_eq!(old_claude_caps.get(STEERS), Some(&Value::Bool(true)));
        assert_eq!(old_claude_caps.get(STEERS_PROMPT_REQUIRED), None, "v0.63.0 ignores idleBehavior and must not pass");
        assert_eq!(codex_caps.get(STEERS), Some(&Value::Bool(true)));
        assert_eq!(codex_caps.get(STEERS_PROMPT_REQUIRED), None);
        assert_eq!(explicit_caps.get(STEERS_PROMPT_REQUIRED), Some(&Value::Bool(true)));
        assert_eq!(explicit_caps.get(STEERS_PROMPT_REQUIRED_VERIFIED), Some(&Value::Bool(true)));

        // SemVer precedence & malformed-version rejection: `0.81.2-rc.1` and `0.81.2.1` must fail,
        // while `0.81.2`, `0.81.2+build`, and `0.81.3-rc.1` pass.
        for (ver, expected) in [
            ("0.81.2", true),
            ("v0.81.2+build.7", true),
            ("0.81.3-rc.1", true),
            ("0.81.2-rc.1", false),
            ("0.81.2-rc.1+build.1", false),
            ("0.81.2.1", false),
            ("0.81.2+", false),
            ("0.81.2-", false),
        ] {
            let caps = init_caps(&json!({
                "agentInfo": { "name": CLAUDE_AGENT_ACP_NAME, "version": ver },
                "_meta": { "steering": { "supported": true } }
            }));
            assert_eq!(caps.get(STEERS_PROMPT_REQUIRED) == Some(&Value::Bool(true)), expected, "version {ver}");
        }

        // Codex with a second prompt waiting must not be steerable via hosted Send now, while aside `steer` still works.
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
    fn steer_queued_prompt_required_claims_priority_next_alone_with_mixed_authors_and_survives_cold_recovery() {
        let acct = "test-steer-priority-mixed";
        let (dir, key) = setup(acct, Harness::Claude, &steer_script("promptRequired"), claude_steer_caps());
        let hosted_path = dir.join("hosted.json");
        let (_u1, r1, _r2) = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            h.remembered = true;
            h.remembered_file = Some(hosted_path.clone());
            let _ = begin(h);
            let u1 = queue::enqueue(h, "User follow-up".into(), Some(QueueAuthor::User));
            let r1 = queue::enqueue(h, crate::send::by_codealong("Review 1"), Some(QueueAuthor::Codealong));
            let r2 = queue::enqueue(h, crate::send::by_codealong("Review 2"), Some(QueueAuthor::Codealong));
            (u1, r1, r2)
        };
        let steered = steer_queued(&account(acct, "claude"), &key, &r1.id, None).unwrap();
        assert!(!steered.interrupted, "promptRequired did not interrupt a running step");
        assert!(steered.message.contains("goes next"), "{}", steered.message);

        // Cold recovery from hosted.json must keep Review 1 in `priority_next` so it still runs
        // next and alone, ahead of the user prompt and without batching with Review 2.
        let disk = load_remembered_in(&hosted_path, 5_000);
        assert_eq!(disk.len(), 1);
        let mut reloaded = disk[0].clone().into_hosted(6_000);
        let next = queue::take_next(&mut reloaded).unwrap();
        assert_eq!(next, crate::send::by_codealong("Review 1"));
        assert!(!next.contains("Review 2"));
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn steer_queued_persists_in_flight_claim_before_write_so_cold_recovery_never_replays_it() {
        let acct = "test-steer-cold-recovery-inflight";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let saw = dir.join("saw");
        let release = dir.join("release");
        let script = format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"_session/steering"'*) : > '{}'; while [ ! -f '{}' ]; do sleep 0.02; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"outcome\":\"injected\"}}}}";; esac; done"#,
            saw.display(),
            release.display(),
        );
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let key = key_of(Harness::Claude, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = claude_steer_caps();
        let q = {
            let mut st = state();
            let mut h = Hosted { account: acct.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, running: true, remembered: true, remembered_file: Some(hosted_path.clone()), ..Default::default() };
            let _ = begin(&mut h);
            let q = queue::enqueue(&mut h, "Already sent to adapter".into(), Some(QueueAuthor::User));
            st.sessions.insert(key.clone(), h);
            q
        };
        note_queue(&key);
        let key_t = key.clone();
        let q_id = q.id.clone();
        let handle = std::thread::spawn(move || steer_queued(&account(acct, "claude"), &key_t, &q_id, None));
        let deadline = Instant::now() + Duration::from_secs(5);
        while !saw.exists() {
            assert!(Instant::now() < deadline, "steering request did not reach adapter");
            std::thread::sleep(Duration::from_millis(20));
        }
        // While adapter holds the reply, simulate a cold crash recovery from `hosted.json`.
        let disk: Vec<Remembered> = load_remembered_in(&hosted_path, 5_000);
        assert_eq!(disk.len(), 1);
        let recovered = disk[0].clone().into_hosted(6_000);
        assert!(recovered.queue.is_empty(), "in-flight steered prompt must NOT stay runnable in hosted.json");
        assert_eq!(recovered.returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["Already sent to adapter"]);

        std::fs::write(&release, b"go").unwrap();
        assert!(handle.join().unwrap().unwrap().interrupted);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn steer_queued_defers_later_returned_prompts_on_stop_until_steer_resolves_in_fifo_order() {
        let acct = "test-steer-stop-fifo";
        let dir = store::test_dir(acct);
        let saw = dir.join("saw");
        let release = dir.join("release");
        let script = format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"_session/steering"'*) : > '{}'; while [ ! -f '{}' ]; do sleep 0.02; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"outcome\":\"promptRequired\"}}}}";; esac; done"#,
            saw.display(),
            release.display(),
        );
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let key = key_of(Harness::Claude, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = claude_steer_caps();
        let (qa, _qb) = {
            let mut st = state();
            let mut h = Hosted { account: acct.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, running: true, ..Default::default() };
            let turn = begin(&mut h);
            assert!(turn.send());
            let a = queue::enqueue(&mut h, "Prompt A".into(), Some(QueueAuthor::User));
            let b = queue::enqueue(&mut h, "Prompt B".into(), Some(QueueAuthor::User));
            st.sessions.insert(key.clone(), h);
            (a, b)
        };
        let key_t = key.clone();
        let qa_id = qa.id.clone();
        let handle = std::thread::spawn(move || steer_queued(&account(acct, "claude"), &key_t, &qa_id, None));
        let deadline = Instant::now() + Duration::from_secs(5);
        while !saw.exists() {
            assert!(Instant::now() < deadline, "steering request did not reach adapter");
            std::thread::sleep(Duration::from_millis(20));
        }
        // Stop while steering A is in flight: B must NOT be exposed in `h.returned` before A resolves.
        cancel(&key).unwrap();
        assert!(state().sessions[&key].returned.is_empty(), "B must wait in deferred_returned until A resolves");
        {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            h.running = false;
            h.turn = None;
        }
        std::fs::write(&release, b"go").unwrap();
        let err = handle.join().unwrap().unwrap_err().to_string();
        assert!(err.contains("stopped"), "{err}");
        let texts: Vec<String> = state().sessions[&key].returned.iter().map(|m| m.text.clone()).collect();
        assert_eq!(texts, vec!["Prompt A", "Prompt B"], "Stop must restore [A, B] in exact FIFO order");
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
    fn steer_queued_pre_write_abort_on_settled_same_turn_promotes_priority_next() {
        let acct = "test-steer-prewrite-settled-same-turn";
        let (dir, key) = setup(acct, Harness::Claude, &steer_script("injected"), claude_steer_caps());
        // Simulate a running turn whose `session/prompt` (id 999) already settled on the wire
        // (e.g. while `run_turn_loop` applies a queued model switch on the same turn claim).
        let (r1, _u1) = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            let _ = begin(h);
            h.prompt_id = Some(999);
            let u1 = queue::enqueue(h, "User waiting".into(), Some(QueueAuthor::User));
            let r1 = queue::enqueue(h, crate::send::by_codealong("Selected review"), Some(QueueAuthor::Codealong));
            (r1, u1)
        };
        let steered = steer_queued(&account(acct, "claude"), &key, &r1.id, None).unwrap();
        assert!(!steered.interrupted);
        assert!(steered.message.contains("goes next"), "{}", steered.message);
        assert!(heard(&dir).is_empty(), "pre-write abort must not write _session/steering");
        let next = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            queue::take_next(h).unwrap()
        };
        assert_eq!(next, crate::send::by_codealong("Selected review"));
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn steer_queued_prompt_required_when_idle_transfers_starting_prompt_and_recovers_on_stop_or_error() {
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

        // Verify Stop after `send_held` claims `starting_prompt` and before `session/prompt` hits
        // the adapter recovers the prompt into `h.returned`.
        let q_stop = queue::make_as("Stop before write".into(), Some(QueueAuthor::User));
        {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            h.running = false;
            h.turn = None;
            h.returned.clear();
            let turn = begin(h);
            h.starting_prompt = Some(queue::StartingPrompt { msg: q_stop.clone(), claim: Some(turn), in_flight: false, deferred_returned: Vec::new() });
        }
        cancel(&key).unwrap();
        assert_eq!(state().sessions[&key].returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["Stop before write"]);

        // Verify failed fallback `send_held` (disabled account when unloaded) recovers the prompt
        // into `h.returned` instead of dropping it.
        let _ = std::fs::remove_file(&saw);
        let _ = std::fs::remove_file(&release);
        let q2 = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            h.running = true;
            h.loaded = true;
            h.returned.clear();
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
    fn send_now_from_reply_box_does_not_restart_stopped_session_and_marks_timeout_uncertain() {
        // Part 1: Stop between direct Send now and `promptRequired` must NOT fall through to `send_as`.
        let acct = "test-direct-sendnow-stop";
        let dir = store::test_dir(acct);
        let saw = dir.join("saw");
        let release = dir.join("release");
        let script = format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"_session/steering"'*) : > '{}'; while [ ! -f '{}' ]; do sleep 0.02; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"outcome\":\"promptRequired\"}}}}";; esac; done"#,
            saw.display(),
            release.display(),
        );
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let key = key_of(Harness::Claude, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = claude_steer_caps();
        {
            let mut st = state();
            let mut h = Hosted { account: acct.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, running: true, ..Default::default() };
            let turn = begin(&mut h);
            assert!(turn.send());
            st.sessions.insert(key.clone(), h);
        }
        let a = account(acct, "claude");
        let cfg = crate::config::Config { accounts: vec![a], ..Default::default() };
        let mut s = crate::fixtures::session(&key);
        s.harness = Harness::Claude;
        s.account = acct.into();
        s.hosted = true;
        s.live = true;
        s.status = crate::model::Status::Working;
        let board = crate::model::Board { lanes: vec![crate::fixtures::lane("/work/r", vec![s])], ..Default::default() };

        let key_t = key.clone();
        let handle = std::thread::spawn(move || crate::send::send(&board, &cfg, &key_t, "direct steer", crate::send::Sender::You, true));
        let deadline = Instant::now() + Duration::from_secs(5);
        while !saw.exists() {
            assert!(Instant::now() < deadline, "direct steering request did not reach adapter");
            std::thread::sleep(Duration::from_millis(20));
        }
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
        assert!(!state().sessions[&key].running, "direct Send now must NOT restart a stopped session");
        assert!(!heard(&dir).iter().any(|l| l.contains(r#""method":"session/prompt""#)));
        cleanup(acct, &key, &dir);

        // Part 2: Direct Send now timeout after write returns `Sent { uncertain: true }` so the
        // reply box does not restore the draft for duplicate retry.
        let acct2 = "test-direct-sendnow-timeout";
        let dir2 = store::test_dir(acct2);
        let ready2 = dir2.join("ready");
        let saw2 = dir2.join("saw");
        let script2 = format!(
            r#": > '{}'; while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; : > '{}'; done"#,
            ready2.display(),
            saw2.display(),
        );
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let key2 = key_of(Harness::Claude, acct2, "s1");
        let ag2 = stand_in(acct2, &script2, &dir2);
        *ag2.caps.lock().unwrap() = claude_steer_caps();
        state().sessions.insert(key2.clone(), Hosted { account: acct2.into(), id: "s1".into(), cwd: dir2.to_string_lossy().into_owned(), loaded: true, running: true, ..Default::default() });
        let deadline = Instant::now() + Duration::from_secs(5);
        while !ready2.exists() {
            assert!(Instant::now() < deadline, "withholding adapter did not start");
            std::thread::sleep(Duration::from_millis(20));
        }
        let sent = steer_direct(&key2, "maybe delivered", true, Duration::from_millis(250), &dir2, &dir2).unwrap().unwrap();
        assert!(sent.uncertain, "post-write timeout must return Sent {{ uncertain: true }}: {sent:?}");
        let deadline = Instant::now() + Duration::from_secs(5);
        while !saw2.exists() {
            assert!(Instant::now() < deadline, "adapter did not log steering request");
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(heard(&dir2).len(), 1);
        cleanup(acct2, &key2, &dir2);
    }

    #[test]
    fn steer_queued_timeout_does_not_requeue_uncertain_delivery() {
        let acct = "test-steer-timeout";
        let dir = store::test_dir(acct);
        let ready = dir.join("ready");
        let saw = dir.join("saw");
        let script = format!(
            r#": > '{}'; while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; : > '{}'; done"#,
            ready.display(),
            saw.display(),
        );
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let key = key_of(Harness::Claude, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = claude_steer_caps();
        let q = {
            let mut st = state();
            let mut h = Hosted { account: acct.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, running: true, ..Default::default() };
            let q = queue::enqueue(&mut h, "Uncertain delivery".into(), Some(QueueAuthor::User));
            st.sessions.insert(key.clone(), h);
            q
        };
        let deadline = Instant::now() + Duration::from_secs(5);
        while !ready.exists() {
            assert!(Instant::now() < deadline, "adapter did not start");
            std::thread::sleep(Duration::from_millis(20));
        }
        let err = steer_queued_with(&account(acct, "claude"), &key, &q.id, None, Duration::from_millis(250), &dir, &dir).unwrap_err().to_string();
        assert!(err.contains("wasn't put back in the queue"), "{err}");
        assert!(state().sessions[&key].queue.is_empty(), "uncertain post-write timeout must not auto-requeue");
        assert!(state().sessions[&key].steering.is_none());
        let deadline = Instant::now() + Duration::from_secs(5);
        while !saw.exists() {
            assert!(Instant::now() < deadline, "adapter did not observe steering write");
            std::thread::sleep(Duration::from_millis(20));
        }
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
        {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            let _ = begin(h);
        }
        let ag = state().agents[acct].clone();
        let wire = send_steer_guarded(&ag, &key, "s1", "stale steer", &Some(orig_turn), None, 0, None, true, Duration::from_secs(2), &dir, &dir);
        assert!(matches!(wire, SteerWire::PreWriteAborted));
        assert!(heard(&dir).is_empty(), "must not write _session/steering into a newer turn");
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn unwritten_and_written_steering_persist_correctly_in_hosted_json() {
        let acct = "test-steer-recoverable";
        let (dir, key) = setup(acct, Harness::Claude, "while IFS= read -r _; do :; done", claude_steer_caps());
        let held = queue::make_as("Recover me".into(), Some(QueueAuthor::User));
        {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            h.remembered = true;
            h.remembered_file = Some(dir.join("hosted.json"));
            h.steering = Some(SteerClaim { msg: held.clone(), written: false, after_ids: Vec::new(), deferred_returned: Vec::new() });
        }
        let w = queue_write_for(&key, &state().sessions[&key], None, None).unwrap();
        assert_eq!(w.queue, vec![held.clone()], "unwritten steering must stay persisted in hosted.json");
        assert!(w.returned.is_empty());
        state().sessions.get_mut(&key).unwrap().steering.as_mut().unwrap().written = true;
        let w2 = queue_write_for(&key, &state().sessions[&key], None, None).unwrap();
        assert!(w2.queue.is_empty(), "written steering must not stay in runnable hosted.json queue");
        assert_eq!(w2.returned, vec![held.to_wire()], "written user steering must stay recoverable in returned");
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
        let said = steer_direct(&key, &text, true, REQUEST_TIMEOUT, &images, &files).unwrap().unwrap();
        assert_eq!(said.message, "Sent into the turn it's taking.");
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
        let lines = heard(&dir);
        assert_eq!(lines.len(), 1);
        assert!(lines[0].contains("Prompt A"));
        cleanup(acct, &key, &dir);
    }

    fn wait_until(what: &str, secs: u64, mut cond: impl FnMut() -> bool) {
        let until = Instant::now() + Duration::from_secs(secs);
        while !cond() {
            assert!(Instant::now() < until, "timed out waiting for: {what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Fake `agy acp` script: each `session/prompt` stays open until either superseded by a newer
    /// `session/prompt` (in which case the previous one settles immediately with `end_turn`, matching
    /// `agy acp`'s `FinishSteer`/`Superseded`), `gate` appears, or `session/cancel` cancels it.
    /// Prompts containing `FAIL_STEER` fail immediately with JSON-RPC `-32603` without superseding.
    fn agy_async_script(active_file: &Path, gate: &Path) -> String {
        format!(
            r#"
parent=$$
(
    while [ ! -f '{gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
    cur=$(cat '{active}' 2>/dev/null || true)
    if [ -n "$cur" ] && [ -f '{gate}' ]; then
        rm -f '{active}'
        echo "{{\"jsonrpc\":\"2.0\",\"id\":$cur,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
    fi
) &
watcher=$!
trap 'kill $watcher 2>/dev/null || true' EXIT
while IFS= read -r line; do
    printf '%s\n' "$line" >> "$1"
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/prompt"'*FAIL_STEER*)
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{{\"code\":-32603,\"message\":\"Failed to send user message: invalid\"}}}}"
            ;;
        *'"method":"session/prompt"'*)
            if [ -f '{gate}' ]; then
                echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
            else
                prev=$(cat '{active}' 2>/dev/null || true)
                printf '%s' "$id" > '{active}'
                if [ -n "$prev" ]; then
                    echo "{{\"jsonrpc\":\"2.0\",\"id\":$prev,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
                fi
            fi
            ;;
        *'"method":"session/cancel"'*)
            cur=$(cat '{active}' 2>/dev/null || true)
            rm -f '{active}'
            if [ -n "$cur" ]; then
                echo "{{\"jsonrpc\":\"2.0\",\"id\":$cur,\"result\":{{\"stopReason\":\"cancelled\"}}}}"
            fi
            touch '{gate}'
            ;;
    esac
done
"#,
            active = active_file.display(),
            gate = gate.display()
        )
    }

    #[test]
    fn init_caps_detects_antigravity_prompt_steering_and_strips_untrusted_flag() {
        let agy_init = json!({
            "agentInfo": { "name": "Antigravity ACP Server", "version": "1.5.22" },
            "agentCapabilities": {
                "loadSession": true,
                "_meta": { "antigravity": { "tier": true } }
            }
        });
        let caps = init_caps(&agy_init);
        assert_eq!(caps.get(STEER_PROMPT), Some(&Value::Bool(true)));
        assert_eq!(caps.get(STEERS), None);

        // Name alone (e.g. older `agy acp` 1.5.x before `_meta.antigravity`) still enables it.
        let agy_name_only = json!({
            "agentInfo": { "name": "Antigravity ACP Server", "version": "1.5.0" },
            "agentCapabilities": { "loadSession": true }
        });
        assert_eq!(init_caps(&agy_name_only).get(STEER_PROMPT), Some(&Value::Bool(true)));

        // Non-Antigravity adapters cannot spoof `_steer_prompt`.
        let other = json!({
            "agentInfo": { "name": "other-acp", "version": "1.0.0" },
            "agentCapabilities": { STEER_PROMPT: true }
        });
        assert_eq!(init_caps(&other).get(STEER_PROMPT), None);
    }

    #[test]
    fn can_steer_for_prompt_mode_requires_active_prompt_id_and_supports_handed_over_meta() {
        let acct = "test-can-steer-prompt";
        let (dir, key) = setup(acct, Harness::Antigravity, "while IFS= read -r _; do :; done", json!({ STEER_PROMPT: true }));
        // Not steerable before `prompt_id` is written.
        assert!(!can_steer(&key));
        {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            h.turn = Some(Claim::already_sent());
            h.prompt_id = Some(42);
        }
        assert!(can_steer(&key));
        // Not steerable while another steer is in flight or after cancel.
        let (tx, _rx) = mpsc::channel();
        state().sessions.get_mut(&key).unwrap().superseded = Some((42, tx));
        assert!(!can_steer(&key));
        state().sessions.get_mut(&key).unwrap().superseded = None;
        state().sessions.get_mut(&key).unwrap().turn.as_ref().unwrap().mark_cancelled();
        assert!(!can_steer(&key));
        state().sessions.get_mut(&key).unwrap().turn = Some(Claim::already_sent());
        assert!(can_steer(&key));
        // Existing handed-over `agy acp` processes with `_meta.antigravity` in `caps` also work.
        *state().agents[acct].caps.lock().unwrap() = json!({ "_meta": { "antigravity": { "tier": true } } });
        assert!(can_steer(&key));
        *state().agents[acct].caps.lock().unwrap() = json!({});
        assert!(!can_steer(&key));
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn prompt_steer_queued_supersedes_active_prompt_keeps_other_queued_and_drains_after_turn() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-steer-queued";
        let dir = store::test_dir(acct);
        let active = dir.join("active");
        let gate = dir.join("gate");
        let script = agy_async_script(&active, &gate);
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        state().sessions.insert(key.clone(), Hosted { account: acct.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, ..Default::default() });
        let a = account(acct, "antigravity");

        send(&a, &key, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded", 10, || state().sessions[&key].prompt_id.is_some());
        let first_prompt_id = state().sessions[&key].prompt_id.unwrap();
        assert!(can_steer(&key));

        let q1 = send(&a, &key, "still queued", None).unwrap().queued.unwrap();
        let q2 = send(&a, &key, "steer me now", None).unwrap().queued.unwrap();
        assert_eq!(state().sessions[&key].queue.len(), 2);

        let said = steer_queued(&a, &key, &q2, None).unwrap();
        assert_eq!(said.message, "Sent into the turn it's taking.");
        assert!(said.interrupted);
        {
            let st = state();
            let h = &st.sessions[&key];
            assert!(h.running, "superseded prompt must not end the running turn");
            assert!(h.steering.is_none());
            assert!(h.superseded.is_none());
            assert!(h.prompt_id.is_some() && h.prompt_id != Some(first_prompt_id), "prompt_id should advance to the steering prompt");
            let remaining: Vec<&str> = h.queue.iter().map(|m| m.text.as_str()).collect();
            assert_eq!(remaining, vec!["still queued"], "other queued prompts must stay queued until turn ends");
            assert_eq!(h.queue[0].id, q1);
        }

        std::fs::write(&gate, "go").unwrap();
        wait_until("steered turn and queued follow-up finish", 10, || !state().sessions[&key].running);
        assert!(state().sessions[&key].queue.is_empty());
        let lines = heard(&dir);
        let texts: Vec<&str> = lines
            .iter()
            .filter_map(|l| {
                if l.contains("turn 1") { Some("turn 1") }
                else if l.contains("steer me now") { Some("steer me now") }
                else if l.contains("still queued") { Some("still queued") }
                else { None }
            })
            .collect();
        assert_eq!(texts, vec!["turn 1", "steer me now", "still queued"]);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn prompt_steer_supports_reply_box_send_now_and_consecutive_steers() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-steer-consecutive";
        let dir = store::test_dir(acct);
        let active = dir.join("active");
        let gate = dir.join("gate");
        let script = agy_async_script(&active, &gate);
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        state().sessions.insert(key.clone(), Hosted { account: acct.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, ..Default::default() });
        let a = account(acct, "antigravity");
        let cfg = crate::config::Config { accounts: vec![a.clone()], ..Default::default() };
        let mut s = crate::fixtures::session(&key);
        s.harness = Harness::Antigravity;
        s.account = acct.into();
        s.hosted = true;
        s.live = true;
        s.status = crate::model::Status::Working;
        let board = crate::model::Board { lanes: vec![crate::fixtures::lane("/work/r", vec![s])], ..Default::default() };

        send(&a, &key, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded", 10, || state().sessions[&key].prompt_id.is_some());

        // First steer from reply box (Send now).
        let r1 = crate::send::send(&board, &cfg, &key, "steer 1", crate::send::Sender::You, true).unwrap();
        assert_eq!(r1.message, "Sent into the turn it's taking.");
        assert_eq!(r1.queued, None);
        assert!(state().sessions[&key].running);
        let id_after_first = state().sessions[&key].prompt_id.unwrap();

        // Second consecutive steer from queue.
        let q2 = send(&a, &key, "steer 2", None).unwrap().queued.unwrap();
        let r2 = steer_queued(&a, &key, &q2, None).unwrap();
        assert_eq!(r2.message, "Sent into the turn it's taking.");
        assert!(state().sessions[&key].running);
        assert_ne!(state().sessions[&key].prompt_id, Some(id_after_first));

        std::fs::write(&gate, "go").unwrap();
        wait_until("turn finishes after consecutive steers", 10, || !state().sessions[&key].running);
        let lines = heard(&dir);
        assert_eq!(lines.len(), 3, "{lines:?}");
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn prompt_steer_failure_rolls_back_turn_and_restores_queued_message() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-steer-fail";
        let dir = store::test_dir(acct);
        let active = dir.join("active");
        let gate = dir.join("gate");
        let script = agy_async_script(&active, &gate);
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        state().sessions.insert(key.clone(), Hosted { account: acct.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, ..Default::default() });
        let a = account(acct, "antigravity");

        send(&a, &key, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded", 10, || state().sessions[&key].prompt_id.is_some());
        let first_prompt_id = state().sessions[&key].prompt_id.unwrap();

        let q1 = send(&a, &key, "FAIL_STEER bad prompt", None).unwrap().queued.unwrap();
        let q2 = send(&a, &key, "keep me second", None).unwrap().queued.unwrap();

        let err = steer_queued(&a, &key, &q1, None).unwrap_err().to_string();
        assert!(err.contains("Failed to send user message"), "{err}");
        {
            let st = state();
            let h = &st.sessions[&key];
            assert!(h.running, "original turn must stay running after failed steer");
            assert!(h.steering.is_none());
            assert!(h.superseded.is_none());
            assert_eq!(h.prompt_id, Some(first_prompt_id), "prompt_id must roll back to original prompt");
            let ids: Vec<&str> = h.queue.iter().map(|m| m.id.as_str()).collect();
            assert_eq!(ids, vec![q1.as_str(), q2.as_str()], "queued messages must be restored in order");
        }

        state().sessions.get_mut(&key).unwrap().queue.retain(|m| m.id != q1);
        std::fs::write(&gate, "go").unwrap();
        wait_until("original turn and remaining queue finish", 10, || !state().sessions[&key].running);
        assert!(state().sessions[&key].queue.is_empty());
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn prompt_steer_cancel_after_steer_stops_cleanly_and_returns_remaining_queue() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-steer-cancel";
        let dir = store::test_dir(acct);
        let active = dir.join("active");
        let gate = dir.join("gate");
        let script = agy_async_script(&active, &gate);
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        state().sessions.insert(key.clone(), Hosted { account: acct.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, ..Default::default() });
        let a = account(acct, "antigravity");

        send(&a, &key, "turn 1", None).unwrap();
        wait_until("turn 1 prompt_id recorded", 10, || state().sessions[&key].prompt_id.is_some());
        let q1 = send(&a, &key, "steer me", None).unwrap().queued.unwrap();
        let _q2 = send(&a, &key, "wait after", None).unwrap().queued.unwrap();

        steer_queued(&a, &key, &q1, None).unwrap();
        cancel(&key).unwrap();
        wait_until("steered turn cancels cleanly", 10, || !state().sessions[&key].running);
        {
            let st = state();
            let h = &st.sessions[&key];
            assert_eq!(h.cut_off, None);
            assert!(h.queue.is_empty());
            assert_eq!(h.returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["wait after"]);
        }
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn prompt_steer_queued_promotes_to_priority_next_when_turn_just_settled() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-steer-settled-promote";
        let (dir, key) = setup(acct, Harness::Antigravity, "while IFS= read -r _; do :; done", json!({ STEER_PROMPT: true }));
        let (q1, q2) = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            h.turn = Some(Claim::already_sent());
            h.prompt_id = None;
            (queue::enqueue(h, "first".into(), Some(QueueAuthor::User)), queue::enqueue(h, "second".into(), Some(QueueAuthor::User)))
        };
        let said = steer_queued(&account(acct, "antigravity"), &key, &q2.id, None).unwrap();
        assert!(said.message.contains("goes next"), "{}", said.message);
        assert!(!said.interrupted);
        {
            let st = state();
            let h = &st.sessions[&key];
            assert_eq!(h.priority_next.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![q2.id.as_str()]);
            assert_eq!(h.queue.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![q1.id.as_str()]);
        }
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn prompt_steer_rollback_finishes_session_when_previous_prompt_settled_concurrently() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-agy-steer-rollback-settled";
        let dir = store::test_dir(acct);
        let active = dir.join("active");
        let gate = dir.join("gate");
        let script = agy_async_script(&active, &gate);
        let key = key_of(Harness::Antigravity, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = json!({ STEER_PROMPT: true });
        let prev_turn = Claim::already_sent();
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                running: true,
                turn: Some(prev_turn),
                prompt_id: Some(99),
                since: 1000,
                ..Default::default()
            },
        );
        let (prep, msg) = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            let _ = queue::enqueue(h, "FAIL_STEER bad".into(), Some(QueueAuthor::User));
            let prep = prep_prompt_steer(h, ag.lease()).unwrap();
            let msg = h.queue.remove(0);
            h.steering = Some(SteerClaim { msg: msg.clone(), written: false, after_ids: Vec::new(), deferred_returned: Vec::new() });
            let (_, tx) = h.superseded.take().unwrap();
            let _ = tx.send(SteerSignal::PreviousSettled(Ok(json!({ "stopReason": "end_turn" }))));
            prep.new_turn.mark_cancelled();
            (prep, msg)
        };
        let text = msg.text.clone();
        let err = finish_prompt_steer(&key, &text, prep, Some((msg, Vec::new())), REQUEST_TIMEOUT, &crate::attachments::images_dir(), &crate::attachments::files_dir())
            .unwrap_err()
            .to_string();
        assert!(err.contains("stopping"), "{err}");
        wait_until("previous turn finishes cleanly via Settled fallback", 10, || !state().sessions[&key].running);
        {
            let st = state();
            let h = &st.sessions[&key];
            assert!(h.steering.is_none());
            assert_eq!(h.returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["FAIL_STEER bad"]);
        }
        std::fs::write(&gate, "go").unwrap();
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn send_held_when_another_turn_starts_preserves_id_and_writes_single_copy() {
        let acct = "test-send-held-raced-running";
        let (dir, key) = setup(acct, Harness::Claude, "while IFS= read -r _; do :; done", claude_steer_caps());
        let hosted_path = dir.join("hosted.json");
        let a = account(acct, "claude");
        let orig = queue::make_as("Held prompt".into(), Some(QueueAuthor::User));
        {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            h.remembered = true;
            h.remembered_file = Some(hosted_path.clone());
            h.since = 1000;
            // Another turn is already running while `h.steering` holds the unwritten prompt.
            h.running = true;
            h.steering = Some(SteerClaim { msg: orig.clone(), written: false, after_ids: Vec::new(), deferred_returned: Vec::new() });
        }
        let sent = send_held(&a, &key, orig.clone(), 0, None).unwrap();
        assert_eq!(sent.queued.as_deref(), Some(orig.id.as_str()), "must preserve original HeldPrompt ID");
        {
            let st = state();
            let h = &st.sessions[&key];
            assert!(h.steering.is_none());
            assert_eq!(h.queue, vec![orig.clone()]);
        }
        // Disk write must contain the prompt exactly once under its original ID, and cold recovery
        // from that file must yield a single runnable copy.
        let saved: Vec<Remembered> = load_remembered_in(&hosted_path, 2000);
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].queue, vec![orig.clone()], "must not duplicate prompt on disk");
        let recovered = saved[0].clone().into_hosted(2000);
        assert_eq!(recovered.queue, vec![orig]);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn stop_after_turn_already_idle_blocks_delayed_direct_and_queued_steer_fallbacks() {
        for (tag, outcome) in [("pr", "promptRequired"), ("failed", "failed")] {
            let acct = format!("test-stop-idle-direct-{tag}");
            let dir = store::test_dir(&acct);
            let saw = dir.join("saw");
            let gate = dir.join("gate");
            let script = format!(
                r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"_session/steering"'*) touch '{}'; while [ ! -f '{}' ]; do sleep 0.02; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"outcome\":\"{outcome}\"}}}}";; *'"method":"session/prompt"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
                saw.display(),
                gate.display(),
            );
            let _ = super::super::NOTIFY.set(Box::new(|_| {}));
            let key = key_of(Harness::Claude, &acct, "s1");
            let ag = stand_in(&acct, &script, &dir);
            *ag.caps.lock().unwrap() = claude_steer_caps();
            let orig_turn = Claim::already_sent();
            state().sessions.insert(
                key.clone(),
                Hosted { account: acct.clone(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, running: true, turn: Some(orig_turn), ..Default::default() },
            );
            let a = account(&acct, "claude");
            let cfg = crate::config::Config { accounts: vec![a], ..Default::default() };
            let mut s = crate::fixtures::session(&key);
            s.harness = Harness::Claude;
            s.account = acct.clone();
            s.hosted = true;
            s.live = true;
            s.status = crate::model::Status::Working;
            let board = crate::model::Board { lanes: vec![crate::fixtures::lane("/work/r", vec![s])], ..Default::default() };
            let key_bg = key.clone();
            let t = std::thread::spawn(move || crate::send::send(&board, &cfg, &key_bg, "Do not restart after stop", crate::send::Sender::You, true));
            wait_until("adapter saw direct steer", 5, || saw.exists());
            // Original turn finishes cleanly BEFORE Stop arrives on the loaded idle session.
            {
                let mut st = state();
                let h = st.sessions.get_mut(&key).unwrap();
                h.running = false;
                h.turn = None;
            }
            cancel(&key).unwrap();
            assert_eq!(state().sessions[&key].cancelling, 0, "cancel completed on idle session");
            std::fs::write(&gate, "go").unwrap();
            let err = t.join().unwrap().unwrap_err().to_string();
            assert!(err.contains("stopped"), "{tag}: {err}");
            assert!(!heard(&dir).iter().any(|l| l.contains("\"session/prompt\"")), "{tag}: must not restart stopped session: {:?}", heard(&dir));
            cleanup(&acct, &key, &dir);
        }

        // Same race for queued steering (`steer_queued`): turn finishes cleanly, Stop completes
        // while idle (`h.cancelling == 0`), then delayed `promptRequired` arrives.
        let acct = "test-stop-idle-queued";
        let dir = store::test_dir(acct);
        let saw = dir.join("saw");
        let gate = dir.join("gate");
        let script = format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"_session/steering"'*) touch '{}'; while [ ! -f '{}' ]; do sleep 0.02; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"outcome\":\"promptRequired\"}}}}";; *'"method":"session/prompt"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            saw.display(),
            gate.display(),
        );
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let key = key_of(Harness::Claude, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = claude_steer_caps();
        let orig_turn = Claim::already_sent();
        state().sessions.insert(
            key.clone(),
            Hosted { account: acct.into(), id: "s1".into(), cwd: dir.to_string_lossy().into_owned(), loaded: true, running: true, turn: Some(orig_turn), ..Default::default() },
        );
        let qa = queue::enqueue(state().sessions.get_mut(&key).unwrap(), "Queued prompt".into(), Some(QueueAuthor::User));
        let a = account(acct, "claude");
        let key_bg = key.clone();
        let id_bg = qa.id.clone();
        let t = std::thread::spawn(move || steer_queued(&a, &key_bg, &id_bg, None));
        wait_until("adapter saw queued steer", 5, || saw.exists());
        {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            h.running = false;
            h.turn = None;
        }
        cancel(&key).unwrap();
        assert_eq!(state().sessions[&key].cancelling, 0);
        std::fs::write(&gate, "go").unwrap();
        let err = t.join().unwrap().unwrap_err().to_string();
        assert!(err.contains("stopped"), "{err}");
        assert!(!heard(&dir).iter().any(|l| l.contains("\"session/prompt\"")), "must not restart stopped session: {:?}", heard(&dir));
        assert_eq!(state().sessions[&key].returned.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["Queued prompt"]);
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn steer_queued_prompt_required_priority_next_surfaces_write_failure() {
        let acct = "test-steer-prio-write-fail";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let saw = dir.join("saw");
        let gate = dir.join("gate");
        let script = format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"_session/steering"'*) touch '{}'; while [ ! -f '{}' ]; do sleep 0.02; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"outcome\":\"promptRequired\"}}}}";; esac; done"#,
            saw.display(),
            gate.display(),
        );
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let key = key_of(Harness::Claude, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = claude_steer_caps();
        let orig_turn = Claim::already_sent();
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                running: true,
                turn: Some(orig_turn),
                since: 1000,
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        let (user_msg, review, review2) = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            let user_msg = queue::enqueue(h, "User waiting".into(), Some(QueueAuthor::User));
            let review = queue::enqueue(h, crate::send::by_codealong("Automated PR review 1"), Some(QueueAuthor::Codealong));
            let review2 = queue::enqueue(h, crate::send::by_codealong("Automated PR review 2"), Some(QueueAuthor::Codealong));
            (user_msg, review, review2)
        };
        let a = account(acct, "claude");
        let key_bg = key.clone();
        let id_bg = review.id.clone();
        let t = std::thread::spawn(move || steer_queued(&a, &key_bg, &id_bg, None));
        wait_until("pre-write persisted and adapter saw steer", 5, || saw.exists());
        // Sabotage `hosted.json` ONLY after the pre-write succeeded by replacing it with a directory.
        let _ = std::fs::remove_file(&hosted_path);
        std::fs::create_dir_all(&hosted_path).unwrap();
        std::fs::write(&gate, "go").unwrap();
        let err = t.join().unwrap().unwrap_err().to_string();
        assert!(err.contains("Couldn't save queue state"), "must surface persistence failure after promptRequired: {err}");
        {
            let st = state();
            let h = &st.sessions[&key];
            assert!(h.priority_next.is_empty(), "failed write must undo move into priority_next");
            let ids: Vec<&str> = h.queue.iter().map(|m| m.id.as_str()).collect();
            assert_eq!(ids, vec![user_msg.id.as_str(), review.id.as_str(), review2.id.as_str()], "must restore prompt at its original position in queue");
        }
        cleanup(acct, &key, &dir);
    }

    #[test]
    fn stop_while_steering_middle_prompt_preserves_exact_order_in_snapshot_and_returned() {
        let acct = "test-stop-steer-middle-order";
        let dir = store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let saw = dir.join("saw");
        let gate = dir.join("gate");
        let script = format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> "$1"; id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"_session/steering"'*) touch '{}'; while [ ! -f '{}' ]; do sleep 0.02; done; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"outcome\":\"promptRequired\"}}}}";; esac; done"#,
            saw.display(),
            gate.display(),
        );
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let key = key_of(Harness::Claude, acct, "s1");
        let ag = stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = claude_steer_caps();
        let orig_turn = Claim::already_sent();
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                running: true,
                turn: Some(orig_turn),
                since: 1000,
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        let (_qa, qb, _qc) = {
            let mut st = state();
            let h = st.sessions.get_mut(&key).unwrap();
            let qa = queue::enqueue(h, "First A".into(), Some(QueueAuthor::User));
            let qb = queue::enqueue(h, "Middle B".into(), Some(QueueAuthor::User));
            let qc = queue::enqueue(h, "Last C".into(), Some(QueueAuthor::User));
            (qa, qb, qc)
        };
        let a = account(acct, "claude");
        let key_bg = key.clone();
        let id_bg = qb.id.clone();
        let t = std::thread::spawn(move || steer_queued(&a, &key_bg, &id_bg, None));
        wait_until("adapter saw middle steer", 5, || saw.exists());
        cancel(&key).unwrap();
        // While B is still in flight, A and C wait in `deferred_returned`, and the on-disk
        // recovery snapshot must already merge them in exact `[A, B, C]` order.
        {
            let st = state();
            assert!(st.sessions[&key].returned.is_empty(), "later prompts wait until B resolves");
        }
        let saved: Vec<Remembered> = load_remembered_in(&hosted_path, 2000);
        let snap_texts: Vec<&str> = saved[0].returned.iter().map(|m| m.text.as_str()).collect();
        assert_eq!(snap_texts, vec!["First A", "Middle B", "Last C"], "recovery snapshot must keep [A, B, C]");

        std::fs::write(&gate, "go").unwrap();
        let err = t.join().unwrap().unwrap_err().to_string();
        assert!(err.contains("stopped"), "{err}");
        let returned_texts: Vec<String> = state().sessions[&key].returned.iter().map(|m| m.text.clone()).collect();
        assert_eq!(returned_texts, vec!["First A", "Middle B", "Last C"], "Stop + promptRequired must restore [A, B, C]");
        cleanup(acct, &key, &dir);
    }
}
