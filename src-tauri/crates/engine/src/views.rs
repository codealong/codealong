//! The apps connected to the server (serve.rs), each a view of it: what each says of itself as it
//! connects (`Info`), everything the server tells them as it happens (`emit`: the board as the
//! engine publishes it, a reply as it streams, your other devices), and what it asks of the one
//! that connected last, which has the windows: to show a session (`show`), or to work out a board
//! (`ask`), which the main window does. A view that falls behind or goes is let go; it connects
//! again and starts from the board as it is then.
//!
//! Each view has a connection of its own to the socket (server.rs `Request::Subscribe`), which
//! only the server writes to: one JSON line an event, `{"event": …, "payload": …}`, with a ping
//! every few seconds so either end knows the other is still there. A view answers an ask with a
//! request of its own (`Request::ViewAnswer`).

use std::collections::HashMap;
use std::io::Write;
use crate::os::sock::UnixStream;
use std::sync::mpsc::{self, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// What a view says of itself as it connects.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Info {
    pub pid: u32,
    pub version: String,
    /// The engine it was built with (`build_info::ENGINE`): one built with another wants a server of
    /// its own.
    pub engine: String,
    /// Its app's bundle id, which the `codealong` command brings it forward by.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bundle: Option<String>,
    /// When its app opened, in ms since the epoch: of two apps connected, the one opened last
    /// stays (`serve`).
    pub since: i64,
    /// The binary it runs, which with `engine` says whether it's this server's build.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exe: Option<String>,
    /// Whether this view accepts incremental `board-push` delta events (`windowfeed.rs`) instead
    /// of a full `board` snapshot on every publish.
    #[serde(default)]
    pub board_push: bool,
    /// Whether the server saw for itself that it's this build's app (`seen_as_app`), which makes
    /// it one of Codealong's own windows (calls/who.rs `app_only`). Never taken from what it sends.
    #[serde(skip)]
    pub window: bool,
}

/// Whether the process at the other end of a view's connection (`peer`, as the OS says) is the
/// one the view names and runs this build's app: the file the OS says it runs, compared as
/// `build_info::same_build` compares what an app says of itself. What it sends can't make it so, and
/// where the OS says neither, it isn't. It doesn't stop a process that gets Codealong's own
/// binary to speak for it.
pub fn seen_as_app(peer: Option<u32>, view: &Info) -> bool {
    seen_with(peer, view, crate::os::procs::exe_of)
}

fn seen_with(peer: Option<u32>, view: &Info, exe_of: impl Fn(u32) -> Option<std::path::PathBuf>) -> bool {
    let Some(pid) = peer.filter(|&p| p == view.pid) else { return false };
    exe_of(pid).is_some_and(|exe| crate::build_info::same_build(Some(&view.engine), exe.to_str()))
}

/// Whether a view is of another build than this server's: another app replaced its server with
/// this one meanwhile. One that doesn't say its engine (the tests') is taken as it comes.
fn foreign(info: &Info) -> bool {
    !info.engine.is_empty() && !crate::build_info::same_build(Some(&info.engine), info.exe.as_deref())
}

/// How many events wait for a view before it's taken to have fallen behind and let go. A reply
/// streams a chunk at a time, many to a board, while the app puts a board of a couple of
/// megabytes together; boards themselves wait one at a time (`View::board`).
const QUEUE: usize = 512;

/// How often a view with nothing else to hear is sent a ping.
pub const PING: Duration = Duration::from_secs(5);

/// How long a write to a view may take before it's taken to be gone.
const WRITE_WAIT: Duration = Duration::from_secs(10);

/// How long a session asked to be shown while no view was connected waits for one.
const SHOW_WAIT: Duration = Duration::from_secs(60);

/// What a request that needs a window says when no app is connected.
pub const NO_VIEW: &str = "Codealong's app isn't open";

/// What waits for a view: a line, or the board, which waits apart (`View::board`).
enum Item {
    Line(Arc<str>),
    Board,
}

struct View {
    id: u64,
    info: Info,
    tx: SyncSender<Item>,
    /// The latest board snapshot not yet written to it. A board that comes while one waits takes
    /// its place, so an app busy with one is sent the latest next, not every one it missed.
    board: Arc<Mutex<Option<Arc<crate::model::Board>>>>,
}

impl View {
    fn send(&self, line: Arc<str>) -> Result<(), mpsc::TrySendError<Item>> {
        self.tx.try_send(Item::Line(line))
    }

    /// A board snapshot, in place of one that waits, else queued.
    fn send_board(&self, next: Arc<crate::model::Board>) -> Result<(), mpsc::TrySendError<Item>> {
        let mut waiting = self.board.lock().unwrap_or_else(|e| e.into_inner());
        let queued = waiting.is_some();
        *waiting = Some(next);
        if queued {
            Ok(())
        } else {
            self.tx.try_send(Item::Board)
        }
    }
}

enum AskWaiter {
    Channel(mpsc::Sender<Result<Value, String>>),
    Callback(Box<dyn FnOnce(u64, Result<Value, String>) + Send>),
}

