//! The app's side of Codealong's server (serve.rs): the app is a view of it. As it opens it takes
//! the place of an app already open (`take_over`), finds the server or starts one, replacing one
//! built with another engine (`serve::ensure`), and connects as a view (`follow`), which it does
//! again whenever the server goes (relaunched for a new engine, crashed, stopped): the windows go
//! on showing the last board meanwhile. What the server publishes it keeps a copy of (`Mirror`),
//! which the app's own commands read (the floating bar's feed, the peek, the Dock icon), and hands
//! on to the windows as they've always heard it. A window's command that reads or changes what the
//! server holds goes to it (`call`, lib.rs `forward`).
//!
//! The board's `rev` is the app's own, counted up with every board it takes, so a window's board
//! is never taken for newer than a new server's, whose count starts again.
//!
//! A server that can't be started as a job of its own (launchd turning it away) is run in the app
//! instead, as the engine always was, and goes when the app does.

use std::io::{BufRead, BufReader, Write};
use crate::os::sock::UnixStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, RwLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use serde_json::Value;

use crate::model::{Board, Lane, Notice};
use crate::server::{self, Request};
use crate::{calls, serve, views};

/// How long a window's command may wait on the server: a worktree's teardown or a review's start
/// takes minutes at most.
const CALL_WAIT: Duration = Duration::from_secs(600);

/// A server that sends nothing for this long, not even a ping, is taken to be gone.
const SILENT: Duration = Duration::from_secs(20);

/// How many starts in a row may fail before the server is run in the app.
const STARTS: u32 = 3;

/// The board as the server last published it.
#[derive(Clone)]
pub struct Mirror(Arc<RwLock<Arc<Board>>>);

impl Mirror {
    pub fn new() -> Mirror {
        Mirror(Arc::new(RwLock::new(Arc::new(crate::engine::starting_board()))))
    }

    pub fn board(&self) -> Arc<Board> {
        self.0.read().map(|b| Arc::clone(&b)).unwrap_or_else(|_| Arc::new(Board::default()))
    }

    pub fn read<T>(&self, f: impl FnOnce(&Board) -> T) -> T {
        let held = self.0.read().ok().map(|b| b.clone());
        match held {
            Some(b) => f(&b),
            None => f(&Board::default()),
        }
    }
}

/// How a board update in `Mirror` should be fanned out to Tauri windows (`lib.rs`).
pub enum BoardOut<'a> {
    /// Prebuilt `BoardPush` translated directly from a server `board-push` or local-notice delta,
    /// ready to emit to windows without re-serializing or re-hashing the board.
    Push(crate::windowfeed::Push),
    /// Raw server `"board"` JSON (when local notices didn't alter it) for `Feed::push_raw`.
    Raw(&'a str),
    /// No prebuilt push available; fall back to `Feed::push`.
    Full,
}

/// What the app does with what the server tells it.
pub struct Hooks {
    /// A board, once it's in the mirror, with the push or raw server JSON for window fan-out.
    pub board: Box<dyn Fn(&Board, BoardOut<'_>) + Send>,
    /// Your other devices, as Settings › Devices and the views show them, with their worktrees.
    pub devices: Box<dyn Fn(&[Lane], Value) + Send>,
    /// A session, worktree, PR or todo to show in the main window.
    pub show: Box<dyn Fn(Value) + Send>,
    /// A question for the windows (a board to work out), answered on a thread of its own.
    pub ask: Arc<dyn Fn(&str, Value) -> Result<Value, String> + Send + Sync>,
    /// Anything else, for the windows as it came.
    pub event: Box<dyn Fn(&str, Value) + Send>,
    /// Another app opened, or the server was stopped: this one quits.
    pub quit: Box<dyn Fn() + Send>,
    /// The app connected to its server, or lost it, which the menu bar item shows (menubar.rs).
    pub connected: Box<dyn Fn(bool) + Send>,
}

/// The app is quitting with its server (the menu bar's Quit and stop server): it doesn't connect
/// to one or start one again.
static LEAVING: AtomicBool = AtomicBool::new(false);

/// The app runs the server in itself, its starts as a job of its own having failed (`follow`).
static IN_APP: AtomicBool = AtomicBool::new(false);

/// Whether the app runs the server in itself, where it goes when the app does and can't be
/// started again without it (the menu bar's Restart server).
pub fn server_in_app() -> bool {
    IN_APP.load(Ordering::Relaxed)
}

/// Stops the app following its server: once that's gone, the app quits rather than starting
/// another. The server's stop tells the app to quit as well.
pub fn leave() {
    LEAVING.store(true, Ordering::Relaxed);
}

/// One line from the server.
#[derive(Deserialize)]
struct Event<'a> {
    event: String,
    #[serde(borrow)]
    payload: &'a RawValue,
}

/// What this app says of itself as it connects. `bundle` is its bundle's id when it runs from one,
/// which the `codealong` command brings it forward by; `since` when it opened.
pub fn info(bundle: Option<String>, since: i64) -> views::Info {
    let exe = serve::this_binary().map(|p| p.to_string_lossy().into_owned());
    views::Info { pid: std::process::id(), version: env!("CARGO_PKG_VERSION").to_string(), engine: serve::ENGINE.to_string(), bundle, since, exe, board_push: true, window: false }
}

