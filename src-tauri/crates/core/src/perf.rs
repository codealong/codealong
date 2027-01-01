//! A timing log for finding what makes the app slow. `[debug] perf_log = true` in config.toml
//! appends one line per event to ~/Library/Logs/Codealong/perf.log: every publish (its size,
//! what changed, how long composing took), file-watcher batches, git runs, engine and
//! main-thread lag, the engine's other slow work (each reader's `glance` and `tick`, a rescan
//! of the repos: `took`), and what each window reports through `perf_mark`. Every line carries the
//! wall-clock time and the one-minute load average, so a slow moment can be matched to what
//! the Mac was doing. A main thread stuck for a second is sampled while it's stuck
//! (`sample_stall`), into `stalls/` beside the log, and so are the engine's thread stuck for three
//! (`watch_engine`) and a server slow to become a new build (`sample_handover`), that one with the
//! log off too. A board slow to compose says which of its parts took the time (`parts`). Off,
//! nothing here costs more than an atomic load. The log is cut as it passes `CUT_AT`
//! (`keep_bounded`).

use std::collections::{HashMap, HashSet};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::model::Board;
use crate::util::home;

mod parts;
pub use parts::*;

static ARMED: AtomicBool = AtomicBool::new(false);
static ON: AtomicBool = AtomicBool::new(false);
static FILE: Mutex<Option<File>> = Mutex::new(None);
static WRITTEN: AtomicU64 = AtomicU64::new(0);

/// Where the log is cut: what it held moves to perf.log.1, in place of the one before, so the
/// two together stay under twice this, and either can be read whole by perf-summary.mjs (Node
/// holds no string near 512 MB). Nothing cut it before 2026-11-14, when it held 540 MB from
/// seven weeks; a busy week's was about 100 MB.
const CUT_AT: u64 = 200 * 1024 * 1024;

/// Lines written between looks at the file's length.
const LOOK_EVERY: u64 = 4096;

/// Lag below this isn't worth a line.
pub const LAG_FLOOR: Duration = Duration::from_millis(50);

pub fn enabled() -> bool {
    ON.load(Ordering::Relaxed)
}

pub fn log_path() -> PathBuf {
    crate::config::logs_dir().join("perf.log")
}

/// Only the app logs; `--snapshot` runs load the same config and must not.
pub fn arm() {
    ARMED.store(true, Ordering::Relaxed);
}

/// Follows `debug.perf_log` in config.toml. Turning it on opens the file and writes a header.
pub fn set_enabled(on: bool) {
    if !ARMED.load(Ordering::Relaxed) || on == enabled() {
        return;
    }
    let mut slot = FILE.lock().unwrap_or_else(|e| e.into_inner());
    if !on {
        ON.store(false, Ordering::Relaxed);
        *slot = None;
        return;
    }
    let path = log_path();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    match open_log(&path) {
        Ok(f) => {
            *slot = Some(keep_bounded(&f, &path, CUT_AT).unwrap_or(f));
            drop(slot);
            ON.store(true, Ordering::Relaxed);
            log(&format!("perf log on: pid {}, Codealong {}, {}", std::process::id(), crate::APP_VERSION, date()));
        }
        Err(e) => eprintln!("Couldn't open {}: {e}", path.display()),
    }
}

/// Appends a line, stamped with the time of day and the load average.
pub fn log(line: &str) {
    if !enabled() {
        return;
    }
    // One write for the whole line, newline and all: the app and its server both append to the
    // file, and a line written in pieces could have the other's land in the middle of it.
    let stamped = format!("{} load={:.1} {line}\n", clock(), loadavg());
    if let Ok(mut slot) = FILE.lock() {
        if let Some(f) = slot.as_mut() {
            let _ = f.write_all(stamped.as_bytes());
            if WRITTEN.fetch_add(1, Ordering::Relaxed) % LOOK_EVERY == LOOK_EVERY - 1 {
                if let Some(fresh) = keep_bounded(f, &log_path(), CUT_AT) {
                    *f = fresh;
                }
            }
        }
    }
}

/// The file to write on in place of `f`, when it isn't the one to: `f` has passed `cut_at`, and
/// what's at `path` moves to perf.log.1 for a new file there; or the file at `path` isn't `f`,
/// since the app and its server both write the log and the other one cut it, and this one would
/// write on into perf.log.1. Both only append, so a length that isn't `f`'s is another file, or
/// `f` written to between the two looks, for which opening `path` again does no harm.
fn keep_bounded(f: &File, path: &Path, cut_at: u64) -> Option<File> {
    let ours = f.metadata().ok()?.len();
    let there = std::fs::metadata(path).ok().map(|m| m.len());
    if there == Some(ours) && ours < cut_at {
        return None;
    }
    // Only the writer holding the lock on the file cuts it, and only while the file at `path` is
    // still that one: two cutting at once would have the second move the first's new file over
    // the old one in perf.log.1.
    if ours >= cut_at && f.try_lock().is_ok() {
        if std::fs::metadata(path).is_ok_and(|m| m.len() == ours) {
            let mut cut = path.as_os_str().to_owned();
            cut.push(".1");
            let _ = std::fs::rename(path, cut);
        }
        let _ = f.unlock();
    }
    open_log(path).ok()
}

/// The log, opened to append to and to read: Windows takes a lock (`File::try_lock`) only on a
/// handle that may read or write, which one that only appends may not.
fn open_log(path: &Path) -> std::io::Result<File> {
    OpenOptions::new().create(true).read(true).append(true).open(path)
}

/// Logs how long something waited, when it's long enough to matter.
pub fn lag(what: &str, waited: Duration) {
    if waited >= LAG_FLOOR {
        log(&format!("{what} lag {} ms", waited.as_millis()));
    }
}

/// Logs how long a piece of the engine's own work took, when it's long enough to matter: the
/// engine's lag lines say its thread was held, and these say by what. `what` is only called
/// for a line that's written.
pub fn took(what: impl FnOnce() -> String, took: Duration) {
    if took >= LAG_FLOOR && enabled() {
        log(&format!("{} {} ms", what(), took.as_millis()));
    }
}

/// What a probe hands the main thread to run.
pub type Probe = Box<dyn FnOnce() + Send>;

/// One probe of the main thread: `post` hands it something to run there, and this waits for it.
/// It returns how long that waited, one line's worth however long it was, or None when it never
/// ran (the app is closing). While it waits, `stuck` is called at `stuck_after` and again at
/// `hung_after`: the moments the main thread is stuck, and a sample shows on what.
pub fn probe(post: impl FnOnce(Probe) -> bool, stuck_after: Duration, hung_after: Duration, mut stuck: impl FnMut(Duration)) -> Option<Duration> {
    use std::sync::mpsc::RecvTimeoutError;
    let t = Instant::now();
    let (tx, rx) = std::sync::mpsc::channel();
    let ran: Probe = Box::new(move || {
        let _ = tx.send(t.elapsed());
    });
    if !post(ran) {
        return None;
    }
    for at in [stuck_after, hung_after] {
        match rx.recv_timeout(at.saturating_sub(t.elapsed())) {
            Ok(waited) => return Some(waited),
            Err(RecvTimeoutError::Disconnected) => return None,
            Err(RecvTimeoutError::Timeout) => stuck(at),
        }
    }
    rx.recv().ok()
}