#[derive(Default)]
struct Views {
    next: u64,
    views: Vec<View>,
    /// Asks waiting for a view's answer, by id.
    asks: HashMap<u64, AskWaiter>,
    /// A session asked to be shown while no view was connected, for the next one to show.
    show: Option<(Instant, Value)>,
    /// Latest serialized `"devices"` event line (`emit_devices`), cached so a connecting or
    /// reconnecting view clones an `Arc<str>` under the global lock without calling `peers.view()`
    /// or running JSON serialization while blocking other views.
    latest_devices: Option<Arc<str>>,
}

fn views() -> &'static Mutex<Views> {
    static VIEWS: OnceLock<Mutex<Views>> = OnceLock::new();
    VIEWS.get_or_init(Default::default)
}

/// An event as the line a view reads.
pub fn line(event: &str, payload: &impl Serialize) -> Option<Arc<str>> {
    #[derive(Serialize)]
    struct Line<'a, T> {
        event: &'a str,
        payload: &'a T,
    }
    let mut text = serde_json::to_string(&Line { event, payload }).ok()?;
    text.push('\n');
    Some(text.into())
}

/// Tells every view `event`. Nothing is written out while none is connected, so the board costs
/// nothing to publish then. Serializes outside the views mutex so a ~2 MB board never blocks
/// view registration or disconnect checks.
pub fn emit(event: &str, payload: &impl Serialize) {
    if !any() {
        return;
    }
    let Some(line) = line(event, payload) else { return };
    let Ok(mut v) = views().lock() else { return };
    if v.views.is_empty() {
        return;
    }
    // A view whose queue is full has fallen behind: it's let go, and reads the board whole as it
    // connects again.
    v.views.retain(|view| match view.send(line.clone()) {
        Ok(()) => true,
        Err(e) => {
            eprintln!("Let a view go (pid {}): {}", view.info.pid, if matches!(e, mpsc::TrySendError::Full(_)) { "it fell behind" } else { "it's gone" });
            false
        }
    });
}

/// Delivers a `"devices"` snapshot to every connected view and caches its serialized JSON line so
/// newly connecting views receive an ordered snapshot via an `Arc::clone` without locking `peers`
/// or serializing `DevicesView` under the global views mutex.
pub fn emit_devices(view: &crate::peers::DevicesView) {
    let Some(line) = line("devices", view) else { return };
    let Ok(mut v) = views().lock() else { return };
    v.latest_devices = Some(line.clone());
    if v.views.is_empty() {
        return;
    }
    v.views.retain(|view| match view.send(line.clone()) {
        Ok(()) => true,
        Err(e) => {
            eprintln!("Let a view go (pid {}): {}", view.info.pid, if matches!(e, mpsc::TrySendError::Full(_)) { "it fell behind" } else { "it's gone" });
            false
        }
    });
}

/// Delivers `board` to every connected view: views opting into `board_push` compute incremental
/// `board-push` deltas on their own writer thread (`windowfeed::Feed`), avoiding a ~2 MB full
/// serialization and socket transfer on every tick. Clones only the shared `Arc`, never the board.
pub fn emit_board(board: &Arc<crate::model::Board>) {
    if !any() {
        return;
    }
    let Ok(mut v) = views().lock() else { return };
    if v.views.is_empty() {
        return;
    }
    v.views.retain(|view| match view.send_board(Arc::clone(board)) {
        Ok(()) => true,
        Err(e) => {
            eprintln!("Let a view go (pid {}): {}", view.info.pid, if matches!(e, mpsc::TrySendError::Full(_)) { "it fell behind" } else { "it's gone" });
            false
        }
    });
}

/// Whether any app is connected.
pub fn any() -> bool {
    views().lock().is_ok_and(|v| !v.views.is_empty())
}

/// The apps connected, the latest last. One whose process has gone is left out: it's let go only
/// at the next write to it, a ping away at most.
pub fn list() -> Vec<Info> {
    let alive = crate::os::procs::alive;
    views().lock().map(|v| v.views.iter().filter(|view| alive(view.info.pid)).map(|view| view.info.clone()).collect()).unwrap_or_default()
}

/// Whether the process `pid` is one of Codealong's own windows: an app connected as a view, as the
/// server saw it (`seen_as_app`), not by what it says. What every check for a window asks.
pub fn is_window(pid: u32) -> bool {
    list().iter().any(|v| v.pid == pid && v.window)
}

/// Serves a view on its connection until it goes: `first` (computed outside the global views lock),
/// then whatever is emitted.
pub fn serve(stream: UnixStream, info: Info, first: impl FnOnce() -> Vec<Arc<str>>) {
    let initial_lines = first();
    serve_inner(stream, info, None::<fn() -> Arc<crate::model::Board>>, initial_lines, None, None::<fn()>);
}

/// Like `serve`, seeding the view's `windowfeed::Feed` from `initial_board` so views with
/// `info.board_push` receive a `board-push` full frame followed immediately by incremental deltas,
/// and delivering the latest cached `"devices"` event (or `fallback_devices`, computed outside the
/// global views lock when no `"devices"` event has been emitted yet) ahead of queued updates.
pub fn serve_with_board(
    stream: UnixStream,
    info: Info,
    initial_board: impl FnOnce() -> Arc<crate::model::Board>,
    fallback_devices: impl FnOnce() -> Option<Arc<str>>,
) {
    serve_with_board_hook(stream, info, initial_board, fallback_devices, None::<fn()>);
}

