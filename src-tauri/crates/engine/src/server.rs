//! The server's socket (serve.rs), for the `codealong` command (cli.rs) and the app (view.rs):
//! JSON lines over a Unix socket next to the config (an AF_UNIX socket on Windows too, os/sock.rs), one request per line and one reply per line.
//! A request is what a window's command does, through the same engine handle, so the engine stays
//! the one writer of todos.json and a reply is the board the windows have. An app also holds a
//! connection open that the server writes events to (`Subscribe`, views.rs), and hands it the
//! windows' commands to answer (`Call`, calls.rs). The socket is mode 0600: it answers the user
//! running the server, and only them.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use crate::config::support_dir;
use crate::os::sock::{UnixListener, UnixStream};
use crate::calls::Ctx;
use crate::engine::Handle;
use crate::peers::{AskView, DeviceView, DevicesView, FoundView, MeView};
use crate::start::StartSpec;
use crate::todos::TodoOp;

pub fn path() -> PathBuf {
    path_in(&support_dir())
}

/// The socket of the server for the files in `dir`.
pub fn path_in(dir: &Path) -> PathBuf {
    dir.join("codealong.sock")
}

/// What the command can ask. `method` picks one; the rest are its arguments.
#[derive(Serialize, Deserialize, Debug)]
#[serde(tag = "method", rename_all = "kebab-case", rename_all_fields = "camelCase")]
pub enum Request {
    /// Is the app up, and which one.
    Status,
    /// Quits, telling the apps connected to it to quit too: for an app that wants a server of its
    /// own engine, `codealong server stop`, or an app from before there were servers, which runs
    /// its own engine (`take_over`). The reply is the pid that quits.
    Quit,
    /// Quits without telling the apps, which start a server again as they find it gone: the menu
    /// bar's Restart server (serve.rs `restart`). The reply is the pid that quits.
    Restart,
    /// Another terminal shows one of Codealong's (`codealong terminal attach`): the reply line
    /// names it, then the connection carries what the program prints as it is, and takes what's
    /// typed there, its size and its letting go, a JSON line each (`AttachIn`). `cols` and `rows`
    /// are its size, which the terminal takes while it's attached.
    TerminalAttach {
        terminal: String,
        #[serde(default)]
        cols: u16,
        #[serde(default)]
        rows: u16,
    },
    /// For an app of a newer build at the server's own path: the server becomes that build in
    /// place, handing its terminals to it (serve.rs `hand_over`), or, with none running, quits as
    /// `Quit` does. The reply says which (`handsOver`) and the pid, which stays the same.
    HandOver,
    /// Tells the apps connected to the server that opened before `since` to quit, and answers once
    /// they have: for an app that's opening, which takes their place (the last one opened wins,
    /// view.rs `take_over`); with none, every app.
    TakeViews {
        #[serde(default)]
        since: Option<i64>,
    },
    /// What a window asks the engine (calls.rs), by its command's name, with its arguments as the
    /// window sent them.
    Call {
        name: String,
        #[serde(default)]
        args: Value,
        /// The build of the app that asks, which a server of another build turns away unrun
        /// (`FOREIGN_CALL`): the app sends it again once it's connected to its own.
        #[serde(default)]
        engine: Option<String>,
        #[serde(default)]
        exe: Option<String>,
    },
    /// An app connecting as a view (views.rs): the connection is kept, and the server writes the
    /// board and everything else the windows hear to it, one event a line, for as long as it's open.
    Subscribe { view: crate::views::Info },
    /// A view's answer to what the server asked it (`views::ask`).
    ViewAnswer {
        id: u64,
        #[serde(default)]
        result: Value,
        #[serde(default)]
        error: Option<String>,
    },
    /// The board as the windows have it.
    Board,
    /// A change to a todo or the labels; the reply is the time of the board that shows it.
    TodoApply { op: TodoOp },
    /// Starts a session, and links it to its todos.
    Start { spec: StartSpec },
    /// Starts an agent's review of a PR now, as Review with… does (autoreview.rs `review_now`),
    /// on `account` (an account or a routing group), else the reviewer config.toml names. The
    /// reply is where its round stands (`autoreview::Begun`).
    PrReview {
        pr: String,
        #[serde(default)]
        account: Option<String>,
    },
    /// Lifecycle action on an experiment run (`codealong exp adopt|discard|cancel`).
    ExperimentOp { op: crate::experiments::Op },
    /// Sessions whose prompts and replies have every word (search.rs).
    Search { words: Vec<String> },
    /// The accounts in config.toml as `codealong accounts` lists them (usage.rs `describe`),
    /// from the server, which keeps what your shell said of their command lines ten minutes
    /// where each command would start a login shell to ask again (`Handle::accounts_as_kept`).
    Accounts,
    /// Which session runs the command that asks, and where its account's sign-in stands
    /// (`codealong account check`, cli/account.rs `AccountCheck`), against `group` when it names
    /// one. The command is found by the process at the socket's other end where the OS says (`pid`
    /// where it doesn't), else by `args` in a session's open calls, else `session_var`, as `whoami`
    /// finds it (cli/whoami.rs `session_running`). The server answers from the sign-ins it keeps,
    /// so a guard hook asking before every command rarely waits on a provider (signin.rs).
    AccountCheck {
        #[serde(default)]
        pid: u32,
        #[serde(default)]
        args: Vec<String>,
        #[serde(default)]
        session_var: Option<String>,
        #[serde(default)]
        group: Option<String>,
    },
    /// Your other devices (peers.rs) as Settings › Devices shows them, with how many worktrees and
    /// sessions each has in place of the worktrees themselves.
    Devices,
    /// Your other Macs' worktrees with their sessions, as the windows show them beside the board
    /// (shown.rs): each lane id and session key with `@<short>:` in front, and a Mac that's away
    /// as it was last seen. The command names their sessions by them (cli/lookup.rs
    /// `resolve_any_session`), and what it asks of one goes to its Mac (actions.rs `On::Key`).
    Elsewhere,
    /// Runs a request on a linked device, as this device's windows do, by its short id: what the
    /// command may ask for (`actions::command_may_ask`).
    DeviceAsk { device: String, request: String, params: Value },
    /// One of the app's requests about a session (actions.rs `REQUESTS`: `session-send`,
    /// `session-cancel`, `session-fork`…), for the session or worktree `key` with `params`
    /// (empty for a request about neither), asked as the
    /// command (`actions::From::Command`): what a window may ask, less what is its user's alone.
    /// `from` is the session that ran the command, when it found one, which a message says it's
    /// from (send.rs).
    Run {
        name: String,
        key: String,
        #[serde(default)]
        params: Value,
        #[serde(default)]
        from: Option<String>,
    },
    /// Brings the main window forward on a session, worktree, PR or todo (`Reveal` in api.ts), as
    /// the floating bar's Open in main window does. The reply is the app's bundle ID, or null when
    /// it runs outside a bundle: macOS may not let an app come forward when nobody clicked in it,
    /// so the command opens it by that ID too.
    Show { reveal: Value },
    /// What a board holds, moving a card on its Kanban, or arranging its canvas (boards.rs `Ask`):
    /// the main window works it out, and the reply is its answer.
    BoardAsk { board: String, project: String, ask: crate::boards::Ask },
    /// A permission request from Claude Code's `PermissionRequest` hook, its input as the hook
    /// got it, with the session's process and account folder: the connection is held until it's
    /// answered here or where the session runs, and the reply is the decision, or null for none
    /// (claude/asks.rs).
    PermissionAsk {
        hook: Value,
        #[serde(default)]
        pid: Option<u32>,
        #[serde(default)]
        home: Option<String>,
        /// When the hook first asked, and how long the call's record was then: a hook asking
        /// again after the app it asked quit goes by its first ask (claude/asks.rs).
        #[serde(default)]
        at: Option<i64>,
        #[serde(default)]
        from: Option<u64>,
    },
    /// A batch of a reply as Claude Code shows it, from the plugin's `MessageDisplay` hook, its
    /// input as the hook got it, with the session's account folder (claude/live.rs). The reply is
    /// empty: the hook doesn't wait.
    MessageShown { hook: Value, home: String },
    /// A command an agent asks to run in a terminal of yours: the connection is held until you
    /// answer it, and the reply says how (terminal.rs `reply`). A request whose command goes first
    /// goes from the windows.
    TerminalAsk { ask: crate::terminal::Ask },
    /// Interrupts a run of `codealong terminal run`, or with `close` closes its tab, here in the
    /// app: an agent's sandbox may not let its command look at your processes or signal them.
    TerminalStop {
        id: String,
        #[serde(default)]
        close: bool,
    },
    /// Where a run of `codealong terminal run` stands, or with no id every run kept (only those
    /// `session` asked for when it names one), as the app sees them: whether a run's processes are
    /// still there is a look at yours, which an agent's sandbox may not let its command take.
    TerminalRuns {
        #[serde(default)]
        id: Option<String>,
        #[serde(default)]
        session: Option<String>,
        /// The session whose command asks as it waits on the run `id` (`terminal run`, `terminal
        /// wait`), by key: it shows the run going (terminal.rs `note_waited`). None from a command
        /// that only asks, or one no session runs.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        waiting: Option<String>,
    },
}

impl Request {
    /// Invokes a server call (`calls.rs`) from the CLI without checking a GUI build hash.
    pub fn call(name: impl Into<String>, args: Value) -> Self {
        Self::Call { name: name.into(), args, engine: None, exe: None }
    }
}

/// How a reply starts when the app doesn't know the request: it's older than the command.
pub const UNKNOWN_REQUEST: &str = "That isn't a request the app knows";

/// What a server answers a call from an app of another build, which it didn't run.
pub const FOREIGN_CALL: &str = "That app is another build's than this server's.";

#[derive(Serialize, Deserialize, Debug)]
pub struct Reply {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl Reply {
    fn ok(v: impl Serialize) -> Reply {
        match serde_json::to_value(v) {
            Ok(result) => Reply { ok: true, result: Some(result), error: None },
            Err(e) => Reply::err(format!("Couldn't encode the reply: {e}")),
        }
    }
    fn err(e: impl Into<String>) -> Reply {
        Reply { ok: false, result: None, error: Some(e.into()) }
    }
}

/// What `status` says about the server.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub version: String,
    pub pid: u32,
    /// The board's time, and whether the first scan is still running.
    pub generated_at: i64,
    pub loading: bool,
    /// `server` (serve.rs `ROLE`); none from an app from before there were servers, which ran the
    /// engine itself.
    #[serde(default)]
    pub role: Option<String>,
    /// The engine it was built with (serve.rs `ENGINE`).
    #[serde(default)]
    pub engine: Option<String>,
    /// The git commit a development build was built from (`CODEALONG_COMMIT`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    /// The binary it runs, which an app keeps only when it's its own (serve.rs `ensure`).
    #[serde(default)]
    pub exe: Option<String>,
    /// It takes `HandOver`: one from before can only quit.
    #[serde(default)]
    pub hand_over: bool,
    /// It defers agent self-moves (`codealong session handoff me`) until the current turn ends
    /// and enforces `[sessions] agent_move` confirmation policy.
    #[serde(default)]
    pub deferred_handoff: bool,
    /// The apps connected to it, the latest last.
    #[serde(default)]
    pub views: Vec<crate::views::Info>,
}

/// The socket, bound for a server about to start: taken before it starts anything, so a server
/// that can't have it starts nothing and leaves (`serve` then serves it).
pub struct Bound {
    path: PathBuf,
    listener: (UnixListener, Option<(u64, u64)>),
}