/// The main thread's spells in a loop of AppKit's own, a right-click menu's: the menu runs that
/// loop on the main thread until it closes, and a probe posted meanwhile waits that long, which
/// is the menu being open, not the main thread stuck. Until 2026-12-01 such waits were logged as
/// lags and sampled as stalls: on 11-30, most of the main thread's lags of a second or more, and
/// three of the day's seven samples, were menus held open.
pub struct Modal {
    /// Counted up as a spell begins and again as it ends: odd while one is on.
    turns: AtomicU64,
}

impl Modal {
    pub const fn new() -> Modal {
        Modal { turns: AtomicU64::new(0) }
    }

    /// Runs `spell` (the menu's loop, on the main thread) as one of these spells.
    pub fn run<T>(&self, spell: impl FnOnce() -> T) -> T {
        struct Ended<'a>(&'a AtomicU64);
        impl Drop for Ended<'_> {
            fn drop(&mut self) {
                self.0.fetch_add(1, Ordering::AcqRel);
            }
        }
        self.turns.fetch_add(1, Ordering::AcqRel);
        let _ended = Ended(&self.turns);
        spell()
    }

    /// A mark to ask `since` about, taken before a probe is posted.
    pub fn mark(&self) -> u64 {
        self.turns.load(Ordering::Acquire)
    }

    /// Whether a spell was on at any moment after `mark` was taken: one on when it was taken
    /// (the watcher sleeps between probes, so a menu has mostly opened before the next mark),
    /// or one that began or ended since.
    pub fn since(&self, mark: u64) -> bool {
        mark % 2 == 1 || self.turns.load(Ordering::Acquire) != mark
    }
}

/// Where samples of a stuck main thread go.
pub fn stalls_dir() -> PathBuf {
    crate::config::logs_dir().join("stalls")
}

/// Samples kept of each kind of stuck thread; the oldest go as new ones come.
const KEEP_STALLS: usize = 20;

/// Stuck this long is a freeze, sampled again whenever the last sample was.
pub const HUNG: Duration = Duration::from_secs(10);

/// Sampling costs the Mac a few seconds of work, so a stuck thread is sampled at most this often.
const SAMPLE_GAP: Duration = Duration::from_secs(300);

/// When a watched thread that's stuck is sampled: the first time in `SAMPLE_GAP` it is, and
/// whenever it's `HUNG`.
#[derive(Default)]
pub struct Sampling {
    last: Option<Instant>,
}

impl Sampling {
    /// Whether to sample now a thread that has been stuck for `after`.
    pub fn due(&mut self, after: Duration, now: Instant) -> bool {
        let due = after >= HUNG || self.last.is_none_or(|at| now.saturating_duration_since(at) >= SAMPLE_GAP);
        if due {
            self.last = Some(now);
        }
        due
    }
}

/// The engine's thread, by the name it's started with.
pub const ENGINE_THREAD: &str = "codealong-engine";

/// A probe the engine's thread hasn't got to in this long: everything that changes waits on it
/// with the probe. Its own work is a few hundred milliseconds at most.
const ENGINE_STUCK: Duration = Duration::from_secs(3);

/// What `watch_engine` knows of the engine's thread between probes.
#[derive(Default)]
struct EngineWatch {
    /// It has answered a probe, so its first scan is over: that one takes as long as it takes,
    /// with nothing waiting on it yet, and each launch would be sampled for it.
    going: bool,
    sampling: Sampling,
}

impl EngineWatch {
    /// What to say of an engine whose probe has waited `after`, when it's to be sampled: how
    /// long, and the part of its work it's on, if it's in one that's timed (`doing`).
    fn stuck(&mut self, after: Duration, on: Option<&str>, now: Instant) -> Option<String> {
        if !self.going || !self.sampling.due(after, now) {
            return None;
        }
        let on = on.map_or(String::new(), |part| format!(", composing the board ({part})"));
        Some(format!("engine stuck for {} s{on}", after.as_secs()))
    }
}

/// Every second while the log is on, hands the engine's thread a probe (`post`) and logs how long
/// it waited there: what its lag was, a line for each wait however long. One still waiting after
/// `ENGINE_STUCK` has the server sampled while it's stuck (`sample_engine`). Ends with the engine.
pub fn watch_engine(post: impl Fn(Probe) -> bool + Send + 'static) {
    crate::throttle::spawn_worker("engine watch", move || {
        let mut watch = EngineWatch::default();
        loop {
            std::thread::sleep(Duration::from_secs(1));
            if !enabled() {
                continue;
            }
            let waited = probe(&post, ENGINE_STUCK, HUNG, |after| {
                if let Some(why) = watch.stuck(after, now_doing(), Instant::now()) {
                    sample_engine(why);
                }
            });
            let Some(waited) = waited else { return };
            watch.going = true;
            lag("engine", waited);
        }
    });
}

/// Records what the server's threads are doing while its engine's is stuck, `why` saying for how
/// long and on what: each one's state and stack, as of a server slow to become a new build
/// (`threads_report`), into `stalls/engine-<time>.txt`, and a line here saying where the engine's
/// thread was. Off the calling thread.
fn sample_engine(why: String) {
    crate::throttle::spawn_worker("engine sample", move || {
        let dir = stalls_dir();
        let read = |program: &str, args: &[&str]| crate::procs::run(program, args, None, THREADS_READ_WAIT);
        let found = match threads_report(ENGINE_REPORTS, std::process::id(), &why, &dir, (&stamp(), &file_stamp()), &read) {
            Ok(file) => {
                prune(&dir, ENGINE_REPORTS, KEEP_STALLS);
                engine_found(&std::fs::read_to_string(&file).unwrap_or_default(), &file)
            }
            Err(e) => format!("what its threads were doing couldn't be written down: {e:#}"),
        };
        log(&format!("{why}: {found}"));
    });
}

/// What an engine's report comes to, for the log: where its thread was, when there are stacks to
/// tell it by (macOS), and the file with the rest.
fn engine_found(report: &str, file: &Path) -> String {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    match thread_path(report, |t| t.contains(&format!(": {ENGINE_THREAD}"))) {
        Some(path) => format!("{}; every thread in stalls/{name}", path.describe()),
        None => format!("what its threads were doing is in stalls/{name}"),
    }
}

/// Records what every thread of the app does for two seconds, with `/usr/bin/sample`, into a
/// file in `stalls/`, and logs where the main thread spent them, after `why`. It's called while
/// the main thread is stuck, so the main thread's stack names what it's waiting for. Off the
/// calling thread. Codealong's own frames show as offsets (the release build is stripped); a
/// build of the same commit with `CARGO_PROFILE_RELEASE_STRIP=false` names them, with `atos -o
/// <that binary> -l <the report's load address> <address>`.
pub fn sample_stall(why: String) {
    if !enabled() {
        return;
    }
    std::thread::spawn(move || {
        let dir = stalls_dir();
        let _ = std::fs::create_dir_all(&dir);
        let name = format!("stall-{}.txt", file_stamp());
        let file = dir.join(&name);
        let pid = std::process::id().to_string();
        let path = file.to_string_lossy().into_owned();
        let ran = crate::procs::run("/usr/bin/sample", &[&pid, "2", "5", "-mayDie", "-file", &path], None, Duration::from_secs(120));
        let report = std::fs::read_to_string(&file).unwrap_or_default();
        let found = match (main_thread_path(&report), ran) {
            (Some(p), _) => p.describe(),
            (None, Err(e)) => format!("sample failed: {e:#}"),
            (None, Ok(_)) => "the sample has no main thread".to_string(),
        };
        log(&format!("{why}: {found}; every thread in stalls/{name}"));
        prune(&dir, "stall-", KEEP_STALLS);
    });
}

