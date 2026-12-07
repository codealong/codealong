//! Worktrees Mark as done leaves for later (`[sessions] keep_done_worktrees`, in days; 0 removes
//! one as its session is done, as Mark as done did before). The session leaves its lists at once,
//! but the worktree made for it (a Claude Code background job's or `-w` one's, or one Codealong
//! made) stays a few days, so a session that comes back, or work you want again, finds it as it
//! was. Then the server removes it as Clean up worktree… does (cleanup.rs `remove`), where nothing
//! in it would be lost.
//!
//! Mark as done notes it in `done-worktrees.json` as its session goes (`leave_after`): which
//! worktree a session's harness made for it is read only while the session runs
//! (claude/session.rs), so the board can't say it later. The server looks once an hour (`spawn`),
//! and a worktree noted there stays (`verdict`):
//! - for its days, counted from when its session was marked done;
//! - while its pull request is open, which is when work most often comes back;
//! - while another session listed in it isn't done;
//! - while the check keeps it (anything uncommitted, a commit on no remote…), looked at again a
//!   day later;
//! - when the repo's `WorktreeRemove` hook won't run, as no account trusts the repo: git alone
//!   would leave what the hook set up.
//!
//! It's forgotten, never to be removed by this, once a session listed in it is at work again
//! (Mark as done notes it again), and once its folder is gone.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::cleanup::{Plan, Removed};
use crate::config::{support_dir, Config};
use crate::engine::{Handle, Trouble};
use crate::model::{Board, PrState, Session};
use crate::store;

const DAY_MS: i64 = 86_400_000;

/// How often the server looks: a worktree's wait is days.
const LOOK_EVERY: Duration = Duration::from_secs(3_600);

/// How soon the server first looks once it starts: its board is read by then.
const FIRST_LOOK: Duration = Duration::from_secs(120);

/// The most worktrees removed at one look: a Mac that slept a week has many due at once, and a
/// repo's own teardown can take minutes for each, holding up a Clean up worktree… meanwhile.
const MOST_AT_ONCE: usize = 3;

/// What the file holds, for the error when it doesn't read as that.
const WHAT: &str = "a list of worktrees Mark as done left to remove later";

pub fn path() -> PathBuf {
    support_dir().join("done-worktrees.json")
}

/// A worktree Mark as done left to remove later.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Left {
    /// The worktree, as the board names it.
    pub worktree: String,
    /// The session marked done.
    pub session: String,
    /// When.
    pub at: i64,
    /// When the check last kept it, and why.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kept: Option<Kept>,
}

/// Why the check kept a worktree that was due, and when.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Kept {
    pub at: i64,
    pub why: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Store {
    #[serde(default)]
    pub worktrees: Vec<Left>,
}

/// The store, or an empty one when there's no file. One that doesn't parse is an error, and is
/// never overwritten.
pub fn load() -> anyhow::Result<Store> {
    Ok(store::read(&path(), WHAT)?.unwrap_or_default())
}

fn change(f: impl FnOnce(&mut Store) -> bool) -> anyhow::Result<Store> {
    store::change(&path(), WHAT, f)
}

/// How long a worktree stays after its session is done.
pub fn wait_ms(cfg: &Config) -> i64 {
    i64::from(cfg.sessions.keep_done_worktrees) * DAY_MS
}

/// Mark as done on `s`, which has ended and left the worktree made for it (`left`, as
/// `actions::own_worktree_after` has it): it's noted to go later. What to say of it, and whether
/// that's worth saying where the session leaving its list says the rest (it isn't, unless the
/// note couldn't be made).
pub fn leave_after(engine: &Handle, cfg: &Config, s: &Session, left: bool) -> Option<(String, bool)> {
    if !left {
        return None;
    }
    let (board, _) = engine.snapshot();
    let lane = crate::cleanup::own_lane(&board.lanes, s)?;
    let (name, worktree) = (lane.callsign.clone(), lane.id.clone());
    Some(match change(|store| leave(store, &worktree, &s.key, crate::util::now_ms())) {
        Ok(_) => (format!("Its worktree, {name}, stays {}, then goes if nothing in it would be lost.", for_days(cfg.sessions.keep_done_worktrees)), false),
        Err(e) => (format!("Its worktree, {name}, stays: Codealong couldn't note it to remove later ({e:#})."), true),
    })
}

/// Notes `worktree` to go later, from `at`, in place of what was noted of it before.
fn leave(store: &mut Store, worktree: &str, session: &str, at: i64) -> bool {
    store.worktrees.retain(|l| l.worktree != worktree);
    store.worktrees.push(Left { worktree: worktree.to_string(), session: session.to_string(), at, kept: None });
    true
}

/// A number of days, as the toast says how long a worktree stays.
fn for_days(days: u32) -> String {
    match days {
        1 => "a day".to_string(),
        7 => "a week".to_string(),
        n => format!("{n} days"),
    }
}

