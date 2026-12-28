//! Persistence for hosted ACP sessions (`hosted.json`): remembered sessions, turn markers
//! (`note_turn`, `sync_turn`), and updated fallback working directories (`note_cwd`).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};

use super::{key_of, queue, release, state, Claim, HeldPrompt, Hosted};
use crate::config;
use crate::model::{Harness, QueuedMessage};
use crate::store;
use crate::util::now_ms;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub(super) struct Remembered {
    pub(super) harness: Harness,
    pub(super) account: String,
    pub(super) id: String,
    pub(super) cwd: String,
    /// When its running turn began, while it runs (`note_turn`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) turn: Option<i64>,
    /// When a paused/cancelled turn began (for turn ordering in `note_turn_in`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) paused_turn: Option<i64>,
    /// When that turn paused, was cancelled, or died (`apply_hosted_status` suppresses only turns at/before this).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) paused_at: Option<i64>,
    /// Set by builds that record `paused_turn` explicitly; absent on legacy entries that only cleared `turn`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) tracks_pause: bool,
    /// Prompts queued behind a running turn, kept across crashes so they aren't lost (`note_queue`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) queue: Vec<HeldPrompt>,
    /// Legacy field kept for deserializing rows written by PR #382; always written empty now so
    /// every runnable prompt stays in `queue` for cold-rollback compatibility and priority is
    /// carried by `priority_next_ids`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) priority_next: Vec<HeldPrompt>,
    /// IDs within `queue` explicitly claimed via Send now after a settling turn returned
    /// `promptRequired`, reconstructed into `Hosted::priority_next` on cold recovery while older
    /// builds still read every runnable prompt from `queue` without losing or duplicating it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) priority_next_ids: Vec<String>,
    /// A queued prompt committed right before `session/prompt` was written to the adapter pipe.
    /// On a cold restart where this is still present, delivery to the adapter is uncertain: it
    /// returns to the reply box (if user-authored) instead of auto-re-executing in `queue`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) in_flight: Option<HeldPrompt>,
    /// Unsent user prompts returned to the reply box after a stop or error (`note_queue`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) returned: Vec<QueuedMessage>,
    /// Codealong auto-accepts this session's tool-call permission requests (`allow_once`) on the
    /// user's behalf (`acp::set_accept_all`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) accept_all: bool,
    /// The mode it was last switched to (`modes.rs`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) mode: Option<super::modes::Picked>,
}

impl Remembered {
    pub(super) fn new(harness: Harness, account: String, id: String, cwd: String) -> Self {
        Self { harness, account, id, cwd, turn: None, paused_turn: None, paused_at: None, tracks_pause: true, queue: Vec::new(), priority_next: Vec::new(), priority_next_ids: Vec::new(), in_flight: None, returned: Vec::new(), accept_all: false, mode: None }
    }

    fn needs_migration(&self) -> bool {
        !self.tracks_pause || (self.turn.is_some() && self.paused_turn.is_some()) || (self.paused_turn.is_some() && self.paused_at.is_none())
    }

    /// Resolves any conflicting `turn` / `paused_turn` markers by timestamp order and records a
    /// fixed `paused_at` boundary once for legacy entries so later server restarts do not keep
    /// advancing the suppression window.
    fn normalize(&mut self, now: i64) -> bool {
        let (to_turn, to_paused, to_at) = if self.paused_turn.is_some_and(|p| self.turn.is_none_or(|t| p >= t)) {
            (None, self.paused_turn, self.paused_at.or(Some(now)))
        } else if self.turn.is_some() {
            (self.turn, None, None)
        } else {
            let at = self.paused_at.or_else(|| (!self.tracks_pause).then_some(now));
            (None, None, at)
        };
        let changed = self.turn != to_turn || self.paused_turn != to_paused || self.paused_at != to_at || !self.tracks_pause;
        (self.turn, self.paused_turn, self.paused_at, self.tracks_pause) = (to_turn, to_paused, to_at, true);
        changed
    }

    pub(super) fn into_hosted(mut self, now: i64) -> Hosted {
        self.normalize(now);
        let note_seq = self.turn.max(self.paused_turn).unwrap_or(0);
        let mut returned = self.returned;
        // Legacy parent-build rows (`d08a89973`) could hold an uncertain prompt in `in_flight`
        // alongside later Stop-drained prompts in `returned`: merge it in FIFO order using
        // `(at, queue_seq)` so equal millisecond timestamps with distinct IDs restore `[A, B]`
        // and never duplicate an entry already present in `returned`.
        if let Some(uncertain) = self.in_flight {
            if queue::is_user(&uncertain) && !returned.iter().any(|m| m.id == uncertain.id) {
                let key_u = (uncertain.at, queue_seq(&uncertain.id));
                let pos = returned.iter().position(|m| (m.at, queue_seq(&m.id)) > key_u).unwrap_or(returned.len());
                returned.insert(pos, uncertain.into_wire());
            }
        }
        // If a turn was cut off, keep queued prompts behind it so `reconnect` (or manual Carry on)
        // runs them in order once the resumed turn finishes; if no turn was running, return any
        // leftover user-authored queued prompts to the reply box instead of leaving them stranded.
        let mut queue = self.queue;
        let priority_next = queue::split_priority_next(self.priority_next, &self.priority_next_ids, &mut queue);
        let (priority_next, queue) = if self.turn.is_some() {
            queue::normalize(&mut queue);
            (priority_next, queue)
        } else {
            // Merge `priority_next` + `queue` into any pre-existing `returned` entries (such as a
            // steered later draft persisted in `returned` while earlier drafts stayed in `queue`)
            // without ever reordering entries that already sit in `priority_next`/`queue` order.
            let mut min_pos = 0;
            for entry in priority_next.into_iter().chain(queue) {
                if queue::is_user(&entry) && !returned.iter().any(|r| r.id == entry.id) {
                    let key_e = (entry.at, queue_seq(&entry.id));
                    let offset = returned[min_pos..].iter().position(|m| (m.at, queue_seq(&m.id)) > key_e).unwrap_or(returned.len() - min_pos);
                    let pos = min_pos + offset;
                    returned.insert(pos, entry.into_wire());
                    min_pos = pos + 1;
                }
            }
            (Vec::new(), Vec::new())
        };
        Hosted { account: self.account, id: self.id, cwd: self.cwd, accept_all: self.accept_all, note_seq, queue, priority_next, returned, remembered: true, cut_off: self.turn, not_cut_off: self.paused_at, ..Default::default() }
    }
}

fn queue_seq(id: &str) -> u64 {
    id.rsplit('-').next().and_then(|s| s.parse().ok()).unwrap_or(u64::MAX)
}

/// How a hosted turn stands in `hosted.json`: actively working, restoring an earlier cut after a
/// proven zero-byte recovery write, paused/cancelled at `at`, or finished.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum TurnMark {
    Active,
    RestoreActive { expected: i64, restore: i64 },
    Paused(i64),
    Done,
}

/// What hosted.json holds, for the error when it doesn't read as that.
pub(super) const WHAT: &str = "a list of the sessions Codealong runs";

pub(super) fn remembered_path() -> PathBuf {
    config::support_dir().join("hosted.json")
}

/// The sessions to pick up again at launch. A file that doesn't parse gives none, and is left
/// as it is (`remember_in`). Persists one-time migration of legacy / conflicting pause markers so
/// their suppression boundary stays fixed across subsequent restarts.
pub(super) fn load_remembered(now: i64) -> Vec<Remembered> {
    if crate::os::in_tests() {
        return Vec::new();
    }
    load_remembered_in(&remembered_path(), now)
}

pub(super) fn load_remembered_in(path: &Path, now: i64) -> Vec<Remembered> {
    let mut all: Vec<Remembered> = store::read_or_default(path);
    if all.iter().any(Remembered::needs_migration) {
        if let Ok(migrated) = store::noted(
            path,
            store::change(path, WHAT, |list: &mut Vec<Remembered>| {
                let mut changed = false;
                for r in list {
                    changed |= r.normalize(now);
                }
                changed
            }),
        ) {
            return migrated;
        }
        for r in &mut all {
            r.normalize(now);
        }
    }
    all
}

pub(super) fn remember(r: Remembered) {
    if crate::os::in_tests() {
        return;
    }
    // Nobody waits on this as a session starts, so a failure is a notice.
    let path = remembered_path();
    let _ = store::noted(&path, remember_in(&path, r));
}