/// Reports of a server slow to become a new build kept; the oldest go as new ones come.
const KEEP_HANDOVERS: usize = 10;

/// What the reports of a server slow to become a new build are named by, and of a stuck engine.
const HANDOVER_REPORTS: &str = "handover-";
const ENGINE_REPORTS: &str = "engine-";

/// How long a read of a stuck server's threads may take: `sample` symbolicates after it samples,
/// which takes a while at the loads hand-overs have got stuck under.
const THREADS_READ_WAIT: Duration = Duration::from_secs(120);

/// Records what a server asked to become a new build in place (serve.rs `hand_over_from`) is
/// doing while it takes far longer than one does, `why` saying how long: each of its threads'
/// state, and on macOS what each was running, into `stalls/handover-<time>.txt`, and a line in
/// the server's log (and this one) saying where. Whether or not the perf log is on, since a slow
/// one is rare and can't be read once it's over; off the calling thread, since a process held up
/// in the kernel may hold up what reads it. On 2026-12-01 one sat in its exec for some 150 s,
/// where they take 0.3 to 7 s, and launchd couldn't end it, which only a wait in the kernel holds
/// out against; nothing said what it waited on. `ps -M` lists no threads of a process in its
/// exec, or one with no time of its own, or waits with it, and `sample` waits until the exec is
/// over: on 2026-12-03 both of one's samples got through at the moment it ended, 75 s after it
/// was asked (serve.rs `EXEC_WAIT`).
pub fn sample_handover(pid: u32, why: String) {
    // It's asked from the app's loop that follows its server (view.rs `follow`), which mustn't
    // end because the system wouldn't start a thread for a diagnosis: `spawn_worker` says so in
    // the log and goes on.
    crate::throttle::spawn_worker("handover sample", move || {
        let dir = stalls_dir();
        let read = |program: &str, args: &[&str]| crate::procs::run(program, args, None, THREADS_READ_WAIT);
        let line = match threads_report(HANDOVER_REPORTS, pid, &why, &dir, (&stamp(), &file_stamp()), &read) {
            Ok(file) => {
                prune(&dir, HANDOVER_REPORTS, KEEP_HANDOVERS);
                format!("{why}: what its threads were doing is in {}", crate::util::tilde(&file))
            }
            Err(e) => format!("{why}, and what its threads were doing couldn't be written down: {e:#}"),
        };
        note_handover(&line);
    });
}

/// Writes a line about a server's hand-over into the server's log, where the rest of the
/// hand-over is said, and the perf log when it's on.
pub fn note_handover(line: &str) {
    append_line(&crate::os::background::log_path(), &format!("{} {line}", stamp()));
    log(line);
}

/// Runs one of `thread_readers`: `procs::run` in the app, a stand-in in tests, which can't be
/// `procs::stand_in` since that holds for one thread and the reads run on threads of their own.
type ThreadRead<'a> = &'a (dyn Fn(&str, &[&str]) -> anyhow::Result<String> + Sync);

/// Writes what reading `pid`'s threads found (`thread_readers`), under `why` and the time it was
/// noticed (`at`, as the log and a file name write it), into `<kind><file_stamp>.txt` in
/// `dir`, and says where, or why it couldn't. The time is the caller's, not the end of the reads,
/// which a `ps` held up by the stuck process can put off by minutes.
fn threads_report(kind: &str, pid: u32, why: &str, dir: &Path, (at, file_stamp): (&str, &str), read: ThreadRead) -> anyhow::Result<PathBuf> {
    use anyhow::Context;
    std::fs::create_dir_all(dir).with_context(|| format!("couldn't make {}", dir.display()))?;
    let file = dir.join(format!("{kind}{file_stamp}.txt"));
    let sampled = dir.join(format!("{kind}{file_stamp}.sample"));
    let readers = thread_readers(crate::os::current(), pid, &sampled);
    // The reads start together: a `ps` held up by the process it reads mustn't put off `sample`,
    // whose stacks are what the report is for, until the hand-over is over or given up on.
    let found: Vec<anyhow::Result<String>> = std::thread::scope(|scope| {
        let running: Vec<_> = readers
            .iter()
            .map(|(program, args)| {
                let args: Vec<&str> = args.iter().map(String::as_str).collect();
                std::thread::Builder::new().name(format!("read threads {program}")).spawn_scoped(scope, move || read(program, &args))
            })
            .collect();
        running
            .into_iter()
            .zip(&readers)
            .map(|(started, (program, args))| match started {
                Ok(reading) => reading.join().unwrap_or_else(|_| Err(anyhow::anyhow!("{program} panicked"))),
                // No thread for it: read it here, after the others.
                Err(_) => read(program, &args.iter().map(String::as_str).collect::<Vec<_>>()),
            })
            .collect()
    });
    let mut text = format!("{why}, at {at}.\n");
    if readers.is_empty() {
        // Windows can't replace a running program in place, so no server there is asked to.
        text.push_str("Nothing here reads what a process's threads are doing.\n");
    }
    for ((program, args), out) in readers.iter().zip(found) {
        text.push_str(&format!("\n$ {program} {}\n", args.join(" ")));
        match out {
            Ok(out) => text.push_str(&out),
            Err(e) => text.push_str(&format!("It failed: {e:#}\n")),
        }
    }
    // `sample`, the last of them, writes its stacks to the file it's given.
    if let Ok(stacks) = std::fs::read_to_string(&sampled) {
        text.push_str(&stacks);
        let _ = std::fs::remove_file(&sampled);
    }
    std::fs::write(&file, text).with_context(|| format!("couldn't write {}", file.display()))?;
    Ok(file)
}

/// What's run, side by side, to read what a process's threads are doing: each one's state (`U` in
/// macOS's `ps -M`, `D` in Linux's, is a wait in the kernel, which no signal ends; Linux's
/// `wchan` names the kernel's function it waits in), and on macOS each one's stack, from
/// `sample`, into `sampled`.
fn thread_readers(os: crate::os::Os, pid: u32, sampled: &Path) -> Vec<(&'static str, Vec<String>)> {
    let pid = pid.to_string();
    match os {
        crate::os::Os::MacOs => vec![
            ("/bin/ps", vec!["-M".into(), "-p".into(), pid.clone()]),
            ("/usr/bin/sample", vec![pid, "2".into(), "5".into(), "-mayDie".into(), "-file".into(), sampled.to_string_lossy().into_owned()]),
        ],
        crate::os::Os::Linux => vec![("/bin/ps", vec!["-L".into(), "-o".into(), "tid,stat,wchan:32,comm".into(), "-p".into(), pid])],
        crate::os::Os::Windows => Vec::new(),
    }
}