/// What the sweep does with a worktree it was left.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", tag = "verdict", content = "detail")]
pub enum Verdict {
    /// It goes now, if the check finds nothing in it would be lost.
    Goes,
    /// It stays until then.
    Until(i64),
    /// It stays while this holds.
    Stays(String),
    /// It isn't the sweep's any more: a session listed in it is at work again, or its folder is
    /// gone.
    Forget(String),
}

/// What becomes of `left` now, on `board`, after `wait_ms`. `exists` says whether a folder is
/// there.
pub fn verdict(left: &Left, board: &Board, wait_ms: i64, now: i64, exists: &dyn Fn(&str) -> bool) -> Verdict {
    if !exists(&left.worktree) {
        return Verdict::Forget("its folder is gone".into());
    }
    let Some(lane) = board.lanes.iter().find(|l| l.id == left.worktree && l.device.is_none()) else {
        return Verdict::Stays("it isn't on the board here".into());
    };
    // Sessions you archived, or marked done, are off the lanes; any left there isn't done.
    if let Some(s) = lane.sessions.iter().find(|s| s.visitor.is_none() && !s.archived) {
        return if s.live || s.last_activity > left.at { Verdict::Forget(format!("“{}” is at work in it again", s.title)) } else { Verdict::Stays(format!("“{}” there isn't done", s.title)) };
    }
    if lane.pr.as_ref().is_some_and(|pr| !matches!(pr.state, PrState::Merged | PrState::Closed)) {
        return Verdict::Stays("its pull request is open".into());
    }
    let due = left.at + wait_ms;
    if now < due {
        return Verdict::Until(due);
    }
    match &left.kept {
        Some(kept) if now < kept.at + DAY_MS => Verdict::Stays(kept.why.clone()),
        _ => Verdict::Goes,
    }
}

/// What the sweep would do now with each worktree it was left, removing none: for
/// `codealong --snapshot --sweep`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Planned {
    pub worktree: String,
    pub session: String,
    pub at: i64,
    #[serde(flatten)]
    pub verdict: Verdict,
}

pub fn plan_now(board: &Board, cfg: &Config) -> anyhow::Result<Vec<Planned>> {
    let now = crate::util::now_ms();
    Ok(load()?.worktrees.into_iter().map(|l| Planned { verdict: verdict(&l, board, wait_ms(cfg), now, &|p| Path::new(p).exists()), worktree: l.worktree, session: l.session, at: l.at }).collect())
}

/// What came of trying to remove a worktree that was due.
enum Tried {
    Gone(String),
    /// The check kept it, or it couldn't be checked: what the sweep is for.
    Kept(String),
    /// Git or the repo's own teardown failed as it went.
    Failed(String),
}

/// Removes the worktree `worktree`, as Clean up worktree… does, unless the check keeps it or the
/// repo's own teardown wouldn't run.
fn try_removing(engine: &Handle, cfg: &Config, worktree: &str) -> Tried {
    let (board, archived) = engine.snapshot();
    match crate::cleanup::plan(&board, &archived, cfg, worktree, None) {
        Err(why) => return Tried::Kept(why),
        Ok(Plan { kept: Some(why), .. }) => return Tried::Kept(why),
        Ok(Plan { hooks, skipped: Some(why), .. }) if hooks.is_empty() => return Tried::Kept(format!("the repo's WorktreeRemove hook wouldn't run ({})", why.trim_end_matches('.'))),
        Ok(_) => {}
    }
    match crate::cleanup::remove(&|| engine.snapshot(), cfg, worktree, None) {
        Ok(Removed { result: Ok(gone), .. }) => Tried::Gone(gone.said),
        Ok(Removed { plan: Plan { kept: Some(why), .. }, .. }) | Err(why) => Tried::Kept(why),
        Ok(Removed { result: Err(why), .. }) => Tried::Failed(why),
    }
}

