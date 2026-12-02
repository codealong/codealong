//! Queued follow-up prompts for sessions Codealong runs over ACP (`Hosted::queue`).
//!
//! Prompts sent while a turn runs wait until the current `session/prompt` ends, with three rules
//! to keep automated backlogs from drowning a session:
//! - User-authored prompts stay FIFO among themselves and sit ahead of automated Codealong/agent
//!   messages so a user reply isn't buried behind a review backlog.
//! - A newer own-PR review (`autoreview::glance`) for the same PR supersedes an older queued
//!   review for that PR in place.
//! - When draining, consecutive `by_codealong` messages coalesce (up to `MAX_BATCH_ITEMS` /
//!   `MAX_BATCH_BYTES`) into a single turn instead of running N separate turns, while staying
//!   individual items in `Session::queued` until popped so Edit / Remove still work per card.
//!
//! Queued prompts are persisted in `hosted.json` across server crashes (`remember::try_note_queue`
//! / `note_queue`), and user prompts are returned to the reply box (`Hosted::returned` ->
//! `Session::returned_queued`) when a turn is stopped or fails instead of being silently discarded.
//! A prompt claimed for the next turn stays in `Hosted::starting_prompt` (and on disk in
//! `hosted.json`) until `session/prompt` is actually written, so a Stop or crash during
//! `ready_model` still recovers it.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use anyhow::{anyhow, bail, Result};

use super::{apply_queued_switch, begin, notify, run_turn, state, try_note_queue, Agent, Change, Hosted, State, HANDING_OVER};
use crate::harness::Unqueued;
use crate::model::{QueuedMessage, Session};
use crate::util::now_ms;

static SEQ: AtomicU64 = AtomicU64::new(1);

/// Maximum number of consecutive `by_codealong` messages coalesced into a single turn on dequeue.
const MAX_BATCH_ITEMS: usize = 8;

/// Maximum combined body size (bytes) of coalesced `by_codealong` messages in one turn. The first
/// message is always taken even when it exceeds this cap on its own.
const MAX_BATCH_BYTES: usize = 32 * 1024;

/// Suffix of the leading line on a coalesced batch (`format_batch` / `glance`).
const BATCH_LEAD_SUFFIX: &str = " messages from Codealong arrived while your last turn ran; handle them together:";

/// Identity of an own-PR review message for deduplicating stale queued reviews of the same PR.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum ReviewPr {
    Url(String),
    Number(u64),
}

/// Returns the PR identity if `text` is a Codealong-bylined own-PR review (`autoreview::glance`),
/// so a newer review for the same PR can supersede an older queued one without colliding across
/// repositories or matching user-authored prompts.
fn review_pr_key(text: &str) -> Option<ReviewPr> {
    let body = crate::send::from_codealong(text)?;
    let body = body.strip_prefix(crate::send::RESUMED_TO_TELL).map_or(body, str::trim_start);
    let pr = crate::autoreview::glance(body)?.pr?;
    Some(match pr.url {
        Some(url) => ReviewPr::Url(url.trim().to_string()),
        None => ReviewPr::Number(pr.number),
    })
}

/// Builds a new queued prompt with a unique id across turns and restarts.
pub(super) fn make(text: String) -> QueuedMessage {
    let at = now_ms();
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    QueuedMessage { id: format!("acp-q-{at}-{seq}"), at, text }
}

/// Enqueues `text` into `h.queue`, returning `(msg, replaced)` where `replaced` holds any older
/// same-PR review(s) superseded in place so callers can roll back if persisting `hosted.json` fails:
/// - User prompts insert ahead of non-user messages (FIFO among user prompts).
/// - Own-PR reviews for a PR that already has a queued review replace the older review in place.
/// - Other messages append at the back.
pub(super) fn enqueue_with_replaced(h: &mut Hosted, text: String) -> (QueuedMessage, Vec<QueuedMessage>) {
    let msg = make(text);
    let mut replaced = Vec::new();
    if is_user_prompt(&msg.text) {
        if let Some(pos) = h.queue.iter().position(|m| !is_user_prompt(&m.text)) {
            h.queue.insert(pos, msg.clone());
        } else {
            h.queue.push(msg.clone());
        }
    } else if let Some(pr_key) = review_pr_key(&msg.text) {
        if let Some(pos) = h.queue.iter().position(|m| review_pr_key(&m.text).as_ref() == Some(&pr_key)) {
            replaced.push(std::mem::replace(&mut h.queue[pos], msg.clone()));
            let mut idx = 0;
            let mut kept = Vec::with_capacity(h.queue.len());
            for item in std::mem::take(&mut h.queue) {
                if idx <= pos || review_pr_key(&item.text).as_ref() != Some(&pr_key) {
                    kept.push(item);
                } else {
                    replaced.push(item);
                }
                idx += 1;
            }
            h.queue = kept;
        } else {
            h.queue.push(msg.clone());
        }
    } else {
        h.queue.push(msg.clone());
    }
    (msg, replaced)
}

