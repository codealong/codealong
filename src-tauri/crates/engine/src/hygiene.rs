//! What's left running of old sessions, for `codealong hygiene`: a Mac with dozens of agents
//! fills its memory with processes nobody will use again, and an orchestrator's loop ends them.
//!
//! Five kinds, all judged against the board, so this never runs without the app's (`judge`):
//!
//! - a session's own process (the agent, with what it runs), once the session has been quiet
//!   for the wait and isn't working or waiting on its user, unless it's archived. Only a
//!   terminal's (`Surface::Cli`), never an app's or one Codealong runs itself, and never a
//!   process another live session that isn't old shares (OpenCode shows several in one). One
//!   that has scheduled a wakeup inside its process that's still to come (`Adapter::wakes_at`:
//!   a loop's next tick, a check in two days) is kept and said to be (`Kept`): its process is
//!   all that would fire it. Once it fires, its turn makes it active again;
//! - older copies of a background job's attach client: its `attach_command` run in a second tab,
//!   the newest kept;
//! - a harness's background process whose parent has gone (`Adapter::leftover`), unless a live
//!   session runs under it;
//! - dev servers and watchers (`is_dev`, or anything listening on a port) in a linked worktree
//!   none of whose sessions has been active for the wait. Never in a repo's main checkout, where
//!   a person runs theirs;
//! - what an archived session left running on its own (`left_by_archived`): its parent has gone, it
//!   runs a file in that session's own scratch folder, by its whole path (`Processes::in_scratch`),
//!   and its environment names that session and no other (`harness::started_under`). Either alone
//!   isn't enough (Docker's backend and gpg-agent, started from an agent's shell, name its session
//!   for as long as they run), and a folder it only runs in, or names, says nothing. The session
//!   has ended, is archived or done, whose scratch folder goes too (job_sweep.rs), and has been
//!   quiet for the wait, and so has the one it goes on as, if it moved; no archived bot keeps
//!   either, and no helper of theirs is at work. One that listens on a port stays, with any over
//!   it, since a person or another session may be using it, and so does an app (`.app`), which may
//!   be on the screen. macOS doesn't show the environment of its own programs, so a script
//!   `/bin/zsh` or `/bin/bash` runs isn't known for a session's, and stays.
//!
//! Ending one (`end`) checks first that its pid still runs the same command, asks it and then its
//! child processes to end (SIGTERM), kills what's still there after a while (SIGKILL), and sweeps
//! once more for dev processes that came back in the worktrees it cleared: an Nx daemon starts
//! again as its dev server shuts down. Every process is the user's own, and a session's
//! conversation stays on disk to resume.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Component, Path};
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::util::span;
use crate::model::{Board, Harness, Lane, Origin, Session, Status, Surface};
use crate::proctable::{children_of, descendants, signal, wait_gone, Target};
pub use codealong_sys::proctable::{processes, Proc};

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    /// A quiet session's own process.
    Session,
    /// An older copy of a background job's attach client.
    Attach,
    /// A harness's background process whose parent has gone.
    Orphan,
    /// A dev server or watcher in a linked worktree with no session at work.
    Dev,
    /// What an archived session left running on its own, out of its scratch folder.
    Scratch,
}

/// A process to end, with its child processes.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Found {
    pub pid: u32,
    pub kind: Kind,
    /// Why, in words.
    pub why: String,
    pub command: String,
    pub age_ms: i64,
    /// How long what it belongs to has been quiet: its session, or its worktree's sessions.
    pub quiet_ms: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worktree: Option<String>,
    /// A background job's process: its harness stops the job, as Close does, rather than a
    /// signal that its service may take for a crash.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub job: bool,
    /// Its child processes and theirs, by pid, as listed when it was found.
    pub children: Vec<u32>,
    /// What it and they hold of memory, compressed and swapped included, in bytes.
    pub memory: u64,
}

/// A quiet session's process left running, and why.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Kept {
    pub pid: u32,
    pub session: String,
    pub why: String,
    /// When it wakes itself.
    pub wakes_at: i64,
}

/// What `judge` found to end, and the quiet sessions' processes it keeps.
#[derive(Debug, Default)]
pub struct Judged {
    pub found: Vec<Found>,
    pub kept: Vec<Kept>,
}

/// What a process can be judged by besides the board and the process table: the folder it runs
/// in, the processes listening on a port, and when a session wakes itself.
pub struct Scene<'a> {
    pub board: &'a Board,
    pub procs: &'a [Proc],
    pub now: i64,
    pub after_ms: i64,
    /// Never these: the command's own process and those above it, the app.
    pub protected: &'a HashSet<u32>,
    pub cwd: &'a dyn Fn(u32) -> Option<String>,
    pub listening: &'a HashSet<u32>,
    /// A linked worktree, by its folder (`.git` is a file there, not a folder).
    pub linked: &'a dyn Fn(&str) -> bool,
    /// The next time after `now` (the last argument) a session whose process started at the
    /// one before wakes itself (`Adapter::wakes_at`). Asked only of a session whose process would
    /// otherwise go, since it may read the session's records.
    pub wakes: &'a dyn Fn(&Session, i64, i64) -> Option<i64>,
    /// The sessions a process's environment says started it (`harness::started_under`). Asked only
    /// of a process with no parent left, as it reads that process.
    pub under: &'a dyn Fn(u32) -> Vec<(Harness, String)>,
    /// A harness's archived sessions of an id, one for each account that has it, and those they go
    /// on as since they moved (`Session::moved_to`). `board` has only those that still run
    /// (`with_archived_snapshot`), so the rest are asked for, and only for a process that would
    /// otherwise go.
    pub archived: &'a dyn Fn(Harness, &str) -> Vec<Session>,
}

