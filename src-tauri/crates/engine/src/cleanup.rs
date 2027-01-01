//! Removing a worktree with nothing in it lost: its menu's Clean up worktree, `codealong worktree
//! remove`, and Mark as done on a session that holds the worktree its harness made for it, once
//! the session has ended and left it (a background job stopped, or an exit answered Keep;
//! actions.rs `own_worktree_after`). Elsewhere Codealong only reads git; this changes a
//! repository, and only where nothing would be lost (`board::cleanup`), checked again here
//! against git as it is now.
//!
//! The check reads git itself rather than taking the board's word (`facts`): untracked files are
//! counted whatever `status.showUntrackedFiles` says, a git that fails or times out keeps the
//! worktree, and its folders are looked through for another repository inside them, which its
//! own git can't see (`repo_inside`), and for files Claude Code saved from connectors, which git
//! ignores (`saved_from_connectors`). Just before it goes it's read again, one removal at a time,
//! and anything changed since keeps it (`verify`).
//!
//! The repo's own teardown goes first: a repo whose worktrees a hook makes may set up much more
//! than a folder for each (ports, routes, databases), which only its `WorktreeRemove` hook takes
//! down, so that runs as its harness would run it (`Adapter::teardown`). Without one, `git
//! worktree remove`, never forced, then its branch with `git branch -d`, which keeps a branch with
//! work merged nowhere. Either way it went when the folder is gone. Then what a background job
//! that held it keeps of it (`Background::forget_worktree`); the job's conversation stays.
//!
//! Delete worktree is the one way past the check (`discard`): you're shown what only the worktree
//! has (`Plan::lost`, its files and commits by name), and then it goes with them, forced, and its
//! branch with `git branch -D`. Never a main checkout, a reusable worktree, or one a session runs
//! in (`board::delete_refused`), one with another repository inside it, whose history would go
//! too, or one in the middle of a rebase or a merge (`plan_delete`); and not one that changed since
//! you were shown it, by any file's version or its branch (`Lost::stamp`).

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::board::{claude_lock, cleanup, delete_refused, Leaving};
use crate::config::Config;
use crate::harness::{self, Ctx};
use crate::model::{Board, Lane, Lost, Origin, Session};
use crate::procs;
use crate::util::tilde;

/// How long git gets to remove a worktree: as long as deleting its files takes, and a worktree
/// with its dependencies installed has many.
const GIT_WAIT: Duration = Duration::from_secs(300);

/// How long a harness's command gets (`claude rm <job>`).
const COMMAND_WAIT: Duration = Duration::from_secs(60);

/// How long the process of a session that's ending gets to end before its lock comes off.
const ENDING_WAIT: Duration = Duration::from_secs(15);

/// How long each of the check's git commands gets: one that runs out keeps the worktree.
pub(crate) const CHECK_WAIT: Duration = Duration::from_secs(60);

/// The most files and folders looked at for another repository in a worktree's ignored folders:
/// one with more stays, as it couldn't be looked through. A worktree of a large web app with its
/// dependencies installed has some 420,000 in all, about 220,000 of them in `node_modules`
/// (2026-10-12), which took 20 s to list on a busy Mac.
const MOST_LOOKED_AT: usize = 2_000_000;

/// The most files and commits named of what a worktree would lose (`Lost`): the rest are counted.
const MOST_NAMED: usize = 12;

/// One removal at a time: two of a repo's teardowns at once could trip over each other, and
/// each is checked again just before it goes.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// A command a repo declares to run as one of its worktrees goes (`Adapter::teardown`): run
/// through `/bin/sh -c` in `cwd`, with `env` added and `input` on stdin, for up to `timeout`.
#[derive(Debug, Clone, PartialEq)]
pub struct Hook {
    pub command: String,
    pub cwd: PathBuf,
    pub env: Vec<(String, String)>,
    pub input: String,
    pub timeout: Duration,
}

/// A harness's own command on one of your accounts (Claude Code's `claude rm <job>`), run through
/// a login shell as a start is: the account's command can be an alias. `env` and `unset` say
/// which account it reaches, whatever the process asking was started with: an agent's shell names
/// its own account's folder (`CLAUDE_CONFIG_DIR`), and a plain `claude` would take it for another
/// account's job.
#[derive(Debug, Clone, PartialEq)]
pub struct AccountCommand {
    pub command: String,
    pub env: Vec<(String, String)>,
    pub unset: Vec<&'static str>,
}

impl AccountCommand {
    /// What it printed, or why it failed: its own reason, after whatever the shell's startup said.
    pub fn run(&self, wait: Duration) -> Result<String, String> {
        let shell = crate::launch::command_shell()?;
        procs::run_with(&shell, &["-ilc", &self.command], None, &self.env, &self.unset, wait).map_err(|e| last_line(&e.to_string()).to_string())
    }
}

/// What removing a worktree would do, as it stands now.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub path: PathBuf,
    /// Its name on the board.
    pub name: String,
    /// The repo's main checkout, where git and the hooks run.
    pub main: PathBuf,
    pub branch: Option<String>,
    /// What was checked, which must still hold just before it goes (`verify`): its HEAD, its
    /// lock's reason, and the branch its new work is counted from.
    pub head: String,
    pub lock: Option<String>,
    pub base: Option<String>,
    /// Whether it could be reusable (in one of your projects, a worktree of a repo), for
    /// checking again that it wasn't marked reusable (`verify`).
    pub can_reuse: bool,
    /// Why it stays, when it can't go.
    pub kept: Option<String>,
    /// The lock a session left on it, which comes off first: one hung up on, or the one being
    /// ended, whose process (`ending`) is given a moment to go.
    pub unlock: bool,
    pub ending: Option<u32>,
    /// The repo's teardown; none removes it with git.
    pub hooks: Vec<Hook>,
    /// Why the repo's teardown won't run, when it declares one (an account that doesn't trust it).
    pub skipped: Option<String>,
    /// Its branch goes after it: no other worktree has it.
    pub branch_goes: bool,
    /// The merged PR whose last commit its HEAD is (`github::merged_pr`): its commits on no
    /// remote are GitHub's to keep. Its branch still goes only as `-d` lets it: git can't tell
    /// the PR merged it, and something may move the branch while the folder goes.
    pub merged: Option<String>,
    /// The harness's commands for background jobs that held it.
    pub after: Vec<AccountCommand>,
    /// Why Delete worktree won't take it even so (`board::delete_refused`).
    pub refused: Option<String>,
    /// What only it has, which Delete worktree would throw away; None when git couldn't read it.
    pub lost: Option<Lost>,
    /// When it was last used, as far as this machine knows (`last_used`).
    pub used: i64,
}

impl Plan {
    /// What would run, in order, as commands to read.
    pub fn steps(&self) -> Vec<String> {
        let main = tilde(&self.main);
        let mut steps = Vec::new();
        if self.unlock {
            steps.push(format!("git -C {main} worktree unlock {}", tilde(&self.path)));
        }
        if self.hooks.is_empty() {
            steps.push(format!("git -C {main} worktree remove {}", tilde(&self.path)));
            if let (Some(branch), true) = (&self.branch, self.branch_goes) {
                steps.push(format!("git -C {main} branch -d {branch}"));
            }
        } else {
            steps.extend(self.hooks.iter().map(|h| format!("(in {main}) {}", h.command)));
        }
        steps.extend(self.after.iter().map(|c| c.command.clone()));
        steps
    }

    /// What Delete worktree would run, in order: the repo's teardown where it has one, then git,
    /// forced, for whatever is left, and its branch whatever it holds.
    pub fn discard_steps(&self) -> Vec<String> {
        let main = tilde(&self.main);
        let mut steps = Vec::new();
        if self.unlock {
            steps.push(format!("git -C {main} worktree unlock {}", tilde(&self.path)));
        }
        steps.extend(self.hooks.iter().map(|h| format!("(in {main}) {}", h.command)));
        steps.push(format!("git -C {main} worktree remove --force {}", tilde(&self.path)));
        if let (Some(branch), true) = (&self.branch, self.branch_goes) {
            steps.push(format!("git -C {main} branch -D {branch}"));
        }
        steps.extend(self.after.iter().map(|c| c.command.clone()));
        steps
    }
}

/// What removing the worktree `lane_id` would do, checked against git now. `ending` is a session
/// in it being marked done (its background job stopped just before), which doesn't hold it and
/// whose lock comes off. Err when it isn't a worktree on this device's board.
pub fn plan(board: &Board, archived: &crate::archived::ArchivedIndex, cfg: &Config, lane_id: &str, ending: Option<&Session>) -> Result<Plan, String> {
    let lane = board.lanes.iter().find(|l| l.id == lane_id && l.device.is_none()).ok_or("That worktree isn't on the board here.")?;
    let path = PathBuf::from(&lane.path);
    if !path.exists() {
        return Err(format!("{} is gone already.", tilde(&path)));
    }
    let Some((root, main)) = crate::repos::locate(&path) else { return Err(format!("{} isn't in a git repository.", tilde(&path))) };
    let origin = if root == main { Origin::Main } else { lane.origin };
    let checkout = crate::repos::load_checkout(&main);
    // The default branch, which squash-merged commits are checked against: the board's, else the
    // repo's own (the command's board, with the app closed, read no git).
    let base = lane.git.as_ref().and_then(|g| g.base.clone()).or_else(|| checkout.as_ref().and_then(crate::repos::default_branch));
    let checked = facts(&path, base.as_deref());
    let listed = checkout.as_ref().map(crate::repos::list_worktrees).unwrap_or_default();
    // Another worktree inside it, of this repo or any the board has: its files would go too.
    let inner = |p: PathBuf| p.strip_prefix(&path).map(Path::to_path_buf).unwrap_or(p).display().to_string();
    let listed_inside = listed
        .iter()
        .map(|w| w.path.clone())
        .chain(board.lanes.iter().filter(|l| l.device.is_none()).map(|l| PathBuf::from(&l.path)))
        .find(|p| *p != path && p.starts_with(&path))
        .map(inner);
    // As git lists it, where it does: one it lists as detached has no branch, whatever the board
    // last had.
    let branch = match listed.iter().find(|w| w.path == path) {
        Some(w) => w.branch.clone(),
        None => lane.branch.clone(),
    };
    let branch_goes = branch.as_ref().is_some_and(|b| !listed.iter().any(|w| w.path != path && w.branch.as_ref() == Some(b)));
    // Count running sessions across both live lanes and `ArchivedIndex` (archived-but-live
    // sessions are extracted off `board.lanes` on publish and must still hold their worktree),
    // including live sessions listed in another lane whose `cwd` or `own_worktree` sits in `path`.
    let running = running_in(board, archived, lane_id, &path, ending.map(|s| s.key.as_str()));
    let git = checked.as_ref().ok().map(Facts::git);
    let merged = checked.as_ref().ok().and_then(|f| crate::github::merged_pr(&f.head));
    // A lock holds while the process that took it runs, the session being ended aside.
    let ending_pid = ending.and_then(|s| s.pid);
    let lock = git.as_ref().and_then(|g| g.locked.clone());
    let claude = lock.as_deref().and_then(claude_lock);
    let held = match (&lock, claude) {
        (Some(_), Some((pid, start))) => Some(pid) != ending_pid && runs(pid, start),
        (Some(_), None) => true,
        (None, _) => false,
    };
    // Reusable as the board would have it: a main checkout unless turned off, else marked.
    let marked = crate::reusable::load().ok().and_then(|s| s.get(&lane.id));
    let can_reuse = lane.project != crate::board::ELSEWHERE && !lane.starts_chats && origin != Origin::Folder;
    let reusable = can_reuse && marked.unwrap_or(origin == Origin::Main);
    let rule = |holds: Option<&str>| {
        let leaving = Leaving { origin, chats: lane.starts_chats, reusable, git: git.as_ref(), running, holds, lock: lock.as_deref().filter(|_| held), merged: merged.is_some() };
        cleanup(&leaving).filter(|c| !c.ok).map(|c| c.why)
    };
    // What's under way keeps it from Delete too: a rebase's autostash, say, is kept only in the
    // worktree's own git folder, which goes with it.
    let refused = delete_refused(&Leaving { origin, chats: lane.starts_chats, reusable, git: None, running, holds: listed_inside.as_deref(), lock: lock.as_deref().filter(|_| held), merged: false })
        .or_else(|| checked.as_ref().ok().and_then(|f| f.under_way).map(|what| format!("a {what} is under way in it; finish it or abort it first")));
    // A repository nothing lists is looked for last, as it can take a while (`repo_inside`): only
    // in a worktree that would otherwise go.
    let kept = match &checked {
        Err(e) => Some(format!("git couldn't check it ({e})")),
        Ok(Facts { under_way: Some(what), .. }) => Some(format!("a {what} is under way in it")),
        Ok(_) => rule(listed_inside.as_deref()).or_else(|| saved_from_connectors(&path)).or_else(|| match repo_inside(&path) {
            Ok(None) => None,
            Ok(Some(p)) => rule(Some(&inner(p))),
            Err(why) => Some(why),
        }),
    };
    let unlock = lock.is_some() && !held;
    let ends_first = claude.map(|(pid, _)| pid).or_else(|| ending_pid.filter(|_| crate::worktree::is_tracked(&lane.path))).filter(|pid| Some(*pid) == ending_pid);
    let (hooks, skipped) = teardown(cfg, &main, &path);
    let mut after: Vec<AccountCommand> = Vec::new();
    for account in &cfg.accounts {
        let Some(jobs) = harness::of(account).and_then(|h| h.background()) else { continue };
        for command in jobs.forget_worktree(&Ctx::of(account), &path) {
            if !after.contains(&command) {
                after.push(command);
            }
        }
    }
    let lost = checked.as_ref().ok().and_then(|f| lost_in(&path, f, merged.is_some(), branch.as_deref()).ok());
    let head = checked.map(|f| f.head).unwrap_or_default();
    let used = last_used(lane, archived, &path);
    Ok(Plan { name: lane.callsign.clone(), path, main, branch, head, lock, base, can_reuse, kept, unlock, ending: ends_first, hooks, skipped, branch_goes, merged, after, refused, lost, used })
}

