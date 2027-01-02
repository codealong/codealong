//! Queued follow-up prompts for sessions Codealong runs over ACP (`Hosted::queue`).
//!
//! Prompts sent while a turn runs wait until the current `session/prompt` ends, unless sent in
//! with Send now (`acp/steer.rs`), or from Codealong or another agent and the turn is still
//! running once they've waited `LONG_WAIT_MS` (`acp/steer/waited.rs`), with three rules to keep
//! automated backlogs from drowning a session:
//! - User-authored prompts stay FIFO among themselves and sit ahead of automated Codealong/agent
//!   messages so a user reply isn't buried behind a review backlog.
//! - A newer Codealong message that is the latest word on something supersedes an older queued
//!   one about the same thing in place (`supersede_key`): an own-PR review (`glance::of_single`
//!   with `About::Review` and a PR URL) one for that same PR, and Codealong's news of one helper
//!   (helpers.rs `words`) the news of that helper.
//! - When draining, consecutive Codealong messages coalesce (up to `MAX_BATCH_ITEMS` /
//!   `MAX_BATCH_BYTES`) into a single turn instead of running N separate turns, while staying
//!   individual items in `Session::queued` until popped so Edit / Remove still work per card.
//!
//! Each newly queued prompt carries its known `QueueAuthor` from `send.rs` (`HeldPrompt::author`),
//! so editing and resending a queued Codealong item from the reply box stays user-authored even if
//! its text retains Codealong's byline; legacy entries without `author` fall back to byline
//! inference. Queued prompts are persisted in `hosted.json` across server crashes
//! (`remember::try_note_queue` / `note_queue`), and user prompts are returned to the reply box
//! (`Hosted::returned` -> `Session::returned_queued`) when a turn is stopped or fails instead of
//! being silently discarded. Codealong's own messages are dropped then; another agent's are too,
//! and the agent that sent them is told (`unread`). A prompt claimed for the next turn stays in
//! `Hosted::starting_prompt` (and on disk in `hosted.json`) until `session/prompt` is actually
//! written, so a Stop or crash during `ready_model` still recovers it.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(test)]
use std::sync::Arc;

use anyhow::{anyhow, bail, Result};
use serde::{Deserialize, Serialize};

use super::remember::{clear_unflushed_queue, commit_turn_start, lock_turn_sync, note_queue_locked, queue_write_for, queue_write_for_opts, queue_write_with_starting, try_note_queue_locked, write_queue, write_queue_opt, QueueWrite, SyncGuard, TurnMark};
#[cfg(test)]
use super::Agent;
use super::{notify, release, state, Change, Claim, Hosted, State, HANDING_OVER};
use crate::harness::Unqueued;
use crate::model::{QueuedMessage, Session};
use crate::util::now_ms;

pub mod unread;
use unread::Ended;

/// Queued prompt claimed for the next turn while `ready_model` / `start_request_if` runs.
/// Stays owned by `claim` so `cancel_begin` / `let_go` only drain it before `Claim::send()` wins;
/// once `Claim::send()` runs, `run_turn_loop` resolves it directly from the pipe write result.
/// Any later queued user prompts drained by Stop/exit while the pipe write is still unresolved
/// wait in `deferred_returned` so windows cannot expose or acknowledge them ahead of `msg`.
#[derive(Clone, Debug)]
pub(super) struct StartingPrompt {
    pub(super) msg: HeldPrompt,
    pub(super) claim: Option<Claim>,
    pub(super) in_flight: bool,
    pub(super) priority: bool,
    /// True when this prompt was dequeued from `priority_next`/`queue` (via `send_held` or
    /// `take_next_for`), so a permission or autonomous turn arriving before `session/prompt`
    /// writes reparks it back into its queue slot with its original ID and priority.
    pub(super) held: bool,
    /// Original constituent prompts when `take_next_prompt` coalesced a Codealong batch so
    /// reparking filters superseded reviews per-item without dropping sibling messages.
    pub(super) parts: Vec<HeldPrompt>,
    pub(super) deferred_returned: Vec<QueuedMessage>,
}

impl StartingPrompt {
    pub(super) fn new(msg: HeldPrompt, claim: Option<Claim>) -> Self {
        Self { msg, claim, in_flight: false, priority: false, held: false, parts: Vec::new(), deferred_returned: Vec::new() }
    }
}

static SEQ: AtomicU64 = AtomicU64::new(1);

/// Maximum number of consecutive `by_codealong` messages coalesced into a single turn on dequeue.
const MAX_BATCH_ITEMS: usize = 8;

/// Maximum combined body size (bytes) of coalesced `by_codealong` messages in one turn. The first
/// message is always taken even when it exceeds this cap on its own.
const MAX_BATCH_BYTES: usize = 32 * 1024;

/// Suffix of the leading line on a coalesced batch (`format_batch` / `glance`).
const BATCH_LEAD_SUFFIX: &str = " messages from Codealong arrived while your last turn ran; handle them together:";

/// What Send now on a queued message says when a newer one about the same thing (`supersede_key`)
/// took its place while it went.
pub(super) const REPLACED: &str = "A newer message about the same pull request or helper already replaced it.";

/// Known sender of a queued hosted ACP prompt, preserved across persistence and handover so
/// user-edited copies of automated messages are never reclassified by their retained byline.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum QueueAuthor {
    User,
    Codealong,
    Agent,
}

impl QueueAuthor {
    /// Maps a `send::Sender` to its known queue authorship category (`None` for `Elsewhere`, where
    /// another Mac or `--snapshot --send` may have sent an agent or user prompt, falling back to
    /// byline inference).
    pub fn from_sender(sender: &crate::send::Sender) -> Option<Self> {
        match sender {
            crate::send::Sender::You => Some(Self::User),
            crate::send::Sender::Elsewhere => None,
            crate::send::Sender::Codealong | crate::send::Sender::OutLoud | crate::send::Sender::Given { .. } => Some(Self::Codealong),
            crate::send::Sender::Agent(_) | crate::send::Sender::AgentFyi(_) | crate::send::Sender::LinkedHelper { .. } | crate::send::Sender::Side(_) => Some(Self::Agent),
        }
    }

    /// Authorship for a session adopted into Codealong via `start::resume`: generated `CARRY_ON`
    /// text is always `Codealong`, while explicit prompts preserve `sender`'s known authorship.
    pub fn for_resume(carries_on: bool, sender: Option<&crate::send::Sender>) -> Option<Self> {
        if carries_on { Some(Self::Codealong) } else { sender.and_then(Self::from_sender) }
    }

    /// Authorship for a local CLI start (`Request::Start` -> `start_here`): agent-issued starts
    /// (`spec.from.is_some() || spec.helper`) are `Agent` so unbylined helper prompts never land
    /// in the user's reply box on Stop, while human CLI starts are `User`.
    pub fn for_start(spec: &crate::start::StartSpec) -> Option<Self> {
        Some(if spec.from.is_some() || spec.helper { Self::Agent } else { Self::User })
    }
}

/// Internal queued prompt entry stored on `Hosted::queue`, `hosted.json`, and handover snapshots.
/// Wire-compatible with `QueuedMessage`: older builds ignore the optional `author` field, and
/// legacy entries without `author` fall back to byline inference.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub(super) struct HeldPrompt {
    pub(super) id: String,
    pub(super) at: i64,
    pub(super) text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) author: Option<QueueAuthor>,
    /// True when queued from a user send to a bot's current session (`ToBot`), so the bot's
    /// conversation notes it once it actually goes on the wire (`Change::UserSent`) rather than
    /// while it is still queued and editable or removable.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) bot_voice: bool,
}

impl HeldPrompt {
    pub(super) fn into_wire(self) -> QueuedMessage {
        QueuedMessage::new(self.id, self.at, self.text)
    }

    pub(super) fn to_wire(&self) -> QueuedMessage {
        QueuedMessage::new(self.id.clone(), self.at, self.text.clone())
    }
}

impl From<QueuedMessage> for HeldPrompt {
    fn from(m: QueuedMessage) -> Self {
        Self { id: m.id, at: m.at, text: m.text, author: None, bot_voice: false }
    }
}

/// Whether `entry` is a user-authored prompt: honors known `author`, falling back to byline
/// inference for legacy entries without one.
pub(super) fn is_user(entry: &HeldPrompt) -> bool {
    match entry.author {
        Some(QueueAuthor::User) => true,
        Some(QueueAuthor::Codealong | QueueAuthor::Agent) => false,
        None => is_user_prompt(&entry.text),
    }
}

/// Whether `entry` is an automated message from Codealong itself: honors known `author`, falling
/// back to `send::from_codealong` for legacy entries without one.
fn is_codealong(entry: &HeldPrompt) -> bool {
    match entry.author {
        Some(QueueAuthor::Codealong) => true,
        Some(QueueAuthor::User | QueueAuthor::Agent) => false,
        None => crate::send::from_codealong(&entry.text).is_some(),
    }
}

/// Returns the canonical PR URL if `entry` is a Codealong-bylined own-PR review (`About::Review`
/// via `glance::of_single`, respecting schedule/nudge/helper precedence). Returns `None` when the
/// entry is not from Codealong, is another kind of Codealong message quoting review text, or has
/// no PR URL (so URL-less legacy reviews from different repositories never collide).
fn review_pr_key(entry: &HeldPrompt) -> Option<String> {
    if !is_codealong(entry) {
        return None;
    }
    let body = crate::send::from_codealong(&entry.text)?;
    if parse_batch_items(body).is_some() || super::slot::above().is_held_notice(body) {
        return None;
    }
    let g = super::slot::above().glance(body);
    if g.about != crate::glance::About::Review {
        return None;
    }
    g.pr?.url.map(|u| u.trim().to_string()).filter(|u| !u.is_empty())
}

/// The session key of the one helper `entry` is Codealong's news of (helpers.rs `words`, "Your
/// helper …"). None for anything else: news of several helpers at once, a start that never made
/// its session, a helper's own message to its session (an agent's), a batch.
fn helper_news_key(entry: &HeldPrompt) -> Option<String> {
    if !is_codealong(entry) {
        return None;
    }
    let body = crate::send::from_codealong(&entry.text)?;
    if parse_batch_items(body).is_some() {
        return None;
    }
    let g = super::slot::above().glance(body);
    match g.parts.as_slice() {
        [one] if g.about == crate::glance::About::Helper => one.session.as_ref().map(|s| s.key.clone()),
        _ => None,
    }
}

/// What a queued message is the latest word on, so that a newer one about the same thing takes its
/// place rather than going in after it: the PR an own-PR review is of (`review_pr_key`), or the
/// helper Codealong's news of one helper is about (`helper_news_key`), which only ever says where
/// that helper stands now. Told of a question on every board while its agent worked on, one
/// helper's session had 43 copies of that news queued behind a long turn (2026-12-15). None for a
/// message that's news in itself.
pub(super) fn supersede_key(entry: &HeldPrompt) -> Option<String> {
    if let Some(url) = review_pr_key(entry) {
        return Some(format!("review {url}"));
    }
    helper_news_key(entry).map(|key| format!("helper {key}"))
}

/// Returns `(pr_url, short_head)` if `entry` is a Codealong-bylined own-PR review (`About::Review`
/// via `glance::of_single`, respecting schedule/nudge/helper precedence) carrying both a PR URL
/// and commit SHA. Returns `None` for user/agent prompts, batches, held notices, or messages
/// merely quoting review text.
pub(super) fn review_pr_head(entry: &HeldPrompt) -> Option<(String, String)> {
    if !is_codealong(entry) {
        return None;
    }
    let body = crate::send::from_codealong(&entry.text)?;
    let body = body.trim();
    let body = body.strip_prefix(crate::send::RESUMED_TO_TELL).map_or(body, str::trim_start);
    if parse_batch_items(body).is_some() || super::slot::above().is_held_notice(body) {
        return None;
    }
    if super::slot::above().glance(body).about != crate::glance::About::Review {
        return None;
    }
    super::slot::above().review_ref(body)
}

/// Builds a new queued prompt with a unique id across turns and restarts (`author: None`).
pub(super) fn make(text: String) -> HeldPrompt {
    make_as(text, None)
}

/// Builds a new queued prompt with an explicit optional `author`.
pub(super) fn make_as(text: String, author: Option<QueueAuthor>) -> HeldPrompt {
    let at = now_ms();
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    HeldPrompt { id: format!("acp-q-{at}-{seq}"), at, text, author, bot_voice: false }
}

/// Puts `entry` in the place of `slot`, the queued message about the same thing it replaces
/// (`supersede_key`), with the earlier of their two times: news of that thing has waited since
/// then. The long wait (`steer/waited.rs` `LONG_WAIT_MS`) goes by it, and with the newer one's
/// time a helper whose news came more often than that wait would have kept its news out of the
/// turn for good. Returns `entry` as the queue lists it.
fn replace_in_place(slot: &mut HeldPrompt, mut entry: HeldPrompt) -> QueuedMessage {
    entry.at = entry.at.min(slot.at);
    let wire = entry.to_wire();
    *slot = entry;
    wire
}

/// Restores a dequeued priority head (`entry`) back to the front of `priority_next`, preserving
/// original FIFO order among priority entries (so `[A, B]` stays `[A, B]` instead of `[B, A]`),
/// while still replacing an older entry about the same thing (`supersede_key`) in place.
fn prepend_priority_entry_into(queue: &mut Vec<HeldPrompt>, entry: HeldPrompt) -> (QueuedMessage, Option<String>) {
    if let Some(topic) = supersede_key(&entry) {
        if let Some(pos) = queue.iter().position(|m| supersede_key(m).as_deref() == Some(topic.as_str())) {
            let replaced_id = Some(queue[pos].id.clone());
            return (replace_in_place(&mut queue[pos], entry), replaced_id);
        }
    }
    let wire = entry.to_wire();
    queue.insert(0, entry);
    (wire, None)
}

/// Inserts `entry` into `queue` according to priority and dedupe rules:
/// - User prompts insert ahead of non-user messages (FIFO among user prompts).
/// - A message about something an older queued one is about (`supersede_key`: an own-PR review's
///   PR, one helper's news) replaces the older in place, returning its replaced ID so in-flight
///   steering anchors follow the replacement slot.
/// - Other messages append at the back.
fn enqueue_entry_into(queue: &mut Vec<HeldPrompt>, entry: HeldPrompt) -> (QueuedMessage, Option<String>) {
    let mut wire = entry.to_wire();
    let mut replaced_id = None;
    if is_user(&entry) {
        if let Some(pos) = queue.iter().position(|m| !is_user(m)) {
            queue.insert(pos, entry);
        } else {
            queue.push(entry);
        }
    } else if let Some(topic) = supersede_key(&entry) {
        if let Some(pos) = queue.iter().position(|m| supersede_key(m).as_deref() == Some(topic.as_str())) {
            replaced_id = Some(queue[pos].id.clone());
            wire = replace_in_place(&mut queue[pos], entry);
            let mut idx = 0;
            queue.retain(|item| {
                let keep = idx <= pos || supersede_key(item).as_deref() != Some(topic.as_str());
                idx += 1;
                keep
            });
        } else {
            queue.push(entry);
        }
    } else {
        queue.push(entry);
    }
    (wire, replaced_id)
}

/// Rewrites `old_id` -> `new_id` inside any in-flight steer's `before_ids` / `after_ids` when an
/// existing queued message is replaced in place by a newer one about the same thing
/// (`supersede_key`), preserving slot identity without matching freshly appended ones after a
/// removal.
fn rename_steer_anchor(h: &mut Hosted, old_id: &str, new_id: &str) {
    let rewrite = |ids: &mut [String]| {
        for id in ids {
            if id == old_id {
                *id = new_id.to_string();
            }
        }
    };
    if let Some(sc) = h.steering.as_mut() {
        rewrite(&mut sc.before_ids);
        rewrite(&mut sc.after_ids);
    }
    if let Some((_, rec)) = &h.steer_recovery {
        super::steer::visit_recovery_chain(rec, |r| {
            if let Some((_, ref mut before_ids, ref mut after_ids)) = r.queued {
                rewrite(before_ids);
                rewrite(after_ids);
            }
            rewrite(&mut r.direct_before_ids);
        });
    }
}

fn mark_steering_superseded(h: &mut Hosted, new_topic: Option<&str>) {
    let Some(topic) = new_topic else { return };
    let mut changed = false;
    if let Some(sc) = h.steering.as_mut() {
        if supersede_key(&sc.msg).as_deref() == Some(topic) {
            sc.superseded = true;
            changed = true;
        }
    }
    if let Some((_, rec)) = &h.steer_recovery {
        super::steer::visit_recovery_chain(rec, |r| {
            if r.queued.as_ref().is_some_and(|(msg, _, _)| supersede_key(msg).as_deref() == Some(topic))
                || r.direct.as_ref().is_some_and(|msg| supersede_key(msg).as_deref() == Some(topic))
            {
                r.superseded = true;
                changed = true;
            }
        });
    }
    if changed {
        super::options::reconcile_after_prompt_switch(h);
    }
}

/// Reconstructs `Hosted::priority_next` from a legacy `priority` list plus `priority_ids`
/// referencing entries inside `queue`, removing every priority ID from `queue` so no prompt is
/// ever duplicated across the two lists.
pub(super) fn split_priority_next(mut priority: Vec<HeldPrompt>, priority_ids: &[String], queue: &mut Vec<HeldPrompt>) -> Vec<HeldPrompt> {
    for id in priority_ids {
        if priority.iter().any(|p| p.id == *id) {
            continue;
        }
        if let Some(pos) = queue.iter().position(|m| m.id == *id) {
            priority.push(queue.remove(pos));
        }
    }
    if !priority.is_empty() {
        queue.retain(|m| !priority.iter().any(|p| p.id == m.id));
    }
    priority
}

fn prepare_enqueue_entry(
    st: &State,
    key: &str,
    entry: HeldPrompt,
    handing_over: bool,
    omit_steering: bool,
) -> Result<(i64, u64, QueuedMessage, bool, Vec<HeldPrompt>, Option<String>, Option<QueueWrite>)> {
    if handing_over {
        bail!("Codealong is updating its server.");
    }
    let h = st.sessions.get(key).ok_or_else(|| anyhow!("Codealong doesn't run that session."))?;
    if h.teardown.is_active() {
        bail!("It's being archived.");
    }
    if h.adopting {
        bail!("It's still being picked up in Codealong: send again in a moment.");
    }
    let preserve_priority = omit_steering && h.steering.as_ref().is_some_and(|s| s.msg.id == entry.id && s.priority);
    let supersedes_steering = !omit_steering
        && supersede_key(&entry).is_some_and(|t| h.steering.as_ref().is_some_and(|sc| supersede_key(&sc.msg).as_deref() == Some(t.as_str())));
    let (msg, replaced_id, next_list, write) = if preserve_priority {
        let mut next_priority = h.priority_next.clone();
        let (msg, replaced_id) = prepend_priority_entry_into(&mut next_priority, entry);
        let write = queue_write_for_opts(key, h, None, Some(&next_priority), None, true);
        (msg, replaced_id, next_priority, write)
    } else {
        let mut next_queue = h.queue.clone();
        let (msg, replaced_id) = if omit_steering {
            prepend_priority_entry_into(&mut next_queue, entry)
        } else {
            enqueue_entry_into(&mut next_queue, entry)
        };
        let write = queue_write_for_opts(key, h, Some(&next_queue), None, None, omit_steering || supersedes_steering);
        (msg, replaced_id, next_queue, write)
    };
    Ok((h.since, h.queue_gen, msg, preserve_priority, next_list, replaced_id, write))
}

/// Validates and prepares an enqueue against a running session under `st`, refusing while a
/// server hand-over is under way and returning the tentative `next_queue` without mutating
/// `h.queue` until `hosted.json` persistence succeeds.
#[cfg(test)]
pub(super) fn prepare_enqueue(
    st: &State,
    key: &str,
    text: String,
    author: Option<QueueAuthor>,
    handing_over: bool,
) -> Result<(i64, u64, QueuedMessage, Vec<HeldPrompt>, Option<QueueWrite>)> {
    let (since, gen, msg, _, next_queue, _, write) = prepare_enqueue_entry(st, key, make_as(text, author), handing_over, false)?;
    Ok((since, gen, msg, next_queue, write))
}

/// Persists `text` (or an already-held `HeldPrompt` being transferred from `h.steering`) to
/// `hosted.json` under `sync` before committing it to `Hosted::queue` (or `Hosted::priority_next`
/// when `held` came from a priority idle dispatch), so the turn loop cannot pop or send an
/// unpersisted item and a write error leaves live state untouched. When `held` is `Some`,
/// preserves its original ID and clears `h.steering` atomically in the same checked write and
/// commit lock so a crash can never leave two runnable copies on disk.
/// Verifies `queue_gen` and `turn_id` on commit so a concurrent Stop/exit drain can never be
/// overwritten with stale queued items. Returns `Ok(None)` if the session is no longer running
/// or its queue changed underneath the write (caller retries against live state).
/// Outcome of marking a freshly queued hosted ACP prompt for deferred bot voice logging.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BotVoiceMark {
    /// Still queued or starting: ACP will emit `Change::UserSent` when it actually goes on the wire.
    Tracked,
    /// Already returned to the reply box on Stop or failure without going on the wire.
    Dropped,
    /// Already went onto the wire before `mark_bot_voice` ran: caller should note it immediately.
    AlreadySent,
}

/// Marks the freshly queued hosted ACP prompt `id` so `Change::UserSent` records it in its bot's
/// conversation once it is actually dispatched rather than while still queued. Searches `key` first
/// and falls back across hosted sessions in case `send` forwarded to a moved copy.
pub fn mark_bot_voice(key: &str, id: &str) -> BotVoiceMark {
    let sync = lock_turn_sync();
    let (found_key, mark) = {
        let mut st = state();
        let mut try_host = |h: &mut Hosted| -> Option<BotVoiceMark> {
            for m in h.queue.iter_mut().chain(h.priority_next.iter_mut()) {
                if m.id == id {
                    m.bot_voice = true;
                    return Some(BotVoiceMark::Tracked);
                }
            }
            if let Some(sp) = h.starting_prompt.as_mut().filter(|sp| sp.msg.id == id) {
                sp.msg.bot_voice = true;
                return Some(BotVoiceMark::Tracked);
            }
            if let Some(sc) = h.steering.as_mut().filter(|sc| sc.msg.id == id) {
                sc.msg.bot_voice = true;
                return Some(BotVoiceMark::Tracked);
            }
            if let Some((_, rec)) = &h.steer_recovery {
                let mut r = rec.lock().unwrap_or_else(|e| e.into_inner());
                let cloned = if let Some((ref mut msg, _, _)) = r.queued.as_mut().filter(|(m, _, _)| m.id == id) {
                    msg.bot_voice = true;
                    Some(msg.clone())
                } else {
                    None
                };
                if let Some(msg) = cloned {
                    if r.user_sent.is_none() {
                        r.user_sent = Some((msg, now_ms()));
                    }
                    return Some(BotVoiceMark::Tracked);
                }
            }
            if h.returned.iter().any(|m| m.id == id) {
                return Some(BotVoiceMark::Dropped);
            }
            None
        };
        if let Some(m) = st.sessions.get_mut(key).and_then(&mut try_host) {
            (Some(key.to_string()), m)
        } else if let Some((k, m)) = st.sessions.iter_mut().find_map(|(k, h)| try_host(h).map(|m| (k.clone(), m))) {
            (Some(k), m)
        } else {
            (None, BotVoiceMark::AlreadySent)
        }
    };
    if mark == BotVoiceMark::Tracked {
        if let Some(k) = found_key.as_deref() {
            note_queue_locked(&sync, k);
        }
    }
    mark
}

/// Emits `Change::UserSent` when a queued user-authored bot prompt (`HeldPrompt::bot_voice`) is
/// actually sent onto the wire, shortening expanded attachment paths back to their window form.
pub(in crate::acp) fn notify_user_sent(key: &str, msg: &HeldPrompt, at: i64) {
    if msg.bot_voice {
        let text = crate::attachments::shorten(&msg.text);
        if !text.trim().is_empty() {
            #[cfg(test)]
            USER_SENT_SPY.lock().unwrap_or_else(|e| e.into_inner()).entry(key.to_string()).or_default().push((text.clone(), at));
            notify(Change::UserSent { key: key.to_string(), text, at });
        }
    }
}

#[cfg(test)]
static USER_SENT_SPY: std::sync::LazyLock<std::sync::Mutex<HashMap<String, Vec<(String, i64)>>>> = std::sync::LazyLock::new(|| std::sync::Mutex::new(HashMap::new()));

#[cfg(test)]
pub(in crate::acp) fn take_user_sent_spy(key: &str) -> Vec<(String, i64)> {
    USER_SENT_SPY.lock().unwrap_or_else(|e| e.into_inner()).remove(key).unwrap_or_default()
}

pub(super) fn enqueue_running(sync: &SyncGuard, key: &str, text: String, author: Option<QueueAuthor>, held: Option<&HeldPrompt>) -> Result<Option<String>> {
    enqueue_running_with(sync, key, text, author, held, write_queue, try_note_queue_locked)
}

