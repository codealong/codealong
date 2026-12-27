//! The records of background jobs that have finished (Claude Code's `claude --bg`). A harness keeps
//! each one's record after it ends, with the scratch folder its agent worked in, which often holds
//! gigabytes of build output, and most never held a worktree for Clean up worktree or the sweep of
//! done sessions' worktrees (worktree_sweep.rs) to take it with. So the server drops a job, by its
//! harness's own command (`claude rm <job>`, which keeps its conversation), once its session is
//! done with and its record hasn't changed for as long as a done session's worktree stays
//! (`[sessions] keep_done_worktrees`, in days).
//!
//! It looks as the worktrees' sweep does, once an hour and after it (`worktree_sweep::spawn`), and
//! a job stays (`verdict`):
//! - while it's at work, which the harness's own list leaves out (`Background::finished_jobs`), and
//!   while a process still runs it, or it's the one this process runs in;
//! - while its session is on the board and not archived, still live, or kept by an archived bot.
//!   Nothing goes before the board has its account's sessions;
//! - while another such session works in its scratch folder, which would go from under it, or a
//!   terminal with no prompt yet is open in a worktree there;
//! - while a repository in there has something only it has (`unsaved_in`): an agent may work in a
//!   clone or a worktree it made beside its other scratch files. A clean clone of what's on a
//!   remote goes with them;
//! - while the worktree it holds is there: that goes first, and takes the record with it;
//! - while its harness wouldn't let it go (`Finished::held`), which it's asked at the next look;
//! - for its days, counted from when its record last changed, while its session is Done
//!   (board/done.rs) or isn't listed: one you archived, rather than marked done, keeps nothing, so
//!   its job goes at the next look (`wait_for`);
//! - for a day after its harness refused, as Claude Code does for a job its background service
//!   won't let go, and now and then for any. That's no notice: nothing is lost, and it's tried
//!   again.
//!
//! The repositories are looked for, and the harness asked, only for a job that's otherwise due, and
//! one either keeps is noted (finished-jobs.json) and left for a day.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::archived::ArchivedIndex;
use crate::cleanup::{self, AccountCommand};
use crate::config::{support_dir, Config};
use crate::engine::Handle;
use crate::harness::{self, Ctx};
use crate::model::{Board, Harness, Session};
use crate::procs;
use crate::store;
use crate::util::DAY_MS;
use crate::worktree_sweep::{wait_ms, Kept, Verdict};

/// The most jobs dropped at one look: each takes seconds on a busy Mac, and the first look on one
/// that has kept them for months finds hundreds.
const MOST_AT_ONCE: usize = 30;

/// How long one gets to go: as long as deleting its scratch files takes.
const FORGET_WAIT: Duration = Duration::from_secs(300);

/// What the file holds, for the error when it doesn't read as that.
const WHAT: &str = "a list of finished jobs that weren't removed";

fn path() -> PathBuf {
    support_dir().join("finished-jobs.json")
}