/// Persists `r` to `key`'s `hosted.json` (honoring `Hosted::remembered_file` in tests and never
/// touching this Mac's real `hosted.json` during `cargo test`).
pub(super) fn remember_for(key: &str, r: Remembered) {
    let Some(path) = state().sessions.get(key).and_then(hosted_file_of) else { return };
    let _ = store::noted(&path, remember_in(&path, r));
}

/// Adds a session to hosted.json, under the file's lock: two sessions starting at once on two
/// accounts both land. A file that doesn't parse is an error and is left as it is, since an
/// older build that doesn't know a newer one's harness must not write its own list over it.
pub(super) fn remember_in(path: &Path, r: Remembered) -> Result<()> {
    store::change(path, WHAT, |all: &mut Vec<Remembered>| {
        if all.iter().any(|x| x.harness == r.harness && x.id == r.id && x.account == r.account) {
            return false;
        }
        all.push(r);
        true
    })?;
    Ok(())
}

/// Serializes `hosted.json` turn-marker and queue writes against turn completion and
/// permission/form transitions so overlapping operations always converge to the live state.
/// Lock order is always `TURN_SYNC` -> `state()`, never the reverse.
static TURN_SYNC: Mutex<()> = Mutex::new(());

/// Sessions whose latest committed in-memory queue/returned state failed to persist to
/// `hosted.json` (`try_note_queue_locked` / `try_note_queue_and_turn_locked` /
/// `take_over_recovered_queues`). Retained across server handovers until a subsequent checked
/// write succeeds so neither a write failure during a clean drain nor repeated restarts while
/// `hosted.json` stays unwritable can lose recovered prompts.
static UNFLUSHED_QUEUES: OnceLock<Mutex<HashMap<String, super::handover::HandedRecoveredQueue>>> = OnceLock::new();

fn unflushed_queues() -> &'static Mutex<HashMap<String, super::handover::HandedRecoveredQueue>> {
    UNFLUSHED_QUEUES.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(super) fn record_unflushed_queue(q: super::handover::HandedRecoveredQueue) {
    unflushed_queues().lock().unwrap_or_else(|e| e.into_inner()).insert(q.key.clone(), q);
}

pub(super) fn clear_unflushed_queue(key: &str) {
    unflushed_queues().lock().unwrap_or_else(|e| e.into_inner()).remove(key);
}

pub(super) fn has_unflushed_queues() -> bool {
    !unflushed_queues().lock().unwrap_or_else(|e| e.into_inner()).is_empty()
}

pub(super) fn has_unflushed_queue(key: &str) -> bool {
    unflushed_queues().lock().unwrap_or_else(|e| e.into_inner()).contains_key(key)
}

pub(super) fn is_unflushed_queue_dirty(key: &str) -> bool {
    unflushed_queues().lock().unwrap_or_else(|e| e.into_inner()).get(key).is_some_and(|q| q.queue_dirty)
}

pub(super) fn snapshot_unflushed_queues(pick: impl Fn(&str) -> bool) -> Vec<super::handover::HandedRecoveredQueue> {
    unflushed_queues().lock().unwrap_or_else(|e| e.into_inner()).values().filter(|q| pick(&q.account)).cloned().collect()
}

pub(super) fn pending_turn_mark(key: &str) -> Option<(i64, TurnMark)> {
    unflushed_queues()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(key)
        .and_then(|q| q.pending_turn_mark.or_else(|| q.clear_turn_began.map(|b| (b, TurnMark::Done))))
}

/// Builds a live `HandedRecoveredQueue` snapshot with `dispatch_idle_priority = true` for `key`
/// under `TURN_SYNC`, preserving any existing pending `TurnMark`, separate before-prompt vs
/// after-prompt model/effort switches, and any attempted switch failure note (`turn_switch_err`).
pub(super) fn snapshot_live_idle_dispatch_locked(_sync: &SyncGuard, key: &str) -> Option<super::handover::HandedRecoveredQueue> {
    let existing_mark = pending_turn_mark(key);
    let queue_dirty = is_unflushed_queue_dirty(key);
    let st = state();
    st.sessions.get(key).map(|h| {
        let has_pickup_prompt = h.phase() == super::Phase::PromptTurn && h.starting_prompt.as_ref().is_some_and(|s| !s.in_flight);
        let (model, effort, after_model, after_effort) = if has_pickup_prompt {
            let pickup_id = h.starting_prompt.as_ref().map(|s| s.msg.id.clone());
            let after_m = match h.pending_model.clone() {
                Some(m) => pickup_id.clone().map(|pid| (pid, m.value, m.seq)),
                None => h.after_prompt_switch.as_ref().and_then(|a| a.model_bound.as_ref()).map(|b| (b.prompt_id.clone(), b.value.clone(), b.seq)),
            };
            let after_e = match h.pending_effort.clone() {
                Some(e) => pickup_id.map(|pid| (pid, e.value, e.seq)),
                None => h.after_prompt_switch.as_ref().and_then(|a| a.effort_bound.as_ref()).map(|b| (b.prompt_id.clone(), b.value.clone(), b.seq)),
            };
            (h.inherited_switch.0.clone(), h.inherited_switch.1.clone(), after_m, after_e)
        } else {
            let after = (h.phase() != super::Phase::PromptTurn).then(|| h.after_prompt_switch.as_ref()).flatten();
            let after_m = after.and_then(|a| a.model_bound.as_ref()).map(|b| (b.prompt_id.clone(), b.value.clone(), b.seq));
            let after_e = after.and_then(|a| a.effort_bound.as_ref()).map(|b| (b.prompt_id.clone(), b.value.clone(), b.seq));
            (
                h.pending_model.clone().or_else(|| h.inherited_switch.0.clone()),
                h.pending_effort.clone().or_else(|| h.inherited_switch.1.clone()),
                after_m,
                after_e,
            )
        };
        let mut q = match queue_write_for(key, h, None, None) {
            Some(w) => super::handover::HandedRecoveredQueue::from_queue_write(
                key,
                h.account.clone(),
                h.id.clone(),
                h.cwd.clone(),
                &w,
                existing_mark,
                model,
                effort,
            ),
            None => {
                let mut all_q = Vec::new();
                let mut priority_next_ids: Vec<String> = Vec::new();
                if let Some(sp) = h.starting_prompt.as_ref().filter(|s| !s.in_flight) {
                    all_q.push(sp.msg.clone());
                    if sp.priority {
                        priority_next_ids.push(sp.msg.id.clone());
                    }
                }
                if let Some(sc) = h.steering.as_ref().filter(|s| !s.written && !s.superseded) {
                    if !all_q.iter().any(|e| e.id == sc.msg.id) {
                        all_q.push(sc.msg.clone());
                    }
                    if sc.priority && !priority_next_ids.iter().any(|id| id == &sc.msg.id) {
                        priority_next_ids.push(sc.msg.id.clone());
                    }
                }
                for p in &h.priority_next {
                    if !all_q.iter().any(|e| e.id == p.id) {
                        all_q.push(p.clone());
                    }
                    if !priority_next_ids.iter().any(|id| id == &p.id) {
                        priority_next_ids.push(p.id.clone());
                    }
                }
                for m in &h.queue {
                    if !all_q.iter().any(|e| e.id == m.id) {
                        all_q.push(m.clone());
                    }
                }
                let pending_switch_order = (super::options::OrderedSwitch::seq_of(&model), super::options::OrderedSwitch::seq_of(&effort));
                super::handover::HandedRecoveredQueue {
                    key: key.to_string(),
                    account: h.account.clone(),
                    id: h.id.clone(),
                    cwd: h.cwd.clone(),
                    queue: all_q,
                    priority_next: Vec::new(),
                    priority_next_ids,
                    returned: h.returned.clone(),
                    clear_turn_began: match existing_mark {
                        Some((b, TurnMark::Done)) => Some(b),
                        _ => None,
                    },
                    pending_turn_mark: existing_mark,
                    dispatch_idle_priority: true,
                    pending_model: super::options::OrderedSwitch::wire_value(&model),
                    pending_effort: super::options::OrderedSwitch::wire_value(&effort),
                    pending_switch_order,
                    ..Default::default()
                }
            }
        };
        q.queue_dirty = queue_dirty | h.unflushed_queue;
        let (after_m_id, after_m_val, after_m_seq) = match after_model {
            Some((id, val, seq)) => (Some(id), Some(val), seq),
            None => (None, None, 0),
        };
        let (after_e_id, after_e_val, after_e_seq) = match after_effort {
            Some((id, val, seq)) => (Some(id), Some(val), seq),
            None => (None, None, 0),
        };
        q.after_prompt_model_id = after_m_id;
        q.after_prompt_effort_id = after_e_id;
        q.after_prompt_model = after_m_val;
        q.after_prompt_effort = after_e_val;
        q.after_prompt_order = (after_m_seq, after_e_seq);
        q.fallback_model = h.succeeded_switch.0.clone().filter(|m| q.pending_model.as_deref() != Some(m.as_str()));
        q.fallback_effort = h.succeeded_switch.1.clone().filter(|e| q.pending_effort.as_deref() != Some(e.as_str()));
        q.turn_switch_err = h.turn_switch_err.clone();
        q.dispatch_idle_priority = h.cut_off.is_none() && (super::handover::has_idle_work(h) || super::handover::has_uncommitted_pickup(h));
        q.pending_turn_mark = q.pending_turn_mark.or_else(|| h.cut_off.map(|b| (b, TurnMark::Active)));
        q
    })
}