/// The last app opened wins, as it always has: one connected to the server is asked to quit, and
/// one from before there were servers, which runs its own engine, quits as it did
/// (`server::take_over`). One opened after this one (`since`), which a slow start can let in
/// first, is left be: it's this one that goes (`follow`). An app opened with arguments that aren't
/// a command leaves the one open be and says why.
pub fn take_over(opened_plainly: bool, since: i64) -> Result<(), String> {
    let Some(status) = serve::running() else { return Ok(()) };
    if !serve::is_server(&status) {
        return server::take_over(opened_plainly);
    }
    // A copy started with arguments that aren't a command (a typo, a debug build run by hand)
    // leaves the server be, app or none: it would otherwise replace it with its own build.
    if !opened_plainly {
        let pid = status.views.last().map_or(status.pid, |v| v.pid);
        return Err(format!("Codealong is already running (pid {pid}), and that isn't a codealong command: see codealong --help."));
    }
    if status.views.is_empty() {
        return Ok(());
    }
    match server::ask_within(&Request::TakeViews { since: Some(since) }, Duration::from_secs(15)) {
        Some(Ok(_)) => Ok(()),
        // A server too busy to answer: the apps it has are ended here instead.
        _ => {
            for view in status.views.iter().filter(|v| v.since < since) {
                // One gone by now is refused.
                let _ = crate::os::procs::signal(view.pid, crate::os::procs::Signal::Terminate);
            }
            Ok(())
        }
    }
}

/// Follows the server for as long as the app runs, on a thread of its own: starting it when none
/// answers, and connecting again whenever it goes.
pub fn follow(mirror: Mirror, me: views::Info, hooks: Hooks) {
    let _ = std::thread::Builder::new().name("server".into()).spawn(move || {
        let mut taken = Taken::default();
        let mut failed = 0u32;
        let mut here = false;
        loop {
            if LEAVING.load(Ordering::Relaxed) {
                (hooks.quit)();
                return;
            }
            let found = serve::ensure_held(true, Some(me.since), &mut |w| say_wait(&hooks, Some(w)));
            // An app opened after this one, of another build, replaced the server: this one, the
            // older, gives way rather than replacing it back.
            if found.as_ref().is_err_and(|e| e == serve::GIVE_WAY) {
                (hooks.quit)();
                return;
            }
            // The server runs but is too busy to answer: no failed start, so no server in the app.
            // The wait goes on, its loading screen as it was, with the start lock let go of a
            // moment for the commands waiting on it.
            if found.as_ref().is_err_and(|e| e == serve::BUSY) {
                std::thread::sleep(Duration::from_millis(500));
                continue;
            }
            // An app from before there were servers, opened after this one, quits this one as it
            // takes the socket; one that answers here anyway (it opened as this one did) runs its
            // own engine and takes no views, so this one, the last opened, takes over from it.
            if let Some((s, _)) = found.as_ref().ok().filter(|(s, _)| !serve::is_server(s)) {
                eprintln!("An older Codealong (pid {}) answers on the socket; taking over from it.", s.pid);
                if let Err(e) = server::take_over(true) {
                    eprintln!("Couldn't take over from it: {e}");
                }
                std::thread::sleep(Duration::from_millis(500));
                continue;
            }
            let one = match found {
                Ok((_, one)) => one,
                Err(e) => {
                failed += 1;
                eprintln!("Couldn't start Codealong's server ({failed}): {e}");
                // Tried once: a start that failed partway may have left some of it running.
                if failed >= STARTS && !here {
                    here = true;
                    eprintln!("Running Codealong's server in the app instead: it goes when the app does.");
                    match serve::start() {
                        Ok(_) => IN_APP.store(true, Ordering::Relaxed),
                        Err(e) => eprintln!("Couldn't run Codealong's server in the app either: {e}"),
                    }
                }
                    std::thread::sleep(Duration::from_secs(2));
                    continue;
                }
            };
            failed = 0;
            let listened = listen(&mirror, &me, &hooks, &mut taken, one);
            if set_connected(false) {
                (hooks.connected)(false);
            }
            match listened {
                Ok(()) => eprintln!("Codealong's server closed the connection; connecting again."),
                Err(e) => eprintln!("Lost Codealong's server ({e}); connecting again."),
            }
            std::thread::sleep(Duration::from_millis(300));
        }
    });
}

/// What the app's start waits on while its windows have no board yet (serve.rs `Waiting`), for
/// their loading screens to say (src/serverWait.ts) rather than only reading sessions: a switch to
/// a new build has taken minutes. Gone once the server's first board is in.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ServerWait {
    pub kind: WaitKind,
    /// When it began, in ms.
    pub since: i64,
    /// A switch you can stop waiting on, ending the server and what it carries over for a fresh
    /// one (serve.rs `start_fresh`).
    pub can_stop: bool,
    /// This machine's load as it was read when this was sent or asked for (`server_wait`).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub load: Option<crate::model::Load>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(rename = "ServerWaitKind"))]
#[serde(rename_all = "camelCase")]
pub enum WaitKind {
    Starting,
    Switching,
    Replacing,
    Busy,
}

impl ServerWait {
    fn of(w: serve::Waiting) -> ServerWait {
        let (kind, since, can_stop) = match w {
            serve::Waiting::Starting { since } => (WaitKind::Starting, since, false),
            serve::Waiting::Switching { since, can_stop } => (WaitKind::Switching, since, can_stop),
            serve::Waiting::Replacing { since } => (WaitKind::Replacing, since, false),
            serve::Waiting::Busy { since, can_stop } => (WaitKind::Busy, since, can_stop),
        };
        ServerWait { kind, since, can_stop, load: None }
    }
}

/// What the start waits on now, without the load.
static WAIT: Mutex<Option<ServerWait>> = Mutex::new(None);