fn serve_with_board_hook(
    stream: UnixStream,
    info: Info,
    initial_board: impl FnOnce() -> Arc<crate::model::Board>,
    fallback_devices: impl FnOnce() -> Option<Arc<str>>,
    after_first: Option<impl FnOnce()>,
) {
    let need_fallback = views().lock().is_ok_and(|v| v.latest_devices.is_none());
    let fallback = if need_fallback { fallback_devices() } else { None };
    serve_inner(stream, info, Some(initial_board), Vec::new(), Some(fallback), after_first);
}

fn board_push_line(push: &crate::windowfeed::Push) -> Arc<str> {
    format!("{{\"event\":\"board-push\",\"payload\":{}}}\n", push.json.get()).into()
}

fn serve_inner(
    mut stream: UnixStream,
    info: Info,
    initial_board: Option<impl FnOnce() -> Arc<crate::model::Board>>,
    mut first_lines: Vec<Arc<str>>,
    fallback_devices: Option<Option<Arc<str>>>,
    after_first: Option<impl FnOnce()>,
) {
    // An app of another build is told so, and starts its own server, or gives way to the newer
    // app this one is (view.rs `follow`), rather than showing what it doesn't know.
    if foreign(&info) {
        if let Some(line) = line("foreign", &Value::Null) {
            let _ = stream.write_all(line.as_bytes());
        }
        return;
    }
    let uses_push = info.board_push;
    let mut feed = crate::windowfeed::Feed::default();
    let (tx, rx) = mpsc::sync_channel(QUEUE);
    let board: Arc<Mutex<Option<Arc<crate::model::Board>>>> = Default::default();
    let (id, first_snapshot, first_devices) = {
        let Ok(mut v) = views().lock() else { return };
        // Capture only immutable `Arc` snapshots under the global views mutex; encode and write
        // them after releasing the lock so no slow serialization or `peers.view()` call stalls
        // other connected views.
        let first_snapshot = initial_board.map(|get_board| get_board());
        let first_devices = fallback_devices.and_then(|fallback| v.latest_devices.clone().or(fallback));
        // One app at a time, the one opened last, as an app opening asks the others to quit
        // (view.rs `take_over`): two opened at once both found none to ask. The same app
        // connecting again (its server restarted) is neither.
        let other = |view: &&View| view.info.pid != info.pid;
        if v.views.iter().filter(other).any(|view| view.info.since > info.since) {
            if let Some(line) = line("quit", &Value::Null) {
                let _ = tx.try_send(Item::Line(line));
            }
        } else if let Some(quit) = line("quit", &Value::Null) {
            for view in v.views.iter().filter(other).filter(|view| view.info.since < info.since) {
                eprintln!("An app opened after it: telling the one before (pid {}) to quit.", view.info.pid);
                let _ = view.send(quit.clone());
            }
        }
        if let Some((_, reveal)) = v.show.take().filter(|(at, _)| at.elapsed() < SHOW_WAIT) {
            if let Some(line) = line("show", &reveal) {
                let _ = tx.try_send(Item::Line(line));
            }
        }
        let id = v.next;
        v.next += 1;
        // Whether it's taken for one of Codealong's own windows, which a refusal of an Allow or a
        // merge in the app would come down to.
        let seen = if info.window { "one of this build's windows" } else { "not seen as this build's app" };
        eprintln!("A view connected: pid {}, {} ({}), {seen}", info.pid, info.version, info.engine);
        v.views.push(View { id, info, tx, board: board.clone() });
        (id, first_snapshot, first_devices)
    };
    let ping = line("ping", &Value::Null).unwrap_or_else(|| "\n".into());
    let _ = stream.set_write_timeout(Some(WRITE_WAIT));
    let mut open = true;
    // Write initial board, cached/fallback devices, and static initial lines before draining `rx`
    // so their order ahead of queued updates is preserved while all serialization happens outside
    // the global views lock.
    if let Some(b) = first_snapshot {
        let first_board = if uses_push {
            feed.push(&b).ok().map(|p| board_push_line(&p)).or_else(|| line("board", &*b))
        } else {
            line("board", &*b)
        };
        if let Some(l) = first_board {
            if stream.write_all(l.as_bytes()).and_then(|_| stream.flush()).is_err() {
                open = false;
            }
        }
    }
    if open {
        if let Some(l) = first_devices {
            if stream.write_all(l.as_bytes()).and_then(|_| stream.flush()).is_err() {
                open = false;
            }
        }
    }
    if open {
        for l in first_lines.drain(..) {
            if stream.write_all(l.as_bytes()).and_then(|_| stream.flush()).is_err() {
                open = false;
                break;
            }
        }
    }
    if open {
        if let Some(hook) = after_first {
            hook();
        }
    }
    while open {
        let line = match rx.recv_timeout(PING) {
            Ok(Item::Line(line)) => line,
            // The latest board, whichever came last before it's written. Take the snapshot out
            // before encoding so the per-view board lock isn't held during `feed.push` / JSON
            // serialization (which would block `emit_board` while it holds `views()`).
            Ok(Item::Board) => {
                let next_board = board.lock().unwrap_or_else(|e| e.into_inner()).take();
                let Some(b) = next_board else { continue };
                let encoded = if uses_push {
                    feed.push(&b).ok().map(|p| board_push_line(&p)).or_else(|| line("board", &*b))
                } else {
                    line("board", &*b)
                };
                match encoded {
                    Some(l) => l,
                    None => continue,
                }
            }
            Err(RecvTimeoutError::Timeout) => ping.clone(),
            Err(RecvTimeoutError::Disconnected) => break,
        };
        if stream.write_all(line.as_bytes()).and_then(|_| stream.flush()).is_err() {
            break;
        }
    }
    if let Ok(mut v) = views().lock() {
        v.views.retain(|view| view.id != id);
    }
}