/// Reconciles any cached `UNFLUSHED_QUEUES` snapshot for `key` with live switch state on `Hosted`
/// under `TURN_SYNC` -> `state()`, preserving any outstanding `pending_turn_mark` / queued /
/// returned state while clearing superseded switches and removing the snapshot when nothing
/// remains to carry across handover.
pub(super) fn reconcile_unflushed_switches_locked(_sync: &SyncGuard, key: &str) {
    let live = {
        let st = state();
        st.sessions.get(key).map(|h| {
            let after = h.after_prompt_switch.as_ref();
            (
                h.pending_model.clone(),
                h.pending_effort.clone(),
                after.and_then(|a| a.model_bound.as_ref()).map(|b| (b.prompt_id.clone(), b.value.clone(), b.seq)),
                after.and_then(|a| a.effort_bound.as_ref()).map(|b| (b.prompt_id.clone(), b.value.clone(), b.seq)),
                h.turn_switch_err.clone(),
                h.dispatch_idle,
                h.unflushed_queue,
            )
        })
    };
    let Some((pending_model, pending_effort, after_model, after_effort, turn_switch_err, dispatch_idle, unflushed_queue)) = live else {
        return;
    };
    let mut map = unflushed_queues().lock().unwrap_or_else(|e| e.into_inner());
    let Some(q) = map.get_mut(key) else { return };
    q.pending_switch_order = (super::options::OrderedSwitch::seq_of(&pending_model), super::options::OrderedSwitch::seq_of(&pending_effort));
    q.pending_model = super::options::OrderedSwitch::wire_value(&pending_model);
    q.pending_effort = super::options::OrderedSwitch::wire_value(&pending_effort);
    let (am_id, am_val, am_seq) = match after_model {
        Some((id, v, seq)) => (Some(id), Some(v), seq),
        None => (None, None, 0),
    };
    let (ae_id, ae_val, ae_seq) = match after_effort {
        Some((id, v, seq)) => (Some(id), Some(v), seq),
        None => (None, None, 0),
    };
    (q.after_prompt_model_id, q.after_prompt_model) = (am_id, am_val);
    (q.after_prompt_effort_id, q.after_prompt_effort) = (ae_id, ae_val);
    q.after_prompt_order = (am_seq, ae_seq);
    q.turn_switch_err = turn_switch_err;
    q.dispatch_idle_priority = dispatch_idle;
    let empty = !unflushed_queue
        && q.queue.is_empty()
        && q.priority_next.is_empty()
        && q.returned.is_empty()
        && q.clear_turn_began.is_none()
        && q.pending_turn_mark.is_none()
        && !q.dispatch_idle_priority
        && q.pending_model.is_none()
        && q.pending_effort.is_none()
        && q.after_prompt_model.is_none()
        && q.after_prompt_effort.is_none()
        && q.turn_switch_err.is_none();
    if empty {
        map.remove(key);
    }
}

/// Marks `key` in `UNFLUSHED_QUEUES` with `dispatch_idle_priority = true` under `TURN_SYNC` so
/// idle runnable prompts (and any queued model/effort switches) on a skipped adapter (`turn: None`
/// on disk) are carried across `exec` and dispatched once on the replacement server, serialized
/// cleanly against concurrent queue edits like `unqueue`.
pub(super) fn mark_idle_priority_dispatch_locked(sync: &SyncGuard, key: &str) {
    if let Some(q) = snapshot_live_idle_dispatch_locked(sync, key) {
        record_unflushed_queue(q);
    }
}

pub(super) struct SyncGuard {
    _guard: std::sync::MutexGuard<'static, ()>,
}

pub(super) fn lock_turn_sync() -> SyncGuard {
    SyncGuard { _guard: TURN_SYNC.lock().unwrap_or_else(|e| e.into_inner()) }
}

pub(super) fn note_turn_locked(_sync: &SyncGuard, key: &str, began: i64, mark: TurnMark) {
    let Some((account, id, path)) = state().sessions.get(key).filter(|h| h.remembered).and_then(|h| Some((h.account.clone(), h.id.clone(), hosted_file_of(h)?))) else { return };
    let _ = store::noted(&path, note_turn_in(&path, &account, &id, began, mark));
}

pub(super) fn hosted_file_of(h: &Hosted) -> Option<PathBuf> {
    #[cfg(test)]
    if let Some(p) = &h.remembered_file {
        return Some(p.clone());
    }
    if crate::os::in_tests() {
        return None;
    }
    let _ = h;
    Some(remembered_path())
}

/// Notes in hosted.json how session `key`'s turn begun at `began` stands (`mark`). A later turn's
/// note stands over an earlier one's, whichever thread gets there first (a turn stopped as it was
/// picked up, followed by another), and an end takes off only its own. Only for a session
/// hosted.json has (`Hosted::remembered`); nothing waits on it, so a failure is a notice.
pub(super) fn note_turn(key: &str, began: i64, mark: TurnMark) {
    let sync = lock_turn_sync();
    note_turn_locked(&sync, key, began, mark);
}

/// Syncs `hosted.json`'s turn marker for `key` to its current in-memory state under `TURN_SYNC`:
/// active iff this exact turn (`h.since == began`) is still running, wasn't cancelled, and has no
/// unanswered permission/form waiting on the user. Ignores stale calls once a turn has ended or a
/// newer turn has begun.
pub(super) fn sync_turn(key: &str, began: i64) {
    let _sync = TURN_SYNC.lock().unwrap_or_else(|e| e.into_inner());
    let Some((account, id, mark, path)) = state().sessions.get(key).filter(|h| h.remembered && h.in_prompt_turn() && h.since == began).and_then(|h| {
        let active = !h.turn.as_ref().is_some_and(Claim::is_cancelled) && h.permissions.iter().all(|p| p.answering);
        let mark = if active { TurnMark::Active } else { TurnMark::Paused(now_ms()) };
        Some((h.account.clone(), h.id.clone(), mark, hosted_file_of(h)?))
    }) else {
        return;
    };
    let _ = store::noted(&path, note_turn_in(&path, &account, &id, began, mark));
}

fn apply_turn_mark(r: &mut Remembered, began: i64, mark: TurnMark) -> bool {
    let latest = r.turn.max(r.paused_turn);
    let (to_turn, to_paused, to_at) = match mark {
        TurnMark::Active if latest.is_some_and(|t| t > began) => (r.turn, r.paused_turn, r.paused_at),
        TurnMark::Active => (Some(began), None, None),
        TurnMark::RestoreActive { expected, .. } if latest.is_some_and(|t| t > expected) => (r.turn, r.paused_turn, r.paused_at),
        TurnMark::RestoreActive { restore, .. } => (Some(restore), None, None),
        TurnMark::Paused(_) if latest.is_some_and(|t| t > began) => (r.turn.filter(|&t| t != began), r.paused_turn, r.paused_at),
        TurnMark::Paused(at) => (None, Some(began), if r.turn.is_none() { r.paused_at.max(Some(at)) } else { Some(at) }),
        TurnMark::Done => {
            let keep_paused = r.paused_turn.filter(|&p| p != began);
            (r.turn.filter(|&t| t != began), keep_paused, r.paused_at.filter(|_| keep_paused.is_some()))
        }
    };
    let changed = r.turn != to_turn || r.paused_turn != to_paused || r.paused_at != to_at || !r.tracks_pause;
    (r.turn, r.paused_turn, r.paused_at, r.tracks_pause) = (to_turn, to_paused, to_at, true);
    changed
}