/// Everything to end, the session processes first, and the session processes kept.
pub fn judge(scene: &Scene) -> Judged {
    let Scene { board, procs, now, after_ms, protected, .. } = *scene;
    let by_pid: HashMap<u32, &Proc> = procs.iter().map(|p| (p.pid, p)).collect();
    let kids = children_of(procs);
    let sessions: Vec<(&Session, &Lane)> = board.lanes.iter().filter(|l| l.device.is_none()).flat_map(|l| l.sessions.iter().filter(|s| s.visitor.is_none()).map(move |s| (s, l))).collect();
    let quiet = |s: &Session| now - s.last_activity;
    let old = |s: &Session| is_old(s, now, after_ms);
    let mut found = Vec::new();
    let mut kept = Vec::new();

    // Sessions' own processes.
    for (s, lane) in &sessions {
        let Some(pid) = s.pid.filter(|p| by_pid.contains_key(p) && !protected.contains(p)) else { continue };
        if !s.live || s.surface != Surface::Cli || s.hosted || !old(s) {
            continue;
        }
        // Another session by itself, not by its key: a harness that lists one under its key twice
        // gives both the process, and only the stale one is old.
        if sessions.iter().any(|(o, _)| !std::ptr::eq(*o, *s) && o.live && o.pid == Some(pid) && !old(o)) || found.iter().any(|f: &Found| f.pid == pid) {
            continue;
        }
        if let Some(at) = (scene.wakes)(s, by_pid[&pid].started, now) {
            let due = if at - now < 2 * 60_000 { "now".to_string() } else { format!("in {}", span(at - now)) };
            kept.push(Kept { pid, session: s.key.clone(), why: format!("“{}” waits on a check it scheduled itself, due {due}", s.title), wakes_at: at });
            continue;
        }
        let archived = if s.archived { ", archived" } else { "" };
        found.push(Found {
            pid,
            kind: Kind::Session,
            why: format!("“{}” ({}{archived}) has been quiet {}", s.title, word(&s.status), span(quiet(s))),
            command: by_pid[&pid].command.clone(),
            age_ms: by_pid[&pid].age_ms,
            quiet_ms: quiet(s),
            session: Some(s.key.clone()),
            worktree: Some(lane.id.clone()),
            job: s.attach_command.is_some(),
            children: Vec::new(),
            memory: 0,
        });
    }

    // Older copies of a background job's attach client.
    for (s, lane) in &sessions {
        let Some(attach) = s.attach_command.as_deref() else { continue };
        let mut clients: Vec<&Proc> = procs.iter().filter(|p| same_args(&p.command, attach)).collect();
        clients.sort_by_key(|p| p.age_ms);
        for p in clients.into_iter().skip(1).filter(|p| p.age_ms >= after_ms && !protected.contains(&p.pid)) {
            found.push(Found {
                pid: p.pid,
                kind: Kind::Attach,
                why: format!("an older copy of `{attach}` for “{}”, open {}", s.title, span(p.age_ms)),
                command: p.command.clone(),
                age_ms: p.age_ms,
                quiet_ms: p.age_ms,
                session: Some(s.key.clone()),
                worktree: Some(lane.id.clone()),
                job: false,
                children: Vec::new(),
                memory: 0,
            });
        }
    }

    // A harness's background processes left with no parent.
    let live_pids: HashSet<u32> = sessions.iter().filter(|(s, _)| s.live).filter_map(|(s, _)| s.pid).collect();
    for p in procs {
        if p.ppid != 1 || p.age_ms < after_ms || protected.contains(&p.pid) || !crate::harness::all().any(|a| a.leftover(&p.command)) {
            continue;
        }
        if descendants(&kids, p.pid).iter().chain([&p.pid]).any(|x| live_pids.contains(x)) {
            continue;
        }
        found.push(Found {
            pid: p.pid,
            kind: Kind::Orphan,
            why: format!("a background process whose parent has gone, running {}", span(p.age_ms)),
            command: p.command.clone(),
            age_ms: p.age_ms,
            quiet_ms: p.age_ms,
            session: None,
            worktree: None,
            job: false,
            children: Vec::new(),
            memory: 0,
        });
    }

    // Dev stacks in linked worktrees nobody's at work in.
    let quiet_lanes: Vec<(&Lane, i64)> = board
        .lanes
        .iter()
        .filter(|l| l.device.is_none() && l.origin != Origin::Main && (scene.linked)(&l.id))
        .filter_map(|l| Some((l, quiet_for(l, now).filter(|q| *q >= after_ms)?)))
        .collect();
    let all_lanes: Vec<&str> = board.lanes.iter().filter(|l| l.device.is_none()).map(|l| l.id.as_str()).collect();
    let in_session: HashSet<u32> = live_pids.iter().flat_map(|&p| descendants(&kids, p).into_iter().chain([p])).collect();
    let dev_lane = |p: &Proc| -> Option<&str> {
        if !(is_dev(&p.command) || scene.listening.contains(&p.pid)) || in_session.contains(&p.pid) || protected.contains(&p.pid) {
            return None;
        }
        lane_of(&p.command, (scene.cwd)(p.pid).as_deref(), &all_lanes)
    };
    let mut roots: BTreeSet<u32> = BTreeSet::new();
    for p in procs.iter().filter(|p| p.age_ms >= after_ms) {
        let Some(lane) = dev_lane(p) else { continue };
        if !quiet_lanes.iter().any(|(l, _)| l.id == lane) {
            continue;
        }
        // The topmost dev process above it in the same worktree, which takes the rest with it.
        let mut top = p;
        while let Some(parent) = by_pid.get(&top.ppid).filter(|q| q.pid > 1 && dev_lane(q) == Some(lane)) {
            top = parent;
        }
        roots.insert(top.pid);
    }
    for pid in roots {
        let p = by_pid[&pid];
        let Some(lane) = dev_lane(p) else { continue };
        let Some((l, q)) = quiet_lanes.iter().find(|(l, _)| l.id == lane) else { continue };
        found.push(Found {
            pid,
            kind: Kind::Dev,
            why: format!("a dev process in {}, where no session has been active for {}", l.callsign, span(*q)),
            command: p.command.clone(),
            age_ms: p.age_ms,
            quiet_ms: *q,
            session: None,
            worktree: Some(l.id.clone()),
            job: false,
            children: Vec::new(),
            memory: 0,
        });
    }

    // What archived sessions left running out of their scratch folders.
    for f in left_by_archived(scene, &kids, &live_pids) {
        if !found.iter().any(|o| o.pid == f.pid) {
            found.push(f);
        }
    }

    // One found inside another's tree goes with it.
    let tops: HashSet<u32> = found.iter().map(|f| f.pid).collect();
    found.retain(|f| !ancestors(&by_pid, f.pid).iter().any(|a| tops.contains(a)));
    for f in &mut found {
        f.children = descendants(&kids, f.pid).into_iter().filter(|p| !protected.contains(p)).collect();
    }
    Judged { found, kept }
}

/// Whether a session has been quiet for `after_ms`, and isn't working or waiting on its user,
/// unless it's archived.
fn is_old(s: &Session, now: i64, after_ms: i64) -> bool {
    now - s.last_activity >= after_ms && (s.archived || !matches!(s.status, Status::Working | Status::Needs | Status::Error))
}

/// What archived sessions left running on their own, out of their scratch folders. Anything in
/// doubt stays (this file's header).
fn left_by_archived(scene: &Scene, kids: &HashMap<u32, Vec<u32>>, live_pids: &HashSet<u32>) -> Vec<Found> {
    let in_use = |pid: &u32| live_pids.contains(pid) || scene.listening.contains(pid) || scene.protected.contains(pid);
    let mut found = Vec::new();
    for p in scene.procs.iter().filter(|p| p.ppid == 1 && p.age_ms >= scene.after_ms) {
        let files = files_run(&p.command);
        if files.is_empty() || in_use(&p.pid) || descendants(kids, p.pid).iter().any(in_use) {
            continue;
        }
        let under = (scene.under)(p.pid);
        let [(harness, id)] = &under[..] else { continue };
        let adapter = crate::harness::adapter(*harness);
        if !files.iter().any(|f| adapter.in_scratch(f, id)) {
            continue;
        }
        let Some((s, quiet)) = put_away(scene, *harness, id) else { continue };
        found.push(Found {
            pid: p.pid,
            kind: Kind::Scratch,
            why: format!("running on its own {}, from the scratch folder of “{}” ({}, archived), quiet {}", span(p.age_ms), s.title, word(&s.status), span(quiet)),
            command: p.command.clone(),
            age_ms: p.age_ms,
            quiet_ms: quiet,
            session: Some(s.key),
            worktree: None,
            job: false,
            children: Vec::new(),
            memory: 0,
        });
    }
    found
}

