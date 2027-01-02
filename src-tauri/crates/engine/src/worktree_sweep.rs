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
//! - while its pull request is open, which is when work most often comes back: one the board
//!   shows none for is asked of GitHub (`open_pr`), as a poll reads only a repo's most recently
//!   updated PRs, and none until its first goes through;
//! - while another session listed in it isn't done;
//! - while the check keeps it (anything uncommitted, a commit on no remote…), looked at again a
//!   day later;
//! - when the repo's `WorktreeRemove` hook won't run, as no account trusts the repo: git alone
//!   would leave what the hook set up.
//!
//! It's forgotten, never to be removed by this, once a session listed in it is at work again
//! (Mark as done notes it again), once its folder is gone, and once it holds another branch than
//! it did: the folder was made again for other work.
//!
//! Its session is Done while its worktree waits here, past its days too, and Archived once it's
//! gone (board/done.rs): the engine is told which wait, and why each stays (`Waiting`), as Mark as
//! done notes one and as each look ends.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::cleanup::{Plan, Removed};
use crate::config::{support_dir, Config};
use crate::engine::{Handle, Trouble};
use crate::model::{Board, Lane, PrState, Session};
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
    /// The branch it held then: one holding another since is another worktree in the same folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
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

/// The sessions whose worktree waits here, each with why it stays past its days where it does:
/// what keeps them Done (board/done.rs `apply_done`).
pub type Waiting = HashMap<String, Option<String>>;

/// What waits in `store`, with why each stays as the look that found it said (`held`, by
/// worktree), else as the check last kept it.
pub fn waiting(store: &Store, held: &HashMap<String, String>) -> Waiting {
    store.worktrees.iter().map(|l| (l.session.clone(), held.get(&l.worktree).cloned().or_else(|| l.kept.as_ref().map(|k| k.why.clone())))).collect()
}

/// What waits now, as the file has it: for the engine as it starts. None where it doesn't read.
pub fn waiting_now() -> Waiting {
    load().map(|store| waiting(&store, &HashMap::new())).unwrap_or_default()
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
    let (name, worktree, branch) = (lane.callsign.clone(), lane.id.clone(), lane.branch.clone());
    Some(match change(|store| leave(store, Left { worktree, session: s.key.clone(), at: crate::util::now_ms(), branch, kept: None })) {
        Ok(store) => {
            engine.done_waiting(waiting(&store, &HashMap::new()));
            (format!("Its worktree, {name}, stays {}, then goes if nothing in it would be lost.", for_days(cfg.sessions.keep_done_worktrees)), false)
        }
        Err(e) => (format!("Its worktree, {name}, stays: Codealong couldn't note it to remove later ({e:#})."), true),
    })
}

