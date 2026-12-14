//! Codealong's own terminals: a shell on a pseudo-terminal of Codealong's, run by the server for
//! a session and shown in the drawer under its box (src/ui/terminal/). Unlike a tab of your
//! terminal app, Codealong holds the screen itself, so what a command printed is read exactly,
//! a full-screen program included, and the windows, the command line and an agent all see the
//! same terminal.
//!
//! Each terminal is a thread (`run`) that owns its emulator (screen.rs: Ghostty's, whose types
//! may not leave the thread that made them) and takes everything that reaches the terminal as a
//! message (`Msg`): what its process printed, read by a thread of its own (`read`); the process
//! ending, waited on by another (`wait`); a window's input and size. What goes to the process is
//! written by a third (`write`), so a program that doesn't read its input never holds up the
//! screen.
//!
//! Screens go to the windows as frames (screen.rs `Frame`), the event `terminal-frame`, only
//! while a window shows the terminal: a window that shows one says so (`watch`) and says it again
//! every few seconds while it does, so a window that went without saying stops getting them. A
//! frame goes out at most every `FRAME_EVERY` while the program prints, and at once after a quiet
//! spell, so typing is echoed without waiting. The board lists each session's terminals
//! (`glances`), which the windows show as tabs.
//!
//! The terminals outlive the server's build: a server replaced by a new build of the same app
//! hands them over (`hand_over`, serve.rs `hand_over`). It becomes the new build in place, so its
//! processes stay its children and nothing is told, and the new build takes each terminal back
//! from the descriptor handed to it and a snapshot of its screen (`take_over`). A server that ends
//! any other way (a crash, a quit) ends their shells.

const _CHECKOUT: Option<&str> = option_env!("CODEALONG_CHECKOUT");

pub mod runner;
#[cfg(test)]
#[path = "../../sys/src/fixtures.rs"]
mod fixtures;

use codealong_sys::{os, procs, store, util, APP_VERSION};

pub(crate) use os::tty::resolved_login_shell as login_shell;

use codealong_vt::queries;
pub use codealong_vt::screen;

use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

pub use codealong_vt::Size;

fn pty_size(s: Size) -> pty::Size {
    pty::Size { cols: s.cols, rows: s.rows, cell_width: s.cell_width, cell_height: s.cell_height }
}
pub use screen::{Frame, Input, Theme};

use os::pty;
use util::now_ms;

/// How often a terminal sends a frame while its program prints.
const FRAME_EVERY: Duration = Duration::from_millis(16);
/// How long a window's word that it shows a terminal holds: it says it again before then.
const WATCH_FOR: Duration = Duration::from_secs(20);
/// How often what's in front on a terminal is looked at.
const LOOK_EVERY: Duration = Duration::from_secs(1);
/// How often a watched terminal is asked whether it reads a password (`reads_password`).
const ECHO_EVERY: Duration = Duration::from_millis(200);
/// How long a terminal's program has printed nothing, and nothing's been typed into it, before
/// what's before its cursor may be a question it waits on you for (`Asking`).
const QUIET_BEFORE_ASKING: Duration = Duration::from_secs(2);
/// How long a hung-up process has to end before it's killed.
const HANG_UP_WAIT: Duration = Duration::from_secs(3);
/// The size a terminal starts at when the window opening it hasn't measured.
pub const DEFAULT_SIZE: Size = Size { cols: 100, rows: 24, cell_width: 8, cell_height: 17 };

/// A terminal as the board lists it.
#[derive(Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(optional_fields))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "TerminalGlance"))]
#[serde(rename_all = "camelCase")]
pub struct Glance {
    pub id: String,
    /// The session it's for.
    pub session: String,
    /// The title its program set (OSC 0 or 2), if any.
    pub title: String,
    /// The shell's name (`zsh`), or a command's first word.
    pub shell: String,
    /// The command it runs, when it was opened for one rather than for a shell.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// Where it started, or where its shell last said it is (OSC 7).
    pub folder: String,
    pub started_at: i64,
    /// Its process hasn't ended.
    pub running: bool,
    /// How its process ended: its status, or 128 and the signal that ended it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exit: Option<i32>,
    /// The program in front, when it isn't the shell itself (`vim`, `npm`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub program: Option<String>,
    /// When its program last rang the bell.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bell_at: Option<i64>,
    /// Its device (`/dev/ttys012`): a session whose process has it runs here.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub tty: String,
    /// The session's own process runs in it: it's where the session lives, opened to start or
    /// resume it in Codealong's terminal (launch/codealong.rs), not a terminal beside it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub hosts: bool,
    /// What its program waits on you to type, as it asks it: the text before the cursor
    /// (`Continue? [y/N]`), once it has gone quiet with nothing under it at work (`Asking`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asks: Option<String>,
    /// Since when it has asked: when its program last printed, or something was typed into it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asks_since: Option<i64>,
    /// A persistent command runner for this session (terminal_runner.rs): reused across Run clicks
    /// and `!` commands so `cd` and shell variables carry across steps.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub runner: bool,
    /// True while a persistent runner is executing a command; false when idle and ready for the
    /// next Run click.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub busy: bool,
    /// When the runner's latest command started, so a drawer showing a reused runner tab knows to
    /// surface it again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_at: Option<i64>,
}

/// What a terminal's thread is told.
enum Msg {
    Output(Vec<u8>),
    /// The terminal's other side closed: nothing more will be printed.
    Hangup,
    /// The process ended, with its status.
    Exited(i32),
    Input(Vec<Input>),
    Paste { text: String, unsafe_ok: bool, reply: Sender<bool> },
    Resize(Size),
    Theme(Theme),
    Watch { window: String, on: bool },
    Copy(Sender<Option<String>>),
    Text(Sender<String>),
    /// Bytes for the program as they are, as if typed: a message sent to the session in it, a key
    /// that answers its prompt.
    Write(Vec<u8>),
    /// Dispatches a new command to an idle persistent runner terminal (terminal_runner.rs).
    Run {
        id: String,
        dir: PathBuf,
        command: String,
        claim: Arc<AtomicU8>,
        before_wake: Box<dyn FnOnce(&str, i64, &str) -> Result<(), String> + Send>,
        reply: Sender<Result<(String, i64, String), String>>,
    },
    /// Another terminal shows this one (`attach`): its screen as escape sequences to `reply`, then
    /// what the program prints to `out`, at its size while it's attached.
    Attach { tap: u64, size: Option<Size>, out: Sender<Vec<u8>>, reply: Sender<Vec<u8>> },
    /// An attached terminal's new size.
    AttachSize(Size),
    /// An attached terminal let go (`detach`).
    Detach(u64),
    /// The server is handing its terminals to the next (`hand_over`): the terminal as it's handed,
    /// with its screen's snapshot, after which its thread ends and leaves its process be.
    HandOver(Sender<Option<(Handed, Option<Vec<u8>>)>>),
    Close,
}

struct Entry {
    glance: Glance,
    tx: Sender<Msg>,
    /// Stops its reader (`read`): as it closes, or as it's handed over.
    stop: Arc<AtomicBool>,
    /// Signals in tests that `run()` has processed `Msg::Hangup` (`reader_done = true`).
    #[cfg(test)]
    reader_done: Arc<AtomicBool>,
    /// Control folder for a persistent runner (terminal_runner.rs), so prune leaves live ones be.
    runner_control: Option<PathBuf>,
    /// Run id currently executing in a persistent runner, so `terminal::close` never hangs up a
    /// live shared shell for an already-ended run or another run.
    active_run: Option<String>,
}

/// A terminal as one server hands it to the next build (`hand_over`, `take_over`): what the board
/// lists of it, its side of the terminal as a descriptor for the next build (sent through a socket,
/// serve.rs `hand_over`; `fd` is this process's number for it), its process,
/// and its screen's snapshot in a file beside Codealong's.
#[derive(Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Handed {
    pub glance: Glance,
    pub fd: i32,
    pub pid: u32,
    pub size: Size,
    #[serde(default)]
    pub theme: Option<Theme>,
    pub close_on_exit: bool,
    /// Its `Open::done`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub done: Option<PathBuf>,
    #[serde(default)]
    pub snapshot: Option<PathBuf>,
    /// What was on its way to the program and not written yet, written first by the next build.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending: Vec<u8>,
    /// Persistent runner state (terminal_runner.rs), kept across a hand-over so the shell stays
    /// reusable and any run in flight keeps capturing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runner: Option<crate::runner::RunnerState>,
}

#[derive(Default)]
struct State {
    /// In the order they were opened.
    list: Vec<Entry>,
}

fn state() -> MutexGuard<'static, State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

type FrameHook = Box<dyn Fn(&Frame) + Send + Sync>;
type ChangedHook = Box<dyn Fn() + Send + Sync>;
static FRAMES: OnceLock<FrameHook> = OnceLock::new();
static CHANGED: OnceLock<ChangedHook> = OnceLock::new();
static LIVING: OnceLock<PathBuf> = OnceLock::new();

/// What the server does with a terminal's frames (to the windows), and when what the board lists
/// of the terminals changed (the board again); and the file that keeps which sessions live in
/// them (`living`).
pub fn init(frames: impl Fn(&Frame) + Send + Sync + 'static, changed: impl Fn() + Send + Sync + 'static, living: PathBuf) {
    let _ = FRAMES.set(Box::new(frames));
    let _ = CHANGED.set(Box::new(changed));
    let _ = LIVING.set(living);
}

fn changed() {
    if let Some(f) = CHANGED.get() {
        f();
    }
    note_living();
}

/// The sessions whose processes run in a terminal of Codealong's, kept in a file as they change,
/// so the next server knows which ended with this one (`living_before`). Written only when the
/// list changes.
#[derive(Serialize, Deserialize, Default, PartialEq, Clone, Debug)]
pub struct Living {
    pub sessions: Vec<String>,
}

fn note_living() {
    static LAST: Mutex<Option<Living>> = Mutex::new(None);
    let Some(path) = LIVING.get() else { return };
    let mut now = Living { sessions: state().list.iter().filter(|e| e.glance.hosts && e.glance.running && !e.glance.session.is_empty()).map(|e| e.glance.session.clone()).collect() };
    now.sessions.sort();
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if last.as_ref() == Some(&now) {
        return;
    }
    if store::save(path, &now).is_ok() {
        *last = Some(now);
    }
}

/// The sessions that lived in the last server's terminals, as it last wrote them: read once as a
/// server starts, before it takes over or opens any.
pub fn living_before(path: &Path) -> Vec<String> {
    store::read::<Living>(path, "the sessions in Codealong's terminals").ok().flatten().map(|l| l.sessions).unwrap_or_default()
}

/// Of the sessions that lived in the last server's terminals, those whose terminal didn't come
/// across to this one (`take_over`): they ended with that server.
pub fn ended_with_server(before: &[String]) -> Vec<String> {
    let now: Vec<String> = state().list.iter().filter(|e| e.glance.hosts).map(|e| e.glance.session.clone()).collect();
    before.iter().filter(|k| !now.contains(k)).cloned().collect()
}

/// Every terminal, by the key of the session it's for, in the order they were opened.
pub fn glances() -> BTreeMap<String, Vec<Glance>> {
    let mut by: BTreeMap<String, Vec<Glance>> = BTreeMap::new();
    for e in &state().list {
        by.entry(e.glance.session.clone()).or_default().push(e.glance.clone());
    }
    by
}

/// What a terminal's program waits on you to type, and since when (`Glance::asks`), by the
/// terminal's id.
pub fn asking(id: &str) -> Option<(String, i64)> {
    let st = state();
    let g = &st.list.iter().find(|e| e.glance.id == id)?.glance;
    Some((g.asks.clone()?, g.asks_since?))
}

/// One terminal's glance.
#[cfg(test)]
pub fn glance(id: &str) -> Option<Glance> {
    state().list.iter().find(|e| e.glance.id == id).map(|e| e.glance.clone())
}

/// What to open: a shell, or `command` run in the shell, in `folder`, for `session`.
#[derive(Default)]
pub struct Open {
    pub session: String,
    pub folder: PathBuf,
    pub command: Option<String>,
    /// What the board says it runs, where that isn't `command` itself (a run's wrapper runs the
    /// command you asked for).
    pub shown: Option<String>,
    /// Set in its environment, beside what a terminal app sets.
    pub env: Vec<(String, String)>,
    /// The size and colors it starts with: the last a window gave a terminal, without.
    pub size: Option<Size>,
    pub theme: Option<Theme>,
    /// It closes when its process ends, as a terminal app's tab does when its shell exits. One
    /// that doesn't stays, saying how its command ended, until it's closed.
    pub close_on_exit: bool,
    /// Typed into it as it starts, before its shell reads anything, as Ghostty's `initial input`
    /// is: the line that starts or resumes a session in it.
    pub input: Option<String>,
    /// A file its command makes as it ends, while the terminal's process goes on: a run's wrapper
    /// writes its exit status, then offers a shell, which is no question of the command's
    /// (`Asking`).
    pub done: Option<PathBuf>,
    /// Shell executable to start instead of `login_shell()`, e.g. `/bin/sh` when the user's login
    /// shell isn't POSIX-compatible (`fish`).
    pub shell: Option<PathBuf>,
    /// Persistent command runner state (terminal_runner.rs): when set, this terminal reuses one
    /// login shell across consecutive Run clicks for `session`.
    pub runner: Option<crate::runner::RunnerState>,
}

/// The size and colors a window last gave a terminal, for one opened without a window's.
fn last_given() -> MutexGuard<'static, (Size, Option<Theme>)> {
    static GIVEN: OnceLock<Mutex<(Size, Option<Theme>)>> = OnceLock::new();
    GIVEN.get_or_init(|| Mutex::new((DEFAULT_SIZE, None))).lock().unwrap_or_else(|e| e.into_inner())
}