/// A background job that isn't at work, by its harness's record of it
/// (`Background::finished_jobs`).
#[derive(Debug, Clone, PartialEq)]
pub struct Finished {
    /// Its short id, as its harness names it.
    pub job: String,
    /// The folder its record and its scratch files are in.
    pub folder: PathBuf,
    /// The id of the session it ran.
    pub session: String,
    /// When its record last changed.
    pub changed: i64,
    /// The worktree its record says it holds, whether or not that's still there.
    pub worktree: Option<PathBuf>,
    /// A process still runs it, waiting for its next message, or it's the one this process runs in.
    pub running: bool,
    /// Why its harness wouldn't let it go as things are, known without asking it. It isn't asked,
    /// so the job doesn't wait out the day that a refusal costs.
    pub held: Option<String>,
    /// What drops it, and its scratch files with it.
    pub forget: AccountCommand,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
struct Store {
    /// The jobs that were due and stayed, by their folder: something in it would be lost, or their
    /// harness refused.
    #[serde(default)]
    kept: BTreeMap<String, Kept>,
}

/// The sessions on this machine's board that keep a job, including a bot put away for later.
fn keepers<'a>(board: &'a Board, archived: &'a ArchivedIndex) -> Vec<&'a Session> {
    sessions(board, archived).filter(|s| !s.archived || s.live || crate::bots::archived_bot_keeps(&board.bots, s)).collect()
}

fn sessions<'a>(board: &'a Board, archived: &'a ArchivedIndex) -> impl Iterator<Item = &'a Session> {
    board.lanes.iter().filter(|l| l.device.is_none()).flat_map(|l| &l.sessions).chain(archived.iter().map(|(_, s)| s))
}

/// How long `job` of `harness` stays once nothing keeps it: its days, as the worktree of a session
/// marked done does, while its session is Done or no longer listed; none once that's Archived,
/// which keeps nothing of it (board/done.rs `is_done`).
fn wait_for(job: &Finished, harness: Harness, board: &Board, archived: &ArchivedIndex, wait_ms: i64, now: i64) -> i64 {
    let own = sessions(board, archived).find(|s| s.harness == harness && s.id == job.session);
    match own {
        Some(s) if s.archived && !crate::bots::archived_bot_keeps(&board.bots, s) && !crate::board::is_done(s, now) => 0,
        _ => wait_ms,
    }
}

/// Whether the board has the sessions of `account`: not before its first scan has ended, nor for
/// an account config.toml has just been given, whose sessions would all read as not listed.
fn has_read(board: &Board, archived: &ArchivedIndex, account: &str) -> bool {
    !board.loading && (board.usage.iter().any(|u| u.account == account) || sessions(board, archived).any(|s| s.account == account))
}

/// Why `keepers` keep a job of `harness`, when one does, or a session too new for the board
/// (`ArchivedIndex::unlisted_running`). Its session is known by its id alone: a conversation moved
/// to another account goes on there under the same one.
fn kept_by(job: &Finished, harness: Harness, keepers: &[&Session], archived: &ArchivedIndex) -> Option<String> {
    let own = keepers.iter().find(|s| s.harness == harness && s.id == job.session);
    if let Some(s) = own {
        if s.archived && !s.live {
            return Some(format!("an archived bot keeps “{}”", s.title));
        }
        return Some(if s.archived { format!("its session, “{}”, is live", s.title) } else { format!("its session, “{}”, isn't done", s.title) });
    }
    let inside = |path: &str| cleanup::path_in_worktree(path, &job.folder, Some(&job.folder));
    let works_there = keepers.iter().find(|s| inside(&s.cwd) || s.own_worktree.as_deref().is_some_and(inside)).map(|s| format!("“{}” works in its folder", s.title));
    works_there.or_else(|| archived.unlisted_running().keys().any(|lane| inside(lane)).then(|| "a terminal is open in its folder".into()))
}

/// What a job's scratch files at `folder` hold that's nowhere else: a repository with uncommitted
/// files or commits on no remote. One that can't be checked, or too many files to look through for
/// them, counts too. Clean up worktree… asks it too before it drops a job that held the worktree
/// (claude/mod.rs `forget_worktree`).
pub(crate) fn unsaved_in(folder: &Path) -> Option<String> {
    let mut why = None;
    let looked = cleanup::find_repo(folder, vec![folder.to_path_buf()], &mut |repo| {
        why = unsaved(repo).map(|what| format!("{} in its folder {what}", repo.strip_prefix(folder).unwrap_or(repo).display()));
        why.is_some()
    });
    looked.err().or(why)
}

/// What only the repository or worktree at `repo` has. A worktree's branches and stashes are its
/// repository's, which stays, so only its own HEAD counts there.
fn unsaved(repo: &Path) -> Option<String> {
    let dir = repo.to_string_lossy();
    // `core.fsmonitor` names a program for status to run, and what an agent cloned or unpacked here
    // is anyone's; its own watcher would be started for a folder about to go, too.
    let git = |args: &[&str]| procs::run("git", &[&["-C", dir.as_ref(), "-c", "core.fsmonitor=false"], args].concat(), None, cleanup::CHECK_WAIT);
    let own: &[&str] = if repo.join(".git").is_dir() { &["--branches", "--glob=refs/stas[h]"] } else { &[] };
    let checked = || -> anyhow::Result<(u32, u32)> {
        let files = git(&["status", "--porcelain", "--untracked-files=all"])?.lines().count() as u32;
        // `--ignore-missing`: a repository with no commit yet has no HEAD.
        let commits = git(&[&["rev-list", "--count", "--ignore-missing", "HEAD"], own, &["--not", "--remotes"]].concat())?;
        Ok((files, commits.trim().parse()?))
    };
    match checked() {
        Ok((0, 0)) => None,
        Ok((0, n)) => Some(format!("has {}", cleanup::count(n, "commit on no remote", "commits on no remote"))),
        Ok((n, _)) => Some(format!("has {}", cleanup::count(n, "uncommitted file", "uncommitted files"))),
        Err(e) => Some(format!("couldn't be checked ({})", cleanup::last_line(&e.to_string()))),
    }
}

/// What becomes of `job` now, after `wait_ms`: `session` is why a session keeps it (`kept_by`),
/// `kept` when it was last due and stayed, and `exists` says whether a folder is there.
fn verdict(job: &Finished, session: Option<String>, kept: Option<&Kept>, wait_ms: i64, now: i64, exists: &dyn Fn(&Path) -> bool) -> Verdict {
    if job.running {
        return Verdict::Stays("it still runs".into());
    }
    if let Some(why) = session {
        return Verdict::Stays(why);
    }
    if job.worktree.as_deref().is_some_and(exists) {
        return Verdict::Stays("the worktree it holds is still there".into());
    }
    let due = job.changed + wait_ms;
    if now < due {
        return Verdict::Until(due);
    }
    if let Some(why) = &job.held {
        return Verdict::Stays(why.clone());
    }
    match kept {
        Some(k) if now < k.at + DAY_MS => Verdict::Stays(k.why.clone()),
        _ => Verdict::Goes,
    }
}

/// A finished job and what the sweep does with it now.
#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Planned {
    pub account: String,
    pub job: String,
    pub session: String,
    pub changed_at: i64,
    #[serde(flatten)]
    pub verdict: Verdict,
    #[serde(skip)]
    folder: PathBuf,
    #[serde(skip)]
    forget: AccountCommand,
}

