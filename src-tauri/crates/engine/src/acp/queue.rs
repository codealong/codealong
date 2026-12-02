//! Queued follow-up prompts for sessions Codealong runs over ACP (`Hosted::queue`).
//!
//! Prompts sent while a turn runs wait in FIFO order and run one by one once the current
//! `session/prompt` ends. They are exposed on `Session::queued` / `Session::queued_at` so windows
//! keep showing them while they wait and can Edit or Remove them (`unqueue`), persisted in
//! `hosted.json` across server crashes (`remember::note_queue`), and returned to the session's
//! reply box (`Hosted::returned` -> `Session::returned_queued`) when a turn is stopped or fails
//! instead of being silently discarded.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use anyhow::{anyhow, bail, Result};
use serde::{Deserialize, Deserializer};

use super::{apply_queued_switch, begin, check_not_handing_over, note_queue, notify, run_turn, state, Agent, Change, Hosted};
use crate::harness::Unqueued;
use crate::model::{QueuedMessage, Session};
use crate::util::now_ms;

static SEQ: AtomicU64 = AtomicU64::new(1);

/// Builds a new queued prompt with a unique id across turns and restarts.
pub(super) fn make(text: String) -> QueuedMessage {
    let at = now_ms();
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    QueuedMessage { id: format!("acp-q-{at}-{seq}"), at, text }
}

/// Pushes `text` onto `h.queue` and returns the queued message.
pub(super) fn enqueue(h: &mut Hosted, text: String) -> QueuedMessage {
    let msg = make(text);
    h.queue.push(msg.clone());
    msg
}

/// Whether `text` is a prompt the user wrote, rather than a bylined message from Codealong itself
/// or another agent session: only user prompts are put back into the session's reply box.
pub(super) fn is_user_prompt(text: &str) -> bool {
    crate::send::from_codealong(text).is_none() && crate::send::from_an_agent(text).is_none()
}

/// Moves any user-authored prompts from `queue` into `returned`. Returns `(had_any, returned_any)`.
pub(super) fn return_from(returned: &mut Vec<QueuedMessage>, queue: Vec<QueuedMessage>) -> (bool, bool) {
    let had_any = !queue.is_empty();
    let mut returned_any = false;
    for msg in queue {
        if is_user_prompt(&msg.text) {
            returned.push(msg);
            returned_any = true;
        }
    }
    (had_any, returned_any)
}

/// Drains `h.queue`, moving user-authored prompts into `h.returned` so windows put them back in
/// the reply box instead of discarding them. Returns `(had_any, returned_any)`.
pub(super) fn return_all(h: &mut Hosted) -> (bool, bool) {
    let queue = std::mem::take(&mut h.queue);
    return_from(&mut h.returned, queue)
}

/// Drains `h.queue` on a failed turn, moving user-authored prompts into `h.returned` and appending
/// a note to `h.error`. Returns whether the queue changed.
pub(super) fn return_on_error(h: &mut Hosted) -> bool {
    if h.queue.is_empty() {
        return false;
    }
    let (_, returned) = return_all(h);
    if let Some(e) = h.error.as_mut() {
        e.push_str(if returned {
            " What was sent while it ran wasn't sent and was put back in the reply box."
        } else {
            " What was sent while it ran wasn't sent: send it again if it's still wanted."
        });
    }
    true
}

/// Clears any returned prompts on `key` once a new turn starts, persisting and notifying if any
/// were cleared.
pub(super) fn clear_returned(key: &str) {
    let cleared = {
        let mut st = state();
        st.sessions.get_mut(key).is_some_and(|h| !h.returned.is_empty() && { h.returned.clear(); true })
    };
    if cleared {
        note_queue(key);
        notify(Change::Board);
    }
}

/// Flushes queued model/effort switches and prompts for an idle session handed over right as its
/// previous turn finished (`acp/handover.rs`).
pub(super) fn flush_queued(ag: Arc<Agent>, key: String) {
    std::thread::spawn(move || {
        let pending = {
            let st = state();
            st.sessions
                .get(&key)
                .filter(|h| !h.running && (h.pending_model.is_some() || h.pending_effort.is_some()))
                .map(|h| (h.id.clone(), h.pending_model.clone(), h.pending_effort.clone(), h.options.clone()))
        };
        let switch_err = pending.and_then(|(id, model, effort, options)| apply_queued_switch(&ag, &key, &id, model, effort, options));
        let next = {
            let mut st = state();
            let Some(h) = st.sessions.get_mut(&key) else { return };
            if let Some(se) = switch_err {
                match h.error.as_mut() {
                    Some(e) => {
                        e.push(' ');
                        e.push_str(&se);
                    }
                    None => h.error = Some(se),
                }
            }
            if !h.running && !h.queue.is_empty() {
                let text = h.queue.remove(0).text;
                let turn = begin(h);
                Some((text, turn))
            } else {
                None
            }
        };
        if next.is_some() {
            note_queue(&key);
        }
        notify(Change::Board);
        if let Some((text, turn)) = next {
            run_turn(ag, key, text, turn);
        }
    });
}