/// The session `id` of `harness` and how long it has been quiet, when it has ended, is archived
/// and quiet for the wait in every account that has it, and so is the one it goes on as. The board
/// has no archived session but one that still runs, so any it has isn't put away.
fn put_away(scene: &Scene, harness: Harness, id: &str) -> Option<(Session, i64)> {
    let Scene { board, now, after_ms, .. } = *scene;
    let here: Vec<&Session> = board.lanes.iter().filter(|l| l.device.is_none()).flat_map(|l| &l.sessions).collect();
    if here.iter().any(|s| s.harness == harness && s.id == id) {
        return None;
    }
    let helped = |key: &str| here.iter().any(|h| h.helper.as_ref().and_then(|h| h.parent.as_deref()) == Some(key) && (h.live || !is_old(h, now, after_ms)));
    let all = (scene.archived)(harness, id);
    let moved_here = |s: &Session| s.moved_to.as_ref().is_none_or(|to| all.iter().any(|o| o.key == *to));
    let over = |s: &Session| s.archived && !s.live && moved_here(s) && is_old(s, now, after_ms) && !crate::bots::archived_bot_keeps(&board.bots, s) && !helped(&s.key);
    if !all.iter().all(over) {
        return None;
    }
    let quiet = now - all.iter().map(|s| s.last_activity).max()?;
    let own = all.into_iter().filter(|s| s.harness == harness && s.id == id).max_by_key(|s| s.last_activity)?;
    Some((own, quiet))
}

/// The files a process runs, each by its whole path: its program, and the script an interpreter or
/// a shell runs (`program_at`). Not one written from the folder it was started in, which it may have
/// left, nor an app's (`.app`): launchd starts those, and someone may have its window open.
fn files_run(command: &str) -> Vec<&Path> {
    let tokens: Vec<&str> = command.split_whitespace().collect();
    let plain = |c: Component| !matches!(c, Component::ParentDir) && Path::new(c.as_os_str()).extension().is_none_or(|x| x != "app");
    program_at(&tokens).into_iter().filter_map(|i| tokens.get(i)).map(|t| Path::new(*t)).filter(|p| p.has_root() && p.components().all(plain)).collect()
}

/// How long nothing has happened in a worktree, by its sessions and itself; None while a session
/// there works or waits on its user, which a session Codealong runs (with no pid of its own) says
/// too.
fn quiet_for(l: &Lane, now: i64) -> Option<i64> {
    let busy = l.sessions.iter().any(|s| !s.archived && matches!(s.status, Status::Working | Status::Needs | Status::Error));
    let last = l.sessions.iter().map(|s| s.last_activity).chain([l.last_activity]).max().unwrap_or(0);
    (!busy).then_some(now - last)
}

fn ancestors(by_pid: &HashMap<u32, &Proc>, pid: u32) -> Vec<u32> {
    let mut out = Vec::new();
    let mut p = by_pid.get(&pid).map(|p| p.ppid);
    while let Some(q) = p.filter(|q| *q > 1 && !out.contains(q) && out.len() < 64) {
        out.push(q);
        p = by_pid.get(&q).map(|p| p.ppid);
    }
    out
}

/// Whether a process runs `command` whatever the program's path or wrapper: the same arguments
/// after it. `claude2 attach 1a2b` runs `claude attach 1a2b`.
fn same_args(process: &str, command: &str) -> bool {
    let args = |c: &str| c.split_whitespace().skip(1).map(str::to_string).collect::<Vec<_>>();
    let want = args(command);
    !want.is_empty() && args(process) == want
}

/// The worktree a process belongs to, the deepest of `lanes` (one inside a main checkout's
/// folder is its own): the one it runs in, else the one its program or script is in. Never by
/// another argument: a server in a main checkout given a config from a worktree is the main
/// checkout's.
fn lane_of<'a>(command: &str, cwd: Option<&str>, lanes: &[&'a str]) -> Option<&'a str> {
    let deepest = |path: &str| lanes.iter().copied().filter(|l| path == *l || path.strip_prefix(*l).is_some_and(|rest| rest.starts_with('/'))).max_by_key(|l| l.len());
    let tokens: Vec<&str> = command.split_whitespace().collect();
    cwd.and_then(deepest).or_else(|| program_at(&tokens).into_iter().find_map(|i| deepest(tokens[i])))
}

/// Programs that run the script named after their options: the script is what the process is.
const INTERPRETERS: &[&str] = &["node", "nodejs", "bun", "deno", "tsx", "ts-node", "python", "python3", "ruby", "perl", "env", "npx", "bunx", "pnpx"];
const SHELLS: &[&str] = &["bash", "sh", "zsh", "dash", "fish"];
/// An interpreter's options that take the next word as their value.
const TAKES_VALUE: &[&str] = &["-r", "--require", "--import", "--loader", "--experimental-loader"];

/// Where a command's program is, by word: the first, and for an interpreter the script it runs.
fn program_at(tokens: &[&str]) -> Vec<usize> {
    let mut at = vec![0];
    // In small letters: macOS lists a framework build of Python as `…/Python.app/Contents/MacOS/Python`.
    let first = tokens.first().map(|t| t.rsplit('/').next().unwrap_or(t)).unwrap_or("").to_lowercase();
    let first = first.as_str();
    if SHELLS.contains(&first) {
        // A shell runs a script only as `sh <script>` or `sh -c <command>` (`-lc` too); any other
        // option may be an interactive shell's (`--rcfile <file> -i`), which is never a dev
        // process, so nothing after it is read as the program.
        match tokens.get(1) {
            Some(t) if !t.starts_with('-') => at.push(1),
            Some(t) if !t.starts_with("--") && t.contains('c') && !t.contains('i') && tokens.len() > 2 => at.push(2),
            _ => {}
        }
    } else if INTERPRETERS.contains(&first) || first.starts_with("python3.") {
        let mut skip = false;
        for (i, t) in tokens.iter().enumerate().skip(1) {
            if std::mem::take(&mut skip) {
                continue;
            }
            if t.starts_with('-') {
                skip = TAKES_VALUE.contains(t);
                continue;
            }
            at.push(i);
            break;
        }
    }
    at
}

/// Dev servers and watchers, by the words of their command: each token's file name, without a
/// script's extension (`node …/vite/bin/vite.js dev` is `node vite dev`).
const DEV_WORDS: &[&[&str]] = &[
    &["vite"],
    &["next", "dev"],
    &["next", "start"],
    &["next-server"],
    &["nest", "start"],
    &["webpack", "serve"],
    &["webpack", "--watch"],
    &["webpack-dev-server"],
    &["tsc", "--watch"],
    &["tsc", "-w"],
    &["tsx", "watch"],
    &["ts-node-dev"],
    &["nodemon"],
    &["turbo", "dev"],
    &["turbo", "run", "dev"],
    &["storybook", "dev"],
    &["start-storybook"],
    &["concurrently"],
    &["esbuild", "--watch"],
    &["astro", "dev"],
    &["remix", "dev"],
    &["ng", "serve"],
    &["react-scripts", "start"],
    &["vue-cli-service", "serve"],
    &["graphql-codegen", "--watch"],
    &["graphql-codegen", "-w"],
    &["typed-scss-modules"],
    &["rails", "server"],
    &["rails", "s"],
    &["puma"],
    &["uvicorn"],
    &["flask", "run"],
    &["manage.py", "runserver"],
    &["cargo", "watch"],
    &["cargo-watch"],
    &["npm", "run", "dev"],
    &["npm", "start"],
    &["npm", "run", "start"],
    &["yarn", "dev"],
    &["yarn", "start"],
    &["yarn", "run", "dev"],
    &["pnpm", "dev"],
    &["pnpm", "start"],
    &["pnpm", "run", "dev"],
    &["bun", "dev"],
    &["bun", "run", "dev"],
    &["nx", "serve"],
    &["nx", "run"],
    &["nx", "run-many"],
    &["dev.sh"],
];