/// Binds the socket, unless another server answers on it. A socket file left by a server that
/// didn't exit cleanly is taken over.
pub fn bind() -> Result<Bound, String> {
    let p = path();
    let _ = std::fs::create_dir_all(support_dir());
    if p.exists() {
        if UnixStream::connect(&p).is_ok() {
            return Err(format!("Another Codealong answers on {} already.", p.display()));
        }
        let _ = std::fs::remove_file(&p);
    }
    let listener = listen(&p).map_err(|e| format!("Couldn't open {}: {e}", p.display()))?;
    Ok(Bound { path: p, listener })
}

/// Number of persistent worker threads serving short-lived RPC requests over `codealong.sock`.
/// Long-lived streaming/holding requests (`Subscribe`, `PermissionAsk`, `TerminalAsk`,
/// `TerminalAttach`, `BoardAsk`) are promoted to dedicated threads so they never starve the pool.
const RPC_WORKERS: usize = 16;

/// Bounded number of RPC jobs waiting for a worker thread, and pending accepted sockets waiting
/// to enter the idle reader before backpressure slows `accept_on`.
const RPC_QUEUE: usize = 64;

/// Maximum number of idle/keep-alive connections watched concurrently before backpressure pauses
/// draining newly accepted sockets.
const MAX_IDLE_CONNS: usize = 128;

/// How long an idle connection is kept open waiting for its next request line.
const IDLE_READ_TIMEOUT: Duration = Duration::from_secs(60);

/// Maximum time a worker spends writing a single reply line before closing a stalled client.
const WRITE_TIMEOUT: Duration = Duration::from_secs(10);

/// Maximum size of a single JSON request line before closing the connection.
const MAX_REQUEST_BYTES: usize = 16 * 1024 * 1024;

/// Bounded worker pool for handling incoming socket RPC requests without spawning an unbounded
/// OS thread per burst or losing workers on panics.
struct RpcPool<T: Send + 'static> {
    tx: std::sync::mpsc::SyncSender<T>,
}

impl<T: Send + 'static> RpcPool<T> {
    fn new(workers: usize, queue: usize, name: &'static str, work: impl Fn(T) + Send + Sync + 'static) -> Result<Self, String> {
        let (tx, rx) = std::sync::mpsc::sync_channel::<T>(queue.max(1));
        let rx = std::sync::Arc::new(std::sync::Mutex::new(rx));
        let work = std::sync::Arc::new(work);
        for i in 0..workers.max(1) {
            let rx = std::sync::Arc::clone(&rx);
            let work = std::sync::Arc::clone(&work);
            std::thread::Builder::new()
                .name(format!("{name}-{i}"))
                .spawn(move || loop {
                    let item = match rx.lock() {
                        Ok(guard) => guard.recv(),
                        Err(poisoned) => poisoned.into_inner().recv(),
                    };
                    match item {
                        Ok(job) => {
                            if let Err(panic) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(job))) {
                                let _ = writeln!(std::io::stderr(), "Codealong {name}-{i} worker panicked: {}", crate::carryon::panic_words(panic.as_ref()));
                            }
                        }
                        Err(_) => return,
                    }
                })
                .map_err(|e| format!("Couldn't start {name}-{i} worker thread: {e}"))?;
        }
        Ok(Self { tx })
    }

    #[cfg(test)]
    fn dispatch(&self, job: T) -> Result<(), std::sync::mpsc::SendError<T>> {
        self.tx.send(job)
    }

    fn try_dispatch(&self, job: T) -> Result<(), std::sync::mpsc::TrySendError<T>> {
        self.tx.try_send(job)
    }
}

/// An accepted client socket buffered by the idle poller between requests so idle keep-alive
/// sockets never occupy RPC pool workers.
struct Conn {
    stream: UnixStream,
    buf: Vec<u8>,
    deadline: std::time::Instant,
    /// True when the socket was just accepted, returned from a worker (possibly with pipelined
    /// bytes already in `buf`), or reported readable by `os::sock::wait_readable`.
    needs_check: bool,
}

enum ReadStep {
    Line(String),
    Pending,
    Closed,
}

impl Conn {
    fn new(stream: UnixStream, now: std::time::Instant) -> Self {
        Self { stream, buf: Vec::new(), deadline: now + IDLE_READ_TIMEOUT, needs_check: true }
    }

    /// Extracts the next non-empty `\n`-terminated line already buffered in `self.buf`.
    fn take_line(&mut self) -> Result<Option<String>, ()> {
        loop {
            let Some(nl) = memchr::memchr(b'\n', &self.buf) else {
                return Ok(None);
            };
            let mut raw: Vec<u8> = self.buf.drain(..=nl).collect();
            if raw.last() == Some(&b'\n') {
                raw.pop();
            }
            if raw.last() == Some(&b'\r') {
                raw.pop();
            }
            let line = String::from_utf8(raw).map_err(|_| ())?;
            if !line.trim().is_empty() {
                return Ok(Some(line));
            }
        }
    }