/// Maps internal queue text (expanded attachment paths) back to window-authored markdown
/// references for display and reply-box restoration.
pub(super) fn shown(list: &[QueuedMessage]) -> Vec<QueuedMessage> {
    list.iter()
        .map(|m| QueuedMessage { id: m.id.clone(), at: m.at, text: crate::attachments::shorten(&m.text) })
        .collect()
}

/// Projects `h.queue` and `h.returned` onto `s` for the board.
pub(super) fn overlay(h: &Hosted, s: &mut Session) {
    s.queued = shown(&h.queue);
    s.queued_at = h.queue.last().map(|m| m.at);
    s.returned_queued = shown(&h.returned);
}

/// Takes a queued prompt out of `Hosted::queue` by `id` so it never runs.
pub fn unqueue(key: &str, id: &str) -> Result<Unqueued> {
    check_not_handing_over()?;
    {
        let mut st = state();
        let h = st.sessions.get_mut(key).ok_or_else(|| anyhow!("Codealong doesn't run that session."))?;
        let Some(pos) = h.queue.iter().position(|m| m.id == id) else {
            bail!("Codealong doesn't hold that message any more: its turn has already started.");
        };
        h.queue.remove(pos);
    }
    note_queue(key);
    notify(Change::Board);
    Ok(Unqueued { message: "Took it out of what Codealong holds: it won't be sent.".into(), requeued: Vec::new() })
}

/// Deserializes a handover queue from either structured `QueuedMessage`s or legacy bare `String`s
/// sent by an older server build.
pub(super) fn deserialize_queue<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<Vec<QueuedMessage>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Entry {
        Structured(QueuedMessage),
        Legacy(String),
    }
    let items = Vec::<Entry>::deserialize(d)?;
    Ok(items
        .into_iter()
        .map(|e| match e {
            Entry::Structured(m) => m,
            Entry::Legacy(text) => make(text),
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Harness, Session};

    #[test]
    fn return_all_keeps_user_prompts_and_skips_codealong_and_agent_bylines() {
        let mut h = Hosted::default();
        let user = enqueue(&mut h, "How much work remains?".into());
        enqueue(&mut h, crate::send::by_codealong("PR merged."));
        enqueue(&mut h, "This message is from another agent, “Helper” (claude on claude, session claude:claude:h), sent with `codealong session send`; it isn't from your user.\n\nDone.".into());
        let user2 = enqueue(&mut h, "Also check tests.".into());

        let (had, returned) = return_all(&mut h);
        assert!(had && returned);
        assert!(h.queue.is_empty());
        assert_eq!(h.returned, vec![user, user2]);
    }

    #[test]
    fn overlay_exposes_queued_and_returned_messages() {
        let mut h = Hosted::default();
        let q = enqueue(&mut h, "Next step".into());
        let r = make("Stopped step".into());
        h.returned.push(r.clone());
        let mut s = Session::new(Harness::Antigravity, "antigravity", "s1");

        overlay(&h, &mut s);
        assert_eq!(s.queued, vec![q.clone()]);
        assert_eq!(s.queued_at, Some(q.at));
        assert_eq!(s.returned_queued, vec![r]);
    }

    #[test]
    fn deserialize_queue_accepts_legacy_strings_and_structured_messages() {
        #[derive(Deserialize)]
        struct Boxed {
            #[serde(deserialize_with = "deserialize_queue")]
            queue: Vec<QueuedMessage>,
        }
        let legacy: Boxed = serde_json::from_str(r#"{"queue":["first","second"]}"#).unwrap();
        assert_eq!(legacy.queue.len(), 2);
        assert_eq!(legacy.queue[0].text, "first");
        assert_eq!(legacy.queue[1].text, "second");
        assert_ne!(legacy.queue[0].id, legacy.queue[1].id);

        let modern: Boxed = serde_json::from_str(r#"{"queue":[{"id":"acp-q-1","at":123,"text":"hello"}]}"#).unwrap();
        assert_eq!(modern.queue, vec![QueuedMessage { id: "acp-q-1".into(), at: 123, text: "hello".into() }]);
    }
}