/// Shows a session, worktree, PR or todo in the latest view's main window (`Reveal` in api.ts).
/// The bundle id of that view's app, for the command to bring it forward by; None when no view is
/// connected, when the next one to connect within a minute shows it.
pub fn show(reveal: Value) -> Option<Option<String>> {
    let mut v = views().lock().ok()?;
    let line = line("show", &reveal)?;
    match v.views.last() {
        Some(view) => {
            let bundle = view.info.bundle.clone();
            let _ = view.send(line);
            Some(bundle)
        }
        None => {
            v.show = Some((Instant::now(), reveal));
            None
        }
    }
}

/// Sends `what` to the latest view without blocking the caller, invoking `on_answer(id, result)`
/// when `Request::ViewAnswer` arrives unless cancelled first via [`cancel_ask`].
pub fn start_ask(what: &str, payload: Value, on_answer: impl FnOnce(u64, Result<Value, String>) + Send + 'static) -> Result<u64, String> {
    let mut v = views().lock().map_err(|_| "Codealong's views are stuck.".to_string())?;
    let id = v.next;
    v.next += 1;
    let line = line("ask", &json!({ "id": id, "ask": what, "payload": payload })).ok_or("Couldn't write the question out.")?;
    let view = v.views.last().ok_or_else(|| format!("{NO_VIEW}, and its main window works that out."))?;
    view.send(line).map_err(|_| "Codealong's app isn't keeping up; ask again in a moment.".to_string())?;
    v.asks.insert(id, AskWaiter::Callback(Box::new(on_answer)));
    Ok(id)
}

/// Cancels a pending ask `id` if it has not already been answered. Returns `true` if `id` was
/// removed and `false` if an answer already claimed it.
pub fn cancel_ask(id: u64) -> bool {
    views().lock().ok().and_then(|mut v| v.asks.remove(&id)).is_some()
}

/// Asks the latest view `what` and waits, at most `wait`, for its answer.
pub fn ask(what: &str, payload: Value, wait: Duration) -> Result<Value, String> {
    let (tx, rx) = mpsc::channel();
    let id = {
        let mut v = views().lock().map_err(|_| "Codealong's views are stuck.".to_string())?;
        let id = v.next;
        v.next += 1;
        let line = line("ask", &json!({ "id": id, "ask": what, "payload": payload })).ok_or("Couldn't write the question out.")?;
        let view = v.views.last().ok_or_else(|| format!("{NO_VIEW}, and its main window works that out."))?;
        view.send(line).map_err(|_| "Codealong's app isn't keeping up; ask again in a moment.".to_string())?;
        v.asks.insert(id, AskWaiter::Channel(tx));
        id
    };
    let got = rx.recv_timeout(wait);
    let _ = cancel_ask(id);
    got.unwrap_or_else(|_| Err("Codealong's app didn't answer in time. Ask again once its main window is open.".into()))
}

/// A view's answer to ask `id`; one nobody waits for any more is dropped.
pub fn answer(id: u64, answer: Result<Value, String>) {
    let waiter = views().lock().ok().and_then(|mut v| v.asks.remove(&id));
    if let Some(waiter) = waiter {
        match waiter {
            AskWaiter::Channel(tx) => {
                let _ = tx.send(answer);
            }
            AskWaiter::Callback(cb) => cb(id, answer),
        }
    }
}

/// Tells every view whose app opened before `before` (every one, with none) to quit, as another app
/// takes their place or the server stops, and waits, at most `wait`, for them to go; one still
/// there then is ended.
pub fn quit_all(wait: Duration, before: Option<i64>) {
    let older = |i: &Info| before.is_none_or(|b| i.since < b);
    let pids: Vec<u32> = list().iter().filter(|i| older(i)).map(|i| i.pid).collect();
    if pids.is_empty() {
        return;
    }
    if let (Ok(v), Some(quit)) = (views().lock(), line("quit", &Value::Null)) {
        for view in v.views.iter().filter(|view| pids.contains(&view.info.pid)) {
            let _ = view.send(quit.clone());
        }
    }
    let alive = |pid: u32| pid != std::process::id() && crate::os::procs::alive(pid);
    let until = Instant::now() + wait;
    while pids.iter().any(|p| alive(*p)) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(100));
    }
    for pid in pids.iter().copied().filter(|p| alive(*p)) {
        eprintln!("A view (pid {pid}) didn't quit when asked; ending it.");
        let _ = crate::os::procs::signal(pid, crate::os::procs::Signal::Terminate);
    }
    // Gone, they'd be let go only at the next ping.
    if let Ok(mut v) = views().lock() {
        v.views.retain(|view| !pids.contains(&view.info.pid));
    }
}