    /// Non-blocking read step: drains available bytes into `self.buf` until one full non-empty
    /// request line is ready, the socket would block, or the connection closes/errors.
    fn read_step(&mut self) -> ReadStep {
        match self.take_line() {
            Ok(Some(line)) => return ReadStep::Line(line),
            Err(()) => return ReadStep::Closed,
            Ok(None) => {}
        }
        let mut tmp = [0u8; 4096];
        loop {
            match self.stream.read(&mut tmp) {
                Ok(0) => {
                    if self.buf.is_empty() {
                        return ReadStep::Closed;
                    }
                    let raw = std::mem::take(&mut self.buf);
                    return match String::from_utf8(raw) {
                        Ok(line) if !line.trim().is_empty() => ReadStep::Line(line),
                        _ => ReadStep::Closed,
                    };
                }
                Ok(n) => {
                    if self.buf.len() + n > MAX_REQUEST_BYTES {
                        eprintln!("Closing codealong socket connection: request exceeded {MAX_REQUEST_BYTES} bytes.");
                        return ReadStep::Closed;
                    }
                    self.buf.extend_from_slice(&tmp[..n]);
                    match self.take_line() {
                        Ok(Some(line)) => return ReadStep::Line(line),
                        Err(()) => return ReadStep::Closed,
                        Ok(None) => {}
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => return ReadStep::Pending,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => return ReadStep::Closed,
            }
        }
    }
}

/// Decrements `in_flight` and wakes the idle poller even if a worker unwinds on panic.
struct WorkerDone {
    in_flight: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    wake: std::sync::Arc<crate::os::sock::Waker>,
}

impl Drop for WorkerDone {
    fn drop(&mut self) {
        self.in_flight.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
        self.wake.wake();
    }
}

fn write_reply(out: &mut UnixStream, reply: &Reply) -> std::io::Result<()> {
    out.set_write_timeout(Some(WRITE_TIMEOUT))?;
    let mut text = serde_json::to_string(reply).unwrap_or_else(|_| r#"{"ok":false,"error":"Couldn't encode the reply."}"#.into());
    text.push('\n');
    out.write_all(text.as_bytes())?;
    out.flush()
}

/// Multiplexes idle and keep-alive client sockets on a single non-blocking thread, handing each
/// complete request line to `pool` without blocking workers on idle reads and applying
/// backpressure to `accept_rx` once the pool queue or idle table is full.
fn idle_loop(
    accept_rx: std::sync::mpsc::Receiver<UnixStream>,
    return_rx: std::sync::mpsc::Receiver<Conn>,
    pool: RpcPool<(Conn, String)>,
    in_flight: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    wake_rx: crate::os::sock::WakeRx,
    max_idle: usize,
) {
    use std::sync::atomic::Ordering;

    let max_idle = max_idle.max(1);
    let mut idle: Vec<Conn> = Vec::new();
    let mut pending: Option<(Conn, String)> = None;
    let mut accept_closed = false;

    loop {
        let now = std::time::Instant::now();

        // 1. Flush any single overflow job into the bounded pool before reading more lines.
        if let Some(job) = pending.take() {
            match pool.try_dispatch(job) {
                Ok(()) => {
                    in_flight.fetch_add(1, Ordering::AcqRel);
                }
                Err(std::sync::mpsc::TrySendError::Full(job)) => {
                    pending = Some(job);
                }
                Err(std::sync::mpsc::TrySendError::Disconnected(_)) => return,
            }
        }

        // 2. Always drain keep-alive sockets returning from workers so workers never stall.
        while let Ok(mut conn) = return_rx.try_recv() {
            if conn.stream.set_nonblocking(true).is_ok() {
                conn.deadline = now + IDLE_READ_TIMEOUT;
                conn.needs_check = true;
                idle.push(conn);
            }
        }

        // 3. Drop expired idle sockets.
        idle.retain(|c| now < c.deadline);

        // 4. Admit newly accepted sockets only while the pool isn't backed up and `idle` has room.
        while !accept_closed && pending.is_none() && idle.len() < max_idle {
            match accept_rx.try_recv() {
                Ok(stream) => {
                    if stream.set_nonblocking(true).is_ok() {
                        idle.push(Conn::new(stream, now));
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    accept_closed = true;
                    break;
                }
            }
        }

        let idle_was_full = idle.len() >= max_idle;

        // 5. Advance every idle socket marked `needs_check`, dispatching complete lines into `pool`.
        if pending.is_none() {
            let mut i = 0;
            while i < idle.len() && pending.is_none() {
                if !idle[i].needs_check {
                    i += 1;
                    continue;
                }
                match idle[i].read_step() {
                    ReadStep::Line(line) => {
                        let conn = idle.swap_remove(i);
                        if conn.stream.set_nonblocking(false).is_ok() {
                            match pool.try_dispatch((conn, line)) {
                                Ok(()) => {
                                    in_flight.fetch_add(1, Ordering::AcqRel);
                                }
                                Err(std::sync::mpsc::TrySendError::Full(job)) => {
                                    pending = Some(job);
                                }
                                Err(std::sync::mpsc::TrySendError::Disconnected(_)) => return,
                            }
                        }
                    }
                    ReadStep::Pending => {
                        idle[i].needs_check = false;
                        i += 1;
                    }
                    ReadStep::Closed => {
                        idle.swap_remove(i);
                    }
                }
            }
        }

        // If removing closed/dispatched sockets opened room while `accept_rx` may hold waiting
        // connections, re-run immediately before sleeping.
        if idle_was_full && idle.len() < max_idle && pending.is_none() && !accept_closed {
            continue;
        }

        if accept_closed && idle.is_empty() && pending.is_none() && in_flight.load(Ordering::Acquire) == 0 {
            if let Ok(mut conn) = return_rx.try_recv() {
                if conn.stream.set_nonblocking(true).is_ok() {
                    conn.deadline = now + IDLE_READ_TIMEOUT;
                    conn.needs_check = true;
                    idle.push(conn);
                }
                continue;
            }
            return;
        }

        let now = std::time::Instant::now();
        let timeout = idle
            .iter()
            .map(|c| c.deadline.saturating_duration_since(now))
            .min()
            .unwrap_or(Duration::from_secs(1))
            .min(Duration::from_secs(1));

        let ready_flags = if pending.is_none() && !idle.is_empty() {
            let refs: Vec<&UnixStream> = idle.iter().map(|c| &c.stream).collect();
            crate::os::sock::wait_readable(&wake_rx, &refs, timeout)
        } else {
            let _ = crate::os::sock::wait_readable(&wake_rx, &[], timeout);
            Vec::new()
        };
        for (conn, is_ready) in idle.iter_mut().zip(ready_flags) {
            if is_ready {
                conn.needs_check = true;
            }
        }
    }
}

/// Serves `listener` at `p` using a non-blocking idle connection poller feeding a bounded RPC
/// worker pool of `workers` threads and `queue` pending jobs.
fn serve_with_pool(
    p: PathBuf,
    listener: (UnixListener, Option<(u64, u64)>),
    workers: usize,
    queue: usize,
    max_idle: usize,
    answer: impl Fn(serde_json::Result<Request>, &mut UnixStream, &mut Vec<u8>) -> Option<Reply> + Send + Sync + 'static,
) -> Result<(), String> {
    let queue = queue.max(1);
    let (wake_tx, wake_rx) = crate::os::sock::waker().map_err(|e| format!("Couldn't create socket poller waker: {e}"))?;
    let worker_wake = std::sync::Arc::new(wake_tx.try_clone().map_err(|e| format!("Couldn't clone socket poller waker: {e}"))?);
    let in_flight = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (accept_tx, accept_rx) = std::sync::mpsc::sync_channel::<UnixStream>(queue);
    let (return_tx, return_rx) = std::sync::mpsc::channel::<Conn>();
    let answer = std::sync::Arc::new(answer);
    let worker_in_flight = std::sync::Arc::clone(&in_flight);
    let pool = RpcPool::new(workers, queue, "socket-rpc", move |(mut conn, line): (Conn, String)| {
        let _done = WorkerDone {
            in_flight: std::sync::Arc::clone(&worker_in_flight),
            wake: std::sync::Arc::clone(&worker_wake),
        };
        let Some(reply) = answer(serde_json::from_str(&line), &mut conn.stream, &mut conn.buf) else {
            return;
        };
        match write_reply(&mut conn.stream, &reply) {
            Ok(()) => {
                let _ = return_tx.send(conn);
            }
            Err(e) => {
                eprintln!("Couldn't answer a codealong command: {e}");
                if e.raw_os_error() == Some(libc::EMFILE) {
                    out_of_files();
                }
            }
        }
    })?;
    std::thread::Builder::new()
        .name("socket-idle".into())
        .spawn(move || idle_loop(accept_rx, return_rx, pool, in_flight, wake_rx, max_idle))
        .map_err(|e| format!("Couldn't start the socket's idle poller thread: {e}"))?;
    std::thread::Builder::new()
        .name("socket".into())
        .spawn(move || {
            accept_on(&p, listener, |stream| {
                if accept_tx.send(stream).is_ok() {
                    wake_tx.wake();
                }
            })
        })
        .map(drop)
        .map_err(|e| format!("Couldn't start the socket's thread: {e}"))
}

/// Serves the socket `bind` took for as long as the server runs.
pub fn serve(bound: Bound, ctx: Ctx) -> Result<(), String> {
    let Bound { path: p, listener } = bound;
    serve_with_pool(p, listener, RPC_WORKERS, RPC_QUEUE, MAX_IDLE_CONNS, move |req, out, buffered| {
        dispatch_request(&ctx, req, out, buffered)
    })
}

/// The socket at `p`, mode 0600, and which socket it is (`os::sock::id`), told as it's bound, before
/// anything can close it.
fn listen(p: &Path) -> std::io::Result<(UnixListener, Option<(u64, u64)>)> {
    let listener = UnixListener::bind(p)?;
    let _ = crate::os::files::set_mode(p, 0o600);
    let id = crate::os::sock::id(&listener);
    Ok((listener, id))
}

/// Hands `serve` each connection to the socket at `p`, for as long as the app runs.
///
/// A descriptor of the listener closed or replaced while this thread waits in accept leaves the
/// socket draining on macOS (`SS_DRAINING`, which lsof shows as `SS=UNKNOWN=0x4000`): the accept
/// fails with ECONNABORTED and the socket goes on taking connections, but each one it accepts
/// takes that state too, and any read or write on it that would wait fails with EBADF. So a
/// request not in yet failed at once, and a reply stopped where the socket's 8 KB buffer filled.
/// The running app's listener was found so on 2026-10-20, twice, still fd 6 and waited on (a
/// `dup2` onto it while accept waits does just that); what in the app does it isn't found yet.
/// A listener closed outright has its number freed, for the next socket or file to take.
///
/// Either way a new socket at the same path has none of it: it's bound beside the old one and
/// renamed over it, so a command never finds the path missing, and one that can't be bound
/// leaves the old. The old number is closed only while it's still the old socket's, since once
/// it was closed under it, it may be the new socket's or another part of the app's.
fn accept_on(p: &Path, (mut listener, mut id): (UnixListener, Option<(u64, u64)>), mut serve: impl FnMut(UnixStream)) {
    // A socket that can't be told is taken for one that isn't the listener's.
    let still = |l: &UnixListener, id: Option<(u64, u64)>| id.is_some() && crate::os::sock::id(l) == id;
    loop {
        // Asked before each accept, since a number closed meanwhile may be another listening
        // socket's by now, which accept would wait on and serve.
        let why = if !still(&listener, id) {
            "its descriptor isn't the socket's any more".to_string()
        } else {
            match listener.accept() {
                Ok((stream, _)) => {
                    serve(stream);
                    continue;
                }
                Err(e) if e.kind() == std::io::ErrorKind::ConnectionAborted => e.to_string(),
                // One that lasts (too many open files) would spin this thread.
                Err(e) => {
                    if e.raw_os_error() == Some(libc::EMFILE) {
                        out_of_files();
                    }
                    std::thread::sleep(Duration::from_millis(100));
                    continue;
                }
            }
        };
        eprintln!("The socket for codealong commands stopped answering ({why}); opening it again.");
        let fresh = p.with_extension("new");
        let _ = std::fs::remove_file(&fresh);
        match listen(&fresh).and_then(|l| std::fs::rename(&fresh, p).map(|_| l)) {
            Ok((l, new_id)) => {
                let old = std::mem::replace(&mut listener, l);
                if still(&old, id) {
                    drop(old);
                } else {
                    // Its number is someone else's now: forgotten, not closed.
                    std::mem::forget(old);
                }
                id = new_id;
            }
            Err(e) => {
                eprintln!("Couldn't open {} again: {e}", p.display());
                std::thread::sleep(Duration::from_secs(1));
            }
        }
    }
}

/// Clones `out` and spawns a dedicated thread `name` running `work` (isolated with
/// `catch_unwind`), logging open files if cloning hits `EMFILE`. On failure, `out` stays open so
/// callers that speak `Reply` can send a protocol error instead of an unexpected EOF.
fn handoff_with<S>(
    name: &'static str,
    out: &UnixStream,
    spawn: S,
    work: impl FnOnce(UnixStream) + Send + 'static,
) -> Result<(), String>
where
    S: FnOnce(&'static str, Box<dyn FnOnce() + Send + 'static>) -> std::io::Result<()>,
{
    let dedicated = out.try_clone().map_err(|e| {
        if e.raw_os_error() == Some(libc::EMFILE) {
            out_of_files();
        }
        format!("Couldn't clone connection for {name}: {e}")
    })?;
    let _ = dedicated.set_read_timeout(None);
    let _ = dedicated.set_write_timeout(None);
    spawn(
        name,
        Box::new(move || {
            if let Err(panic) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(dedicated))) {
                let _ = writeln!(std::io::stderr(), "Codealong {name} thread panicked: {}", crate::carryon::panic_words(panic.as_ref()));
            }
        }),
    )
    .map_err(|e| format!("Couldn't start {name} thread: {e}"))
}

fn spawn_dedicated(name: &'static str, work: Box<dyn FnOnce() + Send + 'static>) -> std::io::Result<()> {
    std::thread::Builder::new().name(name.into()).spawn(work).map(drop)
}

fn dispatch_request(ctx: &Ctx, req: serde_json::Result<Request>, out: &mut UnixStream, buffered: &mut Vec<u8>) -> Option<Reply> {
    dispatch_request_with(ctx, req, out, buffered, spawn_dedicated)
}

fn dispatch_request_with<S>(
    ctx: &Ctx,
    req: serde_json::Result<Request>,
    out: &mut UnixStream,
    buffered: &mut Vec<u8>,
    spawn: S,
) -> Option<Reply>
where
    S: FnOnce(&'static str, Box<dyn FnOnce() + Send + 'static>) -> std::io::Result<()>,
{
    match req {
        // Long-lived holding/streaming connections hand off to a dedicated thread so they
        // never tie up one of the bounded RPC worker pool threads.
        Ok(Request::PermissionAsk { hook, pid, home, at, from }) => {
            let engine = ctx.engine.clone();
            match handoff_with("socket-perm", out, spawn, move |mut dedicated| {
                hold_permission_ask(&engine, &hook, pid, home.as_deref(), at, from, &mut dedicated);
            }) {
                Ok(()) => None,
                Err(e) => {
                    eprintln!("Permission ask handoff failed: {e}");
                    Some(Reply::err(e))
                }
            }
        }
        Ok(Request::TerminalAsk { ask }) => {
            let engine = ctx.engine.clone();
            match handoff_with("socket-term-ask", out, spawn, move |mut dedicated| {
                hold_terminal_ask(&engine, ask, &mut dedicated);
            }) {
                Ok(()) => None,
                Err(e) => {
                    eprintln!("Terminal ask handoff failed: {e}");
                    Some(Reply::err(e))
                }
            }
        }
        Ok(Request::TerminalAttach { terminal, cols, rows }) => {
            let extra = std::mem::take(buffered);
            match handoff_with("socket-attach", out, spawn, move |mut dedicated| {
                attach_terminal(&terminal, cols, rows, extra, &mut dedicated);
            }) {
                Ok(()) => None,
                Err(e) => {
                    eprintln!("Terminal attach handoff failed: {e}");
                    Some(Reply::err(e))
                }
            }
        }
        Ok(Request::BoardAsk { board, project, ask }) => {
            match handoff_with("socket-board-ask", out, spawn, move |mut dedicated| {
                hold_board_ask(board, project, ask, &mut dedicated);
            }) {
                Ok(()) => None,
                Err(e) => {
                    eprintln!("Board ask handoff failed: {e}");
                    Some(Reply::err(e))
                }
            }
        }
        // By the process at the other end, which the asker can't make up, where the OS says.
        Ok(Request::AccountCheck { pid, args, session_var, group }) => {
            let pid = crate::os::sock::peer_pid(out).unwrap_or(pid);
            Some(answered(crate::cli::account_check_on(&ctx.engine, pid, &args, session_var.as_deref(), group.as_deref())))
        }
        Ok(Request::Subscribe { view }) => {
            let (engine, peers) = (ctx.engine.clone(), ctx.peers.clone());
            // The board as it is and your other devices' worktrees: what a view starts from.
            let initial = move || engine.board();
            let extra = move || crate::views::line("devices", &peers.view()).into_iter().collect();
            if let Err(e) = handoff_with("socket-sub", out, spawn, move |stream| {
                crate::views::serve_with_board(stream, view, initial, extra);
            }) {
                eprintln!("View subscribe handoff failed: {e}");
            }
            None
        }
        req => Some(handle_request(ctx, req)),
    }
}

/// Says once, in the server's log, what it held as it first ran out of open files, read from the
/// kernel, since what held them is gone by the time anyone looks: on 2026-11-03 servers ran out
/// within minutes, and the questions their hooks handed over went back to their terminals.
fn out_of_files() {
    use std::sync::atomic::{AtomicBool, Ordering};
    static SAID: AtomicBool = AtomicBool::new(false);
    if SAID.swap(true, Ordering::Relaxed) {
        return;
    }
    let pid = std::process::id();
    let Some(k) = crate::procs::open_kinds(pid) else {
        eprintln!("Out of open files, and what holds them didn't read.");
        return;
    };
    let mut held: std::collections::HashMap<PathBuf, usize> = std::collections::HashMap::new();
    for path in crate::procs::open_files(pid).unwrap_or_default() {
        *held.entry(path).or_default() += 1;
    }
    let mut most: Vec<(PathBuf, usize)> = held.into_iter().collect();
    most.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let most: Vec<String> = most.iter().take(5).map(|(p, n)| format!("{} ×{n}", crate::util::tilde(p))).collect();
    eprintln!("Out of open files: {} sockets, {} files, {} pipes, {} other; the files held most: {}.", k.sockets, k.files, k.pipes, k.other, most.join(", "));
}

/// The socket exchange, with the app's actions supplied by `connection`.
/// What an attached terminal sends, a JSON line each (`Request::TerminalAttach`).
#[derive(Serialize, Deserialize, Debug, PartialEq)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum AttachIn {
    /// Typed there, for the program.
    Text { text: String },
    /// Its new size.
    Size { cols: u16, rows: u16 },
    /// It lets go.
    Detach,
}

/// Shows one of Codealong's terminals in another (`Request::TerminalAttach`): the reply, then its
/// screen as escape sequences and what its program prints after, while what's typed there goes to
/// the program, until either lets go.
fn attach_terminal(what: &str, cols: u16, rows: u16, extra: Vec<u8>, out: &mut UnixStream) {
    let size = (cols > 0 && rows > 0).then(|| crate::terminals::Size { cols, rows, ..crate::terminals::DEFAULT_SIZE });
    let found = crate::terminals::find(what).and_then(|g| crate::terminals::attach(&g.id, size).map(|a| (g, a)));
    let (glance, (tap, screen, output)) = match found {
        Ok(found) => found,
        Err(e) => {
            let _ = write_reply(out, &Reply::err(e));
            return;
        }
    };
    let said = Reply::ok(serde_json::json!({ "id": glance.id, "title": glance.title, "shell": glance.shell, "session": glance.session }));
    if write_reply(out, &said).and_then(|()| out.set_write_timeout(None)).and_then(|()| out.write_all(&screen)).is_err() {
        crate::terminals::detach(&glance.id, tap);
        return;
    }
    // What the program prints, as it prints it, until the terminal ends or the other lets go.
    if let Ok(mut to) = out.try_clone() {
        std::thread::spawn(move || {
            for bytes in output {
                if to.write_all(&bytes).is_err() {
                    break;
                }
            }
            let _ = to.shutdown(std::net::Shutdown::Write);
        });
    }
    if let Ok(from) = out.try_clone() {
        let _ = from.set_read_timeout(None);
        let input = std::io::Cursor::new(extra).chain(from);
        for line in BufReader::new(input).lines() {
            let Ok(line) = line else { break };
            match serde_json::from_str::<AttachIn>(&line) {
                Ok(AttachIn::Text { text }) => {
                    if crate::terminals::write_to(&glance.id, text.into_bytes()).is_err() {
                        break;
                    }
                }
                Ok(AttachIn::Size { cols, rows }) => {
                    let _ = crate::terminals::attach_size(&glance.id, crate::terminals::Size { cols, rows, ..crate::terminals::DEFAULT_SIZE });
                }
                Ok(AttachIn::Detach) => break,
                Err(_) => {}
            }
        }
    }
    crate::terminals::detach(&glance.id, tap);
}

#[cfg(test)]
fn connection_on(stream: UnixStream, mut answer: impl FnMut(serde_json::Result<Request>, &mut UnixStream) -> Option<Reply>) -> std::io::Result<()> {
    stream.set_read_timeout(Some(IDLE_READ_TIMEOUT))?;
    let mut out = stream.try_clone()?;
    let reader = BufReader::new(stream);
    for line in reader.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let Some(reply) = answer(serde_json::from_str(&line), &mut out) else { break };
        write_reply(&mut out, &reply)?;
    }
    Ok(())
}

