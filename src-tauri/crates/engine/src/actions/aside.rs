//! Questions a session Codealong runs asked without waiting on them (`Adapter::asked_aside`,
//! Codex's `request_user_input_async`, codex/aside.rs): what its record says it asks, and the
//! message that answers them, which goes into the turn it's taking where its agent takes that
//! (`acp::steer`), else as its next prompt.

use codealong_peer::api;
use serde_json::Value;

use super::{cfg, sender_of, Call};
use crate::engine::Handle;
use crate::util::words;
use crate::{acp, harness, send};

/// What the session `key`, which Codealong runs, waits on you for: what its agent asks in the
/// process (`acp::pending`), else what it asked without waiting on it, from its record.
pub(super) fn hosted_pending(engine: &Handle, key: &str) -> Result<Option<api::Pending>, String> {
    if let Some(p) = acp::pending(key) {
        return Ok(Some(p));
    }
    let (cfg, board) = (cfg()?, engine.board());
    let Ok((s, account)) = harness::find(&board, &cfg, key) else { return Ok(None) };
    Ok(harness::adapter(s.harness).asked_aside(&harness::Ctx { account: &account }, s))
}

/// Answers the questions `id` with `answers`, or declines them (a deny without them), or sends
/// what you wrote with a deny (`saying`), which answers them too. None when `id` names nothing
/// asked aside, or it's allowed without answers.
pub(super) fn answer(engine: &Handle, c: &Call, key: &str, id: &str, answer: api::Answer, answers: Option<&Value>, saying: Option<&str>) -> Result<Option<Value>, String> {
    if answers.is_none() && answer != api::Answer::Deny {
        return Ok(None);
    }
    let (cfg, board) = (cfg()?, engine.board());
    let (s, account) = harness::find(&board, &cfg, key).map_err(words)?;
    let Some(text) = harness::adapter(s.harness).aside_reply(&harness::Ctx { account: &account }, s, id, answers) else { return Ok(None) };
    let text = match saying {
        Some(yours) => yours.to_string(),
        None => text.map_err(words)?,
    };
    let said = match acp::steer(key, &text).map_err(words)? {
        Some(said) => said,
        None => send::send_here(engine, key, &text, sender_of(c.from), false).map_err(words)?.message,
    };
    Ok(Some(Value::String(said)))
}

/// Outcome of attempting to resolve a hosted async aside question with a message.
#[derive(Debug, PartialEq)]
pub(super) enum AsideAnswer {
    /// Either a live blocking ACP permission/form is open or `id` does not name an aside question.
    NotAside,
    /// `id` named an aside question, but the rollout's active question has since changed or cleared.
    Stale,
    /// A blocking prompt or permission arrived during delivery; nothing was sent.
    Waits,
    /// The hosted adapter exited before delivery; do not reload or start a turn on a stopped session.
    Stopped,
    /// Delivered into the live session via steering or a follow-up send on its settled turn.
    Delivered(String),
    /// Delivery may already have occurred (unconfirmed steer or failed `hosted.json` rollback):
    /// preserve the original warning and never retry or release a held claim.
    Uncertain(send::Sent),
    /// The claimed held message's session moved before delivery could commit.
    Moved {
        from: String,
        copy: String,
        escalation: crate::engine::Escalation,
    },
}

/// Lightweight file metadata stamp `(len, mtime_ms)` captured outside the RPC writer lock so
/// pre-write guards never walk session directories or reparse full rollouts while holding it.
fn file_stamp(path: &std::path::Path) -> Option<(u64, i64)> {
    let meta = std::fs::metadata(path).ok()?;
    let mtime = crate::util::mtime_ms(path).unwrap_or(0);
    Some((meta.len(), mtime))
}

