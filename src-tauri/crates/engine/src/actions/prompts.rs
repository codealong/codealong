//! Conversation pages, live stream, pending asks, prompt sending, suggestions, and tagging.

use super::*;

/// A page of the conversation, from its own record (transcript.rs): the newest without
/// `before`, else what came before it. Read back past a copy's start, the sessions it was copied
/// from are held to the asker's boundary groups as the session is (`boundary_may`).
pub(super) fn page(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Page = c.read()?;
    let (board, archived) = engine.snapshot();
    let cfg = cfg()?;
    // Whether every session it's read from could be from outside the groups (`MAY_KEEP`).
    let outside = std::cell::Cell::new(true);
    let may_read = |key: &str| {
        outside.set(outside.get() && boundary_may_read_in(&cfg, &board, &archived, &From::Device, key).is_ok());
        boundary_may_read_in(&cfg, &board, &archived, c.from, key)
    };
    let page = to_value(transcript::page_with(&board, &archived, &cfg, c.session()?, p.before, 60, may_read).map_err(words)?)?;
    read_here(engine, c, &board, &archived)?;
    Ok(say_may_keep(page, c.from, outside.get()))
}

/// A window here read a conversation, and is told as it grows (reading.rs).
fn read_here(engine: &Handle, c: &Call, board: &crate::model::Board, archived: &crate::archived::ArchivedIndex) -> Result<(), String> {
    let key = c.session()?;
    if matches!(c.from, From::Here) {
        let continues = board.session(key).or_else(|| archived.get(key)).and_then(|(_, s)| s.continues.as_deref());
        crate::reading::note(engine, key, continues);
    }
    Ok(())
}

/// What it said and did after `after`, as it goes on.
pub(super) fn newer(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Newer = c.read()?;
    let (board, archived) = engine.snapshot();
    let cfg = cfg()?;
    let page = to_value(transcript::newer_with(&board, &archived, &cfg, c.session()?, p.after).map_err(words)?)?;
    read_here(engine, c, &board, &archived)?;
    Ok(say_may_keep(page, c.from, boundary_may_read_in(&cfg, &board, &archived, &From::Device, c.session()?).is_ok()))
}

/// Full output of a single clipped tool call at `(cursor, n)`, loaded on demand when expanded.
pub(super) fn tool_output(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::ToolOutput = c.read()?;
    let (board, archived) = engine.snapshot();
    let cfg = cfg()?;
    let may_read = |key: &str| boundary_may_read_in(&cfg, &board, &archived, c.from, key);
    to_value(transcript::tool_output_with(&board, &archived, &cfg, c.session()?, p.cursor, p.n, may_read).map_err(words)?)
}

/// What it waits on you to allow, when Codealong can answer for it (`Adapter::pending`).
pub(super) fn pending(engine: &Handle, c: &Call) -> Result<Value, String> {
    to_value(pending_of(engine, c.session()?)?)
}

/// What the session `key` waits on you for: a terminal run, a move confirmation, its harness, or
/// else an ask to read past a boundary group or a held wake, with any messages held by Codealong's
/// outbox (`Pending::held`) attached.
pub(super) fn pending_of(engine: &Handle, key: &str) -> Result<Option<api::Pending>, String> {
    pending_of_for(engine, key, None)
}

fn pending_of_for(engine: &Handle, key: &str, intended_aside: Option<&str>) -> Result<Option<api::Pending>, String> {
    let mut pending = if let Some(asked) = crate::terminal::of_session(key) {
        let terminal = engine.read(|b| crate::launch::terminal_name(&b.apps.terminal_id));
        Some(crate::terminal::pending(&asked, &terminal))
    } else if let Some(asked) = crate::agentmove::pending_for(key) {
        Some(asked)
    } else if acp::hosts(key) {
        aside::hosted_pending_for(engine, key, intended_aside)?
    } else {
        let (cfg, board) = (cfg()?, engine.board());
        let (s, account) = harness::find(&board, &cfg, key).map_err(words)?;
        harness::adapter(s.harness).pending(&harness::Ctx::of(&account), s)
    };
    let board = engine.board();
    if pending.is_none() {
        pending = crate::letout::pending_for(&board, key);
    }
    if pending.is_none() {
        if let Ok(cfg) = cfg() {
            pending = crate::wakeask::pending_for(&board, &cfg, key);
        }
    }
    if pending.is_none() {
        pending = crate::schedules::asks::pending_for(&board, key);
    }
    if let Some(p) = &mut pending {
        p.held.extend(crate::outbox::held_for(&board, key));
        if p.wake.is_none() && !is_answerable_question(p) {
            p.held.extend(crate::wakeask::extra_held_for(&board, key));
        }
    }
    Ok(pending)
}

/// Whether `p` is an open agent question that a free-text message can resolve in place (an
/// `AskUserQuestion`, hosted Codex async question, or ACP question form) — never a tool
/// permission, plan approval, held peer message, terminal run ask, schedule's commands, move ask,
/// ask to read past a boundary group, exit worktree prompt,
/// harness dialog, choices-only consent form, structured MCP form, or unanswerable prompt.
pub(crate) fn is_answerable_question(p: &api::Pending) -> bool {
    !p.questions.is_empty()
        && p.cannot.is_none()
        && !p.exiting
        && !p.dialog
        && !p.no_message_answer
        && p.terminal.is_none()
        && p.schedule.is_none()
        && p.move_to.is_none()
        && p.wake.is_none()
        && p.read.is_none()
        && !p.plan
        && !p.message
        && !p.questions.iter().any(|q| q.form.as_ref().is_some_and(|f| f.choices_only || f.secret || f.hint.is_some()))
}

/// Instance-bound token for a pending question: combines `p.id` with the monotonic ACP form
/// instance stamp when `p.instance` (or `acp::form_instance`) is present, so a replacement adapter
/// connection that reuses JSON-RPC id `1` (`form-1`) produces a distinct token.
pub(super) fn pending_token(key: &str, p: &api::Pending) -> String {
    if let Some(inst) = p.instance.or_else(|| acp::form_instance(key, &p.id)) {
        format!("{}#{inst}", p.id)
    } else {
        p.id.clone()
    }
}

/// Whether `pending_id` on session `key` can accept a free-text message (checks live ACP form
/// capabilities when `key` is hosted and `pending_id` is a live ACP form, so choices-only consent
/// prompts and structured MCP forms stay untouched; async aside questions are always accepted).
fn hosted_accepts_message(key: &str, pending_id: &str) -> bool {
    if !acp::hosts(key) {
        return true;
    }
    match acp::pending(key) {
        Some(p) if p.id == pending_id => acp::accepts_saying(key, pending_id),
        _ => true,
    }
}

/// Outcome of delivering a message as the resolution to an open question.
#[derive(Debug, PartialEq)]
pub(crate) enum QuestionDelivery {
    /// Resolved and delivered immediately.
    Delivered(String),
    /// Delivered with uncertain confirmation (unconfirmed terminal write, unconfirmed ACP steer,
    /// or failed `hosted.json` rollback): preserve the original `Sent` flag and warning message
    /// instead of reporting confirmed delivery, and never retry.
    Uncertain(send::Sent),
    /// The question was declined, but the harness hadn't cleared its waiting state before the
    /// timeout, so the message stays held in Codealong's outbox to be delivered once it clears.
    StillHeld,
    /// The recipient moved before exact-recipient follow-up dispatch (for a claimed held message):
    /// reconcile under the outbox lock using the same permission-escalation rule as `Outbox::follow`
    /// instead of forwarding onto the moved copy.
    Moved {
        from: String,
        copy: String,
        escalation: crate::engine::Escalation,
    },
    /// A blocking prompt or permission arrived during delivery; nothing was sent.
    Waits,
    /// The session is still live with the same open aside question, but a concurrent turn or
    /// pre-write guard invalidation aborted delivery before commit; nothing was sent.
    Retry,
    /// The targeted question changed or cleared before delivery, so nothing was sent and the
    /// caller should keep the message held (for side sends) or report it stale (for `use_held`).
    Stale,
}

fn delivery_from_sent(sent: send::Sent) -> QuestionDelivery {
    if sent.uncertain {
        QuestionDelivery::Uncertain(sent)
    } else {
        QuestionDelivery::Delivered(sent.message)
    }
}