pub(super) fn note_turn_in(path: &Path, account: &str, id: &str, began: i64, mark: TurnMark) -> Result<()> {
    store::change(path, WHAT, |all: &mut Vec<Remembered>| {
        let Some(r) = all.iter_mut().find(|r| r.account == account && r.id == id) else { return false };
        apply_turn_mark(r, began, mark)
    })?;
    Ok(())
}

/// Syncs `hosted.json`'s `cwd` for `key` to its current in-memory `Hosted::cwd` under
/// `TURN_SYNC`, so overlapping resumes always converge disk to memory.
pub(super) fn note_cwd(key: &str) {
    let _sync = TURN_SYNC.lock().unwrap_or_else(|e| e.into_inner());
    let Some((cwd, path)) = state().sessions.get(key).filter(|h| h.remembered).and_then(|h| Some((h.cwd.clone(), hosted_file_of(h)?))) else {
        return;
    };
    let _ = store::noted(&path, note_cwd_in(&path, key, &cwd));
}

pub(super) fn note_accept_all(key: &str, accept_all: bool) -> Result<()> {
    let _sync = TURN_SYNC.lock().unwrap_or_else(|e| e.into_inner());
    let Some(path) = state().sessions.get(key).filter(|h| h.remembered).and_then(hosted_file_of) else {
        return Ok(());
    };
    store::noted(&path, note_accept_all_in(&path, key, accept_all))
}

fn note_accept_all_in(path: &Path, key: &str, accept_all: bool) -> Result<()> {
    store::change(path, WHAT, |all: &mut Vec<Remembered>| {
        let Some(r) = all.iter_mut().find(|r| key_of(r.harness, &r.account, &r.id) == key) else {
            return false;
        };
        if r.accept_all == accept_all {
            return false;
        }
        r.accept_all = accept_all;
        true
    })?;
    Ok(())
}

fn note_cwd_in(path: &Path, key: &str, cwd: &str) -> Result<()> {
    store::change(path, WHAT, |all: &mut Vec<Remembered>| {
        let Some(r) = all.iter_mut().find(|r| key_of(r.harness, &r.account, &r.id) == key) else {
            return false;
        };
        if r.cwd == cwd {
            return false;
        }
        r.cwd = cwd.to_string();
        true
    })?;
    Ok(())
}

/// Snapshot of a session's queue/in-flight/returned lists ready to write to `hosted.json` off the
/// `state()` lock while holding `TURN_SYNC`.
#[derive(Debug)]
pub(super) struct QueueWrite {
    pub(super) path: PathBuf,
    pub(super) seed: Option<Remembered>,
    pub(super) queue: Vec<HeldPrompt>,
    pub(super) priority_next_ids: Vec<String>,
    pub(super) in_flight: Option<HeldPrompt>,
    pub(super) returned: Vec<QueuedMessage>,
    pub(super) recovering_cut: Option<i64>,
}

/// Builds a `QueueWrite` from `h`, optionally substituting tentative `next_queue` /
/// `next_priority` / `next_returned` slices (and optionally omitting `h.steering` when a tentative
/// commit atomically clears it) so callers can persist to `hosted.json` before exposing a mutation
/// in `state()`.
pub(super) fn queue_write_for_opts(
    key: &str,
    h: &Hosted,
    next_queue: Option<&[HeldPrompt]>,
    next_priority: Option<&[HeldPrompt]>,
    next_returned: Option<&[QueuedMessage]>,
    omit_steering: bool,
) -> Option<QueueWrite> {
    queue_write_inner(key, h, next_queue, next_priority, next_returned, omit_steering, None)
}

/// Like `queue_write_for`, prepending a tentative unwritten `extra_starting` prompt ahead of
/// `h.queue` so `seed_starting_prompt` can persist it to `hosted.json` before mutating `state()`.
pub(super) fn queue_write_with_starting(key: &str, h: &Hosted, extra_starting: Option<&HeldPrompt>, omit_steering: bool) -> Option<QueueWrite> {
    queue_write_inner(key, h, None, None, None, omit_steering, extra_starting)
}

fn queue_write_inner(
    key: &str,
    h: &Hosted,
    next_queue: Option<&[HeldPrompt]>,
    next_priority: Option<&[HeldPrompt]>,
    next_returned: Option<&[QueuedMessage]>,
    omit_steering: bool,
    extra_starting: Option<&HeldPrompt>,
) -> Option<QueueWrite> {
    if !h.remembered {
        return None;
    }
    let path = hosted_file_of(h)?;
    let base_queue = next_queue.unwrap_or(&h.queue);
    let base_priority = next_priority.unwrap_or(&h.priority_next);
    let steering = (!omit_steering).then_some(h.steering.as_ref()).flatten();
    let unwritten_steer = steering.filter(|s| !s.written && !s.superseded);
    let mut queue = Vec::with_capacity(
        base_queue.len()
            + base_priority.len()
            + usize::from(unwritten_steer.is_some())
            + usize::from(extra_starting.is_some() || h.starting_prompt.as_ref().is_some_and(|s| !s.in_flight)),
    );
    if let Some(sp) = &h.starting_prompt {
        if !sp.in_flight {
            queue.push(sp.msg.clone());
        }
    } else if let Some(msg) = extra_starting {
        queue.push(msg.clone());
    }
    if let Some(sc) = unwritten_steer {
        if !queue.iter().any(|m| m.id == sc.msg.id) && !base_queue.iter().any(|m| m.id == sc.msg.id) {
            queue.push(sc.msg.clone());
        }
    }
    // Keep `priority_next` in the backward-readable disk `queue` ahead of `base_queue` and record
    // its IDs separately in `priority_next_ids` so cold rollback to older builds never drops it.
    for p in base_priority {
        if !queue.iter().any(|m| m.id == p.id) {
            queue.push(p.clone());
        }
    }
    for m in base_queue {
        if !queue.iter().any(|e| e.id == m.id) {
            queue.push(m.clone());
        }
    }
    let mut priority_next_ids: Vec<String> = Vec::with_capacity(base_priority.len() + 2);
    if let Some(sp) = &h.starting_prompt {
        if sp.priority && !sp.in_flight {
            priority_next_ids.push(sp.msg.id.clone());
        }
    }
    if let Some(sc) = unwritten_steer.filter(|s| s.priority) {
        if !priority_next_ids.iter().any(|id| id == &sc.msg.id) {
            priority_next_ids.push(sc.msg.id.clone());
        }
    }
    for m in base_priority {
        if !priority_next_ids.iter().any(|id| id == &m.id) {
            priority_next_ids.push(m.id.clone());
        }
    }
    let mut returned = next_returned.map_or_else(|| h.returned.clone(), <[QueuedMessage]>::to_vec);
    // Persist an uncertain `in_flight` user prompt ONLY in disk `returned` (leaving `in_flight`
    // None on disk), ahead of any `deferred_returned` prompts: both pre-`d08a89973` builds (which
    // ignore `in_flight`) and `d08a89973` (which unconditionally appends `in_flight` to `returned`)
    // then recover it once in exact FIFO order without re-executing it or duplicating it.
    if let Some(sp) = &h.starting_prompt {
        if sp.in_flight && queue::is_user(&sp.msg) && !returned.iter().any(|m| m.id == sp.msg.id) {
            returned.push(sp.msg.to_wire());
        }
        for d in &sp.deferred_returned {
            if !returned.iter().any(|m| m.id == d.id) {
                returned.push(d.clone());
            }
        }
    }
    if let Some((_, rec)) = &h.steer_recovery {
        super::steer::snapshot_recovery_chain_returned(rec, &mut returned);
    }
    if let Some(sc) = steering {
        super::steer::merge_steering_returned(&mut returned, (sc.written && !sc.superseded).then_some(&sc.msg), &sc.before_ids, &sc.after_ids, &sc.deferred_returned);
    } else if omit_steering {
        if let Some(sc) = &h.steering {
            super::steer::merge_steering_returned(&mut returned, None, &sc.before_ids, &sc.after_ids, &sc.deferred_returned);
        }
    }
    // Don't seed an active `turn` before `session/prompt` has actually been dispatched (e.g.
    // while `seed_starting_prompt` or `enqueue_running` writes during `load`/`ready_model`),
    // or a cold reload before `commit_turn_start` will invent a bogus cut-off turn and hold the
    // unstarted prompt in `queue` instead of returning it to the composer.
    let pre_dispatch = extra_starting.is_some()
        || h.starting_prompt.as_ref().is_some_and(|sp| !sp.in_flight)
        || (h.prompt_id.is_none() && h.turn.as_ref().is_some_and(|t| !t.is_sent() || t.is_settled()));
    let recovering_cut = if h.running && pre_dispatch && !h.turn.as_ref().is_some_and(Claim::is_cancelled) && h.permissions.iter().all(|p| p.answering) {
        h.recovering_cut
    } else {
        None
    };
    let seed = release::harness_of(key).map(|harness| {
        let mut r = Remembered::new(harness, h.account.clone(), h.id.clone(), h.cwd.clone());
        r.accept_all = h.accept_all;
        if h.running {
            let cancelled = h.turn.as_ref().is_some_and(Claim::is_cancelled);
            let active = !cancelled && h.permissions.iter().all(|p| p.answering);
            if active {
                if !pre_dispatch {
                    r.turn = Some(h.since);
                } else if let Some(cut) = h.recovering_cut {
                    // Reconstructing a missing row during pre-dispatch `carry_on`: keep the
                    // original cut marker so cold reload before dispatch preserves recovery and
                    // any queued follow-ups instead of returning them to the composer.
                    r.turn = Some(cut);
                }
            } else {
                // Preserve `cancel_begin`'s reserved monotonic note id (`h.note_seq`) so the
                // finishing prompt's `TurnMark::Done(h.since)` does not clear the user's Stop.
                r.paused_turn = Some(if cancelled { h.note_seq.max(h.since) } else { h.since });
                r.paused_at = Some(h.not_cut_off.unwrap_or_else(now_ms));
            }
        } else if let Some(cut) = h.cut_off {
            r.turn = Some(cut);
        } else if let Some((cancel_id, at)) = h.unflushed_pause {
            r.paused_turn = Some(cancel_id);
            r.paused_at = Some(at);
        }
        r
    });
    Some(QueueWrite { path, seed, queue, priority_next_ids, in_flight: None, returned, recovering_cut })
}