/// `plan` for Delete worktree, which also looks for another repository inside it however much is
/// uncommitted there (`repo_inside`): its own history would go with it, and only its git has
/// that. Clean up's check looks only in a worktree that would otherwise go, as it can take a while.
pub fn plan_delete(board: &Board, archived: &crate::archived::ArchivedIndex, cfg: &Config, lane_id: &str) -> Result<Plan, String> {
    let mut plan = plan(board, archived, cfg, lane_id, None)?;
    if plan.refused.is_none() && plan.lost.is_some() {
        plan.refused = match repo_inside(&plan.path) {
            Ok(None) => None,
            Ok(Some(inner)) => Some(format!("another repository is inside it ({}), with history of its own", inner.strip_prefix(&plan.path).unwrap_or(&inner).display())),
            Err(why) => Some(why),
        };
    }
    Ok(plan)
}

/// When the worktree at `path` was last used, as far as this machine knows: the board's last
/// activity in it, which leaves out its archived sessions, theirs, and when its folder was made,
/// as one made today from an old commit has nothing newer.
fn last_used(lane: &Lane, archived: &crate::archived::ArchivedIndex, path: &Path) -> i64 {
    let real = dunce::canonicalize(path).ok();
    let archived = archived.iter().filter(|(l, s)| l.id == lane.id || path_in_worktree(&s.cwd, path, real.as_deref())).map(|(_, s)| s.last_activity);
    let made = std::fs::metadata(path).and_then(|m| m.created()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis() as i64);
    archived.chain(made).fold(lane.last_activity, i64::max)
}

/// What only the worktree at `path` has: its uncommitted and untracked files, each file in a new
/// folder by itself, and tracked files git is told not to look at that changed (`Facts::hidden`);
/// and its commits on no remote (none at a merged PR's last commit, which GitHub keeps). The first
/// few of each are named. Its stamp stands for all of it as it is now, every file by its size and
/// when it last changed, its HEAD and its branch, and must still hold when it's deleted.
fn lost_in(path: &Path, f: &Facts, merged: bool, branch: Option<&str>) -> Result<Lost, String> {
    use sha2::Digest;
    let dir = path.to_string_lossy();
    let run = |args: &[&str]| procs::run("git", &[&["-C", dir.as_ref()], args].concat(), None, CHECK_WAIT).map_err(|e| last_line(&e.to_string()).to_string());
    let commit_count = if merged { 0 } else { f.unpushed };
    let status = run(&["status", "--porcelain=v1", "-z", "--untracked-files=all", "--ignore-submodules=none"])?;
    let changed: Vec<(String, String)> = changed_files(&status).into_iter().chain(f.hidden.iter().map(|h| ("h ".to_string(), h.clone()))).collect();
    let most = format!("--max-count={MOST_NAMED}");
    let commits = match commit_count {
        0 => Vec::new(),
        _ => run(&["log", "--format=%s", &most, "HEAD", "--not", "--remotes"])?.lines().map(String::from).collect(),
    };
    let mut stamp = sha2::Sha256::new();
    stamp.update(format!("{}\0{}\0{}\0", f.head, branch.unwrap_or(""), f.unpushed));
    for (code, file) in &changed {
        stamp.update(format!("{code}\0{file}\0{}\0", version(&path.join(file))));
    }
    let stamp = stamp.finalize().iter().map(|b| format!("{b:02x}")).collect();
    let files = changed.iter().take(MOST_NAMED).map(|(_, f)| f.clone()).collect();
    Ok(Lost { files, file_count: changed.len() as u32, commits, commit_count, stamp })
}

/// A file as it is now, for telling whether it changed: its size and when it last changed, as git
/// itself tells; "gone" when it isn't there.
fn version(file: &Path) -> String {
    let Ok(m) = std::fs::symlink_metadata(file) else { return "gone".into() };
    let at = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos());
    format!("{} {at}", m.len())
}

/// Each path `git status --porcelain=v1 -z` lists, once, with its two-letter code: a rename's or
/// a copy's entry is followed by the path it came from, which is skipped.
fn changed_files(status: &str) -> Vec<(String, String)> {
    let mut files = Vec::new();
    let mut entries = status.split('\0').filter(|e| !e.is_empty());
    while let Some(entry) = entries.next() {
        let (Some(code), Some(file)) = (entry.get(..2), entry.get(3..)) else { continue };
        if code.contains(['R', 'C']) {
            entries.next();
        }
        files.push((code.to_string(), file.to_string()));
    }
    files
}

/// What git says of a worktree, read for removing it. A command that fails or runs out is an
/// error, never a clean worktree; untracked files count whatever `status.showUntrackedFiles`
/// says, and so do submodules' changes and tracked files git is told not to look at
/// (`hidden_changes`). Commits on no remote count unless their change is in the default branch
/// already, as a squash merge leaves them (`git::unpushed_by`), and an operation under way holds
/// it however clean it is (`git::under_way`).
#[derive(Debug, Clone, PartialEq)]
struct Facts {
    dirty: u32,
    /// Tracked files git is told not to look at whose contents changed (`hidden_changes`), which
    /// `dirty` counts.
    hidden: Vec<String>,
    unpushed: u32,
    under_way: Option<&'static str>,
    head: String,
    locked: Option<String>,
}

impl Facts {
    /// As the board's rule reads them.
    fn git(&self) -> crate::model::GitInfo {
        crate::model::GitInfo { dirty: self.dirty, unpushed: Some(self.unpushed), locked: self.locked.clone(), ..Default::default() }
    }
}

fn facts(path: &Path, base: Option<&str>) -> Result<Facts, String> {
    let dir = path.to_string_lossy();
    let run = |args: &[&str]| procs::run("git", &[&["-C", dir.as_ref()], args].concat(), None, CHECK_WAIT).map_err(|e| last_line(&e.to_string()).to_string());
    // Each untracked file by itself, as Delete names them: a new folder of twenty drafts is twenty.
    let status = run(&["status", "--porcelain=v2", "--untracked-files=all", "--ignore-submodules=none"])?;
    let head = run(&["rev-parse", "--verify", "HEAD"])?.trim().to_string();
    let unpushed = crate::git::unpushed_by(&run, base)?;
    let hidden = hidden_changes(path)?;
    let dirty = crate::git::parse_status(&status).dirty + hidden.len() as u32;
    Ok(Facts { dirty, hidden, unpushed, under_way: crate::git::under_way(path), head, locked: crate::git::locked(path) })
}