/// Every account's finished jobs with what becomes of each, the longest finished first: those of
/// `only`, a job's folder, when there's one.
fn plan(board: &Board, archived: &ArchivedIndex, cfg: &Config, store: &Store, now: i64, only: Option<&Path>) -> Vec<Planned> {
    let keepers = keepers(board, archived);
    let mut out = Vec::new();
    for account in &cfg.accounts {
        let Some(adapter) = harness::of(account) else { continue };
        let Some(jobs) = adapter.background() else { continue };
        let read = has_read(board, archived, &account.name);
        for job in jobs.finished_jobs(&Ctx::of(account)) {
            if only.is_some_and(|f| f != job.folder) {
                continue;
            }
            let verdict = match read {
                true => verdict(&job, kept_by(&job, adapter.harness(), &keepers, archived), store.kept.get(&*job.folder.to_string_lossy()), wait_for(&job, adapter.harness(), board, archived, wait_ms(cfg), now), now, &|p| p.exists()),
                false => Verdict::Stays("its account's sessions aren't on the board".into()),
            };
            out.push(Planned { account: account.name.clone(), job: job.job, session: job.session, changed_at: job.changed, verdict, folder: job.folder, forget: job.forget });
        }
    }
    out.sort_by(|a, b| a.changed_at.cmp(&b.changed_at).then_with(|| a.folder.cmp(&b.folder)));
    out
}

/// What the sweep would do now with each finished job, removing none: for
/// `codealong --snapshot --sweep`.
pub fn plan_now(board: &Board, cfg: &Config) -> anyhow::Result<Vec<Planned>> {
    let store = store::read(&path(), WHAT)?.unwrap_or_default();
    let mut jobs = plan(board, &ArchivedIndex::default(), cfg, &store, crate::util::now_ms(), None);
    for p in jobs.iter_mut().filter(|p| p.verdict == Verdict::Goes) {
        if let Some(why) = unsaved_in(&p.folder) {
            p.verdict = Verdict::Stays(why);
        }
    }
    Ok(jobs)
}

