//! Closing or releasing a hosted session from Codealong's ACP adapter.
//!
//! When a session is loaded in an adapter that advertises `sessionCapabilities.close`
//! (`claude-agent-acp`, `agy acp`, or `codex-acp` launched with `thread_unload_delay_secs = 0`)
//! and lets go of the session on close, `session/close` tears down its in-process query / loaded
//! thread and per-session workers while leaving the harness's on-disk transcript intact:
//!
//! - `close` / `close_when_idle` keep the session in Codealong's hosted map and `hosted.json` so
//!   it leaves `live` (freeing its worker on archive, Mark as done, Close idle sessions,
//!   hibernation or an idle review) and resumes via `session/resume` or `session/load` on the next
//!   prompt.
//! - `release` drops the session from Codealong's hosted map and `hosted.json` too so
//!   `acp::overlay` stops marking it hosted and `start::switch_place` can resume it elsewhere.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{bail, Result};
use serde_json::json;

use super::queue::QueueAuthor;
use super::remember::lock_turn_sync;
use super::{check_not_handing_over, hosted_file_of, key_of, notify, retire_if_stale, send_or_carry_on, set, state, Agent, CarriedOn, Change, Hosted, Remembered, State, REQUEST_TIMEOUT, WHAT};
use crate::config::AccountCfg;
use crate::model::Harness;
use crate::store;

/// How long `release`, `finish_close`, and `teardown_fresh` wait for an adapter's asynchronous
/// post-`session/close` unload (Codex's `thread/unsubscribe` with `thread_unload_delay_secs = 0`)
/// to release its exclusive lock file. Usually ~50–200 ms; generous enough for slow MCP teardown.
const UNLOCK_WAIT: Duration = Duration::from_secs(10);
const UNLOCK_POLL: Duration = Duration::from_millis(25);

/// Exclusive lifecycle / teardown operation currently holding `Hosted` so concurrent sends,
/// switches, releases, or idle dispatches serialize cleanly, and idle recovery only defers behind
/// a resumable `session/close` (`Closing`), never `Starting`, `Deleting`, or `Releasing`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum TearDown {
    #[default]
    None,
    /// Provisional `session/new` reservation (`reserve_fresh` / `commit_fresh` / `teardown_fresh`).
    Starting,
    /// Resumable `session/close` (`close` / `close_when_idle` / `claim_close`).
    Closing,
    /// Non-resumable `session/delete` (`delete_held`).
    Deleting,
    /// Permanent `release` (`session/close` + `unremember_in`).
    Releasing,
}

impl TearDown {
    pub(super) fn is_active(self) -> bool {
        self != Self::None
    }
}

/// Sends `session/close` for `id`, treating an already-evicted session or an adapter that exited
/// meanwhile as closed.
pub(super) fn send_close(ag: &Agent, id: &str) -> Result<()> {
    let closed = ag.request("session/close", json!({ "sessionId": id }), Some(REQUEST_TIMEOUT));
    let already_gone = match &closed {
        Ok(_) => true,
        Err(_) if ag.client.is_closed() => true,
        Err(e) => super::lost::not_held(e) || e.to_string().to_ascii_lowercase().contains("session not found"),
    };
    if already_gone { Ok(()) } else { closed.map(|_| ()) }
}

/// The harness named at the front of a session key (`<harness>:<account>:<id>`).
pub(super) fn harness_of(key: &str) -> Option<Harness> {
    key.split(':').next().and_then(crate::config::harness_named)
}

/// Whether the hosted session `key` currently has a live, loaded, writable adapter process (rather
/// than being stopped/unloaded after an adapter exit or server restart).
pub fn is_live(key: &str) -> bool {
    adapter_pid(key).is_some()
}

/// The live process holding this session, even across a server handover. All the sessions
/// loaded on the same account may share it.
pub(crate) fn adapter_pid(key: &str) -> Option<u32> {
    let st = state();
    let h = st.sessions.get(key).filter(|h| h.loaded && !h.teardown.is_active())?;
    st.agents.get(&h.account).filter(|a| a.client.is_writable()).map(|a| a.client.pid())
}

/// Each live adapter's process and the account it runs. There's one per account, started with
/// that account's sign-in, so whatever runs under it runs on that account, whichever of its
/// sessions it's for.
pub(crate) fn live_adapters() -> Vec<(u32, String)> {
    state().agents.iter().filter(|(_, a)| a.client.is_writable()).map(|(account, a)| (a.client.pid(), account.clone())).collect()
}

/// Sends `text` to `key` ONLY if `key` is currently loaded in a live, writable ACP adapter —
/// sharing `send_or_carry_on`'s turn-start and rollback transitions while validating `pre_commit`
/// under `TURN_SYNC` immediately before committing the live turn (and refusing to enqueue behind
/// a newly started running turn so an async aside reply can never land as ordinary text after a
/// newer question replaces it). Returns `Ok(None)` when stopped, unloaded, unwritable, busy, or
/// when `pre_commit` returns false. `pre_commit` must not acquire `acp::state()`.
pub fn send_live_if(
    a: &AccountCfg,
    key: &str,
    text: &str,
    author: Option<QueueAuthor>,
    pre_commit: &dyn Fn() -> bool,
) -> Result<Option<crate::send::Sent>> {
    match send_or_carry_on(a, key, text, None, author, None, None, true, Some(pre_commit))? {
        Some(CarriedOn::Sent(s)) => Ok(Some(s)),
        _ => Ok(None),
    }
}

/// Whether a session `ag` picked up still holds its on-disk lock after `session/close`
/// (`Acp::holds_lock_after_close`).
fn holds_lock_after_close(harness: Harness, ag: &Agent) -> bool {
    super::slot::above().acp(harness).is_some_and(|a| a.holds_lock_after_close(ag.told.as_ref(), ag.packages.as_deref()))
}

/// On-disk writer lock for session `id` when `ag`'s harness frees its lock asynchronously right
/// after `session/close` returns (`Acp::session_lock_file`).
fn lock_file_of(ag: &Agent, id: &str) -> Option<PathBuf> {
    let (harness, home) = ag.who.as_ref()?;
    super::slot::above().acp(*harness)?.session_lock_file(home, id)
}

/// Waits up to `wait` for `path` to no longer be exclusively locked by another process.
fn wait_for_unlock(path: &Path, wait: Duration) -> bool {
    wait_for_unlock_with(path, wait, crate::procs::held_exclusively)
}

fn wait_for_unlock_with(path: &Path, wait: Duration, mut held: impl FnMut(&Path) -> bool) -> bool {
    if !held(path) {
        return true;
    }
    let deadline = std::time::Instant::now() + wait;
    while std::time::Instant::now() < deadline {
        std::thread::sleep(UNLOCK_POLL);
        if !held(path) {
            return true;
        }
    }
    !held(path)
}

fn ensure_unlocked(ag: &Agent, id: &str, wait: Duration) -> Result<()> {
    if let Some(path) = lock_file_of(ag, id) {
        if !wait_for_unlock(&path, wait) {
            let word = ag.who.as_ref().map(|(h, _)| h.word()).unwrap_or("Its agent");
            bail!("{word}'s Codealong agent didn't let go of this session's lock in time. Try again in a moment.");
        }
    }
    Ok(())
}

/// Whether `key` is held by an alive ACP adapter whose `session/close` frees its per-session
/// worker without keeping an on-disk lock (`agy acp --process-per-session`, `claude-agent-acp`,
/// or `codex-acp` launched with `thread_unload_delay_secs = 0`).
pub fn can_close(key: &str, harness: Harness) -> bool {
    let st = state();
    let Some(h) = st.sessions.get(key) else { return false };
    h.held && !h.teardown.is_active() && st.agents.get(&h.account).is_some_and(|a| !a.client.is_closed() && a.can("close") && !holds_lock_after_close(harness, a))
}