/// What the start waits on now, with this machine's load read now: for a window that opens
/// after it was sent, and for the loading screen to read again as a wait goes on.
pub fn server_wait() -> Option<ServerWait> {
    let held = WAIT.lock().ok()?.clone()?;
    Some(ServerWait { load: crate::load::now(), ..held })
}

/// Keeps what the start waits on (None: nothing, the server's board is in) and tells the windows
/// when it changed.
fn say_wait(hooks: &Hooks, w: Option<serve::Waiting>) {
    let next = w.map(ServerWait::of);
    let Ok(mut held) = WAIT.lock() else { return };
    if *held == next {
        return;
    }
    *held = next;
    drop(held);
    let payload = server_wait();
    (hooks.event)("server-wait", serde_json::to_value(payload).unwrap_or(Value::Null));
}

/// Whether the app is connected to its own server, which a window's command waits for (`call`).
fn connection() -> &'static (Mutex<bool>, Condvar) {
    static CONNECTED: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());
    &CONNECTED
}

/// Says whether the app is connected, and whether that changed.
fn set_connected(on: bool) -> bool {
    let (held, changed) = connection();
    let Ok(mut c) = held.lock() else { return false };
    let was = std::mem::replace(&mut *c, on);
    changed.notify_all();
    was != on
}

/// Whether the app is connected to its own server now.
pub fn connected() -> bool {
    connection().0.lock().is_ok_and(|c| *c)
}

/// Waits, at most `within`, for the app to be connected to its own server.
fn wait_connected(within: Duration) -> bool {
    let (held, changed) = connection();
    let Ok(c) = held.lock() else { return false };
    changed.wait_timeout_while(c, within, |on| !*on).is_ok_and(|(on, _)| *on)
}

/// Connects as a view and takes what the server sends until it stops. The server's first board
/// says it took this app as its view; one of another build says so instead (`views::serve`). The
/// start lock (`one`) is let go once it has, so this app is on the server before any other app
/// starting decides whether to replace it.
fn listen(mirror: &Mirror, me: &views::Info, hooks: &Hooks, taken: &mut Taken, one: crate::store::Lock) -> std::io::Result<()> {
    taken.server_rev = None;
    taken.min_server_rev = None;
    let mut one = Some(one);
    let mut stream = UnixStream::connect(server::path())?;
    stream.set_read_timeout(Some(SILENT))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    let mut text = serde_json::to_string(&Request::Subscribe { view: me.clone() }).map_err(std::io::Error::other)?;
    text.push('\n');
    stream.write_all(text.as_bytes())?;
    stream.flush()?;
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    loop {
        line.clear();
        if reader.read_line(&mut line)? == 0 {
            return Ok(());
        }
        let Ok(e) = serde_json::from_str::<Event>(&line) else {
            eprintln!("A line from Codealong's server didn't read: {}", crate::util::truncate(&line, 120));
            continue;
        };
        match e.event.as_str() {
            "foreign" => return Err(std::io::Error::other("the server is another build's")),
            "board" | "board-push" => {
                if set_connected(true) {
                    (hooks.connected)(true);
                }
                one.take();
                say_wait(hooks, None);
            }
            _ => {}
        }
        if take(mirror, hooks, taken, &e.event, e.payload) == TakeOutcome::Reconnect {
            return Err(std::io::Error::other("board stream diverged; reconnecting"));
        }
    }
}

/// Whether `listen` should keep reading this subscription or reconnect for a fresh ordered snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TakeOutcome {
    Continue,
    Reconnect,
}

/// What the app keeps of what it took: the count it gives each board (`rev`), the server's own
/// notices on the last one, and its own files' problems it said beside them.
#[derive(Default)]
struct Taken {
    rev: u64,
    /// The server's own board revision as last applied, for chaining `board-push` deltas.
    /// `Option<u64>` so a cold-start `starting_board()` full frame at rev 0 is a valid baseline.
    server_rev: Option<u64>,
    /// Floor set after an out-of-band `Request::Board` resync so stale frames still queued on this
    /// connection (`rev <= min_server_rev`) are discarded instead of rolling back or re-resyncing.
    min_server_rev: Option<u64>,
    notices: Vec<Notice>,
    local: Vec<(String, String)>,
}

impl Taken {
    /// The server's notices, and what the app couldn't write of its own files (its windows'
    /// places, the desktop's cards), which the server can't see.
    fn notices(&self) -> Vec<Notice> {
        let mine = self.local.iter().filter(|(file, _)| !self.notices.iter().any(|n| n.key == *file)).map(|(file, why)| crate::engine::store_notice(file, why));
        self.notices.iter().cloned().chain(mine).collect()
    }

    /// Puts `board` in the mirror, counted on from the last, and hands it on without holding the
    /// mirror lock across the downstream window fan-out.
    fn hand_on<'a>(&mut self, mirror: &Mirror, hooks: &Hooks, mut board: Board, build_out: impl FnOnce(&Board, u64, u64) -> BoardOut<'a>) {
        let prev_rev = self.rev;
        self.rev += 1;
        board.rev = self.rev;
        board.notices = self.notices();
        let out = build_out(&board, prev_rev, self.rev);
        let shared = Arc::new(board);
        if let Ok(mut held) = mirror.0.write() {
            *held = shared.clone();
        }
        (hooks.board)(&shared, out);
    }
}

/// The app's own files' problems now (`store::problems`).
fn local_problems() -> Vec<(String, String)> {
    let mut found = crate::store::problems(&crate::config::support_dir());
    found.sort();
    found
}