/// Core implementation of `enqueue_running`, parameterized over the tentative `hosted.json` write
/// and rollback hooks so ownership transfer to the outbox (`WaitsOnItsUser`) happens only after a
/// checked rollback removes the tentative copy from `hosted.json`.
fn enqueue_running_with(
    sync: &SyncGuard,
    key: &str,
    text: String,
    author: Option<QueueAuthor>,
    held: Option<&HeldPrompt>,
    write_fn: impl FnOnce(&SyncGuard, &str, &QueueWrite) -> Result<()>,
    rollback_fn: impl FnOnce(&SyncGuard, &str) -> Result<()>,
) -> Result<Option<String>> {
    let entry = held.cloned().unwrap_or_else(|| make_as(text, author));
    let new_topic = supersede_key(&entry);
    let clear_steering = held.is_some();
    let (turn_id, expected_gen, msg, preserve_priority, next_list, replaced_id, write) = {
        let mut st = state();
        let Some(h) = st.sessions.get_mut(key) else {
            bail!("Codealong doesn't run that session.");
        };
        if clear_steering && super::steer::take_superseded_held(h) {
            drop(st);
            note_queue_locked(sync, key);
            bail!(REPLACED);
        }
        if !clear_steering && author == Some(QueueAuthor::Agent) && !h.permissions.is_empty() {
            return Err(crate::send::WaitsOnItsUser { to: key.to_string(), title: String::new(), agent: true }.into());
        }
        let held_blocked = clear_steering && (h.autonomous_busy || !h.permissions.is_empty());
        if !h.running && h.cancelling == 0 && !held_blocked {
            return Ok(None);
        }
        prepare_enqueue_entry(&st, key, entry, HANDING_OVER.load(Ordering::SeqCst), clear_steering)?
    };
    if let Some(w) = write.as_ref() {
        write_fn(sync, key, w)?;
    } else {
        clear_unflushed_queue(key);
    }
    let committed = {
        let mut st = state();
        if HANDING_OVER.load(Ordering::SeqCst) {
            drop(st);
            note_queue_locked(sync, key);
            bail!("Codealong is updating its server.");
        }
        let Some(h) = st.sessions.get_mut(key) else {
            drop(st);
            note_queue_locked(sync, key);
            bail!("Codealong doesn't run that session.");
        };
        if clear_steering && super::steer::take_superseded_held(h) {
            drop(st);
            note_queue_locked(sync, key);
            bail!(REPLACED);
        }
        if !clear_steering && author == Some(QueueAuthor::Agent) && !h.permissions.is_empty() {
            drop(st);
            if let Err(e) = rollback_fn(sync, key) {
                return Err(crate::send::DeliveryUncertain(format!(
                    "A prompt opened while queueing the message and Codealong couldn't roll back hosted.json ({e:#}); check the session before resending."
                ))
                .into());
            }
            return Err(crate::send::WaitsOnItsUser { to: key.to_string(), title: String::new(), agent: true }.into());
        }
        let held_blocked = clear_steering && (h.autonomous_busy || !h.permissions.is_empty());
        if (h.running || h.cancelling > 0 || held_blocked) && h.since == turn_id && h.queue_gen == expected_gen && !h.teardown.is_active() && !h.adopting {
            if h.running || h.cancelling > 0 {
                h.close_after_turn = false;
            }
            if preserve_priority {
                h.priority_next = next_list;
            } else {
                h.queue = next_list;
            }
            h.queue_gen = h.queue_gen.wrapping_add(1);
            if clear_steering {
                super::steer::flush_steering_returned(h, None);
                if !h.running && (h.autonomous_busy || !h.permissions.is_empty()) {
                    super::handover::park_waiting_idle_dispatch_locked(key, h, None);
                } else {
                    super::handover::clear_active_idle_dispatch(key);
                }
            } else {
                mark_steering_superseded(h, new_topic.as_deref());
                if let Some(old_id) = replaced_id.as_deref() {
                    rename_steer_anchor(h, old_id, &msg.id);
                    super::options::reconcile_after_prompt_switch(h);
                }
            }
            true
        } else {
            false
        }
    };
    if !committed {
        note_queue_locked(sync, key);
        return Ok(None);
    }
    Ok(Some(msg.id))
}

/// Enqueues `text` into `h.queue` with optional known `author` and returns the queued wire message.
#[cfg(test)]
pub(super) fn enqueue(h: &mut Hosted, text: String, author: Option<QueueAuthor>) -> QueuedMessage {
    let entry = make_as(text, author);
    let new_topic = supersede_key(&entry);
    let (wire, replaced_id) = enqueue_entry_into(&mut h.queue, entry);
    mark_steering_superseded(h, new_topic.as_deref());
    if let Some(old_id) = replaced_id.as_deref() {
        rename_steer_anchor(h, old_id, &wire.id);
    }
    wire
}

/// Normalizes a restored or handed-over queue: deduplicates messages about the same thing
/// (`supersede_key`: same-PR own reviews, one helper's news), keeping the latest at the first
/// occurrence's slot, and stably partitions user prompts ahead of automated messages so displayed
/// order matches dequeue order.
pub(super) fn normalize(queue: &mut Vec<HeldPrompt>) {
    if queue.len() < 2 {
        return;
    }
    let mut first_pos: HashMap<String, usize> = HashMap::new();
    let mut out: Vec<HeldPrompt> = Vec::with_capacity(queue.len());
    for entry in std::mem::take(queue) {
        if let Some(topic) = supersede_key(&entry) {
            if let Some(&pos) = first_pos.get(&topic) {
                replace_in_place(&mut out[pos], entry);
                continue;
            }
            first_pos.insert(topic, out.len());
        }
        out.push(entry);
    }
    out.sort_by_key(|m| !is_user(m));
    *queue = out;
}

/// Formats 2+ consecutive `by_codealong` bodies as one Codealong-bylined prompt. Every non-empty
/// line inside each body is indented by two spaces under `### Message k of n` (as `glance::item`
/// indents list items), so a body quoting a `### Message …` heading can never collide with a real
/// boundary.
pub(crate) fn format_batch(bodies: &[&str]) -> String {
    let n = bodies.len();
    let mut out = format!("{n}{BATCH_LEAD_SUFFIX}");
    for (i, body) in bodies.iter().enumerate() {
        let k = i + 1;
        out.push_str(&format!("\n\n### Message {k} of {n}\n\n"));
        for (j, line) in body.trim().split('\n').enumerate() {
            if j > 0 {
                out.push('\n');
            }
            if !line.is_empty() {
                out.push_str("  ");
                out.push_str(line);
            }
        }
    }
    super::slot::above().by_codealong(&out)
}

/// Parses a `format_batch` body (past `FROM_CODEALONG_ITSELF`) back into its `n` unindented item
/// bodies. Rejects counts outside `2..=MAX_BATCH_ITEMS` before allocating and rejects malformed
/// boundaries or unindented lines.
pub fn parse_batch_items(text: &str) -> Option<Vec<String>> {
    let mut lines = text.split('\n');
    let first = lines.next()?;
    let n: usize = first.strip_suffix(BATCH_LEAD_SUFFIX)?.parse().ok()?;
    if !(2..=MAX_BATCH_ITEMS).contains(&n) {
        return None;
    }
    if lines.next()? != "" || lines.next()? != format!("### Message 1 of {n}") || lines.next()? != "" {
        return None;
    }
    let mut items: Vec<String> = Vec::with_capacity(n);
    let mut cur: Vec<&str> = Vec::new();
    let mut next_k = 2usize;
    let mut expect_blank = false;
    for line in lines {
        if expect_blank {
            if !line.is_empty() {
                return None;
            }
            expect_blank = false;
            continue;
        }
        if next_k <= n && line == format!("### Message {next_k} of {n}") {
            if cur.pop() != Some("") {
                return None;
            }
            items.push(cur.join("\n"));
            cur.clear();
            next_k += 1;
            expect_blank = true;
        } else if line.is_empty() {
            cur.push("");
        } else if let Some(unindented) = line.strip_prefix("  ") {
            cur.push(unindented);
        } else {
            return None;
        }
    }
    if expect_blank || next_k != n + 1 {
        return None;
    }
    items.push(cur.join("\n"));
    Some(items)
}

/// Selects and removes the next runnable prompt (or coalesced Codealong batch) from
/// `h.priority_next` / `h.queue`, returning `(entry, constituent_parts, is_priority)`. Shared by
/// `take_next_for` (loaded adapters) and cold recovered idle dispatch (`acp/handover.rs`) so both
/// apply identical user-first and Codealong batching rules and preserve constituent messages on repark.
pub(super) fn take_next_prompt(h: &mut Hosted) -> Option<(HeldPrompt, Vec<HeldPrompt>, bool)> {
    if !h.priority_next.is_empty() {
        let entry = h.priority_next.remove(0);
        h.queue_gen = h.queue_gen.wrapping_add(1);
        return Some((entry, Vec::new(), true));
    }
    if h.queue.is_empty() {
        return None;
    }
    if let Some(pos) = h.queue.iter().position(is_user) {
        let entry = h.queue.remove(pos);
        h.queue_gen = h.queue_gen.wrapping_add(1);
        return Some((entry, Vec::new(), false));
    }
    if !is_codealong(&h.queue[0]) {
        let entry = h.queue.remove(0);
        h.queue_gen = h.queue_gen.wrapping_add(1);
        return Some((entry, Vec::new(), false));
    }
    let Some(first_body) = crate::send::from_codealong(&h.queue[0].text) else {
        let entry = h.queue.remove(0);
        h.queue_gen = h.queue_gen.wrapping_add(1);
        return Some((entry, Vec::new(), false));
    };
    let is_bound = |id: &str| h.after_prompt_switch.as_ref().is_some_and(|a| a.matches_prompt(id));
    // Your own words (Talk's, or passed on to a helper) go as they are, under the line that says
    // they're yours: a batch's line says its messages aren't.
    let own = |m: &HeldPrompt| crate::glance::users_own(&m.text);
    if is_bound(&h.queue[0].id) || own(&h.queue[0]) {
        let entry = h.queue.remove(0);
        h.queue_gen = h.queue_gen.wrapping_add(1);
        return Some((entry, Vec::new(), false));
    }
    let mut count = 1usize;
    let mut bytes = first_body.len();
    while count < h.queue.len() && count < MAX_BATCH_ITEMS {
        if !is_codealong(&h.queue[count]) || is_bound(&h.queue[count].id) || own(&h.queue[count]) {
            break;
        }
        let Some(body) = crate::send::from_codealong(&h.queue[count].text) else { break };
        if bytes + body.len() > MAX_BATCH_BYTES {
            break;
        }
        bytes += body.len();
        count += 1;
    }
    if count == 1 {
        let entry = h.queue.remove(0);
        h.queue_gen = h.queue_gen.wrapping_add(1);
        return Some((entry, Vec::new(), false));
    }
    let drained: Vec<HeldPrompt> = h.queue.drain(..count).collect();
    h.queue_gen = h.queue_gen.wrapping_add(1);
    let bodies: Vec<&str> = drained.iter().map(|m| crate::send::from_codealong(&m.text).unwrap_or(&m.text)).collect();
    let text = format_batch(&bodies);
    let msg = HeldPrompt { id: drained[0].id.clone(), at: drained.last().unwrap().at, text, author: Some(QueueAuthor::Codealong), bot_voice: false };
    Some((msg, drained, false))
}

/// Claims the next prompt to run from `h.queue` into `h.starting_prompt` (tagged with `claim`,
/// so it stays persisted in `hosted.json` and recoverable on Stop/write-failure until
/// `session/prompt` is written to the adapter pipe):
/// - Any queued user prompt runs first (one per turn, unchanged).
/// - Otherwise, if the head is a Codealong message, consecutive Codealong messages up to
///   `MAX_BATCH_ITEMS` / `MAX_BATCH_BYTES` are coalesced into one turn.
/// - Otherwise, pops the head message unchanged.
pub(super) fn take_next_for(h: &mut Hosted, claim: Option<Claim>) -> Option<String> {
    let (entry, parts, priority) = take_next_prompt(h)?;
    let text = entry.text.clone();
    h.starting_prompt = Some(StartingPrompt { priority, held: true, parts, ..StartingPrompt::new(entry, claim) });
    Some(text)
}

#[cfg(test)]
pub(super) fn take_next(h: &mut Hosted) -> Option<String> {
    take_next_for(h, None)
}

/// Persists a direct turn's pre-dispatch queue state to `hosted.json` under `TURN_SYNC` before
/// acknowledging the send (`send_or_carry_on`, `adopt_inner`, `start_inner`). When `track_prompt`
/// is `true`, commits a tentative `StartingPrompt` (preserving any existing `starting_prompt` from
/// `send_held`) ahead of `h.queue` so concurrent enqueues converge to `[A, B]` on disk. When
/// `track_prompt` is `false` (`carry_on`, whose durability already comes from the prior cut's
/// `turn` marker on disk), validates `hosted.json` without inserting generated recovery text as a
/// second runnable queue item. Returns `Ok(false)` if `turn` was already stopped, or `Err` if
/// `hosted.json` cannot be written.
pub(super) fn seed_starting_prompt(key: &str, turn: &Claim, text: &str, author: Option<QueueAuthor>, track_prompt: bool) -> Result<bool> {
    let sync = lock_turn_sync();
    let (new_sp, write) = {
        let mut st = state();
        if turn.stopped() {
            return Ok(false);
        }
        if super::handover::is_idle_dispatch_carried(key) {
            if let Some(h) = st.sessions.get_mut(key).filter(|h| h.turn.as_ref().is_some_and(|t| t.is(turn))) {
                (h.running, h.turn, h.prompt_id, h.starting_prompt, h.inherited_switch, h.inherited_applying) = (false, None, None, None, (None, None), false);
            }
            return Ok(false);
        }
        let Some(h) = st.sessions.get(key).filter(|h| h.turn.as_ref().is_some_and(|t| t.is(turn))) else {
            return Ok(false);
        };
        let new_sp = (track_prompt && h.starting_prompt.is_none()).then(|| StartingPrompt::new(make_as(text.to_string(), author), Some(turn.clone())));
        let supersedes_steering = new_sp
            .as_ref()
            .and_then(|s| supersede_key(&s.msg))
            .is_some_and(|t| h.steering.as_ref().is_some_and(|sc| supersede_key(&sc.msg).as_deref() == Some(t.as_str())));
        let write = queue_write_with_starting(key, h, new_sp.as_ref().map(|s| &s.msg), supersedes_steering);
        (new_sp, write)
    };
    write_queue_opt(&sync, key, write.as_ref())?;
    let committed = {
        let mut st = state();
        if turn.stopped() {
            false
        } else if let Some(h) = st.sessions.get_mut(key).filter(|h| h.turn.as_ref().is_some_and(|t| t.is(turn))) {
            if let Some(sp) = new_sp {
                mark_steering_superseded(h, supersede_key(&sp.msg).as_deref());
                if h.starting_prompt.is_none() {
                    h.starting_prompt = Some(sp);
                    h.queue_gen = h.queue_gen.wrapping_add(1);
                }
            }
            true
        } else {
            false
        }
    };
    if !committed {
        note_queue_locked(&sync, key);
        return Ok(false);
    }
    Ok(true)
}

/// Rolls back an uncommitted turn after `commit_turn_start` fails inside `mark_starting_in_flight`:
/// restores any recovered cut or returns waiting prompts to drafts in memory, persists the returned
/// queue + `TurnMark::Done` under `sync` (retaining the rollback in `UNFLUSHED_QUEUES` if disk
/// writes still fail), and runs any deferred `close_after_turn`.
fn rollback_failed_turn_start(
    sync: SyncGuard,
    key: &str,
    turn: &Claim,
    began: Option<i64>,
    direct: Option<(&str, Option<QueueAuthor>)>,
    err: &anyhow::Error,
) {
    let (deferred_close, account, rollback_mark, returned_any) = {
        let mut st = state();
        if let Some(h) = st.sessions.get_mut(key).filter(|h| h.turn.as_ref().is_some_and(|t| t.is(turn))) {
            let account = h.account.clone();
            let active_began = h.since;
            h.error = Some(format!("Couldn't save queue state before sending: {err:#}"));
            let recovered_cut = h.recovering_cut.take();
            if let Some(cut) = recovered_cut {
                h.cut_off = Some(cut);
                h.claimed_cut = None;
                h.claimed_cut_turn = None;
                h.carry_on_aborted = true;
            }
            // For a direct send (`send_inner` -> `run_turn`) aborted because items
            // queued behind it during `load`/`ready_model`, seed `starting_prompt`
            // from the direct prompt so `return_on_error` recovers A ahead of B.
            if h.starting_prompt.is_none() && recovered_cut.is_none() {
                if let Some((text, author)) = direct {
                    h.starting_prompt = Some(StartingPrompt::new(make_as(text.to_string(), author), Some(turn.clone())));
                }
            }
            let returned_any = return_on_error(h);
            let rollback_mark = recovered_cut.is_none().then(|| began.or(Some(active_began)).map(|b| (b, TurnMark::Done))).flatten();
            h.set_phase(super::Phase::Idle);
            (h.turn, h.prompt_id, h.pending_model, h.pending_effort, h.inherited_switch, h.succeeded_switch, h.after_prompt_switch, h.inherited_applying, h.turn_switch_err, h.since) = (None, None, None, None, (None, None), (None, None), None, false, None, now_ms());
            let should_close = std::mem::take(&mut h.close_after_turn);
            let close = if should_close { release::claim_close(&mut st, key) } else { None };
            (close, Some(account), rollback_mark, returned_any)
        } else {
            (None, None, None, false)
        }
    };
    if rollback_mark.is_some() || returned_any {
        let _ = super::remember::try_note_queue_and_turn_locked(&sync, key, rollback_mark);
    }
    drop(sync);
    super::handover::clear_active_idle_dispatch_for_turn(key, turn);
    notify(Change::Board);
    if let Some((ag, id)) = deferred_close {
        if let Err(ce) = release::finish_close(&ag, key, &id) {
            eprintln!("codealong: couldn't close {key} after failed queue commit: {ce:#}");
        }
    } else if let Some(account) = account {
        super::retire_if_stale(&account);
    }
}

#[cfg(test)]
static BEFORE_REPARK_BLOCKED_HOOK: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, Box<dyn FnOnce() + Send>>>> =
    std::sync::OnceLock::new();

#[cfg(test)]
pub(super) fn set_before_repark_blocked_hook(key: String, hook: Option<Box<dyn FnOnce() + Send>>) {
    let mut map = BEFORE_REPARK_BLOCKED_HOOK
        .get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    match hook {
        Some(f) => {
            map.insert(key, f);
        }
        None => {
            map.remove(&key);
        }
    }
}

/// Single transition for disposing of an unwritten `starting_prompt` shared across Stop
/// (`cancel_begin`), adapter detach (`let_go_session_with_turn`), handover pickup abort
/// (`abort_pickup_for_handover`), and blocked-write repark (`repark_blocked_starting`).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum UnwrittenDisposition {
    /// Stop / suppress-detach: return user drafts from `starting_prompt`, `priority_next`, and `queue`.
    ReturnAll,
    /// Preserve-detach / handover pickup abort: restore non-superseded constituents of
    /// `starting_prompt` back to the head of `priority_next`/`queue` and rebind
    /// `after_prompt_switch` / `inherited_switch` without touching turn phase or `IDLE_DISPATCH`.
    RestoreOnly,
    /// Blocker-repark: `RestoreOnly` plus clearing turn/phase to `Idle` and parking
    /// `DispatchPhase::Waiting` (returning `should_wake_idle`).
    Repark,
}

/// Disposes of an unwritten prompt under `state()` according to `disposition`.
/// Returns `(queue_changed, should_wake_idle)` (`should_wake_idle` is meaningful for `Repark`).
pub(super) fn dispose_unwritten_prompt_locked(key: &str, h: &mut Hosted, disposition: UnwrittenDisposition) -> (bool, bool) {
    match disposition {
        UnwrittenDisposition::ReturnAll => (return_all(h, Ended::Stopped).0, false),
        UnwrittenDisposition::RestoreOnly => (restore_unwritten_prompt_locked(h), false),
        UnwrittenDisposition::Repark => repark_starting_locked(key, h),
    }
}

/// Restores a held `starting_prompt` back to the head of `priority_next` or `queue` (preserving
/// each constituent item's original ID, priority, and before-prompt vs after-prompt switch
/// bindings + selection order without discarding sibling batch items when one review in a batch
/// was superseded). Does not mutate turn phase or `IDLE_DISPATCH`.
fn restore_unwritten_prompt_locked(h: &mut Hosted) -> bool {
    let had_sp = h.starting_prompt.is_some();
    let mut reparked_id = None;
    let mut superseded_by_newer = false;
    if let Some(sp) = h.starting_prompt.take() {
        let items = if sp.parts.is_empty() { vec![sp.msg] } else { sp.parts };
        let mut kept = Vec::with_capacity(items.len());
        for item in items {
            let newer_exists = supersede_key(&item).is_some_and(|t| {
                h.priority_next.iter().any(|m| supersede_key(m).as_deref() == Some(t.as_str()))
                    || h.queue.iter().any(|m| supersede_key(m).as_deref() == Some(t.as_str()))
            });
            if newer_exists {
                superseded_by_newer = true;
            } else {
                kept.push(item);
            }
        }
        if !kept.is_empty() {
            reparked_id = kept.last().map(|m| m.id.clone());
            let target = if sp.priority { &mut h.priority_next } else { &mut h.queue };
            for item in kept.into_iter().rev() {
                target.insert(0, item);
            }
        }
        for d in sp.deferred_returned {
            if !h.returned.iter().any(|e| e.id == d.id) {
                h.returned.push(d);
            }
        }
    }
    if let Some(pid) = reparked_id {
        // Switches selected while `sp` was starting (or promoted by `commit_prompt_started` before
        // write rejection) belong AFTER `sp`, while `inherited_switch` belongs BEFORE `sp`.
        let after_m = h.pending_model.take().map(|sw| super::options::BoundSwitch::from_ordered(pid.clone(), sw));
        let after_e = h.pending_effort.take().map(|sw| super::options::BoundSwitch::from_ordered(pid, sw));
        if after_m.is_some() || after_e.is_some() {
            let mut after = h.after_prompt_switch.take().unwrap_or_default();
            if let Some(m) = after_m {
                after.model_bound = Some(m);
            }
            if let Some(e) = after_e {
                after.effort_bound = Some(e);
            }
            h.after_prompt_switch = (!after.is_empty()).then_some(after);
        }
    }
    if h.pending_model.is_none() {
        h.pending_model = h.inherited_switch.0.take();
    }
    if h.pending_effort.is_none() {
        h.pending_effort = h.inherited_switch.1.take();
    }
    if superseded_by_newer {
        super::options::reconcile_after_prompt_switch(h);
    }
    (h.inherited_switch, h.inherited_applying) = ((None, None), false);
    h.queue_gen = h.queue_gen.wrapping_add(1);
    had_sp || !h.queue.is_empty() || !h.priority_next.is_empty()
}

/// Restores an unwritten held `starting_prompt` and transitions the session to
/// `DispatchPhase::Waiting` when an out-of-turn blocker prevented writing `session/prompt`.
/// Returns `(queue_changed, should_wake)` where `should_wake` is true if the blocker already cleared.
fn repark_starting_locked(key: &str, h: &mut Hosted) -> (bool, bool) {
    let changed = restore_unwritten_prompt_locked(h);
    h.set_phase(super::Phase::Idle);
    (h.turn, h.prompt_id) = (None, None);
    super::handover::park_waiting_idle_dispatch_locked(key, h, None);
    (changed, !h.autonomous_busy && h.permissions.is_empty())
}

/// Reparks a held `starting_prompt` when `Claim::try_send(true)` atomically declined the write
/// into `Claim::PARKED` because an out-of-turn blocker was set before `session/prompt` was
/// written. Claims `PARKED -> STOPPED` atomically under `state()` so Stop or detach arriving in
/// the pre-lock window wins cleanly without repark resurrecting the prompt.
pub(super) fn repark_blocked_starting(key: &str, turn: &Claim, began: Option<i64>) -> bool {
    if !turn.is_parked() {
        return false;
    }
    #[cfg(test)]
    if let Some(f) = BEFORE_REPARK_BLOCKED_HOOK
        .get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(key)
    {
        f();
    }
    let sync = lock_turn_sync();
    let (reparked, should_wake) = {
        let mut st = state();
        match st
            .sessions
            .get_mut(key)
            .filter(|h| h.turn.as_ref().is_some_and(|t| t.is(turn)) && h.starting_prompt.as_ref().is_some_and(|sp| sp.held) && turn.take_parked())
        {
            Some(h) => (true, dispose_unwritten_prompt_locked(key, h, UnwrittenDisposition::Repark).1),
            None => (false, false),
        }
    };
    if reparked {
        super::remember::note_queue_and_turn_locked(&sync, key, began.map(|b| (b, TurnMark::Done)));
        drop(sync);
        notify(Change::Board);
        if should_wake {
            super::handover::schedule_idle_recheck(key.to_string());
        }
    }
    reparked
}

/// Atomically commits both the `starting_prompt` queue transition (moving it out of persisted
/// FIFO `queue` into rollback-safe transient `returned`) and `TurnMark::Active` in one checked
/// `store::change` before `start_request_if("session/prompt")` writes to the pipe. Returns
/// `Ok(None)` if a held prompt was reparked behind a newly opened permission/autonomous turn,
/// `Ok(Some(is_held))` when ready to write `session/prompt`, or `Err` on persistence failure.
pub(super) fn mark_starting_in_flight(
    key: &str,
    turn: &Claim,
    began: Option<i64>,
    direct: Option<(&str, Option<QueueAuthor>)>,
) -> Result<Option<bool>> {
    let sync = lock_turn_sync();
    let (write, must_succeed, held_opt, reparked, should_wake) = {
        let mut st = state();
        if super::handover::is_idle_dispatch_carried(key) {
            bail!("Codealong is updating its server.");
        }
        let Some(h) = st.sessions.get_mut(key).filter(|h| h.turn.as_ref().is_some_and(|t| t.is(turn))) else {
            return Ok(None);
        };
        let is_held = h.starting_prompt.as_ref().is_some_and(|sp| sp.held && sp.claim.as_ref().is_none_or(|c| c.is(turn)));
        if is_held && (h.autonomous_busy || !h.permissions.is_empty()) {
            let wake = repark_starting_locked(key, h).1;
            (None, false, None, true, wake)
        } else {
            let marked = if let Some(sp) = h.starting_prompt.as_mut().filter(|sp| sp.claim.as_ref().is_none_or(|c| c.is(turn))) {
                sp.in_flight = true;
                true
            } else {
                false
            };
            let recovering = h.recovering_cut.is_some();
            let must = marked || recovering || !h.priority_next.is_empty() || !h.queue.is_empty();
            h.sync_prompt_blocked();
            (queue_write_for(key, h, None, None), must, Some(is_held), false, false)
        }
    };
    if reparked {
        super::remember::note_queue_and_turn_locked(&sync, key, began.map(|b| (b, TurnMark::Done)));
        drop(sync);
        notify(Change::Board);
        if should_wake {
            super::handover::schedule_idle_recheck(key.to_string());
        }
        return Ok(None);
    }
    if let Err(e) = commit_turn_start(&sync, key, write.as_ref(), began) {
        if must_succeed {
            rollback_failed_turn_start(sync, key, turn, began, direct, &e);
            return Err(e);
        }
    } else {
        super::set(key, |h| {
            if write.is_some() {
                h.unflushed_pause = None;
            }
            if h.turn.as_ref().is_some_and(|t| t.is(turn)) {
                super::options::commit_prompt_started(h);
            }
        });
    }
    super::handover::clear_active_idle_dispatch_for_turn(key, turn);
    Ok(held_opt)
}

