//! What uses this machine's CPU: each agent session, with everything it runs, and what isn't any
//! session's, for the heartbeat's card, a session's row and panel (src/cpu.ts) and `codealong
//! sessions`. It says whose the load is, where load.rs says how high it is.
//!
//! The engine lists the processes every ten seconds for its readers (engine/readers.rs
//! `list_processes`). Each listing is looked at here on a thread of its own (`look_at`): what each
//! process has used since the look before goes to whose it is (`Whose`), and what's said is what
//! they came to over the last minute. None of it goes on the board: it moves at every look, which
//! would have the board change and go out to every window each time. A window asks for it while
//! it's shown (calls.rs `cpu_use`).
//!
//! Whose a process is (`Cpu::whose`):
//! - a session's, when it or the nearest process above it that's a session's is the session's own
//!   (`Session::pid`, or its command line naming the session, for one Codealong runs itself);
//! - else a session's that an ID in its environment names, or in that of one above it
//!   (`harness::started_under`): a command left to launchd, or one run in a service every session
//!   shares. macOS gives no environment of its own programs (`/bin/zsh`, `/usr/bin/git`), so one
//!   of those on its own is nobody's;
//! - else Codealong's, when its server or its app runs it;
//! - else an app's, by the process macOS holds answerable for it (`procs::responsible`).
//!
//! What can't be told: a virtual machine's CPU is its app's, whichever session's containers use it;
//! a process that serves several sessions (Codex's app server) is none's, though their commands
//! are theirs; and the system's own (WindowServer, fseventsd watching files an agent writes) says
//! nothing of its CPU to a program that isn't root, so it's what's left of what the machine spent.

use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use crate::archived::ArchivedIndex;
use crate::model::{sessions_once, Board, Emblem, Harness, Session};
use crate::os::system::CpuTime;
use crate::procs::{self, CpuUsed, Listed};
use crate::util::{args, program_and_rest, program_name};

/// How far back it goes: long enough that a command's burst doesn't stand for a session.
const WINDOW_MS: i64 = 60_000;
/// Looks further apart than this don't say what went on between them (the machine slept, or the
/// server was held up): it starts again from the later one.
const GAP_MS: i64 = 60_000;
/// Nearer than this they say nothing either: two listings a busy machine got to late, one right after
/// the other. The later is passed over.
const APART_MS: i64 = 1_000;
/// How many cores an app uses for it to be named, and how many are at most: the rest are together.
const APP_NAMED: f64 = 0.3;
const APPS_MOST: usize = 3;
/// Less than this is said of nothing: a process that wakes now and then.
const LEAST: f64 = 0.005;

/// What uses the CPU, in cores (1 is one CPU busy all the time) over the last minute.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CpuUse {
    /// How many CPUs there are.
    pub cpus: u32,
    /// When it was last read.
    pub as_of: i64,
    /// The sessions using any, the most first.
    pub sessions: Vec<SessionUse>,
    /// What Codealong itself uses, with the commands it runs of its own (`gh`, `git`).
    pub codealong: f64,
    /// The apps using the most.
    pub apps: Vec<PartUse>,
    /// Everything else: the system, and the other apps and commands.
    pub other: f64,
}

/// What one session uses, with everything it runs.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "SessionCpu"))]
#[serde(rename_all = "camelCase")]
pub struct SessionUse {
    pub key: String,
    pub cores: f64,
    /// Its title and emblem as the board has them, for a window to name it. An agent that asks has
    /// them from the board, as it's told of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub emblem: Option<Emblem>,
    /// The programs it runs, the most first. Told to you alone (`told`): what a session runs is
    /// its own, and stays in its boundary.
    #[serde(default)]
    pub programs: Vec<PartUse>,
}

/// What one app, or one of a session's programs, uses.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "CpuPart"))]
#[serde(rename_all = "camelCase")]
pub struct PartUse {
    /// None for a session's commands that came and went between two looks, which are known only by
    /// the time they took.
    pub name: Option<String>,
    pub cores: f64,
}

impl CpuUse {
    /// What `asker` is told: you (None), everything, each session named as the board names it; an
    /// agent, the sessions it may know of (incognito.rs) and how much each uses, not what it runs.
    /// What's left out is in the rest, so it still comes to the whole.
    pub fn told(mut self, board: &Board, archived: &ArchivedIndex, asker: Option<&str>) -> CpuUse {
        let from = asker.map(|key| codealong_core::from::From::Command(Some(key.to_string())));
        let mut left_out = 0.0;
        self.sessions.retain_mut(|u| {
            let Some(from) = &from else {
                if let Some((_, s)) = board.session(&u.key).or_else(|| archived.get(&u.key)) {
                    (u.title, u.emblem) = (Some(s.title.clone()), s.emblem.clone());
                }
                return true;
            };
            u.programs.clear();
            let known = board.session(&u.key).or_else(|| archived.get(&u.key)).is_some();
            let told = known && crate::incognito::refused(board, archived, from, &u.key).is_none();
            if !told {
                left_out += u.cores;
            }
            told
        });
        self.other = rounded(self.other + left_out);
        self
    }
}

