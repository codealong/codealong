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
#[derive(Debug, PartialEq, Eq)]
pub(super) enum AsideAnswer {
    /// Either a live blocking ACP permission/form is open or `id` does not name an aside question.
    NotAside,
    /// `id` named an aside question, but the rollout's active question has since changed or cleared.
    Stale,
    /// The hosted adapter exited before delivery; do not reload or start a turn on a stopped session.
    Stopped,
    /// Delivered into the live session via steering or a follow-up send on its settled turn.
    Delivered(String),
}

/// Answers an async aside question (`id`) with a message from a side conversation or held outbox
/// entry (`formatted` carries its sender byline for both `acp::steer` and the `acp::send_as`
/// fallback when the live turn has already settled).
pub(super) fn answer_saying(engine: &Handle, key: &str, id: &str, formatted: &str, sender: &send::Sender) -> Result<AsideAnswer, String> {
    let (cfg, board) = (cfg()?, engine.board());
    let (s, account) = harness::find(&board, &cfg, key).map_err(words)?;
    let cwd = board.session(key).map(|(l, _)| std::path::PathBuf::from(&l.path));
    answer_saying_with(
        acp::pending(key).is_some(),
        || harness::adapter(s.harness).aside_reply(&harness::Ctx { account: &account }, s, id, None),
        || acp::is_live(key),
        formatted,
        |text| acp::steer(key, text).map_err(words),
        |text| acp::send_as(&account, key, text, cwd.as_deref(), acp::QueueAuthor::from_sender(sender)).map(|sent| sent.message).map_err(words),
    )
}

fn answer_saying_with(
    has_blocking_pending: bool,
    check_aside: impl FnOnce() -> Option<anyhow::Result<String>>,
    is_live: impl FnOnce() -> bool,
    formatted: &str,
    steer: impl FnOnce(&str) -> Result<Option<String>, String>,
    send_live: impl FnOnce(&str) -> Result<String, String>,
) -> Result<AsideAnswer, String> {
    if has_blocking_pending {
        return Ok(AsideAnswer::NotAside);
    }
    match check_aside() {
        None => return Ok(AsideAnswer::NotAside),
        Some(Err(_)) => return Ok(AsideAnswer::Stale),
        Some(Ok(_)) => {}
    }
    if !is_live() {
        return Ok(AsideAnswer::Stopped);
    }
    let expanded = crate::attachments::expand(formatted, crate::attachments::Style::Path);
    let said = match steer(&expanded)? {
        Some(said) => said,
        None => send_live(&expanded)?,
    };
    Ok(AsideAnswer::Delivered(said))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_aside_question_does_not_steer_or_send() {
        let mut steered = false;
        let mut sent = false;
        // Question A was replaced by question B between initial lookup and delivery:
        // `Codex::aside_reply` returns `Some(Err("It isn't asking that any more."))`.
        let out = answer_saying_with(
            false,
            || Some(Err(anyhow::anyhow!("It isn't asking that any more."))),
            || true,
            "Answer for A",
            |_| {
                steered = true;
                Ok(Some("Steered.".into()))
            },
            |_| {
                sent = true;
                Ok("Sent.".into())
            },
        )
        .unwrap();
        assert_eq!(out, AsideAnswer::Stale);
        assert!(!steered && !sent, "stale aside question must neither steer nor send");
    }

    #[test]
    fn stopped_hosted_adapter_is_not_reloaded_while_live_settled_turn_sends() {
        // Case 1: hosted adapter exited while side copy answered -> must stay stopped.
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
                Ok("Reloaded!".into())
            },
        )
        .unwrap();
        assert_eq!(stopped, AsideAnswer::Stopped);
        assert!(!steered && !sent, "exited hosted adapter must not be reloaded or sent to");

        // Case 2: hosted adapter is still live, turn just settled (`steer` returns `None`) -> sends.
        let mut sent_text = None;
        let settled = answer_saying_with(
            false,
            || Some(Ok("decline".into())),
            || true,
            "Answer for A",
            |_| Ok(None),
            |text| {
                sent_text = Some(text.to_string());
                Ok("Delivered on settled turn.".into())
            },
        )
        .unwrap();
        assert_eq!(settled, AsideAnswer::Delivered("Delivered on settled turn.".into()));
        assert_eq!(sent_text.as_deref(), Some("Answer for A"));
    }
}