fn first_word(command: &str) -> Option<String> {
    command.split_whitespace().next().map(|w| w.rsplit('/').next().unwrap_or(w).to_string())
}

/// Opens a terminal, its shell started in its folder.
pub fn open(o: Open) -> Result<Glance, String> {
    if !o.folder.is_dir() {
        return Err(format!("{} isn't there any more.", util::tilde(&o.folder)));
    }
    let shell = o.shell.map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(login_shell);
    let shell_name = Path::new(&shell).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "sh".into());
    // A login shell, as a terminal app starts one, which reads your profile and finds your PATH;
    // a command runs in an interactive one, so your aliases and functions are there too.
    let args: Vec<String> = match &o.command {
        Some(c) => vec!["-i".into(), "-c".into(), c.clone()],
        None => vec![],
    };
    let arg0 = format!("-{shell_name}");
    let mut env = environment();
    env.retain(|(k, _)| !o.env.iter().any(|(set, _)| set == k));
    env.extend(o.env.iter().cloned());
    let (size, theme) = {
        let given = last_given();
        (sane(o.size.unwrap_or(given.0)), o.theme.or_else(|| given.1.clone()))
    };
    // A system with no terminals of Codealong's to open (Windows, for now) says so in its words.
    let opened = pty::Pty::open(&pty::Spawn { program: Path::new(&shell), arg0: &arg0, args: &args, cwd: &o.folder, env: &env }, pty_size(size)).map_err(|e| if e.kind() == std::io::ErrorKind::Unsupported { e.to_string() } else { format!("Couldn't start {shell_name}: {e}") })?;
    let id = new_id();
    let shown = o.shown.or(o.command);
    let now = now_ms();
    let is_runner = o.runner.is_some();
    let busy = o.runner.as_ref().is_some_and(|r| r.active.is_some());
    let glance = Glance {
        id: id.clone(),
        session: o.session,
        title: String::new(),
        shell: shown.as_deref().and_then(first_word).unwrap_or(shell_name),
        command: shown,
        folder: o.folder.to_string_lossy().into_owned(),
        started_at: now,
        running: true,
        exit: None,
        program: None,
        bell_at: None,
        tty: opened.tty.clone(),
        hosts: false,
        asks: None,
        asks_since: None,
        runner: is_runner,
        busy,
        run_at: busy.then_some(now),
    };
    let pid = opened.pid();
    let pty::Pty { master, mut child, .. } = opened;
    let started = Started { glance, pid, master, size, theme, close_on_exit: o.close_on_exit, done: o.done, input: o.input.map(String::into_bytes).unwrap_or_default(), snapshot: None, runner: o.runner };
    spawn(started, move || child.wait().map(|s| pty::exit_code(&s)).unwrap_or(-1))
}

/// A terminal's side and process, and how its thread starts: a new screen, or the one another
/// server handed over (`snapshot`).
struct Started {
    glance: Glance,
    pid: u32,
    master: pty::Master,
    size: Size,
    theme: Option<Theme>,
    close_on_exit: bool,
    done: Option<PathBuf>,
    /// For the program as it starts: the line a start types, or what a hand-over hadn't written.
    input: Vec<u8>,
    snapshot: Option<Vec<u8>>,
    runner: Option<crate::runner::RunnerState>,
}

/// Starts a terminal's threads and lists it: its process waited on with `wait` (reaped however
/// the rest goes), its output read, its input written, and its screen run.
fn spawn(st: Started, wait: impl FnOnce() -> i32 + Send + 'static) -> Result<Glance, String> {
    let Started { glance, pid, master, size, theme, close_on_exit, done, input, snapshot, runner } = st;
    let id = glance.id.clone();
    let (tx, rx) = mpsc::channel();
    // Its reader and writer wait in poll, never in a read or a write (`read`, `write`).
    let fds = master.nonblocking().and_then(|()| master.try_clone()).and_then(|r| master.try_clone().map(|w| (r, w)));
    let (reader, writer) = match fds {
        Ok(fds) => fds,
        Err(e) => {
            pty::hang_up(pid, true);
            pty::reap(pid);
            return Err(format!("Couldn't start {}: {e}", glance.shell));
        }
    };
    {
        let tx = tx.clone();
        let waiting = std::thread::Builder::new().name(format!("terminal-wait-{id}")).spawn(move || {
            let _ = tx.send(Msg::Exited(wait()));
        });
        if let Err(e) = waiting {
            pty::hang_up(pid, true);
            pty::reap(pid);
            return Err(format!("Couldn't start {}: {e}", glance.shell));
        }
    }
    let stop = Arc::new(AtomicBool::new(false));
    #[cfg(test)]
    let reader_done = Arc::new(AtomicBool::new(false));
    let runner_control = runner.as_ref().map(|r| r.control.clone());
    let active_run = runner.as_ref().and_then(|r| r.active.as_ref().map(|a| a.id.clone()));
    // Listed before the rest starts, so one whose process ends at once finds itself to close.
    state().list.push(Entry {
        glance: glance.clone(),
        tx: tx.clone(),
        stop: stop.clone(),
        #[cfg(test)]
        reader_done: reader_done.clone(),
        runner_control,
        active_run,
    });
    let started = (|| -> std::io::Result<()> {
        {
            let (tx, stop) = (tx.clone(), stop.clone());
            std::thread::Builder::new().name(format!("terminal-read-{id}")).spawn(move || read(reader, tx, stop))?;
        }
        let (out_tx, out_rx) = mpsc::channel::<Vec<u8>>();
        if !input.is_empty() {
            // Waits in the terminal until the shell reads it.
            let _ = out_tx.send(input);
        }
        let (written_tx, written) = mpsc::channel::<Vec<u8>>();
        let stop_writing = Arc::new(AtomicBool::new(false));
        {
            let stop_writing = stop_writing.clone();
            std::thread::Builder::new().name(format!("terminal-write-{id}")).spawn(move || write(writer, out_rx, written_tx, stop_writing))?;
        }
        let (id, stop) = (id.clone(), stop.clone());
        std::thread::Builder::new().name(format!("terminal-{id}")).spawn(move || {
            let how = How {
                size,
                theme,
                close_on_exit,
                done,
                snapshot,
                written,
                stop_writing,
                runner,
                #[cfg(test)]
                reader_done,
            };
            if let Err(e) = run(&id, pid, master, how, rx, out_tx, stop.clone()) {
                eprintln!("Terminal {id} stopped: {e}");
                abandon(&id, pid, &stop);
            }
        })?;
        Ok(())
    })();
    if let Err(e) = started {
        abandon(&id, pid, &stop);
        return Err(format!("Couldn't start {}: {e}", glance.shell));
    }
    changed();
    Ok(glance)
}

/// Waits for a process this server took over to end (`take_over`): its child since before the
/// server became this build, so waited on by its pid. One reaped before then (it ended as the
/// server changed) is waited on until it's gone, its status unknown.
fn wait_pid(pid: u32) -> i32 {
    if let Some(code) = pty::wait_child(pid) {
        return code;
    }
    while procs::pid_alive(pid) {
        std::thread::sleep(Duration::from_millis(500));
    }
    -1
}

/// Hands every running terminal to the next build of the server, which this process is about to
/// become (serve.rs `hand_over`): each reader stops first, so all it read is in its terminal's
/// queue ahead of the question, then each terminal's thread answers with the terminal, its side
/// as a descriptor that outlives the change (`pty::Master::to_hand_over`), and its screen's
/// snapshot, written to a file in `dir`, and ends, leaving its process running. One that ended or
/// doesn't answer isn't handed over.
pub fn hand_over(dir: &Path) -> Vec<Handed> {
    hand_over_these(dir, |_| true)
}

/// `hand_over` for the terminals `pick` picks.
fn hand_over_these(dir: &Path, pick: impl Fn(&Glance) -> bool) -> Vec<Handed> {
    let running: Vec<(String, Sender<Msg>, Arc<AtomicBool>)> = state().list.iter().filter(|e| e.glance.running && pick(&e.glance)).map(|e| (e.glance.id.clone(), e.tx.clone(), e.stop.clone())).collect();
    if running.is_empty() {
        return Vec::new();
    }
    // Every reader stops, then every terminal is asked at once; each answers once its reader has
    // (`run`'s barrier). One that doesn't answer in time isn't handed over: the copy of its side it
    // may have made is closed on exec, so its program ends with the server, as one would without
    // a hand-over.
    for (_, _, stop) in &running {
        stop.store(true, Ordering::Relaxed);
    }
    let _ = std::fs::create_dir_all(dir);
    let asked: Vec<(String, Receiver<Option<(Handed, Option<Vec<u8>>)>>)> = running
        .into_iter()
        .filter_map(|(id, tx, _)| {
            let (reply, rx) = mpsc::channel();
            tx.send(Msg::HandOver(reply)).ok()?;
            Some((id, rx))
        })
        .collect();
    let until = Instant::now() + READER_WAIT + HAND_OVER_WAIT + Duration::from_secs(2);
    asked
        .into_iter()
        .filter_map(|(id, rx)| {
            let (mut handed, snapshot) = rx.recv_timeout(until.saturating_duration_since(Instant::now())).ok()??;
            if let Some(bytes) = snapshot {
                let path = dir.join(format!("{id}.snap"));
                if std::fs::write(&path, bytes).is_ok() {
                    handed.snapshot = Some(path);
                }
            }
            Some(handed)
        })
        .collect()
}

/// Whether any terminal's process is running, which a server replaced by a new build hands over.
pub fn any_running() -> bool {
    state().list.iter().any(|e| e.glance.running)
}

/// Takes back the terminals the server handed over as it became this build (`hand_over`): each
/// from the descriptor handed to this process, its screen from its snapshot (or drawn again by
/// its program, told its size changed, where the snapshot can't be read), its process waited on
/// by its pid. Each snapshot's file goes once it's read. How many it took.
pub fn take_over(handed: Vec<Handed>) -> usize {
    let mut taken = 0;
    for h in handed {
        if h.fd < 0 {
            continue;
        }
        // SAFETY: the descriptor was handed down by the server this process was before it became
        // this build, and nothing else in this process has it.
        let master = match unsafe { pty::Master::from_handed(h.fd) } {
            Ok(master) => master,
            Err(e) => {
                eprintln!("Couldn't take terminal {} over: {e}", h.glance.id);
                continue;
            }
        };
        let snapshot = h.snapshot.as_ref().and_then(|p| {
            let bytes = std::fs::read(p).ok();
            let _ = std::fs::remove_file(p);
            bytes
        });
        let pid = h.pid;
        let id = h.glance.id.clone();
        // What it asked is worked out again here (`Asking`): kept as it was handed, an answer typed
        // meanwhile would leave it asking.
        let glance = Glance { asks: None, asks_since: None, ..h.glance };
        let started = Started { glance, pid, master, size: sane(h.size), theme: h.theme, close_on_exit: h.close_on_exit, done: h.done, input: h.pending, snapshot, runner: h.runner };
        match spawn(started, move || wait_pid(pid)) {
            Ok(_) => taken += 1,
            Err(e) => eprintln!("Couldn't take terminal {id} over: {e}"),
        }
    }
    taken
}

/// Undoes a terminal that didn't get going: no longer listed, its reader stopped, and its process
/// killed, which the thread waiting on it reaps.
fn abandon(id: &str, pid: u32, closed: &AtomicBool) {
    closed.store(true, Ordering::Relaxed);
    pty::hang_up(pid, true);
    let listed = {
        let mut st = state();
        let before = st.list.len();
        st.list.retain(|e| e.glance.id != id);
        st.list.len() != before
    };
    if listed {
        changed();
    }
}

/// A size no terminal is too small or too large to take.
fn sane(s: Size) -> Size {
    Size { cols: s.cols.clamp(2, 1000), rows: s.rows.clamp(1, 500), cell_width: s.cell_width.clamp(1, 200), cell_height: s.cell_height.clamp(1, 400) }
}

fn new_id() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    format!("term-{}-{}", now_ms(), NEXT.fetch_add(1, Ordering::Relaxed))
}

/// The environment a terminal's shell starts with: the server's, which is what the Dock gives an
/// app (install.rs `server_environment`), less what's an agent session's, with what a terminal
/// app sets.
fn environment() -> Vec<(String, String)> {
    let mut env: Vec<(String, String)> = std::env::vars().filter(|(k, _)| !util::is_session_env(k)).filter(|(k, _)| !matches!(k.as_str(), "TERM" | "COLORTERM" | "TERM_PROGRAM" | "TERM_PROGRAM_VERSION")).collect();
    env.push(("TERM".into(), screen::TERM.into()));
    env.push(("COLORTERM".into(), "truecolor".into()));
    env.push(("TERM_PROGRAM".into(), "Codealong".into()));
    env.push(("TERM_PROGRAM_VERSION".into(), APP_VERSION.into()));
    // An app the Dock opens has no locale set, where a terminal app sets one: without it a shell
    // takes text as ASCII and garbles anything else typed or printed.
    if !env.iter().any(|(k, v)| matches!(k.as_str(), "LANG" | "LC_ALL" | "LC_CTYPE") && !v.is_empty()) {
        env.push(("LANG".into(), "en_US.UTF-8".into()));
    }
    env
}

fn send(id: &str, msg: Msg) -> Result<(), String> {
    let tx = state().list.iter().find(|e| e.glance.id == id).map(|e| e.tx.clone()).ok_or_else(|| "That terminal has closed.".to_string())?;
    tx.send(msg).map_err(|_| "That terminal has closed.".to_string())
}

/// A window shows the terminal (`on`), and is sent a whole frame; or no longer does.
pub fn watch(id: &str, window: &str, on: bool) -> Result<(), String> {
    send(id, Msg::Watch { window: window.to_string(), on })
}