fn rounded(cores: f64) -> f64 {
    (cores * 100.0).round() / 100.0
}

/// Whose a process is.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Whose {
    Session(String),
    Codealong,
    App(String),
}

/// A process at one look: the one above it, what it has used, and its command line.
#[derive(Clone, Debug)]
struct Proc {
    ppid: u32,
    used: CpuUsed,
    command: String,
}

/// The processes at one look, those whose CPU can be read.
struct Look {
    at: i64,
    cpus: u32,
    machine: Option<CpuTime>,
    procs: HashMap<u32, Proc>,
}

/// What a process used between two looks, in nanoseconds: its own, and that of children of its
/// that ended, past what the look before had of them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Spent {
    own: u64,
    ended: u64,
}

/// What a process says of itself, read once and kept while it's there (`asked`).
#[derive(Clone, Debug, Default, PartialEq)]
struct Says {
    /// The session its command line says it runs (`Processes::session_named`).
    runs: Option<(Harness, String)>,
    /// The sessions its environment names (`harness::started_under`).
    under: Vec<(Harness, String)>,
    /// It's Codealong's own program, or what macOS runs for it (its windows' web views).
    codealong: bool,
    app: Option<String>,
    /// What it's called among a session's programs (`called`).
    name: String,
}

/// What was spent between two looks, by whose it is.
struct Step {
    at: i64,
    ms: i64,
    cpus: u32,
    /// What every CPU spent between them, in nanoseconds. None where the OS doesn't say.
    machine: Option<u64>,
    spent: HashMap<Whose, HashMap<Option<String>, u64>>,
}

#[derive(Default)]
struct Cpu {
    last: Option<Look>,
    steps: VecDeque<Step>,
    says: HashMap<(u32, u64), Says>,
    /// What processes that had ended by the last look used before it, by the one they're to be
    /// counted in, where it hadn't taken them in yet.
    owed: HashMap<(u32, u64), u64>,
}

