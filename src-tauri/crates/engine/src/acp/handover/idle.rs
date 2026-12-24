//! Retiring an adapter that has sat unused, for a harness whose adapter keeps what it loaded for
//! as long as it runs (`Acp::retire_idle_after`). Even though managed `codex-acp` launches set
//! `thread_unload_delay_secs = 0` so explicitly closed sessions unload immediately, `codex-acp`
//! still starts ephemeral threads of its own it never unsubscribes (a new session's title thread,
//! `.claude/rules/codex.md`), each with its own copy of the MCP servers the account's config.toml
//! lists, so a Codex adapter that ran for days held tens of sets of them.
//! One unleased that long, with no session's turn begun or ended meanwhile and nothing under way
//! on it, is retired as an idle stale one is (`detach_retired_locked`): its sessions are let go
//! of, for the next prompt to one to load again, and it gets its stdin's end to clean up first.
//! Only one that can load a session again (`session/resume` or `session/load`), and not while
//! what `Keep` says keeps it.

use std::collections::{BTreeMap, HashSet};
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
    let Some(after) = ag.who.as_ref().and_then(|(h, _)| super::super::slot::above().acp(*h).and_then(|a| a.retire_idle_after())) else { return false };
    let used = USED.lock().unwrap_or_else(|e| e.into_inner()).get(account).copied().unwrap_or(0);
    let last = st.sessions.values().filter(|h| h.account == account).map(|h| h.since).fold(used, i64::max);
    now.saturating_sub(last) >= i64::try_from(after.as_millis()).unwrap_or(i64::MAX)
}

/// What keeps an idle adapter running all the same.
#[derive(Default)]
struct Keep {
    /// Accounts turned off: a prompt to one of their sessions couldn't start the adapter again
    /// (`AccountCfg::ensure_on`), where one still running takes it (hibernate.rs leaves them too).
    off: HashSet<String>,
    /// Sessions whose agent left a command running (the board's `Session::tasks` not ended): a
    /// Codex background terminal, which `account_busy` doesn't see (`left_running` leaves out
    /// `tasks`), and which ends with the app-server's process group.
    left_running: HashSet<String>,
}

/// Retires each account's adapter that has sat unused past its harness's wait with nothing under
/// way on it (`account_busy`) and nothing in `keep` keeping it. The accounts whose adapter went.
fn retire_idle(now: i64, keep: &Keep) -> Vec<String> {
    retire_idle_matching(now, |_| true, keep)
}

/// `retire_idle` for the accounts `pick` takes.
fn retire_idle_matching(now: i64, pick: impl Fn(&str) -> bool, keep: &Keep) -> Vec<String> {
    let mut retired = Vec::new();
    {
        let mut st = state();
        if HANDING_OVER.load(Ordering::SeqCst) {
            return Vec::new();
        }
        let accounts: Vec<String> = st.agents.keys().filter(|a| pick(a)).cloned().collect();
        for account in accounts {
            let kept = keep.off.contains(&account) || st.sessions.iter().any(|(key, h)| h.account == account && keep.left_running.contains(key));
            let reloads = |ag: &Agent| ag.can("resume") || ag.can("load");
            let due = !kept && st.agents.get(&account).is_some_and(|ag| ag.client.is_writable() && reloads(ag) && !account_busy(&st, &account, ag) && idle_past_locked(&st, &account, ag, now));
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

/// Looks once a minute, for as long as the server runs, for adapters to retire (`retire_idle`),
/// with `left_running` saying which sessions' agents left a command running (`Keep`).
pub fn spawn_idle_retirer(left_running: impl Fn() -> HashSet<String> + Send + 'static) {
    let started = std::thread::Builder::new().name("codealong-acp-idle".into()).spawn(move || loop {
        std::thread::sleep(Duration::from_secs(60));
        // Without the settings it can't be told which accounts are off: nothing goes this time.
        let Ok(cfg) = crate::config::current() else { continue };
        let off = cfg.accounts.iter().filter(|a| a.disabled).map(|a| a.name.clone()).collect();
        retire_idle(now_ms(), &Keep { off, left_running: left_running() });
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
            *ag.caps.lock().unwrap() = serde_json::json!({ "sessionCapabilities": { "resume": {} } });
            state().agents.insert(account.to_string(), ag.clone());
            ag
        };
        let now = now_ms();
        let keep = Keep::default();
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

        assert_eq!(retire_idle_matching(now, ours, &keep), vec![idle.to_string()]);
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
        assert_eq!(retire_idle_matching(leased_at + quarter, ours, &keep), vec![leased.to_string()]);

        for a in [idle, working, leased, other] {
            state().sessions.remove(&format!("codex:{a}:{a}-s"));
            state().agents.remove(a);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An idle adapter stays all the same while a session on it left a command running (a Codex
    /// background terminal, which would end with it), while its account is turned off (a prompt
    /// couldn't start it again), and when it can't load a session again; the first goes once the
    /// command has ended.
    #[cfg(unix)]
    #[test]
    fn an_idle_adapter_stays_for_a_command_left_running_a_turned_off_account_or_no_way_back() {
        crate::acp::init(|_| {});
        let adapter = |account: &str, caps: serde_json::Value| {
            let log = std::fs::OpenOptions::new().write(true).open("/dev/null").unwrap();
            let ag = crate::acp::connect_as(account, Some((Harness::Codex, PathBuf::from("/h"))), None, crate::acp::tests::stand_in_sh("cat >/dev/null"), log).unwrap();
            *ag.caps.lock().unwrap() = caps;
            state().agents.insert(account.to_string(), ag);
            let h = Hosted { account: account.into(), id: "s".into(), cwd: "/w".into(), loaded: true, held: true, since: now_ms() - 60 * 60 * 1000, ..Default::default() };
            state().sessions.insert(format!("codex:{account}:s"), h);
        };
        let [running, off, no_way_back, loads] = ["test-idle-keep-running", "test-idle-keep-off", "test-idle-keep-no-reload", "test-idle-keep-loads"];
        adapter(running, serde_json::json!({ "sessionCapabilities": { "resume": {} } }));
        adapter(off, serde_json::json!({ "sessionCapabilities": { "resume": {} } }));
        adapter(no_way_back, serde_json::json!({ "sessionCapabilities": { "close": {} } }));
        adapter(loads, serde_json::json!({ "loadSession": true }));
        let ours = |a: &str| [running, off, no_way_back, loads].contains(&a);
        let keep = Keep { off: HashSet::from([off.to_string()]), left_running: HashSet::from([format!("codex:{running}:s")]) };

        assert_eq!(retire_idle_matching(now_ms(), ours, &keep), vec![loads.to_string()]);
        // The command ended: nothing keeps it now.
        let keep = Keep { left_running: HashSet::new(), ..keep };
        assert_eq!(retire_idle_matching(now_ms(), ours, &keep), vec![running.to_string()]);
        assert!(state().agents.contains_key(off) && state().agents.contains_key(no_way_back));

        for a in [running, off, no_way_back, loads] {
            state().sessions.remove(&format!("codex:{a}:s"));
            state().agents.remove(a);
        }
    }
}