/// Input from a window, in the order it came.
pub fn input(id: &str, inputs: Vec<Input>) -> Result<(), String> {
    send(id, Msg::Input(inputs))
}

/// Pastes text: false when it could run commands as it's pasted and `unsafe_ok` wasn't given.
pub fn paste(id: &str, text: String, unsafe_ok: bool) -> Result<bool, String> {
    let (reply, rx) = mpsc::channel();
    send(id, Msg::Paste { text, unsafe_ok, reply })?;
    rx.recv_timeout(Duration::from_secs(5)).map_err(|_| "The terminal didn't answer.".to_string())
}

/// Another terminal attaching to terminal `id` (`codealong terminal attach`, server.rs): its
/// screen as escape sequences to start from, then what the program prints, as it prints it, until
/// the terminal ends or `detach`. While one is attached the terminal has its `size`, which a
/// program redraws for; it goes back to the window's as the last lets go.
pub fn attach(id: &str, size: Option<Size>) -> Result<(u64, Vec<u8>, Receiver<Vec<u8>>), String> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let tap = NEXT.fetch_add(1, Ordering::Relaxed);
    let (out, output) = mpsc::channel();
    let (reply, rx) = mpsc::channel();
    send(id, Msg::Attach { tap, size: size.map(sane), out, reply })?;
    let screen = rx.recv_timeout(Duration::from_secs(5)).map_err(|_| "The terminal didn't answer.".to_string())?;
    Ok((tap, screen, output))
}

/// An attached terminal's new size.
pub fn attach_size(id: &str, size: Size) -> Result<(), String> {
    send(id, Msg::AttachSize(sane(size)))
}

/// An attached terminal lets go.
pub fn detach(id: &str, tap: u64) {
    let _ = send(id, Msg::Detach(tap));
}

/// The terminal `what` names, for `attach`: its id or a unique start of it, else a session's key,
/// whose own terminal (the one it runs in) or only one it is.
pub fn find(what: &str) -> Result<Glance, String> {
    let list = list();
    if let Some(g) = list.iter().find(|g| g.id == what) {
        return Ok(g.clone());
    }
    let by_id: Vec<&Glance> = list.iter().filter(|g| g.id.starts_with(what)).collect();
    if by_id.len() == 1 {
        return Ok(by_id[0].clone());
    }
    let of: Vec<&Glance> = list.iter().filter(|g| !g.session.is_empty() && g.session == what).collect();
    if let Some(home) = of.iter().find(|g| g.hosts) {
        return Ok((*home).clone());
    }
    match of.as_slice() {
        [one] => Ok((*one).clone()),
        [] if by_id.is_empty() => Err(format!("No terminal of Codealong's is {what}. `codealong terminal attach` lists them.")),
        _ => Err(format!("{what} names several of Codealong's terminals; give one's id (`codealong terminal attach` lists them).")),
    }
}

/// A window's size for a terminal, which one opened without a window's then starts at.
pub fn resize(id: &str, size: Size) -> Result<(), String> {
    let size = sane(size);
    last_given().0 = size;
    send(id, Msg::Resize(size))
}

/// Another device's size for a terminal it shows (a phone's), which, unlike a window's, a terminal
/// opened later doesn't start at: it would be a phone's size in the Mac's drawer.
pub fn size_for(id: &str, size: Size) -> Result<(), String> {
    send(id, Msg::Resize(sane(size)))
}

/// A window's colors for a terminal, which one opened without a window's then starts in.
pub fn theme(id: &str, theme: Theme) -> Result<(), String> {
    last_given().1 = Some(theme.clone());
    send(id, Msg::Theme(theme))
}

/// The selection's text.
pub fn copy(id: &str) -> Result<Option<String>, String> {
    let (reply, rx) = mpsc::channel();
    send(id, Msg::Copy(reply))?;
    rx.recv_timeout(Duration::from_secs(5)).map_err(|_| "The terminal didn't answer.".to_string())
}

/// Everything the terminal holds as text, scrollback included.
pub fn text(id: &str) -> Result<String, String> {
    let (reply, rx) = mpsc::channel();
    send(id, Msg::Text(reply))?;
    rx.recv_timeout(Duration::from_secs(5)).map_err(|_| "The terminal didn't answer.".to_string())
}

/// Writes bytes for the program as they are, as if typed.
pub fn write_to(id: &str, bytes: Vec<u8>) -> Result<(), String> {
    send(id, Msg::Write(bytes))
}

/// Single atomic hand-off between `dispatch_run` timeout and the runner thread's `Msg::Run`:
/// whichever wins `PENDING -> CLAIMED` vs `PENDING -> CANCELLED` owns the outcome.
const RUN_PENDING: u8 = 0;
const RUN_CLAIMED: u8 = 1;
const RUN_CANCELLED: u8 = 2;

/// Dispatches a new command to an idle persistent runner terminal for `session`
/// (terminal_runner.rs), returning `(terminal_id, terminal_started_at, current_folder)` if one
/// accepted it. Claims the runner atomically under `state()` so two simultaneous Run clicks never
/// share one; runs `before_wake(term_id, started_at, current_folder)` before writing to the FIFO
/// so the run's record is atomically written before the shell wakes; and uses a single atomic
/// `PENDING -> CLAIMED/CANCELLED` state so a timeout never falls back while the worker is already
/// claiming the run. Returns `None` when none is idle or its shell has died, so the caller opens a
/// fresh runner.
pub fn dispatch_run(session: &str, id: &str, dir: &Path, command: &str, before_wake: impl FnOnce(&str, i64, &str) -> Result<(), String> + Send + 'static) -> Option<(String, i64, String)> {
    dispatch_run_with(session, id, dir, command, |rx| rx.recv_timeout(Duration::from_secs(5)), Duration::from_secs(30), before_wake)
}

fn dispatch_run_with(
    session: &str,
    id: &str,
    dir: &Path,
    command: &str,
    wait_initial: impl FnOnce(&Receiver<Result<(String, i64, String), String>>) -> Result<Result<(String, i64, String), String>, RecvTimeoutError>,
    post_claim_timeout: Duration,
    before_wake: impl FnOnce(&str, i64, &str) -> Result<(), String> + Send + 'static,
) -> Option<(String, i64, String)> {
    let (term_id, tx) = {
        let mut st = state();
        let entry = st.list.iter_mut().rev().find(|e| e.glance.session == session && e.glance.runner && e.glance.running && !e.glance.busy && !e.glance.hosts)?;
        entry.glance.busy = true;
        (entry.glance.id.clone(), entry.tx.clone())
    };
    let claim = Arc::new(AtomicU8::new(RUN_PENDING));
    let (reply, rx) = mpsc::channel();
    let msg = Msg::Run { id: id.to_string(), dir: dir.to_path_buf(), command: command.to_string(), claim: claim.clone(), before_wake: Box::new(before_wake), reply };
    if tx.send(msg).is_err() {
        clear_unclaimed_busy(&term_id);
        return None;
    }
    match wait_initial(&rx) {
        Ok(Ok(res)) => Some(res),
        Ok(Err(_)) => None,
        Err(RecvTimeoutError::Disconnected) => {
            clear_unclaimed_busy(&term_id);
            None
        }
        Err(RecvTimeoutError::Timeout) => {
            if claim.compare_exchange(RUN_PENDING, RUN_CANCELLED, Ordering::SeqCst, Ordering::SeqCst).is_ok() {
                // Caller won cancellation before the worker started `Msg::Run`.
                return None;
            }
            // Worker already transitioned `PENDING -> CLAIMED` (e.g. inside `before_wake`): wait
            // for its result instead of falling back to a second runner for the same run id. Only
            // clear `busy` when the worker disconnected; on `Timeout`, the live worker still owns
            // `RUN_CLAIMED` and updates `busy` when it finishes or fails.
            match rx.recv_timeout(post_claim_timeout) {
                Ok(Ok(res)) => Some(res),
                Ok(Err(_)) | Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => {
                    clear_unclaimed_busy(&term_id);
                    None
                }
            }
        }
    }
}

/// Clears a pre-reserved `busy` flag only when no run is actually active in that terminal.
fn clear_unclaimed_busy(term_id: &str) {
    let differs = {
        let mut st = state();
        let Some(e) = st.list.iter_mut().find(|e| e.glance.id == term_id) else { return };
        if e.active_run.is_none() && e.glance.busy {
            e.glance.busy = false;
            true
        } else {
            false
        }
    };
    if differs {
        changed();
    }
}

/// Outcome of atomically attempting to close a persistent runner terminal for a specific `run_id`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunnerClose {
    NotRunner,
    Closed,
    Idle,
    BusyOther,
}

/// Atomically checks whether `term_id` is a persistent runner tab that belongs to `run_id` (either
/// actively executing `run_id` or already exited) and removes + closes it under a single `state()`
/// lock so another run cannot claim the tab in between.
pub fn close_runner_run(term_id: &str, run_id: &str) -> RunnerClose {
    let entry = {
        let mut st = state();
        let Some(at) = st.list.iter().position(|e| e.glance.id == term_id && e.glance.runner) else {
            return RunnerClose::NotRunner;
        };
        let e = &st.list[at];
        if e.glance.running {
            match e.active_run.as_deref() {
                Some(active) if active == run_id => {}
                Some(_) => return RunnerClose::BusyOther,
                None => return RunnerClose::Idle,
            }
        }
        st.list.remove(at)
    };
    let _ = entry.tx.send(Msg::Close);
    changed();
    RunnerClose::Closed
}

/// Control folders of live persistent runners, so `terminal::prune` leaves them alone.
pub fn runner_controls() -> Vec<PathBuf> {
    state().list.iter().filter_map(|e| e.runner_control.clone()).collect()
}

/// Whether there's a terminal at all: until there is, nothing needs looking up.
pub fn any() -> bool {
    !state().list.is_empty()
}

/// The terminal whose device is `tty`, which a process there has as its terminal.
pub fn on_tty(tty: &str) -> Option<Glance> {
    if tty.is_empty() {
        return None;
    }
    state().list.iter().find(|e| e.glance.tty == tty).map(|e| e.glance.clone())
}

/// Every terminal, in the order they were opened.
pub fn list() -> Vec<Glance> {
    state().list.iter().map(|e| e.glance.clone()).collect()
}

/// A session's own process runs in terminal `id` (found by its device, `engine/publish.rs`): the
/// terminal is the session's, where it lives, and goes where its terminals go.
pub fn adopt(id: &str, key: &str) {
    update(id, |g| {
        g.session = key.to_string();
        g.hosts = true;
    });
}

/// Closes a terminal: its process is hung up on, as closing a tab does, and killed if it hasn't
/// ended a few seconds later.
pub fn close(id: &str) -> Result<(), String> {
    let entry = {
        let mut st = state();
        let at = st.list.iter().position(|e| e.glance.id == id).ok_or_else(|| "That terminal has closed.".to_string())?;
        st.list.remove(at)
    };
    let _ = entry.tx.send(Msg::Close);
    changed();
    Ok(())
}

/// A session moved to another account goes on as a new session (start.rs `move_to`): its
/// terminals go on as the copy's.
pub fn follow(from: &str, to: &str) {
    let moved = {
        let mut st = state();
        let mut moved = false;
        for e in st.list.iter_mut().filter(|e| e.glance.session == from) {
            e.glance.session = to.to_string();
            moved = true;
        }
        moved
    };
    if moved {
        changed();
    }
}

/// Closes every terminal of a session.
pub fn close_session(key: &str) {
    let ids: Vec<String> = state().list.iter().filter(|e| e.glance.session == key).map(|e| e.glance.id.clone()).collect();
    for id in ids {
        let _ = close(&id);
    }
}

fn set_active_run(id: &str, active: Option<String>) {
    let mut st = state();
    if let Some(e) = st.list.iter_mut().find(|e| e.glance.id == id) {
        e.active_run = active;
    }
}

fn update(id: &str, f: impl FnOnce(&mut Glance)) {
    let differs = {
        let mut st = state();
        let Some(e) = st.list.iter_mut().find(|e| e.glance.id == id) else { return };
        let before = e.glance.clone();
        f(&mut e.glance);
        e.glance != before
    };
    if differs {
        changed();
    }
}

/// How often a reader looks at whether to stop.
const READ_POLL: Duration = Duration::from_millis(250);

/// How long a terminal being handed over waits for its reader to stop, which it does within
/// `READ_POLL` unless the Mac is very busy: what it read after would be lost.
const READER_WAIT: Duration = Duration::from_secs(10);

/// How long a terminal being handed over waits for its writer to write what's queued for the
/// program; then what's left goes across to be written by the next build.
const HAND_OVER_WAIT: Duration = Duration::from_secs(3);

/// How often a writer looks at whether to stop.
const WRITE_POLL: Duration = Duration::from_millis(100);

/// Reads what the process prints, until the terminal's other side closes or the terminal does.
fn read(mut master: pty::Master, tx: Sender<Msg>, closed: Arc<AtomicBool>) {
    let mut buf = vec![0u8; 64 * 1024];
    while !closed.load(Ordering::Relaxed) {
        if !master.readable(READ_POLL.as_millis() as i32) {
            continue;
        }
        // Looked at again between the wait and the read, so a hand-over asked meanwhile reads
        // nothing more here: the next build reads it.
        if closed.load(Ordering::Relaxed) {
            break;
        }
        match master.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                if tx.send(Msg::Output(buf[..n].to_vec())).is_err() {
                    return;
                }
            }
            Err(e) if matches!(e.kind(), std::io::ErrorKind::Interrupted | std::io::ErrorKind::WouldBlock) => continue,
            // EIO once the other side has closed, on Linux.
            Err(_) => break,
        }
    }
    let _ = tx.send(Msg::Hangup);
}