pub(super) fn queue_write_for(key: &str, h: &Hosted, next_queue: Option<&[HeldPrompt]>, next_returned: Option<&[QueuedMessage]>) -> Option<QueueWrite> {
    queue_write_for_opts(key, h, next_queue, None, next_returned, false)
}

#[cfg(test)]
pub(super) type WriteQueueHook = Box<dyn FnMut() -> Option<Result<()>> + Send>;

#[cfg(test)]
static WRITE_QUEUE_HOOKS: std::sync::LazyLock<Mutex<std::collections::HashMap<PathBuf, WriteQueueHook>>> =
    std::sync::LazyLock::new(|| Mutex::new(std::collections::HashMap::new()));

/// Installs a one-shot test hook keyed by `hosted.json` path to deterministically pause or fail a
/// specific `write_queue` call without affecting parallel tests.
#[cfg(test)]
pub(super) fn set_write_queue_hook(path: PathBuf, hook: Option<WriteQueueHook>) {
    let mut map = WRITE_QUEUE_HOOKS.lock().unwrap_or_else(|e| e.into_inner());
    match hook {
        Some(f) => {
            map.insert(path, f);
        }
        None => {
            map.remove(&path);
        }
    }
}

#[cfg(test)]
fn run_write_queue_hook(path: &Path) -> Option<Result<()>> {
    let hook = WRITE_QUEUE_HOOKS.lock().unwrap_or_else(|e| e.into_inner()).remove(path);
    hook.and_then(|mut f| f())
}

#[cfg(test)]
static PAUSE_AFTER_PROMPT: OnceLock<Mutex<HashMap<String, std::sync::mpsc::Receiver<()>>>> = OnceLock::new();

#[cfg(test)]
pub(super) fn pause_after_prompt(key: &str, rx: std::sync::mpsc::Receiver<()>) {
    PAUSE_AFTER_PROMPT.get_or_init(|| Mutex::new(HashMap::new())).lock().unwrap().insert(key.to_string(), rx);
}

#[cfg(test)]
pub(super) fn take_pause_after_prompt(key: &str) -> Option<std::sync::mpsc::Receiver<()>> {
    PAUSE_AFTER_PROMPT.get_or_init(|| Mutex::new(HashMap::new())).lock().unwrap().remove(key)
}

#[cfg(test)]
static LOST_TURN_SIGNAL: OnceLock<Mutex<HashMap<String, std::sync::mpsc::Sender<()>>>> = OnceLock::new();

#[cfg(test)]
pub(super) fn set_lost_turn_signal(key: &str, tx: std::sync::mpsc::Sender<()>) {
    LOST_TURN_SIGNAL.get_or_init(|| Mutex::new(HashMap::new())).lock().unwrap().insert(key.to_string(), tx);
}

#[cfg(test)]
pub(super) fn signal_lost_turn(key: &str) {
    if let Some(tx) = LOST_TURN_SIGNAL.get_or_init(|| Mutex::new(HashMap::new())).lock().unwrap().remove(key) {
        let _ = tx.send(());
    }
}

pub(super) fn write_queue(_sync: &SyncGuard, key: &str, w: &QueueWrite) -> Result<()> {
    #[cfg(test)]
    if let Some(res) = run_write_queue_hook(&w.path) {
        return res;
    }
    let pending_mark = pending_turn_mark(key);
    let res = store::noted(&w.path, note_queue_in(&w.path, key, w.seed.as_ref(), &w.queue, &w.priority_next_ids, w.in_flight.as_ref(), &w.returned, pending_mark, w.recovering_cut));
    if res.is_ok() {
        clear_unflushed_queue(key);
        if let Some(h) = state().sessions.get_mut(key) {
            h.unflushed_queue = false;
        }
    }
    res
}

/// Persists `w` via `write_queue` when the session is remembered, or clears any stale cached
/// `UNFLUSHED_QUEUES` entry (e.g. from `mark_idle_priority_dispatch_locked`) when it isn't.
pub(super) fn write_queue_opt(sync: &SyncGuard, key: &str, w: Option<&QueueWrite>) -> Result<()> {
    match w {
        Some(w) => write_queue(sync, key, w),
        None => {
            clear_unflushed_queue(key);
            Ok(())
        }
    }
}

/// Atomically commits both a queue transition (moving an in-flight prompt out of `queue` into
/// transient `returned`) AND `TurnMark::Active` in a single checked `store::change` before
/// `session/prompt` is written to the adapter pipe. When `w` is `None` (unremembered session),
/// still notes the turn mark if any and clears any stale `UNFLUSHED_QUEUES` dispatch entry.
pub(super) fn commit_turn_start(sync: &SyncGuard, key: &str, w: Option<&QueueWrite>, active_turn: Option<i64>) -> Result<()> {
    let Some(w) = w else {
        if let Some(b) = active_turn {
            note_turn_locked(sync, key, b, TurnMark::Active);
        }
        clear_unflushed_queue(key);
        return Ok(());
    };
    #[cfg(test)]
    let hooked = run_write_queue_hook(&w.path);
    #[cfg(not(test))]
    let hooked: Option<Result<()>> = None;
    let res = match hooked {
        Some(r) => r,
        None => store::noted(&w.path, note_queue_in(&w.path, key, w.seed.as_ref(), &w.queue, &w.priority_next_ids, w.in_flight.as_ref(), &w.returned, active_turn.map(|b| (b, TurnMark::Active)), None)),
    };
    if res.is_ok() {
        clear_unflushed_queue(key);
        if let Some(h) = state().sessions.get_mut(key) {
            h.unflushed_queue = false;
        }
    }
    res
}

fn mark_turn_id(began: i64, mark: TurnMark) -> i64 {
    match mark {
        TurnMark::RestoreActive { expected, .. } => expected.max(began),
        _ => began,
    }
}

/// Reconciles an incoming `turn_mark` against any previously unflushed `pending` turn mark so a
/// delayed flush from an older detached turn never overwrites or clears a newer turn's marker.
fn reconcile_turn_mark(turn_mark: Option<(i64, TurnMark)>, pending: Option<(i64, TurnMark)>) -> Option<(i64, TurnMark)> {
    match (turn_mark, pending) {
        (Some((b1, m1)), Some((b2, m2))) if mark_turn_id(b2, m2) > mark_turn_id(b1, m1) => Some((b2, m2)),
        (Some(m), _) => Some(m),
        (None, p) => p,
    }
}