/// Maps the final `outbox::send_or_hold_outcome` fallback after a post-Escape wait timeout into
/// `QuestionDelivery`, preserving immediate delivery (and any `uncertain` flag/warning) when the
/// prompt cleared right after the last poll.
pub(crate) fn delivery_from_fallback(outcome: crate::outbox::SendOutcome) -> QuestionDelivery {
    match outcome {
        crate::outbox::SendOutcome::Sent(sent) => delivery_from_sent(sent),
        crate::outbox::SendOutcome::Held(_) => QuestionDelivery::StillHeld,
    }
}

/// Maps a post-Escape follow-up send through the shared `outbox::classify_send` classifier so the
/// outbox worker, "Use as answer", and side replies apply identical rules for uncertain delivery,
/// waiting prompts, and moved recipients.
pub(crate) fn classify_post_escape_send(
    result: anyhow::Result<send::Sent>,
    said: &str,
    escalates_fn: impl FnOnce(&str, &str) -> crate::engine::Escalation,
) -> Result<QuestionDelivery, String> {
    let err = match result {
        Ok(sent) => return Ok(delivery_from_sent(sent)),
        Err(e) => e,
    };
    match crate::outbox::classify_send(Err(err), escalates_fn) {
        crate::outbox::Went::Sent => unreachable!(),
        crate::outbox::Went::Waits => Ok(QuestionDelivery::StillHeld),
        crate::outbox::Went::Moved { from, copy, escalation } => Ok(QuestionDelivery::Moved { from, copy, escalation }),
        crate::outbox::Went::Uncertain(why) => Ok(QuestionDelivery::Uncertain(send::Sent { uncertain: true, ..send::sent(why) })),
        crate::outbox::Went::Failed(why) => Err(format!("{said} What was sent wasn't delivered: {why}")),
    }
}

/// Validates the caller's `pending_id` and `pending_instance` against the live pending prompt
/// before claiming a held message: stamped hosted forms require a matching `pending_instance`
/// (rejecting older callers that omit it with a refresh error), while unstamped prompts still
/// accept ID-only requests.
pub(crate) fn validate_use_held_pending(
    pending: Option<api::Pending>,
    pending_id: &str,
    pending_instance: Option<i64>,
) -> Result<(api::Pending, Option<i64>), String> {
    let Some(pending) = pending.filter(|q| q.id == pending_id) else {
        return Err("It isn't waiting on that question any more.".into());
    };
    match (pending.instance, pending_instance) {
        (Some(live), Some(req)) if live == req => Ok((pending, Some(live))),
        (Some(_), Some(_)) => Err("It isn't waiting on that question any more.".into()),
        (Some(_), None) => Err("That prompt was updated; refresh and try again.".into()),
        (None, Some(_)) => Err("It isn't waiting on that question any more.".into()),
        (None, None) => Ok((pending, None)),
    }
}

/// Finalizes a claimed held-message delivery using the single canonical `outbox::ClaimEnd` rule
/// (`Remove`, `Uncertain`, `Moved`, or `Release`). Returns `(response, answered)` where `answered`
/// indicates whether suggested replies / talking state should advance.
pub(crate) fn finalize_use_held(
    outcome: Result<QuestionDelivery, String>,
    finish: impl FnOnce(crate::outbox::ClaimEnd) -> Result<(), String>,
) -> (Result<Value, String>, bool) {
    match outcome {
        Ok(QuestionDelivery::Delivered(_)) => {
            let _ = finish(crate::outbox::ClaimEnd::Remove);
            (Ok(json!("Answered with the held message.")), true)
        }
        Ok(QuestionDelivery::Uncertain(sent)) => {
            let _ = finish(crate::outbox::ClaimEnd::Uncertain(sent.message.clone()));
            (Ok(json!(sent.message)), true)
        }
        Ok(QuestionDelivery::StillHeld) => {
            let resp = match finish(crate::outbox::ClaimEnd::Release) {
                Ok(()) => Ok(json!("Declined the question; the held message will be sent once the session clears.")),
                Err(why) => Err(format!("Declined the question, but the held message couldn't be durably requeued ({why}); check the session if Codealong restarts before it clears.")),
            };
            (resp, true)
        }
        Ok(QuestionDelivery::Moved { from, copy, escalation }) => {
            let msg = match escalation {
                crate::engine::Escalation::Escalates => {
                    "That session moved to a bypass-permissions copy before the held message was delivered; Codealong did not forward it automatically."
                }
                _ => "That session moved to another copy before the held message was delivered; Codealong did not forward it to the old copy.",
            };
            let resp = match finish(crate::outbox::ClaimEnd::Moved { from, copy, escalation }) {
                Ok(()) => Err(msg.into()),
                Err(why) => Err(format!("{msg} (Also couldn't update held-messages.json: {why}.)")),
            };
            (resp, false)
        }
        Ok(QuestionDelivery::Waits) => {
            let resp = match finish(crate::outbox::ClaimEnd::Release) {
                Ok(()) => Err("That session is waiting on another prompt now; the held message stayed queued.".into()),
                Err(why) => Err(format!("That session is waiting on another prompt now, and the held message couldn't be durably requeued ({why}).")),
            };
            (resp, false)
        }
        Ok(QuestionDelivery::Retry) => {
            let resp = match finish(crate::outbox::ClaimEnd::Release) {
                Ok(()) => Err("That session was busy or updated its prompt while answering; the held message stayed queued. Try again.".into()),
                Err(why) => Err(format!("That session was busy or updated its prompt while answering, and the held message couldn't be durably requeued ({why}).")),
            };
            (resp, false)
        }
        Ok(QuestionDelivery::Stale) => {
            let resp = match finish(crate::outbox::ClaimEnd::Release) {
                Ok(()) => Err("It isn't waiting on that question any more.".into()),
                Err(why) => Err(format!("It isn't waiting on that question any more, and the held message couldn't be durably requeued ({why}).")),
            };
            (resp, false)
        }
        Err(e) => {
            let resp = match finish(crate::outbox::ClaimEnd::Release) {
                Ok(()) => Err(e),
                Err(why) => Err(format!("{e} (Also couldn't durably requeue the held message: {why}.)")),
            };
            (resp, false)
        }
    }
}

/// Whether `answer_question_with_message` is delivering a fresh side-conversation reply or a
/// message already claimed from the outbox (with its authoritative durable `origins::MoveLeg::id`).
#[derive(Clone, Copy)]
enum HeldDispatch {
    Fresh,
    Claimed(Option<u64>),
}

/// Resolves the open question `pending_id` (bound to `expected_instance` under the ACP reply lock
/// when present) on session `key` using a message (`formatted` carries its sender byline for
/// `deny_saying` / `answer_saying_instance` / `aside::answer_saying`; `raw` is the un-bylined text
/// for the follow-up send when the harness has to decline first). When `dispatch` is
/// `HeldDispatch::Claimed(leg)` (called from `use_held`), the follow-up send is strictly bound to
/// `(key, leg)` (`send_here_exact_from`) so a mid-wait move or round trip cannot forward a claimed
/// held message onto a bypass-permissions copy, and a post-Escape timeout returns
/// `QuestionDelivery::StillHeld` so the caller releases its claim and preserves the original
/// outbox entry.
fn map_exact_move_err(engine: &Handle, err: anyhow::Error) -> Result<QuestionDelivery, String> {
    if err.is::<send::SessionMoved>() {
        let escalates = |from: &str, copy: &str| {
            let (b, archived) = engine.snapshot();
            cfg().map_or(crate::engine::Escalation::Unknown, |c| crate::engine::escalates_permissions(&c, &b, &archived, from, copy))
        };
        if let crate::outbox::Went::Moved { from, copy, escalation } = crate::outbox::classify_send(Err(err), escalates) {
            return Ok(QuestionDelivery::Moved { from, copy, escalation });
        }
        unreachable!();
    }
    Err(words(err))
}