fn resync_board() -> Result<Board, String> {
    match server::ask_within(&Request::Board, Duration::from_secs(10)) {
        Some(Ok(v)) => serde_json::from_value::<Board>(v).map_err(|e| format!("The server's board resync didn't read: {e}")),
        Some(Err(e)) => Err(format!("The server's board resync failed: {e}")),
        None => Err("The server didn't answer the board resync.".into()),
    }
}

/// What the app does with one event.
fn take(mirror: &Mirror, hooks: &Hooks, taken: &mut Taken, event: &str, payload: &RawValue) -> TakeOutcome {
    take_with(mirror, hooks, taken, event, payload, resync_board, local_problems)
}

fn take_with(
    mirror: &Mirror,
    hooks: &Hooks,
    taken: &mut Taken,
    event: &str,
    payload: &RawValue,
    mut resync: impl FnMut() -> Result<Board, String>,
    mut problems: impl FnMut() -> Vec<(String, String)>,
) -> TakeOutcome {
    match event {
        // A ping comes every few seconds: one of the app's own files going wrong, or right again,
        // is said then, where an idle server publishes no board to say it with.
        "ping" => {
            let now = problems();
            if now != taken.local {
                taken.local = now;
                let board = (*mirror.board()).clone();
                taken.hand_on(mirror, hooks, board, |board, prev_rev, rev| {
                    let push = if prev_rev > 0 {
                        crate::windowfeed::notices_push(prev_rev, rev, &board.notices)
                    } else {
                        crate::windowfeed::full_push(board, rev)
                    };
                    push.map(BoardOut::Push).unwrap_or(BoardOut::Full)
                });
            }
            TakeOutcome::Continue
        }
        "board" => {
            // A board follows a change to config.toml within moments: the app reads it then too.
            crate::config::follow_file();
            let board: Board = match serde_json::from_str(payload.get()) {
                Ok(b) => b,
                Err(e) => {
                    eprintln!("The server's board didn't read: {e}");
                    return TakeOutcome::Continue;
                }
            };
            if taken.min_server_rev.is_some_and(|min| board.rev <= min) {
                return TakeOutcome::Continue;
            }
            taken.min_server_rev = None;
            taken.server_rev = Some(board.rev);
            taken.notices = board.notices.clone();
            taken.local = problems();
            let has_local = !taken.local.is_empty();
            taken.hand_on(mirror, hooks, board, |_, _, _| {
                if has_local {
                    BoardOut::Full
                } else {
                    BoardOut::Raw(payload.get())
                }
            });
            TakeOutcome::Continue
        }
        "board-push" => {
            crate::config::follow_file();
            let (incoming_rev, incoming_base) = match crate::windowfeed::push_meta(payload.get()) {
                Ok(meta) => meta,
                Err(e) => {
                    eprintln!("The server's board-push didn't read: {e}");
                    return TakeOutcome::Reconnect;
                }
            };
            if let Some(min) = taken.min_server_rev {
                if incoming_rev <= min {
                    return TakeOutcome::Continue;
                }
                // If an out-of-band resync landed on `min` while the writer coalesced across it
                // (e.g. `base=11, rev=14` over `min=12`), the stream's delta chain no longer
                // aligns with `min`: reconnect for an ordered snapshot instead of looping full
                // `Request::Board` resyncs.
                if incoming_base.is_some_and(|base| base != min) {
                    eprintln!("The server's board-push straddled resync rev {min} (got base={incoming_base:?}, rev={incoming_rev}); reconnecting.");
                    return TakeOutcome::Reconnect;
                }
            }
            // Borrow the mirror's `Arc<Board>` directly without cloning it; server-only notices
            // are supplied out-of-band so local app notices never leak into `taken.notices`.
            let current = mirror.board();
            let applied = crate::windowfeed::apply_push_with_notices(
                taken.server_rev.map(|rev| (&*current, rev)),
                Some(&taken.notices),
                payload.get(),
            );
            let (board, resynced) = match applied {
                Ok(Some(b)) => (b, false),
                Ok(None) => {
                    if taken.min_server_rev.is_some() {
                        eprintln!("The server's board-push failed to chain after resync; reconnecting.");
                        return TakeOutcome::Reconnect;
                    }
                    match resync() {
                        Ok(b) => (b, true),
                        Err(e) => {
                            eprintln!("{e}; reconnecting.");
                            return TakeOutcome::Reconnect;
                        }
                    }
                }
                Err(e) => {
                    eprintln!("The server's board-push didn't read: {e}; reconnecting.");
                    return TakeOutcome::Reconnect;
                }
            };
            taken.server_rev = Some(board.rev);
            taken.min_server_rev = resynced.then_some(board.rev);
            taken.notices = board.notices.clone();
            taken.local = problems();
            let has_local = !taken.local.is_empty();
            taken.hand_on(mirror, hooks, board, |board, prev_rev, rev| {
                let push = if resynced {
                    crate::windowfeed::full_push(board, rev)
                } else {
                    crate::windowfeed::translate_push(payload.get(), board, prev_rev, rev, &current.notices, has_local)
                };
                push.map(BoardOut::Push).unwrap_or(BoardOut::Full)
            });
            TakeOutcome::Continue
        }
        "devices" => {
            #[derive(Deserialize, Default)]
            #[serde(default)]
            struct Lanes {
                lanes: Vec<Lane>,
            }
            let lanes: Lanes = serde_json::from_str(payload.get()).unwrap_or_default();
            if let Ok(view) = serde_json::from_str(payload.get()) {
                (hooks.devices)(&lanes.lanes, view);
            }
            TakeOutcome::Continue
        }
        "show" => {
            if let Ok(reveal) = serde_json::from_str(payload.get()) {
                (hooks.show)(reveal);
            }
            TakeOutcome::Continue
        }
        "ask" => {
            #[derive(Deserialize)]
            struct Ask {
                id: u64,
                ask: String,
                payload: Value,
            }
            let Ok(a) = serde_json::from_str::<Ask>(payload.get()) else { return TakeOutcome::Continue };
            let answer = hooks.ask.clone();
            std::thread::spawn(move || {
                let got = answer(&a.ask, a.payload);
                let (result, error) = match got {
                    Ok(v) => (v, None),
                    Err(e) => (Value::Null, Some(e)),
                };
                let _ = server::ask_within(&Request::ViewAnswer { id: a.id, result, error }, Duration::from_secs(10));
            });
            TakeOutcome::Continue
        }
        "quit" => {
            (hooks.quit)();
            TakeOutcome::Continue
        }
        other => {
            if let Ok(v) = serde_json::from_str(payload.get()) {
                (hooks.event)(other, v);
            }
            TakeOutcome::Continue
        }
    }
}