/// Enqueues `text` into `h.queue` and returns the queued message.
#[cfg(test)]
pub(super) fn enqueue(h: &mut Hosted, text: String) -> QueuedMessage {
    enqueue_with_replaced(h, text).0
}

/// Normalizes a restored or handed-over queue: deduplicates same-PR own reviews (keeping the
/// latest at the first occurrence's slot) and stably partitions user prompts ahead of automated
/// messages so displayed order matches dequeue order.
pub(super) fn normalize(queue: &mut Vec<QueuedMessage>) {
    if queue.len() < 2 {
        return;
    }
    let mut first_pos: HashMap<ReviewPr, usize> = HashMap::new();
    let mut out: Vec<QueuedMessage> = Vec::with_capacity(queue.len());
    for msg in std::mem::take(queue) {
        if let Some(pr_key) = review_pr_key(&msg.text) {
            if let Some(&pos) = first_pos.get(&pr_key) {
                out[pos] = msg;
                continue;
            }
            first_pos.insert(pr_key, out.len());
        }
        out.push(msg);
    }
    out.sort_by_key(|m| !is_user_prompt(&m.text));
    *queue = out;
}

/// Formats 2+ consecutive `by_codealong` bodies as one Codealong-bylined prompt.
fn format_batch(bodies: &[&str]) -> String {
    let n = bodies.len();
    let mut out = format!("{n}{BATCH_LEAD_SUFFIX}");
    for (i, body) in bodies.iter().enumerate() {
        let k = i + 1;
        out.push_str(&format!("\n\n### Message {k} of {n}\n\n{}", body.trim()));
    }
    crate::send::by_codealong(&out)
}

/// Claims the next prompt to run from `h.queue` into `h.starting_prompt` (so it stays persisted
/// in `hosted.json` and recoverable on Stop until `session/prompt` is actually written):
/// - Any queued user prompt runs first (one per turn, unchanged).
/// - Otherwise, if the head is a `by_codealong` message, consecutive `by_codealong` messages up
///   to `MAX_BATCH_ITEMS` / `MAX_BATCH_BYTES` are coalesced into one turn.
/// - Otherwise, pops the head message unchanged.
pub(super) fn take_next(h: &mut Hosted) -> Option<String> {
    if h.queue.is_empty() {
        return None;
    }
    if let Some(pos) = h.queue.iter().position(|m| is_user_prompt(&m.text)) {
        let msg = h.queue.remove(pos);
        let text = msg.text.clone();
        h.starting_prompt = Some(msg);
        return Some(text);
    }
    let Some(first_body) = crate::send::from_codealong(&h.queue[0].text) else {
        let msg = h.queue.remove(0);
        let text = msg.text.clone();
        h.starting_prompt = Some(msg);
        return Some(text);
    };
    let mut count = 1usize;
    let mut bytes = first_body.len();
    while count < h.queue.len() && count < MAX_BATCH_ITEMS {
        let Some(body) = crate::send::from_codealong(&h.queue[count].text) else { break };
        if bytes + body.len() > MAX_BATCH_BYTES {
            break;
        }
        bytes += body.len();
        count += 1;
    }
    if count == 1 {
        let msg = h.queue.remove(0);
        let text = msg.text.clone();
        h.starting_prompt = Some(msg);
        return Some(text);
    }
    let drained: Vec<QueuedMessage> = h.queue.drain(..count).collect();
    let bodies: Vec<&str> = drained.iter().map(|m| crate::send::from_codealong(&m.text).unwrap_or(&m.text)).collect();
    let text = format_batch(&bodies);
    h.starting_prompt = Some(QueuedMessage { id: drained[0].id.clone(), at: drained.last().unwrap().at, text: text.clone() });
    Some(text)
}