/// Handles a proven zero-byte `session/prompt` write failure (`wrote_any == false`) for a
/// `carry_on` recovery turn: restores the original cut identity (`orig_cut`, never advancing to
/// `began`) in memory and on disk, clears the claim, signals `carry_on_aborted` for reconnect
/// retry, returns waiting user prompts, and runs any deferred `close_after_turn`. Returns `true`
/// if handled (so `run_turn_loop` exits without clearing the cut via `TurnMark::Done`), or
/// `false` for non-recovery turns.
pub(super) fn resolve_starting_failed_zero_byte_recovery(key: &str, turn: &Claim, began: Option<i64>, err: &anyhow::Error) -> bool {
    let sync = lock_turn_sync();
    let handled = {
        let mut st = state();
        if let Some(h) = st.sessions.get_mut(key).filter(|h| h.turn.as_ref().is_some_and(|t| t.is(turn)) && h.recovering_cut.is_some()) {
            let orig_cut = h.recovering_cut.take().unwrap();
            let account = h.account.clone();
            h.cut_off = Some(orig_cut);
            h.cut_off_shown = None;
            h.claimed_cut = None;
            h.claimed_cut_turn = None;
            h.carry_on_aborted = true;
            h.error = Some(format!("{err:#}"));
            let _ = return_on_error(h);
            (h.running, h.turn, h.prompt_id, h.pending_model, h.pending_effort, h.since) = (false, None, None, None, None, now_ms());
            let should_close = std::mem::take(&mut h.close_after_turn);
            let close = if should_close { release::claim_close(&mut st, key) } else { None };
            Some((orig_cut, close, account))
        } else {
            None
        }
    };
    let Some((orig_cut, deferred_close, account)) = handled else {
        return false;
    };
    let expected = began.unwrap_or(orig_cut);
    super::remember::note_queue_and_turn_locked(&sync, key, Some((expected, TurnMark::RestoreActive { expected, restore: orig_cut })));
    drop(sync);
    notify(Change::Board);
    if let Some((ag, id)) = deferred_close {
        if let Err(ce) = release::finish_close(&ag, key, &id) {
            eprintln!("codealong: couldn't close {key} after zero-byte prompt write failure: {ce:#}");
        }
    } else {
        super::retire_if_stale(&account);
    }
    true
}

/// Commits the successful `session/prompt` pipe write: records `prompt_id` when `turn` is still
/// current, clears `starting_prompt` owned by `turn`, releases any `deferred_returned` prompts
/// into `Hosted::returned`, removes `in_flight` from `hosted.json`, and emits `Change::UserSent`
/// when a queued bot user prompt (`sp.held && sp.msg.bot_voice`) was dispatched.
pub(super) fn resolve_starting_sent(key: &str, turn: &Claim, req_id: u64, sent_at: i64) {
    let sync = lock_turn_sync();
    let (still_owned, cleared, released_deferred, sent_held) = {
        let mut st = state();
        st.sessions.get_mut(key).map_or((false, false, false, None), |h| {
            let still_owned = h.turn.as_ref().is_some_and(|t| t.is(turn));
            if still_owned {
                h.prompt_id = Some(req_id);
                h.recovering_cut = None;
            }
            if h.starting_prompt.as_ref().is_some_and(|sp| sp.claim.as_ref().is_none_or(|c| c.is(turn))) {
                let Some(mut sp) = h.starting_prompt.take() else {
                    return (still_owned, false, false, None);
                };
                let had_deferred = !sp.deferred_returned.is_empty();
                h.returned.append(&mut sp.deferred_returned);
                let sent_held = sp.held.then_some(sp.msg);
                (still_owned, true, had_deferred, sent_held)
            } else {
                (still_owned, false, false, None)
            }
        })
    };
    if cleared && super::remember::try_note_queue_locked(&sync, key).is_err() && !still_owned {
        note_queue_locked(&sync, key);
    }
    drop(sync);
    if let Some(msg) = sent_held {
        notify_user_sent(key, &msg, sent_at);
    }
    if released_deferred {
        notify(Change::Board);
    }
}

/// Recovers a `starting_prompt` owned by `turn` when writing `session/prompt` to the pipe failed,
/// pushing it into `Hosted::returned` ahead of any `deferred_returned` prompts drained by an
/// intervening Stop/exit so FIFO order is preserved even for equal millisecond timestamps or
/// intervening window acknowledgements.
pub(super) fn resolve_starting_failed(key: &str, turn: &Claim) {
    let sync = lock_turn_sync();
    let changed = {
        let mut st = state();
        st.sessions.get_mut(key).is_some_and(|h| {
            if h.turn.as_ref().is_some_and(|t| t.is(turn)) {
                h.recovering_cut = None;
            }
            if !h.starting_prompt.as_ref().is_some_and(|sp| sp.claim.as_ref().is_none_or(|c| c.is(turn))) {
                return false;
            }
            let Some(mut sp) = h.starting_prompt.take() else { return false };
            if is_user(&sp.msg) {
                h.returned.push(sp.msg.into_wire());
            } else {
                unread::note(h, [&sp.msg], Ended::Failed);
            }
            h.returned.append(&mut sp.deferred_returned);
            true
        })
    };
    if changed {
        note_queue_locked(&sync, key);
        drop(sync);
        notify(Change::Board);
    }
}

/// Formats a batch part's `line` so older v0.41.0 peers (which ignore `Part::pr` and
/// `Part::schedule` and render `Part::line` directly) still display the schedule name or PR number,
/// while newer readers strip the leading label (`strip_schedule_lead` / `strip_pr_lead`) next to
/// the structured link.
fn compat_batch_line(pr: Option<&crate::glance::Pr>, schedule: Option<&crate::glance::Named>, line: &str, all_prs: &[&crate::glance::Pr]) -> String {
    if let Some(s) = schedule {
        let tail = codealong_peer::glance::strip_schedule_lead(line, &s.title);
        return if tail.is_empty() { s.title.clone() } else { crate::glance::cut(&format!("{} · {tail}", s.title)) };
    }
    if let Some(pr) = pr {
        let label = codealong_peer::glance::pr_label(pr, all_prs);
        let tail = codealong_peer::glance::strip_pr_lead(line, &label);
        return if tail.is_empty() { label } else { crate::glance::cut(&format!("{label} {tail}")) };
    }
    crate::glance::cut(line)
}

/// What a coalesced batch (`format_batch`) comes to on its card in the conversation (glance.rs).
/// Preserves structured helper session links (`Part::session`), schedule links (`Part::schedule`),
/// and PR links (`Part::pr`), while keeping `Part::line` readable for v0.41.0 peers.
pub fn glance(text: &str) -> Option<crate::glance::Glance> {
    let items = parse_batch_items(text)?;
    let n = items.len();
    let parsed: Vec<crate::glance::Glance> = items.iter().map(|body| super::slot::above().glance(body)).collect();
    let first_about = parsed[0].about;
    let about = if parsed.iter().all(|g| g.about == first_about) { first_about } else { crate::glance::About::Other };
    let all_prs: Vec<crate::glance::Pr> = parsed.iter().flat_map(|g| g.pr.iter().chain(g.parts.iter().filter_map(|p| p.pr.as_ref()))).cloned().collect();
    let pr_refs: Vec<&crate::glance::Pr> = all_prs.iter().collect();
    if about == crate::glance::About::Review && parsed.iter().all(|g| g.pr.is_some()) {
        let parts = parsed
            .into_iter()
            .filter_map(|g| {
                let pr = g.pr?;
                let label = codealong_peer::glance::pr_label(&pr, &pr_refs);
                Some(crate::glance::Part { pr: Some(pr), line: format!("Review {label}"), ..crate::glance::Part::default() })
            })
            .collect();
        return Some(crate::glance::Glance { about, parts, ..crate::glance::Glance::default() });
    }
    let mut parts: Vec<crate::glance::Part> = Vec::with_capacity(n);
    for g in parsed {
        if g.parts.is_empty() {
            let line = compat_batch_line(g.pr.as_ref(), g.schedule.as_ref(), "", &pr_refs);
            parts.push(crate::glance::Part { schedule: g.schedule, pr: g.pr, line, ..crate::glance::Part::default() });
        } else if g.parts.iter().any(|p| p.session.is_some() || p.schedule.is_some() || p.pr.is_some()) {
            let mut pr = g.pr;
            let mut schedule = g.schedule;
            for mut p in g.parts {
                if p.pr.is_none() {
                    p.pr = pr.take();
                }
                if p.schedule.is_none() {
                    p.schedule = schedule.take();
                }
                p.line = compat_batch_line(p.pr.as_ref(), p.schedule.as_ref(), &p.line, &pr_refs);
                parts.push(p);
            }
        } else {
            let raw = g.parts.iter().map(|p| p.line.as_str()).collect::<Vec<_>>().join(" · ");
            let line = compat_batch_line(g.pr.as_ref(), g.schedule.as_ref(), &raw, &pr_refs);
            parts.push(crate::glance::Part { schedule: g.schedule, pr: g.pr, line, ..crate::glance::Part::default() });
        }
    }
    Some(crate::glance::Glance { about, parts, ..crate::glance::Glance::default() })
}

/// Whether `text` is a prompt the user wrote, rather than a bylined message from Codealong itself
/// or another agent session: only user prompts are put back into the session's reply box.
pub(super) fn is_user_prompt(text: &str) -> bool {
    crate::send::from_codealong(text).is_none() && crate::send::from_an_agent(text).is_none()
}

/// Moves any user-authored prompts from `queue` into `returned`. Returns `(had_any, returned_any)`.
/// Moves user-authored entries from `queue` into `returned`, deduplicating by ID and merging
/// around overlapping IDs so `queue`'s relative order is preserved (e.g. `returned = [B]` merged
/// with `queue = [A, B]` yields `[A, B]`, not `[B, A]`).
pub(super) fn return_from(returned: &mut Vec<QueuedMessage>, queue: Vec<HeldPrompt>) -> (bool, bool) {
    let had_any = !queue.is_empty();
    let mut returned_any = false;
    let user_entries: Vec<QueuedMessage> = queue.into_iter().filter(is_user).map(HeldPrompt::into_wire).collect();
    if user_entries.is_empty() {
        return (had_any, false);
    }
    let mut min_pos = 0;
    for (i, entry) in user_entries.iter().enumerate() {
        if let Some(pos) = returned.iter().position(|m| m.id == entry.id) {
            min_pos = min_pos.max(pos + 1);
            continue;
        }
        let anchor = user_entries[i + 1..]
            .iter()
            .filter_map(|later| returned[min_pos..].iter().position(|m| m.id == later.id).map(|off| min_pos + off))
            .min();
        let insert_at = anchor.unwrap_or(returned.len());
        returned.insert(insert_at, entry.clone());
        min_pos = insert_at + 1;
        returned_any = true;
    }
    (had_any, returned_any)
}

/// Restores `msg` into `queue` at its original relative position using the surviving IDs that sat
/// before (`before_ids`) and after (`after_ids`) it when claimed, clamped to preserve the
/// user-before-automated queue invariant:
/// - If a newer message about the same thing (`supersede_key`) is already in `queue`, drops the
///   stale `msg` so the newer one stands instead of dispatching both.
/// - Places `msg` ahead of the first surviving entry in `after_ids` (if any), else immediately
///   after the last surviving entry in `before_ids` (if any), else at the start of its tier (`lo`)
///   so entries enqueued while `msg` was in flight stay behind `msg` in FIFO order.
pub(super) fn restore_relative(queue: &mut Vec<HeldPrompt>, msg: HeldPrompt, before_ids: &[String], after_ids: &[String]) {
    if let Some(topic) = supersede_key(&msg) {
        if queue.iter().any(|m| supersede_key(m).as_deref() == Some(topic.as_str())) {
            return;
        }
    }
    let user = is_user(&msg);
    let (lo, hi) = if user {
        (0, queue.iter().position(|m| !is_user(m)).unwrap_or(queue.len()))
    } else {
        (queue.iter().position(|m| !is_user(m)).unwrap_or(queue.len()), queue.len())
    };
    let pos = queue[lo..hi]
        .iter()
        .position(|m| after_ids.iter().any(|id| id == &m.id))
        .map(|rel| lo + rel)
        .or_else(|| {
            queue[lo..hi]
                .iter()
                .rposition(|m| before_ids.iter().any(|id| id == &m.id))
                .map(|rel| lo + rel + 1)
        })
        .unwrap_or(lo);
    queue.insert(pos, msg);
}

/// Drains `h.starting_prompt` (if any unwritten prompt was claimed for a turn), `h.priority_next`,
/// and `h.queue`, moving user-authored prompts into `h.returned` in exact FIFO order so windows
/// put them back in the reply box instead of discarding them. While `h.steering` (or post-handoff
/// `h.steer_recovery` awaiting a replacement `session/prompt` result) is still unresolved, later
/// user prompts wait in `deferred_returned` so Stop cannot expose them ahead of the steered prompt.
/// Other agents' messages are noted for their senders to be told the turn `ended` so
/// (`unread::note`). Returns `(had_any, returned_any)`.
pub(super) fn return_all(h: &mut Hosted, ended: Ended) -> (bool, bool) {
    if h.starting_prompt.is_some() || !h.priority_next.is_empty() || !h.queue.is_empty() {
        h.queue_gen = h.queue_gen.wrapping_add(1);
    }
    let mut had_any = false;
    let mut returned_any = false;
    let starting = h.starting_prompt.take();
    let mut drained = std::mem::take(&mut h.priority_next);
    drained.append(&mut h.queue);
    unread::note(h, starting.iter().map(|sp| &sp.msg).chain(&drained), ended);
    let mut rec_guard = if h.steering.is_none() {
        h.steer_recovery.as_ref().and_then(|(_, rec)| {
            let g = rec.lock().unwrap_or_else(|e| e.into_inner());
            (g.queued.is_some() || g.direct.as_ref().is_some_and(is_user)).then_some(g)
        })
    } else {
        None
    };
    let target = if let Some(sc) = h.steering.as_mut() {
        &mut sc.deferred_returned
    } else if let Some(rec) = rec_guard.as_mut() {
        &mut rec.deferred_returned
    } else {
        &mut h.returned
    };
    if let Some(mut sp) = starting {
        had_any = true;
        if is_user(&sp.msg) {
            target.push(sp.msg.into_wire());
            returned_any = true;
        }
        if !sp.deferred_returned.is_empty() {
            target.append(&mut sp.deferred_returned);
            returned_any = true;
        }
    }
    let (q_had, q_ret) = return_from(target, drained);
    (had_any || q_had, returned_any || q_ret)
}

/// Drains `h.priority_next` and `h.queue`, leaving any `h.starting_prompt` whose `Claim::send()`
/// already ran for `run_turn_loop` to resolve from the pipe write result. While a claim-owned
/// `starting_prompt`, in-flight `steering`, or post-handoff `steer_recovery` is still unresolved,
/// drained user prompts wait in `deferred_returned` so windows cannot expose or acknowledge them
/// ahead of the earlier prompt. Other agents' messages are noted as the turn `ended`: a Stop's, or
/// its agent's stopping under it (handover/recovered.rs `let_go_session_with_turn`).
pub(super) fn return_waiting(h: &mut Hosted, ended: Ended) -> (bool, bool) {
    let mut drained = std::mem::take(&mut h.priority_next);
    drained.append(&mut h.queue);
    if !drained.is_empty() {
        h.queue_gen = h.queue_gen.wrapping_add(1);
    }
    unread::note(h, &drained, ended);
    if let Some(sc) = h.steering.as_mut() {
        return_from(&mut sc.deferred_returned, drained)
    } else if let Some((_, rec)) = h.steer_recovery.as_ref() {
        let mut r = rec.lock().unwrap_or_else(|e| e.into_inner());
        if r.queued.is_some() || r.direct.as_ref().is_some_and(is_user) {
            return return_from(&mut r.deferred_returned, drained);
        }
        drop(r);
        if let Some(sp) = h.starting_prompt.as_mut().filter(|sp| sp.claim.is_some()) {
            return_from(&mut sp.deferred_returned, drained)
        } else {
            return_from(&mut h.returned, drained)
        }
    } else if let Some(sp) = h.starting_prompt.as_mut().filter(|sp| sp.claim.is_some()) {
        return_from(&mut sp.deferred_returned, drained)
    } else {
        return_from(&mut h.returned, drained)
    }
}

/// Drains any unwritten `starting_prompt`, `priority_next`, and `h.queue` on a failed turn (`Err`,
/// `refusal`, or `max_tokens`), moving user-authored prompts into `h.returned` and appending a note
/// to `h.error`. Returns whether the queue changed. A turn stopped (`cancelled`) has no error.
pub(super) fn return_on_error(h: &mut Hosted) -> bool {
    if h.starting_prompt.is_none() && h.priority_next.is_empty() && h.queue.is_empty() {
        return false;
    }
    let (_, returned) = return_all(h, if h.error.is_some() { Ended::Failed } else { Ended::Stopped });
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
        .map(|m| QueuedMessage::new(m.id.clone(), m.at, crate::attachments::shorten(&m.text)))
        .collect()
}

/// Projects `h.queue` and `h.returned` onto `s` for the board, and whether the last turn ended
/// as nothing that waited is sent after (`Session::ended_short`): stopped (`Hosted::not_cut_off`,
/// a Stop's mark until the next turn begins) or on an error (`Hosted::error`).
pub(super) fn overlay(h: &Hosted, s: &mut Session) {
    s.queued = h.queue.iter().map(|m| QueuedMessage::new(m.id.clone(), m.at, crate::attachments::shorten(&m.text))).collect();
    s.queued_at = h.queue.iter().map(|m| m.at).max();
    s.returned_queued = shown(&h.returned);
    s.ended_short = !h.running && (h.not_cut_off.is_some() || h.error.is_some());
}

/// Validates and prepares removal of `id` from `h.queue` under `st`, refusing while a server
/// hand-over is under way and returning the tentative `next_queue` without mutating `h.queue`
/// until `hosted.json` persistence succeeds.
pub(super) fn unqueue_begin(st: &State, key: &str, id: &str, handing_over: bool) -> Result<Option<QueueWrite>> {
    if handing_over {
        bail!("Codealong is updating its server.");
    }
    let h = st.sessions.get(key).ok_or_else(|| anyhow!("Codealong doesn't run that session."))?;
    let Some(pos) = h.queue.iter().position(|m| m.id == id) else {
        bail!("Codealong doesn't hold that message any more: its turn has already started.");
    };
    let mut next_queue = h.queue.clone();
    next_queue.remove(pos);
    Ok(queue_write_for(key, h, Some(&next_queue), None))
}

/// Takes a queued prompt out of `Hosted::queue` by `id` so it never runs. Serializes with turn
/// completion under `TURN_SYNC` and writes `hosted.json` before mutating `h.queue`, so a write
/// failure never lets the turn finish against a temporarily empty queue.
pub fn unqueue(key: &str, id: &str) -> Result<Unqueued> {
    let sync = lock_turn_sync();
    let write = {
        let st = state();
        unqueue_begin(&st, key, id, HANDING_OVER.load(Ordering::SeqCst))?
    };
    write_queue_opt(&sync, key, write.as_ref())?;
    let removed = {
        let mut st = state();
        if HANDING_OVER.load(Ordering::SeqCst) {
            drop(st);
            note_queue_locked(&sync, key);
            bail!("Codealong is updating its server.");
        }
        let Some(h) = st.sessions.get_mut(key) else {
            drop(st);
            note_queue_locked(&sync, key);
            bail!("Codealong doesn't run that session.");
        };
        if let Some(pos) = h.queue.iter().position(|m| m.id == id) {
            h.queue.remove(pos);
            super::options::reconcile_after_prompt_switch(h);
            h.queue_gen = h.queue_gen.wrapping_add(1);
            super::handover::clear_idle_if_empty_locked(key, h);
            true
        } else {
            false
        }
    };
    if !removed {
        note_queue_locked(&sync, key);
        bail!("Codealong doesn't hold that message any more: its turn has already started.");
    }
    drop(sync);
    notify(Change::Board);
    Ok(Unqueued { message: "Took it out of what Codealong holds: it won't be sent.".into(), requeued: Vec::new() })
}

fn is_stale_review_entry(entry: &HeldPrompt, stale: &HashSet<(String, String)>) -> bool {
    review_pr_head(entry).is_some_and(|r| stale.contains(&r))
}

fn push_unique_review_ref(entry: &HeldPrompt, out: &mut Vec<(String, String)>) {
    if let Some(r) = review_pr_head(entry) {
        if !out.contains(&r) {
            out.push(r);
        }
    }
}

fn steering_has_stale_review(h: &Hosted, stale: &HashSet<(String, String)>) -> (bool, bool) {
    let steer_stale = h.steering.as_ref().is_some_and(|sc| !sc.superseded && is_stale_review_entry(&sc.msg, stale));
    let mut rec_stale = false;
    if let Some((_, rec)) = &h.steer_recovery {
        super::steer::visit_recovery_chain(rec, |r| {
            if !r.superseded
                && (r.queued.as_ref().is_some_and(|(m, _, _)| is_stale_review_entry(m, stale))
                    || r.direct.as_ref().is_some_and(|m| is_stale_review_entry(m, stale)))
            {
                rec_stale = true;
            }
        });
    }
    (steer_stale, rec_stale)
}

fn session_has_stale_review(h: &Hosted, stale: &HashSet<(String, String)>) -> bool {
    if h.queue.iter().any(|m| is_stale_review_entry(m, stale)) || h.priority_next.iter().any(|m| is_stale_review_entry(m, stale)) {
        return true;
    }
    let (steer_stale, rec_stale) = steering_has_stale_review(h, stale);
    steer_stale || rec_stale
}

fn mark_stale_steering(h: &mut Hosted, stale: &HashSet<(String, String)>) -> usize {
    let mut marked = 0usize;
    if let Some(sc) = h.steering.as_mut() {
        if !sc.superseded && is_stale_review_entry(&sc.msg, stale) {
            sc.superseded = true;
            marked += 1;
        }
    }
    if let Some((_, rec)) = &h.steer_recovery {
        super::steer::visit_recovery_chain(rec, |r| {
            if !r.superseded
                && (r.queued.as_ref().is_some_and(|(m, _, _)| is_stale_review_entry(m, stale))
                    || r.direct.as_ref().is_some_and(|m| is_stale_review_entry(m, stale)))
            {
                r.superseded = true;
                marked += 1;
            }
        });
    }
    marked
}

/// Lists distinct `(pr_url, short_head)` pairs for own-PR reviews currently waiting in any hosted
/// ACP session's queue, `priority_next`, or unsuperseded in-flight steering claim.
pub fn queued_review_refs() -> Vec<(String, String)> {
    let st = state();
    let mut out = Vec::new();
    for h in st.sessions.values() {
        for m in h.queue.iter().chain(&h.priority_next) {
            push_unique_review_ref(m, &mut out);
        }
        if let Some(sc) = h.steering.as_ref().filter(|sc| !sc.superseded) {
            push_unique_review_ref(&sc.msg, &mut out);
        }
        if let Some((_, rec)) = &h.steer_recovery {
            super::steer::visit_recovery_chain(rec, |r| {
                if !r.superseded {
                    if let Some((m, _, _)) = &r.queued {
                        push_unique_review_ref(m, &mut out);
                    }
                    if let Some(m) = &r.direct {
                        push_unique_review_ref(m, &mut out);
                    }
                }
            });
        }
    }
    out
}

fn drop_stale_reviews_for_session(key: &str, stale: &HashSet<(String, String)>) -> Option<(usize, Option<String>)> {
    let sync = lock_turn_sync();
    let (next_queue, next_priority, omit_steering, write) = {
        let st = state();
        if HANDING_OVER.load(Ordering::SeqCst) {
            return None;
        }
        let h = st.sessions.get(key)?;
        if super::handover::is_handing_over_account(&h.account) {
            return None;
        }
        let next_queue: Vec<HeldPrompt> = h.queue.iter().filter(|m| !is_stale_review_entry(m, stale)).cloned().collect();
        let next_priority: Vec<HeldPrompt> = h.priority_next.iter().filter(|m| !is_stale_review_entry(m, stale)).cloned().collect();
        let q_changed = next_queue.len() != h.queue.len();
        let p_changed = next_priority.len() != h.priority_next.len();
        let (omit_steering, rec_stale) = steering_has_stale_review(h, stale);
        if !q_changed && !p_changed && !omit_steering && !rec_stale {
            return None;
        }
        let write = queue_write_for_opts(key, h, q_changed.then_some(&next_queue), p_changed.then_some(&next_priority), None, omit_steering);
        (next_queue, next_priority, omit_steering, write)
    };
    if write_queue_opt(&sync, key, write.as_ref()).is_err() {
        return None;
    }
    let (dropped, retire_account, needs_resync) = {
        let mut st = state();
        let hand_over = HANDING_OVER.load(Ordering::SeqCst);
        let Some(h) = st.sessions.get_mut(key) else {
            drop(st);
            note_queue_locked(&sync, key);
            return None;
        };
        if hand_over || super::handover::is_handing_over_account(&h.account) {
            drop(st);
            note_queue_locked(&sync, key);
            return None;
        }
        let q_before = h.queue.len();
        let p_before = h.priority_next.len();
        h.queue.retain(|m| !is_stale_review_entry(m, stale));
        h.priority_next.retain(|m| !is_stale_review_entry(m, stale));
        let q_dropped = q_before - h.queue.len();
        let p_dropped = p_before - h.priority_next.len();
        let s_marked = mark_stale_steering(h, stale);
        let total = q_dropped + p_dropped + s_marked;
        let drifted = h.queue != next_queue || h.priority_next != next_priority || (omit_steering && s_marked == 0);
        if total == 0 {
            (0, None, drifted)
        } else {
            if q_dropped > 0 || p_dropped > 0 {
                h.queue_gen = h.queue_gen.wrapping_add(1);
            }
            super::options::reconcile_after_prompt_switch(h);
            super::handover::clear_idle_if_empty_locked(key, h);
            let retire = (!h.running && !super::handover::has_idle_work(h)).then(|| h.account.clone());
            (total, retire, drifted)
        }
    };
    if needs_resync {
        note_queue_locked(&sync, key);
    }
    drop(sync);
    (dropped > 0).then_some((dropped, retire_account))
}

/// Removes queued own-PR reviews matching `stale` (`(pr_url, short_head)`) across hosted ACP
/// sessions before they run as wasted turns, persisting `hosted.json` under `TURN_SYNC` before
/// mutating live state. Returns the number of queued/steering review entries dropped or marked
/// superseded.
pub fn drop_stale_reviews(stale: &HashSet<(String, String)>) -> usize {
    if stale.is_empty() {
        return 0;
    }
    let keys: Vec<String> = {
        let st = state();
        st.sessions.iter().filter(|(_, h)| session_has_stale_review(h, stale)).map(|(k, _)| k.clone()).collect()
    };
    if keys.is_empty() {
        return 0;
    }
    let mut dropped = 0usize;
    let mut retire_accounts: HashSet<String> = HashSet::new();
    for key in keys {
        if let Some((n, acct)) = drop_stale_reviews_for_session(&key, stale) {
            dropped += n;
            if let Some(a) = acct {
                retire_accounts.insert(a);
            }
        }
    }
    if dropped > 0 {
        notify(Change::Board);
        for account in retire_accounts {
            super::retire_if_stale(&account);
        }
    }
    dropped
}