/// Drops up to `MOST_AT_ONCE` of the jobs that are due, and returns the ones that stay, by folder:
/// something in them would be lost, or their harness refused. Each is looked at again on the board
/// as it is by its turn (`snapshot`): the ones before it take a while, and its session may be back
/// at work. `forget` runs the harness's command, and what came of each goes to `say`.
fn drop_due(snapshot: &dyn Fn() -> (Arc<Board>, Arc<ArchivedIndex>), cfg: &Config, store: &Store, now: i64, forget: &dyn Fn(&AccountCommand) -> Result<String, String>, say: &dyn Fn(String)) -> Vec<(String, Kept)> {
    let (board, archived) = snapshot();
    let goes = |p: &Planned| p.verdict == Verdict::Goes;
    let due: Vec<Planned> = plan(&board, &archived, cfg, store, now, None).into_iter().filter(goes).take(MOST_AT_ONCE).collect();
    let mut stay = Vec::new();
    for p in due {
        let (board, archived) = snapshot();
        if !plan(&board, &archived, cfg, store, now, Some(&p.folder)).iter().any(goes) {
            continue;
        }
        let why = match unsaved_in(&p.folder).map_or_else(|| forget(&p.forget), Err) {
            Ok(_) if !p.folder.exists() => {
                say(format!("Removed the finished background job {} of {}, with its scratch files; its conversation stays.", p.job, p.account));
                continue;
            }
            Ok(_) => format!("`{}` ran, but its folder is still there", p.forget.command),
            Err(why) => why,
        };
        say(format!("The finished background job {} of {} stays for another day: {why}", p.job, p.account));
        stay.push((p.folder.to_string_lossy().into_owned(), Kept { at: now, why }));
    }
    stay
}