/// Writes what goes to the process, in order, until the terminal goes, waiting in poll for room
/// rather than in a write (the terminal's side doesn't block, `spawn`), so `stop` (a hand-over)
/// stops it even while the program isn't reading. What it hadn't written goes back through
/// `done` as it ends: nothing once it has written all there was.
fn write(mut master: pty::Master, rx: Receiver<Vec<u8>>, done: Sender<Vec<u8>>, stop: Arc<AtomicBool>) {
    let mut left: Vec<u8> = Vec::new();
    'all: loop {
        let bytes = match rx.recv_timeout(WRITE_POLL) {
            Ok(bytes) => bytes,
            Err(RecvTimeoutError::Timeout) if stop.load(Ordering::Relaxed) => break,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => break,
        };
        let mut at = 0;
        while at < bytes.len() {
            if stop.load(Ordering::Relaxed) {
                left.extend_from_slice(&bytes[at..]);
                break 'all;
            }
            if !master.writable(WRITE_POLL.as_millis() as i32) {
                continue;
            }
            match master.write(&bytes[at..]) {
                Ok(n) => at += n,
                Err(e) if matches!(e.kind(), std::io::ErrorKind::Interrupted | std::io::ErrorKind::WouldBlock) => {}
                // The terminal's gone: nothing more will be read.
                Err(_) => break 'all,
            }
        }
    }
    if stop.load(Ordering::Relaxed) {
        left.extend(rx.try_iter().flatten());
    }
    let _ = done.send(left);
}

/// How a terminal's screen starts (`run`).
struct How {
    size: Size,
    theme: Option<Theme>,
    close_on_exit: bool,
    done: Option<PathBuf>,
    /// The screen another server handed over, as its snapshot.
    snapshot: Option<Vec<u8>>,
    /// What the writer hadn't written as it ended: nothing once it has written all there was,
    /// what's left when it's stopped (`stop_writing`) for a hand-over.
    written: Receiver<Vec<u8>>,
    stop_writing: Arc<AtomicBool>,
    runner: Option<crate::runner::RunnerState>,
    #[cfg(test)]
    reader_done: Arc<AtomicBool>,
}

/// How long a runner whose shell exited waits for the PTY reader's last bytes before writing
/// `exit` and closing, in case a background child still holds the slave side open.
const EXIT_DRAIN_WAIT: Duration = Duration::from_millis(500);
/// Upper bound on bytes drained directly from `master` in `finalize_runner_exit` once the reader
/// thread has stopped, so a background child that keeps writing to the slave PTY can never stall
/// the terminal thread.
const MAX_EXIT_DRAIN_BYTES: usize = 1024 * 1024;