/// A look: removes up to `MOST_AT_ONCE` of the worktrees that are due, forgets the ones that
/// aren't the sweep's any more, and notes why the check kept any. A removal that fails, rather
/// than one the check keeps, is a notice until a look goes through without one.
fn look(engine: &Handle, cfg: &Config, now: i64) {
    let store = match load() {
        Ok(store) => store,
        Err(e) => return engine.went(Trouble::Sweep, Err(format!("{e:#}"))),
    };
    let (board, _) = engine.snapshot();
    let (mut forget, mut kept, mut failed) = (Vec::new(), Vec::new(), None);
    let mut tried = 0;
    for left in &store.worktrees {
        match verdict(left, &board, wait_ms(cfg), now, &|p| Path::new(p).exists()) {
            Verdict::Forget(_) => forget.push((left.worktree.clone(), left.at)),
            Verdict::Goes if tried < MOST_AT_ONCE => {
                tried += 1;
                match try_removing(engine, cfg, &left.worktree) {
                    Tried::Gone(said) => {
                        eprintln!("Removed a worktree Mark as done left: {said}");
                        forget.push((left.worktree.clone(), left.at));
                    }
                    Tried::Kept(why) => kept.push((left.worktree.clone(), left.at, Kept { at: now, why })),
                    Tried::Failed(why) => {
                        failed = Some(why.clone());
                        kept.push((left.worktree.clone(), left.at, Kept { at: now, why }));
                    }
                }
            }
            _ => {}
        }
    }
    if !forget.is_empty() || !kept.is_empty() {
        let saved = change(|store| {
            store.worktrees.retain(|l| !forget.contains(&(l.worktree.clone(), l.at)));
            for (worktree, at, why) in &kept {
                if let Some(l) = store.worktrees.iter_mut().find(|l| &l.worktree == worktree && l.at == *at) {
                    l.kept = Some(why.clone());
                }
            }
            true
        });
        if let Err(e) = saved {
            failed = failed.or(Some(format!("{e:#}")));
        }
    }
    engine.went(Trouble::Sweep, failed.map_or(Ok(()), Err));
}

