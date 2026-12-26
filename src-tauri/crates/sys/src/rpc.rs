//! A child process that speaks JSON lines: one JSON message a line on its stdin, one a line on
//! its stdout. Codex's app-server (codex/appserver.rs), the Agent Client Protocol adapters (acp.rs)
//! and a side conversation's copy of a session (side.rs) are such processes, and each goes
//! through here: one way to start the process, read its lines on a thread, give an answer to
//! the request that asked for it, say what its stderr last said when it stops, and kill and
//! reap it.
//!
//! Most of them speak JSON-RPC (`request`, `notify`, `respond`, `refuse`). Claude Code's
//! stream-json doesn't, so a line can also be written as it is (`send`), and every line that
//! isn't the answer to a request made here goes to the function the client was started with:
//! notifications, what the child asks of us, and the answers to requests a caller numbered
//! itself (a side conversation's `Dialect` is lines in and lines out, so that it's tested
//! without a process).

use std::collections::{HashMap, VecDeque};
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::os::procs::{self, Fd, Wrote};

/// How many of the child's last stderr lines are kept.
const TAIL: usize = 5;

/// How long the child's last stderr lines are waited for once its stdout has ended. The two end
/// together when the process exits, but they're read on two threads, and something the child
/// started can hold its stderr open for good.
const LAST_WORDS: Duration = Duration::from_millis(250);

/// How long a line that takes no answer (`send`, `notify`, `respond`, `refuse`) may wait for the
/// child to take it. Its input is a pipe that holds 64 KB: a child that leaves that unread this
/// long has stopped reading.
const WRITE_TIMEOUT: Duration = Duration::from_secs(10);

/// How often a write the child isn't taking looks again, and looks whether the client is ending.
const TICK: Duration = Duration::from_millis(50);

/// How often the stdout reader wakes to check whether the server is handing the client over.
const READ_TICK: Duration = Duration::from_millis(25);

/// How long `Client::hand_over` waits for the stdout reader to stop and return its pipe.
const HAND_OVER_WAIT: Duration = Duration::from_secs(2);

/// Who Codealong says it is to a child that asks (`clientInfo`, in Codex's app-server protocol
/// and the Agent Client Protocol alike).
pub fn client_info() -> Value {
    json!({ "name": "codealong", "title": "Codealong", "version": crate::APP_VERSION })
}

/// A request as a line: what `Link::request` writes, for a caller that numbers its own.
pub fn request_line(id: impl Into<Value>, method: &str, params: Value) -> Value {
    let mut line = note_line(method, params);
    line["id"] = id.into();
    line
}

/// A notification as a line. One with nothing to say (null) has no `params`.
pub fn note_line(method: &str, params: Value) -> Value {
    match params {
        Value::Null => json!({ "method": method }),
        params => json!({ "method": method, "params": params }),
    }
}

/// Where the child's stderr goes.
pub enum Stderr {
    /// Appended to a file.
    Log(std::fs::File),
    /// Read, and its last few lines kept to say why the child stopped.
    Tail,
}

/// How the lines written by `request`, `notify`, `respond` and `refuse` are marked.
#[derive(Clone, Copy, PartialEq)]
pub enum Wire {
    /// As they are: Codex's app-server leaves the version out.
    Bare,
    /// With `"jsonrpc": "2.0"`, as the Agent Client Protocol has them.
    JsonRpc2,
}

/// What the child wrote that isn't the answer to a `request`.
pub enum Heard<'a> {
    /// A line of JSON: a notification, something it asks of us (answer with `respond` or
    /// `refuse`), or anything else.
    Line(&'a Value),
    /// Its output ended: the process stopped, or is about to. With its last stderr lines, the
    /// latest last, where they were kept (`Stderr::Tail`).
    Closed(&'a [String]),
}

/// Why a request has no answer.
#[derive(Debug)]
pub enum Failure {
    /// None came in the time given, or the child didn't take the request in it. The client
    /// carries on; an answer that comes later goes where the other lines go.
    Timeout,
    /// The child's output ended first. With its last stderr lines, as `Heard::Closed` has them.
    Closed(Vec<String>),
    /// The child answered with an error: its `error` object.
    Refused(Value),
    /// The request couldn't be written.
    Write(io::Error),
}

pub type Answer = std::result::Result<Value, Failure>;

/// How the child process is owned: spawned here (grouped for full-tree cleanup via `spawn_grouped`,
/// or ungrouped for direct-child-only shutdown via `spawn`), taken over from the server's previous
/// build via `ProcessTree`, retaining only its Windows Job Object handle after the leader was
/// reaped, or handed out to the next build so dropping `Client` leaves it running.
enum Owner {
    Child {
        child: Child,
        group: Option<procs::Group>,
    },
    Handed(procs::ProcessTree),
    GroupOnly(procs::Group),
    HandedOut,
}

fn owns_group(pid: u32) -> bool {
    pid > 1 && procs::group_of(pid) == Some(pid) && procs::group_of(std::process::id()) != Some(pid)
}

impl Owner {
    fn owns_group(&self, pid: u32) -> bool {
        match self {
            Owner::Child { group: Some(_), .. } | Owner::GroupOnly(_) => true,
            Owner::Child { group: None, .. } => owns_group(pid),
            Owner::Handed(tree) => tree.own_group(),
            Owner::HandedOut => false,
        }
    }

    /// The watcher that ends the child's group should this process go (`procs::Lifeline`).
    fn lifeline(&mut self) -> Option<&mut procs::Lifeline> {
        match self {
            Owner::Child { group: Some(g), .. } => g.lifeline(),
            Owner::Handed(tree) => tree.lifeline(),
            Owner::Child { group: None, .. } | Owner::GroupOnly(_) | Owner::HandedOut => None,
        }
    }

    /// Takes on a watcher a server hand-over passed on with the child. One that has none to
    /// watch, its child gone or handed on, is told to go, leaving the group be.
    fn keep_lifeline(&mut self, mut lifeline: procs::Lifeline) {
        match self {
            Owner::Child { group: Some(g), .. } => g.keep_lifeline(lifeline),
            Owner::Handed(tree) => tree.keep_lifeline(lifeline),
            Owner::Child { group: None, .. } | Owner::GroupOnly(_) | Owner::HandedOut => lifeline.release(),
        }
    }

    fn export_cleanup_state(&self, pid: u32, workers_verified: &AtomicBool) -> procs::CleanupState {
        let verified = workers_verified.load(Ordering::SeqCst);
        let mut state = match self {
            Owner::Child { group: Some(g), .. } | Owner::GroupOnly(g) => g.export_state(),
            Owner::Child { group: None, .. } => procs::CleanupState { pid, own_group: owns_group(pid), escaped_procs: Vec::new(), incomplete: true },
            Owner::Handed(tree) => tree.export_state(),
            Owner::HandedOut => procs::CleanupState { pid: 0, own_group: false, escaped_procs: Vec::new(), incomplete: false },
        };
        if !verified {
            state.incomplete = true;
        }
        state
    }

    fn capture_descendants(&mut self, workers_verified: &AtomicBool) {
        match self {
            Owner::Child { group: Some(g), .. } => {
                g.capture_descendants();
                if !g.workers_verified() {
                    workers_verified.store(false, Ordering::SeqCst);
                }
            }
            Owner::Child { group: None, .. } => {
                workers_verified.store(false, Ordering::SeqCst);
            }
            Owner::Handed(tree) => {
                tree.capture_once();
                if !tree.workers_verified() {
                    workers_verified.store(false, Ordering::SeqCst);
                }
            }
            Owner::GroupOnly(_) | Owner::HandedOut => {}
        }
    }

    fn kill(&mut self, workers_verified: &AtomicBool) {
        match self {
            Owner::Child { child, group: Some(g) } => {
                g.kill(child);
                if !g.workers_verified() {
                    workers_verified.store(false, Ordering::SeqCst);
                }
            }
            Owner::Child { child, group: None } => {
                workers_verified.store(false, Ordering::SeqCst);
                let _ = child.kill();
            }
            Owner::Handed(tree) => {
                let pid = tree.pid();
                let _ = tree.kill_tree(|| procs::signal(pid, procs::Signal::Kill).is_ok());
                if !tree.workers_verified() {
                    workers_verified.store(false, Ordering::SeqCst);
                }
            }
            Owner::GroupOnly(g) => g.kill_group(),
            Owner::HandedOut => {}
        }
    }

    fn try_reaped(&mut self, workers_verified: &AtomicBool) -> bool {
        match self {
            Owner::Child { child, group } => {
                if let Some(g) = group {
                    match g.try_reap_child(child) {
                        procs::GroupReap::Pending => false,
                        procs::GroupReap::Reaped => {
                            if !g.workers_verified() {
                                workers_verified.store(false, Ordering::SeqCst);
                            }
                            *self = Owner::HandedOut;
                            true
                        }
                        procs::GroupReap::GroupOnly => {
                            let g = group.take().expect("group present");
                            *self = Owner::GroupOnly(g);
                            false
                        }
                    }
                } else {
                    workers_verified.store(false, Ordering::SeqCst);
                    if matches!(child.try_wait(), Ok(Some(_))) {
                        *self = Owner::HandedOut;
                        true
                    } else {
                        false
                    }
                }
            }
            Owner::Handed(tree) => {
                let pid = tree.pid();
                let done = tree.try_reap_tree(|| procs::try_reap(pid));
                if !tree.workers_verified() {
                    workers_verified.store(false, Ordering::SeqCst);
                }
                if done {
                    *self = Owner::HandedOut;
                }
                done
            }
            Owner::GroupOnly(g) => {
                if g.any_alive() {
                    false
                } else {
                    if !g.workers_verified() {
                        workers_verified.store(false, Ordering::SeqCst);
                    }
                    *self = Owner::HandedOut;
                    true
                }
            }
            Owner::HandedOut => true,
        }
    }

    /// Waits up to `timeout` for the child, its owned group, and any verified descendants to
    /// terminate and be reaped. Returns `true` only once confirmed gone (transitioning to
    /// `HandedOut`); on timeout, retains ownership (keeping the POSIX zombie leader un-reaped so
    /// its PGID stays kernel-pinned) and returns `false`.
    fn wait_within(&mut self, timeout: Duration, workers_verified: &AtomicBool) -> bool {
        let until = Instant::now() + timeout;
        loop {
            if self.try_reaped(workers_verified) {
                return true;
            }
            if Instant::now() >= until {
                return false;
            }
            self.kill(workers_verified);
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

/// A running child's open pipes and JSON-RPC state, frozen for `serve.rs::hand_over` to pass
/// across an exec (`Client::hand_over`, `Client::from_handed`).
pub struct Handed {
    pub pid: u32,
    pub own_group: bool,
    pub escaped_procs: Vec<(u32, u64)>,
    pub verification_incomplete: bool,
    pub stdin_fd: Fd,
    pub stdout_fd: Fd,
    /// The watcher that ends the child's group should the server go (`procs::Lifeline`), and a
    /// copy of its pipe's writing end, for the next build to take on (`Client::keep_lifeline`):
    /// 0 and -1 for a child with none.
    pub watcher: u32,
    pub lifeline_fd: Fd,
    pub next_id: u64,
    pub pending_ids: Vec<u64>,
    pub unread: Vec<u8>,
}

struct StdinState {
    /// None once the client is ended, handed over, or a line was given up on half written; also
    /// temporarily `None` while `busy` is true (owned by the active `StdinGuard`).
    pipe: Option<File>,
    busy: bool,
    closed: bool,
}

/// Coordinates exclusive access to a child's stdin pipe while allowing callers with a deadline to
/// give up if another writer holds the pipe (e.g. an ordinary prompt writing to a stalled adapter).
struct StdinGate {
    state: Mutex<StdinState>,
    free: Condvar,
}

struct StdinGuard<'a> {
    gate: &'a StdinGate,
    pipe: Option<File>,
}

impl StdinGuard<'_> {
    fn pipe_mut(&mut self) -> &mut File {
        self.pipe.as_mut().expect("active stdin guard owns pipe")
    }

    fn discard(&mut self) {
        self.pipe.take();
    }
}

impl Drop for StdinGuard<'_> {
    fn drop(&mut self) {
        let mut s = lock(&self.gate.state);
        if let Some(pipe) = self.pipe.take() {
            if !s.closed {
                s.pipe = Some(pipe);
            }
        } else {
            s.closed = true;
        }
        s.busy = false;
        self.gate.free.notify_all();
    }
}

enum TryAcquire {
    Busy,
    Closed,
}

impl StdinGate {
    fn new(pipe: File) -> Self {
        Self { state: Mutex::new(StdinState { pipe: Some(pipe), busy: false, closed: false }), free: Condvar::new() }
    }

    fn try_acquire(&self, ending: &AtomicBool) -> std::result::Result<StdinGuard<'_>, TryAcquire> {
        if ending.load(Ordering::SeqCst) {
            return Err(TryAcquire::Closed);
        }
        let mut s = lock(&self.state);
        if s.closed || ending.load(Ordering::SeqCst) {
            return Err(TryAcquire::Closed);
        }
        if s.busy {
            return Err(TryAcquire::Busy);
        }
        let Some(pipe) = s.pipe.take() else { return Err(TryAcquire::Closed) };
        s.busy = true;
        Ok(StdinGuard { gate: self, pipe: Some(pipe) })
    }

    /// Waits without taking ownership until stdin is idle and open, returning `false` on close or
    /// deadline expiry. Used by `hand_over_within` while the stdout reader is resumed.
    fn wait_idle(&self, deadline: Instant, ending: &AtomicBool) -> bool {
        let mut s = lock(&self.state);
        while s.busy {
            if s.closed || ending.load(Ordering::SeqCst) {
                return false;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            s = self.free.wait_timeout(s, left.min(TICK)).unwrap_or_else(|e| e.into_inner()).0;
        }
        !s.closed && !ending.load(Ordering::SeqCst) && s.pipe.is_some()
    }

    fn acquire(&self, deadline: Option<Instant>, ending: &AtomicBool) -> io::Result<StdinGuard<'_>> {
        let closed_err = || io::Error::new(io::ErrorKind::BrokenPipe, "its input is closed");
        let timeout_err = || io::Error::new(io::ErrorKind::TimedOut, "it isn't reading its input");
        if ending.load(Ordering::SeqCst) {
            return Err(closed_err());
        }
        if deadline.is_some_and(|d| Instant::now() >= d) {
            return Err(timeout_err());
        }
        let mut s = lock(&self.state);
        while s.busy {
            if s.closed || ending.load(Ordering::SeqCst) {
                return Err(closed_err());
            }
            if let Some(d) = deadline {
                let left = d.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return Err(timeout_err());
                }
                s = self.free.wait_timeout(s, left.min(TICK)).unwrap_or_else(|e| e.into_inner()).0;
            } else {
                s = self.free.wait_timeout(s, TICK).unwrap_or_else(|e| e.into_inner()).0;
            }
        }
        if s.closed || ending.load(Ordering::SeqCst) {
            return Err(closed_err());
        }
        if deadline.is_some_and(|d| Instant::now() >= d) {
            return Err(timeout_err());
        }
        let Some(pipe) = s.pipe.take() else { return Err(closed_err()) };
        s.busy = true;
        Ok(StdinGuard { gate: self, pipe: Some(pipe) })
    }

    fn close(&self) {
        let mut s = lock(&self.state);
        s.closed = true;
        s.pipe.take();
        self.free.notify_all();
    }
}

/// Mutual-exclusion handshake between `Client::hand_over` and the stdout reader thread:
/// - `hand_over` requests a pause WITHOUT holding stdin so any in-progress reader callback calling
///   `link.respond` can finish first.
/// - The reader parks in `Paused(stdout, unread)` until `hand_over` either commits (`Committed`,
///   after acquiring stdin and dup'ing both pipes) or aborts (`Resume(stdout, unread)`, so the
///   reader resumes its loop and never drops stdout or strands `waiting`).
enum HandOverState {
    Idle,
    Requested,
    /// Permanent stop requested for a skipped adapter ahead of `exec` (`stop_reader`): once set,
    /// the reader exits immediately before dispatching any further buffered or new lines and never
    /// resets back to `Idle`.
    StopRequested,
    Paused(File, Vec<u8>),
    Committing,
    Committed,
    Resume(File, Vec<u8>),
    Closed,
}