/// And by a path in their command, for the ones whose words are a script's: Nx's daemon, and the
/// executor `nx run-many` runs each target's server under.
const DEV_PATHS: &[&str] = &["/nx/src/daemon/", "/nx/dist/src/daemon/", "/nx/dist/bin/run-executor"];

/// Whether a command is a dev server or watcher: its program, or the script an interpreter runs,
/// starts one of `DEV_WORDS` or has one of `DEV_PATHS`. Only there, so an editor with `dev.sh`
/// open isn't one.
pub fn is_dev(command: &str) -> bool {
    let tokens: Vec<&str> = command.split_whitespace().collect();
    let words: Vec<String> = tokens
        .iter()
        .map(|t| {
            let name = t.rsplit('/').next().unwrap_or(t).to_lowercase();
            [".js", ".mjs", ".cjs", ".ts"].iter().find_map(|x| name.strip_suffix(x).map(str::to_string)).unwrap_or(name)
        })
        .collect();
    program_at(&tokens).into_iter().any(|i| {
        DEV_WORDS.iter().any(|pat| words.get(i..i + pat.len()).is_some_and(|w| w.iter().zip(pat.iter()).all(|(a, b)| a == b))) || DEV_PATHS.iter().any(|p| tokens[i].contains(p))
    })
}

fn word(status: &Status) -> String {
    format!("{status:?}").to_lowercase()
}

// ---- the Mac (its load and memory are os::system's) ----

// ---- ending them ----

/// How a found process ended.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Ended {
    pub pid: u32,
    pub kind: Kind,
    pub why: String,
    pub memory: u64,
    /// `ended`, `still running` (with the pids left), or `skipped` and why.
    pub result: String,
}

/// Ends what `judge` found on `table` and `board`, read just before, each with its child
/// processes, and says how each went. Every process is signalled only while it's the one the
/// table listed. The rest are asked to end first, then a background job is stopped by its harness
/// (`Adapter::stop`), as Close does, all at once, and signalled only if it's still there after.
/// The sweep for dev processes that came back goes by `fresh`, the board read again, and is
/// skipped without one.
pub fn end(found: &[Found], table: &[Proc], protected: &HashSet<u32>, board: &Board, cfg: &crate::config::Config, fresh: &dyn Fn() -> Option<Board>) -> Vec<Ended> {
    let began = Instant::now();
    let mut out: Vec<Ended> = found.iter().map(|f| Ended { pid: f.pid, kind: f.kind, why: f.why.clone(), memory: f.memory, result: String::new() }).collect();
    let by_pid: HashMap<u32, &Proc> = table.iter().map(|p| (p.pid, p)).collect();
    let mut trees: Vec<(usize, Target, Vec<Target>)> = Vec::new();
    for (i, f) in found.iter().enumerate() {
        let Some(root) = by_pid.get(&f.pid).filter(|p| p.command == f.command).and_then(|p| Target::of(p)) else {
            out[i].result = "skipped: it's gone, or its pid runs something else now".into();
            continue;
        };
        let children = f.children.iter().filter(|p| !protected.contains(p)).filter_map(|p| by_pid.get(p)).filter_map(|p| Target::of(p)).collect();
        trees.push((i, root, children));
    }
    let job = |i: usize| found[i].session.as_deref().filter(|_| found[i].job);
    // The roots first, so an agent can close what it started itself; then what's left of each tree.
    let roots: Vec<Target> = trees.iter().map(|t| t.1).collect();
    let asked: Vec<Target> = trees.iter().filter(|t| job(t.0).is_none()).map(|t| t.1).collect();
    signal(&asked, crate::os::procs::Signal::Terminate);
    let stopped: HashMap<usize, Result<(), String>> = std::thread::scope(|scope| {
        let stops: Vec<_> = trees
            .iter()
            .filter_map(|t| Some((t.0, job(t.0)?)))
            .map(|(i, key)| {
                let stop = scope.spawn(move || crate::harness::find(board, cfg, key).and_then(|(s, account)| crate::harness::adapter(s.harness).stop(&crate::harness::Ctx::of(&account), s)));
                (i, stop)
            })
            .collect();
        stops.into_iter().map(|(i, stop)| (i, stop.join().map_err(|_| "its stop panicked".to_string()).and_then(|r| r.map(|_| ()).map_err(crate::util::words)))).collect()
    });
    wait_gone(&roots, Duration::from_secs(10));
    let all: Vec<Target> = trees.iter().flat_map(|(_, root, children)| std::iter::once(*root).chain(children.iter().copied())).collect();
    let rest = wait_gone(&all, Duration::ZERO);
    signal(&rest, crate::os::procs::Signal::Terminate);
    let rest = wait_gone(&rest, Duration::from_secs(5));
    signal(&rest, crate::os::procs::Signal::Kill);
    let rest = wait_gone(&rest, Duration::from_secs(3));

    // Dev processes that started again in the worktrees just cleared, as an Nx daemon does: only
    // ones that started since, and none a live session runs.
    let cleared: Vec<&str> = trees.iter().filter(|t| found[t.0].kind == Kind::Dev).filter_map(|t| found[t.0].worktree.as_deref()).collect();
    if !cleared.is_empty() {
        std::thread::sleep(Duration::from_secs(3));
        if let (Ok(now), Some(board)) = (processes(), fresh()) {
            // Only where nothing has happened since the ending began, by this board.
            let ms = crate::util::now_ms();
            let cleared: Vec<&str> = cleared.into_iter().filter(|id| board.lanes.iter().find(|l| l.id == *id).and_then(|l| quiet_for(l, ms)).is_some_and(|q| q >= began.elapsed().as_millis() as i64)).collect();
            let lanes: Vec<&str> = board.lanes.iter().filter(|l| l.device.is_none()).map(|l| l.id.as_str()).collect();
            let kids = children_of(&now);
            let live = live_tree_pids(&board, &kids);
            let since_ms = began.elapsed().as_millis() as i64 + 1_000;
            let again: Vec<Target> = now
                .iter()
                .filter(|p| p.age_ms <= since_ms && !protected.contains(&p.pid) && !live.contains(&p.pid) && is_dev(&p.command))
                .filter(|p| {
                    let cwd = crate::procs::cwd_of(p.pid).map(|c| c.to_string_lossy().into_owned());
                    lane_of(&p.command, cwd.as_deref(), &lanes).is_some_and(|l| cleared.contains(&l))
                })
                .filter_map(Target::of)
                .collect();
            signal(&again, crate::os::procs::Signal::Terminate);
            signal(&wait_gone(&again, Duration::from_secs(5)), crate::os::procs::Signal::Kill);
        }
    }
    for (i, root, children) in &trees {
        let left: Vec<u32> = std::iter::once(root).chain(children).filter(|t| rest.contains(t)).map(|t| t.pid).collect();
        out[*i].result = match (left.is_empty(), stopped.get(i)) {
            (false, _) => format!("still running: {left:?}"),
            (true, Some(Err(why))) => format!("ended (its harness couldn't stop it: {why})"),
            (true, _) => "ended".into(),
        };
    }
    out
}