/// What a coalesced batch (`format_batch`) comes to on its card in the conversation (glance.rs).
pub fn glance(text: &str) -> Option<crate::glance::Glance> {
    let (first, rest) = text.split_once("\n\n")?;
    let n: usize = first.strip_suffix(BATCH_LEAD_SUFFIX)?.parse().ok()?;
    if n < 2 {
        return None;
    }
    let mut items = Vec::with_capacity(n);
    let mut rem = rest;
    for k in 1..=n {
        let header = format!("### Message {k} of {n}\n\n");
        let after_header = rem.strip_prefix(&header)?;
        if k < n {
            let next_sep = format!("\n\n### Message {} of {n}\n\n", k + 1);
            let at = after_header.find(&next_sep)?;
            items.push(after_header[..at].trim());
            rem = &after_header[at + 2..];
        } else {
            items.push(after_header.trim());
        }
    }
    let parsed: Vec<crate::glance::Glance> = items.iter().map(|body| crate::glance::of_single(body)).collect();
    let first_about = parsed[0].about;
    let about = if parsed.iter().all(|g| g.about == first_about) { first_about } else { crate::glance::About::Other };
    let line = if about == crate::glance::About::Review && parsed.iter().all(|g| g.pr.is_some()) {
        let prs: Vec<String> = parsed.iter().filter_map(|g| g.pr.as_ref().map(|p| format!("#{}", p.number))).collect();
        format!("{n} reviews: {}", prs.join(", "))
    } else {
        let summaries: Vec<String> = parsed
            .iter()
            .map(|g| match &g.pr {
                Some(p) => format!("#{} {}", p.number, g.words()),
                None => g.words(),
            })
            .collect();
        format!("{n} updates: {}", summaries.join(" · "))
    };
    Some(crate::glance::line(about, &line))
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

/// Drains `h.starting_prompt` (if any unwritten prompt was claimed for a turn) and `h.queue`,
/// moving user-authored prompts into `h.returned` so windows put them back in the reply box
/// instead of discarding them. Returns `(had_any, returned_any)`.
pub(super) fn return_all(h: &mut Hosted) -> (bool, bool) {
    let mut drained = Vec::with_capacity(h.queue.len() + usize::from(h.starting_prompt.is_some()));
    if let Some(starting) = h.starting_prompt.take() {
        drained.push(starting);
    }
    drained.append(&mut h.queue);
    return_from(&mut h.returned, drained)
}

/// Drains any unwritten `starting_prompt` and `h.queue` on a failed turn (`Err`, `refusal`, or
/// `max_tokens`), moving user-authored prompts into `h.returned` and appending a note to
/// `h.error`. Returns whether the queue changed.
pub(super) fn return_on_error(h: &mut Hosted) -> bool {
    if h.starting_prompt.is_none() && h.queue.is_empty() {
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
    s.queued_at = h.queue.iter().map(|m| m.at).max();
    s.returned_queued = shown(&h.returned);
}

/// Removes `id` from `h.queue` under `st`, refusing while a server hand-over is under way so a
/// removal can never race past `hand_over`'s snapshot and still be sent by the successor.
pub(super) fn unqueue_begin(st: &mut State, key: &str, id: &str, handing_over: bool) -> Result<(usize, QueuedMessage)> {
    if handing_over {
        bail!("Codealong is updating its server.");
    }
    let h = st.sessions.get_mut(key).ok_or_else(|| anyhow!("Codealong doesn't run that session."))?;
    let Some(pos) = h.queue.iter().position(|m| m.id == id) else {
        bail!("Codealong doesn't hold that message any more: its turn has already started.");
    };
    Ok((pos, h.queue.remove(pos)))
}

/// Takes a queued prompt out of `Hosted::queue` by `id` so it never runs. Propagates persistence
/// errors and rolls back the in-memory removal if `hosted.json` couldn't be written.
pub fn unqueue(key: &str, id: &str) -> Result<Unqueued> {
    let (pos, removed) = {
        let mut st = state();
        unqueue_begin(&mut st, key, id, HANDING_OVER.load(Ordering::SeqCst))?
    };
    if let Err(e) = try_note_queue(key) {
        let mut st = state();
        if let Some(h) = st.sessions.get_mut(key) {
            let at = pos.min(h.queue.len());
            h.queue.insert(at, removed);
        }
        return Err(e);
    }
    notify(Change::Board);
    Ok(Unqueued { message: "Took it out of what Codealong holds: it won't be sent.".into(), requeued: Vec::new() })
}

/// Drops returned queued prompt `ids` that a window has durably saved to its reply box draft.
/// Rolls back if persisting `hosted.json` fails so no returned prompt is lost.
pub fn ack_returned(key: &str, ids: &[String]) -> Result<()> {
    if ids.is_empty() {
        return Ok(());
    }
    let removed: Vec<(usize, QueuedMessage)> = {
        let mut st = state();
        if HANDING_OVER.load(Ordering::SeqCst) {
            bail!("Codealong is updating its server.");
        }
        let Some(h) = st.sessions.get_mut(key) else { return Ok(()) };
        let mut out = Vec::new();
        let mut kept = Vec::with_capacity(h.returned.len());
        for (i, msg) in std::mem::take(&mut h.returned).into_iter().enumerate() {
            if ids.iter().any(|id| id == &msg.id) {
                out.push((i, msg));
            } else {
                kept.push(msg);
            }
        }
        h.returned = kept;
        out
    };
    if removed.is_empty() {
        return Ok(());
    }
    if let Err(e) = try_note_queue(key) {
        let mut st = state();
        if let Some(h) = st.sessions.get_mut(key) {
            for (i, msg) in removed {
                let at = i.min(h.returned.len());
                h.returned.insert(at, msg);
            }
        }
        return Err(e);
    }
    notify(Change::Board);
    Ok(())
}

/// Flushes queued model/effort switches and prompts for an idle session handed over right as its
/// previous turn finished (`acp/handover.rs`). Keeps the claimed prompt in `h.starting_prompt`
/// (and on disk in `hosted.json`) until `run_turn_loop` actually writes `session/prompt`.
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
            if !h.running {
                if let Some(text) = take_next(h) {
                    let turn = begin(h);
                    Some((text, turn))
                } else {
                    None
                }
            } else {
                None
            }
        };
        notify(Change::Board);
        if let Some((text, turn)) = next {
            run_turn(ag, key, text, turn);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Harness, Session};

    #[test]
    fn return_all_keeps_starting_and_user_prompts_and_skips_bylines() {
        let mut h = Hosted::default();
        let starting = make("Claimed during model setup".into());
        h.starting_prompt = Some(starting.clone());
        let user = enqueue(&mut h, "How much work remains?".into());
        enqueue(&mut h, crate::send::by_codealong("PR merged."));
        enqueue(&mut h, "This message is from another agent, “Helper” (claude on claude, session claude:claude:h), sent with `codealong session send`; it isn't from your user.\n\nDone.".into());
        let user2 = enqueue(&mut h, "Also check tests.".into());

        let (had, returned) = return_all(&mut h);
        assert!(had && returned);
        assert!(h.starting_prompt.is_none());
        assert!(h.queue.is_empty());
        assert_eq!(h.returned, vec![starting, user, user2]);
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
    fn unqueue_begin_rejects_under_state_lock_when_handover_is_active() {
        let key = "antigravity:test-unqueue-handover:s1".to_string();
        let mut st = State::default();
        let mut h = Hosted::default();
        let q = enqueue(&mut h, "Keep me".into());
        st.sessions.insert(key.clone(), h);

        let err = unqueue_begin(&mut st, &key, &q.id, true).unwrap_err();
        assert!(err.to_string().contains("updating its server"), "{err}");
        assert_eq!(st.sessions[&key].queue, vec![q]);
    }

    fn review_msg(repo: &str, num: u64, sha: &str, extra: &str) -> String {
        let base = format!(
            "Codex, gpt-6.2-astra reviewed your pull request #{num} “Fix #{num}” (https://github.com/{repo}/pull/{num}) at {sha}, as gwen has another agent review the pull requests their sessions open. Its review is in [review-{num}-{sha}.md](files/ab/review-{num}-{sha}.md), with 2 comments on lines. It's that agent's review, not gwen's word: fix what holds up, and say which findings you leave and why. {}",
            crate::nudges::NOT_A_MERGE
        );
        let body = if extra.is_empty() { base } else { format!("{base}\n\n{extra}") };
        crate::send::by_codealong(&body)
    }

    fn agent_msg(body: &str) -> String {
        format!("This message is from another agent, “Helper” (claude on claude, session claude:claude:h), sent with `codealong session send`; it isn't from your user.\n\n{body}")
    }

    #[test]
    fn user_prompts_jump_ahead_of_automated_messages_in_fifo_order() {
        let mut h = Hosted::default();
        let r1 = enqueue(&mut h, review_msg("codealong/codealong", 305, "1111111", ""));
        let r2 = enqueue(&mut h, review_msg("codealong/codealong", 306, "2222222", ""));
        let u1 = enqueue(&mut h, "How much work do we have left?".into());
        let u2 = enqueue(&mut h, "How much work remains here?".into());
        let r3 = enqueue(&mut h, review_msg("codealong/codealong", 307, "3333333", ""));

        assert_eq!(h.queue.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![u1.id.as_str(), u2.id.as_str(), r1.id.as_str(), r2.id.as_str(), r3.id.as_str()]);

        // `queued_at` tracks the max timestamp even when a newer user prompt sits at index 0.
        for m in &mut h.queue {
            m.at = 5_000;
        }
        h.queue[0].at = 9_999;
        let mut s = Session::new(Harness::Antigravity, "antigravity", "s1");
        overlay(&h, &mut s);
        assert_eq!(s.queued_at, Some(9_999));

        assert_eq!(take_next(&mut h).as_deref(), Some("How much work do we have left?"));
        assert_eq!(take_next(&mut h).as_deref(), Some("How much work remains here?"));
        // Remaining 3 consecutive reviews coalesce into one turn.
        let batch = take_next(&mut h).unwrap();
        assert!(h.queue.is_empty());
        assert!(batch.contains("#305") && batch.contains("#306") && batch.contains("#307"));
    }

    #[test]
    fn newer_own_review_supersedes_older_queued_review_for_same_pr_only() {
        let mut h = Hosted::default();
        let r1 = enqueue(&mut h, review_msg("codealong/codealong", 305, "aaaaaaa", ""));
        let r_other_pr = enqueue(&mut h, review_msg("codealong/codealong", 306, "bbbbbbb", ""));
        let r_other_repo = enqueue(&mut h, review_msg("other/repo", 305, "ccccccc", ""));
        let nudge_same_pr = enqueue(&mut h, crate::send::by_codealong("On your PR #305 “Fix #305” (https://github.com/codealong/codealong/pull/305):\n- ken commented."));

        // Newer triaged review for codealong/codealong#305 replaces r1 in place.
        let r1_v2 = enqueue(&mut h, review_msg("codealong/codealong", 305, "ddddddd", "Triaged findings:\n- Check lock order"));
        assert_eq!(h.queue.len(), 4);
        assert_eq!(h.queue[0].id, r1_v2.id);
        assert!(h.queue[0].text.contains("ddddddd"));
        assert_ne!(h.queue[0].id, r1.id);
        assert_eq!(h.queue[1].id, r_other_pr.id);
        assert_eq!(h.queue[2].id, r_other_repo.id);
        assert_eq!(h.queue[3].id, nudge_same_pr.id);

        // User prompt quoting review text must never supersede a queued review.
        let quoted = enqueue(&mut h, "Codex, gpt-6.2-astra reviewed your pull request #305 “Fix #305” (https://github.com/codealong/codealong/pull/305) at eeeeeee, as gwen has another agent review the pull requests their sessions open. Its review is in [r.md](files/ab/r.md).".into());
        assert_eq!(h.queue.len(), 5);
        assert_eq!(h.queue[0].id, quoted.id);
        assert_eq!(h.queue[1].id, r1_v2.id);
    }

    #[test]
    fn take_next_keeps_single_message_unchanged_and_stops_batch_at_agent_boundary() {
        let mut h = Hosted::default();
        let only = review_msg("codealong/codealong", 305, "1111111", "");
        enqueue(&mut h, only.clone());
        assert_eq!(take_next(&mut h), Some(only));
        assert!(h.queue.is_empty());

        let m1 = crate::send::by_codealong("PR #1 merged.");
        let m2 = crate::send::by_codealong("PR #2 merged.");
        let ag = agent_msg("Helper finished.");
        let m3 = crate::send::by_codealong("PR #3 merged.");
        enqueue(&mut h, m1);
        enqueue(&mut h, m2);
        enqueue(&mut h, ag.clone());
        enqueue(&mut h, m3.clone());

        let batch = take_next(&mut h).unwrap();
        assert!(batch.contains("PR #1 merged.") && batch.contains("PR #2 merged.") && !batch.contains("Helper finished."));
        assert_eq!(take_next(&mut h), Some(ag));
        assert_eq!(take_next(&mut h), Some(m3));
        assert!(take_next(&mut h).is_none());
    }

    #[test]
    fn take_next_respects_item_and_byte_caps() {
        let mut h = Hosted::default();
        for i in 1..=(MAX_BATCH_ITEMS + 3) {
            enqueue(&mut h, crate::send::by_codealong(&format!("Update #{i}")));
        }
        let first = take_next(&mut h).unwrap();
        assert!(first.contains(&format!("### Message {MAX_BATCH_ITEMS} of {MAX_BATCH_ITEMS}")));
        assert!(!first.contains(&format!("Update #{}", MAX_BATCH_ITEMS + 1)));
        assert_eq!(h.queue.len(), 3);
        let second = take_next(&mut h).unwrap();
        assert!(second.contains("### Message 3 of 3"));
        assert!(h.queue.is_empty());

        // Byte cap: first oversized message is still taken alone; next two fit together.
        let huge = crate::send::by_codealong(&"x".repeat(MAX_BATCH_BYTES + 10));
        let small1 = crate::send::by_codealong("small 1");
        let small2 = crate::send::by_codealong("small 2");
        enqueue(&mut h, huge.clone());
        enqueue(&mut h, small1);
        enqueue(&mut h, small2);
        assert_eq!(take_next(&mut h), Some(huge));
        let rest = take_next(&mut h).unwrap();
        assert!(rest.contains("small 1") && rest.contains("small 2"));
        assert!(h.queue.is_empty());
    }

    #[test]
    fn normalize_dedupes_reviews_and_moves_user_prompts_first() {
        let mut q = vec![
            make(review_msg("codealong/codealong", 305, "1111111", "")),
            make(review_msg("codealong/codealong", 306, "2222222", "")),
            make("User question".into()),
            make(review_msg("codealong/codealong", 305, "3333333", "")),
        ];
        normalize(&mut q);
        assert_eq!(q.len(), 3);
        assert_eq!(q[0].text, "User question");
        assert!(q[1].text.contains("#305") && q[1].text.contains("3333333"));
        assert!(q[2].text.contains("#306"));
    }

    #[test]
    fn glance_summarizes_batched_reviews_and_mixed_updates_including_schedules() {
        let mut h = Hosted::default();
        enqueue(&mut h, review_msg("codealong/codealong", 305, "1111111", "Details:\n\n---\n\nKeep this."));
        enqueue(&mut h, review_msg("codealong/codealong", 306, "2222222", ""));
        enqueue(&mut h, review_msg("codealong/codealong", 307, "3333333", ""));
        let batch = take_next(&mut h).unwrap();
        let body = crate::send::from_codealong(&batch).unwrap();
        let g = crate::glance::of(body);
        assert_eq!(g.about, crate::glance::About::Review);
        assert_eq!(g.words(), "3 reviews: #305, #306, #307");

        // A schedule at the end of a mixed batch must not hijack the whole batch's glance card.
        enqueue(&mut h, review_msg("codealong/codealong", 309, "4444444", ""));
        enqueue(&mut h, crate::send::by_codealong("Check queue.\n\nThis comes from the schedule “Morning”: daily."));
        let mixed = take_next(&mut h).unwrap();
        let mixed_body = crate::send::from_codealong(&mixed).unwrap();
        let mg = crate::glance::of(mixed_body);
        assert_eq!(mg.about, crate::glance::About::Other);
        assert!(mg.words().starts_with("2 updates: #309 "), "got: {}", mg.words());
        assert!(mg.words().contains("“Morning”: daily"), "got: {}", mg.words());
    }
}
