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
pub use codealong_sys::os::sock::hung_up;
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
    HandOver {
        /// The build asking takes on the watchers in the ACP adapters' process groups
        /// (`os/procs/lifeline.rs`), whose pipes go with the adapters'. A build from before them
        /// asks without it, and would close the pipes it doesn't know, ending every adapter: the
        /// watchers are told to go first instead, and the adapters go on unwatched as they did
        /// then. Once no build from before 2026-12-04 can be handed to, this can be taken as true.
        #[serde(default)]
        lifelines: bool,
    },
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
    /// Atomic hygiene board read from one published `(Board, ArchivedIndex)` generation: folds
    /// per-lane latest archived activity (including stopped sessions) into `lane.last_activity`
    /// and merges live/PID-bearing archived sessions back into `board.lanes`.
    HygieneBoard,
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
    /// (`codealong account check`, caller.rs `AccountCheck`), against `group` when it names
    /// one. The command is found by the process at the socket's other end where the OS says (`pid`
    /// where it doesn't), else by `args` in a session's open calls, else `session_var`, as `whoami`
    /// finds it (caller.rs `session_running_with`). The server answers from the sign-ins it keeps,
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
        #[serde(default)]
        boundary: Option<String>,
    },
    /// Ask the local user's pager for attention. Only the socket can identify the caller.
    Page { note: Option<String>, check: bool },
    /// The pages a session's `codealong browser mcp` drove, as it has them now (devtools.rs). The
    /// session is found as `AccountCheck`'s is, by the process at the socket's other end (`pid`
    /// where the OS doesn't say), else `session_var`; else the `session` a reply named before,
    /// else by the `call` it just made in the record of a session with no process of its own
    /// (devtools.rs `browser_pages_on`). The reply says which session, if any.
    BrowserPages {
        #[serde(default)]
        pid: u32,
        #[serde(default)]
        session_var: Option<String>,
        instance: String,
        pages: Vec<crate::devtools::Page>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        call: Option<crate::devtools::Call>,
    },
    /// Which of Chrome's profiles the session a `codealong browser mcp` runs in reaches
    /// (devtools/reach.rs), found by the process at the socket's other end alone (`pid` where the
    /// OS doesn't say).
    BrowserReach {
        #[serde(default)]
        pid: u32,
    },
    /// A `codealong browser mcp` whose chrome-devtools-mcp may be connecting to Chrome, which then
    /// asks whether to let it in: the server presses Allow for it with `[browser]
    /// allow_own_connections` on (devtools/allow.rs). It goes by the process at the socket's other
    /// end alone.
    BrowserAllow,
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

/// What a server answers the app for a call only a window makes (calls/who.rs `app_only`) that
/// comes while the app isn't connected to it as a view: the server started again, or let the view go
/// for falling behind, and the app connects again within moments. Nothing was done, so the app
/// sends it again then (view.rs `call`).
pub const NOT_CONNECTED: &str = "Codealong's windows aren't connected to its server yet. Try again in a moment.";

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
    /// `Request::Run(api::SEARCH)` filters boundary-protected sessions before truncating to `limit`.
    #[serde(default)]
    pub prelimit_search: bool,
    /// The apps connected to it, the latest last.
    #[serde(default)]
    pub views: Vec<crate::views::Info>,
    /// Active board notices on the running server (troubles, store problems, automation faults,
    /// rate limits, stuck starts…).
    #[serde(default)]
    pub notices: Vec<crate::model::Notice>,
}

/// The socket, bound for a server about to start: taken before it starts anything, so a server
/// that can't have it starts nothing and leaves (`serve` then serves it).
pub struct Bound {
    path: PathBuf,
    listener: (UnixListener, Option<(u64, u64)>),
}

/// Binds the socket, unless another server answers on it. A socket file left by a server that
/// didn't exit cleanly is taken over.
pub fn bind(replace: bool) -> Result<Bound, String> {
    let p = path();
    let _ = std::fs::create_dir_all(support_dir());
    if p.exists() {
        if taken(&p, replace) {
            return Err(format!("Another Codealong answers on {} already.", p.display()));
        }
        let _ = std::fs::remove_file(&p);
    }
    let listener = listen(&p).map_err(|e| format!("Couldn't open {}: {e}", p.display()))?;
    Ok(Bound { path: p, listener })
}

/// Whether a server has the socket at `p`: one takes a connection, or with `replace` one answers
/// on it. With `replace`, the server listening there may be one ended mid-switch (serve.rs
/// `force_out`), for which the system still takes connections that it will never answer; one
/// that answers is a fresh server started beside it, which keeps its socket.
fn taken(p: &Path, replace: bool) -> bool {
    let Ok(stream) = UnixStream::connect(p) else { return false };
    !replace || ask_on(stream, &Request::Status, Duration::from_secs(2)).is_some()
}

/// Number of persistent worker threads serving short-lived RPC requests over `codealong.sock`.
/// Long-lived streaming/holding requests (`Subscribe`, `PermissionAsk`, `TerminalAsk`,
/// `TerminalAttach`) are promoted to dedicated threads, while `BoardAsk` is parked on a bounded
/// pending-view-answer table (`MAX_BOARD_ASKS`) so none of them can starve the worker pool.
const RPC_WORKERS: usize = 16;

/// Bounded number of RPC jobs waiting for a worker thread, and pending accepted sockets waiting
/// to enter the idle reader before backpressure slows `accept_on`.
const RPC_QUEUE: usize = 64;

/// Maximum number of idle/keep-alive connections watched concurrently before backpressure pauses
/// draining newly accepted sockets.
const MAX_IDLE_CONNS: usize = 128;

/// Maximum number of concurrent `BoardAsk` connections waiting on a connected view's `ViewAnswer`
/// before additional `BoardAsk` requests receive an immediate overload error while `ViewAnswer`
/// remains serviceable on the RPC pool.
const MAX_BOARD_ASKS: usize = 32;

/// How long an idle connection is kept open waiting for read progress while the poller is not
/// backed up on worker pool capacity.
const IDLE_READ_TIMEOUT: Duration = Duration::from_secs(60);

/// Maximum total time a worker spends writing a single reply line before closing a stalled client.
const WRITE_TIMEOUT: Duration = Duration::from_secs(10);

/// Maximum size of a single JSON request frame (including its trailing `\n`) before closing the
/// connection.
const MAX_REQUEST_BYTES: usize = 16 * 1024 * 1024;

/// Maximum bytes read from a single idle socket in one poller turn so a large or streaming
/// request cannot starve other connections on the single poller thread.
const MAX_READ_PER_TURN: usize = 64 * 1024;

/// How much longer than the apps' quitting (5 s at most) a server that's ending or becoming a new
/// build waits for the search index to be saved for the next one (`search::saved_while`): a save
/// of 41 MB took 0.06 s (2026-12-08), and the two together stay inside the 10 s a server asked
/// to quit has before launchd ends it (serve.rs `QUIT_WAIT`). One cut short leaves the last save.
const SEARCH_SAVE_WAIT: Duration = Duration::from_secs(3);

/// Bounded worker pool for handling incoming socket RPC requests without spawning an unbounded
/// OS thread per burst or losing workers on panics.
struct RpcPool<T: Send + 'static> {
    tx: std::sync::mpsc::SyncSender<T>,
}

