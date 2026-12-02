//! Persistence for hosted ACP sessions (`hosted.json`): remembered sessions, turn markers
//! (`note_turn`, `sync_turn`), and updated fallback working directories (`note_cwd`).

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use super::{key_of, queue, state, Claim, HeldPrompt, Hosted};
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
    /// Unsent user prompts returned to the reply box after a stop or error (`note_queue`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) returned: Vec<QueuedMessage>,
}

impl Remembered {
    pub(super) fn new(harness: Harness, account: String, id: String, cwd: String) -> Self {
        Self { harness, account, id, cwd, turn: None, paused_turn: None, paused_at: None, tracks_pause: true, queue: Vec::new(), returned: Vec::new() }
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
        // If a turn was cut off, keep queued prompts behind it so `reconnect` (or manual Carry on)
        // runs them in order once the resumed turn finishes; if no turn was running, return any
        // leftover user-authored queued prompts to the reply box instead of leaving them stranded.
        let (queue, returned) = if self.turn.is_some() {
            let mut queue = self.queue;
            queue::normalize(&mut queue);
            (queue, self.returned)
        } else {
            let mut returned = self.returned;
            queue::return_from(&mut returned, self.queue);
            (Vec::new(), returned)
        };
        Hosted { account: self.account, id: self.id, cwd: self.cwd, note_seq, queue, returned, remembered: true, cut_off: self.turn, not_cut_off: self.paused_at, ..Default::default() }
    }
}

/// How a hosted turn stands in `hosted.json`: actively working, paused/cancelled at `at`, or finished.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TurnMark {
    Active,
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

/// Serializes `hosted.json` turn-marker writes against permission/form transitions so an
/// interleaved `reply_to` and `on_permission`/`on_form` always converges to the live state.
/// Lock order is always `TURN_SYNC` -> `state()`, never the reverse.
static TURN_SYNC: Mutex<()> = Mutex::new(());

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
    let _sync = TURN_SYNC.lock().unwrap_or_else(|e| e.into_inner());
    let Some((account, id, path)) = state().sessions.get(key).filter(|h| h.remembered).and_then(|h| Some((h.account.clone(), h.id.clone(), hosted_file_of(h)?))) else { return };
    let _ = store::noted(&path, note_turn_in(&path, &account, &id, began, mark));
}

/// Syncs `hosted.json`'s turn marker for `key` to its current in-memory state under `TURN_SYNC`:
/// active iff this exact turn (`h.since == began`) is still running, wasn't cancelled, and has no
/// unanswered permission/form waiting on the user. Ignores stale calls once a turn has ended or a
/// newer turn has begun.
pub(super) fn sync_turn(key: &str, began: i64) {
    let _sync = TURN_SYNC.lock().unwrap_or_else(|e| e.into_inner());
    let Some((account, id, mark, path)) = state().sessions.get(key).filter(|h| h.remembered && h.running && h.since == began).and_then(|h| {
        let active = !h.turn.as_ref().is_some_and(Claim::is_cancelled) && h.permissions.iter().all(|p| p.answering);
        let mark = if active { TurnMark::Active } else { TurnMark::Paused(now_ms()) };
        Some((h.account.clone(), h.id.clone(), mark, hosted_file_of(h)?))
    }) else {
        return;
    };
    let _ = store::noted(&path, note_turn_in(&path, &account, &id, began, mark));
}

pub(super) fn note_turn_in(path: &Path, account: &str, id: &str, began: i64, mark: TurnMark) -> Result<()> {
    store::change(path, WHAT, |all: &mut Vec<Remembered>| {
        let Some(r) = all.iter_mut().find(|r| r.account == account && r.id == id) else { return false };
        let latest = r.turn.max(r.paused_turn);
        let (to_turn, to_paused, to_at) = match mark {
            TurnMark::Active if latest.is_some_and(|t| t > began) => (r.turn, r.paused_turn, r.paused_at),
            TurnMark::Active => (Some(began), None, None),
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

/// Syncs `hosted.json`'s `queue` (including any `starting_prompt` not yet written to the adapter)
/// and `returned` lists for `key` to its current in-memory state under `TURN_SYNC`, returning any
/// persistence error so user-initiated queue edits can roll back cleanly.
pub(super) fn try_note_queue(key: &str) -> Result<()> {
    let _sync = TURN_SYNC.lock().unwrap_or_else(|e| e.into_inner());
    let Some((queue, returned, path)) = state().sessions.get(key).filter(|h| h.remembered).and_then(|h| {
        let mut queue = Vec::with_capacity(h.queue.len() + usize::from(h.starting_prompt.is_some()));
        if let Some(starting) = &h.starting_prompt {
            queue.push(starting.clone());
        }
        queue.extend(h.queue.iter().cloned());
        Some((queue, h.returned.clone(), hosted_file_of(h)?))
    }) else {
        return Ok(());
    };
    store::noted(&path, note_queue_in(&path, key, &queue, &returned))
}

/// Best-effort wrapper over `try_note_queue` for background turn-end, cancel, and crash paths
/// where there is no caller to reject.
pub(super) fn note_queue(key: &str) {
    let _ = try_note_queue(key);
}

fn note_queue_in(path: &Path, key: &str, queue: &[HeldPrompt], returned: &[QueuedMessage]) -> Result<()> {
    store::change(path, WHAT, |all: &mut Vec<Remembered>| {
        let Some(r) = all.iter_mut().find(|r| key_of(r.harness, &r.account, &r.id) == key) else {
            return false;
        };
        if r.queue == queue && r.returned == returned {
            return false;
        }
        r.queue = queue.to_vec();
        r.returned = returned.to_vec();
        true
    })?;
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

        let q1 = HeldPrompt { id: "acp-q-1".into(), at: 100, text: "Follow up".into(), author: Some(queue::QueueAuthor::User) };
        let r1 = QueuedMessage { id: "acp-q-0".into(), at: 50, text: "Earlier".into() };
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
}