#[cfg(test)]
pub(crate) fn handle_request_for_tests(ctx: &Ctx, req: Request) -> Reply {
    handle_request(ctx, Ok(req))
}

fn handle_request(ctx: &Ctx, req: serde_json::Result<Request>) -> Reply {
    let (engine, peers) = (&ctx.engine, &ctx.peers);
    let req = match req {
        Ok(r) => r,
        Err(e) => return Reply::err(format!("{UNKNOWN_REQUEST}: {e}")),
    };
    match req {
        Request::Status => {
            let b = engine.board();
            Reply::ok(Status {
                version: crate::APP_VERSION.to_string(),
                pid: std::process::id(),
                generated_at: b.generated_at,
                loading: b.loading,
                role: Some(crate::serve::ROLE.into()),
                engine: Some(crate::serve::ENGINE.into()),
                commit: crate::build_info::built_commit().map(str::to_string),
                exe: crate::serve::this_binary().map(|p| p.to_string_lossy().into_owned()),
                hand_over: true,
                deferred_handoff: true,
                views: crate::views::list(),
            })
        }
        Request::Board => Reply::ok(engine.board()),
        Request::Quit => {
            // After the reply is on its way. The apps go first: one left without its server would
            // start another.
            std::thread::spawn(|| {
                std::thread::sleep(Duration::from_millis(200));
                eprintln!("Codealong's server quitting, as asked.");
                crate::views::quit_all(Duration::from_secs(5), None);
                // What the listenings were in the middle of hearing is written first.
                crate::listen::shut_down();
                std::process::exit(0);
            });
            Reply::ok(std::process::id())
        }
        Request::HandOver => {
            let hands = crate::terminals::any_running() || crate::acp::any_running();
            // After the reply is on its way, and the apps gone first, as for `Quit`.
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(200));
                crate::views::quit_all(Duration::from_secs(5), None);
                if hands {
                    eprintln!("Codealong's server becoming the build at its path, its terminals and agents handed over.");
                    let why = crate::serve::hand_over();
                    eprintln!("Codealong's server couldn't become the new build ({why}), so it quits, ending its terminals and agents.");
                    std::process::exit(1);
                }
                eprintln!("Codealong's server quitting for a new build, with no terminals or agents to hand over.");
                std::process::exit(0);
            });
            Reply::ok(serde_json::json!({ "pid": std::process::id(), "handsOver": hands }))
        }
        Request::Restart => {
            std::thread::spawn(|| {
                std::thread::sleep(Duration::from_millis(200));
                eprintln!("Codealong's server quitting to be started again, as asked.");
                std::process::exit(0);
            });
            Reply::ok(std::process::id())
        }
        Request::TakeViews { since } => {
            crate::views::quit_all(Duration::from_secs(8), since);
            Reply::ok(Value::Null)
        }
        Request::Call { engine: Some(engine), exe, .. } if !crate::serve::same_build(Some(&engine), exe.as_deref()) => Reply::err(FOREIGN_CALL),
        Request::Call { name, args, .. } => match crate::calls::call(ctx, &name, args) {
            Some(answer) => answered(answer),
            None => Reply::err(format!("{UNKNOWN_REQUEST}: no call {name}")),
        },
        Request::ViewAnswer { id, result, error } => {
            crate::views::answer(id, error.map_or(Ok(result), Err));
            Reply::ok(Value::Null)
        }
        // Held on their connection instead (`connection`).
        Request::Subscribe { .. } | Request::TerminalAttach { .. } => Reply::ok(Value::Null),
        Request::TodoApply { op } => match engine.todo_within(op, Duration::from_secs(90)) {
            Ok(at) => Reply::ok(at),
            Err(e) => Reply::err(e),
        },
        Request::Search { words } => match crate::calls::call(ctx, "search_text", serde_json::json!({ "words": words, "limit": crate::search::CLI_LIMIT })) {
            Some(answer) => answered(answer),
            None => Reply::err(format!("{UNKNOWN_REQUEST}: no call search_text")),
        },
        Request::Accounts => answered(engine.accounts_as_kept().map_err(crate::util::words)),
        // `connection` answers it by the socket's own process; this is for an asker with none.
        Request::AccountCheck { pid, args, session_var, group } => answered(crate::cli::account_check_on(engine, pid, &args, session_var.as_deref(), group.as_deref())),
        Request::Start { spec } => answered(crate::start::start_here(engine, &spec).map_err(crate::util::words)),
        Request::PrReview { pr, account } => answered(crate::autoreview::review_now(engine, &ctx.reviews, &pr, account.as_deref()).map(|()| crate::autoreview::begun(&ctx.reviews, &pr))),
        Request::ExperimentOp { op } => answered(crate::experiments::report::apply_op(Some(engine), op).map_err(crate::util::words)),
        Request::Devices => {
            let mut view = DevicesSummary::of(peers.view());
            view.me.load = engine.read(|b| b.load.clone());
            Reply::ok(view)
        }
        Request::Elsewhere => match crate::calls::call(ctx, "devices", serde_json::json!({})) {
            Some(Ok(mut v)) => Reply::ok(v.get_mut("lanes").map(Value::take).unwrap_or_else(|| serde_json::json!([]))),
            Some(Err(e)) => Reply::err(e),
            None => Reply::err(format!("{UNKNOWN_REQUEST}: no call devices")),
        },
        Request::DeviceAsk { device, request, params } => answered(crate::actions::command_may_ask(&request, &params).and_then(|_| peers.ask(&device, &request, params, Duration::from_secs(40)))),
        Request::Run { name, key, params, from } => {
            let was_archived = name == codealong_peer::api::SESSION_ARCHIVE && engine.find_session(&key).is_some_and(|(_, s)| s.archived);
            let ran = crate::actions::run_as(engine, peers, &crate::actions::From::Command(from.clone()), &name, crate::actions::On::Key(&key), params.clone());
            // A session an agent marked done or archived leaves your lists with no window of yours
            // having done it: the main window says which session did, with its Undo (Toasts.tsx).
            if let Ok(answer) = &ran {
                if name == codealong_peer::api::SESSION_DONE && answer.get("done").and_then(Value::as_bool) == Some(true) {
                    let message = answer.get("message").and_then(Value::as_str).unwrap_or_default();
                    let title = engine.find_session(&key).map(|(_, s)| s.title).unwrap_or_default();
                    crate::views::emit("agent-done", &serde_json::json!({ "key": key, "title": title, "message": message }));
                } else if name == crate::actions::AGENT_ARCHIVE {
                    if let Ok(out) = serde_json::from_value::<crate::agentdone::ArchiveOutcome>(answer.clone()) {
                        if out.archived && !out.changed.is_empty() {
                            let keys: Vec<&str> = out.changed.iter().map(|s| s.key.as_str()).collect();
                            let titles: Vec<String> = out.changed.iter().map(|s| s.title.clone()).collect();
                            let by = from.as_deref().and_then(|k| engine.read(|b| b.session(k).map(|(_, s)| s.title.clone())));
                            let first = &out.changed[0];
                            let message = crate::agentdone::archive_toast_message(by.as_deref(), true, &titles);
                            crate::views::emit("agent-done", &serde_json::json!({ "key": first.key, "keys": keys, "title": first.title, "message": message }));
                        }
                    }
                } else if name == codealong_peer::api::SESSION_ARCHIVE && !was_archived && params.get("archived").and_then(Value::as_bool) != Some(false) {
                    let title = engine.find_session(&key).map(|(_, s)| s.title).unwrap_or_default();
                    let by = from.as_deref().and_then(|k| engine.find_session(k).map(|(_, s)| s.title));
                    let message = crate::agentdone::archive_toast_message(by.as_deref(), true, std::slice::from_ref(&title));
                    crate::views::emit("agent-done", &serde_json::json!({ "key": key, "keys": [&key], "title": title, "message": message }));
                }
            }
            answered(ran)
        }
        // The app that's connected shows it, and says which it is; with none, the one the command
        // opens shows it as it connects.
        Request::Show { reveal } => match crate::views::show(reveal) {
            Some(bundle) => Reply::ok(bundle),
            None => Reply::ok(own_bundle()),
        },
        Request::MessageShown { hook, home } => {
            message_shown(&hook, &home);
            Reply::ok(Value::Null)
        }
        // Held on their connection instead (`dispatch_request`).
        Request::BoardAsk { .. } | Request::PermissionAsk { .. } | Request::TerminalAsk { .. } => Reply::ok(Value::Null),
        Request::TerminalRuns { id: Some(id), waiting, .. } => {
            let status = crate::terminal::status(&id);
            if let (Some(by), Ok(s)) = (&waiting, &status) {
                if crate::terminal::note_waited(s, by, crate::util::now_ms()) {
                    engine.hosted_changed();
                }
            }
            answered(status.map_err(crate::util::words))
        }
        Request::TerminalRuns { id: None, session, .. } => Reply::ok(crate::terminal::list(session.as_deref())),
        Request::TerminalStop { id, close } => answered(if close { crate::terminal::close(&id) } else { crate::terminal::stop(&id) }.map_err(crate::util::words)),
    }
}