struct HandOverSlot {
    state: Mutex<HandOverState>,
    cv: Condvar,
    #[cfg(test)]
    before_accept_hook: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    #[cfg(test)]
    after_claim_hook: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    #[cfg(test)]
    after_remove_hook: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    #[cfg(test)]
    on_claim_timeout_hook: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl HandOverSlot {
    fn new() -> Self {
        Self {
            state: Mutex::new(HandOverState::Idle),
            cv: Condvar::new(),
            #[cfg(test)]
            before_accept_hook: Mutex::new(None),
            #[cfg(test)]
            after_claim_hook: Mutex::new(None),
            #[cfg(test)]
            after_remove_hook: Mutex::new(None),
            #[cfg(test)]
            on_claim_timeout_hook: Mutex::new(None),
        }
    }
}

/// Synchronous callback invoked on the stdout reader thread right after a request's answer (or
/// stream-close `Failure::Closed`) is claimed and before the ID leaves `waiting` or the waiter
/// wakes up. Must be fast and never acquire locks above leaf state.
pub type AnswerHook = Box<dyn FnOnce(&Answer) + Send>;

struct Waiter {
    tx: Option<Sender<Answer>>,
    on_answer: Option<AnswerHook>,
}

/// The way to a child: what writes to it. The function a client is started with gets one, to
/// answer what the child asks.
pub struct Link {
    pid: u32,
    wire: Wire,
    stdin: StdinGate,
    child: Mutex<Owner>,
    next: AtomicU64,
    /// The requests waiting for an answer, by id. None once the child's output has ended.
    waiting: Mutex<Option<HashMap<u64, Waiter>>>,
    tail: Arc<Mutex<VecDeque<String>>>,
    ending: AtomicBool,
    handed_out: AtomicBool,
    rejected_hand_over: AtomicBool,
    terminated: AtomicBool,
    workers_verified: AtomicBool,
    reaper_spawned: AtomicBool,
    handing_over: AtomicBool,
    hand_over_slot: HandOverSlot,
    #[cfg(test)]
    hand_over_resumes: std::sync::atomic::AtomicUsize,
    #[cfg(any(test, feature = "in-tests"))]
    fail_next_abort: AtomicBool,
    #[cfg(any(test, feature = "in-tests"))]
    hold_reaper: AtomicBool,
    #[cfg(any(test, feature = "in-tests"))]
    after_discard_stdin_hook: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

/// A child process and the way to it. Dropping it kills the process and reaps it (unless handed
/// over to the next build via `Client::hand_over`).
pub struct Client {
    link: Arc<Link>,
}

impl std::ops::Deref for Client {
    type Target = Link;
    fn deref(&self) -> &Link {
        &self.link
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        finish(&self.link, Duration::ZERO);
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn spawn_reader(
    reader: Arc<Link>,
    mut stdout: File,
    initial: Vec<u8>,
    said: Option<Receiver<()>>,
    mut on: impl FnMut(&Link, Heard<'_>) + Send + 'static,
) {
    std::thread::spawn(move || {
        let mut buf = initial;
        let mut chunk = [0u8; 8192];
        let mut dispatch = |raw: &[u8]| -> bool {
            let trimmed = raw.strip_suffix(b"\r").unwrap_or(raw);
            let text = String::from_utf8_lossy(trimmed);
            let Ok(msg) = serde_json::from_str::<Value>(&text) else { return false };
            #[cfg(test)]
            if let Some(hook) = lock(&reader.hand_over_slot.before_accept_hook).take() {
                hook();
            }
            enum Accepted {
                Stopped,
                Answer(Option<Sender<Answer>>, Answer),
                Event,
            }
            // Synchronize reply acceptance with `stop_reader`'s `StopRequested` under
            // `hand_over_slot.state`, claiming BOTH `tx` and `on_answer` atomically while leaving
            // `id` in `waiting` until `on_answer` publishes the disposition, so neither
            // `abort_with_pause` nor rollback draining can observe a conflicting or `Uncertain`
            // outcome for an accepted reply.
            let accepted = {
                let mut slot = lock(&reader.hand_over_slot.state);
                if matches!(*slot, HandOverState::StopRequested) {
                    *slot = HandOverState::Committed;
                    reader.hand_over_slot.cv.notify_all();
                    Accepted::Stopped
                } else if let Some((id, tx, on_answer)) = reader.claim_answer(&msg) {
                    let ans = match msg.get("error") {
                        Some(e) => Err(Failure::Refused(e.clone())),
                        None => Ok(msg.get("result").cloned().unwrap_or(Value::Null)),
                    };
                    if let Some(cb) = on_answer {
                        cb(&ans);
                    }
                    #[cfg(test)]
                    if let Some(hook) = lock(&reader.hand_over_slot.after_claim_hook).take() {
                        hook();
                    }
                    let _ = lock(&reader.waiting).as_mut().and_then(|w| w.remove(&id));
                    Accepted::Answer(tx, ans)
                } else {
                    Accepted::Event
                }
            };
            match accepted {
                Accepted::Stopped => return true,
                Accepted::Answer(tx, ans) => {
                    #[cfg(test)]
                    if let Some(hook) = lock(&reader.hand_over_slot.after_remove_hook).take() {
                        hook();
                    }
                    if let Some(tx) = tx {
                        let _ = tx.send(ans);
                    }
                }
                Accepted::Event => on(&reader, Heard::Line(&msg)),
            }
            false
        };
        let stop_now = || {
            if !reader.handing_over.load(Ordering::SeqCst) {
                return false;
            }
            let mut slot = lock(&reader.hand_over_slot.state);
            if matches!(*slot, HandOverState::StopRequested) {
                *slot = HandOverState::Committed;
                reader.hand_over_slot.cv.notify_all();
                return true;
            }
            false
        };
        let handed = 'read: loop {
            while let Some(nl) = buf.iter().position(|&b| b == b'\n') {
                if stop_now() {
                    break 'read true;
                }
                let line: Vec<u8> = buf.drain(..=nl).collect();
                if dispatch(&line[..line.len() - 1]) {
                    break 'read true;
                }
            }
            if stop_now() {
                break 'read true;
            }
            if reader.handing_over.load(Ordering::SeqCst) {
                let mut slot = lock(&reader.hand_over_slot.state);
                if matches!(*slot, HandOverState::StopRequested) {
                    *slot = HandOverState::Committed;
                    reader.hand_over_slot.cv.notify_all();
                    break 'read true;
                }
                if matches!(*slot, HandOverState::Requested) {
                    *slot = HandOverState::Paused(stdout, std::mem::take(&mut buf));
                    reader.hand_over_slot.cv.notify_all();
                    let resumed = loop {
                        match std::mem::replace(&mut *slot, HandOverState::Idle) {
                            HandOverState::Committed => {
                                *slot = HandOverState::Committed;
                                break None;
                            }
                            HandOverState::Resume(s, b) => {
                                reader.handing_over.store(false, Ordering::SeqCst);
                                #[cfg(test)]
                                reader.hand_over_resumes.fetch_add(1, Ordering::SeqCst);
                                reader.hand_over_slot.cv.notify_all();
                                break Some((s, b));
                            }
                            other => {
                                *slot = other;
                                slot = reader.hand_over_slot.cv.wait(slot).unwrap_or_else(|e| e.into_inner());
                            }
                        }
                    };
                    drop(slot);
                    match resumed {
                        Some((s, b)) => {
                            stdout = s;
                            buf = b;
                            continue;
                        }
                        None => break 'read true,
                    }
                }
            }
            if !procs::readable_within(&stdout, READ_TICK) {
                continue;
            }
            match stdout.read(&mut chunk) {
                Ok(0) => {
                    if stop_now() {
                        break 'read true;
                    }
                    if !buf.is_empty() && dispatch(&buf) {
                        break 'read true;
                    }
                    buf.clear();
                    break 'read false;
                }
                Ok(n) => buf.extend_from_slice(&chunk[..n]),
                Err(e) if e.kind() == io::ErrorKind::Interrupted || e.kind() == io::ErrorKind::WouldBlock => continue,
                Err(_) => break 'read false,
            }
        };
        if handed {
            return;
        }
        // Wake any handover waiter immediately if EOF raced with `Client::hand_over` or `stop_reader`.
        {
            let mut slot = lock(&reader.hand_over_slot.state);
            if matches!(*slot, HandOverState::StopRequested) {
                *slot = HandOverState::Committed;
                reader.hand_over_slot.cv.notify_all();
                return;
            }
            *slot = HandOverState::Closed;
            reader.hand_over_slot.cv.notify_all();
        }
        if let Some(said) = said {
            let _ = said.recv_timeout(LAST_WORDS);
        }
        let last = reader.last_words();
        // Taken under the lock a request starts waiting under, so none waits from here on
        // for an answer that can't come.
        let waiting = lock(&reader.waiting).take();
        for waiter in waiting.into_iter().flat_map(HashMap::into_values) {
            let ans = Err(Failure::Closed(last.clone()));
            if let Some(cb) = waiter.on_answer {
                cb(&ans);
            }
            if let Some(tx) = waiter.tx {
                let _ = tx.send(ans);
            }
        }
        on(&reader, Heard::Closed(&last));
    });
}

impl Client {
    /// Starts `cmd` with its stdin and stdout as pipes and reads its lines on a thread of their
    /// own. `on` runs there for each line that isn't an answer to a `request`, in order, and a
    /// last time when the output ends: it mustn't call `request`, whose answer that thread reads.
    pub fn spawn(cmd: Command, stderr: Stderr, wire: Wire, on: impl FnMut(&Link, Heard<'_>) + Send + 'static) -> io::Result<Client> {
        Self::spawn_inner(cmd, stderr, wire, false, on)
    }

    /// As `spawn`, putting the child in its own process group (POSIX) or Windows Job Object
    /// (`own_group` + `Group::attach`, which resumes the suspended Windows child immediately after
    /// job assignment) so `abort()` and `Drop` terminate and verify the entire worker tree.
    pub fn spawn_grouped(cmd: Command, stderr: Stderr, wire: Wire, on: impl FnMut(&Link, Heard<'_>) + Send + 'static) -> io::Result<Client> {
        Self::spawn_inner(cmd, stderr, wire, true, on)
    }

    fn spawn_inner(mut cmd: Command, stderr: Stderr, wire: Wire, grouped: bool, on: impl FnMut(&Link, Heard<'_>) + Send + 'static) -> io::Result<Client> {
        if grouped {
            procs::own_group(&mut cmd);
        }
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(match stderr {
            Stderr::Log(file) => Stdio::from(file),
            Stderr::Tail => Stdio::piped(),
        });
        let mut child = crate::os::procs::spawn(&mut cmd)?;
        let mut group = if grouped { Some(procs::Group::attach_kill_on_close(&mut child)?) } else { None };
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            if let Some(g) = group.as_mut() {
                g.kill(&mut child);
            } else {
                let _ = child.kill();
            }
            let _ = child.wait();
            return Err(io::Error::other("the process has no pipes"));
        };
        let (stdin, stdout) = (procs::pipe_in_from_child(stdin), procs::pipe_out_from_child(stdout));
        let stderr = child.stderr.take();
        // Written without blocking, so a child that stops reading holds a write only as long as
        // its deadline, and never past the client's end (`Link::write`); stdout is also nonblocking
        // so the reader can stop cleanly for server hand-over.
        crate::procs::nonblocking(&stdin);
        crate::procs::nonblocking(&stdout);
        let pid = child.id();
        let tail = Arc::new(Mutex::new(VecDeque::new()));
        let link = Arc::new(Link {
            pid,
            wire,
            stdin: StdinGate::new(stdin),
            child: Mutex::new(Owner::Child { child, group }),
            next: AtomicU64::new(1),
            waiting: Mutex::new(Some(HashMap::new())),
            tail: tail.clone(),
            ending: AtomicBool::new(false),
            handed_out: AtomicBool::new(false),
            rejected_hand_over: AtomicBool::new(false),
            terminated: AtomicBool::new(false),
            workers_verified: AtomicBool::new(grouped),
            reaper_spawned: AtomicBool::new(false),
            handing_over: AtomicBool::new(false),
            hand_over_slot: HandOverSlot::new(),
            #[cfg(test)]
            hand_over_resumes: std::sync::atomic::AtomicUsize::new(0),
            #[cfg(any(test, feature = "in-tests"))]
            fail_next_abort: AtomicBool::new(false),
            #[cfg(any(test, feature = "in-tests"))]
            hold_reaper: AtomicBool::new(false),
            #[cfg(any(test, feature = "in-tests"))]
            after_discard_stdin_hook: Mutex::new(None),
        });
        // Ends when stderr does, which the reader below waits for.
        let said = stderr.map(|stderr| {
            let (done, said) = channel::<()>();
            std::thread::spawn(move || {
                for line in BufReader::new(stderr).split(b'\n').map_while(std::result::Result::ok) {
                    let line = String::from_utf8_lossy(&line);
                    if line.trim().is_empty() {
                        continue;
                    }
                    let mut tail = lock(&tail);
                    if tail.len() == TAIL {
                        tail.pop_front();
                    }
                    tail.push_back(line.trim().to_string());
                }
                drop(done);
            });
            said
        });
        spawn_reader(link.clone(), stdout, Vec::new(), said, on);
        Ok(Client { link })
    }

    /// Re-attaches to a running child handed across an exec (`hand_over`): pre-registers every
    /// `pending_ids` waiter before starting the stdout reader so responses already sitting in the
    /// pipe or in `unread` are delivered to their callers.
    ///
    /// # Safety
    ///
    /// `stdin_fd` and `stdout_fd` are open pipe descriptors owned exclusively by the caller.
    #[allow(clippy::too_many_arguments)]
    pub unsafe fn from_handed(
        pid: u32,
        stdin_fd: Fd,
        stdout_fd: Fd,
        next_id: u64,
        pending_ids: &[u64],
        unread: Vec<u8>,
        wire: Wire,
        on: impl FnMut(&Link, Heard<'_>) + Send + 'static,
    ) -> io::Result<(Client, HashMap<u64, Receiver<Answer>>)> {
        // SAFETY: caller upholds the same fd ownership contract.
        unsafe { Self::from_handed_watched(pid, false, stdin_fd, stdout_fd, next_id, pending_ids, unread, wire, HashMap::new(), on) }
    }

    /// As `from_handed`, carrying the `handed_own_group` bit recorded at spawn/handover (so an
    /// exited leader zombie on macOS whose `getpgid` fails still kills and tracks its owned group)
    /// and installing synchronous `AnswerHook` callbacks on selected `pending_ids` before the
    /// stdout reader starts.
    ///
    /// # Safety
    ///
    /// `stdin_fd` and `stdout_fd` are open pipe descriptors owned exclusively by the caller.
    #[allow(clippy::too_many_arguments)]
    pub unsafe fn from_handed_watched(
        pid: u32,
        handed_own_group: bool,
        stdin_fd: Fd,
        stdout_fd: Fd,
        next_id: u64,
        pending_ids: &[u64],
        unread: Vec<u8>,
        wire: Wire,
        hooks: HashMap<u64, AnswerHook>,
        on: impl FnMut(&Link, Heard<'_>) + Send + 'static,
    ) -> io::Result<(Client, HashMap<u64, Receiver<Answer>>)> {
        let cleanup = procs::CleanupState { pid, own_group: handed_own_group, escaped_procs: Vec::new(), incomplete: false };
        // SAFETY: caller upholds the same fd ownership contract.
        unsafe { Self::from_handed_with_cleanup(cleanup, stdin_fd, stdout_fd, next_id, pending_ids, unread, wire, hooks, on) }
    }

    /// As `from_handed_watched`, preserving previously captured `escaped_procs` and
    /// `incomplete` verification state onto the reattached `Owner::Handed(ProcessTree)` so
    /// reparented workers and incomplete verification survive reattachment, abort, and subsequent
    /// handovers without marking `captured = true` prematurely for future descendants.
    ///
    /// # Safety
    ///
    /// `stdin_fd` and `stdout_fd` are open pipe descriptors owned exclusively by the caller.
    #[allow(clippy::too_many_arguments)]
    pub unsafe fn from_handed_with_cleanup(
        cleanup: procs::CleanupState,
        stdin_fd: Fd,
        stdout_fd: Fd,
        next_id: u64,
        pending_ids: &[u64],
        unread: Vec<u8>,
        wire: Wire,
        mut hooks: HashMap<u64, AnswerHook>,
        on: impl FnMut(&Link, Heard<'_>) + Send + 'static,
    ) -> io::Result<(Client, HashMap<u64, Receiver<Answer>>)> {
        // SAFETY: caller guarantees unique ownership of both descriptors.
        let stdin = unsafe { procs::pipe_from_handed(stdin_fd) }?;
        let stdout = match unsafe { procs::pipe_from_handed(stdout_fd) } {
            Ok(out) => out,
            Err(e) => {
                drop(stdin);
                return Err(e);
            }
        };
        crate::procs::nonblocking(&stdin);
        crate::procs::nonblocking(&stdout);
        let mut waiting = HashMap::with_capacity(pending_ids.len());
        let mut receivers = HashMap::with_capacity(pending_ids.len());
        for &id in pending_ids {
            let (tx, rx) = channel();
            waiting.insert(id, Waiter { tx: Some(tx), on_answer: hooks.remove(&id) });
            receivers.insert(id, rx);
        }
        let pid = cleanup.pid;
        let own_group = pid > 1 && procs::group_of(std::process::id()) != Some(pid) && (cleanup.own_group || owns_group(pid));
        let mut tree = procs::ProcessTree::new(pid, own_group);
        tree.seed_escaped(&cleanup.escaped_procs, cleanup.incomplete);
        if pid <= 1 && (!cleanup.escaped_procs.is_empty() || cleanup.incomplete) {
            tree.drop_leader();
        }
        let verified = tree.workers_verified();
        let link = Arc::new(Link {
            pid,
            wire,
            stdin: StdinGate::new(stdin),
            child: Mutex::new(Owner::Handed(tree)),
            next: AtomicU64::new(next_id.max(1)),
            waiting: Mutex::new(Some(waiting)),
            tail: Arc::new(Mutex::new(VecDeque::new())),
            ending: AtomicBool::new(false),
            handed_out: AtomicBool::new(false),
            rejected_hand_over: AtomicBool::new(false),
            terminated: AtomicBool::new(false),
            workers_verified: AtomicBool::new(verified),
            reaper_spawned: AtomicBool::new(false),
            handing_over: AtomicBool::new(false),
            hand_over_slot: HandOverSlot::new(),
            #[cfg(test)]
            hand_over_resumes: std::sync::atomic::AtomicUsize::new(0),
            #[cfg(any(test, feature = "in-tests"))]
            fail_next_abort: AtomicBool::new(false),
            #[cfg(any(test, feature = "in-tests"))]
            hold_reaper: AtomicBool::new(false),
            #[cfg(any(test, feature = "in-tests"))]
            after_discard_stdin_hook: Mutex::new(None),
        });
        spawn_reader(link.clone(), stdout, unread, None, on);
        Ok((Client { link }, receivers))
    }

    /// Freezes this client for a server hand-over: asks the stdout reader to pause (without holding
    /// stdin so any in-progress reader callback calling `link.respond` can finish first), then
    /// acquires stdin and dups both pipes as close-on-exec descriptors. If any step times out or
    /// fails, the reader is resumed with its `(stdout, unread)` intact so no pending request is
    /// ever stranded. On success, disarms `Drop` so the child keeps running across `exec` while
    /// pending `waiting` senders stay parked until `exec` replaces the process.
    pub fn hand_over(&self) -> Option<Handed> {
        self.hand_over_within(HAND_OVER_WAIT, false)
    }

    fn hand_over_within(&self, wait: Duration, abort_after_pause: bool) -> Option<Handed> {
        if !procs::supports_pipe_handover() || self.is_closed() || self.ending.load(Ordering::SeqCst) {
            return None;
        }
        let deadline = Instant::now() + wait;
        let resume_reader = |stdout: File, unread: Vec<u8>| {
            let mut slot = lock(&self.hand_over_slot.state);
            *slot = HandOverState::Resume(stdout, unread);
            self.hand_over_slot.cv.notify_all();
        };
        let (stdout, unread, mut stdin_guard) = loop {
            let (stdout, unread) = {
                let mut slot = lock(&self.hand_over_slot.state);
                while matches!(*slot, HandOverState::Resume(_, _)) {
                    let left = deadline.saturating_duration_since(Instant::now());
                    if left.is_zero() || self.ending.load(Ordering::SeqCst) {
                        return None;
                    }
                    slot = self.hand_over_slot.cv.wait_timeout(slot, left.min(TICK)).unwrap_or_else(|e| e.into_inner()).0;
                }
                if !matches!(*slot, HandOverState::Idle) {
                    return None;
                }
                *slot = HandOverState::Requested;
                self.handing_over.store(true, Ordering::SeqCst);
                loop {
                    match std::mem::replace(&mut *slot, HandOverState::Idle) {
                        HandOverState::Paused(stdout, unread) => {
                            if abort_after_pause {
                                *slot = HandOverState::Resume(stdout, unread);
                                self.hand_over_slot.cv.notify_all();
                                return None;
                            }
                            *slot = HandOverState::Committing;
                            break (stdout, unread);
                        }
                        HandOverState::Closed => {
                            *slot = HandOverState::Closed;
                            self.handing_over.store(false, Ordering::SeqCst);
                            return None;
                        }
                        HandOverState::Requested => {
                            let left = deadline.saturating_duration_since(Instant::now());
                            if left.is_zero() {
                                // `*slot` is now `HandOverState::Idle`: mutually exclusive with the
                                // reader transitioning `Requested -> Paused`.
                                self.handing_over.store(false, Ordering::SeqCst);
                                return None;
                            }
                            *slot = HandOverState::Requested;
                            slot = self.hand_over_slot.cv.wait_timeout(slot, left.min(TICK)).unwrap_or_else(|e| e.into_inner()).0;
                        }
                        other => {
                            *slot = other;
                            self.handing_over.store(false, Ordering::SeqCst);
                            return None;
                        }
                    }
                }
            };
            match self.stdin.try_acquire(&self.ending) {
                Ok(guard) => break (stdout, unread, guard),
                Err(TryAcquire::Closed) => {
                    resume_reader(stdout, unread);
                    return None;
                }
                Err(TryAcquire::Busy) => {
                    // Resume the stdout reader immediately before waiting for stdin to become idle
                    // so pending replies keep arriving and a child blocked on stdout can drain stdin.
                    resume_reader(stdout, unread);
                    if !self.stdin.wait_idle(deadline, &self.ending) {
                        return None;
                    }
                }
            }
        };
        // One hold on the child from the watcher's copy to `Owner::HandedOut`: a reaper in between
        // could see the child and its watcher out, and the copy would go to the next build with
        // the pid of a watcher reaped here.
        let mut owner = lock(&self.child);
        let stdin_fd = procs::dup_pipe(stdin_guard.pipe_mut());
        let stdout_fd = procs::dup_pipe(&stdout);
        // The watcher's pipe goes with the child's, so it sees nothing as the server becomes the
        // next build. Its own end stays the watcher's until the hand-over is committed below.
        let lifeline = match owner.lifeline() {
            Some(l) => l.copy_for_hand_over(),
            None => Some((0, -1)),
        };
        let (Some(stdin_fd), Some(stdout_fd), Some((watcher, lifeline_fd))) = (stdin_fd, stdout_fd, lifeline) else {
            drop(owner);
            for fd in [stdin_fd, stdout_fd, lifeline.map(|(_, fd)| fd)].into_iter().flatten().filter(|&fd| fd >= 0) {
                // SAFETY: closing a dup'd descriptor we just made and aren't using.
                unsafe { crate::os::pty::close(fd) };
            }
            drop(stdin_guard);
            resume_reader(stdout, unread);
            return None;
        };
        // Publish `handed_out` + `Owner::HandedOut` BEFORE discarding `stdin` so no concurrent
        // observer (e.g. an overlay `Working` scan checking `is_writable() || is_handed_out()`)
        // can observe `!is_writable() && !is_handed_out()` in the gap after `stdin_guard.discard()`.
        let cleanup = owner.export_cleanup_state(self.pid, &self.workers_verified);
        if let Some(l) = owner.lifeline() {
            l.let_go();
        }
        self.handed_out.store(true, Ordering::SeqCst);
        *owner = Owner::HandedOut;
        drop(owner);
        // No more writes from this process; the dup'd `stdin_fd` keeps the pipe open.
        stdin_guard.discard();
        drop(stdin_guard);
        drop(stdout);
        #[cfg(any(test, feature = "in-tests"))]
        if let Some(hook) = lock(&self.after_discard_stdin_hook).take() {
            hook();
        }
        self.ending.store(true, Ordering::SeqCst);
        {
            let mut slot = lock(&self.hand_over_slot.state);
            *slot = HandOverState::Committed;
            self.hand_over_slot.cv.notify_all();
        }
        let next_id = self.next.load(Ordering::SeqCst);
        let mut pending_ids: Vec<u64> = lock(&self.waiting).as_ref().map(|w| w.keys().copied().collect()).unwrap_or_default();
        pending_ids.sort_unstable();
        Some(Handed {
            pid: cleanup.pid,
            own_group: cleanup.own_group,
            escaped_procs: cleanup.escaped_procs,
            verification_incomplete: cleanup.incomplete,
            stdin_fd,
            stdout_fd,
            watcher,
            lifeline_fd,
            next_id,
            pending_ids,
            unread,
        })
    }

    /// Takes on the watcher a server hand-over passed on with this child (`Handed::watcher`,
    /// `Lifeline::from_handed`), once its client is made again (`from_handed_with_cleanup`) or
    /// its hand-over turned down (`reclaim_rejected_hand_over`): it's told to go once the child's
    /// tree is seen out, and ends the group should the server go first.
    pub fn keep_lifeline(&self, lifeline: Option<procs::Lifeline>) {
        if let Some(lifeline) = lifeline {
            lock(&self.link.child).keep_lifeline(lifeline);
        }
    }

    /// Reclaims process-tree ownership when a caller rejects an already-transferred `Handed`
    /// (before closing the transferred pipe descriptors), capturing live descendants while the
    /// pipes are still open and restoring `Owner::Handed` so subsequent abort, disarm, or `Drop`
    /// still owns and verifies the tree instead of seeing `Owner::HandedOut`.
    pub fn reclaim_rejected_hand_over(&self, state: procs::CleanupState) {
        let mut tree = procs::ProcessTree::new(state.pid, state.own_group);
        tree.seed_escaped(&state.escaped_procs, state.incomplete);
        if state.pid > 1 {
            tree.capture_once();
        } else if !state.escaped_procs.is_empty() || state.incomplete {
            tree.drop_leader();
        }
        if !tree.workers_verified() {
            self.workers_verified.store(false, Ordering::SeqCst);
        }
        let mut owner = lock(&self.child);
        *owner = Owner::Handed(tree);
        self.handed_out.store(false, Ordering::SeqCst);
        self.rejected_hand_over.store(true, Ordering::SeqCst);
    }

    /// Whether this client was writable when `hand_over()` took its stdin and was subsequently
    /// reclaimed via `reclaim_rejected_hand_over` (so its closed stdin reflects a rejected
    /// handover rather than an unexpected crash/EOF).
    pub fn rejected_hand_over(&self) -> bool {
        self.rejected_hand_over.load(Ordering::SeqCst)
    }

    /// Whether `hand_over()` has already transferred this client's pipe descriptors out to a
    /// pending `Handed` snapshot (so its closed stdin reflects an active descriptor transfer,
    /// not a dead adapter).
    pub fn is_handed_out(&self) -> bool {
        self.handed_out.load(Ordering::SeqCst)
    }

    /// Stops this client's stdout reader permanently ahead of `exec` for a skipped adapter that is
    /// NOT being handed over, ensuring no new replies can be accepted after this call returns while
    /// preserving any already-dispatched replies for rollback draining. Once armed (`StopRequested`),
    /// the reader never resumes even if a slow callback outlasts `wait`: as soon as the callback
    /// returns, the reader exits before dispatching any further buffered or new lines. Returns
    /// `true` once the reader has stopped (or had already stopped / been handed over).
    pub fn stop_reader(&self, wait: Duration) -> bool {
        let deadline = Instant::now() + wait;
        let mut slot = lock(&self.hand_over_slot.state);
        match std::mem::replace(&mut *slot, HandOverState::Idle) {
            HandOverState::Committed => {
                *slot = HandOverState::Committed;
                return true;
            }
            HandOverState::Closed => {
                *slot = HandOverState::Closed;
                return true;
            }
            HandOverState::Paused(stdout, _unread) | HandOverState::Resume(stdout, _unread) => {
                *slot = HandOverState::Committed;
                self.handing_over.store(true, Ordering::SeqCst);
                self.ending.store(true, Ordering::SeqCst);
                self.hand_over_slot.cv.notify_all();
                drop(slot);
                drop(stdout);
                return true;
            }
            HandOverState::Idle | HandOverState::StopRequested => {
                *slot = HandOverState::StopRequested;
                self.handing_over.store(true, Ordering::SeqCst);
                self.ending.store(true, Ordering::SeqCst);
            }
            other => {
                *slot = other;
                return false;
            }
        }
        loop {
            match &*slot {
                HandOverState::Committed | HandOverState::Closed => return true,
                HandOverState::StopRequested => {
                    let left = deadline.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        return false;
                    }
                    slot = self.hand_over_slot.cv.wait_timeout(slot, left.min(TICK)).unwrap_or_else(|e| e.into_inner()).0;
                }
                _ => return false,
            }
        }
    }

    /// Ends the process gently: its input closes, which a process that reads until its input
    /// ends leaves on, and it's killed if it's still there after `grace` (mid-answer, say).
    pub fn end(self, grace: Duration) {
        finish(&self.link, grace);
    }

    /// Starts the same graceful stdin-EOF shutdown as `end`, for callers holding the client behind
    /// an `Arc`. Only the first shutdown call takes effect, so the subsequent `Drop` is a no-op.
    pub fn end_gracefully(&self, grace: Duration) {
        finish(&self.link, grace);
    }

    /// The way to the child, for writing to it from a thread of its own: the process still ends
    /// with the client, and writes after that fail.
    pub fn link(&self) -> Arc<Link> {
        self.link.clone()
    }
}

/// Closes the child's input and, `grace` later if it hasn't left by itself, kills it. Only the
/// first call does anything: `Client::end` is followed by the client's drop.
fn finish(link: &Arc<Link>, grace: Duration) {
    if link.ending.swap(true, Ordering::SeqCst) {
        return;
    }
    lock(&link.child).capture_descendants(&link.workers_verified);
    if grace.is_zero() {
        lock(&link.child).kill(&link.workers_verified);
    }
    let until = Instant::now() + grace;
    let reaper = link.clone();
    // Reaped on a thread of its own: a process stuck in the kernel dies only once the kernel
    // lets it go, and whoever drops a client may hold a lock. It's set going before the input is
    // closed, so the kill comes on time whatever a write in progress is doing.
    std::thread::spawn(move || {
        while Instant::now() < until {
            let mut child = lock(&reaper.child);
            if reaper.handed_out.load(Ordering::SeqCst) {
                return;
            }
            if child.try_reaped(&reaper.workers_verified) {
                reaper.terminated.store(true, Ordering::SeqCst);
                return;
            }
            drop(child);
            std::thread::sleep(Duration::from_millis(100));
        }
        loop {
            let mut child = lock(&reaper.child);
            if reaper.handed_out.load(Ordering::SeqCst) {
                return;
            }
            let done = if child.try_reaped(&reaper.workers_verified) {
                true
            } else {
                child.kill(&reaper.workers_verified);
                child.try_reaped(&reaper.workers_verified)
            };
            if done {
                reaper.terminated.store(true, Ordering::SeqCst);
                return;
            }
            drop(child);
            std::thread::sleep(Duration::from_millis(50));
        }
    });
    // A write the child isn't taking sees `ending` within a tick and drops the pipe on release.
    link.stdin.close();
}

impl Link {
    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// Whether the child process (and its owned process group and verified descendants, if any) has
    /// been confirmed terminated and reaped. Distinct from `is_closed()` (transport EOF), so callers
    /// can gate detaching or replacing an adapter on actual process termination even when stdout
    /// closed early.
    pub fn is_terminated(&self) -> bool {
        self.terminated.load(Ordering::SeqCst)
    }

    /// Whether worker termination could be verified completely for this adapter (`true` for grouped
    /// adapters whose descendant enumeration succeeded; `false` for legacy ungrouped reattached
    /// adapters or if descendant verification failed/truncated). When `false`, callers must withhold
    /// automatic recovery so a surviving untracked worker cannot overlap a new adapter.
    pub fn workers_verified(&self) -> bool {
        self.workers_verified.load(Ordering::SeqCst)
    }

    /// Whether this client owns a dedicated process group for its child process.
    pub fn owns_group(&self) -> bool {
        lock(&self.child).owns_group(self.pid)
    }

    /// Atomically transfers ownership of an unterminated child out of this process so a server
    /// `exec` handover can carry pending cleanup (including the owned PID — `0` if leader ownership
    /// was already relinquished — process group, captured escaped descendant identities, and
    /// incomplete-verification state) across upgrades without racing a local reaper.
    /// Returns `Some(CleanupState)` when transferred, or `None` if termination already completed.
    pub fn disarm_for_handover(&self) -> Option<procs::CleanupState> {
        let mut child = lock(&self.child);
        if self.terminated.load(Ordering::SeqCst) {
            return None;
        }
        let state = child.export_cleanup_state(self.pid, &self.workers_verified);
        self.handed_out.store(true, Ordering::SeqCst);
        self.ending.store(true, Ordering::SeqCst);
        self.stdin.close();
        *child = Owner::HandedOut;
        Some(state)
    }

    /// Ensures a single background reaper owns finishing termination after an `abort()` timeout
    /// and invokes `on_terminated` once `is_terminated()` becomes `true`. Resets `reaper_spawned`
    /// if thread creation fails so a later retry can start it.
    pub fn ensure_reaper(&self, link: Arc<Link>, on_terminated: impl FnOnce() + Send + 'static) {
        if self.is_terminated() {
            on_terminated();
            return;
        }
        if self.reaper_spawned.swap(true, Ordering::SeqCst) {
            return;
        }
        let spawned = std::thread::Builder::new().name("rpc-reaper".into()).spawn(move || {
            loop {
                #[cfg(any(test, feature = "in-tests"))]
                if link.hold_reaper.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(15));
                    continue;
                }
                let mut child = lock(&link.child);
                if link.handed_out.load(Ordering::SeqCst) {
                    return;
                }
                let done = if child.try_reaped(&link.workers_verified) {
                    true
                } else {
                    child.kill(&link.workers_verified);
                    child.try_reaped(&link.workers_verified)
                };
                if done {
                    link.terminated.store(true, Ordering::SeqCst);
                    break;
                }
                drop(child);
                std::thread::sleep(Duration::from_millis(50));
            }
            on_terminated();
        });
        if spawned.is_err() {
            self.reaper_spawned.store(false, Ordering::SeqCst);
        }
    }

    /// The pid of the watcher that ends the child's group should this process go, while it has one.
    #[cfg(any(test, feature = "in-tests"))]
    #[doc(hidden)]
    pub fn lifeline_pid(&self) -> Option<u32> {
        lock(&self.child).lifeline().map(|l| l.pid())
    }

    #[cfg(any(test, feature = "in-tests"))]
    #[doc(hidden)]
    pub fn fail_next_abort(&self) {
        self.fail_next_abort.store(true, Ordering::SeqCst);
    }

    #[cfg(any(test, feature = "in-tests"))]
    #[doc(hidden)]
    pub fn set_hold_reaper(&self, hold: bool) {
        self.hold_reaper.store(hold, Ordering::SeqCst);
    }

    #[cfg(any(test, feature = "in-tests"))]
    #[doc(hidden)]
    pub fn set_after_discard_stdin_hook(&self, hook: impl FnOnce() + Send + 'static) {
        *lock(&self.after_discard_stdin_hook) = Some(Box::new(hook));
    }

    /// Immediately kills an unusable transport (e.g. broken stdin or early stdout EOF while the
    /// child stays alive), waits up to 2s for the child, its owned process group, and verified
    /// descendants to terminate and be reaped, fails every pending `finish_request` waiter, and
    /// marks `is_terminated()` ONLY once termination is confirmed. Returns `true` when confirmed
    /// terminated, or `false` on timeout (retaining ownership so a later retry or `ensure_reaper`
    /// can confirm exit).
    pub fn abort(&self) -> bool {
        self.abort_with_pause(Duration::from_secs(2), || {})
    }

    #[doc(hidden)]
    pub fn abort_within(&self, timeout: Duration) -> bool {
        self.abort_with_pause(timeout, || {})
    }

    #[doc(hidden)]
    pub fn abort_paused_after_claim(&self, pause: impl FnOnce()) -> bool {
        self.abort_with_pause(Duration::from_secs(2), pause)
    }

    fn abort_with_pause(&self, timeout: Duration, pause_after_claim: impl FnOnce()) -> bool {
        let claimed = !self.ending.swap(true, Ordering::SeqCst);
        if claimed {
            pause_after_claim();
        }
        lock(&self.child).capture_descendants(&self.workers_verified);
        self.stdin.close();
        #[cfg(any(test, feature = "in-tests"))]
        let forced_timeout = self.fail_next_abort.swap(false, Ordering::SeqCst);
        #[cfg(not(any(test, feature = "in-tests")))]
        let forced_timeout = false;
        let confirmed = if forced_timeout {
            false
        } else {
            let mut child = lock(&self.child);
            if self.handed_out.load(Ordering::SeqCst) {
                false
            } else {
                let ok = if child.try_reaped(&self.workers_verified) {
                    true
                } else {
                    child.kill(&self.workers_verified);
                    child.wait_within(timeout, &self.workers_verified)
                };
                if ok {
                    self.terminated.store(true, Ordering::SeqCst);
                }
                ok
            }
        };
        let last = self.last_words();
        let waiting = lock(&self.waiting).take();
        for waiter in waiting.into_iter().flat_map(HashMap::into_values) {
            let ans = Err(Failure::Closed(last.clone()));
            if let Some(cb) = waiter.on_answer {
                cb(&ans);
            }
            if let Some(tx) = waiter.tx {
                let _ = tx.send(ans);
            }
        }
        confirmed
    }

    /// Whether the child's output has ended: it stopped, or is about to, and what's asked of it
    /// from now on fails. True a moment before the function the client was started with hears
    /// `Heard::Closed`.
    pub fn is_closed(&self) -> bool {
        lock(&self.waiting).is_none()
    }

    /// Whether the child's stdin pipe has been closed or discarded (e.g. after `BrokenPipe` or a
    /// partial write timeout), making this transport unusable for new requests even if stdout has
    /// not reached EOF yet.
    pub fn is_stdin_closed(&self) -> bool {
        lock(&self.stdin.state).closed
    }

    /// Whether this transport can accept new requests: both stdout and stdin are still open.
    pub fn is_writable(&self) -> bool {
        !self.is_closed() && !self.is_stdin_closed()
    }

    /// Writes one line as it is.
    pub fn send(&self, line: &Value) -> io::Result<()> {
        self.write(line, Some(Instant::now() + WRITE_TIMEOUT))
    }

    fn write(&self, line: &Value, deadline: Option<Instant>) -> io::Result<()> {
        self.write_if_tracked(line, deadline, || true).map(|_| ()).map_err(|(e, _)| e)
    }

    /// Writes one line if `wanted()` says so, asked once no other line can go before it: false
    /// leaves it unwritten. Honors `deadline` both while acquiring the writer and while writing
    /// bytes. On error, returns `(error, wrote_any)`: `wrote_any == false` proves zero bytes
    /// reached the child's pipe (deadline expired acquiring the writer, `Wrote::Nothing` on a full
    /// pipe, or already closed). A line given up on half written closes the child's input.
    fn write_if_tracked(&self, line: &Value, deadline: Option<Instant>, wanted: impl FnOnce() -> bool) -> std::result::Result<bool, (io::Error, bool)> {
        let closed = || io::Error::new(io::ErrorKind::BrokenPipe, "its input is closed");
        let mut text = line.to_string();
        text.push('\n');
        let mut guard = self.stdin.acquire(deadline, &self.ending).map_err(|e| (e, false))?;
        if !wanted() {
            return Ok(false);
        }
        let late = || deadline.is_some_and(|d| Instant::now() >= d);
        match crate::os::procs::write_within(guard.pipe_mut(), text.as_bytes(), TICK, &|| late() || self.ending.load(Ordering::SeqCst)) {
            Ok(Wrote::All) => Ok(true),
            Ok(Wrote::Nothing) => Err((if late() { io::Error::new(io::ErrorKind::TimedOut, "it isn't reading its input") } else { closed() }, false)),
            Ok(Wrote::Part) => {
                guard.discard();
                Err((if late() { io::Error::new(io::ErrorKind::TimedOut, "it isn't reading its input") } else { closed() }, true))
            }
            Err((e, wrote_any)) => {
                if wrote_any || e.kind() == io::ErrorKind::BrokenPipe {
                    guard.discard();
                }
                Err((e, wrote_any))
            }
        }
    }

    /// The JSON-RPC request ids currently waiting for an answer.
    pub fn pending_ids(&self) -> Vec<u64> {
        let mut ids: Vec<u64> = lock(&self.waiting).as_ref().map(|w| w.keys().copied().collect()).unwrap_or_default();
        ids.sort_unstable();
        ids
    }

    /// Sends a request, numbered from 1 in the order they're made, and waits for its answer:
    /// its `result`. `timeout` covers writing the request as well as the answer; None waits as
    /// long as the process lives. Any thread but the reader's may ask, several at once.
    pub fn request(&self, method: &str, params: Value, timeout: Option<Duration>) -> Answer {
        self.request_if(method, params, timeout, || true).unwrap_or_else(|| unreachable!("a request that's always wanted is always made"))
    }

    /// As `request`, if `wanted()` still says so as the request is written: it's asked once no
    /// other line can go before it, so a line written once it has said yes goes after the
    /// request. None, with nothing written, when it says no.
    pub fn request_if(&self, method: &str, params: Value, timeout: Option<Duration>, wanted: impl FnOnce() -> bool) -> Option<Answer> {
        let deadline = timeout.map(|t| Instant::now() + t);
        let (id, rx) = match self.start_request_if(method, params, deadline, wanted)? {
            Ok(pair) => pair,
            Err(e) => return Some(Err(e)),
        };
        Some(self.finish_request(id, rx, deadline))
    }

    /// Writes a request if `wanted()` still says so and returns its JSON-RPC id and answer
    /// receiver without blocking on the answer yet, so the caller can record `id` (for server
    /// hand-over) before waiting in `finish_request`.
    pub fn start_request_if(&self, method: &str, params: Value, deadline: Option<Instant>, wanted: impl FnOnce() -> bool) -> Option<std::result::Result<(u64, Receiver<Answer>), Failure>> {
        self.try_start_request_if(method, params, deadline, wanted).map(|r| r.map_err(|(e, _)| e))
    }

    /// As `start_request_if`, returning `(Failure, wrote_any)` on error so callers can distinguish
    /// a guaranteed zero-byte failure (`wrote_any == false`, safe to restore) from a partial write
    /// (`wrote_any == true`, uncertain delivery).
    pub fn try_start_request_if(&self, method: &str, params: Value, deadline: Option<Instant>, wanted: impl FnOnce() -> bool) -> Option<std::result::Result<(u64, Receiver<Answer>), (Failure, bool)>> {
        self.try_start_request_if_inner(method, params, deadline, None, wanted)
    }

    /// As `try_start_request_if`, attaching an `AnswerHook` that fires synchronously on the stdout
    /// reader thread the instant this request's reply (or `Failure::Closed`) is removed from
    /// `waiting`, before the waiter thread wakes up.
    pub fn try_start_request_if_watched(
        &self,
        method: &str,
        params: Value,
        deadline: Option<Instant>,
        on_answer: AnswerHook,
        wanted: impl FnOnce() -> bool,
    ) -> Option<std::result::Result<(u64, Receiver<Answer>), (Failure, bool)>> {
        self.try_start_request_if_inner(method, params, deadline, Some(on_answer), wanted)
    }

    fn try_start_request_if_inner(
        &self,
        method: &str,
        params: Value,
        deadline: Option<Instant>,
        on_answer: Option<AnswerHook>,
        wanted: impl FnOnce() -> bool,
    ) -> Option<std::result::Result<(u64, Receiver<Answer>), (Failure, bool)>> {
        let id = self.next.fetch_add(1, Ordering::SeqCst);
        let (tx, answer) = channel();
        match lock(&self.waiting).as_mut() {
            Some(waiting) => waiting.insert(id, Waiter { tx: Some(tx), on_answer }),
            None => return Some(Err((Failure::Closed(self.last_words()), false))),
        };
        match self.write_if_tracked(&self.marked(request_line(id, method, params)), deadline, wanted) {
            Ok(true) => Some(Ok((id, answer))),
            Ok(false) => {
                self.forget(id);
                None
            }
            Err((e, wrote_any)) => {
                self.forget(id);
                let failure = if e.kind() == io::ErrorKind::TimedOut { Failure::Timeout } else { Failure::Write(e) };
                Some(Err((failure, wrote_any)))
            }
        }
    }

    /// Atomically claims `id` for a deadline timeout if no reader answer or transport close has
    /// claimed its sender yet. Returns `true` when timeout won (removing `id` so a late reply
    /// cannot fire `on_answer`), or `false` when an accepted reply / abort / EOF already owns `tx`
    /// and the caller must receive that settled answer instead of returning `Failure::Timeout`.
    fn claim_timeout(&self, id: u64) -> bool {
        let won = {
            let mut waiting = lock(&self.waiting);
            match waiting.as_mut() {
                Some(map) if map.get(&id).is_some_and(|w| w.tx.is_some()) => {
                    map.remove(&id);
                    true
                }
                _ => false,
            }
        };
        #[cfg(test)]
        if let Some(hook) = lock(&self.hand_over_slot.on_claim_timeout_hook).take() {
            hook();
        }
        won
    }

    /// Waits for an answer started by `start_request_if` (or restored by `Client::from_handed`).
    pub fn finish_request(&self, id: u64, answer: Receiver<Answer>, deadline: Option<Instant>) -> Answer {
        match deadline {
            Some(d) => match answer.recv_timeout(d.saturating_duration_since(Instant::now())) {
                Ok(a) => a,
                Err(RecvTimeoutError::Disconnected) => Err(Failure::Closed(self.last_words())),
                Err(RecvTimeoutError::Timeout) => {
                    if self.claim_timeout(id) {
                        Err(Failure::Timeout)
                    } else {
                        answer.recv().unwrap_or_else(|_| Err(Failure::Closed(self.last_words())))
                    }
                }
            },
            None => answer.recv().unwrap_or_else(|_| Err(Failure::Closed(self.last_words()))),
        }
    }

    /// Tells the child something that takes no answer.
    pub fn notify(&self, method: &str, params: Value) -> io::Result<()> {
        self.send(&self.marked(note_line(method, params)))
    }

    /// Answers request `id` of the child's.
    pub fn respond(&self, id: &Value, result: Value) -> io::Result<()> {
        self.send(&self.marked(json!({ "id": id, "result": result })))
    }

    /// Answers request `id` of the child's with an error.
    pub fn refuse(&self, id: &Value, code: i64, message: &str) -> io::Result<()> {
        self.send(&self.marked(json!({ "id": id, "error": { "code": code, "message": message } })))
    }

    fn marked(&self, mut line: Value) -> Value {
        if self.wire == Wire::JsonRpc2 {
            line["jsonrpc"] = json!("2.0");
        }
        line
    }

    /// Matches `msg` as the answer to a waiting request (no `method`, matching `id`) and
    /// atomically claims BOTH `tx` and `on_answer` while keeping `id` visible in `waiting` until
    /// `on_answer` finishes publishing the disposition.
    fn claim_answer(&self, msg: &Value) -> Option<(u64, Option<Sender<Answer>>, Option<AnswerHook>)> {
        if msg.get("method").and_then(Value::as_str).is_some() {
            return None;
        }
        let id = msg.get("id").and_then(Value::as_u64)?;
        let mut waiting = lock(&self.waiting);
        let waiter = waiting.as_mut()?.get_mut(&id)?;
        let tx = waiter.tx.take();
        let hook = waiter.on_answer.take();
        if tx.is_none() && hook.is_none() {
            return None;
        }
        Some((id, tx, hook))
    }

    fn forget(&self, id: u64) {
        if let Some(waiting) = lock(&self.waiting).as_mut() {
            waiting.remove(&id);
        }
    }

    fn last_words(&self) -> Vec<String> {
        lock(&self.tail).iter().cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::Receiver;

    /// A shell function for the stand-in children: answers the request in `$1` with its own
    /// method, by its id. The lines written here have their keys in order, the id first.
    const ANSWER: &str = r#"answer() { id=${1#*\"id\":}; id=${id%%,*}; method=${1#*\"method\":\"}; method=${method%%\"*}; printf '{"id":%s,"result":{"method":"%s"}}\n' "$id" "$method"; }; "#;

    /// Serializes `Command::spawn` inside `rpc::tests` so macOS's non-atomic `pipe()` + `FIOCLEX`
    /// window in parallel tests cannot leak a stray read-end fd into an unrelated `sleep 600` child.
    static SPAWN_LOCK: Mutex<()> = Mutex::new(());

    fn spawn_test_client(cmd: Command, stderr: Stderr, wire: Wire, on: impl FnMut(&Link, Heard<'_>) + Send + 'static) -> io::Result<Client> {
        let _guard = SPAWN_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        Client::spawn(cmd, stderr, wire, on)
    }

    /// A child that runs `script` in `/bin/sh`, and what it wrote that wasn't an answer: each
    /// line, then `None` when its output ended, with its last stderr lines.
    fn child(script: &str, wire: Wire) -> (Client, Receiver<(Option<Value>, Vec<String>)>) {
        let mut cmd = Command::new(crate::procs::posix_tool("sh"));
        cmd.args(["-c", &format!("{ANSWER}{script}")]);
        let (tx, rx) = channel();
        let client = spawn_test_client(cmd, Stderr::Tail, wire, move |link, heard| match heard {
            Heard::Line(v) => {
                // What the child asks is answered from here, as acp.rs answers a permission
                // request it can't place.
                if v["method"] == "ask" {
                    link.respond(&v["id"], json!({ "ok": true })).unwrap();
                } else if v["method"] == "ask-too-much" {
                    link.refuse(&v["id"], -32601, "Not offered.").unwrap();
                }
                let _ = tx.send((Some(v.clone()), Vec::new()));
            }
            Heard::Closed(last) => {
                let _ = tx.send((None, last.to_vec()));
            }
        })
        .unwrap();
        (client, rx)
    }

    fn next(rx: &Receiver<(Option<Value>, Vec<String>)>) -> (Option<Value>, Vec<String>) {
        rx.recv_timeout(Duration::from_secs(10)).expect("the child wrote nothing more")
    }

    const SOON: Option<Duration> = Some(Duration::from_secs(10));

    #[test]
    fn an_answer_goes_to_its_request_whatever_the_order() {
        // The second request read is answered first.
        let (client, _rx) = child("read one; read two; answer \"$two\"; answer \"$one\"; cat >/dev/null", Wire::Bare);
        let client = Arc::new(client);
        let asks: Vec<_> = ["first", "second"]
            .into_iter()
            .map(|method| {
                let client = client.clone();
                std::thread::spawn(move || client.request(method, json!({}), SOON).unwrap())
            })
            .collect();
        let got: Vec<Value> = asks.into_iter().map(|t| t.join().unwrap()).collect();
        assert_eq!(got, [json!({ "method": "first" }), json!({ "method": "second" })]);
    }

    #[test]
    fn what_is_not_an_answer_goes_to_the_function() {
        // A notification, a line that isn't JSON (dropped), then the answer.
        let (client, rx) = child(r#"read one; echo '{"method":"tick","params":{"n":1}}'; echo 'not json'; answer "$one"; cat >/dev/null"#, Wire::Bare);
        assert_eq!(client.request("ping", json!({}), SOON).unwrap(), json!({ "method": "ping" }));
        assert_eq!(next(&rx).0, Some(json!({ "method": "tick", "params": { "n": 1 } })));
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn what_the_child_asks_is_answered_from_the_function() {
        // The child says back what it was answered, so the answers can be read here.
        let script = r#"echo '{"id":7,"method":"ask","params":{}}'; read a; echo "{\"method\":\"got\",\"params\":$a}"; echo '{"id":"x","method":"ask-too-much"}'; read b; echo "{\"method\":\"got\",\"params\":$b}"; cat >/dev/null"#;
        let (_client, rx) = child(script, Wire::JsonRpc2);
        assert_eq!(next(&rx).0.unwrap()["method"], "ask");
        assert_eq!(next(&rx).0.unwrap()["params"], json!({ "jsonrpc": "2.0", "id": 7, "result": { "ok": true } }));
        assert_eq!(next(&rx).0.unwrap()["method"], "ask-too-much");
        assert_eq!(next(&rx).0.unwrap()["params"], json!({ "jsonrpc": "2.0", "id": "x", "error": { "code": -32601, "message": "Not offered." } }));
    }

    #[test]
    fn a_request_that_times_out_leaves_the_client_working() {
        let (client, rx) = child("read one; read two; answer \"$two\"; read go; answer \"$one\"; cat >/dev/null", Wire::Bare);
        assert!(matches!(client.request("slow", json!({}), Some(Duration::from_millis(100))), Err(Failure::Timeout)));
        assert_eq!(client.request("quick", json!({}), SOON).unwrap(), json!({ "method": "quick" }));
        // The late answer is nobody's now: it goes where the other lines go.
        client.notify("go", Value::Null).unwrap();
        assert_eq!(next(&rx).0, Some(json!({ "id": 1, "result": { "method": "slow" } })));
    }

    #[test]
    fn a_child_that_stops_fails_what_waits_with_what_it_last_said() {
        let (client, rx) = child("read one; echo 'warming up' >&2; echo >&2; echo '  No conversation found ' >&2; exit 3", Wire::Bare);
        let said = ["warming up".to_string(), "No conversation found".to_string()];
        assert!(!client.is_closed());
        match client.request("thread/fork", json!({}), None) {
            Err(Failure::Closed(last)) => assert_eq!(last, said),
            other => panic!("{other:?}"),
        }
        assert_eq!(next(&rx), (None, said.to_vec()));
        assert!(client.is_closed());
        // And what's asked after that fails at once, the same way.
        assert!(matches!(client.request("again", json!({}), None), Err(Failure::Closed(last)) if last == said));
    }

    /// A request that's no longer wanted as it's about to be written isn't, and what's written
    /// once it has said it is goes after it, even from another thread.
    #[test]
    fn a_request_goes_only_if_still_wanted_and_before_what_follows() {
        let mut cmd = Command::new(crate::procs::posix_tool("cat"));
        cmd.arg("-u");
        let (tx, rx) = channel();
        let client = spawn_test_client(cmd, Stderr::Tail, Wire::Bare, move |_, heard| {
            if let Heard::Line(v) = heard {
                let _ = tx.send(v["method"].as_str().unwrap_or("").to_string());
            }
        })
        .unwrap();
        assert!(client.request_if("unwanted", json!({}), SOON, || false).is_none());
        let link = client.link.clone();
        let wanted = || {
            // Another thread writes as soon as it can, which is once the request has gone.
            let link = link.clone();
            std::thread::spawn(move || link.notify("after", Value::Null).unwrap());
            std::thread::sleep(Duration::from_millis(100));
            true
        };
        assert!(matches!(client.request_if("wanted", json!({}), Some(Duration::from_millis(800)), wanted), Some(Err(Failure::Timeout))));
        let got: Vec<String> = (0..2).map(|_| rx.recv_timeout(Duration::from_secs(10)).unwrap()).collect();
        assert_eq!(got, ["wanted", "after"]);
        assert!(rx.recv_timeout(Duration::from_millis(200)).is_err());
    }

    #[test]
    fn an_error_answer_is_the_requests_failure() {
        let (client, _rx) = child(r#"read one; echo '{"id":1,"error":{"code":-32600,"message":"no rollout found"}}'; cat >/dev/null"#, Wire::Bare);
        match client.request("thread/fork", json!({}), SOON) {
            Err(Failure::Refused(e)) => assert_eq!(e["message"], "no rollout found"),
            other => panic!("{other:?}"),
        }
    }

    /// What's written, read back from `cat`: a request of ours comes back with its method, so
    /// it reads as something the child asks and goes to the function.
    #[test]
    fn lines_are_written_as_each_protocol_has_them() {
        let wrote = |wire: Wire| {
            let mut cmd = Command::new(crate::procs::posix_tool("cat"));
            cmd.arg("-u");
            let (tx, rx) = channel();
            let client = spawn_test_client(cmd, Stderr::Tail, wire, move |_, heard| {
                if let Heard::Line(v) = heard {
                    let _ = tx.send(v.to_string());
                }
            })
            .unwrap();
            assert!(matches!(client.request("initialize", json!({ "clientInfo": client_info() }), Some(Duration::from_millis(50))), Err(Failure::Timeout)));
            client.notify("initialized", Value::Null).unwrap();
            client.notify("session/cancel", json!({ "sessionId": "s" })).unwrap();
            assert!(matches!(client.request("thread/archive", json!({ "threadId": "t" }), Some(Duration::from_millis(50))), Err(Failure::Timeout)));
            // Not JSON-RPC at all: Claude Code's stream-json.
            client.send(&json!({ "type": "user", "message": { "role": "user", "content": "Why?" } })).unwrap();
            (0..5).map(|_| rx.recv_timeout(Duration::from_secs(10)).unwrap()).collect::<Vec<_>>()
        };
        let version = crate::APP_VERSION;
        assert_eq!(
            wrote(Wire::Bare),
            [
                format!(r#"{{"id":1,"method":"initialize","params":{{"clientInfo":{{"name":"codealong","title":"Codealong","version":"{version}"}}}}}}"#),
                r#"{"method":"initialized"}"#.to_string(),
                r#"{"method":"session/cancel","params":{"sessionId":"s"}}"#.to_string(),
                r#"{"id":2,"method":"thread/archive","params":{"threadId":"t"}}"#.to_string(),
                r#"{"message":{"content":"Why?","role":"user"},"type":"user"}"#.to_string(),
            ]
        );
        assert_eq!(
            wrote(Wire::JsonRpc2),
            [
                format!(r#"{{"id":1,"jsonrpc":"2.0","method":"initialize","params":{{"clientInfo":{{"name":"codealong","title":"Codealong","version":"{version}"}}}}}}"#),
                r#"{"jsonrpc":"2.0","method":"initialized"}"#.to_string(),
                r#"{"jsonrpc":"2.0","method":"session/cancel","params":{"sessionId":"s"}}"#.to_string(),
                r#"{"id":2,"jsonrpc":"2.0","method":"thread/archive","params":{"threadId":"t"}}"#.to_string(),
                r#"{"message":{"content":"Why?","role":"user"},"type":"user"}"#.to_string(),
            ]
        );
        assert_eq!(request_line(4, "turn/start", json!({ "threadId": "c" })), json!({ "id": 4, "method": "turn/start", "params": { "threadId": "c" } }));
    }

    fn gone(pid: u32) -> bool {
        for _ in 0..100 {
            if !crate::procs::pid_alive(pid) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        false
    }

    #[test]
    fn dropping_the_client_kills_the_child() {
        // It would outlast the test: closing its input doesn't end it.
        let (client, rx) = child("exec sleep 600", Wire::Bare);
        let pid = client.pid();
        assert!(crate::procs::pid_alive(pid));
        drop(client);
        assert!(gone(pid), "the child is still there");
        assert_eq!(next(&rx), (None, Vec::new()));
    }

    /// More than the 64 KB a pipe holds, for a child that reads none of it.
    fn too_big() -> Value {
        json!({ "pad": "x".repeat(1 << 20) })
    }

    #[test]
    fn a_request_the_child_doesnt_take_times_out() {
        let (client, _rx) = child("exec sleep 600", Wire::Bare);
        let started = Instant::now();
        assert!(matches!(client.request("big", too_big(), Some(Duration::from_millis(200))), Err(Failure::Timeout)));
        assert!(started.elapsed() < Duration::from_secs(3), "{:?}", started.elapsed());
        // Part of it went in, so the input is closed rather than have the next line run into it.
        assert_eq!(client.notify("next", Value::Null).unwrap_err().kind(), io::ErrorKind::BrokenPipe);
    }

    #[test]
    fn ending_the_client_doesnt_wait_for_a_write_the_child_isnt_taking() {
        let (client, _rx) = child("exec sleep 600", Wire::Bare);
        let pid = client.pid();
        let link = client.link.clone();
        let writer = std::thread::spawn(move || link.request("big", too_big(), None));
        std::thread::sleep(Duration::from_millis(200));
        let started = Instant::now();
        client.end(Duration::from_millis(300));
        assert!(started.elapsed() < Duration::from_secs(1), "{:?}", started.elapsed());
        assert!(gone(pid), "the child is still there");
        assert!(writer.join().unwrap().is_err());
    }

    #[test]
    fn ending_the_client_lets_the_child_leave_first() {
        // One that leaves when its input closes isn't killed: it says goodbye.
        let (client, rx) = child("cat >/dev/null; echo '{\"method\":\"bye\"}'", Wire::Bare);
        let pid = client.pid();
        client.end(Duration::from_secs(10));
        assert_eq!(next(&rx).0, Some(json!({ "method": "bye" })));
        assert!(gone(pid));
        // One that doesn't is killed once its time is up.
        let (client, _rx) = child("exec sleep 600", Wire::Bare);
        let pid = client.pid();
        client.end(Duration::from_millis(200));
        assert!(crate::procs::pid_alive(pid));
        assert!(gone(pid), "the child is still there");
    }

    /// Handing a client over keeps its process alive across `Client::drop`, delivers the answer
    /// to an in-flight request to the new client, continues numbering requests after `next_id`,
    /// and stitches any partial line buffered before the hand-over.
    #[cfg(unix)]
    #[test]
    fn handing_a_client_over_keeps_in_flight_requests_and_buffered_bytes() {
        let (client, _old_rx) = child(
            r#"read one; printf '{"method":"split",'; read go; printf '"params":{"ok":true}}\n'; answer "$one"; read two; answer "$two"; cat >/dev/null"#,
            Wire::JsonRpc2,
        );
        let pid = client.pid();
        let (id, _old_answer_rx) = client.start_request_if("slow", json!({}), None, || true).unwrap().unwrap();
        assert_eq!(id, 1);
        // Wait briefly so the child writes the partial first half of the notification line.
        std::thread::sleep(Duration::from_millis(150));
        let handed = client.hand_over().expect("client hands over");
        assert_eq!(handed.pid, pid);
        assert_eq!(handed.pending_ids, vec![1]);
        assert!(handed.next_id >= 2);
        // Dropping the handed-out client must not kill the child.
        drop(client);
        assert!(crate::procs::pid_alive(pid), "child must stay alive after hand_over");

        let (tx, new_rx) = channel();
        // SAFETY: `handed` owns both dup'd fds exclusively.
        let (resumed, mut waiters) = unsafe {
            Client::from_handed(handed.pid, handed.stdin_fd, handed.stdout_fd, handed.next_id, &handed.pending_ids, handed.unread, Wire::JsonRpc2, move |_, heard| {
                if let Heard::Line(v) = heard {
                    let _ = tx.send(v.clone());
                }
            })
        }
        .unwrap();
        let slow_rx = waiters.remove(&1).expect("pending id 1 restored");
        // Tell the child to finish the split line and answer request 1.
        resumed.notify("go", Value::Null).unwrap();
        let split = new_rx.recv_timeout(Duration::from_secs(10)).expect("stitched notification");
        assert_eq!(split, json!({ "method": "split", "params": { "ok": true } }));
        let slow = resumed.finish_request(1, slow_rx, Some(Instant::now() + Duration::from_secs(10))).unwrap();
        assert_eq!(slow, json!({ "method": "slow" }));
        // Subsequent requests work on the resumed client and don't reuse id 1.
        let second = resumed.request("after", json!({}), SOON).unwrap();
        assert_eq!(second, json!({ "method": "after" }));
        // Dropping the resumed client kills and reaps the child.
        drop(resumed);
        assert!(gone(pid), "resumed client drop must kill and reap the child");
    }

    #[test]
    fn writer_acquisition_honors_deadline_and_reports_zero_bytes_written() {
        let (client, _rx) = child("exec sleep 600", Wire::Bare);
        let link = client.link.clone();
        // Hold the shared stdin writer with a blocked large write (no deadline).
        let holder_entered = Arc::new(AtomicBool::new(false));
        let entered = holder_entered.clone();
        let holder = std::thread::spawn(move || {
            link.start_request_if("big", too_big(), None, || {
                entered.store(true, Ordering::SeqCst);
                true
            })
        });
        let until = Instant::now() + Duration::from_secs(5);
        while !holder_entered.load(Ordering::SeqCst) {
            assert!(Instant::now() < until, "holder never acquired writer");
            std::thread::sleep(Duration::from_millis(10));
        }
        // A second caller with a deadline must time out acquiring the writer without running
        // `wanted` and report `wrote_any == false`.
        let mut wanted_ran = false;
        let res = client.try_start_request_if("steer", json!({}), Some(Instant::now() + Duration::from_millis(150)), || {
            wanted_ran = true;
            true
        });
        assert!(!wanted_ran, "timed-out writer acquisition must not run predicate");
        assert!(matches!(res, Some(Err((Failure::Timeout, false)))), "expected zero-byte timeout, got {res:?}");
        client.end(Duration::from_millis(200));
        let _ = holder.join();
    }

    #[test]
    fn full_pipe_zero_byte_timeout_reports_not_written_and_keeps_stdin_open() {
        let (client, _rx) = child("exec sleep 600", Wire::Bare);
        // Fill the pipe with atomic <= PIPE_BUF (512-byte) writes until the pipe times out.
        let pad = "x".repeat(400);
        let expect_wrote_any = crate::os::is_windows();
        let mut hit_timeout = false;
        for _ in 0..512 {
            let res = client.try_start_request_if("fill", json!({ "p": pad }), Some(Instant::now() + Duration::from_millis(100)), || true);
            match res {
                Some(Ok(_)) => continue,
                Some(Err((Failure::Timeout, wrote_any))) => {
                    assert_eq!(wrote_any, expect_wrote_any, "unexpected wrote_any on full-pipe timeout");
                    hit_timeout = true;
                    break;
                }
                other => panic!("unexpected result while filling pipe: {other:?}"),
            }
        }
        assert!(hit_timeout, "pipe never filled to a timeout");
        let again = client.try_start_request_if("after", json!({ "p": pad }), Some(Instant::now() + Duration::from_millis(80)), || true);
        if crate::os::is_windows() {
            assert!(matches!(again, Some(Err((Failure::Write(_), false)))), "Windows partial timeout closes stdin, got {again:?}");
        } else {
            // Because zero bytes were written on POSIX, the pipe stayed open (not discarded as BrokenPipe).
            assert!(matches!(again, Some(Err((Failure::Timeout, false)))), "pipe must remain open after zero-byte timeout, got {again:?}");
        }
        client.end(Duration::from_millis(200));
    }

    #[test]
    fn expired_deadline_on_writable_pipe_reports_zero_bytes_and_writes_nothing() {
        let mut cmd = Command::new(crate::procs::posix_tool("cat"));
        cmd.arg("-u");
        let (tx, rx) = channel();
        let client = spawn_test_client(cmd, Stderr::Tail, Wire::Bare, move |_, heard| {
            if let Heard::Line(v) = heard {
                let _ = tx.send(v.clone());
            }
        })
        .unwrap();
        let mut wanted_ran = false;
        let expired = Instant::now().checked_sub(Duration::from_millis(10)).unwrap_or_else(Instant::now);
        let res = client.try_start_request_if("expired", json!({ "n": 1 }), Some(expired), || {
            wanted_ran = true;
            true
        });
        assert!(!wanted_ran, "already-expired deadline must not invoke wanted()");
        assert!(matches!(res, Some(Err((Failure::Timeout, false)))), "expected zero-byte timeout, got {res:?}");
        // Also verify expiry occurring inside `wanted()` stops before the first write on a writable pipe.
        let res2 = client.try_start_request_if("expired_in_wanted", json!({ "n": 2 }), Some(Instant::now() + Duration::from_millis(20)), || {
            std::thread::sleep(Duration::from_millis(40));
            true
        });
        assert!(matches!(res2, Some(Err((Failure::Timeout, false)))), "deadline expired during wanted() must not write, got {res2:?}");
        // Prove the child received nothing and the pipe is still open for a valid request.
        client.notify("probe", Value::Null).unwrap();
        let first = rx.recv_timeout(Duration::from_secs(5)).expect("probe echoed");
        assert_eq!(first["method"], "probe", "expired request must not have been written before probe: {first}");
        client.end(Duration::from_millis(200));
    }

    #[test]
    fn closed_stdin_with_open_stdout_reports_zero_bytes_written() {
        // Child closes its stdin immediately while keeping stdout open.
        let (client, _rx) = child("exec <&-; echo '{\"method\":\"ready\"}'; exec sleep 60", Wire::Bare);
        let ready = _rx.recv_timeout(Duration::from_secs(5)).expect("child closed stdin");
        assert_eq!(ready.0, Some(json!({ "method": "ready" })));
        let res = client.try_start_request_if("after_eof", json!({ "n": 1 }), Some(Instant::now() + Duration::from_secs(2)), || true);
        assert!(
            matches!(res, Some(Err((Failure::Write(ref e), false))) if e.kind() == io::ErrorKind::BrokenPipe || e.kind() == io::ErrorKind::Other),
            "first-write EPIPE must report wrote_any == false, got {res:?}"
        );
        client.end(Duration::from_millis(200));
    }

    #[test]
    fn hand_over_timeout_on_busy_stdin_keeps_stdout_reader_alive() {
        // Child reads one line, answers nothing, and never reads the huge blocking write.
        let (client, _rx) = child("read one; exec sleep 60", Wire::Bare);
        let (first_id, first_rx) = client.start_request_if("first", json!({}), None, || true).unwrap().unwrap();
        assert_eq!(first_id, 1);
        // Hold stdin busy indefinitely with a large write.
        let link = client.link.clone();
        let entered = Arc::new(AtomicBool::new(false));
        let entered_flag = entered.clone();
        let holder = std::thread::spawn(move || {
            link.start_request_if("big", too_big(), None, || {
                entered_flag.store(true, Ordering::SeqCst);
                true
            })
        });
        let until = Instant::now() + Duration::from_secs(5);
        while !entered.load(Ordering::SeqCst) {
            assert!(Instant::now() < until);
            std::thread::sleep(Duration::from_millis(10));
        }
        // `hand_over()` must fail without stopping the stdout reader or stranding `first_rx`.
        assert!(client.hand_over().is_none());
        assert!(!client.is_closed(), "failed hand_over must not leave client dead");
        // Ending the client now still wakes `first_rx` via the live stdout reader!
        client.end(Duration::from_millis(200));
        assert!(matches!(first_rx.recv_timeout(Duration::from_secs(5)), Ok(Err(Failure::Closed(_)))));
        let _ = holder.join();
    }

    #[test]
    fn hand_over_abort_after_reader_claims_transfer_resumes_reader_without_stranding_waiters() {
        let (client, _rx) = child(r#"read one; answer "$one"; read two; answer "$two"; cat >/dev/null"#, Wire::Bare);
        // Simulate timeout/abort firing right after the reader transitions `Requested -> Paused`.
        assert!(client.hand_over_within(Duration::from_secs(2), true).is_none());
        assert!(!client.is_closed(), "aborted hand_over must resume reader");
        // The resumed reader still delivers answers to new requests cleanly.
        assert_eq!(client.request("first", json!({}), SOON).unwrap(), json!({ "method": "first" }));
        assert_eq!(client.request("second", json!({}), SOON).unwrap(), json!({ "method": "second" }));
        client.end(Duration::from_millis(200));
    }

    #[test]
    fn hand_over_lets_reader_callback_respond_before_freezing_stdin() {
        let mut cmd = Command::new(crate::procs::posix_tool("sh"));
        cmd.arg("-c").arg(
            r#"echo '{"id":7,"method":"ask","params":{}}'; read ans; echo "{\"method\":\"got\",\"params\":$ans}"; exec sleep 60"#,
        );
        let (entered_tx, entered_rx) = channel();
        let (got_tx, got_rx) = channel();
        let (gate_tx, gate_rx) = channel();
        let client = spawn_test_client(cmd, Stderr::Tail, Wire::JsonRpc2, move |link, heard| {
            if let Heard::Line(v) = heard {
                if v.get("method").and_then(Value::as_str) == Some("ask") {
                    let _ = entered_tx.send(());
                    // Wait until `hand_over()` has started requesting reader pause before calling
                    // `link.respond`, proving `hand_over` does not hold the stdin guard while
                    // waiting for the reader callback.
                    let _ = gate_rx.recv_timeout(Duration::from_secs(5));
                    link.respond(&v["id"], json!({ "ok": true })).unwrap();
                } else if v.get("method").and_then(Value::as_str) == Some("got") {
                    let _ = got_tx.send(v.clone());
                }
            }
        })
        .unwrap();
        // Wait until the reader thread is inside the `ask` callback.
        entered_rx.recv_timeout(Duration::from_secs(5)).expect("reader entered callback");
        assert_eq!(procs::supports_pipe_handover(), !crate::os::is_windows());
        if !procs::supports_pipe_handover() {
            // On Windows, `hand_over()` short-circuits immediately without pausing the reader;
            // releasing the callback afterward still lets `link.respond` reach the child.
            assert!(client.hand_over().is_none());
            let _ = gate_tx.send(());
            let got = got_rx.recv_timeout(Duration::from_secs(5)).expect("reader callback responded after skipped handover");
            assert_eq!(got["params"]["result"], json!({ "ok": true }));
            client.end(Duration::from_millis(200));
            return;
        }
        let link = client.link.clone();
        let releaser = std::thread::spawn(move || {
            let until = Instant::now() + Duration::from_secs(5);
            while !link.handing_over.load(Ordering::SeqCst) {
                assert!(Instant::now() < until, "hand_over never requested reader pause");
                std::thread::sleep(Duration::from_millis(5));
            }
            let _ = gate_tx.send(());
        });
        let handed = client.hand_over();
        releaser.join().unwrap();
        let mut handed = handed.expect("hand_over must succeed after reader callback responds");
        // SAFETY: closing dup'd fds owned by this test.
        unsafe {
            crate::os::pty::close(handed.stdin_fd);
            crate::os::pty::close(handed.stdout_fd);
        }
        handed.stdin_fd = -1;
        handed.stdout_fd = -1;
        let _ = crate::os::procs::signal(handed.pid, crate::os::procs::Signal::Kill);
        let _ = crate::os::pty::reap(handed.pid);
        let _ = got_rx.try_recv();
    }

    #[test]
    fn hand_over_resumes_reader_during_stdin_contention_so_pending_reply_arrives() {
        let dir = crate::store::test_dir("rpc-handover-stdin-contention");
        let reply_gate = dir.join("reply_gate");
        let script = format!(
            r#"read one; while [ ! -f '{}' ]; do sleep 0.02; done; answer "$one"; exec sleep 60"#,
            reply_gate.display(),
        );
        let (client, _rx) = child(&script, Wire::Bare);
        let (first_id, first_rx) = client.start_request_if("first", json!({}), None, || true).unwrap().unwrap();
        assert_eq!(first_id, 1);

        // Hold the stdin gate busy inside `wanted()` without writing to the pipe.
        let link = client.link.clone();
        let (holding_tx, holding_rx) = channel();
        let (release_tx, release_rx) = channel();
        let holder = std::thread::spawn(move || {
            link.start_request_if("hold", json!({}), None, || {
                let _ = holding_tx.send(());
                let _ = release_rx.recv_timeout(Duration::from_secs(10));
                false
            })
        });
        holding_rx.recv_timeout(Duration::from_secs(5)).expect("holder acquired stdin");

        // Start a long-timeout handover while stdin is contended: it must resume the stdout reader
        // instead of parking it behind the busy stdin writer.
        let client = Arc::new(client);
        let client_ho = client.clone();
        let ho = std::thread::spawn(move || client_ho.hand_over_within(Duration::from_secs(10), false));
        if procs::supports_pipe_handover() {
            // Wait deterministically until handover paused the reader, saw busy stdin, and the
            // reader processed `Resume` while `holder` still owns stdin.
            let until = Instant::now() + Duration::from_secs(5);
            while client.link.hand_over_resumes.load(Ordering::SeqCst) == 0 {
                assert!(Instant::now() < until, "hand_over never paused and resumed stdout reader under stdin contention");
                std::thread::sleep(Duration::from_millis(5));
            }
        }

        // Release the child's reply to `first` while stdin is STILL held busy and handover is waiting.
        std::fs::write(&reply_gate, "go").unwrap();
        let answer = first_rx
            .recv_timeout(Duration::from_secs(3))
            .expect("pending reply must arrive while stdin is contended")
            .expect("reply succeeded");
        assert_eq!(answer, json!({ "method": "first" }));

        // Release stdin contention: handover retries and succeeds cleanly on Unix.
        let _ = release_tx.send(());
        holder.join().unwrap();
        let handed = ho.join().unwrap();
        if procs::supports_pipe_handover() {
            let mut handed = handed.expect("hand_over must succeed once stdin contention clears");
            // SAFETY: closing dup'd fds owned by this test.
            unsafe {
                crate::os::pty::close(handed.stdin_fd);
                crate::os::pty::close(handed.stdout_fd);
            }
            handed.stdin_fd = -1;
            handed.stdout_fd = -1;
            let _ = crate::os::procs::signal(handed.pid, crate::os::procs::Signal::Kill);
            let _ = crate::os::pty::reap(handed.pid);
        } else {
            assert!(handed.is_none());
            client.end_gracefully(Duration::from_millis(200));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn stop_reader_stays_armed_across_slow_callback_and_never_dispatches_queued_refusal() {
        let (entered_tx, entered_rx) = channel();
        let (release_tx, release_rx) = channel();
        let release_rx = Arc::new(Mutex::new(Some(release_rx)));
        // Child reads one request, then emits a slow notification followed IMMEDIATELY by a
        // `-32603` refusal for that request in the same stdout burst.
        let script = r#"read req; id=${req#*\"id\":}; id=${id%%,*}; printf '{"method":"slow"}\n{"id":%s,"error":{"code":-32603,"message":"refused"}}\n' "$id"; cat >/dev/null"#;
        let mut cmd = Command::new(crate::procs::posix_tool("sh"));
        cmd.args(["-c", script]);
        let client = spawn_test_client(cmd, Stderr::Tail, Wire::Bare, move |_link, heard| {
            if let Heard::Line(v) = heard {
                if v["method"] == "slow" {
                    let _ = entered_tx.send(());
                    if let Some(rx) = release_rx.lock().unwrap().take() {
                        let _ = rx.recv();
                    }
                }
            }
        })
        .unwrap();

        let hook_fired = Arc::new(AtomicBool::new(false));
        let hook_fired_c = hook_fired.clone();
        let (_req_id, rx) = client
            .try_start_request_if_watched(
                "_session/steering",
                json!({}),
                Some(Instant::now() + Duration::from_secs(5)),
                Box::new(move |_| {
                    hook_fired_c.store(true, Ordering::SeqCst);
                }),
                || true,
            )
            .unwrap()
            .unwrap();

        entered_rx.recv_timeout(Duration::from_secs(5)).expect("entered slow reader callback");
        // Timeout shorter than callback duration: `stop_reader` returns false but keeps
        // `StopRequested` permanently armed (never resetting to `Idle`).
        assert!(!client.stop_reader(Duration::from_millis(30)));
        // Release the blocked callback: the reader must exit immediately BEFORE dispatching the
        // already-buffered `-32603` refusal line right behind `slow`.
        let _ = release_tx.send(());
        assert!(client.stop_reader(Duration::from_secs(5)), "stop_reader must confirm reader stopped once callback returns");
        assert!(!hook_fired.load(Ordering::SeqCst), "armed stop_reader must never dispatch queued refusal after slow callback");
        assert!(rx.try_recv().is_err(), "stopped reader must not deliver refusal to waiter");
        client.end_gracefully(Duration::from_millis(200));
    }

    #[test]
    fn stop_reader_consumes_resume_while_reader_parked_and_never_dispatches_refusal() {
        let script = r#"read req; id=${req#*\"id\":}; id=${id%%,*}; printf '{"id":%s,"error":{"code":-32603,"message":"refused"}}\n' "$id"; cat >/dev/null"#;
        let mut cmd = Command::new(crate::procs::posix_tool("sh"));
        cmd.args(["-c", script]);
        let client = spawn_test_client(cmd, Stderr::Tail, Wire::Bare, |_, _| {}).unwrap();

        // Pause the reader exactly as `hand_over_within` does right before aborting into `Resume`.
        {
            let mut slot = lock(&client.hand_over_slot.state);
            *slot = HandOverState::Requested;
            client.handing_over.store(true, Ordering::SeqCst);
            let deadline = Instant::now() + Duration::from_secs(5);
            while !matches!(*slot, HandOverState::Paused(_, _)) {
                let left = deadline.saturating_duration_since(Instant::now());
                assert!(!left.is_zero(), "reader should park in Paused");
                slot = client.hand_over_slot.cv.wait_timeout(slot, left.min(TICK)).unwrap().0;
            }
            // Transition `Paused -> Resume` WITHOUT notifying the parked reader yet, modeling the
            // window right after `hand_over_within` aborts (e.g. `dup` failure) and before the
            // reader thread wakes up.
            let HandOverState::Paused(stdout, unread) = std::mem::replace(&mut *slot, HandOverState::Idle) else { unreachable!() };
            *slot = HandOverState::Resume(stdout, unread);
        }

        // Now send a request whose child immediately replies with `-32603` refusal.
        let hook_fired = Arc::new(AtomicBool::new(false));
        let hook_fired_c = hook_fired.clone();
        let (_req_id, rx) = client
            .try_start_request_if_watched(
                "_session/steering",
                json!({}),
                Some(Instant::now() + Duration::from_secs(5)),
                Box::new(move |_| {
                    hook_fired_c.store(true, Ordering::SeqCst);
                }),
                || true,
            )
            .unwrap()
            .unwrap();

        // `stop_reader` must consume `Resume` into `Committed` permanently instead of returning
        // false and letting the reader resume to accept the refusal.
        assert!(client.stop_reader(Duration::from_secs(5)), "stop_reader must consume Resume into Committed");
        std::thread::sleep(Duration::from_millis(80));
        assert!(!hook_fired.load(Ordering::SeqCst), "reader stopped from Resume must never dispatch refusal");
        assert!(rx.try_recv().is_err(), "stopped reader must not deliver refusal to waiter");
        client.end_gracefully(Duration::from_millis(200));
    }

    #[test]
    fn stop_reader_blocks_in_progress_reply_acceptance_after_timeout() {
        let (entered_tx, entered_rx) = channel();
        let (release_tx, release_rx) = channel();
        let script = r#"read req; id=${req#*\"id\":}; id=${id%%,*}; printf '{"id":%s,"error":{"code":-32603,"message":"refused"}}\n' "$id"; cat >/dev/null"#;
        let mut cmd = Command::new(crate::procs::posix_tool("sh"));
        cmd.args(["-c", script]);
        let client = spawn_test_client(cmd, Stderr::Tail, Wire::Bare, |_, _| {}).unwrap();

        // Park the reader AFTER the outer `stop_now()` check and JSON parse, right BEFORE reply
        // acceptance (`asker`).
        *lock(&client.hand_over_slot.before_accept_hook) = Some(Box::new(move || {
            let _ = entered_tx.send(());
            let _ = release_rx.recv();
        }));

        let hook_fired = Arc::new(AtomicBool::new(false));
        let hook_fired_c = hook_fired.clone();
        let (req_id, rx) = client
            .try_start_request_if_watched(
                "_session/steering",
                json!({}),
                Some(Instant::now() + Duration::from_secs(5)),
                Box::new(move |_| {
                    hook_fired_c.store(true, Ordering::SeqCst);
                }),
                || true,
            )
            .unwrap()
            .unwrap();

        entered_rx.recv_timeout(Duration::from_secs(5)).expect("reader reached in-progress reply parse");
        // `stop_reader` times out while the reader is stalled mid-line, leaving `StopRequested`
        // armed and `req_id` still pending.
        assert!(!client.stop_reader(Duration::from_millis(30)));
        assert!(client.pending_ids().contains(&req_id), "request must still be pending while reader is stalled before acceptance");

        // Release the stalled reader: synchronized acceptance sees `StopRequested`, transitions to
        // `Committed`, and exits WITHOUT calling `asker` or firing `on_answer`.
        let _ = release_tx.send(());
        assert!(client.stop_reader(Duration::from_secs(5)), "reader must commit stop immediately upon resuming");
        assert!(!hook_fired.load(Ordering::SeqCst), "in-progress reply must never be accepted after StopRequested was armed");
        assert!(rx.try_recv().is_err(), "stopped reader must not deliver stalled reply to waiter");
        client.end_gracefully(Duration::from_millis(200));
    }

    #[test]
    fn accepted_answer_publishes_hook_before_request_leaves_pending_ids() {
        let (parked_tx, parked_rx) = channel();
        let (release_tx, release_rx) = channel();
        let script = r#"read req; id=${req#*\"id\":}; id=${id%%,*}; printf '{"id":%s,"error":{"code":-32603,"message":"refused"}}\n' "$id"; cat >/dev/null"#;
        let mut cmd = Command::new(crate::procs::posix_tool("sh"));
        cmd.args(["-c", script]);
        let client = spawn_test_client(cmd, Stderr::Tail, Wire::Bare, |_, _| {}).unwrap();

        // Park the reader IMMEDIATELY after `id` is removed from `waiting` and before `tx.send`.
        *lock(&client.hand_over_slot.after_remove_hook) = Some(Box::new(move || {
            let _ = parked_tx.send(());
            let _ = release_rx.recv();
        }));

        let observed_refused = Arc::new(AtomicBool::new(false));
        let observed_refused_c = observed_refused.clone();
        let (req_id, rx) = client
            .try_start_request_if_watched(
                "_session/steering",
                json!({}),
                Some(Instant::now() + Duration::from_secs(5)),
                Box::new(move |ans| {
                    if matches!(ans, Err(Failure::Refused(_))) {
                        observed_refused_c.store(true, Ordering::SeqCst);
                    }
                }),
                || true,
            )
            .unwrap()
            .unwrap();

        parked_rx.recv_timeout(Duration::from_secs(5)).expect("reader parked right after waiting.remove");
        // Even while the reader is parked after removing `req_id` from `waiting` (so `stop_reader`
        // times out and `pending_ids()` no longer contains `req_id`), the refusal disposition MUST
        // already be published via `on_answer` so rollback fallback never sees `Uncertain`.
        assert!(!client.pending_ids().contains(&req_id));
        assert!(!client.stop_reader(Duration::from_millis(30)));
        assert!(observed_refused.load(Ordering::SeqCst), "on_answer must have published Refused before req_id left pending_ids");
        assert!(rx.try_recv().is_err(), "waiter hasn't been woken yet while reader is parked");

        let _ = release_tx.send(());
        assert!(client.stop_reader(Duration::from_secs(5)));
        assert!(matches!(rx.recv_timeout(Duration::from_secs(5)), Ok(Err(Failure::Refused(_)))));
        client.end_gracefully(Duration::from_millis(200));
    }

    #[test]
    fn abort_between_claim_and_remove_still_delivers_accepted_answer_to_waiter() {
        let (parked_tx, parked_rx) = channel();
        let (release_tx, release_rx) = channel();
        let script = r#"read req; id=${req#*\"id\":}; id=${id%%,*}; printf '{"id":%s,"error":{"code":-32603,"message":"refused"}}\n' "$id"; cat >/dev/null"#;
        let mut cmd = Command::new(crate::procs::posix_tool("sh"));
        cmd.args(["-c", script]);
        let client = spawn_test_client(cmd, Stderr::Tail, Wire::Bare, |_, _| {}).unwrap();

        // Park the reader AFTER `claim_answer` + `on_answer` have run, BEFORE `waiting.remove(&id)`.
        *lock(&client.hand_over_slot.after_claim_hook) = Some(Box::new(move || {
            let _ = parked_tx.send(());
            let _ = release_rx.recv();
        }));

        let hook_saw_refused = Arc::new(AtomicBool::new(false));
        let hook_saw_closed = Arc::new(AtomicBool::new(false));
        let hook_ref = hook_saw_refused.clone();
        let hook_cls = hook_saw_closed.clone();
        let (req_id, rx) = client
            .try_start_request_if_watched(
                "_session/steering",
                json!({}),
                Some(Instant::now() + Duration::from_secs(5)),
                Box::new(move |ans| match ans {
                    Err(Failure::Refused(_)) => hook_ref.store(true, Ordering::SeqCst),
                    Err(Failure::Closed(_)) => hook_cls.store(true, Ordering::SeqCst),
                    _ => {}
                }),
                || true,
            )
            .unwrap()
            .unwrap();

        parked_rx.recv_timeout(Duration::from_secs(5)).expect("reader parked between claim_answer and waiting.remove");
        // Request is still visible in `pending_ids()` while `after_claim_hook` is parked, and
        // `on_answer` already recorded `Refused`.
        assert!(client.pending_ids().contains(&req_id));
        assert!(hook_saw_refused.load(Ordering::SeqCst));

        // Run `abort()` right in the gap between `claim_answer` and `waiting.remove`: `abort()`
        // drains `waiting`, but must NOT deliver `Failure::Closed` to our waiter or re-fire `on_answer`!
        client.abort();
        assert!(!hook_saw_closed.load(Ordering::SeqCst), "abort must not invoke on_answer with Closed");
        assert!(rx.try_recv().is_err(), "abort must not send Failure::Closed to already-claimed waiter");

        // Release the reader: waiter receives the EXACT accepted `Failure::Refused` matching `on_answer`.
        let _ = release_tx.send(());
        assert!(matches!(rx.recv_timeout(Duration::from_secs(5)), Ok(Err(Failure::Refused(_)))), "waiter must receive accepted Refused, never Closed");
    }

    #[test]
    fn spawn_grouped_answers_rpc_and_kills_descendants() {
        // Exercises `Client::spawn_grouped` (`own_group` + `Group::attach`, which resumes a
        // `CREATE_SUSPENDED` Windows child after Job Object assignment) by answering an RPC.
        let script = r#"read req; id=${req#*\"id\":}; id=${id%%,*}; printf '{"jsonrpc":"2.0","id":%s,"result":{"ok":true}}\n' "$id"; sleep 30"#;
        let mut cmd = Command::new(crate::procs::posix_tool("sh"));
        cmd.args(["-c", script]);
        let client = Client::spawn_grouped(cmd, Stderr::Tail, Wire::JsonRpc2, |_, _| {}).unwrap();
        let pid = client.pid();
        let ans = client.request("initialize", json!({}), Some(Duration::from_secs(5))).unwrap();
        assert_eq!(ans["ok"], true, "grouped child must run and answer RPC (including after Windows Job attach)");
        assert!(client.abort(), "abort must confirm termination of grouped child");
        assert!(client.is_terminated());
        assert!(!crate::procs::pid_alive(pid));
    }

    #[test]
    fn abort_within_zero_timeout_retains_ownership_until_confirmed_gone() {
        let mut cmd = Command::new(crate::procs::posix_tool("sh"));
        cmd.args(["-c", "sleep 30"]);
        let client = Client::spawn_grouped(cmd, Stderr::Tail, Wire::JsonRpc2, |_, _| {}).unwrap();
        // With a zero-duration wait before the kernel finishes tearing down the killed child,
        // `abort_within(ZERO)` either confirms immediately if the OS already reaped it OR returns
        // `false` without flipping `is_terminated()` and retains ownership for a follow-up `abort()`.
        let first = client.abort_within(Duration::ZERO);
        assert_eq!(first, client.is_terminated(), "is_terminated must match abort_within confirmation");
        assert!(client.abort(), "follow-up abort must retain ownership and confirm termination");
        assert!(client.is_terminated());
        assert!(!crate::procs::pid_alive(client.pid()));
    }

    #[test]
    fn from_handed_preserves_own_group_and_kills_worker_when_leader_exited() {
        if !procs::supports_pipe_handover() {
            return;
        }
        let dir = crate::store::test_dir("rpc-handed-exited-leader");
        let worker_file = dir.join("worker.pid");
        // Worker inherits stdout so stdout stays open after the leader exits into an un-reaped
        // zombie; `hand_over()` therefore runs AFTER macOS `getpgid(zombie)` already returns ESRCH
        // and must capture `handed.own_group == true` from `Owner` before disarming it.
        let script = format!("(sleep 30 </dev/null 2>/dev/null) & echo $! > '{}'; exit 0", worker_file.display());
        let mut cmd = Command::new(crate::procs::posix_tool("sh"));
        cmd.args(["-c", &script]);
        let client = Client::spawn_grouped(cmd, Stderr::Tail, Wire::JsonRpc2, |_, _| {}).unwrap();
        let leader_pid = client.pid();
        let until = Instant::now() + Duration::from_secs(5);
        while Instant::now() < until && std::fs::read_to_string(&worker_file).ok().and_then(|s| s.trim().parse::<u32>().ok()).is_none() {
            std::thread::sleep(Duration::from_millis(15));
        }
        let worker_pid: u32 = std::fs::read_to_string(&worker_file).unwrap().trim().parse().unwrap();
        let until = Instant::now() + Duration::from_secs(5);
        while Instant::now() < until && !procs::is_zombie(leader_pid) {
            std::thread::sleep(Duration::from_millis(15));
        }
        assert!(procs::is_zombie(leader_pid), "leader must already be an un-reaped zombie before hand_over");
        assert!(crate::procs::pid_alive(worker_pid), "worker must survive leader exit before hand_over");

        let handed = client.hand_over().expect("hand_over should succeed while worker keeps stdout open");
        assert!(handed.own_group, "rpc::Handed::own_group must capture ownership before Owner is disarmed even when leader is a zombie");
        drop(client);

        let (restored, _waiters) = unsafe {
            Client::from_handed_watched(
                handed.pid,
                handed.own_group,
                handed.stdin_fd,
                handed.stdout_fd,
                handed.next_id,
                &handed.pending_ids,
                handed.unread,
                Wire::JsonRpc2,
                HashMap::new(),
                |_, _| {},
            )
        }
        .unwrap();
        assert!(restored.workers_verified(), "grouped handed adapter must retain workers_verified");
        assert!(restored.abort(), "restored client must kill surviving worker in handed own_group");
        assert!(restored.is_terminated());
        assert!(!crate::procs::pid_alive(worker_pid), "worker {worker_pid} must be terminated");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn timeout_after_claim_still_delivers_accepted_refusal_through_finish_request() {
        let (parked_tx, parked_rx) = channel();
        let (release_tx, release_rx) = channel();
        let script = r#"read req; id=${req#*\"id\":}; id=${id%%,*}; printf '{"id":%s,"error":{"code":-32603,"message":"refused"}}\n' "$id"; cat >/dev/null"#;
        let mut cmd = Command::new(crate::procs::posix_tool("sh"));
        cmd.args(["-c", script]);
        let client = spawn_test_client(cmd, Stderr::Tail, Wire::Bare, |_, _| {}).unwrap();

        // Park the reader AFTER `claim_answer` + `on_answer` have run, BEFORE `waiting.remove(&id)`.
        *lock(&client.hand_over_slot.after_claim_hook) = Some(Box::new(move || {
            let _ = parked_tx.send(());
            let _ = release_rx.recv();
        }));

        let hook_saw_refused = Arc::new(AtomicBool::new(false));
        let hook_ref = hook_saw_refused.clone();
        let (req_id, rx) = client
            .try_start_request_if_watched(
                "_session/steering",
                json!({}),
                Some(Instant::now() + Duration::from_secs(5)),
                Box::new(move |ans| {
                    if matches!(ans, Err(Failure::Refused(_))) {
                        hook_ref.store(true, Ordering::SeqCst);
                    }
                }),
                || true,
            )
            .unwrap()
            .unwrap();

        parked_rx.recv_timeout(Duration::from_secs(5)).expect("reader parked between claim_answer and waiting.remove");
        assert!(hook_saw_refused.load(Ordering::SeqCst));
        assert!(client.pending_ids().contains(&req_id));

        // Call `finish_request` with an already-expired deadline on another thread: it MUST see
        // `claim_timeout == false` (reader already owns `tx`), leave `req_id` in `waiting`, and
        // wait for the accepted `Refused` instead of returning `Failure::Timeout`!
        let (timed_out_tx, timed_out_rx) = channel();
        *lock(&client.hand_over_slot.on_claim_timeout_hook) = Some(Box::new(move || {
            let _ = timed_out_tx.send(());
        }));
        let link = client.link();
        let finished = std::thread::spawn(move || link.finish_request(req_id, rx, Some(Instant::now())));
        timed_out_rx.recv_timeout(Duration::from_secs(5)).expect("finish_request reached claim_timeout");
        assert!(client.pending_ids().contains(&req_id), "expired deadline must not forget an already-claimed request");
        assert!(!finished.is_finished(), "finish_request must wait for the claimed answer instead of timing out");

        let _ = release_tx.send(());
        let ans = finished.join().unwrap();
        assert!(matches!(ans, Err(Failure::Refused(_))), "finish_request must deliver accepted Refused matching on_answer, got {ans:?}");
        client.end_gracefully(Duration::from_millis(200));
    }

    #[test]
    fn abort_retry_after_timeout_keeps_pgid_pinned_and_reaps_after_group_disappears() {
        if !procs::supports_pipe_handover() {
            return;
        }
        let dir = crate::store::test_dir("rpc-pinned-pgid-retry");
        let worker_file = dir.join("worker.pid");
        let script = format!("(sleep 30 </dev/null >/dev/null 2>&1) & echo $! > '{}'; cat >/dev/null", worker_file.display());
        let mut cmd = Command::new(crate::procs::posix_tool("sh"));
        cmd.args(["-c", &script]);
        let client = Client::spawn_grouped(cmd, Stderr::Tail, Wire::JsonRpc2, |_, _| {}).unwrap();
        let leader_pid = client.pid();
        let until = Instant::now() + Duration::from_secs(5);
        while Instant::now() < until && std::fs::read_to_string(&worker_file).ok().and_then(|s| s.trim().parse::<u32>().ok()).is_none() {
            std::thread::sleep(Duration::from_millis(15));
        }
        let worker_pid: u32 = std::fs::read_to_string(&worker_file).unwrap().trim().parse().unwrap();
        assert!(crate::procs::pid_alive(worker_pid));

        // Kill only the leader so it becomes a zombie while the worker keeps PGID `leader_pid` busy.
        let _ = procs::signal(leader_pid, procs::Signal::Kill);
        let until = Instant::now() + Duration::from_secs(5);
        while Instant::now() < until && !procs::is_zombie(leader_pid) {
            std::thread::sleep(Duration::from_millis(15));
        }
        assert!(procs::is_zombie(leader_pid));

        // Attempting to reap while a worker remains in PGID `leader_pid` must NOT reap the zombie
        // leader, keeping PGID `leader_pid` kernel-pinned so no unrelated process can reuse it.
        assert!(!lock(&client.link.child).try_reaped(&client.link.workers_verified));
        assert_eq!(procs::peek_child(leader_pid), procs::ChildState::Exited, "leader zombie must stay un-reaped while group member lives");

        // Now let the original group's worker exit before the retry arrives.
        let _ = procs::signal(worker_pid, procs::Signal::Kill);
        let until = Instant::now() + Duration::from_secs(5);
        while Instant::now() < until && crate::procs::pid_alive(worker_pid) {
            std::thread::sleep(Duration::from_millis(15));
        }
        assert!(!crate::procs::pid_alive(worker_pid));
        assert_eq!(procs::peek_child(leader_pid), procs::ChildState::Exited, "leader zombie still pins PGID after last worker exits until retry reaps it");

        // Follow-up abort sees the group empty, reaps the zombie leader, and confirms termination.
        assert!(client.abort(), "retry abort after original group disappears must reap leader and confirm");
        assert!(client.is_terminated());
        assert_eq!(procs::peek_child(leader_pid), procs::ChildState::NotChild);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ungrouped_handed_reattachment_marks_workers_unverified_when_worker_outlives_leader() {
        if !procs::supports_pipe_handover() {
            return;
        }
        let dir = crate::store::test_dir("rpc-ungrouped-handed");
        let worker_file = dir.join("worker.pid");
        let script = format!("(sleep 30 </dev/null >/dev/null 2>&1) & echo $! > '{}'; cat >/dev/null", worker_file.display());
        let mut cmd = Command::new(crate::procs::posix_tool("sh"));
        cmd.args(["-c", &script]);
        // Legacy ungrouped spawn (not `spawn_grouped`).
        let client = Client::spawn(cmd, Stderr::Tail, Wire::JsonRpc2, |_, _| {}).unwrap();
        let until = Instant::now() + Duration::from_secs(5);
        while Instant::now() < until && std::fs::read_to_string(&worker_file).ok().and_then(|s| s.trim().parse::<u32>().ok()).is_none() {
            std::thread::sleep(Duration::from_millis(15));
        }
        let worker_pid: u32 = std::fs::read_to_string(&worker_file).unwrap().trim().parse().unwrap();
        assert!(crate::procs::pid_alive(worker_pid));

        let handed = client.hand_over().expect("hand_over should succeed");
        assert!(!handed.own_group, "legacy ungrouped child must record own_group = false");
        drop(client);

        let (restored, _waiters) = unsafe {
            Client::from_handed_watched(
                handed.pid,
                handed.own_group,
                handed.stdin_fd,
                handed.stdout_fd,
                handed.next_id,
                &handed.pending_ids,
                handed.unread,
                Wire::JsonRpc2,
                HashMap::new(),
                |_, _| {},
            )
        }
        .unwrap();
        assert!(!restored.workers_verified(), "reattached ungrouped adapter must carry workers_verified = false");

        // Kill the leader so the ungrouped worker outlives it and is reparented before `abort()`.
        let _ = procs::signal(handed.pid, procs::Signal::Kill);
        let until = Instant::now() + Duration::from_secs(5);
        while Instant::now() < until && !procs::is_zombie(handed.pid) {
            std::thread::sleep(Duration::from_millis(15));
        }
        assert!(crate::procs::pid_alive(worker_pid), "worker outlived ungrouped leader");
        assert!(restored.abort(), "abort still reaps the ungrouped leader");
        assert!(!restored.workers_verified(), "workers_verified must stay false so callers withhold automatic recovery");

        let _ = procs::signal(worker_pid, procs::Signal::Kill);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn spawn_grouped_kills_worker_when_owner_exits_without_drop() {
        const ROLE: &str = "CODEALONG_TEST_KILL_ON_CLOSE_ROLE";
        const FILE: &str = "CODEALONG_TEST_KILL_ON_CLOSE_FILE";
        const TEST: &str = "rpc::tests::spawn_grouped_kills_worker_when_owner_exits_without_drop";
        match std::env::var(ROLE).ok().as_deref() {
            Some("worker") => {
                // Far longer than the test waits for it to be ended, so it can't end by itself.
                std::thread::sleep(Duration::from_secs(300));
                return;
            }
            Some("launcher") => {
                let exe = std::env::current_exe().unwrap();
                let worker = Command::new(exe)
                    .args(["--exact", TEST, "--nocapture"])
                    .env(ROLE, "worker")
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .unwrap();
                let out = std::env::var(FILE).unwrap();
                std::fs::write(&out, worker.id().to_string()).unwrap();
                // Exit without waiting so the worker is orphaned in the group (the Job Object on
                // Windows) and ignores EOF.
                std::process::exit(0);
            }
            Some("owner") => {
                let exe = std::env::current_exe().unwrap();
                let out = std::env::var(FILE).unwrap();
                let mut cmd = Command::new(exe);
                cmd.args(["--exact", TEST, "--nocapture"]).env(ROLE, "launcher").env(FILE, &out);
                let client = Client::spawn_grouped(cmd, Stderr::Tail, Wire::JsonRpc2, |_, _| {}).unwrap();
                let until = Instant::now() + Duration::from_secs(5);
                let worker_pid = loop {
                    if let Some(pid) = std::fs::read_to_string(&out).ok().and_then(|s| s.trim().parse::<u32>().ok()) {
                        if crate::procs::pid_alive(pid) {
                            break pid;
                        }
                    }
                    assert!(Instant::now() < until, "launcher never recorded live worker pid");
                    std::thread::sleep(Duration::from_millis(15));
                };
                assert!(crate::procs::pid_alive(worker_pid));
                // Keep `client` alive across `process::exit(0)` so `Client::drop` does not run, as a
                // crash wouldn't run it: on Windows, OS handle teardown triggers
                // `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`; on macOS and Linux the watcher in the group
                // sees its pipe end and signals the group.
                std::mem::forget(client);
                std::process::exit(0);
            }
            _ => {}
        }
        let dir = crate::store::test_dir("rpc-kill-on-close");
        let file = dir.join("worker.pid");
        let exe = std::env::current_exe().unwrap();
        let status = Command::new(exe)
            .args(["--exact", TEST, "--nocapture"])
            .env(ROLE, "owner")
            .env(FILE, &file)
            .status()
            .unwrap();
        assert!(status.success(), "owner helper must exit cleanly");
        let worker_pid: u32 = std::fs::read_to_string(&file).unwrap().trim().parse().unwrap();
        // Generous: the watcher's SIGTERM is at once, but a busy Mac can take seconds to show it.
        let until = Instant::now() + Duration::from_secs(30);
        while Instant::now() < until && crate::procs::pid_alive(worker_pid) {
            std::thread::sleep(Duration::from_millis(20));
        }
        let survived = crate::procs::pid_alive(worker_pid);
        if survived {
            let _ = procs::signal(worker_pid, procs::Signal::Kill);
        }
        let _ = std::fs::remove_dir_all(&dir);
        assert!(!survived, "the Job Object's kill on close, or the group's watcher, must end worker pid {worker_pid} when its owner exits without Drop");
    }

    #[cfg(unix)]
    #[test]
    fn ungrouped_spawn_preserves_direct_child_only_shutdown() {
        let dir = crate::store::test_dir("rpc-ungrouped-bg");
        let pid_file = dir.join("bg.pid");
        let script = format!("sleep 30 >/dev/null 2>&1 </dev/null & echo $! > {}; read line", pid_file.display());
        let mut cmd = Command::new("/bin/sh");
        cmd.args(["-c", &script]);
        let client = Client::spawn(cmd, Stderr::Tail, Wire::JsonRpc2, |_, _| {}).unwrap();
        let until = Instant::now() + Duration::from_secs(5);
        let bg_pid = loop {
            if let Some(pid) = std::fs::read_to_string(&pid_file).ok().and_then(|s| s.trim().parse::<u32>().ok()) {
                if crate::procs::pid_alive(pid) {
                    break pid;
                }
            }
            assert!(Instant::now() < until, "background process never wrote its pid");
            std::thread::sleep(Duration::from_millis(15));
        };
        assert!(client.abort());
        assert!(client.is_terminated());
        assert!(!client.workers_verified());
        // Direct-child-only shutdown for ordinary `Client::spawn` must leave the background child
        // alive rather than killing descendants outside `spawn_grouped`.
        std::thread::sleep(Duration::from_millis(100));
        let still_alive = crate::procs::pid_alive(bg_pid);
        let _ = crate::os::procs::signal(bg_pid, crate::os::procs::Signal::Kill);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(still_alive, "ungrouped Client::spawn must not kill detached background children on abort/drop");
    }

    fn spawn_grouped_test_client(cmd: Command) -> Client {
        let _guard = SPAWN_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        Client::spawn_grouped(cmd, Stderr::Tail, Wire::JsonRpc2, |_, _| {}).unwrap()
    }

    fn wait_terminated(link: &Link) {
        // Far short of the grace the tests give, which is what it would take were the watcher a
        // member to wait for; generous for a busy Mac.
        let until = Instant::now() + Duration::from_secs(30);
        while !link.is_terminated() {
            assert!(Instant::now() < until, "the child was never seen out");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// The group's watcher is no member to wait for: a grouped child that leaves as its input
    /// closes is seen out at once, its watcher told to go and reaped with it.
    #[test]
    fn a_grouped_child_that_leaves_is_seen_out_with_its_watcher() {
        if crate::os::is_windows() {
            return;
        }
        let client = spawn_grouped_test_client(Command::new(crate::procs::posix_tool("cat")));
        let link = client.link();
        let watcher = link.lifeline_pid().expect("a grouped child has a watcher");
        assert_eq!(procs::group_of(watcher), Some(client.pid()), "the watcher is in the child's group");
        client.end(Duration::from_secs(600));
        wait_terminated(&link);
        assert_eq!(link.lifeline_pid(), None);
    }

    /// A hand-over takes the watcher with the child: the old build's end of its pipe closes as
    /// the exec would close it, and the watcher, waiting on the copy the next build takes on,
    /// leaves the child be. The next build sees the child out with its watcher as the old would
    /// have.
    #[test]
    fn a_handed_over_child_keeps_its_watcher() {
        if crate::os::is_windows() {
            return;
        }
        let dir = crate::store::test_dir("rpc-lifeline-hand-over");
        let said = dir.join("said");
        let mut cmd = Command::new(crate::procs::posix_tool("sh"));
        // What ended `cat`: its input closing, or a SIGTERM to the group (the trap runs once
        // `cat` has gone, and the script goes on).
        cmd.args(["-c", r#"trap 'echo term >> "$1"' TERM; cat >/dev/null; echo eof >> "$1""#, "sh"]).arg(&said);
        let client = spawn_grouped_test_client(cmd);
        let watcher = client.link().lifeline_pid().expect("a grouped child has a watcher");
        let handed = client.hand_over().expect("client hands over");
        assert_eq!(handed.watcher, watcher);
        assert!(handed.lifeline_fd >= 0);
        drop(client);
        let cleanup = procs::CleanupState { pid: handed.pid, own_group: handed.own_group, escaped_procs: handed.escaped_procs.clone(), incomplete: handed.verification_incomplete };
        // SAFETY: `handed` owns the dup'd descriptors exclusively.
        let (resumed, _) = unsafe { Client::from_handed_with_cleanup(cleanup, handed.stdin_fd, handed.stdout_fd, handed.next_id, &handed.pending_ids, handed.unread, Wire::JsonRpc2, HashMap::new(), |_, _| {}) }.unwrap();
        // SAFETY: as above.
        resumed.keep_lifeline(unsafe { procs::Lifeline::from_handed(handed.watcher, handed.lifeline_fd) });
        let link = resumed.link();
        assert_eq!(link.lifeline_pid(), Some(watcher));
        resumed.end(Duration::from_secs(600));
        wait_terminated(&link);
        let said = std::fs::read_to_string(&said).unwrap_or_default();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(said.trim(), "eof", "the child left as its input closed, never signalled by its watcher");
        assert_eq!(link.lifeline_pid(), None);
    }
}