/// Drains unread bytes directly from `master` when a runner finalizes its exit. Only runs once
/// `read` has stopped (`reader_done`), so it never races a live reader or pulls bytes out of order
/// ahead of `Msg::Output`, and caps total drained bytes at `MAX_EXIT_DRAIN_BYTES` so an open
/// background writer can never stall `run()`.
fn drain_master(reader_done: bool, master: &mut impl Read, screen: &mut screen::Screen, runner: &mut crate::runner::Runner, dirty: &mut bool) {
    if !reader_done {
        return;
    }
    let mut buf = [0u8; 8192];
    let mut drained = 0usize;
    while drained < MAX_EXIT_DRAIN_BYTES {
        let want = buf.len().min(MAX_EXIT_DRAIN_BYTES - drained);
        match master.read(&mut buf[..want]) {
            Ok(0) => break,
            Ok(n) => {
                drained += n;
                let fed = runner.feed(&buf[..n]);
                if !fed.screen.is_empty() {
                    screen.feed(&fed.screen);
                    *dirty = true;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
}

/// A terminal's thread: its emulator, fed and asked, and its frames sent while a window shows it.
fn run(id: &str, pid: u32, mut master: pty::Master, how: How, rx: Receiver<Msg>, out: Sender<Vec<u8>>, closed: Arc<AtomicBool>) -> Result<(), String> {
    #[cfg(test)]
    let How { size, theme, close_on_exit, done, snapshot, written, stop_writing, runner, reader_done: reader_done_flag } = how;
    #[cfg(not(test))]
    let How { size, theme, close_on_exit, done, snapshot, written, stop_writing, runner } = how;
    let mut runner = runner.map(crate::runner::Runner::new);
    let mut pending_exit: Option<(i32, Instant)> = None;
    let answers = out.clone();
    let answer = move |b: &[u8]| {
        let _ = answers.send(b.to_vec());
    };
    let option_consumes_alt = os::current() == os::Os::MacOs;
    let handed = snapshot.is_some();
    let restored = snapshot.and_then(|bytes| match screen::Screen::restore(&bytes, size, option_consumes_alt, answer.clone()) {
        Ok(s) => Some(s),
        Err(e) => {
            eprintln!("Terminal {id}'s screen couldn't be restored ({e:?}): its program draws it again.");
            None
        }
    });
    let restored_ok = restored.is_some();
    // The screen holds the only way its answers reach the writer, so the writer ends once the
    // screen and `out` are gone (a hand-over waits for that).
    let mut screen = match restored {
        Some(s) => {
            drop(answer);
            s
        }
        None => screen::Screen::new(size, option_consumes_alt, answer).map_err(|e| format!("{e:?}"))?,
    };
    if handed && !restored_ok {
        master.redraw();
    }
    let mut theme_now = theme.clone();
    // The reader has stopped (`Msg::Hangup`), and a hand-over asked for (`Msg::HandOver`).
    let mut reader_done = false;
    let mut handing: Option<Sender<Option<(Handed, Option<Vec<u8>>)>>> = None;
    // Other terminals attached to this one (`attach`), and the size the windows last gave it,
    // which it goes back to once they've let go.
    let mut taps: Vec<(u64, Sender<Vec<u8>>, queries::Queries)> = Vec::new();
    let mut window_size: Option<Size> = None;
    if let Some(t) = &theme {
        screen.theme(t);
    }
    let mut watchers: HashMap<String, Instant> = HashMap::new();
    let mut full = true;
    let mut dirty = true;
    let mut last_frame = Instant::now() - FRAME_EVERY;
    let mut last_look = Instant::now();
    let mut last_echo = Instant::now();
    // The terminal `script` gives the command it runs here (`script_tty`), found at each look.
    let mut inner: Option<PathBuf> = None;
    let mut last_scroll = Instant::now();
    let mut running = true;
    let mut finalized = false;
    // When the program last printed or something was typed into it, and whether it waits on
    // an answer.
    let mut stirred = Instant::now();
    let mut asking = Asking::default();
    loop {
        let now = Instant::now();
        let watched = watchers.values().any(|until| *until > now);
        // A screen held still (a redraw under way) is looked at again a frame later, not at once.
        let wait = if watched && (dirty || full) {
            if screen.held(now) { FRAME_EVERY } else { FRAME_EVERY.saturating_sub(last_frame.elapsed()) }
        } else {
            LOOK_EVERY
        };
        // A selection dragged past the top or bottom scrolls the view on a timer of this loop's.
        let wait = if screen.autoscrolling() { wait.min(screen::AUTOSCROLL_EVERY.saturating_sub(last_scroll.elapsed())) } else { wait };
        let wait = if let Some((_, at)) = pending_exit { wait.min(EXIT_DRAIN_WAIT.saturating_sub(at.elapsed())) } else { wait };
        let first = match rx.recv_timeout(wait) {
            Ok(m) => Some(m),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => break,
        };
        // Everything that's waiting, then a frame: a burst of output is drawn once.
        let mut msgs: Vec<Msg> = first.into_iter().collect();
        while msgs.len() < 256 {
            match rx.try_recv() {
                Ok(m) => msgs.push(m),
                Err(_) => break,
            }
        }
        let finalize_runner_exit = |code: i32,
                                    reader_done: bool,
                                    finalized: &mut bool,
                                    dirty: &mut bool,
                                    master: &mut pty::Master,
                                    screen: &mut screen::Screen,
                                    runner: &mut Option<crate::runner::Runner>| {
            if *finalized {
                return;
            }
            *finalized = true;
            if let Some(r) = runner.as_mut() {
                drain_master(reader_done, master, screen, r, dirty);
                r.finish_on_exit(code);
                r.cleanup();
            }
            set_active_run(id, None);
            update(id, |g| {
                g.running = false;
                g.busy = false;
                g.exit = Some(code);
                g.program = None;
                g.asks = None;
                g.asks_since = None;
            });
            if close_on_exit {
                let _ = close(id);
            }
        };
        for msg in msgs {
            match msg {
                Msg::Output(bytes) => {
                    let shown = if let Some(r) = runner.as_mut() {
                        let fed = r.feed(&bytes);
                        for ended in fed.ended {
                            asking = Asking::default();
                            set_active_run(id, r.active_id().map(String::from));
                            update(id, |g| {
                                g.busy = r.is_busy();
                                if let Some(code) = ended.exit_code {
                                    g.exit = Some(code);
                                }
                                g.program = None;
                                g.asks = None;
                                g.asks_since = None;
                                if let Some(folder) = ended.after_cwd {
                                    g.folder = folder;
                                }
                            });
                        }
                        fed.screen
                    } else {
                        bytes
                    };
                    if !shown.is_empty() {
                        screen.feed(&shown);
                        stirred = Instant::now();
                        let attached = !taps.is_empty();
                        // Without what the program asks, which the emulator here answers: the other
                        // terminal would answer again (queries.rs).
                        taps.retain_mut(|(_, tap, asked)| {
                            let s = asked.strip(&shown);
                            s.is_empty() || tap.send(s).is_ok()
                        });
                        if attached && taps.is_empty() {
                            if let Some(w) = window_size {
                                resize_to(&mut screen, &master, w);
                            }
                        }
                        dirty = true;
                    }
                }
                Msg::Run { id: run_id, dir, command, claim, before_wake, reply } => {
                    let res = if claim.compare_exchange(RUN_PENDING, RUN_CLAIMED, Ordering::SeqCst, Ordering::SeqCst).is_err() {
                        let busy = runner.as_ref().is_some_and(|r| r.is_busy());
                        update(id, |g| g.busy = busy);
                        Err("cancelled".to_string())
                    } else {
                        match runner.as_mut() {
                            Some(r) if running && !r.is_busy() => {
                                let info = state().list.iter().find(|e| e.glance.id == id).map(|e| (e.glance.id.clone(), e.glance.started_at, e.glance.folder.clone()));
                                match info {
                                    Some((tid, started_at, folder)) => match before_wake(&tid, started_at, &folder) {
                                        Ok(()) => match r.dispatch(run_id.clone(), dir) {
                                            Ok(()) => {
                                                asking = Asking::default();
                                                stirred = Instant::now();
                                                let now = now_ms();
                                                set_active_run(id, Some(run_id));
                                                update(id, |g| {
                                                    g.busy = true;
                                                    g.exit = None;
                                                    g.asks = None;
                                                    g.asks_since = None;
                                                    g.program = None;
                                                    g.run_at = Some(now);
                                                    if let Some(w) = first_word(&command) {
                                                        g.shell = w;
                                                    }
                                                    g.command = Some(command.clone());
                                                });
                                                Ok((tid, started_at, folder))
                                            }
                                            Err(e) => {
                                                update(id, |g| g.busy = r.is_busy());
                                                Err(e.to_string())
                                            }
                                        },
                                        Err(e) => {
                                            update(id, |g| g.busy = r.is_busy());
                                            Err(e)
                                        }
                                    },
                                    None => Err("That terminal has closed.".to_string()),
                                }
                            }
                            other => {
                                let busy = other.is_some_and(|r| r.is_busy());
                                update(id, |g| g.busy = busy);
                                Err("That runner is not idle.".to_string())
                            }
                        }
                    };
                    let _ = reply.send(res);
                }
                Msg::Attach { tap, size, out: to, reply } => {
                    if let Some(s) = size {
                        resize_to(&mut screen, &master, s);
                    }
                    let _ = reply.send(screen.vt());
                    taps.push((tap, to, queries::Queries::default()));
                    dirty = true;
                }
                Msg::AttachSize(s) => {
                    if !taps.is_empty() {
                        resize_to(&mut screen, &master, s);
                        dirty = true;
                    }
                }
                Msg::Detach(tap) => {
                    taps.retain(|(t, _, _)| *t != tap);
                    if taps.is_empty() {
                        if let Some(w) = window_size {
                            resize_to(&mut screen, &master, w);
                            dirty = true;
                        }
                    }
                }
                Msg::Hangup => {
                    reader_done = true;
                    #[cfg(test)]
                    reader_done_flag.store(true, Ordering::SeqCst);
                    if let Some((code, _)) = pending_exit.take() {
                        finalize_runner_exit(code, reader_done, &mut finalized, &mut dirty, &mut master, &mut screen, &mut runner);
                    }
                }
                Msg::Exited(code) => {
                    running = false;
                    dirty = true;
                    // For a runner whose shell exited mid-run (e.g. `exit 3`), drain any buffered
                    // PTY output before writing `exit` and closing so `report_ended` reads all of it.
                    if runner.as_ref().is_some_and(|r| r.is_busy()) && !reader_done {
                        pending_exit = Some((code, Instant::now()));
                    } else {
                        finalize_runner_exit(code, reader_done, &mut finalized, &mut dirty, &mut master, &mut screen, &mut runner);
                    }
                }
                Msg::Input(inputs) => {
                    for i in &inputs {
                        screen.input(i);
                    }
                    let bytes = screen.take_out();
                    let runner_idle = runner.as_ref().is_some_and(|r| !r.is_busy());
                    if !bytes.is_empty() && running && !runner_idle {
                        let _ = out.send(bytes);
                        stirred = Instant::now();
                    }
                    dirty = true;
                }
                Msg::Paste { text, unsafe_ok, reply } => {
                    // Reply `true` when silently ignoring paste into an idle runner: `false` tells
                    // `TerminalController` to pop the unsafe-multiline-paste confirmation dialog.
                    let runner_idle = runner.as_ref().is_some_and(|r| !r.is_busy());
                    let pasted = if runner_idle {
                        true
                    } else {
                        let ok = running && screen.paste(&text, unsafe_ok);
                        if ok {
                            stirred = Instant::now();
                        }
                        ok
                    };
                    let _ = reply.send(pasted);
                    dirty = true;
                }
                Msg::Resize(s) => {
                    // While another terminal is attached, its size holds; the window's comes back
                    // as it lets go.
                    window_size = Some(s);
                    if taps.is_empty() && s != screen.size() {
                        resize_to(&mut screen, &master, s);
                        dirty = true;
                    }
                }
                Msg::Theme(t) => {
                    screen.theme(&t);
                    theme_now = Some(t);
                    full = true;
                }
                Msg::Watch { window, on } => {
                    if on {
                        watchers.insert(window, Instant::now() + WATCH_FOR);
                        full = true;
                    } else {
                        watchers.remove(&window);
                    }
                }
                Msg::Copy(reply) => {
                    let _ = reply.send(screen.selection_text());
                }
                Msg::Text(reply) => {
                    let _ = reply.send(screen.text());
                }
                // Answered once the rest of this batch is in, which may hold what the reader read
                // last (below).
                Msg::HandOver(reply) => handing = Some(reply),
                Msg::Write(bytes) => {
                    let runner_idle = runner.as_ref().is_some_and(|r| !r.is_busy());
                    if running && !runner_idle && !bytes.is_empty() {
                        screen.typed();
                        let _ = out.send(bytes);
                        stirred = Instant::now();
                        dirty = true;
                    }
                }
                Msg::Close => {
                    closed.store(true, Ordering::Relaxed);
                    if let Some(r) = runner.as_ref() {
                        r.cleanup();
                    }
                    if running {
                        pty::hang_up(pid, false);
                        std::thread::spawn(move || {
                            std::thread::sleep(HANG_UP_WAIT);
                            if procs::pid_alive(pid) {
                                pty::hang_up(pid, true);
                            }
                        });
                    }
                    return Ok(());
                }
            }
        }
        if let Some((code, at)) = pending_exit {
            if at.elapsed() >= EXIT_DRAIN_WAIT {
                pending_exit = None;
                finalize_runner_exit(code, reader_done, &mut finalized, &mut dirty, &mut master, &mut screen, &mut runner);
            }
        }
        if let Some(reply) = handing.take() {
            // An I/O barrier before the screen and the descriptor go across: everything the
            // reader read is fed first (it says it's stopped after its last output), then what's
            // queued for the program is written, the writer ending once nothing here can queue
            // more. Each is waited on a few seconds at most.
            let mut exit_code = pending_exit.take().map(|(c, _)| c);
            let until = Instant::now() + READER_WAIT;
            while !reader_done {
                match rx.recv_timeout(until.saturating_duration_since(Instant::now())) {
                    Ok(Msg::Output(bytes)) => {
                        let shown = if let Some(r) = runner.as_mut() {
                            let fed = r.feed(&bytes);
                            for ended in fed.ended {
                                set_active_run(id, r.active_id().map(String::from));
                                update(id, |g| {
                                    g.busy = r.is_busy();
                                    if let Some(code) = ended.exit_code {
                                        g.exit = Some(code);
                                    }
                                    g.program = None;
                                    g.asks = None;
                                    g.asks_since = None;
                                    if let Some(folder) = ended.after_cwd {
                                        g.folder = folder;
                                    }
                                });
                            }
                            fed.screen
                        } else {
                            bytes
                        };
                        if !shown.is_empty() {
                            screen.feed(&shown);
                        }
                    }
                    Ok(Msg::Hangup) => {
                        reader_done = true;
                        #[cfg(test)]
                        reader_done_flag.store(true, Ordering::SeqCst);
                    }
                    Ok(Msg::Exited(code)) => {
                        running = false;
                        exit_code = Some(code);
                    }
                    // What's typed meanwhile goes to the writer, which writes it or hands it
                    // across with the rest of what it hadn't written.
                    Ok(Msg::Write(bytes)) => {
                        let runner_idle = runner.as_ref().is_some_and(|r| !r.is_busy());
                        if !runner_idle {
                            let _ = out.send(bytes);
                        }
                    }
                    Ok(Msg::Input(inputs)) => {
                        for i in &inputs {
                            screen.input(i);
                        }
                        let runner_idle = runner.as_ref().is_some_and(|r| !r.is_busy());
                        if !runner_idle {
                            let _ = out.send(screen.take_out());
                        }
                    }
                    Ok(Msg::Paste { text, unsafe_ok, reply }) => {
                        let runner_idle = runner.as_ref().is_some_and(|r| !r.is_busy());
                        let _ = reply.send(if runner_idle { true } else { running && screen.paste(&text, unsafe_ok) });
                    }
                    Ok(Msg::Run { reply, .. }) => {
                        let _ = reply.send(Err("Server is handing over.".to_string()));
                    }
                    // The server is going: a window's size, colors or watch are the next build's.
                    Ok(_) => {}
                    Err(_) => break,
                }
            }
            if !reader_done {
                eprintln!("Terminal {id}'s reader didn't stop in time: what it reads from here on is lost to the next build.");
            }
            if !running && !finalized {
                finalize_runner_exit(exit_code.unwrap_or(-1), reader_done, &mut finalized, &mut dirty, &mut master, &mut screen, &mut runner);
            }
            // Derive `glance.busy` from the runner's actual active run so a pre-reserved `busy`
            // from a `Msg::Run` rejected or unread during hand-over never leaves an idle runner
            // permanently skipped after `take_over`.
            let actual_busy = runner.as_ref().is_some_and(|r| r.is_busy());
            let glance = state().list.iter().find(|e| e.glance.id == id).map(|e| Glance { busy: if e.glance.runner { actual_busy } else { e.glance.busy }, ..e.glance.clone() });
            let runner_state = runner.as_ref().map(|r| r.snapshot());
            let handed = glance.zip(if running { master.to_hand_over() } else { None }).map(|(glance, fd)| Handed { glance, fd, pid, size: screen.size(), theme: theme_now.clone(), close_on_exit, done: done.clone(), snapshot: None, pending: Vec::new(), runner: runner_state });
            let snapshot = screen.snapshot();
            drop(screen);
            drop(out);
            // What the program hasn't been sent yet goes across, for the next build to write.
            let pending = written.recv_timeout(HAND_OVER_WAIT).unwrap_or_else(|_| {
                stop_writing.store(true, Ordering::Relaxed);
                // It looks at `stop_writing` every `WRITE_POLL`. One that doesn't answer even so
                // is stuck: the terminal goes across without what it held, rather than not at all,
                // which would end its program.
                written.recv_timeout(Duration::from_secs(1)).unwrap_or_else(|_| {
                    eprintln!("Terminal {id}'s writer didn't hand back what it hadn't written: that's lost.");
                    Vec::new()
                })
            });
            let _ = reply.send(handed.map(|h| (Handed { pending, ..h }, snapshot)));
            // The next build has it now: this thread ends and leaves its process be.
            return Ok(());
        }
        let noted = screen.take_noted();
        if noted.title || noted.bell || noted.pwd {
            let (title, pwd) = (screen.title(), screen.pwd());
            update(id, |g| {
                if noted.title {
                    g.title = title;
                }
                if noted.bell {
                    g.bell_at = Some(now_ms());
                }
                if noted.pwd {
                    if let Some(folder) = folder_of(&pwd) {
                        g.folder = folder;
                    }
                }
            });
        }
        // A program asking that prints, or is typed into, is looked at again at once: it isn't
        // asking any more, and its session shouldn't need you a second longer.
        let answered = asking.asks.is_some() && stirred.elapsed() < QUIET_BEFORE_ASKING;
        if running && (last_look.elapsed() >= LOOK_EVERY || answered) {
            last_look = Instant::now();
            inner = if watchers.is_empty() { None } else { script_tty(pid) };
            let front = master.foreground().filter(|g| *g != pid);
            let program = front.and_then(|g| procs::parent_and_name(g).map(|(_, name)| name));
            // Only a command can ask, and only till it ends: a shell at its own prompt waits on
            // you too, as a run's wrapper does once its command has ended, and a session's own
            // process says what it waits on through its harness.
            let (hosts, command) = state().list.iter().find(|e| e.glance.id == id).map_or((true, false), |e| (e.glance.hosts, e.glance.command.is_some()));
            let quiet = stirred.elapsed() >= QUIET_BEFORE_ASKING;
            let may_ask = match &runner {
                Some(r) => !hosts && r.is_busy() && quiet,
                None => !hosts && (command || program.is_some()) && quiet && !done.as_ref().is_some_and(|d| d.exists()),
            };
            let changed = asking.look(may_ask.then(|| screen.before_cursor()), || procs::tree(pid));
            let (asks, since) = (asking.asks.clone(), now_ms() - stirred.elapsed().as_millis() as i64);
            update(id, |g| {
                g.program = program;
                if changed {
                    g.asks_since = asks.is_some().then_some(since);
                    g.asks = asks;
                }
            });
        }
        if screen.autoscrolling() && last_scroll.elapsed() >= screen::AUTOSCROLL_EVERY {
            last_scroll = Instant::now();
            screen.autoscroll();
            dirty = true;
        }
        let now = Instant::now();
        watchers.retain(|_, until| *until > now);
        // A password being read shows in the cursor (`Caret::password`): libghostty-vt leaves
        // telling that to whoever has the pty, as Ghostty's own terminal does from it.
        if !watchers.is_empty() && last_echo.elapsed() >= ECHO_EVERY {
            last_echo = now;
            if screen.set_echo_off(running && reads_password(&master, inner.as_deref())) {
                dirty = true;
            }
        }
        if !watchers.is_empty() && (dirty || full) && last_frame.elapsed() >= FRAME_EVERY && !screen.held(now) {
            if let Some(f) = screen.frame(id, full) {
                if let Some(hook) = FRAMES.get() {
                    hook(&f);
                }
            }
            full = false;
            dirty = false;
            last_frame = Instant::now();
        }
    }
    Ok(())
}

/// Whether a terminal reads a password: the command's own terminal under `script` when it has one
/// (`script_tty`), else its own.
fn reads_password(master: &pty::Master, inner: Option<&Path>) -> bool {
    match inner {
        Some(tty) => pty::tty_echo_off(tty),
        None => master.echo_off(),
    }
}

/// The terminal `script` gives the command it runs under the terminal of `pid`, as a command
/// Codealong runs for a session goes (the engine's `under_script`): `script` keeps this terminal
/// raw while it runs, so only that one says how the command reads.
fn script_tty(pid: u32) -> Option<PathBuf> {
    let tree = procs::tree(pid)?;
    let script = tree.pids.iter().copied().find(|&p| procs::parent_and_name(p).is_some_and(|(_, name)| name == "script"))?;
    let outer = procs::tty(script);
    tree.pids.iter().copied().filter(|&p| procs::parent_pid(p) == Some(script)).find_map(|p| procs::tty(p).filter(|t| Some(t) != outer.as_ref()))
}

/// Whether a terminal's program waits on an answer typed into it, worked out at each look
/// (`LOOK_EVERY`). Nothing a program may ask of the kernel without root says a process is
/// reading its terminal (macOS's `ps` shows no wait channel), so it's read from what shows: the
/// program has printed nothing for a while (`QUIET_BEFORE_ASKING`), the cursor sits after text
/// that reads as a question (`reads_as_asking`), and the processes under the terminal were at
/// rest between two looks (`procs::Tree::rested_since`), so a build whose progress line sits
/// still while it compiles isn't taken for one. Once asking, only what shows ends it: the
/// program printing, something typed, the question changing or a process starting or ending,
/// not a runtime's timer using a moment of CPU.
#[derive(Default)]
struct Asking {
    /// What was before the cursor at the last look, and the processes then, while it read as a
    /// question: the next look compares with it.
    last: Option<(String, procs::Tree)>,
    /// What it asks, once two looks agreed.
    asks: Option<String>,
}

impl Asking {
    /// The next look: `before` is what's before the cursor, None until the program has been
    /// quiet a while or for a terminal that can't ask; `tree` reads the processes under it.
    /// True when what it asks changed.
    fn look(&mut self, before: Option<String>, tree: impl FnOnce() -> Option<procs::Tree>) -> bool {
        let was = self.asks.take();
        let now = before.filter(|b| reads_as_asking(b)).and_then(|b| tree().map(|t| (b, t)));
        if let (Some((b, t)), Some((last_b, last_t))) = (&now, &self.last) {
            let same = b == last_b && t.pids == last_t.pids;
            if same && (was.is_some() || t.rested_since(last_t)) {
                self.asks = Some(b.clone());
            }
        }
        self.last = now;
        self.asks != was
    }
}

/// Whether what's before a quiet terminal's cursor reads as a question: any text, but a line
/// that says the program is busy (`Restoring the clone...`, `Downloading 45%`), which one waiting
/// on the network leaves the cursor after too, unless it names a key to press
/// (`Press any key to continue...`).
fn reads_as_asking(before: &str) -> bool {
    let t = before.trim();
    if t.is_empty() {
        return false;
    }
    let lower = t.to_lowercase();
    let keyed = lower.contains("y/n") || lower.contains("yes/no") || lower.split(|c: char| !c.is_alphanumeric()).any(|w| matches!(w, "press" | "hit" | "enter" | "return" | "type"));
    keyed || !(t.ends_with("...") || t.ends_with('…') || t.ends_with('%'))
}

/// A new size for the screen and the terminal, which signals the program in front.
fn resize_to(screen: &mut screen::Screen, master: &pty::Master, size: Size) {
    if size != screen.size() {
        screen.resize(size);
        master.resize(pty_size(size));
    }
}

/// The folder an OSC 7 report names (`file://host/path`), when it's a folder here.
fn folder_of(pwd: &str) -> Option<String> {
    let path = pwd.strip_prefix("file://").map_or(pwd, |rest| rest.find('/').map_or("", |i| &rest[i..]));
    let path = urlencoding::decode(path).ok()?.into_owned();
    Path::new(&path).is_dir().then_some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Waits for `done`, up to a minute: it's back as soon as it's so, and ten seconds wasn't
    /// long enough for a shell to start and say something on a Mac at a load in the high
    /// hundreds, where these tests failed with nothing wrong (2026-11-19).
    fn wait_for(mut done: impl FnMut() -> bool) -> bool {
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(60) {
            if done() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        false
    }

    /// A command run under `script`, as Codealong runs one for a session, reads its password on a
    /// terminal of its own while `script` keeps the outer one raw: that one says it's a password.
    #[test]
    fn a_password_read_under_script_is_told_by_the_commands_own_terminal() {
        let inside = "stty -echo; echo reading; read _";
        // Not exec'd: the wrapper runs `script` under its shell. Windows has no `script`.
        let line = match os::current() {
            os::Os::MacOs => format!("/usr/bin/script -q /dev/null /bin/sh -c '{inside}'; true"),
            os::Os::Linux => format!("script -q -c \"sh -c '{inside}'\" /dev/null; true"),
            os::Os::Windows => return,
        };
        let args = vec!["-c".to_string(), line];
        let env = vec![("PATH".to_string(), "/usr/bin:/bin".to_string()), ("TERM".to_string(), "xterm-256color".to_string())];
        let size = pty::Size { cols: 80, rows: 24, cell_width: 8, cell_height: 16 };
        let mut pty = pty::Pty::open(&pty::Spawn { program: Path::new("/bin/sh"), arg0: "sh", args: &args, cwd: Path::new("/"), env: &env }, size).unwrap();
        let mut reader = pty.master.try_clone().unwrap();
        let mut got = Vec::new();
        let mut buf = [0u8; 4096];
        assert!(wait_for(|| {
            if reader.readable(30) {
                if let Ok(n) = reader.read(&mut buf) {
                    got.extend_from_slice(&buf[..n]);
                }
            }
            String::from_utf8_lossy(&got).contains("reading")
        }));
        let pid = pty.pid();
        let mut inner = None;
        assert!(wait_for(|| {
            inner = script_tty(pid);
            inner.as_deref().is_some_and(pty::tty_echo_off)
        }), "the command's own terminal reads with echo off: {inner:?}");
        assert!(!pty.master.echo_off(), "while script keeps this one raw");
        assert!(reads_password(&pty.master, inner.as_deref()));
        pty.master.try_clone().unwrap().write_all(b"kestrel\n").unwrap();
        assert!(wait_for(|| !inner.as_deref().is_some_and(pty::tty_echo_off)), "and not once it's read");
        pty::hang_up(pid, true);
        let _ = pty.child.wait();
    }

    /// A command runs in a terminal of its own, which keeps what it printed and how it ended.
    #[test]
    #[cfg_attr(windows, ignore = "Codealong's own terminals aren't on Windows yet")]
    fn a_command_runs_in_its_own_terminal_and_its_end_is_listed() {
        let dir = std::env::temp_dir();
        let g = open(Open { session: "test:session:one".into(), folder: dir.clone(), command: Some("printf 'from the terminal\\n'; exit 3".into()), size: Some(DEFAULT_SIZE), ..Default::default() }).expect("a terminal");
        assert!(g.running);
        assert_eq!(g.command.as_deref(), Some("printf 'from the terminal\\n'; exit 3"));
        assert!(wait_for(|| glance(&g.id).is_some_and(|g| !g.running)), "it ends");
        assert_eq!(glance(&g.id).unwrap().exit, Some(3));
        assert!(wait_for(|| text(&g.id).is_ok_and(|t| t.contains("from the terminal"))), "{:?}", text(&g.id));
        assert!(glances().get("test:session:one").is_some_and(|l| l.iter().any(|t| t.id == g.id)));
        close(&g.id).unwrap();
        assert!(glance(&g.id).is_none());
        assert!(text(&g.id).is_err(), "closed");
    }

    /// Typing reaches the program, in the order it was typed.
    #[test]
    #[cfg_attr(windows, ignore = "Codealong's own terminals aren't on Windows yet")]
    fn what_a_window_types_reaches_the_program() {
        let dir = std::env::temp_dir();
        let g = open(Open { session: "test:session:two".into(), folder: dir, command: Some("read line; echo \"got $line\"; sleep 1".into()), size: Some(DEFAULT_SIZE), ..Default::default() }).unwrap();
        watch(&g.id, "main", true).unwrap();
        for (code, text) in [("KeyH", "h"), ("KeyI", "i")] {
            input(&g.id, vec![Input::Key { code: code.into(), text: Some(text.into()), unshifted: None, mods: Default::default(), action: Default::default() }]).unwrap();
        }
        input(&g.id, vec![Input::Key { code: "Enter".into(), text: None, unshifted: None, mods: Default::default(), action: Default::default() }]).unwrap();
        assert!(wait_for(|| text(&g.id).is_ok_and(|t| t.contains("got hi"))), "{:?}", text(&g.id));
        close(&g.id).unwrap();
    }

    /// A command that stops at a question is listed as asking it once it has sat there a moment,
    /// and stops asking as it's answered; one whose line sits still while it works at something
    /// never asks.
    #[test]
    #[cfg_attr(windows, ignore = "Codealong's own terminals aren't on Windows yet")]
    fn a_command_at_a_question_asks_it_until_its_answered() {
        let g = open(Open { session: "test:asks:one".into(), folder: std::env::temp_dir(), command: Some("printf 'Continue? [y/N] '; read answer; echo \"got $answer\"; sleep 5".into()), size: Some(DEFAULT_SIZE), ..Default::default() }).unwrap();
        assert!(wait_for(|| glance(&g.id).is_some_and(|g| g.asks.is_some())), "{:?}", glance(&g.id));
        let asked = glance(&g.id).unwrap();
        assert_eq!(asked.asks.as_deref(), Some("Continue? [y/N]"));
        assert!(asked.asks_since.is_some_and(|t| t <= now_ms() - QUIET_BEFORE_ASKING.as_millis() as i64), "since it last printed");
        write_to(&g.id, b"y\r".to_vec()).unwrap();
        assert!(wait_for(|| text(&g.id).is_ok_and(|t| t.contains("got y"))), "{:?}", text(&g.id));
        assert!(glance(&g.id).is_some_and(|g| g.asks.is_none() && g.asks_since.is_none()), "answered: {:?}", glance(&g.id));
        close(&g.id).unwrap();

        let busy = open(Open { session: "test:asks:two".into(), folder: std::env::temp_dir(), command: Some("printf 'Building [==>   ] 3/9: kestrel'; i=0; while [ $i -lt 3000000 ]; do i=$((i+1)); done".into()), size: Some(DEFAULT_SIZE), ..Default::default() }).unwrap();
        let since = Instant::now();
        while since.elapsed() < QUIET_BEFORE_ASKING + 3 * LOOK_EVERY && glance(&busy.id).is_some_and(|g| g.running) {
            assert_eq!(glance(&busy.id).and_then(|g| g.asks), None, "at work, not asking");
            std::thread::sleep(Duration::from_millis(100));
        }
        close(&busy.id).unwrap();
    }

    #[test]
    fn a_quiet_line_reads_as_a_question_unless_it_says_its_busy() {
        for asking in ["Continue? [y/N]", "operator:", "Password:", "Press any key to continue...", "Hit enter to go on…", "Overwrite (yes/no)?", "❯ northwind", ">"] {
            assert!(reads_as_asking(asking), "{asking}");
        }
        for not in ["", "   ", "Restoring the clone...", "Waiting for atlas…", "Downloading 45%", "Entering the kestrel folder..."] {
            assert!(!reads_as_asking(not), "{not:?}");
        }
    }

    /// Two looks that agree make a question: the same text with the same processes at rest. One
    /// look alone doesn't, nor work between the two; once asking, a moment of CPU doesn't end it,
    /// and the program printing (no text to read) or a process starting does.
    #[test]
    fn a_question_is_two_looks_at_rest_and_lasts_till_something_shows() {
        let tree = |pids: &[u32], cpu_ms: u64| {
            let pids = pids.to_vec();
            move || Some(procs::Tree { pids, cpu_ns: cpu_ms * 1_000_000 })
        };
        let q = || Some("Continue? [y/N]".to_string());
        let mut a = Asking::default();
        assert!(!a.look(q(), tree(&[1, 2], 0)), "one look");
        assert!(!a.look(q(), tree(&[1, 2], 500)), "at work between them");
        assert!(a.look(q(), tree(&[1, 2], 505)), "at rest");
        assert_eq!(a.asks.as_deref(), Some("Continue? [y/N]"));
        assert!(!a.look(q(), tree(&[1, 2], 600)), "a timer's moment of CPU doesn't end it");
        assert!(a.look(None, tree(&[1, 2], 600)), "printed, or typed into");
        assert_eq!(a.asks, None);
        assert!(!a.look(q(), tree(&[1, 2], 600)));
        assert!(a.look(q(), tree(&[1, 2], 600)));
        assert!(a.look(q(), tree(&[1, 2, 3], 600)), "a process started");
        assert!(!a.look(Some("Restoring...".into()), tree(&[1, 2], 600)) && a.asks.is_none(), "busy words");
        assert!(!a.look(q(), || None), "the process has gone");
        assert!(!a.look(q(), tree(&[1], 0)));
        assert!(!a.look(Some("Name?".into()), tree(&[1], 0)) && a.asks.is_none(), "another question starts again");
    }

    /// Closing a terminal hangs up on what runs in it.
    #[test]
    #[cfg_attr(windows, ignore = "Codealong's own terminals aren't on Windows yet")]
    fn closing_a_terminal_ends_its_process() {
        let g = open(Open { session: "test:session:three".into(), folder: std::env::temp_dir(), command: Some("sleep 599.125".into()), size: Some(DEFAULT_SIZE), ..Default::default() }).unwrap();
        assert!(wait_for(|| glance(&g.id).is_some_and(|g| g.program.is_some() || g.running)));
        let pid_of = |name: &str| procs::run("/usr/bin/pgrep", &["-f", name], None, Duration::from_secs(5)).ok().filter(|o| !o.trim().is_empty());
        // Ten minutes, far past the minute `wait_for` waits: with a sleep shorter than that, a
        // close that did nothing would pass once the sleep ended by itself.
        assert!(wait_for(|| pid_of("sleep 599.125").is_some()), "it runs");
        close(&g.id).unwrap();
        assert!(wait_for(|| pid_of("sleep 599.125").is_none()), "it ended");
    }

    /// A session moved to another account takes its terminals with it; one archived closes them.
    #[test]
    #[cfg_attr(windows, ignore = "Codealong's own terminals aren't on Windows yet")]
    fn a_sessions_terminals_follow_it_when_it_moves_and_close_with_it() {
        let g = open(Open { session: "test:moves:old".into(), folder: std::env::temp_dir(), size: Some(DEFAULT_SIZE), ..Default::default() }).unwrap();
        follow("test:moves:old", "test:moves:new");
        assert!(glances().get("test:moves:old").is_none());
        assert_eq!(glances().get("test:moves:new").map(|l| l.iter().map(|t| t.id.clone()).collect::<Vec<_>>()), Some(vec![g.id.clone()]));
        close_session("test:moves:new");
        assert!(glance(&g.id).is_none());
    }

    /// A terminal opened to start a session (launch/codealong.rs) is typed its line as it
    /// starts, is found by its device, takes bytes as if typed, and becomes the session's own once
    /// the session's process turns up in it.
    #[test]
    #[cfg_attr(windows, ignore = "Codealong's own terminals aren't on Windows yet")]
    fn a_terminal_for_a_start_is_typed_its_line_and_found_by_its_device() {
        let g = open(Open { folder: std::env::temp_dir(), command: Some("read line; echo \"got $line\"; read more; echo \"then $more\"; sleep 1".into()), input: Some("first\n".into()), size: Some(DEFAULT_SIZE), ..Default::default() }).unwrap();
        assert!(g.session.is_empty() && !g.hosts, "no session's yet");
        assert!(g.tty.starts_with("/dev/"), "{:?}", g.tty);
        assert!(wait_for(|| text(&g.id).is_ok_and(|t| t.contains("got first"))), "{:?}", text(&g.id));
        assert_eq!(on_tty(&g.tty).map(|t| t.id), Some(g.id.clone()));
        assert!(on_tty("").is_none());
        write_to(&g.id, b"second\r".to_vec()).unwrap();
        assert!(wait_for(|| text(&g.id).is_ok_and(|t| t.contains("then second"))), "{:?}", text(&g.id));
        adopt(&g.id, "test:adopt:one");
        let mine = glances().get("test:adopt:one").cloned().unwrap_or_default();
        assert!(mine.iter().any(|t| t.id == g.id && t.hosts), "{mine:?}");
        close(&g.id).unwrap();
    }

    /// A terminal handed over (as a server does that becomes a new build) is taken back with its
    /// screen and goes on taking input, its process never having noticed.
    #[test]
    #[cfg_attr(windows, ignore = "Codealong's own terminals aren't on Windows yet")]
    fn a_terminal_handed_over_is_taken_back_with_its_screen() {
        let g = open(Open { folder: std::env::temp_dir(), command: Some("read a; echo \"got:$a\"; read b; echo \"then:$b\"; sleep 30".into()), size: Some(DEFAULT_SIZE), ..Default::default() }).unwrap();
        write_to(&g.id, b"first\r".to_vec()).unwrap();
        assert!(wait_for(|| text(&g.id).is_ok_and(|t| t.contains("got:first"))), "{:?}", text(&g.id));
        let dir = std::env::temp_dir().join(format!("codealong-handover-test-{}", std::process::id()));
        let mut handed = hand_over_these(&dir, |t| t.id == g.id);
        assert_eq!(handed.len(), 1);
        assert!(handed[0].snapshot.as_ref().is_some_and(|p| p.exists()), "its screen is in a file");
        assert!(handed[0].fd >= 0);
        // As in the new build, where the old list is gone.
        state().list.retain(|e| e.glance.id != g.id);
        assert_eq!(take_over(std::mem::take(&mut handed)), 1);
        assert!(text(&g.id).is_ok_and(|t| t.contains("got:first")), "its screen came back: {:?}", text(&g.id));
        write_to(&g.id, b"second\r".to_vec()).unwrap();
        assert!(wait_for(|| text(&g.id).is_ok_and(|t| t.contains("then:second"))), "{:?}", text(&g.id));
        // Handed over again, as the next update does: at once, its writer done with nothing
        // queued, not after the writer's wait.
        let started = Instant::now();
        let again = hand_over_these(&dir, |t| t.id == g.id);
        assert_eq!(again.len(), 1);
        assert!(started.elapsed() < HAND_OVER_WAIT, "took {:?}", started.elapsed());
        state().list.retain(|e| e.glance.id != g.id);
        assert_eq!(take_over(again), 1);
        assert!(text(&g.id).is_ok_and(|t| t.contains("then:second")));
        close(&g.id).unwrap();
        assert!(wait_for(|| glance(&g.id).is_none()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A terminal handed over while its command asks something comes across asking nothing, and
    /// works it out again: an answer typed meanwhile would otherwise leave it asking. The file its
    /// command makes as it ends goes across with it.
    #[test]
    #[cfg_attr(windows, ignore = "Codealong's own terminals aren't on Windows yet")]
    fn a_terminal_handed_over_while_it_asks_works_it_out_again() {
        let done = std::env::temp_dir().join(format!("codealong-handover-done-{}", std::process::id()));
        let g = open(Open { folder: std::env::temp_dir(), command: Some("printf 'Name? '; read a; echo \"got:$a\"; sleep 30".into()), size: Some(DEFAULT_SIZE), done: Some(done.clone()), ..Default::default() }).unwrap();
        assert!(wait_for(|| asking(&g.id).is_some()), "{:?}", glance(&g.id));
        let dir = std::env::temp_dir().join(format!("codealong-handover-asks-{}", std::process::id()));
        let handed = hand_over_these(&dir, |t| t.id == g.id);
        assert_eq!(handed.len(), 1);
        assert_eq!(handed[0].done.as_deref(), Some(done.as_path()));
        state().list.retain(|e| e.glance.id != g.id);
        assert_eq!(take_over(handed), 1);
        assert_eq!(asking(&g.id), None, "taken back asking nothing");
        write_to(&g.id, b"kestrel\r".to_vec()).unwrap();
        assert!(wait_for(|| text(&g.id).is_ok_and(|t| t.contains("got:kestrel"))), "{:?}", text(&g.id));
        assert_eq!(asking(&g.id), None, "answered");
        close(&g.id).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What's on its way to a program that isn't reading goes across in a hand-over, for the next
    /// build to write, rather than being lost with the old build's writer.
    #[test]
    #[cfg_attr(windows, ignore = "Codealong's own terminals aren't on Windows yet")]
    fn what_a_program_hasnt_read_yet_goes_across() {
        // In raw mode, as a full-screen program has it: there the terminal holds a program's
        // unread input up to a limit and makes the writer wait past it, where a line-reading one
        // throws away what's past its line's limit.
        let g = open(Open { folder: std::env::temp_dir(), command: Some("stty raw -echo; sleep 30".into()), size: Some(DEFAULT_SIZE), ..Default::default() }).unwrap();
        // Once `stty` has made it raw: line mode off, as its device says.
        assert!(wait_for(|| os::tty::reads_keys(Path::new(&g.tty))), "raw mode on {}", g.tty);
        // More than the terminal holds for a program that doesn't read.
        write_to(&g.id, vec![b'x'; 64 * 1024]).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        let dir = std::env::temp_dir().join(format!("codealong-handover-pending-{}", std::process::id()));
        let handed = hand_over_these(&dir, |t| t.id == g.id);
        assert_eq!(handed.len(), 1);
        assert!(!handed[0].pending.is_empty() && handed[0].pending.iter().all(|b| *b == b'x'), "{} bytes went across", handed[0].pending.len());
        state().list.retain(|e| e.glance.id != g.id);
        assert_eq!(take_over(handed), 1);
        close(&g.id).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The sessions the last server's terminals held, as it wrote them, less those whose terminal
    /// came across, ended with it.
    #[test]
    #[cfg_attr(windows, ignore = "Codealong's own terminals aren't on Windows yet")]
    fn sessions_whose_terminal_didnt_come_across_ended_with_the_server() {
        let dir = std::env::temp_dir().join(format!("codealong-living-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let file = dir.join("terminals.json");
        store::save(&file, &Living { sessions: vec!["test:living:gone".into(), "test:living:kept".into()] }).unwrap();
        let before = living_before(&file);
        assert_eq!(before, ["test:living:gone", "test:living:kept"]);
        assert!(living_before(&dir.join("none.json")).is_empty());
        let g = open(Open { folder: std::env::temp_dir(), command: Some("sleep 5".into()), size: Some(DEFAULT_SIZE), ..Default::default() }).unwrap();
        adopt(&g.id, "test:living:kept");
        assert_eq!(ended_with_server(&before), ["test:living:gone"]);
        close(&g.id).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Another terminal attached to one of Codealong's gets its screen first, then what its program
    /// prints; the terminal has the attached one's size while it's attached, and the window's
    /// again once it lets go.
    #[test]
    #[cfg_attr(windows, ignore = "Codealong's own terminals aren't on Windows yet")]
    fn an_attached_terminal_gets_the_screen_then_the_output_at_its_size() {
        let g = open(Open { folder: std::env::temp_dir(), command: Some("echo before; while read l; do echo \"got:$l\"; stty size; done".into()), size: Some(DEFAULT_SIZE), ..Default::default() }).unwrap();
        resize(&g.id, Size { cols: 90, rows: 20, ..DEFAULT_SIZE }).unwrap();
        assert!(wait_for(|| text(&g.id).is_ok_and(|t| t.contains("before"))));
        let (tap, screen, output) = attach(&find(&g.id).unwrap().id, Some(Size { cols: 70, rows: 15, ..DEFAULT_SIZE })).unwrap();
        let screen = String::from_utf8_lossy(&screen).into_owned();
        assert!(screen.contains("before"), "its screen first: {screen:?}");
        write_to(&g.id, b"one\r".to_vec()).unwrap();
        let mut seen = String::new();
        assert!(wait_for(|| {
            while let Ok(bytes) = output.try_recv() {
                seen.push_str(&String::from_utf8_lossy(&bytes));
            }
            seen.contains("15 70")
        }), "then the output, at the attached size: {seen:?}");
        assert!(seen.contains("got:one"));
        detach(&g.id, tap);
        write_to(&g.id, b"two\r".to_vec()).unwrap();
        assert!(wait_for(|| text(&g.id).is_ok_and(|t| t.contains("20 90"))), "the window's size again: {:?}", text(&g.id));
        assert!(find("no-such-terminal").is_err());
        close(&g.id).unwrap();
    }

    #[test]
    #[cfg_attr(windows, ignore = "Codealong's own terminals aren't on Windows yet")]
    fn reads_the_folder_a_shell_reports() {
        let dir = dunce::canonicalize(std::env::temp_dir()).unwrap();
        let d = dir.to_string_lossy();
        assert_eq!(folder_of(&format!("file://somehost{d}")), Some(d.to_string()));
        assert_eq!(folder_of("file://somehost/no/such/folder/here"), None);
    }

    /// A persistent runner handed over while idle stays reusable with its shell state intact, and
    /// one handed over mid-run continues capturing output and writes `exit` when the command ends.
    #[test]
    #[cfg_attr(windows, ignore = "Codealong's own terminals aren't on Windows yet")]
    fn a_persistent_runner_survives_hand_over_idle_and_in_flight() {
        use crate::runner::{self as terminal_runner, ActiveRun, RunnerState};
        let scratch = crate::fixtures::scratch("terminal-runner-handover");
        let snap_dir = scratch.join("snaps");
        let session = "test:runner:handover";

        let make_run = |name: &str, cmd: &str| {
            let d = scratch.join(name);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("command"), format!("{cmd}\n")).unwrap();
            terminal_runner::write_header(&d, "Header").unwrap();
            d
        };

        // 1. Start a runner, complete Run 1 (setting `D=survived`), hand over while idle, take
        //    over, and dispatch Run 2 — it must reuse the handed-over shell and see `$D`.
        let r1 = make_run("run-h1", "D=survived; echo one-ok");
        let control = scratch.join("ctrl-1");
        let (fifo, script) = terminal_runner::setup(&control).unwrap();
        let token = terminal_runner::new_token();
        let g = open(Open {
            session: session.into(),
            folder: scratch.to_path_buf(),
            command: Some(terminal_runner::START_CMD.into()),
            shown: Some("run 1".into()),
            env: vec![
                (terminal_runner::ENV_FIFO.into(), fifo.to_string_lossy().into_owned()),
                (terminal_runner::ENV_TOKEN.into(), token.clone()),
                (terminal_runner::ENV_SCRIPT.into(), script.to_string_lossy().into_owned()),
                (terminal_runner::ENV_FIRST.into(), r1.to_string_lossy().into_owned()),
            ],
            close_on_exit: false,
            shell: Some(terminal_runner::runner_shell()),
            runner: Some(RunnerState {
                control: control.clone(),
                token,
                active: Some(ActiveRun { id: "run-h1".into(), dir: r1.clone(), capturing: false }),
                pending: Vec::new(),
            }),
            size: Some(DEFAULT_SIZE),
            ..Default::default()
        })
        .unwrap();
        assert!(wait_for(|| r1.join("exit").exists() && glance(&g.id).is_some_and(|t| !t.busy)));

        let handed = hand_over_these(&snap_dir, |t| t.id == g.id);
        assert_eq!(handed.len(), 1);
        assert!(handed[0].runner.as_ref().is_some_and(|r| r.active.is_none()));
        {
            state().list.retain(|e| e.glance.id != g.id);
        }
        assert_eq!(take_over(handed), 1);

        // Dispatch Run 2 (in-flight wait on a gate file), hand over mid-run, take over, release
        // gate, and confirm output + exit code still complete after take_over!
        let gate = scratch.join("gate");
        let r2 = make_run("run-h2", &format!("echo mid-start; while [ ! -f {} ]; do sleep 0.05; done; echo \"D=$D after-handover\"", util::sh_quote(&gate.to_string_lossy())));
        let dispatched = dispatch_run(session, "run-h2", &r2, "run 2", |_, _, _| Ok(()));
        assert_eq!(dispatched.as_ref().map(|(id, _, _)| id.as_str()), Some(g.id.as_str()));
        assert!(wait_for(|| std::fs::read_to_string(r2.join("output")).is_ok_and(|o| o.contains("mid-start"))));

        let handed2 = hand_over_these(&snap_dir, |t| t.id == g.id);
        assert_eq!(handed2.len(), 1);
        assert!(handed2[0].runner.as_ref().is_some_and(|r| r.active.as_ref().is_some_and(|a| a.id == "run-h2" && a.capturing)));
        {
            state().list.retain(|e| e.glance.id != g.id);
        }
        assert_eq!(take_over(handed2), 1);
        std::fs::write(&gate, "go").unwrap();
        assert!(wait_for(|| r2.join("exit").exists()));
        assert_eq!(std::fs::read_to_string(r2.join("exit")).unwrap().trim(), "0");
        assert!(std::fs::read_to_string(r2.join("output")).unwrap().contains("D=survived after-handover"));

        // 2. Handing over an idle runner whose `glance.busy` was pre-reserved must hand over
        //    `busy == false` (derived from `runner.is_busy()`), so it stays reusable after takeover.
        assert!(wait_for(|| glance(&g.id).is_some_and(|t| !t.busy)));
        update(&g.id, |t| t.busy = true);
        let handed_idle = hand_over_these(&snap_dir, |t| t.id == g.id);
        assert_eq!(handed_idle.len(), 1);
        assert!(!handed_idle[0].glance.busy, "handed-over idle runner derives busy from runner.is_busy()");
        {
            state().list.retain(|e| e.glance.id != g.id);
        }
        assert_eq!(take_over(handed_idle), 1);

        // 3a. Deterministic `PENDING -> CLAIMED`: worker enters `before_wake` before the caller's
        //     initial wait times out, so the caller waits for the claimed worker instead of
        //     falling back to a second runner.
        let r_slow = make_run("run-h-slow", "echo slow-before-wake-ok");
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let slow = dispatch_run_with(
            session,
            "run-h-slow",
            &r_slow,
            "slow",
            |_rx| {
                entered_rx.recv_timeout(Duration::from_secs(10)).expect("worker entered before_wake");
                let _ = release_tx.send(());
                Err(RecvTimeoutError::Timeout)
            },
            Duration::from_secs(30),
            move |_, _, _| {
                let _ = entered_tx.send(());
                release_rx.recv_timeout(Duration::from_secs(10)).expect("caller released before_wake");
                Ok(())
            },
        );
        assert_eq!(slow.as_ref().map(|(id, _, _)| id.as_str()), Some(g.id.as_str()), "caller waited for claimed worker");
        assert!(wait_for(|| r_slow.join("exit").exists() && glance(&g.id).is_some_and(|t| !t.busy)));
        assert!(std::fs::read_to_string(r_slow.join("output")).unwrap().contains("slow-before-wake-ok"));

        // 3b. Deterministic post-claim `Timeout`: if the secondary wait times out while the live
        //     worker still owns `RUN_CLAIMED` inside `before_wake`, `glance.busy` must stay `true`
        //     so another `dispatch_run` cannot claim the same runner concurrently.
        let r_hold = make_run("run-h-hold", "echo post-claim-timeout-ok");
        let (hold_entered_tx, hold_entered_rx) = mpsc::channel();
        let (hold_release_tx, hold_release_rx) = mpsc::channel();
        let timed_out = dispatch_run_with(
            session,
            "run-h-hold",
            &r_hold,
            "hold",
            |_rx| {
                hold_entered_rx.recv_timeout(Duration::from_secs(10)).expect("worker entered before_wake");
                Err(RecvTimeoutError::Timeout)
            },
            Duration::ZERO,
            move |_, _, _| {
                let _ = hold_entered_tx.send(());
                hold_release_rx.recv_timeout(Duration::from_secs(10)).expect("test released before_wake");
                Ok(())
            },
        );
        assert!(timed_out.is_none());
        assert!(glance(&g.id).is_some_and(|t| t.busy), "post-claim timeout must leave busy=true while worker owns RUN_CLAIMED");
        assert!(dispatch_run(session, "run-h-concurrent", &scratch, "noop", |_, _, _| Ok(())).is_none(), "second caller must not claim runner while first worker still owns RUN_CLAIMED");
        let _ = hold_release_tx.send(());
        assert!(wait_for(|| r_hold.join("exit").exists() && glance(&g.id).is_some_and(|t| !t.busy)));
        assert!(std::fs::read_to_string(r_hold.join("output")).unwrap().contains("post-claim-timeout-ok"));

        // 3c. Deterministic `PENDING -> CANCELLED`: a cancelled `Msg::Run` skips `before_wake`
        //     and restores `glance.busy = false`.
        update(&g.id, |t| t.busy = true);
        let g_tx = state().list.iter().find(|e| e.glance.id == g.id).unwrap().tx.clone();
        let (cancel_reply_tx, cancel_reply_rx) = mpsc::channel();
        g_tx.send(Msg::Run {
            id: "run-h-cancelled".into(),
            dir: scratch.to_path_buf(),
            command: "echo never".into(),
            claim: Arc::new(AtomicU8::new(RUN_CANCELLED)),
            before_wake: Box::new(|_, _, _| panic!("cancelled Msg::Run must not call before_wake")),
            reply: cancel_reply_tx,
        })
        .unwrap();
        assert!(cancel_reply_rx.recv_timeout(Duration::from_secs(5)).unwrap().is_err());
        assert!(glance(&g.id).is_some_and(|t| !t.busy), "cancelled Msg::Run must restore busy=false");

        // 4. Deterministic `finalize_runner_exit` PTY drain + double-finalize guard:
        //    stop `read` before releasing `gate3` so `read` is guaranteed never to read `bye-exit`
        //    (it re-checks `closed` before `master.read`), wait for `wrote3` to confirm `bye-exit`
        //    is buffered unread in `master` (while the shell waits on `gate3_end` so macOS doesn't
        //    block `exit` in `ttywait`), then deliver `Msg::Exited(7)` directly. Only
        //    `finalize_runner_exit` can drain `bye-exit` and write exact exit code `7`.
        let gate3 = scratch.join("gate3");
        let wrote3 = scratch.join("wrote3");
        let gate3_end = scratch.join("gate3_end");
        let r3 = make_run(
            "run-h3",
            &format!(
                "echo started-h3; while [ ! -f {} ]; do sleep 0.02; done; echo bye-exit; : > {}; while [ ! -f {} ]; do sleep 0.02; done",
                util::sh_quote(&gate3.to_string_lossy()),
                util::sh_quote(&wrote3.to_string_lossy()),
                util::sh_quote(&gate3_end.to_string_lossy()),
            ),
        );
        let control3 = scratch.join("ctrl-3");
        let (fifo3, script3) = terminal_runner::setup(&control3).unwrap();
        let token3 = terminal_runner::new_token();
        let g3 = open(Open {
            session: "test:runner:handover-exit".into(),
            folder: scratch.to_path_buf(),
            command: Some(terminal_runner::START_CMD.into()),
            shown: Some("exit 7".into()),
            env: vec![
                (terminal_runner::ENV_FIFO.into(), fifo3.to_string_lossy().into_owned()),
                (terminal_runner::ENV_TOKEN.into(), token3.clone()),
                (terminal_runner::ENV_SCRIPT.into(), script3.to_string_lossy().into_owned()),
                (terminal_runner::ENV_FIRST.into(), r3.to_string_lossy().into_owned()),
            ],
            close_on_exit: false,
            shell: Some(terminal_runner::runner_shell()),
            runner: Some(RunnerState {
                control: control3.clone(),
                token: token3,
                active: Some(ActiveRun { id: "run-h3".into(), dir: r3.clone(), capturing: false }),
                pending: Vec::new(),
            }),
            size: Some(DEFAULT_SIZE),
            ..Default::default()
        })
        .unwrap();
        assert!(wait_for(|| std::fs::read_to_string(r3.join("output")).is_ok_and(|o| o.contains("started-h3"))));
        let (g3_stop, g3_reader_done, g3_tx) = state()
            .list
            .iter()
            .find(|e| e.glance.id == g3.id)
            .map(|e| (e.stop.clone(), e.reader_done.clone(), e.tx.clone()))
            .unwrap();
        g3_stop.store(true, Ordering::SeqCst);
        std::fs::write(&gate3, "go").unwrap();
        assert!(wait_for(|| wrote3.exists() && g3_reader_done.load(Ordering::SeqCst)));
        g3_tx.send(Msg::Exited(7)).unwrap();
        assert!(wait_for(|| r3.join("exit").exists() && glance(&g3.id).is_some_and(|t| !t.running)));
        assert_eq!(std::fs::read_to_string(r3.join("exit")).unwrap().trim(), "7");
        assert_eq!(glance(&g3.id).and_then(|t| t.exit), Some(7));
        assert!(std::fs::read_to_string(r3.join("output")).unwrap().contains("bye-exit"), "finalize_runner_exit must drain unread PTY output before writing exit");
        assert!(wait_for(|| !control3.exists()));
        // A subsequent `Msg::HandOver` on the already-finalized runner must not finalize a second
        // time or clobber `glance.exit` from `Some(7)` to `Some(-1)`.
        let (ho_tx, ho_rx) = mpsc::channel();
        g3_tx.send(Msg::HandOver(ho_tx)).unwrap();
        assert!(ho_rx.recv_timeout(Duration::from_secs(5)).unwrap().is_none());
        assert_eq!(glance(&g3.id).and_then(|t| t.exit), Some(7), "Msg::HandOver must not clobber already-finalized exit code");
        let _ = std::fs::write(&gate3_end, "done");

        // 5. A shell exiting while a background child keeps writing to the slave PTY (`reader_done`
        //    stays `false` across `EXIT_DRAIN_WAIT`) must finalize cleanly without racing `read` or
        //    hanging in `finalize_runner_exit`.
        let r4 = make_run(
            "run-h4",
            "setopt NO_CHECK_JOBS 2>/dev/null || true; (trap '' HUP; i=0; while [ $i -lt 25 ]; do echo bg-spam; i=$((i+1)); sleep 0.05; done) & echo main-done; exit 9",
        );
        let control4 = scratch.join("ctrl-4");
        let (fifo4, script4) = terminal_runner::setup(&control4).unwrap();
        let token4 = terminal_runner::new_token();
        let g4 = open(Open {
            session: "test:runner:bg-writer".into(),
            folder: scratch.to_path_buf(),
            command: Some(terminal_runner::START_CMD.into()),
            shown: Some("exit 9".into()),
            env: vec![
                (terminal_runner::ENV_FIFO.into(), fifo4.to_string_lossy().into_owned()),
                (terminal_runner::ENV_TOKEN.into(), token4.clone()),
                (terminal_runner::ENV_SCRIPT.into(), script4.to_string_lossy().into_owned()),
                (terminal_runner::ENV_FIRST.into(), r4.to_string_lossy().into_owned()),
            ],
            close_on_exit: false,
            shell: Some(terminal_runner::runner_shell()),
            runner: Some(RunnerState {
                control: control4.clone(),
                token: token4,
                active: Some(ActiveRun { id: "run-h4".into(), dir: r4.clone(), capturing: false }),
                pending: Vec::new(),
            }),
            size: Some(DEFAULT_SIZE),
            ..Default::default()
        })
        .unwrap();
        assert!(wait_for(|| r4.join("exit").exists() && glance(&g4.id).is_some_and(|t| !t.running)));
        assert_eq!(std::fs::read_to_string(r4.join("exit")).unwrap().trim(), "9");
        assert_eq!(glance(&g4.id).and_then(|t| t.exit), Some(9));
        let _ = close(&g4.id);
        let _ = close(&g3.id);
        let _ = close(&g.id);
    }

    /// `drain_master` must never touch `master` while the reader thread is still running
    /// (`reader_done == false`), must cap drained bytes at `MAX_EXIT_DRAIN_BYTES` on an endless
    /// stream once the reader has stopped, must retry `Interrupted` and stop on `WouldBlock`, and
    /// must set `dirty = true` whenever drained bytes reach the screen.
    #[test]
    fn drain_master_respects_reader_done_byte_cap_and_dirty_flag() {
        use crate::runner::{ActiveRun, Runner, RunnerState};

        struct FailOnRead;
        impl Read for FailOnRead {
            fn read(&mut self, _buf: &mut [u8]) -> std::io::Result<usize> {
                panic!("drain_master must not read master while reader_done is false");
            }
        }

        struct InfiniteStream {
            total: usize,
            limit: usize,
        }
        impl Read for InfiniteStream {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                assert!(self.total < self.limit, "drain_master exceeded MAX_EXIT_DRAIN_BYTES ({})", self.limit);
                buf.fill(b'x');
                self.total += buf.len();
                Ok(buf.len())
            }
        }

        struct InterruptedThenChunk {
            step: u8,
        }
        impl Read for InterruptedThenChunk {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                self.step += 1;
                match self.step {
                    1 => Err(std::io::Error::from(std::io::ErrorKind::Interrupted)),
                    2 => {
                        let msg = b"drained-tail\r\n";
                        buf[..msg.len()].copy_from_slice(msg);
                        Ok(msg.len())
                    }
                    _ => Err(std::io::Error::from(std::io::ErrorKind::WouldBlock)),
                }
            }
        }

        let scratch = crate::fixtures::scratch("drain-master-invariants");
        let make_runner = |name: &str| {
            let dir = scratch.join(name);
            std::fs::create_dir_all(&dir).unwrap();
            let runner = Runner::new(RunnerState {
                control: scratch.join(format!("ctrl-{name}")),
                token: "tok".into(),
                active: Some(ActiveRun { id: name.into(), dir: dir.clone(), capturing: true }),
                pending: Vec::new(),
            });
            (dir, runner)
        };

        // 1. `reader_done == false`: zero reads from master, `dirty` unchanged.
        let (dir_live, mut runner_live) = make_runner("live");
        let mut screen_live = screen::Screen::new(DEFAULT_SIZE, false, |_| {}).unwrap();
        let mut dirty_live = false;
        drain_master(false, &mut FailOnRead, &mut screen_live, &mut runner_live, &mut dirty_live);
        assert!(!dirty_live);
        assert!(std::fs::read_to_string(dir_live.join("output")).unwrap_or_default().is_empty());

        // 2. `reader_done == true` on an endless stream: capped at `MAX_EXIT_DRAIN_BYTES` and sets `dirty`.
        let (dir_cap, mut runner_cap) = make_runner("cap");
        let mut screen_cap = screen::Screen::new(DEFAULT_SIZE, false, |_| {}).unwrap();
        let mut dirty_cap = false;
        let mut stream = InfiniteStream { total: 0, limit: MAX_EXIT_DRAIN_BYTES };
        drain_master(true, &mut stream, &mut screen_cap, &mut runner_cap, &mut dirty_cap);
        assert_eq!(stream.total, MAX_EXIT_DRAIN_BYTES);
        assert!(dirty_cap, "draining screen bytes must mark screen dirty");
        assert_eq!(std::fs::metadata(dir_cap.join("output")).unwrap().len() as usize, MAX_EXIT_DRAIN_BYTES);
        assert!(screen_cap.text().contains('x'));

        // 3. `reader_done == true` retries `Interrupted`, drains bytes, and stops on `WouldBlock`.
        let (dir_tail, mut runner_tail) = make_runner("tail");
        let mut screen_tail = screen::Screen::new(DEFAULT_SIZE, false, |_| {}).unwrap();
        let mut dirty_tail = false;
        drain_master(true, &mut InterruptedThenChunk { step: 0 }, &mut screen_tail, &mut runner_tail, &mut dirty_tail);
        assert!(dirty_tail);
        assert_eq!(std::fs::read_to_string(dir_tail.join("output")).unwrap(), "drained-tail\r\n");
        assert!(screen_tail.text().contains("drained-tail"));
    }

    #[test]
    fn scratch_folder_is_removed_when_dropped() {
        let path = {
            let dir = crate::fixtures::scratch("drop-check");
            let file = dir.join("marker");
            std::fs::write(&file, "x").unwrap();
            assert!(file.is_file());
            dir.to_path_buf()
        };
        assert!(!path.exists(), "scratch folder must be cleaned up on drop");
    }
}