/// Holds a `BoardAsk` connection on a dedicated thread while the main window works out the
/// answer and sends `Request::ViewAnswer` back through the RPC worker pool.
fn hold_board_ask(board: String, project: String, ask: crate::boards::Ask, out: &mut UnixStream) {
    let reply = answered(crate::views::ask(
        "board-ask",
        serde_json::json!({ "board": board, "project": project, "ask": ask }),
        crate::boards::WAIT + Duration::from_secs(5),
    ));
    let _ = write_reply(out, &reply);
}

/// Holds a hook's permission request until it's answered (claude/asks.rs). No answer comes from here
/// for a session whose process the hook didn't find, one Codealong runs itself (it asks through
/// its adapter), nor for an account config.toml doesn't list.
fn hold_permission_ask(engine: &Handle, hook: &Value, pid: Option<u32>, home: Option<&str>, at: Option<i64>, from: Option<u64>, out: &mut UnixStream) {
    use crate::claude::asks::{note_for, Side};
    let field = |k: &str| hook.get(k).and_then(Value::as_str).unwrap_or("?");
    let let_go = |out: &mut UnixStream, why: &str| {
        note_for(Side::Server, field("session_id"), field("tool_name"), &format!("let go at once: {why}"));
        crate::claude::asks::reply(out, None);
    };
    let cfg = match crate::config::current() {
        Ok(cfg) => cfg,
        Err(e) => return let_go(out, &format!("the settings don't read: {e:#}")),
    };
    let Some((asked, record)) = crate::claude::asks::parse(hook, at.unwrap_or_else(crate::util::now_ms)) else {
        return let_go(out, "not a request Codealong answers");
    };
    let Some(pid) = pid else { return let_go(out, "the hook didn't say its session's process") };
    let Some(account) = home.and_then(|h| crate::claude::asks::account_for(&cfg, std::path::Path::new(h))) else {
        return let_go(out, &format!("{} is no account config.toml lists", home.unwrap_or("its folder")));
    };
    // A side conversation's copy has nobody to ask: Claude Code refuses the call as soon as
    // the hook returns. A session Codealong runs asks through its adapter too, and only that
    // request can be answered: one held here as well showed as waiting where nothing answered it.
    if crate::side::runs(pid) || crate::acp::runs(pid) {
        return let_go(out, "a session Codealong runs itself asks through its own way in");
    }
    let mut watch = crate::claude::asks::Watch::new(account.home_path(), pid, record);
    watch.from = from.unwrap_or(watch.from);
    crate::claude::asks::hold(out, asked, watch, &|| engine.hosted_changed());
}

/// Takes a batch of a reply from the plugin's `MessageDisplay` hook for a session of an account
/// config.toml lists, and tells this Mac's windows what it's writing when that changed
/// (claude/live.rs); a linked device asks for it as it reads the session.
fn message_shown(hook: &Value, home: &str) {
    let Ok(cfg) = crate::config::current() else { return };
    let Some(account) = crate::claude::asks::account_for(&cfg, std::path::Path::new(home)) else { return };
    let Some(id) = hook.get("session_id").and_then(Value::as_str) else { return };
    let harness = crate::model::Harness::from_config(&account.harness);
    let key = crate::model::Session::key_for(harness, &account.name, id);
    crate::claude::live::take(&key, hook, crate::util::now_ms(), &|text| {
        crate::views::emit("hosted-stream", &crate::acp::Stream { key: key.clone(), text, tool: None });
    });
}

/// The bundle id of the app this server's binary is in, for the command to open it by when no app
/// is connected; none for a binary outside a bundle (cargo run).
fn own_bundle() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    let contents = exe.parent()?.parent()?;
    let info: plist::Value = plist::from_file(contents.join("Info.plist")).ok()?;
    info.as_dictionary()?.get("CFBundleIdentifier")?.as_string().map(String::from)
}

/// How long a request to run in your terminal waits for the server's first scan before it's asked.
const FIRST_SCAN_WAIT: Duration = Duration::from_secs(120);

/// Holds a command's request to run in your terminal until you answer it (terminal.rs). One that
/// can't be asked for is refused at once: a command that wouldn't show as it is, one from a session
/// the board doesn't have here, one for a folder that isn't there.
fn hold_terminal_ask(engine: &Handle, ask: crate::terminal::Ask, out: &mut UnixStream) {
    // A server answers before its first scan has listed the sessions: one a relaunch just started
    // is asked again by the commands whose requests went with the last (cli/terminal.rs
    // `ask_to_run`), and would refuse each for a session it doesn't list yet.
    let until = std::time::Instant::now() + FIRST_SCAN_WAIT;
    while engine.read(|b| b.loading) && std::time::Instant::now() < until {
        if hung_up(out) {
            return;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    let refused = crate::terminal::refused(&ask.command)
        .map(String::from)
        .or_else(|| engine.read(|b| b.session(&ask.session).is_none()).then(|| "Codealong doesn't list the session that asks, so there's nowhere to ask its user.".to_string()))
        .or_else(|| (!ask.cwd.is_absolute() || !ask.cwd.is_dir()).then(|| format!("{} isn't a folder here.", crate::util::tilde(&ask.cwd))));
    if let Some(why) = refused {
        let _ = write_reply(out, &Reply::err(why));
        return;
    }
    // Only a window of Codealong's asks you: with the app closed it opens to ask.
    if !crate::views::any() {
        if let Some(bundle) = own_bundle() {
            std::thread::spawn(move || {
                if let Err(e) = crate::os::open::in_app(crate::os::open::App::Id(&bundle), None, Duration::from_secs(10)) {
                    eprintln!("Couldn't open Codealong to ask about a command: {e:#}");
                }
            });
        }
    }
    let (id, at) = crate::terminal::new_id();
    let asked = crate::terminal::Asked { id, ask, at };
    crate::terminal::hold(out, asked, &|| engine.hosted_changed());
}

/// Hands the running app a command's request to run in your terminal and waits, however long it
/// takes, for your answer (terminal.rs `reply`). None when no app answered: none is up, or it quit
/// first.
pub fn ask_terminal(ask: &crate::terminal::Ask) -> Option<Result<Value, String>> {
    ask_within(&Request::TerminalAsk { ask: ask.clone() }, Duration::ZERO)
}

fn answered<T: Serialize>(r: std::result::Result<T, String>) -> Reply {
    match r {
        Ok(v) => Reply::ok(v),
        Err(e) => Reply::err(e),
    }
}

/// Your other devices as the command gets them (`devices`): Settings › Devices' view, with how
/// many worktrees and sessions each linked Mac has in place of the worktrees themselves, which
/// are big.
#[derive(Serialize, Deserialize, Debug, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct DevicesSummary {
    pub enabled: bool,
    pub me: MeView,
    pub devices: Vec<DeviceSummary>,
    pub phones: Vec<DeviceView>,
    pub found: Vec<FoundView>,
    pub asks: Vec<AskView>,
}

#[derive(Serialize, Deserialize, Debug, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct DeviceSummary {
    #[serde(flatten)]
    pub device: DeviceView,
    pub worktrees: usize,
    pub sessions: usize,
    /// Its sessions that wait on you, or stopped on an error.
    pub needs: usize,
}

impl DevicesSummary {
    pub fn of(view: DevicesView) -> DevicesSummary {
        let devices = view
            .devices
            .into_iter()
            .map(|device| {
                let prefix = format!("@{}:", device.short);
                let lanes: Vec<_> = view.lanes.iter().filter(|l| l.id.starts_with(&prefix)).collect();
                let sessions = lanes.iter().flat_map(|l| &l.sessions).filter(|s| s.visitor.is_none());
                let needs = sessions.clone().filter(|s| matches!(s.status, crate::model::Status::Needs | crate::model::Status::Error)).count();
                DeviceSummary { worktrees: lanes.len(), sessions: sessions.count(), needs, device }
            })
            .collect();
        DevicesSummary { enabled: view.enabled, me: view.me, devices, phones: view.phones, found: view.found, asks: view.asks }
    }
}

/// Hands the running app a hook's permission request and waits, however long it takes, for the
/// reply: the decision, or null when it let the request go unanswered or doesn't know the
/// request (an older app). None when no app replied: none is up, or it quit first.
pub fn ask_permission(hook: &Value, pid: u32, home: &std::path::Path, at: i64, from: u64) -> Option<Value> {
    let mut stream = UnixStream::connect(path()).ok()?;
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let req = Request::PermissionAsk { hook: hook.clone(), pid: Some(pid), home: Some(home.to_string_lossy().into_owned()), at: Some(at), from: Some(from) };
    let mut text = serde_json::to_string(&req).ok()?;
    text.push('\n');
    stream.write_all(text.as_bytes()).ok()?;
    stream.flush().ok()?;
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line).ok()?;
    let reply: Reply = serde_json::from_str(&line).ok()?;
    Some(reply.result.filter(|_| reply.ok).unwrap_or(Value::Null))
}

/// How long the command waits for the app's answer to most requests.
pub const WAIT: Duration = Duration::from_secs(120);

/// Whoever asked on a connection the app holds (a hook's permission request, a command to run in
/// your terminal) has gone: its end is closed, its process having ended.
pub fn hung_up(stream: &mut UnixStream) -> bool {
    if stream.set_nonblocking(true).is_err() {
        return true;
    }
    let mut b = [0u8; 1];
    let gone = match stream.read(&mut b) {
        Ok(0) => true,
        Ok(_) => false,
        Err(e) => e.kind() != std::io::ErrorKind::WouldBlock,
    };
    let _ = stream.set_nonblocking(false);
    gone
}

/// One request to the running app, or None when no app answers on the socket.
pub fn ask(req: &Request) -> Option<Result<Value, String>> {
    ask_within(req, WAIT)
}

/// `ask`, waiting `wait` for the answer, or for as long as it takes with zero.
pub fn ask_within(req: &Request, wait: Duration) -> Option<Result<Value, String>> {
    ask_on(UnixStream::connect(path()).ok()?, req, wait)
}