/// Tracked files git is told not to look at (`update-index --assume-unchanged`, and
/// `--skip-worktree` ones that are there anyway) whose contents aren't what the index has, by
/// name: status doesn't count them, and git's own removal wouldn't see them either. Read from `ls-files -v`,
/// whose tag is a lower-case letter for the first and `S` for the second, and compared by hash: a
/// file through the repo's filters as `add` would, and its mode (executable or not, a file where
/// the index has a link), a link by where it points. One that's neither, or can't be read, counts
/// as changed; one that isn't there (a sparse checkout's) has nothing to lose.
fn hidden_changes(path: &Path) -> Result<Vec<String>, String> {
    let dir = path.to_string_lossy();
    let fail = |e: anyhow::Error| last_line(&e.to_string()).to_string();
    let git = |args: &[&str]| procs::run("git", &[&["-C", dir.as_ref()], args].concat(), None, CHECK_WAIT).map_err(fail);
    let listed = git(&["ls-files", "-v", "-z"])?;
    let flagged: Vec<&str> = listed
        .split('\0')
        .filter_map(|entry| entry.split_once(' '))
        .filter(|(tag, _)| tag.chars().next().is_some_and(|t| t.is_ascii_lowercase() || t == 'S'))
        .map(|(_, file)| file)
        .collect();
    if flagged.is_empty() {
        return Ok(Vec::new());
    }
    let indexed = git(&[&["ls-files", "-s", "-z", "--"][..], &flagged].concat())?;
    // Each one's mode and hash in the index.
    let staged = |file: &str| indexed.split('\0').find_map(|entry| entry.split_once('\t').filter(|(_, f)| *f == file).map(|(meta, _)| meta.split_whitespace().take(2).collect::<Vec<_>>()));
    let (mut files, mut changed) = (Vec::new(), Vec::new());
    for file in flagged {
        match std::fs::symlink_metadata(path.join(file)) {
            Ok(m) if m.is_file() => {
                // Executable as git has it: by its owner's bit alone.
                let mode = if crate::os::files::mode_of(&m) & 0o100 != 0 { "100755" } else { "100644" };
                match staged(file) {
                    Some(s) if s.first() == Some(&mode) => files.push(file),
                    _ => changed.push(file.to_string()),
                }
            }
            Ok(m) if m.file_type().is_symlink() => {
                let to = std::fs::read_link(path.join(file)).map(|t| t.to_string_lossy().into_owned());
                let hash = to.ok().and_then(|to| procs::run_stdin("git", &["-C", dir.as_ref(), "hash-object", "--stdin"], &to, CHECK_WAIT).ok());
                let same = staged(file).is_some_and(|s| s.first() == Some(&"120000") && hash.as_deref().map(str::trim) == s.get(1).copied());
                if !same {
                    changed.push(file.to_string());
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            _ => changed.push(file.to_string()),
        }
    }
    if files.is_empty() {
        return Ok(changed);
    }
    // One process hashes the files, a line each in order.
    let names: String = files.iter().map(|f| format!("{f}\n")).collect();
    let hashed = procs::run_stdin("git", &["-C", dir.as_ref(), "hash-object", "--stdin-paths"], &names, CHECK_WAIT).map_err(fail)?;
    let mut now = hashed.lines();
    for file in files {
        let hash = now.next().map(str::trim);
        if staged(file).and_then(|s| s.get(1).copied()).is_none_or(|s| Some(s) != hash) {
            changed.push(file.to_string());
        }
    }
    Ok(changed)
}

/// Another repository or worktree inside `path`, found by its `.git`, which its own git doesn't
/// see: git passes over every path named `.git`. One can hide in a folder of tracked files (`git
/// init` where they are, its history its own), each of which, and every folder above one, is
/// looked at for a `.git` (`ls-files`); or in an ignored folder, each of which an ignore pattern
/// matches is looked through whole, links not followed: `--ignored=matching` lists one even when
/// all it holds is a worktree whose repository is gone, which the default listing takes for empty
/// and leaves out (git 2.50, 2026-10-12); or in an untracked folder, which status lists as one
/// entry however much is in it, a repository whose own commits are there among them, so each is
/// looked through the same way: Clean up keeps one anyway, as status counts it, but Delete would
/// take it. Err when git can't say, a folder can't be read, or there are too many files in them to
/// look through (`MOST_LOOKED_AT`).
fn repo_inside(path: &Path) -> Result<Option<PathBuf>, String> {
    let dir = path.to_string_lossy();
    let tracked = procs::run("git", &["-C", dir.as_ref(), "ls-files", "-z"], None, CHECK_WAIT).map_err(|e| format!("git couldn't list what it tracks ({})", last_line(&e.to_string())))?;
    let mut folders: std::collections::BTreeSet<&Path> = std::collections::BTreeSet::new();
    for file in tracked.split('\0').filter(|f| !f.is_empty()) {
        // The entry itself too: a submodule is listed as its folder, not its files.
        folders.extend(Path::new(file).ancestors().filter(|a| !a.as_os_str().is_empty()));
    }
    if let Some(folder) = folders.into_iter().map(|f| path.join(f)).find(|f| std::fs::symlink_metadata(f.join(".git")).is_ok()) {
        return Ok(Some(folder));
    }
    let status = procs::run("git", &["-C", dir.as_ref(), "status", "--porcelain=v2", "-z", "--ignored=matching", "--untracked-files=normal"], None, CHECK_WAIT)
        .map_err(|e| format!("git couldn't say what it ignores ({})", last_line(&e.to_string())))?;
    let folders: Vec<PathBuf> = status
        .split('\0')
        .filter_map(|entry| entry.strip_prefix("! ").or_else(|| entry.strip_prefix("? ")))
        .map(|p| path.join(p.trim_end_matches('/')))
        .filter(|p| std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir()))
        .collect();
    find_repo(path, folders, &mut |_| true)
}

/// The first repository in `folders`, all inside `path`, that `is_it` says yes to: a folder with a
/// `.git`, a worktree's file as well as a repository's own folder. Each is looked through whole, but
/// for links and what's in a `.git`. Err when a folder can't be read, or there are too many files
/// to look through (`MOST_LOOKED_AT`).
pub(crate) fn find_repo(path: &Path, mut folders: Vec<PathBuf>, is_it: &mut dyn FnMut(&Path) -> bool) -> Result<Option<PathBuf>, String> {
    let mut looked = 0;
    while let Some(folder) = folders.pop() {
        let entries = std::fs::read_dir(&folder).map_err(|e| format!("couldn't look in {}: {e}", folder.strip_prefix(path).unwrap_or(&folder).display()))?;
        for e in entries.flatten() {
            looked += 1;
            if looked > MOST_LOOKED_AT {
                return Err("too many ignored or untracked files in it to look through for another repository".into());
            }
            if e.file_name() == ".git" {
                if is_it(&folder) {
                    return Ok(Some(folder));
                }
                continue;
            }
            if e.file_type().is_ok_and(|k| k.is_dir()) {
                folders.push(e.path());
            }
        }
    }
    Ok(None)
}

/// The folder Claude Code saves files from claude.ai connectors in, at the top of a session's
/// folder, with a `.gitignore` of its own that has git ignore what it holds (2.1.329's code).
/// Removing the worktree deletes them, and nothing else here sees them: git counts them neither
/// as changes nor as untracked files, and among ignored files only another repository keeps a
/// worktree (`repo_inside`). Claude Code's exit asks about them, but Mark as done answers that
/// Keep and leaves the deciding to this check.
const CONNECTOR_DOWNLOADS: &str = "connector-downloads";

/// Why the worktree at `path` stays for files saved from connectors, if it does: anything in its
/// `CONNECTOR_DOWNLOADS` folder but that folder's own `.gitignore`, named as Claude Code matches
/// it (in any case, as a case-sensitive volume can have `Connector-Downloads`, and with trailing
/// dots or spaces), or a folder that can't be read whole.
fn saved_from_connectors(path: &Path) -> Option<String> {
    let unread = |e: std::io::Error| Some(format!("its {CONNECTOR_DOWNLOADS} folder couldn't be read ({e})"));
    let top = match std::fs::read_dir(path) {
        Ok(top) => top,
        Err(e) => return unread(e),
    };
    let mut saved = 0;
    for entry in top {
        let entry = match entry {
            Ok(entry) => entry,
            Err(e) => return unread(e),
        };
        // Claude Code takes a name with trailing dots or spaces for the folder too, as Windows does.
        let name = entry.file_name();
        if !name.to_string_lossy().trim_end_matches(['.', ' ']).eq_ignore_ascii_case(CONNECTOR_DOWNLOADS) {
            continue;
        }
        match entry.file_type() {
            Ok(kind) if kind.is_dir() => {}
            Ok(_) => continue,
            Err(e) => return unread(e),
        }
        let inside = match std::fs::read_dir(entry.path()) {
            Ok(inside) => inside,
            Err(e) => return unread(e),
        };
        for file in inside {
            match file {
                Ok(file) if file.file_name() == ".gitignore" => {}
                Ok(_) => saved += 1,
                Err(e) => return unread(e),
            }
        }
    }
    match saved {
        0 => None,
        1 => Some(format!("it holds a file saved from connectors ({CONNECTOR_DOWNLOADS})")),
        n => Some(format!("it holds {n} files saved from connectors ({CONNECTOR_DOWNLOADS})")),
    }
}

/// Whether `candidate` (a session's `cwd` or `own_worktree`) sits inside `worktree`, matching
/// either raw paths or canonical paths across symlinks.
pub(crate) fn path_in_worktree(candidate: &str, worktree: &Path, worktree_real: Option<&Path>) -> bool {
    if candidate.is_empty() {
        return false;
    }
    let p = Path::new(candidate);
    if p == worktree || p.starts_with(worktree) {
        return true;
    }
    worktree_real.is_some_and(|real| dunce::canonicalize(p).is_ok_and(|c| c == real || c.starts_with(real)))
}

/// How many sessions run in the worktree `lane_id` (`path`) across live `board` lanes, extracted
/// `archived` sessions, and live zero-turn sessions kept off the board, excluding `except`. Also
/// counts live sessions listed in another lane whose `cwd` or `own_worktree` sits inside `path`
/// (e.g. a multi-repo session whose board lane moved to another repo while its process still runs
/// in this worktree).
fn running_in(board: &Board, archived: &crate::archived::ArchivedIndex, lane_id: &str, path: &Path, except: Option<&str>) -> usize {
    let real = dunce::canonicalize(path).ok();
    let holds = |l: &Lane, s: &Session| {
        l.device.is_none()
            && s.visitor.is_none()
            && s.live
            && except != Some(s.key.as_str())
            && (l.id == lane_id
                || path_in_worktree(&s.cwd, path, real.as_deref())
                || s.own_worktree.as_deref().is_some_and(|w| path_in_worktree(w, path, real.as_deref())))
    };
    let mut live_keys: std::collections::HashSet<&str> = board
        .lanes
        .iter()
        .flat_map(|l| l.sessions.iter().filter(move |s| holds(l, s)).map(|s| s.key.as_str()))
        .collect();
    for (l, s) in archived.iter() {
        if holds(l, s) {
            live_keys.insert(s.key.as_str());
        }
    }
    live_keys.len() + archived.unlisted_running_in(lane_id)
}

/// Reads the worktree again just before it goes: what the plan saw must still hold, the same
/// HEAD and lock, nothing uncommitted or unpushed, not reusable, and no session running in it
/// (`running`, counted on the board as it is now), or it stays. Waiting for a session's process to
/// end gives time for work to come in, and only then are its ignored folders looked through
/// again: the plan has just done it otherwise. A lock the plan was to take off may have gone by
/// itself (a session's own, as its process ends): whether it's still there to take off.
fn verify(plan: &Plan, running: usize, marked_reusable: bool) -> Result<bool, String> {
    let now = facts(&plan.path, plan.base.as_deref()).map_err(|e| format!("{} stays: git couldn't check it again ({e}).", plan.name))?;
    let stays = |why: &str| Err(format!("{} stays: {why}.", plan.name));
    if running > 0 {
        return stays("a session is running in it now");
    }
    if now.head != plan.head {
        return stays("its HEAD moved since it was checked");
    }
    let went = plan.unlock && now.locked.is_none();
    if now.locked != plan.lock && !went {
        return stays("its lock changed since it was checked");
    }
    if now.dirty > 0 {
        return stays("it has uncommitted files now");
    }
    // Its HEAD hasn't moved, so it's still the merged PR's last commit the plan found.
    if now.unpushed > 0 && plan.merged.is_none() {
        return stays("it has commits on no remote now");
    }
    if let Some(what) = now.under_way {
        return stays(&format!("a {what} is under way in it now"));
    }
    if let Some(why) = saved_from_connectors(&plan.path) {
        return stays(&why);
    }
    match plan.ending.map(|_| repo_inside(&plan.path)) {
        None | Some(Ok(None)) => {}
        Some(Ok(Some(inner))) => return stays(&format!("another repository is inside it now ({})", inner.strip_prefix(&plan.path).unwrap_or(&inner).display())),
        Some(Err(why)) => return stays(&why),
    }
    if plan.can_reuse && marked_reusable {
        return stays("it's reusable now");
    }
    Ok(plan.unlock && !went)
}

/// Whether the process `pid` runs, and is the one that started at `start` (`ps -o lstart` in
/// UTC, as Claude Code writes it in its lock) when that's given: a number goes to another process
/// once its own has ended.
fn runs(pid: u32, start: Option<&str>) -> bool {
    if !procs::pid_alive(pid) {
        return false;
    }
    let (Some(start), Some(at)) = (start.and_then(lstart_ms), procs::proc_start_ms(pid)) else { return true };
    (at - start).abs() < 2_000
}

/// `ps -o lstart`'s "Mon Oct 12 22:47:57 2026", read as UTC, in ms.
fn lstart_ms(text: &str) -> Option<i64> {
    let parts: Vec<&str> = text.split_whitespace().collect();
    let [_, month, day, time, year] = parts.as_slice() else { return None };
    let month = MONTHS.iter().position(|m| m == month)? as i64 + 1;
    let hms: Vec<i64> = time.split(':').map(|n| n.parse().ok()).collect::<Option<_>>()?;
    let [h, m, s] = hms.as_slice() else { return None };
    let days = crate::util::days_from_civil(year.parse().ok()?, month, day.parse().ok()?);
    Some((((days * 24 + h) * 60 + m) * 60 + s) * 1000)
}

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// The repo's teardown, from the first account whose harness would run it, and why it won't run
/// when one is declared that none would.
fn teardown(cfg: &Config, main: &Path, path: &Path) -> (Vec<Hook>, Option<String>) {
    let mut skipped = None;
    for account in &cfg.accounts {
        let Some(adapter) = harness::of(account) else { continue };
        match adapter.teardown(&Ctx::of(account), main, path) {
            Ok(hooks) if !hooks.is_empty() => return (hooks, None),
            Ok(_) => {}
            Err(why) => skipped = skipped.or(Some(why)),
        }
    }
    (Vec::new(), skipped)
}

/// A worktree that went.
#[derive(Debug, Clone, PartialEq)]
pub struct Gone {
    /// What was done, in a sentence or two.
    pub said: String,
    /// Something didn't go as asked though the folder went: the rest of the repo's teardown, a
    /// job's record. `said` says what.
    pub partly: bool,
}

/// What a removal came to: the plan it went by, and the worktree gone, or why it stays or what
/// failed.
pub struct Removed {
    pub plan: Plan,
    pub result: Result<Gone, String>,
}

/// Removes the worktree `lane_id` when nothing in it would be lost, one removal at a time: it's
/// planned once the removals ahead of it are done, on the board as it is then (`board`, read each
/// time it's asked), and checked again just before it goes (`plan`, `carry_out`). `ending` is as
/// `plan` has it. Err when it isn't a worktree here.
pub fn remove(
    snapshot: &dyn Fn() -> (std::sync::Arc<Board>, std::sync::Arc<crate::archived::ArchivedIndex>),
    cfg: &Config,
    lane_id: &str,
    ending: Option<&Session>,
) -> Result<Removed, String> {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let (board, archived) = snapshot();
    let plan = plan(&board, &archived, cfg, lane_id, ending)?;
    let except = ending.map(|s| s.key.as_str());
    let result = carry_out(
        &plan,
        &|| {
            let (board, archived) = snapshot();
            running_in(&board, &archived, lane_id, &plan.path, except)
        },
        &|| crate::reusable::load().ok().and_then(|s| s.get(lane_id)) == Some(true),
    );
    Ok(Removed { plan, result })
}

/// Removes the worktree as `plan` says, or says why it stays. `running` counts the sessions
/// running in it now, and `marked_reusable` says whether it was marked reusable since `plan`, for
/// the last check.
fn carry_out(plan: &Plan, running: &dyn Fn() -> usize, marked_reusable: &dyn Fn() -> bool) -> Result<Gone, String> {
    if let Some(why) = &plan.kept {
        return Err(format!("{} stays: {why}.", plan.name));
    }
    let main = plan.main.to_string_lossy().into_owned();
    let path = plan.path.to_string_lossy().into_owned();
    if let Some(pid) = plan.ending {
        let started = Instant::now();
        while procs::pid_alive(pid) && started.elapsed() < ENDING_WAIT {
            std::thread::sleep(Duration::from_millis(200));
        }
        if procs::pid_alive(pid) {
            return Err(format!("{} stays: its session's process hasn't ended.", plan.name));
        }
    }
    if verify(plan, running(), marked_reusable())? {
        procs::run("git", &["-C", &main, "worktree", "unlock", &path], None, COMMAND_WAIT).map_err(|e| format!("Couldn't take the lock its session left off {}: {}", plan.name, last_line(&e.to_string())))?;
    }
    let mut partly = false;
    let said = if plan.hooks.is_empty() {
        procs::run("git", &["-C", &main, "worktree", "remove", &path], None, GIT_WAIT).map_err(|e| format!("Git didn't remove {}: {}", plan.name, last_line(&e.to_string())))?;
        let branch = plan.branch.as_deref().filter(|_| plan.branch_goes);
        // `-d` keeps a branch whose work is merged nowhere: then only the folder goes.
        match branch.map(|b| procs::run("git", &["-C", &main, "branch", "-d", b], None, COMMAND_WAIT)) {
            Some(Ok(_)) => format!("Removed the worktree {} and its branch, {}.", plan.name, branch.unwrap_or_default()),
            Some(Err(_)) => match &plan.merged {
                Some(pr) => format!("Removed the worktree {}, at the last commit of {pr}, which merged; its branch, {}, stays: git can't tell its work merged.", plan.name, branch.unwrap_or_default()),
                None => format!("Removed the worktree {}; its branch, {}, stays: its work isn't merged.", plan.name, branch.unwrap_or_default()),
            },
            None => format!("Removed the worktree {}.", plan.name),
        }
    } else {
        let failed = run_hooks(plan);
        if plan.path.exists() {
            let why = failed.map(|w| format!(": {w}")).unwrap_or_default();
            return Err(format!("The repo's WorktreeRemove hook ran, but {} is still there{why}", plan.name));
        }
        // The folder can go and the rest of the teardown fail (a port, a route, a database).
        partly = failed.is_some();
        match failed {
            Some(why) => format!("Removed the worktree {} through the repo's WorktreeRemove hook, which failed, though: {why}.", plan.name),
            None => format!("Removed the worktree {} through the repo's WorktreeRemove hook.", plan.name),
        }
    };
    if plan.path.exists() {
        return Err(format!("{} is still there.", plan.name));
    }
    Ok(after_gone(plan, said, partly))
}

/// Runs the repo's teardown, each hook in turn whatever the one before did: why the first that
/// failed did, if one did.
fn run_hooks(plan: &Plan) -> Option<String> {
    let mut failed = None;
    for h in &plan.hooks {
        match procs::sh().and_then(|sh| procs::run_in(&sh, &["-c", &h.command], &h.cwd, &h.env, &h.input, h.timeout)) {
            Ok(o) if o.ok => {}
            Ok(o) => failed = failed.or(Some(last_line(&o.err).to_string())),
            Err(e) => failed = failed.or(Some(last_line(&e.to_string()).to_string())),
        }
    }
    failed
}

/// What's left once the worktree's folder has gone: Codealong's own record of it, and what a
/// background job that held it keeps (the harness's commands), each said after `said`.
fn after_gone(plan: &Plan, mut said: String, mut partly: bool) -> Gone {
    crate::worktree::forget(&plan.path);
    let mut kept_jobs = Vec::new();
    for command in &plan.after {
        if let Err(e) = command.run(COMMAND_WAIT) {
            kept_jobs.push(format!("`{}` failed: {e}", command.command));
        }
    }
    match (plan.after.len(), kept_jobs.is_empty()) {
        (0, _) => {}
        (1, true) => said.push_str(" Its background job's record went with it; its conversation stays."),
        (_, true) => said.push_str(" The records of the background jobs that held it went with it; their conversations stay."),
        (_, false) => {
            partly = true;
            said.push_str(&format!(" {}", kept_jobs.join("; ")));
        }
    }
    Gone { said, partly }
}

/// Deletes the worktree `lane_id` with what only it has (Delete worktree): `seen` is the stamp
/// of what you were shown it would lose (`Lost::stamp`), and one that changed since stays. One
/// removal at a time, planned once the ones ahead of it are done, as `remove` is.
pub fn discard(
    snapshot: &dyn Fn() -> (std::sync::Arc<Board>, std::sync::Arc<crate::archived::ArchivedIndex>),
    cfg: &Config,
    lane_id: &str,
    seen: &str,
) -> Result<Removed, String> {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let (board, archived) = snapshot();
    let plan = plan_delete(&board, &archived, cfg, lane_id)?;
    let result = throw_out(
        &plan,
        seen,
        &|| {
            let (board, archived) = snapshot();
            running_in(&board, &archived, lane_id, &plan.path, None)
        },
        &|| crate::reusable::load().ok().and_then(|s| s.get(lane_id)) == Some(true),
    );
    Ok(Removed { plan, result })
}

/// Deletes the worktree as `plan` says, forced, with its branch: the repo's teardown first where
/// it has one (it may hold ports, routes, databases), then git for whatever is left. `running`
/// and `marked_reusable` are as `carry_out` has them.
fn throw_out(plan: &Plan, seen: &str, running: &dyn Fn() -> usize, marked_reusable: &dyn Fn() -> bool) -> Result<Gone, String> {
    let stays = |why: &str| Err(format!("{} wasn't deleted: {why}.", plan.name));
    if let Some(why) = &plan.refused {
        return stays(why);
    }
    let Some(lost) = &plan.lost else { return stays("git couldn't read what's in it") };
    if lost.stamp != seen {
        return stays("it changed since you looked; look at it again");
    }
    if running() > 0 {
        return stays("a session is running in it now");
    }
    if plan.can_reuse && marked_reusable() {
        return stays("it's reusable now");
    }
    let main = plan.main.to_string_lossy().into_owned();
    let path = plan.path.to_string_lossy().into_owned();
    let git = |args: &[&str], wait| procs::run("git", &[&["-C", main.as_str()], args].concat(), None, wait).map_err(|e| last_line(&e.to_string()).to_string());
    if plan.unlock {
        git(&["worktree", "unlock", &path], COMMAND_WAIT).map_err(|e| format!("Couldn't take the lock its session left off {}: {e}", plan.name))?;
    }
    let failed = run_hooks(plan);
    // A repo's hook may leave a folder with changes in it: git takes what's left.
    if plan.path.exists() {
        git(&["worktree", "remove", "--force", &path], GIT_WAIT).map_err(|e| format!("Git didn't delete {}: {e}", plan.name))?;
    }
    if plan.path.exists() {
        return Err(format!("{} is still there.", plan.name));
    }
    let mut partly = failed.is_some();
    let what = match (lost.file_count, lost.commit_count) {
        (0, 0) => String::new(),
        (f, 0) => format!(", with {}", count(f, "uncommitted file", "uncommitted files")),
        (0, c) => format!(", with {}", count(c, "commit on no remote", "commits on no remote")),
        (f, c) => format!(", with {} and {}", count(f, "uncommitted file", "uncommitted files"), count(c, "commit on no remote", "commits on no remote")),
    };
    let mut said = format!("Deleted the worktree {}{what}.", plan.name);
    if let Some(why) = failed {
        said.push_str(&format!(" The repo's WorktreeRemove hook failed, though: {why}."));
    }
    // The repo's hook may have taken its branch already.
    let branch = plan.branch.as_deref().filter(|b| plan.branch_goes && git(&["rev-parse", "--verify", "--quiet", &format!("refs/heads/{b}")], COMMAND_WAIT).is_ok());
    match branch.map(|b| (b, git(&["branch", "-D", b], COMMAND_WAIT))) {
        Some((b, Ok(_))) => said.push_str(&format!(" Its branch, {b}, went too.")),
        Some((b, Err(e))) => {
            partly = true;
            said.push_str(&format!(" Its branch, {b}, stays: {e}."));
        }
        None => {}
    }
    Ok(after_gone(plan, said, partly))
}

/// "1 uncommitted file", "3 uncommitted files"; "2 commits on no remote".
pub(crate) fn count(n: u32, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// The worktree its harness made for `s` (`Session::own_worktree`), once Mark as done has ended
/// `s` and its harness left the worktree (a background job stopped, or an exit answered Keep):
/// removed when nothing in it would be lost, a job's record with it (`claude rm`), else kept.
/// None when it holds none on the board; Ok when it went, or Err with why it stays. `board`
/// reads the board as it is, as `remove` does.
pub fn after_end(
    snapshot: &dyn Fn() -> (std::sync::Arc<Board>, std::sync::Arc<crate::archived::ArchivedIndex>),
    cfg: &Config,
    s: &Session,
) -> Option<Result<Gone, String>> {
    let (current, _) = snapshot();
    let lane = own_lane(&current.lanes, s)?;
    let name = lane.callsign.clone();
    Some(match remove(snapshot, cfg, &lane.id, Some(s)) {
        Ok(Removed { plan: Plan { kept: Some(why), .. }, .. }) => Err(format!("Its worktree, {name}, stays: {why}.")),
        Ok(Removed { result, .. }) => result,
        Err(e) => Err(e),
    })
}

/// The lane of the worktree its harness made for `s` on this device, found by its path, links
/// and all: `s` may be listed where it worked last.
pub(crate) fn own_lane<'a>(lanes: &'a [Lane], s: &Session) -> Option<&'a Lane> {
    let own = Path::new(s.own_worktree.as_deref()?);
    let real = dunce::canonicalize(own).ok();
    lanes.iter().find(|l| l.device.is_none() && (Path::new(&l.path) == own || real.as_deref().is_some_and(|r| dunce::canonicalize(&l.path).is_ok_and(|p| p == r))))
}

