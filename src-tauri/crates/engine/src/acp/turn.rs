//! A hosted session's turn, from the claim on it to its end. `begin` marks a turn begun, so a
//! send from then on queues behind it; `run_turn` (or `resume_turn`, for a prompt handed over
//! from the previous server build) runs it on a thread of its own through `run_turn_loop`, which
//! writes each prompt while its claim holds, waits for the agent's answer, clears what the turn
//! set (`finish_turn_fields`) and goes on to the queued switches and prompts. `abandon` puts back
//! a turn that never ran because its session couldn't be picked up.

use std::sync::mpsc::Receiver;
use std::sync::Arc;
#[cfg(test)]
use std::time::Duration;

use anyhow::Result;
use serde_json::{json, Value};

use super::{apply_queued_switch, handover, lock_turn_sync, lost, next_note_id, note_queue, note_turn, notify, options, permissions, prompt_blocks_in, queue, ready_model, release, remember, retire_if_stale, state, steer, watch_stopped, Agent, Change, Claim, Hosted, Phase, QueueAuthor, Stream, TurnMark};
use crate::rpc;
use crate::util::now_ms;

/// Marks the session's turn begun, for whoever runs it (`run_turn`): a send from then on queues
/// behind it, while the session is still being picked up in the process too. Returns the turn's
/// claim on its prompt.
pub(super) fn begin(h: &mut Hosted) -> Claim {
    let turn = Claim::default();
    h.set_phase(Phase::PromptTurn);
    h.autonomous_busy = false;
    h.close_after_turn = false;
    h.turn = Some(turn.clone());
    h.turn_author = None;
    h.prompt_id = None;
    // After the last turn's begin, cut-off, cancel and end, within a millisecond too (`note_turn`).
    h.since = next_note_id(h, now_ms().max(h.cut_off.map_or(0, |c| c.saturating_add(1))));
    (h.error, h.turn_switch_err, h.cut_off) = (None, None, None);
    h.cut_off_shown = None;
    h.not_cut_off = None;
    h.carry_on_aborted = false;
    h.text.clear();
    (h.tool, h.calls) = (None, Default::default());
    turn
}

/// A turn `begin` marked that never ran, because the session couldn't be picked up: the session
/// is as it was (`was`: when its last turn ended, how, and whether it was cut off, so a carry-on
/// that couldn't pick it up is tried again, reconnect.rs), and what was sent meanwhile goes too,
/// which its error says. A turn stopped meanwhile has ended already, and is left as Stop left it.
pub(super) fn abandon(key: &str, turn: &Claim, was: (i64, Option<String>, Option<i64>, Option<i64>), e: &anyhow::Error) {
    abandon_with(key, turn, was, None, e);
}

pub(super) fn abandon_with(key: &str, turn: &Claim, was: (i64, Option<String>, Option<i64>, Option<i64>), cut_restore: Option<((Option<i64>, Option<i64>), Option<i64>, Option<i64>)>, e: &anyhow::Error) {
    let mut queue_changed = false;
    let mut st = state();
    let account = st.sessions.get(key).map(|h| h.account.clone());
    // Check ownership, stop the claim, and restore state under one `state()` lock so Stop cannot
    // observe a stopped claim while `h.turn` is still set and enter the dispatched-turn path.
    let abandoned = if let Some(h) = st.sessions.get_mut(key).filter(|h| h.turn.as_ref().is_some_and(|t| t.is(turn))) {
        if !turn.stop() {
            false
        } else if h.adopting && !h.held && h.loading <= 1 && h.queue.is_empty() && h.permissions.is_empty() {
            st.sessions.remove(key);
            true
        } else {
            h.set_phase(Phase::Idle);
            h.turn_author = None;
            (h.turn, h.prompt_id, h.pending_model, h.pending_effort, h.inherited_switch, h.succeeded_switch, h.after_prompt_switch, h.inherited_applying, h.turn_switch_err, h.recovering_cut) = (None, None, None, None, (None, None), (None, None), None, false, None, None);
            (h.since, h.error, h.cut_off, h.not_cut_off) = was;
            if let Some(((was_claimed, was_claimed_turn), was_shown, fallback_cut)) = cut_restore {
                (h.claimed_cut, h.claimed_cut_turn) = (was_claimed, was_claimed_turn);
                if h.cut_off.is_none() && h.loaded {
                    h.cut_off = fallback_cut;
                    h.cut_off_shown = fallback_cut;
                } else {
                    h.cut_off_shown = was_shown;
                }
            }
            let (had, returned) = queue::return_all(h, queue::unread::Ended::Failed);
            if had {
                queue_changed = true;
                let tail = if returned { "What was sent while it was being picked up wasn't sent and was put back in the reply box." } else { "What was sent while it was being picked up wasn't sent either." };
                h.error = Some(format!("{e:#} {tail}"));
            }
            true
        }
    } else {
        false
    };
    drop(st);
    if !abandoned { return; }
    handover::clear_active_idle_dispatch_for_turn(key, turn);
    if queue_changed { note_queue(key); }
    notify(Change::Board);
    if let Some(account) = account {
        retire_if_stale(&account);
    }
}