impl<T: Send + 'static> RpcPool<T> {
    fn new(workers: usize, queue: usize, name: &'static str, work: impl Fn(T) + Send + Sync + 'static) -> Result<Self, String> {
        Self::new_with_log(workers, queue, name, std::io::stderr, work)
    }

    fn new_with_log<W: std::io::Write>(
        workers: usize,
        queue: usize,
        name: &'static str,
        log: impl Fn() -> W + Send + Sync + 'static,
        work: impl Fn(T) + Send + Sync + 'static,
    ) -> Result<Self, String> {
        let (tx, rx) = std::sync::mpsc::sync_channel::<T>(queue.max(1));
        let rx = std::sync::Arc::new(std::sync::Mutex::new(rx));
        let log = std::sync::Arc::new(log);
        let work = std::sync::Arc::new(work);
        for i in 0..workers.max(1) {
            let rx = std::sync::Arc::clone(&rx);
            let log = std::sync::Arc::clone(&log);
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
                                let _ = writeln!(log(), "Codealong {name}-{i} worker panicked: {}", crate::carryon::panic_words(panic.as_ref()));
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
    /// Index of the first byte in `buf` not yet scanned for `\n`.
    scanned: usize,
    /// Accumulated read-inactivity duration while the poller is not backed up on pool capacity.
    idle_for: Duration,
    /// True when the socket was just accepted, returned from a worker (possibly with pipelined
    /// bytes already in `buf`), yielded mid-read, or reported readable by `os::sock::wait_readable`.
    needs_check: bool,
}

enum ReadStep {
    Line(String),
    Pending { made_progress: bool },
    Yielded,
    Closed,
}

impl Conn {
    fn new(stream: UnixStream) -> Self {
        Self { stream, buf: Vec::new(), scanned: 0, idle_for: Duration::ZERO, needs_check: true }
    }

    /// Extracts the next non-empty `\n`-terminated line already buffered in `self.buf`, checking
    /// each frame against `max_request_bytes` without rejecting valid frames because of bytes from
    /// a pipelined follow-up request already sitting in `self.buf`.
    fn take_line_with(&mut self, max_request_bytes: usize) -> Result<Option<String>, ()> {
        loop {
            let Some(rel) = memchr::memchr(b'\n', &self.buf[self.scanned..]) else {
                self.scanned = self.buf.len();
                if self.buf.len() > max_request_bytes {
                    eprintln!("Closing codealong socket connection: request exceeded {max_request_bytes} bytes.");
                    return Err(());
                }
                return Ok(None);
            };
            let nl = self.scanned + rel;
            if nl + 1 > max_request_bytes {
                eprintln!("Closing codealong socket connection: request exceeded {max_request_bytes} bytes.");
                return Err(());
            }
            let mut raw: Vec<u8> = self.buf.drain(..=nl).collect();
            self.scanned = 0;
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

    /// Non-blocking read step: drains at most `max_read_per_turn` bytes into `self.buf` until one
    /// full non-empty request line is ready, the per-turn budget is reached, the socket would
    /// block, or the connection closes/errors.
    fn read_step_with(&mut self, max_request_bytes: usize, max_read_per_turn: usize) -> ReadStep {
        match self.take_line_with(max_request_bytes) {
            Ok(Some(line)) => return ReadStep::Line(line),
            Err(()) => return ReadStep::Closed,
            Ok(None) => {}
        }
        // Invariant: `self.buf` contains no `\n`, `self.scanned == self.buf.len()`, and
        // `self.buf.len() <= max_request_bytes`.
        let mut tmp = [0u8; 4096];
        let mut read_this_turn = 0usize;
        let max_read = max_read_per_turn.max(1);
        loop {
            let budget = max_read.saturating_sub(read_this_turn);
            if budget == 0 {
                return ReadStep::Yielded;
            }
            let want = tmp.len().min(budget);
            match self.stream.read(&mut tmp[..want]) {
                Ok(0) => {
                    if self.buf.is_empty() {
                        return ReadStep::Closed;
                    }
                    let raw = std::mem::take(&mut self.buf);
                    self.scanned = 0;
                    return match String::from_utf8(raw) {
                        Ok(line) if !line.trim().is_empty() => ReadStep::Line(line),
                        _ => ReadStep::Closed,
                    };
                }
                Ok(n) => {
                    read_this_turn += n;
                    let chunk = &tmp[..n];
                    if let Some(rel) = memchr::memchr(b'\n', chunk) {
                        if self.buf.len() + rel + 1 > max_request_bytes {
                            eprintln!("Closing codealong socket connection: request exceeded {max_request_bytes} bytes.");
                            return ReadStep::Closed;
                        }
                        self.buf.extend_from_slice(chunk);
                        match self.take_line_with(max_request_bytes) {
                            Ok(Some(line)) => return ReadStep::Line(line),
                            Err(()) => return ReadStep::Closed,
                            Ok(None) => {}
                        }
                    } else {
                        if self.buf.len() + n > max_request_bytes {
                            eprintln!("Closing codealong socket connection: request exceeded {max_request_bytes} bytes.");
                            return ReadStep::Closed;
                        }
                        self.buf.extend_from_slice(chunk);
                        self.scanned = self.buf.len();
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    return ReadStep::Pending { made_progress: read_this_turn > 0 };
                }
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

/// RAII reservation for one slot in the bounded `BoardAsk` wait table.
struct BoardAskSlot {
    active: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

impl BoardAskSlot {
    fn try_acquire(active: &std::sync::Arc<std::sync::atomic::AtomicUsize>, limit: usize) -> Option<Self> {
        let limit = limit.max(1);
        let mut cur = active.load(std::sync::atomic::Ordering::Acquire);
        loop {
            if cur >= limit {
                return None;
            }
            match active.compare_exchange_weak(
                cur,
                cur + 1,
                std::sync::atomic::Ordering::AcqRel,
                std::sync::atomic::Ordering::Acquire,
            ) {
                Ok(_) => return Some(Self { active: std::sync::Arc::clone(active) }),
                Err(next) => cur = next,
            }
        }
    }
}

impl Drop for BoardAskSlot {
    fn drop(&mut self) {
        self.active.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
    }
}

/// Shared state handed to request dispatch for parking bounded `BoardAsk` waits on `views::start_ask`
/// without spawning an OS thread per ask.
#[derive(Clone)]
struct BoardAsks {
    active: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    limit: usize,
    wait: Duration,
    done_tx: std::sync::mpsc::Sender<(u64, Result<Value, String>)>,
    wake: std::sync::Arc<crate::os::sock::Waker>,
}

struct WaitingBoardAsk {
    id: u64,
    conn: Conn,
    deadline: std::time::Instant,
    _slot: BoardAskSlot,
    cancel_tried: bool,
}

enum WorkerJob {
    Request(Conn, String),
    WriteReply(Conn, Reply),
}

enum Dispatch {
    Reply(Reply),
    HandedOff,
    WaitView { id: u64, deadline: std::time::Instant, slot: BoardAskSlot },
}

trait TimedWrite {
    fn write_chunk(&mut self, buf: &[u8]) -> std::io::Result<usize>;
    fn wait_writable(&mut self, timeout: Duration) -> std::io::Result<bool>;
    fn flush_out(&mut self) -> std::io::Result<()>;
}

impl TimedWrite for UnixStream {
    fn write_chunk(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.write(buf)
    }

    fn wait_writable(&mut self, timeout: Duration) -> std::io::Result<bool> {
        crate::os::sock::wait_writable(self, timeout)
    }

    fn flush_out(&mut self) -> std::io::Result<()> {
        self.flush()
    }
}

struct RestoreBlocking<'a>(&'a mut UnixStream);
impl Drop for RestoreBlocking<'_> {
    fn drop(&mut self) {
        let _ = self.0.set_nonblocking(false);
    }
}

/// Writes all of `bytes` using non-blocking chunks and readiness waits bounded by an absolute
/// `deadline`, so a slow reader making tiny partial progress cannot keep resetting a per-syscall
/// socket timeout and retain a worker past `WRITE_TIMEOUT`.
fn write_bytes_with_deadline(
    out: &mut impl TimedWrite,
    mut bytes: &[u8],
    deadline: std::time::Instant,
    mut now: impl FnMut() -> std::time::Instant,
) -> std::io::Result<()> {
    while !bytes.is_empty() {
        if deadline.saturating_duration_since(now()).is_zero() {
            return Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "timed out writing socket reply"));
        }
        match out.write_chunk(bytes) {
            Ok(0) => return Err(std::io::Error::new(std::io::ErrorKind::WriteZero, "failed to write whole socket reply")),
            Ok(n) => bytes = &bytes[n..],
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                let remaining = deadline.saturating_duration_since(now());
                if remaining.is_zero() || !out.wait_writable(remaining)? {
                    return Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "timed out writing socket reply"));
                }
            }
            Err(e) => return Err(e),
        }
    }
    out.flush_out()
}

fn write_reply_within(out: &mut UnixStream, reply: &Reply, timeout: Duration) -> std::io::Result<()> {
    let mut text = serde_json::to_string(reply).unwrap_or_else(|_| r#"{"ok":false,"error":"Couldn't encode the reply."}"#.into());
    text.push('\n');
    let deadline = std::time::Instant::now() + timeout;
    out.set_nonblocking(true)?;
    let restore = RestoreBlocking(out);
    write_bytes_with_deadline(restore.0, text.as_bytes(), deadline, std::time::Instant::now)
}

fn write_reply(out: &mut UnixStream, reply: &Reply) -> std::io::Result<()> {
    write_reply_within(out, reply, WRITE_TIMEOUT)
}

fn finish_reply(mut conn: Conn, reply: &Reply, return_tx: &std::sync::mpsc::Sender<Conn>) {
    match write_reply(&mut conn.stream, reply) {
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
}

struct IdleConfig {
    max_idle: usize,
    idle_timeout: Duration,
    max_request_bytes: usize,
    max_read_per_turn: usize,
}

impl Default for IdleConfig {
    fn default() -> Self {
        Self {
            max_idle: MAX_IDLE_CONNS,
            idle_timeout: IDLE_READ_TIMEOUT,
            max_request_bytes: MAX_REQUEST_BYTES,
            max_read_per_turn: MAX_READ_PER_TURN,
        }
    }
}

/// Multiplexes idle and keep-alive client sockets and parked `BoardAsk` waits on a single
/// non-blocking thread, handing each complete request line to `pool` without blocking workers on
/// idle reads and applying backpressure to `accept_rx` once the pool queue or idle table is full.
fn idle_loop_with(
    accept_rx: std::sync::mpsc::Receiver<UnixStream>,
    return_rx: std::sync::mpsc::Receiver<Conn>,
    board_wait_rx: std::sync::mpsc::Receiver<WaitingBoardAsk>,
    board_done_rx: std::sync::mpsc::Receiver<(u64, Result<Value, String>)>,
    pool: RpcPool<WorkerJob>,
    in_flight: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    wake_rx: crate::os::sock::WakeRx,
    config: IdleConfig,
    mut now_fn: impl FnMut() -> std::time::Instant,
    mut wait_fn: impl FnMut(&crate::os::sock::WakeRx, &[&UnixStream], Duration) -> Vec<bool>,
) {
    use std::collections::{HashMap, VecDeque};
    use std::sync::atomic::Ordering;

    let max_idle = config.max_idle.max(1);
    let mut idle: Vec<Conn> = Vec::new();
    let mut pending: Option<WorkerJob> = None;
    let mut ready_replies: VecDeque<(Conn, Reply)> = VecDeque::new();
    let mut waiting_asks: HashMap<u64, WaitingBoardAsk> = HashMap::new();
    let mut early_answers: HashMap<u64, Result<Value, String>> = HashMap::new();
    let mut accept_closed = false;
    let mut prev_tick = now_fn();
    let mut was_backed_up = false;

    loop {
        let now = now_fn();
        let dt = now.saturating_duration_since(prev_tick);
        prev_tick = now;

        // Accumulate read inactivity only while the poller was able to poll/read idle sockets
        // (never while pool backpressure paused reads).
        if !was_backed_up {
            for c in &mut idle {
                c.idle_for = c.idle_for.saturating_add(dt);
            }
        }

        // 1. Drain completed `BoardAsk` answers and newly parked `BoardAsk` connections.
        while let Ok((id, res)) = board_done_rx.try_recv() {
            if let Some(w) = waiting_asks.remove(&id) {
                ready_replies.push_back((w.conn, answered(res)));
            } else {
                early_answers.insert(id, res);
            }
        }
        while let Ok(w) = board_wait_rx.try_recv() {
            if let Some(res) = early_answers.remove(&w.id) {
                ready_replies.push_back((w.conn, answered(res)));
            } else {
                waiting_asks.insert(w.id, w);
            }
        }
        let expired_asks: Vec<u64> = waiting_asks.iter().filter(|(_, w)| now >= w.deadline).map(|(&id, _)| id).collect();
        for id in expired_asks {
            if let Some(mut w) = waiting_asks.remove(&id) {
                if !w.cancel_tried && !crate::views::cancel_ask(id) {
                    // `views::answer` already claimed this ask and is sending the answer on
                    // `board_done_rx`; wait briefly for that delivery instead of leaking it.
                    w.cancel_tried = true;
                    w.deadline = now + Duration::from_secs(1);
                    waiting_asks.insert(id, w);
                } else {
                    ready_replies.push_back((w.conn, Reply::err("Codealong's app didn't answer in time. Ask again once its main window is open.")));
                }
            }
        }

        // 2. Flush any single overflow job and completed board-ask replies into the bounded pool.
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
        while pending.is_none() {
            let Some((conn, reply)) = ready_replies.pop_front() else { break };
            match pool.try_dispatch(WorkerJob::WriteReply(conn, reply)) {
                Ok(()) => {
                    in_flight.fetch_add(1, Ordering::AcqRel);
                }
                Err(std::sync::mpsc::TrySendError::Full(job)) => {
                    pending = Some(job);
                }
                Err(std::sync::mpsc::TrySendError::Disconnected(_)) => return,
            }
        }

        // 3. Always drain keep-alive sockets returning from workers so workers never stall.
        while let Ok(mut conn) = return_rx.try_recv() {
            if conn.stream.set_nonblocking(true).is_ok() {
                conn.idle_for = Duration::ZERO;
                conn.needs_check = true;
                idle.push(conn);
            }
        }

        // 4. Admit newly accepted sockets only while the pool isn't backed up and `idle` has room.
        while !accept_closed && pending.is_none() && idle.len() < max_idle {
            match accept_rx.try_recv() {
                Ok(stream) => {
                    if stream.set_nonblocking(true).is_ok() {
                        idle.push(Conn::new(stream));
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
        //    Run reads before expiring timeouts so a socket delivering partial bytes renews its
        //    inactivity budget instead of being dropped.
        let mut any_yielded = false;
        if pending.is_none() {
            let mut i = 0;
            while i < idle.len() && pending.is_none() {
                if !idle[i].needs_check {
                    i += 1;
                    continue;
                }
                match idle[i].read_step_with(config.max_request_bytes, config.max_read_per_turn) {
                    ReadStep::Line(line) => {
                        let conn = idle.swap_remove(i);
                        if conn.stream.set_nonblocking(false).is_ok() {
                            match pool.try_dispatch(WorkerJob::Request(conn, line)) {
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
                    ReadStep::Pending { made_progress } => {
                        if made_progress {
                            idle[i].idle_for = Duration::ZERO;
                        }
                        idle[i].needs_check = false;
                        i += 1;
                    }
                    ReadStep::Yielded => {
                        idle[i].idle_for = Duration::ZERO;
                        any_yielded = true;
                        i += 1;
                    }
                    ReadStep::Closed => {
                        idle.swap_remove(i);
                    }
                }
            }
        }

        // 6. Drop idle sockets whose read inactivity budget expired (only while not backed up
        //    and not still carrying unchecked/yielded input).
        if pending.is_none() {
            idle.retain(|c| c.needs_check || c.idle_for < config.idle_timeout);
        }

        // If removing closed/dispatched sockets opened room while `accept_rx` may hold waiting
        // connections, re-run immediately before sleeping.
        if idle_was_full && idle.len() < max_idle && pending.is_none() && !accept_closed {
            was_backed_up = false;
            continue;
        }

        if accept_closed && idle.is_empty() && pending.is_none() && ready_replies.is_empty() && waiting_asks.is_empty() && in_flight.load(Ordering::Acquire) == 0 {
            if let Ok(mut conn) = return_rx.try_recv() {
                if conn.stream.set_nonblocking(true).is_ok() {
                    conn.idle_for = Duration::ZERO;
                    conn.needs_check = true;
                    idle.push(conn);
                }
                was_backed_up = false;
                continue;
            }
            if let Ok(w) = board_wait_rx.try_recv() {
                waiting_asks.insert(w.id, w);
                was_backed_up = false;
                continue;
            }
            return;
        }

        was_backed_up = pending.is_some();
        let poll_now = now_fn();
        let timeout = if any_yielded && !was_backed_up {
            Duration::ZERO
        } else {
            let idle_min = if was_backed_up {
                None
            } else {
                idle.iter().map(|c| config.idle_timeout.saturating_sub(c.idle_for)).min()
            };
            let ask_min = waiting_asks.values().map(|w| w.deadline.saturating_duration_since(poll_now)).min();
            match (idle_min, ask_min) {
                (Some(a), Some(b)) => a.min(b),
                (Some(a), None) => a,
                (None, Some(b)) => b,
                (None, None) => Duration::from_secs(1),
            }
            .min(Duration::from_secs(1))
        };

        let ready_flags = if !was_backed_up && !idle.is_empty() {
            let refs: Vec<&UnixStream> = idle.iter().map(|c| &c.stream).collect();
            wait_fn(&wake_rx, &refs, timeout)
        } else {
            let _ = wait_fn(&wake_rx, &[], timeout);
            Vec::new()
        };
        for (conn, is_ready) in idle.iter_mut().zip(ready_flags) {
            if is_ready {
                conn.needs_check = true;
            }
        }
    }
}

struct PoolConfig {
    workers: usize,
    queue: usize,
    max_idle: usize,
    max_board_asks: usize,
    board_ask_wait: Duration,
}

impl Default for PoolConfig {
    fn default() -> Self {
        Self {
            workers: RPC_WORKERS,
            queue: RPC_QUEUE,
            max_idle: MAX_IDLE_CONNS,
            max_board_asks: MAX_BOARD_ASKS,
            board_ask_wait: crate::boards::WAIT + Duration::from_secs(5),
        }
    }
}

/// Serves `listener` at `p` using a non-blocking idle connection poller feeding a bounded RPC
/// worker pool configured by `cfg`.
fn serve_with_pool_config(
    p: PathBuf,
    listener: (UnixListener, Option<(u64, u64)>),
    cfg: PoolConfig,
    answer: impl Fn(serde_json::Result<Request>, &mut UnixStream, &mut Vec<u8>, &BoardAsks) -> Dispatch + Send + Sync + 'static,
) -> Result<(), String> {
    let queue = cfg.queue.max(1);
    let (wake_tx, wake_rx) = crate::os::sock::waker().map_err(|e| format!("Couldn't create socket poller waker: {e}"))?;
    let worker_wake = std::sync::Arc::new(wake_tx.try_clone().map_err(|e| format!("Couldn't clone socket poller waker: {e}"))?);
    let in_flight = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (accept_tx, accept_rx) = std::sync::mpsc::sync_channel::<UnixStream>(queue);
    let (return_tx, return_rx) = std::sync::mpsc::channel::<Conn>();
    let (board_wait_tx, board_wait_rx) = std::sync::mpsc::channel::<WaitingBoardAsk>();
    let (board_done_tx, board_done_rx) = std::sync::mpsc::channel::<(u64, Result<Value, String>)>();
    let board_asks = BoardAsks {
        active: std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0)),
        limit: cfg.max_board_asks.max(1),
        wait: cfg.board_ask_wait,
        done_tx: board_done_tx,
        wake: std::sync::Arc::clone(&worker_wake),
    };
    let answer = std::sync::Arc::new(answer);
    let worker_in_flight = std::sync::Arc::clone(&in_flight);
    let pool = RpcPool::new(cfg.workers, queue, "socket-rpc", move |job: WorkerJob| {
        let _done = WorkerDone {
            in_flight: std::sync::Arc::clone(&worker_in_flight),
            wake: std::sync::Arc::clone(&worker_wake),
        };
        match job {
            WorkerJob::Request(mut conn, line) => match answer(serde_json::from_str(&line), &mut conn.stream, &mut conn.buf, &board_asks) {
                Dispatch::Reply(reply) => finish_reply(conn, &reply, &return_tx),
                Dispatch::HandedOff => {}
                Dispatch::WaitView { id, deadline, slot } => {
                    if board_wait_tx.send(WaitingBoardAsk { id, conn, deadline, _slot: slot, cancel_tried: false }).is_err() {
                        let _ = crate::views::cancel_ask(id);
                    }
                }
            },
            WorkerJob::WriteReply(conn, reply) => finish_reply(conn, &reply, &return_tx),
        }
    })?;
    let idle_cfg = IdleConfig { max_idle: cfg.max_idle, ..IdleConfig::default() };
    std::thread::Builder::new()
        .name("socket-idle".into())
        .spawn(move || {
            idle_loop_with(
                accept_rx,
                return_rx,
                board_wait_rx,
                board_done_rx,
                pool,
                in_flight,
                wake_rx,
                idle_cfg,
                std::time::Instant::now,
                crate::os::sock::wait_readable,
            )
        })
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
    serve_with_pool_config(p, listener, PoolConfig::default(), move |req, out, buffered, board_asks| {
        dispatch_request(&ctx, req, out, buffered, board_asks)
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
    handoff_with_log(name, out, spawn, std::io::stderr, work)
}

fn handoff_with_log<S, W: std::io::Write>(
    name: &'static str,
    out: &UnixStream,
    spawn: S,
    log: impl FnOnce() -> W + Send + 'static,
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
                let _ = writeln!(log(), "Codealong {name} thread panicked: {}", crate::carryon::panic_words(panic.as_ref()));
            }
        }),
    )
    .map_err(|e| format!("Couldn't start {name} thread: {e}"))
}

fn spawn_dedicated(name: &'static str, work: Box<dyn FnOnce() + Send + 'static>) -> std::io::Result<()> {
    std::thread::Builder::new().name(name.into()).spawn(work).map(drop)
}

fn dispatch_request(
    ctx: &Ctx,
    req: serde_json::Result<Request>,
    out: &mut UnixStream,
    buffered: &mut Vec<u8>,
    board_asks: &BoardAsks,
) -> Dispatch {
    dispatch_request_with(ctx, req, out, buffered, board_asks, spawn_dedicated)
}

fn dispatch_request_with<S>(
    ctx: &Ctx,
    req: serde_json::Result<Request>,
    out: &mut UnixStream,
    buffered: &mut Vec<u8>,
    board_asks: &BoardAsks,
    spawn: S,
) -> Dispatch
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
                Ok(()) => Dispatch::HandedOff,
                Err(e) => {
                    eprintln!("Permission ask handoff failed: {e}");
                    Dispatch::Reply(Reply::err(e))
                }
            }
        }
        Ok(Request::TerminalAsk { ask }) => {
            let engine = ctx.engine.clone();
            match handoff_with("socket-term-ask", out, spawn, move |mut dedicated| {
                hold_terminal_ask(&engine, ask, &mut dedicated);
            }) {
                Ok(()) => Dispatch::HandedOff,
                Err(e) => {
                    eprintln!("Terminal ask handoff failed: {e}");
                    Dispatch::Reply(Reply::err(e))
                }
            }
        }
        Ok(Request::TerminalAttach { terminal, cols, rows }) => {
            // By the process at the other end, before anything of the terminal is looked for.
            if let Err(why) = crate::calls::may_attach(&called_by(ctx, None, crate::os::sock::peer_pid(out))) {
                return Dispatch::Reply(Reply::err(why));
            }
            let extra = std::mem::take(buffered);
            match handoff_with("socket-attach", out, spawn, move |mut dedicated| {
                attach_terminal(&terminal, cols, rows, extra, &mut dedicated);
            }) {
                Ok(()) => Dispatch::HandedOff,
                Err(e) => {
                    eprintln!("Terminal attach handoff failed: {e}");
                    Dispatch::Reply(Reply::err(e))
                }
            }
        }
        // `BoardAsk` completes asynchronously via `views::start_ask` + `Request::ViewAnswer`
        // without spawning an OS thread per ask, keeping the connection and its buffered bytes
        // intact so follow-up/pipelined requests on the same socket continue in order.
        Ok(Request::BoardAsk { board, project, ask }) => {
            let Some(slot) = BoardAskSlot::try_acquire(&board_asks.active, board_asks.limit) else {
                return Dispatch::Reply(Reply::err("Too many board requests are waiting on Codealong's window; try again in a moment."));
            };
            let done_tx = board_asks.done_tx.clone();
            let wake = std::sync::Arc::clone(&board_asks.wake);
            match crate::views::start_ask(
                "board-ask",
                serde_json::json!({ "board": board, "project": project, "ask": ask }),
                move |id, res| {
                    let _ = done_tx.send((id, res));
                    wake.wake();
                },
            ) {
                Ok(id) => Dispatch::WaitView {
                    id,
                    deadline: std::time::Instant::now() + board_asks.wait,
                    slot,
                },
                Err(why) => Dispatch::Reply(Reply::err(why)),
            }
        }
        // By the process at the other end, which the asker can't make up, where the OS says.
        Ok(Request::Page { note, check }) => {
            Dispatch::Reply(answered(crate::paging::request(&ctx.engine, crate::os::sock::peer_pid(out), note.as_deref(), check).map_err(crate::util::words)))
        }
        Ok(Request::AccountCheck { pid, args, session_var, group, boundary }) => {
            let pid = crate::os::sock::peer_pid(out).unwrap_or(pid);
            Dispatch::Reply(answered(crate::caller::account_check_on(&ctx.engine, pid, &args, session_var.as_deref(), group.as_deref(), boundary.as_deref())))
        }
        Ok(Request::BrowserAllow) => Dispatch::Reply(answered(crate::devtools::allow::asked(&ctx.engine, crate::os::sock::peer_pid(out)))),
        Ok(Request::BrowserReach { pid }) => {
            let pid = crate::os::sock::peer_pid(out).unwrap_or(pid);
            Dispatch::Reply(answered(crate::devtools::reach::reach_on(&ctx.engine, pid)))
        }
        Ok(Request::BrowserPages { pid, session_var, instance, pages, session, call }) => {
            let pid = crate::os::sock::peer_pid(out).unwrap_or(pid);
            Dispatch::Reply(answered(crate::devtools::browser_pages_on(&ctx.engine, pid, session_var.as_deref(), &instance, pages, session.as_deref(), call.as_ref())))
        }
        Ok(Request::Subscribe { mut view }) => {
            // One of Codealong's own windows only as the server sees it, by the process at the
            // other end, never by what it says (views.rs `seen_as_app`).
            view.window = crate::views::seen_as_app(crate::os::sock::peer_pid(out), &view);
            let (engine, peers) = (ctx.engine.clone(), ctx.peers.clone());
            // The board as it is and your other devices' worktrees: what a view starts from.
            let initial = move || engine.board();
            let fallback_devices = move || crate::views::line("devices", &peers.view());
            if let Err(e) = handoff_with("socket-sub", out, spawn, move |stream| {
                crate::views::serve_with_board(stream, view, initial, fallback_devices);
            }) {
                eprintln!("View subscribe handoff failed: {e}");
            }
            Dispatch::HandedOff
        }
        Ok(Request::Call { name, args, engine, exe }) => {
            Dispatch::Reply(dispatch_call(ctx, &name, args, engine.as_deref(), exe.as_deref(), crate::os::sock::peer_pid(out)))
        }
        req => Dispatch::Reply(handle_request(ctx, req)),
    }
}

/// Dispatches a socket `Request::Call` with caller identity from `os::sock::peer_pid`, failing
/// closed (`Caller::Unverified`) whenever the OS did not supply a peer PID.
fn dispatch_call(ctx: &Ctx, name: &str, args: Value, engine: Option<&str>, exe: Option<&str>, peer_pid: Option<u32>) -> Reply {
    if let Some(engine) = engine {
        if !crate::serve::same_build(Some(engine), exe) {
            return Reply::err(FOREIGN_CALL);
        }
    }
    match crate::calls::call(&called_by(ctx, engine, peer_pid), name, args) {
        Some(answer) => answered(answer),
        None => Reply::err(format!("{UNKNOWN_REQUEST}: no call {name}")),
    }
}

/// `ctx` for what the process `peer_pid` asks, None when the OS doesn't say which it is. `engine` is
/// what this build's app says with each of its calls.
fn called_by(ctx: &Ctx, engine: Option<&str>, peer_pid: Option<u32>) -> Ctx {
    let caller = match peer_pid {
        Some(pid) if engine.is_some() && !crate::views::list().iter().any(|v| v.pid == pid) => crate::calls::Caller::Connecting(pid),
        Some(pid) => crate::calls::Caller::Pid(pid),
        None => crate::calls::Caller::Unverified,
    };
    Ctx { caller, ..ctx.clone() }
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
                prelimit_search: true,
                views: crate::views::list(),
                notices: b.notices.clone(),
            })
        }
        Request::Board => Reply::ok(engine.board()),
        Request::HygieneBoard => match engine.try_snapshot() {
            Ok((board, archived)) => Reply::ok(crate::hygiene::with_archived_snapshot(&board, &archived)),
            Err(e) => Reply::err(crate::util::words(e)),
        },
        Request::Quit => {
            // After the reply is on its way. The apps go first: one left without its server would
            // start another.
            std::thread::spawn(|| {
                std::thread::sleep(Duration::from_millis(200));
                eprintln!("Codealong's server quitting, as asked.");
                crate::search::saved_while(SEARCH_SAVE_WAIT, || crate::views::quit_all(Duration::from_secs(5), None));
                crate::call::shut_down();
                // What the listenings were in the middle of hearing is written first.
                crate::listen::shut_down();
                crate::ledger::finish_notes();
                std::process::exit(0);
            });
            Reply::ok(std::process::id())
        }
        Request::HandOver { lifelines } => {
            let hands = crate::terminals::any_running() || crate::acp::any_running();
            // After the reply is on its way, and the apps gone first, as for `Quit`.
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(200));
                crate::call::shut_down();
                crate::search::saved_while(SEARCH_SAVE_WAIT, || crate::views::quit_all(Duration::from_secs(5), None));
                crate::ledger::finish_notes();
                if hands {
                    eprintln!("Codealong's server becoming the build at its path, its terminals and agents handed over.");
                    let why = crate::serve::hand_over(lifelines);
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
                crate::call::shut_down();
                crate::search::saved_while(SEARCH_SAVE_WAIT, || ());
                crate::ledger::finish_notes();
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
        Request::Page { .. } => Reply::err("Paging requires a verified socket caller."),
        Request::AccountCheck { pid, args, session_var, group, boundary } => answered(crate::caller::account_check_on(engine, pid, &args, session_var.as_deref(), group.as_deref(), boundary.as_deref())),
        Request::BrowserPages { pid, session_var, instance, pages, session, call } => answered(crate::devtools::browser_pages_on(engine, pid, session_var.as_deref(), &instance, pages, session.as_deref(), call.as_ref())),
        Request::BrowserReach { pid } => answered(crate::devtools::reach::reach_on(engine, pid)),
        // `connection` answers it by the socket's own process; this is for an asker with none.
        Request::BrowserAllow => answered(crate::devtools::allow::asked(engine, None)),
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
                if let Some(payload) = agent_done_event(engine, &name, &key, &params, from.as_deref(), was_archived, answer) {
                    crate::views::emit("agent-done", &payload);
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

/// Builds the `agent-done` toast payload when a command marks a session done or archives sessions.
/// Includes `by` when `from` names a session on the board (live or archived), so clicking the toast
/// opens the session that did it rather than one it archived.
fn agent_done_event(
    engine: &Handle,
    name: &str,
    key: &str,
    params: &Value,
    from: Option<&str>,
    was_archived: bool,
    answer: &Value,
) -> Option<Value> {
    if name == codealong_peer::api::SESSION_DONE && answer.get("done").and_then(Value::as_bool) == Some(true) {
        let message = answer.get("message").and_then(Value::as_str).unwrap_or_default();
        let title = engine.find_session(key).map(|(_, s)| s.title).unwrap_or_default();
        let by = from.filter(|k| engine.find_session(k).is_some());
        return Some(agent_done_json(key, None, by, &title, message));
    }
    if name == crate::actions::AGENT_ARCHIVE {
        let out = serde_json::from_value::<crate::agentdone::ArchiveOutcome>(answer.clone()).ok()?;
        if !out.archived || out.changed.is_empty() {
            return None;
        }
        let keys: Vec<&str> = out.changed.iter().map(|s| s.key.as_str()).collect();
        let titles: Vec<String> = out.changed.iter().map(|s| s.title.clone()).collect();
        let by = from.and_then(|k| engine.find_session(k).map(|(_, s)| (k, s.title)));
        let first = &out.changed[0];
        let message = crate::agentdone::archive_toast_message(by.as_ref().map(|(_, t)| t.as_str()), true, &titles);
        return Some(agent_done_json(&first.key, Some(&keys), by.map(|(k, _)| k), &first.title, &message));
    }
    if name == codealong_peer::api::SESSION_ARCHIVE && !was_archived && params.get("archived").and_then(Value::as_bool) != Some(false) {
        let title = engine.find_session(key).map(|(_, s)| s.title).unwrap_or_default();
        let by = from.and_then(|k| engine.find_session(k).map(|(_, s)| (k, s.title)));
        let message = crate::agentdone::archive_toast_message(by.as_ref().map(|(_, t)| t.as_str()), true, std::slice::from_ref(&title));
        return Some(agent_done_json(key, Some(&[key]), by.map(|(k, _)| k), &title, &message));
    }
    None
}

fn agent_done_json(key: &str, keys: Option<&[&str]>, by: Option<&str>, title: &str, message: &str) -> Value {
    let mut obj = serde_json::Map::new();
    obj.insert("key".into(), Value::String(key.into()));
    if let Some(keys) = keys {
        obj.insert("keys".into(), serde_json::json!(keys));
    }
    if let Some(by) = by {
        obj.insert("by".into(), Value::String(by.into()));
    }
    obj.insert("title".into(), Value::String(title.into()));
    obj.insert("message".into(), Value::String(message.into()));
    Value::Object(obj)
}

/// Holds a hook's permission request until it's answered, by the harness whose hook it is
/// (`Adapter::hold_ask`, claude/asks.rs `hold_request`), which writes the hook its reply.
fn hold_permission_ask(engine: &Handle, hook: &Value, pid: Option<u32>, home: Option<&str>, at: Option<i64>, from: Option<u64>, out: &mut UnixStream) {
    crate::harness::all().any(|a| a.hold_ask(&|| engine.hosted_changed(), hook, pid, home, at, from, out));
}

/// Takes a batch of a reply from a harness's hook, for its adapter to tell this Mac's windows
/// what the session is writing (`Adapter::reply_shown`, claude/live.rs `shown`).
fn message_shown(hook: &Value, home: &str) {
    crate::harness::all().any(|a| a.reply_shown(hook, home));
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

    /// A server started beside one ended mid-switch takes its socket, which the system still
    /// connects to though nothing will answer, but never a fresh server's that answers, and a plain
    /// start takes neither (serve.rs `force_out`).
    #[test]
    #[cfg(unix)]
    fn a_start_beside_a_stuck_server_takes_its_socket_but_not_one_that_answers() {
        let dir = crate::fixtures::scratch("socket-taken");
        let stuck = dir.join("stuck.sock");
        let _never_accepts = UnixListener::bind(&stuck).unwrap();
        assert!(taken(&stuck, false), "a plain start leaves it");
        assert!(!taken(&stuck, true), "nothing answers on it");
        let live = dir.join("live.sock");
        let answering = UnixListener::bind(&live).unwrap();
        std::thread::spawn(move || {
            for stream in answering.incoming().flatten() {
                let mut line = String::new();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let _ = reader.read_line(&mut line);
                let _ = (&stream).write_all(b"{\"ok\":true,\"result\":{}}\n");
            }
        });
        assert!(taken(&live, true), "a fresh server answers on it");
        assert!(!taken(&dir.join("none.sock"), true));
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
        let ctx = Ctx { engine: Handle::over(crate::model::Board::default()), peers: crate::peers::Peers::new(dir.to_path_buf(), hooks), reviews: Default::default(), caller: crate::calls::Caller::User };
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
        let pages = serde_json::to_string(&Request::BrowserPages { pid: 7, session_var: None, instance: "7-1".into(), pages: vec![crate::devtools::Page { id: Some(2), url: "https://a.example.com/".into(), title: "A".into(), open: true, at: 3 }], session: None, call: None }).unwrap();
        assert_eq!(pages, r#"{"method":"browser-pages","pid":7,"sessionVar":null,"instance":"7-1","pages":[{"id":2,"url":"https://a.example.com/","title":"A","open":true,"at":3}]}"#);
        let call = Some(crate::devtools::Call { tool: "new_page".into(), arguments: serde_json::json!({ "url": "https://a.example.com/" }) });
        let found = serde_json::to_string(&Request::BrowserPages { pid: 7, session_var: None, instance: "7-1".into(), pages: vec![], session: Some("codex:codex:t".into()), call }).unwrap();
        assert_eq!(found, r#"{"method":"browser-pages","pid":7,"sessionVar":null,"instance":"7-1","pages":[],"session":"codex:codex:t","call":{"tool":"new_page","arguments":{"url":"https://a.example.com/"}}}"#);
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

        // `Status` carries live board notices and still deserializes older servers that omit it.
        let legacy: Status = serde_json::from_str(r#"{"version":"0.58.0","pid":42,"generatedAt":1,"loading":false}"#).unwrap();
        assert!(legacy.notices.is_empty());
        let with_notice = Status {
            version: "0.58.0".into(),
            pid: 42,
            notices: vec![crate::model::Notice { key: "held-messages".into(), title: "A message held for a session wasn't sent".into(), text: "Could not reach session.".into(), ..Default::default() }],
            ..Default::default()
        };
        let back: Status = serde_json::from_str(&serde_json::to_string(&with_notice).unwrap()).unwrap();
        assert_eq!(back.notices, with_notice.notices);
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
            caller: crate::calls::Caller::User,
        };
        serve_with_pool_config(
            sock.clone(),
            listener,
            PoolConfig { workers: 1, queue: 4, max_idle: 16, ..PoolConfig::default() },
            move |req, out, buffered, board_asks| dispatch_request(&ctx, req, out, buffered, board_asks),
        )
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

        // Pipeline `BoardAsk` followed immediately by `Status` on the same socket: both replies
        // must arrive in order, proving `BoardAsk` returns the connection and its buffer to the
        // idle poller rather than closing the socket.
        let ask_sock = sock.clone();
        let ask_thread = std::thread::spawn(move || {
            let mut client = UnixStream::connect(&ask_sock).unwrap();
            client.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let board_req = Request::BoardAsk {
                board: "b-1".into(),
                project: "p-1".into(),
                ask: crate::boards::Ask::Show { layout: crate::boards::Layout::Kanban },
            };
            let pipelined = format!(
                "{}\n{}\n",
                serde_json::to_string(&board_req).unwrap(),
                serde_json::to_string(&Request::Status).unwrap(),
            );
            client.write_all(pipelined.as_bytes()).unwrap();
            client.flush().unwrap();
            let mut reader = BufReader::new(client);
            let mut first = String::new();
            reader.read_line(&mut first).unwrap();
            let mut second = String::new();
            reader.read_line(&mut second).unwrap();
            let r1: Reply = serde_json::from_str(&first).unwrap();
            let r2: Reply = serde_json::from_str(&second).unwrap();
            (r1, r2)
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

        let (board_reply, status_reply) = ask_thread.join().unwrap();
        assert!(board_reply.ok && board_reply.result == Some(serde_json::json!({ "ok": "from-view" })), "{board_reply:?}");
        assert!(status_reply.ok, "{status_reply:?}");
        let status: Status = serde_json::from_value(status_reply.result.unwrap()).unwrap();
        assert_eq!(status.pid, std::process::id());

        drop(view_reader);
        crate::views::test_gone(mock_pid);
    }

    #[test]
    fn board_ask_waits_are_bounded_and_view_answer_stays_serviceable() {
        let _t = crate::views::test_turn();
        let dir = crate::fixtures::scratch("server-board-ask-bound");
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
            caller: crate::calls::Caller::User,
        };
        serve_with_pool_config(
            sock.clone(),
            listener,
            PoolConfig { workers: 1, queue: 2, max_idle: 16, max_board_asks: 2, ..PoolConfig::default() },
            move |req, out, buffered, board_asks| dispatch_request(&ctx, req, out, buffered, board_asks),
        )
        .unwrap();

        let mock_pid = 4_099_002;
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

        let make_ask = |tag: &str| Request::BoardAsk {
            board: tag.into(),
            project: "p-1".into(),
            ask: crate::boards::Ask::Show { layout: crate::boards::Layout::Kanban },
        };

        // Start 2 pending board asks, filling the bound (`max_board_asks = 2`).
        let mut ask_threads = Vec::new();
        for tag in ["b-1", "b-2"] {
            let s = sock.clone();
            let req = make_ask(tag);
            ask_threads.push(std::thread::spawn(move || ask_on(UnixStream::connect(&s).unwrap(), &req, Duration::from_secs(5))));
        }

        let mut ask_ids = Vec::new();
        while ask_ids.len() < 2 {
            let mut line = String::new();
            view_reader.read_line(&mut line).unwrap();
            let v: Value = serde_json::from_str(&line).unwrap();
            if v["event"] == "ask" && v["payload"]["ask"] == "board-ask" {
                ask_ids.push((v["payload"]["id"].as_u64().expect("ask id"), v["payload"]["payload"]["board"].as_str().unwrap().to_string()));
            }
        }

        // A 3rd concurrent BoardAsk must fail immediately with an overload error rather than
        // spawning unbounded waits or blocking the single RPC worker.
        let overflow = ask_on(UnixStream::connect(&sock).unwrap(), &make_ask("b-3"), Duration::from_secs(5));
        assert!(matches!(overflow, Some(Err(ref e)) if e.contains("Too many board requests")), "{overflow:?}");

        // ViewAnswer must remain serviceable while the board-ask limit is saturated.
        for (id, tag) in &ask_ids {
            let ans = ask_on(
                UnixStream::connect(&sock).unwrap(),
                &Request::ViewAnswer { id: *id, result: serde_json::json!({ "board": tag }), error: None },
                Duration::from_secs(5),
            );
            assert_eq!(ans, Some(Ok(Value::Null)));
        }

        let mut replies: Vec<Value> = ask_threads.into_iter().map(|t| t.join().unwrap().unwrap().unwrap()).collect();
        replies.sort_by_key(|v| v["board"].as_str().unwrap().to_string());
        assert_eq!(replies, vec![serde_json::json!({ "board": "b-1" }), serde_json::json!({ "board": "b-2" })]);

        // Once pending asks finish, slots are released and another BoardAsk succeeds.
        let s = sock.clone();
        let next_thread = std::thread::spawn(move || ask_on(UnixStream::connect(&s).unwrap(), &make_ask("b-4"), Duration::from_secs(5)));
        let next_id = loop {
            let mut line = String::new();
            view_reader.read_line(&mut line).unwrap();
            let v: Value = serde_json::from_str(&line).unwrap();
            if v["event"] == "ask" && v["payload"]["ask"] == "board-ask" {
                break v["payload"]["id"].as_u64().expect("ask id");
            }
        };
        assert_eq!(
            ask_on(
                UnixStream::connect(&sock).unwrap(),
                &Request::ViewAnswer { id: next_id, result: serde_json::json!({ "board": "b-4" }), error: None },
                Duration::from_secs(5),
            ),
            Some(Ok(Value::Null))
        );
        assert_eq!(next_thread.join().unwrap(), Some(Ok(serde_json::json!({ "board": "b-4" }))));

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
        serve_with_pool_config(
            sock.clone(),
            listener,
            PoolConfig { workers: 1, queue: 4, max_idle: 16, ..PoolConfig::default() },
            move |req, _, _, _| {
                Dispatch::Reply(match req {
                    Ok(Request::Status) => Reply::ok(h.fetch_add(1, Ordering::SeqCst) + 1),
                    Ok(_) => Reply::err("unexpected"),
                    Err(e) => Reply::err(e.to_string()),
                })
            },
        )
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
            caller: crate::calls::Caller::User,
        };
        let (wake_tx, _wake_rx) = crate::os::sock::waker().unwrap();
        let (done_tx, _done_rx) = std::sync::mpsc::channel();
        let board_asks = BoardAsks {
            active: std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            limit: MAX_BOARD_ASKS,
            wait: Duration::from_secs(5),
            done_tx,
            wake: std::sync::Arc::new(wake_tx),
        };
        let (mut server_end, _client_end) = UnixStream::pair().unwrap();
        let fail_spawn = |_: &'static str, _: Box<dyn FnOnce() + Send + 'static>| Err(std::io::Error::new(std::io::ErrorKind::WouldBlock, "thread limit"));
        let mut buf = Vec::new();
        let reply_of = |d: Dispatch| match d {
            Dispatch::Reply(r) => Some(r),
            _ => None,
        };

        let term_ask = Request::TerminalAsk {
            ask: crate::terminal::Ask { session: "claude:claude:s1".into(), command: "echo hi".into(), cwd: PathBuf::from("/tmp"), token: None },
        };
        let r_term = reply_of(dispatch_request_with(&ctx, Ok(term_ask), &mut server_end, &mut buf, &board_asks, fail_spawn)).expect("TerminalAsk error reply");
        assert!(!r_term.ok && r_term.error.as_deref().is_some_and(|e| e.contains("socket-term-ask")), "{r_term:?}");

        let perm_ask = Request::PermissionAsk { hook: serde_json::json!({}), pid: None, home: None, at: None, from: None };
        let r_perm = reply_of(dispatch_request_with(&ctx, Ok(perm_ask), &mut server_end, &mut buf, &board_asks, fail_spawn)).expect("PermissionAsk error reply");
        assert!(!r_perm.ok && r_perm.error.as_deref().is_some_and(|e| e.contains("socket-perm")), "{r_perm:?}");

        let attach = Request::TerminalAttach { terminal: "t-1".into(), cols: 80, rows: 24 };
        let r_attach = reply_of(dispatch_request_with(&ctx, Ok(attach), &mut server_end, &mut buf, &board_asks, fail_spawn)).expect("TerminalAttach error reply");
        assert!(!r_attach.ok && r_attach.error.as_deref().is_some_and(|e| e.contains("socket-attach")), "{r_attach:?}");

        let sub = Request::Subscribe { view: crate::views::Info::default() };
        assert!(matches!(dispatch_request_with(&ctx, Ok(sub), &mut server_end, &mut buf, &board_asks, fail_spawn), Dispatch::HandedOff), "Subscribe logs and closes instead of writing a Reply");

        // Verify over a real socket that a TerminalAsk handoff error produces Some(Err(..)), not None (EOF).
        let sock = dir.join("t.sock");
        let listener = listen(&sock).unwrap();
        serve_with_pool_config(
            sock.clone(),
            listener,
            PoolConfig { workers: 1, queue: 2, max_idle: 4, ..PoolConfig::default() },
            move |req, out, buffered, asks| dispatch_request_with(&ctx, req, out, buffered, asks, fail_spawn),
        )
        .unwrap();
        let req = Request::TerminalAsk {
            ask: crate::terminal::Ask { session: "claude:claude:s1".into(), command: "echo hi".into(), cwd: PathBuf::from("/tmp"), token: None },
        };
        let reply = ask_on(UnixStream::connect(&sock).unwrap(), &req, Duration::from_secs(5));
        assert!(matches!(reply, Some(Err(ref e)) if e.contains("socket-term-ask")), "{reply:?}");
    }

    #[test]
    fn conn_read_step_bounds_per_turn_bytes_and_tracks_scanned_offset() {
        let (mut writer, reader) = UnixStream::pair().unwrap();
        reader.set_nonblocking(true).unwrap();
        let mut conn = Conn::new(reader);

        // Write from a background thread since macOS AF_UNIX buffers are 8 KiB by default.
        let body = "a".repeat(20_000);
        let full = format!("{body}\n");
        let writer_thread = std::thread::spawn(move || {
            writer.write_all(full.as_bytes()).unwrap();
            writer.flush().unwrap();
        });
        let (_wake_tx, wake_rx) = crate::os::sock::waker().unwrap();

        // Reading with a 4096-byte per-turn budget must yield after each chunk instead of
        // consuming the whole request on one turn, advancing `scanned` monotonically.
        let mut yields = 0usize;
        let mut prev_len = 0usize;
        let got = loop {
            match conn.read_step_with(MAX_REQUEST_BYTES, 4096) {
                ReadStep::Yielded => {
                    yields += 1;
                    assert!(conn.buf.len() - prev_len <= 4096, "read more than per-turn budget in one turn");
                    assert_eq!(conn.scanned, conn.buf.len(), "scanned offset must avoid rescanning buffered bytes");
                    prev_len = conn.buf.len();
                }
                ReadStep::Pending { .. } => {
                    assert_eq!(conn.scanned, conn.buf.len());
                    prev_len = conn.buf.len();
                    let _ = crate::os::sock::wait_readable(&wake_rx, &[&conn.stream], Duration::from_secs(5));
                }
                ReadStep::Line(line) => break line,
                ReadStep::Closed => panic!("unexpected EOF/close before line completed"),
            }
        };
        writer_thread.join().unwrap();
        assert!(yields >= 2, "expected multiple turns for 20 KiB line, got {yields}");
        assert_eq!(got, body);
        assert_eq!(conn.scanned, 0);
    }

    #[test]
    fn conn_frame_limit_applies_to_first_frame_and_retains_pipelined_remainder() {
        // Case 1: Single read straddles a valid near-limit first frame (exactly 64 bytes with `\n`)
        // and a pipelined second frame (total 84 bytes > 64). Both frames must succeed.
        let (mut writer, reader) = UnixStream::pair().unwrap();
        reader.set_nonblocking(true).unwrap();
        let mut conn = Conn::new(reader);

        let first = "x".repeat(63);
        let second = r#"{"method":"status"}"#;
        let combined = format!("{first}\n{second}\n");
        assert!(combined.len() > 64);
        writer.write_all(combined.as_bytes()).unwrap();
        writer.flush().unwrap();

        match conn.read_step_with(64, 1024) {
            ReadStep::Line(line) => assert_eq!(line, first),
            _ => panic!("expected valid 64-byte first frame"),
        }
        match conn.read_step_with(64, 1024) {
            ReadStep::Line(line) => assert_eq!(line, second),
            _ => panic!("expected retained pipelined second frame"),
        }

        // Case 2: First frame arrives across two reads where the second read brings the final
        // bytes + `\n` of frame 1 (total 64 bytes) plus pipelined frame 2 (combined > 64).
        writer.write_all("y".repeat(60).as_bytes()).unwrap();
        writer.flush().unwrap();
        assert!(matches!(conn.read_step_with(64, 1024), ReadStep::Pending { made_progress: true }));
        writer.write_all(b"zzz\nsecond-frame\n").unwrap();
        writer.flush().unwrap();
        match conn.read_step_with(64, 1024) {
            ReadStep::Line(line) => assert_eq!(line, format!("{}zzz", "y".repeat(60))),
            _ => panic!("expected split 64-byte first frame"),
        }
        match conn.read_step_with(64, 1024) {
            ReadStep::Line(line) => assert_eq!(line, "second-frame"),
            _ => panic!("expected pipelined frame after straddling read"),
        }

        // Case 3: A first frame of 65 bytes (64 + `\n`) exceeds the 64-byte limit and closes.
        let over = format!("{}\n", "z".repeat(64));
        writer.write_all(over.as_bytes()).unwrap();
        writer.flush().unwrap();
        assert!(matches!(conn.read_step_with(64, 1024), ReadStep::Closed));
    }

    #[test]
    fn idle_timeout_renews_on_partial_read_and_pauses_during_pool_backpressure() {
        use std::sync::atomic::AtomicUsize;
        use std::sync::{mpsc, Arc, Condvar, Mutex};

        let base = std::time::Instant::now();
        let clock = Arc::new(Mutex::new(base));
        let clock_poller = Arc::clone(&clock);
        let seen_clock = Arc::new(Mutex::new(base));
        let seen_clock_now = Arc::clone(&seen_clock);
        let seen_clock_wait = Arc::clone(&seen_clock);
        let (poll_tx, poll_rx) = mpsc::channel::<(usize, usize, std::time::Instant)>();
        let (wake_tx, wake_rx) = crate::os::sock::waker().unwrap();
        let worker_wake = Arc::new(wake_tx.try_clone().unwrap());
        let in_flight = Arc::new(AtomicUsize::new(0));
        let poller_in_flight = Arc::clone(&in_flight);
        let (accept_tx, accept_rx) = mpsc::sync_channel::<UnixStream>(16);
        let (return_tx, return_rx) = mpsc::channel::<Conn>();
        let (_wait_tx, wait_rx) = mpsc::channel::<WaitingBoardAsk>();
        let (_done_tx, done_rx) = mpsc::channel::<(u64, Result<Value, String>)>();

        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        let (blocked_tx, blocked_rx) = mpsc::channel::<()>();
        let (handled_tx, handled_rx) = mpsc::channel::<String>();
        let worker_gate = Arc::clone(&gate);
        let worker_in_flight = Arc::clone(&in_flight);

        let pool = RpcPool::new(1, 1, "test-idle-clock", move |job: WorkerJob| {
            let _done = WorkerDone { in_flight: Arc::clone(&worker_in_flight), wake: Arc::clone(&worker_wake) };
            let WorkerJob::Request(conn, line) = job else { return };
            if line == "block" {
                let _ = blocked_tx.send(());
                let (lock, cv) = &*worker_gate;
                let mut open = lock.lock().unwrap();
                while !*open {
                    open = cv.wait(open).unwrap();
                }
            }
            let _ = handled_tx.send(line.clone());
            finish_reply(conn, &Reply::ok(line), &return_tx);
        })
        .unwrap();

        let poller = std::thread::spawn(move || {
            idle_loop_with(
                accept_rx,
                return_rx,
                wait_rx,
                done_rx,
                pool,
                in_flight,
                wake_rx,
                IdleConfig { max_idle: 16, idle_timeout: Duration::from_secs(60), ..IdleConfig::default() },
                move || {
                    let now = *clock_poller.lock().unwrap();
                    *seen_clock_now.lock().unwrap() = now;
                    now
                },
                move |wake, refs, timeout| {
                    let _ = poll_tx.send((
                        refs.len(),
                        poller_in_flight.load(std::sync::atomic::Ordering::Acquire),
                        *seen_clock_wait.lock().unwrap(),
                    ));
                    crate::os::sock::wait_readable(wake, refs, timeout)
                },
            );
        });

        let drain_polls = || while poll_rx.try_recv().is_ok() {};
        // Use an overall deadline (not a per-recv timeout) so repeated 1s poll ticks can never
        // loop forever if a state transition fails to reach the expected count.
        let wait_poll = |want_idle: usize, want_in_flight: Option<usize>, min_clock: std::time::Instant| {
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            let mut last = None;
            loop {
                let left = deadline.saturating_duration_since(std::time::Instant::now());
                assert!(
                    !left.is_zero(),
                    "timed out waiting for poller (want idle={want_idle}, in_flight={want_in_flight:?}, last={last:?})"
                );
                let got = poll_rx.recv_timeout(left).unwrap_or_else(|_| {
                    panic!("timed out waiting for poller (want idle={want_idle}, in_flight={want_in_flight:?}, last={last:?})")
                });
                last = Some(got);
                if got.0 == want_idle && want_in_flight.is_none_or(|w| got.1 == w) && got.2 >= min_clock {
                    return;
                }
            }
        };
        let advance_clock = |by: Duration| -> std::time::Instant {
            let mut guard = clock.lock().unwrap();
            *guard += by;
            *guard
        };

        // 1. Partial read progress renews read inactivity past the initial 60s timeout.
        let (mut client_a, server_a) = UnixStream::pair().unwrap();
        client_a.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        drain_polls();
        accept_tx.send(server_a).unwrap();
        wake_tx.wake();
        wait_poll(1, Some(0), base);

        drain_polls();
        let t50 = advance_clock(Duration::from_secs(50));
        client_a.write_all(b"part1-").unwrap();
        client_a.flush().unwrap();
        wake_tx.wake();
        // Wait for one poll at `t50`, then wake once more so `part1-` is guaranteed to have been
        // read and renewed `idle_for` before advancing to 90s total.
        wait_poll(1, Some(0), t50);
        wake_tx.wake();
        wait_poll(1, Some(0), t50);

        // Advance another 40s (90s total since admission > 60s, but only 40s since partial read).
        let t90 = advance_clock(Duration::from_secs(40));
        client_a.write_all(b"part2\n").unwrap();
        client_a.flush().unwrap();
        assert_eq!(handled_rx.recv_timeout(Duration::from_secs(5)), Ok("part1-part2".to_string()));
        let mut line = String::new();
        BufReader::new(&client_a).read_line(&mut line).unwrap();
        assert!(line.contains("part1-part2"), "{line}");
        drain_polls();
        drop(client_a);
        wake_tx.wake();
        wait_poll(0, Some(0), t90);
        wake_tx.wake();
        wait_poll(0, Some(0), t90);

        // 2. Time spent waiting for worker pool capacity does not expire an idle connection
        //    (nor discard a request already waiting in its socket).
        let (mut client_b, server_b) = UnixStream::pair().unwrap();
        client_b.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        drain_polls();
        accept_tx.send(server_b).unwrap();
        wake_tx.wake();
        wait_poll(1, Some(0), t90);

        // Spend 30s of normal idle time before pool saturation begins.
        drain_polls();
        let t120 = advance_clock(Duration::from_secs(30));
        wake_tx.wake();
        wait_poll(1, Some(0), t120);

        // Saturate 1 worker + 1 queue slot + 1 pending overflow job so `idle_loop` stops reading.
        let mut blockers = Vec::new();
        drain_polls();
        for _ in 0..3 {
            let (mut c, s) = UnixStream::pair().unwrap();
            c.write_all(b"block\n").unwrap();
            c.flush().unwrap();
            accept_tx.send(s).unwrap();
            blockers.push(c);
        }
        wake_tx.wake();
        blocked_rx.recv_timeout(Duration::from_secs(5)).expect("worker blocked");
        // Poller passes `&[]` to `wait_fn` once `pending.is_some()` backs up reads.
        wait_poll(0, None, t120);

        // Queue a request on `client_b` and advance virtual clock 120s (> 60s timeout) while backed up.
        drain_polls();
        client_b.write_all(b"after-backpressure\n").unwrap();
        client_b.flush().unwrap();
        let t240 = advance_clock(Duration::from_secs(120));
        wake_tx.wake();
        wait_poll(0, None, t240);

        // Unblock the pool; `client_b` must still be alive and its waiting request must succeed.
        {
            let (lock, cv) = &*gate;
            *lock.lock().unwrap() = true;
            cv.notify_all();
        }
        let mut seen = Vec::new();
        for _ in 0..4 {
            seen.push(handled_rx.recv_timeout(Duration::from_secs(5)).expect("request handled after backpressure"));
        }
        assert!(seen.iter().any(|s| s == "after-backpressure"), "{seen:?}");
        let mut b_reply = String::new();
        BufReader::new(&client_b).read_line(&mut b_reply).unwrap();
        assert!(b_reply.contains("after-backpressure"), "{b_reply}");
        drain_polls();
        drop(client_b);
        drop(blockers);
        wake_tx.wake();
        wait_poll(0, Some(0), t240);
        wake_tx.wake();
        wait_poll(0, Some(0), t240);

        // 3. A genuinely silent socket with available pool capacity still expires after 60s.
        let (mut client_c, server_c) = UnixStream::pair().unwrap();
        client_c.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        drain_polls();
        accept_tx.send(server_c).unwrap();
        wake_tx.wake();
        wait_poll(1, Some(0), t240);

        drain_polls();
        let t301 = advance_clock(Duration::from_secs(61));
        wake_tx.wake();
        wait_poll(0, Some(0), t301);
        assert_eq!(client_c.read(&mut [0u8; 1]).unwrap(), 0, "silent idle socket must close on timeout");

        drop(accept_tx);
        wake_tx.wake();
        poller.join().unwrap();
    }

    #[test]
    fn write_bytes_enforces_absolute_deadline_across_partial_writes() {
        struct SlowSink<'a> {
            clock: &'a std::cell::Cell<std::time::Instant>,
            step: Duration,
            chunk: usize,
            would_block_next: bool,
            waits: Vec<Duration>,
            written: Vec<u8>,
        }
        impl TimedWrite for SlowSink<'_> {
            fn write_chunk(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                if self.would_block_next {
                    self.would_block_next = false;
                    return Err(std::io::Error::new(std::io::ErrorKind::WouldBlock, "buffer full"));
                }
                let n = buf.len().min(self.chunk);
                self.written.extend_from_slice(&buf[..n]);
                self.would_block_next = true;
                Ok(n)
            }
            fn wait_writable(&mut self, timeout: Duration) -> std::io::Result<bool> {
                self.waits.push(timeout);
                self.clock.set(self.clock.get() + self.step);
                Ok(true)
            }
            fn flush_out(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }

        let start = std::time::Instant::now();
        let clock = std::cell::Cell::new(start);
        let mut sink = SlowSink {
            clock: &clock,
            step: Duration::from_secs(3),
            chunk: 4,
            would_block_next: false,
            waits: Vec::new(),
            written: Vec::new(),
        };
        let deadline = start + Duration::from_secs(10);
        let payload = b"0123456789abcdefghij";
        let err = write_bytes_with_deadline(&mut sink, payload, deadline, || clock.get()).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::TimedOut);
        assert_eq!(
            sink.waits,
            vec![Duration::from_secs(10), Duration::from_secs(7), Duration::from_secs(4), Duration::from_secs(1)],
            "each wait after a partial write must shrink to the remaining absolute deadline"
        );
        assert_eq!(sink.written.len(), 16, "must stop once absolute deadline elapses without issuing a 5th write");
    }

    #[test]
    fn write_reply_applies_bounded_write_timeout() {
        let (mut server_end, client_end) = UnixStream::pair().unwrap();
        write_reply(&mut server_end, &Reply::ok("pong")).unwrap();
        let mut line = String::new();
        BufReader::new(client_end).read_line(&mut line).unwrap();
        let reply: Reply = serde_json::from_str(&line).unwrap();
        assert!(reply.ok && reply.result == Some(Value::String("pong".into())));

        // A slow reader making tiny partial progress still times out at the absolute per-reply
        // deadline rather than extending the write indefinitely.
        let (mut slow_server, mut slow_client) = UnixStream::pair().unwrap();
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop_reader = std::sync::Arc::clone(&stop);
        let reader_thread = std::thread::spawn(move || {
            let mut buf = [0u8; 256];
            while !stop_reader.load(std::sync::atomic::Ordering::Relaxed) {
                match slow_client.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => std::thread::sleep(Duration::from_millis(15)),
                }
            }
        });
        let big = Reply::ok("x".repeat(4 * 1024 * 1024));
        let err = write_reply_within(&mut slow_server, &big, Duration::from_millis(60)).unwrap_err();
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        drop(slow_server);
        let _ = reader_thread.join();
        assert_eq!(err.kind(), std::io::ErrorKind::TimedOut, "expected absolute-deadline timeout on slow trickle reader, got {err:?}");
    }

    #[test]
    fn legacy_search_and_elsewhere_requests_match_calls_dispatch() {
        let dir = crate::fixtures::scratch("server-legacy-calls");
        let hooks = crate::peers::Hooks { snapshot: Box::new(Default::default), answer: Box::new(|_, _, _| Err("no".into())), emit: Box::new(|_| {}), side: Box::new(|_| {}) };
        let ctx = Ctx { engine: Handle::over(crate::model::Board::default()), peers: crate::peers::Peers::new(dir.to_path_buf(), hooks), reviews: Default::default(), caller: crate::calls::Caller::User };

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
        let ctx = Ctx { engine: Handle::over(crate::model::Board::default()), peers: crate::peers::Peers::new(dir.to_path_buf(), hooks), reviews: Default::default(), caller: crate::calls::Caller::User };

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

    #[test]
    fn rpc_pool_and_handoff_survive_broken_stderr_when_logging_panic() {
        use std::sync::{
            atomic::{AtomicUsize, Ordering},
            mpsc, Arc,
        };

        struct BrokenPipe(Arc<AtomicUsize>);
        impl std::io::Write for BrokenPipe {
            fn write(&mut self, _buf: &[u8]) -> std::io::Result<usize> {
                self.0.fetch_add(1, Ordering::SeqCst);
                Err(std::io::Error::new(std::io::ErrorKind::BrokenPipe, "stderr closed"))
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Err(std::io::Error::new(std::io::ErrorKind::BrokenPipe, "stderr closed"))
            }
        }

        // 1. RpcPool: worker catches panic, writes to failing log sink without unwinding, and
        //    stays alive to serve the next job on a 1-worker pool.
        let pool_writes = Arc::new(AtomicUsize::new(0));
        let log_writes = Arc::clone(&pool_writes);
        let (done_tx, done_rx) = mpsc::channel();
        let pool = RpcPool::new_with_log(
            1,
            2,
            "test-broken-log",
            move || BrokenPipe(Arc::clone(&log_writes)),
            move |n: usize| {
                if n == 0 {
                    panic!("simulated worker panic");
                }
                let _ = done_tx.send(n);
            },
        )
        .unwrap();
        pool.dispatch(0).unwrap();
        pool.dispatch(99).unwrap();
        assert_eq!(done_rx.recv_timeout(Duration::from_secs(5)), Ok(99));
        assert!(pool_writes.load(Ordering::SeqCst) >= 1, "worker panic must exercise broken log sink");

        // 2. handoff_with_log: dedicated closure catches panic and writes to failing log sink
        //    without panicking back out of the thread entrypoint.
        let (a, _b) = UnixStream::pair().unwrap();
        let handoff_writes = Arc::new(AtomicUsize::new(0));
        let log_writes = Arc::clone(&handoff_writes);
        let mut ran: Option<Box<dyn FnOnce() + Send + 'static>> = None;
        handoff_with_log(
            "test-handoff-broken-log",
            &a,
            |_name, task| {
                ran = Some(task);
                Ok(())
            },
            move || BrokenPipe(Arc::clone(&log_writes)),
            |_stream| panic!("simulated handoff panic"),
        )
        .unwrap();
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(ran.take().unwrap()));
        assert!(res.is_ok(), "broken log writer in handoff_with_log must not unwind");
        assert!(handoff_writes.load(Ordering::SeqCst) >= 1, "handoff panic must exercise broken log sink");
    }

    #[test]
    fn hygiene_board_returns_error_when_published_lock_is_poisoned() {
        let engine = crate::engine::Handle::over(crate::model::Board::default());
        engine.poison_published_for_tests();
        assert!(engine.try_snapshot().is_err());
        let ctx = crate::calls::Ctx {
            engine,
            peers: crate::peers::Peers::for_tests(),
            reviews: std::sync::Arc::new(std::sync::Mutex::new(crate::autoreview::Reviewer::default())),
            caller: crate::calls::Caller::User,
        };
        let reply = handle_request_for_tests(&ctx, Request::HygieneBoard);
        assert!(!reply.ok, "poisoned published lock must not return an empty ready HygieneBoard");
        assert!(reply.error.as_deref().unwrap_or("").contains("poisoned"), "{reply:?}");
    }

    #[test]
    fn socket_attach_bot_session_rejects_peer_pid_belonging_to_a_live_agent_session() {
        let mut agent = crate::fixtures::session("claude:claude:bot-session");
        agent.live = true;
        agent.pid = Some(std::process::id());
        let victim = crate::fixtures::session("claude:claude:victim");
        let bot = crate::bots::Item {
            bot: crate::bots::Bot { id: "b-1".into(), slug: "sec".into(), name: "Security".into(), account: "claude".into(), ..Default::default() },
            session: Some(agent.key.clone()),
            ..Default::default()
        };
        let board = crate::model::Board {
            lanes: vec![crate::fixtures::lane("/r/app", vec![agent, victim.clone()])],
            bots: vec![bot],
            ..crate::model::Board::default()
        };
        let (handle, seen) = Handle::for_tests_attaching(board);
        let ctx = crate::calls::Ctx {
            engine: handle.clone(),
            peers: crate::peers::Peers::for_tests(),
            reviews: Default::default(),
            caller: crate::calls::Caller::User,
        };
        let (wake_tx, _wake_rx) = crate::os::sock::waker().unwrap();
        let (done_tx, _done_rx) = std::sync::mpsc::channel();
        let board_asks = BoardAsks {
            active: std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            limit: MAX_BOARD_ASKS,
            wait: Duration::from_secs(5),
            done_tx,
            wake: std::sync::Arc::new(wake_tx),
        };
        let (mut server_end, _client_end) = UnixStream::pair().unwrap();
        assert_eq!(crate::os::sock::peer_pid(&server_end), Some(std::process::id()));
        let mut buf = Vec::new();
        let args = serde_json::json!({ "bot": "b-1", "session": victim.key, "note": "Adopt", "wake": true });
        let req = Request::call("attach_bot_session", args.clone());
        let reply = match dispatch_request(&ctx, Ok(req), &mut server_end, &mut buf, &board_asks) {
            Dispatch::Reply(r) => r,
            _ => panic!("expected synchronous reply"),
        };
        assert!(!reply.ok, "agent socket caller must be refused: {reply:?}");
        assert!(reply.error.as_deref().unwrap_or("").contains("Only your user"), "{reply:?}");
        assert_eq!(seen.lock().unwrap().bot_helper(&victim.key), None);
        assert!(handle.board().bots[0].attached.is_empty());

        // Missing peer PID (e.g., getsockopt/WSAIoctl error) fails closed instead of keeping Caller::User.
        let unverified = dispatch_call(&ctx, "attach_bot_session", args, None, None, None);
        assert!(!unverified.ok, "missing peer PID must fail closed: {unverified:?}");
        assert!(unverified.error.as_deref().unwrap_or("").contains("Couldn't verify caller process"), "{unverified:?}");
        assert_eq!(seen.lock().unwrap().bot_helper(&victim.key), None);
        assert!(handle.board().bots[0].attached.is_empty());
    }

    /// A bot's ask's merge is asked for only by Codealong's own window (calls/who.rs `app_only`): not
    /// by an agent's session, a script or a schedule's shell check on this machine, nor a caller
    /// whose process can't be told.
    #[test]
    fn a_bots_merge_is_asked_for_only_by_codealongs_own_window() {
        let mut agent = crate::fixtures::session("claude:claude:bot-session");
        agent.live = true;
        agent.pid = Some(std::process::id());
        let ctx = |board: crate::model::Board| crate::calls::Ctx { engine: Handle::over(board), peers: crate::peers::Peers::for_tests(), reviews: Default::default(), caller: crate::calls::Caller::User };
        let args = serde_json::json!({ "bot": "release", "ask": "ask-1", "head": "1a2b3c4d" });
        // This test's own process, connected as no app's view: a script on this machine.
        let plain = ctx(crate::model::Board::default());
        let script = dispatch_call(&plain, "bot_merge", args.clone(), None, None, Some(std::process::id()));
        assert!(!script.ok && script.error.as_deref().unwrap_or("").contains("merged only by your click"), "{script:?}");
        // An agent's session.
        let with_agent = ctx(crate::model::Board { lanes: vec![crate::fixtures::lane("/r/app", vec![agent])], ..Default::default() });
        let by_agent = dispatch_call(&with_agent, "bot_merge", args.clone(), None, None, Some(std::process::id()));
        assert!(!by_agent.ok && by_agent.error.as_deref().unwrap_or("").contains("merged only by your click"), "{by_agent:?}");
        let unverified = dispatch_call(&plain, "bot_merge", args, None, None, None);
        assert!(!unverified.ok && unverified.error.as_deref().unwrap_or("").contains("Couldn't verify caller process"), "{unverified:?}");

        // Same for a bot's ask's archive choice (local or linked): only Codealong's own window.
        for arch_args in [
            serde_json::json!({ "bot": "watch", "ask": "ask-a", "keys": ["claude:claude:s1"] }),
            serde_json::json!({ "bot": "@mini:watch", "ask": "ask-a", "keys": ["claude:claude:s1"] }),
        ] {
            let script = dispatch_call(&plain, "bot_archive", arch_args.clone(), None, None, Some(std::process::id()));
            assert!(!script.ok && script.error.as_deref().unwrap_or("").contains("archived only by your click"), "{script:?}");
            let by_agent = dispatch_call(&with_agent, "bot_archive", arch_args.clone(), None, None, Some(std::process::id()));
            assert!(!by_agent.ok && by_agent.error.as_deref().unwrap_or("").contains("archived only by your click"), "{by_agent:?}");
            let unverified = dispatch_call(&plain, "bot_archive", arch_args, None, None, None);
            assert!(!unverified.ok && unverified.error.as_deref().unwrap_or("").contains("Couldn't verify caller process"), "{unverified:?}");
        }
    }

    /// `codealong terminal attach` shows a terminal in your own, by the process that asks: one in an
    /// agent's session is turned down before a terminal is looked for, and any other goes on to it.
    #[test]
    fn a_terminal_is_attached_to_from_its_users_own_process() {
        let agent = crate::model::Session { live: true, pid: Some(std::process::id()), ..crate::fixtures::session("claude:claude:agent") };
        let with_agent = crate::model::Board { lanes: vec![crate::fixtures::lane("/r/app", vec![agent])], ..Default::default() };
        let (wake_tx, _wake_rx) = crate::os::sock::waker().unwrap();
        let (done_tx, _done_rx) = std::sync::mpsc::channel();
        let board_asks = BoardAsks { active: Default::default(), limit: MAX_BOARD_ASKS, wait: Duration::from_secs(5), done_tx, wake: std::sync::Arc::new(wake_tx) };
        let attach = |board: crate::model::Board| {
            let ctx = Ctx { engine: Handle::over(board), peers: crate::peers::Peers::for_tests(), reviews: Default::default(), caller: crate::calls::Caller::User };
            let (mut server_end, client) = UnixStream::pair().unwrap();
            client.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let req = Request::TerminalAttach { terminal: "t-gone".into(), cols: 80, rows: 24 };
            match dispatch_request(&ctx, Ok(req), &mut server_end, &mut Vec::new(), &board_asks) {
                Dispatch::Reply(r) => (false, r),
                _ => {
                    let mut line = String::new();
                    BufReader::new(client).read_line(&mut line).unwrap();
                    (true, serde_json::from_str::<Reply>(&line).unwrap())
                }
            }
        };
        let (looked, by_agent) = attach(with_agent);
        assert!(!looked && !by_agent.ok && by_agent.error.as_deref().unwrap_or("").contains("in their own terminal"), "{by_agent:?}");
        let (looked, by_you) = attach(Default::default());
        assert!(looked && !by_you.ok && !by_you.error.as_deref().unwrap_or("").contains("in their own terminal"), "{by_you:?}");
    }

    /// The app's own call for what only a window does, in the moment the server doesn't have it as
    /// a view (the server started again, or let it go for falling behind), isn't done, and is
    /// answered in words the app sends it again on (view.rs `turned_away`); once its view is
    /// connected, it goes on. Nothing else is told so, and what anyone may ask is done either way.
    #[test]
    fn the_apps_call_before_its_view_is_connected_is_one_to_send_again() {
        let _t = crate::views::test_turn();
        let ctx = Ctx { engine: Handle::over(crate::model::Board::default()), peers: crate::peers::Peers::for_tests(), reviews: Default::default(), caller: crate::calls::Caller::User };
        let app = crate::procs::parent_pid(std::process::id()).expect("the test's runner");
        let exe = crate::serve::this_binary().map(|p| p.to_string_lossy().into_owned());
        let args = serde_json::json!({ "key": "claude:claude:gone", "text": "hi" });
        let sent = |engine: Option<&str>| dispatch_call(&ctx, "send_to_session", args.clone(), engine, exe.as_deref(), Some(app)).error.expect("no such session");
        assert_eq!(sent(Some(crate::serve::ENGINE)), NOT_CONNECTED);
        let refused = sent(None);
        assert!(refused.contains("for Codealong's windows"), "{refused}");
        let devices = dispatch_call(&ctx, "devices", serde_json::json!({}), Some(crate::serve::ENGINE), exe.as_deref(), Some(app));
        assert!(devices.ok, "{devices:?}");

        let (server, client) = UnixStream::pair().unwrap();
        std::thread::spawn(move || crate::views::serve(server, crate::views::Info { pid: app, since: 1, window: true, ..Default::default() }, Vec::new));
        let until = std::time::Instant::now() + Duration::from_secs(5);
        while !crate::views::is_window(app) && std::time::Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
        let got = sent(Some(crate::serve::ENGINE));
        assert!(got != NOT_CONNECTED && got != refused, "{got}");
        drop(client);
        crate::views::test_gone(app);
    }

    /// A process that subscribes as a view naming another process (here this test, naming its
    /// runner, which is there as an app is) isn't taken for one of Codealong's own windows: the
    /// server goes by the process at the other end (views.rs `seen_as_app`). A call from the process
    /// it named is still held to what anything else may do: deny, not allow.
    #[test]
    fn subscribing_as_another_process_makes_nothing_a_window() {
        let _t = crate::views::test_turn();
        let dir = crate::fixtures::scratch("server-subscribe-as-another");
        let sock = dir.join("t.sock");
        let listener = listen(&sock).unwrap();
        let ctx = Ctx { engine: Handle::over(crate::model::Board::default()), peers: crate::peers::Peers::for_tests(), reviews: Default::default(), caller: crate::calls::Caller::User };
        let served = ctx.clone();
        serve_with_pool_config(sock.clone(), listener, PoolConfig { workers: 2, queue: 4, max_idle: 16, ..PoolConfig::default() }, move |req, out, buffered, board_asks| {
            dispatch_request(&served, req, out, buffered, board_asks)
        })
        .unwrap();

        let named = crate::procs::parent_pid(std::process::id()).expect("the test's runner");
        let mut view = UnixStream::connect(&sock).unwrap();
        view.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let sub = Request::Subscribe { view: crate::views::Info { pid: named, since: 1, engine: crate::serve::ENGINE.into(), exe: crate::serve::this_binary().map(|p| p.to_string_lossy().into_owned()), ..Default::default() } };
        writeln!(view, "{}", serde_json::to_string(&sub).unwrap()).unwrap();
        let mut first = String::new();
        BufReader::new(view.try_clone().unwrap()).read_line(&mut first).unwrap();
        assert!(first.contains("\"event\":\"board\""), "{first}");
        let held = crate::views::list().into_iter().find(|v| v.pid == named).expect("the view is served");
        assert!(!held.window, "{held:?}");

        let args = serde_json::json!({ "key": "claude:claude:gone", "id": "ask-1", "answer": "allow", "answers": null, "message": null });
        let allow = dispatch_call(&ctx, "session_answer", args, None, None, Some(named));
        assert!(!allow.ok && allow.error.as_deref().unwrap_or("").contains("can only deny"), "{allow:?}");
        drop(view);
        crate::views::test_gone(named);
    }

    /// The merge box's acts are asked for only by Codealong's own window (calls/who.rs `app_only`): not
    /// by an agent's session, a script or a schedule's shell check on this machine, nor a caller
    /// whose process can't be told. Refused before GitHub is asked anything.
    #[test]
    fn the_merge_box_acts_only_for_codealongs_own_window() {
        let mut agent = crate::fixtures::session("claude:claude:agent");
        agent.live = true;
        agent.pid = Some(std::process::id());
        let ctx = |board: crate::model::Board| crate::calls::Ctx { engine: Handle::over(board), peers: crate::peers::Peers::for_tests(), reviews: Default::default(), caller: crate::calls::Caller::User };
        let args = serde_json::json!({ "repo": "northwind/web", "number": 12, "id": "PR_12", "op": { "op": "merge", "method": "squash", "head": "1a2b3c4d" }, "done": null, "endHelpers": null, "keepHelpers": null });
        crate::procs::stand_in::set(Some(Box::new(|program, _, _, _| panic!("{program} was run for a caller that may not merge"))));
        let refused = |reply: &Reply, why: &str| !reply.ok && reply.error.as_deref().unwrap_or("").contains(why);
        // This test's own process, connected as no app's view: a script on this machine.
        let plain = ctx(crate::model::Board::default());
        let script = dispatch_call(&plain, "merge_pr", args.clone(), None, None, Some(std::process::id()));
        assert!(refused(&script, "only for your click in Codealong's own window"), "{script:?}");
        // An agent's session.
        let with_agent = ctx(crate::model::Board { lanes: vec![crate::fixtures::lane("/r/app", vec![agent])], ..Default::default() });
        let by_agent = dispatch_call(&with_agent, "merge_pr", args.clone(), None, None, Some(std::process::id()));
        assert!(refused(&by_agent, "only for your click in Codealong's own window"), "{by_agent:?}");
        let unverified = dispatch_call(&plain, "merge_pr", args, None, None, None);
        assert!(refused(&unverified, "Couldn't verify caller process"), "{unverified:?}");
        crate::procs::stand_in::set(None);
    }

    #[test]
    fn agent_done_event_includes_acting_session_key_when_known() {
        let mut parent = crate::fixtures::session("claude:a:parent");
        parent.title = "Astra 6.3 Usage Verification".into();
        parent.archived = false;
        let mut child = crate::fixtures::session("claude:a:child");
        child.title = "Word OK response".into();
        child.archived = true;
        let lane = crate::fixtures::lane("/tmp/repo", vec![parent, child]);
        let board = crate::model::Board { lanes: vec![lane], ..crate::model::Board::default() };
        let (handle, _) = Handle::for_tests_attaching(board);

        let done = agent_done_event(
            &handle,
            codealong_peer::api::SESSION_DONE,
            "claude:a:child",
            &serde_json::json!({}),
            Some("claude:a:parent"),
            false,
            &serde_json::json!({ "done": true, "message": "“Astra 6.3 Usage Verification” marked “Word OK response” done: it's archived." }),
        )
        .expect("done payload");
        assert_eq!(done["key"], "claude:a:child");
        assert_eq!(done["by"], "claude:a:parent");
        assert_eq!(done["title"], "Word OK response");

        let batch_answer = serde_json::to_value(crate::agentdone::ArchiveOutcome {
            archived: true,
            changed: vec![
                crate::agentdone::ArchivedSession { key: "claude:a:child".into(), title: "Word OK response".into(), kept_in_harness: None, cleaned_up: None },
                crate::agentdone::ArchivedSession { key: "claude:a:other".into(), title: "Other".into(), kept_in_harness: None, cleaned_up: None },
            ],
            already: vec![],
            kept: vec![],
            message: String::new(),
        })
        .unwrap();
        let batch = agent_done_event(&handle, crate::actions::AGENT_ARCHIVE, "", &serde_json::json!({}), Some("claude:a:parent"), false, &batch_answer).expect("batch payload");
        assert_eq!(batch["by"], "claude:a:parent");
        assert_eq!(batch["keys"], serde_json::json!(["claude:a:child", "claude:a:other"]));
        assert_eq!(batch["message"], "“Astra 6.3 Usage Verification” archived 2 sessions.");

        let external = agent_done_event(&handle, codealong_peer::api::SESSION_ARCHIVE, "claude:a:child", &serde_json::json!({ "archived": true }), None, false, &serde_json::json!({}))
            .expect("archive payload");
        assert!(external.get("by").is_none());
        assert_eq!(external["key"], "claude:a:child");
        assert_eq!(external["message"], "Archived “Word OK response”.");

        // Unknown `from` key is omitted so the toast never tries to jump to a nonexistent session.
        let unknown_from = agent_done_event(
            &handle,
            codealong_peer::api::SESSION_ARCHIVE,
            "claude:a:child",
            &serde_json::json!({ "archived": true }),
            Some("claude:a:missing"),
            false,
            &serde_json::json!({}),
        )
        .expect("archive payload with unknown from");
        assert!(unknown_from.get("by").is_none());
    }

    #[test]
    fn status_request_returns_active_board_notices() {
        let notice = crate::model::Notice {
            key: "held-messages".into(),
            title: "A message held for a session wasn't sent".into(),
            text: "A message from Codealong for “Watcher” wasn't sent.".into(),
            ..Default::default()
        };
        let board = crate::model::Board { notices: vec![notice.clone()], ..Default::default() };
        let ctx = Ctx { engine: Handle::over(board), peers: crate::peers::Peers::for_tests(), reviews: Default::default(), caller: crate::calls::Caller::User };
        let reply = handle_request_for_tests(&ctx, Request::Status);
        assert!(reply.ok, "{reply:?}");
        let status: Status = serde_json::from_value(reply.result.unwrap()).unwrap();
        assert_eq!(status.notices, vec![notice]);
    }
}