/// Drops returned queued prompt `ids` that a window has durably saved to its reply box draft.
/// Persists to `hosted.json` under `TURN_SYNC` before mutating `h.returned` so a write failure
/// leaves live state intact.
pub fn ack_returned(key: &str, ids: &[String]) -> Result<()> {
    if ids.is_empty() {
        return Ok(());
    }
    let sync = lock_turn_sync();
    let (next_returned, write) = {
        let st = state();
        if HANDING_OVER.load(Ordering::SeqCst) {
            bail!("Codealong is updating its server.");
        }
        let Some(h) = st.sessions.get(key) else { return Ok(()) };
        let next: Vec<QueuedMessage> = h.returned.iter().filter(|m| !ids.iter().any(|id| id == &m.id)).cloned().collect();
        if next.len() == h.returned.len() {
            return Ok(());
        }
        let w = queue_write_for(key, h, None, Some(&next));
        (next, w)
    };
    write_queue_opt(&sync, key, write.as_ref())?;
    let needs_resync = {
        let mut st = state();
        if HANDING_OVER.load(Ordering::SeqCst) {
            drop(st);
            note_queue_locked(&sync, key);
            bail!("Codealong is updating its server.");
        }
        let Some(h) = st.sessions.get_mut(key) else {
            drop(st);
            note_queue_locked(&sync, key);
            return Ok(());
        };
        h.returned.retain(|m| !ids.iter().any(|id| id == &m.id));
        h.returned != next_returned
    };
    if needs_resync {
        note_queue_locked(&sync, key);
    }
    drop(sync);
    notify(Change::Board);
    Ok(())
}

/// Flushes queued model/effort switches and prompts for an idle session through the single
/// canonical `handover::dispatch_idle_session` gate (checking live readiness, adapter identity,
/// teardown, cleanup, and init atomically under `TURN_SYNC` -> `state()` -> `IDLE_DISPATCHES`).
#[cfg(test)]
pub(super) fn flush_queued(ag: Arc<Agent>, key: String) {
    flush_queued_with_lookup(ag, key, None);
}

pub(super) type AccountLookup = Box<dyn FnMut(&str, &str) -> anyhow::Result<crate::config::AccountCfg> + Send + 'static>;

#[cfg(test)]
pub(super) fn flush_queued_with_lookup(ag: Arc<Agent>, key: String, lookup: Option<AccountLookup>) {
    flush_queued_dispatch(ag, key, lookup, None);
}

#[cfg(test)]
pub(super) fn flush_queued_inner(ag: Arc<Agent>, key: String, lookup: Option<AccountLookup>, notify_ready: bool) {
    flush_queued_dispatch(ag, key, lookup, (!notify_ready).then_some(false));
}

#[cfg(test)]
fn flush_queued_dispatch(ag: Arc<Agent>, key: String, lookup: Option<AccountLookup>, notify_override: Option<bool>) {
    let account = ag.account.clone();
    drop(ag);
    if !super::handover::dispatch_idle_session(&key, notify_override, lookup) {
        super::retire_if_stale(&account);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Harness, PrItem, PrState, Session};

    /// Your words passed on to a busy helper (or said out loud) go in a turn of their own, under
    /// their own line: never merged with Codealong's news under a line that says they aren't yours.
    #[test]
    fn your_words_queued_among_codealongs_news_go_on_their_own() {
        let mut h = Hosted::default();
        let news = |said: &str| format!("{}\n{said}", codealong_core::marks::header(crate::glance::About::Other));
        let given = codealong_core::marks::Sender::Given { to: "bot:review, answering its ask for you".into(), from: "claude:work:bot".into() };
        let author = QueueAuthor::from_sender(&given);
        enqueue(&mut h, news("PR #3 merged."), Some(QueueAuthor::Codealong));
        let yours = format!("{}\nYour user answered “Finish it?”:\n\nFinish it", codealong_core::marks::given_header("bot:review, answering its ask for you"));
        enqueue(&mut h, yours.clone(), author);
        enqueue(&mut h, news("PR #4 merged."), Some(QueueAuthor::Codealong));
        enqueue(&mut h, news("PR #5 merged."), Some(QueueAuthor::Codealong));
        let texts: Vec<String> = std::iter::from_fn(|| take_next_prompt(&mut h).map(|(m, _, _)| m.text)).collect();
        assert_eq!(texts.len(), 3, "{texts:?}");
        assert_eq!(texts[0], news("PR #3 merged."));
        assert_eq!(texts[1], yours, "as it was sent, its line and all");
        assert!(texts[2].contains("2 messages from Codealong") && texts[2].contains("PR #4 merged.") && texts[2].contains("PR #5 merged."), "{}", texts[2]);
    }

    #[test]
    fn return_all_keeps_starting_and_user_prompts_and_skips_bylines() {
        let mut h = Hosted::default();
        let starting = make_as("Claimed during model setup".into(), Some(QueueAuthor::User));
        h.starting_prompt = Some(StartingPrompt::new(starting.clone(), None));
        let user = enqueue(&mut h, "How much work remains?".into(), Some(QueueAuthor::User));
        enqueue(&mut h, crate::acp::by_codealong("PR merged."), Some(QueueAuthor::Codealong));
        enqueue(&mut h, "This message is from another agent, “Helper” (claude on claude, session claude:claude:h), sent with `codealong session send`; it isn't from your user.\n\nDone.".into(), Some(QueueAuthor::Agent));
        let user2 = enqueue(&mut h, "Also check tests.".into(), Some(QueueAuthor::User));

        let (had, returned) = return_all(&mut h, Ended::Stopped);
        assert!(had && returned);
        assert!(h.starting_prompt.is_none());
        assert!(h.queue.is_empty());
        assert_eq!(h.returned, vec![starting.into_wire(), user, user2]);
    }

    #[test]
    fn overlay_exposes_queued_and_returned_messages() {
        let mut h = Hosted::default();
        let q = enqueue(&mut h, "Next step".into(), Some(QueueAuthor::User));
        let r = make("Stopped step".into()).into_wire();
        h.returned.push(r.clone());
        let mut s = Session::new(Harness::Antigravity, "antigravity", "s1");

        overlay(&h, &mut s);
        assert_eq!(s.queued, vec![q.clone()]);
        assert_eq!(s.queued_at, Some(q.at));
        assert_eq!(s.returned_queued, vec![r]);
        assert!(!s.ended_short);
    }

    /// A session whose last turn was stopped, or ended on an error, says so on the board until
    /// another turn begins: what waits for it, a PR's news among it, isn't sent by itself.
    #[test]
    fn overlay_says_the_last_turn_was_stopped_or_ended_on_an_error() {
        let ended_short = |h: &Hosted| {
            let mut s = Session::new(Harness::Codex, "codex", "t1");
            overlay(h, &mut s);
            s.ended_short
        };
        assert!(ended_short(&Hosted { not_cut_off: Some(1_000), ..Hosted::default() }), "stopped");
        assert!(ended_short(&Hosted { error: Some("The agent refused.".into()), ..Hosted::default() }), "on an error");
        assert!(!ended_short(&Hosted { not_cut_off: Some(1_000), running: true, ..Hosted::default() }), "another turn runs");
        assert!(!ended_short(&Hosted::default()), "it ended as it should");
    }

    #[test]
    fn unqueue_begin_and_prepare_enqueue_reject_under_state_lock_when_handover_is_active() {
        let key = "antigravity:test-unqueue-handover:s1".to_string();
        let mut st = State::default();
        let mut h = Hosted { running: true, ..Default::default() };
        let q = enqueue(&mut h, "Keep me".into(), Some(QueueAuthor::User));
        st.sessions.insert(key.clone(), h);

        let err = unqueue_begin(&st, &key, &q.id, true).unwrap_err();
        assert!(err.to_string().contains("updating its server"), "{err}");
        let err = prepare_enqueue(&st, &key, "Don't append during handover".into(), Some(QueueAuthor::User), true).unwrap_err();
        assert!(err.to_string().contains("updating its server"), "{err}");
        assert_eq!(st.sessions[&key].queue.iter().map(HeldPrompt::to_wire).collect::<Vec<_>>(), vec![q]);
    }

    #[test]
    fn held_prompt_serde_accepts_with_and_without_author() {
        let modern: Vec<HeldPrompt> = serde_json::from_str(r#"[{"id":"acp-q-1","at":123,"text":"hello","author":"user"}]"#).unwrap();
        assert_eq!(modern, vec![HeldPrompt { id: "acp-q-1".into(), at: 123, text: "hello".into(), author: Some(QueueAuthor::User), bot_voice: false }]);

        let no_author: Vec<HeldPrompt> = serde_json::from_str(r#"[{"id":"acp-q-2","at":124,"text":"legacy"}]"#).unwrap();
        assert_eq!(no_author, vec![HeldPrompt { id: "acp-q-2".into(), at: 124, text: "legacy".into(), author: None, bot_voice: false }]);

        // `bot_voice` omits itself when false (wire-compatible) and round-trips when true.
        let plain_json = serde_json::to_string(&modern[0]).unwrap();
        assert!(!plain_json.contains("bot_voice"), "false bot_voice must be omitted: {plain_json}");
        let bot_prompt = HeldPrompt { bot_voice: true, ..modern[0].clone() };
        let bot_json = serde_json::to_string(&bot_prompt).unwrap();
        assert!(bot_json.contains(r#""bot_voice":true"#), "{bot_json}");
        let decoded: HeldPrompt = serde_json::from_str(&bot_json).unwrap();
        assert_eq!(decoded, bot_prompt);
    }

    fn sample_pr(repo: &str, num: u64) -> PrItem {
        PrItem {
            key: format!("{repo}#{num}"),
            repo_slug: repo.into(),
            repo: repo.rsplit('/').next().unwrap_or(repo).into(),
            project: "P".into(),
            number: num,
            title: format!("Fix #{num}"),
            url: format!("https://github.com/{repo}/pull/{num}"),
            state: PrState::Open,
            author: Some("gwen".into()),
            mine: true,
            review_requested: false,
            requested_by: None,
            requested_at: None,
            reviewers_asked: Vec::new(),
            team_asks: Vec::new(),
            asked: None,
            snoozed_until: None,
            snoozed_wake: None,
            nudge: true,
            nudge_by_default: false,
            watched: false,
            review_first: false,
            waits_to_merge: false,
            taken_over: false,
            primary: None,
            primary_by: None,
            head: format!("fix-{num}"),
            base: Some("main".into()),
            checks: Default::default(),
            merge: crate::model::Merge::Unknown,
            additions: 1,
            deletions: 0,
            changed_files: 1,
            created_at: 0,
            updated_at: 0,
            merged_at: None,
            closed_at: None,
            lanes: Vec::new(),
            sessions: Vec::new(),
            head_oid: None,
            authored_by: None,
            labels: Vec::new(),
            auto_review: None,
            last_review: None,
            stale_approval: None,
            turn: None,
            deploy: None,
            shared_review: Default::default(),
        }
    }

    fn review_msg(repo: &str, num: u64, sha: &str, extra: &str) -> String {
        let base = crate::autoreview::back_message(&sample_pr(repo, num), sha, "Codex, gpt-6.2-astra", "gwen", &format!("[review-{num}-{sha}.md](files/ab/review-{num}-{sha}.md)"), 2);
        let body = if extra.is_empty() { base } else { format!("{base}\n\n{extra}") };
        crate::acp::by_codealong(&body)
    }

    /// What a message of Codealong's comes to on its card, as glance.rs `of` has it: a batch as acp
    /// reads one, and any other as the engine reads it.
    fn card(text: &str) -> crate::glance::Glance {
        glance(text).unwrap_or_else(|| crate::acp::slot::above().glance(text))
    }

    fn agent_msg(body: &str) -> String {
        format!("This message is from another agent, “Helper” (claude on claude, session claude:claude:h), sent with `codealong session send`; it isn't from your user.\n\n{body}")
    }

    #[test]
    fn user_prompts_jump_ahead_of_automated_messages_in_fifo_order() {
        let mut h = Hosted::default();
        let r1 = enqueue(&mut h, review_msg("codealong/codealong", 305, "1111111", ""), Some(QueueAuthor::Codealong));
        let r2 = enqueue(&mut h, review_msg("codealong/codealong", 306, "2222222", ""), Some(QueueAuthor::Codealong));
        let u1 = enqueue(&mut h, "How much work do we have left?".into(), Some(QueueAuthor::User));
        let u2 = enqueue(&mut h, "How much work remains here?".into(), Some(QueueAuthor::User));
        let r3 = enqueue(&mut h, review_msg("codealong/codealong", 307, "3333333", ""), Some(QueueAuthor::Codealong));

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
    fn edited_codealong_prompt_sent_by_user_keeps_user_priority_and_is_not_batched_or_replaced() {
        let mut h = Hosted::default();
        let r1 = enqueue(&mut h, review_msg("codealong/codealong", 305, "1111111", ""), Some(QueueAuthor::Codealong));
        let r2 = enqueue(&mut h, review_msg("codealong/codealong", 306, "2222222", ""), Some(QueueAuthor::Codealong));

        // User clicked Edit on a queued Codealong review (retaining FROM_CODEALONG_ITSELF), added
        // instructions, and resent as Sender::You -> QueueAuthor::User.
        let edited_text = format!("{}\n\nFocus only on finding #1.", review_msg("codealong/codealong", 305, "1111111", ""));
        let edited = enqueue(&mut h, edited_text.clone(), QueueAuthor::from_sender(&crate::send::Sender::You));
        assert_eq!(h.queue.len(), 3);
        assert_eq!(h.queue[0].id, edited.id);
        assert_eq!(h.queue[1].id, r1.id);
        assert_eq!(h.queue[2].id, r2.id);

        // A newer automated review for #305 replaces r1, NEVER the user's edited prompt.
        let r1_v2 = enqueue(&mut h, review_msg("codealong/codealong", 305, "3333333", ""), Some(QueueAuthor::Codealong));
        assert_eq!(h.queue.len(), 3);
        assert_eq!(h.queue[0].id, edited.id);
        assert_eq!(h.queue[1].id, r1_v2.id);

        // Dequeue runs the user's edited prompt first on its own (never coalesced into a batch),
        // keeping its user authorship in `starting_prompt` until `session/prompt` is written.
        assert_eq!(take_next(&mut h), Some(edited_text.clone()));
        assert_eq!(h.starting_prompt.as_ref().map(|m| m.msg.author), Some(Some(QueueAuthor::User)));
        assert_eq!(h.queue.len(), 2);

        // Stop/error returns user-authored prompts (both claimed `starting_prompt` and queued)
        // even when their text still starts with Codealong's byline.
        let edited2 = enqueue(&mut h, edited_text.clone(), Some(QueueAuthor::User));
        let (_, returned_any) = return_all(&mut h, Ended::Stopped);
        assert!(returned_any);
        assert_eq!(h.returned, vec![edited, edited2]);
    }

    #[test]
    fn newer_own_review_supersedes_older_queued_review_for_same_pr_only() {
        let mut h = Hosted::default();
        let r1 = enqueue(&mut h, review_msg("codealong/codealong", 305, "aaaaaaa", ""), Some(QueueAuthor::Codealong));
        let r_other_pr = enqueue(&mut h, review_msg("codealong/codealong", 306, "bbbbbbb", ""), Some(QueueAuthor::Codealong));
        let r_other_repo = enqueue(&mut h, review_msg("other/repo", 305, "ccccccc", ""), Some(QueueAuthor::Codealong));
        let nudge_same_pr = enqueue(&mut h, crate::acp::by_codealong("On your PR #305 “Fix #305” (https://github.com/codealong/codealong/pull/305):\n- ken commented."), Some(QueueAuthor::Codealong));

        // A PR nudge whose comment quotes a real `autoreview::back_message` must NOT supersede r1.
        let quoted_back = crate::autoreview::back_message(&sample_pr("codealong/codealong", 305), "9999999", "Codex, gpt-6.2-astra", "gwen", "[r.md](files/ab/r.md)", 1);
        let nudge_quoting_review = enqueue(
            &mut h,
            crate::acp::by_codealong(&format!("On your PR #305 “Fix #305” (https://github.com/codealong/codealong/pull/305):\n- ken commented: “{quoted_back}”")),
            Some(QueueAuthor::Codealong),
        );
        assert_eq!(h.queue.len(), 5);
        assert_eq!(h.queue[0].id, r1.id);
        assert_eq!(h.queue[4].id, nudge_quoting_review.id);

        // Newer triaged review for codealong/codealong#305 replaces r1 in place.
        let r1_v2 = enqueue(&mut h, review_msg("codealong/codealong", 305, "ddddddd", "Triaged findings:\n- Check lock order"), Some(QueueAuthor::Codealong));
        assert_eq!(h.queue.len(), 5);
        assert_eq!(h.queue[0].id, r1_v2.id);
        assert!(h.queue[0].text.contains("ddddddd"));
        assert_ne!(h.queue[0].id, r1.id);
        assert_eq!(h.queue[1].id, r_other_pr.id);
        assert_eq!(h.queue[2].id, r_other_repo.id);
        assert_eq!(h.queue[3].id, nudge_same_pr.id);
        assert_eq!(h.queue[4].id, nudge_quoting_review.id);

        // User prompt quoting review text must never supersede a queued review.
        let quoted = enqueue(&mut h, quoted_back, Some(QueueAuthor::User));
        assert_eq!(h.queue.len(), 6);
        assert_eq!(h.queue[0].id, quoted.id);
        assert_eq!(h.queue[1].id, r1_v2.id);

        // A held-review notice for the same PR must NOT replace an earlier queued review.
        let held = crate::acp::by_codealong(&crate::autoreview::held_message(&sample_pr("codealong/codealong", 305), "eeeeeee", "gwen", 6));
        let held_entry = enqueue(&mut h, held, Some(QueueAuthor::Codealong));
        assert_eq!(h.queue.len(), 7);
        assert_eq!(h.queue[1].id, r1_v2.id, "queued review must survive a later held-review notice");
        assert_eq!(h.queue[6].id, held_entry.id);
    }

    /// Codealong's news of one helper only says where that helper stands now, so a newer one takes
    /// the older's place, as a newer review of a PR does: a helper told of on every board queued
    /// a copy each time behind its session's long turn (2026-12-15). News of another helper, of
    /// several at once, and a helper's own message to its session stay.
    #[test]
    fn newer_news_of_a_helper_replaces_its_older_queued_news_only() {
        use crate::helpers::{words, News, Note};
        let (a, b) = ("codex:codex:helper-a", "codex:codex:helper-b");
        let note = |helper: &str, news: News| Note { helper: helper.into(), title: "Check staging".into(), news };
        let asks = || News::OnUser(Some("Asks you · Which color?".into()));
        let news = |notes: &[Note]| crate::acp::by_codealong(&words(notes));
        let mut h = Hosted::default();
        let a1 = enqueue(&mut h, news(&[note(a, asks())]), Some(QueueAuthor::Codealong));
        let b1 = enqueue(&mut h, news(&[note(b, News::Ended)]), Some(QueueAuthor::Codealong));
        let own = enqueue(&mut h, "Found the earlier mocks; going on with those.".into(), Some(QueueAuthor::Agent));
        let both = enqueue(&mut h, news(&[note(a, News::Ended), note(b, News::Ended)]), Some(QueueAuthor::Codealong));
        let ids = |h: &Hosted| h.queue.iter().map(|m| m.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(&h), [a1.id.clone(), b1.id.clone(), own.id.clone(), both.id.clone()]);

        // Told of the same wait again, and then of its turn's end: each takes a1's place.
        let a2 = enqueue(&mut h, news(&[note(a, asks())]), Some(QueueAuthor::Codealong));
        assert_eq!(ids(&h), [a2.id.clone(), b1.id.clone(), own.id.clone(), both.id.clone()]);
        let a3 = enqueue(&mut h, news(&[note(a, News::Ended)]), Some(QueueAuthor::Codealong));
        assert_eq!(ids(&h), [a3.id.clone(), b1.id.clone(), own.id.clone(), both.id.clone()]);
        assert!(h.queue[0].text.contains("ended its turn"), "{}", h.queue[0].text);

        // A queue restored with copies keeps the latest, where the first was.
        let mut restored = vec![make_as(news(&[note(a, asks())]), Some(QueueAuthor::Codealong)), make_as(news(&[note(b, asks())]), Some(QueueAuthor::Codealong))];
        let b_id = restored[1].id.clone();
        let latest = make_as(news(&[note(a, News::Ended)]), Some(QueueAuthor::Codealong));
        restored.push(latest.clone());
        normalize(&mut restored);
        assert_eq!(restored.iter().map(|m| m.id.clone()).collect::<Vec<_>>(), [latest.id, b_id]);
    }

    /// News that takes older news's place keeps the time the older was queued, which the long wait
    /// (`steer/waited.rs`) goes by: with its own, news of a helper that came every few minutes would
    /// never have waited long enough to go into the turn.
    #[test]
    fn news_that_takes_older_news_place_keeps_when_that_was_queued() {
        use crate::helpers::{words, News, Note};
        let note = |news: News| Note { helper: "codex:codex:helper-a".into(), title: "Check staging".into(), news };
        let queued = |news: News, at: i64| HeldPrompt { at, ..make_as(crate::acp::by_codealong(&words(&[note(news)])), Some(QueueAuthor::Codealong)) };
        let asks = || News::OnUser(Some("Asks you · Which color?".into()));

        let mut queue = Vec::new();
        enqueue_entry_into(&mut queue, queued(asks(), 1_000));
        let (wire, replaced) = enqueue_entry_into(&mut queue, queued(News::Ended, 200_000));
        assert!(replaced.is_some());
        assert_eq!((queue.len(), queue[0].at, wire.at), (1, 1_000, 1_000));
        assert!(queue[0].text.contains("ended its turn"), "{}", queue[0].text);

        // Put back ahead of what goes next, and in a queue restored with copies, the same.
        let mut next = vec![queued(asks(), 300_000)];
        let (wire, _) = prepend_priority_entry_into(&mut next, queued(News::Ended, 2_000));
        assert_eq!((next.len(), next[0].at, wire.at), (1, 2_000, 2_000));
        let mut restored = vec![queued(asks(), 3_000), queued(News::Ended, 400_000)];
        normalize(&mut restored);
        assert_eq!((restored.len(), restored[0].at), (1, 3_000));
        assert!(restored[0].text.contains("ended its turn"), "{}", restored[0].text);
    }

    #[test]
    fn url_less_legacy_reviews_for_same_number_are_not_deduplicated() {
        let legacy_a = crate::acp::by_codealong("Codex reviewed your pull request #7 “Repo A fix” at 1111111, as gwen has another agent review the pull requests their sessions open. Its review is in [r-a.md](files/a/r-a.md).");
        let legacy_b = crate::acp::by_codealong("Codex reviewed your pull request #7 “Repo B fix” at 2222222, as gwen has another agent review the pull requests their sessions open. Its review is in [r-b.md](files/b/r-b.md).");
        let mut q = vec![make(legacy_a), make(legacy_b)];
        normalize(&mut q);
        assert_eq!(q.len(), 2);
        assert!(q[0].text.contains("Repo A fix") && q[1].text.contains("Repo B fix"));
    }

    #[test]
    fn take_next_keeps_single_message_unchanged_and_stops_batch_at_agent_boundary() {
        let mut h = Hosted::default();
        let only = review_msg("codealong/codealong", 305, "1111111", "");
        enqueue(&mut h, only.clone(), Some(QueueAuthor::Codealong));
        assert_eq!(take_next(&mut h), Some(only));
        assert!(h.queue.is_empty());

        let m1 = crate::acp::by_codealong("PR #1 merged.");
        let m2 = crate::acp::by_codealong("PR #2 merged.");
        let ag = agent_msg("Helper finished.");
        let m3 = crate::acp::by_codealong("PR #3 merged.");
        enqueue(&mut h, m1, Some(QueueAuthor::Codealong));
        enqueue(&mut h, m2, Some(QueueAuthor::Codealong));
        enqueue(&mut h, ag.clone(), Some(QueueAuthor::Agent));
        enqueue(&mut h, m3.clone(), Some(QueueAuthor::Codealong));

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
            enqueue(&mut h, crate::acp::by_codealong(&format!("Update #{i}")), Some(QueueAuthor::Codealong));
        }
        let first = take_next(&mut h).unwrap();
        assert!(first.contains(&format!("### Message {MAX_BATCH_ITEMS} of {MAX_BATCH_ITEMS}")));
        assert!(!first.contains(&format!("Update #{}", MAX_BATCH_ITEMS + 1)));
        assert_eq!(h.queue.len(), 3);
        let second = take_next(&mut h).unwrap();
        assert!(second.contains("### Message 3 of 3"));
        assert!(h.queue.is_empty());

        // Byte cap: first oversized message is still taken alone; next two fit together.
        let huge = crate::acp::by_codealong(&"x".repeat(MAX_BATCH_BYTES + 10));
        let small1 = crate::acp::by_codealong("small 1");
        let small2 = crate::acp::by_codealong("small 2");
        enqueue(&mut h, huge.clone(), Some(QueueAuthor::Codealong));
        enqueue(&mut h, small1, Some(QueueAuthor::Codealong));
        enqueue(&mut h, small2, Some(QueueAuthor::Codealong));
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
    fn glance_summarizes_batched_reviews_mixed_updates_quoted_headers_helpers_and_bad_counts() {
        let mut h = Hosted::default();
        enqueue(&mut h, review_msg("codealong/codealong", 305, "1111111", "Details:\n\n### Message 2 of 3\n\nQuoted heading."), Some(QueueAuthor::Codealong));
        enqueue(&mut h, review_msg("codealong/codealong", 306, "2222222", ""), Some(QueueAuthor::Codealong));
        enqueue(&mut h, review_msg("codealong/codealong", 307, "3333333", ""), Some(QueueAuthor::Codealong));
        let batch = take_next(&mut h).unwrap();
        let body = crate::send::from_codealong(&batch).unwrap();
        let g = card(body);
        assert_eq!(g.about, crate::glance::About::Review);
        assert_eq!(g.words(), "3 reviews: #305, #306, #307");

        // Same PR number across two different repositories is disambiguated by repo slug.
        enqueue(&mut h, review_msg("acme/api", 7, "1111111", ""), Some(QueueAuthor::Codealong));
        enqueue(&mut h, review_msg("acme/web", 7, "2222222", ""), Some(QueueAuthor::Codealong));
        let cross = take_next(&mut h).unwrap();
        let cg = card(crate::send::from_codealong(&cross).unwrap());
        assert_eq!(cg.about, crate::glance::About::Review);
        assert_eq!(cg.words(), "2 reviews: acme/api#7, acme/web#7");

        // A schedule at the end of a mixed batch must not hijack the whole batch's glance card,
        // and helper session links in a batch remain structured `Part::session` references.
        enqueue(&mut h, review_msg("codealong/codealong", 309, "4444444", ""), Some(QueueAuthor::Codealong));
        enqueue(&mut h, crate::acp::by_codealong("Your helper “Review diff” (codex:codex:h1) ended its turn. Run `codealong session wait codex:codex:h1` to read it."), Some(QueueAuthor::Codealong));
        enqueue(&mut h, crate::acp::by_codealong("Check queue.\n\nThis comes from the schedule “Morning”: daily."), Some(QueueAuthor::Codealong));
        let mixed = take_next(&mut h).unwrap();
        let mg = card(crate::send::from_codealong(&mixed).unwrap());
        assert_eq!(mg.about, crate::glance::About::Other);
        assert_eq!(mg.parts.len(), 3);
        assert_eq!(mg.parts[0].pr.as_ref().map(|p| p.number), Some(309));
        assert_eq!(mg.parts[1].session.as_ref().map(|s| s.key.as_str()), Some("codex:codex:h1"));
        assert_eq!(mg.parts[2].schedule.as_ref().map(|s| s.title.as_str()), Some("Morning"));
        assert_eq!(mg.parts[2].line, "Morning · daily");
        assert_eq!(mg.words(), "#309 Codex, gpt-6.2-astra reviewed it · 2 comments · “Review diff” finished · Morning · daily");

        // Older v0.41.0 peers only know `Glance { about, pr, parts: [{ session, line }] }`:
        // verify batched reviews, schedules, and mixed batches remain readable to v0.41.0.
        #[derive(serde::Deserialize)]
        struct V041Part {
            session: Option<crate::glance::Named>,
            line: String,
        }
        #[derive(serde::Deserialize)]
        struct V041Glance {
            parts: Vec<V041Part>,
        }
        let v041_words = |gl: &crate::glance::Glance| -> String {
            let old: V041Glance = serde_json::from_value(serde_json::to_value(gl).unwrap()).unwrap();
            old.parts
                .iter()
                .map(|p| p.session.as_ref().map_or_else(|| p.line.clone(), |s| format!("“{}” {}", s.title, p.line)))
                .collect::<Vec<_>>()
                .join(" · ")
        };
        assert_eq!(v041_words(&g), "Review #305 · Review #306 · Review #307");
        assert_eq!(v041_words(&cg), "Review acme/api#7 · Review acme/web#7");
        assert_eq!(v041_words(&mg), "#309 Codex, gpt-6.2-astra reviewed it · 2 comments · “Review diff” finished · Morning · daily");
        let single_sched = card("Check.\n\nThis comes from the schedule “Ops alerts”: run because its watch printed something new.");
        assert_eq!(v041_words(&single_sched), "Ops alerts · new output");
        let bare_sched = card("Check.\n\nThis comes from the schedule “Ops alerts”.");
        assert_eq!(v041_words(&bare_sched), "Ops alerts");

        // Out-of-range counts (including usize::MAX) must reject before allocating and fall back.
        for bad in [1usize, MAX_BATCH_ITEMS + 1, usize::MAX] {
            let malformed = format!("{bad}{BATCH_LEAD_SUFFIX}\n\n### Message 1 of {bad}\n\n  Hello");
            assert!(glance(&malformed).is_none(), "expected None for count {bad}");
            assert_eq!(card(&malformed).about, crate::glance::About::Other);
        }
    }

    #[test]
    fn return_all_preserves_order_of_starting_prompt_deferred_returned_and_queue() {
        let a = make_as("First A".into(), Some(QueueAuthor::User));
        let b = make_as("Deferred B".into(), Some(QueueAuthor::User)).into_wire();
        let c = make_as("Queued C".into(), Some(QueueAuthor::User));
        let mut h = Hosted {
            starting_prompt: Some(StartingPrompt { msg: a.clone(), claim: None, in_flight: false, priority: false, held: false, parts: Vec::new(), deferred_returned: vec![b.clone()] }),
            queue: vec![c.clone()],
            ..Default::default()
        };
        let (had, ret) = return_all(&mut h, Ended::Stopped);
        assert!(had && ret);
        assert!(h.starting_prompt.is_none() && h.queue.is_empty());
        assert_eq!(h.returned, vec![a.into_wire(), b, c.into_wire()]);
    }

    #[test]
    fn loaded_flush_queued_serializes_concurrent_send_behind_set_config_option() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-loaded-flush-serializes-send";
        let dir = crate::store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = super::super::key_of(Harness::Antigravity, acct, "s1");
        let rem = super::super::remember::Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned());
        super::super::remember::remember_in(&hosted_path, rem).unwrap();

        let log = dir.join("loaded-flush.log");
        let saw_set = dir.join("saw_set");
        let set_gate = dir.join("set_gate");
        let opts = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;
        let opts_opus = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;
        let script = format!(
            r#"
parent=$$
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/set_config_option"'*)
            printf 'SET:%s\n' "$line" >> '{log}'
            : > '{saw}'
            while [ ! -f '{gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts_opus}}}}}"
            ;;
        *'"method":"session/prompt"'*)
            printf 'PROMPT:%s\n' "$line" >> '{log}'
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
            ;;
    esac
done
"#,
            log = log.display(),
            saw = saw_set.display(),
            gate = set_gate.display(),
            opts_opus = opts_opus.replace('"', r#"\""#),
        );
        let ag = super::super::tests::stand_in(acct, &script, &dir);
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                pending_model: Some("opus".into()),
                options: serde_json::from_str(opts).unwrap(),
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        let a_cfg = super::super::tests::test_account(acct, "antigravity");
        flush_queued(ag.clone(), key.clone());
        super::super::tests::wait_until("loaded flush_queued holding set_config_option", 5, || saw_set.exists());

        let sent = super::super::send(&a_cfg, &key, "Sent during loaded switch", None).unwrap();
        assert!(sent.queued.is_some(), "send during loaded flush_queued switch must queue");

        std::fs::write(&set_gate, "go").unwrap();
        super::super::tests::wait_until("loaded switch and queued prompt finish", 5, || {
            !state().sessions[&key].running && std::fs::read_to_string(&log).is_ok_and(|s| s.lines().count() >= 2)
        });
        let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
        assert_eq!(lines.len(), 2, "expected single SET then PROMPT: {lines:?}");
        assert!(lines[0].starts_with("SET:") && lines[0].contains("\"value\":\"opus\""));
        assert!(lines[1].starts_with("PROMPT:") && lines[1].contains("Sent during loaded switch"));
        drop(ag);
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    #[test]
    fn mark_starting_in_flight_failure_after_active_commit_persists_done_and_retains_rollback_on_retry_failure() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));

        {
            let acct = "test-msif-rollback-persists-done";
            let dir = crate::store::test_dir(acct);
            let hosted_path = dir.join("hosted.json");
            let key = super::super::key_of(Harness::Antigravity, acct, "s1");
            let p = make_as("Promoted user prompt".into(), Some(QueueAuthor::User));
            let mut rem = super::super::remember::Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned());
            rem.turn = Some(5000);
            rem.queue = vec![p.clone()];
            super::super::remember::remember_in(&hosted_path, rem).unwrap();

            let turn = Claim::default();
            state().sessions.insert(
                key.clone(),
                Hosted {
                    account: acct.into(),
                    id: "s1".into(),
                    cwd: dir.to_string_lossy().into_owned(),
                    loaded: true,
                    held: true,
                    running: true,
                    turn: Some(turn.clone()),
                    since: 5000,
                    note_seq: 5000,
                    starting_prompt: Some(StartingPrompt::new(p.clone(), Some(turn.clone()))),
                    remembered: true,
                    remembered_file: Some(hosted_path.clone()),
                    ..Default::default()
                },
            );
            super::super::remember::set_write_queue_hook(hosted_path.clone(), Some(Box::new(|| Some(Err(anyhow::anyhow!("transient disk error"))))));
            assert!(mark_starting_in_flight(&key, &turn, Some(5000), None).is_err());

            let disk = super::super::remember::load_remembered_in(&hosted_path, 6000);
            assert_eq!(disk[0].turn, None, "rollback must clear previously committed Active turn on disk");
            assert!(disk[0].queue.is_empty(), "rollback must remove aborted prompt from runnable queue on disk");
            assert_eq!(disk[0].returned.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![p.id.as_str()]);
            assert!(!super::super::remember::has_unflushed_queue(&key));
            super::super::tests::cleanup_session(acct, &key, &dir);
        }

        {
            let acct = "test-msif-rollback-retains-unflushed";
            let dir = crate::store::test_dir(acct);
            let bad_path = dir.join("unwritable-dir");
            std::fs::create_dir_all(&bad_path).unwrap();
            let key = super::super::key_of(Harness::Antigravity, acct, "s1");
            let p = make_as("Promoted prompt on unwritable disk".into(), Some(QueueAuthor::User));
            let turn = Claim::default();
            state().sessions.insert(
                key.clone(),
                Hosted {
                    account: acct.into(),
                    id: "s1".into(),
                    cwd: dir.to_string_lossy().into_owned(),
                    loaded: true,
                    held: true,
                    running: true,
                    turn: Some(turn.clone()),
                    since: 7000,
                    note_seq: 7000,
                    starting_prompt: Some(StartingPrompt::new(p.clone(), Some(turn.clone()))),
                    remembered: true,
                    remembered_file: Some(bad_path.clone()),
                    ..Default::default()
                },
            );
            assert!(mark_starting_in_flight(&key, &turn, Some(7000), None).is_err());

            assert!(super::super::remember::has_unflushed_queue(&key), "failed rollback must be retained in UNFLUSHED_QUEUES");
            let snaps = super::super::remember::snapshot_unflushed_queues(|a| a == acct);
            assert_eq!(snaps.len(), 1);
            assert!(snaps[0].queue.is_empty());
            assert_eq!(snaps[0].returned.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![p.id.as_str()]);
            assert_eq!(snaps[0].pending_turn_mark, Some((7000, TurnMark::Done)));
            super::super::tests::cleanup_session(acct, &key, &dir);
        }
    }

    #[test]
    fn flush_queued_after_session_close_falls_back_to_load_aware_recovery() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-flush-queued-after-close-reloads";
        let dir = crate::store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = super::super::key_of(Harness::Antigravity, acct, "s1");
        super::super::remember::remember_in(
            &hosted_path,
            super::super::remember::Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned()),
        )
        .unwrap();

        let log = dir.join("flush-reload.log");
        let opts = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) printf 'RESUME\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/set_config_option"'*) printf 'SET:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            log.display(),
            opts.replace('"', r#"\""#),
            log.display(),
            opts.replace('"', r#"\""#),
            log.display(),
        );
        let ag = super::super::tests::stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = serde_json::json!({ "sessionCapabilities": { "resume": {}, "close": {} } });
        let q_msg = make_as(crate::acp::by_codealong("Queued prompt after close"), Some(QueueAuthor::Codealong));
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: false,
                held: false,
                pending_model: Some("opus".into()),
                queue: vec![q_msg],
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        let a_cfg = super::super::tests::test_account(acct, "antigravity");
        flush_queued_with_lookup(ag.clone(), key.clone(), Some(Box::new(move |_, _| Ok(a_cfg.clone()))));
        super::super::tests::wait_until("load-aware recovery resumes, switches, and runs prompt", 5, || {
            !state().sessions[&key].running && std::fs::read_to_string(&log).is_ok_and(|s| s.lines().count() >= 3)
        });
        let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
        assert_eq!(lines.len(), 3, "must RESUME before SET and PROMPT: {lines:?}");
        assert_eq!(lines[0], "RESUME");
        assert!(lines[1].starts_with("SET:") && lines[1].contains("\"value\":\"opus\""));
        assert!(lines[2].starts_with("PROMPT:") && lines[2].contains("Queued prompt after close"));
        drop(ag);
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    #[test]
    fn unwritable_stdin_adapter_falls_back_to_load_aware_recovery_instead_of_promoting_onto_dead_pipe() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-unwritable-stdin-falls-back-to-load-recovery";
        let dir = crate::store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = super::super::key_of(Harness::Antigravity, acct, "s1");
        super::super::remember::remember_in(
            &hosted_path,
            super::super::remember::Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned()),
        )
        .unwrap();

        // Adapter 1 closes stdin while keeping stdout open (`!is_writable()` && `!is_closed()`).
        let stdin_closed_marker = dir.join("stdin_closed");
        let dead_script = format!("exec 0<&-; : > '{}'; sleep 30", stdin_closed_marker.display());
        let dead_ag = super::super::tests::stand_in(acct, &dead_script, &dir);
        super::super::tests::wait_until_unwritable(&dead_ag, &stdin_closed_marker);
        assert!(!dead_ag.client.is_closed(), "adapter stdout is still open");

        // Replacement adapter spawned by `agent(a)` via `a.acp` handles `initialize`, `session/resume`, and `session/prompt`.
        let repl_log = dir.join("repl-dead-stdin.log");
        let repl_script = dir.join("repl-acp.sh");
        std::fs::write(
            &repl_script,
            format!(
                r#"#!/bin/sh
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"initialize"'*)
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"protocolVersion\":1,\"agentCapabilities\":{{\"sessionCapabilities\":{{\"resume\":{{}}}}}}}}}}"
            ;;
        *'"method":"session/resume"'*)
            printf 'RESUME\n' >> '{log}'
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{}}}}"
            ;;
        *'"method":"session/prompt"'*)
            printf 'PROMPT:%s\n' "$line" >> '{log}'
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
            ;;
    esac