/// Runs a turn `begin` marked on a thread of its own, then any queued model/effort switches and
/// the next queued prompt, until the queue is empty or a turn fails. Each prompt goes only while
/// its turn's claim holds: a turn stopped first was ended by whoever stopped it, and one ended
/// without it (its process stopped) may have been followed by another, so neither is touched
/// here. Each is noted in hosted.json while it runs (`note_turn`), and one whose process ends
/// under it is cut off, left noted.
pub(super) enum TurnStart {
    Prompt(String, Option<QueueAuthor>, Claim),
    Resumed(Claim, u64, Receiver<rpc::Answer>, i64, Option<steer::SteerHandoff>),
    Settled(Claim, i64, Result<Value>),
}
#[cfg(test)]
pub(super) fn run_turn(ag: Arc<Agent>, key: String, text: String, turn: Claim) { run_turn_as(ag, key, text, None, turn); }
pub(super) fn run_turn_as(ag: Arc<Agent>, key: String, text: String, author: Option<QueueAuthor>, turn: Claim) { run_turn_loop(ag, key, Some(TurnStart::Prompt(text, author, turn))); }
/// Resumes waiting on an in-flight `session/prompt` handed over from the previous server build
/// (`acp/handover.rs`), then runs any queued switches and prompts as `run_turn` does.
pub(super) fn resume_turn(ag: Arc<Agent>, key: String, turn: Claim, req_id: u64, rx: Receiver<rpc::Answer>, began: i64, handoff: Option<steer::SteerHandoff>) {
    run_turn_loop(ag, key, Some(TurnStart::Resumed(turn, req_id, rx, began, handoff)));
}

/// Clears per-turn fields on `h` once its `session/prompt` finishes, returning `(cut_mid_work,
/// paused_cut, queue_changed)`.
pub(super) fn finish_turn_fields(h: &mut Hosted, turn: &Claim, r: &Result<Value>, cut: bool, began: Option<i64>, now: i64) -> (bool, bool, bool) {
    let (cut_mid_work, paused_cut) = (cut && h.permissions.is_empty() && !turn.is_cancelled(), cut && !(h.permissions.is_empty() && !turn.is_cancelled()));
    if cut_mid_work { (h.cut_off, h.cut_off_shown, h.not_cut_off, h.claimed_cut, h.claimed_cut_turn) = (began, None, None, None, None); } else if paused_cut { h.not_cut_off = Some(h.not_cut_off.map_or(now, |was| was.max(now))); }
    if cut { (h.pending_model, h.pending_effort, h.inherited_switch, h.succeeded_switch, h.after_prompt_switch, h.inherited_applying) = (None, None, (None, None), (None, None), None, false); }
    (h.prompt_id, h.tool, h.calls, h.recovering_cut, h.carry_on_aborted, h.unflushed_pause) = (None, None, Default::default(), None, false, None);
    h.turn_author = None;
    permissions::clear_for_turn(h, turn, cut);
    h.text.clear();
    h.error = match r {
        Ok(v) => match v.get("stopReason").and_then(Value::as_str) {
            Some("refusal") => Some("The agent refused.".into()),
            Some("max_tokens") => Some("The reply ran out of room.".into()),
            _ => None,
        },
        Err(e) => Some(format!("{e:#}")),
    };
    if let Some(se) = h.turn_switch_err.take() {
        match h.error.as_mut() {
            Some(e) => { e.push(' '); e.push_str(&se); }
            None => h.error = Some(se),
        }
    }
    let stop_reason = r.as_ref().ok().and_then(|v| v.get("stopReason")).and_then(Value::as_str);
    if stop_reason == Some("cancelled") { turn.mark_cancelled(); }
    let failed_outcome = r.is_err() || matches!(stop_reason, Some("refusal" | "max_tokens" | "cancelled"));
    if failed_outcome { h.after_prompt_switch = None; }
    let queue_changed = h.unflushed_queue | steer::flush_steer_recovery(h) | (failed_outcome && queue::return_on_error(h));
    (cut_mid_work, paused_cut, queue_changed)
}
pub(super) type TurnStepOutcome = (String, Claim, Option<i64>, Option<u64>, Result<Value>);