/// Fast pre-write check executed under the RPC writer lock or `TURN_SYNC`:
/// - `origins::moves_revision() == expected_rev` (single atomic load, zero `origins.json` I/O)
/// - Fast path: `stat(path) == expected_stamp` (microseconds, zero reads)
/// - Delta path: if the rollout grew slightly since validation, inspects ONLY the newly appended
///   bytes and aborts if a new aside question or turn-completion event appeared.
fn aside_write_guard_ok(expected_rev: u64, path: Option<&std::path::Path>, expected_stamp: Option<(u64, i64)>) -> bool {
    if crate::origins::moves_revision() != expected_rev {
        return false;
    }
    let (Some(path), Some((old_len, old_mtime))) = (path, expected_stamp) else {
        return true;
    };
    let Some((new_len, new_mtime)) = file_stamp(path) else {
        return false;
    };
    if new_len == old_len && new_mtime == old_mtime {
        return true;
    }
    if new_len < old_len {
        return false;
    }
    let delta = new_len - old_len;
    // Cap delta read under the writer lock; a huge burst aborts cleanly so outer revalidation runs.
    if delta > 64 * 1024 {
        return false;
    }
    let Some(text) = crate::util::read_range(path, old_len, new_len) else {
        return false;
    };
    !text.contains("request_user_input")
        && !text.contains("ask_user_question")
        && !text.contains("task_complete")
        && !text.contains("turn_aborted")
}

/// Answers an async aside question (`id`) with a message from a side conversation or held outbox
/// entry (`formatted` carries its sender byline for both `acp::steer_aside_if` and the live-only
/// `acp::send_live_if` fallback when the live turn has already settled), revalidating the aside
/// question ID, blocking pending state, live adapter status, and `check_exact` INSIDE
/// `send::at_the_box(key)` and validating a lightweight revision + file-stamp guard at the RPC
/// writer and `TURN_SYNC` commit boundaries without walking directories or reparsing rollouts.
pub(super) fn answer_saying(
    engine: &Handle,
    key: &str,
    id: &str,
    formatted: &str,
    sender: &send::Sender,
    check_exact: &dyn Fn() -> anyhow::Result<()>,
) -> Result<AsideAnswer, String> {
    let cfg = cfg()?;
    let board = engine.board();
    let (session, account) = harness::find(&board, &cfg, key).map_err(words)?;
    let record_path = harness::adapter(session.harness).aside_record_path(&harness::Ctx { account: &account }, session);
    let check_aside = || {
        let b = engine.board();
        let Ok((s, acct)) = harness::find(&b, &cfg, key) else { return Some(Err(anyhow::anyhow!("That session isn't on the board any more."))) };
        harness::adapter(s.harness).aside_reply(&harness::Ctx { account: &acct }, s, id, None)
    };
    let has_blocking = || acp::pending(key).is_some();
    let is_live = || acp::is_live(key);
    let escalates = |from: &str, copy: &str| {
        let (b, archived) = engine.snapshot();
        crate::engine::escalates_permissions(&cfg, &b, &archived, from, copy)
    };
    let guard_snap = std::cell::Cell::new((crate::origins::moves_revision(), record_path.as_deref().and_then(file_stamp)));
    let refresh_guard = || {
        guard_snap.set((crate::origins::moves_revision(), record_path.as_deref().and_then(file_stamp)));
    };
    let pre_write = || {
        let (rev, stamp) = guard_snap.get();
        aside_write_guard_ok(rev, record_path.as_deref(), stamp)
    };
    answer_saying_with(
        &has_blocking,
        &check_aside,
        &is_live,
        formatted,
        check_exact,
        &escalates,
        |f| send::at_the_box(key, f),
        |text| {
            refresh_guard();
            acp::steer_aside_if(key, text, &pre_write)
        },
        |text| {
            refresh_guard();
            acp::send_live_if(&account, key, text, acp::QueueAuthor::from_sender(sender), &pre_write)
        },
    )
}

fn classify_aside_delivery(
    res: anyhow::Result<Option<send::Sent>>,
    escalates: &dyn Fn(&str, &str) -> crate::engine::Escalation,
) -> Result<Option<AsideAnswer>, String> {
    match res {
        Ok(None) => Ok(None),
        Ok(Some(sent)) if sent.uncertain => Ok(Some(AsideAnswer::Uncertain(sent))),
        Ok(Some(sent)) => Ok(Some(AsideAnswer::Delivered(sent.message))),
        Err(e) if e.is::<send::WaitsOnItsUser>() => Ok(Some(AsideAnswer::Waits)),
        Err(e) if e.is::<send::DeliveryUncertain>() => Ok(Some(AsideAnswer::Uncertain(send::Sent { uncertain: true, ..send::sent(format!("{e:#}")) }))),
        Err(e) if e.is::<send::SessionMoved>() => match crate::outbox::classify_send(Err(e), |f, c| escalates(f, c)) {
            crate::outbox::Went::Moved { from, copy, escalation } => Ok(Some(AsideAnswer::Moved { from, copy, escalation })),
            _ => unreachable!(),
        },
        Err(e) => Err(words(e)),
    }
}