done
"#,
                log = repl_log.display(),
            ),
        )
        .unwrap();
        let acp_cmd = format!("sh '{}'", repl_script.display());
        let a_cfg = super::super::tests::test_account_with_acp(acct, "antigravity", &acp_cmd);

        let auto_q = make_as(crate::acp::by_codealong("Automated prompt survives closed stdin"), Some(QueueAuthor::Codealong));
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                queue: vec![auto_q],
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        // `flush_queued_with_lookup` sees `!ag.client.is_writable()`, so it must NOT promote the
        // automated prompt onto `dead_ag`; instead it routes to load-aware recovery on `a_cfg`.
        flush_queued_with_lookup(dead_ag.clone(), key.clone(), Some(Box::new(move |_, _| Ok(a_cfg.clone()))));
        super::super::tests::wait_until("automated prompt runs on replacement adapter after resume", 10, || {
            !state().sessions[&key].running && std::fs::read_to_string(&repl_log).is_ok_and(|s| s.lines().count() >= 2)
        });
        let lines: Vec<String> = std::fs::read_to_string(&repl_log).unwrap().lines().map(str::to_string).collect();
        assert_eq!(lines.len(), 2, "expected RESUME then PROMPT on replacement adapter: {lines:?}");
        assert_eq!(lines[0], "RESUME");
        assert!(lines[1].contains("Automated prompt survives closed stdin"));
        drop(dead_ag);
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    #[test]
    fn flush_queued_during_in_flight_session_close_resumes_after_close_completes() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-flush-queued-during-inflight-close";
        let dir = crate::store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = super::super::key_of(Harness::Antigravity, acct, "s1");
        super::super::remember::remember_in(
            &hosted_path,
            super::super::remember::Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned()),
        )
        .unwrap();

        let log = dir.join("close-race.log");
        let saw_close = dir.join("saw_close");
        let close_gate = dir.join("close_gate");
        let opts = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;
        let script = format!(
            r#"
parent=$$
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/close"'*)
            printf 'CLOSE\n' >> '{log}'
            : > '{saw}'
            while [ ! -f '{gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{}}}}"
            ;;
        *'"method":"session/resume"'*)
            printf 'RESUME\n' >> '{log}'
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts}}}}}"
            ;;
        *'"method":"session/set_config_option"'*)
            printf 'SET:%s\n' "$line" >> '{log}'
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts}}}}}"
            ;;
        *'"method":"session/prompt"'*)
            printf 'PROMPT:%s\n' "$line" >> '{log}'
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
            ;;
    esac
done
"#,
            log = log.display(),
            saw = saw_close.display(),
            gate = close_gate.display(),
            opts = opts.replace('"', r#"\""#),
        );
        let ag = super::super::tests::stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = serde_json::json!({ "sessionCapabilities": { "resume": {}, "close": {} } });
        let q_msg = make_as(crate::acp::by_codealong("Queued work deferred behind close"), Some(QueueAuthor::Codealong));
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                pending_model: Some("opus".into()),
                queue: vec![q_msg],
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        // Start `close_when_idle` and hold the `session/close` reply (`teardown == Closing`).
        release::close_when_idle(&key);
        super::super::tests::wait_until("session/close awaiting reply", 5, || {
            saw_close.exists() && state().sessions[&key].teardown == super::super::release::TearDown::Closing
        });

        // Now `flush_queued_with_lookup` runs WHILE `teardown == Closing`: it must preserve the
        // active idle dispatch instead of clearing it and stranding queued work.
        let a_cfg = super::super::tests::test_account(acct, "antigravity");
        flush_queued_with_lookup(ag.clone(), key.clone(), Some(Box::new(move |_, _| Ok(a_cfg.clone()))));
        super::super::tests::wait_until("dispatch deferred behind in-flight close", 5, || {
            state().sessions[&key].dispatch_idle && super::super::handover::has_active_idle_dispatch(&key)
        });

        // Release `session/close`: `finish_close` must resume the deferred dispatch via load-aware recovery.
        std::fs::write(&close_gate, "go").unwrap();
        super::super::tests::wait_until("deferred dispatch resumes after close completes", 5, || {
            !state().sessions[&key].running
                && !state().sessions[&key].teardown.is_active()
                && std::fs::read_to_string(&log).is_ok_and(|s| s.lines().count() >= 4)
        });
        let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
        assert_eq!(lines.len(), 4, "expected CLOSE, RESUME, SET, PROMPT: {lines:?}");
        assert_eq!(lines[0], "CLOSE");
        assert_eq!(lines[1], "RESUME");
        assert!(lines[2].starts_with("SET:") && lines[2].contains("\"value\":\"opus\""));
        assert!(lines[3].starts_with("PROMPT:") && lines[3].contains("Queued work deferred behind close"));
        drop(ag);
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    #[test]
    fn enqueue_running_transfers_to_outbox_only_after_checked_rollback_succeeds() {
        let key = "claude:test-enqueue-rollback:s1";
        let perm = || super::super::Permission {
            rpc: serde_json::json!(1),
            tool_call: "form-1".into(),
            label: "Asks you".into(),
            input: None,
            options: Vec::new(),
            plan: false,
            answering: false,
            asked_at: 2_000,
            form: None,
            link: None,
        };
        let dir = crate::store::test_dir("acp-enqueue-rollback");
        let hosted_path = dir.join("hosted.json");
        let make_hosted = || Hosted {
            account: "test-enqueue-rollback".into(),
            id: "s1".into(),
            cwd: "/w".into(),
            loaded: true,
            running: true,
            since: 1_000,
            remembered: true,
            remembered_file: Some(hosted_path.clone()),
            ..Default::default()
        };
        let sync = lock_turn_sync();

        // Case 1: permission arrives during the tentative write and rollback succeeds ->
        // returns `WaitsOnItsUser` so ownership transfers cleanly to the outbox.
        state().sessions.insert(key.into(), make_hosted());
        let err_ok = enqueue_running_with(
            &sync,
            key,
            "agent update".into(),
            Some(QueueAuthor::Agent),
            None,
            |_, k, _| {
                state().sessions.get_mut(k).unwrap().permissions.push(perm());
                Ok(())
            },
            |_, _| Ok(()),
        )
        .unwrap_err();
        assert!(err_ok.is::<crate::send::WaitsOnItsUser>(), "checked rollback ok must transfer to outbox: {err_ok:#}");

        // Case 2: permission arrives during the tentative write to real `hosted.json` and the real
        // `try_note_queue_locked` rollback fails (via `set_write_queue_hook`) -> returns
        // `DeliveryUncertain` (not `WaitsOnItsUser` or an ordinary retryable error), leaving the
        // tentative entry in `hosted.json` while `Outbox` drops its copy so only one store owns it.
        state().sessions.insert(key.into(), make_hosted());
        let hosted_path_for_hook = hosted_path.clone();
        let err_fail = enqueue_running_with(
            &sync,
            key,
            "agent update".into(),
            Some(QueueAuthor::Agent),
            None,
            |s, k, w| {
                write_queue(s, k, w)?;
                state().sessions.get_mut(k).unwrap().permissions.push(perm());
                super::super::remember::set_write_queue_hook(hosted_path_for_hook.clone(), Some(Box::new(|| Some(Err(anyhow!("disk full"))))));
                Ok(())
            },
            try_note_queue_locked,
        )
        .unwrap_err();
        super::super::remember::set_write_queue_hook(hosted_path.clone(), None);
        assert!(!err_fail.is::<crate::send::WaitsOnItsUser>(), "failed rollback must not transfer ownership to outbox: {err_fail:#}");
        assert!(err_fail.is::<crate::send::DeliveryUncertain>(), "failed rollback must return DeliveryUncertain: {err_fail:#}");
        assert!(err_fail.to_string().contains("roll back") && err_fail.to_string().contains("disk full"), "{err_fail:#}");
        // Verify `hosted.json` holds the tentative copy while `Outbox` suppresses replay on `Uncertain`.
        let on_disk_hosted = std::fs::read_to_string(&hosted_path).unwrap();
        assert!(on_disk_hosted.contains("agent update"), "hosted.json must still contain tentative entry: {on_disk_hosted}");
        let mut out = crate::outbox::Outbox::default();
        let held_path = dir.join("held-messages.json");
        let h = crate::outbox::Held {
            id: "h-uncertain".into(),
            to: key.into(),
            title: "Hosted".into(),
            by: crate::outbox::By::Agent,
            bounce: None,
            from: Some("claude:other:sender".into()),
            text: "agent update".into(),
            now: false,
            fyi: false,
            at: 1_000,
            failures: 0,
            next_at: 0,
            attempted: true,
            leg_id: None,
            legacy_leg: None,
            legacy_deferred_to: None,
        };
        assert_eq!(out.hold(h), crate::outbox::Holding::Held);
        out.went("h-uncertain", crate::outbox::Went::Uncertain(format!("{err_fail:#}")), 2_000);
        let held_json = serde_json::to_string(&out.for_session(&crate::model::Board::default(), key)).unwrap();
        std::fs::write(&held_path, &held_json).unwrap();
        assert_eq!(std::fs::read_to_string(&held_path).unwrap(), "[]", "held-messages.json must not retain a duplicate copy for {key}");

        state().sessions.remove(key);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unwritable_stdin_adapter_exiting_during_lookup_still_delivers_automated_prompt_once() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-unwritable-exit-during-lookup";
        let dir = crate::store::test_dir(acct);
        let key = super::super::key_of(Harness::Antigravity, acct, "s1");

        let stdin_closed = dir.join("stdin_closed");
        let exit_gate = dir.join("exit_gate");
        let dead_script = format!(
            r#"exec 0<&-; : > '{}'; while [ ! -f '{}' ]; do sleep 0.02; done; exit 0"#,
            stdin_closed.display(),
            exit_gate.display()
        );
        let dead_ag = super::super::tests::stand_in(acct, &dead_script, &dir);
        super::super::tests::wait_until_unwritable(&dead_ag, &stdin_closed);
        assert!(!dead_ag.client.is_closed(), "dead adapter's stdout is still open");

        let repl_log = dir.join("repl-exit.log");
        let repl_script = dir.join("repl-acp.sh");
        let opts = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;
        let repl_body = format!(
            r#"#!/bin/sh
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"initialize"'*)
            echo '{{"jsonrpc":"2.0","id":'"$id"',"result":{{"agentCapabilities":{{"sessionCapabilities":{{"resume":{{}}}}}}}}}}'
            ;;
        *'"method":"session/resume"'*)
            printf 'RESUME\n' >> '{log}'
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts}}}}}"
            ;;
        *'"method":"session/set_config_option"'*)
            printf 'SET:%s\n' "$line" >> '{log}'
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts}}}}}"
            ;;
        *'"method":"session/prompt"'*)
            printf 'PROMPT:%s\n' "$line" >> '{log}'
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
            ;;
    esac
done
"#,
            log = repl_log.display(),
            opts = opts.replace('"', r#"\""#),
        );
        std::fs::write(&repl_script, repl_body).unwrap();
        let a_cfg = super::super::tests::test_account_with_acp(acct, "antigravity", &format!("sh {}", repl_script.display()));

        let auto_q = make_as(crate::acp::by_codealong("Automated prompt survives stdout EOF during lookup"), Some(QueueAuthor::Codealong));
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                pending_model: Some("opus".into()),
                queue: vec![auto_q],
                options: serde_json::from_str(opts).unwrap(),
                ..Default::default()
            },
        );

        let (lookup_entered_tx, lookup_entered_rx) = std::sync::mpsc::channel();
        let (lookup_release_tx, lookup_release_rx) = std::sync::mpsc::channel();
        flush_queued_with_lookup(
            dead_ag.clone(),
            key.clone(),
            Some(Box::new(move |_, _| {
                let _ = lookup_entered_tx.send(());
                let _ = lookup_release_rx.recv_timeout(std::time::Duration::from_secs(5));
                Ok(a_cfg.clone())
            })),
        );
        lookup_entered_rx.recv_timeout(std::time::Duration::from_secs(5)).expect("lookup entered");

        // Let the old unwritable adapter exit (`stdout` EOF -> `let_go`) WHILE lookup is blocked!
        std::fs::write(&exit_gate, "go").unwrap();
        super::super::tests::wait_until("old adapter exited and detached via let_go", 5, || {
            !state().agents.contains_key(acct)
        });
        {
            let h = &state().sessions[&key];
            assert_eq!(h.queue.len(), 1, "let_go must NOT drain automated prompt already transferred off unwritable adapter");
            assert_eq!(h.pending_model.as_deref(), Some("opus"), "let_go must NOT clear pending_model transferred off unwritable adapter");
        }

        let _ = lookup_release_tx.send(());
        super::super::tests::wait_until("replacement delivers switch and automated prompt once", 10, || {
            !state().sessions[&key].running && std::fs::read_to_string(&repl_log).is_ok_and(|s| s.lines().count() >= 3)
        });
        let lines: Vec<String> = std::fs::read_to_string(&repl_log).unwrap().lines().map(str::to_string).collect();
        assert_eq!(lines.len(), 3, "expected RESUME, SET opus, PROMPT once: {lines:?}");
        assert_eq!(lines[0], "RESUME");
        assert!(lines[1].starts_with("SET:") && lines[1].contains("\"value\":\"opus\""));
        assert!(lines[2].contains("Automated prompt survives stdout EOF during lookup"));
        drop(dead_ag);
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    #[test]
    fn flush_queued_racing_session_delete_does_not_strand_waiter_for_future_switches() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-flush-racing-session-delete";
        let dir = crate::store::test_dir(acct);
        let key = super::super::key_of(Harness::Antigravity, acct, "s1");

        let saw_delete = dir.join("saw_delete");
        let delete_gate = dir.join("delete_gate");
        let opts = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;
        let opts_opus = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;
        let script = format!(
            r#"
parent=$$
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/delete"'*)
            : > '{saw}'
            while [ ! -f '{gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{{\"code\":-32603,\"message\":\"delete failed\"}}}}"
            ;;
        *'"method":"session/resume"'*)
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts}}}}}"
            ;;
        *'"method":"session/set_config_option"'*)
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts_opus}}}}}"
            ;;
    esac