/// Appends one line to a log another process writes too, in one write.
fn append_line(path: &Path, line: &str) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = f.write_all(format!("{line}\n").as_bytes());
    }
}

/// Keeps the last `keep` of the files in `dir` whose names start with `prefix`.
fn prune(dir: &Path, prefix: &str, keep: usize) {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with(prefix))).collect();
    // Their names start with the time, so they sort oldest first.
    files.sort();
    for old in files.iter().take(files.len().saturating_sub(keep)) {
        let _ = std::fs::remove_file(old);
    }
}

/// A thread's heaviest path in a `sample` report: from the thread down to the frame most of its
/// samples were in.
#[derive(Debug, PartialEq)]
pub struct StallPath {
    /// The thread's samples in all.
    pub total: u32,
    /// The samples in the path's last frame.
    pub on: u32,
    /// Outermost first.
    pub frames: Vec<String>,
}

impl StallPath {
    /// Where the thread was, innermost frame first, for the log.
    pub fn describe(&self) -> String {
        let share = if self.total > 0 { self.on * 100 / self.total } else { 0 };
        let inner: Vec<&str> = self.frames.iter().rev().take(12).map(String::as_str).collect();
        // Blocked in the event loop's own wait: nothing of Codealong's, AppKit's or WebKit's was
        // running, so the thread was waiting for an event, or for the CPU to take one.
        let idle = self.frames.last().is_some_and(|f| f.starts_with("mach_msg")) && self.frames.iter().any(|f| f.contains("nextEventMatchingMask"));
        format!("{share}% of {} samples in {}{}", self.total, inner.join(" < "), if idle { " (waiting in its event loop)" } else { "" })
    }
}

/// Finds the main thread's heaviest path in a `sample` report.
pub fn main_thread_path(report: &str) -> Option<StallPath> {
    thread_path(report, |name| name.ends_with(": main") || name.contains("com.apple.main-thread"))
}

/// Finds the heaviest path of the first thread whose line in a `sample` report `is` the one
/// wanted. The call graph lists each thread's frames as a tree whose children come heaviest
/// first, so the path is the thread's first line and each line after it that sits deeper than the
/// one before.
fn thread_path(report: &str, is: impl Fn(&str) -> bool) -> Option<StallPath> {
    let graph = report.split("Call graph:").nth(1)?;
    let mut lines = graph.lines();
    let (mut depth, total) = loop {
        let (indent, count, text) = match graph_line(lines.next()?) {
            Some(l) => l,
            None => continue,
        };
        if is(text) {
            break (indent, count);
        }
    };
    let mut frames = Vec::new();
    let mut on = total;
    for line in lines {
        let Some((indent, count, text)) = graph_line(line) else { break };
        if indent <= depth {
            break;
        }
        frames.push(frame_name(text));
        depth = indent;
        on = count;
    }
    Some(StallPath { total, on, frames })
}

/// A call-graph line: the column its count starts at (its depth), the count, and the frame.
/// What comes before the count is indentation and the tree's own marks.
fn graph_line(line: &str) -> Option<(usize, u32, &str)> {
    let at = line.find(|c: char| c.is_ascii_digit())?;
    if !line[..at].chars().all(|c| matches!(c, ' ' | '+' | '!' | ':' | '|')) {
        return None;
    }
    let rest = &line[at..];
    let end = rest.find(' ')?;
    Some((at, rest[..end].parse().ok()?, rest[end..].trim()))
}

/// A frame's symbol, or for one without (Codealong's own) its image and offset.
fn frame_name(text: &str) -> String {
    let (symbol, rest) = text.split_once("  (in ").unwrap_or((text, ""));
    if symbol != "???" {
        return symbol.to_string();
    }
    let image = rest.split(')').next().unwrap_or("?");
    let offset = rest.split(" + ").nth(1).and_then(|o| o.split_whitespace().next()).unwrap_or("?");
    format!("{image}+{offset}")
}

/// What the engine did between two publishes, and what each publish changed.
#[derive(Default)]
pub struct Counters {
    pub fs_batches: u32,
    pub fs_paths: u32,
    pub fs_ms: u128,
    pub git_jobs: u32,
    lanes: HashMap<String, u64>,
    sessions: HashMap<String, u64>,
    prs: HashMap<String, u64>,
    /// The rest of the board, part by part, to name what else made a publish differ.
    rest: HashMap<String, u64>,
}

impl Counters {
    /// A file-watcher batch: how many paths, how long they took, and where they were
    /// (`batch_at`) for a big or a small one, or one that was slow (`SLOW_BATCH`).
    pub fn fs(&mut self, paths: usize, took: Duration, at: Option<BatchAt>) {
        self.fs_batches += 1;
        self.fs_paths += paths as u32;
        self.fs_ms += took.as_millis();
        if took >= LAG_FLOOR {
            let at = at.as_ref().map_or("", |a| a.said(took));
            log(&format!("fs batch: {paths} paths, {} ms{at}", took.as_millis()));
        }
    }

    /// One line for a publish, and the counters start over.
    pub fn publish_line(&mut self, board: &Board, compose: Duration, hash: Duration, emit: Duration, since_last: Option<Duration>, git_running: usize) -> String {
        let bytes = serde_json::to_string(board).map(|s| s.len()).unwrap_or(0);
        let lanes = diff(&mut self.lanes, board.lanes.iter().map(|l| (l.id.clone(), hash_of(&l))));
        let sessions = diff(&mut self.sessions, board.lanes.iter().flat_map(|l| l.sessions.iter()).map(|s| (s.key.clone(), hash_of(&s))));
        let prs = diff(&mut self.prs, board.prs.iter().map(|p| (p.key.clone(), hash_of(&p))));
        let parts = [
            ("apps", hash_of(&board.apps)),
            ("projects", hash_of(&board.projects)),
            ("notices", hash_of(&board.notices)),
            ("loading", hash_of(&board.loading)),
            ("githubAt", hash_of(&board.github_at)),
            ("githubCurrent", hash_of(&board.github_current)),
            ("usage", hash_of(&board.usage)),
            ("load", hash_of(&board.load)),
            ("pinned", hash_of(&board.pinned)),
            ("pinnedWorktrees", hash_of(&board.pinned_worktrees)),
            ("pinnedPrs", hash_of(&board.pinned_prs)),
            ("githubLogin", hash_of(&board.github_login)),
            ("theme", hash_of(&board.theme)),
            ("schedules", hash_of(&board.schedules)),
            ("todos", hash_of(&board.todos)),
            ("bots", hash_of(&board.bots)),
            ("sides", hash_of(&board.sides)),
            ("teamFiles", hash_of(&board.team_files)),
            ("signIns", hash_of(&board.sign_ins)),
            ("mcp", hash_of(&board.mcp)),
            ("archivedRev", hash_of(&board.archived_rev)),
        ];
        let mut rest: Vec<&str> = parts.iter().filter(|(k, h)| self.rest.get(*k) != Some(h)).map(|(k, _)| *k).collect();
        self.rest = parts.iter().map(|(k, h)| (k.to_string(), *h)).collect();
        if rest.is_empty() {
            rest.push("nothing else");
        }
        let since = since_last.map(|d| format!("{} ms", d.as_millis())).unwrap_or_else(|| "first".into());
        let line = format!(
            "publish {} KB after {since}: changed {lanes} of {} lanes, {sessions} of {} sessions, {prs} of {} prs, {}; compose {} ms, hash {} ms, emit {} ms; since last: {} fs batches ({} paths, {} ms), {} git runs, {git_running} running",
            bytes / 1024,
            board.lanes.len(),
            self.sessions.len(),
            board.prs.len(),
            rest.join(", "),
            compose.as_millis(),
            hash.as_millis(),
            emit.as_millis(),
            self.fs_batches,
            self.fs_paths,
            self.fs_ms,
            self.git_jobs,
        );
        self.fs_batches = 0;
        self.fs_paths = 0;
        self.fs_ms = 0;
        self.git_jobs = 0;
        line
    }
}