fn run_turn_step(ag: &Arc<Agent>, key: &str, step: TurnStart) -> Option<TurnStepOutcome> {
    match step {
        TurnStart::Resumed(turn, req_id, rx, began, handoff) => {
            let id = state().sessions.get(key).map(|h| h.id.clone()).unwrap_or_default();
            let raw = ag.client.finish_request(req_id, rx, None);
            let r = match handoff { Some(h) => h.on_settled(ag, raw)?, None => raw.map_err(|e| ag.failure("session/prompt", e)) };
            Some((id, turn, Some(began), Some(req_id), r))
        }
        TurnStart::Settled(turn, began, result) => {
            Some((state().sessions.get(key).map(|h| h.id.clone()).unwrap_or_default(), turn, Some(began), None, result))
        }
        TurnStart::Prompt(text, author, turn) => {
            let sent = send_prompt(ag, key, &text, author, turn)?;
            if sent.4.as_ref().is_err_and(lost::not_held) { lost::send_again(ag, key, &text, author, sent) } else { Some(sent) }
        }
    }
}

/// Writes a turn's prompt while its claim holds, and waits for the agent's answer. None when it
/// never went: the turn was stopped first, or a held prompt put back in its place.
pub(super) fn send_prompt(ag: &Agent, key: &str, text: &str, author: Option<QueueAuthor>, turn: Claim) -> Option<TurnStepOutcome> {
    let (id, began) = {
        let st = state();
        let h = st.sessions.get(key);
        (h.map(|h| h.id.clone()).unwrap_or_default(), h.filter(|h| h.turn.as_ref().is_some_and(|t| t.is(&turn))).map(|h| h.since))
    };
    ready_model(ag, key, &id, &turn);
    let Ok(Some(is_held)) = queue::mark_starting_in_flight(key, &turn, began, Some((text, author))) else { return None };
    let prompt = prompt_blocks_in(text, ag.can("image"), &crate::attachments::images_dir(), &crate::attachments::files_dir());
    let (turn_hook, sent_at) = (turn.clone(), now_ms());
    let started = ag.client.try_start_request_if_watched("session/prompt", json!({ "sessionId": id, "prompt": prompt }), None, Box::new(move |ans| turn_hook.mark_settled_from_answer(ans)), || turn.try_send(is_held));
    let Some(started) = started else {
        if !queue::repark_blocked_starting(key, &turn, began) { if let Some(b) = began { note_turn(key, b, TurnMark::Done); } }
        return None;
    };
    let (req_id_opt, r) = match started {
        Ok((req_id, rx)) => {
            queue::resolve_starting_sent(key, &turn, req_id, sent_at);
            (Some(req_id), ag.client.finish_request(req_id, rx, None).map_err(|e| ag.failure("session/prompt", e)))
        }
        Err((e, wrote_any)) => {
            let err = ag.failure("session/prompt", e);
            if !wrote_any && queue::resolve_starting_failed_zero_byte_recovery(key, &turn, began, &err) { return None; }
            queue::resolve_starting_failed(key, &turn);
            (None, Err(err))
        }
    };
    Some((id, turn, began, req_id_opt, r))
}