/// Notes a worktree to go later, in place of what was noted of it before.
fn leave(store: &mut Store, left: Left) -> bool {
    store.worktrees.retain(|l| l.worktree != left.worktree);
    store.worktrees.push(left);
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
    if left.branch.is_some() && lane.branch != left.branch {
        return Verdict::Forget("it holds another branch now".into());
    }
    // A bot's worktree stays its home even after its current session leaves the lanes.
    if let Some(b) = board.bots.iter().find(|b| b.bot.archived_at.is_some() && b.worktree.as_deref() == Some(left.worktree.as_str())) {
        return Verdict::Stays(format!("the archived bot “{}” works there", b.bot.name));
    }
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

/// Whether the branch of `lane`, whose board shows no pull request, has one open on GitHub, as
/// `ask` (`github::has_open_pr`) says: the verdict for it then, or None where there's nothing
/// to ask (no repo on GitHub, no branch) or GitHub says it has none. One GitHub couldn't answer
/// for stays, to be asked again.
fn open_pr(lane: &Lane, ask: &dyn Fn(&str, &str) -> Result<bool, String>) -> Option<Verdict> {
    let (Some(slug), Some(branch), None) = (&lane.repo_slug, &lane.branch, &lane.pr) else { return None };
    match ask(slug, branch) {
        Ok(true) => Some(Verdict::Stays("its pull request is open".into())),
        Ok(false) => None,
        Err(why) => Some(Verdict::Stays(format!("GitHub couldn't say whether it has a pull request open ({why})"))),
    }
}

/// The verdict, with GitHub asked about a worktree that's due and whose board shows no pull
/// request (`open_pr`).
fn decide(left: &Left, board: &Board, wait_ms: i64, now: i64, exists: &dyn Fn(&str) -> bool, ask: &dyn Fn(&str, &str) -> Result<bool, String>) -> Verdict {
    match verdict(left, board, wait_ms, now, exists) {
        Verdict::Goes => board.lanes.iter().find(|l| l.id == left.worktree && l.device.is_none()).and_then(|lane| open_pr(lane, ask)).unwrap_or(Verdict::Goes),
        other => other,
    }
}

/// GitHub, asked by the `gh` command, whether `branch` has a pull request open in `slug`.
fn ask_github(slug: &str, branch: &str) -> Result<bool, String> {
    crate::github::has_open_pr(slug, branch).map_err(|e| format!("{e:#}"))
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
    Ok(load()?.worktrees.into_iter().map(|l| Planned { verdict: decide(&l, board, wait_ms(cfg), now, &|p| Path::new(p).exists(), &ask_github), worktree: l.worktree, session: l.session, at: l.at }).collect())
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
    // The session may itself have moved away from the bot's configured worktree.
    if let Some((_, s)) = archived.iter().find(|(lane, s)| lane.id == worktree && s.visitor.is_none() && crate::bots::archived_bot_keeps(&board.bots, s)) {
        return Tried::Kept(format!("an archived bot keeps “{}” there", s.title));
    }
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
    // Why each that stays does, by worktree, for its session's row (`Waiting`).
    let mut held: HashMap<String, String> = HashMap::new();
    let mut tried = 0;
    let exists = |p: &str| Path::new(p).exists();
    for left in &store.worktrees {
        match verdict(left, &board, wait_ms(cfg), now, &exists) {
            Verdict::Forget(_) => forget.push((left.worktree.clone(), left.at)),
            Verdict::Stays(why) => {
                held.insert(left.worktree.clone(), why);
            }
            Verdict::Goes if tried < MOST_AT_ONCE => {
                // GitHub is asked only of one that's due, and what it says holds for a day.
                if let Verdict::Stays(why) = decide(left, &board, wait_ms(cfg), now, &exists, &ask_github) {
                    kept.push((left.worktree.clone(), left.at, Kept { at: now, why }));
                    continue;
                }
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
    for (worktree, _, why) in &kept {
        held.insert(worktree.clone(), why.why.clone());
    }
    let mut after = store;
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
        match saved {
            Ok(store) => after = store,
            Err(e) => failed = failed.or(Some(format!("{e:#}"))),
        }
    }
    engine.done_waiting(waiting(&after, &held));
    engine.went(Trouble::Sweep, failed.map_or(Ok(()), Err));
}

/// A sweep that has its turn after this one on the same thread: what it sweeps, in words, and its look.
pub type Sweep = (&'static str, fn(&Handle, &Config, i64));

/// Looks once an hour, for as long as the server runs, and then has `others` look, in order, first
/// at the background jobs that have finished (job_sweep.rs): a worktree that goes takes its job's
/// record with it. What they removed goes in the server's log.
pub fn spawn(engine: Handle, others: &'static [Sweep]) {
    let started = std::thread::Builder::new().name("codealong-worktree-sweep".into()).spawn(move || {
        std::thread::sleep(FIRST_LOOK);
        loop {
            if let Ok(cfg) = crate::config::current() {
                // One that goes wrong doesn't stop the looks, nor the other's.
                if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| look(&engine, &cfg, crate::util::now_ms()))).is_err() {
                    eprintln!("The sweep of worktrees Mark as done left stopped partway.");
                }
                for (what, sweep) in others {
                    if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| sweep(&engine, &cfg, crate::util::now_ms()))).is_err() {
                        eprintln!("The sweep of {what} stopped partway.");
                    }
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
        Left { worktree: "/r/app/.claude/worktrees/brave-otter".into(), session: "claude:a:done".into(), at: AT, branch: None, kept: None }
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
    fn what_waits_keeps_its_session_done_saying_why_it_stays() {
        let kept = Left { session: "claude:claude:b".into(), worktree: "/r/app/.claude/worktrees/calm-heron".into(), kept: Some(Kept { at: AT, why: "1 commit on no remote".into() }), ..left() };
        let store = Store { worktrees: vec![left(), kept] };
        // As the file has it: the check's last word, where it kept one.
        let none = waiting(&store, &HashMap::new());
        assert_eq!(none.get(&left().session), Some(&None));
        assert_eq!(none.get("claude:claude:b"), Some(&Some("1 commit on no remote".to_string())));
        // A look's own word comes first, by worktree.
        let held = HashMap::from([(left().worktree, "its pull request is open".to_string())]);
        assert_eq!(waiting(&store, &held).get(&left().session), Some(&Some("its pull request is open".to_string())));
        // Gone from the store, it waits no more: Archived.
        assert!(!waiting(&Store::default(), &held).contains_key(&left().session));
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
    fn an_archived_bot_keeps_its_worktree_after_its_session_leaves_the_board() {
        let mut board = board_with(vec![there(vec![])]);
        board.bots.push(crate::bots::Item {
            bot: crate::bots::Bot { id: "b-1".into(), name: "Atlas".into(), archived_at: Some(AT), ..Default::default() },
            worktree: Some(left().worktree), ..Default::default()
        });
        assert!(matches!(at(&board, &left(), AT + WAIT), Verdict::Stays(_)));
        board.bots.clear();
        assert_eq!(at(&board, &left(), AT + WAIT), Verdict::Goes);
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
    fn a_worktree_whose_folder_holds_another_branch_now_is_forgotten() {
        let on = |branch: &str| board_with(vec![Lane { branch: Some(branch.into()), ..there(vec![]) }]);
        let noted = Left { branch: Some("worktree-brave-otter".into()), ..left() };
        assert_eq!(at(&on("worktree-brave-otter"), &noted, AT + WAIT), Verdict::Goes);
        assert_eq!(at(&on("fix-dates"), &noted, AT + WAIT), Verdict::Forget("it holds another branch now".into()));
        assert_eq!(at(&board_with(vec![Lane { branch: None, ..there(vec![]) }]), &noted, AT + WAIT), Verdict::Forget("it holds another branch now".into()));
    }

    #[test]
    fn github_is_asked_about_a_due_worktree_the_board_shows_no_pr_for() {
        let late = AT + WAIT;
        let on_github = Lane { repo_slug: Some("acme/app".into()), branch: Some("worktree-brave-otter".into()), ..there(vec![]) };
        let board = board_with(vec![on_github.clone()]);
        let asked = std::cell::RefCell::new(Vec::new());
        let says = |answer: Result<bool, String>| {
            let asked = &asked;
            move |slug: &str, branch: &str| {
                asked.borrow_mut().push(format!("{slug} {branch}"));
                answer.clone()
            }
        };
        let decided = |board: &Board, now: i64, ask: &dyn Fn(&str, &str) -> Result<bool, String>| decide(&left(), board, WAIT, now, &|_| true, ask);
        assert_eq!(decided(&board, late, &says(Ok(true))), Verdict::Stays("its pull request is open".into()));
        assert_eq!(decided(&board, late, &says(Ok(false))), Verdict::Goes);
        assert_eq!(decided(&board, late, &says(Err("gh: not signed in".into()))), Verdict::Stays("GitHub couldn't say whether it has a pull request open (gh: not signed in)".into()));
        assert_eq!(asked.borrow().as_slice(), ["acme/app worktree-brave-otter"; 3]);
        // Not asked before it's due, where the board has its PR, nor where there's no repo on GitHub.
        let never = |_: &str, _: &str| -> Result<bool, String> { panic!("asked GitHub") };
        assert_eq!(decided(&board, AT, &never), Verdict::Until(late));
        let pr = Pr { number: 1, title: String::new(), url: String::new(), state: PrState::Merged, checks: Checks::default(), merge: Merge::Unknown, updated_at: 0, merged_at: None, closed_at: None, stale_approval: None };
        assert_eq!(decided(&board_with(vec![Lane { pr: Some(pr), ..on_github.clone() }]), late, &never), Verdict::Goes);
        assert_eq!(decided(&board_with(vec![Lane { repo_slug: None, ..on_github }]), late, &never), Verdict::Goes);
    }

    #[test]
    fn mark_as_done_notes_a_worktree_again_in_place_of_what_it_had() {
        let mut store = Store::default();
        let noted = |worktree: &str, session: &str, at: i64| Left { worktree: worktree.into(), session: session.into(), at, branch: None, kept: None };
        leave(&mut store, noted("/w/a", "claude:a:1", AT));
        leave(&mut store, noted("/w/b", "claude:a:2", AT));
        store.worktrees[0].kept = Some(Kept { at: AT, why: "x".into() });
        leave(&mut store, noted("/w/a", "claude:a:3", AT + 5));
        assert_eq!(store.worktrees, vec![noted("/w/b", "claude:a:2", AT), noted("/w/a", "claude:a:3", AT + 5)]);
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
