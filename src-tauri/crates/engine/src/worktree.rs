//! Making a new git worktree for a session when its harness doesn't make one itself (Antigravity,
//! Codex, OpenCode, and hosted Codealong sessions). Claude Code (`-w`) and Cursor (`--worktree`)
//! keep making their own on the command line (`Adapter::makes_worktrees`).
//!
//! A worktree Codealong makes goes in `<main>/.codealong/worktrees/<slug>` on branch
//! `worktree-<slug>`, based on the repo's default remote branch (`repos::default_branch`, falling
//! back to `HEAD`) with `--no-track`, with `.codealong/worktrees/` added to the repo's
//! `info/exclude` so the main checkout's git status stays clean without hiding `.codealong/`
//! team settings. When a repo declares a `WorktreeCreate` hook that an account trusts
//! (`Adapter::setup_worktree`), that hook runs in git's place, matching how `cleanup.rs` runs
//! `WorktreeRemove` hooks on teardown.
//!
//! Every worktree Codealong creates is remembered in `made-worktrees.json` so sessions running in
//! it carry `Session::own_worktree` (`attach_own`) and Mark as done cleans it up via
//! `cleanup::after_end` when nothing in it would be lost.
//!
//! A session whose worktree was removed once its work was done is given it again, where it was
//! and from its branch, as it goes on (`goes_on_in`).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime};

use anyhow::{anyhow, bail, Result};
use serde::{Deserialize, Serialize};

use crate::harness::starting::Hook;
use crate::config::{support_dir, Config};
use crate::harness::{self, Ctx};
use crate::model::Session;
use crate::procs;
use crate::store;
use crate::util::{file_name, now_ms, tilde};

/// How long `git worktree add` gets: a large checkout can take tens of seconds on a busy Mac.
const GIT_WAIT: Duration = Duration::from_secs(120);

/// How long quick git checks (`rev-parse`) get.
const CHECK_WAIT: Duration = Duration::from_secs(10);

const WHAT: &str = "a list of worktrees Codealong made";

const ADJECTIVES: &[&str] = &[
    "amber", "brisk", "calm", "cedar", "clear", "coral", "crisp", "dusk", "fern", "flint",
    "fresh", "golden", "harbor", "hazel", "ivory", "jade", "kind", "lively", "maple", "meadow",
    "misty", "mossy", "noble", "olive", "pine", "quiet", "river", "sage", "silver", "steady",
    "sunny", "swift",
];

const NOUNS: &[&str] = &[
    "badger", "birch", "brook", "cairn", "cedar", "cliff", "cove", "crane", "creek", "finch",
    "fox", "glade", "grove", "harbor", "heron", "knoll", "lark", "lynx", "marsh", "otter",
    "owl", "peak", "plover", "quail", "ridge", "robin", "seal", "spruce", "swift", "trail",
    "vale", "wren",
];

/// What creating a worktree for a start would do, without touching git (`--start-plan` /
/// `--dry-run`).
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub main: PathBuf,
    pub base: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hooks: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skipped: Option<String>,
}

