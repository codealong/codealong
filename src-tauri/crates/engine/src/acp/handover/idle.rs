//! Retiring an adapter that has sat unused, for a harness whose adapter keeps what it loaded for
//! as long as it runs (`Adapter::acp_retire_idle_after`). codex-acp's app-server keeps every
//! thread it loaded, each with its own copy of the MCP servers the account's config.toml lists,
//! and codex-acp starts threads of its own it never lets go of (a new session's title thread,
//! `.claude/rules/codex.md`), so a Codex adapter that ran for days held tens of sets of them.
//! One unleased that long, with no session's turn begun or ended meanwhile and nothing under way
//! on it, is retired as an idle stale one is (`detach_retired_locked`): its sessions are let go
//! of, for the next prompt to one to load again, and it gets its stdin's end to clean up first.

use std::collections::BTreeMap;
use std::sync::atomic::Ordering;
use std::sync::Mutex;
use std::time::Duration;

use super::{account_busy, detach_retired_locked, drop_retired, state, Agent, State, HANDING_OVER};
use crate::util::now_ms;

/// What the server's log says of an adapter retired for sitting unused.
const IDLE: &str = "retiring it, unused a while, so it lets go of what it kept loaded; the next use starts it again";

/// When each account's adapter was last leased or let go of (`AgentLease`). A lock of its own,
/// taken under `state()` or alone, never around it.
static USED: Mutex<BTreeMap<String, i64>> = Mutex::new(BTreeMap::new());

pub(super) fn note_used(account: &str) {
    USED.lock().unwrap_or_else(|e| e.into_inner()).insert(account.to_string(), now_ms());
}

/// Whether `account`'s adapter `ag` has sat unused by `now` for as long as its harness lets one:
/// since it was last leased or let go of, and since the running turn of each of its sessions
/// began or its last one ended (`Hosted::since`).
fn idle_past_locked(st: &State, account: &str, ag: &Agent, now: i64) -> bool {
    let Some(after) = ag.who.as_ref().and_then(|(h, _)| crate::harness::adapter(*h).acp_retire_idle_after()) else { return false };
    let used = USED.lock().unwrap_or_else(|e| e.into_inner()).get(account).copied().unwrap_or(0);
    let last = st.sessions.values().filter(|h| h.account == account).map(|h| h.since).fold(used, i64::max);
    now.saturating_sub(last) >= i64::try_from(after.as_millis()).unwrap_or(i64::MAX)
}

/// Retires each account's adapter that has sat unused past its harness's wait with nothing under
/// way on it (`account_busy`). The accounts whose adapter went.
pub(super) fn retire_idle(now: i64) -> Vec<String> {
    retire_idle_matching(now, |_| true)
}

/// `retire_idle` for the accounts `pick` takes.
fn retire_idle_matching(now: i64, pick: impl Fn(&str) -> bool) -> Vec<String> {
    let mut retired = Vec::new();
    {
        let mut st = state();
        if HANDING_OVER.load(Ordering::SeqCst) {
            return Vec::new();
        }
        let accounts: Vec<String> = st.agents.keys().filter(|a| pick(a)).cloned().collect();
        for account in accounts {
            let due = st.agents.get(&account).is_some_and(|ag| ag.client.is_writable() && !account_busy(&st, &account, ag) && idle_past_locked(&st, &account, ag, now));
            if let Some(ag) = due.then(|| detach_retired_locked(&mut st, &account)).flatten() {
                retired.push((account, ag));
            }
        }
    }
    retired
        .into_iter()
        .map(|(account, ag)| {
            drop_retired(&account, Some(ag), IDLE);
            account
        })
        .collect()
}

/// Looks once a minute, for as long as the server runs, for adapters to retire (`retire_idle`).
pub fn spawn_idle_retirer() {
    let started = std::thread::Builder::new().name("codealong-acp-idle".into()).spawn(|| loop {
        std::thread::sleep(Duration::from_secs(60));
        retire_idle(now_ms());
    });
    if let Err(e) = started {
        eprintln!("codealong: idle ACP adapters won't be retired: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::acp::Hosted;
    use crate::model::Harness;
    use std::path::PathBuf;

    /// codex-acp keeps the threads it loaded, and the title threads it starts itself, with their
    /// MCP servers, until it exits: its adapter is retired once unused for as long as Codex lets
    /// one sit, letting go of its sessions for the next prompt to load again, and gets its stdin's
    /// end to clean up. One with a turn under way, one leased since, and one whose harness keeps
    /// nothing so run on.
    #[cfg(unix)]
    #[test]
    fn an_idle_codex_adapter_retires_and_lets_its_sessions_go() {
        crate::acp::init(|_| {});
        let dir = crate::store::test_dir("acp-idle-retire");
        let adapter = |account: &str, harness: Harness| {
            let script = format!("while IFS= read -r line; do :; done\nprintf 'cleaned up\\n' > '{}'\n", dir.join(account).display());
            let log = std::fs::OpenOptions::new().write(true).open("/dev/null").unwrap();
            let ag = crate::acp::connect_as(account, Some((harness, PathBuf::from("/h"))), None, crate::acp::tests::stand_in_sh(&script), log).unwrap();
            state().agents.insert(account.to_string(), ag.clone());
            ag
        };
        let now = now_ms();
        let quarter = 15 * 60 * 1000;
        let session = |account: &str, since: i64, running: bool| {
            let h = Hosted { account: account.into(), id: format!("{account}-s"), cwd: "/w".into(), loaded: true, held: true, since, running, ..Default::default() };
            state().sessions.insert(format!("codex:{account}:{account}-s"), h);
        };
        let [idle, working, leased, other] = ["test-idle-codex", "test-idle-codex-working", "test-idle-codex-leased", "test-idle-claude"];
        let idle_ag = adapter(idle, Harness::Codex);
        let pid = idle_ag.client.pid();
        drop(idle_ag);
        session(idle, now - quarter - 60_000, false);
        adapter(working, Harness::Codex);
        session(working, now - quarter - 60_000, true);
        drop(adapter(leased, Harness::Codex).lease());
        let leased_at = now_ms();
        session(leased, now - quarter - 60_000, false);
        adapter(other, Harness::Claude);
        session(other, now - quarter - 60_000, false);
        let ours = |a: &str| [idle, working, leased, other].contains(&a);

        assert_eq!(retire_idle_matching(now, ours), vec![idle.to_string()]);
        assert!(!state().agents.contains_key(idle));
        {
            let st = state();
            let h = &st.sessions[&format!("codex:{idle}:{idle}-s")];
            assert!(!h.loaded && !h.held && h.cut_off.is_none(), "let go of, to be loaded again: {h:?}");
        }
        crate::acp::tests::wait_until("the retired adapter to exit", 5, || !crate::procs::pid_alive(pid));
        assert!(dir.join(idle).exists(), "it got its stdin's end and cleaned up first");
        for a in [working, leased, other] {
            assert!(state().agents.contains_key(a), "{a} runs on");
        }
        // The leased one goes once unused as long since its lease ended.
        assert_eq!(retire_idle_matching(leased_at + quarter, ours), vec![leased.to_string()]);

        for a in [idle, working, leased, other] {
            state().sessions.remove(&format!("codex:{a}:{a}-s"));
            state().agents.remove(a);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