done
"#,
            saw = saw_delete.display(),
            gate = delete_gate.display(),
            opts = opts.replace('"', r#"\""#),
            opts_opus = opts_opus.replace('"', r#"\""#),
        );
        let ag = super::super::tests::stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = serde_json::json!({ "sessionCapabilities": { "delete": {}, "resume": {} } });
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                pending_model: Some("opus".into()),
                options: serde_json::from_str(opts).unwrap(),
                ..Default::default()
            },
        );

        let deleter = std::thread::spawn(move || super::super::release::delete_held(acct, Harness::Antigravity, "s1"));
        super::super::tests::wait_until("session/delete in flight", 5, || {
            saw_delete.exists() && state().sessions[&key].teardown == super::super::release::TearDown::Deleting
        });

        // A flush racing `session/delete` must NOT register a `WaitingClose` waiter that `delete_held` never wakes.
        flush_queued(ag.clone(), key.clone());
        std::thread::sleep(std::time::Duration::from_millis(60));
        assert!(!super::super::handover::has_active_idle_dispatch(&key), "flush racing TearDown::Deleting must not leave WaitingClose waiter");

        std::fs::write(&delete_gate, "go").unwrap();
        assert!(deleter.join().unwrap().is_err());
        assert!(!state().sessions[&key].teardown.is_active() && !super::super::handover::has_active_idle_dispatch(&key));

        // Subsequent explicit switch must apply immediately (`Switched::Now`), not queue behind a dead waiter!
        let a_cfg = super::super::tests::test_account(acct, "antigravity");
        assert_eq!(
            super::super::options::switch(&a_cfg, &key, crate::harness::Switch::Model("opus"), None).unwrap(),
            super::super::options::Switched::Now
        );
        drop(ag);
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    #[test]
    fn flush_queued_and_close_orderings_enforce_cleanup_gate_before_cold_dispatch() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));

        for (label, close_before_flush) in [("test-cleanup-gate-close-first", true), ("test-cleanup-gate-flush-during-close", false)] {
            let dir = crate::store::test_dir(label);
            let key = super::super::key_of(Harness::Antigravity, label, "s1");

            let mut cmd = std::process::Command::new(crate::procs::posix_tool("sleep"));
            crate::os::procs::own_group(&mut cmd);
            cmd.arg("30");
            let child = cmd.spawn().unwrap();
            let pid = child.id();
            std::mem::forget(child);

            let hold = Arc::new(std::sync::atomic::AtomicBool::new(true));
            let trace = Arc::new(std::sync::Mutex::new(Vec::new()));
            let ct = crate::procs::ChildTree::snapshot(pid, true).with_label(label).with_reap_gate(hold, trace);
            crate::procs::set_hold_orphan_reaper_for(label, true);
            assert_eq!(
                crate::procs::ChildTree::terminate_all_within(vec![ct], std::time::Duration::from_millis(40)),
                vec![crate::procs::CleanupOutcome::Pending]
            );

            let log = dir.join("cleanup-gate.log");
            let saw_close = dir.join("saw_close");
            let close_gate = dir.join("close_gate");
            let script = format!(
                r#"
parent=$$
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/close"'*)
            : > '{saw}'
            while [ ! -f '{gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{}}}}"
            ;;
        *'"method":"session/resume"'*)
            printf 'RESUME\n' >> '{log}'
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":[]}}}}"
            ;;
        *'"method":"session/prompt"'*)
            printf 'PROMPT:%s\n' "$line" >> '{log}'
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
            ;;
    esac
done
"#,
                log = log.display(),
                saw = saw_close.display(),
                gate = close_gate.display(),
            );
            let ag = super::super::tests::stand_in(label, &script, &dir);
            *ag.caps.lock().unwrap() = serde_json::json!({ "sessionCapabilities": { "resume": {}, "close": {} } });
            let msg = make_as(crate::acp::by_codealong("Prompt gated by cleanup"), Some(QueueAuthor::Codealong));
            state().sessions.insert(
                key.clone(),
                Hosted {
                    account: label.into(),
                    id: "s1".into(),
                    cwd: dir.to_string_lossy().into_owned(),
                    loaded: !close_before_flush,
                    held: !close_before_flush,
                    queue: vec![msg],
                    ..Default::default()
                },
            );

            if !close_before_flush {
                super::super::release::close_when_idle(&key);
                super::super::tests::wait_until("session/close awaiting reply", 5, || saw_close.exists());
            }

            let lookup_called = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let lookup_called_c = lookup_called.clone();
            let a_cfg = super::super::tests::test_account(label, "antigravity");
            flush_queued_with_lookup(
                ag.clone(),
                key.clone(),
                Some(Box::new(move |_, _| {
                    lookup_called_c.store(true, std::sync::atomic::Ordering::SeqCst);
                    Ok(a_cfg.clone())
                })),
            );
            super::super::tests::wait_until("dispatch registered under cleanup block", 5, || {
                super::super::handover::has_active_idle_dispatch(&key)
            });

            if !close_before_flush {
                std::fs::write(&close_gate, "go").unwrap();
                super::super::tests::wait_until("session/close finished while cleanup still held", 5, || !state().sessions[&key].teardown.is_active());
            }
            std::thread::sleep(std::time::Duration::from_millis(80));
            assert!(
                !lookup_called.load(std::sync::atomic::Ordering::SeqCst),
                "({label}) cold lookup must NOT start while cleanup is blocked"
            );

            // Release cleanup -> `on_cleanup_settled` must advance `WaitingCleanup` and run the prompt!
            crate::procs::set_on_cleanup_settled(super::super::handover::on_cleanup_settled);
            crate::procs::set_hold_orphan_reaper_for(label, false);
            super::super::tests::wait_until("prompt runs once cleanup settles", 5, || {
                !state().sessions[&key].running && std::fs::read_to_string(&log).is_ok_and(|s| s.contains("Prompt gated by cleanup"))
            });
            drop(ag);
            super::super::tests::cleanup_session(label, &key, &dir);
        }
    }

    #[test]
    fn unwritable_takeover_flush_before_init_waits_in_pending_init_and_runs_after_init() {
        let acct = "test-unwritable-flush-before-init";
        let dir = crate::store::test_dir(acct);
        let key = super::super::key_of(Harness::Antigravity, acct, "s1");

        let stdin_closed = dir.join("stdin_closed");
        let dead_script = format!(r#"exec 0<&-; : > '{}'; sleep 30"#, stdin_closed.display());
        let dead_ag = super::super::tests::stand_in(acct, &dead_script, &dir);
        super::super::tests::wait_until_unwritable(&dead_ag, &stdin_closed);

        let repl_log = dir.join("after-init.log");
        let repl_script = dir.join("repl-acp.sh");
        let repl_body = format!(
            r#"#!/bin/sh
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"initialize"'*)
            echo '{{"jsonrpc":"2.0","id":'"$id"',"result":{{"agentCapabilities":{{"sessionCapabilities":{{"resume":{{}}}}}}}}}}'
            ;;
        *'"method":"session/resume"'*)
            printf 'RESUME\n' >> '{log}'
            echo '{{"jsonrpc":"2.0","id":'"$id"',"result":{{"configOptions":[]}}}}'
            ;;
        *'"method":"session/prompt"'*)
            printf 'PROMPT:%s\n' "$line" >> '{log}'
            echo '{{"jsonrpc":"2.0","id":'"$id"',"result":{{"stopReason":"end_turn"}}}}'
            ;;
    esac
done
"#,
            log = repl_log.display(),
        );
        std::fs::write(&repl_script, repl_body).unwrap();
        let a_cfg = super::super::tests::test_account_with_acp(acct, "antigravity", &format!("sh {}", repl_script.display()));

        let auto_q = make_as(crate::acp::by_codealong("Automated prompt waiting for acp::init"), Some(QueueAuthor::Codealong));
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                queue: vec![auto_q],
                ..Default::default()
            },
        );

        let lookup_ran = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let lookup_ran_c = lookup_ran.clone();
        let a_first = a_cfg.clone();
        // Simulate takeover flush running BEFORE `acp::init` (`notify_ready = false`):
        flush_queued_inner(
            dead_ag.clone(),
            key.clone(),
            Some(Box::new(move |_, _| {
                lookup_ran_c.store(true, std::sync::atomic::Ordering::SeqCst);
                Ok(a_first.clone())
            })),
            false,
        );
        super::super::tests::wait_until("flush parked in WaitingInit", 5, || {
            super::super::handover::pending_idle_dispatch_keys(|a| a == acct) == vec![key.clone()]
        });
        assert!(!lookup_ran.load(std::sync::atomic::Ordering::SeqCst), "cold dispatch must NOT run before acp::init");
        assert_eq!(state().sessions[&key].queue.len(), 1, "automated prompt must stay queued until init");

        // Now `acp::init` runs -> replacement adapter starts and delivers the prompt once!
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        dead_ag.client.abort();
        drop(dead_ag);
        state().agents.remove(acct);
        assert_eq!(super::super::handover::flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| Ok(a_cfg.clone())), 1);
        super::super::tests::wait_until("automated prompt runs once after init", 10, || {
            !state().sessions[&key].running && std::fs::read_to_string(&repl_log).is_ok_and(|s| s.lines().count() >= 2)
        });
        let lines: Vec<String> = std::fs::read_to_string(&repl_log).unwrap().lines().map(str::to_string).collect();
        assert_eq!(lines.len(), 2, "expected RESUME then PROMPT once: {lines:?}");
        assert!(lines[1].contains("Automated prompt waiting for acp::init"));
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    #[test]
    fn loaded_flush_before_init_waits_until_init_completes() {
        let acct = "test-loaded-flush-before-init";
        let dir = crate::store::test_dir(acct);
        let key = super::super::key_of(Harness::Antigravity, acct, "s1");

        let log = dir.join("loaded-pre-init.log");
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            log.display(),
        );
        let ag = super::super::tests::stand_in(acct, &script, &dir);
        let msg = make_as(crate::acp::by_codealong("Loaded prompt waiting for init"), Some(QueueAuthor::Codealong));
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                queue: vec![msg],
                ..Default::default()
            },
        );

        // Loaded writable adapter taken over before `acp::init` must NOT send until init completes.
        flush_queued_inner(ag.clone(), key.clone(), None, false);
        assert_eq!(super::super::handover::pending_idle_dispatch_keys(|a| a == acct), vec![key.clone()]);
        std::thread::sleep(std::time::Duration::from_millis(80));
        assert!(!log.exists(), "no prompt may reach loaded adapter before acp::init");
        assert_eq!(state().sessions[&key].queue.len(), 1);

        // Once init completes, the loaded prompt dispatches directly to the writable adapter without lookup.
        let lookup_called = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let lookup_called_c = lookup_called.clone();
        assert_eq!(
            super::super::handover::flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| {
                lookup_called_c.store(true, std::sync::atomic::Ordering::SeqCst);
                Err(anyhow!("loaded dispatch should not call lookup"))
            }),
            1
        );
        super::super::tests::wait_until("loaded prompt delivered after init", 5, || {
            !state().sessions[&key].running && std::fs::read_to_string(&log).is_ok_and(|s| s.contains("Loaded prompt waiting for init"))
        });
        assert!(!lookup_called.load(std::sync::atomic::Ordering::SeqCst));
        drop(ag);
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    #[test]
    fn flush_released_after_init_uses_live_readiness_and_preserves_running_worker() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));

        // Part A: flush thread waiting on `TURN_SYNC` while init finishes must check live readiness
        // and launch immediately once released rather than parking forever in `Waiting`.
        {
            let acct = "test-flush-after-init-live-readiness";
            let dir = crate::store::test_dir(acct);
            let key = super::super::key_of(Harness::Antigravity, acct, "s1");
            let log = dir.join("live-ready.log");
            let script = format!(
                r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
                log.display(),
            );
            let ag = super::super::tests::stand_in(acct, &script, &dir);
            let msg = make_as(crate::acp::by_codealong("Live ready after TURN_SYNC"), Some(QueueAuthor::Codealong));
            state().sessions.insert(
                key.clone(),
                Hosted {
                    account: acct.into(),
                    id: "s1".into(),
                    cwd: dir.to_string_lossy().into_owned(),
                    loaded: true,
                    held: true,
                    queue: vec![msg],
                    ..Default::default()
                },
            );
            let sync = lock_turn_sync();
            let ag_bg = ag.clone();
            let key_bg = key.clone();
            let t = std::thread::spawn(move || flush_queued(ag_bg, key_bg));
            std::thread::sleep(std::time::Duration::from_millis(50));
            drop(sync);
            t.join().unwrap();
            super::super::tests::wait_until("prompt runs immediately on live readiness", 5, || {
                !state().sessions[&key].running && std::fs::read_to_string(&log).is_ok_and(|s| s.contains("Live ready after TURN_SYNC"))
            });
            drop(ag);
            super::super::tests::cleanup_session(acct, &key, &dir);
        }

        // Part B: flush arriving while init's cold lookup worker is already `Running` must NOT
        // replace that worker or spawn a duplicate lookup.
        {
            let acct = "test-flush-does-not-replace-running-init-worker";
            let dir = crate::store::test_dir(acct);
            let hosted_path = dir.join("hosted.json");
            let key = super::super::key_of(Harness::Antigravity, acct, "s1");
            super::super::remember::remember_in(
                &hosted_path,
                super::super::remember::Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned()),
            )
            .unwrap();
            let log = dir.join("no-replace.log");
            let script = format!(
                r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) printf 'RESUME\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":[]}}}}";; *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
                log.display(),
                log.display(),
            );
            let ag = super::super::tests::stand_in(acct, &script, &dir);
            *ag.caps.lock().unwrap() = serde_json::json!({ "sessionCapabilities": { "resume": {} } });
            let msg = make_as(crate::acp::by_codealong("Single lookup owner"), Some(QueueAuthor::Codealong));
            state().sessions.insert(
                key.clone(),
                Hosted {
                    account: acct.into(),
                    id: "s1".into(),
                    cwd: dir.to_string_lossy().into_owned(),
                    loaded: false,
                    held: false,
                    queue: vec![msg],
                    dispatch_idle: true,
                    remembered: true,
                    remembered_file: Some(hosted_path),
                    ..Default::default()
                },
            );
            let a_cfg = super::super::tests::test_account(acct, "antigravity");
            let (entered_tx, entered_rx) = std::sync::mpsc::channel();
            let (release_tx, release_rx) = std::sync::mpsc::channel();
            let release_rx = std::sync::Mutex::new(release_rx);
            let a_init = a_cfg.clone();
            assert_eq!(
                super::super::handover::flush_deferred_idle_dispatches_with(|a| a == acct, move |_, _| {
                    let _ = entered_tx.send(());
                    let _ = release_rx.lock().unwrap().recv_timeout(std::time::Duration::from_secs(5));
                    Ok(a_init.clone())
                }),
                1
            );
            entered_rx.recv_timeout(std::time::Duration::from_secs(5)).expect("init worker entered lookup");

            let second_lookup = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let second_lookup_c = second_lookup.clone();
            flush_queued_with_lookup(
                ag.clone(),
                key.clone(),
                Some(Box::new(move |_, _| {
                    second_lookup_c.store(true, std::sync::atomic::Ordering::SeqCst);
                    Ok(a_cfg.clone())
                })),
            );
            let _ = release_tx.send(());
            super::super::tests::wait_until("prompt runs once via init worker", 5, || {
                !state().sessions[&key].running && std::fs::read_to_string(&log).is_ok_and(|s| s.lines().count() >= 2)
            });
            assert!(!second_lookup.load(std::sync::atomic::Ordering::SeqCst), "late flush must not replace running init worker");
            let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
            assert_eq!(lines.len(), 2, "expected single RESUME + PROMPT: {lines:?}");
            drop(ag);
            super::super::tests::cleanup_session(acct, &key, &dir);
        }
    }

    #[test]
    fn late_flush_with_old_unwritable_adapter_uses_replacement_without_re_resuming() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-late-flush-old-dead-uses-replacement";
        let dir = crate::store::test_dir(acct);
        let key = super::super::key_of(Harness::Antigravity, acct, "s1");

        // Old adapter with closed stdin (NOT registered in `state().agents`).
        let old_closed = dir.join("old-closed");
        let old_cmd = super::super::tests::stand_in_sh(&format!("exec 0<&-; : > '{}'; sleep 30", old_closed.display()));
        let old_log = std::fs::OpenOptions::new().write(true).open("/dev/null").unwrap();
        let old_ag = super::super::connect(acct, old_cmd, old_log).unwrap();
        super::super::tests::wait_until_unwritable(&old_ag, &old_closed);

        // Replacement adapter is live, writable, and already holds the loaded session.
        let log = dir.join("repl-direct.log");
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/resume"'*) printf 'RESUME\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":[]}}}}";; *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            log.display(),
            log.display(),
        );
        let repl_ag = super::super::tests::stand_in(acct, &script, &dir);
        *repl_ag.caps.lock().unwrap() = serde_json::json!({ "sessionCapabilities": { "resume": {} } });
        let msg = make_as(crate::acp::by_codealong("Prompt directly on replacement"), Some(QueueAuthor::Codealong));
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                queue: vec![msg],
                ..Default::default()
            },
        );

        // Passing `old_ag` (unwritable) must NOT clear `repl_ag`'s `loaded`/`held` or trigger `session/resume`.
        flush_queued(old_ag.clone(), key.clone());
        super::super::tests::wait_until("prompt runs directly on replacement adapter", 5, || {
            !state().sessions[&key].running && std::fs::read_to_string(&log).is_ok_and(|s| s.contains("Prompt directly on replacement"))
        });
        let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
        assert_eq!(lines.len(), 1, "must send PROMPT directly without re-resuming replacement: {lines:?}");
        assert!(lines[0].starts_with("PROMPT:"));
        assert!(state().sessions[&key].loaded && state().sessions[&key].held);
        old_ag.client.abort();
        drop((old_ag, repl_ag));
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    #[test]
    fn unwritable_adapter_under_cleanup_block_preserves_automated_prompt_and_switch_across_eof() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-unwritable-cleanup-block-preserves-across-eof";
        let dir = crate::store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = super::super::key_of(Harness::Antigravity, acct, "s1");
        super::super::remember::remember_in(
            &hosted_path,
            super::super::remember::Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned()),
        )
        .unwrap();

        // Dead adapter: stdin closed immediately, stdout stays open until `eof_gate` is written.
        let stdin_closed = dir.join("stdin-closed");
        let eof_gate = dir.join("eof.gate");
        let dead_ag = super::super::tests::stand_in(
            acct,
            &format!("exec 0<&-; : > '{}'; while [ ! -f '{}' ]; do sleep 0.02; done", stdin_closed.display(), eof_gate.display()),
            &dir,
        );
        super::super::tests::wait_until_unwritable(&dead_ag, &stdin_closed);

        let repl_log = dir.join("repl-after-eof.log");
        let opts = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;
        let opts_opus = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;
        let repl_script = dir.join("repl.sh");
        std::fs::write(
            &repl_script,
            format!(
                r#"#!/bin/sh
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"initialize"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"agentCapabilities\":{{\"sessionCapabilities\":{{\"resume\":{{}}}}}}}}}}" ;;
        *'"method":"session/resume"'*) printf 'RESUME\n' >> '{log}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts}}}}}" ;;
        *'"method":"session/set_config_option"'*) printf 'SET:%s\n' "$line" >> '{log}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts_opus}}}}}" ;;
        *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{log}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}" ;;
    esac
done
"#,
                log = repl_log.display(),
                opts = opts.replace('"', r#"\""#),
                opts_opus = opts_opus.replace('"', r#"\""#),
            ),
        )
        .unwrap();
        let a_cfg = super::super::tests::test_account_with_acp(acct, "antigravity", &format!("sh '{}'", repl_script.display()));

        let auto_q = make_as(crate::acp::by_codealong("Automated prompt survives cleanup+EOF"), Some(QueueAuthor::Codealong));
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                pending_model: Some("opus".into()),
                queue: vec![auto_q],
                remembered: true,
                remembered_file: Some(hosted_path),
                ..Default::default()
            },
        );

        // Hold account cleanup block BEFORE flushing unwritable adapter.
        crate::procs::set_cleanup_blocked_for_test(acct, true);
        flush_queued_with_lookup(dead_ag.clone(), key.clone(), Some(Box::new(move |_, _| Ok(a_cfg.clone()))));
        {
            let h = &state().sessions[&key];
            assert!(!h.loaded && !h.held, "ownership must transfer off unwritable adapter before parking behind cleanup");
            assert!(super::super::handover::has_active_idle_dispatch(&key));
        }

        // Release stdout EOF on dead adapter -> `let_go` runs while cleanup is still blocked.
        std::fs::write(&eof_gate, "go").unwrap();
        super::super::tests::wait_until("dead adapter detached by stdout EOF", 5, || !state().agents.contains_key(acct));
        {
            let h = &state().sessions[&key];
            assert_eq!(h.queue.len(), 1, "EOF let_go must NOT drain automated prompt while parked behind cleanup");
            assert_eq!(h.pending_model.as_deref(), Some("opus"), "EOF let_go must NOT clear pending_model");
        }

        // Settle cleanup -> replacement adapter resumes, switches to opus, and runs the automated prompt once!
        crate::procs::set_cleanup_blocked_for_test(acct, false);
        super::super::handover::on_cleanup_settled(acct);
        super::super::tests::wait_until("replacement delivers switch + prompt after cleanup settles", 10, || {
            !state().sessions[&key].running && std::fs::read_to_string(&repl_log).is_ok_and(|s| s.lines().count() >= 3)
        });
        let lines: Vec<String> = std::fs::read_to_string(&repl_log).unwrap().lines().map(str::to_string).collect();
        assert_eq!(lines.len(), 3, "expected RESUME, SET opus, PROMPT: {lines:?}");
        assert_eq!(lines[0], "RESUME");
        assert!(lines[1].starts_with("SET:") && lines[1].contains("\"value\":\"opus\""));
        assert!(lines[2].contains("Automated prompt survives cleanup+EOF"));
        drop(dead_ag);
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    #[test]
    fn writable_adapter_exiting_after_parking_behind_cleanup_preserves_switch_and_prompt() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-writable-exit-after-park-preserves-work";
        let dir = crate::store::test_dir(acct);
        let hosted_path = dir.join("hosted.json");
        let key = super::super::key_of(Harness::Antigravity, acct, "s1");
        super::super::remember::remember_in(
            &hosted_path,
            super::super::remember::Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned()),
        )
        .unwrap();

        // Live WRITABLE adapter stays open until `exit_gate` is written.
        let exit_gate = dir.join("exit.gate");
        let live_ag = super::super::tests::stand_in(
            acct,
            &format!("while [ ! -f '{}' ]; do sleep 0.02; done", exit_gate.display()),
            &dir,
        );
        assert!(live_ag.client.is_writable());

        let repl_log = dir.join("repl-after-writable-exit.log");
        let opts = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;
        let opts_opus = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;
        let repl_script = dir.join("repl.sh");
        std::fs::write(
            &repl_script,
            format!(
                r#"#!/bin/sh
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"initialize"'*) echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"agentCapabilities\":{{\"sessionCapabilities\":{{\"resume\":{{}}}}}}}}}}" ;;
        *'"method":"session/resume"'*) printf 'RESUME\n' >> '{log}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts}}}}}" ;;
        *'"method":"session/set_config_option"'*) printf 'SET:%s\n' "$line" >> '{log}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{opts_opus}}}}}" ;;
        *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{log}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}" ;;
    esac