/// Atomically persists the session's current queue/returned state together with a `TurnMark` in
/// one checked `hosted.json` update under `TURN_SYNC`, releasing `state()` before any disk I/O
/// (used e.g. when Stop cancels a turn before dispatch). Records any failed write in
/// `UNFLUSHED_QUEUES` (using the full `queue_write_for` snapshot and full `TurnMark`) and clears
/// it once a write succeeds.
pub(super) fn try_note_queue_and_turn_locked(sync: &SyncGuard, key: &str, turn_mark: Option<(i64, TurnMark)>) -> Result<()> {
    let prepared = state().sessions.get(key).and_then(|h| {
        queue_write_for(key, h, None, None).map(|w| (h.account.clone(), h.id.clone(), h.cwd.clone(), h.pending_model.clone(), h.pending_effort.clone(), w))
    });
    let Some((account, id, cwd, pending_model, pending_effort, w)) = prepared else {
        if let Some((began, mark)) = turn_mark {
            note_turn_locked(sync, key, began, mark);
        }
        clear_unflushed_queue(key);
        return Ok(());
    };
    let effective_turn_mark = reconcile_turn_mark(turn_mark, pending_turn_mark(key));
    let recovering_cut = if turn_mark.is_some() { None } else { w.recovering_cut };
    #[cfg(test)]
    let hooked = run_write_queue_hook(&w.path);
    #[cfg(not(test))]
    let hooked: Option<Result<()>> = None;
    let res = match hooked {
        Some(r) => r,
        None => store::noted(&w.path, note_queue_in(&w.path, key, w.seed.as_ref(), &w.queue, &w.priority_next_ids, w.in_flight.as_ref(), &w.returned, effective_turn_mark, recovering_cut)),
    };
    match &res {
        Ok(()) => {
            clear_unflushed_queue(key);
            if let Some(h) = state().sessions.get_mut(key) {
                h.unflushed_queue = false;
            }
        }
        Err(_) => {
            let mut failed = super::handover::HandedRecoveredQueue::from_queue_write(
                key,
                account,
                id,
                cwd,
                &w,
                effective_turn_mark,
                pending_model,
                pending_effort,
            );
            failed.queue_dirty = true;
            record_unflushed_queue(failed);
            if let Some(h) = state().sessions.get_mut(key) {
                h.unflushed_queue = true;
            }
        }
    }
    res
}

/// Best-effort wrapper over `try_note_queue_and_turn_locked`.
pub(super) fn note_queue_and_turn_locked(sync: &SyncGuard, key: &str, turn_mark: Option<(i64, TurnMark)>) {
    let _ = try_note_queue_and_turn_locked(sync, key, turn_mark);
}

/// Computes the durable `TurnMark` update for a failed turn outcome, matching normal turn-end
/// cut-off rules: a mid-work adapter exit leaves `TurnMark::Active` intact so cold restarts still
/// offer Carry on, a paused/cancelled adapter exit records `TurnMark::Paused`, and non-cut
/// failures (`refusal`, `max_tokens`, `cancelled`, RPC errors) record `TurnMark::Done`.
pub(super) fn failed_turn_mark(h: &Hosted, turn: &super::Claim, r: &Result<serde_json::Value>, client_closed: bool, began: i64, now: i64) -> Option<(i64, TurnMark)> {
    let cut = r.is_err() && client_closed;
    if cut {
        if h.permissions.is_empty() && !turn.is_cancelled() {
            None
        } else {
            Some((began, TurnMark::Paused(now)))
        }
    } else {
        Some((began, TurnMark::Done))
    }
}

/// Flushes queue/returned changes and turn markers (settled `Done` or unverified-worker recovery
/// block `Paused`) for sessions detached by `let_go`, rechecking `UNFLUSHED_QUEUES` under
/// `TURN_SYNC` so an exit during an in-flight post-dispatch write still retries once that write
/// finishes and records any failure.
pub(super) fn persist_let_go(detached: Vec<(String, Option<(i64, TurnMark)>, bool)>) {
    for (key, mark, queue_changed) in detached {
        let sync = lock_turn_sync();
        let needs_flush = queue_changed || mark.is_some() || has_unflushed_queue(&key) || state().sessions.get(&key).is_some_and(|h| h.unflushed_queue);
        if needs_flush && try_note_queue_and_turn_locked(&sync, &key, mark).is_ok() {
            if let Some((cid, TurnMark::Paused(at))) = mark {
                super::set(&key, |h| {
                    if h.unflushed_pause == Some((cid, at)) {
                        h.unflushed_pause = None;
                    }
                });
            }
        }
    }
}

/// Persists turn-end queue changes (including any previously recorded `UNFLUSHED_QUEUES` failure)
/// and the turn's final `TurnMark` atomically under `sync`. Always routes `TurnMark::Paused` (or
/// any session holding `unflushed_pause`) through checked `try_note_queue_and_turn_locked` so a
/// failed write with an empty queue keeps the recovery block pending in memory and `UNFLUSHED_QUEUES`.
pub(super) fn persist_turn_end(sync: &SyncGuard, key: &str, queue_changed: bool, cut_mid_work: bool, paused_cut: bool, began: Option<i64>, ended_at: i64) {
    let end_turn_mark = (!cut_mid_work).then_some(began).flatten().map(|b| (b, if paused_cut { TurnMark::Paused(ended_at) } else { TurnMark::Done }));
    let is_pause = matches!(end_turn_mark, Some((_, TurnMark::Paused(_))));
    let ok = if queue_changed || is_pause || has_unflushed_queue(key) || state().sessions.get(key).is_some_and(|h| h.unflushed_pause.is_some()) {
        try_note_queue_and_turn_locked(sync, key, end_turn_mark).is_ok()
    } else if let Some((b, mark)) = end_turn_mark {
        note_turn_locked(sync, key, b, mark);
        true
    } else {
        true
    };
    if ok {
        if let Some((cid, TurnMark::Paused(at))) = end_turn_mark {
            super::set(key, |h| {
                if h.unflushed_pause == Some((cid, at)) {
                    h.unflushed_pause = None;
                }
            });
        }
    }
}

/// Drains waiting drafts and persists `TurnMark::Done` right before `apply_queued_switch` when a
/// non-cut failed turn selects a pending model/effort switch, so a restart during the switch never
/// replays failed-turn drafts regardless of RPC waiter or switch-enqueue ordering. Returns any
/// error-note suffix for `h.error`.
pub(super) fn drain_failed_before_switch(key: &str, turn: &super::Claim, r: &Result<serde_json::Value>, cut: bool, began: Option<i64>) -> Option<&'static str> {
    let stop_reason = r.as_ref().ok().and_then(|v| v.get("stopReason")).and_then(serde_json::Value::as_str);
    if cut || !(r.is_err() || matches!(stop_reason, Some("refusal" | "max_tokens" | "cancelled"))) {
        return None;
    }
    let sync = lock_turn_sync();
    let Some(drained) = ({
        let mut st = state();
        st.sessions.get_mut(key).filter(|h| h.turn.as_ref().is_some_and(|t| t.is(turn))).map(|h| {
            if stop_reason == Some("cancelled") {
                turn.mark_cancelled();
            }
            let _ = super::steer::flush_steer_recovery(h);
            let ended = if stop_reason == Some("cancelled") { super::queue::unread::Ended::Stopped } else { super::queue::unread::Ended::Failed };
            super::queue::return_all(h, ended)
        })
    }) else {
        return None;
    };
    note_queue_and_turn_locked(&sync, key, began.map(|b| (b, TurnMark::Done)));
    drop(sync);
    super::notify(super::Change::Board);
    drained.0.then_some(if drained.1 {
        " What was sent while it ran wasn't sent and was put back in the reply box."
    } else {
        " What was sent while it ran wasn't sent: send it again if it's still wanted."
    })
}

pub(super) fn try_note_queue_locked(sync: &SyncGuard, key: &str) -> Result<()> {
    try_note_queue_and_turn_locked(sync, key, None)
}

pub(super) fn note_queue_locked(sync: &SyncGuard, key: &str) {
    let _ = try_note_queue_locked(sync, key);
}

/// Syncs `hosted.json`'s `queue` (including any `starting_prompt` not yet in flight), `in_flight`,
/// and `returned` lists for `key` to its current in-memory state under `TURN_SYNC`, returning any
/// persistence error so user-initiated queue edits can reject cleanly.
pub(super) fn try_note_queue(key: &str) -> Result<()> {
    let sync = lock_turn_sync();
    try_note_queue_locked(&sync, key)
}

/// Best-effort wrapper over `try_note_queue` for background turn-end, cancel, and crash paths
/// where there is no caller to reject.
pub(super) fn note_queue(key: &str) {
    let _ = try_note_queue(key);
}