/// A look. What it dropped, and what wouldn't go, is in the server's log.
pub fn look(engine: &Handle, cfg: &Config, now: i64) {
    // One that doesn't read is as good as empty, but for what wouldn't go being tried again.
    let store = store::read(&path(), WHAT).unwrap_or_else(|e| {
        eprintln!("{e:#}");
        None
    });
    let store: Store = store.unwrap_or_default();
    let forget = |c: &AccountCommand| c.run(FORGET_WAIT).map_err(|why| format!("`{}` failed: {why}", c.command));
    let stay = drop_due(&|| engine.snapshot(), cfg, &store, now, &forget, &|said| eprintln!("{said}"));
    let spent = |folder: &str, kept: &Kept| now >= kept.at + DAY_MS || !Path::new(folder).exists();
    if stay.is_empty() && !store.kept.iter().any(|(f, k)| spent(f, k)) {
        return;
    }
    let saved = store::change(&path(), WHAT, |store: &mut Store| {
        store.kept.retain(|f, k| !spent(f, k));
        store.kept.extend(stay);
        true
    });
    // `noted` has the windows say one that can't be written.
    if let Err(e) = store::noted(&path(), saved) {
        eprintln!("{e:#}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::AccountCfg;
    use crate::fixtures::{lane, scratch, session};
    use crate::model::Lane;

    const AT: i64 = 1_800_000_000_000;
    const WAIT: i64 = 3 * DAY_MS;

    fn finished(session: &str) -> Finished {
        Finished {
            job: "1df9ebbd".into(),
            folder: "/Users/me/.claude/jobs/1df9ebbd".into(),
            session: session.into(),
            changed: AT,
            worktree: None,
            running: false,
            held: None,
            forget: AccountCommand { command: "claude rm 1df9ebbd".into(), env: vec![], unset: vec![] },
        }
    }

    fn board_with(lanes: Vec<Lane>) -> Board {
        Board { lanes, ..Board::default() }
    }

    /// A session that has ended.
    fn ended(id: &str, archived: bool) -> Session {
        Session { live: false, archived, ..session(id) }
    }

    fn at(job: &Finished, now: i64) -> Verdict {
        verdict(job, None, None, WAIT, now, &|_| false)
    }

    #[test]
    fn a_finished_job_goes_once_its_record_has_sat_for_its_days() {
        let job = finished("s1");
        assert_eq!(at(&job, AT + DAY_MS), Verdict::Until(AT + WAIT));
        assert_eq!(at(&job, AT + WAIT - 1), Verdict::Until(AT + WAIT));
        assert_eq!(at(&job, AT + WAIT), Verdict::Goes);
        // 0 days: at the next look.
        assert_eq!(verdict(&job, None, None, 0, AT, &|_| false), Verdict::Goes);
    }

    #[test]
    fn a_finished_job_stays_while_it_runs_or_its_worktree_is_there() {
        let late = AT + WAIT + DAY_MS;
        assert_eq!(at(&Finished { running: true, ..finished("s1") }, late), Verdict::Stays("it still runs".into()));
        let held = Finished { worktree: Some("/Users/me/projects/atlas/.claude/worktrees/brave-otter".into()), ..finished("s1") };
        let there = |p: &Path| p.ends_with("brave-otter");
        assert_eq!(verdict(&held, None, None, WAIT, late, &there), Verdict::Stays("the worktree it holds is still there".into()));
        assert_eq!(at(&held, late), Verdict::Goes, "gone, its record is all that's left");
        assert_eq!(verdict(&finished("s1"), Some("its session, “Dates”, isn't done".into()), None, WAIT, late, &there), Verdict::Stays("its session, “Dates”, isn't done".into()));
    }

    #[test]
    fn a_job_that_was_due_and_stayed_waits_a_day() {
        let tried = AT + WAIT;
        let kept = Kept { at: tried, why: "`claude rm 1df9ebbd` failed: couldn't remove 1df9ebbd".into() };
        let on = |now: i64| verdict(&finished("s1"), None, Some(&kept), WAIT, now, &|_| false);
        assert_eq!(on(tried + DAY_MS - 1), Verdict::Stays(kept.why.clone()));
        assert_eq!(on(tried + DAY_MS), Verdict::Goes);
    }

    /// One its harness wouldn't let go as things are isn't asked for, so it goes at the first look
    /// after it would, not a day after a refusal.
    #[test]
    fn a_job_its_harness_wouldnt_let_go_yet_is_left_for_the_next_look() {
        let due = AT + WAIT;
        let held = Finished { held: Some("its service isn't running".into()), ..finished("s1") };
        assert_eq!(at(&held, due - 1), Verdict::Until(due), "not due in any case");
        assert_eq!(at(&held, due), Verdict::Stays("its service isn't running".into()));
        assert_eq!(at(&finished("s1"), due), Verdict::Goes);
    }

    #[test]
    fn a_session_thats_listed_and_not_done_keeps_its_job() {
        let kept = |sessions: Vec<Session>, archived: Vec<Session>| {
            let (board, mut rest) = (board_with(vec![lane("/r", sessions)]), board_with(vec![lane("/r", archived)]));
            let archived = ArchivedIndex::extract(&mut rest);
            kept_by(&finished("s1"), Harness::Claude, &keepers(&board, &archived), &archived)
        };
        assert_eq!(kept(vec![ended("s1", false)], vec![]).as_deref(), Some("its session, “Title s1”, isn't done"));
        // Archived, it's done with, whether the board still has it or the index does.
        assert_eq!(kept(vec![], vec![ended("s1", true)]), None);
        assert_eq!(kept(vec![ended("s1", true)], vec![]), None);
        assert_eq!(kept(vec![], vec![Session { archived: true, ..session("s1") }]).as_deref(), Some("its session, “Title s1”, is live"));
        // Not listed at all, it's done with too.
        assert_eq!(kept(vec![ended("s2", false)], vec![]), None);
        // The same conversation gone on on another account keeps it; another harness's of that id
        // isn't it.
        assert!(kept(vec![Session { account: "claude-atlas".into(), ..ended("s1", false) }], vec![ended("s1", true)]).is_some());
        assert_eq!(kept(vec![Session { harness: Harness::Codex, ..ended("s1", false) }], vec![]), None);
        // Another session at work in its scratch folder.
        let inside = |archived: bool| Session { cwd: "/Users/me/.claude/jobs/1df9ebbd/tmp/kestrel".into(), ..ended("s2", archived) };
        assert_eq!(kept(vec![inside(false)], vec![]).as_deref(), Some("“Title s2” works in its folder"));
        assert_eq!(kept(vec![], vec![inside(true)]), None);
    }

    #[test]
    fn an_archived_bot_keeps_its_finished_job_and_scratch_folder() {
        let s = ended("s1", true);
        let mut board = board_with(vec![lane("/r", vec![s.clone()])]);
        board.bots.push(crate::bots::Item {
            bot: crate::bots::Bot { id: "b-1".into(), archived_at: Some(AT), ..Default::default() },
            kept: Some(s.key), ..Default::default()
        });
        let archived = ArchivedIndex::extract(&mut board);
        let job = finished("s1");
        let why = kept_by(&job, Harness::Claude, &keepers(&board, &archived), &archived);
        assert_eq!(why.as_deref(), Some("an archived bot keeps “Title s1”"));
        assert_eq!(wait_for(&job, Harness::Claude, &board, &archived, WAIT, AT), WAIT);
        board.bots.clear();
        assert!(kept_by(&job, Harness::Claude, &keepers(&board, &archived), &archived).is_none());
    }

    #[test]
    fn an_archived_sessions_job_goes_at_the_next_look_and_a_done_ones_waits() {
        let wait = |s: Session| {
            let mut rest = board_with(vec![lane("/r", vec![s])]);
            let archived = ArchivedIndex::extract(&mut rest);
            wait_for(&finished("s1"), Harness::Claude, &Board::default(), &archived, WAIT, AT)
        };
        assert_eq!(wait(ended("s1", true)), 0, "archived: it keeps nothing");
        let done = crate::model::DoneKept { at: AT, until: AT + WAIT, ..Default::default() };
        assert_eq!(wait(Session { done: Some(done.clone()), ..ended("s1", true) }), WAIT, "Done: kept its days");
        // Its days up, it's Archived; not listed at all, it waits as it did.
        let up = crate::model::DoneKept { until: AT, ..done };
        assert_eq!(wait(Session { done: Some(up), ..ended("s1", true) }), 0);
        assert_eq!(wait(ended("s2", true)), WAIT);
    }

    /// A session's folder is known for one in a job's however its path is written, by a link to the
    /// account's folder here, and so is the worktree it holds.
    #[test]
    fn a_session_that_reaches_a_jobs_folder_by_a_link_keeps_it() {
        let dir = scratch("job-sweep-link");
        let real = dunce::canonicalize(&*dir).unwrap().join("northwind");
        std::fs::create_dir_all(real.join("jobs/1df9ebbd/tmp/kestrel")).unwrap();
        crate::os::files::symlink(&real, dir.join("linked")).unwrap();
        let job = Finished { folder: real.join("jobs/1df9ebbd"), ..finished("s1") };
        let by_link = dir.join("linked/jobs/1df9ebbd/tmp/kestrel").to_string_lossy().into_owned();
        let kept = |s: Session| kept_by(&job, Harness::Claude, &[&s], &ArchivedIndex::default());
        assert_eq!(kept(Session { cwd: by_link.clone(), ..ended("s2", false) }).as_deref(), Some("“Title s2” works in its folder"));
        assert_eq!(kept(Session { own_worktree: Some(by_link), ..ended("s2", false) }).as_deref(), Some("“Title s2” works in its folder"));
        assert_eq!(kept(Session { cwd: real.join("jobs/0e342c51/tmp").to_string_lossy().into_owned(), ..ended("s2", false) }), None);
        // A terminal with no prompt yet has no row of its own: the worktree it's in has its count.
        let opened = |worktree: &str| {
            let mut archived = ArchivedIndex::default();
            archived.set_unlisted_running(BTreeMap::from([(real.join(worktree).to_string_lossy().into_owned(), 1)]));
            kept_by(&job, Harness::Claude, &[], &archived)
        };
        assert_eq!(opened("jobs/1df9ebbd/tmp/kestrel").as_deref(), Some("a terminal is open in its folder"));
        assert_eq!(opened("jobs/0e342c51/tmp/kestrel"), None);
    }

    /// Real repositories in a job's scratch folder: work that's nowhere else keeps the job, a
    /// worktree's of a repository elsewhere and a clone's alike, and a clean clone doesn't.
    #[test]
    fn a_repository_in_a_jobs_folder_keeps_it_only_for_what_nothing_else_has() {
        let dir = scratch("job-sweep-repos");
        let dir = dunce::canonicalize(&*dir).unwrap();
        let wait = Duration::from_secs(60);
        let git = |at: &Path, args: &[&str]| procs::run("git", &[&["-C", at.to_str().unwrap(), "-c", "user.name=t", "-c", "user.email=t@t"], args].concat(), None, wait).unwrap();
        let app = dir.join("northwind-app");
        std::fs::create_dir_all(&app).unwrap();
        git(&app, &["init", "-q", "-b", "main"]);
        std::fs::write(app.join("README.md"), "hello\n").unwrap();
        git(&app, &["add", "."]);
        git(&app, &["commit", "-q", "-m", "init"]);
        let job = dir.join("jobs/1df9ebbd");
        let tmp = job.join("tmp");
        std::fs::create_dir_all(tmp.join("out/deep")).unwrap();
        std::fs::write(tmp.join("out/deep/build.log"), "").unwrap();
        assert_eq!(unsaved_in(&job), None, "no repository at all");

        // A clone of it, clean, its one commit on its remote.
        let clone = tmp.join("out/clone");
        procs::run("git", &["clone", "-q", app.to_str().unwrap(), clone.to_str().unwrap()], None, wait).unwrap();
        assert_eq!(unsaved_in(&job), None);
        std::fs::write(clone.join("notes.txt"), "").unwrap();
        assert_eq!(unsaved_in(&job).as_deref(), Some("tmp/out/clone in its folder has 1 uncommitted file"));
        // Set aside, it's still only here; so is a commit on a branch that isn't checked out.
        git(&clone, &["stash", "-q", "--include-untracked"]);
        assert!(unsaved_in(&job).is_some_and(|w| w.ends_with("commits on no remote")), "{:?}", unsaved_in(&job));
        git(&clone, &["stash", "drop", "-q"]);
        assert_eq!(unsaved_in(&job), None);
        git(&clone, &["checkout", "-q", "-b", "fix-dates"]);
        git(&clone, &["commit", "-q", "--allow-empty", "-m", "fix"]);
        git(&clone, &["checkout", "-q", "main"]);
        assert_eq!(unsaved_in(&job).as_deref(), Some("tmp/out/clone in its folder has 1 commit on no remote"));
        std::fs::remove_dir_all(&clone).unwrap();

        // A worktree of the repository elsewhere, whose own commits are on its remote.
        procs::run("git", &["clone", "-q", "--bare", app.to_str().unwrap(), dir.join("origin.git").to_str().unwrap()], None, wait).unwrap();
        git(&app, &["remote", "add", "origin", dir.join("origin.git").to_str().unwrap()]);
        git(&app, &["fetch", "-q", "origin"]);
        // A branch of its repository's own, which isn't the worktree's to lose.
        git(&app, &["checkout", "-q", "-b", "elsewhere"]);
        git(&app, &["commit", "-q", "--allow-empty", "-m", "elsewhere"]);
        git(&app, &["checkout", "-q", "main"]);
        let worktree = tmp.join("kestrel");
        git(&app, &["worktree", "add", "-q", "--detach", worktree.to_str().unwrap()]);
        assert_eq!(unsaved_in(&job), None);
        std::fs::write(worktree.join("README.md"), "hello again\n").unwrap();
        assert_eq!(unsaved_in(&job).as_deref(), Some("tmp/kestrel in its folder has 1 uncommitted file"));
        // Its repository gone, nothing can say.
        std::fs::remove_dir_all(app.join(".git")).unwrap();
        assert!(unsaved_in(&job).is_some_and(|w| w.starts_with("tmp/kestrel in its folder couldn't be checked (")));
    }

    /// Two accounts with records of their own in a folder of this test's: nothing goes before the
    /// board has an account's sessions, a look drops the longest finished first and no more than
    /// its share, and one that stays is left for a day while the others go.
    #[test]
    fn a_look_drops_the_longest_finished_first_and_leaves_what_it_shouldnt_touch() {
        let dir = scratch("job-sweep");
        let account = |name: &str| AccountCfg { name: name.into(), harness: "claude".into(), home: dir.join(name).to_string_lossy().into_owned(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let cfg = Config { accounts: vec![account("northwind"), account("kestrel")], ..Config::default() };
        let record = |name: &str, n: usize, changed: i64| {
            let folder = dir.join(name).join("jobs").join(format!("{n:08x}"));
            std::fs::create_dir_all(folder.join("tmp")).unwrap();
            std::fs::write(folder.join("state.json"), serde_json::json!({ "state": "done", "sessionId": format!("{name}-{n}") }).to_string()).unwrap();
            let when = std::time::UNIX_EPOCH + Duration::from_millis(changed as u64);
            std::fs::File::options().write(true).open(folder.join("state.json")).unwrap().set_modified(when).unwrap();
            folder
        };
        let now = AT + 30 * DAY_MS;
        for n in 0..MOST_AT_ONCE + 5 {
            record("northwind", n, AT + n as i64 * 1_000);
        }
        let fresh = record("northwind", 900, now - DAY_MS);
        let unread = record("kestrel", 1, AT);
        let board = Arc::new(Board { usage: vec![crate::usage::loading(&cfg.accounts[0])], ..board_with(vec![lane("/r", vec![ended("northwind-3", false)])]) });
        let snapshot = |board: &Arc<Board>| {
            let board = board.clone();
            move || (board.clone(), Arc::new(ArchivedIndex::default()))
        };
        // Stands in for `claude rm`, which names the job last.
        let asked = std::cell::RefCell::new(Vec::new());
        let forget = |c: &AccountCommand| {
            let job = c.command.rsplit(' ').next().unwrap().to_string();
            asked.borrow_mut().push(job.clone());
            if job == "00000001" {
                return Err("couldn't remove 00000001 — the background service may be restarting. Try again in a moment.".to_string());
            }
            std::fs::remove_dir_all(dir.join("northwind/jobs").join(&job)).unwrap();
            Ok(format!("removed {job}"))
        };
        let quiet = |_: String| {};

        let loading = Arc::new(Board { loading: true, ..(*board).clone() });
        assert_eq!(drop_due(&snapshot(&loading), &cfg, &Store::default(), now, &forget, &quiet), []);
        assert!(asked.borrow().is_empty(), "not while the board is still read");

        // One with work of its own in its scratch files isn't asked about at all.
        let repo = dir.join("northwind/jobs/00000002/tmp/atlas");
        std::fs::create_dir_all(&repo).unwrap();
        procs::run("git", &["init", "-q", repo.to_str().unwrap()], None, Duration::from_secs(60)).unwrap();
        std::fs::write(repo.join("draft.md"), "").unwrap();
        let stay = drop_due(&snapshot(&board), &cfg, &Store::default(), now, &forget, &quiet);
        let ids = |ns: &[usize]| ns.iter().map(|n| format!("{n:08x}")).collect::<Vec<_>>();
        // 3's session is on the board and not done.
        let first: Vec<usize> = (0..=MOST_AT_ONCE).filter(|n| *n != 2 && *n != 3).collect();
        assert_eq!(asked.take(), ids(&first));
        let northwind = |n: usize| dunce::canonicalize(dir.join("northwind/jobs").join(format!("{n:08x}"))).unwrap().to_string_lossy().into_owned();
        let kept = |why: &str| Kept { at: now, why: why.into() };
        assert_eq!(stay, [(northwind(1), kept("couldn't remove 00000001 — the background service may be restarting. Try again in a moment.")), (northwind(2), kept("tmp/atlas in its folder has 1 uncommitted file"))]);

        // The next look leaves the two that stayed and takes the rest.
        let store = Store { kept: stay.into_iter().collect() };
        assert_eq!(drop_due(&snapshot(&board), &cfg, &store, now + 3_600_000, &forget, &quiet), []);
        assert_eq!(asked.take(), ids(&(MOST_AT_ONCE + 1..MOST_AT_ONCE + 5).collect::<Vec<_>>()));
        assert!(fresh.exists() && unread.exists(), "its days aren't up; its account isn't on the board yet");
        assert!(Path::new(&northwind(3)).exists() && repo.join("draft.md").exists());
    }

    /// A look takes a while, and a session can come back during it: each job is looked at again
    /// just before it goes.
    #[test]
    fn a_job_whose_session_comes_back_during_a_look_stays() {
        let dir = scratch("job-sweep-back");
        let home = dir.join("northwind");
        for id in ["00000001", "00000002"] {
            std::fs::create_dir_all(home.join("jobs").join(id)).unwrap();
            std::fs::write(home.join("jobs").join(id).join("state.json"), serde_json::json!({ "state": "stopped", "sessionId": id }).to_string()).unwrap();
        }
        let account = AccountCfg { name: "northwind".into(), harness: "claude".into(), home: home.to_string_lossy().into_owned(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let cfg = Config { accounts: vec![account], ..Config::default() };
        let usage = || vec![crate::usage::loading(&cfg.accounts[0])];
        let gone = std::cell::RefCell::new(Vec::new());
        // Once one has gone, both sessions are back on the board.
        let snapshot = || {
            let back = !gone.borrow().is_empty();
            let sessions = if back { vec![ended("00000001", false), ended("00000002", false)] } else { vec![] };
            (Arc::new(Board { usage: usage(), ..board_with(vec![lane("/r", sessions)]) }), Arc::new(ArchivedIndex::default()))
        };
        let forget = |c: &AccountCommand| {
            let job = c.command.rsplit(' ').next().unwrap().to_string();
            std::fs::remove_dir_all(home.join("jobs").join(&job)).unwrap();
            gone.borrow_mut().push(job);
            Ok(String::new())
        };
        assert_eq!(drop_due(&snapshot, &cfg, &Store::default(), crate::util::now_ms() + 30 * DAY_MS, &forget, &|_| {}), []);
        assert_eq!(gone.borrow().len(), 1);
    }
}