/// Whether `key` can be closed while idle and still picked back up seamlessly on the next prompt
/// (`can_close`, plus the adapter offers `session/resume` or `session/load`).
pub fn can_hibernate(key: &str, harness: Harness) -> bool {
    let st = state();
    let Some(h) = st.sessions.get(key) else { return false };
    h.held
        && !h.teardown.is_active()
        && st.agents.get(&h.account).is_some_and(|a| !a.client.is_closed() && a.can("close") && (a.can("resume") || a.can("load")) && !holds_lock_after_close(harness, a))
}

/// Closes session `key` in its ACP adapter while keeping it hosted in Codealong (`hosted.json`),
/// freeing its per-session worker process. Returns whether a held session was closed. Refuses
/// while a turn or permission prompt is active.
pub fn close(key: &str, harness: Harness) -> Result<bool> {
    check_not_handing_over()?;
    let (ag, id) = {
        let mut guard = state();
        let st = &mut *guard;
        let Some(h) = st.sessions.get(key) else { return Ok(false) };
        if st.agents.get(&h.account).is_some_and(|a| holds_lock_after_close(harness, a)) {
            return Ok(false);
        }
        if h.teardown.is_active() {
            bail!("It's being archived.");
        }
        if h.running || !h.permissions.is_empty() {
            bail!("It's taking a turn in Codealong: stop it first.");
        }
        if !h.held {
            return Ok(false);
        }
        let Some(ag) = st.agents.get(&h.account).filter(|a| !a.client.is_closed() && a.can("close") && !holds_lock_after_close(harness, a)).cloned() else { return Ok(false) };
        let id = h.id.clone();
        if let Some(h) = st.sessions.get_mut(key) {
            h.loaded = false;
            h.teardown = TearDown::Closing;
            h.close_after_turn = false;
        }
        (ag, id)
    };
    finish_close(&ag, key, &id)?;
    Ok(true)
}

/// Best-effort worker cleanup when a session is archived (`Handle::set_archived`): closes its ACP
/// worker in the background when idle, or schedules it to close as soon as its running turn ends
/// (`run_turn` -> `claim_close`). Never blocks or fails archiving.
pub fn close_when_idle(key: &str) {
    if check_not_handing_over().is_err() {
        return;
    }
    let Some(harness) = harness_of(key) else { return };
    let claimed = {
        let mut guard = state();
        let st = &mut *guard;
        let Some(h) = st.sessions.get(key) else { return };
        if h.teardown.is_active() {
            return;
        }
        if st.agents.get(&h.account).is_some_and(|a| holds_lock_after_close(harness, a)) {
            return;
        }
        // A session still being resumed/loaded (`h.loading > 0`) isn't `held` yet; record the
        // deferred close so `Loading::drop` or `run_turn` sends `session/close` once pickup lands.
        if h.loading > 0 {
            if let Some(h) = st.sessions.get_mut(key) {
                h.close_after_turn = true;
            }
            return;
        }
        if !h.held {
            return;
        }
        let Some(ag) = st.agents.get(&h.account).filter(|a| !a.client.is_closed() && a.can("close")).cloned() else { return };
        if h.running || !h.permissions.is_empty() {
            if let Some(h) = st.sessions.get_mut(key) {
                h.close_after_turn = true;
            }
            return;
        }
        let id = h.id.clone();
        if let Some(h) = st.sessions.get_mut(key) {
            h.loaded = false;
            h.teardown = TearDown::Closing;
            h.close_after_turn = false;
        }
        (ag, id)
    };
    notify(Change::Board);
    let owned_key = key.to_string();
    let (ag, id) = claimed;
    let spawn = std::thread::Builder::new().name("codealong-acp-close".into()).spawn(move || {
        if let Err(e) = finish_close(&ag, &owned_key, &id) {
            eprintln!("codealong: couldn't close archived {owned_key}: {e:#}");
        }
    });
    if let Err(e) = spawn {
        eprintln!("codealong: couldn't start close for archived {key}: {e}");
        set(key, |h| {
            h.teardown = TearDown::None;
        });
        notify(Change::Board);
        super::handover::on_close_finished(key);
    }
}

/// Cancels a deferred worker close queued while a session was working (e.g. when unarchived).
pub fn cancel_close_when_idle(key: &str) {
    set(key, |h| h.close_after_turn = false);
}

/// Returns whether `h` has no active turn or pickup/cancel/teardown guard blocking idle dispatch
/// registration (`Loading::drop` and `cancel`). Unlike `deferred_close_ready`, this intentionally
/// ignores `autonomous_busy` and `permissions` so `dispatch_idle_session` still parks
/// `DispatchPhase::Waiting` and sets `h.dispatch_idle = true` for the next `Idle` scan or
/// permission withdrawal to wake.
pub(super) fn idle_dispatch_ready(h: &Hosted) -> bool {
    !h.running && h.loading == 0 && h.cancelling == 0 && !h.teardown.is_active()
}

/// Returns whether `h` is idle and eligible to run a deferred archive close (with at most
/// `expected_loading` `Loading` guards still being unwound by the caller).
pub(super) fn deferred_close_ready(h: &Hosted, expected_loading: usize) -> bool {
    !h.running
        && h.loading <= expected_loading
        && h.cancelling == 0
        && !h.autonomous_busy
        && h.permissions.is_empty()
        && !h.teardown.is_active()
}

/// Claims a deferred archive close when `h.close_after_turn` is armed and
/// `deferred_close_ready(h, expected_loading)` holds, consuming `h.close_after_turn` only when
/// eligible and transitioning `h` to `loaded = false, teardown = TearDown::Closing`.
pub(super) fn claim_deferred_close(st: &mut State, key: &str, expected_loading: usize) -> Option<(Arc<Agent>, String)> {
    let eligible = st.sessions.get(key).is_some_and(|h| h.close_after_turn && deferred_close_ready(h, expected_loading));
    if !eligible {
        return None;
    }
    if let Some(h) = st.sessions.get_mut(key) {
        h.close_after_turn = false;
    }
    claim_close(st, key)
}

/// Claims a deferred close under the `state()` lock right as `run_turn` returns to idle, marking
/// the session `loaded = false, teardown = TearDown::Closing` so nothing races in before
/// `finish_close`.
pub(super) fn claim_close(st: &mut State, key: &str) -> Option<(Arc<Agent>, String)> {
    let harness = harness_of(key)?;
    let h = st.sessions.get(key)?;
    if !h.held || h.teardown.is_active() || h.running || !h.permissions.is_empty() {
        return None;
    }
    let ag = st.agents.get(&h.account).filter(|a| !a.client.is_closed() && a.can("close") && !holds_lock_after_close(harness, a)).cloned()?;
    let id = h.id.clone();
    if let Some(h) = st.sessions.get_mut(key) {
        h.loaded = false;
        h.teardown = TearDown::Closing;
    }
    Some((ag, id))
}

/// Completes a claimed `close` / `close_when_idle` / deferred close: sends `session/close`, waits
/// for any asynchronous post-close writer lock to drop, and clears `held` on success, or restores
/// `teardown = TearDown::None` (keeping `held = true`) on error so a retry still closes it.
pub(super) fn finish_close(ag: &Arc<Agent>, key: &str, id: &str) -> Result<()> {
    finish_close_with_wait(ag, key, id, UNLOCK_WAIT)
}

fn finish_close_with_wait(ag: &Arc<Agent>, key: &str, id: &str, unlock_wait: Duration) -> Result<()> {
    if let Err(e) = send_close(ag, id).and_then(|()| ensure_unlocked(ag, id, unlock_wait)) {
        set(key, |h| {
            h.teardown = TearDown::None;
        });
        notify(Change::Board);
        retire_if_stale(&ag.account);
        super::handover::on_close_finished(key);
        return Err(e);
    }
    set(key, |h| {
        h.loaded = false;
        h.held = false;
        h.teardown = TearDown::None;
        h.close_after_turn = false;
        h.autonomous_busy = false;
        h.background_waiting = false;
        h.autonomous_at = 0;
    });
    notify(Change::Board);
    retire_if_stale(&ag.account);
    super::handover::on_close_finished(key);
    Ok(())
}