/// Merges active/PID-bearing archived entries (`ArchivedQuery { active_pid: Some(true) }`) back
/// into `board.lanes` and folds every lane's latest archived activity into `lane.last_activity`
/// (on this hygiene-only copy, never on the published live board) so `hygiene::judge` and
/// `hygiene::end` preserve live archived PIDs and do not treat a worktree with recent stopped
/// archived sessions as quiet.
pub fn with_active_archived(mut board: Board, archived: Vec<crate::archived::ArchivedEntry>) -> Board {
    for entry in archived {
        let at = entry.session.last_activity;
        let active = entry.session.live || entry.session.pid.is_some();
        if let Some(lane) = board.lanes.iter_mut().find(|l| l.id == entry.lane.id) {
            lane.last_activity = lane.last_activity.max(at);
            if active && !lane.sessions.iter().any(|s| s.key == entry.session.key) {
                lane.sessions.push(entry.session);
            }
        } else if active {
            let mut lane = entry.lane;
            lane.last_activity = lane.last_activity.max(at);
            lane.sessions = vec![entry.session];
            board.lanes.push(lane);
        }
    }
    board
}

/// Builds a hygiene-ready `Board` from one atomic `(Board, ArchivedIndex)` snapshot: folds every
/// lane's latest archived `last_activity` (including stopped sessions with no PID) into
/// `lane.last_activity` and merges live/PID-bearing archived sessions back into `board.lanes`.
pub fn with_archived_snapshot(board: &Board, archived: &crate::archived::ArchivedIndex) -> Board {
    let mut out = board.clone();
    for lane in &mut out.lanes {
        if let Some(&at) = archived.lane_last_activity().get(&lane.id) {
            lane.last_activity = lane.last_activity.max(at);
        }
    }
    let active_entries: Vec<crate::archived::ArchivedEntry> = archived
        .iter()
        .filter(|(_, s)| s.live || s.pid.is_some())
        .map(|(lane, s)| crate::archived::ArchivedEntry { lane: lane.clone(), session: s.clone() })
        .collect();
    with_active_archived(out, active_entries)
}

/// PIDs of every live session on `board` plus all of their descendants in `kids`.
fn live_tree_pids(board: &Board, kids: &HashMap<u32, Vec<u32>>) -> HashSet<u32> {
    board
        .lanes
        .iter()
        .flat_map(|l| &l.sessions)
        .filter(|s| s.live)
        .filter_map(|s| s.pid)
        .flat_map(|p| descendants(kids, p).into_iter().chain([p]))
        .collect()
}

/// Appends a line for each to the log: when, pid, memory, how it went, kind, why and command.
pub fn log(path: &Path, ended: &[Ended], found: &[Found]) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut file = std::fs::OpenOptions::new().create(true).append(true).open(path)?;
    let stamp = crate::perf::stamp();
    for e in ended {
        let command = found.iter().find(|f| f.pid == e.pid).map(|f| crate::util::truncate(&f.command, 150)).unwrap_or_default();
        writeln!(file, "{stamp}\t{}\t{}MB\t{}\t{}\t{}\t{command}", e.pid, e.memory / 1_048_576, e.result, word_kind(e.kind), e.why)?;
    }
    Ok(())
}