/// Replaces `seen` with `fresh` and counts entries that are new or different.
fn diff(seen: &mut HashMap<String, u64>, fresh: impl Iterator<Item = (String, u64)>) -> usize {
    let fresh: HashMap<String, u64> = fresh.collect();
    let changed = fresh.iter().filter(|(k, h)| seen.get(*k) != Some(h)).count();
    *seen = fresh;
    changed
}

fn hash_of<T: serde::Serialize>(v: &T) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    serde_json::to_string(v).unwrap_or_default().hash(&mut h);
    h.finish()
}

fn loadavg() -> f64 {
    crate::os::system::load_average()
}

fn local_tm() -> (libc::tm, u32) {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    (crate::os::system::localtime(now.as_secs() as i64), now.subsec_millis())
}

fn clock() -> String {
    let (tm, ms) = local_tm();
    format!("{:02}:{:02}:{:02}.{ms:03}", tm.tm_hour, tm.tm_min, tm.tm_sec)
}

/// The local date and time, for other logs.
pub fn stamp() -> String {
    format!("{} {}", date(), clock())
}

/// The local time for a file name, sorting as it reads: 2026-09-27-191005.
fn file_stamp() -> String {
    let (tm, _) = local_tm();
    format!("{}-{:02}{:02}{:02}", date(), tm.tm_hour, tm.tm_min, tm.tm_sec)
}

fn date() -> String {
    let (tm, _) = local_tm();
    format!("{}-{:02}-{:02}", tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday)
}

/// A batch this big says where its paths were.
const BIG_BATCH: usize = 1000;

/// A batch this small names its paths: when one is slow, which few files held the engine's
/// thread. On 2026-11-30 three batches of two paths held it 4.4 to 5.1 s at a load of 7, and
/// nothing said which.
const FEW_PATHS: usize = 3;

/// A batch this slow names its paths however many it had (up to `NAMED` of them): on
/// 2026-12-04 batches of 9 to 11 paths held the engine's thread 4 to 6 s at a load of 9 to 21,
/// and nothing said which.
const SLOW_BATCH: Duration = Duration::from_secs(1);

/// How many of a batch's paths are said by name, the rest counted.
const NAMED: usize = 5;

/// Where a batch of changed paths was, for its line in the log when it's slow (`Counters::fs`).
pub struct BatchAt {
    /// What the line says of it.
    at: String,
    /// Said however long the batch took, not only when it took `SLOW_BATCH`.
    always: bool,
}

impl BatchAt {
    /// What a batch's line says of where it was, when it took `took`.
    fn said(&self, took: Duration) -> &str {
        if self.always || took >= SLOW_BATCH {
            &self.at
        } else {
            ""
        }
    }
}

/// Where a batch of changed paths was: its paths by name (the first `NAMED` different ones,
/// and how many more), said for a small batch and for one that was slow, and for a big one the
/// folders most of them were in (three levels under the home folder, four elsewhere), with
/// counts: what a build or an install was writing to.
pub fn batch_at(paths: &[PathBuf]) -> Option<BatchAt> {
    if !enabled() {
        return None;
    }
    Some(batch_at_in(paths, &home()))
}

fn batch_at_in(paths: &[PathBuf], home: &std::path::Path) -> BatchAt {
    if paths.len() >= BIG_BATCH {
        return BatchAt { at: format!(", most in {}", busiest_in(paths, home)), always: true };
    }
    let mut seen = HashSet::new();
    let different: Vec<&PathBuf> = paths.iter().filter(|p| seen.insert(*p)).collect();
    let named: Vec<String> = different.iter().take(NAMED).map(|p| p.display().to_string()).collect();
    let more = match different.len().saturating_sub(NAMED) {
        0 => String::new(),
        n => format!(" and {n} more"),
    };
    BatchAt { at: format!(", in {}{more}", named.join(", ")), always: paths.len() <= FEW_PATHS }
}