pub(super) fn run_turn_loop(ag: Arc<Agent>, key: String, mut entry: Option<TurnStart>) {
    std::thread::spawn(move || {
        let account = ag.account.clone();
        loop {
            let Some(step) = entry.take() else {
                drop(ag);
                retire_if_stale(&account);
                return;
            };
            let Some((id, turn, began, req_id_opt, mut r)) = run_turn_step(&ag, &key, step) else {
                drop(ag);
                retire_if_stale(&account);
                return;
            };
            #[cfg(test)]
            if let Some(gate) = remember::take_pause_after_prompt(&key) { let _ = gate.recv_timeout(Duration::from_secs(10)); }
            // Process ended mid-work unless the reader's `AnswerHook` already settled this claim.
            let closed = r.is_err() && ag.client.is_closed() && !turn.is_settled();
            // Or the session's own process did, its agent and the agent's other sessions going on.
            let cut = closed || lost::ended_under(&ag, &key, &id, &mut r);
            // Clear `prompt_id` as soon as `session/prompt` settles, before any post-turn
            // model/effort switch, so hand-over knows the prompt RPC is done. If a prompt-based
            // steer superseded this request, notify the steer caller and exit.
            {
                let mut st = state();
                match st.sessions.get_mut(&key) {
                    Some(h) if h.turn.as_ref().is_some_and(|t| t.is(&turn)) => {
                        h.prompt_id = None;
                        turn.mark_settled_from_result(&r, cut);
                        if !cut { h.set_phase(Phase::PostTurnSwitch); }
                    }
                    Some(h) => {
                        let persist = steer::notify_superseded(h, &turn, req_id_opt, r) || h.unflushed_queue || remember::has_unflushed_queue(&key);
                        drop(st);
                        if persist { note_queue(&key); }
                        #[cfg(test)]
                        remember::signal_lost_turn(&key);
                        return;
                    }
                    None => return,
                }
            }
            // Before publishing `cut_off`, ensure the closed adapter and its workers are aborted and
            // verified gone; if `abort()` times out, hand off to the reaper and withhold `cut_off`.
            if closed && !ag.client.is_terminated() && !ag.client.abort() { watch_stopped(&account, &ag); }
            // If the server is handing adapters over right as this turn's response arrived, finish
            // recording this turn's result and leave any queued switches/prompts for the new server.
            if handover::is_handing_over_account(&account) {
                let sync = lock_turn_sync();
                let (cut_mid_work, paused_cut, mark_began, ended_at, queue_changed) = {
                    let mut st = state();
                    let Some(h) = st.sessions.get_mut(&key).filter(|h| h.turn.as_ref().is_some_and(|t| t.is(&turn))) else { return };
                    let now = now_ms();
                    let (mut cut_mid_work, mut paused_cut, queue_changed) = finish_turn_fields(h, &turn, &r, cut, began, now);
                    let (mut mark_began, mut ended_at) = (began, now);
                    if closed && cut_mid_work && !(ag.client.is_terminated() && ag.client.workers_verified()) { let (bid, bat) = handover::apply_recovery_block(h, now); (cut_mid_work, paused_cut, mark_began, ended_at) = (false, true, Some(bid), bat); }
                    h.set_phase(Phase::Idle);
                    (h.turn, h.since, h.succeeded_switch) = (None, now, (None, None));
                    (cut_mid_work, paused_cut, mark_began, ended_at, queue_changed)
                };
                remember::persist_turn_end(&sync, &key, queue_changed, cut_mid_work, paused_cut, mark_began, ended_at);
                return;
            }
            // Apply any model/effort switches queued during the turn while `h.running` is still
            // true, before either starting the next queued prompt or returning to idle.
            let mut pre_switch_queue_note: Option<&'static str> = None;
            let (sync, next, deferred_close, deferred_dispatch, cut_mid_work, paused_cut, mark_began, ended_at, queue_changed) = loop {
                let pending = if cut || crate::procs::is_cleanup_blocked(&account) {
                    None
                } else {
                    let owned = state().sessions.get(&key).is_some_and(|h| h.turn.as_ref().is_some_and(|t| t.is(&turn)));
                    if !owned { drop(ag); retire_if_stale(&account); return; }
                    options::take_pending_switch(&key, &turn)
                };
                if let Some(pending) = pending {
                    if let Some(note) = remember::drain_failed_before_switch(&key, &turn, &r, cut, began) {
                        if pre_switch_queue_note.is_none() || note.contains("reply box") {
                            pre_switch_queue_note = Some(note);
                        }
                    }
                    let _ = apply_queued_switch(&ag, &key, &id, &turn, pending);
                    continue;
                }
                #[cfg(test)]
                if let Some(h) = state().sessions.get_mut(&key) {
                    h.switch_loop_idle_checks += 1;
                }
                let sync = lock_turn_sync();
                let mut st = state();
                let Some(h) = st.sessions.get_mut(&key).filter(|h| h.turn.as_ref().is_some_and(|t| t.is(&turn))) else {
                    drop(st);
                    drop(sync);
                    drop(ag);
                    retire_if_stale(&account);
                    return;
                };
                let cleanup_blocked = crate::procs::is_cleanup_blocked(&account);
                if !cut && !cleanup_blocked && (h.pending_model.is_some() || h.pending_effort.is_some()) {
                    drop(st);
                    drop(sync);
                    continue;
                }
                let now = now_ms();
                let (mut cut_mid_work, mut paused_cut, queue_changed) = finish_turn_fields(h, &turn, &r, cut, began, now);
                let (mut mark_began, mut ended_at) = (began, now);
                if closed && cut_mid_work && !(ag.client.is_terminated() && ag.client.workers_verified()) { let (bid, bat) = handover::apply_recovery_block(h, now); (cut_mid_work, paused_cut, mark_began, ended_at) = (false, true, Some(bid), bat); }
                if let (Some(note), Some(e)) = (pre_switch_queue_note.take(), h.error.as_mut()) {
                    if !e.ends_with(note) { e.push_str(note); }
                }
                let promo_blocked = cleanup_blocked || !h.permissions.is_empty() || h.autonomous_busy;
                let next_claim = Claim::default();
                let (next, deferred_close, deferred_dispatch) = if let Some(text) = (h.cancelling == 0 && !promo_blocked).then(|| queue::take_next_for(h, Some(next_claim.clone()))).flatten() {
                    let next_since = next_note_id(h, now);
                    h.since = next_since;
                    h.set_phase(Phase::PromptTurn);
                    h.turn_author = None;
                    (h.cut_off, h.not_cut_off) = (None, None);
                    h.turn = Some(next_claim.clone());
                    (Some((text, None, next_claim, next_since)), None, handover::IdleAction::None)
                } else {
                    h.set_phase(Phase::Idle);
                    (h.turn, h.since, h.inherited_switch, h.succeeded_switch) = (None, now, (None, None), (None, None));
                    let close = release::claim_deferred_close(&mut st, &key, 0);
                    let dispatch = handover::defer_blocked_turn_followup(&mut st, &key, promo_blocked);
                    (None, close, dispatch)
                };
                break (sync, next, deferred_close, deferred_dispatch, cut_mid_work, paused_cut, mark_began, ended_at, queue_changed);
            };
            if let Some((_, _, _, next_since)) = next.as_ref().filter(|_| !cut_mid_work && !paused_cut) {
                // Commit the next queued/priority turn as active right away so a crash before
                // `mark_starting_in_flight` never observes `turn: None` on disk and drops an
                // automated priority prompt.
                let w = state().sessions.get(&key).and_then(|h| remember::queue_write_for(&key, h, None, None));
                let _ = remember::commit_turn_start(&sync, &key, w.as_ref(), Some(*next_since));
            } else {
                remember::persist_turn_end(&sync, &key, queue_changed, cut_mid_work, paused_cut, mark_began, ended_at);
            }
            drop(sync);
            notify(Change::Stream(Stream { key: key.clone(), text: String::new(), tool: None }));
            notify(Change::Board);
            match next {
                Some((text, author, next_claim, _)) => {
                    entry = Some(TurnStart::Prompt(text, author, next_claim));
                }
                None => {
                    drop(ag);
                    if let Some((ag_close, id)) = deferred_close {
                        if let Err(e) = release::finish_close(&ag_close, &key, &id) {
                            eprintln!("codealong: couldn't close {key} after turn: {e:#}");
                        }
                    } else {
                        retire_if_stale(&account);
                        handover::execute_idle_action(deferred_dispatch);
                    }
                    return;
                }
            }
        }
    });
}