#[allow(clippy::too_many_arguments)]
fn answer_question_with_message(
    engine: &Handle,
    c: &Call,
    key: &str,
    pending_id: &str,
    expected_instance: Option<i64>,
    raw: &str,
    formatted: &str,
    sender: send::Sender,
    dispatch: HeldDispatch,
) -> Result<QuestionDelivery, String> {
    let check_exact = || -> anyhow::Result<()> {
        if let HeldDispatch::Claimed(leg) = dispatch {
            let origins = crate::origins::current_checked()?;
            send::ensure_not_moved_exact_from(&origins, &engine.board(), key, leg)?;
        }
        Ok(())
    };
    if acp::hosts(key) {
        match aside::answer_saying(engine, key, pending_id, formatted, &sender, &check_exact)? {
            aside::AsideAnswer::Delivered(said) => return Ok(QuestionDelivery::Delivered(said)),
            aside::AsideAnswer::Uncertain(sent) => return Ok(QuestionDelivery::Uncertain(sent)),
            aside::AsideAnswer::Moved { from, copy, escalation } => return Ok(QuestionDelivery::Moved { from, copy, escalation }),
            aside::AsideAnswer::Waits => return Ok(QuestionDelivery::Waits),
            aside::AsideAnswer::Retry => return Ok(QuestionDelivery::Retry),
            aside::AsideAnswer::Stale => return Ok(QuestionDelivery::Stale),
            aside::AsideAnswer::Stopped => return Err("That session isn't running any more; nothing was sent.".into()),
            aside::AsideAnswer::NotAside => {}
        }
        return match acp::answer_saying_instance_checked(key, pending_id, expected_instance, formatted, &check_exact) {
            Ok(acp::SayingOutcome::Answered(said)) => Ok(QuestionDelivery::Delivered(said)),
            Ok(acp::SayingOutcome::Stale) => Ok(QuestionDelivery::Stale),
            Ok(acp::SayingOutcome::NotFreeText) => Err("That form doesn't take a free-text message as its answer.".into()),
            Err(e) => map_exact_move_err(engine, e),
        };
    }
    let (cfg, board) = (cfg()?, engine.board());
    let (s, account) = harness::find(&board, &cfg, key).map_err(words)?;
    let ctx = harness::Ctx::of(&account);
    let adapter = harness::adapter(s.harness);
    match send::at_the_box(key, || {
        check_exact()?;
        adapter.deny_saying(&ctx, s, pending_id, formatted)
    }) {
        Ok(Some(said)) => return Ok(QuestionDelivery::Delivered(said)),
        Ok(None) => {}
        Err(e) => return map_exact_move_err(engine, e),
    }
    if let Err(e) = check_exact() {
        return map_exact_move_err(engine, e);
    }
    let stops_it = adapter.deny_stops(pending_id);
    let said = noting_deny(engine, c, key, stops_it, || adapter.answer(&ctx, s, pending_id, api::Answer::Deny)).map_err(words)?;
    let until = std::time::Instant::now() + ANSWERED_WAIT;
    while std::time::Instant::now() <= until {
        let current_cfg = super::cfg()?;
        let board = engine.board();
        let (s, _) = harness::find(&board, &current_cfg, key).map_err(words)?;
        if !send::waits_on_you(s) {
            let res = match dispatch {
                HeldDispatch::Claimed(leg) => send::send_here_exact_from(engine, key, leg, raw, sender.clone(), false),
                HeldDispatch::Fresh => send::send_here(engine, key, raw, sender.clone(), false),
            };
            let outcome = classify_post_escape_send(res, &said, |from, copy| {
                let (b, archived) = engine.snapshot();
                crate::engine::escalates_permissions(&current_cfg, &b, &archived, from, copy)
            })?;
            if matches!(outcome, QuestionDelivery::StillHeld) {
                break;
            }
            return Ok(outcome);
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    if matches!(dispatch, HeldDispatch::Claimed(_)) {
        return Ok(QuestionDelivery::StillHeld);
    }
    // If the harness still hasn't cleared its waiting flag after Escape, fall back to the outbox
    // so the message is delivered immediately if it just cleared, or held until the board notices.
    let outcome = crate::outbox::send_or_hold_outcome(engine, key, raw, sender, false).map_err(|e| format!("{said} What was sent wasn't delivered: {}", words(e)))?;
    Ok(delivery_from_fallback(outcome))
}

/// If `sender` is the session's own side conversation (`Sender::Side`), `intended_pending` matches
/// the session's currently displayed answerable question (`pending_of`, respecting terminal and
/// move priority as well as hosted Codex async questions) and its instance token, and the prompt
/// accepts free-text words, resolves that question directly with the side conversation's message
/// instead of holding it in the outbox. Returns `Ok(None)` otherwise so the caller falls through
/// to `send_or_hold`.
fn try_answer_question_from_side(engine: &Handle, c: &Call, key: &str, text: &str, sender: &send::Sender, intended_pending: Option<&str>) -> Result<Option<send::Sent>, String> {
    let cfg = cfg()?;
    let board = engine.board();
    let origins = crate::origins::current();
    answer_question_from_side_with(
        &board,
        &cfg,
        &origins,
        key,
        text,
        sender,
        intended_pending,
        |target, s| {
            if acp::hosts(target) || send::waits_on_you(s) {
                Ok(pending_of_for(engine, target, intended_pending)?.map(|p| {
                    let token = pending_token(target, &p);
                    (p, token)
                }))
            } else {
                Ok(None)
            }
        },
        hosted_accepts_message,
        |target, pending_id, expected_instance, raw, formatted, sender| {
            answer_question_with_message(engine, c, target, pending_id, expected_instance, raw, formatted, sender, HeldDispatch::Fresh)
        },
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn answer_question_from_side_with(
    board: &crate::model::Board,
    cfg: &config::Config,
    origins: &crate::origins::Store,
    key: &str,
    text: &str,
    sender: &send::Sender,
    intended_pending: Option<&str>,
    read_pending: impl FnOnce(&str, &crate::model::Session) -> Result<Option<(api::Pending, String)>, String>,
    accepts_message: impl FnOnce(&str, &str) -> bool,
    deliver: impl FnOnce(&str, &str, Option<i64>, &str, &str, send::Sender) -> Result<QuestionDelivery, String>,
) -> Result<Option<send::Sent>, String> {
    if !matches!(sender, send::Sender::Side(_)) {
        return Ok(None);
    }
    let (target, move_note) = send::resolve_moved_target(origins, board, key, sender).map_err(words)?;
    let Some((_, s)) = board.session(&target) else {
        return Ok(None);
    };
    send::ensure_not_flagged(cfg, s, sender).map_err(words)?;
    let Some((p, token)) = read_pending(&target, s)?.filter(|(p, _)| is_answerable_question(p)) else {
        return Ok(None);
    };
    // Only resolve the exact question instance that was open when the user asked the side
    // conversation; if the user already answered it or a replacement adapter reused the same
    // connection-local JSON-RPC id for a different question, hold this message instead.
    if intended_pending != Some(token.as_str()) {
        return Ok(None);
    }
    if !accepts_message(&target, &p.id) {
        return Ok(None);
    }
    let formatted = send::format_for_question(board, text, sender);
    let outcome = deliver(&target, &p.id, p.instance, text, &formatted, sender.clone())?;
    let mut sent = match outcome {
        QuestionDelivery::Delivered(_) => send::sent(format!("Sent to {}, answering its open question.", send::quoted(&s.title))),
        QuestionDelivery::Uncertain(s) => s,
        QuestionDelivery::StillHeld => send::sent(format!("Declined the open question on {}; your message is held and will be sent once it clears.", send::quoted(&s.title))),
        QuestionDelivery::Waits | QuestionDelivery::Stale | QuestionDelivery::Moved { .. } => return Ok(None),
        QuestionDelivery::Retry => return Err("That session was busy or updated its prompt while answering; nothing was sent. Try again.".into()),
    };
    if let Some(note) = move_note {
        sent.message.push_str(&note);
    }
    Ok(Some(sent))
}

/// Discards a message held in Codealong's outbox for `key` (`api::SESSION_DISCARD_HELD`).
pub(super) fn discard_held(engine: &Handle, c: &Call) -> Result<Value, String> {
    let key = c.session()?;
    let p: params::DiscardHeld = c.read()?;
    if crate::wakeask::is_id(&p.id) {
        return match crate::wakeask::discard(engine, key, &p.id).map_err(words)? {
            crate::wakeask::Discard::Removed(_) => Ok(json!("Discarded the held message.")),
            crate::wakeask::Discard::Missing => Ok(json!("That held message is already gone.")),
            crate::wakeask::Discard::Sending => Err("That message is being sent right now and couldn't be discarded.".into()),
        };
    }
    match crate::outbox::discard(engine, key, &p.id).map_err(words)? {
        crate::outbox::Discard::Removed(_) => Ok(json!("Discarded the held message.")),
        crate::outbox::Discard::Missing => Ok(json!("That held message is already gone.")),
        crate::outbox::Discard::Sending => Err("That message is being sent right now and couldn't be discarded.".into()),
    }
}

/// Answers an open question (`pending_id`, bound to `pending_instance` when stamped) on `key` with
/// a message held in Codealong's outbox (`held_id`), finalizing the claim through the single
/// canonical `outbox::ClaimEnd` rule (`api::SESSION_USE_HELD`).
pub(super) fn use_held(engine: &Handle, c: &Call) -> Result<Value, String> {
    let key = c.session()?;
    let p: params::UseHeld = c.read()?;
    let (pending, expected_instance) = validate_use_held_pending(pending_of(engine, key)?, &p.pending_id, p.pending_instance)?;
    if !is_answerable_question(&pending) || !hosted_accepts_message(key, &p.pending_id) {
        return Err("That prompt isn't a question that can be answered with a held message.".into());
    }
    let at = crate::util::now_ms();
    let Some(held) = crate::outbox::claim(key, &p.held_id).map_err(words)? else {
        return Err("That held message was already sent or discarded.".into());
    };
    let sender = held.sender();
    let formatted = send::format_for_question(&engine.board(), &held.text, &sender);
    let outcome = answer_question_with_message(engine, c, key, &p.pending_id, expected_instance, &held.text, &formatted, sender, HeldDispatch::Claimed(held.leg_id));
    let (resp, answered) = finalize_use_held(outcome, |end| crate::outbox::finish_claim_as(engine, &p.held_id, end));
    if answered {
        page_taken_up(engine, c, key, None, at);
        forget_suggested(engine, c.from, key);
        note_talking(engine, c, key);
    }
    resp
}

/// How a message sent to it would reach it (send.rs `way_in`).
pub(super) fn way(engine: &Handle, c: &Call) -> Result<Value, String> {
    let key = c.session()?;
    if acp::hosts(key) {
        return Ok(Value::Null);
    }
    to_value(send::way_in(&engine.board(), &*cfg()?, key).map_err(words)?)
}

/// The reply a session is writing that its record doesn't have yet: one Codealong runs, or one
/// whose harness hands it over as it's written (`Adapter::writing`). For a panel that opens
/// mid-turn, and again as the record grows.
pub(super) fn stream(engine: &Handle, c: &Call) -> Result<Value, String> {
    let key = c.session()?;
    if let Some(s) = acp::stream(key) {
        return to_value(Some(s));
    }
    // Off the board's lock: a harness may look at the session's record.
    let Some(s) = engine.read(|b| b.session(key).map(|(_, s)| s.clone())) else { return Ok(Value::Null) };
    let text = harness::adapter(s.harness).writing(&s);
    to_value(text.map(|text| api::Stream { key: key.to_string(), text, tool: None }))
}

/// How long a deny that couldn't carry your words waits for the session to stop waiting on you
/// before they're sent.
pub(super) const ANSWERED_WAIT: Duration = Duration::from_secs(10);

/// Allows or denies the tool call `id` it waits on, if it's still the one waiting; or, with
/// `answers`, answers the questions it asks (`Pending::questions`). A deny with a `message`
/// tells it what to do instead: in the same answer where its harness takes words with one
/// (`Adapter::deny_saying`), else sent as a prompt once it no longer waits.
pub(super) fn answer_call(engine: &Handle, c: &Call) -> Result<Value, String> {
    let at = crate::util::now_ms();
    let said = answer_here(engine, c)?;
    let p: params::Answer = c.read()?;
    // A call you allowed or denied here is counted with your part in the work (turns.rs); an
    // answer to its question is in its record.
    if let (Some(answer), true, true) = (p.answer, matches!(c.from, From::Here | From::Phone), p.answers.as_ref().is_none_or(|a| a.is_null())) {
        let word = match answer {
            api::Answer::Allow => "allow",
            api::Answer::Always => "always",
            api::Answer::Deny => "deny",
        };
        crate::turns::note_answer(c.session()?, word, "");
    }
    // Answering what it waited on (a question, a permission, or words in place of the call)
    // answers what was suggested and tagged on it, as a message does (`send_prompt`).
    page_taken_up(engine, c, c.session()?, None, at);
    forget_suggested(engine, c.from, c.session()?);
    Ok(said)
}

/// What a session waited on got an answer, or a message was sent to it (`sent`): when it's yours,
/// the page the session had out as you gave it, at `at`, is taken up, though a message may wait in
/// its queue. An agent's leaves the page to you, as does one that's only on your clipboard.
pub(super) fn page_taken_up(engine: &Handle, c: &Call, key: &str, sent: Option<&api::Sent>, at: i64) {
    if crate::paging::replied(c.from, key, sent) {
        engine.page_answered(key, at);
    }
}

/// Whether `SESSION_ANSWER`'s params are allowing shell commands to run as you: a `Run in your
/// terminal` prompt (`terminal::is_id`) or a schedule's (`schedules::asks::is_id`), which a Mac
/// takes from another Mac only when it says `proto::MAC_RUN` (peers/answer.rs).
pub(crate) fn is_command_allow(params: &Value) -> bool {
    params.get("id").and_then(Value::as_str).is_some_and(|id| crate::terminal::is_id(id) || crate::schedules::asks::is_id(id))
        && params.get("answer").and_then(Value::as_str) == Some("allow")
}

/// Runs a command you ran for the session (led by `!` in its box, or Run on a shell block in its
/// conversation) in a new tab of your terminal, as you, and has the session told what it printed
/// once it ends (terminal.rs `report_ended`): an agent that writes a command for you to run wants
/// what it prints, whatever its harness. Only you ask for it: here, from your phone, or from
/// another of your Macs' windows (`proto::MAC_RUN`, gated in peers/answer.rs), never the command.
pub(super) fn run_command(engine: &Handle, c: &Call) -> Result<Value, String> {
    let key = c.session()?;
    if matches!(c.from, From::Command(_)) {
        return Err("A command runs for a session only when you ask in Codealong or from your phone.".into());
    }
    let p: params::RunCommand = c.read()?;
    let command = command_to_run(&p)?;
    let (apps, lanes, found) = engine.read(|b| (b.apps.clone(), b.lanes.clone(), b.session(key).map(|(l, s)| (s.title.clone(), crate::board::session_folder(&l.path, &s.cwd)))));
    let (title, folder) = found.ok_or("Codealong doesn't list that session.")?;
    // A phone doesn't know the session's folder as this Mac has it, so it leaves it to this Mac.
    let cwd = if p.folder.is_empty() { folder } else { p.folder };
    let (id, at) = crate::terminal::new_id();
    let asked = crate::terminal::Asked { id, ask: crate::terminal::Ask { session: key.to_string(), command, cwd: cwd.into(), ..Default::default() }, at };
    let run = crate::terminal::start_with(&asked, &apps, &lanes, &title, true, p.fresh).map_err(words)?;
    // The session waits on it meanwhile, unless what it prints can't be sent to it.
    let told = cfg().is_ok_and(|cfg| crate::send::takes_unattended(&engine.board(), &cfg, key));
    crate::terminal::report(&run, told);
    engine.hosted_changed();
    Ok(json!(format!("Running it in {}. What it prints goes to the session when it ends.", run.place())))
}

/// What `run_command` runs: a block without its comments (runcode.rs), its `!` the shell's; a
/// command led by `!` as typed, as the box's bash mode runs one.
pub(super) fn command_to_run(p: &params::RunCommand) -> Result<String, String> {
    if p.block {
        return crate::runcode::command(&p.text).map_err(words);
    }
    let command = crate::send::shell_command_body(&p.text).to_string();
    match crate::terminal::refused(&command) {
        Some(why) => Err(why.into()),
        None => Ok(command),
    }
}

/// Answers a command the session's agent asks to run in your terminal (terminal.rs): Deny refuses
/// it, with your words when you wrote some, and Allow opens its tab. Only you allow it: from a
/// window here, your phone, or another of your Macs' windows (`proto::MAC_RUN`, gated in
/// peers/answer.rs); the command may only deny (`deny_only`). It's asked every time, so there's no
/// Always.
pub(super) fn answer_run(engine: &Handle, c: &Call, key: &str, id: &str, answer: api::Answer, saying: Option<&str>) -> Result<Value, String> {
    let gone = || "It isn't waiting on that any more: its agent stopped asking.".to_string();
    match answer {
        api::Answer::Deny => crate::terminal::deny(key, id, saying).map(Value::String).ok_or_else(gone),
        api::Answer::Always => Err("A command for your terminal is asked about every time: allow it once, or deny it.".into()),
        api::Answer::Allow if matches!(c.from, From::Command(_)) => Err("A command runs in your terminal only when you allow it in Codealong or from your phone.".into()),
        api::Answer::Allow => {
            let open = |a: &crate::terminal::Asked| {
                let (apps, lanes, title) = engine.read(|b| (b.apps.clone(), b.lanes.clone(), b.session(&a.ask.session).map(|(_, s)| s.title.clone()).unwrap_or_default()));
                crate::terminal::start(a, &apps, &lanes, &title, false)
            };
            let said = crate::terminal::allow(key, id, open).ok_or_else(gone)?.map_err(words)?;
            Ok(Value::String(said))
        }
    }
}

/// The answer itself, as `answer_call` says.
pub(super) fn answer_here(engine: &Handle, c: &Call) -> Result<Value, String> {
    let key = c.session()?;
    let p: params::Answer = c.read()?;
    let (answer, id) = (p.answer.ok_or("The request has no answer.")?, p.id);
    let answers = p.answers.filter(|a| !a.is_null());
    let saying = p.message.as_deref().map(str::trim).filter(|m| !m.is_empty() && answer == api::Answer::Deny && answers.is_none());
    if crate::terminal::is_id(&id) { return answer_run(engine, c, key, &id, answer, saying); }
    if crate::agentmove::is_id(&id) { return crate::agentmove::answer(engine, c, key, &id, answer, saying); }
    if crate::wakeask::is_id(&id) { return crate::wakeask::answer(engine, c, key, &id, answer, saying); }
    if crate::letout::is_id(&id) { return crate::letout::answer(engine, c, key, &id, answer, saying); }
    if crate::schedules::asks::is_id(&id) { return crate::schedules::asks::answer(engine, c, key, &id, answer, saying); }
    if acp::hosts(key) {
        // What it asks of you there is a form (acp/forms.rs), answered with what you picked and
        // wrote, or questions its agent asked without waiting on them (actions/aside.rs).
        if let Some(said) = aside::answer(engine, c, key, &id, answer, answers.as_ref(), saying)? { return Ok(said) }
        if let Some(a) = &answers {
            return acp::answer_form(key, &id, a).map(Value::String).map_err(words);
        }
        // Questions declined with words: the words answer them, as a hook's deny carries them in
        // a terminal (`Adapter::deny_saying`), where its form takes them.
        if let Some(m) = saying {
            if let Some(said) = acp::answer_saying(key, &id, m).map_err(words)? {
                note_talking(engine, c, key);
                return Ok(Value::String(said));
            }
        }
        return answer_hosted(engine, c, key, &id, answer, saying);
    }
    let (cfg, board) = (cfg()?, engine.board());
    let (s, account) = harness::find(&board, &cfg, key).map_err(words)?;
    let ctx = harness::Ctx::of(&account);
    let adapter = harness::adapter(s.harness);
    let stops_it = answer == api::Answer::Deny && adapter.deny_stops(&id);
    if let Some(m) = saying {
        if let Some(said) = adapter.deny_saying(&ctx, s, &id, m).map_err(words)? {
            note_talking(engine, c, key);
            return Ok(Value::String(said));
        }
        let said = noting_deny(engine, c, key, stops_it, || adapter.answer(&ctx, s, &id, answer)).map_err(words)?;
        return sent_after(engine, c, key, m, &said);
    }
    match answers {
        Some(a) => adapter.answer_questions(&ctx, s, &id, &a),
        None => noting_deny(engine, c, key, stops_it, || adapter.answer(&ctx, s, &id, answer)),
    }
    .map(Value::String)
    .map_err(words)
}

/// Allows or denies the call `id` of a session Codealong runs. A deny there needn't end the turn,
/// so what you'd queued for it, and the words you deny it with (`saying`), go into that turn where
/// its agent takes them (acp/denied.rs) and after it elsewhere.
fn answer_hosted(engine: &Handle, c: &Call, key: &str, id: &str, answer: api::Answer, saying: Option<&str>) -> Result<Value, String> {
    let denying = if answer == api::Answer::Deny { acp::denied::denying(key, id) } else { None };
    let said = noting_deny(engine, c, key, answer == api::Answer::Deny, || acp::answer(key, id, answer)).map_err(words)?;
    let deliver = |key: &str, text: &str, sender: send::Sender| {
        let may_go_in = denying.is_some() && matches!(sender, send::Sender::You);
        let mut sent = send::send_here(engine, key, text, sender, false)?;
        if may_go_in && sent.queued.is_some() {
            sent.message = "Queued: it goes into the current turn if the agent takes it, or after it.".into();
        }
        Ok(sent)
    };
    let said = match saying {
        Some(m) => sent_after_with(engine, c, key, m, &said, &crate::config::support_dir(), cfg, deliver),
        None => Ok(Value::String(said)),
    };
    // Once your words are queued, so they go in too, after what you'd queued before them.
    if let Some(denying) = denying {
        let title = engine.read(|b| b.session(key).map(|(_, s)| s.title.clone())).unwrap_or_default();
        let engine = engine.clone();
        denying.send_yours(&title, move |went| engine.went(crate::engine::Trouble::HeldQueue, went));
    }
    said
}

/// Answers the call of the session `key` as `act` does, and logs it in stops.log as it's made
/// when it's a deny that ends the turn (`stops_it`, `Adapter::deny_stops`), as a prompt's No does.
/// What's sent after it (`sent_after`) isn't part of it. A deny whose words a hook carries
/// (`Adapter::deny_saying`) lets the turn go on, so it isn't logged.
pub(super) fn noting_deny<E: std::fmt::Display>(engine: &Handle, c: &Call, key: &str, stops_it: bool, act: impl FnOnce() -> Result<String, E>) -> Result<String, E> {
    if !stops_it {
        return act();
    }
    let board = engine.board();
    let title = board.session(key).map(|(_, s)| s.title.clone()).unwrap_or_default();
    stops::noted(Stop::Deny, key, &title, &stops::who(&board, c.from), act)
}

/// Sends `text` to the session `key` after a deny that couldn't carry it (`said` says how that
/// went), once the session no longer waits on you: typed into a prompt that's still up, a
/// Return would answer it (send.rs never types into one). Written to a bot's session, it goes in
/// the bot's conversation as yours, as what you send it does (`ToBot`).
pub(crate) fn sent_after(engine: &Handle, c: &Call, key: &str, text: &str, said: &str) -> Result<Value, String> {
    sent_after_with(engine, c, key, text, said, &crate::config::support_dir(), cfg, |k, t, s| send::send_here(engine, k, t, s, false))
}

/// `sent_after`, with Codealong's data folder `support`, its settings and how it's sent, which a
/// test stands in for.
#[allow(clippy::too_many_arguments)]
pub(crate) fn sent_after_with(
    engine: &Handle,
    c: &Call,
    key: &str,
    text: &str,
    said: &str,
    support: &std::path::Path,
    load_cfg: impl Fn() -> Result<std::sync::Arc<config::Config>, String>,
    deliver: impl FnOnce(&str, &str, send::Sender) -> anyhow::Result<send::Sent>,
) -> Result<Value, String> {
    let until = std::time::Instant::now() + ANSWERED_WAIT;
    while !acp::hosts(key) {
        let cfg = load_cfg()?;
        let board = engine.board();
        let (s, _) = harness::find(&board, &cfg, key).map_err(words)?;
        if !send::waits_on_you(s) {
            break;
        }
        if std::time::Instant::now() > until {
            return Err(format!("{said} It still says it's waiting on you, so what you wrote wasn't sent."));
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    let to_bot = ToBot::of(engine, c.from, key, text);
    let sent = deliver(key, text, sender_of(c.from)).map_err(|e| format!("{said} What you wrote wasn't sent: {}", words(e)))?;
    note_talking(engine, c, key);
    to_bot.went(support, key, text, &sent);
    Ok(Value::String(format!("Denied it, then sent what you wrote. {}", sent.message)))
}

/// Notes who sent the session `key` a message, or asked about it on the side, so an automatic PR
/// review's turns are yours while you're talking to it (`Helper::yours`): what you sent from a
/// window or your phone marks it, and an agent's message or next review round clears it. Helpers
/// of a session or bot keep their owner when you reply (engine.rs `Msg::Talking`). Another
/// device's claims nothing of yours, as an agent there may have sent it, and changes nothing.
pub(super) fn note_talking(engine: &Handle, c: &Call, key: &str) {
    if let Some(yours) = talks(c.from) {
        engine.talking(key, yours);
    }
}

/// What you write to a bot's session goes in its conversation as yours (bots/voice.rs), whether
/// it's sent or resumes the session on it: the bot, and when you sent it, taken before it goes,
/// since a resume writes its prompt a moment on. Nothing for an agent's message or another
/// device's, for nothing written, or for a session that isn't its bot's now.
pub(super) struct ToBot(Option<(crate::model::SessionBot, i64)>);

impl ToBot {
    pub(super) fn of(engine: &Handle, from: &From, key: &str, text: &str) -> ToBot {
        let yours = talks(from) == Some(true) && !text.trim().is_empty();
        ToBot(yours.then(|| engine.read(|b| crate::bots::voice::speaks_for(b, key))).flatten().map(|bot| (bot, crate::util::now_ms())))
    }

    /// Notes `text` in the bot's conversation, in Codealong's data folder `support`, once it went:
    /// not when its app only opened with it to paste, and not while it is still queued (so Edit,
    /// Remove or Stop never leaves a ghost entry; hosted ACP queues emit `Change::UserSent` once
    /// dispatched, and non-hosted queues are tracked in `bots::voice` until steered or dequeued).
    pub(super) fn went(self, support: &std::path::Path, key: &str, text: &str, sent: &send::Sent) {
        let Some((bot, at)) = self.0 else { return };
        if sent.opened {
            return;
        }
        if let Some(id) = sent.queued.as_deref() {
            if crate::acp::hosts(key) {
                if crate::acp::mark_bot_voice(key, id) == crate::acp::BotVoiceMark::AlreadySent {
                    crate::bots::voice::heard(support, &bot, key, text, at);
                }
            } else {
                crate::bots::voice::note_queued_in(support, &bot.id, key, id, bot.n, text, at);
            }
            return;
        }
        crate::bots::voice::heard(support, &bot, key, text, at);
    }
}

/// A message for the session a bot keeps going, once that has grown past the context cap
/// (`bots::outgrown`) and is out of its turn, goes to the bot instead, as `codealong bot send`
/// sends it: the bot's next run starts another session from its notes with it (bots/run.rs), and
/// yours goes in its conversation as yours. Codealong's data folder is `support`, and `cfg` its
/// settings, read for an agent's message alone. None for any other, which goes where it was sent:
/// into a turn going on, as what's typed mid-turn does; a command of yours for its shell (`!`), to
/// run there or be refused, never as words for the next session; an agent's that its boundary group
/// keeps in (`send::leaves_boundary`), to be refused as before; or from another device, which may
/// be its user's or an agent's there (`talks`).
pub(super) fn to_outgrown_bot(engine: &Handle, from: &From, key: &str, text: &str, support: &std::path::Path, cfg: impl FnOnce() -> Result<std::sync::Arc<config::Config>, String>) -> Option<Result<send::Sent, String>> {
    let board = engine.board();
    let (_, session) = board.session(key)?;
    let in_turn = session.live && crate::automate::in_turn(session);
    let bot = crate::bots::outgrown(&board, key).filter(|_| !in_turn)?;
    let went = pass_to_bot(&board, from, session, &bot.bot, text, support, cfg)?;
    Some(went.map(|_| send::to_bot(format!("Its session had grown past {}k tokens of context, so {} takes this in a new one.", crate::bots::CONTEXT_CAP / 1000, bot.bot.name))))
}

/// A message for a session its bot has gone on from (`bots::gone_on_from`): one of its earlier
/// sessions, or its last once marked done, goes to the bot instead, as `codealong session send`
/// sends it, and the session is left done. Taken out of the archive and resumed, it would be a
/// session of yours that no longer speaks for its bot, listed among the rest. None as
/// `to_outgrown_bot` has it, and for one at work, which takes it into its turn.
pub(super) fn to_bot_gone_on(engine: &Handle, from: &From, key: &str, text: &str, support: &std::path::Path, cfg: impl FnOnce() -> Result<std::sync::Arc<config::Config>, String>) -> Option<Result<send::Sent, String>> {
    let (board, archived) = engine.snapshot();
    let bot = crate::bots::takes_instead_of(&board, &archived, key)?;
    let (_, session) = board.session(key).or_else(|| archived.get(key))?;
    let went = pass_to_bot(&board, from, session, &bot.bot, text, support, cfg)?;
    Some(went.map(|_| send::to_bot(format!("{} has gone on in a new session since this one, so it takes this there.", bot.bot.name))))
}

/// Another session's message for a session of a bot you paused goes to the bot, as `codealong bot
/// send` sends it, and waits there until you resume it (`Fired::waits_out_a_pause`). None for any
/// other bot, and for what's yours, typed here or passed on, which goes where it was sent.
pub(super) fn to_paused_bot(engine: &Handle, sender: &send::Sender, key: &str, text: &str, support: &std::path::Path, cfg: impl FnOnce() -> Result<std::sync::Arc<config::Config>, String>) -> Option<Result<send::Sent, String>> {
    let by = match sender {
        send::Sender::Agent(k) | send::Sender::AgentFyi(k) => k.clone(),
        send::Sender::LinkedHelper { from, .. } => Some(from.clone()),
        _ => return None,
    };
    let (board, archived) = engine.snapshot();
    let bot = &crate::bots::had_in(&board, &archived, key)?.bot;
    if !bot.paused || bot.archived_at.is_some() {
        return None;
    }
    let (_, session) = board.session(key).or_else(|| archived.get(key))?;
    let went = pass_to_bot(&board, &From::Command(by), session, bot, text, support, cfg)?;
    Some(went.map(|_| send::to_bot(crate::bots::held_words(&bot.name))))
}

/// Sends `text`, written to `session`, to `bot` instead, as `codealong bot send` sends it: yours
/// noted in its conversation as yours, an agent's told as that session's. None where it goes to
/// the session after all (`to_outgrown_bot`).
fn pass_to_bot(board: &crate::model::Board, from: &From, session: &crate::model::Session, bot: &crate::bots::Bot, text: &str, support: &std::path::Path, cfg: impl FnOnce() -> Result<std::sync::Arc<config::Config>, String>) -> Option<Result<(), String>> {
    let by = match from {
        From::Here | From::Phone if send::shell_command(text) => return None,
        From::Here | From::Phone => None,
        From::Command(k) => Some(k.clone().unwrap_or_default()),
        From::Device => return None,
    };
    if text.trim().is_empty() {
        return None;
    }
    if by.as_deref().is_some_and(|k| !k.is_empty()) {
        match cfg() {
            Ok(cfg) if send::leaves_boundary(board, &cfg, &sender_of(from), session).is_some() => return None,
            Ok(_) => {}
            Err(e) => return Some(Err(e)),
        }
    }
    Some(crate::bots::send_in(support, bot, text, by.as_deref(), Some(board), crate::util::now_ms()).map(|_| ()).map_err(words))
}

/// Whether a message from `from` makes a helper yours (true), gives it back to its agent
/// (false), or changes nothing (`note_talking`).
pub(super) fn talks(from: &From) -> Option<bool> {
    match from {
        From::Here | From::Phone => Some(true),
        From::Command(_) => Some(false),
        From::Device => None,
    }
}

/// Who a message is from, as send.rs tells the session.
pub(crate) fn sender_of(from: &From) -> send::Sender {
    match from {
        // What you type on your phone is yours too: a phone runs no agents that could have typed it.
        From::Here | From::Phone => send::Sender::You,
        From::Device => send::Sender::Elsewhere,
        From::Command(session) => send::Sender::Agent(session.clone()),
    }
}

/// Who a message is from (`sender_of`), unless the command that sent it was run by a copy
/// answering in the session's own side conversation: it found no session running it (a copy is
/// none of the board's) and handed on that copy's secret (`params::Send::side`, side.rs
/// `sent_by_copy`). Then it's the side conversation's, told there to send it. A window is you
/// whatever it says, and a session the command found is that session's agent.
pub(super) fn sender_for(from: &From, by_its_copy: impl FnOnce() -> Option<String>) -> send::Sender {
    match from {
        From::Command(None) => match by_its_copy() {
            Some(id) => send::Sender::Side(Some(id)),
            None => sender_of(from),
        },
        _ => sender_of(from),
    }
}

/// Side-question fast path followed by ordinary `send_or_hold`: an error from `try_side` (such as
/// a temporarily unreadable aside rollout or a mid-delivery retry) fails closed without falling
/// through to `send_ordinary`.
pub(crate) fn dispatch_side_or_send<T>(
    try_side: impl FnOnce() -> Result<Option<T>, String>,
    send_ordinary: impl FnOnce() -> Result<T, String>,
) -> Result<(T, bool), String> {
    if let Some(sent) = try_side()? {
        return Ok((sent, true));
    }
    Ok((send_ordinary()?, false))
}

/// Sends it a prompt where it runs (send.rs), into its running turn at once with `now`: yours
/// from a window, an agent's from the command, which is held until the session no longer waits
/// on its user to answer a prompt (outbox.rs). From another device, one that would only open
/// with the prompt ready to send is refused: that needs someone here. A bot's session grown past
/// the context cap passes it to its bot (`to_outgrown_bot`), and so does one its bot has gone on
/// from, before anything takes it out of the archive (`to_bot_gone_on`).
pub(super) fn send_prompt(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Send = c.read()?;
    if p.yours {
        return pass_on_yours(engine, c, &p);
    }
    let key = c.session()?;
    let sender = match sender_for(c.from, || crate::side::sent_by_copy(key, &p.side)) {
        send::Sender::Agent(from) if p.fyi => send::Sender::AgentFyi(from),
        other => other,
    };
    send_prompt_as(engine, c, p, sender)
}

/// `session send --yours`: your own words to the session running the command, passed on to a
/// helper it started as yours (passon.rs), once Codealong finds you wrote them to it, resuming the
/// helper where it has stopped, as Codealong's own messages do (send.rs `tell_waking_as`).
fn pass_on_yours(engine: &Handle, c: &Call, p: &params::Send) -> Result<Value, String> {
    let key = c.session()?;
    let From::Command(Some(from)) = c.from else {
        return Err("--yours passes on your user's words from the session they wrote them to, to a helper it started: run it in that session.".into());
    };
    let given = crate::passon::given(&engine.board(), &*cfg()?, &crate::config::support_dir(), from, key, &p.text, crate::util::now_ms()).map_err(words)?;
    match send::tell_waking_as(engine, key, &given.text, send::Sender::Given { to: given.to, from: from.clone() }) {
        Ok(Some(resumed)) => to_value(resumed.sent),
        Ok(None) => Err(format!("{key} can't go on without someone at this Mac, so your user's words weren't passed on: tell them it waits there.")),
        Err(e) => Err(words(e)),
    }
}

/// Sends a verified window message straight to a local bot's live current session (supporting
/// mid-turn steering and recording it in the bot's conversation via `ToBot`).
pub(crate) fn send_live_bot(engine: &Handle, key: &str, text: String, now: bool) -> Result<api::Sent, String> {
    let p = params::Send { text, now, ..Default::default() };
    let call = Call { key, params: &Value::Null, from: &From::Here };
    typed(send_prompt_as(engine, &call, p, send::Sender::You)?)
}

pub(super) fn send_prompt_as(engine: &Handle, c: &Call, p: params::Send, sender: send::Sender) -> Result<Value, String> {
    let (key, at) = (c.session()?, crate::util::now_ms());
    let support = crate::config::support_dir();
    if let Some(bot) = engine.read(|b| crate::bots::keeping(b, key).map(|bot| bot.id.clone())) {
        crate::bots::home::stationary(&support, &bot).map_err(words)?;
        if let Some(current) = crate::bots::load_in(&support).map_err(words)?.find(&bot) {
            crate::bots::available(current).map_err(words)?;
        }
    }
    if let Some(went) = to_paused_bot(engine, &sender, key, &p.text, &support, cfg).or_else(|| to_bot_gone_on(engine, c.from, key, &p.text, &support, cfg)) {
        let sent = went?;
        page_taken_up(engine, c, key, Some(&sent), at);
        return to_value(sent);
    }
    unarchive_to_send(engine, c, key);
    let came_back = back_for_its_starter(engine, c.from, key)?;
    let prompt_at_before = engine.read(|b| b.session(key).map(|(_, s)| s.last_prompt_at).unwrap_or(0));
    let from_agent = sender.agent_key().map(str::to_string);
    // One of the replies suggested for it, sent as it was written.
    let suggested = matches!(c.from, From::Here | From::Phone) && engine.read(|b| b.session(key).and_then(|(_, s)| s.suggestions.as_ref()).is_some_and(|sg| sg.replies.iter().any(|r| r.trim() == p.text.trim())));
    let intended_pending = matches!(sender, send::Sender::Side(_)).then(|| crate::side::copy_pending_id(key, &p.side)).flatten();
    let side_sender = sender.clone();
    let to_bot = ToBot::of(engine, c.from, key, &p.text);
    let mut outgrown = false;
    let went = dispatch_side_or_send(
        || try_answer_question_from_side(engine, c, key, &p.text, &side_sender, intended_pending.as_deref()),
        || match to_outgrown_bot(engine, c.from, key, &p.text, &support, cfg) {
            Some(went) => {
                outgrown = true;
                went
            }
            None => crate::outbox::send_or_hold(engine, key, &p.text, sender, p.now).map_err(words),
        },
    );
    if came_back && went.is_err() {
        put_back_done(engine, key);
    }
    let (mut sent, answered_question) = went?;
    page_taken_up(engine, c, key, Some(&sent), at);
    if answered_question {
        note_talking(engine, c, key);
        return to_value(sent);
    }
    // Its bot took it, and noted yours in its conversation as it did.
    if outgrown {
        return to_value(sent);
    }
    if let Some(from_key) = from_agent.as_deref() {
        if let Some(warning) = crate::chatter::record_and_warn(&engine.board(), from_key, key) {
            sent.message = format!("{}\n\nWarning: {warning}", sent.message);
        }
    }
    note_talking(engine, c, key);
    to_bot.went(&support, key, &p.text, &sent);
    if matches!(c.from, From::Device | From::Phone) && sent.opened {
        return Err(format!("It needs someone at this device: {}", sent.message));
    }
    // What its user sent answers what was suggested and tagged, in every window at once, rather
    // than once its record shows the prompt. Not what an agent sent, nor what's only on the
    // clipboard for its app to take.
    if !sent.opened {
        forget_suggested(engine, c.from, key);
        if suggested {
            crate::turns::note_answer(key, "suggested", &p.text);
        }
        if p.done_after && !matches!(c.from, From::Command(_)) {
            engine.set_done_after(
                key,
                Some(crate::state::DoneAfterEntry {
                    at: crate::util::now_ms(),
                    archive: true,
                    by_user: true,
                    for_sent: true,
                    prompt_at: prompt_at_before,
                    ..Default::default()
                }),
            );
        } else if !matches!(c.from, From::Command(_)) {
            engine.clear_done_after(key);
            engine.set_done_after_kept(key, None);
        }
    }
    to_value(sent)
}

/// Takes a session out of the archive as it's sent something, before it's sent: you took it up
/// again, and a harness may not go on with one it archived (Codex resumes no archived thread).
/// Not for an agent's message here, which never resumes a session you archived (send.rs
/// `wakes`), only one it marked done itself (`back_for_its_starter`). A send goes on when this
/// fails, saying nothing of it: the message is what was asked for, and the session still shows
/// archived.
pub(super) fn unarchive_to_send(engine: &Handle, c: &Call, key: &str) {
    let archived = engine.find_session(key).is_some_and(|(_, s)| s.archived);
    if !unarchives(c.from, archived) {
        return;
    }
    match engine.archive(key, false) {
        Ok(_) => crate::dismissed::undone(key),
        Err(e) => eprintln!("Couldn't take {key} out of the archive to send it a message: {e:#}"),
    }
}

/// Whether a message from `from` takes a session out of the archive (`unarchive_to_send`).
pub(super) fn unarchives(from: &From, archived: bool) -> bool {
    archived && !matches!(from, From::Command(_))
}

/// Takes a session out of Done for a message from the one that started it and marked it done
/// (agentdone.rs `comes_back_for`), before it's sent, as news on a PR of its does (nudges.rs
/// `bring_back`): a bot files a helper once it has read its reply, and your feedback on what it
/// made comes after. True when it did. Any other archived session stays where it was put, and the
/// agent is told so: the board a send reads doesn't list one, and would say it's gone. One that
/// moved is left to the send, which names its copy.
pub(super) fn back_for_its_starter(engine: &Handle, from: &From, key: &str) -> Result<bool, String> {
    let From::Command(by) = from else { return Ok(false) };
    let Some((_, s)) = engine.find_session(key).filter(|(_, s)| s.archived && s.moved_to.is_none()) else { return Ok(false) };
    if !by.as_deref().is_some_and(|by| crate::agentdone::comes_back_for(&s, by, crate::util::now_ms())) {
        return Err(format!(
            "{} is done with: its user marked it done or archived it, or what was kept of it is gone. A message from another session doesn't bring it back, so nothing was sent. Its user can, by replying to it; or start a new session (`codealong start`), which can read what this one did with `codealong session transcript {key}`.",
            send::quoted(&s.title)
        ));
    }
    engine.archive(key, false).map_err(words)?;
    Ok(true)
}

/// Puts a session `back_for_its_starter` took out of Done back there, as what was sent didn't go:
/// left out, it would sit in its starter's list with nothing asked of it. Not one that started
/// all the same.
fn put_back_done(engine: &Handle, key: &str) {
    if !engine.find_session(key).is_some_and(|(_, s)| !s.archived && !s.live) {
        return;
    }
    match engine.archive(key, true) {
        Ok(_) => {
            engine.mark_done(vec![key.to_string()], true);
        }
        Err(e) => eprintln!("Couldn't put {key} back in Done after a message to it didn't go: {e:#}"),
    }
}

/// Takes away the replies suggested for a session and any tag on it, when it has either, as its
/// user sent it a prompt or answered a question or permission. Not for the command, where an
/// agent may have asked.
pub(super) fn forget_suggested(engine: &Handle, from: &From, key: &str) {
    if matches!(from, From::Command(_)) {
        return;
    }
    let moved = crate::board::MovedOn::Prompt { at: crate::util::now_ms() };
    let mut changed = false;
    if let Some(at) = crate::suggestions::current().sessions.get(key).map(|g| g.at) {
        match crate::suggestions::forget(&[(key.to_string(), at, moved)]) {
            Ok(true) => changed = true,
            Ok(false) => {}
            Err(e) => eprintln!("Couldn't forget the replies suggested for {key}: {e:#}"),
        }
    }
    if let Some(at) = crate::tags::current().sessions.get(key).map(|t| t.at) {
        match crate::tags::forget(&[(key.to_string(), at, moved)]) {
            Ok(true) => changed = true,
            Ok(false) => {}
            Err(e) => eprintln!("Couldn't forget the tag on {key}: {e:#}"),
        }
    }
    if changed {
        engine.suggested(false);
    }
}

/// Suggests replies for it, or picks choices of the questions it asks, in place of any it had,
/// or with neither takes them away (suggestions.rs). They're the session's until something is
/// sent to it or a turn of its starts. Says what was done, in a sentence.
pub(super) fn suggest(engine: &Handle, c: &Call) -> Result<Value, String> {
    let key = c.session()?;
    let p: params::Suggest = c.read()?;
    let Some(session) = engine.read(|b| b.session(key).map(|(_, s)| s.clone())) else {
        return Err("Codealong doesn't list that session.".into());
    };
    let replies = crate::suggestions::tidy(p.replies).map_err(words)?;
    let note = crate::suggestions::tidy_note(p.note).map_err(words)?;
    let n = replies.len();
    // Picks go by the questions it asks now. Replies to questions would only decline them, so a
    // session asking some gets picks instead.
    let picking = p.picks.iter().any(|p| !p.trim().is_empty());
    let pending = if picking || (n > 0 && send::waits_on_you(&session)) { pending_of(engine, key)? } else { None };
    // Answered where it runs, it may have gone on to other questions in the same turn since they
    // were read, which picks for those would answer.
    if let (true, Some(read), Some(now)) = (picking, p.pending.as_deref(), pending.as_ref()) {
        if now.id != read {
            return Err("It asks other questions now than the ones you read. Read them again (`codealong session pending`).".into());
        }
    }
    let asked = pending.map(|p| p.questions).unwrap_or_default();
    if n > 0 && !asked.is_empty() {
        return Err("It asks you questions, which a reply would decline: pick among its choices instead (`--pick`; `codealong session pending` lists them).".into());
    }
    let crate::suggestions::Picked { picks, why } = if picking { crate::suggestions::picked(&asked, &p.picks, &p.why).map_err(words)? } else { crate::suggestions::Picked { picks: BTreeMap::new(), why: BTreeMap::new() } };
    // What was read is where they answer from; without it (an older Mac's agent), where it stands.
    let read = p.prompt_at.unwrap_or(session.last_prompt_at);
    let suggesting = n > 0 || !picks.is_empty();
    if suggesting {
        if let Some(why) = crate::board::suggestion_refused(&session, read) {
            return Err(why);
        }
    }
    let filled = |v: Option<String>| v.map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
    let questions = picks.len();
    let suggested = suggesting.then(|| crate::model::Suggestions { replies, picks, why, note, by: filled(p.by), by_title: filled(p.by_title), at: crate::util::now_ms(), prompt_at: Some(read) });
    let changed = crate::suggestions::set(key, suggested).map_err(words)?;
    // Waited for whoever asked, so that what they read next (an agent's `codealong sessions`)
    // has them.
    let at = if changed { engine.suggested(true) } else { None };
    if *c.from == From::Here {
        return Ok(json!(at));
    }
    Ok(json!(match (n, questions) {
        (0, 1) => "Picked a choice for its question. It shows picked in the session's question in Codealong, to answer with a click, until it's answered or a turn of its starts.".to_string(),
        (0, q) if q > 1 => format!("Picked choices for its {q} questions. They show picked in the session's questions in Codealong, to answer with a click, until they're answered or a turn of its starts."),
        (0, _) if changed => "Took its suggested replies away.".to_string(),
        (0, _) => "It had no suggested replies.".to_string(),
        (1, _) => "Suggested a reply. It shows above the session's box in Codealong until something is sent to the session or a turn of its starts.".to_string(),
        (n, _) => format!("Suggested {n} replies. They show above the session's box in Codealong until something is sent to the session or a turn of its starts."),
    }))
}

/// Tags a session with an agent's read of where it stands, in place of any tag it had, or with
/// nothing said takes the tag away (tags.rs). It's the session's until something is sent to it
/// or a turn of its starts. Says what was done, in a sentence.
pub(super) fn tag(engine: &Handle, c: &Call) -> Result<Value, String> {
    let key = c.session()?;
    let mut p: params::Tag = c.read()?;
    let Some(session) = engine.read(|b| b.session(key).map(|(_, s)| s.clone())) else {
        return Err("Codealong doesn't list that session.".into());
    };
    if session.bot.is_some() && p.landing.as_deref().is_some_and(|l| !l.trim().is_empty()) {
        return Err("Bots don't have a code-landing state; leave --landing off.".into());
    }
    let now = crate::util::now_ms();
    // The words again, from when its last reply was written, which only this Mac knows: what
    // the command counted them from may have moved since.
    if let Some(said) = p.waits_words.as_deref() {
        p.waits_until = Some(crate::tags::waits_until(said, crate::insights::replied_at(&session), now, &crate::rule::Local).map_err(words)?);
    }
    let insight = crate::tags::read(&p, now).map_err(words)?;
    // What was read is where the tag speaks from; without it (an older Mac's agent), where it stands.
    let read = p.prompt_at.unwrap_or(session.last_prompt_at);
    if insight.is_some() {
        if let Some(why) = crate::board::read_refused(&session, read, "tag") {
            return Err(why);
        }
    }
    let tagging = insight.is_some();
    let tag = insight.map(|insight| crate::tags::Tag { insight, at: crate::util::now_ms(), prompt_at: read });
    let changed = crate::tags::set(key, tag).map_err(words)?;
    // Waited for whoever asked, so that what they read next (an agent's `codealong sessions`)
    // has it.
    let at = if changed { engine.suggested(true) } else { None };
    if *c.from == From::Here {
        return Ok(json!(at));
    }
    Ok(json!(match (tagging, changed) {
        (true, _) => "Tagged. It shows on the session in Codealong, over the decision model's read of it, until something is sent to the session or a turn of its starts.".to_string(),
        (false, true) => "Took its tag away.".to_string(),
        (false, false) => "It had no tag.".to_string(),
    }))
}