/// Views are one set for the process, so tests across modules that connect mock views take turns.
#[cfg(test)]
pub(crate) fn test_turn() -> std::sync::MutexGuard<'static, ()> {
    static TURN: Mutex<()> = Mutex::new(());
    TURN.lock().unwrap_or_else(|e| e.into_inner())
}

/// Waits until every mock view registered under `pid` has been removed from the process-wide view
/// table (using `views().views`, not `list()`, which hides fake test PIDs).
#[cfg(test)]
pub(crate) fn test_gone(pid: u32) {
    let until = Instant::now() + Duration::from_secs(5);
    while views().lock().unwrap().views.iter().any(|v| v.info.pid == pid) && Instant::now() < until {
        emit("ping", &Value::Null);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!views().lock().unwrap().views.iter().any(|v| v.info.pid == pid), "mock view pid {pid} still registered");
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};

    /// Views are one set for the process, so the tests that connect them take turns.
    fn turn() -> std::sync::MutexGuard<'static, ()> {
        let guard = test_turn();
        if let Ok(mut v) = views().lock() {
            v.latest_devices = None;
        }
        guard
    }

    /// A view is one of Codealong's own windows only where the server sees it is: the process at
    /// the other end is the one it names, and the OS says it runs this build's binary. A view that
    /// names another process, runs another binary or another build, or whose process the OS can't
    /// say, isn't, whatever it sends.
    #[test]
    fn a_view_is_codealongs_own_window_only_as_the_server_sees_it() {
        let me = std::process::id();
        let app = Info { pid: me, engine: crate::serve::ENGINE.into(), ..Default::default() };
        let this = |_: u32| crate::serve::this_binary();
        assert!(seen_with(Some(me), &app, this), "this build's app");
        assert!(seen_as_app(Some(me), &app), "as the OS says this process runs");
        assert!(!seen_with(Some(me + 1), &app, this), "a view that names another process");
        assert!(!seen_with(None, &app, this), "a connection whose process the OS can't say");
        assert!(!seen_with(Some(me), &app, |_| Some(std::path::PathBuf::from("/usr/bin/nc"))), "another binary");
        assert!(!seen_with(Some(me), &app, |_| None), "a process the OS can't say what it runs");
        let other_build = Info { engine: "0000000000000000".into(), ..app.clone() };
        assert!(!seen_with(Some(me), &other_build, this), "another build of the app");
        // Nothing it sends makes it one.
        let claimed: Info = serde_json::from_value(json!({ "pid": me, "engine": crate::serve::ENGINE, "window": true })).unwrap();
        assert!(!claimed.window);
    }

    /// A view connected, once the server holds it: another of the same app's may be held already.
    fn connect(info: Info, first: Vec<&'static str>) -> BufReader<UnixStream> {
        let (server, client) = UnixStream::pair().unwrap();
        let (pid, before) = (info.pid, holding(info.pid));
        std::thread::spawn(move || serve(server, info, move || first.into_iter().map(|s| Arc::from(format!("{s}\n"))).collect()));
        let until = Instant::now() + Duration::from_secs(5);
        while holding(pid) == before && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
        BufReader::new(client)
    }

    /// How many of an app's connections the server holds.
    fn holding(pid: u32) -> usize {
        views().lock().unwrap().views.iter().filter(|v| v.info.pid == pid).count()
    }

    fn next(r: &mut BufReader<UnixStream>) -> Value {
        loop {
            let mut line = String::new();
            r.read_line(&mut line).unwrap();
            let v: Value = serde_json::from_str(&line).unwrap();
            if v["event"] != "ping" {
                return v;
            }
        }
    }

    /// Waits for the server to let go of an app's connections whose ends closed, writing to them
    /// as its pings do: on Windows a write to a socket whose other end closed can go through once,
    /// and only the next fails.
    fn gone(pid: u32) {
        let until = Instant::now() + Duration::from_secs(5);
        while holding(pid) > 0 && Instant::now() < until {
            emit("ping", &Value::Null);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_view_hears_what_it_starts_from_then_what_is_emitted() {
        let _t = turn();
        let mut r = connect(Info { pid: 4_000_001, ..Default::default() }, vec![r#"{"event":"board","payload":{"rev":1}}"#]);
        emit("hosted-stream", &json!({ "key": "k", "text": "hi" }));
        assert_eq!(next(&mut r)["payload"]["rev"], 1);
        let streamed = next(&mut r);
        assert_eq!((streamed["event"].as_str(), streamed["payload"]["text"].as_str()), (Some("hosted-stream"), Some("hi")));
        drop(r);
        // Its end closed, it's let go at the next write.
        emit("ping", &Value::Null);
        gone(4_000_001);
        assert_eq!(holding(4_000_001), 0, "held, alive or not: list leaves out the dead");
    }

    /// Two apps that both found none open to ask: the one opened last stays, whichever connects
    /// first, and the same app connecting again is told nothing.
    #[test]
    fn of_two_apps_the_one_opened_last_stays() {
        let _t = turn();
        let mut older = connect(Info { pid: 4_000_011, since: 1_000, ..Default::default() }, vec![]);
        let mut newer = connect(Info { pid: 4_000_012, since: 2_000, ..Default::default() }, vec![]);
        assert_eq!(next(&mut older)["event"], "quit");
        // The older one connecting after the newer is told to quit at once.
        let mut late = connect(Info { pid: 4_000_013, since: 500, ..Default::default() }, vec![]);
        assert_eq!(next(&mut late)["event"], "quit");
        // The newer one, connecting again as itself (its server restarted), is told nothing.
        let mut again = connect(Info { pid: 4_000_012, since: 2_000, ..Default::default() }, vec![]);
        emit("hosted-stream", &json!({ "key": "k" }));
        assert_eq!(next(&mut again)["event"], "hosted-stream");
        assert_eq!(next(&mut newer)["event"], "hosted-stream");
        drop((older, newer, late, again));
        emit("ping", &Value::Null);
        for pid in [4_000_011, 4_000_012, 4_000_013] {
            gone(pid);
        }
    }

    /// An app of another build is told so, and isn't taken on.
    #[test]
    fn an_app_of_another_build_is_told_so() {
        let _t = turn();
        let (server, client) = UnixStream::pair().unwrap();
        let info = Info { pid: 4_000_021, engine: "0000000000000000".into(), ..Default::default() };
        serve(server, info, Vec::new);
        let mut r = BufReader::new(client);
        assert_eq!(next(&mut r)["event"], "foreign");
        assert_eq!(holding(4_000_021), 0);
    }

    /// An app opening asks those opened before it to quit, not one opened after it, which a slow
    /// start let in first.
    #[test]
    fn taking_over_leaves_an_app_opened_later() {
        let _t = turn();
        // Live processes stand in for the apps, as `quit_all` asks of each whether it's there, and
        // ends one that doesn't quit; both opened at once, so neither connecting quits the other.
        let mut stand_ins: Vec<std::process::Child> = (0..2).map(|_| std::process::Command::new(crate::procs::posix_tool("sleep")).arg("30").spawn().unwrap()).collect();
        let (a, b) = (stand_ins[0].id(), stand_ins[1].id());
        let mut first = connect(Info { pid: a, since: 2_000, ..Default::default() }, vec![]);
        let mut second = connect(Info { pid: b, since: 2_000, ..Default::default() }, vec![]);
        // An app opened before them takes over: neither is told to quit.
        quit_all(Duration::from_millis(50), Some(1_000));
        emit("hosted-stream", &json!({ "key": "k" }));
        assert_eq!(next(&mut first)["event"], "hosted-stream");
        assert_eq!(next(&mut second)["event"], "hosted-stream");
        // One opened after them: both are, and ended when they don't go.
        quit_all(Duration::from_millis(50), Some(3_000));
        assert_eq!(next(&mut first)["event"], "quit");
        assert_eq!(next(&mut second)["event"], "quit");
        for child in &mut stand_ins {
            assert!(child.wait().is_ok_and(|s| !s.success()), "ended");
        }
        assert_eq!((holding(a), holding(b)), (0, 0));
    }

    /// Boards that come faster than an app takes them wait one at a time through `emit_board`:
    /// gating each writer right after its initial rev 0 board and publishing revs 1..=10 proves
    /// intermediate revisions are actually coalesced into a single `0 -> 10` delta for `board_push`
    /// subscribers and a single rev 10 full board for legacy subscribers, while side events arrive
    /// in full.
    #[test]
    fn boards_an_app_is_slow_to_take_wait_as_the_latest() {
        let _t = turn();
        let make_board = |rev: u64| {
            let mut s = crate::fixtures::session("claude:a:1");
            s.title = format!("rev {rev}");
            let mut lane = crate::fixtures::lane("/work/app", vec![s]);
            lane.detail = Some("x".repeat(256));
            crate::model::Board {
                rev,
                generated_at: 1_000 + rev as i64,
                lanes: vec![lane],
                ..Default::default()
            }
        };
        let connect_gated = |info: Info, initial: Arc<crate::model::Board>| {
            let (server, client) = UnixStream::pair().unwrap();
            let (ready_tx, ready_rx) = mpsc::channel();
            let (go_tx, go_rx) = mpsc::channel();
            let (pid, before) = (info.pid, holding(info.pid));
            std::thread::spawn(move || {
                serve_with_board_hook(
                    server,
                    info,
                    move || initial,
                    || None,
                    Some(move || {
                        let _ = ready_tx.send(());
                        let _ = go_rx.recv();
                    }),
                )
            });
            let until = Instant::now() + Duration::from_secs(5);
            while holding(pid) == before && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(5));
            }
            ready_rx.recv_timeout(Duration::from_secs(5)).expect("writer wrote initial board and reached gate");
            (BufReader::new(client), go_tx)
        };

        let initial = Arc::new(make_board(0));
        let (mut push_r, push_go) = connect_gated(Info { pid: 4_000_041, board_push: true, ..Default::default() }, Arc::clone(&initial));
        let (mut full_r, full_go) = connect_gated(Info { pid: 4_000_042, board_push: false, ..Default::default() }, Arc::clone(&initial));

        // Publish 10 boards while both writers are paused after rev 0: only one `Item::Board` slot
        // is queued per view, so revisions 1..=9 must coalesce into rev 10.
        for rev in 1..=10u64 {
            emit_board(&Arc::new(make_board(rev)));
            if rev == 5 {
                emit("hosted-stream", &json!({ "key": "k", "text": rev }));
            }
        }
        emit("side", &json!({ "done": true }));

        // Release both writers to drain their queues.
        push_go.send(()).unwrap();
        full_go.send(()).unwrap();

        // `board_push` subscriber gets exactly two frames: full rev 0, then ONE delta `0 -> 10`.
        let (mut push_board, mut push_frames, mut push_streams) = (None, Vec::new(), 0);
        loop {
            let e = next(&mut push_r);
            match e["event"].as_str() {
                Some("board-push") => {
                    let payload = serde_json::to_string(&e["payload"]).unwrap();
                    let (rev, base) = crate::windowfeed::push_meta(&payload).unwrap();
                    let is_full = e["payload"].get("full").is_some();
                    push_frames.push((is_full, base, rev));
                    let next_b = crate::windowfeed::apply_push(push_board.as_ref(), &payload).unwrap().expect("push chains cleanly");
                    push_board = Some(next_b);
                }
                Some("hosted-stream") => push_streams += 1,
                Some("side") => break,
                other => panic!("unexpected event for board_push view: {other:?}"),
            }
        }
        assert_eq!(push_frames, vec![(true, None, 0), (false, Some(0), 10)], "intermediate revisions must coalesce into one delta");
        let final_push = push_board.expect("final push board");
        assert_eq!((final_push.rev, final_push.lanes[0].sessions[0].title.as_str(), push_streams), (10, "rev 10", 1));
        assert_eq!(holding(4_000_041), 1, "board_push view still held");

        // Legacy subscriber gets exactly two full boards: rev 0, then ONE coalesced rev 10.
        let (mut full_revs, mut full_streams) = (Vec::new(), 0);
        loop {
            let e = next(&mut full_r);
            match e["event"].as_str() {
                Some("board") => full_revs.push(e["payload"]["rev"].as_u64().unwrap()),
                Some("hosted-stream") => full_streams += 1,
                Some("side") => break,
                other => panic!("unexpected event for full-board view: {other:?}"),
            }
        }
        assert_eq!(full_revs, vec![0, 10], "intermediate full boards must coalesce to latest");
        assert_eq!(full_streams, 1);
        assert_eq!(holding(4_000_042), 1, "full-board view still held");

        drop(push_r);
        drop(full_r);
        emit("ping", &Value::Null);
        gone(4_000_041);
        gone(4_000_042);
    }

    #[test]
    fn connecting_view_does_not_hold_global_lock_for_devices_and_orders_cached_devices_ahead_of_updates() {
        let _t = turn();

        // 1. While a connecting view runs its slow `fallback_devices` closure, existing views must
        //    continue receiving events immediately (proving `views()` is not held across it).
        let mut existing = connect(Info { pid: 4_000_061, since: 1_000, ..Default::default() }, vec![]);
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let (server_fb, client_fb) = UnixStream::pair().unwrap();
        let initial = Arc::new(crate::model::Board { rev: 1, ..Default::default() });
        let fallback_thread = std::thread::spawn(move || {
            serve_with_board(
                server_fb,
                Info { pid: 4_000_062, since: 1_000, board_push: true, ..Default::default() },
                move || initial,
                move || {
                    let _ = entered_tx.send(());
                    let _ = release_rx.recv();
                    line("devices", &crate::peers::DevicesView { enabled: false, ..Default::default() })
                },
            );
        });
        entered_rx.recv_timeout(Duration::from_secs(5)).expect("fallback entered");
        emit("hosted-stream", &json!({ "key": "k", "text": "unblocked" }));
        assert_eq!(next(&mut existing)["payload"]["text"], "unblocked");
        release_tx.send(()).unwrap();
        let mut fb_r = BufReader::new(client_fb);
        assert_eq!(next(&mut fb_r)["event"], "board-push");
        let fb_dev = next(&mut fb_r);
        assert_eq!((fb_dev["event"].as_str(), fb_dev["payload"]["enabled"].as_bool()), (Some("devices"), Some(false)));

        // 2. Once `emit_devices` caches a serialized snapshot, a newly connecting view uses the
        //    cached event without invoking `fallback_devices` and writes it strictly ahead of
        //    subsequent queued updates.
        let v1 = crate::peers::DevicesView { enabled: true, ..Default::default() };
        emit_devices(&v1);
        assert_eq!(next(&mut existing)["payload"]["enabled"], true);
        assert_eq!(next(&mut fb_r)["payload"]["enabled"], true);

        let (server_cached, client_cached) = UnixStream::pair().unwrap();
        let (ready_tx, ready_rx) = mpsc::channel();
        let (go_tx, go_rx) = mpsc::channel();
        let initial2 = Arc::new(crate::model::Board { rev: 2, ..Default::default() });
        let cached_thread = std::thread::spawn(move || {
            serve_with_board_hook(
                server_cached,
                Info { pid: 4_000_063, since: 1_000, board_push: true, ..Default::default() },
                move || initial2,
                || panic!("cached devices snapshot should bypass fallback_devices"),
                Some(move || {
                    let _ = ready_tx.send(());
                    let _ = go_rx.recv();
                }),
            );
        });
        ready_rx.recv_timeout(Duration::from_secs(5)).expect("cached view wrote initial board + cached devices");
        let v2 = crate::peers::DevicesView { enabled: false, ..Default::default() };
        emit_devices(&v2);
        go_tx.send(()).unwrap();

        let mut cached_r = BufReader::new(client_cached);
        assert_eq!(next(&mut cached_r)["event"], "board-push");
        let first_dev = next(&mut cached_r);
        let second_dev = next(&mut cached_r);
        assert_eq!((first_dev["event"].as_str(), first_dev["payload"]["enabled"].as_bool()), (Some("devices"), Some(true)));
        assert_eq!((second_dev["event"].as_str(), second_dev["payload"]["enabled"].as_bool()), (Some("devices"), Some(false)));

        drop((existing, fb_r, cached_r));
        emit("ping", &Value::Null);
        for pid in [4_000_061, 4_000_062, 4_000_063] {
            gone(pid);
        }
        fallback_thread.join().unwrap();
        cached_thread.join().unwrap();
    }

    #[test]
    fn an_ask_goes_to_the_latest_view_and_waits_for_its_answer() {
        let _t = turn();
        assert!(ask("board-ask", json!({}), Duration::from_millis(50)).unwrap_err().contains(NO_VIEW));
        let mut r = connect(Info { pid: 4_000_002, ..Default::default() }, vec![]);
        let asking = std::thread::spawn(|| ask("board-ask", json!({ "board": "b1" }), Duration::from_secs(5)));
        let asked = next(&mut r);
        assert_eq!((asked["event"].as_str(), asked["payload"]["ask"].as_str(), asked["payload"]["payload"]["board"].as_str()), (Some("ask"), Some("board-ask"), Some("b1")));
        answer(asked["payload"]["id"].as_u64().unwrap(), Ok(json!({ "cards": 3 })));
        assert_eq!(asking.join().unwrap().unwrap()["cards"], 3);
        drop(r);
        emit("ping", &Value::Null);
        gone(4_000_002);
    }

    #[test]
    fn a_show_with_no_view_waits_for_the_next_one() {
        let _t = turn();
        assert_eq!(show(json!({ "kind": "session", "key": "k1" })), None);
        let mut r = connect(Info { pid: 4_000_003, bundle: Some("app.codealong.desktop".into()), ..Default::default() }, vec![]);
        let shown = next(&mut r);
        assert_eq!((shown["event"].as_str(), shown["payload"]["key"].as_str()), (Some("show"), Some("k1")));
        // With one connected, it shows there at once, and says which app to bring forward.
        assert_eq!(show(json!({ "kind": "session", "key": "k2" })), Some(Some("app.codealong.desktop".into())));
        assert_eq!(next(&mut r)["payload"]["key"], "k2");
        drop(r);
        emit("ping", &Value::Null);
        gone(4_000_003);
    }

    #[test]
    fn board_push_view_receives_full_then_deltas_and_reconstructs_boards() {
        let _t = turn();
        let b1 = crate::model::Board {
            rev: 1,
            generated_at: 1_000,
            lanes: vec![crate::fixtures::lane("/work/app", vec![crate::fixtures::session("claude:a:1")])],
            ..Default::default()
        };
        let mut b2 = b1.clone();
        b2.rev = 2;
        b2.generated_at = 2_000;
        b2.lanes[0].sessions[0].title = "Updated title".into();

        let (server, client) = UnixStream::pair().unwrap();
        let pid = 4_000_055;
        let before = holding(pid);
        let first_board = Arc::new(b1.clone());
        std::thread::spawn(move || {
            serve_with_board(
                server,
                Info { pid, board_push: true, ..Default::default() },
                move || first_board,
                || None,
            )
        });
        let until = Instant::now() + Duration::from_secs(5);
        while holding(pid) == before && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
        let mut r = BufReader::new(client);

        // First message is a `board-push` full frame.
        let e1 = next(&mut r);
        assert_eq!(e1["event"], "board-push");
        assert!(e1["payload"].get("full").is_some(), "{e1}");
        let rec1 = crate::windowfeed::apply_push(None, &serde_json::to_string(&e1["payload"]).unwrap()).unwrap().unwrap();
        assert_eq!(rec1.rev, 1);

        // Subsequent `emit_board` sends a delta referencing base=1, rev=2.
        emit_board(&Arc::new(b2));
        let e2 = next(&mut r);
        assert_eq!(e2["event"], "board-push");
        assert!(e2["payload"].get("full").is_none(), "expected delta: {e2}");
        assert_eq!((e2["payload"]["base"].as_u64(), e2["payload"]["rev"].as_u64()), (Some(1), Some(2)));
        let rec2 = crate::windowfeed::apply_push(Some(&rec1), &serde_json::to_string(&e2["payload"]).unwrap()).unwrap().unwrap();
        assert_eq!(rec2.lanes[0].sessions[0].title, "Updated title");
        assert_eq!(rec2.rev, 2);

        drop(r);
        emit("ping", &Value::Null);
        gone(pid);
    }
}