fn word_kind(k: Kind) -> &'static str {
    match k {
        Kind::Session => "session",
        Kind::Attach => "attach",
        Kind::Orphan => "orphan",
        Kind::Dev => "dev",
        Kind::Scratch => "scratch",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{lane, session};

    const NOW: i64 = 1_800_000_000_000;
    const H: i64 = 3_600_000;

    fn proc(pid: u32, ppid: u32, age_h: i64, command: &str) -> Proc {
        Proc { pid, ppid, age_ms: age_h * H, started: NOW - age_h * H, command: command.into() }
    }

    fn quiet(key: &str, pid: u32, hours: i64, status: Status) -> Session {
        Session { pid: Some(pid), status, last_activity: NOW - hours * H, ..session(key) }
    }

    fn judged_waking(board: &Board, procs: &[Proc], cwd: &dyn Fn(u32) -> Option<String>, wakes: &dyn Fn(&Session, i64, i64) -> Option<i64>) -> Judged {
        let protected = HashSet::from([999]);
        let listening = HashSet::new();
        judge(&Scene { board, procs, now: NOW, after_ms: 24 * H, protected: &protected, cwd, listening: &listening, linked: &|l: &str| l.contains("/wt/"), wakes, under: &|_| vec![], archived: &|_, _| vec![] })
    }

    fn judged(board: &Board, procs: &[Proc], cwd: &dyn Fn(u32) -> Option<String>) -> Vec<(u32, Kind)> {
        judged_waking(board, procs, cwd, &|_, _, _| None).found.into_iter().map(|f| (f.pid, f.kind)).collect()
    }

    #[test]
    fn a_quiet_sessions_process_goes_unless_it_works_or_waits() {
        let board = Board {
            lanes: vec![lane(
                "/r",
                vec![
                    quiet("old", 10, 30, Status::Idle),
                    quiet("fresh", 11, 2, Status::Idle),
                    quiet("waits", 12, 30, Status::Needs),
                    Session { archived: true, ..quiet("archived", 13, 30, Status::Needs) },
                    quiet("mine", 999, 30, Status::Idle),
                ],
            )],
            ..Board::default()
        };
        let procs = [proc(10, 1, 40, "claude --resume old"), proc(11, 1, 40, "claude"), proc(12, 1, 40, "claude"), proc(13, 1, 40, "claude"), proc(14, 10, 40, "node mcp.js"), proc(999, 1, 40, "claude")];
        assert_eq!(judged(&board, &procs, &|_| None), vec![(10, Kind::Session), (13, Kind::Session)]);
    }

    #[test]
    fn a_quiet_session_waiting_on_a_check_it_scheduled_keeps_its_process() {
        let board = Board { lanes: vec![lane("/r", vec![Session { title: "Northwind deploy watch".into(), ..quiet("northwind", 10, 30, Status::Idle) }, quiet("atlas", 11, 30, Status::Idle)])], ..Board::default() };
        let procs = [proc(10, 1, 40, "claude --resume northwind"), proc(11, 1, 40, "claude --resume atlas")];
        // Northwind was asked to check back in two days, a day ago, and is asked by its process.
        let wakes = |s: &Session, since: i64, now: i64| (s.key == "northwind" && since == NOW - 40 * H).then_some(now + 23 * H);
        let judged = judged_waking(&board, &procs, &|_| None, &wakes);
        assert_eq!(judged.found.iter().map(|f| f.pid).collect::<Vec<_>>(), vec![11]);
        assert_eq!(judged.kept, vec![Kept { pid: 10, session: "northwind".into(), why: "“Northwind deploy watch” waits on a check it scheduled itself, due in 23 hours".into(), wakes_at: NOW + 23 * H }]);
        let soon = judged_waking(&board, &procs, &|_| None, &|s: &Session, _, now: i64| (s.key == "northwind").then_some(now + 30_000));
        assert!(soon.kept[0].why.ends_with("due now"), "{}", soon.kept[0].why);
        // Asked only of what would otherwise go: not of a session at work.
        let asked = std::cell::RefCell::new(Vec::new());
        let busy = Board { lanes: vec![lane("/r", vec![quiet("kestrel", 12, 30, Status::Working), quiet("northwind", 10, 30, Status::Idle)])], ..Board::default() };
        judged_waking(&busy, &[proc(12, 1, 40, "claude"), proc(10, 1, 40, "claude")], &|_| None, &|s: &Session, _, _| {
            asked.borrow_mut().push(s.key.clone());
            None
        });
        assert_eq!(asked.into_inner(), vec!["northwind".to_string()]);
    }

    #[test]
    fn a_process_a_session_at_work_shares_stays_though_another_under_its_key_is_old() {
        // Two copies of one chat under one key, as Cursor's reader listed a chat resumed in
        // another folder: the stale copy has been quiet for days, the other is at work.
        let stale = Session { title: "Review Atlas PR".into(), ..quiet("cursor:c1", 10, 100, Status::Idle) };
        let resumed = quiet("cursor:c1", 10, 0, Status::Working);
        let board = Board { lanes: vec![lane("/r", vec![resumed, stale])], ..Board::default() };
        assert_eq!(judged(&board, &[proc(10, 1, 1, "cursor-agent --resume c1")], &|_| None), vec![]);
    }

    #[test]
    fn an_apps_or_codealongs_own_session_is_left_alone() {
        let app = Session { surface: Surface::App, ..quiet("app", 10, 30, Status::Idle) };
        let hosted = Session { hosted: true, ..quiet("hosted", 11, 30, Status::Idle) };
        let board = Board { lanes: vec![lane("/r", vec![app, hosted])], ..Board::default() };
        assert_eq!(judged(&board, &[proc(10, 1, 40, "Claude"), proc(11, 1, 40, "acp")], &|_| None), vec![]);
    }

    #[test]
    fn only_older_copies_of_an_attach_client_go() {
        let job = Session { attach_command: Some("claude2 attach 1a2b".into()), ..quiet("job", 50, 1, Status::Working) };
        let board = Board { lanes: vec![lane("/r", vec![job])], ..Board::default() };
        let procs = [proc(50, 1, 40, "claude bg-spare"), proc(20, 1, 30, "claude attach 1a2b"), proc(21, 1, 26, "/x/claude attach 1a2b"), proc(22, 1, 3, "claude attach 1a2b"), proc(23, 1, 30, "claude attach 9z")];
        assert_eq!(judged(&board, &procs, &|_| None), vec![(21, Kind::Attach), (20, Kind::Attach)]);
    }

    #[test]
    fn dev_stacks_go_only_from_quiet_linked_worktrees() {
        let board = Board {
            lanes: vec![
                lane("/r", vec![]),
                crate::model::Lane { origin: Origin::Other, last_activity: NOW - 30 * H, ..lane("/r/wt/old", vec![]) },
                crate::model::Lane { origin: Origin::Other, last_activity: NOW - 30 * H, ..lane("/r/wt/busy", vec![quiet("w", 70, 1, Status::Idle)]) },
            ],
            ..Board::default()
        };
        let procs = [
            proc(30, 1, 40, "zsh"),
            proc(31, 30, 40, "npm run dev"),
            proc(32, 31, 40, "node /r/wt/old/node_modules/.bin/vite"),
            proc(33, 1, 40, "node /r/node_modules/.bin/vite"),
            proc(34, 1, 40, "node /r/wt/busy/node_modules/.bin/vite"),
            proc(35, 1, 40, "node /r/wt/old/node_modules/nx/src/daemon/server/start.js"),
            proc(36, 1, 40, "node /r/wt/old/scripts/seed.js"),
            // A main checkout's server given a worktree's config is the main checkout's.
            proc(37, 1, 40, "node /r/node_modules/.bin/vite --config /r/wt/old/vite.config.ts"),
            // An editor with a dev script open isn't a dev process.
            proc(38, 1, 40, "vim /r/wt/old/scripts/dev.sh"),
        ];
        let cwd = |pid: u32| match pid {
            31 => Some("/r/wt/old".to_string()),
            37 => Some("/r".to_string()),
            _ => None,
        };
        assert_eq!(judged(&board, &procs, &cwd), vec![(31, Kind::Dev), (35, Kind::Dev)]);
        // Without its folder, the program's own path says where it is, not another argument's.
        assert_eq!(judged(&board, &procs, &|pid| (pid == 31).then(|| "/r/wt/old".to_string())), vec![(31, Kind::Dev), (35, Kind::Dev)]);
    }

    #[test]
    fn an_orphaned_background_process_goes_unless_a_live_session_runs_under_it() {
        let job = Session { attach_command: Some("claude attach 1a2b".into()), ..quiet("job", 41, 1, Status::Working) };
        let board = Board { lanes: vec![lane("/r", vec![job])], ..Board::default() };
        let procs = [
            proc(40, 1, 30, "claude bg-pty-host --bg-pty-host /tmp/a.sock 200 50 -- /x/2.1.296 --bg-spare /tmp/a.claim.sock"),
            proc(41, 40, 30, "claude bg-spare --bg-spare /tmp/a.claim.sock"),
            proc(42, 1, 30, "claude bg-pty-host --bg-pty-host /tmp/b.sock 200 50 -- /x/2.1.296 --bg-spare /tmp/b.claim.sock"),
            proc(43, 7, 30, "claude bg-spare --bg-spare /tmp/c.claim.sock"),
        ];
        assert_eq!(judged(&board, &procs, &|_| None), vec![(42, Kind::Orphan)]);
    }

    /// Claude Code's sessions, by the first eight digits of their ids, which name their job folders.
    const CHURNED: &str = "1a2b3c4d-0000-4000-8000-000000000001";
    const OTHER: &str = "5e6f7a8b-0000-4000-8000-000000000002";
    /// The folder's gone, as `claude rm` leaves it: nothing at this path on any machine.
    const CHURN: &str = "/Users/me/.claude/jobs/1a2b3c4d/tmp/lab/churn.py";

    /// A Mac on which a job's script was left running on its own, a day and more after the job was
    /// stopped and archived. Each test changes what it's about.
    struct Left {
        board: Board,
        procs: Vec<Proc>,
        /// What the script's environment names.
        under: Vec<(Harness, String)>,
        archived: Vec<Session>,
        listening: HashSet<u32>,
        protected: HashSet<u32>,
    }

    fn left() -> Left {
        let job = Session { live: false, archived: true, status: Status::Stopped, last_activity: NOW - 30 * H, title: "Try the atlas importer".into(), ..Session::new(Harness::Claude, "claude", CHURNED) };
        Left {
            board: Board { lanes: vec![lane("/r", vec![])], ..Board::default() },
            // As macOS lists a Python of its framework build.
            procs: vec![proc(60, 1, 31, &format!("/opt/homebrew/Cellar/python@3.14/3.14.1/Frameworks/Python.framework/Versions/3.14/Resources/Python.app/Contents/MacOS/Python {CHURN} 100")), proc(61, 60, 31, "<defunct>"), proc(62, 60, 31, "<defunct>")],
            under: vec![(Harness::Claude, CHURNED.into())],
            archived: vec![job],
            listening: HashSet::new(),
            protected: HashSet::from([999]),
        }
    }

    impl Left {
        fn running(command: &str) -> Left {
            Left { procs: vec![proc(60, 1, 31, command)], ..left() }
        }

        fn with(change: impl FnOnce(&mut Session)) -> Left {
            let mut left = left();
            change(&mut left.archived[0]);
            left
        }

        /// The job's session moved, and goes on as `copy`, under an id of its own.
        fn moved_to(copy: Session) -> Left {
            let mut left = Left::with(|s| s.moved_to = Some(Session::key_for(Harness::Claude, "claude", OTHER)));
            left.archived.push(Session { key: Session::key_for(Harness::Claude, "claude", OTHER), id: OTHER.into(), ..copy });
            left
        }

        fn beside(sessions: Vec<Session>) -> Left {
            Left { board: Board { lanes: vec![lane("/r", sessions)], ..Board::default() }, ..left() }
        }

        /// The script runs in its session's scratch folder throughout, which alone says nothing.
        fn judged(&self) -> Vec<Found> {
            judge(&Scene {
                board: &self.board,
                procs: &self.procs,
                now: NOW,
                after_ms: 24 * H,
                protected: &self.protected,
                cwd: &|_| Some("/Users/me/.claude/jobs/1a2b3c4d/tmp/lab".into()),
                listening: &self.listening,
                linked: &|_| false,
                wakes: &|_, _, _| None,
                under: &|pid| if pid == 60 { self.under.clone() } else { vec![] },
                archived: &|h, id| {
                    let own: Vec<&Session> = self.archived.iter().filter(|s| s.harness == h && s.id == id).collect();
                    let moved = self.archived.iter().filter(|s| own.iter().any(|o| o.moved_to.as_deref() == Some(&s.key)));
                    own.iter().copied().chain(moved).cloned().collect()
                },
            })
            .found
        }
    }

    /// 2027-01-02: a job's script had held two cores for 13 hours, its job stopped and archived and
    /// its folder deleted, and `codealong hygiene` found nothing.
    #[test]
    fn what_an_archived_session_left_running_from_its_scratch_folder_goes() {
        let found = left().judged();
        assert_eq!(found.iter().map(|f| (f.pid, f.kind, f.session.as_deref())).collect::<Vec<_>>(), vec![(60, Kind::Scratch, Some("claude:claude:1a2b3c4d-0000-4000-8000-000000000001"))]);
        assert_eq!(found[0].why, "running on its own 31 hours, from the scratch folder of “Try the atlas importer” (stopped, archived), quiet 30 hours");
        assert_eq!((found[0].age_ms, found[0].quiet_ms, found[0].job), (31 * H, 30 * H, false));
        assert_eq!(found[0].children.iter().copied().collect::<HashSet<_>>(), HashSet::from([61, 62]));
        // One that moved, and went on as another that's over too.
        let moved = Left::moved_to(Session { last_activity: NOW - 26 * H, ..left().archived.remove(0) }).judged();
        assert_eq!((moved[0].session.as_deref(), moved[0].quiet_ms), (Some("claude:claude:1a2b3c4d-0000-4000-8000-000000000001"), 26 * H));
        // A program of its own there, a script a shell runs, and its scratchpad, which names it whole.
        for command in ["/Users/me/.claude/jobs/1a2b3c4d/tmp/target/debug/atlas --all", "/bin/bash -c /Users/me/.claude/jobs/1a2b3c4d/tmp/loop.sh", &format!("node /private/tmp/claude-501/-r/{CHURNED}/scratchpad/poll.mjs")] {
            assert_eq!(Left::running(command).judged().len(), 1, "{command}");
        }
    }

    #[test]
    fn what_a_session_left_running_stays_where_anything_is_in_doubt() {
        let stays = |what: &str, left: Left| assert_eq!(left.judged(), vec![], "{what}");
        let script = format!("python3 {CHURN}");
        assert_eq!(Left::running(&script).judged().len(), 1, "what each of these changes");

        stays("its parent is there", Left { procs: vec![proc(60, 7, 31, &script)], ..left() });
        stays("it's new", Left { procs: vec![proc(60, 1, 2, &script)], ..left() });

        // Whose it is: its environment and the file it runs agree, or it's nobody's.
        stays("its environment doesn't say", Left { under: vec![], ..left() });
        stays("another session started it", Left { under: vec![(Harness::Claude, OTHER.into())], ..left() });
        stays("a session of another harness is above it too", Left { under: vec![(Harness::Claude, CHURNED.into()), (Harness::Codex, "t1".into())], ..left() });
        for command in [
            "node /Users/me/projects/atlas/serve.js",
            // What an agent's shell was the first to start, for everyone.
            "/Applications/Docker.app/Contents/MacOS/com.docker.backend",
            "gpg-agent --homedir /Users/me/.gnupg --daemon",
            "python3 churn.py",
            "python3 /Users/me/projects/atlas/run.py --config /Users/me/.claude/jobs/1a2b3c4d/tmp/atlas.toml",
            "tail -f /Users/me/.claude/jobs/1a2b3c4d/tmp/lab/churn.out",
            "vim /Users/me/.claude/jobs/1a2b3c4d/tmp/lab/churn.py",
            "python3 /Users/me/.claude/jobs/1a2b3c4d/../../../projects/atlas/run.py",
            "python3 /Users/me/.claude/jobs/5e6f7a8b/tmp/lab/churn.py",
            "/Users/me/.claude/jobs/1a2b3c4d/tmp/Atlas.app/Contents/MacOS/Atlas",
        ] {
            stays(command, Left::running(command));
        }

        // Its session: over, and known to be.
        let own = || left().archived.remove(0);
        stays("no session of that id is listed", Left { archived: vec![], ..left() });
        stays("it isn't archived", Left::beside(vec![Session { archived: false, ..own() }]));
        stays("it runs, though archived", Left::beside(vec![Session { live: true, pid: Some(70), ..own() }]));
        stays("it was active lately", Left::with(|s| s.last_activity = NOW - 2 * H));
        stays("it goes on as one that isn't archived", Left::with(|s| s.moved_to = Some("claude:work:copy".into())));
        stays("it goes on as one active lately", Left::moved_to(Session { last_activity: NOW - H, ..own() }));
        stays("it goes on as one that runs", Left::moved_to(Session { live: true, ..own() }));
        stays("another account has it too, active lately", Left { archived: vec![own(), Session { last_activity: NOW - H, ..Session { account: "work".into(), ..own() } }], ..left() });
        let mut bot = left();
        bot.board.bots.push(crate::bots::Item { bot: crate::bots::Bot { id: "b-1".into(), archived_at: Some(NOW), ..Default::default() }, kept: Some(own().key), ..Default::default() });
        stays("an archived bot keeps it", bot);
        let helper = |live: bool, hours: i64| Session { live, helper: Some(crate::model::Helper { parent: Some(own().key), ..Default::default() }), last_activity: NOW - hours * H, ..session("helper") };
        stays("a helper of its is at work", Left::beside(vec![helper(false, 1)]));
        stays("a helper of its still runs", Left::beside(vec![helper(true, 40)]));
        assert_eq!(Left::beside(vec![helper(false, 40)]).judged().len(), 1, "its helper is over too");

        // What else may use it.
        stays("it listens on a port", Left { listening: HashSet::from([60]), ..left() });
        stays("what it runs listens on a port", Left { listening: HashSet::from([61]), ..left() });
        stays("a live session runs under it", Left::beside(vec![quiet("kestrel", 61, 1, Status::Idle)]));
        stays("it's protected", Left { protected: HashSet::from([60]), ..left() });
        stays("one it runs is protected", Left { protected: HashSet::from([62]), ..left() });
    }

    #[test]
    fn dev_commands_are_known_by_their_words() {
        assert!(is_dev("node /w/node_modules/vite/bin/vite.js --port 5173"));
        assert!(is_dev("next-server (v15.1.0)"));
        assert!(is_dev("/usr/local/bin/node /w/node_modules/.bin/tsc --watch -p ."));
        assert!(is_dev("node /w/node_modules/.bin/nx run-many --parallel -t serve -p server,app"));
        assert!(is_dev("/bin/node /w/node_modules/nx/dist/bin/run-executor.js"));
        assert!(is_dev("/bin/bash /w/scripts/dev.sh"));
        assert!(!is_dev("node /w/scripts/invite-users.js"));
        assert!(!is_dev("npx vitest run"));
        assert!(!is_dev("/bin/zsh -l"));
        assert!(!is_dev("vim /w/scripts/dev.sh"));
        assert!(!is_dev("less /w/node_modules/nx/src/daemon/server.js"));
        assert!(is_dev("node --max-old-space-size=8192 -r /w/register.js /w/node_modules/nx/dist/src/daemon/server/start.js"));
        assert!(is_dev("bash -c npm run dev"));
        assert!(is_dev("/bin/zsh -lc yarn dev"));
        assert!(is_dev("/opt/homebrew/Python.framework/Versions/3.14/Resources/Python.app/Contents/MacOS/Python /w/manage.py runserver"));
        // An interactive shell is never one, whatever it reads at start.
        assert!(!is_dev("/bin/bash --rcfile /w/scripts/dev.sh -i"));
        assert!(!is_dev("/bin/zsh -ic yarn dev"));
    }

    #[test]
    fn ending_takes_a_process_with_its_children_and_leaves_any_the_table_doesnt_name() {
        let spawn = |secs: &str| {
            let mut child = std::process::Command::new(crate::procs::posix_tool("sleep")).arg(secs).spawn().unwrap();
            let pid = child.id();
            // Reaped as it ends, so it doesn't linger as a zombie that still answers to its pid.
            std::thread::spawn(move || child.wait());
            pid
        };
        let (root, a, b, renamed, reused) = (spawn("300"), spawn("301"), spawn("302"), spawn("303"), spawn("304"));
        let row = |pid: u32, command: &str| Proc { pid, ppid: std::process::id(), age_ms: 0, started: crate::procs::proc_start_ms(pid).unwrap(), command: command.into() };
        // One the table says started ten seconds earlier: its pid went to another process since.
        let table = vec![row(root, "sleep 300"), row(a, "sleep 301"), row(b, "sleep 302"), row(renamed, "sleep 303"), Proc { started: crate::procs::proc_start_ms(reused).unwrap() - 10_000, ..row(reused, "sleep 304") }];
        let found = |pid: u32, command: &str, children: Vec<u32>| Found {
            pid,
            kind: Kind::Dev,
            why: "test".into(),
            command: command.into(),
            age_ms: 0,
            quiet_ms: 0,
            session: None,
            worktree: None,
            job: false,
            children,
            memory: 0,
        };
        let ended = end(
            &[found(root, "sleep 300", vec![a, b]), found(renamed, "sleep something else", vec![]), found(reused, "sleep 304", vec![])],
            &table,
            &HashSet::new(),
            &Board::default(),
            &crate::config::Config::default(),
            &|| None,
        );
        assert_eq!(ended.iter().map(|e| e.result.starts_with("skipped")).collect::<Vec<_>>(), [false, true, true]);
        assert_eq!(ended[0].result, "ended");
        // A process ended is a zombie, still answering to its pid, until its thread above reaps it,
        // which on a busy machine (a release build's runner) can come a moment after `end` returns.
        let gone = |p: u32| {
            for _ in 0..50 {
                if !crate::procs::pid_alive(p) {
                    return true;
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            false
        };
        assert!([root, a, b].iter().all(|&p| gone(p)));
        assert!(crate::procs::pid_alive(renamed) && crate::procs::pid_alive(reused));
        for pid in [renamed, reused] {
            // A sleep this test started.
            let _ = crate::os::procs::signal(pid, crate::os::procs::Signal::Kill);
        }
    }

    /// An archived session that is still live (and therefore extracted off `Board::lanes`) must
    /// keep its PID and descendant dev servers protected across both `judge` and `end`'s live
    /// PID re-sweep once rehydrated via `with_active_archived`.
    #[test]
    fn archived_live_session_preserves_pid_and_dev_descendants_through_judge_and_end() {
        let live_archived = Session {
            live: true,
            archived: true,
            pid: Some(500),
            status: Status::Idle,
            // Recently active (< 24h), while its child dev server has been running > 24h.
            last_activity: NOW - H,
            ..session("claude:a:live-arch")
        };
        let mut l = lane("/wt/app", vec![live_archived]);
        l.origin = Origin::Other;
        let mut board = Board {
            lanes: vec![l],
            ..Board::default()
        };
        let archived = crate::archived::ArchivedIndex::extract(&mut board);
        assert!(board.lanes[0].sessions.is_empty(), "archived session extracted off live lane");

        let procs = [
            proc(500, 1, 30, "claude --resume live-arch"),
            proc(501, 500, 30, "node /wt/app/node_modules/.bin/vite"),
        ];
        let cwd = |pid: u32| (pid == 501).then(|| "/wt/app".to_string());
        let listening = HashSet::from([501]);
        let protected = HashSet::from([999]);

        // Without rehydrating active archived sessions, the child dev server would be misclassified as abandoned.
        let unhydrated_found = judge(&Scene {
            board: &board,
            procs: &procs,
            now: NOW,
            after_ms: 24 * H,
            protected: &protected,
            cwd: &cwd,
            listening: &listening,
            linked: &|l| l.contains("/wt/"),
            wakes: &|_, _, _| None,
            under: &|_| vec![],
            archived: &|_, _| vec![],
        })
        .found;
        assert!(unhydrated_found.iter().any(|f| f.pid == 501 && f.kind == Kind::Dev), "precondition: extracted board misses archived PIDs: {unhydrated_found:?}");

        // Rehydrate active/PID archived entries just as `cli/hygiene.rs` does for both `judge` and `end`.
        let active = archived.query(&crate::archived::ArchivedQuery { active_pid: Some(true), ..Default::default() }).items;
        let hydrated = with_active_archived(board, active);

        let found = judge(&Scene {
            board: &hydrated,
            procs: &procs,
            now: NOW,
            after_ms: 24 * H,
            protected: &protected,
            cwd: &cwd,
            listening: &listening,
            linked: &|l| l.contains("/wt/"),
            wakes: &|_, _, _| None,
            under: &|_| vec![],
            archived: &|_, _| vec![],
        })
        .found;
        assert!(found.is_empty(), "live archived session and its dev server must not be flagged: {found:?}");

        let kids = children_of(&procs);
        let live_pids = live_tree_pids(&hydrated, &kids);
        assert!(live_pids.contains(&500) && live_pids.contains(&501), "end's re-sweep must protect both 500 and child 501: {live_pids:?}");
    }

    #[test]
    fn recent_stopped_archived_session_prevents_flagging_older_dev_server_in_linked_worktree() {
        let stopped_recent = Session {
            live: false,
            archived: true,
            pid: None,
            status: Status::Stopped,
            last_activity: NOW - H,
            ..session("claude:a:stopped-recent")
        };
        let mut l = lane("/wt/recent", vec![stopped_recent]);
        l.origin = Origin::Other;
        l.last_activity = NOW - 48 * H;
        let mut board = Board { lanes: vec![l], ..Board::default() };
        let archived = crate::archived::ArchivedIndex::extract(&mut board);
        assert!(board.lanes[0].sessions.is_empty());

        let procs = [proc(601, 1, 48, "node /wt/recent/node_modules/.bin/vite")];
        let cwd = |pid: u32| (pid == 601).then(|| "/wt/recent".to_string());
        let listening = HashSet::from([601]);
        let protected = HashSet::from([999]);

        let hydrated = with_archived_snapshot(&board, &archived);
        let found = judge(&Scene {
            board: &hydrated,
            procs: &procs,
            now: NOW,
            after_ms: 24 * H,
            protected: &protected,
            cwd: &cwd,
            listening: &listening,
            linked: &|l| l.contains("/wt/"),
            wakes: &|_, _, _| None,
            under: &|_| vec![],
            archived: &|_, _| vec![],
        })
        .found;
        assert!(found.is_empty(), "recent stopped archived session must keep linked worktree active for hygiene: {found:?}");
    }
}