/// What a command said last, which is why it failed.
pub(crate) fn last_line(text: &str) -> &str {
    text.lines().map(str::trim).filter(|l| !l.is_empty()).last().unwrap_or("it failed")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan_with(hooks: Vec<Hook>) -> Plan {
        Plan {
            path: PathBuf::from("/r/app/.claude/worktrees/brave-otter"),
            name: "brave-otter".into(),
            main: PathBuf::from("/r/app"),
            branch: Some("worktree-brave-otter".into()),
            head: "0ef4ed2".into(),
            lock: None,
            base: Some("origin/main".into()),
            can_reuse: true,
            kept: None,
            unlock: false,
            ending: None,
            hooks,
            skipped: None,
            branch_goes: true,
            merged: None,
            after: vec![AccountCommand { command: "claude rm 1df9ebbd".into(), env: vec![], unset: vec![] }],
            refused: None,
            lost: None,
            used: 0,
        }
    }

    #[test]
    fn says_what_would_run() {
        let plan = plan_with(vec![]);
        assert_eq!(
            plan.steps(),
            [
                "git -C /r/app worktree remove /r/app/.claude/worktrees/brave-otter",
                "git -C /r/app branch -d worktree-brave-otter",
                "claude rm 1df9ebbd",
            ]
        );
        // A branch another worktree has stays; a lock left behind comes off first.
        let shared = Plan { branch_goes: false, unlock: true, after: vec![], ..plan.clone() };
        assert_eq!(shared.steps(), ["git -C /r/app worktree unlock /r/app/.claude/worktrees/brave-otter", "git -C /r/app worktree remove /r/app/.claude/worktrees/brave-otter"]);
        // The repo's teardown in git's place, the branch its own business.
        let hook = Hook { command: "\"$CLAUDE_PROJECT_DIR\"/scripts/remove.sh".into(), cwd: "/r/app".into(), env: vec![], input: "{}".into(), timeout: Duration::from_secs(60) };
        assert_eq!(plan_with(vec![hook]).steps(), ["(in /r/app) \"$CLAUDE_PROJECT_DIR\"/scripts/remove.sh", "claude rm 1df9ebbd"]);
    }

    #[test]
    fn says_what_delete_would_run() {
        let plan = Plan { unlock: true, ..plan_with(vec![]) };
        assert_eq!(
            plan.discard_steps(),
            [
                "git -C /r/app worktree unlock /r/app/.claude/worktrees/brave-otter",
                "git -C /r/app worktree remove --force /r/app/.claude/worktrees/brave-otter",
                "git -C /r/app branch -D worktree-brave-otter",
                "claude rm 1df9ebbd",
            ]
        );
        // The repo's teardown first, then git for what it leaves; a branch another worktree has stays.
        let hook = Hook { command: "scripts/remove.sh".into(), cwd: "/r/app".into(), env: vec![], input: "{}".into(), timeout: Duration::from_secs(60) };
        let hooked = Plan { branch_goes: false, after: vec![], ..plan_with(vec![hook]) };
        assert_eq!(hooked.discard_steps(), ["(in /r/app) scripts/remove.sh", "git -C /r/app worktree remove --force /r/app/.claude/worktrees/brave-otter"]);
    }

    #[test]
    fn names_each_changed_file_once() {
        let status = " M src/app.ts\0?? notes.txt\0R  new.ts\0old.ts\0A  added.ts\0";
        let named: Vec<String> = changed_files(status).into_iter().map(|(_, f)| f).collect();
        assert_eq!(named, ["src/app.ts", "notes.txt", "new.ts", "added.ts"]);
        assert_eq!(changed_files("R  new.ts\0old.ts\0")[0].0, "R ");
    }

    #[test]
    fn files_saved_from_connectors_keep_it_however_the_folder_is_named() {
        let dir = std::env::temp_dir().join(format!("codealong-cleanup-connectors-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(saved_from_connectors(&dir), None, "no folder");
        // A file whose name only starts like it isn't the folder.
        std::fs::write(dir.join("connector-downloads.txt"), "").unwrap();
        for name in ["connector-downloads", "Connector-Downloads", "connector-downloads.", "connector-downloads "] {
            let folder = dir.join(name);
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join(".gitignore"), "*\n").unwrap();
            assert_eq!(saved_from_connectors(&dir), None, "{name:?}: its .gitignore alone");
            std::fs::write(folder.join("download-1a2b3c4d.pdf"), "").unwrap();
            assert_eq!(saved_from_connectors(&dir).as_deref(), Some("it holds a file saved from connectors (connector-downloads)"), "{name:?}");
            std::fs::remove_dir_all(&folder).unwrap();
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn nothing_runs_for_one_that_stays() {
        let kept = Plan { kept: Some("3 uncommitted files".into()), ..plan_with(vec![]) };
        procs::stand_in::set(Some(Box::new(|program, args, _, _| panic!("ran {program} {args:?}"))));
        assert_eq!(carry_out(&kept, &|| 0, &|| false), Err("brave-otter stays: 3 uncommitted files.".into()));
        procs::stand_in::set(None);
    }

    #[test]
    fn reads_the_start_claude_code_writes_in_its_lock() {
        assert_eq!(lstart_ms("Mon Oct 12 22:47:57 2026"), Some(1_791_845_277_000));
        assert_eq!(lstart_ms("Tue Oct  6 01:02:03 2026"), Some(1_791_248_523_000));
        assert_eq!(lstart_ms("soon"), None);
        assert_eq!(lstart_ms("Mon Okt 12 22:47:57 2026"), None);
        // This process, as Claude Code would write it: alive and itself.
        let me = std::process::id();
        let at = procs::proc_start_ms(me).unwrap() / 1000;
        let (y, mo, d) = crate::util::civil_from_days(at.div_euclid(86_400));
        let secs = at.rem_euclid(86_400);
        let written = format!("Mon {} {d:>2} {:02}:{:02}:{:02} {y}", MONTHS[mo as usize - 1], secs / 3600, secs / 60 % 60, secs % 60);
        assert!(runs(me, Some(&written)), "{written}");
        assert!(!runs(me, Some("Mon Oct 12 22:47:57 2001")));
        assert!(runs(me, None));
    }

    /// A real repo in a scratch folder: a worktree with nothing in it goes with its branch, one
    /// with work stays, and a repo's hook runs in git's place. `cargo test cleanup::tests::removes`.
    #[test]
    fn removes_a_real_worktree_only_when_nothing_would_be_lost() {
        let dir = std::env::temp_dir().join(format!("codealong-cleanup-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dir = dunce::canonicalize(&dir).unwrap();
        let main = dir.join("app");
        let git = |args: &[&str]| procs::run("git", &[&["-C", main.to_str().unwrap()], args].concat(), None, Duration::from_secs(20)).unwrap();
        std::fs::create_dir_all(&main).unwrap();
        git(&["init", "-q", "-b", "main"]);
        std::fs::write(main.join(".gitignore"), ".claude/worktrees/\nnode_modules/\n").unwrap();
        git(&["add", ".gitignore"]);
        git(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "init"]);
        // Its remote has everything main has.
        let origin = dir.join("origin.git");
        procs::run("git", &["init", "-q", "--bare", origin.to_str().unwrap()], None, Duration::from_secs(20)).unwrap();
        git(&["remote", "add", "origin", origin.to_str().unwrap()]);
        git(&["push", "-q", "origin", "main"]);
        let wt = main.join(".claude/worktrees/brave-otter");
        git(&["worktree", "add", "-q", "-b", "worktree-brave-otter", wt.to_str().unwrap(), "main"]);
        std::fs::create_dir_all(wt.join("node_modules")).unwrap();
        std::fs::write(wt.join("node_modules/x.js"), "").unwrap();
        std::fs::write(wt.join("notes.txt"), "").unwrap();
        let lane = |git: crate::model::GitInfo| crate::model::Lane {
            callsign: "brave-otter".into(),
            origin: crate::model::Origin::ClaudeApp,
            branch: Some("worktree-brave-otter".into()),
            git: Some(git),
            ..crate::fixtures::lane(wt.to_str().unwrap(), vec![])
        };
        let mut board = Board::default();
        board.lanes = vec![lane(crate::git::status(&wt, Some("origin/main")))];
        let cfg = Config::default();
        // An untracked file holds it; ignored ones don't.
        let p = plan(&board, &crate::archived::ArchivedIndex::default(), &cfg, wt.to_str().unwrap(), None).unwrap();
        assert_eq!(p.kept.as_deref(), Some("1 uncommitted file"), "notes.txt");
        std::fs::remove_file(wt.join("notes.txt")).unwrap();
        // Files saved from connectors hold it, though git ignores them: the plan sees them, and
        // so does the look just before it goes.
        let downloads = wt.join(CONNECTOR_DOWNLOADS);
        std::fs::create_dir_all(&downloads).unwrap();
        std::fs::write(downloads.join(".gitignore"), "*\n").unwrap();
        let p = plan(&board, &crate::archived::ArchivedIndex::default(), &cfg, wt.to_str().unwrap(), None).unwrap();
        assert_eq!(p.kept, None, "its .gitignore alone: {p:?}");
        std::fs::write(downloads.join("download-1a2b3c4d.pdf"), "").unwrap();
        assert_eq!(carry_out(&p, &|| 0, &|| false), Err("brave-otter stays: it holds a file saved from connectors (connector-downloads).".into()));
        let saved = plan(&board, &crate::archived::ArchivedIndex::default(), &cfg, wt.to_str().unwrap(), None).unwrap();
        assert_eq!(saved.kept.as_deref(), Some("it holds a file saved from connectors (connector-downloads)"));
        std::fs::remove_dir_all(&downloads).unwrap();
        let p = plan(&board, &crate::archived::ArchivedIndex::default(), &cfg, wt.to_str().unwrap(), None).unwrap();
        assert_eq!(p.kept, None, "{p:?}");
        assert!(p.hooks.is_empty() && p.branch_goes);
        assert_eq!(carry_out(&p, &|| 0, &|| false), Ok(Gone { said: "Removed the worktree brave-otter and its branch, worktree-brave-otter.".into(), partly: false }));
        assert!(!wt.exists());
        assert!(git(&["branch", "--list", "worktree-brave-otter"]).trim().is_empty());
        // A commit on no remote holds the next one.
        let in_wt = |args: &[&str]| procs::run("git", &[&["-C", wt.to_str().unwrap(), "-c", "user.name=t", "-c", "user.email=t@t"], args].concat(), None, Duration::from_secs(20)).unwrap();
        let commit = |run: &dyn Fn(&[&str]) -> String, at: &Path, file: &str, text: &str| {
            std::fs::write(at.join(file), text).unwrap();
            run(&["add", file]);
            run(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", file]);
        };
        git(&["worktree", "add", "-q", "-b", "worktree-kept", wt.to_str().unwrap(), "main"]);
        commit(&in_wt, &wt, "work.txt", "work");
        let p = plan(&board, &crate::archived::ArchivedIndex::default(), &cfg, wt.to_str().unwrap(), None).unwrap();
        assert_eq!(p.kept.as_deref(), Some("1 commit on no remote"));
        assert!(carry_out(&p, &|| 0, &|| false).is_err());
        assert!(wt.exists());
        // Pushed, it goes; its branch stays where its work is merged nowhere but the remote's.
        in_wt(&["push", "-q", "origin", "worktree-kept"]);
        let p = plan(&board, &crate::archived::ArchivedIndex::default(), &cfg, wt.to_str().unwrap(), None).unwrap();
        assert_eq!(p.kept, None);
        assert_eq!(carry_out(&p, &|| 0, &|| false), Ok(Gone { said: "Removed the worktree brave-otter; its branch, worktree-kept, stays: its work isn't merged.".into(), partly: false }));
        // Squash-merged, its own commits are on no remote, but their change is in main, which
        // went on to change other files since: it goes.
        git(&["worktree", "add", "-q", "-b", "worktree-squashed", wt.to_str().unwrap(), "main"]);
        commit(&in_wt, &wt, "a.txt", "one");
        commit(&in_wt, &wt, "a.txt", "one two");
        assert_eq!(plan(&board, &crate::archived::ArchivedIndex::default(), &cfg, wt.to_str().unwrap(), None).unwrap().kept.as_deref(), Some("2 commits on no remote"));
        git(&["merge", "-q", "--squash", "worktree-squashed"]);
        git(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "squashed"]);
        commit(&git, &main, "b.txt", "later");
        git(&["push", "-q", "origin", "main"]);
        assert_eq!(plan(&board, &crate::archived::ArchivedIndex::default(), &cfg, wt.to_str().unwrap(), None).unwrap().kept, None);
        // Once main has changed one of its files again, git can't say its change is all there.
        commit(&git, &main, "a.txt", "one two three");
        git(&["push", "-q", "origin", "main"]);
        assert_eq!(plan(&board, &crate::archived::ArchivedIndex::default(), &cfg, wt.to_str().unwrap(), None).unwrap().kept.as_deref(), Some("2 commits on no remote"));
        git(&["worktree", "remove", "--force", wt.to_str().unwrap()]);
        // A rebase stopped partway holds it, clean as it is, its HEAD on main: an autostash may
        // hold edits of yours until it ends. Called off, it goes.
        git(&["worktree", "add", "-q", "-b", "worktree-rebasing", wt.to_str().unwrap(), "main"]);
        let stopped = procs::run("git", &["-C", wt.to_str().unwrap(), "rebase", "-q", "--exec", "false", "HEAD~1"], None, Duration::from_secs(20));
        assert!(stopped.is_err(), "the rebase stops at its failing exec");
        assert_eq!(plan(&board, &crate::archived::ArchivedIndex::default(), &cfg, wt.to_str().unwrap(), None).unwrap().kept.as_deref(), Some("a rebase is under way in it"));
        in_wt(&["rebase", "--abort"]);
        assert_eq!(plan(&board, &crate::archived::ArchivedIndex::default(), &cfg, wt.to_str().unwrap(), None).unwrap().kept, None);
        git(&["worktree", "remove", "--force", wt.to_str().unwrap()]);
        // A hook-made one goes through the repo's hook, which is handed the event on stdin.
        git(&["worktree", "add", "-q", "-b", "worktree-hooked", wt.to_str().unwrap(), "main"]);
        let log = dir.join("hook.log");
        let hook = Hook {
            command: format!("cat > {log}; git -C \"$CLAUDE_PROJECT_DIR\" worktree remove --force {wt}", log = crate::util::sh_quote(&log.to_string_lossy()), wt = crate::util::sh_quote(&wt.to_string_lossy())),
            cwd: main.clone(),
            env: vec![("CLAUDE_PROJECT_DIR".into(), main.to_string_lossy().into_owned())],
            input: serde_json::json!({ "hook_event_name": "WorktreeRemove", "worktree_path": wt }).to_string(),
            timeout: Duration::from_secs(30),
        };
        let p = Plan { hooks: vec![hook], after: vec![], ..plan(&board, &crate::archived::ArchivedIndex::default(), &cfg, wt.to_str().unwrap(), None).unwrap() };
        assert_eq!(carry_out(&p, &|| 0, &|| false), Ok(Gone { said: "Removed the worktree brave-otter through the repo's WorktreeRemove hook.".into(), partly: false }));
        assert!(!wt.exists());
        assert!(std::fs::read_to_string(&log).unwrap().contains("\"worktree_path\""));
        // A hook that takes the folder and then fails says so.
        git(&["worktree", "add", "-q", "-b", "worktree-half", wt.to_str().unwrap(), "main"]);
        let half = Hook { command: format!("git -C \"$CLAUDE_PROJECT_DIR\" worktree remove --force {}; echo 'port 3000 still taken' >&2; exit 1", crate::util::sh_quote(&wt.to_string_lossy())), ..p.hooks[0].clone() };
        let p = Plan { hooks: vec![half], after: vec![], ..plan(&board, &crate::archived::ArchivedIndex::default(), &cfg, wt.to_str().unwrap(), None).unwrap() };
        assert_eq!(carry_out(&p, &|| 0, &|| false), Ok(Gone { said: "Removed the worktree brave-otter through the repo's WorktreeRemove hook, which failed, though: port 3000 still taken.".into(), partly: true }));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A real worktree with work in it: Delete names what it would lose, goes only as it was shown,
    /// and takes its branch, but never one a session runs in or a main checkout.
    /// `cargo test cleanup::tests::delete`.
    #[test]
    fn delete_throws_away_only_what_it_named() {
        let dir = std::env::temp_dir().join(format!("codealong-cleanup-delete-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dir = dunce::canonicalize(&dir).unwrap();
        let main = dir.join("app");
        let git = |args: &[&str]| procs::run("git", &[&["-C", main.to_str().unwrap(), "-c", "user.name=t", "-c", "user.email=t@t"], args].concat(), None, Duration::from_secs(20)).unwrap();
        std::fs::create_dir_all(&main).unwrap();
        git(&["init", "-q", "-b", "main"]);
        std::fs::write(main.join(".gitignore"), ".claude/worktrees/\n").unwrap();
        git(&["add", ".gitignore"]);
        git(&["commit", "-q", "-m", "init"]);
        let origin = dir.join("origin.git");
        procs::run("git", &["init", "-q", "--bare", origin.to_str().unwrap()], None, Duration::from_secs(20)).unwrap();
        git(&["remote", "add", "origin", origin.to_str().unwrap()]);
        git(&["push", "-q", "origin", "main"]);
        let wt = main.join(".claude/worktrees/brave-otter");
        git(&["worktree", "add", "-q", "-b", "worktree-brave-otter", wt.to_str().unwrap(), "main"]);
        let in_wt = |args: &[&str]| procs::run("git", &[&["-C", wt.to_str().unwrap(), "-c", "user.name=t", "-c", "user.email=t@t"], args].concat(), None, Duration::from_secs(20)).unwrap();
        std::fs::write(wt.join("first.txt"), "").unwrap();
        in_wt(&["add", "first.txt"]);
        in_wt(&["commit", "-q", "-m", "Try the faster parser"]);
        std::fs::write(wt.join("notes.txt"), "").unwrap();
        // A new folder's files each count, and each is named.
        std::fs::create_dir_all(wt.join("drafts")).unwrap();
        for i in 0..3 {
            std::fs::write(wt.join(format!("drafts/d{i}.md")), "").unwrap();
        }
        let lane = crate::model::Lane { callsign: "brave-otter".into(), origin: Origin::ClaudeApp, branch: Some("worktree-brave-otter".into()), ..crate::fixtures::lane(wt.to_str().unwrap(), vec![]) };
        let board = Board { lanes: vec![lane], ..Default::default() };
        let cfg = Config::default();
        let planned = || plan_delete(&board, &crate::archived::ArchivedIndex::default(), &cfg, wt.to_str().unwrap()).unwrap();
        let p = planned();
        assert_eq!(p.kept.as_deref(), Some("4 uncommitted files, 1 commit on no remote"));
        assert_eq!(p.refused, None);
        let lost = p.lost.clone().unwrap();
        let mut files = lost.files.clone();
        files.sort();
        assert_eq!((files, lost.file_count, lost.commits, lost.commit_count), (vec!["drafts/d0.md", "drafts/d1.md", "drafts/d2.md", "notes.txt"].into_iter().map(String::from).collect(), 4, vec!["Try the faster parser".to_string()], 1));
        // Never while a session runs in it, nor once it has changed since you looked: a file
        // added, one put in another's place with the counts the same, or another branch at the
        // same commit.
        assert_eq!(throw_out(&p, &lost.stamp, &|| 1, &|| false), Err("brave-otter wasn't deleted: a session is running in it now.".into()));
        let stale = Err("brave-otter wasn't deleted: it changed since you looked; look at it again.".to_string());
        std::fs::write(wt.join("later.txt"), "").unwrap();
        assert_eq!(throw_out(&planned(), &lost.stamp, &|| 0, &|| false), stale);
        let seen = planned().lost.unwrap().stamp;
        std::fs::remove_file(wt.join("later.txt")).unwrap();
        std::fs::write(wt.join("final.txt"), "").unwrap();
        assert_eq!(throw_out(&planned(), &seen, &|| 0, &|| false), stale);
        let seen = planned().lost.unwrap().stamp;
        std::fs::write(wt.join("final.txt"), "rewritten").unwrap();
        assert_eq!(throw_out(&planned(), &seen, &|| 0, &|| false), stale);
        let seen = planned().lost.unwrap().stamp;
        in_wt(&["checkout", "-q", "-b", "worktree-other"]);
        let moved = Board { lanes: vec![crate::model::Lane { branch: Some("worktree-other".into()), ..board.lanes[0].clone() }], ..Default::default() };
        let p = plan_delete(&moved, &crate::archived::ArchivedIndex::default(), &cfg, wt.to_str().unwrap()).unwrap();
        assert_eq!(throw_out(&p, &seen, &|| 0, &|| false), stale);
        in_wt(&["checkout", "-q", "worktree-brave-otter"]);
        in_wt(&["branch", "-q", "-D", "worktree-other"]);
        assert!(wt.exists());
        // In the middle of a rebase, what it would lose is in its git folder too.
        let rebasing = PathBuf::from(in_wt(&["rev-parse", "--absolute-git-dir"]).trim()).join("rebase-merge");
        std::fs::create_dir_all(&rebasing).unwrap();
        assert_eq!(planned().refused.as_deref(), Some("a rebase is under way in it; finish it or abort it first"));
        std::fs::remove_dir_all(&rebasing).unwrap();
        // Another repository inside it, however much is uncommitted around it, has history only
        // its own git has.
        let inner = wt.join("vendor/kestrel");
        std::fs::create_dir_all(&inner).unwrap();
        procs::run("git", &["-C", inner.to_str().unwrap(), "init", "-q"], None, Duration::from_secs(20)).unwrap();
        let exclude = PathBuf::from(in_wt(&["rev-parse", "--path-format=absolute", "--git-common-dir"]).trim()).join("info/exclude");
        std::fs::create_dir_all(exclude.parent().unwrap()).unwrap();
        std::fs::write(&exclude, "vendor/\n").unwrap();
        assert_eq!(planned().refused.as_deref(), Some("another repository is inside it (vendor/kestrel), with history of its own"));
        std::fs::remove_dir_all(wt.join("vendor")).unwrap();
        // So has one in an untracked folder, which status lists as a single entry.
        let scratch = wt.join("scratch");
        std::fs::create_dir_all(&scratch).unwrap();
        let in_scratch = |args: &[&str]| procs::run("git", &[&["-C", scratch.to_str().unwrap(), "-c", "user.name=t", "-c", "user.email=t@t"], args].concat(), None, Duration::from_secs(20)).unwrap();
        in_scratch(&["init", "-q"]);
        in_scratch(&["commit", "-q", "--allow-empty", "-m", "Only here"]);
        let p = planned();
        assert_eq!(p.refused.as_deref(), Some("another repository is inside it (scratch), with history of its own"));
        let seen = p.lost.as_ref().unwrap().stamp.clone();
        assert_eq!(throw_out(&p, &seen, &|| 0, &|| false), Err("brave-otter wasn't deleted: another repository is inside it (scratch), with history of its own.".into()));
        assert!(in_scratch(&["log", "--format=%s"]).contains("Only here"));
        std::fs::remove_dir_all(&scratch).unwrap();
        let p = planned();
        let seen = p.lost.as_ref().unwrap().stamp.clone();
        assert_eq!(
            throw_out(&p, &seen, &|| 0, &|| false),
            Ok(Gone { said: "Deleted the worktree brave-otter, with 5 uncommitted files and 1 commit on no remote. Its branch, worktree-brave-otter, went too.".into(), partly: false })
        );
        assert!(!wt.exists());
        assert!(git(&["branch", "--list", "worktree-brave-otter"]).trim().is_empty());
        // The main checkout never goes, whatever it holds.
        std::fs::write(main.join("draft.txt"), "").unwrap();
        let main_lane = crate::model::Lane { callsign: "app".into(), origin: Origin::Main, branch: Some("main".into()), ..crate::fixtures::lane(main.to_str().unwrap(), vec![]) };
        let board = Board { lanes: vec![main_lane], ..Default::default() };
        let p = plan(&board, &crate::archived::ArchivedIndex::default(), &cfg, main.to_str().unwrap(), None).unwrap();
        let seen = p.lost.as_ref().unwrap().stamp.clone();
        assert_eq!(throw_out(&p, &seen, &|| 0, &|| false), Err("app wasn't deleted: the main checkout.".into()));
        assert!(main.join("draft.txt").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A clean submodule keeps it: its own repository may hold history nothing else has, and
    /// nothing about it is uncommitted or ignored. `cargo test cleanup::tests::a_submodule`.
    /// A worktree at a merged PR's last commit goes with its commits on no remote, checked again
    /// just before, and its branch stays as `-d` has it. `cargo test cleanup::tests::a_worktree_at`.
    #[test]
    fn a_worktree_at_a_merged_prs_last_commit_goes_and_its_branch_stays() {
        let dir = std::env::temp_dir().join(format!("codealong-cleanup-merged-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dir = dunce::canonicalize(&dir).unwrap();
        let main = dir.join("app");
        let at = |p: &Path, args: &[&str]| procs::run("git", &[&["-C", p.to_str().unwrap(), "-c", "user.name=t", "-c", "user.email=t@t"], args].concat(), None, Duration::from_secs(20)).unwrap();
        std::fs::create_dir_all(&main).unwrap();
        at(&main, &["init", "-q", "-b", "main"]);
        at(&main, &["commit", "-q", "--allow-empty", "-m", "init"]);
        let origin = dir.join("origin.git");
        procs::run("git", &["init", "-q", "--bare", origin.to_str().unwrap()], None, Duration::from_secs(20)).unwrap();
        at(&main, &["remote", "add", "origin", origin.to_str().unwrap()]);
        at(&main, &["push", "-q", "origin", "main"]);
        // A commit on no remote, as GitHub leaves a branch it deleted after the merge.
        let wt = dir.join("landed");
        at(&main, &["worktree", "add", "-q", "-b", "worktree-landed", wt.to_str().unwrap(), "main"]);
        std::fs::write(wt.join("work.txt"), "work").unwrap();
        at(&wt, &["add", "work.txt"]);
        at(&wt, &["commit", "-q", "-m", "work"]);
        let mut board = Board::default();
        board.lanes = vec![crate::model::Lane { callsign: "landed".into(), origin: Origin::ClaudeApp, branch: Some("worktree-landed".into()), ..crate::fixtures::lane(wt.to_str().unwrap(), vec![]) }];
        let p = plan(&board, &crate::archived::ArchivedIndex::default(), &Config::default(), wt.to_str().unwrap(), None).unwrap();
        assert_eq!(p.kept.as_deref(), Some("1 commit on no remote"), "git alone keeps it");
        let merged = Plan { kept: None, merged: Some("northwind/app#7".into()), ..p };
        assert_eq!(carry_out(&merged, &|| 0, &|| false), Ok(Gone { said: "Removed the worktree landed, at the last commit of northwind/app#7, which merged; its branch, worktree-landed, stays: git can't tell its work merged.".into(), partly: false }));
        assert!(!wt.exists());
        assert!(!at(&main, &["branch", "--list", "worktree-landed"]).trim().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_submodule_keeps_a_worktree() {
        let dir = std::env::temp_dir().join(format!("codealong-cleanup-submodule-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dir = dunce::canonicalize(&dir).unwrap();
        let at = |p: &Path, args: &[&str]| procs::run("git", &[&["-C", p.to_str().unwrap(), "-c", "user.name=t", "-c", "user.email=t@t", "-c", "protocol.file.allow=always"], args].concat(), None, Duration::from_secs(30)).unwrap();
        let (lib, main) = (dir.join("lib"), dir.join("app"));
        std::fs::create_dir_all(&lib).unwrap();
        std::fs::create_dir_all(&main).unwrap();
        at(&lib, &["init", "-q", "-b", "main"]);
        at(&lib, &["commit", "-q", "--allow-empty", "-m", "lib"]);
        at(&main, &["init", "-q", "-b", "main"]);
        at(&main, &["submodule", "add", "-q", lib.to_str().unwrap(), "deps/lib"]);
        at(&main, &["commit", "-q", "-m", "with lib"]);
        let origin = dir.join("origin.git");
        procs::run("git", &["init", "-q", "--bare", origin.to_str().unwrap()], None, Duration::from_secs(20)).unwrap();
        at(&main, &["remote", "add", "origin", origin.to_str().unwrap()]);
        at(&main, &["push", "-q", "origin", "main"]);
        let wt = dir.join("app-wt");
        at(&main, &["worktree", "add", "-q", "-b", "wt", wt.to_str().unwrap(), "main"]);
        let mut board = Board::default();
        board.lanes = vec![crate::model::Lane { callsign: "wt".into(), origin: Origin::Script, ..crate::fixtures::lane(wt.to_str().unwrap(), vec![]) }];
        let cfg = Config::default();
        let kept = || plan(&board, &crate::archived::ArchivedIndex::default(), &cfg, wt.to_str().unwrap(), None).unwrap().kept;
        assert_eq!(kept(), None, "not checked out, it holds nothing");
        at(&wt, &["submodule", "update", "-q", "--init"]);
        assert_eq!(kept().as_deref(), Some("another worktree is inside it (deps/lib)"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What the board can't see keeps a worktree: untracked files a setting hides, another
    /// repository in an ignored folder, and work or a reuse mark that came in after the check.
    /// `cargo test cleanup::tests::keeps`.
    #[test]
    #[cfg(unix)]
    fn keeps_what_the_board_cant_see_and_what_changed_after_the_check() {
        let dir = std::env::temp_dir().join(format!("codealong-cleanup-keeps-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dir = dunce::canonicalize(&dir).unwrap();
        let main = dir.join("app");
        let at = |p: &Path, args: &[&str]| procs::run("git", &[&["-C", p.to_str().unwrap(), "-c", "user.name=t", "-c", "user.email=t@t"], args].concat(), None, Duration::from_secs(20)).unwrap();
        std::fs::create_dir_all(&main).unwrap();
        at(&main, &["init", "-q", "-b", "main"]);
        std::fs::write(main.join(".gitignore"), "vendor/\ntarget/\nnode_modules/\n").unwrap();
        std::fs::write(main.join("local.conf"), "port = 3000\n").unwrap();
        std::fs::create_dir_all(main.join("src/component")).unwrap();
        std::fs::write(main.join("src/component/a.txt"), "a\n").unwrap();
        std::fs::write(main.join("run.sh"), "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(main.join("run.sh"), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        at(&main, &["add", ".gitignore", "local.conf", "src", "run.sh"]);
        at(&main, &["commit", "-q", "-m", "init"]);
        let origin = dir.join("origin.git");
        procs::run("git", &["init", "-q", "--bare", origin.to_str().unwrap()], None, Duration::from_secs(20)).unwrap();
        at(&main, &["remote", "add", "origin", origin.to_str().unwrap()]);
        at(&main, &["push", "-q", "origin", "main"]);
        let wt = dir.join("app-wt");
        at(&main, &["worktree", "add", "-q", "-b", "wt", wt.to_str().unwrap(), "main"]);
        let mut board = Board::default();
        board.lanes = vec![crate::model::Lane { callsign: "wt".into(), origin: Origin::Script, ..crate::fixtures::lane(wt.to_str().unwrap(), vec![]) }];
        let cfg = Config::default();
        let kept = |board: &Board| plan(board, &crate::archived::ArchivedIndex::default(), &cfg, wt.to_str().unwrap(), None).unwrap().kept;
        // A repository of its own in a folder, as a clone or `git init` leaves one.
        let nested = |at: &Path| {
            std::fs::create_dir_all(at).unwrap();
            procs::run("git", &["-C", at.to_str().unwrap(), "init", "-q"], None, Duration::from_secs(20)).unwrap();
        };
        assert_eq!(kept(&board), None);
        // A file git status would hide by the repo's setting.
        at(&main, &["config", "status.showUntrackedFiles", "no"]);
        std::fs::write(wt.join("notes.txt"), "").unwrap();
        assert_eq!(kept(&board).as_deref(), Some("1 uncommitted file"));
        std::fs::remove_file(wt.join("notes.txt")).unwrap();
        // A tracked file changed under a flag that tells git not to look at it.
        at(&wt, &["update-index", "--assume-unchanged", "local.conf"]);
        std::fs::write(wt.join("local.conf"), "port = 4000\n").unwrap();
        assert_eq!(kept(&board).as_deref(), Some("1 uncommitted file"));
        std::fs::write(wt.join("local.conf"), "port = 3000\n").unwrap();
        assert_eq!(kept(&board), None, "the same contents as the index");
        // Or made executable, which git takes for a change of its own.
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(wt.join("local.conf"), std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(kept(&board).as_deref(), Some("1 uncommitted file"));
        std::fs::set_permissions(wt.join("local.conf"), std::fs::Permissions::from_mode(0o644)).unwrap();
        at(&wt, &["update-index", "--no-assume-unchanged", "local.conf"]);
        // An executable its owner can't run any more, though the rest still can: git goes by the
        // owner's bit.
        at(&wt, &["update-index", "--assume-unchanged", "run.sh"]);
        std::fs::set_permissions(wt.join("run.sh"), std::fs::Permissions::from_mode(0o655)).unwrap();
        assert_eq!(kept(&board).as_deref(), Some("1 uncommitted file"));
        std::fs::set_permissions(wt.join("run.sh"), std::fs::Permissions::from_mode(0o755)).unwrap();
        at(&wt, &["update-index", "--no-assume-unchanged", "run.sh"]);
        // A repository made where tracked files are, its history its own: git passes over its
        // `.git`, so status sees nothing.
        procs::run("git", &["-C", wt.join("src/component").to_str().unwrap(), "init", "-q"], None, Duration::from_secs(20)).unwrap();
        assert_eq!(kept(&board).as_deref(), Some("another worktree is inside it (src/component)"));
        std::fs::remove_dir_all(wt.join("src/component/.git")).unwrap();
        // Another repository in an ignored folder, which nothing lists, and ones deep in folders
        // of builds or dependencies.
        nested(&wt.join("vendor/lib"));
        assert_eq!(kept(&board).as_deref(), Some("another worktree is inside it (vendor/lib)"));
        std::fs::remove_dir_all(wt.join("vendor")).unwrap();
        std::fs::create_dir_all(wt.join("target/feature")).unwrap();
        std::fs::write(wt.join("target/feature/.git"), "gitdir: /elsewhere\n").unwrap();
        assert_eq!(kept(&board).as_deref(), Some("another worktree is inside it (target/feature)"));
        std::fs::remove_dir_all(wt.join("target")).unwrap();
        nested(&wt.join("node_modules/@scope/pkg"));
        assert_eq!(kept(&board).as_deref(), Some("another worktree is inside it (node_modules/@scope/pkg)"));
        std::fs::remove_dir_all(wt.join("node_modules")).unwrap();
        // Work that comes in between the check and the removal keeps it.
        let p = plan(&board, &crate::archived::ArchivedIndex::default(), &cfg, wt.to_str().unwrap(), None).unwrap();
        assert_eq!(p.kept, None);
        at(&wt, &["commit", "-q", "--allow-empty", "-m", "late"]);
        assert_eq!(carry_out(&p, &|| 0, &|| false), Err("wt stays: its HEAD moved since it was checked.".into()));
        at(&wt, &["reset", "-q", "--hard", "origin/main"]);
        let p = plan(&board, &crate::archived::ArchivedIndex::default(), &cfg, wt.to_str().unwrap(), None).unwrap();
        std::fs::write(wt.join("late.txt"), "").unwrap();
        assert_eq!(carry_out(&p, &|| 0, &|| false), Err("wt stays: it has uncommitted files now.".into()));
        std::fs::remove_file(wt.join("late.txt")).unwrap();
        // Or while a session it was waiting on ended (a process here that has ended already).
        let mut ended = std::process::Command::new("/usr/bin/true").spawn().unwrap();
        let _ = ended.wait();
        let p = Plan { ending: Some(ended.id()), ..plan(&board, &crate::archived::ArchivedIndex::default(), &cfg, wt.to_str().unwrap(), None).unwrap() };
        nested(&wt.join("vendor/late"));
        assert_eq!(carry_out(&p, &|| 0, &|| false), Err("wt stays: another repository is inside it now (vendor/late).".into()));
        std::fs::remove_dir_all(wt.join("vendor")).unwrap();
        // A session that started in it meanwhile keeps it, as the board has it then.
        assert_eq!(carry_out(&p, &|| 1, &|| false), Err("wt stays: a session is running in it now.".into()));
        // Marking it reusable meanwhile keeps it too.
        assert_eq!(carry_out(&p, &|| 0, &|| true), Err("wt stays: it's reusable now.".into()));
        // A tracked link git is told not to look at, pointed elsewhere.
        crate::os::files::symlink("local.conf", wt.join("link")).unwrap();
        at(&wt, &["add", "link"]);
        at(&wt, &["commit", "-q", "-m", "link"]);
        at(&wt, &["push", "-q", "origin", "HEAD:refs/heads/wt"]);
        at(&wt, &["update-index", "--assume-unchanged", "link"]);
        assert_eq!(kept(&board), None, "a link as the index has it");
        std::fs::remove_file(wt.join("link")).unwrap();
        crate::os::files::symlink(".gitignore", wt.join("link")).unwrap();
        assert_eq!(kept(&board).as_deref(), Some("1 uncommitted file"));
        std::fs::remove_file(wt.join("link")).unwrap();
        crate::os::files::symlink("local.conf", wt.join("link")).unwrap();
        at(&wt, &["update-index", "--no-assume-unchanged", "link"]);
        at(&wt, &["reset", "-q", "--hard", "origin/main"]);
        // Switching branches several times doesn't auto-mark a worktree reusable.
        at(&wt, &["reset", "-q", "--hard", "origin/main"]);
        at(&wt, &["switch", "-q", "-C", "wt", "origin/main"]);
        for name in ["second", "third", "fourth"] {
            at(&wt, &["switch", "-q", "-c", name, "origin/main"]);
        }
        assert_eq!(kept(&board), None);
        assert!(wt.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A live session that has been archived (and therefore extracted off `Board::lanes` into
    /// `ArchivedIndex`) must still hold its worktree in both `cleanup::plan` and `cleanup::remove`.
    #[test]
    fn live_archived_session_holds_worktree_in_plan_and_remove() {
        let dir = std::env::temp_dir().join(format!("codealong-cleanup-arch-live-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dir = dunce::canonicalize(&dir).unwrap();
        let main = dir.join("app");
        let git = |args: &[&str]| procs::run("git", &[&["-C", main.to_str().unwrap()], args].concat(), None, Duration::from_secs(20)).unwrap();
        std::fs::create_dir_all(&main).unwrap();
        git(&["init", "-q", "-b", "main"]);
        std::fs::write(main.join(".gitignore"), ".claude/worktrees/\n").unwrap();
        git(&["add", ".gitignore"]);
        git(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "init"]);
        let origin = dir.join("origin.git");
        procs::run("git", &["init", "-q", "--bare", origin.to_str().unwrap()], None, Duration::from_secs(20)).unwrap();
        git(&["remote", "add", "origin", origin.to_str().unwrap()]);
        git(&["push", "-q", "origin", "main"]);
        let wt = main.join(".claude/worktrees/live-arch");
        git(&["worktree", "add", "-q", "-b", "worktree-live-arch", wt.to_str().unwrap(), "main"]);

        let running_archived = Session {
            live: true,
            archived: true,
            ..crate::fixtures::session("claude:a:live-arch")
        };
        let lane = Lane {
            callsign: "live-arch".into(),
            origin: Origin::ClaudeApp,
            branch: Some("worktree-live-arch".into()),
            git: Some(crate::git::status(&wt, Some("origin/main"))),
            ..crate::fixtures::lane(wt.to_str().unwrap(), vec![running_archived])
        };
        let mut board = Board { lanes: vec![lane], ..Board::default() };
        let archived = std::sync::Arc::new(crate::archived::ArchivedIndex::extract(&mut board));
        assert!(board.lanes[0].sessions.is_empty(), "archived session extracted off live lane");
        let board = std::sync::Arc::new(board);
        let cfg = Config::default();

        // 1. `plan` sees the live archived session and keeps the worktree.
        let p = plan(&board, &archived, &cfg, wt.to_str().unwrap(), None).unwrap();
        assert!(p.kept.as_deref().is_some_and(|w| w.contains("running")), "plan must keep worktree: {p:?}");

        // 2. `remove` also refuses via both plan and final running_in check, leaving the worktree intact.
        let removed = remove(&|| (std::sync::Arc::clone(&board), std::sync::Arc::clone(&archived)), &cfg, wt.to_str().unwrap(), None).unwrap();
        assert!(removed.result.is_err(), "{:?}", removed.result);
        assert!(wt.exists(), "worktree must remain on disk while archived session runs");

        // 3. Even if a live archived session starts AFTER `plan` (empty archive -> populated archive),
        //    the final `running_in` recheck in `carry_out` stops removal.
        let empty = crate::archived::ArchivedIndex::default();
        let clean_plan = plan(&board, &empty, &cfg, wt.to_str().unwrap(), None).unwrap();
        assert_eq!(clean_plan.kept, None);
        let recheck = carry_out(&clean_plan, &|| running_in(&board, &archived, wt.to_str().unwrap(), &wt, None), &|| false);
        assert_eq!(recheck, Err("live-arch stays: a session is running in it now.".into()));
        assert!(wt.exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An unprompted Claude terminal in a clean linked worktree stays off the board and out of
    /// `ArchivedIndex`, yet its live occupancy still blocks `cleanup::plan` and `cleanup::remove`.
    #[test]
    fn unprompted_live_claude_terminal_is_hidden_yet_holds_worktree() {
        let dir = std::env::temp_dir().join(format!("codealong-cleanup-zero-turn-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dir = dunce::canonicalize(&dir).unwrap();
        let main = dir.join("meadow");
        let git = |args: &[&str]| procs::run("git", &[&["-C", main.to_str().unwrap()], args].concat(), None, Duration::from_secs(20)).unwrap();
        std::fs::create_dir_all(&main).unwrap();
        git(&["init", "-q", "-b", "main"]);
        std::fs::write(main.join(".gitignore"), ".claude/worktrees/\n").unwrap();
        git(&["add", ".gitignore"]);
        git(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "init"]);
        let origin = dir.join("origin.git");
        procs::run("git", &["init", "-q", "--bare", origin.to_str().unwrap()], None, Duration::from_secs(20)).unwrap();
        git(&["remote", "add", "origin", origin.to_str().unwrap()]);
        git(&["push", "-q", "origin", "main"]);
        let wt = main.join(".claude/worktrees/meadow-scratch");
        git(&["worktree", "add", "-q", "-b", "worktree-meadow-scratch", wt.to_str().unwrap(), "main"]);

        // Write a live unprompted Claude Code registry entry in the worktree (no transcript).
        let home = dir.join("claude-home");
        std::fs::create_dir_all(home.join("sessions")).unwrap();
        let pid = std::process::id();
        let now = crate::util::now_ms();
        let wt_str = wt.to_string_lossy().into_owned();
        let entry = serde_json::json!({
            "pid": pid,
            "sessionId": "meadow-empty-1",
            "cwd": wt_str,
            "name": "meadow-scratch",
            "status": "idle",
            "kind": "interactive",
            "startedAt": now - 5_000,
            "statusUpdatedAt": now - 1_000
        });
        std::fs::write(home.join(format!("sessions/{pid}.json")), entry.to_string()).unwrap();

        let acct = crate::config::AccountCfg {
            name: "claude".into(),
            harness: "claude".into(),
            home: home.to_string_lossy().into_owned(),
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
        let seen = crate::state::SeenState::default();
        let look = crate::harness::Look { seen: &seen, since: now - 3_600_000, now, ps: Default::default(), keep: None };
        use crate::harness::Adapter;
        let mut reader = crate::claude::ClaudeCode.reader(std::sync::Arc::new(|| {}));
        reader.scan(std::slice::from_ref(&acct), &look);

        // Zero-turn session is hidden from `Reader::sessions`, but its live occupancy is preserved.
        let sessions = reader.sessions(&acct, &look);
        assert!(sessions.is_empty(), "unprompted session must stay off the board: {sessions:?}");
        let unlisted = reader.live_unlisted(&acct, &look);
        assert_eq!(unlisted, vec![(wt_str.clone(), Some(pid))]);

        let seed = crate::board::LaneSeed {
            path: wt.clone(),
            project: "Meadow".into(),
            repo: "meadow".into(),
            repo_slug: None,
            head_owners: vec![],
            callsign: "meadow-scratch".into(),
            origin: Origin::ClaudeApp,
            branch: Some("worktree-meadow-scratch".into()),
            head: None,
            default_branch: Some("main".into()),
            elsewhere: false,
            chats: false,
            starts_chats: false,
            exact: false,
        };
        let git_map = std::collections::HashMap::from([(wt.clone(), crate::git::status(&wt, Some("origin/main")))]);
        let mut board = crate::board::compose_with_occupancy(
            crate::board::Inputs {
                now,
                apps: &crate::model::AppNames::default(),
                seeds: std::slice::from_ref(&seed),
                sessions,
                visitors: &std::collections::HashMap::new(),
                git: &git_map,
                prs: &std::collections::HashMap::new(),
                requested: &std::collections::HashMap::new(),
                made: &std::collections::HashMap::new(),
                project_order: &["Meadow".into()],
                notices: vec![],
                loading: false,
                github_at: None,
                pinned: &[],
                github_login: None,
                pr_links: &Default::default(),
                previews: &Default::default(),
                reusable: &std::collections::HashMap::new(),
                review_snoozes: &[],
                session_settings: &Default::default(),
                auto_reviews: (&Default::default(), &Default::default(), &Default::default()),
                machines: &Default::default(),
                at_merged: &std::collections::HashSet::new(),
                working_elsewhere: &std::collections::BTreeSet::new(),
                repo_names: &std::collections::HashMap::new(),
            },
            &crate::harness::board_hooks(),
            &unlisted,
        );
        assert!(board.lanes[0].sessions.is_empty(), "hidden from board lane");
        assert!(board.lanes[0].cleanup.as_ref().is_some_and(|c| !c.ok && c.why.contains("running")), "board cleanup reflects live occupancy: {:?}", board.lanes[0].cleanup);

        let mut archived = crate::archived::ArchivedIndex::extract(&mut board);
        archived.set_unlisted_running(crate::board::unlisted_running_by_lane(std::slice::from_ref(&seed), &unlisted));
        assert!(archived.is_empty(), "hidden from ArchivedIndex entries too");

        let board = std::sync::Arc::new(board);
        let archived = std::sync::Arc::new(archived);
        let cfg = Config::default();

        let p = plan(&board, &archived, &cfg, &wt_str, None).unwrap();
        assert!(p.kept.as_deref().is_some_and(|w| w.contains("running")), "plan must refuse occupied worktree: {p:?}");
        let removed = remove(&|| (std::sync::Arc::clone(&board), std::sync::Arc::clone(&archived)), &cfg, &wt_str, None).unwrap();
        assert!(removed.result.is_err(), "remove must refuse occupied worktree: {:?}", removed.result);
        assert!(wt.exists(), "worktree must remain on disk while unprompted terminal runs");

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A live session listed in another repo's lane (e.g. a multi-repo session that worked in
    /// `atlas` while its process `cwd` or `own_worktree` is still `calm-lark`) must hold the
    /// worktree in both `cleanup::plan` and `cleanup::remove`, whether live on the board or
    /// extracted into `ArchivedIndex`.
    #[test]
    fn cross_lane_live_session_holds_worktree_in_plan_and_remove() {
        let dir = crate::fixtures::scratch("cleanup-cross-lane");
        let dir = dunce::canonicalize(&dir).unwrap();
        let main = dir.join("infra");
        let git = |args: &[&str]| procs::run("git", &[&["-C", main.to_str().unwrap()], args].concat(), None, Duration::from_secs(20)).unwrap();
        std::fs::create_dir_all(&main).unwrap();
        git(&["init", "-q", "-b", "main"]);
        std::fs::write(main.join(".gitignore"), ".codealong/\n").unwrap();
        git(&["add", ".gitignore"]);
        git(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "init"]);
        let origin = dir.join("origin.git");
        procs::run("git", &["init", "-q", "--bare", origin.to_str().unwrap()], None, Duration::from_secs(20)).unwrap();
        git(&["remote", "add", "origin", origin.to_str().unwrap()]);
        git(&["push", "-q", "origin", "main"]);
        let wt = main.join(".codealong/worktrees/calm-lark");
        git(&["worktree", "add", "-q", "-b", "feat-batch", wt.to_str().unwrap(), "main"]);
        let wt_str = wt.to_string_lossy().into_owned();
        let other = dir.join("atlas");
        std::fs::create_dir_all(&other).unwrap();
        let other_str = other.to_string_lossy().into_owned();

        let make_board = |other_session: Session| {
            let wt_lane = Lane {
                callsign: "calm-lark".into(),
                origin: Origin::ClaudeApp,
                branch: Some("feat-batch".into()),
                git: Some(crate::git::status(&wt, Some("origin/main"))),
                ..crate::fixtures::lane(&wt_str, vec![])
            };
            let other_lane = crate::fixtures::lane(&other_str, vec![other_session]);
            let mut board = Board { lanes: vec![wt_lane, other_lane], ..Board::default() };
            let archived = std::sync::Arc::new(crate::archived::ArchivedIndex::extract(&mut board));
            (std::sync::Arc::new(board), archived)
        };
        let cfg = Config::default();

        // 1. Live session listed in `atlas` whose `cwd` is inside `calm-lark`.
        let by_cwd = Session { live: true, cwd: wt.join("sub").to_string_lossy().into_owned(), ..crate::fixtures::session("antigravity:ag:worker") };
        let (board, archived) = make_board(by_cwd);
        let p = plan(&board, &archived, &cfg, &wt_str, None).unwrap();
        assert!(p.kept.as_deref().is_some_and(|w| w.contains("running")), "cwd holder keeps worktree: {p:?}");
        let removed = remove(&|| (std::sync::Arc::clone(&board), std::sync::Arc::clone(&archived)), &cfg, &wt_str, None).unwrap();
        assert!(removed.result.is_err(), "{:?}", removed.result);
        assert!(wt.exists());

        // 2. Live session listed in `atlas` whose `own_worktree` is `calm-lark` (archived too).
        let by_own = Session {
            live: true,
            archived: true,
            cwd: other_str.clone(),
            own_worktree: Some(wt_str.clone()),
            ..crate::fixtures::session("antigravity:ag:arch-worker")
        };
        let (board2, archived2) = make_board(by_own);
        let p2 = plan(&board2, &archived2, &cfg, &wt_str, None).unwrap();
        assert!(p2.kept.as_deref().is_some_and(|w| w.contains("running")), "archived own_worktree holder keeps worktree: {p2:?}");

        // 3. Once the cross-lane session is no longer live, the worktree can be removed.
        let stopped = Session { live: false, cwd: wt_str.clone(), own_worktree: Some(wt_str.clone()), ..crate::fixtures::session("antigravity:ag:worker") };
        let (board3, archived3) = make_board(stopped);
        let p3 = plan(&board3, &archived3, &cfg, &wt_str, None).unwrap();
        assert_eq!(p3.kept, None);
    }
}