pub fn ask_on(mut stream: UnixStream, req: &Request, wait: Duration) -> Option<Result<Value, String>> {
    let _ = stream.set_read_timeout((!wait.is_zero()).then_some(wait));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let mut text = serde_json::to_string(req).ok()?;
    text.push('\n');
    stream.write_all(text.as_bytes()).ok()?;
    stream.flush().ok()?;
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line).ok()?;
    if line.trim().is_empty() {
        return None;
    }
    // read_line also succeeds at EOF with an unfinished line. The newline, not a full
    // buffer or a closed socket, is the end of a reply. Don't parse a truncated response
    // or retry its request: it may already have changed something in the app.
    if !line.ends_with('\n') {
        return Some(Err(format!("The app closed the connection before finishing its reply ({} bytes received).", line.len())));
    }
    let reply: Reply = match serde_json::from_str(&line) {
        Ok(r) => r,
        Err(e) => return Some(Err(format!("The app's reply didn't read: {e}"))),
    };
    Some(if reply.ok { Ok(reply.result.unwrap_or(Value::Null)) } else { Err(reply.error.unwrap_or_else(|| "The app said no.".into())) })
}

/// Whether the app was opened as an app is (Finder, the Dock, Spotlight, `open`, a restart): no
/// arguments, or only the process serial number older macOS passes. main.rs starts the app for
/// any argument that isn't a command too, which is a typo in a terminal.
pub fn opened_plainly(args: &[String]) -> bool {
    args.iter().skip(1).all(|a| a.starts_with("-psn_"))
}

