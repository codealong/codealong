//! Persistence for hosted ACP sessions (`hosted.json`): remembered sessions, turn markers
//! (`note_turn`, `sync_turn`), and updated fallback working directories (`note_cwd`).

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use super::{state, Claim, Hosted};
use crate::config;
use crate::model::Harness;
use crate::store;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub(super) struct Remembered {
    pub(super) harness: Harness,
    pub(super) account: String,
    pub(super) id: String,
    pub(super) cwd: String,
    /// When its running turn began, while it runs (`note_turn`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) turn: Option<i64>,
    /// When a turn that paused on a permission/form or was intentionally cancelled began, so a
    /// restart suppresses only that turn's harness-inferred `cut_off`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) paused_turn: Option<i64>,
}

/// How a hosted turn stands in `hosted.json`: actively working, paused/cancelled, or finished.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TurnMark {
    Active,
    Paused,
    Done,
}

/// What hosted.json holds, for the error when it doesn't read as that.
pub(super) const WHAT: &str = "a list of the sessions Codealong runs";

pub(super) fn remembered_path() -> PathBuf {
    config::support_dir().join("hosted.json")
}

/// The sessions to pick up again at launch. A file that doesn't parse gives none, and is left
/// as it is (`remember_in`).
pub(super) fn load_remembered() -> Vec<Remembered> {
    store::read_or_default(&remembered_path())
}

pub(super) fn remember(r: Remembered) {
    // Nobody waits on this as a session starts, so a failure is a notice.
    let path = remembered_path();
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

fn hosted_file_of(h: &Hosted) -> PathBuf {
    #[cfg(test)]
    if let Some(p) = &h.remembered_file {
        return p.clone();
    }
    let _ = h;
    remembered_path()
}

/// Notes in hosted.json how session `key`'s turn begun at `began` stands (`mark`). A later turn's
/// note stands over an earlier one's, whichever thread gets there first (a turn stopped as it was
/// picked up, followed by another), and an end takes off only its own. Only for a session
/// hosted.json has (`Hosted::remembered`); nothing waits on it, so a failure is a notice.
pub(super) fn note_turn(key: &str, began: i64, mark: TurnMark) {
    let _sync = TURN_SYNC.lock().unwrap_or_else(|e| e.into_inner());
    let Some((account, id, path)) = state().sessions.get(key).filter(|h| h.remembered).map(|h| (h.account.clone(), h.id.clone(), hosted_file_of(h))) else { return };
    let _ = store::noted(&path, note_turn_in(&path, &account, &id, began, mark));
}

/// Syncs `hosted.json`'s turn marker for `key` to its current in-memory state under `TURN_SYNC`:
/// active iff this exact turn (`h.since == began`) is still running, wasn't cancelled, and has no
/// unanswered permission/form waiting on the user. Ignores stale calls once a turn has ended or a
/// newer turn has begun.
pub(super) fn sync_turn(key: &str, began: i64) {
    let _sync = TURN_SYNC.lock().unwrap_or_else(|e| e.into_inner());
    let Some((account, id, mark, path)) = state().sessions.get(key).filter(|h| h.remembered && h.running && h.since == began).map(|h| {
        let active = !h.turn.as_ref().is_some_and(Claim::is_cancelled) && h.permissions.iter().all(|p| p.answering);
        let mark = if active { TurnMark::Active } else { TurnMark::Paused };
        (h.account.clone(), h.id.clone(), mark, hosted_file_of(h))
    }) else {
        return;
    };
    let _ = store::noted(&path, note_turn_in(&path, &account, &id, began, mark));
}

pub(super) fn note_turn_in(path: &Path, account: &str, id: &str, began: i64, mark: TurnMark) -> Result<()> {
    store::change(path, WHAT, |all: &mut Vec<Remembered>| {
        let Some(r) = all.iter_mut().find(|r| r.account == account && r.id == id) else { return false };
        let (to_turn, to_paused) = match mark {
            TurnMark::Active => (r.turn.max(Some(began)), r.paused_turn.filter(|&p| p > began)),
            TurnMark::Paused => (r.turn.filter(|&t| t != began), if r.turn.is_some_and(|t| t > began) { r.paused_turn } else { r.paused_turn.max(Some(began)) }),
            TurnMark::Done => (r.turn.filter(|&t| t != began), r.paused_turn.filter(|&p| p != began)),
        };
        let changed = r.turn != to_turn || r.paused_turn != to_paused;
        (r.turn, r.paused_turn) = (to_turn, to_paused);
        changed
    })?;
    Ok(())
}

/// Updates `hosted.json` when a remembered session resumed in a fallback folder.
pub(super) fn note_cwd(key: &str, cwd: &str) {
    let _sync = TURN_SYNC.lock().unwrap_or_else(|e| e.into_inner());
    let Some((account, id, path)) = state().sessions.get(key).filter(|h| h.remembered).map(|h| (h.account.clone(), h.id.clone(), hosted_file_of(h))) else { return };
    let _ = store::noted(&path, store::change(&path, WHAT, |all: &mut Vec<Remembered>| {
        all.iter_mut().find(|r| r.account == account && r.id == id && r.cwd != cwd).is_some_and(|r| { r.cwd = cwd.to_string(); true })
    }));
}