/// The sessions by what ties a process to one.
struct Runs<'a> {
    by_pid: HashMap<u32, (&'a str, Harness)>,
    by_id: HashMap<(Harness, &'a str), &'a str>,
}

impl<'a> Runs<'a> {
    fn of(sessions: impl Iterator<Item = &'a Session>) -> Runs<'a> {
        let (mut by_pid, mut by_id, mut shared) = (HashMap::new(), HashMap::new(), Vec::new());
        for s in sessions {
            // One that's running stands for an ID two accounts have a copy of.
            if s.live || !by_id.contains_key(&(s.harness, s.id.as_str())) {
                by_id.insert((s.harness, s.id.as_str()), s.key.as_str());
            }
            if let Some(pid) = s.pid.filter(|_| s.live) {
                if by_pid.insert(pid, (s.key.as_str(), s.harness)).is_some_and(|(was, _)| was != s.key) {
                    shared.push(pid);
                }
            }
        }
        // A process that serves several sessions is no one's.
        for pid in shared {
            by_pid.remove(&pid);
        }
        Runs { by_pid, by_id }
    }

    fn named(&self, (harness, id): &(Harness, String)) -> Option<&'a str> {
        self.by_id.get(&(*harness, id.as_str())).copied()
    }
}

static CPU: Mutex<Option<Cpu>> = Mutex::new(None);

/// What uses the CPU, as of the last look. None until there have been two to go by.
pub fn now() -> Option<CpuUse> {
    CPU.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(Cpu::now)
}

/// Looks at the processes the engine has just listed, on a thread of its own, as reading a
/// thousand of them takes a few milliseconds of a busy machine's time and nothing waits for it.
pub fn look_at(listed: Arc<Listed>, board: Arc<Board>, archived: Arc<ArchivedIndex>) {
    crate::throttle::spawn_worker("codealong-cpu", move || on_listed(&listed, &board, &archived));
}

/// `look_at`, on this thread.
pub fn on_listed(listed: &Listed, board: &Board, archived: &ArchivedIndex) {
    // Held from before the reading, so that two looks at once, on a machine too busy to end one before
    // the next, are taken in the order they were made.
    let mut cpu = CPU.lock().unwrap_or_else(|e| e.into_inner());
    let system = crate::os::system::system();
    let procs = listed.lines.iter().filter_map(|l| Some((l.pid, Proc { ppid: l.ppid, used: procs::cpu_used(l.pid)?, command: l.command.clone() }))).collect();
    let look = Look { at: crate::util::now_ms(), cpus: system.cpus, machine: system.cpu_time, procs };
    let runs = Runs::of(sessions_once(&board.lanes).into_iter().map(|(s, _)| s).chain(archived.iter().map(|(_, s)| s)));
    let me = std::process::id();
    cpu.get_or_insert_with(Cpu::default).on_look(look, &runs, me, asked);
}

impl Cpu {
    /// A look: what was spent since the one before it, by whose it is. `me` is Codealong's server,
    /// and `ask` reads what a process says of itself.
    fn on_look(&mut self, look: Look, runs: &Runs, me: u32, ask: impl Fn(u32, &str) -> Says) {
        if self.last.as_ref().is_some_and(|l| (0..APART_MS).contains(&(look.at - l.at))) {
            return;
        }
        let before = match self.last.take() {
            Some(before) if (APART_MS..=GAP_MS).contains(&(look.at - before.at)) => before,
            // The first, the first in a while, or the clock went back.
            _ => {
                *self = Cpu { last: Some(look), ..Cpu::default() };
                return;
            }
        };
        let ms = look.at - before.at;
        let machine = before.machine.zip(look.machine).and_then(|(was, now)| busy_ns(was, now, look.cpus, ms));
        let (spent, owed) = spent_between(&before, &look, &self.owed);
        self.owed = owed;
        let mut by: HashMap<Whose, HashMap<Option<String>, u64>> = HashMap::new();
        // The IDs the server itself was started with are passed on to all it runs.
        let inherited = self.says(me, &look, &ask).map(|s| s.under.clone()).unwrap_or_default();
        for (&pid, used) in &spent {
            let Some((whose, name)) = self.whose(pid, &look, runs, me, &inherited, &ask) else { continue };
            let parts = by.entry(whose).or_default();
            for (name, ns) in [(Some(name), used.own), (None, used.ended)] {
                if ns > 0 {
                    *parts.entry(name).or_default() += ns;
                }
            }
        }
        self.says.retain(|(pid, started), _| look.procs.get(pid).is_some_and(|p| p.used.started == *started));
        self.steps.push_back(Step { at: look.at, ms, cpus: look.cpus, machine, spent: by });
        self.steps.retain(|s| s.at > look.at - WINDOW_MS);
        self.last = Some(look);
    }

    /// What a process says of itself, asked the first time it matters.
    fn says(&mut self, pid: u32, look: &Look, ask: &impl Fn(u32, &str) -> Says) -> Option<&Says> {
        let p = look.procs.get(&pid)?;
        Some(self.says.entry((pid, p.used.started)).or_insert_with(|| ask(pid, &p.command)))
    }

    /// Whose a process is, and what it's called there. None for the system's, and any other's that
    /// no app answers for.
    fn whose(&mut self, pid: u32, look: &Look, runs: &Runs, me: u32, inherited: &[(Harness, String)], ask: &impl Fn(u32, &str) -> Says) -> Option<(Whose, String)> {
        // It and those above it, the nearest first, as far as Codealong's server.
        let mut chain = Vec::new();
        let mut at = pid;
        while at != me && at > 1 && chain.len() < 64 && !chain.contains(&at) {
            let Some(p) = look.procs.get(&at) else { break };
            // Windows leaves a process the pid of a parent that has gone, which another may have by
            // now: one that started after what it's above isn't what started it.
            if chain.last().and_then(|below| look.procs.get(below)).is_some_and(|below| p.used.started > below.used.started) {
                break;
            }
            chain.push(at);
            at = p.ppid;
        }
        let ours = at == me;
        let name = self.says(pid, look, ask)?.name.clone();
        for &p in &chain {
            let own = runs.by_pid.get(&p).copied().or_else(|| {
                let named = self.says(p, look, ask)?.runs.as_ref()?;
                Some((runs.named(named)?, named.0))
            });
            if let Some((key, harness)) = own {
                // The agent itself goes by its harness, whatever its program is called.
                return Some((Whose::Session(key.to_string()), if p == pid { harness.word().to_string() } else { name }));
            }
        }
        if self.says(pid, look, ask)?.codealong {
            return Some((Whose::Codealong, name));
        }
        for &p in &chain {
            let under = &self.says(p, look, ask)?.under;
            let mut keys: Vec<&str> = under.iter().filter(|id| !inherited.contains(id)).filter_map(|id| runs.named(id)).collect();
            keys.dedup();
            match keys.as_slice() {
                [] => {}
                [key] => return Some((Whose::Session(key.to_string()), name)),
                // Each harness passes on what it was started with, and nothing says which is nearer.
                _ => break,
            }
        }
        if ours {
            return Some((Whose::Codealong, name));
        }
        let app = self.says(pid, look, ask)?.app.clone()?;
        Some((Whose::App(app), name))
    }

    fn now(&self) -> Option<CpuUse> {
        let last = self.steps.back()?;
        let ms: i64 = self.steps.iter().map(|s| s.ms).sum();
        let cores = |ns: u64| ns as f64 / (ms as f64 * 1e6);
        let mut by: HashMap<&Whose, HashMap<&Option<String>, u64>> = HashMap::new();
        for (whose, parts) in self.steps.iter().flat_map(|s| &s.spent) {
            let all = by.entry(whose).or_default();
            for (name, ns) in parts {
                *all.entry(name).or_default() += ns;
            }
        }
        let (mut sessions, mut apps, mut codealong, mut known) = (Vec::new(), Vec::new(), 0.0, 0.0);
        for (whose, parts) in by {
            let used = cores(parts.values().sum());
            known += used;
            match whose {
                Whose::Codealong => codealong = used,
                Whose::App(name) => apps.push(PartUse { name: Some(name.clone()), cores: used }),
                Whose::Session(key) if used >= LEAST => {
                    let programs = most_first(parts.into_iter().map(|(name, ns)| PartUse { name: name.clone(), cores: cores(ns) }).filter(|p| p.cores >= LEAST).collect());
                    sessions.push(SessionUse { key: key.clone(), cores: rounded(used), programs, ..Default::default() });
                }
                Whose::Session(_) => {}
            }
        }
        sessions.sort_by(|a, b| b.cores.total_cmp(&a.cores).then_with(|| a.key.cmp(&b.key)));
        let apps: Vec<PartUse> = most_first(apps).into_iter().filter(|a| a.cores >= APP_NAMED).take(APPS_MOST).collect();
        // Where the OS says what the machine spent in every look, the rest is what's left of that;
        // else it's what of it could be read.
        let machine = self.steps.iter().map(|s| s.machine).sum::<Option<u64>>().map_or(known, cores);
        let said = sessions.iter().map(|s| s.cores).sum::<f64>() + codealong + apps.iter().map(|a| a.cores).sum::<f64>();
        Some(CpuUse { cpus: last.cpus, as_of: last.at, sessions, codealong: rounded(codealong), apps, other: rounded((machine - said).max(0.0)) })
    }
}

fn most_first(mut parts: Vec<PartUse>) -> Vec<PartUse> {
    parts.iter_mut().for_each(|p| p.cores = rounded(p.cores));
    parts.sort_by(|a, b| b.cores.total_cmp(&a.cores).then_with(|| a.name.cmp(&b.name)));
    parts
}

/// What every CPU spent between two counts, `ms` apart; None when they started again.
fn busy_ns(was: CpuTime, now: CpuTime, cpus: u32, ms: i64) -> Option<u64> {
    let (idle, total) = (now.idle.checked_sub(was.idle)?, now.total.checked_sub(was.total)?);
    let busy = (total > 0).then(|| total.saturating_sub(idle) as f64 / total as f64)?;
    Some((busy * f64::from(cpus) * ms as f64 * 1e6) as u64)
}

/// What each process there now has used since the look before. One that ended took its own count
/// with it, and its time is in the count of what it left to the one that waited for it; what the
/// look before had of it was spent then, so it's taken off there (from the nearest process above
/// it that's still here). One that had ended but not been waited for yet is `owed`: taken off at
/// the next look, and let go of after that, as one nothing waits for is never counted.
fn spent_between(before: &Look, now: &Look, owed: &HashMap<(u32, u64), u64>) -> (HashMap<u32, Spent>, HashMap<(u32, u64), u64>) {
    let same = |pid: u32| match (before.procs.get(&pid), now.procs.get(&pid)) {
        (Some(was), Some(is)) => was.used.started == is.used.started,
        _ => false,
    };
    let mut had: HashMap<u32, u64> = HashMap::new();
    for (&pid, p) in &before.procs {
        if same(pid) {
            continue;
        }
        let (mut up, mut steps) = (p.ppid, 0);
        while !same(up) && steps < 64 {
            let Some(above) = before.procs.get(&up) else { break };
            (up, steps) = (above.ppid, steps + 1);
        }
        if same(up) {
            *had.entry(up).or_default() += p.used.own_ns + p.used.ended_ns;
        }
    }
    let most = (now.at - before.at).max(0) as u64 * 1_000_000 * u64::from(now.cpus.max(1));
    let (mut spent, mut still) = (HashMap::new(), HashMap::new());
    for (&pid, p) in &now.procs {
        // One that wasn't there is counted from its start, and can't have used more than there was.
        let was = before.procs.get(&pid).filter(|_| same(pid)).map(|p| p.used).unwrap_or_default();
        let id = (pid, p.used.started);
        let ended = p.used.ended_ns.saturating_sub(was.ended_ns);
        let had = had.get(&pid).copied().unwrap_or(0);
        let due = had + owed.get(&id).copied().unwrap_or(0);
        if had > ended {
            still.insert(id, had - ended);
        }
        let used = Spent { own: p.used.own_ns.saturating_sub(was.own_ns).min(most), ended: ended.saturating_sub(due).min(most) };
        if used != Spent::default() {
            spent.insert(pid, used);
        }
    }
    (spent, still)
}

/// What a process says of itself: its command line, its environment, and the program it runs or
/// the one answerable for it does.
fn asked(pid: u32, command: &str) -> Says {
    let exe = procs::exe_of(pid);
    let answerable = procs::responsible(pid).filter(|&r| r != pid).and_then(procs::exe_of);
    let codealong = [&exe, &answerable].into_iter().flatten().any(|p| procs::this_binary().as_ref() == Some(p));
    Says {
        runs: crate::harness::session_named(command),
        under: procs::environment(pid).map(|env| crate::harness::started_under(&env)).unwrap_or_default(),
        codealong,
        app: answerable.as_deref().and_then(app_name).or_else(|| exe.as_deref().and_then(app_name)),
        name: called(command, exe.as_deref()),
    }
}

/// The app a program is in, by its bundle: the outermost, as an app keeps its helpers' inside its
/// own.
fn app_name(exe: &Path) -> Option<String> {
    exe.iter().find_map(|part| part.to_str()?.strip_suffix(".app")).map(String::from)
}

/// Programs that run another, a script: what's running is the script.
const RUNNERS: &[&str] = &["node", "python", "ruby", "perl", "bun", "deno"];
/// Options of theirs followed by a value, which isn't the script.
const TAKES_VALUE: &[&str] = &["-r", "--require", "--import", "--loader", "--experimental-loader", "-C", "--conditions", "--env-file", "-W", "-X", "-I"];

/// What a process is called among a session's programs, by its command line and program: an app by
/// its name, a script by the package or file it's from, and any other by its program.
fn called(command: &str, exe: Option<&Path>) -> String {
    let runner = |name: &str| {
        let bare = name.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.').to_ascii_lowercase();
        RUNNERS.contains(&bare.as_str())
    };
    // `ps` joins a command line's words with spaces, so a path that has one is told by the program.
    let whole = exe.and_then(Path::to_str).and_then(|e| Some((e, command.strip_prefix(e)?)));
    let (path, rest) = whole.or_else(|| program_and_rest(command)).unwrap_or((command, ""));
    let name = program_name(path).trim_start_matches('-');
    if runner(name) {
        return script(rest).unwrap_or_else(|| name.to_ascii_lowercase());
    }
    exe.and_then(app_name).filter(|app| !runner(app)).unwrap_or_else(|| name.to_string())
}

/// The script a runner's arguments name: the package it's in, for one that's installed, else its
/// file's name. None for code given on the command line, and for a runner told nothing.
fn script(rest: &str) -> Option<String> {
    let mut words = args(rest).into_iter();
    while let Some(word) = words.next() {
        match word.as_str() {
            "-m" => return words.next(),
            "-e" | "-c" | "-p" | "--eval" | "--print" | "-" => return None,
            w if TAKES_VALUE.contains(&w) => drop(words.next()),
            w if w.starts_with('-') => {}
            w => {
                let installed = w.rsplit_once("node_modules/").map(|(_, at)| at.trim_start_matches(".bin/"));
                let package = installed.map(|at| at.splitn(if at.starts_with('@') { 3 } else { 2 }, '/').take(if at.starts_with('@') { 2 } else { 1 }).collect::<Vec<_>>().join("/"));
                return Some(package.unwrap_or_else(|| program_name(w).to_string())).filter(|n| !n.is_empty());
            }
        }
    }
    None
}

#[cfg(test)]
mod tests;