/// Looks once an hour, for as long as the server runs. What it removed goes in the server's log.
pub fn spawn(engine: Handle) {
    let started = std::thread::Builder::new().name("codealong-worktree-sweep".into()).spawn(move || {
        std::thread::sleep(FIRST_LOOK);
        loop {
            if let Ok(cfg) = crate::config::current() {
                // One that goes wrong doesn't stop the looks.
                if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| look(&engine, &cfg, crate::util::now_ms()))).is_err() {
                    eprintln!("The sweep of worktrees Mark as done left stopped partway.");
                }
            }
            std::thread::sleep(LOOK_EVERY);
        }
    });
    if let Err(e) = started {
        eprintln!("Couldn't start the sweep of worktrees Mark as done left: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{lane, session};
    use crate::model::{Checks, Lane, Merge, Pr};

    const AT: i64 = 1_800_000_000_000;
    const WAIT: i64 = 3 * DAY_MS;

    fn left() -> Left {
        Left { worktree: "/r/app/.claude/worktrees/brave-otter".into(), session: "claude:a:done".into(), at: AT, kept: None }
    }

    fn board_with(lanes: Vec<Lane>) -> Board {
        Board { lanes, ..Board::default() }
    }

    fn there(sessions: Vec<Session>) -> Lane {
        lane("/r/app/.claude/worktrees/brave-otter", sessions)
    }

    fn at(board: &Board, l: &Left, now: i64) -> Verdict {
        verdict(l, board, WAIT, now, &|_| true)
    }

    #[test]
    fn a_worktree_left_goes_once_its_days_are_up() {
        let board = board_with(vec![there(vec![])]);
        assert_eq!(at(&board, &left(), AT + DAY_MS), Verdict::Until(AT + WAIT));
        assert_eq!(at(&board, &left(), AT + WAIT - 1), Verdict::Until(AT + WAIT));
        assert_eq!(at(&board, &left(), AT + WAIT), Verdict::Goes);
        // 0 days: at once.
        assert_eq!(verdict(&left(), &board, 0, AT, &|_| true), Verdict::Goes);
    }

    #[test]
    fn a_worktree_left_stays_while_its_pr_is_open_or_another_session_there_isnt_done() {
        let late = AT + WAIT + DAY_MS;
        let pr = |state| Pr { number: 1, title: String::new(), url: String::new(), state, checks: Checks::default(), merge: Merge::Unknown, updated_at: 0, merged_at: None, closed_at: None, stale_approval: None };
        for state in [PrState::Draft, PrState::Open, PrState::Approved, PrState::Changes] {
            let board = board_with(vec![Lane { pr: Some(pr(state)), ..there(vec![]) }]);
            assert_eq!(at(&board, &left(), late), Verdict::Stays("its pull request is open".into()), "{state:?}");
        }
        for state in [PrState::Merged, PrState::Closed] {
            assert_eq!(at(&board_with(vec![Lane { pr: Some(pr(state)), ..there(vec![]) }]), &left(), late), Verdict::Goes);
        }
        // One that sat there since before, never marked done.
        let idle = Session { live: false, last_activity: AT - DAY_MS, ..session("claude:a:idle") };
        assert_eq!(at(&board_with(vec![there(vec![idle])]), &left(), late), Verdict::Stays("“Title claude:a:idle” there isn't done".into()));
        // One that only visits isn't its.
        let visitor = Session { live: false, last_activity: AT - DAY_MS, visitor: Some("/r/app".into()), ..session("claude:a:visit") };
        assert_eq!(at(&board_with(vec![there(vec![visitor])]), &left(), late), Verdict::Goes);
    }

    #[test]
    fn a_worktree_left_is_forgotten_once_a_session_is_at_work_there_again_or_its_folder_is_gone() {
        let back = Session { live: false, last_activity: AT + 60_000, ..session("claude:a:done") };
        assert_eq!(at(&board_with(vec![there(vec![back])]), &left(), AT + DAY_MS), Verdict::Forget("“Title claude:a:done” is at work in it again".into()));
        let running = Session { live: true, last_activity: AT - 1, ..session("claude:a:new") };
        assert!(matches!(at(&board_with(vec![there(vec![running])]), &left(), AT + DAY_MS), Verdict::Forget(_)));
        assert_eq!(verdict(&left(), &board_with(vec![there(vec![])]), WAIT, AT + WAIT, &|_| false), Verdict::Forget("its folder is gone".into()));
        // Not read yet (the server just started), or another device's: it waits.
        assert_eq!(at(&board_with(vec![]), &left(), AT + WAIT), Verdict::Stays("it isn't on the board here".into()));
    }

    #[test]
    fn a_worktree_the_check_kept_is_looked_at_again_a_day_later() {
        let board = board_with(vec![there(vec![])]);
        let tried = AT + WAIT;
        let kept = Left { kept: Some(Kept { at: tried, why: "brave-otter stays: 2 uncommitted files.".into() }), ..left() };
        assert_eq!(at(&board, &kept, tried + DAY_MS - 1), Verdict::Stays("brave-otter stays: 2 uncommitted files.".into()));
        assert_eq!(at(&board, &kept, tried + DAY_MS), Verdict::Goes);
    }

    #[test]
    fn mark_as_done_notes_a_worktree_again_in_place_of_what_it_had() {
        let mut store = Store::default();
        leave(&mut store, "/w/a", "claude:a:1", AT);
        leave(&mut store, "/w/b", "claude:a:2", AT);
        store.worktrees[0].kept = Some(Kept { at: AT, why: "x".into() });
        leave(&mut store, "/w/a", "claude:a:3", AT + 5);
        assert_eq!(store.worktrees, vec![Left { worktree: "/w/b".into(), session: "claude:a:2".into(), at: AT, kept: None }, Left { worktree: "/w/a".into(), session: "claude:a:3".into(), at: AT + 5, kept: None }]);
        assert_eq!([for_days(1), for_days(3), for_days(7), for_days(14)], ["a day", "3 days", "a week", "14 days"]);
    }

    /// Mark as done notes the worktree it left to go later, by the board's name for it, and says
    /// how long it stays; one it didn't leave, or a session with none, isn't noted. In a home of
    /// its own, never the real one: done-worktrees.json is in Codealong's folder there.
    #[test]
    fn mark_as_done_notes_the_worktree_it_left_and_says_how_long_it_stays() {
        let Some(own) = std::env::var_os("CODEALONG_TEST_HOME") else {
            let home = std::env::temp_dir().join(format!("codealong-sweep-leave-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&home);
            std::fs::create_dir_all(&home).unwrap();
            let run = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["worktree_sweep::tests::mark_as_done_notes_the_worktree_it_left_and_says_how_long_it_stays", "--exact", "--nocapture"])
                .env("HOME", &home)
                .env("CODEALONG_TEST_HOME", &home)
                .env_remove("XDG_CONFIG_HOME")
                .env_remove("XDG_DATA_HOME")
                .output()
                .unwrap();
            let ran = home.join("ran").exists();
            std::fs::remove_dir_all(&home).unwrap();
            assert!(run.status.success() && ran, "{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
            return;
        };
        assert_eq!(crate::util::home(), PathBuf::from(own), "never the real home folder");
        let worktree = "/r/app/.claude/worktrees/brave-otter";
        let done = Session { own_worktree: Some(worktree.into()), ..session("claude:a:done") };
        let engine = Handle::for_tests_extracted(board_with(vec![lane("/r/app", vec![]), there(vec![])]));
        let cfg = Config::default();

        let said = leave_after(&engine, &cfg, &done, true);
        assert_eq!(said, Some(("Its worktree, r/app/.claude/worktrees/brave-otter, stays 3 days, then goes if nothing in it would be lost.".to_string(), false)));
        let noted = load().unwrap().worktrees;
        assert_eq!((noted.len(), noted[0].worktree.as_str(), noted[0].session.as_str(), noted[0].kept.as_ref()), (1, worktree, "claude:a:done", None));
        assert_eq!(leave_after(&engine, &cfg, &done, false), None);
        assert_eq!(leave_after(&engine, &cfg, &Session { own_worktree: None, ..done.clone() }, true), None);
        assert_eq!(load().unwrap().worktrees.len(), 1);
        std::fs::write(crate::util::home().join("ran"), "").unwrap();
    }
}
