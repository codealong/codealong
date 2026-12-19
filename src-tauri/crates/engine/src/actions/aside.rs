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
/// process (`acp::pending`), else what it asked without waiting on it, from its record. When
/// `intended_id` names an async aside question and no blocking ACP prompt is open, preserves a
/// temporarily missing/unreadable rollout (`AsideRecordUnavailable`) as an error instead of
/// flattening it to `None`.
pub(super) fn hosted_pending_for(engine: &Handle, key: &str, intended_id: Option<&str>) -> Result<Option<api::Pending>, String> {
    let blocking = acp::pending(key);
    if blocking.is_some() {
        return Ok(blocking);
    }
    let (cfg, board) = (cfg()?, engine.board());
    let Ok((s, _)) = harness::find(&board, &cfg, key) else { return Ok(None) };
    hosted_pending_checked(&cfg, s, None, intended_id)
}

pub(crate) fn hosted_pending_checked(
    cfg: &crate::config::Config,
    s: &crate::model::Session,
    blocking: Option<api::Pending>,
    intended_id: Option<&str>,
) -> Result<Option<api::Pending>, String> {
    if let Some(p) = blocking {
        return Ok(Some(p));
    }
    let Some(account) = harness::account_of(cfg, s) else {
        return Ok(None);
    };
    let ctx = harness::Ctx::of(&account);
    let Some(adapter) = harness::adapter(s.harness).asks_aside() else { return Ok(None) };
    match adapter.asked_aside_checked(&ctx, s) {
        Ok(pending) => Ok(pending),
        Err(e)
            if e.is::<crate::harness::AsideRecordUnavailable>()
                && intended_id.is_some_and(|id| adapter.recognizes_aside_id(id)) =>
        {
            Err("That session's record isn't readable right now; nothing was sent. Try again.".into())
        }
        Err(_) => Ok(None),
    }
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
    let Some(text) = harness::adapter(s.harness).asks_aside().and_then(|a| a.aside_reply(&harness::Ctx::of(&account), s, id, answers)) else { return Ok(None) };
    let text = match saying {
        Some(yours) => yours.to_string(),
        None => text.map_err(words)?,
    };
    // Into the turn it's taking, which has it from then on, though its record shows it only once
    // its agent takes it (`acp::answered_aside`); else as its next prompt, which its record has
    // as the turn begins. One whose steer went unconfirmed is noted too: it may well be in the
    // turn, so, as Send now doesn't put such a message back, it isn't offered again to be sent
    // twice, and the turn ending without it asks it again.
    let said = match acp::steer(key, &text).map_err(words)? {
        Some(said) => {
            acp::note_answered_aside(key, id);
            said
        }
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
    /// The session is still live with the same open question, but a concurrent turn or file/origins
    /// change invalidated the pre-write guard before commit; keep held and retry.
    Retry,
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

/// Combined pre-validation snapshot of `origins.json` (in-process `moves_revision` + on-disk
/// metadata/inode/tail) and the session's rollout file identity. Captured BEFORE `revalidate_aside`,
/// re-resolved and verified unchanged AFTER `revalidate_aside`, and re-checked inside the RPC
/// writer / `TURN_SYNC` lock against the exact validated `record_path` (no directory walk under
/// lock): any rollout change (replacement `AgentMessage`, `user_message`, truncation, same-length
/// rewrite), newly appearing rollout, or external `origins.json` replacement aborts cleanly so
/// outer revalidation runs with Codex's real rollout parser instead of heuristic string checks.
#[derive(Debug, Clone, PartialEq, Eq)]
struct AsideGuardSnapshot {
    origins: crate::origins::SnapshotStamp,
    record_path: Option<std::path::PathBuf>,
    record: Option<(u64, u128, Option<(u64, u64)>, u64)>,
}

fn capture_aside_guard(origins_path: &std::path::Path, record_path: Option<std::path::PathBuf>) -> AsideGuardSnapshot {
    let record = record_path.as_deref().and_then(crate::util::file_stamp);
    AsideGuardSnapshot {
        origins: crate::origins::snapshot_stamp_at(origins_path),
        record_path,
        record,
    }
}

fn aside_guard_post_validation_valid(
    expected: &AsideGuardSnapshot,
    origins_path: &std::path::Path,
    resolve_record_path: &dyn Fn() -> Option<std::path::PathBuf>,
) -> bool {
    if expected.record.is_none() {
        return false;
    }
    capture_aside_guard(origins_path, resolve_record_path()) == *expected
}

fn aside_guard_pre_write_valid(expected: &AsideGuardSnapshot, origins_path: &std::path::Path) -> bool {
    let (Some(path), Some(stamp)) = (expected.record_path.as_deref(), expected.record) else {
        return false;
    };
    crate::origins::snapshot_stamp_at(origins_path) == expected.origins && crate::util::file_stamp(path) == Some(stamp)
}

/// Answers an async aside question (`id`) with a message from a side conversation or held outbox
/// entry (`formatted` carries its sender byline for both `acp::steer_aside_if` and the live-only
/// `acp::send_live_if` fallback when the live turn has already settled), capturing a combined
/// `origins` + dynamically resolved rollout snapshot BEFORE revalidation inside
/// `send::at_the_box(key)`, confirming it stayed unchanged (and present) AFTER revalidation, and
/// verifying that exact snapshot at the RPC writer and `TURN_SYNC` commit boundaries.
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
    let (_, account) = harness::find(&board, &cfg, key).map_err(words)?;
    let origins_path = crate::origins::path();
    let resolve_record_path = || {
        let b = engine.board();
        let Ok((s, acct)) = harness::find(&b, &cfg, key) else { return None };
        harness::adapter(s.harness).asks_aside().and_then(|a| a.aside_record_path(&harness::Ctx::of(&acct), s))
    };
    let check_aside = || {
        let b = engine.board();
        let Ok((s, acct)) = harness::find(&b, &cfg, key) else { return Some(Err(anyhow::anyhow!("That session isn't on the board any more."))) };
        harness::adapter(s.harness).asks_aside().and_then(|a| a.aside_reply(&harness::Ctx::of(&acct), s, id, None))
    };
    let has_blocking = || acp::pending(key).is_some();
    let is_live = || acp::is_live(key);
    let escalates = |from: &str, copy: &str| {
        let (b, archived) = engine.snapshot();
        crate::engine::escalates_permissions(&cfg, &b, &archived, from, copy)
    };
    let capture = || capture_aside_guard(&origins_path, resolve_record_path());
    let post_valid = |snap: &AsideGuardSnapshot| aside_guard_post_validation_valid(snap, &origins_path, &resolve_record_path);
    answer_saying_with(
        &has_blocking,
        &check_aside,
        &is_live,
        formatted,
        check_exact,
        &escalates,
        &capture,
        &post_valid,
        |f| send::at_the_box(key, f),
        |text, snap| {
            let pre_write = || aside_guard_pre_write_valid(snap, &origins_path);
            let steered = acp::steer_aside_if(key, text, &pre_write);
            // Confirmed or not, as `answer` notes it.
            if matches!(steered, Ok(Some(_))) {
                acp::note_answered_aside(key, id);
            }
            steered
        },
        |text, snap| {
            let pre_write = || aside_guard_pre_write_valid(snap, &origins_path);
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
        Some(Err(e)) if e.is::<crate::harness::AsideRecordUnavailable>() => return Ok(Some(AsideAnswer::Retry)),
        Some(Err(_)) => return Ok(Some(AsideAnswer::Stale)),
        Some(Ok(_)) if has_blocking_pending() => return Ok(Some(AsideAnswer::Stale)),
        Some(Ok(_)) => {}
    }
    if !is_live() {
        return Ok(Some(AsideAnswer::Stopped));
    }
    classify_aside_delivery(check_exact().map(|()| None), escalates)
}

/// Captures a guard snapshot BEFORE running `revalidate_aside` and verifies it STILL matches
/// AFTER `revalidate_aside` returns: if a rollout update or move raced with validation, retries
/// once so we never adopt a post-validation state as the accepted baseline, returning `Retry` if
/// the record is still moving.
fn validate_with_snapshot<S>(
    has_blocking_pending: &dyn Fn() -> bool,
    check_aside: &dyn Fn() -> Option<anyhow::Result<String>>,
    is_live: &dyn Fn() -> bool,
    check_exact: &dyn Fn() -> anyhow::Result<()>,
    escalates: &dyn Fn(&str, &str) -> crate::engine::Escalation,
    capture_snap: &dyn Fn() -> S,
    snap_valid: &dyn Fn(&S) -> bool,
) -> Result<Result<S, AsideAnswer>, String> {
    for _ in 0..2 {
        let snap = capture_snap();
        if let Some(early) = revalidate_aside(has_blocking_pending, check_aside, is_live, check_exact, escalates)? {
            return Ok(Err(early));
        }
        if snap_valid(&snap) {
            return Ok(Ok(snap));
        }
    }
    if let Some(after) = revalidate_aside(has_blocking_pending, check_aside, is_live, check_exact, escalates)? {
        return Ok(Err(after));
    }
    Ok(Err(AsideAnswer::Retry))
}

#[allow(clippy::too_many_arguments)]
fn answer_saying_with<S>(
    has_blocking_pending: &dyn Fn() -> bool,
    check_aside: &dyn Fn() -> Option<anyhow::Result<String>>,
    is_live: &dyn Fn() -> bool,
    formatted: &str,
    check_exact: &dyn Fn() -> anyhow::Result<()>,
    escalates: &dyn Fn(&str, &str) -> crate::engine::Escalation,
    capture_snap: &dyn Fn() -> S,
    snap_valid: &dyn Fn(&S) -> bool,
    with_box: impl Fn(&mut dyn FnMut() -> Result<AsideAnswer, String>) -> Result<AsideAnswer, String>,
    mut steer: impl FnMut(&str, &S) -> anyhow::Result<Option<send::Sent>>,
    mut send_live: impl FnMut(&str, &S) -> anyhow::Result<Option<send::Sent>>,
) -> Result<AsideAnswer, String> {
    // Fast pre-check before contending on the session's input box.
    if let Some(early) = revalidate_aside(has_blocking_pending, check_aside, is_live, check_exact, escalates)? {
        return Ok(early);
    }
    let expanded = crate::attachments::expand(formatted, crate::attachments::Style::Path);
    with_box(&mut || {
        // Capture snapshot BEFORE validation and verify AFTER validation so steer and send_live
        // never baseline a question or move that arrived mid-validation.
        let snap = match validate_with_snapshot(has_blocking_pending, check_aside, is_live, check_exact, escalates, capture_snap, snap_valid)? {
            Ok(s) => s,
            Err(early) => return Ok(early),
        };
        if let Some(outcome) = classify_aside_delivery(steer(&expanded, &snap), escalates)? {
            return Ok(outcome);
        }
        let snap = match validate_with_snapshot(has_blocking_pending, check_aside, is_live, check_exact, escalates, capture_snap, snap_valid)? {
            Ok(s) => s,
            Err(early) => return Ok(early),
        };
        match classify_aside_delivery(send_live(&expanded, &snap), escalates)? {
            Some(outcome) => Ok(outcome),
            None => {
                // `send_live_if` aborted under `TURN_SYNC` because a newer question/move arrived,
                // the adapter exited, a turn started, or the pre-write snapshot changed. Revalidate
                // to classify terminal states (`Stale`/`Moved`/`Stopped`), else return `Retry`
                // while the session is still live with the same open question.
                if let Some(after) = revalidate_aside(has_blocking_pending, check_aside, is_live, check_exact, escalates)? {
                    return Ok(after);
                }
                Ok(AsideAnswer::Retry)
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
            &|| (),
            &|_| true,
            direct,
            |_, _| {
                steered = true;
                Ok(Some(send::sent("Steered.".into())))
            },
            |_, _| {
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
            &|| (),
            &|_| true,
            direct,
            |_, _| {
                steered = true;
                Ok(Some(send::sent("Steered.".into())))
            },
            |_, _| {
                sent = true;
                Ok(Some(send::sent("Sent.".into())))
            },
        )
        .unwrap();
        assert_eq!(displaced, AsideAnswer::Stale);
        assert!(!steered && !sent, "displaced aside must neither steer nor send");

        // Case 3 (Finding 7, PR #516): Temporarily missing/unreadable rollout returns typed
        // `AsideRecordUnavailable` -> classified as `AsideAnswer::Retry` (NOT `Stale`), so a
        // side reply aborts cleanly with retry instead of falling through to `send_or_hold`!
        let unavailable = answer_saying_with(
            &|| false,
            &|| Some(Err(anyhow::Error::new(crate::harness::AsideRecordUnavailable))),
            &|| true,
            "Answer for A",
            &ok_check,
            &unknown_esc,
            &|| (),
            &|_| true,
            direct,
            |_, _| {
                steered = true;
                Ok(Some(send::sent("Steered.".into())))
            },
            |_, _| {
                sent = true;
                Ok(Some(send::sent("Sent.".into())))
            },
        )
        .unwrap();
        assert_eq!(unavailable, AsideAnswer::Retry, "temporarily missing rollout must return Retry, never Stale");
        assert!(!steered && !sent);

        // Verify Codex's real `aside_reply` distinguishes a missing rollout (`AsideRecordUnavailable`)
        // from a parsed rollout whose question cleared/changed.
        let missing_home = crate::store::test_dir("codex-aside-missing-rollout");
        let acct = crate::config::AccountCfg {
            name: "cx".into(),
            harness: "codex".into(),
            home: missing_home.display().to_string(),
            command: None,
            start: None,
            acp: None,
            monthly: None,
            per_token: false,
            usage_cap: None,
            disabled: false,
            chrome_profile: None,
            effort: None,
        };
        let sess = crate::fixtures::session("codex:cx:missing-thread");
        let codex_err = harness::adapter(crate::model::Harness::Codex)
            .asks_aside()
            .unwrap()
            .aside_reply(&harness::Ctx::of(&acct), &sess, "aside-call_1", None)
            .expect("aside id should be recognized")
            .unwrap_err();
        assert!(codex_err.is::<crate::harness::AsideRecordUnavailable>(), "missing rollout must return AsideRecordUnavailable: {codex_err:#}");
        let _ = std::fs::remove_dir_all(&missing_home);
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
            &|| (),
            &|_| true,
            direct,
            |_, _| {
                steered = true;
                Ok(None)
            },
            |_, _| {
                sent = true;
                Ok(Some(send::sent("Reloaded!".into())))
            },
        )
        .unwrap();
        assert_eq!(stopped, AsideAnswer::Stopped);
        assert!(!steered && !sent, "exited hosted adapter must not be reloaded or sent to");

        // Case 2: hosted adapter exits BETWEEN initial `is_live` check and `send_live` fallback
        // (`is_live` flips to false, so post-call revalidation returns `AsideAnswer::Stopped`).
        let live_flag = std::sync::atomic::AtomicBool::new(true);
        let exited_mid_fallback = answer_saying_with(
            &|| false,
            &|| Some(Ok("decline".into())),
            &|| live_flag.load(std::sync::atomic::Ordering::SeqCst),
            "Answer for A",
            &ok_check,
            &unknown_esc,
            &|| (),
            &|_| true,
            direct,
            |_, _| Ok(None),
            |_, _| {
                live_flag.store(false, std::sync::atomic::Ordering::SeqCst);
                Ok(None)
            },
        )
        .unwrap();
        assert_eq!(exited_mid_fallback, AsideAnswer::Stopped);

        // Case 2b (Finding 16, PR #512): `send_live` aborts (e.g. busy turn or guard invalidation)
        // while the session IS STILL LIVE with the same open question -> returns `AsideAnswer::Retry`
        // (keeping held mail retryable instead of telling the user the session stopped!).
        let still_live_busy = answer_saying_with(
            &|| false,
            &|| Some(Ok("decline".into())),
            &|| true,
            "Answer for A",
            &ok_check,
            &unknown_esc,
            &|| (),
            &|_| true,
            direct,
            |_, _| Ok(None),
            |_, _| Ok(None),
        )
        .unwrap();
        assert_eq!(still_live_busy, AsideAnswer::Retry, "live session with busy/aborted send_live must return Retry, not Stopped");

        // Case 3: hosted adapter is still live, turn just settled (`steer` returns `None`) -> sends.
        let mut sent_text = None;
        let settled = answer_saying_with(
            &|| false,
            &|| Some(Ok("decline".into())),
            &|| true,
            "Answer for A",
            &ok_check,
            &unknown_esc,
            &|| (),
            &|_| true,
            direct,
            |_, _| Ok(None),
            |text, _| {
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
            &|| (),
            &|_| true,
            direct,
            |_, _| Ok(Some(send::Sent { uncertain: true, ..send::sent("Steer timed out after write; check the session.".into()) })),
            |_, _| {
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
            &|| (),
            &|_| true,
            direct,
            |_, _| Ok(None),
            |_, _| Err(anyhow::Error::new(send::WaitsOnItsUser { to: "codex:c:1".into(), title: "Fix".into(), agent: true })),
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
            &|| (),
            &|_| true,
            direct,
            |_, _| Ok(None),
            |_, _| Err(anyhow::Error::new(send::DeliveryUncertain("hosted.json rollback failed".into()))),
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
            &|| (),
            &|_| true,
            direct,
            |_, _| {
                steered = true;
                Ok(Some(send::sent("Steered".into())))
            },
            |_, _| {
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
            &|| (),
            &|_| true,
            direct,
            |_, _| Ok(None),
            |_, _| {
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
                &|| (),
                &|_| true,
                |f| send::at_the_box(key, f),
                |_, _| {
                    st_w.store(true, std::sync::atomic::Ordering::SeqCst);
                    Ok(Some(send::sent("Steered onto B!".into())))
                },
                |_, _| {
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

        // Finding 3 (PR #512): Question B arrives BETWEEN `revalidate_aside` returning Ok and
        // `steer` starting -> because the snapshot was captured BEFORE `revalidate_aside` and
        // re-verified AFTER it, `validate_with_snapshot` rejects the stale baseline instead of
        // re-sampling question B as the accepted baseline!
        let gen = std::sync::atomic::AtomicU64::new(1);
        let q_mid = std::sync::Mutex::new("q-A".to_string());
        let check_calls = std::sync::atomic::AtomicUsize::new(0);
        let mut mid_steered = false;
        let mid_outcome = answer_saying_with(
            &|| false,
            &|| {
                let n = check_calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let cur = q_mid.lock().unwrap().clone();
                if n == 1 {
                    // Mutate rollout/question AFTER check_aside reads q-A (during validation)
                    *q_mid.lock().unwrap() = "q-B".into();
                    gen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                }
                if cur == "q-A" {
                    Some(Ok("decline".into()))
                } else {
                    Some(Err(anyhow::anyhow!("It isn't asking that any more.")))
                }
            },
            &|| true,
            "Answer for A",
            &|| Ok(()),
            &|_, _| crate::engine::Escalation::Unknown,
            &|| gen.load(std::sync::atomic::Ordering::SeqCst),
            &|expected| gen.load(std::sync::atomic::Ordering::SeqCst) == *expected,
            |f| f(),
            |_, _| {
                mid_steered = true;
                Ok(Some(send::sent("Steered onto B!".into())))
            },
            |_, _| Ok(None),
        )
        .unwrap();
        assert_eq!(mid_outcome, AsideAnswer::Stale, "mutation between validation and steer must NOT be baselined");
        assert!(!mid_steered);

        // Finding 14 (PR #507): Question replaced while `send_live_if` waited on `TURN_SYNC` ->
        // `send_live` aborts (`Ok(None)`), and `answer_saying_with` revalidates and returns `Stale`!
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
            &|| (),
            &|_| true,
            |f| f(),
            |_, _| Ok(None),
            |_, _| {
                *q3_live.lock().unwrap() = "q-B".into();
                Ok(None)
            },
        )
        .unwrap();
        assert_eq!(live_wait_outcome, AsideAnswer::Stale, "question replacement during send_live TURN_SYNC wait must return Stale");

        // Findings 2, 3, 11 (PR #512) & Finding 10 (PR #513): `aside_guard_post_validation_valid`
        // and `aside_guard_pre_write_valid` reject real Codex rollout fixtures (`item_completed`
        // async `AgentMessage` replacement AND `user_message` answer), same-length in-place
        // rewrites, missing/None rollout stamps, rollout appearing mid-validation, AND external
        // `origins.json` replacements!
        let dir = crate::store::test_dir("aside-write-guard");
        let origins_file = dir.join("origins.json");
        std::fs::write(&origins_file, "{}").unwrap();
        let rollout = dir.join("rollout.jsonl");
        let q1_line = r#"{"type":"event_msg","payload":{"type":"item_completed","item":{"type":"AgentMessage","delivery":"async","id":"item-1","questions":[{"title":"Ship?"}]}}}"#;
        std::fs::write(&rollout, format!("{q1_line}\n")).unwrap();
        let resolve_some = || Some(rollout.clone());
        let snap = capture_aside_guard(&origins_file, resolve_some());
        assert!(aside_guard_post_validation_valid(&snap, &origins_file, &resolve_some), "unchanged origins + rollout must pass post-validation");
        assert!(aside_guard_pre_write_valid(&snap, &origins_file), "unchanged origins + rollout must pass pre-write");

        // Missing rollout path stamp OR `None` rollout path MUST invalidate both guards.
        let missing = dir.join("missing.jsonl");
        let resolve_missing = || Some(missing.clone());
        let missing_snap = capture_aside_guard(&origins_file, resolve_missing());
        assert!(!aside_guard_post_validation_valid(&missing_snap, &origins_file, &resolve_missing), "missing rollout stamp must invalidate post-validation guard");
        assert!(!aside_guard_pre_write_valid(&missing_snap, &origins_file), "missing rollout stamp must invalidate pre-write guard");
        let none_snap = capture_aside_guard(&origins_file, None);
        assert!(!aside_guard_post_validation_valid(&none_snap, &origins_file, &|| None), "None rollout path must never pass guard");
        assert!(!aside_guard_pre_write_valid(&none_snap, &origins_file), "None rollout path must never pass pre-write guard");

        // Finding 10 (PR #513): If rollout path was `None` before validation and appeared DURING
        // validation, attempt 1 rejects the `None` snapshot and attempt 2 re-captures the real
        // rollout path & stamp so `steer` receives a valid rollout-bound snapshot!
        let appeared = std::sync::atomic::AtomicBool::new(false);
        let dyn_resolve = || appeared.load(std::sync::atomic::Ordering::SeqCst).then(|| rollout.clone());
        let dyn_capture = || capture_aside_guard(&origins_file, dyn_resolve());
        let dyn_post_valid = |s: &AsideGuardSnapshot| aside_guard_post_validation_valid(s, &origins_file, &dyn_resolve);
        let check_appear = || {
            appeared.store(true, std::sync::atomic::Ordering::SeqCst);
            Some(Ok("decline".into()))
        };
        let mut captured_for_steer: Option<AsideGuardSnapshot> = None;
        let dyn_out = answer_saying_with(
            &|| false,
            &check_appear,
            &|| true,
            "Answer",
            &|| Ok(()),
            &|_, _| crate::engine::Escalation::Unknown,
            &dyn_capture,
            &dyn_post_valid,
            |f| f(),
            |_, s| {
                captured_for_steer = Some(s.clone());
                Ok(Some(send::sent("Steered.".into())))
            },
            |_, _| Ok(None),
        )
        .unwrap();
        assert_eq!(dyn_out, AsideAnswer::Delivered("Steered.".into()));
        let bound_snap = captured_for_steer.expect("steer must receive newly resolved rollout snapshot");
        assert_eq!(bound_snap.record_path.as_deref(), Some(rollout.as_path()));
        assert!(bound_snap.record.is_some());

        // External process replacing `origins.json` (without bumping `MOVES_REVISION`) MUST invalidate.
        crate::store::save(&origins_file, &crate::origins::Store::default()).unwrap();
        assert!(!aside_guard_pre_write_valid(&snap, &origins_file), "external origins.json replacement must invalidate guard");

        // Re-baseline, then append real Codex replacement question (`item_completed` async `AgentMessage`).
        let snap2 = capture_aside_guard(&origins_file, Some(rollout.clone()));
        {
            use std::io::Write;
            let mut f = std::fs::OpenOptions::new().append(true).open(&rollout).unwrap();
            writeln!(f, r#"{{"type":"event_msg","payload":{{"type":"item_completed","item":{{"type":"AgentMessage","delivery":"async","id":"item-2","questions":[{{"title":"Which env?"}}]}}}}}}"#).unwrap();
        }
        assert!(!aside_guard_pre_write_valid(&snap2, &origins_file), "Codex item_completed async AgentMessage replacement must abort pre-write");

        // Re-baseline, then append ordinary `user_message` clearing the open question.
        let snap3 = capture_aside_guard(&origins_file, Some(rollout.clone()));
        {
            use std::io::Write;
            let mut f = std::fs::OpenOptions::new().append(true).open(&rollout).unwrap();
            writeln!(f, r#"{{"type":"event_msg","payload":{{"type":"user_message","message":"Use staging"}}}}"#).unwrap();
        }
        assert!(!aside_guard_pre_write_valid(&snap3, &origins_file), "ordinary user_message clearing question must abort pre-write");

        // Re-baseline, then overwrite in place with the EXACT SAME byte length (different content).
        let snap4 = capture_aside_guard(&origins_file, Some(rollout.clone()));
        let cur_bytes = std::fs::read(&rollout).unwrap();
        let mut same_len = cur_bytes.clone();
        if let Some(pos) = same_len.windows(7).position(|w| w == b"staging") {
            same_len[pos..pos + 7].copy_from_slice(b"prod-us");
        }
        assert_eq!(same_len.len(), cur_bytes.len());
        std::fs::write(&rollout, &same_len).unwrap();
        assert!(!aside_guard_pre_write_valid(&snap4, &origins_file), "same-length in-place rewrite must invalidate guard");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