/// Ends a session the account's process has picked up with the agent's `session/delete`, where
/// it offers that, and says whether it did: false when the process doesn't hold the session,
/// which is then the harness's to act on as it would any other. What a delete does is the
/// adapter's to say, so only a harness whose adapter's is known calls this: codex-acp's archives
/// the thread through its own app-server, the one that holds it (codex/mod.rs `archive`). One
/// taking a turn is refused rather than stopped.
pub fn delete_held(account: &str, harness: Harness, id: &str) -> Result<bool> {
    check_not_handing_over()?;
    let key = key_of(harness, account, id);
    let ag = {
        let mut guard = state();
        let st = &mut *guard;
        let Some(ag) = st.agents.get(account).filter(|a| !a.client.is_closed() && a.can("delete")).cloned() else { return Ok(false) };
        let Some(h) = st.sessions.get_mut(&key) else { return Ok(false) };
        if h.teardown.is_active() {
            bail!("It's being archived.");
        }
        if !h.held {
            return Ok(false);
        }
        if h.running {
            bail!("It's taking a turn in Codealong: stop it first.");
        }
        // Taken out of the process from here, under the lock a send takes too: a send meanwhile
        // is refused rather than written to a session being closed, and one after picks it up
        // again from its history, as it must after a delete that failed part way (codex-acp
        // closes the session before it archives the thread).
        h.loaded = false;
        h.teardown = TearDown::Deleting;
        ag
    };
    let deleted = ag.request("session/delete", json!({ "sessionId": id }), Some(REQUEST_TIMEOUT));
    // The process lets go of a session it deleted. One it failed to may still be its, so trying
    // again goes there too.
    let ok = deleted.is_ok();
    set(&key, |h| {
        h.teardown = TearDown::None;
        if ok {
            h.held = false;
        }
    });
    super::handover::clear_active_idle_dispatch(&key);
    notify(Change::Board);
    drop(ag);
    retire_if_stale(account);
    deleted?;
    Ok(true)
}

/// Checks whether `h` can be released from Codealong right now: not being archived, not mid-turn
/// or waiting on a permission/form, and not held by an adapter that keeps its on-disk lock after
/// `session/close` (Codex's `codex-acp`).
fn check_releasable(st: &State, h: &Hosted, harness: Harness) -> Result<()> {
    if h.teardown.is_active() {
        bail!("It's being archived.");
    }
    if h.loading > 0 {
        bail!("It's being picked up in Codealong: wait a moment.");
    }
    if h.running || !h.permissions.is_empty() {
        bail!("It's taking a turn in Codealong: stop it first.");
    }
    if h.starting_prompt.is_some() || !h.priority_next.is_empty() || h.steering.is_some() || !h.queue.is_empty() {
        bail!("Codealong still holds queued messages for this session: open it to review or remove them first.");
    }
    check_lasting(st, h, harness)
}

/// What `check_releasable` refuses whatever the session's turn does: its being archived, prompts
/// to put back in its box, and a lock its agent holds while it runs.
fn check_lasting(st: &State, h: &Hosted, harness: Harness) -> Result<()> {
    if h.teardown.is_active() {
        bail!("It's being archived.");
    }
    if !h.returned.is_empty() {
        bail!("Codealong still holds unsent prompts to put back in this session's reply box: open the session first so they aren't lost.");
    }
    let keeps_lock = st.agents.get(&h.account).is_some_and(|a| {
        a.client.is_writable() && (holds_lock_after_close(harness, a) || (lock_file_of(a, &h.id).is_some() && !a.can("close")))
    });
    if h.held && keeps_lock {
        bail!("{}'s Codealong agent holds this session's lock while it runs, so another terminal or its app can't write to it.", harness.word());
    }
    Ok(())
}

/// Whether session `key` could be released once its turn ends and what it asks is answered, for a
/// move asked while it's busy (placemove.rs): what `can_release` refuses whatever the turn does.
pub fn can_release_later(key: &str, harness: Harness) -> Result<()> {
    check_not_handing_over()?;
    let st = state();
    let Some(h) = st.sessions.get(key) else { return Ok(()) };
    check_lasting(&st, h, harness)
}

/// Checks whether session `key` can be released from Codealong right now without modifying state.
/// Returns `Ok(())` when the session isn't hosted here.
pub fn can_release(key: &str, harness: Harness) -> Result<()> {
    check_not_handing_over()?;
    let st = state();
    let Some(h) = st.sessions.get(key) else { return Ok(()) };
    check_releasable(&st, h, harness)
}

/// Closes session `key` in its ACP adapter (where loaded and supported), waits for any
/// asynchronous post-close writer lock to clear, drops it from Codealong's hosted map, and
/// removes it from `hosted.json`. Returns whether the session was hosted here.
pub fn release(key: &str, harness: Harness) -> Result<bool> {
    release_with_wait(key, harness, UNLOCK_WAIT)
}

fn release_with_wait(key: &str, harness: Harness, unlock_wait: Duration) -> Result<bool> {
    check_not_handing_over()?;
    let (ag, was_held, lock_file, account, id, hosted_file) = {
        let mut guard = state();
        let st = &mut *guard;
        let Some(h) = st.sessions.get(key) else { return Ok(false) };
        check_releasable(st, h, harness)?;
        let account = h.account.clone();
        let id = h.id.clone();
        let was_held = h.held;
        let hosted_file = h.remembered.then(|| hosted_file_of(h)).flatten();
        let existing = st.agents.get(&account);
        let lock_file = existing.and_then(|a| lock_file_of(a, &id));
        // Gate on `h.held` (as `delete_held` does), not `h.loaded`: a failed `session/close` or
        // `delete_held` clears `loaded` while keeping `held = true`, so a retry still closes the
        // session in the adapter instead of dropping it locally while the adapter holds it.
        let close = if was_held { existing.filter(|a| !a.client.is_closed() && a.can("close")).cloned() } else { None };
        // Keep the session reserved (`teardown = TearDown::Releasing`) across `session/close`,
        // post-close unlock waiting, and `unremember_in` so a failure can be retried cleanly
        // without letting `switch_place` launch the session elsewhere while still locked or hosted.
        if let Some(h) = st.sessions.get_mut(key) {
            h.loaded = false;
            h.teardown = TearDown::Releasing;
            h.config_owner.0.invalidate();
        }
        (close, was_held, lock_file, account, id, hosted_file)
    };

    let closed = match ag {
        Some(ag) => {
            let r = send_close(&ag, &id);
            drop(ag);
            r.and_then(|()| match lock_file {
                Some(path) if !wait_for_unlock(&path, unlock_wait) => {
                    Err(anyhow::anyhow!("{}'s Codealong agent didn't let go of this session's lock in time. Try moving it again in a moment.", harness.word()))
                }
                _ => Ok(()),
            })
        }
        None if was_held => match lock_file {
            Some(path) if !wait_for_unlock(&path, unlock_wait) => {
                Err(anyhow::anyhow!("{}'s Codealong agent didn't let go of this session's lock in time. Try moving it again in a moment.", harness.word()))
            }
            _ => Ok(()),
        },
        None => match lock_file {
            // Not held by Codealong's adapter (`finish_close` only clears `held` once unlocked),
            // so an active lock here belongs to another terminal or app: probe once without waiting.
            Some(path) if crate::procs::held_exclusively(&path) => {
                Err(anyhow::anyhow!("Another terminal or app holds this session's lock; close it there first."))
            }
            _ => Ok(()),
        },
    };
    if let Err(e) = closed {
        set(key, |h| {
            h.teardown = TearDown::None;
            h.reset_config_owner();
        });
        notify(Change::Board);
        super::handover::on_close_finished(key);
        retire_if_stale(&account);
        return Err(e);
    }
    set(key, |h| h.held = false);

    {
        let _sync = lock_turn_sync();
        if let Some(path) = hosted_file {
            if let Err(e) = store::noted(&path, unremember_in(&path, harness, &account, &id)) {
                drop(_sync);
                set(key, |h| {
                    h.teardown = TearDown::None;
                    h.reset_config_owner();
                });
                notify(Change::Board);
                super::handover::on_close_finished(key);
                retire_if_stale(&account);
                return Err(e);
            }
        }
        {
            let mut st = state();
            st.sessions.remove(key);
            st.modes.remove(key);
        }
        super::remember::clear_unflushed_queue(key);
        super::handover::clear_active_idle_dispatch(key);
    }
    notify(Change::Board);
    retire_if_stale(&account);
    Ok(true)
}