/// A worktree Codealong just created for a session.
#[derive(Clone, Debug, PartialEq)]
pub struct Created {
    pub path: PathBuf,
    pub main: PathBuf,
    pub name: String,
    pub branch: Option<String>,
    pub by_hook: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
struct Entry {
    path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    branch: Option<String>,
    at: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
struct Store {
    #[serde(default)]
    worktrees: Vec<Entry>,
}

/// What creating a new worktree from `folder` would do, without modifying the repository.
pub fn plan(cfg: &Config, folder: &Path) -> Result<Plan> {
    let (_, main) = crate::repos::locate(folder).ok_or_else(|| anyhow!("{} isn't in a git repository, so Codealong can't make a worktree there.", tilde(folder)))?;
    let base = base_ref(&main);
    let (hooks, skipped) = setup_hooks(cfg, &main, "<slug>");
    Ok(Plan { main, base, hooks: hooks.into_iter().map(|h| h.command).collect(), skipped })
}

/// Creates a new worktree for the repo containing `folder`: runs the repo's `WorktreeCreate` hook
/// when one is declared and trusted, else `git worktree add` in `<main>/.codealong/worktrees/<slug>`.
pub fn create(cfg: &Config, folder: &Path) -> Result<Created> {
    let (_, main) = crate::repos::locate(folder).ok_or_else(|| anyhow!("{} isn't in a git repository, so Codealong can't make a worktree there.", tilde(folder)))?;
    let slug = pick_slug(&main);
    create_with_slug(cfg, &main, &slug)
}

fn create_with_slug(cfg: &Config, main: &Path, slug: &str) -> Result<Created> {
    let (hooks, skipped) = setup_hooks(cfg, main, slug);
    if hooks.is_empty() {
        if let Some(why) = skipped {
            bail!("{why}.");
        }
        return create_with_git(main, slug);
    }
    create_with_hooks(main, &hooks)
}

/// Whether the repo containing `main` declares a `WorktreeCreate` hook (trusted or skipped).
pub fn has_create_hook(cfg: &Config, main: &Path) -> bool {
    let (hooks, skipped) = setup_hooks(cfg, main, "check");
    !hooks.is_empty() || skipped.is_some()
}

/// Creates a new worktree for the repo containing `folder` pinned to a concrete `base_ref`
/// (usually a 40-char commit SHA). Refuses repos with `WorktreeCreate` hooks, which pick their
/// own base and require their own teardown hook.
pub fn create_at(cfg: &Config, folder: &Path, base_ref: &str) -> Result<Created> {
    let (_, main) = crate::repos::locate(folder).ok_or_else(|| anyhow!("{} isn't in a git repository, so Codealong can't make a worktree there.", tilde(folder)))?;
    if has_create_hook(cfg, &main) {
        bail!("{} declares a WorktreeCreate hook, so Codealong can't pin a base commit there.", tilde(&main));
    }
    let slug = pick_slug(&main);
    create_with_git_at(&main, &slug, base_ref)
}

/// Force-removes a git worktree and its branch after its diff has been preserved elsewhere (for
/// discarding experiment trials). Never removes a main checkout or a reusable worktree.
pub fn force_remove(main: &Path, path: &Path, branch: Option<&str>) -> Result<()> {
    let real_main = dunce::canonicalize(main).unwrap_or_else(|_| main.to_path_buf());
    let real_path = dunce::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    if real_path == real_main {
        bail!("Refusing to remove main checkout {}.", tilde(main));
    }
    if crate::reusable::load().ok().and_then(|s| s.get(&real_path.to_string_lossy())) == Some(true) {
        bail!("Refusing to force-remove reusable worktree {}.", tilde(path));
    }
    forget(path);
    let main_s = main.to_string_lossy().into_owned();
    let path_s = path.to_string_lossy().into_owned();
    if path.exists() {
        procs::run("git", &["-C", &main_s, "worktree", "remove", "--force", &path_s], None, GIT_WAIT)
            .map_err(|e| anyhow!("Git couldn't remove worktree {}: {}", tilde(path), last_line(&e.to_string())))?;
    } else {
        let _ = procs::run("git", &["-C", &main_s, "worktree", "prune"], None, CHECK_WAIT);
    }
    if let Some(b) = branch.filter(|b| !b.is_empty()) {
        let _ = procs::run("git", &["-C", &main_s, "branch", "-D", b], None, CHECK_WAIT);
    }
    Ok(())
}

fn create_with_git(main: &Path, slug: &str) -> Result<Created> {
    let base = base_ref(main);
    create_with_git_at(main, slug, &base)
}

fn create_with_git_at(main: &Path, slug: &str, base: &str) -> Result<Created> {
    ensure_excluded(main)?;
    let dir = main.join(".codealong").join("worktrees");
    std::fs::create_dir_all(&dir).map_err(|e| anyhow!("Couldn't make {}: {e}", tilde(&dir)))?;
    let path = dir.join(slug);
    let branch = format!("worktree-{slug}");
    let main_s = main.to_string_lossy().into_owned();
    let path_s = path.to_string_lossy().into_owned();
    procs::run("git", &["-C", &main_s, "worktree", "add", "--no-track", "-b", &branch, &path_s, base], None, GIT_WAIT)
        .map_err(|e| anyhow!("Git couldn't make a worktree in {}: {}", tilde(main), last_line(&e.to_string())))?;
    let path = dunce::canonicalize(&path).unwrap_or(path);
    Ok(Created { path, main: main.to_path_buf(), name: slug.to_string(), branch: Some(branch), by_hook: false })
}

fn create_with_hooks(main: &Path, hooks: &[Hook]) -> Result<Created> {
    let mut created_path: Option<PathBuf> = None;
    for h in hooks {
        let out = procs::sh()
            .and_then(|sh| procs::run_in(&sh, &["-c", &h.command], &h.cwd, &h.env, &h.input, h.timeout))
            .map_err(|e| anyhow!("The repo's WorktreeCreate hook failed: {}", last_line(&e.to_string())))?;
        if !out.ok {
            let why = last_line(&out.err);
            let why = if why.is_empty() { last_line(&out.out) } else { why };
            bail!("The repo's WorktreeCreate hook failed: {why}");
        }
        if let Some(line) = out.out.lines().rev().map(str::trim).find(|l| !l.is_empty()) {
            let p = PathBuf::from(line);
            created_path = Some(if p.is_absolute() { p } else { main.join(p) });
        }
    }
    let path = created_path.ok_or_else(|| anyhow!("The repo's WorktreeCreate hook didn't print a worktree path."))?;
    if !path.is_dir() {
        bail!("The repo's WorktreeCreate hook printed {}, which isn't a folder.", tilde(&path));
    }
    let path = dunce::canonicalize(&path).unwrap_or(path);
    let name = file_name(&path);
    Ok(Created { path, main: main.to_path_buf(), name, branch: None, by_hook: true })
}

/// Cleans up a git-created worktree when launching its session fails right after creation.
/// Hook-made worktrees are left tracked (not torn down blindly here) so Clean up worktree or
/// WorktreeRemove can handle their repo-specific teardown safely.
pub fn rollback(created: &Created) {
    if created.by_hook {
        return;
    }
    forget(&created.path);
    let main = created.main.to_string_lossy();
    let path = created.path.to_string_lossy();
    let _ = procs::run("git", &["-C", &main, "worktree", "remove", &path], None, GIT_WAIT);
    if let Some(branch) = &created.branch {
        let _ = procs::run("git", &["-C", &main, "branch", "-d", branch], None, CHECK_WAIT);
    }
}

// ── A session whose worktree is gone ────────────────────────────────────────────────────────

/// The folder a session goes on in (a resume, a message that wakes it, a fork, a move), and what
/// to tell whoever asked when that isn't its own folder as it was.
#[derive(Clone, Debug, PartialEq)]
pub struct GoesOn {
    pub cwd: PathBuf,
    pub said: Option<String>,
}

/// Where `s` goes on: its own folder while it's there. Where it's gone, its worktree removed once
/// its work was done (Mark as done, Clean up worktree…, its own agent), the worktree is made again
/// where it was, from the branch the session worked on, so the session comes back whole. That
/// takes a worktree whose folder says which it was, under the lane's `.claude/worktrees/` (Claude
/// Code's) or `.codealong/worktrees/` (Codealong's), `lane` being the repo's main checkout it's
/// listed in once its own is gone. A repo that makes its worktrees with a `WorktreeCreate` hook
/// isn't given one by git alone, which would leave out what its hook sets up. Otherwise it goes on
/// in `lane`, as it did before this, and says so.
pub fn goes_on_in(cfg: &Config, s: &Session, lane: &Path) -> GoesOn {
    let cwd = Path::new(&s.cwd);
    if s.cwd.is_empty() || cwd.is_dir() {
        let cwd = if s.cwd.is_empty() { lane } else { cwd };
        return GoesOn { cwd: cwd.to_path_buf(), said: None };
    }
    let root = gone_root(cwd, lane);
    // Only a folder inside the worktree is gone: it goes on in the worktree.
    if let Some(root) = root.as_ref().filter(|r| r.is_dir()) {
        return GoesOn { cwd: root.clone(), said: None };
    }
    let branch = s.branch.as_deref().or(s.folder_branch.as_deref());
    let made = match (root, branch) {
        (Some(root), Some(branch)) => make_again(cfg, lane, &root, branch).map(|()| (root, branch)),
        (Some(_), None) => Err(Some("which branch it was on isn't known".to_string())),
        (None, _) => Err(None),
    };
    match made {
        Ok((root, branch)) => GoesOn {
            cwd: if cwd.is_dir() { cwd.to_path_buf() } else { root.clone() },
            said: Some(format!("Its worktree, {}, was gone, so Codealong made it again from {branch}, without what git doesn't track (installed dependencies, env files).", file_name(&root))),
        },
        Err(why) => GoesOn {
            cwd: lane.to_path_buf(),
            said: Some(format!("Its folder, {}, is gone{}, so it goes on in {}.", tilde(cwd), why.map(|w| format!(" ({w})")).unwrap_or_default(), tilde(lane))),
        },
    }
}

/// `goes_on_in` for a session Codealong runs, before a message wakes it: its agent loads it in its
/// own folder, made again where it was gone, or else in its lane's (acp.rs `resume_cwd`). What to
/// say of it. One that's running is where it is.
pub fn ready_to_wake(cfg: &Config, s: &Session, lane: &Path) -> Option<String> {
    (!s.live).then(|| goes_on_in(cfg, s, lane).said).flatten()
}

/// `message`, then what became of the folder a session goes on in (`GoesOn::said`).
pub fn said_after(message: &str, said: Option<String>) -> String {
    said.map_or_else(|| message.to_string(), |said| format!("{message} {said}"))
}

/// The worktree `cwd` was in, where its folder says which: `<main>/.claude/worktrees/<name>` or
/// `<main>/.codealong/worktrees/<name>`, or a folder inside one.
fn gone_root(cwd: &Path, main: &Path) -> Option<PathBuf> {
    use std::path::Component::Normal;
    let mut parts = cwd.strip_prefix(main).ok()?.components();
    let (Some(Normal(by)), Some(Normal(worktrees)), Some(Normal(name))) = (parts.next(), parts.next(), parts.next()) else {
        return None;
    };
    (matches!(by.to_str(), Some(".claude" | ".codealong")) && worktrees == "worktrees").then(|| main.join(by).join(worktrees).join(name))
}

/// Makes the worktree at `root` again in `main`'s repo, on `branch`: git takes a branch that only
/// one remote has too, and makes it track that. Why not, when it can't.
fn make_again(cfg: &Config, main: &Path, root: &Path, branch: &str) -> std::result::Result<(), Option<String>> {
    if branch == "HEAD" || branch.starts_with('-') {
        return Err(Some("it wasn't on a branch".into()));
    }
    if has_create_hook(cfg, main) {
        return Err(Some("the repo makes its worktrees with a WorktreeCreate hook".into()));
    }
    if root.starts_with(main.join(".codealong")) {
        ensure_excluded(main).map_err(|e| Some(e.to_string()))?;
    }
    if let Some(parent) = root.parent() {
        std::fs::create_dir_all(parent).map_err(|e| Some(format!("couldn't make {}: {e}", tilde(parent))))?;
    }
    let main_s = main.to_string_lossy();
    // Not `git worktree prune` first, which would drop every worktree whose folder is missing (one
    // on a drive that isn't mounted, say), not only this one. One git still lists, its folder
    // deleted by hand, stays where it is, and git says why below: Codealong's own removals unlist
    // what they remove.
    match procs::run("git", &["-C", &main_s, "worktree", "add", &root.to_string_lossy(), branch], None, GIT_WAIT) {
        Ok(_) => Ok(()),
        // Another request for the same session made it first.
        Err(_) if root.is_dir() => Ok(()),
        Err(e) => Err(Some(format!("git couldn't make it again: {}", last_line(&e.to_string()).trim_start_matches("fatal: ")))),
    }
}

/// The ref a new worktree starts from: the repo's default remote branch (`origin/main`, etc.),
/// falling back to `HEAD` when there is no remote default branch.
fn base_ref(main: &Path) -> String {
    crate::repos::load_checkout(main).and_then(|c| crate::repos::default_branch(&c)).unwrap_or_else(|| "HEAD".into())
}

/// The repo's `WorktreeCreate` hooks from the first account whose harness would run them, and why
/// they won't run when hooks are declared that none would.
fn setup_hooks(cfg: &Config, main: &Path, name: &str) -> (Vec<Hook>, Option<String>) {
    let mut skipped = None;
    for account in &cfg.accounts {
        let Some(adapter) = harness::of(account) else { continue };
        match adapter.setup_worktree(&Ctx::of(account), main, name) {
            Ok(hooks) if !hooks.is_empty() => return (hooks, None),
            Ok(_) => {}
            Err(why) => skipped = skipped.or(Some(why)),
        }
    }
    (Vec::new(), skipped)
}

/// Adds `.codealong/worktrees/` to the repo's `info/exclude` when not already listed, so worktrees
/// under `.codealong/worktrees/` never show as untracked files while `.codealong/config.toml` and
/// other committed team files remain visible to git.
fn ensure_excluded(main: &Path) -> Result<()> {
    let main_s = main.to_string_lossy();
    let git_dir = procs::run("git", &["-C", &main_s, "rev-parse", "--git-common-dir"], None, CHECK_WAIT)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .map(|s| {
            let p = PathBuf::from(s);
            if p.is_absolute() { p } else { main.join(p) }
        })
        .unwrap_or_else(|| main.join(".git"));
    ensure_excluded_in(&git_dir.join("info").join("exclude"))
}

fn ensure_excluded_in(exclude: &Path) -> Result<()> {
    let existing = std::fs::read_to_string(exclude).unwrap_or_default();
    if existing.lines().any(|l| matches!(l.trim(), ".codealong/worktrees/" | ".codealong/worktrees" | "/.codealong/worktrees/" | "/.codealong/worktrees")) {
        return Ok(());
    }
    if let Some(parent) = exclude.parent() {
        std::fs::create_dir_all(parent).map_err(|e| anyhow!("Couldn't prepare {}: {e}", tilde(parent)))?;
    }
    let mut next = existing;
    if !next.is_empty() && !next.ends_with('\n') {
        next.push('\n');
    }
    next.push_str(".codealong/worktrees/\n");
    std::fs::write(exclude, next).map_err(|e| anyhow!("Couldn't update {}: {e}", tilde(exclude)))
}

/// Picks a short, readable, unused slug for a worktree and branch in `main`.
fn pick_slug(main: &Path) -> String {
    let dir = main.join(".codealong").join("worktrees");
    let main_s = main.to_string_lossy().into_owned();
    let taken = |slug: &str| {
        if dir.join(slug).exists() {
            return true;
        }
        let branch = format!("refs/heads/worktree-{slug}");
        procs::run("git", &["-C", &main_s, "rev-parse", "--verify", "--quiet", &branch], None, CHECK_WAIT).is_ok()
    };
    let mut b = [0u8; 4];
    for attempt in 0..8 {
        crate::os::system::random_bytes(&mut b);
        let adj = ADJECTIVES[b[0] as usize % ADJECTIVES.len()];
        let noun = NOUNS[b[1] as usize % NOUNS.len()];
        let candidate = if attempt < 4 { format!("{adj}-{noun}") } else { format!("{adj}-{noun}-{:02x}{:02x}", b[2], b[3]) };
        if !taken(&candidate) {
            return candidate;
        }
    }
    format!("wt-{}", &crate::util::new_session_id()[..8])
}

fn last_line(s: &str) -> &str {
    s.lines().rev().map(str::trim).find(|l| !l.is_empty()).unwrap_or("")
}

// ── Tracking Codealong-created worktrees (made-worktrees.json) ───────────────────────────────

fn store_path() -> PathBuf {
    support_dir().join("made-worktrees.json")
}

struct Cache {
    mtime: Option<SystemTime>,
    paths: Vec<PathBuf>,
}

static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();

fn cache() -> &'static Mutex<Cache> {
    CACHE.get_or_init(|| Mutex::new(Cache { mtime: None, paths: Vec::new() }))
}

fn tracked_paths() -> Vec<PathBuf> {
    let path = store_path();
    let mtime = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
    let mut guard = cache().lock().unwrap_or_else(|e| e.into_inner());
    if guard.mtime == mtime && mtime.is_some() {
        return guard.paths.clone();
    }
    let loaded: Store = store::read(&path, WHAT).ok().flatten().unwrap_or_default();
    let paths: Vec<PathBuf> = loaded.worktrees.into_iter().map(|e| PathBuf::from(e.path)).collect();
    guard.mtime = mtime;
    guard.paths = paths.clone();
    paths
}

fn invalidate_cache() {
    if let Ok(mut guard) = cache().lock() {
        guard.mtime = None;
    }
}

/// Records `created` in `made-worktrees.json`, pruning entries whose folders are gone.
pub fn remember(created: &Created) {
    let entry_path = created.path.to_string_lossy().into_owned();
    if let Err(e) = store::change(&store_path(), WHAT, |s: &mut Store| {
        s.worktrees.retain(|e| e.path != entry_path && Path::new(&e.path).exists());
        s.worktrees.push(Entry { path: entry_path.clone(), branch: created.branch.clone(), at: now_ms() });
        true
    }) {
        eprintln!("codealong: couldn't save made-worktrees.json: {e:#}");
    }
    invalidate_cache();
}

/// Removes `path` from `made-worktrees.json` once the worktree is gone.
pub fn forget(path: &Path) {
    let real = dunce::canonicalize(path).ok();
    if let Err(e) = store::change(&store_path(), WHAT, |s: &mut Store| {
        let before = s.worktrees.len();
        s.worktrees.retain(|e| {
            let ep = Path::new(&e.path);
            ep != path && real.as_deref().is_none_or(|r| ep != r && dunce::canonicalize(ep).ok().as_deref() != Some(r))
        });
        s.worktrees.len() != before
    }) {
        eprintln!("codealong: couldn't update made-worktrees.json: {e:#}");
    }
    invalidate_cache();
}

/// Whether `path` is a worktree Codealong created (either under `.codealong/worktrees/` or
/// recorded in `made-worktrees.json`, e.g. from a `WorktreeCreate` hook).
pub fn is_tracked(path: &str) -> bool {
    let p = Path::new(path);
    if crate::repos::made_by_codealong(p) {
        return true;
    }
    let tracked = tracked_paths();
    tracked.iter().any(|t| t == p)
}

/// Attaches `Session::own_worktree` to any session without one whose `cwd` sits inside a worktree
/// Codealong created, so Mark as done cleans it up through `cleanup::after_end`. Automatic PR
/// review helpers (`Helper::pr`) are skipped: they start with `worktree: false` inside the PR's
/// existing worktree and never own it.
pub fn attach_own(sessions: &mut [Session]) {
    let tracked = tracked_paths();
    attach_own_from(sessions, &tracked);
}

fn attach_own_from(sessions: &mut [Session], tracked: &[PathBuf]) {
    let mut tracked_map: HashMap<&Path, &Path> = HashMap::with_capacity(tracked.len());
    let mut names: HashSet<&std::ffi::OsStr> = HashSet::with_capacity(tracked.len());
    let mut nameless = false;
    for w in tracked {
        let p = w.as_path();
        tracked_map
            .entry(p)
            .and_modify(|cur| {
                if p.as_os_str().len() > cur.as_os_str().len() {
                    *cur = p;
                }
            })
            .or_insert(p);
        match p.file_name() {
            Some(n) => {
                names.insert(n);
            }
            None => nameless = true,
        }
    }
    for s in sessions {
        if s.own_worktree.is_some() || s.helper.as_ref().is_some_and(|h| h.pr.is_some()) || s.cwd.is_empty() {
            continue;
        }
        let cwd = Path::new(&s.cwd);
        // Deepest tracked worktree that holds `cwd`: `ancestors()` walks deepest-first.
        let matched = (!tracked_map.is_empty())
            .then(|| {
                cwd.ancestors()
                    .filter(|a| nameless || a.file_name().is_some_and(|n| names.contains(n)))
                    .find_map(|a| tracked_map.get(a).copied())
            })
            .flatten()
            .map(Path::to_path_buf)
            .or_else(|| s.cwd.contains(".codealong").then(|| codealong_worktree_ancestor(cwd)).flatten());
        if let Some(wt) = matched {
            s.own_worktree = Some(wt.to_string_lossy().into_owned());
        }
    }
}

/// The `.codealong/worktrees/<slug>` ancestor of `cwd`, if `cwd` sits inside one.
fn codealong_worktree_ancestor(cwd: &Path) -> Option<PathBuf> {
    let mut cur = Some(cwd);
    while let Some(d) = cur {
        if crate::repos::made_by_codealong(d) {
            return Some(d.to_path_buf());
        }
        cur = d.parent();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::session;

    fn git(dir: &Path, args: &[&str]) -> String {
        procs::run("git", &[&["-C", &dir.to_string_lossy()], args].concat(), None, CHECK_WAIT).expect("git command failed")
    }

    fn init_repo(name: &str) -> crate::fixtures::Scratch {
        let dir = crate::fixtures::scratch(name);
        git(&dir, &["init", "-b", "main"]);
        git(&dir, &["config", "user.email", "test@example.com"]);
        git(&dir, &["config", "user.name", "Test"]);
        std::fs::write(dir.join("README.md"), "hello\n").unwrap();
        git(&dir, &["add", "README.md"]);
        git(&dir, &["commit", "-m", "init"]);
        dir
    }

    #[test]
    fn creates_worktree_under_dot_codealong_and_excludes_it() {
        let main = init_repo("wt-create-git");
        let cfg = Config::default();
        let created = create_with_slug(&cfg, &main, "calm-otter").unwrap();
        assert!(!created.by_hook);
        assert_eq!(created.name, "calm-otter");
        assert_eq!(created.branch.as_deref(), Some("worktree-calm-otter"));
        assert!(created.path.ends_with(".codealong/worktrees/calm-otter"));
        assert!(created.path.is_dir());
        assert!(crate::repos::made_by_codealong(&created.path));

        // Only `.codealong/worktrees/` is excluded, so main's git status stays clean while
        // committed team settings under `.codealong/config.toml` remain visible to git.
        let exclude = std::fs::read_to_string(main.join(".git/info/exclude")).unwrap();
        assert!(exclude.lines().any(|l| l.trim() == ".codealong/worktrees/"));
        assert!(git(&main, &["status", "--porcelain"]).trim().is_empty());
        std::fs::write(main.join(".codealong/config.toml"), "review = true\n").unwrap();
        let st = git(&main, &["status", "--porcelain", "-uall"]);
        assert!(st.contains(".codealong/config.toml"), "expected config.toml in status, got: {st}");
        assert!(!st.contains(".codealong/worktrees"), "worktrees should be excluded, got: {st}");
        std::fs::remove_file(main.join(".codealong/config.toml")).unwrap();

        // Calling ensure_excluded again doesn't duplicate the entry.
        ensure_excluded(&main).unwrap();
        let exclude2 = std::fs::read_to_string(main.join(".git/info/exclude")).unwrap();
        assert_eq!(exclude2.lines().filter(|l| l.trim() == ".codealong/worktrees/").count(), 1);

        // Rollback removes both the worktree folder and its branch.
        rollback(&created);
        assert!(!created.path.exists());
        assert!(procs::run("git", &["-C", &main.to_string_lossy(), "rev-parse", "--verify", "refs/heads/worktree-calm-otter"], None, CHECK_WAIT).is_err());
    }

    #[test]
    fn bases_new_worktree_on_origin_default_branch_when_present() {
        let root = crate::fixtures::scratch("wt-create-remote");
        let bare = root.join("origin.git");
        std::fs::create_dir_all(&bare).unwrap();
        git(&bare, &["init", "--bare", "-b", "main"]);

        let main = root.join("app");
        std::fs::create_dir_all(&main).unwrap();
        git(&main, &["init", "-b", "main"]);
        git(&main, &["config", "user.email", "test@example.com"]);
        git(&main, &["config", "user.name", "Test"]);
        std::fs::write(main.join("a.txt"), "v1\n").unwrap();
        git(&main, &["add", "a.txt"]);
        git(&main, &["commit", "-m", "v1"]);
        git(&main, &["remote", "add", "origin", &bare.to_string_lossy()]);
        git(&main, &["push", "-u", "origin", "main"]);
        let remote_head = git(&main, &["rev-parse", "origin/main"]).trim().to_string();

        // Advance local main ahead of origin/main; new worktree should still start from origin/main.
        std::fs::write(main.join("a.txt"), "v2\n").unwrap();
        git(&main, &["add", "a.txt"]);
        git(&main, &["commit", "-m", "local only"]);

        let p = plan(&Config::default(), &main).unwrap();
        assert_eq!(p.base, "origin/main");

        let created = create_with_slug(&Config::default(), &main, "sage-fox").unwrap();
        let wt_head = git(&created.path, &["rev-parse", "HEAD"]).trim().to_string();
        assert_eq!(wt_head, remote_head);
        // `--no-track` keeps the new branch from tracking `origin/main`.
        assert!(procs::run("git", &["-C", &main.to_string_lossy(), "config", "branch.worktree-sage-fox.remote"], None, CHECK_WAIT).is_err());
    }

    #[test]
    fn runs_worktree_create_hook_when_trusted_and_refuses_when_untrusted() {
        let main = init_repo("wt-create-hook");
        let home = crate::fixtures::scratch("wt-create-hook-home");
        std::fs::create_dir_all(main.join(".claude")).unwrap();
        let target = main.join(".codealong/hook-made");
        let script = format!("mkdir -p '{}' && echo '{}'", target.display(), target.display());
        std::fs::write(
            main.join(".claude/settings.json"),
            serde_json::json!({
                "hooks": {
                    "WorktreeCreate": [{
                        "hooks": [{ "type": "command", "command": script }]
                    }]
                }
            })
            .to_string(),
        )
        .unwrap();

        let cfg: Config = toml::from_str(&format!("[[accounts]]\nname = \"claude\"\nharness = \"claude\"\nhome = {:?}\n", home.to_string_lossy())).unwrap();

        // Untrusted account refuses to run the hook.
        let err = create_with_slug(&cfg, &main, "brisk-lark").unwrap_err().to_string();
        assert!(err.contains("doesn't trust"), "expected trust error, got: {err}");
        assert!(!target.exists());

        // Plan reports skipped without touching disk.
        let p = plan(&cfg, &main).unwrap();
        assert!(p.hooks.is_empty());
        assert!(p.skipped.as_deref().is_some_and(|s| s.contains("doesn't trust")));

        // Trust the repo for the Claude account and retry: hook runs and returns the path.
        crate::harness::of(&cfg.accounts[0]).unwrap().before_start(&cfg.accounts[0], &main);
        let p2 = plan(&cfg, &main).unwrap();
        assert_eq!(p2.hooks.len(), 1);
        assert!(p2.skipped.is_none());

        let created = create_with_slug(&cfg, &main, "brisk-lark").unwrap();
        assert!(created.by_hook);
        assert_eq!(created.path, dunce::canonicalize(&target).unwrap());
    }

    #[test]
    fn attaches_own_worktree_for_tracked_and_codealong_paths() {
        let wt1 = PathBuf::from("/r/app/.codealong/worktrees/calm-otter");
        let wt2 = PathBuf::from("/tmp/hook-wt");
        let mut s1 = session("antigravity:ag:1");
        s1.cwd = "/r/app/.codealong/worktrees/calm-otter/sub".into();
        let mut s2 = session("codex:cx:2");
        s2.cwd = "/tmp/hook-wt".into();
        let mut s3 = session("claude:cl:3");
        s3.cwd = "/r/app/.codealong/worktrees/calm-otter".into();
        s3.own_worktree = Some("/r/app/.claude/worktrees/existing".into());
        let mut s4 = session("antigravity:ag:4");
        s4.cwd = "/r/app".into();
        let mut s5 = session("codex:cx:5");
        s5.cwd = "/r/app/.codealong/worktrees/calm-otter".into();
        s5.helper = Some(crate::model::Helper { pr: Some("acme/app#499".into()), ..Default::default() });
        let mut s6 = session("codex:cx:6");
        s6.cwd = "/tmp/hook-wt".into();
        s6.helper = Some(crate::model::Helper { pr: Some("acme/app#499".into()), ..Default::default() });

        let mut sessions = vec![s1, s2, s3, s4, s5, s6];
        attach_own_from(&mut sessions, &[wt2.clone()]);
        assert_eq!(sessions[0].own_worktree.as_deref(), Some(wt1.to_str().unwrap()));
        assert_eq!(sessions[1].own_worktree.as_deref(), Some("/tmp/hook-wt"));
        // Existing own_worktree is never overwritten.
        assert_eq!(sessions[2].own_worktree.as_deref(), Some("/r/app/.claude/worktrees/existing"));
        assert_eq!(sessions[3].own_worktree, None);
        // PR review helpers run inside the PR's worktree (`worktree: false`) and never own it.
        assert_eq!(sessions[4].own_worktree, None);
        assert_eq!(sessions[5].own_worktree, None);
    }

    #[test]
    fn create_at_pins_specific_commit_and_force_remove_cleans_unpushed_work() {
        let main = init_repo("wt-create-at");
        let first_sha = git(&main, &["rev-parse", "HEAD"]).trim().to_string();
        std::fs::write(main.join("README.md"), "second\n").unwrap();
        git(&main, &["add", "."]);
        git(&main, &["commit", "-m", "second"]);

        // Pinned to `first_sha`, not `HEAD`.
        let created = create_at(&Config::default(), &main, &first_sha).unwrap();
        assert_eq!(git(&created.path, &["rev-parse", "HEAD"]).trim(), first_sha);

        // Leave an unpushed commit + dirty file and verify force_remove cleans both.
        std::fs::write(created.path.join("dirty.txt"), "experiment edit\n").unwrap();
        git(&created.path, &["add", "."]);
        git(&created.path, &["commit", "-m", "trial edit"]);
        std::fs::write(created.path.join("untracked.txt"), "extra\n").unwrap();

        force_remove(&main, &created.path, created.branch.as_deref()).unwrap();
        assert!(!created.path.exists());
        // Refusing main checkout protects the repo.
        assert!(force_remove(&main, &main, None).is_err());
    }

    fn in_folder(cwd: &Path, branch: Option<&str>) -> Session {
        Session { cwd: cwd.to_string_lossy().into_owned(), branch: branch.map(Into::into), ..session("claude:a:1") }
    }

    #[test]
    fn a_session_whose_worktree_is_gone_goes_on_in_it_made_again_from_its_branch() {
        let main = init_repo("wt-gone-again");
        let cfg = Config::default();
        let root = main.join(".claude/worktrees/brave-otter");
        git(&main, &["worktree", "add", "-b", "worktree-brave-otter", &root.to_string_lossy()]);
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/lib.rs"), "pub fn work() {}\n").unwrap();
        git(&root, &["add", "."]);
        git(&root, &["commit", "-m", "work"]);
        git(&main, &["worktree", "remove", &root.to_string_lossy()]);
        let s = in_folder(&root.join("src"), Some("worktree-brave-otter"));

        let goes = goes_on_in(&cfg, &s, &main);
        assert_eq!(goes.cwd, root.join("src"));
        assert!(root.join("src/lib.rs").is_file(), "its work is back");
        assert_eq!(git(&root, &["branch", "--show-current"]).trim(), "worktree-brave-otter");
        assert!(goes.said.as_deref().is_some_and(|w| w.starts_with("Its worktree, brave-otter, was gone, so Codealong made it again from worktree-brave-otter")), "{goes:?}");
        // There now, so there's nothing to say.
        assert_eq!(goes_on_in(&cfg, &s, &main), GoesOn { cwd: root.join("src"), said: None });
        // Another worktree whose folder went missing (a drive that isn't mounted) stays listed.
        let away = main.join(".claude/worktrees/away");
        git(&main, &["worktree", "add", "-b", "worktree-away", &away.to_string_lossy()]);
        std::fs::remove_dir_all(&away).unwrap();
        git(&main, &["worktree", "remove", &root.to_string_lossy()]);
        assert_eq!(goes_on_in(&cfg, &s, &main).cwd, root.join("src"));
        assert!(git(&main, &["worktree", "list", "--porcelain"]).contains(".claude/worktrees/away"), "its listing went");
        // A folder inside it that git doesn't keep is gone: it goes on in the worktree.
        let build = in_folder(&root.join("target/debug"), Some("worktree-brave-otter"));
        assert_eq!(goes_on_in(&cfg, &build, &main), GoesOn { cwd: root.clone(), said: None });
    }

    #[test]
    fn a_worktree_made_again_takes_a_branch_only_its_remote_has() {
        let main = init_repo("wt-gone-remote");
        let remote = crate::fixtures::scratch("wt-gone-remote-origin");
        git(&remote, &["init", "--bare", "-b", "main"]);
        git(&main, &["remote", "add", "origin", &remote.to_string_lossy()]);
        let root = main.join(".codealong/worktrees/calm-otter");
        git(&main, &["worktree", "add", "-b", "worktree-calm-otter", &root.to_string_lossy()]);
        std::fs::write(root.join("pushed.txt"), "on the remote\n").unwrap();
        git(&root, &["add", "."]);
        git(&root, &["commit", "-m", "pushed"]);
        git(&root, &["push", "-q", "origin", "worktree-calm-otter"]);
        git(&main, &["worktree", "remove", &root.to_string_lossy()]);
        git(&main, &["branch", "-D", "worktree-calm-otter"]);

        let goes = goes_on_in(&Config::default(), &in_folder(&root, Some("worktree-calm-otter")), &main);
        assert_eq!(goes.cwd, root);
        assert!(root.join("pushed.txt").is_file());
        assert_eq!(git(&root, &["rev-parse", "--abbrev-ref", "@{upstream}"]).trim(), "origin/worktree-calm-otter");
    }

    #[test]
    fn a_session_whose_worktree_cant_be_made_again_goes_on_in_its_lane_and_says_why() {
        let main = init_repo("wt-gone-lane");
        let cfg = Config::default();
        let goes = |cwd: &Path, branch: Option<&str>| goes_on_in(&cfg, &in_folder(cwd, branch), &main);
        let said = |cwd: &Path, branch: Option<&str>| {
            let goes = goes(cwd, branch);
            assert_eq!(goes.cwd, *main, "{cwd:?}");
            goes.said.unwrap_or_default()
        };

        // Its branch went with it.
        let root = main.join(".claude/worktrees/quiet-heron");
        let gone = said(&root, Some("worktree-quiet-heron"));
        assert!(gone.starts_with(&format!("Its folder, {}, is gone (git couldn't make it again: ", tilde(&root))), "{gone}");
        assert!(gone.ends_with(&format!(", so it goes on in {}.", tilde(&main))), "{gone}");
        assert!(!root.exists());
        // Its branch is the main checkout's.
        assert!(said(&main.join(".claude/worktrees/x"), Some("main")).contains("git couldn't make it again"));
        assert!(said(&main.join(".claude/worktrees/y"), Some("HEAD")).contains("(it wasn't on a branch)"));
        assert!(said(&main.join(".claude/worktrees/z"), None).contains("(which branch it was on isn't known)"));
        // A folder that doesn't say which worktree it was in, such as a sibling of the checkout.
        let sibling = main.with_file_name("wt-gone-lane-sibling");
        assert_eq!(said(&sibling, Some("main")), format!("Its folder, {}, is gone, so it goes on in {}.", tilde(&sibling), tilde(&main)));
        // Its own folder, or none, as it is.
        assert_eq!(goes(&main, None), GoesOn { cwd: main.to_path_buf(), said: None });
        assert_eq!(goes(Path::new(""), None), GoesOn { cwd: main.to_path_buf(), said: None });
    }

    #[test]
    fn gone_root_names_the_worktree_a_folder_was_in() {
        let main = Path::new("/r/app");
        assert_eq!(gone_root(Path::new("/r/app/.claude/worktrees/brave-otter"), main), Some(PathBuf::from("/r/app/.claude/worktrees/brave-otter")));
        assert_eq!(gone_root(Path::new("/r/app/.codealong/worktrees/calm-otter/src/ui"), main), Some(PathBuf::from("/r/app/.codealong/worktrees/calm-otter")));
        assert_eq!(gone_root(Path::new("/r/app/.claude/worktrees"), main), None);
        assert_eq!(gone_root(Path::new("/r/app/src/worktrees/x"), main), None);
        assert_eq!(gone_root(Path::new("/r/app/.claude/worktrees/../../etc"), main), None);
        assert_eq!(gone_root(Path::new("/r/app-topic"), main), None);
    }

    #[test]
    fn attach_own_picks_deepest_tracked_worktree_or_codealong_ancestor() {
        let mut sessions = vec![
            Session { cwd: "/r/wt/sub/dir".into(), ..session("claude:k:nested") },
            Session { cwd: "/r/wt".into(), ..session("claude:k:exact") },
            Session { cwd: "/r/app/.codealong/worktrees/calm-otter/src".into(), ..session("claude:k:fallback") },
            Session { cwd: "/r/other".into(), ..session("claude:k:none") },
            Session { cwd: "/r/wt/sub".into(), helper: Some(crate::model::Helper { pr: Some("o/r#1".into()), ..Default::default() }), ..session("claude:k:review") },
            Session { cwd: "/r/wt".into(), own_worktree: Some("/already".into()), ..session("claude:k:kept") },
        ];
        attach_own_from(&mut sessions, &[PathBuf::from("/r/wt"), PathBuf::from("/r/wt/sub")]);
        let own: Vec<Option<&str>> = sessions.iter().map(|s| s.own_worktree.as_deref()).collect();
        assert_eq!(
            own,
            vec![
                Some("/r/wt/sub"),
                Some("/r/wt"),
                Some("/r/app/.codealong/worktrees/calm-otter"),
                None,
                None,
                Some("/already"),
            ]
        );
    }
}