fn revalidate_aside(
    has_blocking_pending: &dyn Fn() -> bool,
    check_aside: &dyn Fn() -> Option<anyhow::Result<String>>,
    is_live: &dyn Fn() -> bool,
    check_exact: &dyn Fn() -> anyhow::Result<()>,
    escalates: &dyn Fn(&str, &str) -> crate::engine::Escalation,
) -> Result<Option<AsideAnswer>, String> {
    match check_aside() {
        None => return Ok(Some(AsideAnswer::NotAside)),
        Some(Err(_)) => return Ok(Some(AsideAnswer::Stale)),
        Some(Ok(_)) if has_blocking_pending() => return Ok(Some(AsideAnswer::Stale)),
        Some(Ok(_)) => {}
    }
    if !is_live() {
        return Ok(Some(AsideAnswer::Stopped));
    }
    classify_aside_delivery(check_exact().map(|()| None), escalates)
}

#[allow(clippy::too_many_arguments)]
fn answer_saying_with(
    has_blocking_pending: &dyn Fn() -> bool,
    check_aside: &dyn Fn() -> Option<anyhow::Result<String>>,
    is_live: &dyn Fn() -> bool,
    formatted: &str,
    check_exact: &dyn Fn() -> anyhow::Result<()>,
    escalates: &dyn Fn(&str, &str) -> crate::engine::Escalation,
    with_box: impl Fn(&mut dyn FnMut() -> Result<AsideAnswer, String>) -> Result<AsideAnswer, String>,
    mut steer: impl FnMut(&str) -> anyhow::Result<Option<send::Sent>>,
    mut send_live: impl FnMut(&str) -> anyhow::Result<Option<send::Sent>>,
) -> Result<AsideAnswer, String> {
    // Fast pre-check before contending on the session's input box.
    if let Some(early) = revalidate_aside(has_blocking_pending, check_aside, is_live, check_exact, escalates)? {
        return Ok(early);
    }
    let expanded = crate::attachments::expand(formatted, crate::attachments::Style::Path);
    with_box(&mut || {
        // Revalidate question ID, blocking prompt, liveness, and move leg INSIDE `at_the_box`
        // right before committing steer AND again before `send_live` if steer returns `None`.
        if let Some(early) = revalidate_aside(has_blocking_pending, check_aside, is_live, check_exact, escalates)? {
            return Ok(early);
        }
        if let Some(outcome) = classify_aside_delivery(steer(&expanded), escalates)? {
            return Ok(outcome);
        }
        if let Some(early) = revalidate_aside(has_blocking_pending, check_aside, is_live, check_exact, escalates)? {
            return Ok(early);
        }
        match classify_aside_delivery(send_live(&expanded), escalates)? {
            Some(outcome) => Ok(outcome),
            None => {
                // `send_live_if` may have aborted under `TURN_SYNC` because a newer question or
                // move arrived (or another turn began): classify the actual current state cleanly.
                if let Some(after) = revalidate_aside(has_blocking_pending, check_aside, is_live, check_exact, escalates)? {
                    return Ok(after);
                }
                Ok(AsideAnswer::Stopped)
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_or_displaced_aside_question_does_not_steer_or_send() {
        let mut steered = false;
        let mut sent = false;
        let ok_check = || Ok(());
        let unknown_esc = |_: &str, _: &str| crate::engine::Escalation::Unknown;
        let direct = |f: &mut dyn FnMut() -> Result<AsideAnswer, String>| f();
        // Case 1: question A was replaced by question B between initial lookup and delivery:
        // `Codex::aside_reply` returns `Some(Err("It isn't asking that any more."))`.
        let out = answer_saying_with(
            &|| false,
            &|| Some(Err(anyhow::anyhow!("It isn't asking that any more."))),
            &|| true,
            "Answer for A",
            &ok_check,
            &unknown_esc,
            direct,
            |_| {
                steered = true;
                Ok(Some(send::sent("Steered.".into())))
            },
            |_| {
                sent = true;
                Ok(Some(send::sent("Sent.".into())))
            },
        )
        .unwrap();
        assert_eq!(out, AsideAnswer::Stale);
        assert!(!steered && !sent, "stale aside question must neither steer nor send");

        // Case 2: a blocking ACP permission arrived after the side reply matched an async
        // question -> must return `Stale` (not `NotAside`), so the permission stays open and the
        // side message falls through to the outbox instead of failing on the ACP form path.
        let displaced = answer_saying_with(
            &|| true,
            &|| Some(Ok("decline".into())),
            &|| true,
            "Answer for A",
            &ok_check,
            &unknown_esc,
            direct,
            |_| {
                steered = true;
                Ok(Some(send::sent("Steered.".into())))
            },
            |_| {
                sent = true;
                Ok(Some(send::sent("Sent.".into())))
            },
        )
        .unwrap();
        assert_eq!(displaced, AsideAnswer::Stale);
        assert!(!steered && !sent, "displaced aside must neither steer nor send");
    }

    #[test]
    fn stopped_hosted_adapter_is_not_reloaded_while_live_settled_turn_sends() {
        let ok_check = || Ok(());
        let unknown_esc = |_: &str, _: &str| crate::engine::Escalation::Unknown;
        let direct = |f: &mut dyn FnMut() -> Result<AsideAnswer, String>| f();
        // Case 1: hosted adapter already exited before check -> must stay stopped.
        let mut steered = false;
        let mut sent = false;
        let stopped = answer_saying_with(
            &|| false,
            &|| Some(Ok("decline".into())),
            &|| false,
            "Answer for A",
            &ok_check,
            &unknown_esc,
            direct,
            |_| {
                steered = true;
                Ok(None)
            },
            |_| {
                sent = true;
                Ok(Some(send::sent("Reloaded!".into())))
            },
        )
        .unwrap();
        assert_eq!(stopped, AsideAnswer::Stopped);
        assert!(!steered && !sent, "exited hosted adapter must not be reloaded or sent to");

        // Case 2: hosted adapter exits BETWEEN initial `is_live` check and `send_live` fallback
        // (`steer` returns `None`, `send_live` sees no writable loaded adapter and returns `None`).
        let exited_mid_fallback = answer_saying_with(
            &|| false,
            &|| Some(Ok("decline".into())),
            &|| true,
            "Answer for A",
            &ok_check,
            &unknown_esc,
            direct,
            |_| Ok(None),
            |_| Ok(None),
        )
        .unwrap();
        assert_eq!(exited_mid_fallback, AsideAnswer::Stopped);

        // Case 3: hosted adapter is still live, turn just settled (`steer` returns `None`) -> sends.
        let mut sent_text = None;
        let settled = answer_saying_with(
            &|| false,
            &|| Some(Ok("decline".into())),
            &|| true,
            "Answer for A",
            &ok_check,
            &unknown_esc,
            direct,
            |_| Ok(None),
            |text| {
                sent_text = Some(text.to_string());
                Ok(Some(send::sent("Delivered on settled turn.".into())))
            },
        )
        .unwrap();
        assert_eq!(settled, AsideAnswer::Delivered("Delivered on settled turn.".into()));
        assert_eq!(sent_text.as_deref(), Some("Answer for A"));
    }

    #[test]
    fn aside_delivery_preserves_waits_delivery_uncertain_and_uncertain_steer() {
        let ok_check = || Ok(());
        let unknown_esc = |_: &str, _: &str| crate::engine::Escalation::Unknown;
        let direct = |f: &mut dyn FnMut() -> Result<AsideAnswer, String>| f();
        // Case 1: `steer_aside` returns `Sent { uncertain: true }` -> preserves uncertain flag and
        // original warning without falling back to `send_live`.
        let mut fallback_called = false;
        let uncertain_steer = answer_saying_with(
            &|| false,
            &|| Some(Ok("decline".into())),
            &|| true,
            "Answer",
            &ok_check,
            &unknown_esc,
            direct,
            |_| Ok(Some(send::Sent { uncertain: true, ..send::sent("Steer timed out after write; check the session.".into()) })),
            |_| {
                fallback_called = true;
                Ok(Some(send::sent("Fallback".into())))
            },
        )
        .unwrap();
        assert!(!fallback_called, "uncertain steer must not fall back to send_live");
        assert_eq!(
            uncertain_steer,
            AsideAnswer::Uncertain(send::Sent { uncertain: true, ..send::sent("Steer timed out after write; check the session.".into()) }),
        );

        // Case 2: blocking permission arrives during `send_live` -> `WaitsOnItsUser` maps to `AsideAnswer::Waits`
        // (not an opaque error string) so side replies fall through to the outbox and `use_held` releases cleanly.
        let waits = answer_saying_with(
            &|| false,
            &|| Some(Ok("decline".into())),
            &|| true,
            "Answer",
            &ok_check,
            &unknown_esc,
            direct,
            |_| Ok(None),
            |_| Err(anyhow::Error::new(send::WaitsOnItsUser { to: "codex:c:1".into(), title: "Fix".into(), agent: true })),
        )
        .unwrap();
        assert_eq!(waits, AsideAnswer::Waits);

        // Case 3: tentative ACP enqueue fails to roll back -> `DeliveryUncertain` maps to `AsideAnswer::Uncertain`
        // so `use_held` finalizes with `ClaimEnd::Uncertain` instead of making the held copy retryable.
        let rollback_err = answer_saying_with(
            &|| false,
            &|| Some(Ok("decline".into())),
            &|| true,
            "Answer",
            &ok_check,
            &unknown_esc,
            direct,
            |_| Ok(None),
            |_| Err(anyhow::Error::new(send::DeliveryUncertain("hosted.json rollback failed".into()))),
        )
        .unwrap();
        assert_eq!(
            rollback_err,
            AsideAnswer::Uncertain(send::Sent { uncertain: true, ..send::sent("hosted.json rollback failed".into()) }),
        );
    }

    #[test]
    fn aside_revalidates_claimed_leg_and_question_id_inside_input_box_before_steer_and_send_live() {
        let unknown_esc = |_: &str, _: &str| crate::engine::Escalation::Unknown;
        let direct = |f: &mut dyn FnMut() -> Result<AsideAnswer, String>| f();
        let moved_err = || -> anyhow::Result<()> {
            Err(send::SessionMoved {
                from: "codex:one:a".into(),
                to: "codex:bypass:b".into(),
                message: "moved".into(),
                escalates: Some(true),
            }
            .into())
        };

        // Case 1: round-trip / move detected before `steer` -> returns `Moved` without steering or sending.
        let mut steered = false;
        let mut sent = false;
        let before_steer = answer_saying_with(
            &|| false,
            &|| Some(Ok("decline".into())),
            &|| true,
            "Held answer",
            &moved_err,
            &unknown_esc,
            direct,
            |_| {
                steered = true;
                Ok(Some(send::sent("Steered".into())))
            },
            |_| {
                sent = true;
                Ok(Some(send::sent("Sent".into())))
            },
        )
        .unwrap();
        assert_eq!(
            before_steer,
            AsideAnswer::Moved { from: "codex:one:a".into(), copy: "codex:bypass:b".into(), escalation: crate::engine::Escalation::Escalates }
        );
        assert!(!steered && !sent);

        // Case 2: pre-check + in-box pre-steer check pass, `steer` returns `Ok(None)`, move
        // completes before `send_live` -> check before `send_live` rejects with `Moved` without sending.
        let checks = std::sync::atomic::AtomicUsize::new(0);
        let check_on_third = || -> anyhow::Result<()> {
            if checks.fetch_add(1, std::sync::atomic::Ordering::SeqCst) < 2 {
                Ok(())
            } else {
                moved_err()
            }
        };
        let before_live = answer_saying_with(
            &|| false,
            &|| Some(Ok("decline".into())),
            &|| true,
            "Held answer",
            &check_on_third,
            &unknown_esc,
            direct,
            |_| Ok(None),
            |_| {
                sent = true;
                Ok(Some(send::sent("Sent".into())))
            },
        )
        .unwrap();
        assert_eq!(
            before_live,
            AsideAnswer::Moved { from: "codex:one:a".into(), copy: "codex:bypass:b".into(), escalation: crate::engine::Escalation::Escalates }
        );
        assert!(!sent, "must not call send_live after move detected between steer and send_live");

        // Case 3 (Finding 6): question A is replaced by question B WHILE this caller waits on
        // `send::at_the_box(key)` -> in-box revalidation sees `Stale` and NEITHER `steer` NOR
        // `send_live` delivers A's answer onto B!
        let key = "codex:one:aside-box-replace";
        let active_question = std::sync::Arc::new(std::sync::Mutex::new("q-A".to_string()));
        let (box_held_tx, box_held_rx) = std::sync::mpsc::channel();
        let (precheck_done_tx, precheck_done_rx) = std::sync::mpsc::channel();
        let (release_box_tx, release_box_rx) = std::sync::mpsc::channel();

        let holder = std::thread::spawn(move || {
            send::at_the_box(key, || {
                box_held_tx.send(()).unwrap();
                release_box_rx.recv().unwrap();
            });
        });
        box_held_rx.recv().unwrap();

        let q_worker = active_question.clone();
        let steered_atomic = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let sent_atomic = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let st_w = steered_atomic.clone();
        let sn_w = sent_atomic.clone();
        let worker = std::thread::spawn(move || {
            let calls = std::sync::atomic::AtomicUsize::new(0);
            let check_aside = || {
                let current = q_worker.lock().unwrap().clone();
                if calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
                    precheck_done_tx.send(()).unwrap();
                }
                if current == "q-A" {
                    Some(Ok("decline".into()))
                } else {
                    Some(Err(anyhow::anyhow!("It isn't asking that any more.")))
                }
            };
            answer_saying_with(
                &|| false,
                &check_aside,
                &|| true,
                "Answer for A",
                &|| Ok(()),
                &|_, _| crate::engine::Escalation::Unknown,
                |f| send::at_the_box(key, f),
                |_| {
                    st_w.store(true, std::sync::atomic::Ordering::SeqCst);
                    Ok(Some(send::sent("Steered onto B!".into())))
                },
                |_| {
                    sn_w.store(true, std::sync::atomic::Ordering::SeqCst);
                    Ok(Some(send::sent("Sent onto B!".into())))
                },
            )
        });
        // Wait until worker passed pre-check for `q-A` and is waiting on `at_the_box(key)`,
        // then replace `q-A` with `q-B` and release the box.
        precheck_done_rx.recv().unwrap();
        *active_question.lock().unwrap() = "q-B".into();
        release_box_tx.send(()).unwrap();
        holder.join().unwrap();

        let outcome = worker.join().unwrap().unwrap();
        assert_eq!(outcome, AsideAnswer::Stale, "replacing question while waiting on input box must return Stale");
        assert!(!steered_atomic.load(std::sync::atomic::Ordering::SeqCst), "must not steer stale answer onto q-B");
        assert!(!sent_atomic.load(std::sync::atomic::Ordering::SeqCst), "must not send_live stale answer onto q-B");

        // Finding 12 (PR #504): Question replaced AFTER in-box validation passes and right BEFORE
        // the steer RPC write executes -> `steer_aside_if`'s pre-write guard aborts before wire
        // write (`Ok(None)`), and `answer_saying_with` immediately revalidates and returns `Stale`
        // without calling `send_live`!
        let active_q2 = std::sync::Arc::new(std::sync::Mutex::new("q-A".to_string()));
        let mut wire_wrote = false;
        let mut live_sent = false;
        let q2_check = active_q2.clone();
        let check_aside2 = || {
            if *q2_check.lock().unwrap() == "q-A" {
                Some(Ok("decline".into()))
            } else {
                Some(Err(anyhow::anyhow!("It isn't asking that any more.")))
            }
        };
        let q2_steer = active_q2.clone();
        let prewrite_outcome = answer_saying_with(
            &|| false,
            &check_aside2,
            &|| true,
            "Answer for A",
            &|| Ok(()),
            &|_, _| crate::engine::Escalation::Unknown,
            |f| f(),
            |_text| {
                // Simulate harness replacing `q-A` with `q-B` while preparing attachments / waiting
                // for the RPC writer lock, BEFORE `wanted` runs under the RPC writer lock.
                *q2_steer.lock().unwrap() = "q-B".into();
                let pre_write_ok = check_aside2().is_some_and(|r| r.is_ok());
                if !pre_write_ok {
                    return Ok(None);
                }
                wire_wrote = true;
                Ok(Some(send::sent("Steered onto B!".into())))
            },
            |_| {
                live_sent = true;
                Ok(Some(send::sent("Sent onto B!".into())))
            },
        )
        .unwrap();
        assert_eq!(prewrite_outcome, AsideAnswer::Stale);
        assert!(!wire_wrote && !live_sent, "pre-write question replacement must abort before wire write and skip send_live");

        // Finding 14 (PR #507): Question replaced while `send_live_if` waited on `TURN_SYNC` ->
        // `send_live` aborts (`Ok(None)`), and `answer_saying_with` revalidates and returns `Stale`
        // (NOT `Stopped`) without committing A's answer as ordinary text!
        let active_q3 = std::sync::Arc::new(std::sync::Mutex::new("q-A".to_string()));
        let q3_check = active_q3.clone();
        let check_aside3 = || {
            if *q3_check.lock().unwrap() == "q-A" {
                Some(Ok("decline".into()))
            } else {
                Some(Err(anyhow::anyhow!("It isn't asking that any more.")))
            }
        };
        let q3_live = active_q3.clone();
        let live_wait_outcome = answer_saying_with(
            &|| false,
            &check_aside3,
            &|| true,
            "Answer for A",
            &|| Ok(()),
            &|_, _| crate::engine::Escalation::Unknown,
            |f| f(),
            |_| Ok(None),
            |_| {
                // Simulate question B replacing question A while `send_live_if` waited on `TURN_SYNC`.
                *q3_live.lock().unwrap() = "q-B".into();
                Ok(None)
            },
        )
        .unwrap();
        assert_eq!(live_wait_outcome, AsideAnswer::Stale, "question replacement during send_live TURN_SYNC wait must return Stale");

        // Finding 15 (PR #507): Lightweight `aside_write_guard_ok` validates revision + rollout
        // file stamp/delta without walking directories or reparsing the rollout.
        let dir = crate::store::test_dir("aside-write-guard");
        let rollout = dir.join("rollout.jsonl");
        std::fs::write(&rollout, "{\"type\":\"event_msg\",\"payload\":{\"type\":\"request_user_input\",\"id\":\"q-A\"}}\n").unwrap();
        let rev = crate::origins::moves_revision();
        let stamp = file_stamp(&rollout);
        assert!(aside_write_guard_ok(rev, Some(&rollout), stamp), "unchanged rev and file stamp must pass fast path");
        assert!(!aside_write_guard_ok(rev.wrapping_add(1), Some(&rollout), stamp), "changed origins revision must abort without disk I/O");
        // Harmless streaming append passes; appended new question aborts.
        {
            use std::io::Write;
            let mut f = std::fs::OpenOptions::new().append(true).open(&rollout).unwrap();
            writeln!(f, "{{\"type\":\"event_msg\",\"payload\":{{\"type\":\"agent_message\",\"message\":\"thinking\"}}}}").unwrap();
        }
        assert!(aside_write_guard_ok(rev, Some(&rollout), stamp), "harmless streaming append should not spuriously abort");
        {
            use std::io::Write;
            let mut f = std::fs::OpenOptions::new().append(true).open(&rollout).unwrap();
            writeln!(f, "{{\"type\":\"event_msg\",\"payload\":{{\"type\":\"request_user_input\",\"id\":\"q-B\"}}}}").unwrap();
        }
        assert!(!aside_write_guard_ok(rev, Some(&rollout), stamp), "new aside question appended to rollout must abort pre-write");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