/// Error wrapper marking a failed `acp::start_as` whose adapter session could not be torn down
/// cleanly (or whose `session/new` outcome is uncertain), so `start_at` preserves its worktree.
#[derive(Debug)]
pub(crate) struct KeepWorktree {
    pub cause: anyhow::Error,
    pub detail: String,
}

impl KeepWorktree {
    pub(super) fn retained(cause: anyhow::Error, key: &str, cwd: &str) -> anyhow::Error {
        anyhow::Error::new(Self { cause, detail: format!("session {key} is still held in {cwd}, so its folder was kept") })
    }
    pub(super) fn uncertain(cause: anyhow::Error, cwd: &str) -> anyhow::Error {
        anyhow::Error::new(Self { cause, detail: format!("session creation wasn't confirmed, so its folder {cwd} was kept") })
    }
}

impl std::fmt::Display for KeepWorktree {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({})", self.cause, self.detail)
    }
}

impl std::error::Error for KeepWorktree {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.cause.source()
    }
}

/// Reserves `key` in `state().sessions` with `teardown: TearDown::Starting` right after
/// `session/new` returns an ID so no concurrent `adopt`, `send`, `cancel`, `close`, or `release`
/// can claim `key` while `start_mode`, `tune`, initial `hosted.json` persistence, or
/// `teardown_fresh` runs. Returns `false` if `key` is already owned in `state().sessions`.
pub(super) fn reserve_fresh(harness: Harness, account: &str, id: &str, cwd: &str) -> bool {
    let key = key_of(harness, account, id);
    let mut st = state();
    if st.sessions.contains_key(&key) {
        return false;
    }
    st.sessions.insert(
        key,
        Hosted {
            account: account.to_string(),
            id: id.to_string(),
            cwd: cwd.to_string(),
            loaded: false,
            held: true,
            teardown: TearDown::Starting,
            remembered: false,
            ..Default::default()
        },
    );
    true
}

/// Outcome of committing a freshly created session into `state().sessions`.
pub(super) enum CommitFresh {
    /// Installed live (`loaded: true, held: true`) on the creating adapter.
    Committed,
    /// Creating adapter exited while persisting `hosted.json`: installed an unloaded, retryable
    /// entry with any user-authored initial prompt moved to `returned` so memory and disk agree.
    AdapterDied,
    /// Reservation slot was no longer ours.
    Missing,
}

/// Commits a freshly started session into `state().sessions`, replacing our `reserve_fresh`
/// tombstone only if it is still ours (`teardown == TearDown::Starting`). When the creating
/// adapter `ag` exited during persistence (`let_go` cleared `held` while leaving `teardown`),
/// installs an unloaded, idle, retryable entry with any unsent user prompt moved to `returned` so
/// memory stays consistent with the already-persisted `hosted.json` row.
pub(super) fn commit_fresh(ag: &Agent, key: &str, mut hosted: Hosted) -> CommitFresh {
    let mut st = state();
    let same_live = ag.client.is_writable() && st.agents.get(&hosted.account).is_some_and(|cur| std::ptr::eq(cur.as_ref(), ag));
    let Some(slot) = st.sessions.get_mut(key).filter(|h| h.teardown == TearDown::Starting) else {
        return CommitFresh::Missing;
    };
    if !same_live || !slot.held {
        hosted.loaded = false;
        hosted.held = false;
        hosted.teardown = TearDown::None;
        hosted.running = false;
        hosted.turn = None;
        hosted.prompt_id = None;
        hosted.since = super::now_ms();
        hosted.error = Some("Its agent stopped.".into());
        let _ = super::queue::return_all(&mut hosted, super::queue::unread::Ended::Failed);
        *slot = hosted;
        return CommitFresh::AdapterDied;
    }
    *slot = hosted;
    CommitFresh::Committed
}

/// Tears down a provisional `acp::start` session created by `session/new` when setup (`start_mode`,
/// `tune`, or initial `hosted.json` persistence) fails before returning its key. Returns `true`
/// only when the adapter no longer holds the session or its on-disk lock so `start_at` may roll
/// back a newly created worktree. Otherwise keeps visible, retryable ownership in
/// `state().sessions` (with `since` and `error` set so `acp::has_turn` keeps it on the board) and
/// returns `false`.
pub(super) fn teardown_fresh(
    ag: &Agent,
    harness: Harness,
    account: &str,
    id: &str,
    cwd: &str,
    options: serde_json::Value,
    model: Option<&str>,
    cause: &anyhow::Error,
    reserved: bool,
    #[cfg(test)] remembered_file: Option<std::path::PathBuf>,
) -> bool {
    let key = key_of(harness, account, id);
    if !reserved && !reserve_fresh(harness, account, id, cwd) {
        return false;
    }
    if ag.client.is_closed() {
        let mut st = state();
        if st.sessions.get(&key).is_some_and(|h| h.teardown == TearDown::Starting) {
            st.sessions.remove(&key);
        }
        return true;
    }
    let holds_lock = holds_lock_after_close(harness, ag);
    let close_attempted = !holds_lock && ag.can("close");
    if close_attempted && send_close(ag, id).is_ok() && ensure_unlocked(ag, id, UNLOCK_WAIT).is_ok() {
        let mut st = state();
        if st.sessions.get(&key).is_some_and(|h| h.teardown == TearDown::Starting) {
            st.sessions.remove(&key);
        }
        return true;
    }
    // Keep visible, retryable ownership in `state().sessions` (with `since` and `error` so
    // `acp::has_turn` keeps even an empty Codex thread on the board) while the adapter holds it.
    let err_msg = if holds_lock {
        format!("{cause:#} — {} holds session {key} in {cwd} while its agent runs, so its folder was kept.", harness.word())
    } else {
        format!("{cause:#} — couldn't release session {key} in {cwd}, so its folder was kept.")
    };
    let updated = {
        let mut st = state();
        if let Some(slot) = st.sessions.get_mut(&key).filter(|h| h.teardown == TearDown::Starting) {
            *slot = Hosted {
                account: account.to_string(),
                id: id.to_string(),
                cwd: cwd.to_string(),
                loaded: !close_attempted,
                held: true,
                since: super::now_ms(),
                error: Some(err_msg),
                no_model: super::no_model(&options, model),
                options,
                remembered: true,
                #[cfg(test)]
                remembered_file,
                ..Default::default()
            };
            true
        } else {
            false
        }
    };
    if updated {
        super::remember_for(&key, Remembered::new(harness, account.to_string(), id.to_string(), cwd.to_string()));
        notify(Change::Board);
    }
    false
}

/// Removes a session from `hosted.json`, under the file's lock, leaving every other entry intact.
/// Lets `store::change` distinguish a missing file (`NotFound`) from permission/metadata errors so
/// an untraversable parent directory fails instead of looking missing.
fn unremember_in(path: &Path, harness: Harness, account: &str, id: &str) -> Result<()> {
    store::change(path, WHAT, |all: &mut Vec<Remembered>| {
        let before = all.len();
        all.retain(|x| !(x.harness == harness && x.account == account && x.id == id));
        all.len() != before
    })?;
    Ok(())
}