/// The last Codealong opened wins. One already answering on the socket (the one in Applications,
/// or Codealong Dev, a build of this repo) holds the socket, the shortcut and the floating bar, so
/// a copy opened after it asks it to quit and waits for it to go; one from before `quit` gets
/// SIGTERM, as relaunch.sh sends. A copy started with arguments that aren't a command leaves the
/// running one be and says why instead.
pub fn take_over(opened_plainly: bool) -> Result<(), String> {
    let Some(Ok(status)) = ask_within(&Request::Status, Duration::from_secs(3)) else { return Ok(()) };
    let Some(pid) = status.get("pid").and_then(Value::as_u64).map(|p| p as u32) else { return Ok(()) };
    if !opened_plainly {
        return Err(format!("Codealong is already running (pid {pid}), and that isn't a codealong command: see codealong --help."));
    }
    use crate::os::procs::{alive, signal, Signal};
    if !matches!(ask_within(&Request::Quit, Duration::from_secs(3)), Some(Ok(_))) {
        let _ = signal(pid, Signal::Terminate);
    }
    // Five seconds to quit, then SIGTERM; three more, then SIGKILL: a copy that hangs on quitting
    // would otherwise keep this one from ever opening.
    for tenth in 0..100 {
        if !alive(pid) {
            return Ok(());
        }
        let _ = match tenth {
            50 => signal(pid, Signal::Terminate),
            80 => signal(pid, Signal::Kill),
            _ => Ok(()),
        };
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A socket `accept_on` serves in a folder of its own, answering each request with a 1 MB
    /// reply: its path, the listener's descriptor, the inode at its path, and the reply. `before`
    /// is done to the descriptor before the thread that serves it starts.
    #[cfg(unix)]
    fn served(name: &str, before: impl FnOnce(i32)) -> (PathBuf, i32, u64, String) {
        use std::os::fd::AsRawFd;
        use std::os::unix::fs::MetadataExt;

        let dir = std::env::temp_dir().join(format!("codealong-socket-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("t.sock");
        let listener = listen(&p).unwrap();
        let fd = listener.0.as_raw_fd();
        let first = std::fs::metadata(&p).unwrap().ino();
        before(fd);
        let expected = "x".repeat(1024 * 1024);
        let reply = expected.clone();
        let path = p.clone();
        std::thread::spawn(move || {
            accept_on(&path, listener, |stream| {
                let reply = reply.clone();
                std::thread::spawn(move || connection_on(stream, |_, _| Some(Reply::ok(&reply))));
            })
        });
        (p, fd, first, expected)
    }

    /// Which socket the descriptor `fd` is, as `os::sock::id` tells a listener's.
    #[cfg(unix)]
    fn socket_id(fd: i32) -> Option<(u64, u64)> {
        // SAFETY: fstat only writes the struct it's given, and fails on a closed descriptor.
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        (unsafe { libc::fstat(fd, &mut st) } == 0).then_some((st.st_dev as u64, st.st_ino as u64))
    }

    /// Whether another socket than the one with inode `first` is at `p` within `wait`.
    #[cfg(unix)]
    fn reopened(p: &Path, first: u64, wait: Duration) -> bool {
        use std::os::unix::fs::MetadataExt;
        let since = std::time::Instant::now();
        while since.elapsed() < wait {
            if std::fs::metadata(p).is_ok_and(|m| m.ino() != first) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    }

    /// What the running app's listener went through (`accept_on`): its descriptor replaced while
    /// accept waits on it. A long reply still comes whole, from the socket opened in its place.
    #[test]
    #[cfg(unix)]
    fn a_listener_replaced_under_its_accept_still_answers_in_full() {
        let (p, fd, first, expected) = served("replaced", |_| {});
        let ours = socket_id(fd);
        // Only a replacement while accept waits drains the socket, and the thread may not be in it
        // yet: tried until it was, and only while the number is still the listener's, since once
        // it's opened again the old one is closed and the number may be another test's.
        let mut again = false;
        for _ in 0..20 {
            if socket_id(fd) != ours {
                break;
            }
            // SAFETY: dup2 puts a copy of the listener in its place in one step, so no other
            // thread's descriptor can take the number meanwhile; the copy is closed after.
            unsafe {
                let copy = libc::dup(fd);
                libc::dup2(copy, fd);
                libc::close(copy);
            }
            // Linux leaves the accept waiting on the same socket, which goes on answering.
            if !crate::os::is_macos() {
                break;
            }
            again = reopened(&p, first, Duration::from_millis(500));
            if again {
                break;
            }
        }
        assert!(again || !crate::os::is_macos(), "a new socket in its place");
        let answer = ask_on(UnixStream::connect(&p).unwrap(), &Request::Board, Duration::from_secs(5));
        assert_eq!(answer, Some(Ok(Value::String(expected))));
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    /// A listener closed outright frees its number, which the socket opened in its place is likely
    /// to take: it isn't closed with the old one's, and goes on answering. Closed while accept
    /// waits on it, or before its thread starts.
    #[test]
    #[cfg(unix)]
    fn a_listener_closed_under_its_accept_is_opened_again_and_kept() {
        for closed_first in [true, false] {
            // Linux leaves an accept waiting on a closed descriptor's socket, until a command comes.
            if !closed_first && !crate::os::is_macos() {
                continue;
            }
            // SAFETY: closes the listener's descriptor, which is what's tried; `accept_on` mustn't
            // close the number again.
            let close = |fd| unsafe { libc::close(fd) };
            let (p, fd, first, expected) = served(if closed_first { "closed-first" } else { "closed" }, |fd| {
                if closed_first {
                    close(fd);
                }
            });
            if !closed_first {
                std::thread::sleep(Duration::from_millis(200));
                close(fd);
            }
            assert!(reopened(&p, first, Duration::from_secs(5)), "a new socket in its place (closed first: {closed_first})");
            for _ in 0..2 {
                let answer = ask_on(UnixStream::connect(&p).unwrap(), &Request::Board, Duration::from_secs(5));
                assert_eq!(answer, Some(Ok(Value::String(expected.clone()))));
            }
            let _ = std::fs::remove_dir_all(p.parent().unwrap());
        }
    }

    /// A listener whose number another listening socket has taken by the time it's accepted on:
    /// a new socket is opened at its path rather than the other one served, and the other's
    /// number is left to it.
    #[test]
    #[cfg(unix)]
    fn a_listener_whose_number_another_listener_took_is_opened_again() {
        use std::os::fd::AsRawFd;

        let mut other = None;
        let (p, fd, first, expected) = served("taken", |fd| {
            let dir = std::env::temp_dir().join(format!("codealong-socket-taken-{}", std::process::id()));
            let o = UnixListener::bind(dir.join("other.sock")).unwrap();
            // SAFETY: dup2 closes the listener's descriptor and puts a copy of the other listener
            // at its number in one step, so no other thread's descriptor can take it meanwhile.
            unsafe { libc::dup2(o.as_raw_fd(), fd) };
            other = Some(o);
        });
        assert!(reopened(&p, first, Duration::from_secs(5)), "a new socket in its place");
        let answer = ask_on(UnixStream::connect(&p).unwrap(), &Request::Board, Duration::from_secs(5));
        assert_eq!(answer, Some(Ok(Value::String(expected))));
        // The copy at the old number still answers for the other listener: it wasn't closed.
        let other = other.unwrap();
        assert!(socket_id(fd).is_some() && socket_id(fd) == socket_id(other.as_raw_fd()));
        // SAFETY: the copy dup2 made, which `accept_on` gave up.
        unsafe { libc::close(fd) };
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn a_reply_split_across_socket_reads_is_read_through_its_newline() {
        let (mut app, command) = UnixStream::pair().unwrap();
        let expected = "a\nquoted \"reply\" … ".repeat(8192);
        let mut text = serde_json::to_string(&Reply::ok(&expected)).unwrap();
        text.push('\n');
        let server = std::thread::spawn(move || {
            let mut request = String::new();
            BufReader::new(&app).read_line(&mut request).unwrap();
            assert!(matches!(serde_json::from_str::<Request>(&request), Ok(Request::Board)));
            for chunk in text.as_bytes().chunks(8192) {
                app.write_all(chunk).unwrap();
            }
            // The reply ends at the newline, without needing the app to close its end.
            assert_eq!(app.read(&mut [0u8; 1]).unwrap(), 0);
        });
        let reply = ask_on(command, &Request::Board, Duration::from_secs(5));
        assert_eq!(reply, Some(Ok(Value::String(expected))));
        server.join().unwrap();
    }

    #[test]
    fn a_reply_closed_before_its_newline_is_a_transport_error() {
        let mut partial = serde_json::to_string(&Reply::ok("x".repeat(8192))).unwrap();
        partial.truncate(8192);
        for text in [partial, r#"{"ok":true,"result":42}"#.into()] {
            let (mut app, command) = UnixStream::pair().unwrap();
            let length = text.len();
            let server = std::thread::spawn(move || {
                let mut request = String::new();
                BufReader::new(&app).read_line(&mut request).unwrap();
                app.write_all(text.as_bytes()).unwrap();
            });
            let reply = ask_on(command, &Request::Board, Duration::from_secs(5));
            assert_eq!(reply, Some(Err(format!("The app closed the connection before finishing its reply ({length} bytes received)."))));
            server.join().unwrap();
        }
    }

    /// A call from an app of another build is turned away without being run, which that app
    /// takes for leave to send it again to its own server; its own build's, or a caller that
    /// doesn't say, is answered.
    #[test]
    fn a_call_from_another_build_is_turned_away_unrun() {
        let dir = crate::fixtures::scratch("server-call");
        let hooks = crate::peers::Hooks { snapshot: Box::new(Default::default), answer: Box::new(|_, _, _| Err("no".into())), emit: Box::new(|_| {}), side: Box::new(|_| {}) };
        let ctx = Ctx { engine: Handle::over(crate::model::Board::default()), peers: crate::peers::Peers::new(dir.to_path_buf(), hooks), reviews: Default::default() };
        let call = |engine: Option<&str>, exe: Option<String>| Request::Call { name: "setup_needed".into(), args: serde_json::json!({}), engine: engine.map(String::from), exe };
        let other = handle_request(&ctx, Ok(call(Some("0000000000000000"), None)));
        assert_eq!(other.error.as_deref(), Some(FOREIGN_CALL));
        let exe = crate::serve::this_binary().map(|p| p.to_string_lossy().into_owned());
        assert!(handle_request(&ctx, Ok(call(Some(crate::serve::ENGINE), exe))).ok);
        assert!(handle_request(&ctx, Ok(call(None, None))).ok);
        let idle = handle_request(&ctx, Ok(Request::call("idle_sessions", serde_json::json!({ "afterMs": 60_000, "archive": false }))));
        assert!(idle.ok, "{idle:?}");
    }

    #[test]
    fn only_a_plain_open_takes_over() {
        let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(opened_plainly(&args(&["/Applications/Codealong.app/Contents/MacOS/codealong"])));
        assert!(opened_plainly(&args(&["codealong", "-psn_0_1234567"])));
        assert!(!opened_plainly(&args(&["codealong", "todos"])));
        let quit: Request = serde_json::from_str(r#"{"method":"quit"}"#).unwrap();
        assert!(matches!(quit, Request::Quit));
    }

    #[test]
    fn the_devices_view_counts_each_macs_worktrees_in_place_of_them() {
        use crate::fixtures::{lane, session};
        use crate::model::{Session, Status};
        let needs = Session { status: Status::Needs, ..session("@9f8e7d6c5b:claude:claude:a") };
        let visiting = Session { visitor: Some("claude:claude:b".into()), ..session("@9f8e7d6c5b:claude:claude:v") };
        let view = DevicesView {
            enabled: true,
            devices: vec![DeviceView { key: "9f8e7d6c5b4a3928".into(), short: "9f8e7d6c5b".into(), name: "Mac mini".into(), ..Default::default() }],
            phones: vec![DeviceView { short: "b7c6d5e4f3".into(), kind: "phone".into(), ..Default::default() }],
            lanes: vec![lane("@9f8e7d6c5b:/a", vec![needs, visiting]), lane("@9f8e7d6c5b:/b", vec![session("@9f8e7d6c5b:codex:codex:c")]), lane("@0000000000:/c", vec![])],
            ..Default::default()
        };
        let summary = DevicesSummary::of(view);
        let d = &summary.devices[0];
        assert_eq!((d.worktrees, d.sessions, d.needs), (2, 2, 1), "a visitor isn't one of its sessions");
        let v = serde_json::to_value(&summary).unwrap();
        assert!(v.get("lanes").is_none() && v["phones"][0].get("worktrees").is_none(), "{v}");
        assert_eq!((v["devices"][0]["name"].as_str(), v["devices"][0]["needs"].as_u64()), (Some("Mac mini"), Some(1)));
    }

    #[test]
    fn requests_round_trip_as_json_lines() {
        let op = TodoOp::Update { id: "t-1".into(), patch: crate::todos::TodoPatch { status: Some(crate::todos::TodoStatus::Done), ..Default::default() } };
        let text = serde_json::to_string(&Request::TodoApply { op }).unwrap();
        assert!(text.contains(r#""method":"todo-apply""#) && text.contains(r#""status":"done""#), "{text}");
        let back: Request = serde_json::from_str(&text).unwrap();
        assert!(matches!(back, Request::TodoApply { op: TodoOp::Update { .. } }));
        let status: Request = serde_json::from_str(r#"{"method":"status"}"#).unwrap();
        assert_eq!(serde_json::to_string(&Request::Accounts).unwrap(), r#"{"method":"accounts"}"#);
        assert!(matches!(status, Request::Status));
        let ask: Request = serde_json::from_str(r#"{"method":"device-ask","device":"a1b2c3d4e5","request":"search","params":{"words":["x"]}}"#).unwrap();
        assert!(matches!(ask, Request::DeviceAsk { ref request, .. } if request == "search"));
        let answer = serde_json::to_string(&Request::call("answer_link", serde_json::json!({ "key": "k", "accept": true }))).unwrap();
        assert!(answer.contains(r#""method":"call""#) && answer.contains(r#""name":"answer_link""#), "{answer}");
        let run = serde_json::to_string(&Request::Run { name: "session-send".into(), key: "claude:claude:abc".into(), params: serde_json::json!({ "text": "hi" }), from: None }).unwrap();
        assert_eq!(run, r#"{"method":"run","name":"session-send","key":"claude:claude:abc","params":{"text":"hi"},"from":null}"#);
        let stop: Request = serde_json::from_str(r#"{"method":"run","name":"session-cancel","key":"claude:claude:abc"}"#).unwrap();
        assert!(matches!(stop, Request::Run { ref name, ref params, from: None, .. } if name == "session-cancel" && params.is_null()));
        let show = serde_json::to_string(&Request::Show { reveal: serde_json::json!({"kind": "session", "laneId": "l", "key": "claude:claude:abc"}) }).unwrap();
        assert!(show.contains(r#""method":"show""#) && show.contains(r#""laneId":"l""#), "{show}");
        let shown = serde_json::to_string(&Request::MessageShown { hook: serde_json::json!({ "index": 0 }), home: "/h/.claude".into() }).unwrap();
        assert_eq!(shown, r#"{"method":"message-shown","hook":{"index":0},"home":"/h/.claude"}"#);
        let review = serde_json::to_string(&Request::PrReview { pr: "acme/app#12".into(), account: Some("cursor".into()) }).unwrap();
        assert_eq!(review, r#"{"method":"pr-review","pr":"acme/app#12","account":"cursor"}"#);
        assert!(matches!(serde_json::from_str(r#"{"method":"pr-review","pr":"acme/app#12"}"#).unwrap(), Request::PrReview { account: None, .. }));
        // A command that waits on a run says so; one that only asks, and an older one, don't.
        let waits = serde_json::to_string(&Request::TerminalRuns { id: Some("run-1".into()), session: None, waiting: Some("claude:claude:abc".into()) }).unwrap();
        assert_eq!(waits, r#"{"method":"terminal-runs","id":"run-1","session":null,"waiting":"claude:claude:abc"}"#);
        let asks = serde_json::to_string(&Request::TerminalRuns { id: Some("run-1".into()), session: None, waiting: None }).unwrap();
        assert_eq!(asks, r#"{"method":"terminal-runs","id":"run-1","session":null}"#);
        assert!(matches!(serde_json::from_str(&asks).unwrap(), Request::TerminalRuns { waiting: None, .. }));
        let reply: Reply = serde_json::from_str(r#"{"ok":false,"error":"no"}"#).unwrap();
        assert!(!reply.ok && reply.error.as_deref() == Some("no"));
    }

    #[test]
    fn rpc_pool_bounds_concurrency_applies_backpressure_and_completes_bursts() {
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        use std::sync::{mpsc, Arc, Condvar, Mutex};

        let active = Arc::new(AtomicUsize::new(0));
        let max_seen = Arc::new(AtomicUsize::new(0));
        let release = Arc::new((Mutex::new(false), Condvar::new()));
        let (started_tx, started_rx) = mpsc::channel();
        let (done_tx, done_rx) = mpsc::channel();
        let (a, m, gate) = (Arc::clone(&active), Arc::clone(&max_seen), Arc::clone(&release));
        let hold_first_two = Arc::new(AtomicBool::new(true));
        let hold = Arc::clone(&hold_first_two);

        let pool = RpcPool::new(2, 2, "test-rpc", move |n: usize| {
            let now = a.fetch_add(1, Ordering::SeqCst) + 1;
            m.fetch_max(now, Ordering::SeqCst);
            let _ = started_tx.send(n);
            if hold.load(Ordering::SeqCst) {
                let (lock, cv) = &*gate;
                let mut open = lock.lock().unwrap();
                while !*open {
                    open = cv.wait(open).unwrap();
                }
            }
            a.fetch_sub(1, Ordering::SeqCst);
            let _ = done_tx.send(n);
        })
        .unwrap();

        // Fill both workers and confirm they are actively held busy.
        pool.try_dispatch(0).unwrap();
        pool.try_dispatch(1).unwrap();
        let _ = started_rx.recv_timeout(Duration::from_secs(5)).expect("worker 1 started");
        let _ = started_rx.recv_timeout(Duration::from_secs(5)).expect("worker 2 started");
        assert_eq!(active.load(Ordering::SeqCst), 2);

        // Fill the bounded queue (capacity 2) while workers remain blocked.
        pool.try_dispatch(2).unwrap();
        pool.try_dispatch(3).unwrap();
        assert!(matches!(pool.try_dispatch(4), Err(mpsc::TrySendError::Full(4))), "queue bound must apply backpressure");

        // Release workers and submit the rest of the burst.
        hold_first_two.store(false, Ordering::SeqCst);
        {
            let (lock, cv) = &*release;
            *lock.lock().unwrap() = true;
            cv.notify_all();
        }
        for i in 4..24 {
            pool.dispatch(i).unwrap();
        }
        let mut got = Vec::with_capacity(24);
        for _ in 0..24 {
            got.push(done_rx.recv_timeout(Duration::from_secs(5)).expect("worker completed job"));
        }
        got.sort();
        assert_eq!(got, (0..24).collect::<Vec<_>>());
        assert_eq!(max_seen.load(Ordering::SeqCst), 2, "concurrency exceeded pool size");
    }

    #[test]
    fn rpc_pool_survives_worker_panic_and_serves_next_job() {
        use std::sync::mpsc;

        let (done_tx, done_rx) = mpsc::channel();
        let pool = RpcPool::new(1, 2, "test-panic", move |n: usize| {
            if n == 0 {
                panic!("simulated worker panic");
            }
            let _ = done_tx.send(n);
        })
        .unwrap();

        pool.dispatch(0).unwrap();
        pool.dispatch(42).unwrap();
        assert_eq!(done_rx.recv_timeout(Duration::from_secs(5)), Ok(42));
    }

    #[test]
    fn board_ask_completes_via_view_answer_when_pool_has_single_worker() {
        let _t = crate::views::test_turn();
        let dir = crate::fixtures::scratch("server-board-ask-pool");
        let sock = dir.join("t.sock");
        let listener = listen(&sock).unwrap();
        let hooks = crate::peers::Hooks {
            snapshot: Box::new(Default::default),
            answer: Box::new(|_, _, _| Err("no".into())),
            emit: Box::new(|_| {}),
            side: Box::new(|_| {}),
        };
        let ctx = Ctx {
            engine: Handle::over(crate::model::Board::default()),
            peers: crate::peers::Peers::new(dir.to_path_buf(), hooks),
            reviews: Default::default(),
        };
        serve_with_pool(sock.clone(), listener, 1, 4, 16, move |req, out, buffered| {
            dispatch_request(&ctx, req, out, buffered)
        })
        .unwrap();

        let mock_pid = 4_099_001;
        let mut view_stream = UnixStream::connect(&sock).unwrap();
        view_stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let sub = Request::Subscribe {
            view: crate::views::Info { pid: mock_pid, since: 1, ..Default::default() },
        };
        writeln!(view_stream, "{}", serde_json::to_string(&sub).unwrap()).unwrap();
        view_stream.flush().unwrap();
        let mut view_reader = BufReader::new(view_stream);
        let mut init_line = String::new();
        view_reader.read_line(&mut init_line).unwrap();
        assert!(init_line.contains("\"event\":\"board\""), "{init_line}");

        let ask_sock = sock.clone();
        let ask_thread = std::thread::spawn(move || {
            let req = Request::BoardAsk {
                board: "b-1".into(),
                project: "p-1".into(),
                ask: crate::boards::Ask::Show { layout: crate::boards::Layout::Kanban },
            };
            ask_on(UnixStream::connect(&ask_sock).unwrap(), &req, Duration::from_secs(5))
        });

        let ask_id = loop {
            let mut line = String::new();
            view_reader.read_line(&mut line).unwrap();
            let v: Value = serde_json::from_str(&line).unwrap();
            if v["event"] == "ask" && v["payload"]["ask"] == "board-ask" {
                break v["payload"]["id"].as_u64().expect("ask id");
            }
        };
        let answer_reply = ask_on(
            UnixStream::connect(&sock).unwrap(),
            &Request::ViewAnswer { id: ask_id, result: serde_json::json!({ "ok": "from-view" }), error: None },
            Duration::from_secs(5),
        );
        assert_eq!(answer_reply, Some(Ok(Value::Null)));

        let board_reply = ask_thread.join().unwrap();
        assert_eq!(board_reply, Some(Ok(serde_json::json!({ "ok": "from-view" }))));

        drop(view_reader);
        crate::views::test_gone(mock_pid);
    }

    #[test]
    fn idle_connections_do_not_starve_workers_and_multi_request_connections_work() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        let dir = crate::fixtures::scratch("server-idle-keepalive");
        let sock = dir.join("t.sock");
        let listener = listen(&sock).unwrap();
        let hits = Arc::new(AtomicUsize::new(0));
        let h = Arc::clone(&hits);
        serve_with_pool(sock.clone(), listener, 1, 4, 16, move |req, _, _| match req {
            Ok(Request::Status) => Some(Reply::ok(h.fetch_add(1, Ordering::SeqCst) + 1)),
            Ok(_) => Some(Reply::err("unexpected")),
            Err(e) => Some(Reply::err(e.to_string())),
        })
        .unwrap();

        // Keep 4 silent idle connections open against a single-worker pool.
        let _idle: Vec<UnixStream> = (0..4).map(|_| UnixStream::connect(&sock).unwrap()).collect();

        // Reuse one active connection across sequential and pipelined requests.
        let mut client = UnixStream::connect(&sock).unwrap();
        client.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut reader = BufReader::new(client.try_clone().unwrap());
        let req = format!("{}\n", serde_json::to_string(&Request::Status).unwrap());

        for expected in 1..=2u64 {
            client.write_all(req.as_bytes()).unwrap();
            client.flush().unwrap();
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let reply: Reply = serde_json::from_str(&line).unwrap();
            assert!(reply.ok && reply.result == Some(Value::from(expected)), "{reply:?}");
        }

        // Send two pipelined requests in one write to confirm buffered keep-alive reads work.
        let pipelined = format!("{req}{req}");
        client.write_all(pipelined.as_bytes()).unwrap();
        client.flush().unwrap();
        for expected in 3..=4u64 {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let reply: Reply = serde_json::from_str(&line).unwrap();
            assert!(reply.ok && reply.result == Some(Value::from(expected)), "{reply:?}");
        }
    }

    #[test]
    fn handoff_failure_returns_protocol_error_instead_of_eof() {
        let dir = crate::fixtures::scratch("server-handoff-fail");
        let hooks = crate::peers::Hooks {
            snapshot: Box::new(Default::default),
            answer: Box::new(|_, _, _| Err("no".into())),
            emit: Box::new(|_| {}),
            side: Box::new(|_| {}),
        };
        let ctx = Ctx {
            engine: Handle::over(crate::model::Board::default()),
            peers: crate::peers::Peers::new(dir.to_path_buf(), hooks),
            reviews: Default::default(),
        };
        let (mut server_end, _client_end) = UnixStream::pair().unwrap();
        let fail_spawn = |_: &'static str, _: Box<dyn FnOnce() + Send + 'static>| Err(std::io::Error::new(std::io::ErrorKind::WouldBlock, "thread limit"));
        let mut buf = Vec::new();

        let term_ask = Request::TerminalAsk {
            ask: crate::terminal::Ask { session: "claude:claude:s1".into(), command: "echo hi".into(), cwd: PathBuf::from("/tmp"), token: None },
        };
        let r_term = dispatch_request_with(&ctx, Ok(term_ask), &mut server_end, &mut buf, fail_spawn).expect("TerminalAsk error reply");
        assert!(!r_term.ok && r_term.error.as_deref().is_some_and(|e| e.contains("socket-term-ask")), "{r_term:?}");

        let perm_ask = Request::PermissionAsk { hook: serde_json::json!({}), pid: None, home: None, at: None, from: None };
        let r_perm = dispatch_request_with(&ctx, Ok(perm_ask), &mut server_end, &mut buf, fail_spawn).expect("PermissionAsk error reply");
        assert!(!r_perm.ok && r_perm.error.as_deref().is_some_and(|e| e.contains("socket-perm")), "{r_perm:?}");

        let attach = Request::TerminalAttach { terminal: "t-1".into(), cols: 80, rows: 24 };
        let r_attach = dispatch_request_with(&ctx, Ok(attach), &mut server_end, &mut buf, fail_spawn).expect("TerminalAttach error reply");
        assert!(!r_attach.ok && r_attach.error.as_deref().is_some_and(|e| e.contains("socket-attach")), "{r_attach:?}");

        let board_ask = Request::BoardAsk {
            board: "b-1".into(),
            project: "p-1".into(),
            ask: crate::boards::Ask::Show { layout: crate::boards::Layout::Kanban },
        };
        let r_board = dispatch_request_with(&ctx, Ok(board_ask), &mut server_end, &mut buf, fail_spawn).expect("BoardAsk error reply");
        assert!(!r_board.ok && r_board.error.as_deref().is_some_and(|e| e.contains("socket-board-ask")), "{r_board:?}");

        let sub = Request::Subscribe { view: crate::views::Info::default() };
        assert!(dispatch_request_with(&ctx, Ok(sub), &mut server_end, &mut buf, fail_spawn).is_none(), "Subscribe logs and closes instead of writing a Reply");

        // Verify over a real socket that a TerminalAsk handoff error produces Some(Err(..)), not None (EOF).
        let sock = dir.join("t.sock");
        let listener = listen(&sock).unwrap();
        serve_with_pool(sock.clone(), listener, 1, 2, 4, move |req, out, buffered| {
            dispatch_request_with(&ctx, req, out, buffered, fail_spawn)
        })
        .unwrap();
        let req = Request::TerminalAsk {
            ask: crate::terminal::Ask { session: "claude:claude:s1".into(), command: "echo hi".into(), cwd: PathBuf::from("/tmp"), token: None },
        };
        let reply = ask_on(UnixStream::connect(&sock).unwrap(), &req, Duration::from_secs(5));
        assert!(matches!(reply, Some(Err(ref e)) if e.contains("socket-term-ask")), "{reply:?}");
    }

    #[test]
    #[cfg(unix)]
    fn write_reply_applies_bounded_write_timeout() {
        let (mut server_end, client_end) = UnixStream::pair().unwrap();
        write_reply(&mut server_end, &Reply::ok("pong")).unwrap();
        assert_eq!(server_end.write_timeout().unwrap(), Some(WRITE_TIMEOUT));
        let mut line = String::new();
        BufReader::new(client_end).read_line(&mut line).unwrap();
        let reply: Reply = serde_json::from_str(&line).unwrap();
        assert!(reply.ok && reply.result == Some(Value::String("pong".into())));
    }

    #[test]
    fn legacy_search_and_elsewhere_requests_match_calls_dispatch() {
        let dir = crate::fixtures::scratch("server-legacy-calls");
        let hooks = crate::peers::Hooks { snapshot: Box::new(Default::default), answer: Box::new(|_, _, _| Err("no".into())), emit: Box::new(|_| {}), side: Box::new(|_| {}) };
        let ctx = Ctx { engine: Handle::over(crate::model::Board::default()), peers: crate::peers::Peers::new(dir.to_path_buf(), hooks), reviews: Default::default() };

        let legacy_search = handle_request(&ctx, Ok(Request::Search { words: vec![] }));
        let call_search = handle_request(&ctx, Ok(Request::call("search_text", serde_json::json!({ "words": [], "limit": crate::search::CLI_LIMIT }))));
        assert!(legacy_search.ok && call_search.ok);
        assert_eq!(legacy_search.result, call_search.result);

        let legacy_elsewhere = handle_request(&ctx, Ok(Request::Elsewhere));
        let call_devices = handle_request(&ctx, Ok(Request::call("devices", serde_json::json!({}))));
        assert!(legacy_elsewhere.ok && call_devices.ok);
        assert_eq!(legacy_elsewhere.result, call_devices.result.and_then(|mut v| v.get_mut("lanes").map(Value::take)));
    }

    #[test]
    fn legacy_search_keeps_1000_hit_cap_while_default_search_text_stays_200() {
        let Some(own) = std::env::var_os("CODEALONG_TEST_HOME") else {
            let home = std::env::temp_dir().join(format!("codealong-server-search-limit-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&home);
            std::fs::create_dir_all(&home).unwrap();
            let run = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["server::tests::legacy_search_keeps_1000_hit_cap_while_default_search_text_stays_200", "--exact", "--nocapture"])
                .env("HOME", &home)
                .env("USERPROFILE", &home)
                .env("CODEALONG_TEST_HOME", &home)
                .output()
                .unwrap();
            let ran = home.join("ran").exists();
            let _ = std::fs::remove_dir_all(&home);
            assert!(run.status.success() && ran, "{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
            return;
        };
        assert_eq!(crate::util::home(), std::path::PathBuf::from(own), "never the real home folder");

        let now = crate::util::now_ms();
        let total = crate::search::CLI_LIMIT + 50;
        crate::search::seed_for_tests((0..total).map(|i| (format!("claude:test:s{i:04}"), now - (i as i64) * 1_000, format!("quartz transcript entry {i}"))));

        let dir = crate::fixtures::scratch("server-search-limit");
        let hooks = crate::peers::Hooks { snapshot: Box::new(Default::default), answer: Box::new(|_, _, _| Err("no".into())), emit: Box::new(|_| {}), side: Box::new(|_| {}) };
        let ctx = Ctx { engine: Handle::over(crate::model::Board::default()), peers: crate::peers::Peers::new(dir.to_path_buf(), hooks), reviews: Default::default() };

        // Quick-panel call (omitted limit) stays capped at 200.
        let quick_reply = handle_request(&ctx, Ok(Request::call("search_text", serde_json::json!({ "words": ["quartz"] }))));
        assert!(quick_reply.ok, "{quick_reply:?}");
        let quick: crate::search::Found = serde_json::from_value(quick_reply.result.unwrap()).unwrap();
        assert_eq!(quick.hits.len(), crate::search::TYPED_LIMIT);
        assert!(!quick.hits.iter().any(|h| h.key == "claude:test:s0250"));

        // Legacy Request::Search keeps the 1,000-hit cap and matches `search_text` with CLI_LIMIT.
        let legacy_reply = handle_request(&ctx, Ok(Request::Search { words: vec!["quartz".into()] }));
        let cli_reply = handle_request(&ctx, Ok(Request::call("search_text", serde_json::json!({ "words": ["quartz"], "limit": crate::search::CLI_LIMIT }))));
        assert!(legacy_reply.ok && cli_reply.ok);
        assert_eq!(legacy_reply.result, cli_reply.result);
        let legacy: crate::search::Found = serde_json::from_value(legacy_reply.result.unwrap()).unwrap();
        assert_eq!(legacy.hits.len(), crate::search::CLI_LIMIT);
        assert!(legacy.hits.iter().any(|h| h.key == "claude:test:s0250"), "older hit past 200 must survive");
        assert!(legacy.hits.iter().any(|h| h.key == "claude:test:s0999"), "1,000th hit must survive");

        // Explicit custom limit is respected.
        let custom_reply = handle_request(&ctx, Ok(Request::call("search_text", serde_json::json!({ "words": ["quartz"], "limit": 250 }))));
        assert!(custom_reply.ok);
        let custom: crate::search::Found = serde_json::from_value(custom_reply.result.unwrap()).unwrap();
        assert_eq!(custom.hits.len(), 250);

        std::fs::write(crate::util::home().join("ran"), "").unwrap();
    }
}