done
"#,
                log = repl_log.display(),
                opts = opts.replace('"', r#"\""#),
                opts_opus = opts_opus.replace('"', r#"\""#),
            ),
        )
        .unwrap();
        let a_cfg = super::super::tests::test_account_with_acp(acct, "antigravity", &format!("sh '{}'", repl_script.display()));

        let auto_q = make_as(crate::acp::by_codealong("Prompt survives writable adapter exit after park"), Some(QueueAuthor::Codealong));
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                pending_model: Some("opus".into()),
                queue: vec![auto_q],
                remembered: true,
                remembered_file: Some(hosted_path),
                ..Default::default()
            },
        );

        // 1. Park dispatch while adapter is still writable and cleanup is blocked (`loaded`/`held` stay true).
        crate::procs::set_cleanup_blocked_for_test(acct, true);
        flush_queued_with_lookup(live_ag.clone(), key.clone(), Some(Box::new(move |_, _| Ok(a_cfg.clone()))));
        {
            let h = &state().sessions[&key];
            assert!(h.loaded && h.held, "writable adapter keeps loaded/held while parked");
            assert!(super::super::handover::has_waiting_idle_dispatch(&key));
        }

        // 2. Now the writable adapter exits (`let_go_session` runs): waiting work must survive!
        std::fs::write(&exit_gate, "go").unwrap();
        super::super::tests::wait_until("writable adapter exited and detached", 5, || !state().agents.contains_key(acct));
        {
            let h = &state().sessions[&key];
            assert!(!h.loaded && !h.held);
            assert_eq!(h.queue.len(), 1, "let_go_session must preserve parked waiting automated prompt");
            assert_eq!(h.pending_model.as_deref(), Some("opus"), "let_go_session must preserve parked waiting switch");
        }

        // 3. Cleanup settles -> replacement adapter resumes, applies opus, and receives prompt once!
        crate::procs::set_cleanup_blocked_for_test(acct, false);
        super::super::handover::on_cleanup_settled(acct);
        super::super::tests::wait_until("replacement delivers switch + prompt once", 10, || {
            !state().sessions[&key].running && std::fs::read_to_string(&repl_log).is_ok_and(|s| s.lines().count() >= 3)
        });
        let lines: Vec<String> = std::fs::read_to_string(&repl_log).unwrap().lines().map(str::to_string).collect();
        assert_eq!(lines.len(), 3, "expected RESUME, SET opus, PROMPT once: {lines:?}");
        assert_eq!(lines[0], "RESUME");
        assert!(lines[1].starts_with("SET:") && lines[1].contains("\"value\":\"opus\""));
        assert!(lines[2].contains("Prompt survives writable adapter exit after park"));
        drop(live_ag);
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    #[test]
    fn loaded_session_with_open_permission_parks_queued_prompt_until_resolved_and_idle() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-loaded-open-permission-parks-prompt";
        let dir = crate::store::test_dir(acct);
        let key = super::super::key_of(Harness::Antigravity, acct, "s1");

        let log = dir.join("perm-park.log");
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; *'"id":77'* ) printf 'PERM_ANSWERED\n' >> '{}';; esac; done"#,
            log.display(),
            log.display(),
        );
        let ag = super::super::tests::stand_in(acct, &script, &dir);
        let msg = make_as(crate::acp::by_codealong("Prompt waits for permission + idle"), Some(QueueAuthor::Codealong));
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                running: false,
                permissions: vec![super::super::permissions::Permission {
                    rpc: serde_json::json!(77),
                    tool_call: "tc-77".into(),
                    label: "Bash".into(),
                    input: None,
                    options: vec![super::super::permissions::Offered {
                        id: "allow".into(),
                        kind: "allow_once".into(),
                        name: "Allow".into(),
                    }],
                    plan: false,
                    answering: false,
                    asked_at: 1000,
                    form: None,
                    link: None,
                }],
                queue: vec![msg],
                ..Default::default()
            },
        );

        // Pre-init flush + init must park while the open permission is waiting on the user.
        flush_queued_inner(ag.clone(), key.clone(), None, false);
        assert_eq!(
            super::super::handover::flush_deferred_idle_dispatches_with(|a| a == acct, |_, _| Err(anyhow!("no lookup"))),
            0
        );
        std::thread::sleep(std::time::Duration::from_millis(60));
        assert!(!log.exists(), "no prompt may be sent while permission is open");
        assert!(super::super::handover::has_waiting_idle_dispatch(&key));

        // Answer permission -> enters autonomous work; prompt still waits until overlay observes idle.
        super::super::permissions::answer(&key, "tc-77", codealong_peer::api::Answer::Allow).unwrap();
        assert!(state().sessions[&key].permissions.is_empty());
        assert!(state().sessions[&key].autonomous_busy);
        std::thread::sleep(std::time::Duration::from_millis(60));
        assert!(!std::fs::read_to_string(&log).unwrap_or_default().contains("PROMPT:"), "must wait for autonomous turn after permission answer");

        // Overlay observes harness idle -> clears autonomous_busy and dispatches the queued prompt once!
        let mut s = crate::fixtures::session("s1");
        s.key = key.clone();
        s.account = acct.into();
        s.status = crate::model::Status::Idle;
        s.turn_open = false;
        let scan_after = state().sessions[&key].autonomous_at + 10;
        super::super::overlay_at(&mut s, scan_after, scan_after);
        super::super::tests::wait_until("queued prompt sent once after permission resolved and idle", 5, || {
            !state().sessions[&key].running && std::fs::read_to_string(&log).is_ok_and(|l| l.contains("Prompt waits for permission + idle"))
        });
        let prompts: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().filter(|l| l.starts_with("PROMPT:")).map(str::to_string).collect();
        assert_eq!(prompts.len(), 1);
        drop(ag);
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    /// PR #501 review #6: When a bound own-PR review is claimed by Send now (`h.steering`) and
    /// then superseded by a newer review for the same PR (`replaced_id == None`), its bound
    /// `after_prompt_switch` must promote into `pending_model` / `pending_effort` instead of
    /// staying bound to the discarded steer's ID.
    #[test]
    fn superseded_bound_review_in_steering_promotes_after_prompt_switch_before_replacement() {
        let acct = "test-superseded-steer-promotes-after-prompt";
        let dir = crate::store::test_dir(acct);
        let key = super::super::key_of(Harness::Antigravity, acct, "s1");

        let review_1 = make_as(
            crate::acp::by_codealong("Codex reviewed your pull request #77 “Fix dispatch” (https://github.com/codealong/codealong/pull/77) at aaaaaaa, as gwen has another agent review the pull requests their sessions open. Its review is in [r1.md](files/a/r1.md)."),
            Some(QueueAuthor::Codealong),
        );
        let review_2_text = crate::acp::by_codealong("Codex reviewed your pull request #77 “Fix dispatch” (https://github.com/codealong/codealong/pull/77) at bbbbbbb, as gwen has another agent review the pull requests their sessions open. Its review is in [r2.md](files/b/r2.md).");
        let r1_id = review_1.id.clone();

        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                running: true,
                since: 1000,
                steering: Some(super::super::steer::SteerClaim::new(review_1, Vec::new(), Vec::new())),
                after_prompt_switch: super::super::options::AfterPromptSwitch::from_slots(
                    Some(super::super::options::BoundSwitch { prompt_id: r1_id, value: "sonnet".into(), seq: 0 }),
                    Some(super::super::options::BoundSwitch { prompt_id: "missing-other".into(), value: "high".into(), seq: 0 }),
                ),
                ..Default::default()
            },
        );

        let sync = lock_turn_sync();
        let queued_id = enqueue_running(&sync, &key, review_2_text, Some(QueueAuthor::Codealong), None).unwrap().expect("enqueued review 2");
        {
            let h = &state().sessions[&key];
            assert!(h.steering.as_ref().is_some_and(|sc| sc.superseded), "old review in steering marked superseded");
            assert_eq!(h.queue.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![queued_id.as_str()]);
            assert_eq!(h.after_prompt_switch, None, "superseded steering prompt must NOT keep after_prompt_switch bound");
            assert_eq!(h.pending_model.as_deref(), Some("sonnet"));
            assert_eq!(h.pending_effort.as_deref(), Some("high"));
        }
        // Discarding the superseded steer via `take_superseded_held` preserves promoted switches.
        super::super::set(&key, |h| {
            assert!(super::super::steer::take_superseded_held(h));
            assert!(h.steering.is_none());
            assert_eq!(h.after_prompt_switch, None);
            assert_eq!(h.pending_model.as_deref(), Some("sonnet"));
            assert_eq!(h.pending_effort.as_deref(), Some("high"));
        });
        drop(sync);
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    /// PR #501 review #7 & #8:
    /// - #7: Unqueueing the last parked prompt while waiting on a permission retires the empty
    ///   `Waiting` entry in `IDLE_DISPATCHES` so after withdrawal an explicit `options::switch`
    ///   returns `Switched::Now` instead of trapping in `Switched::Queued`.
    /// - #8: Permission withdrawal re-evaluates only the withdrawn session by key via coalesced
    ///   `schedule_idle_recheck` without dispatching unrelated sibling sessions.
    #[test]
    fn unqueue_last_parked_prompt_retires_waiting_entry_and_withdrawal_scopes_to_key() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-unqueue-retires-waiting-and-key-scoped-withdraw";
        let dir = crate::store::test_dir(acct);
        let key1 = super::super::key_of(Harness::Antigravity, acct, "s1");
        let key2 = super::super::key_of(Harness::Antigravity, acct, "s2");

        let log = dir.join("unqueue-withdraw.log");
        let opts_sonnet = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;
        let opts_opus = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"sonnet"},{"value":"opus"}]}]"#;
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"value":"opus"'*) printf 'SET:opus\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            log.display(),
            opts_opus.replace('"', r#"\""#),
            log.display(),
        );
        let ag = super::super::tests::stand_in(acct, &script, &dir);

        let msg1 = make_as("User prompt to unqueue".into(), Some(QueueAuthor::User));
        let msg2 = make_as(crate::acp::by_codealong("Sibling prompt staying idle"), Some(QueueAuthor::Codealong));
        state().sessions.insert(
            key1.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                options: serde_json::from_str(opts_sonnet).unwrap(),
                permissions: vec![super::super::Permission {
                    rpc: serde_json::json!(61),
                    tool_call: "tc-61".into(),
                    label: "Approve".into(),
                    input: None,
                    options: vec![super::super::Offered { id: "allow".into(), kind: "allow_once".into(), name: "Allow".into() }],
                    plan: false,
                    answering: false,
                    asked_at: 1000,
                    form: None,
                    link: None,
                }],
                queue: vec![msg1.clone()],
                ..Default::default()
            },
        );
        // Sibling session has `dispatch_idle = true` and a queued prompt, but its own permission is
        // NOT what withdrew (and no `s2` wakeup should run when `s1`'s permission withdraws).
        state().sessions.insert(
            key2.clone(),
            Hosted {
                account: acct.into(),
                id: "s2".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                dispatch_idle: true,
                queue: vec![msg2],
                ..Default::default()
            },
        );

        // Park s1 in `Waiting` behind its open permission.
        flush_queued(ag.clone(), key1.clone());
        assert!(super::super::handover::has_waiting_idle_dispatch(&key1));

        // Remove the last queued prompt on s1 -> must immediately retire the empty `Waiting` entry!
        unqueue(&key1, &msg1.id).unwrap();
        assert!(!state().sessions[&key1].dispatch_idle);
        assert!(!super::super::handover::has_active_idle_dispatch(&key1), "unqueue emptying idle work must retire Waiting entry");

        // Withdraw s1's permission -> explicit switch on s1 applies immediately (`Switched::Now`)
        // AND sibling s2 is NOT spuriously dispatched!
        super::super::permissions::on_withdrawn(acct, &ag.client, &serde_json::json!(61));
        std::thread::sleep(std::time::Duration::from_millis(80));
        assert!(!log.exists(), "withdrawing s1's permission must not dispatch sibling s2");

        let a_cfg = super::super::tests::test_account(acct, "antigravity");
        assert_eq!(
            super::super::options::switch(&a_cfg, &key1, crate::harness::Switch::Model("opus"), None).unwrap(),
            super::super::options::Switched::Now
        );
        assert_eq!(super::super::current_option(&state().sessions[&key1].options, "model").as_deref(), Some("opus"));

        // Part B (PR #505 review #13): Keep a real parked prompt on s1 behind permission rpc 62
        // while s2 STILL has `dispatch_idle = true` + a queued prompt. Withdrawing s1's permission
        // must actually deliver s1's prompt via `schedule_idle_recheck(&key1)` without waking s2!
        let msg1b = make_as(crate::acp::by_codealong("Parked prompt on s1"), Some(QueueAuthor::Codealong));
        super::super::set(&key1, |h| {
            h.permissions.push(super::super::Permission {
                rpc: serde_json::json!(62),
                tool_call: "tc-62".into(),
                label: "Approve s1".into(),
                input: None,
                options: vec![super::super::Offered { id: "allow".into(), kind: "allow_once".into(), name: "Allow".into() }],
                plan: false,
                answering: false,
                asked_at: 2000,
                form: None,
                link: None,
            });
            h.queue.push(msg1b);
        });
        flush_queued(ag.clone(), key1.clone());
        assert!(super::super::handover::has_waiting_idle_dispatch(&key1));

        super::super::permissions::on_withdrawn(acct, &ag.client, &serde_json::json!(62));
        super::super::tests::wait_until("s1 parked prompt delivered after s1 permission withdrawal", 5, || {
            !state().sessions[&key1].running && std::fs::read_to_string(&log).is_ok_and(|s| s.contains("Parked prompt on s1"))
        });
        std::thread::sleep(std::time::Duration::from_millis(80));
        let log_txt = std::fs::read_to_string(&log).unwrap();
        assert!(!log_txt.contains("Sibling prompt staying idle"), "withdrawing s1's permission must NOT dispatch sibling s2: {log_txt}");
        assert_eq!(state().sessions[&key2].queue.len(), 1, "sibling s2 prompt must stay queued");

        drop(ag);
        state().sessions.remove(&key2);
        super::super::tests::cleanup_session(acct, &key1, &dir);
    }

    /// PR #505 review #3: If a permission opens while `session/resume` is in flight AFTER
    /// `send_held` already passed `Begin::Start`, `mark_starting_in_flight` / the prompt write gate
    /// must NOT send `session/prompt`; instead the held prompt is re-parked with its original ID
    /// and priority and runs once the permission withdraws.
    #[test]
    fn permission_opening_during_resume_after_send_held_begin_reparks_without_writing_prompt() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-505-perm-during-resume-reparks-held";
        let dir = crate::store::test_dir(acct);
        let key = super::super::key_of(Harness::Antigravity, acct, "s1");

        let saw_resume = dir.join("saw_resume");
        let resume_gate = dir.join("resume.gate");
        let log = dir.join("resume-perm.log");
        let script = format!(
            r#"
parent=$$
while IFS= read -r line; do
    id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p')
    case "$line" in
        *'"method":"session/resume"'*)
            printf 'RESUME\n' >> '{log}'
            : > '{saw}'
            (
                while [ ! -f '{gate}' ] && kill -0 "$parent" 2>/dev/null; do sleep 0.02; done
                echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":[]}}}}"
            ) &
            ;;
        *'"method":"session/prompt"'*)
            printf 'PROMPT:%s\n' "$line" >> '{log}'
            echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
            ;;
    esac