#[cfg(test)]
pub(crate) fn with_held_running_for_test(account: &str, key: &str, f: impl FnOnce() -> bool) -> bool {
    let ag = tests::fake_agent(account, serde_json::json!({ "sessionCapabilities": { "close": {} } }), "sleep 5");
    {
        let mut st = state();
        st.agents.insert(account.into(), ag.clone());
        st.sessions.insert(key.into(), Hosted { account: account.into(), id: "t1".into(), cwd: "/w".into(), loaded: true, held: true, running: true, ..Default::default() });
    }
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = f();
        state().sessions.get(key).is_some_and(|h| h.close_after_turn)
    }));
    {
        let mut st = state();
        st.sessions.remove(key);
        st.agents.remove(account);
    }
    drop(ag);
    match result {
        Ok(v) => v,
        Err(p) => std::panic::resume_unwind(p),
    }
}

#[cfg(test)]
pub(crate) fn with_unloaded_hosted_for_test(account: &str, key: &str, f: impl FnOnce()) {
    {
        let mut st = state();
        st.sessions.insert(key.into(), Hosted { account: account.into(), id: "t-unloaded".into(), cwd: "/w".into(), loaded: false, held: false, ..Default::default() });
    }
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
    state().sessions.remove(key);
    if let Err(p) = result {
        std::panic::resume_unwind(p);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::acp::{remember_in, Agent, Permission};
    use crate::rpc;
    use std::sync::{Arc, Mutex};

    pub(super) fn fake_agent(account: &str, caps: serde_json::Value, script: &str) -> Arc<Agent> {
        let mut cmd = std::process::Command::new(crate::procs::posix_tool("sh"));
        cmd.args(["-c", script]);
        // A folder each: `test_dir` empties its folder, under another test writing its log there.
        let log = std::fs::File::create(store::test_dir(&format!("acp-release-log-{account}")).join("log")).unwrap();
        let client = rpc::Client::spawn(cmd, rpc::Stderr::Log(log), rpc::Wire::JsonRpc2, |_, _| {}).unwrap();
        Arc::new(Agent { account: account.into(), who: None, packages: None, told: Some(crate::acp::client_capabilities()), client, caps: Mutex::new(caps), leases: std::sync::atomic::AtomicUsize::new(0) })
    }

    #[test]
    fn unremember_removes_only_matching_entry_and_leaves_unreadable_files_alone() {
        let dir = store::test_dir("acp-unremember");
        let path = dir.join("hosted.json");
        let a = Remembered::new(Harness::Claude, "claude".into(), "s1".into(), "/w".into());
        let b = Remembered::new(Harness::Claude, "claude".into(), "s2".into(), "/w".into());
        remember_in(&path, a.clone()).unwrap();
        remember_in(&path, b.clone()).unwrap();

        unremember_in(&path, Harness::Claude, "claude", "s1").unwrap();
        let left: Vec<Remembered> = store::read_or_default(&path);
        assert_eq!(left, vec![b]);

        // Unreadable file is refused and kept intact.
        let bad = dir.join("bad.json");
        std::fs::write(&bad, "{not json").unwrap();
        assert!(unremember_in(&bad, Harness::Claude, "claude", "s1").is_err());
        assert_eq!(std::fs::read_to_string(&bad).unwrap(), "{not json");
    }

    #[test]
    fn release_drops_unloaded_hosted_session_and_refuses_busy_ones() {
        let key_idle = "claude:test-rel-acct:idle-1";
        let key_run = "claude:test-rel-acct:run-1";
        let key_perm = "claude:test-rel-acct:perm-1";
        let key_del = "claude:test-rel-acct:del-1";

        {
            let mut st = state();
            st.sessions.insert(key_idle.into(), Hosted { account: "test-rel-acct".into(), id: "idle-1".into(), cwd: "/w".into(), ..Default::default() });
            st.sessions.insert(key_run.into(), Hosted { account: "test-rel-acct".into(), id: "run-1".into(), cwd: "/w".into(), running: true, ..Default::default() });
            st.sessions.insert(
                key_perm.into(),
                Hosted {
                    account: "test-rel-acct".into(),
                    id: "perm-1".into(),
                    cwd: "/w".into(),
                    permissions: vec![Permission { rpc: json!(1), tool_call: "t1".into(), label: "Bash".into(), input: None, options: vec![], plan: false, answering: false, asked_at: 1, form: None, link: None }],
                    ..Default::default()
                },
            );
            st.sessions.insert(key_del.into(), Hosted { account: "test-rel-acct".into(), id: "del-1".into(), cwd: "/w".into(), teardown: TearDown::Deleting, ..Default::default() });
        }

        assert!(release(key_idle, Harness::Claude).unwrap());
        assert!(!state().sessions.contains_key(key_idle));
        assert!(!release(key_idle, Harness::Claude).unwrap(), "releasing a non-hosted key is a no-op");

        assert!(can_release(key_run, Harness::Claude).unwrap_err().to_string().contains("taking a turn"));
        assert!(release(key_run, Harness::Claude).unwrap_err().to_string().contains("taking a turn"));
        assert!(can_release(key_perm, Harness::Claude).unwrap_err().to_string().contains("taking a turn"));
        assert!(can_release(key_del, Harness::Claude).unwrap_err().to_string().contains("archived"));

        let mut st = state();
        st.sessions.remove(key_run);
        st.sessions.remove(key_perm);
        st.sessions.remove(key_del);
    }

    #[test]
    fn release_calls_session_close_on_loaded_claude_adapter() {
        let acct = "test-rel-close-claude";
        let key = "claude:test-rel-close-claude:c1";
        let ag = fake_agent(
            acct,
            json!({ "sessionCapabilities": { "close": {} } }),
            // Reads one JSON-RPC request line and replies with an empty result matching its id.
            r#"read line; id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p'); printf '{"jsonrpc":"2.0","id":%s,"result":{}}\n' "$id"; sleep 5"#,
        );
        {
            let mut st = state();
            st.agents.insert(acct.into(), ag.clone());
            st.sessions.insert(key.into(), Hosted { account: acct.into(), id: "c1".into(), cwd: "/w".into(), loaded: true, held: true, ..Default::default() });
        }

        assert!(release(key, Harness::Claude).unwrap());
        assert!(!state().sessions.contains_key(key));

        state().agents.remove(acct);
        drop(ag);
    }

    #[test]
    fn release_retries_session_close_after_transient_failure() {
        let acct = "test-rel-retry-claude";
        let key = "claude:test-rel-retry-claude:r1";
        let log_dir = store::test_dir("acp-release-retry");
        let calls = log_dir.join("calls.log");
        let script = format!(
            r#"n=0; while read line; do n=$((n+1)); printf '%s\n' "$line" >> '{}'; id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p'); if [ "$n" -eq 1 ]; then printf '{{"jsonrpc":"2.0","id":%s,"error":{{"code":-32000,"message":"temporary busy"}}}}\n' "$id"; else printf '{{"jsonrpc":"2.0","id":%s,"result":{{}}}}\n' "$id"; fi; done"#,
            calls.display()
        );
        let ag = fake_agent(acct, json!({ "sessionCapabilities": { "close": {} } }), &script);
        {
            let mut st = state();
            st.agents.insert(acct.into(), ag.clone());
            st.sessions.insert(key.into(), Hosted { account: acct.into(), id: "r1".into(), cwd: "/w".into(), loaded: true, held: true, ..Default::default() });
        }

        // First attempt fails: session stays in map with held = true and deleting = false.
        let err = release(key, Harness::Claude).unwrap_err().to_string();
        assert!(err.contains("temporary busy"), "{err}");
        {
            let st = state();
            let h = st.sessions.get(key).expect("session stays hosted after failed close");
            assert!(h.held);
            assert!(!h.teardown.is_active());
        }

        // Second attempt must still send `session/close` and succeed.
        assert!(release(key, Harness::Claude).unwrap());
        assert!(!state().sessions.contains_key(key));
        let sent = std::fs::read_to_string(&calls).unwrap();
        assert_eq!(sent.lines().filter(|l| l.contains("\"session/close\"")).count(), 2, "{sent}");

        state().agents.remove(acct);
        drop(ag);
    }

    #[test]
    fn release_refuses_loaded_codex_session_while_allowing_unloaded_one() {
        let acct = "test-rel-codex";
        let held_key = "codex:test-rel-codex:t-held";
        let unloaded_key = "codex:test-rel-codex:t-unloaded";
        let ag = fake_agent(acct, json!({ "sessionCapabilities": { "close": {} } }), "sleep 5");
        {
            let mut st = state();
            st.agents.insert(acct.into(), ag.clone());
            st.sessions.insert(held_key.into(), Hosted { account: acct.into(), id: "t-held".into(), cwd: "/w".into(), loaded: true, held: true, ..Default::default() });
            st.sessions.insert(unloaded_key.into(), Hosted { account: acct.into(), id: "t-unloaded".into(), cwd: "/w".into(), loaded: false, held: false, ..Default::default() });
        }

        let err = can_release(held_key, Harness::Codex).unwrap_err().to_string();
        assert!(err.contains("lock"), "{err}");
        assert!(release(held_key, Harness::Codex).is_err());
        assert!(state().sessions.contains_key(held_key), "held Codex session stays hosted");

        // Unloaded Codex session (not picked up in this adapter process) releases cleanly.
        assert!(can_release(unloaded_key, Harness::Codex).is_ok());
        assert!(release(unloaded_key, Harness::Codex).unwrap());
        assert!(!state().sessions.contains_key(unloaded_key));

        let mut st = state();
        st.sessions.remove(held_key);
        st.agents.remove(acct);
        drop(st);
        drop(ag);
    }

    #[test]
    fn release_and_close_work_for_codex_adapter_with_immediate_unload_and_wait_for_lock() {
        let acct = "test-rel-codex-unlock";
        let key_rel = "codex:test-rel-codex-unlock:t-rel";
        let key_close = "codex:test-rel-codex-unlock:t-close";
        let dir = store::test_dir("acp-release-codex-unlock");
        let home = dir.join("codex-home");
        let locks_dir = home.join("thread-writer-locks");
        std::fs::create_dir_all(&locks_dir).unwrap();
        let lock_rel = locks_dir.join("t-rel.lock");
        let lock_close = locks_dir.join("t-close.lock");
        std::fs::write(&lock_rel, b"").unwrap();
        std::fs::write(&lock_close, b"").unwrap();

        let calls = dir.join("calls.log");
        let script = format!(
            r#"while IFS= read -r line; do printf '%s\n' "$line" >> '{}'; id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p'); printf '{{"jsonrpc":"2.0","id":%s,"result":{{}}}}\n' "$id"; done"#,
            calls.display()
        );
        let mut cmd = std::process::Command::new(crate::procs::posix_tool("sh"));
        cmd.args(["-c", &script]);
        let log = std::fs::File::create(dir.join("log")).unwrap();
        let client = rpc::Client::spawn(cmd, rpc::Stderr::Log(log), rpc::Wire::JsonRpc2, |_, _| {}).unwrap();
        let ag = Arc::new(Agent {
            account: acct.into(),
            who: Some((Harness::Codex, home.clone())),
            packages: Some(super::super::package_stamp()),
            told: Some(super::super::start_mode::told_for(Some(Harness::Codex), true)),
            client,
            caps: Mutex::new(json!({ "sessionCapabilities": { "close": {}, "resume": {} } })),
            leases: std::sync::atomic::AtomicUsize::new(0),
        });
        {
            let mut st = state();
            st.agents.insert(acct.into(), ag.clone());
            st.sessions.insert(key_rel.into(), Hosted { account: acct.into(), id: "t-rel".into(), cwd: "/w".into(), loaded: true, held: true, ..Default::default() });
            st.sessions.insert(key_close.into(), Hosted { account: acct.into(), id: "t-close".into(), cwd: "/w".into(), loaded: true, held: true, remembered: true, remembered_file: Some(dir.join("hosted.json")), ..Default::default() });
        }

        // Current managed Codex adapter advertises close, hibernate, and release.
        assert!(can_close(key_rel, Harness::Codex));
        assert!(can_hibernate(key_rel, Harness::Codex));
        assert!(can_release(key_rel, Harness::Codex).is_ok());
        assert!(can_release_later(key_rel, Harness::Codex).is_ok());

        // Without `sessionCapabilities.close`, `check_lasting` refuses even with the launch stamp.
        *ag.caps.lock().unwrap() = json!({});
        assert!(can_release(key_rel, Harness::Codex).unwrap_err().to_string().contains("lock"));
        *ag.caps.lock().unwrap() = json!({ "sessionCapabilities": { "close": {}, "resume": {} } });

        // Hold an exclusive OS lock on `t-rel.lock`: a zero-wait release must fail cleanly, keep
        // `key_rel` hosted and `held: true` so retry still works, and never hand off while locked.
        let holder = std::fs::OpenOptions::new().read(true).write(true).open(&lock_rel).unwrap();
        holder.try_lock().unwrap();
        let err = release_with_wait(key_rel, Harness::Codex, Duration::ZERO).unwrap_err().to_string();
        assert!(err.contains("didn't let go of this session's lock"), "{err}");
        {
            let st = state();
            let h = st.sessions.get(key_rel).expect("session must stay hosted while lock is still held");
            assert!(h.held && !h.teardown.is_active());
        }

        // Drop the exclusive lock and retry: `release` sends `session/close` and removes the session.
        let _ = holder.unlock();
        drop(holder);
        assert!(release(key_rel, Harness::Codex).unwrap());
        assert!(!state().sessions.contains_key(key_rel));

        // Same for `close` / `finish_close`: rolls back on timeout while locked, then succeeds once unlocked.
        let close_holder = std::fs::OpenOptions::new().read(true).write(true).open(&lock_close).unwrap();
        close_holder.try_lock().unwrap();
        state().sessions.get_mut(key_close).unwrap().teardown = TearDown::Closing;
        let err = finish_close_with_wait(&ag, key_close, "t-close", Duration::ZERO).unwrap_err().to_string();
        assert!(err.contains("didn't let go of this session's lock"), "{err}");
        {
            let st = state();
            let h = st.sessions.get(key_close).unwrap();
            assert!(h.held && !h.teardown.is_active());
        }
        let _ = close_holder.unlock();
        drop(close_holder);
        assert!(close(key_close, Harness::Codex).unwrap());
        {
            let st = state();
            let h = st.sessions.get(key_close).expect("closed Codex session stays hosted for resume");
            assert!(!h.held && !h.loaded && !h.teardown.is_active() && h.remembered);
        }

        // Now `key_close` is hosted but NOT held (`held: false`, e.g. hibernated) while `ag` keeps
        // running for other sessions. If another process locks `t-close.lock`, `release` must fail
        // immediately (without waiting `UNLOCK_WAIT`) and attribute it to the other terminal/app.
        let external = std::fs::OpenOptions::new().read(true).write(true).open(&lock_close).unwrap();
        external.try_lock().unwrap();
        let err = release(key_close, Harness::Codex).unwrap_err().to_string();
        assert!(err.contains("Another terminal or app holds this session's lock"), "{err}");
        {
            let st = state();
            let h = st.sessions.get(key_close).expect("hibernated session stays hosted when externally locked");
            assert!(!h.held && !h.teardown.is_active());
        }
        let _ = external.unlock();
        drop(external);
        assert!(release(key_close, Harness::Codex).unwrap());
        assert!(!state().sessions.contains_key(key_close));

        // `wait_for_unlock_with` returns immediately when unlocked and loops until unlocked.
        assert!(wait_for_unlock_with(&lock_rel, Duration::ZERO, |_| false));
        assert!(!wait_for_unlock_with(&lock_rel, Duration::ZERO, |_| true));
        let mut checks = 0;
        assert!(wait_for_unlock_with(&lock_rel, Duration::from_secs(5), |_| {
            checks += 1;
            checks < 3
        }));
        assert_eq!(checks, 3);

        let mut st = state();
        st.sessions.remove(key_close);
        st.agents.remove(acct);
        drop(st);
        drop(ag);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn close_tears_down_worker_while_keeping_session_hosted() {
        let acct = "test-close-agy";
        let key = "antigravity:test-close-agy:a1";
        let busy_key = "antigravity:test-close-agy:a-busy";
        let log_dir = store::test_dir("acp-close-agy");
        let calls = log_dir.join("calls.log");
        let script = format!(
            r#"while read line; do printf '%s\n' "$line" >> '{}'; id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p'); printf '{{"jsonrpc":"2.0","id":%s,"result":{{}}}}\n' "$id"; done"#,
            calls.display()
        );
        let ag = fake_agent(acct, json!({ "sessionCapabilities": { "close": {}, "resume": {} } }), &script);
        {
            let mut st = state();
            st.agents.insert(acct.into(), ag.clone());
            st.sessions.insert(key.into(), Hosted { account: acct.into(), id: "a1".into(), cwd: "/w".into(), loaded: true, held: true, remembered: true, ..Default::default() });
            st.sessions.insert(busy_key.into(), Hosted { account: acct.into(), id: "a-busy".into(), cwd: "/w".into(), loaded: true, held: true, running: true, ..Default::default() });
        }

        assert!(can_close(key, Harness::Antigravity));
        assert!(can_hibernate(key, Harness::Antigravity));
        // Codex holds its lock after close, so neither close nor hibernate applies.
        assert!(!can_close(key, Harness::Codex));
        assert!(!can_hibernate(key, Harness::Codex));
        assert!(!close(key, Harness::Codex).unwrap());

        // A running turn is refused by synchronous close.
        assert!(close(busy_key, Harness::Antigravity).unwrap_err().to_string().contains("taking a turn"));

        // Closing tears down the worker via `session/close` while keeping the session hosted.
        assert!(close(key, Harness::Antigravity).unwrap());
        {
            let st = state();
            let h = st.sessions.get(key).expect("session stays in hosted map for seamless resume");
            assert!(!h.loaded);
            assert!(!h.held);
            assert!(!h.teardown.is_active());
            assert!(h.remembered);
        }
        assert!(!can_close(key, Harness::Antigravity));
        assert!(!close(key, Harness::Antigravity).unwrap(), "second close is a no-op");
        let sent = std::fs::read_to_string(&calls).unwrap();
        assert_eq!(sent.lines().filter(|l| l.contains("\"session/close\"")).count(), 1, "{sent}");

        let mut st = state();
        st.sessions.remove(key);
        st.sessions.remove(busy_key);
        st.agents.remove(acct);
        drop(st);
        drop(ag);
    }

    #[test]
    fn can_hibernate_requires_resume_or_load_capability() {
        let acct = "test-hib-cap";
        let key = "claude:test-hib-cap:h1";
        let ag = fake_agent(acct, json!({ "sessionCapabilities": { "close": {} } }), "sleep 5");
        {
            let mut st = state();
            st.agents.insert(acct.into(), ag.clone());
            st.sessions.insert(key.into(), Hosted { account: acct.into(), id: "h1".into(), cwd: "/w".into(), loaded: true, held: true, ..Default::default() });
        }

        assert!(can_close(key, Harness::Claude));
        assert!(!can_hibernate(key, Harness::Claude), "can't hibernate when adapter offers neither resume nor load");
        *ag.caps.lock().unwrap() = json!({ "loadSession": true, "sessionCapabilities": { "close": {} } });
        assert!(can_hibernate(key, Harness::Claude));

        let mut st = state();
        st.sessions.remove(key);
        st.agents.remove(acct);
        drop(st);
        drop(ag);
    }

    #[test]
    fn close_when_idle_defers_while_running_and_claims_when_turn_ends() {
        let acct = "test-defer-close";
        let key = "antigravity:test-defer-close:d1";
        let ag = fake_agent(
            acct,
            json!({ "sessionCapabilities": { "close": {}, "resume": {} } }),
            r#"read line; id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p'); printf '{"jsonrpc":"2.0","id":%s,"result":{}}\n' "$id"; sleep 5"#,
        );
        {
            let mut st = state();
            st.agents.insert(acct.into(), ag.clone());
            st.sessions.insert(key.into(), Hosted { account: acct.into(), id: "d1".into(), cwd: "/w".into(), loaded: true, held: true, running: true, ..Default::default() });
        }

        // Archiving while working schedules close_after_turn instead of closing immediately.
        close_when_idle(key);
        assert!(state().sessions.get(key).unwrap().close_after_turn);
        assert!(state().sessions.get(key).unwrap().loaded);

        // Unarchiving clears the deferred close.
        cancel_close_when_idle(key);
        assert!(!state().sessions.get(key).unwrap().close_after_turn);

        // Scheduled again, then turn ends: claim_close takes it atomically and finish_close runs.
        close_when_idle(key);
        let claimed = {
            let mut st = state();
            let h = st.sessions.get_mut(key).unwrap();
            h.running = false;
            let should = std::mem::take(&mut h.close_after_turn);
            assert!(should);
            claim_close(&mut st, key)
        };
        let (claimed_ag, id) = claimed.expect("claimed deferred close");
        assert_eq!(id, "d1");
        assert_eq!(state().sessions.get(key).unwrap().teardown, TearDown::Closing);
        finish_close(&claimed_ag, key, &id).unwrap();
        {
            let st = state();
            let h = st.sessions.get(key).unwrap();
            assert!(!h.loaded && !h.held && !h.teardown.is_active() && !h.close_after_turn);
        }

        let mut st = state();
        st.sessions.remove(key);
        st.agents.remove(acct);
        drop(st);
        drop(ag);
    }

    #[test]
    fn release_refuses_session_while_pickup_is_loading() {
        let key = key_of(Harness::Claude, "test-release-loading", "s1");
        state().sessions.insert(
            key.clone(),
            Hosted { account: "test-release-loading".into(), id: "s1".into(), cwd: "/w".into(), loaded: false, held: false, loading: 1, running: false, ..Default::default() },
        );
        let err = can_release(&key, Harness::Claude).unwrap_err().to_string();
        assert!(err.contains("being picked up"), "{err}");
        let err = release(&key, Harness::Claude).unwrap_err().to_string();
        assert!(err.contains("being picked up"), "{err}");
        assert!(state().sessions.contains_key(&key), "loading session must remain in hosted map");
        state().sessions.remove(&key);
    }

    #[test]
    fn release_and_switch_place_refuse_while_queued_or_returned_prompts_remain() {
        let dir = store::test_dir("acp-release-queued-returned");
        let home = dir.join("home");
        let work = dir.join("work");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&work).unwrap();
        let hosted_path = dir.join("hosted.json");
        let account = "test-release-prompts";
        let work_s = work.to_string_lossy().to_string();
        let cfg = crate::config::Config {
            accounts: vec![serde_json::from_value(json!({
                "name": account,
                "harness": "claude",
                "home": home.to_string_lossy().to_string(),
                "command": "northwind-claude"
            })).unwrap()],
            ..Default::default()
        };

        // Case 1: cold restart leaves an idle hosted session with a cut-off turn + queued prompt.
        let q_key = key_of(Harness::Claude, account, "s-queued");
        let mut r_queued = Remembered::new(Harness::Claude, account.into(), "s-queued".into(), work_s.clone());
        r_queued.turn = Some(1000);
        r_queued.queue.push(super::super::HeldPrompt { id: "acp-q-1".into(), at: 1001, text: "Run after restart".into(), author: Some(super::super::QueueAuthor::User), bot_voice: false });
        super::super::remember_in(&hosted_path, r_queued.clone()).unwrap();
        let mut h_queued = r_queued.into_hosted(2000);
        h_queued.remembered_file = Some(hosted_path.clone());
        state().sessions.insert(q_key.clone(), h_queued);

        let mut sess_q = crate::fixtures::session("s-queued");
        sess_q.key = q_key.clone();
        sess_q.account = account.into();
        sess_q.cwd = work_s.clone();
        sess_q.hosted = true;
        sess_q.live = false;
        sess_q.status = crate::model::Status::Idle;
        let board_q = crate::model::Board { lanes: vec![crate::fixtures::lane(&work_s, vec![sess_q])], ..Default::default() };
        let err = crate::start::switch_place(&board_q, &cfg, &q_key, crate::start::Place::Terminal, &crate::send::Sender::You, "", None).unwrap_err().to_string();
        assert!(err.contains("queued messages"), "{err}");
        assert!(state().sessions.contains_key(&q_key), "queued session must remain hosted");
        let disk: Vec<Remembered> = store::read_or_default(&hosted_path);
        assert_eq!(disk.len(), 1);
        assert_eq!(disk[0].queue.len(), 1);

        // Case 2: stopped session holds unacknowledged returned prompts before any composer opens.
        let r_key = key_of(Harness::Claude, account, "s-returned");
        let mut r_ret = Remembered::new(Harness::Claude, account.into(), "s-returned".into(), work_s.clone());
        let ret_msg = crate::model::QueuedMessage::new("acp-q-2", 1002, "Save before moving");
        r_ret.returned.push(ret_msg.clone());
        super::super::remember_in(&hosted_path, r_ret).unwrap();
        state().sessions.insert(
            r_key.clone(),
            Hosted {
                account: account.into(),
                id: "s-returned".into(),
                cwd: work_s.clone(),
                returned: vec![ret_msg.clone()],
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );
        let mut sess_r = crate::fixtures::session("s-returned");
        sess_r.key = r_key.clone();
        sess_r.account = account.into();
        sess_r.cwd = work_s.clone();
        sess_r.hosted = true;
        sess_r.live = true;
        sess_r.status = crate::model::Status::Idle;
        let board_r = crate::model::Board { lanes: vec![crate::fixtures::lane(&work_s, vec![sess_r])], ..Default::default() };
        let err = crate::start::switch_place(&board_r, &cfg, &r_key, crate::start::Place::Terminal, &crate::send::Sender::You, "", None).unwrap_err().to_string();
        assert!(err.contains("unsent prompts"), "{err}");
        assert!(state().sessions.contains_key(&r_key), "session with unacknowledged returned prompts must remain hosted");

        // Once the window acknowledges the returned prompt, release is permitted again.
        super::super::ack_returned(&r_key, &[ret_msg.id]).unwrap();
        can_release(&r_key, Harness::Claude).unwrap();

        state().sessions.remove(&q_key);
        state().sessions.remove(&r_key);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn release_keeps_session_reserved_on_unremember_failure_and_allows_retry() {
        let dir = store::test_dir("acp-release-unremember-fail");
        let hosted_path = dir.join("hosted.json");
        let account = "test-release-unremember-fail";
        let key = key_of(Harness::Claude, account, "s-retry");
        std::fs::write(&hosted_path, "{corrupt json").unwrap();
        state().sessions.insert(
            key.clone(),
            Hosted {
                account: account.into(),
                id: "s-retry".into(),
                cwd: "/w".into(),
                remembered: true,
                remembered_file: Some(hosted_path.clone()),
                ..Default::default()
            },
        );

        // Unreadable hosted.json must fail `release` and leave the session in memory (not deleting)
        // so `switch_place` does not launch a duplicate elsewhere and retry can succeed.
        assert!(release(&key, Harness::Claude).is_err());
        {
            let st = state();
            let h = st.sessions.get(&key).expect("session must stay reserved after unremember error");
            assert!(!h.teardown.is_active());
        }

        // Once hosted.json is valid again, retrying `release` removes both disk and memory entries.
        std::fs::write(&hosted_path, "[]").unwrap();
        super::super::remember_in(&hosted_path, Remembered::new(Harness::Claude, account.into(), "s-retry".into(), "/w".into())).unwrap();
        assert_eq!(release(&key, Harness::Claude).unwrap(), true);
        assert!(!state().sessions.contains_key(&key));
        let disk: Vec<Remembered> = store::read_or_default(&hosted_path);
        assert!(disk.is_empty());

        // An untraversable parent path (`path.exists()` is false because parent is a regular file)
        // must NOT be treated as a missing file: `release` must fail and keep the session reserved.
        let blocker = dir.join("not-a-dir");
        std::fs::write(&blocker, "file").unwrap();
        let blocked_path = blocker.join("hosted.json");
        assert!(!blocked_path.exists());
        let key2 = key_of(Harness::Claude, account, "s-blocked");
        state().sessions.insert(
            key2.clone(),
            Hosted {
                account: account.into(),
                id: "s-blocked".into(),
                cwd: "/w".into(),
                remembered: true,
                remembered_file: Some(blocked_path),
                ..Default::default()
            },
        );
        assert!(release(&key2, Harness::Claude).is_err());
        assert!(state().sessions.get(&key2).is_some_and(|h| !h.teardown.is_active()));
        state().sessions.remove(&key2);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn send_live_uses_idle_stale_capability_adapter_without_retiring_it_first() {
        crate::acp::init(|_| {});
        let acct = "test-send-live-stale-cap";
        let key = "codex:test-send-live-stale-cap:s1";
        let script = r#"
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"session/prompt"'*)
      printf '{"jsonrpc":"2.0","id":%s,"result":{"stopReason":"end_turn"}}\n' "$id"
      ;;
  esac
done
"#;
        let mut cmd = std::process::Command::new(crate::procs::posix_tool("sh"));
        cmd.args(["-c", script]);
        let log = std::fs::File::create(store::test_dir(&format!("acp-send-live-stale-{acct}")).join("log")).unwrap();
        let client = rpc::Client::spawn(cmd, rpc::Stderr::Log(log), rpc::Wire::JsonRpc2, |_, _| {}).unwrap();
        // `told: None` marks this adapter capability-stale so `retire_if_stale` WOULD retire it if
        // called before acquiring the live lease.
        let stale_ag = Arc::new(Agent {
            account: acct.into(),
            who: None,
            packages: None,
            told: None,
            client,
            caps: Mutex::new(json!({})),
            leases: std::sync::atomic::AtomicUsize::new(0),
        });
        {
            let mut st = state();
            st.agents.insert(acct.into(), stale_ag.clone());
            st.sessions.insert(
                key.into(),
                Hosted { account: acct.into(), id: "s1".into(), cwd: "/w".into(), loaded: true, held: true, ..Default::default() },
            );
        }
        let a = crate::config::AccountCfg {
            name: acct.into(),
            harness: "codex".into(),
            home: "/tmp".into(),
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
        let sent = send_live_if(&a, key, "Aside reply for stale-cap adapter", Some(QueueAuthor::Agent), &|| true).unwrap();
        assert!(sent.is_some(), "send_live must lease and use an idle stale-capability adapter instead of retiring it first");

        // Wait for the turn loop to finish before testing `send_live_if`'s pre-commit abort guard.
        let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while state().sessions.get(key).is_some_and(|h| h.running) && std::time::Instant::now() < end {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }

        // Finding 14 (PR #507): `send_live_if` validates `pre_commit` under `TURN_SYNC` before
        // committing a live turn (aborting cleanly when question B replaced question A while
        // waiting on `TURN_SYNC`) and refuses to enqueue behind an already-running turn.
        let guard_ran = std::sync::atomic::AtomicUsize::new(0);
        let aborted = send_live_if(&a, key, "Stale reply for A", Some(QueueAuthor::Agent), &|| {
            guard_ran.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            false
        })
        .unwrap();
        assert!(aborted.is_none(), "false pre_commit must abort send_live_if without starting a turn");
        assert_eq!(guard_ran.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert!(state().sessions.get(key).is_some_and(|h| !h.running && h.queue.is_empty()));

        // Also refuse to enqueue behind a newly running turn when `pre_commit` is present.
        state().sessions.get_mut(key).unwrap().running = true;
        let queued_aborted = send_live_if(&a, key, "Reply while another turn runs", Some(QueueAuthor::Agent), &|| true).unwrap();
        assert!(queued_aborted.is_none(), "send_live_if must not enqueue an aside reply behind another running turn");
        assert!(state().sessions.get(key).is_some_and(|h| h.queue.is_empty()));

        let mut st = state();
        st.sessions.remove(key);
        st.agents.remove(acct);
    }
}