fn note_queue_in(
    path: &Path,
    key: &str,
    seed: Option<&Remembered>,
    queue: &[HeldPrompt],
    priority_next_ids: &[String],
    in_flight: Option<&HeldPrompt>,
    returned: &[QueuedMessage],
    turn_mark: Option<(i64, TurnMark)>,
    recovering_cut: Option<i64>,
) -> Result<()> {
    let mut missing = false;
    store::change(path, WHAT, |all: &mut Vec<Remembered>| {
        if let Some(r) = all.iter_mut().find(|r| key_of(r.harness, &r.account, &r.id) == key) {
            let mut changed = false;
            if r.queue != queue || !r.priority_next.is_empty() || r.priority_next_ids != priority_next_ids || r.in_flight.as_ref() != in_flight || r.returned != returned {
                r.queue = queue.to_vec();
                r.priority_next.clear();
                r.priority_next_ids = priority_next_ids.to_vec();
                r.in_flight = in_flight.cloned();
                r.returned = returned.to_vec();
                changed = true;
            }
            if let Some((began, mark)) = turn_mark {
                changed |= apply_turn_mark(r, began, mark);
            } else if r.turn.is_none() {
                if let Some(cut) = recovering_cut.filter(|&c| r.paused_turn.is_none_or(|p| p < c)) {
                    changed |= apply_turn_mark(r, cut, TurnMark::Active);
                }
            }
            return changed;
        }
        let seed_has_turn = seed.is_some_and(|s| s.turn.is_some() || s.paused_turn.is_some());
        if queue.is_empty() && priority_next_ids.is_empty() && in_flight.is_none() && returned.is_empty() && turn_mark.is_none() && !seed_has_turn {
            return false;
        }
        if let Some(base) = seed {
            let mut r = base.clone();
            r.queue = queue.to_vec();
            r.priority_next.clear();
            r.priority_next_ids = priority_next_ids.to_vec();
            r.in_flight = in_flight.cloned();
            r.returned = returned.to_vec();
            if let Some((began, mark)) = turn_mark {
                apply_turn_mark(&mut r, began, mark);
            }
            all.push(r);
            true
        } else {
            missing = true;
            false
        }
    })?;
    if missing {
        bail!("Codealong couldn't find that session in hosted.json.");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn note_cwd_matches_full_session_key_and_reads_live_cwd() {
        let dir = store::test_dir("acp-note-cwd");
        let path = dir.join("hosted.json");
        let account = "shared-acct";
        let claude_key = key_of(Harness::Claude, account, "s1");
        let codex_key = key_of(Harness::Codex, account, "s1");
        // Store Codex first and target Claude second so ignoring `harness` would hit Codex.
        remember_in(&path, Remembered::new(Harness::Codex, account.into(), "s1".into(), "/old-codex".into())).unwrap();
        remember_in(&path, Remembered::new(Harness::Claude, account.into(), "s1".into(), "/old-claude".into())).unwrap();

        state().sessions.insert(
            claude_key.clone(),
            Hosted { account: account.into(), id: "s1".into(), cwd: "/new-claude".into(), remembered: true, remembered_file: Some(path.clone()), ..Default::default() },
        );
        // Updates only Claude's entry using its live in-memory cwd.
        note_cwd(&claude_key);
        let saved: Vec<Remembered> = store::read_or_default(&path);
        assert_eq!(saved[0].cwd, "/old-codex");
        assert_eq!(saved[1].cwd, "/new-claude");

        // Re-running when Claude already matches must not touch Codex's entry.
        note_cwd(&claude_key);
        let saved: Vec<Remembered> = store::read_or_default(&path);
        assert_eq!(saved[0].cwd, "/old-codex");
        assert_eq!(saved[1].cwd, "/new-claude");
        assert_ne!(claude_key, codex_key);

        state().sessions.remove(&claude_key);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_remembered_is_isolated_in_tests_and_returns_migrated_file() {
        assert!(load_remembered(1_800_000_000_000).is_empty(), "global load_remembered must not touch the user's hosted.json during cargo test");
        let dir = store::test_dir("acp-remember-migrate");
        let path = dir.join("hosted.json");
        std::fs::write(&path, r#"[{"harness":"codex","account":"codex","id":"s1","cwd":"/w"}]"#).unwrap();
        let migrated = load_remembered_in(&path, 5_000);
        assert_eq!(migrated.len(), 1);
        assert!(migrated[0].tracks_pause);
        assert_eq!(migrated[0].paused_at, Some(5_000));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn note_queue_persists_and_into_hosted_restores_or_returns_by_turn_state() {
        let dir = store::test_dir("acp-note-queue");
        let path = dir.join("hosted.json");
        let key = key_of(Harness::Antigravity, "antigravity", "s-q");
        remember_in(&path, Remembered::new(Harness::Antigravity, "antigravity".into(), "s-q".into(), "/w".into())).unwrap();

        let q1 = HeldPrompt { id: "acp-q-1".into(), at: 100, text: "Follow up".into(), author: Some(queue::QueueAuthor::User), bot_voice: false };
        let r1 = QueuedMessage::new("acp-q-0", 50, "Earlier");
        state().sessions.insert(
            key.clone(),
            Hosted { account: "antigravity".into(), id: "s-q".into(), cwd: "/w".into(), queue: vec![q1.clone()], returned: vec![r1.clone()], remembered: true, remembered_file: Some(path.clone()), ..Default::default() },
        );
        note_queue(&key);
        let saved: Vec<Remembered> = store::read_or_default(&path);
        assert_eq!(saved[0].queue, vec![q1.clone()]);
        assert_eq!(saved[0].returned, vec![r1.clone()]);
        state().sessions.remove(&key);

        // With an active cut-off turn, queued prompts stay in `queue` behind it.
        let mut with_turn = saved[0].clone();
        with_turn.turn = Some(1000);
        let hosted = with_turn.into_hosted(2000);
        assert_eq!(hosted.queue, vec![q1.clone()]);
        assert_eq!(hosted.returned, vec![r1.clone()]);

        // Without an active turn, leftover user queued prompts move into `returned`.
        let hosted_idle = saved[0].clone().into_hosted(2000);
        assert!(hosted_idle.queue.is_empty());
        assert_eq!(hosted_idle.returned, vec![r1, q1.into_wire()]);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn note_queue_creates_missing_entry_and_in_flight_returns_instead_of_reexecuting() {
        let dir = store::test_dir("acp-note-queue-in-flight");
        let path = dir.join("hosted.json");
        // Initial `remember` never landed on disk (empty hosted.json), yet `try_note_queue`
        // creates the entry under the file lock rather than silently succeeding without writing.
        std::fs::write(&path, "[]").unwrap();
        let key = key_of(Harness::Antigravity, "antigravity", "s-missing");
        let in_flight = HeldPrompt { id: "acp-q-1".into(), at: 100, text: "Sent just before crash".into(), author: Some(queue::QueueAuthor::User), bot_voice: false };
        let waiting = HeldPrompt { id: "acp-q-2".into(), at: 200, text: "Still waiting".into(), author: Some(queue::QueueAuthor::User), bot_voice: false };
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: "antigravity".into(),
                id: "s-missing".into(),
                cwd: "/w".into(),
                running: true,
                since: 1000,
                starting_prompt: Some(queue::StartingPrompt { in_flight: true, ..queue::StartingPrompt::new(in_flight.clone(), None) }),
                queue: vec![waiting.clone()],
                remembered: true,
                remembered_file: Some(path.clone()),
                ..Default::default()
            },
        );
        try_note_queue(&key).unwrap();
        let saved: Vec<Remembered> = store::read_or_default(&path);
        assert_eq!(saved.len(), 1, "missing hosted.json entry must be created under file lock");
        assert_eq!(saved[0].in_flight, None, "in_flight user prompt is persisted once in returned for cross-version rollback safety");
        assert_eq!(saved[0].queue, vec![waiting.clone()]);
        assert_eq!(saved[0].returned, vec![in_flight.to_wire()], "in_flight user prompt must be recoverable via returned");
        state().sessions.remove(&key);

        // Rollback 1: older build that ignores `in_flight` and reads only `queue` and `returned`.
        #[derive(Deserialize)]
        struct PreInFlightRemembered {
            queue: Vec<HeldPrompt>,
            returned: Vec<QueuedMessage>,
        }
        let raw_bytes = std::fs::read(&path).unwrap();
        let prev: Vec<PreInFlightRemembered> = serde_json::from_slice(&raw_bytes).unwrap();
        assert_eq!(prev[0].queue, vec![waiting.clone()]);
        assert_eq!(prev[0].returned, vec![in_flight.to_wire()]);

        // Rollback 2: parent build `d08a89973` unconditionally appends `in_flight` to `returned`;
        // because disk `in_flight` is None, it also recovers `in_flight` exactly once.
        let mut parent_returned = saved[0].returned.clone();
        if let Some(u) = saved[0].in_flight.clone() {
            queue::return_from(&mut parent_returned, vec![u]);
        }
        assert_eq!(parent_returned, vec![in_flight.to_wire()]);

        // Current build cold restart recovers `in_flight` once and keeps `waiting` in `queue`.
        let reloaded = saved[0].clone().into_hosted(2000);
        assert_eq!(reloaded.queue, vec![waiting]);
        assert_eq!(reloaded.returned, vec![in_flight.into_wire()]);

        // Upgrade from a parent-build (`d08a89973`) row where Stop drained B into `returned` while
        // A stayed in `in_flight` with equal millisecond timestamps: restores `[A, B]` in FIFO order.
        let a = HeldPrompt { id: "acp-q-100-1".into(), at: 100, text: "Earlier A".into(), author: Some(queue::QueueAuthor::User), bot_voice: false };
        let b = QueuedMessage::new("acp-q-100-2", 100, "Later B");
        let mut parent_row = Remembered::new(Harness::Antigravity, "antigravity".into(), "s-upgrade".into(), "/w".into());
        parent_row.turn = Some(1000);
        parent_row.in_flight = Some(a.clone());
        parent_row.returned = vec![b.clone()];
        let upgraded = parent_row.into_hosted(2000);
        assert_eq!(upgraded.returned, vec![a.to_wire(), b]);

        // Creating a missing entry while waiting on an unanswered permission must record a paused
        // turn (as `sync_turn` does), never an active cut-off turn eligible for auto Carry on.
        let perm_key = key_of(Harness::Antigravity, "antigravity", "s-perm");
        let q_perm = HeldPrompt { id: "acp-q-p1".into(), at: 300, text: "Queued during wait".into(), author: Some(queue::QueueAuthor::User), bot_voice: false };
        let perm = super::super::Permission {
            rpc: serde_json::json!(1),
            tool_call: "t1".into(),
            label: "Run command".into(),
            input: None,
            options: Vec::new(),
            plan: false,
            answering: false,
            asked_at: 1100,
            form: None,
            link: None,
        };
        state().sessions.insert(
            perm_key.clone(),
            Hosted {
                account: "antigravity".into(),
                id: "s-perm".into(),
                cwd: "/w".into(),
                running: true,
                since: 1000,
                permissions: vec![perm],
                queue: vec![q_perm],
                remembered: true,
                remembered_file: Some(path.clone()),
                ..Default::default()
            },
        );
        try_note_queue(&perm_key).unwrap();
        let saved: Vec<Remembered> = store::read_or_default(&path);
        let perm_row = saved.iter().find(|r| r.id == "s-perm").expect("missing permission session seeded");
        assert_eq!(perm_row.turn, None, "waiting on permission must not seed an active turn");
        assert_eq!(perm_row.paused_turn, Some(1000));
        assert!(perm_row.paused_at.is_some());
        state().sessions.remove(&perm_key);

        // Creating a missing entry after Stop (`cancel_begin`) must preserve the reserved
        // `cancel_id` (`note_seq > since`) so the finishing prompt's `TurnMark::Done(since)` does
        // not clear the pause before a reload.
        let cancel_key = key_of(Harness::Antigravity, "antigravity", "s-cancelled");
        let r_cancelled = QueuedMessage::new("acp-q-c1", 400, "Stopped prompt");
        state().sessions.insert(
            cancel_key.clone(),
            Hosted {
                account: "antigravity".into(),
                id: "s-cancelled".into(),
                cwd: "/w".into(),
                running: true,
                since: 1000,
                note_seq: 1001,
                not_cut_off: Some(1050),
                turn: Some(Claim::already_cancelled()),
                returned: vec![r_cancelled],
                remembered: true,
                remembered_file: Some(path.clone()),
                ..Default::default()
            },
        );
        try_note_queue(&cancel_key).unwrap();
        note_turn_in(&path, "antigravity", "s-cancelled", 1000, TurnMark::Done).unwrap();
        let saved: Vec<Remembered> = store::read_or_default(&path);
        let c_row = saved.iter().find(|r| r.id == "s-cancelled").unwrap().clone();
        assert_eq!(c_row.paused_turn, Some(1001), "seed must preserve cancel_begin's note_seq across Done(since)");
        let c_reloaded = c_row.into_hosted(2000);
        assert_eq!(c_reloaded.cut_off, None);
        assert_eq!(c_reloaded.not_cut_off, Some(1050));
        state().sessions.remove(&cancel_key);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn priority_next_round_trips_with_cold_rollback_compat_and_deduped_idle_recovery() {
        let dir = store::test_dir("acp-remember-priority-next");
        let path = dir.join("hosted.json");
        let key = key_of(Harness::Claude, "claude", "s-prio");
        let prio_review = HeldPrompt {
            id: "acp-q-100-1".into(),
            at: 100,
            text: crate::send::by_codealong("Selected review"),
            author: Some(queue::QueueAuthor::Codealong),
            bot_voice: false,
        };
        let user_waiting = HeldPrompt { id: "acp-q-100-2".into(), at: 101, text: "User waiting".into(), author: Some(queue::QueueAuthor::User), bot_voice: false };
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: "claude".into(),
                id: "s-prio".into(),
                cwd: "/w".into(),
                running: true,
                since: 1000,
                priority_next: vec![prio_review.clone()],
                queue: vec![user_waiting.clone()],
                remembered: true,
                remembered_file: Some(path.clone()),
                ..Default::default()
            },
        );
        try_note_queue(&key).unwrap();
        state().sessions.remove(&key);

        // Cold rollback check: older build ignoring `priority_next_ids` reads every runnable
        // prompt from `queue` without losing `prio_review`.
        #[derive(Deserialize)]
        struct OldRemembered {
            queue: Vec<HeldPrompt>,
        }
        let raw = std::fs::read(&path).unwrap();
        let old: Vec<OldRemembered> = serde_json::from_slice(&raw).unwrap();
        assert_eq!(old[0].queue, vec![prio_review.clone(), user_waiting.clone()]);

        // Current build active recovery reconstructs `priority_next` separately so `prio_review`
        // runs first and alone ahead of `user_waiting`.
        let saved: Vec<Remembered> = store::read_or_default(&path);
        assert!(saved[0].priority_next.is_empty());
        assert_eq!(saved[0].priority_next_ids, vec![prio_review.id.clone()]);
        let active = saved[0].clone().into_hosted(2000);
        assert_eq!(active.priority_next, vec![prio_review]);
        assert_eq!(active.queue, vec![user_waiting]);

        // Idle cold recovery with a user prompt in `priority_next` returns it exactly once (even
        // if a legacy file also lists the ID in `priority_next` or `returned`).
        let user_prio = HeldPrompt { id: "acp-q-200-1".into(), at: 200, text: "User priority".into(), author: Some(queue::QueueAuthor::User), bot_voice: false };
        let user_other = HeldPrompt { id: "acp-q-200-2".into(), at: 201, text: "User second".into(), author: Some(queue::QueueAuthor::User), bot_voice: false };
        let mut idle_row = Remembered::new(Harness::Claude, "claude".into(), "s-idle".into(), "/w".into());
        idle_row.queue = vec![user_prio.clone(), user_other.clone()];
        idle_row.priority_next = vec![user_prio.clone()];
        idle_row.priority_next_ids = vec![user_prio.id.clone()];
        let idle = idle_row.into_hosted(2000);
        assert!(idle.priority_next.is_empty() && idle.queue.is_empty());
        assert_eq!(idle.returned, vec![user_prio.into_wire(), user_other.into_wire()]);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn accept_all_persists_in_hosted_json_and_restores_on_reload() {
        let dir = store::test_dir("acp-remember-accept-all");
        let path = dir.join("hosted.json");
        let row = Remembered::new(Harness::Antigravity, "antigravity".into(), "s-accept".into(), "/w".into());
        remember_in(&path, row).unwrap();
        let key = key_of(Harness::Antigravity, "antigravity", "s-accept");
        note_accept_all_in(&path, &key, true).unwrap();
        let saved: Vec<Remembered> = store::read_or_default(&path);
        assert!(saved[0].accept_all);
        let hosted = saved[0].clone().into_hosted(1000);
        assert!(hosted.accept_all);
        note_accept_all_in(&path, &key, false).unwrap();
        let saved: Vec<Remembered> = store::read_or_default(&path);
        assert!(!saved[0].accept_all);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