/// How long a window's command waits for the app to be connected to its own server: one starting
/// as the app opens, or being replaced, is there within seconds, and three starts that fail
/// before the app runs one itself take a minute.
const UP_WAIT: Duration = Duration::from_secs(90);

/// How long a command only a window makes is sent again to a server that doesn't have this app as a
/// view (`calls::NOT_CONNECTED`): the app hears within moments that its connection went, and is
/// connected again in under a second.
const SEEN_WAIT: Duration = Duration::from_secs(10);

/// A window's command, answered by the server (calls.rs). One asked while the app isn't connected
/// to its own server (it's starting, being replaced, or another build's that this app replaces)
/// waits until it is, as the windows ask theirs as they open. One that reached a server is never
/// sent again, but for one the server turned away undone: as another build's, or, for what only a
/// window does, before it had this app as a view.
pub fn call(name: &str, args: Value) -> Result<Value, String> {
    let until = std::time::Instant::now() + UP_WAIT;
    let mut unseen = None;
    let req = Request::Call { name: name.to_string(), args, engine: Some(serve::ENGINE.to_string()), exe: serve::this_binary().map(|p| p.to_string_lossy().into_owned()) };
    loop {
        let left = until.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() || !wait_connected(left) {
            return Err("Codealong's server isn't answering; it's being started again. Try again in a moment.".into());
        }
        // Not connected after all (it went since), or another build's, which didn't run it: nothing
        // happened, so it's sent again once this app is on its own server.
        let Ok(stream) = UnixStream::connect(server::path()) else {
            std::thread::sleep(Duration::from_millis(100));
            continue;
        };
        match server::ask_on(stream, &req, CALL_WAIT) {
            Some(Err(e)) if turned_away(&e, &mut unseen) => std::thread::sleep(Duration::from_millis(200)),
            answer => return finish(answer),
        }
    }
}

/// Whether the server's answer `e` says it ran nothing and the command is to be sent again: it's
/// another build's, or doesn't have this app as a view yet, which it said first at `unseen`.
fn turned_away(e: &str, unseen: &mut Option<std::time::Instant>) -> bool {
    e == server::FOREIGN_CALL || e == calls::NOT_CONNECTED && unseen.get_or_insert_with(std::time::Instant::now).elapsed() < SEEN_WAIT
}

/// What a call that reached the server came to. One whose connection went before an answer may
/// have done something, so it's never sent again.
fn finish(answer: Option<Result<Value, String>>) -> Result<Value, String> {
    match answer {
        Some(answer) => answer,
        None => Err("Codealong's server went before it answered: what you asked may or may not have been done.".into()),
    }
}

