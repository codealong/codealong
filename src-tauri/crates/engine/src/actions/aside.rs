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
}

/// Answers an async aside question (`id`) with a message from a side conversation or held outbox
/// entry (`formatted` carries its sender byline for both `acp::steer_aside` and the live-only
/// `acp::send_live` fallback when the live turn has already settled), preserving `WaitsOnItsUser`,
/// `DeliveryUncertain`, and `Sent::uncertain` for the caller.
pub(super) fn answer_saying(engine: &Handle, key: &str, id: &str, formatted: &str, sender: &send::Sender) -> Result<AsideAnswer, String> {
    let (cfg, board) = (cfg()?, engine.board());
    let (s, account) = harness::find(&board, &cfg, key).map_err(words)?;
    answer_saying_with(
        acp::pending(key).is_some(),
        || harness::adapter(s.harness).aside_reply(&harness::Ctx { account: &account }, s, id, None),
        || acp::is_live(key),
        formatted,
        |text| acp::steer_aside(key, text),
        |text| acp::send_live(&account, key, text, acp::QueueAuthor::from_sender(sender)),
    )
}

fn classify_aside_delivery(res: anyhow::Result<Option<send::Sent>>) -> Result<Option<AsideAnswer>, String> {
    match res {
        Ok(None) => Ok(None),
        Ok(Some(sent)) if sent.uncertain => Ok(Some(AsideAnswer::Uncertain(sent))),
        Ok(Some(sent)) => Ok(Some(AsideAnswer::Delivered(sent.message))),
        Err(e) if e.is::<send::WaitsOnItsUser>() => Ok(Some(AsideAnswer::Waits)),
        Err(e) if e.is::<send::DeliveryUncertain>() => Ok(Some(AsideAnswer::Uncertain(send::Sent { uncertain: true, ..send::sent(format!("{e:#}")) }))),
        Err(e) => Err(words(e)),
    }
}

fn answer_saying_with(
    has_blocking_pending: bool,
    check_aside: impl FnOnce() -> Option<anyhow::Result<String>>,
    is_live: impl FnOnce() -> bool,
    formatted: &str,
    steer: impl FnOnce(&str) -> anyhow::Result<Option<send::Sent>>,
    send_live: impl FnOnce(&str) -> anyhow::Result<Option<send::Sent>>,
) -> Result<AsideAnswer, String> {
    match check_aside() {
        None => return Ok(AsideAnswer::NotAside),
        Some(Err(_)) => return Ok(AsideAnswer::Stale),
        Some(Ok(_)) if has_blocking_pending => return Ok(AsideAnswer::Stale),
        Some(Ok(_)) => {}
    }
    if !is_live() {
        return Ok(AsideAnswer::Stopped);
    }
    let expanded = crate::attachments::expand(formatted, crate::attachments::Style::Path);
    if let Some(outcome) = classify_aside_delivery(steer(&expanded))? {
        return Ok(outcome);
    }
    match classify_aside_delivery(send_live(&expanded))? {
        Some(outcome) => Ok(outcome),
        None => Ok(AsideAnswer::Stopped),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_or_displaced_aside_question_does_not_steer_or_send() {
        let mut steered = false;
        let mut sent = false;
        // Case 1: question A was replaced by question B between initial lookup and delivery:
        // `Codex::aside_reply` returns `Some(Err("It isn't asking that any more."))`.
        let out = answer_saying_with(
            false,
            || Some(Err(anyhow::anyhow!("It isn't asking that any more."))),
            || true,
            "Answer for A",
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
            true,
            || Some(Ok("decline".into())),
            || true,
            "Answer for A",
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
        // Case 1: hosted adapter already exited before check -> must stay stopped.
        let mut steered = false;
        let mut sent = false;
        let stopped = answer_saying_with(
            false,
            || Some(Ok("decline".into())),
            || false,
            "Answer for A",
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
            false,
            || Some(Ok("decline".into())),
            || true,
            "Answer for A",
            |_| Ok(None),
            |_| Ok(None),
        )
        .unwrap();
        assert_eq!(exited_mid_fallback, AsideAnswer::Stopped);

        // Case 3: hosted adapter is still live, turn just settled (`steer` returns `None`) -> sends.
        let mut sent_text = None;
        let settled = answer_saying_with(
            false,
            || Some(Ok("decline".into())),
            || true,
            "Answer for A",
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
        // Case 1: `steer_aside` returns `Sent { uncertain: true }` -> preserves uncertain flag and
        // original warning without falling back to `send_live`.
        let mut fallback_called = false;
        let uncertain_steer = answer_saying_with(
            false,
            || Some(Ok("decline".into())),
            || true,
            "Answer",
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
            false,
            || Some(Ok("decline".into())),
            || true,
            "Answer",
            |_| Ok(None),
            |_| Err(anyhow::Error::new(send::WaitsOnItsUser { to: "codex:c:1".into(), title: "Fix".into(), agent: true })),
        )
        .unwrap();
        assert_eq!(waits, AsideAnswer::Waits);

        // Case 3: tentative ACP enqueue fails to roll back -> `DeliveryUncertain` maps to `AsideAnswer::Uncertain`
        // so `use_held` finalizes with `ClaimEnd::Uncertain` instead of making the held copy retryable.
        let rollback_err = answer_saying_with(
            false,
            || Some(Ok("decline".into())),
            || true,
            "Answer",
            |_| Ok(None),
            |_| Err(anyhow::Error::new(send::DeliveryUncertain("hosted.json rollback failed".into()))),
        )
        .unwrap();
        assert_eq!(
            rollback_err,
            AsideAnswer::Uncertain(send::Sent { uncertain: true, ..send::sent("hosted.json rollback failed".into()) }),
        );
    }
}