done
"#,
            log = log.display(),
            saw = saw_resume.display(),
            gate = resume_gate.display(),
        );
        let ag = super::super::tests::stand_in(acct, &script, &dir);
        *ag.caps.lock().unwrap() = serde_json::json!({ "sessionCapabilities": { "resume": {} } });

        let msg = make_as(crate::acp::by_codealong("Held prompt reparked on resume permission"), Some(QueueAuthor::Codealong));
        let orig_id = msg.id.clone();
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: false,
                held: false,
                priority_next: vec![msg.into()],
                ..Default::default()
            },
        );

        let a_cfg = super::super::tests::test_account(acct, "antigravity");
        assert!(super::super::handover::dispatch_idle_session(&key, Some(true), Some(Box::new(move |_, _| Ok(a_cfg.clone())))));
        super::super::tests::wait_until("session/resume in flight after Begin::Start", 5, || {
            saw_resume.exists() && state().sessions[&key].running && state().sessions[&key].starting_prompt.is_some()
        });

        // A permission opens on the adapter while `session/resume` is still awaiting its reply!
        super::super::set(&key, |h| {
            h.permissions.push(super::super::Permission {
                rpc: serde_json::json!(88),
                tool_call: "tc-88".into(),
                label: "Approve during resume".into(),
                input: None,
                options: vec![super::super::Offered { id: "allow".into(), kind: "allow_once".into(), name: "Allow".into() }],
                plan: false,
                answering: false,
                asked_at: 2000,
                form: None,
                link: None,
            });
            h.sync_prompt_blocked();
        });

        // Release `session/resume`: prompt must NOT be written; it must be re-parked with original ID & priority!
        std::fs::write(&resume_gate, "go").unwrap();
        super::super::tests::wait_until("held prompt reparked instead of written", 5, || {
            let st = state();
            st.sessions.get(&key).is_some_and(|h| {
                !h.running
                    && h.starting_prompt.is_none()
                    && h.priority_next.iter().any(|m| m.id == orig_id)
                    && super::super::handover::has_waiting_idle_dispatch(&key)
            })
        });
        std::thread::sleep(std::time::Duration::from_millis(80));
        let log_before = std::fs::read_to_string(&log).unwrap();
        assert!(!log_before.contains("PROMPT:"), "held prompt must NOT be written while permission is open: {log_before}");

        // Withdraw permission -> re-parked prompt now dispatches once!
        super::super::permissions::on_withdrawn(acct, &ag.client, &serde_json::json!(88));
        super::super::tests::wait_until("reparked prompt delivered after withdrawal", 5, || {
            !state().sessions[&key].running
                && std::fs::read_to_string(&log).is_ok_and(|l| l.contains("Held prompt reparked on resume permission"))
        });
        let prompts: Vec<_> = std::fs::read_to_string(&log).unwrap().lines().filter(|l| l.starts_with("PROMPT:")).map(str::to_string).collect();
        assert_eq!(prompts.len(), 1, "expected exactly one PROMPT after withdrawal: {prompts:?}");
        drop(ag);
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    /// PR #505 review #10: `reconcile_after_prompt_switch` treats a non-superseded prompt still in
    /// `h.steer_recovery` as live (keeping its `after_prompt_switch` bound to it when an unrelated
    /// queue change runs), and promotes the bound switch once that recovery prompt is marked superseded.
    #[test]
    fn reconcile_after_prompt_switch_preserves_slot_bound_to_live_steer_recovery() {
        let acct = "test-505-reconcile-keeps-live-steer-recovery";
        let dir = crate::store::test_dir(acct);
        let key = super::super::key_of(Harness::Antigravity, acct, "s1");

        let prompt_a = make_as(
            crate::acp::by_codealong("Codex reviewed your pull request #88 “PR A” (https://github.com/codealong/codealong/pull/88) at 1111111, as gwen has another agent review the pull requests their sessions open. Its review is in [a.md](files/a/a.md)."),
            Some(QueueAuthor::Codealong),
        );
        let a_id = prompt_a.id.clone();
        let review_b1 = make_as(
            crate::acp::by_codealong("Codex reviewed your pull request #89 “PR B” (https://github.com/codealong/codealong/pull/89) at 2222222, as gwen has another agent review the pull requests their sessions open. Its review is in [b1.md](files/b/b1.md)."),
            Some(QueueAuthor::Codealong),
        );
        let review_b2_text = crate::acp::by_codealong("Codex reviewed your pull request #89 “PR B” (https://github.com/codealong/codealong/pull/89) at 3333333, as gwen has another agent review the pull requests their sessions open. Its review is in [b2.md](files/b/b2.md).");

        let rec = Arc::new(std::sync::Mutex::new(super::super::steer::HandoffRecovery {
            queued: Some((prompt_a, Vec::new(), Vec::new())),
            superseded: false,
            ..Default::default()
        }));
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                running: true,
                since: 1000,
                queue: vec![review_b1],
                steer_recovery: Some((super::super::Claim::default(), Arc::clone(&rec))),
                after_prompt_switch: super::super::options::AfterPromptSwitch::from_slots(
                    Some(super::super::options::BoundSwitch { prompt_id: a_id.clone(), value: "sonnet".into(), seq: 0 }),
                    None,
                ),
                ..Default::default()
            },
        );

        let sync = lock_turn_sync();
        // Superseding unrelated PR #89 review triggers `reconcile_after_prompt_switch`: prompt A in
        // `h.steer_recovery` is still alive, so its bound switch MUST stay bound to `a_id`!
        let _ = enqueue_running(&sync, &key, review_b2_text, Some(QueueAuthor::Codealong), None).unwrap();
        {
            let h = &state().sessions[&key];
            assert_eq!(h.pending_model, None, "live prompt in steer_recovery must not prematurely promote after_prompt_switch");
            assert_eq!(
                h.after_prompt_switch.as_ref().and_then(|a| a.model_target()),
                Some((a_id.as_str(), "sonnet"))
            );
        }

        // Now supersede PR #88 review in `h.steer_recovery` -> bound switch MUST promote to `pending_model`!
        let review_a2_text = crate::acp::by_codealong("Codex reviewed your pull request #88 “PR A” (https://github.com/codealong/codealong/pull/88) at 4444444, as gwen has another agent review the pull requests their sessions open. Its review is in [a2.md](files/a/a2.md).");
        let _ = enqueue_running(&sync, &key, review_a2_text, Some(QueueAuthor::Codealong), None).unwrap();
        {
            let h = &state().sessions[&key];
            assert!(rec.lock().unwrap().superseded);
            assert_eq!(h.after_prompt_switch, None);
            assert_eq!(h.pending_model.as_deref(), Some("sonnet"));
        }
        drop(sync);
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    /// PR #505 review #11 & PR #509 review #15: Parking a cold idle dispatch behind an open
    /// permission AFTER the first lookup returned an enabled account must NOT freeze a stale
    /// `AccountCfg` snapshot in `IDLE_DISPATCHES`. On permission withdrawal, a SECOND lookup runs,
    /// observes `disabled = true`, and refuses to start the disabled adapter.
    #[test]
    fn cold_idle_dispatch_rechecks_live_account_enabled_after_permission_withdrawal() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-505-cold-dispatch-no-stale-acct-cfg";
        let dir = crate::store::test_dir(acct);
        let key = super::super::key_of(Harness::Antigravity, acct, "s1");

        let log = dir.join("disabled-acct.log");
        let script_path = dir.join("adapter.sh");
        std::fs::write(
            &script_path,
            format!(
                "#!/bin/sh\nprintf 'STARTED\\n' >> '{}'\nexit 0\n",
                log.display()
            ),
        )
        .unwrap();
        let base_cfg = super::super::tests::test_account_with_acp(acct, "antigravity", &format!("sh '{}'", script_path.display()));
        let enabled = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let enabled_lookup = Arc::clone(&enabled);
        let lookup_calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let lookup_calls_c = Arc::clone(&lookup_calls);
        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();

        // Live stand-in only to deliver `on_withdrawn` for permission rpc 71; session is unloaded (`loaded: false`).
        let ag = super::super::tests::stand_in(acct, "while IFS= read -r _; do :; done", &dir);
        let msg = make_as("User prompt parked while account enabled".into(), Some(QueueAuthor::User));
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: false,
                held: false,
                queue: vec![msg],
                ..Default::default()
            },
        );

        // Start cold dispatch with NO permission open yet so lookup #1 ACTUALLY runs and returns an
        // enabled account; open the permission mid-lookup so `claim_cold_work` parks in `Waiting`!
        assert!(super::super::handover::dispatch_idle_session(
            &key,
            None,
            Some(Box::new(move |_, _| {
                let n = lookup_calls_c.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
                if n == 1 {
                    let _ = entered_tx.send(());
                    let _ = release_rx.recv_timeout(std::time::Duration::from_secs(5));
                }
                let mut cfg = base_cfg.clone();
                cfg.disabled = !enabled_lookup.load(std::sync::atomic::Ordering::SeqCst);
                Ok(cfg)
            })),
        ));
        entered_rx.recv_timeout(std::time::Duration::from_secs(5)).expect("first lookup entered");
        super::super::set(&key, |h| {
            h.permissions.push(super::super::Permission {
                rpc: serde_json::json!(71),
                tool_call: "tc-71".into(),
                label: "Approve".into(),
                input: None,
                options: vec![super::super::Offered { id: "allow".into(), kind: "allow_once".into(), name: "Allow".into() }],
                plan: false,
                answering: false,
                asked_at: 1000,
                form: None,
                link: None,
            });
        });
        let _ = release_tx.send(());
        super::super::tests::wait_until("cold claim parked in Waiting after enabled lookup #1", 5, || {
            super::super::handover::has_waiting_idle_dispatch(&key)
        });
        assert_eq!(lookup_calls.load(std::sync::atomic::Ordering::SeqCst), 1);

        // Now disable the account BEFORE withdrawing the permission.
        enabled.store(false, std::sync::atomic::Ordering::SeqCst);
        super::super::permissions::on_withdrawn(acct, &ag.client, &serde_json::json!(71));

        // Cold worker wakes, runs lookup #2, observes `disabled == true`, rejects via `ensure_on()`,
        // and returns the user prompt without starting the disabled adapter!
        super::super::tests::wait_until("disabled account refuses cold dispatch and returns user draft", 5, || {
            let st = state();
            st.sessions.get(&key).is_some_and(|h| {
                !h.running && h.queue.is_empty() && h.returned.len() == 1 && !super::super::handover::has_active_idle_dispatch(&key)
            })
        });
        assert_eq!(lookup_calls.load(std::sync::atomic::Ordering::SeqCst), 2, "must re-run lookup on withdrawal instead of using cached snapshot");
        assert!(!log.exists(), "disabled account adapter must NOT be started");
        drop(ag);
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    /// PR #509 review #3 & #4:
    /// - #4: `Claim::try_send(true)` and `Claim::set_blocked(true)` linearize at one atomic CAS.
    /// - #3: When `try_send(true)` records `Claim::PARKED` and the permission withdraws BEFORE
    ///   `repark_blocked_starting` acquires `state()`, `repark_blocked_starting` still reparks the
    ///   unsent prompt and immediately schedules a wake so the prompt runs instead of stranding in `running`.
    #[test]
    fn claim_try_send_and_set_blocked_linearize_atomically_and_withdrawal_before_repark_wakes() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));

        // Part A (#4): Single-atomic CAS linearization on `Claim`.
        let c1 = Claim::default();
        c1.set_blocked(true);
        assert!(!c1.try_send(true), "held try_send must decline when BLOCKED");
        assert!(c1.is_parked(), "declined held try_send must record PARKED");
        assert!(!c1.is_active_prompt());

        let c2 = Claim::default();
        assert!(c2.try_send(true), "unblocked held try_send must win SENT");
        c2.set_blocked(true);
        assert!(c2.is_active_prompt(), "set_blocked after SENT must not overwrite SENT");
        assert!(!c2.is_parked());

        // Part B (#3): Permission withdraws AFTER `try_send(true)` recorded `PARKED` and BEFORE
        // `repark_blocked_starting` runs -> prompt still reparks AND wakes immediately!
        let acct = "test-509-withdraw-before-repark-wakes";
        let dir = crate::store::test_dir(acct);
        let key = super::super::key_of(Harness::Antigravity, acct, "s1");
        let log = dir.join("repark-wake.log");
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            log.display(),
        );
        let ag = super::super::tests::stand_in(acct, &script, &dir);
        let turn = Claim::default();
        turn.set_blocked(true);
        assert!(!turn.try_send(true));
        assert!(turn.is_parked());

        let msg = make_as(crate::acp::by_codealong("Prompt recovered after early withdrawal"), Some(QueueAuthor::Codealong));
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                running: true,
                turn: Some(turn.clone()),
                starting_prompt: Some(StartingPrompt { msg, claim: Some(turn.clone()), in_flight: true, priority: true, held: true, parts: Vec::new(), deferred_returned: Vec::new() }),
                permissions: vec![super::super::Permission {
                    rpc: serde_json::json!(93),
                    tool_call: "tc-93".into(),
                    label: "Approve".into(),
                    input: None,
                    options: vec![super::super::Offered { id: "allow".into(), kind: "allow_once".into(), name: "Allow".into() }],
                    plan: false,
                    answering: false,
                    asked_at: 1000,
                    form: None,
                    link: None,
                }],
                ..Default::default()
            },
        );

        // Hook withdraws the permission BEFORE `repark_blocked_starting` acquires `state()`.
        let ag_hook = ag.clone();
        set_before_repark_blocked_hook(
            key.clone(),
            Some(Box::new(move || {
                super::super::permissions::on_withdrawn(acct, &ag_hook.client, &serde_json::json!(93));
            })),
        );

        assert!(repark_blocked_starting(&key, &turn, Some(1000)), "PARKED claim must repark even after permission withdrew");
        super::super::tests::wait_until("reparked prompt woke and delivered once", 5, || {
            !state().sessions[&key].running && std::fs::read_to_string(&log).is_ok_and(|l| l.contains("Prompt recovered after early withdrawal"))
        });
        assert_eq!(std::fs::read_to_string(&log).unwrap().lines().count(), 1);
        drop(ag);
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    /// PR #509 review #6, #7, #8:
    /// - #6: Reparking older review A must NOT discard a newer review B for the same PR already in
    ///   `h.queue`, and must promote any switch bound to discarded A.
    /// - #7: Repark atomically persists queue + `TurnMark::Done` via `note_queue_and_turn_locked` so
    ///   `hosted.json` does not retain a stale active turn for an unsent prompt.
    /// - #8: A model selected while held prompt A is starting moves into `after_prompt_switch`
    ///   bound to `A.id` (running AFTER A on retry, not before A).
    #[test]
    fn repark_preserves_newer_review_atomic_turn_done_and_after_prompt_switch_order() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));

        // Part A (#6): Newer review B for same PR survives repark of older review A.
        {
            let acct = "test-509-repark-keeps-newer-review";
            let dir = crate::store::test_dir(acct);
            let key = super::super::key_of(Harness::Antigravity, acct, "s1");

            let review_a = make_as(
                crate::acp::by_codealong("Codex reviewed your pull request #99 “PR” (https://github.com/codealong/codealong/pull/99) at 1111111, as gwen has another agent review the pull requests their sessions open. Its review is in [a.md](files/a/a.md)."),
                Some(QueueAuthor::Codealong),
            );
            let review_b = make_as(
                crate::acp::by_codealong("Codex reviewed your pull request #99 “PR” (https://github.com/codealong/codealong/pull/99) at 2222222, as gwen has another agent review the pull requests their sessions open. Its review is in [b.md](files/b/b.md)."),
                Some(QueueAuthor::Codealong),
            );
            let a_id = review_a.id.clone();
            let b_id = review_b.id.clone();
            let turn = Claim::default();
            turn.set_blocked(true);
            assert!(!turn.try_send(true));

            state().sessions.insert(
                key.clone(),
                Hosted {
                    account: acct.into(),
                    id: "s1".into(),
                    cwd: dir.to_string_lossy().into_owned(),
                    loaded: true,
                    held: true,
                    running: true,
                    turn: Some(turn.clone()),
                    starting_prompt: Some(StartingPrompt { msg: review_a, claim: Some(turn.clone()), in_flight: true, priority: true, held: true, parts: Vec::new(), deferred_returned: Vec::new() }),
                    queue: vec![review_b],
                    after_prompt_switch: super::super::options::AfterPromptSwitch::from_slots(
                        Some(super::super::options::BoundSwitch { prompt_id: a_id, value: "sonnet".into(), seq: 0 }),
                        None,
                    ),
                    permissions: vec![super::super::Permission {
                        rpc: serde_json::json!(95),
                        tool_call: "tc-95".into(),
                        label: "Approve".into(),
                        input: None,
                        options: vec![super::super::Offered { id: "allow".into(), kind: "allow_once".into(), name: "Allow".into() }],
                        plan: false,
                        answering: false,
                        asked_at: 1000,
                        form: None,
                        link: None,
                    }],
                    ..Default::default()
                },
            );

            assert!(repark_blocked_starting(&key, &turn, Some(1000)));
            {
                let h = &state().sessions[&key];
                assert!(h.priority_next.is_empty(), "older review A must be discarded when newer review B is queued");
                assert_eq!(h.queue.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![b_id.as_str()]);
                assert_eq!(h.after_prompt_switch, None, "switch bound to discarded A must promote");
                assert_eq!(h.pending_model.as_deref(), Some("sonnet"));
            }
            super::super::tests::cleanup_session(acct, &key, &dir);
        }

        // Part B (#7 & #8): Atomic queue + TurnMark::Done persistence AND after-prompt switch order.
        {
            let acct = "test-509-repark-atomic-done-and-switch-order";
            let dir = crate::store::test_dir(acct);
            let hosted_path = dir.join("hosted.json");
            let key = super::super::key_of(Harness::Antigravity, acct, "s1");
            let mut rem = super::super::remember::Remembered::new(Harness::Antigravity, acct.into(), "s1".into(), dir.to_string_lossy().into_owned());
            rem.turn = Some(1000);
            super::super::remember::remember_in(&hosted_path, rem).unwrap();

            let log = dir.join("repark-order.log");
            let opts_opus = r#"[{"id":"model","category":"model","currentValue":"opus","options":[{"value":"opus"},{"value":"sonnet"}]}]"#;
            let opts_sonnet = r#"[{"id":"model","category":"model","currentValue":"sonnet","options":[{"value":"opus"},{"value":"sonnet"}]}]"#;
            let script = format!(
                r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"value":"sonnet"'*) printf 'SET:sonnet\n' >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"configOptions\":{}}}}}";; *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
                log.display(),
                opts_sonnet.replace('"', r#"\""#),
                log.display(),
            );
            let ag = super::super::tests::stand_in(acct, &script, &dir);
            let msg_a = make_as(crate::acp::by_codealong("Held prompt A runs before sonnet"), Some(QueueAuthor::Codealong));
            let a_id = msg_a.id.clone();
            let turn = Claim::default();
            turn.set_blocked(true);
            assert!(!turn.try_send(true));

            state().sessions.insert(
                key.clone(),
                Hosted {
                    account: acct.into(),
                    id: "s1".into(),
                    cwd: dir.to_string_lossy().into_owned(),
                    loaded: true,
                    held: true,
                    running: true,
                    since: 1000,
                    turn: Some(turn.clone()),
                    starting_prompt: Some(StartingPrompt { msg: msg_a, claim: Some(turn.clone()), in_flight: true, priority: true, held: true, parts: Vec::new(), deferred_returned: Vec::new() }),
                    // User selected `sonnet` while prompt A was starting (belongs AFTER A!).
                    pending_model: Some("sonnet".into()),
                    options: serde_json::from_str(opts_opus).unwrap(),
                    remembered: true,
                    remembered_file: Some(hosted_path.clone()),
                    permissions: vec![super::super::Permission {
                        rpc: serde_json::json!(96),
                        tool_call: "tc-96".into(),
                        label: "Approve".into(),
                        input: None,
                        options: vec![super::super::Offered { id: "allow".into(), kind: "allow_once".into(), name: "Allow".into() }],
                        plan: false,
                        answering: false,
                        asked_at: 1000,
                        form: None,
                        link: None,
                    }],
                    ..Default::default()
                },
            );

            assert!(repark_blocked_starting(&key, &turn, Some(1000)));
            {
                let h = &state().sessions[&key];
                assert_eq!(h.pending_model, None, "switch selected during A startup must move to after_prompt_switch");
                assert_eq!(h.after_prompt_switch.as_ref().and_then(|a| a.model_target()), Some((a_id.as_str(), "sonnet")));
            }
            let disk = super::super::remember::load_remembered_in(&hosted_path, 2000);
            assert_eq!(disk[0].turn, None, "atomic repark must clear active turn on hosted.json");
            assert_eq!(disk[0].queue.len(), 1, "atomic repark must persist reparked prompt on hosted.json");

            // Withdraw permission -> A runs FIRST on opus, THEN `SET:sonnet` applies AFTER A!
            super::super::permissions::on_withdrawn(acct, &ag.client, &serde_json::json!(96));
            super::super::tests::wait_until("A ran then sonnet applied", 5, || {
                !state().sessions[&key].running && std::fs::read_to_string(&log).is_ok_and(|s| s.lines().count() >= 2)
            });
            let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
            assert_eq!(lines.len(), 2, "expected PROMPT(A) then SET:sonnet: {lines:?}");
            assert!(lines[0].contains("Held prompt A runs before sonnet"), "A must run before sonnet: {lines:?}");
            assert_eq!(lines[1], "SET:sonnet");
            drop(ag);
            super::super::tests::cleanup_session(acct, &key, &dir);
        }
    }

    /// PR #514 review #1: Stop arriving after `Claim::try_send(true)` records `PARKED` and before
    /// `repark_blocked_starting` acquires `state()` must claim the parked prompt atomically,
    /// write zero `session/prompt` RPCs, and return exactly one user draft.
    #[test]
    fn stop_claims_parked_prompt_before_repark_returns_single_draft_and_writes_zero_prompts() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-514-stop-claims-parked";
        let dir = crate::store::test_dir(acct);
        let key = super::super::key_of(Harness::Antigravity, acct, "s1");

        let log = dir.join("stop-parked.log");
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            log.display(),
        );
        let ag = super::super::tests::stand_in(acct, &script, &dir);
        let user_msg = make_as("User draft stopped while parked".into(), Some(QueueAuthor::User));
        let turn = Claim::default();
        turn.set_blocked(true);
        assert!(!turn.try_send(true), "blocked held claim must transition WAITING -> PARKED");
        assert!(turn.is_parked());

        state().sessions.insert(
            key.clone(),
            Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                held: true,
                running: true,
                turn: Some(turn.clone()),
                starting_prompt: Some(StartingPrompt { msg: user_msg, claim: Some(turn.clone()), in_flight: true, priority: true, held: true, parts: Vec::new(), deferred_returned: Vec::new() }),
                permissions: vec![super::super::Permission {
                    rpc: serde_json::json!(97),
                    tool_call: "tc-97".into(),
                    label: "Approve".into(),
                    input: None,
                    options: vec![super::super::Offered { id: "allow".into(), kind: "allow_once".into(), name: "Allow".into() }],
                    plan: false,
                    answering: false,
                    asked_at: 1000,
                    form: None,
                    link: None,
                }],
                ..Default::default()
            },
        );

        // Stop arrives in the exact window after `PARKED` is recorded and before repark locks `state()`.
        let key_hook = key.clone();
        set_before_repark_blocked_hook(
            key.clone(),
            Some(Box::new(move || {
                super::super::cancel(&key_hook).unwrap();
            })),
        );

        assert!(!repark_blocked_starting(&key, &turn, Some(1000)), "Stop already claimed the parked prompt");
        std::thread::sleep(std::time::Duration::from_millis(80));
        assert!(!log.exists(), "stopped parked prompt must write zero session/prompt RPCs");
        {
            let h = &state().sessions[&key];
            assert!(!h.running);
            assert!(h.starting_prompt.is_none());
            assert!(h.queue.is_empty() && h.priority_next.is_empty());
            assert_eq!(h.returned.len(), 1, "must return exactly one user draft: {:?}", h.returned);
            assert_eq!(h.returned[0].text, "User draft stopped while parked");
        }
        drop(ag);
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    /// PR #514 review #2: When a reparked `StartingPrompt` was a coalesced Codealong batch `[A, B]`
    /// and a newer review `A'` arrives before repark, only `A` is discarded; `B` and `A'` are
    /// each delivered once when the blocker clears.
    #[test]
    fn repark_batched_starting_prompt_drops_only_superseded_review_and_delivers_sibling_and_newer_review_once() {
        let _ = super::super::NOTIFY.set(Box::new(|_| {}));
        let acct = "test-514-repark-batch-constituents";
        let dir = crate::store::test_dir(acct);
        let key = super::super::key_of(Harness::Antigravity, acct, "s1");

        let log = dir.join("batch-repark.log");
        let script = format!(
            r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/^{{"id":\([0-9]*\),.*/\1/p'); case "$line" in *'"method":"session/prompt"'*) printf 'PROMPT:%s\n' "$line" >> '{}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}";; esac; done"#,
            log.display(),
        );
        let ag = super::super::tests::stand_in(acct, &script, &dir);

        let review_a_old = make_as(
            crate::acp::by_codealong("Codex reviewed your pull request #123 “PR” (https://github.com/codealong/codealong/pull/123) at 1111111, as gwen has another agent review the pull requests their sessions open. Its review is in [old.md](files/a/old.md)."),
            Some(QueueAuthor::Codealong),
        );
        let sibling_b = make_as(crate::acp::by_codealong("Sibling notice B must survive repark"), Some(QueueAuthor::Codealong));
        let review_a_new = make_as(
            crate::acp::by_codealong("Codex reviewed your pull request #123 “PR” (https://github.com/codealong/codealong/pull/123) at 2222222, as gwen has another agent review the pull requests their sessions open. Its review is in [new.md](files/a/new.md)."),
            Some(QueueAuthor::Codealong),
        );

        let turn = Claim::default();
        let mut h = Hosted {
            account: acct.into(),
            id: "s1".into(),
            cwd: dir.to_string_lossy().into_owned(),
            loaded: true,
            held: true,
            running: true,
            turn: Some(turn.clone()),
            queue: vec![review_a_old, sibling_b],
            ..Default::default()
        };
        let batched = take_next_for(&mut h, Some(turn.clone())).expect("batch dequeued");
        assert!(batched.contains("1111111") && batched.contains("Sibling notice B must survive repark"));
        assert_eq!(h.starting_prompt.as_ref().unwrap().parts.len(), 2);

        // Newer review A' arrives and an out-of-turn permission blocks `try_send(true)` into `PARKED`.
        h.queue.push(review_a_new);
        h.permissions.push(super::super::Permission {
            rpc: serde_json::json!(98),
            tool_call: "tc-98".into(),
            label: "Approve".into(),
            input: None,
            options: vec![super::super::Offered { id: "allow".into(), kind: "allow_once".into(), name: "Allow".into() }],
            plan: false,
            answering: false,
            asked_at: 1000,
            form: None,
            link: None,
        });
        h.sync_prompt_blocked();
        assert!(!turn.try_send(true));
        state().sessions.insert(key.clone(), h);

        assert!(repark_blocked_starting(&key, &turn, Some(1000)));
        {
            let h = &state().sessions[&key];
            assert_eq!(h.queue.len(), 2, "sibling B and newer review A' must both remain queued: {:?}", h.queue);
            assert!(h.queue[0].text.contains("Sibling notice B must survive repark"));
            assert!(h.queue[1].text.contains("2222222"));
        }

        // Withdraw permission -> B and A' are each delivered once; old A (1111111) never delivered!
        super::super::permissions::on_withdrawn(acct, &ag.client, &serde_json::json!(98));
        super::super::tests::wait_until("B and newer A delivered", 5, || {
            !state().sessions[&key].running
                && std::fs::read_to_string(&log).is_ok_and(|s| s.contains("Sibling notice B must survive repark") && s.contains("2222222"))
        });
        let content = std::fs::read_to_string(&log).unwrap();
        assert!(!content.contains("1111111"), "superseded old review A must not be delivered: {content}");
        assert_eq!(content.matches("Sibling notice B must survive repark").count(), 1);
        assert_eq!(content.matches("2222222").count(), 1);
        drop(ag);
        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    #[test]
    fn review_pr_head_extracts_codealong_own_reviews_and_ignores_user_edited_held_and_batches() {
        let pr = sample_pr("northwind/atlas", 639);
        let back = crate::autoreview::back_message(&pr, "88fe6ad1111111", "Codex, gpt-6.2-astra", "gwen", "[r.md](files/a/r.md)", 1);
        let entry = make_as(crate::acp::by_codealong(&back), Some(QueueAuthor::Codealong));
        assert_eq!(review_pr_head(&entry), Some((pr.url.clone(), "88fe6ad".into())));

        // Resumed-to-tell wrapper still resolves to the underlying PR review.
        let resumed = make_as(crate::acp::by_codealong(&format!("{}\n\n{back}", crate::send::RESUMED_TO_TELL)), Some(QueueAuthor::Codealong));
        assert_eq!(review_pr_head(&resumed), Some((pr.url.clone(), "88fe6ad".into())));

        // User-edited copy retaining the Codealong byline must NOT be auto-evicted.
        let edited = make_as(crate::acp::by_codealong(&back), Some(QueueAuthor::User));
        assert_eq!(review_pr_head(&edited), None);

        // Agent message, held notice, and coalesced batch return None.
        let agent = make_as(crate::acp::by_codealong(&back), Some(QueueAuthor::Agent));
        assert_eq!(review_pr_head(&agent), None);
        let held = make_as(crate::acp::by_codealong(&crate::autoreview::held_message(&pr, "88fe6ad", "gwen", 6)), Some(QueueAuthor::Codealong));
        assert_eq!(review_pr_head(&held), None);
        let batch = make_as(format_batch(&[&back, "Another notice."]), Some(QueueAuthor::Codealong));
        assert_eq!(review_pr_head(&batch), None);
    }

    #[test]
    fn drop_stale_reviews_removes_stale_entries_persists_hosted_json_and_marks_steering_superseded() {
        let acct = "test-drop-stale-reviews";
        let key = format!("antigravity:{acct}:s1");
        let dir = crate::store::test_dir("acp-drop-stale");
        let hosted_path = dir.join("hosted.json");

        let pr_stale = sample_pr("northwind/atlas", 639);
        let pr_fresh = sample_pr("northwind/atlas", 640);
        let pr_steer = sample_pr("northwind/atlas", 641);
        let stale_body = crate::autoreview::back_message(&pr_stale, "88fe6ad1111111", "Codex, gpt-6.2-astra", "gwen", "[r639.md](files/a/r639.md)", 1);
        let fresh_body = crate::autoreview::back_message(&pr_fresh, "15ba3e61111111", "Codex, gpt-6.2-astra", "gwen", "[r640.md](files/a/r640.md)", 1);
        let steer_body = crate::autoreview::back_message(&pr_steer, "deadbee1111111", "Codex, gpt-6.2-astra", "gwen", "[r641.md](files/a/r641.md)", 1);

        let user_msg = make_as("Please check this next.".into(), Some(QueueAuthor::User));
        let stale_q = make_as(crate::acp::by_codealong(&stale_body), Some(QueueAuthor::Codealong));
        let fresh_q = make_as(crate::acp::by_codealong(&fresh_body), Some(QueueAuthor::Codealong));
        let stale_prio = make_as(crate::acp::by_codealong(&stale_body), Some(QueueAuthor::Codealong));
        let steer_msg = make_as(crate::acp::by_codealong(&steer_body), Some(QueueAuthor::Codealong));

        {
            let mut h = Hosted {
                account: acct.into(),
                id: "s1".into(),
                cwd: dir.to_string_lossy().into_owned(),
                loaded: true,
                running: true,
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                queue: vec![user_msg.clone(), stale_q.clone(), fresh_q.clone()],
                priority_next: vec![stale_prio.clone()],
                steering: Some(super::super::steer::SteerClaim::new(steer_msg.clone(), Vec::new(), Vec::new())),
                ..Default::default()
            };
            h.queue_gen = 5;
            state().sessions.insert(key.clone(), h);
        }

        let refs = queued_review_refs();
        assert!(refs.contains(&(pr_stale.url.clone(), "88fe6ad".into())));
        assert!(refs.contains(&(pr_fresh.url.clone(), "15ba3e6".into())));
        assert!(refs.contains(&(pr_steer.url.clone(), "deadbee".into())));

        let mut stale = HashSet::new();
        stale.insert((pr_stale.url.clone(), "88fe6ad".into()));
        stale.insert((pr_steer.url.clone(), "deadbee".into()));

        // During handover, drop_stale_reviews refuses to mutate live state.
        {
            let _ho = super::super::handover::enter_handing_over_account_for_test(acct);
            assert_eq!(drop_stale_reviews(&stale), 0);
            assert_eq!(state().sessions[&key].queue.len(), 3);
        }

        let dropped = drop_stale_reviews(&stale);
        assert_eq!(dropped, 3, "should drop queue item, priority_next item, and supersede steering");
        {
            let h = &state().sessions[&key];
            assert_eq!(h.queue.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![user_msg.id.as_str(), fresh_q.id.as_str()]);
            assert!(h.priority_next.is_empty());
            assert!(h.steering.as_ref().is_some_and(|sc| sc.superseded));
            assert_eq!(h.queue_gen, 6);
        }
        // `hosted.json` reflects the evicted queue (user + fresh review only; stale + superseded steer gone).
        let on_disk: Vec<super::super::Remembered> = crate::store::read_or_default(&hosted_path);
        assert_eq!(on_disk.len(), 1);
        assert_eq!(on_disk[0].queue.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec![user_msg.id.as_str(), fresh_q.id.as_str()]);
        assert!(on_disk[0].priority_next_ids.is_empty());

        // Calling again with the same stale set is a no-op.
        assert_eq!(drop_stale_reviews(&stale), 0);

        super::super::tests::cleanup_session(acct, &key, &dir);
    }

    /// Passive background waits (`Session::waits_in_background`, e.g. a Claude Monitor or background
    /// shell after `end_turn`) must clear `autonomous_busy` and drain queued prompts (such as an
    /// urgent PR review), while still tracking `background_waiting` so stale adapters aren't retired
    /// out from under the running background task.
    #[test]
    fn passive_background_wait_clears_autonomous_busy_and_drains_queued_review_while_protecting_stale_adapter() {
        super::super::init(|_| {});
        let acct = "test-bg-wait-drains-queue";
        let key = format!("claude:{acct}:s1");
        let dir = crate::store::test_dir("acp-bg-wait");
        let log = dir.join("prompt.log");
        let script = format!(
            r#"while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"method":"session/prompt"'*)
      printf 'PROMPT:%s\n' "$line" >> '{}'
      echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}"
      ;;
  esac
done"#,
            log.display(),
        );
        let ag = super::super::tests::stand_in(acct, &script, &dir);
        let pr = sample_pr("northwind/atlas", 638);
        let review_text = crate::acp::by_codealong(&crate::autoreview::back_message(&pr, "15ba3e6", "Codex, gpt-6.2-astra", "gwen", "[r.md](files/a/r.md)", 1));
        let queued = make_as(review_text, Some(QueueAuthor::Codealong));

        {
            let mut st = state();
            st.sessions.insert(
                key.clone(),
                Hosted {
                    account: acct.into(),
                    id: "s1".into(),
                    cwd: dir.to_string_lossy().into_owned(),
                    loaded: true,
                    held: true,
                    running: false,
                    autonomous_busy: true,
                    autonomous_at: 1_000,
                    dispatch_idle: true,
                    queue: vec![queued],
                    ..Default::default()
                },
            );
        }
        // Register parked idle dispatch as `run_turn_loop` does when `promo_blocked` saw `autonomous_busy`.
        let acct_cfg = super::super::tests::test_account(acct, "claude");
        assert!(!super::super::handover::dispatch_idle_session(&key, Some(true), Some(Box::new(move |_, _| Ok(acct_cfg.clone())))));
        assert!(super::super::handover::has_waiting_idle_dispatch(&key));
        assert!(state().sessions[&key].autonomous_busy);
        assert!(!log.exists(), "queued review must stay parked while autonomous_busy is true");

        // An active autonomous turn (Working with no left_running) keeps autonomous_busy true.
        let mut active_turn = crate::fixtures::session(&key);
        active_turn.status = crate::model::Status::Working;
        super::super::overlay_at(&mut active_turn, 1_500, 1_500);
        assert!(state().sessions[&key].autonomous_busy);
        assert!(!state().sessions[&key].background_waiting);
        assert!(!log.exists(), "active autonomous turn must still block queued review");

        // Once the turn ends and only a background Monitor/shell remains (`waits_in_background`),
        // `overlay_at` clears `autonomous_busy`, sets `background_waiting`, and drains the queued review.
        let mut bg_wait = crate::fixtures::session(&key);
        bg_wait.status = crate::model::Status::Working;
        bg_wait.background = Some("gh pr view 638".into());
        assert!(bg_wait.waits_in_background());
        super::super::overlay_at(&mut bg_wait, 2_000, 2_000);
        assert!(!state().sessions[&key].autonomous_busy, "passive background wait must clear autonomous_busy");
        assert!(state().sessions[&key].background_waiting, "passive background wait must set background_waiting");

        super::super::tests::wait_until("queued review drained while waiting on background Monitor", 5, || {
            !state().sessions[&key].running && std::fs::read_to_string(&log).is_ok_and(|s| s.contains("15ba3e6"))
        });

        // While `background_waiting` is still true, a capability-stale adapter must NOT be retired.
        assert!(state().sessions[&key].background_waiting);
        let stale_ag = Arc::new(Agent {
            account: acct.into(),
            who: None,
            packages: None,
            told: Some(serde_json::json!({ "old": true })),
            client: {
                let cmd = super::super::tests::stand_in_sh(&script);
                let rpc_log = std::fs::File::create(dir.join("stale.log")).unwrap();
                crate::rpc::Client::spawn_grouped(cmd, crate::rpc::Stderr::Log(rpc_log), crate::rpc::Wire::JsonRpc2, |_, _| {}).unwrap()
            },
            caps: std::sync::Mutex::new(serde_json::Value::Null),
            leases: std::sync::atomic::AtomicUsize::new(0),
        });
        let stale_pid = stale_ag.client.pid();
        state().agents.insert(acct.into(), stale_ag);
        drop(ag);
        assert!(!super::super::retire_if_stale(acct), "stale adapter must stay alive while session waits on background task");
        assert!(state().agents.contains_key(acct));
        assert!(crate::procs::pid_alive(stale_pid));

        // After 15+ minutes quiet, Claude can report `Idle` while `s.background` still names a live
        // command (`!waits_in_background()`, `left_running()`): the stale adapter must STILL stay alive.
        let mut quiet_bg = crate::fixtures::session(&key);
        quiet_bg.status = crate::model::Status::Idle;
        quiet_bg.background = Some("gh pr view 638".into());
        assert!(!quiet_bg.waits_in_background() && quiet_bg.left_running());
        super::super::overlay_at(&mut quiet_bg, 2_500, 2_500);
        assert!(state().sessions[&key].background_waiting, "quiet Idle scan with live background command must keep background_waiting");
        assert!(!super::super::retire_if_stale(acct), "stale adapter must stay alive through quiet Idle scan while background command runs");
        assert!(state().agents.contains_key(acct));
        assert!(crate::procs::pid_alive(stale_pid));

        // Once the background Monitor/shell finishes (`background = None`), `overlay_at` clears `background_waiting` and retires the stale adapter.
        let mut done_bg = crate::fixtures::session(&key);
        done_bg.status = crate::model::Status::Idle;
        super::super::overlay_at(&mut done_bg, 3_000, 3_000);
        assert!(!state().sessions[&key].background_waiting);
        assert!(!state().agents.contains_key(acct), "stale adapter should retire once background wait ends");
        super::super::tests::wait_until("retired stale adapter exited", 5, || !crate::procs::pid_alive(stale_pid));
        super::super::tests::cleanup_session(acct, &key, &dir);
    }
}