/// `call`, its answer read as `T`.
pub fn call_as<T: serde::de::DeserializeOwned>(name: &str, args: Value) -> Result<T, String> {
    serde_json::from_value(call(name, args)?).map_err(|e| format!("The server's answer to {name} didn't read: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    fn hooks(heard: Arc<Mutex<Vec<String>>>) -> Hooks {
        let (b, d, s, e) = (heard.clone(), heard.clone(), heard.clone(), heard.clone());
        Hooks {
            board: Box::new(move |board, _| b.lock().unwrap().push(format!("board {} {}", board.rev, board.loading))),
            devices: Box::new(move |lanes, _| d.lock().unwrap().push(format!("devices {}", lanes.len()))),
            show: Box::new(move |r| s.lock().unwrap().push(format!("show {}", r["key"]))),
            ask: Arc::new(|_, _| Ok(Value::Null)),
            event: Box::new(move |name, v| e.lock().unwrap().push(format!("{name} {v}"))),
            quit: Box::new(|| {}),
            connected: Box::new(|_| {}),
        }
    }

    fn raw(text: &str) -> Box<RawValue> {
        RawValue::from_string(text.to_string()).unwrap()
    }

    #[test]
    fn each_board_taken_counts_on_from_the_last_whatever_the_server_counts() {
        let heard = Arc::new(Mutex::new(Vec::new()));
        let (mirror, h, mut taken) = (Mirror::new(), hooks(heard.clone()), Taken::default());
        // The server's count, and a new server's starting again, are the app's own count up.
        for server_rev in [40, 41, 1] {
            let board = Board { rev: server_rev, loading: false, ..Default::default() };
            take(&mirror, &h, &mut taken, "board", &raw(&serde_json::to_string(&board).unwrap()));
        }
        assert_eq!(*heard.lock().unwrap(), ["board 1 false", "board 2 false", "board 3 false"]);
        assert_eq!(mirror.board().rev, 3);
    }

    #[test]
    fn what_the_windows_hear_goes_to_them_as_it_came() {
        let heard = Arc::new(Mutex::new(Vec::new()));
        let (mirror, h, mut taken) = (Mirror::new(), hooks(heard.clone()), Taken::default());
        take(&mirror, &h, &mut taken, "devices", &raw(r#"{"enabled":true,"lanes":[]}"#));
        take(&mirror, &h, &mut taken, "show", &raw(r#"{"kind":"session","key":"k"}"#));
        take(&mirror, &h, &mut taken, "hosted-stream", &raw(r#"{"key":"k","text":"hi"}"#));
        take(&mirror, &h, &mut taken, "ping", &raw("null"));
        assert_eq!(*heard.lock().unwrap(), ["devices 0", r#"show "k""#, r#"hosted-stream {"key":"k","text":"hi"}"#]);
    }

    /// A window's command waits for the app to be connected to its server, and goes once it is.
    #[test]
    fn a_call_waits_for_the_app_to_be_connected() {
        set_connected(false);
        assert!(!wait_connected(Duration::from_millis(20)));
        let connecting = std::thread::spawn(|| {
            std::thread::sleep(Duration::from_millis(50));
            set_connected(true);
        });
        assert!(wait_connected(Duration::from_secs(5)));
        connecting.join().unwrap();
        set_connected(false);
    }

    /// A command the server turned away unrun is sent again: another build's server, or one that
    /// doesn't have this app as a view yet, for as long as connecting again takes. Any other
    /// answer, a refusal among them, is the command's.
    #[test]
    fn a_call_the_server_didnt_run_is_sent_again() {
        let mut unseen = None;
        assert!(turned_away(server::FOREIGN_CALL, &mut unseen) && unseen.is_none());
        assert!(!turned_away("Codealong doesn't list that session.", &mut unseen) && unseen.is_none());
        assert!(turned_away(calls::NOT_CONNECTED, &mut unseen) && turned_away(calls::NOT_CONNECTED, &mut unseen));
        unseen = unseen.and_then(|at| at.checked_sub(SEEN_WAIT));
        assert!(unseen.is_none() || !turned_away(calls::NOT_CONNECTED, &mut unseen), "it goes on for no longer than that");
    }

    /// The app's own files' problems go beside the server's notices, but not twice for one file.
    #[test]
    fn the_apps_own_problems_go_beside_the_servers_notices() {
        let server = crate::engine::store_notice("todos.json", "todos.json doesn't read.");
        let taken = Taken { rev: 0, server_rev: None, min_server_rev: None, notices: vec![server.clone()], local: vec![("desktop.json".into(), "Couldn't write desktop.json.".into()), ("todos.json".into(), "here too".into())] };
        let keys: Vec<String> = taken.notices().into_iter().map(|n| n.key).collect();
        assert_eq!(keys, ["todos.json", "desktop.json"]);
    }

    #[test]
    fn the_mirror_starts_loading_in_the_settings_theme() {
        let m = Mirror::new();
        let a = m.board();
        let b = m.board();
        assert!(a.loading && a.rev == 0);
        assert!(Arc::ptr_eq(&a, &b), "Mirror::board() returns a shared Arc without deep-cloning");
    }

    #[test]
    fn cold_start_rev_zero_full_frame_chains_with_rev_one_delta() {
        let pushes: Arc<Mutex<Vec<(bool, String)>>> = Arc::default();
        let log = Arc::clone(&pushes);
        let h = Hooks {
            board: Box::new(move |_, out| match out {
                BoardOut::Push(p) => log.lock().unwrap().push((p.whole, p.json.get().to_string())),
                BoardOut::Raw(_) | BoardOut::Full => panic!("expected prebuilt BoardOut::Push"),
            }),
            devices: Box::new(|_, _| {}),
            show: Box::new(|_| {}),
            ask: Arc::new(|_, _| Ok(Value::Null)),
            event: Box::new(|_, _| {}),
            quit: Box::new(|| {}),
            connected: Box::new(|_| {}),
        };
        let (mirror, mut taken) = (Mirror::new(), Taken::default());
        let mut server_feed = crate::windowfeed::Feed::default();
        let b0 = Board { rev: 0, loading: true, generated_at: 100, ..Default::default() };
        let b1 = Board { rev: 1, loading: false, generated_at: 200, ..Default::default() };
        let p0 = server_feed.push(&b0).unwrap();
        let p1 = server_feed.push(&b1).unwrap();
        assert!(p0.whole && !p1.whole);

        let no_resync = || -> Result<Board, String> { panic!("rev-0 baseline should not trigger resync") };
        let no_problems = Vec::new;
        assert_eq!(take_with(&mirror, &h, &mut taken, "board-push", &raw(p0.json.get()), no_resync, no_problems), TakeOutcome::Continue);
        assert_eq!(taken.server_rev, Some(0));
        assert_eq!(take_with(&mirror, &h, &mut taken, "board-push", &raw(p1.json.get()), no_resync, no_problems), TakeOutcome::Continue);
        assert_eq!(taken.server_rev, Some(1));

        let sent = pushes.lock().unwrap();
        assert_eq!(sent.len(), 2);
        assert!(sent[0].0 && !sent[1].0, "second frame stays a delta");
        let w0 = crate::windowfeed::apply_push(None, &sent[0].1).unwrap().unwrap();
        let w1 = crate::windowfeed::apply_push(Some(&w0), &sent[1].1).unwrap().unwrap();
        assert_eq!((w1.rev, w1.loading, w1.generated_at), (2, false, 200));
        assert_eq!(serde_json::to_value(&w1).unwrap(), serde_json::to_value(&*mirror.board()).unwrap());
    }

    #[test]
    fn resync_discards_queued_older_full_and_delta_frames_and_reconnects_on_failure() {
        let heard = Arc::new(Mutex::new(Vec::new()));
        let (mirror, h, mut taken) = (Mirror::new(), hooks(heard.clone()), Taken::default());
        let mut feed = crate::windowfeed::Feed::default();
        let b1 = Board { rev: 1, loading: false, generated_at: 1_000, ..Default::default() };
        let p1 = feed.push(&b1).unwrap();
        let no_problems = Vec::new;
        assert_eq!(
            take_with(&mirror, &h, &mut taken, "board-push", &raw(p1.json.get()), || panic!("unexpected resync"), no_problems),
            TakeOutcome::Continue
        );
        assert_eq!((mirror.board().rev, mirror.board().generated_at), (1, 1_000));

        // Diverged delta (base: 9, rev: 10) triggers resync returning rev 12.
        let mut resync_calls = 0usize;
        let b12 = Board { rev: 12, loading: false, generated_at: 12_000, ..Default::default() };
        let resync_ok = || -> Result<Board, String> {
            resync_calls += 1;
            Ok(b12.clone())
        };
        let diverged = r#"{"rev":10,"base":9,"fields":{"generatedAt":10000}}"#;
        assert_eq!(take_with(&mirror, &h, &mut taken, "board-push", &raw(diverged), resync_ok, no_problems), TakeOutcome::Continue);
        assert_eq!(resync_calls, 1);
        assert_eq!((mirror.board().rev, mirror.board().generated_at, taken.server_rev), (2, 12_000, Some(12)));

        // Queued older FULL frame (rev 10) and older delta (rev 11) must be discarded without rollback or extra resync.
        let b10 = Board { rev: 10, loading: true, generated_at: 10_000, ..Default::default() };
        let queued_full = format!(r#"{{"rev":10,"full":{}}}"#, serde_json::to_string(&b10).unwrap());
        let queued_delta = r#"{"rev":11,"base":10,"fields":{"generatedAt":11000}}"#;
        assert_eq!(
            take_with(&mirror, &h, &mut taken, "board-push", &raw(&queued_full), || panic!("stale full must not resync"), no_problems),
            TakeOutcome::Continue
        );
        assert_eq!(
            take_with(&mirror, &h, &mut taken, "board-push", &raw(queued_delta), || panic!("stale delta must not resync"), no_problems),
            TakeOutcome::Continue
        );
        assert_eq!((mirror.board().rev, mirror.board().generated_at, mirror.board().loading), (2, 12_000, false));

        // A newer delta chained onto rev 12 applies cleanly.
        let delta13 = r#"{"rev":13,"base":12,"fields":{"generatedAt":13000}}"#;
        assert_eq!(
            take_with(&mirror, &h, &mut taken, "board-push", &raw(delta13), || panic!("rev 13 should chain"), no_problems),
            TakeOutcome::Continue
        );
        assert_eq!((mirror.board().rev, mirror.board().generated_at, taken.server_rev), (3, 13_000, Some(13)));

        // A failed resync requests reconnection instead of leaving the mirror stale.
        let diverged_again = r#"{"rev":20,"base":19,"fields":{"generatedAt":20000}}"#;
        assert_eq!(
            take_with(&mirror, &h, &mut taken, "board-push", &raw(diverged_again), || Err("timeout".into()), no_problems),
            TakeOutcome::Reconnect
        );
    }

    #[test]
    fn straddling_delta_after_resync_reconnects_without_repeating_resync() {
        let heard = Arc::new(Mutex::new(Vec::new()));
        let (mirror, h, mut taken) = (Mirror::new(), hooks(heard.clone()), Taken::default());
        let mut feed = crate::windowfeed::Feed::default();
        let b1 = Board { rev: 1, loading: false, generated_at: 1_000, ..Default::default() };
        let p1 = feed.push(&b1).unwrap();
        let no_problems = Vec::new;
        assert_eq!(
            take_with(&mirror, &h, &mut taken, "board-push", &raw(p1.json.get()), || panic!("unexpected resync"), no_problems),
            TakeOutcome::Continue
        );

        // Diverged delta triggers a single resync returning rev 12; a second resync call fails the test.
        let resync_calls = std::cell::Cell::new(0usize);
        let b12 = Board { rev: 12, loading: false, generated_at: 12_000, ..Default::default() };
        let mut resync_once = || -> Result<Board, String> {
            let n = resync_calls.get() + 1;
            resync_calls.set(n);
            assert_eq!(n, 1, "must reconnect rather than looping Request::Board resyncs");
            Ok(b12.clone())
        };
        let diverged = r#"{"rev":10,"base":9,"fields":{"generatedAt":10000}}"#;
        assert_eq!(
            take_with(&mirror, &h, &mut taken, "board-push", &raw(diverged), &mut resync_once, no_problems),
            TakeOutcome::Continue
        );
        assert_eq!(resync_calls.get(), 1);

        // Stale queued delta (rev 11 <= 12) is discarded without resyncing.
        let stale11 = r#"{"rev":11,"base":10,"fields":{"generatedAt":11000}}"#;
        assert_eq!(
            take_with(&mirror, &h, &mut taken, "board-push", &raw(stale11), &mut resync_once, no_problems),
            TakeOutcome::Continue
        );

        // Writer coalesced 11..=14 into a delta straddling resync rev 12 (`base=11, rev=14`):
        // must request reconnection immediately without calling `resync` a second time.
        let straddling = r#"{"rev":14,"base":11,"fields":{"generatedAt":14000}}"#;
        assert_eq!(
            take_with(&mirror, &h, &mut taken, "board-push", &raw(straddling), &mut resync_once, no_problems),
            TakeOutcome::Reconnect
        );
        assert_eq!(resync_calls.get(), 1);
    }

    #[test]
    fn local_notice_update_between_server_pushes_chains_window_revisions() {
        let emitted: Arc<Mutex<Vec<(bool, String)>>> = Arc::default();
        let log = Arc::clone(&emitted);
        let h = Hooks {
            board: Box::new(move |_, out| match out {
                BoardOut::Push(p) => log.lock().unwrap().push((p.whole, p.json.get().to_string())),
                BoardOut::Raw(_) | BoardOut::Full => panic!("expected forwarded BoardOut::Push"),
            }),
            devices: Box::new(|_, _| {}),
            show: Box::new(|_| {}),
            ask: Arc::new(|_, _| Ok(Value::Null)),
            event: Box::new(|_, _| {}),
            quit: Box::new(|| {}),
            connected: Box::new(|_| {}),
        };
        let (mirror, mut taken) = (Mirror::new(), Taken::default());
        let mut server_feed = crate::windowfeed::Feed::default();
        let s_notice = crate::engine::store_notice("todos.json", "server err");

        let b0 = Board { rev: 0, loading: true, generated_at: 100, ..Default::default() };
        let b1 = Board { rev: 1, loading: false, generated_at: 200, ..Default::default() };
        let b2 = Board { rev: 2, loading: false, generated_at: 300, notices: vec![s_notice], ..Default::default() };
        let b3 = Board { rev: 3, loading: false, generated_at: 400, ..b2.clone() };
        let pushes: Vec<_> = [&b0, &b1, &b2, &b3].into_iter().map(|b| server_feed.push(b).unwrap()).collect();

        let no_resync = || -> Result<Board, String> { panic!("unexpected resync") };
        let mut current_local: Vec<(String, String)> = Vec::new();
        let mut window_board: Option<Board> = None;
        let mut checked = 0usize;
        let verify = |emitted: &Arc<Mutex<Vec<(bool, String)>>>, window_board: &mut Option<Board>, mirror: &Mirror, checked: &mut usize, expect_whole: bool| {
            let list = emitted.lock().unwrap();
            assert_eq!(list.len(), *checked + 1);
            let (whole, json) = &list[*checked];
            assert_eq!(*whole, expect_whole, "step {}", *checked);
            let next = crate::windowfeed::apply_push(window_board.as_ref(), json).unwrap().expect("window push chains");
            assert_eq!(serde_json::to_value(&next).unwrap(), serde_json::to_value(&*mirror.board()).unwrap(), "step {}", *checked);
            *window_board = Some(next);
            *checked += 1;
        };

        // Step 0: server full push (rev 0 -> app rev 1).
        take_with(&mirror, &h, &mut taken, "board-push", &raw(pushes[0].json.get()), no_resync, || current_local.clone());
        verify(&emitted, &mut window_board, &mirror, &mut checked, true);

        // Step 1: server delta (rev 1 -> app rev 2).
        take_with(&mirror, &h, &mut taken, "board-push", &raw(pushes[1].json.get()), no_resync, || current_local.clone());
        verify(&emitted, &mut window_board, &mirror, &mut checked, false);

        // Step 2: ping adds a local store notice (app rev 2 -> 3) between server pushes!
        current_local.push(("desktop.json".into(), "disk full".into()));
        take_with(&mirror, &h, &mut taken, "ping", &raw("null"), no_resync, || current_local.clone());
        verify(&emitted, &mut window_board, &mirror, &mut checked, false);
        assert_eq!(window_board.as_ref().unwrap().notices.len(), 1);

        // Step 3: server delta adds a server notice while local notice stays active (app rev 3 -> 4).
        take_with(&mirror, &h, &mut taken, "board-push", &raw(pushes[2].json.get()), no_resync, || current_local.clone());
        verify(&emitted, &mut window_board, &mirror, &mut checked, false);
        let keys: Vec<_> = window_board.as_ref().unwrap().notices.iter().map(|n| n.key.as_str()).collect();
        assert_eq!(keys, ["todos.json", "desktop.json"]);

        // Step 4: ping clears the local notice (app rev 4 -> 5).
        current_local.clear();
        take_with(&mirror, &h, &mut taken, "ping", &raw("null"), no_resync, || current_local.clone());
        verify(&emitted, &mut window_board, &mirror, &mut checked, false);
        let keys: Vec<_> = window_board.as_ref().unwrap().notices.iter().map(|n| n.key.as_str()).collect();
        assert_eq!(keys, ["todos.json"]);

        // Step 5: next server delta chains onto app rev 5 -> 6 cleanly.
        take_with(&mirror, &h, &mut taken, "board-push", &raw(pushes[3].json.get()), no_resync, || current_local.clone());
        verify(&emitted, &mut window_board, &mirror, &mut checked, false);
        assert_eq!(window_board.as_ref().unwrap().rev, 6);
    }
}