fn busiest_in(paths: &[PathBuf], home: &std::path::Path) -> String {
    let mut counts: HashMap<PathBuf, usize> = HashMap::new();
    for p in paths {
        let folder: PathBuf = match p.strip_prefix(home) {
            Ok(rel) => home.join(rel.components().take(3).collect::<PathBuf>()),
            Err(_) => p.components().take(5).collect(),
        };
        *counts.entry(folder).or_default() += 1;
    }
    let mut top: Vec<(PathBuf, usize)> = counts.into_iter().collect();
    top.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    top.iter().take(3).map(|(f, n)| format!("{} ({n})", f.display())).collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A probe against a stand-in main thread the test drives: what's posted comes out of a
    /// channel, and the test runs it once the probe has said it's stuck as often as asked.
    fn probe_stuck_until(moments: usize) -> (Option<Duration>, Vec<Duration>) {
        let (stuck_after, hung_after) = (Duration::from_millis(50), Duration::from_millis(150));
        let (post_tx, posted) = std::sync::mpsc::channel::<Probe>();
        let (said_tx, said) = std::sync::mpsc::channel::<Duration>();
        let prober = std::thread::spawn(move || {
            probe(move |p| post_tx.send(p).is_ok(), stuck_after, hung_after, |after| {
                let _ = said_tx.send(after);
            })
        });
        let run = posted.recv().unwrap();
        let heard: Vec<Duration> = (0..moments).map(|_| said.recv().unwrap()).collect();
        run();
        (prober.join().unwrap(), heard)
    }

    #[test]
    fn probes_say_when_the_main_thread_is_stuck_and_for_how_long() {
        // Stuck past the first moment: that's when it's sampled, and the whole wait is logged.
        let (waited, heard) = probe_stuck_until(1);
        assert_eq!(heard, [Duration::from_millis(50)]);
        assert!(waited.unwrap() >= Duration::from_millis(50));
        // Frozen: sampled again at the second.
        let (waited, heard) = probe_stuck_until(2);
        assert_eq!(heard, [Duration::from_millis(50), Duration::from_millis(150)]);
        assert!(waited.unwrap() >= Duration::from_millis(150));
        // A probe the main thread drops (the app closing), or that can't be posted, says nothing.
        let dropped = probe(|p| {
            drop(p);
            true
        }, Duration::from_secs(5), Duration::from_secs(10), |_| panic!("dropped, not stuck"));
        assert_eq!(dropped, None);
        assert_eq!(probe(|_| false, Duration::from_secs(5), Duration::from_secs(10), |_| panic!("never posted")), None);
    }

    const BUSY: &str = "Analysis of sampling codealong (pid 1) every 5 milliseconds
Load Address:    0x10092c000

Call graph:
    400 Thread_1001: main
    + 400 start  (in dyld) + 6992  [0x184d804e4]
    +   400 ???  (in codealong)  load address 0x10092c000 + 0x1054  [0x10092d054]
    +     390 -[NSApplication run]  (in AppKit) + 368  [0x18963113c]
    +     ! 390 -[NSApplication(NSEventRouting) sendEvent:]  (in AppKit) + 964  [0x18a1d2390]
    +     !   385 +[NSWindow windowNumberAtPoint:belowWindowWithWindowNumber:]  (in AppKit) + 164  [0x1897cecac]
    +     !   : 385 SLSCopyWindowRoutingRecordsForScreenLocation  (in SkyLight) + 180  [0x18bc784b8]
    +     !   : | 385 mach_msg2_trap  (in libsystem_kernel.dylib) + 8  [0x185107c34]
    +     !   5 objc_msgSend  (in libobjc.A.dylib) + 56  [0x184ce7038]
    +     10 ???  (in codealong)  load address 0x10092c000 + 0x2000  [0x10092e000]
    400 Thread_1002: com.apple.NSEventThread
    + 400 thread_start  (in libsystem_pthread.dylib) + 8  [0x18514ab80]

Total number in stack (recursive counted multiple, when >=5):
";

    #[test]
    fn finds_where_a_stuck_main_thread_waits() {
        let p = main_thread_path(BUSY).unwrap();
        assert_eq!((p.total, p.on), (400, 385));
        assert_eq!(
            p.frames,
            ["start", "codealong+0x1054", "-[NSApplication run]", "-[NSApplication(NSEventRouting) sendEvent:]", "+[NSWindow windowNumberAtPoint:belowWindowWithWindowNumber:]", "SLSCopyWindowRoutingRecordsForScreenLocation", "mach_msg2_trap"]
        );
        assert_eq!(
            p.describe(),
            "96% of 400 samples in mach_msg2_trap < SLSCopyWindowRoutingRecordsForScreenLocation < +[NSWindow windowNumberAtPoint:belowWindowWithWindowNumber:] < -[NSApplication(NSEventRouting) sendEvent:] < -[NSApplication run] < codealong+0x1054 < start"
        );
        assert_eq!(main_thread_path("no call graph here"), None);
    }

    #[test]
    fn says_when_the_main_thread_was_only_waiting_for_events() {
        let idle = "Call graph:
    200 Thread_1: main
    + 200 -[NSApplication(NSEventRouting) nextEventMatchingMask:untilDate:inMode:dequeue:]  (in AppKit) + 72  [0x18a1d3678]
    +   200 _BlockUntilNextEventMatchingListInMode  (in HIToolbox) + 48  [0x19218014c]
    +     200 mach_msg2_trap  (in libsystem_kernel.dylib) + 8  [0x185107c34]
";
        let d = main_thread_path(idle).unwrap().describe();
        assert!(d.starts_with("100% of 200 samples in mach_msg2_trap < _BlockUntilNextEventMatchingListInMode"), "{d}");
        assert!(d.ends_with("(waiting in its event loop)"), "{d}");
    }

    /// A stuck server's report on macOS: its threads' states from `ps -M`, then `sample`'s
    /// stacks, which it wrote to the file it was given, taken into the report and that file gone.
    /// `sample` starts while `ps` is still held up: here `ps` answers only once it has.
    #[test]
    fn a_stuck_servers_report_has_its_threads_states_and_stacks() {
        let dir = crate::fixtures::scratch("handover-report");
        let ran = Mutex::new(Vec::new());
        let (started, sample_started) = std::sync::mpsc::channel::<()>();
        let (started, sample_started) = (Mutex::new(started), Mutex::new(sample_started));
        let read = |program: &str, args: &[&str]| -> anyhow::Result<String> {
            ran.lock().unwrap().push(format!("{program} {}", args.join(" ")));
            if program.ends_with("sample") {
                let file = args.iter().skip_while(|a| **a != "-file").nth(1).expect("a file to write to");
                std::fs::write(file, "Call graph:\n    200 Thread_1: peers-feeder\n    + 200 __posix_spawn\n").unwrap();
                started.lock().unwrap().send(()).unwrap();
                return Ok("Sampling process 981 for 2 seconds\n".into());
            }
            // Not a time limit: only how long a broken test hangs before it fails.
            sample_started.lock().unwrap().recv_timeout(Duration::from_secs(60)).map_err(|_| anyhow::anyhow!("sample hadn't started"))?;
            Ok("USER PID STAT\nme   981 U\n".into())
        };
        let file = crate::os::as_if(crate::os::Os::MacOs, || threads_report(HANDOVER_REPORTS, 981, "Codealong's server (pid 981) hadn't become this build 15 s after it was asked", &dir, ("2026-12-01 10:31:17.402", "2026-12-01-103117"), &read)).unwrap();
        assert_eq!(file, dir.join("handover-2026-12-01-103117.txt"));
        let sampled = dir.join("handover-2026-12-01-103117.sample");
        let mut ran = ran.into_inner().unwrap();
        ran.sort();
        assert_eq!(ran, vec!["/bin/ps -M -p 981".to_string(), format!("/usr/bin/sample 981 2 5 -mayDie -file {}", sampled.display())]);
        let report = std::fs::read_to_string(&file).unwrap();
        assert!(report.starts_with("Codealong's server (pid 981) hadn't become this build 15 s after it was asked, at 2026-12-01 10:31:17.402.\n"), "the time it was noticed, not the reads' end: {report}");
        assert!(report.contains("\n$ /bin/ps -M -p 981\nUSER PID STAT\nme   981 U\n"), "{report}");
        assert!(report.contains("Sampling process 981 for 2 seconds\nCall graph:\n"), "sample's stacks follow what it printed: {report}");
        assert!(report.contains("+ 200 __posix_spawn"), "sample's stacks are in it: {report}");
        assert!(!sampled.exists(), "sample's own file is taken into the report");
    }

    /// Linux has no `sample`: its `ps` says each thread's state and the kernel's function it
    /// waits in. Windows asks no server to become a new build, and reads nothing.
    #[test]
    fn other_systems_read_what_they_can_of_a_stuck_server() {
        let sampled = Path::new("/tmp/x.sample");
        assert_eq!(thread_readers(crate::os::Os::Linux, 981, sampled), vec![("/bin/ps", ["-L", "-o", "tid,stat,wchan:32,comm", "-p", "981"].map(String::from).to_vec())]);
        assert!(thread_readers(crate::os::Os::Windows, 981, sampled).is_empty());
        // A read that fails says so in the report rather than leaving it out.
        let dir = crate::fixtures::scratch("handover-failed");
        let failed = |_: &str, _: &[&str]| -> anyhow::Result<String> { Err(anyhow::anyhow!("ps timed out")) };
        let file = crate::os::as_if(crate::os::Os::Linux, || threads_report(HANDOVER_REPORTS, 981, "slow", &dir, ("t", "t"), &failed)).unwrap();
        assert!(std::fs::read_to_string(file).unwrap().contains("It failed: ps timed out"));
    }

    /// A report that couldn't be written is an error, so the log doesn't name a file that isn't
    /// there: here its folder is a file.
    #[test]
    fn a_report_that_couldnt_be_written_says_so() {
        let dir = crate::fixtures::scratch("handover-unwritable");
        let not_a_folder = dir.join("stalls");
        std::fs::write(&not_a_folder, "").unwrap();
        let read = |_: &str, _: &[&str]| -> anyhow::Result<String> { Ok(String::new()) };
        let e = crate::os::as_if(crate::os::Os::Linux, || threads_report(HANDOVER_REPORTS, 981, "slow", &not_a_folder, ("t", "t"), &read)).unwrap_err();
        assert!(format!("{e:#}").starts_with(&format!("couldn't make {}", not_a_folder.display())), "{e:#}");
    }

    /// A stuck thread is sampled once in five minutes, and once more when it's a freeze, whenever
    /// the last sample was.
    #[test]
    fn a_stuck_thread_is_sampled_now_and_then_and_a_frozen_one_always() {
        let t = Instant::now();
        let at = |s: u64| t + Duration::from_secs(s);
        let mut sampling = Sampling::default();
        assert!(sampling.due(ENGINE_STUCK, at(0)));
        assert!(sampling.due(HUNG, at(7)), "still stuck: a freeze");
        assert!(!sampling.due(ENGINE_STUCK, at(60)), "stuck again soon after");
        assert!(!sampling.due(ENGINE_STUCK, at(306)));
        assert!(sampling.due(ENGINE_STUCK, at(307)), "five minutes since the last");
    }

    /// The first scan isn't a stall: the engine is watched from its first answer on. Then what's
    /// said names the part of the board it's on, when it's composing one.
    #[test]
    fn a_stuck_engine_is_said_with_what_its_on_once_it_has_got_going() {
        let t = Instant::now();
        let mut watch = EngineWatch::default();
        assert_eq!(watch.stuck(ENGINE_STUCK, None, t), None);
        assert_eq!(watch.stuck(HUNG, None, t), None, "however long the first scan takes");
        watch.going = true;
        assert_eq!(watch.stuck(ENGINE_STUCK, Some("modes"), t).as_deref(), Some("engine stuck for 3 s, composing the board (modes)"));
        assert_eq!(watch.stuck(ENGINE_STUCK, Some("modes"), t), None, "sampled just now");
        assert_eq!(watch.stuck(HUNG, None, t).as_deref(), Some("engine stuck for 10 s"));
    }

    /// The log says where a stuck engine's own thread was, found among the server's by its name;
    /// where there are no stacks (Linux), which file has the threads' states.
    #[test]
    fn a_stuck_engines_line_says_where_its_thread_was() {
        let file = Path::new("/logs/stalls/engine-2027-01-02-103901.txt");
        let report = "engine stuck for 3 s, at 2027-01-02 10:39:01.000.

$ /usr/bin/sample 981 2 5
Call graph:
    310 Thread_1   DispatchQueue_1: com.apple.main-thread  (serial)
    + 310 start  (in dyld) + 6992  [0x184d804e4]
    310 Thread_2: codealong-engine
    + 310 thread_start  (in libsystem_pthread.dylib) + 8  [0x18514ab80]
    +   310 ???  (in codealong)  load address 0x10092c000 + 0x1054  [0x10092d054]
    +     310 sysctl  (in libsystem_c.dylib) + 20  [0x185107c34]
    +       310 __sysctl  (in libsystem_kernel.dylib) + 8  [0x185107c38]
";
        assert_eq!(engine_found(report, file), "100% of 310 samples in __sysctl < sysctl < codealong+0x1054 < thread_start; every thread in stalls/engine-2027-01-02-103901.txt");
        assert_eq!(engine_found("$ /bin/ps -L -p 981\n", file), "what its threads were doing is in stalls/engine-2027-01-02-103901.txt");
    }

    /// Each kind of report keeps its own last few, and leaves the other's be.
    #[test]
    fn pruning_keeps_each_kinds_last_few() {
        let dir = crate::fixtures::scratch("prune-stalls");
        for name in ["stall-1.txt", "stall-2.txt", "handover-1.txt", "handover-2.txt", "handover-3.txt"] {
            std::fs::write(dir.join(name), "").unwrap();
        }
        prune(&dir, "handover-", 2);
        let mut left: Vec<String> = std::fs::read_dir(&*dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        left.sort();
        assert_eq!(left, ["handover-2.txt", "handover-3.txt", "stall-1.txt", "stall-2.txt"]);
    }

    /// Samples this test process with the real `sample` and reads its main thread back, so the
    /// report's format is checked against the tool itself: `cargo test samples_itself -- --ignored`.
    #[test]
    #[ignore]
    fn samples_itself() {
        let file = std::env::temp_dir().join(format!("codealong-sample-{}.txt", std::process::id()));
        let pid = std::process::id().to_string();
        crate::procs::run("/usr/bin/sample", &[&pid, "1", "5", "-mayDie", "-file", &file.to_string_lossy()], None, Duration::from_secs(120)).unwrap();
        let report = std::fs::read_to_string(&file).unwrap();
        let _ = std::fs::remove_file(&file);
        let p = main_thread_path(&report).expect("a main thread");
        assert!(p.total > 0 && !p.frames.is_empty(), "{p:?}");
        println!("{}", p.describe());
    }

    /// Reads this process with the real `ps` and `sample` while a thread of the engine's name waits,
    /// and finds where it was: `cargo test reads_a_stuck_engines_thread -- --ignored`.
    #[test]
    #[ignore = "samples this process for some seconds"]
    fn reads_a_stuck_engines_thread() {
        let (go, held) = std::sync::mpsc::channel::<()>();
        let engine = std::thread::Builder::new().name(ENGINE_THREAD.into()).spawn(move || held.recv()).unwrap();
        let dir = crate::fixtures::scratch("engine-report");
        let read = |program: &str, args: &[&str]| crate::procs::run(program, args, None, THREADS_READ_WAIT);
        let file = threads_report(ENGINE_REPORTS, std::process::id(), "engine stuck for 3 s", &dir, (&stamp(), &file_stamp()), &read).unwrap();
        let _ = (go.send(()), engine.join());
        let said = engine_found(&std::fs::read_to_string(&file).unwrap(), &file);
        println!("{said}");
        assert!(said.contains(" samples in ") && said.contains("; every thread in stalls/engine-"), "{said}");
    }

    #[test]
    fn diff_counts_new_and_changed_entries_and_forgets_gone_ones() {
        let mut seen = HashMap::new();
        assert_eq!(diff(&mut seen, vec![("a".into(), 1), ("b".into(), 2)].into_iter()), 2);
        assert_eq!(diff(&mut seen, vec![("a".into(), 1), ("b".into(), 3)].into_iter()), 1);
        assert_eq!(diff(&mut seen, vec![("b".into(), 3)].into_iter()), 0);
        assert_eq!(seen.len(), 1);
    }

    #[test]
    fn publish_line_names_bots_schedules_todos_and_sides_when_they_change() {
        let mut counters = Counters::default();
        let mut board = Board::default();
        let _ = counters.publish_line(&board, Duration::ZERO, Duration::ZERO, Duration::ZERO, None, 0);
        board.bots.push(codealong_model::bots::Item::default());
        let line = counters.publish_line(&board, Duration::ZERO, Duration::ZERO, Duration::ZERO, Some(Duration::from_millis(10)), 0);
        assert!(line.contains("0 of 0 prs, bots;"), "{line}");
        board.archived_rev = 1;
        let rev = counters.publish_line(&board, Duration::ZERO, Duration::ZERO, Duration::ZERO, Some(Duration::from_millis(10)), 0);
        assert!(rev.contains("0 of 0 prs, archivedRev;"), "{rev}");
        let unchanged = counters.publish_line(&board, Duration::ZERO, Duration::ZERO, Duration::ZERO, Some(Duration::from_millis(10)), 0);
        assert!(unchanged.contains("0 of 0 prs, nothing else;"), "{unchanged}");
    }

    /// The log is cut once it passes its limit, and the process that didn't cut it follows the
    /// cut to the new file rather than write on into the old one.
    #[test]
    fn the_log_is_cut_at_its_limit_and_both_writers_follow() {
        let dir = crate::fixtures::scratch("perf-cut");
        let path = dir.join("perf.log");
        let open = || open_log(&path).unwrap();
        let (mut app, mut server) = (open(), open());
        app.write_all(b"0123456789").unwrap();
        // Under the limit, and the file there is the one each writes: nothing to do.
        assert!(keep_bounded(&app, &path, 20).is_none());
        assert!(keep_bounded(&server, &path, 20).is_none());
        server.write_all(b"0123456789").unwrap();
        // The server holds it, cutting it itself: the app leaves it be.
        server.try_lock().unwrap();
        assert!(keep_bounded(&app, &path, 20).is_some());
        assert!(!dir.join("perf.log.1").exists(), "only the writer holding the lock cuts");
        server.unlock().unwrap();
        let mut fresh = keep_bounded(&app, &path, 20).expect("past its limit, the log is cut");
        assert_eq!(std::fs::read_to_string(dir.join("perf.log.1")).unwrap(), "01234567890123456789");
        fresh.write_all(b"app").unwrap();
        // The server's file is now perf.log.1, a length the new perf.log doesn't have.
        let mut followed = keep_bounded(&server, &path, 20).expect("a writer follows the other's cut");
        followed.write_all(b"server").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "appserver");
        assert_eq!(std::fs::read_to_string(dir.join("perf.log.1")).unwrap(), "01234567890123456789");
    }

    #[test]
    fn logging_is_off_until_armed_and_enabled() {
        assert!(!enabled());
        set_enabled(true);
        assert!(!enabled(), "an unarmed process (a --snapshot run) never logs");
    }

    #[test]
    fn busiest_names_the_folders_a_big_batch_was_in() {
        let home = std::path::Path::new("/Users/me");
        let mut paths: Vec<PathBuf> = (0..5).map(|i| home.join(format!("code/app/node_modules/pkg{i}/index.js"))).collect();
        paths.extend((0..2).map(|i| PathBuf::from(format!("/private/tmp/build/out/file{i}"))));
        paths.push(home.join("code/app/src/main.ts"));
        // Each folder as the paths' own parts make it, which on Windows are `\`-joined.
        let (modules, out, src) = (home.join("code").join("app").join("node_modules"), std::path::Path::new("/private/tmp/build/out").components().collect::<PathBuf>(), home.join("code").join("app").join("src"));
        assert_eq!(busiest_in(&paths, home), format!("{} (5), {} (2), {} (1)", modules.display(), out.display(), src.display()));
        let big: Vec<PathBuf> = (0..BIG_BATCH).map(|i| home.join(format!("code/app/node_modules/pkg{i}/index.js"))).collect();
        assert_eq!(batch_at_in(&big, home).said(Duration::ZERO), format!(", most in {} ({BIG_BATCH})", modules.display()));
    }

    #[test]
    fn a_small_batch_names_its_paths_and_one_in_between_only_when_slow() {
        let home = std::path::Path::new("/Users/me");
        let (usage, state) = (home.join(".claude/usage.json"), home.join("Library/Codealong/state.json"));
        let quick = LAG_FLOOR;
        assert_eq!(batch_at_in(&[usage.clone(), state.clone()], home).said(quick), format!(", in {}, {}", usage.display(), state.display()));
        // The same file twice in a batch is named once.
        assert_eq!(batch_at_in(&[state.clone(), state.clone()], home).said(quick), format!(", in {}", state.display()));
        let some: Vec<PathBuf> = (0..50).map(|i| home.join(format!("code/app/src/f{i}.ts"))).collect();
        let some_at = batch_at_in(&some, home);
        assert_eq!(some_at.said(quick), "");
        let first: Vec<String> = some[..NAMED].iter().map(|p| p.display().to_string()).collect();
        assert_eq!(some_at.said(SLOW_BATCH), format!(", in {} and {} more", first.join(", "), 50 - NAMED));
    }

    /// What holds the main thread past the moment it counts as stuck, in `a_probe_that_waited_on_a_menu_is_told_from_a_stuck_main_thread`.
    #[derive(Clone, Copy)]
    enum Holding {
        /// Work of the app's own, no menu up.
        Work,
        /// A menu that opens after the watcher's mark.
        MenuOpening,
        /// A menu already open when the watcher marks and posts its probe, as is usual: the
        /// watcher sleeps a second between probes, which take milliseconds.
        MenuOpen,
    }

    #[test]
    fn a_probe_that_waited_on_a_menu_is_told_from_a_stuck_main_thread() {
        let menus = Modal::new();
        // The watcher marks and posts a probe; the main thread is held past the moment it
        // counts as stuck, then runs the probe. Says how long the probe waited, and what the
        // watcher would make of it while it was stuck and once it ran.
        let main_thread = |holding: Holding| {
            let (post_tx, posted) = std::sync::mpsc::channel::<Probe>();
            let (said_tx, said) = std::sync::mpsc::channel::<()>();
            let watch = |mark: u64| {
                let prober = std::thread::spawn(move || probe(move |p| post_tx.send(p).is_ok(), Duration::from_millis(50), Duration::from_secs(60), |_| {
                    let _ = said_tx.send(());
                }));
                let run = posted.recv().unwrap();
                said.recv().unwrap();
                (mark, prober, run, menus.since(mark))
            };
            let (mark, prober, run, while_stuck) = match holding {
                Holding::Work => watch(menus.mark()),
                Holding::MenuOpening => {
                    let mark = menus.mark();
                    menus.run(|| watch(mark))
                }
                Holding::MenuOpen => menus.run(|| watch(menus.mark())),
            };
            run();
            let waited = prober.join().unwrap().unwrap();
            (waited, while_stuck, menus.since(mark))
        };
        for holding in [Holding::MenuOpening, Holding::MenuOpen] {
            let (waited, while_stuck, after) = main_thread(holding);
            assert!(waited >= Duration::from_millis(50));
            assert!(while_stuck && after, "a menu's loop isn't a stall, while it's open or once it closed");
        }
        let (waited, while_stuck, after) = main_thread(Holding::Work);
        assert!(waited >= Duration::from_millis(50));
        assert!(!while_stuck && !after, "work of the app's own with no menu up is a stall");
    }
}
