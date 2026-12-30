//! Your other devices (`[devices]` in config.toml). Codealong on each device finds the others, on your
//! tailnet (tailnet.rs) or, once linked, anywhere through iroh (codealong-peer's net.rs), and keeps
//! a connection open to each. Over it (codealong-peer's proto.rs) each device sends the other its feed
//! (peerfeed.rs), so the windows here show that device's worktrees and sessions beside this one's,
//! and asks it things: a page of a session's conversation, what a session waits on you for, a
//! search of what was said, and, when remote control is on over there, to send a prompt or
//! answer an approval. The device that's asked runs the same function a window's command runs
//! there (`Hooks::answer`, which serve.rs sets to actions.rs `answer`), as server.rs does for the
//! `codealong` command.
//!
//! Trust goes by device key, and each device keeps its own list of the devices it's linked with
//! (`devices.json`). Being on the same tailnet links nothing: you link a device once, by answering
//! its ask on the device it asks (both show the same six-digit code), or with a link code made on
//! one and entered on the other. A device sends its feed only to devices it has linked and answers
//! only them. What each linked device last said is kept in `device-feeds.json`, so a device that's
//! asleep still shows as it was when last seen; and the last page of each of its conversations a
//! window here has shown, beside it (peers/kept.rs).
//!
//! Everything here is threads and channels, like the engine: a thread per connection reading,
//! one writing, and a feeder that turns board changes into feeds at most once a second and
//! hands the windows what they show of other devices (`DevicesView`).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{BufReader, Write};
use std::net::{IpAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, sync_channel, RecvTimeoutError, Sender, SyncSender, TrySendError};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use anyhow::Result;
use iroh::{PublicKey, SecretKey};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::config::{DevicesCfg, ProjectCfg};
use crate::irohnet::{Iroh, Ticket};
use crate::model::{Board, DeviceTag, Lane, PrSession, Usage};
use codealong_peer::api::Side;
use crate::peerfeed::{self, DeviceInfo, Outbox, Replica, Snapshot};
use crate::peerproto::{self, Msg, VERSION};
use crate::tailnet;
use crate::util::now_ms;

mod answer;
mod dashboards;
mod kept;
mod personal;
mod phones;
mod replication;
mod terms;
mod view;
pub use kept::Talk;
pub(crate) use phones::Phone;
pub use view::{AskView, CutOff, DeviceFound, DeviceView, DevicesView, FoundView, MeView, DeviceScreen, ProjectThere, COLORS};
use view::{caught_up, color_of, project_here, repos_here, short_of};
#[cfg(test)]
use view::{projects_there, screen_of};

const APP: &str = crate::APP_VERSION;
/// Prefix of the refusal returned when a peer asks for an action requiring remote control while it is off.
pub const REMOTE_CONTROL_OFF: &str = "Remote control is off on ";
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(15);
/// A connection with nothing coming in for this long is gone (a device that slept, a network that
/// changed); pings go out well within it.
const IDLE_TIMEOUT: Duration = Duration::from_secs(80);
const PING_EVERY: Duration = Duration::from_secs(25);
/// Feeds go out at most this often, and a board is read this long after it changed, when the
/// engine has put it where `Hooks::board` reads.
const FEED_EVERY: Duration = Duration::from_secs(1);
/// A phone's or a tablet's go out this often: it's open while someone looks at it, waiting to see
/// a message they sent taken, and it's sent only what changed. About as often as the engine
/// publishes.
const WATCHER_FEED_EVERY: Duration = Duration::from_millis(250);
const SETTLE: Duration = Duration::from_millis(150);
/// The feeder looks at least this often for streams, the view and the cache.
const FEEDER_WAIT: Duration = Duration::from_millis(200);
const VIEW_EVERY: Duration = Duration::from_millis(300);
const CACHE_EVERY: Duration = Duration::from_secs(60);
const TAILNET_EVERY: Duration = Duration::from_secs(20);
/// The device with the lower tailnet address dials; the other dials too once one has been online
/// this long without a connection, in case the first can't.
const DIAL_ANYWAY_AFTER: Duration = Duration::from_secs(45);
const IROH_FIRST_DIAL: Duration = Duration::from_secs(30);
const IROH_DIAL_EVERY: Duration = Duration::from_secs(30);
const LINK_CODE_FOR_MS: i64 = 10 * 60 * 1000;
/// A reply streams out at most this often: acp.rs reports every chunk, and each report is the
/// reply so far.
const STREAM_EVERY: Duration = Duration::from_millis(150);
/// How many messages may wait to go out on a connection. A device that keeps asking and stops
/// reading the answers is cut off once this many wait, rather than having them kept for it.
const QUEUE_MAX: usize = 512;
/// How many bytes of answers may wait to go out on a connection, the same way: an answer can be
/// an image of megabytes (`api::IMAGE_READ`), and a few hundred of those waiting is gigabytes.
const QUEUE_BYTES_MAX: usize = 64 * 1024 * 1024;
/// How many of a linked device's requests may run here at once, each on a thread of its own:
/// more than any device's windows ask for together. One that asks for more is cut off.
const REQUESTS_MAX: usize = 32;

/// A connection to another device as the rest of this module sees it, whatever carries it.
pub use codealong_peer::wire::Wire;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "PeerVia"))]
#[serde(rename_all = "lowercase")]
pub enum Via {
    Tailscale,
    Iroh,
    /// Tests, over a loopback connection.
    Test,
}

/// What this module needs from the app, so it runs without one in tests.
pub struct Hooks {
    /// The atomic `(Board, ArchivedIndex)` snapshot as it stands, for the feed.
    pub snapshot: Box<dyn Fn() -> (Arc<Board>, Arc<crate::archived::ArchivedIndex>) + Send + Sync>,
    /// Answers a linked device's request, as the matching Tauri command would here; with true
    /// when the device only watches (a phone), which runs no agents, so what it sends is yours.
    pub answer: Box<dyn Fn(&str, Value, bool) -> Result<Value, String> + Send + Sync>,
    /// Hands the windows what they show of other devices.
    pub emit: Box<dyn Fn(&DevicesView) + Send + Sync>,
    /// Hands the windows a side conversation of a session on another device as it changes there,
    /// by the key the session has here (`Msg::Side`).
    pub side: Box<dyn Fn(Side) + Send + Sync>,
}

/// A device on this device's list, as `devices.json` keeps it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Linked {
    /// The device key, as hex.
    pub key: String,
    pub name: String,
    pub linked_at: i64,
    #[serde(default)]
    pub via: String,
    /// The color you gave it; none takes the one its key picks (`color_of`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// What kind of device it is, as its hello said (`peerproto::MAC`, `PHONE`, `TABLET`); none for
    /// devices from before kinds, which are Macs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// Its address on your tailnet, as it last connected over it. It's the same machine's while
    /// it's connected through iroh, which carries Codealong's messages alone, so its screen
    /// (`DeviceScreen`) still opens from here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tailnet: Option<IpAddr>,
    /// Where a phone takes this machine's notifications (phones.rs); none when it takes none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notify: Option<codealong_peer::api::params::NotifyMe>,
}

impl Linked {
    /// It only watches (a phone or a tablet): it dials the devices it's linked with itself, and
    /// has no board to show or search.
    pub fn watches(&self) -> bool {
        peerproto::watches(self.kind.as_deref())
    }
}

#[derive(Clone, Debug)]
struct ArchivedCache {
    replica_gen: u64,
    projects_gen: u64,
    tag: DeviceTag,
    index: Option<Arc<crate::archived::ArchivedIndex>>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
struct Cached {
    last_seen: i64,
    /// When its last feed came: a connection that closes moves `last_seen`, not this.
    #[serde(default)]
    fed_at: i64,
    replica: Replica,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    proof: Option<codealong_peer::replication::Checkpoint>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    indirect: Option<Replica>,
    #[serde(skip)]
    offered: HashMap<String, i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    dashboards: Option<dashboards::Copy>,
    /// Bumped whenever `replica` mutates (`heard_from`, `apply`), invalidating `archived_cache`.
    #[serde(skip)]
    replica_gen: u64,
    /// Cached immutable `ArchivedIndex` for offline/legacy replicas, built and queried off-lock.
    #[serde(skip)]
    archived_cache: Option<ArchivedCache>,
}

struct Me {
    secret: SecretKey,
    key: PublicKey,
    hex: String,
    short: String,
}

/// Ends a connection and keeps why: the first reason given is the one its close is written down
/// with (`log_closed`), whatever closes it after.
#[derive(Clone)]
struct Closer {
    close: Arc<dyn Fn() + Send + Sync>,
    why: Arc<Mutex<Option<String>>>,
}

impl Closer {
    fn new(close: Arc<dyn Fn() + Send + Sync>) -> Closer {
        Closer { close, why: Arc::new(Mutex::new(None)) }
    }

    fn close(&self, why: impl Into<String>) {
        self.why.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(|| why.into());
        (self.close)();
    }

    /// Why this device closed it, when it did.
    fn why(&self) -> Option<String> {
        self.why.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

/// What goes out on one connection, waiting for its writer: at most `QUEUE_MAX` messages, and
/// answers of at most `QUEUE_BYTES_MAX` bytes. A message that finds it full closes the
/// connection, which is how a device that doesn't read is let go.
#[derive(Clone)]
struct Out {
    tx: SyncSender<Going>,
    close: Closer,
    /// The bytes of answers waiting (`Going::Line`).
    waiting: Arc<AtomicUsize>,
}

/// A message on its way out: most as they are, for the writer to put in words; an answer already
/// in words, so what waits is counted in bytes.
enum Going {
    Msg(Msg),
    Line(String),
}

impl Out {
    fn new(tx: SyncSender<Going>, close: Closer) -> Out {
        Out { tx, close, waiting: Arc::new(AtomicUsize::new(0)) }
    }

    fn send(&self, msg: Msg) -> std::result::Result<(), &'static str> {
        self.push(Going::Msg(msg))
    }

    /// An answer to a request, put in words here, on the request's thread.
    fn answer(&self, msg: Msg) -> std::result::Result<(), &'static str> {
        let line = msg.line();
        let n = line.len();
        if self.waiting.fetch_add(n, Ordering::SeqCst) + n > QUEUE_BYTES_MAX {
            self.waiting.fetch_sub(n, Ordering::SeqCst);
            self.close.close(format!("it fell behind: more than {} MB of answers waited to go to it", QUEUE_BYTES_MAX >> 20));
            return Err("the connection was too far behind, and is closed");
        }
        self.push(Going::Line(line)).inspect_err(|_| {
            self.waiting.fetch_sub(n, Ordering::SeqCst);
        })
    }

    fn push(&self, going: Going) -> std::result::Result<(), &'static str> {
        match self.tx.try_send(going) {
            Ok(()) => Ok(()),
            Err(TrySendError::Full(_)) => {
                self.close.close(format!("it fell behind: {QUEUE_MAX} messages waited to go to it"));
                Err("the connection was too far behind, and is closed")
            }
            Err(TrySendError::Disconnected(_)) => Err("the connection is closed"),
        }
    }
}

/// A request running for a device: it frees its place when it's done, however it ends.
struct Running(Arc<AtomicUsize>);

impl Drop for Running {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

struct Conn {
    serial: u64,
    dialed: bool,
    via: Via,
    /// The tailnet user whose machine it's on, from `tailscale whois`.
    peer_user: Option<String>,
    addr: Option<IpAddr>,
    tx: Out,
    /// Ends the connection: its reader stops, so nothing more is taken from it.
    close: Closer,
    name: String,
    app: String,
    /// What kind of device it is, from its hello.
    kind: Option<String>,
    /// The sessions here whose replies it asked for as they're written (`api::SESSION_WATCH`).
    watching: HashSet<String>,
    /// It said whether it has this device linked (`Standing`). Its first feed waits for that: a
    /// device that picks up where its copy left off says so (`Have`) just before.
    heard: bool,
    linked_there: bool,
    since: i64,
    outbox: Outbox,
    /// What it knows beyond version 1, from its hello (`peerproto::KNOWS`).
    knows: Vec<String>,
    /// The board (`State::boards`) its last feed was cut from, and when a feed last went to it.
    fed_board: u64,
    fed_at: Option<Instant>,
}

impl Conn {
    /// The device's address on your tailnet, when that's what the connection is over.
    fn tailnet(&self) -> Option<IpAddr> {
        self.addr.filter(|_| self.via == Via::Tailscale)
    }
}

struct Ask {
    key: String,
    name: String,
    code: String,
}

/// Maximum concurrent remote `api::ARCHIVED_SESSIONS` RPC batches across callers so rapid typing
/// never piles up unbounded in-flight peer requests or trips `REQUESTS_MAX`.
const ARCHIVED_RPC_MAX: usize = 4;
const ARCHIVED_RPC_TIMEOUT: Duration = Duration::from_secs(4);

enum PendingTx {
    One(Sender<std::result::Result<Value, String>>),
    Tagged(usize, Sender<(usize, std::result::Result<Value, String>)>),
    /// Archived RPC whose caller returned early (peer error/timeout); stays in `st.pending` so
    /// per-peer `archived_peer_in_flight` capacity is held until `Msg::Res` or disconnect.
    Abandoned,
}

impl PendingTx {
    fn is_archived(&self) -> bool {
        !matches!(self, PendingTx::One(_))
    }

    fn send(self, res: std::result::Result<Value, String>) {
        match self {
            PendingTx::One(tx) => {
                let _ = tx.send(res);
            }
            PendingTx::Tagged(idx, tx) => {
                let _ = tx.send((idx, res));
            }
            PendingTx::Abandoned => {}
        }
    }
}

struct ArchivedBatchGuard<'a>(&'a Inner);

impl Drop for ArchivedBatchGuard<'_> {
    fn drop(&mut self) {
        let mut st = self.0.lock();
        st.archived_batches = st.archived_batches.saturating_sub(1);
    }
}

#[derive(Default)]
struct State {
    cfg: DevicesCfg,
    personal: personal::Sync,
    pages: dashboards::Sync,
    /// This device's `[[projects]]`, which other devices' worktrees are put into (`project_here`).
    projects: Vec<ProjectCfg>,
    /// The project this device's own worktrees of each repo are in (`repos_here`).
    repos_here: HashMap<String, String>,
    /// Bumped whenever `projects` or `repos_here` changes, invalidating cached replica archive indexes.
    projects_gen: u64,
    error: Option<String>,
    /// Goes up with every board the engine publishes, and whenever every device should be sent
    /// what changed; a connection whose last feed is from an earlier one is behind.
    boards: u64,
    board_at: Option<Instant>,
    linked: Vec<Linked>,
    conns: HashMap<String, Conn>,
    replicas: HashMap<String, Cached>,
    asks: Vec<Ask>,
    /// Devices this one asked to link, waiting for their answer.
    asking: HashSet<String>,
    /// Link codes made here and not used yet: the secret and when it stops working.
    codes: Vec<(String, i64)>,
    /// Why a device that said yes to this one's ask still isn't linked here: its link couldn't
    /// be saved. For `link_with_code`, which waits on the answer.
    link_failed: HashMap<String, String>,
    pending: HashMap<u64, (String, PendingTx)>,
    tailnet: Option<tailnet::Status>,
    tailnet_error: Option<String>,
    /// Your tailnet login: an ask to link without a code has to come from a machine of yours.
    my_user: Option<String>,
    listening: Option<String>,
    iroh: String,
    view_dirty: bool,
    view_at: Option<Instant>,
    cache_dirty: bool,
    cached_at: Option<Instant>,
    /// Hosted sessions' replies as they're written, the newest per session, for connections
    /// watching them; sent at most every `STREAM_EVERY`.
    streams: HashMap<String, codealong_peer::api::Stream>,
    streamed_at: Option<Instant>,
    /// Side conversations as they changed, for devices that asked about their sessions: sent with
    /// the streams, the latest of each (`side_queued`).
    sides: Vec<Side>,
    /// The sessions here whose side conversations each device has asked about (`follows_sides`),
    /// by its key: sent to it as they change (`Msg::Side`), when it knows them, over whichever
    /// connection it has. Kept across its connections, so an answer it asked for goes on reaching
    /// it after it comes back.
    sides_asked: HashMap<String, HashSet<String>>,
    /// The Macs, by key, one of whose windows has asked to read here (`actions::asked_by_window`):
    /// the side conversations and terminals each is sent as they change go to its windows, which
    /// are yours, so a boundary group keeps none from it. Kept as `sides_asked` is.
    by_window: HashSet<String>,
    /// The terminals here linked devices watch, and their frames waiting to go (terms.rs).
    terminals: terms::Watches,
    /// Active remote `archived_sessions` caller batches (bounded non-blockingly by `ARCHIVED_RPC_MAX`).
    archived_batches: usize,
    /// Outstanding `api::ARCHIVED_SESSIONS` RPCs per peer key (held until `Msg::Res` or disconnect).
    archived_peer_in_flight: HashMap<String, usize>,
}

struct Inner {
    me: OnceLock<Me>,
    /// The computer's name, read when Devices is first turned on.
    computer: OnceLock<String>,
    dir: PathBuf,
    hooks: Hooks,
    st: Mutex<State>,
    wake: Condvar,
    /// Goes up whenever the transports stop, so their threads know to end.
    gen: AtomicU64,
    ids: AtomicU64,
    iroh: Mutex<Option<Arc<Iroh>>>,
    /// Held while the pages kept of other devices' conversations change (kept.rs).
    kept: Mutex<()>,
    /// Request threads started, for tests.
    #[cfg(test)]
    requests: AtomicU64,
    #[cfg(test)]
    test_config: Mutex<Option<Result<Arc<crate::config::Config>, String>>>,
}

#[derive(Clone)]
pub struct Peers(Arc<Inner>);

impl Peers {
    /// Starts the feeder. Nothing reaches the network, and the device key isn't read, until
    /// `[devices]` is turned on (`configure`).
    pub fn new(dir: PathBuf, hooks: Hooks) -> Peers {
        let st = State { linked: load_linked(&dir), replicas: load_cache(&dir), iroh: "off".into(), ..Default::default() };
        let inner = Arc::new(Inner {
            me: OnceLock::new(),
            computer: OnceLock::new(),
            dir,
            hooks,
            st: Mutex::new(st),
            wake: Condvar::new(),
            gen: AtomicU64::new(0),
            ids: AtomicU64::new(1),
            iroh: Mutex::new(None),
            kept: Mutex::new(()),
            #[cfg(test)]
            requests: AtomicU64::new(0),
            #[cfg(test)]
            test_config: Mutex::new(None),
        });
        let feeder = inner.clone();
        std::thread::Builder::new().name("peers-feeder".into()).spawn(move || feed_loop(feeder)).expect("the feeder thread");
        Peers(inner)
    }

    /// For tests: an inert `Peers` handle with no linked devices, no disk access, and no feeder
    /// thread.
    #[cfg(test)]
    pub(crate) fn for_tests() -> Peers {
        Peers(Arc::new(Inner {
            me: OnceLock::new(),
            computer: OnceLock::new(),
            dir: PathBuf::new(),
            hooks: Hooks {
                snapshot: Box::new(|| (Arc::new(Board::default()), Arc::new(crate::archived::ArchivedIndex::default()))),
                answer: Box::new(|_, _, _| Err("inert test peers".into())),
                emit: Box::new(|_| {}),
                side: Box::new(|_| {}),
            },
            st: Mutex::new(State { iroh: "off".into(), ..Default::default() }),
            wake: Condvar::new(),
            gen: AtomicU64::new(0),
            ids: AtomicU64::new(1),
            iroh: Mutex::new(None),
            kept: Mutex::new(()),
            requests: AtomicU64::new(0),
            test_config: Mutex::new(None),
        }))
    }

    /// For tests: a device with its key already.
    #[cfg(test)]
    fn with_key(dir: PathBuf, key: SecretKey, hooks: Hooks) -> Peers {
        let p = Peers::new(dir, hooks);
        let _ = p.0.computer.set("Test device".into());
        p.0.set_key(key);
        p
    }

    /// Called with every board the engine publishes: cheap, since the feed is cut later on
    /// the feeder's thread. `[devices]` rides on the board, so a change to it lands here too.
    pub fn publish(&self, board: &Board) {
        let mut settings = board.devices.clone();
        settings.sync_dashboards &= board.experimental.dashboards;
        let cfg_changed = self.0.lock().cfg != settings;
        if cfg_changed {
            self.configure(&settings);
        }
        let here = repos_here(&board.lanes);
        let mut st = self.0.lock();
        st.boards += 1;
        st.board_at = Some(Instant::now());
        if st.projects != board.project_rules || st.repos_here != here {
            st.projects = board.project_rules.clone();
            st.repos_here = here;
            st.projects_gen = st.projects_gen.wrapping_add(1);
            st.view_dirty = true;
        }
        drop(st);
        self.0.wake.notify_all();
    }

    /// Takes `[devices]` as it now is, starting or stopping what changed.
    pub fn configure(&self, cfg: &DevicesCfg) {
        self.configure_with(cfg, computer_name, crate::devicekey::load_or_create);
    }

    fn configure_with(&self, cfg: &DevicesCfg, load_name: impl FnOnce() -> String, load_key: impl FnOnce() -> Result<SecretKey>) {
        let inner = &self.0;
        let mut st = inner.lock();
        let before = std::mem::replace(&mut st.cfg, cfg.clone());
        if before.sync_todos != cfg.sync_todos || before.enabled != cfg.enabled { personal::settings(&mut st); }
        if before.sync_dashboards != cfg.sync_dashboards || before.enabled != cfg.enabled { dashboards::settings(&mut st); }
        st.view_dirty = true;
        st.boards += 1;
        let transports = |c: &DevicesCfg| (c.enabled, c.tailscale, c.iroh, c.port);
        if transports(&before) == transports(cfg) && st.error.is_none() {
            drop(st);
            inner.wake.notify_all();
            return;
        }
        // Stop what runs, then start what's wanted.
        let gen = inner.gen.fetch_add(1, Ordering::SeqCst) + 1;
        for (_, c) in st.conns.drain() {
            c.close.close("[devices] changed here, so every connection starts again");
        }
        retire_pending(&mut st, None, "[devices] changed here, so every connection starts again.");
        st.asks.clear();
        st.asking.clear();
        st.tailnet = None;
        st.tailnet_error = None;
        st.listening = None;
        st.iroh = "off".into();
        st.error = None;
        drop(st);
        if let Some(iroh) = inner.iroh.lock().ok().and_then(|mut i| i.take()) {
            std::thread::spawn(move || iroh.close());
        }
        if cfg.enabled {
            if inner.computer.get().is_none() {
                let _ = inner.computer.set(load_name());
            }
            if inner.me.get().is_none() {
                match load_key() {
                    Ok(k) => inner.set_key(k),
                    Err(e) => {
                        let mut st = inner.lock();
                        st.error = Some(format!("Couldn't read this device's key from the keychain: {e:#}"));
                        st.view_dirty = true;
                        drop(st);
                        inner.wake.notify_all();
                        return;
                    }
                }
            }
            // Mark view dirty after blocking computer_name()/keychain reads finish so a feeder
            // tick that flushed while they ran never leaves `views::latest_devices` stale.
            inner.lock().view_dirty = true;
            if cfg.tailscale {
                let i = inner.clone();
                std::thread::Builder::new().name("peers-tailnet".into()).spawn(move || tailnet_loop(i, gen)).ok();
            }
            if cfg.iroh {
                let i = inner.clone();
                std::thread::Builder::new().name("peers-iroh".into()).spawn(move || iroh_loop(i, gen)).ok();
            }
        }
        inner.wake.notify_all();
    }

    pub fn view(&self) -> DevicesView {
        let st = self.0.lock();
        self.0.view(&st)
    }

    /// A hosted session's reply as it's written (acp.rs), for the linked devices watching it. The
    /// newest per session goes out at most every `STREAM_EVERY`.
    pub fn stream(&self, s: codealong_peer::api::Stream) {
        let mut st = self.0.lock();
        if !st.conns.values().any(|c| c.watching.contains(&s.key)) {
            return;
        }
        st.streams.insert(s.key.clone(), s);
        drop(st);
        self.0.wake.notify_all();
    }

    /// A side conversation as it changes here (side.rs), for the linked devices that asked about
    /// its session. Sent with the streams, at most every `STREAM_EVERY`.
    pub fn side(&self, side: &Side) {
        let mut st = self.0.lock();
        if !st.sides_asked.values().any(|keys| keys.contains(&side.key)) {
            return;
        }
        side_queued(&mut st.sides, side.clone());
        drop(st);
        self.0.wake.notify_all();
    }

    /// Asks a device of yours on your tailnet to link. Returns the code both devices show.
    pub fn link(&self, key: &str) -> std::result::Result<String, String> {
        let inner = &self.0;
        let me = inner.me.get().ok_or("Turn on Devices first.")?;
        let mut st = inner.lock();
        let conn = st.conns.get(key).ok_or("That device isn't connected any more.")?;
        if conn.peer_user.is_none() || conn.peer_user != st.my_user {
            return Err("Only your own devices on your tailnet can be linked this way; use a link code.".into());
        }
        let _ = conn.tx.send(Msg::LinkAsk { secret: None });
        let code = peerproto::link_code(&me.key, &peerproto::parse_key(key).map_err(|e| e.to_string())?);
        st.asking.insert(key.to_string());
        st.view_dirty = true;
        drop(st);
        inner.wake.notify_all();
        Ok(code)
    }

    /// Your answer to a device asking to link.
    pub fn answer_link(&self, key: &str, accept: bool) -> std::result::Result<(), String> {
        let inner = &self.0;
        let mut st = inner.lock();
        let i = st.asks.iter().position(|a| a.key == key).ok_or("That device isn't asking any more.")?;
        let ask = st.asks.remove(i);
        let Some(conn) = st.conns.get(key) else { return Err(format!("{} went away.", ask.name)) };
        let (tx, via) = (conn.tx.clone(), conn.via);
        // A link this device can't keep isn't made: the other is told no, and you why.
        let linked = if accept { inner.add_linked(&mut st, key, &ask.name, via).map_err(|e| format!("{} isn't linked: {e}", ask.name)) } else { Ok(()) };
        let accepted = accept && linked.is_ok();
        let _ = tx.send(Msg::LinkAnswer { accepted });
        if accepted {
            let _ = tx.send(Msg::Standing { linked: true });
        }
        st.view_dirty = true;
        drop(st);
        inner.wake.notify_all();
        linked
    }

    /// Gives a linked device a color of your choosing; none goes back to the one its key picks.
    pub fn set_color(&self, key: &str, color: Option<String>) -> std::result::Result<(), String> {
        if let Some(c) = &color {
            if !COLORS.contains(&c.as_str()) {
                return Err(format!("{c} isn't one of the colors: {}.", COLORS.join(", ")));
            }
        }
        let inner = &self.0;
        let mut st = inner.lock();
        if !Inner::is_linked(&st, key) {
            return Err("That device isn't linked.".into());
        }
        inner.change_linked(&mut st, |linked| {
            if let Some(l) = linked.iter_mut().find(|l| l.key == key) {
                l.color = color;
            }
        })?;
        st.view_dirty = true;
        drop(st);
        inner.wake.notify_all();
        Ok(())
    }

    /// Stops trusting a linked device, and tells it so when it's connected. Done only once
    /// devices.json no longer has it: trust left there would come back at the next launch, so a
    /// device that can't be taken off the list stays linked, here and there, and you hear why.
    pub fn unlink(&self, key: &str) -> std::result::Result<(), String> {
        let inner = &self.0;
        let mut st = inner.lock();
        if !st.linked.iter().any(|l| l.key == key) {
            return Err("That device isn't linked.".into());
        }
        let name = inner.name_of(&st, key);
        inner.forget(&mut st, key).map_err(|e| format!("{name} is still linked: {e}"))?;
        if let Some(conn) = st.conns.get_mut(key) {
            let _ = conn.tx.send(Msg::Unlinked);
            let _ = conn.tx.send(Msg::Standing { linked: false });
            conn.outbox.restart();
        }
        drop(st);
        inner.prune_pages();
        inner.wake.notify_all();
        Ok(())
    }

    /// A link code for a device that isn't on your tailnet; it works once, for ten minutes.
    pub fn link_code(&self) -> std::result::Result<String, String> {
        let inner = &self.0;
        let mut st = inner.lock();
        if !st.cfg.enabled || !st.cfg.iroh {
            return Err("Link codes go through iroh; turn it on in Settings › Devices first.".into());
        }
        let me = inner.me.get().ok_or("This device's key isn't ready yet.")?;
        let t = Ticket::new(me.key);
        let now = now_ms();
        st.codes.retain(|(_, until)| *until > now);
        st.codes.push((t.secret.clone(), now + LINK_CODE_FOR_MS));
        Ok(t.encode())
    }

    /// Links with the device whose link code this is: dials it through iroh and asks with the
    /// code's secret. Returns the other device's name.
    pub fn link_with_code(&self, code: &str) -> std::result::Result<String, String> {
        let inner = &self.0;
        let t = Ticket::decode(code).map_err(|e| e.to_string())?;
        let me = inner.me.get().ok_or("Turn on Devices first.")?;
        if t.key == me.key {
            return Err("That's this device's own link code; enter it on the other device.".into());
        }
        let hex = peerproto::key_hex(&t.key);
        if let Some(l) = inner.lock().linked.iter().find(|l| l.key == hex) {
            return Ok(l.name.clone());
        }
        inner.lock().link_failed.remove(&hex);
        let iroh = inner.iroh.lock().ok().and_then(|i| i.clone()).ok_or("iroh isn't running; turn it on in Settings › Devices.")?;
        let wire = iroh.connect(t.key).map_err(|e| format!("Couldn't reach that device: {e:#}"))?;
        let gen = inner.gen.load(Ordering::SeqCst);
        let i = inner.clone();
        let secret = t.secret.clone();
        std::thread::spawn(move || run(i, wire, Via::Iroh, true, Some(t.key), None, None, Some(Some(secret)), gen));
        let until = Instant::now() + Duration::from_secs(20);
        let mut asked = false;
        while Instant::now() < until {
            std::thread::sleep(Duration::from_millis(200));
            let mut st = inner.lock();
            if let Some(l) = st.linked.iter().find(|l| l.key == hex) {
                return Ok(l.name.clone());
            }
            if let Some(why) = st.link_failed.remove(&hex) {
                return Err(why);
            }
            asked |= st.asking.contains(&hex);
            if asked && !st.asking.contains(&hex) {
                return Err("The other device didn't take that code; make a new one there.".into());
            }
        }
        Err("The other device didn't answer in time.".into())
    }

    /// Address a bot by its stable id even if a different session takes over during a send.
    pub fn bot_for_session(&self, key: &str) -> Option<String> {
        let (short, session) = peerfeed::split_remote(key)?;
        let st = self.0.lock();
        let link = st.linked.iter().find(|l| short_of(&l.key) == short)?;
        // Retire when DELEGATION is required. Older Macs accept only a window's ordinary
        // session send, even if their feed already includes bot cards.
        if !st.conns.get(&link.key)?.knows.iter().any(|k| k == peerproto::DELEGATION) { return None }
        let bot = st.replicas.get(&link.key)?.replica.bots.iter().find(|b| b.session.as_deref() == Some(session))?;
        Some(peerfeed::remote_key(short, &bot.id))
    }

    /// Finds a connected linked bot by its bare id, slug or name (so a bare id stored in
    /// project settings or a route log still reaches a bot after it moves to another Mac).
    pub fn remote_bot_by_bare_id(&self, bare: &str) -> Option<String> {
        let bare = bare.trim().strip_prefix(crate::bots::PREFIX).unwrap_or(bare.trim());
        if bare.is_empty() {
            return None;
        }
        let st = self.0.lock();
        let mut slug_or_name: Option<String> = None;
        for link in st.linked.iter().filter(|l| !l.watches()) {
            let Some(conn) = st.conns.get(&link.key) else { continue };
            if !conn.knows.iter().any(|k| k == peerproto::DELEGATION) {
                continue;
            }
            let Some(replica) = st.replicas.get(&link.key) else { continue };
            let short = short_of(&link.key);
            if let Some(bot) = replica.replica.bots.iter().find(|b| b.id == bare) {
                return Some(peerfeed::remote_key(short, &bot.id));
            }
            if slug_or_name.is_none() {
                if let Some(bot) = replica.replica.bots.iter().find(|b| b.slug.eq_ignore_ascii_case(bare) || b.name.eq_ignore_ascii_case(bare)) {
                    slug_or_name = Some(peerfeed::remote_key(short, &bot.id));
                }
            }
        }
        slug_or_name
    }

    /// What a linked device is called, by its short id, for words about it.
    pub fn name(&self, short: &str) -> String {
        let st = self.0.lock();
        let key = st.linked.iter().find(|l| short_of(&l.key) == short).map(|l| l.key.clone()).unwrap_or_default();
        self.0.name_of(&st, &key)
    }

    /// Whether a linked device, by its short id, said as it connected that it knows `word`
    /// (codealong-peer's `proto::KNOWS`); none while it isn't connected, which asking it says.
    pub fn knows(&self, short: &str, word: &str) -> Option<bool> {
        let st = self.0.lock();
        st.conns.iter().find(|(key, _)| short_of(key) == short).map(|(_, c)| c.knows.iter().any(|k| k == word))
    }

    /// Whether a linked device, by its short id, only watches (`Linked::watches`): a phone.
    pub fn watches(&self, short: &str) -> bool {
        self.0.lock().linked.iter().any(|l| short_of(&l.key) == short && l.watches())
    }

    /// Which connection a linked device, by its short id, is on now (its serial): another once it
    /// was lost and came back, which knows nothing of what was asked on the one before. None while
    /// it isn't connected.
    pub fn serial(&self, short: &str) -> Option<u64> {
        let st = self.0.lock();
        st.conns.iter().find(|(key, _)| short_of(key) == short).map(|(_, c)| c.serial)
    }

    /// Hands a linked Mac, by its short id, a step of a listening heard at one of the two for a
    /// session on the other (farear.rs, `Msg::Ears`), in order with what's asked and answered on
    /// the connection: whether it went. It doesn't while that Mac isn't connected or linked, or
    /// doesn't say it knows `EARS`.
    pub fn ears(&self, short: &str, ears: codealong_peer::ears::Ears) -> bool {
        let st = self.0.lock();
        let Some((key, conn)) = st.conns.iter().find(|(key, _)| short_of(key) == short) else { return false };
        if !Inner::is_linked(&st, key) || !conn.knows.iter().any(|k| k == peerproto::EARS) {
            return false;
        }
        conn.tx.send(Msg::Ears(ears)).is_ok()
    }

    /// Asks a linked device, by its short id, to run a request, and waits for its answer.
    pub fn ask(&self, short: &str, method: &str, params: Value, timeout: Duration) -> std::result::Result<Value, String> {
        let inner = &self.0;
        let (id, rx, name) = {
            let mut st = inner.lock();
            let Some(key) = st.linked.iter().find(|l| short_of(&l.key) == short).map(|l| l.key.clone()) else {
                return Err("That device isn't linked with this one any more.".into());
            };
            let name = inner.name_of(&st, &key);
            let Some(tx) = st.conns.get(&key).map(|c| c.tx.clone()) else {
                let seen = st.replicas.get(&key).map(|c| c.last_seen).filter(|t| *t > 0);
                return Err(match seen {
                    Some(t) => format!("{name} isn't connected; it was last seen {}.", crate::util::ago_words(t, now_ms())),
                    None => format!("{name} isn't connected."),
                });
            };
            let id = inner.ids.fetch_add(1, Ordering::SeqCst);
            let (s, r) = channel();
            st.pending.insert(id, (key, PendingTx::One(s)));
            let _ = tx.send(Msg::Req { id, method: method.to_string(), params });
            (id, r, name)
        };
        match rx.recv_timeout(timeout) {
            Ok(r) => r,
            Err(_) => {
                inner.lock().pending.remove(&id);
                Err(format!("{name} didn't answer in time."))
            }
        }
    }

    /// Searches what was said on every linked device that's connected, at once, each answer with
    /// its session keys made this device's (`@<short>:`).
    pub fn search(&self, words: &[String]) -> Vec<DeviceFound> {
        let targets: Vec<(String, String)> = {
            let st = self.0.lock();
            st.linked.iter().filter(|l| st.conns.contains_key(&l.key) && !l.watches()).map(|l| (short_of(&l.key).to_string(), self.0.name_of(&st, &l.key))).collect()
        };
        let handles: Vec<_> = targets
            .into_iter()
            .map(|(short, name)| {
                let me = self.clone();
                let words = words.to_vec();
                std::thread::spawn(move || {
                    // How long a device is given, and the keys its sessions have here, are the request's (actions.rs).
                    let got = crate::actions::ask_device(&me, codealong_peer::api::SEARCH, &short, crate::actions::params::Search { words, limit: None });
                    match got.and_then(crate::actions::typed::<crate::search::Found>) {
                        Ok(found) => DeviceFound { device: short, name, found: Some(found), error: None },
                        Err(e) => DeviceFound { device: short, name, found: None, error: Some(e) },
                    }
                })
            })
            .collect();
        handles.into_iter().filter_map(|h| h.join().ok()).collect()
    }

    /// Queries archived sessions on linked devices (`api::ARCHIVED_SESSIONS` for connected
    /// `proto::ARCHIVED` peers, cached immutable `ArchivedIndex` for older or offline peers).
    /// Builds and queries cached replica indexes outside the peer-state lock, dispatches multi-peer
    /// RPCs on a single channel without spawning OS threads, bounds concurrent remote batches, and
    /// propagates connected-peer errors instead of silently returning incomplete pages.
    pub fn archived_sessions(&self, query: &crate::archived::ArchivedQuery) -> std::result::Result<Vec<crate::archived::ArchivedPage>, String> {
        if query.active_pid == Some(true) || query.match_key.as_deref().is_some_and(|k| !k.trim().is_empty()) {
            return Ok(Vec::new());
        }
        struct RemoteJob {
            key: String,
            short: String,
            name: String,
            tag: DeviceTag,
            rq: crate::archived::ArchivedQuery,
        }
        struct BuildJob {
            key: String,
            replica_gen: u64,
            short: String,
            tag: DeviceTag,
            replica: Replica,
        }
        let mut jobs: Vec<RemoteJob> = Vec::new();
        let mut ready_cached: Vec<(String, Arc<crate::archived::ArchivedIndex>)> = Vec::new();
        let mut to_build: Vec<BuildJob> = Vec::new();
        let (projects, repos, projects_gen) = {
            let st = self.0.lock();
            if !st.cfg.enabled {
                return Ok(Vec::new());
            }
            for l in st.linked.iter().filter(|l| !l.watches()) {
                let Some(c) = st.replicas.get(&l.key) else { continue };
                let short = short_of(&l.key).to_string();
                if !peerfeed::query_matches_device(query, &short) {
                    continue;
                }
                let conn = st.conns.get(&l.key);
                let name = self.0.name_of(&st, &l.key);
                let tag = DeviceTag {
                    name: name.clone(),
                    short: short.clone(),
                    color: color_of(l),
                    online: caught_up(conn.map(|cn| cn.since), c.fed_at),
                    last_seen: Some(c.last_seen).filter(|t| *t > 0),
                };
                if conn.is_some_and(|cn| cn.knows.iter().any(|k| k == peerproto::ARCHIVED)) {
                    if let Some(rq) = peerfeed::remote_archived_query(query, &short, &c.replica, |lane| project_here(lane, &st.projects, &st.repos_here)) {
                        jobs.push(RemoteJob { key: l.key.clone(), short, name, tag, rq });
                    }
                } else if let Some(cache) = c.archived_cache.as_ref().filter(|cache| cache.replica_gen == c.replica_gen && cache.projects_gen == st.projects_gen && cache.tag == tag) {
                    if let Some(idx) = &cache.index {
                        ready_cached.push((short, Arc::clone(idx)));
                    }
                } else if c.replica.lanes.iter().any(|ln| ln.sessions.iter().any(|s| s.archived && s.visitor.is_none())) {
                    // Retire after v0.40 once linked Macs advertise `proto::ARCHIVED` and stop sending inline archives.
                    to_build.push(BuildJob { key: l.key.clone(), replica_gen: c.replica_gen, short, tag, replica: c.replica.clone() });
                }
            }
            (st.projects.clone(), st.repos_here.clone(), st.projects_gen)
        };

        if !to_build.is_empty() {
            let mut built: Vec<(String, u64, DeviceTag, Option<Arc<crate::archived::ArchivedIndex>>)> = Vec::with_capacity(to_build.len());
            for job in to_build {
                let idx = peerfeed::build_replica_archived_index(&job.replica, &job.short, &job.tag, |lane| project_here(lane, &projects, &repos)).map(Arc::new);
                if let Some(ref idx) = idx {
                    ready_cached.push((job.short, Arc::clone(idx)));
                }
                built.push((job.key, job.replica_gen, job.tag, idx));
            }
            let mut st = self.0.lock();
            if st.projects_gen == projects_gen {
                for (key, replica_gen, tag, index) in built {
                    if let Some(c) = st.replicas.get_mut(&key).filter(|c| c.replica_gen == replica_gen) {
                        c.archived_cache = Some(ArchivedCache { replica_gen, projects_gen, tag, index });
                    }
                }
            }
        }

        let mut pages = Vec::with_capacity(ready_cached.len() + jobs.len());
        for (short, idx) in ready_cached {
            let p = peerfeed::query_cached_archived_index(&idx, &short, query);
            if !p.items.is_empty() || p.total > 0 {
                pages.push(p);
            }
        }

        if jobs.is_empty() {
            return Ok(pages);
        }

        let _batch_guard = {
            let mut st = self.0.lock();
            if !st.cfg.enabled { return Ok(pages); }
            if st.archived_batches >= ARCHIVED_RPC_MAX {
                return Err("Too many archived searches are already running on linked devices; try again in a moment.".into());
            }
            st.archived_batches += 1;
            ArchivedBatchGuard(&self.0)
        };
        let deadline = Instant::now() + ARCHIVED_RPC_TIMEOUT;
        let (reply_tx, reply_rx) = channel::<(usize, std::result::Result<Value, String>)>();
        let mut dispatched = Vec::with_capacity(jobs.len());
        {
            let mut st = self.0.lock();
            if !st.cfg.enabled { return Ok(pages); }
            for job in &jobs {
                if !st.linked.iter().any(|l| l.key == job.key && !l.watches()) {
                    return Err(format!("{} isn't linked with this device any more.", job.name));
                }
                let Some(cn) = st.conns.get(&job.key) else {
                    let seen = st.replicas.get(&job.key).map(|c| c.last_seen).filter(|t| *t > 0);
                    return Err(seen.map_or_else(|| format!("{} isn't connected.", job.name), |t| format!("{} isn't connected; it was last seen {}.", job.name, crate::util::ago_words(t, now_ms()))));
                };
                if !cn.knows.iter().any(|k| k == peerproto::ARCHIVED) {
                    return Err(format!("{} doesn't support on-demand archive queries.", job.name));
                }
                if st.archived_peer_in_flight.get(&job.key).copied().unwrap_or(0) >= ARCHIVED_RPC_MAX {
                    return Err("Too many archived searches are already running on linked devices; try again in a moment.".into());
                }
            }
            for (idx, job) in jobs.iter().enumerate() {
                let params = serde_json::to_value(&job.rq).map_err(|e| e.to_string())?;
                let tx = st.conns.get(&job.key).expect("checked above").tx.clone();
                let id = self.0.ids.fetch_add(1, Ordering::SeqCst);
                st.pending.insert(id, (job.key.clone(), PendingTx::Tagged(idx, reply_tx.clone())));
                if let Err(why) = tx.send(Msg::Req { id, method: codealong_peer::api::ARCHIVED_SESSIONS.to_string(), params }) {
                    st.pending.remove(&id);
                    for (_, prev) in dispatched {
                        if let Some((_, ptx)) = st.pending.get_mut(&prev) { *ptx = PendingTx::Abandoned; }
                    }
                    return Err(format!("{}: {why}.", job.name));
                }
                *st.archived_peer_in_flight.entry(job.key.clone()).or_insert(0) += 1;
                dispatched.push((idx, id));
            }
        }
        let (mut received, mut remaining) = (vec![false; jobs.len()], jobs.len());
        let abandon = |received: &[bool]| {
            let mut st = self.0.lock();
            for &(idx, id) in &dispatched {
                if !received[idx] {
                    if let Some((_, ptx)) = st.pending.get_mut(&id) { *ptx = PendingTx::Abandoned; }
                }
            }
        };
        while remaining > 0 {
            match reply_rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok((idx, res)) => {
                    if !std::mem::replace(&mut received[idx], true) { remaining -= 1; }
                    let page = match res.and_then(crate::actions::typed::<crate::archived::ArchivedPage>) {
                        Ok(p) => p,
                        Err(e) => { abandon(&received); return Err(e); }
                    };
                    let job = &jobs[idx];
                    pages.push(peerfeed::map_remote_archived_page(&job.short, &job.tag, page, |lane| project_here(lane, &projects, &repos)));
                }
                Err(_) => {
                    abandon(&received);
                    let missing = jobs.iter().enumerate().find(|(i, _)| !received[*i]).map(|(_, j)| j.name.as_str()).unwrap_or("The other device");
                    return Err(format!("{missing} didn't answer in time."));
                }
            }
        }
        Ok(pages)
    }

    /// Runs a connection that's already open, on threads of its own, as a transport would.
    #[cfg(test)]
    fn attach(&self, wire: Wire, via: Via, dialed: bool, expect: Option<PublicKey>, peer_user: Option<String>, addr: Option<IpAddr>) {
        let inner = self.0.clone();
        let gen = inner.gen.load(Ordering::SeqCst);
        std::thread::spawn(move || run(inner, wire, via, dialed, expect, peer_user, addr, None, gen));
    }
}

fn retire_pending(st: &mut State, peer: Option<&str>, why: &str) {
    let gone: Vec<u64> = st.pending.iter().filter(|(_, (k, _))| peer.is_none_or(|p| k == p)).map(|(&id, _)| id).collect();
    for id in gone {
        if let Some((k, s)) = st.pending.remove(&id) {
            if s.is_archived() {
                if let Some(n) = st.archived_peer_in_flight.get_mut(&k) { *n = n.saturating_sub(1); }
            }
            s.send(Err(why.to_string()));
        }
    }
    match peer { Some(p) => { st.archived_peer_in_flight.remove(p); } None => st.archived_peer_in_flight.clear(), }
}

/// Queues a side conversation as it changed, in place of what's queued of it, so each goes once
/// and as it is now. Of the same session's, one ended or closed is another (its id, `closed`), and
/// none open is one too (no id): a later one takes its place at the end, after what happened
/// before it, as the windows here were told.
fn side_queued(queue: &mut Vec<Side>, side: Side) {
    queue.retain(|q| (&q.key, &q.id, q.closed) != (&side.key, &side.id, side.closed));
    queue.push(side);
}

impl Inner {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.st.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn set_key(&self, secret: SecretKey) {
        let key = secret.public();
        let _ = self.me.set(Me { hex: peerproto::key_hex(&key), short: peerproto::short(&key), key, secret });
    }

    /// This device's name on the others: config.toml's, else the computer's.
    fn my_name(&self, st: &State) -> String {
        let n = st.cfg.name.trim();
        if !n.is_empty() {
            return n.to_string();
        }
        self.computer.get().cloned().unwrap_or_else(|| "This device".into())
    }

    fn name_of(&self, st: &State, key: &str) -> String {
        st.replicas.get(key).map(|c| c.replica.device.name.clone()).filter(|n| !n.is_empty())
            .or_else(|| st.conns.get(key).map(|c| c.name.clone()))
            .or_else(|| st.linked.iter().find(|l| l.key == key).map(|l| l.name.clone()))
            .unwrap_or_else(|| "The other device".into())
    }

    fn is_linked(st: &State, key: &str) -> bool {
        st.linked.iter().any(|l| l.key == key)
    }

    /// Changes the list of linked devices, and takes the change here only once devices.json has
    /// it: what's trusted here is then always what the next launch trusts. A change that
    /// couldn't be saved is said as well as returned, for the ones made in the background.
    fn change_linked(&self, st: &mut State, change: impl FnOnce(&mut Vec<Linked>)) -> std::result::Result<(), String> {
        let mut linked = st.linked.clone();
        change(&mut linked);
        save_linked(&self.dir, &linked).map_err(|e| format!("{e:#}"))?;
        replication::on_links(st, linked);
        Ok(())
    }

    fn add_linked(&self, st: &mut State, key: &str, name: &str, via: Via) -> std::result::Result<(), String> {
        st.asking.remove(key);
        st.asks.retain(|a| a.key != key);
        if !Self::is_linked(st, key) {
            let via = match via {
                Via::Tailscale => "tailscale",
                Via::Iroh => "iroh",
                Via::Test => "test",
            };
            let kind = st.conns.get(key).and_then(|c| c.kind.clone());
            let device = Linked { key: key.to_string(), name: name.to_string(), linked_at: now_ms(), via: via.into(), color: None, kind, tailnet: st.conns.get(key).and_then(Conn::tailnet), notify: None };
            if let Err(e) = self.change_linked(st, |linked| linked.push(device)) {
                st.view_dirty = true;
                return Err(e);
            }
        }
        let trusted = st.linked.iter().find(|l| l.key == key).is_some_and(Linked::watches);
        if let Some(c) = st.conns.get_mut(key) {
            c.outbox.set_trusted(trusted);
            c.outbox.restart();
        }
        // The new device gets a whole feed at once.
        st.boards += 1;
        st.board_at = None;
        st.view_dirty = true;
        Ok(())
    }

    /// Takes a device off the list, and forgets what it last said, once devices.json no longer
    /// has it; when that can't be saved, it stays linked.
    fn forget(&self, st: &mut State, key: &str) -> std::result::Result<(), String> {
        self.change_linked(st, |linked| linked.retain(|l| l.key != key))?;
        st.replicas.remove(key);
        st.sides_asked.remove(key);
        st.by_window.remove(key);
        st.terminals.forget(key);
        if let Some(c) = st.conns.get_mut(key) {
            c.outbox.set_trusted(false);
        }
        st.cache_dirty = true;
        st.view_dirty = true;
        Ok(())
    }

    fn config(&self) -> Result<Arc<crate::config::Config>, String> {
        #[cfg(test)]
        if let Some(res) = self.test_config.lock().unwrap_or_else(|e| e.into_inner()).clone() {
            return res;
        }
        crate::config::current().map_err(|e| format!("{e:#}"))
    }
}

/// Turns board changes into feeds, at most once a second for a Mac and more often for a phone
/// (`feed_every`), and hands the windows the view.
fn feed_loop(inner: Arc<Inner>) {
    let mut st = inner.lock();
    let mut wait = FEEDER_WAIT;
    loop {
        st = inner.wake.wait_timeout(st, wait).map(|(g, _)| g).unwrap_or_else(|e| e.into_inner().0);
        let now = Instant::now();

        st = personal::tick(&inner, st, now);
        st = dashboards::tick(&inner, st, now);
        let due: Vec<(String, u64)> = if st.cfg.enabled { feeds_behind(&st).into_iter().filter(|(_, _, at)| at.is_none_or(|t| t <= now)).map(|(k, s, _)| (k, s)).collect() } else { Vec::new() };
        if !due.is_empty() {
            let boards = st.boards;
            let (mut needs_veiled_live, mut needs_inline_trusted, mut needs_inline_veiled) = (false, false, false);
            for (k, serial) in &due {
                let watches = st.linked.iter().find(|l| l.key == *k).is_some_and(Linked::watches);
                if st.conns.get(k).is_some_and(|c| c.serial == *serial && c.knows.iter().any(|w| w == peerproto::ARCHIVED)) {
                    if !watches { needs_veiled_live = true; }
                } else if watches { needs_inline_trusted = true; } else { needs_inline_veiled = true; }
            }
            let readers = replication::readers(&st, &due);
            let (my_name, remote_control, automations) = (inner.my_name(&st), st.cfg.remote_control, st.cfg.automations);
            drop(st);
            let (board, archived) = (inner.hooks.snapshot)();
            let (shares, offload_only) = automations.to_wire();
            let info = DeviceInfo { name: my_name, app: APP.into(), remote_control, loading: board.loading, prs_loading: board.loading || board.github_prs_loading, shares: Some(shares), offload_only, load: board.load.clone(), queue: Some(peerfeed::queue_settings(&board)) };
            let cfg = (needs_veiled_live || needs_inline_veiled).then(|| inner.config().ok()).flatten();
            let snap = peerfeed::snapshot_with_archived_for(&board, &archived, info, needs_veiled_live, needs_inline_trusted, needs_inline_veiled, cfg.as_deref());
            let proof = replication::seal(&inner, readers, &snap);
            st = inner.lock();
            let proof = proof.as_ref().filter(|p| replication::same_readers(&st, p));
            send_feeds(&mut st, &snap, &due, boards, now, proof);
        }

        if (!st.streams.is_empty() || !st.sides.is_empty()) && st.streamed_at.is_none_or(|t| now.duration_since(t) >= STREAM_EVERY) {
            st.streamed_at = Some(now);
            let streams: Vec<codealong_peer::api::Stream> = st.streams.drain().map(|(_, s)| s).collect();
            let sides = std::mem::take(&mut st.sides);
            let need_boundary = st.linked.iter().filter(|l| !l.watches()).any(|l| {
                st.conns.get(&l.key).is_some_and(|c| {
                    streams.iter().any(|s| c.watching.contains(&s.key))
                        || st.sides_asked.get(&l.key).is_some_and(|a| c.knows.iter().any(|k| k == peerproto::SIDES) && sides.iter().any(|s| a.contains(&s.key)))
                })
            });
            let boundary_ctx = if need_boundary {
                drop(st);
                let ctx = (inner.config().ok(), (inner.hooks.snapshot)());
                st = inner.lock();
                Some(ctx)
            } else {
                None
            };
            let linked: HashMap<String, bool> = st.linked.iter().map(|l| (l.key.clone(), l.watches())).collect();
            let allow = |w: bool, k: &str| w || boundary_ctx.as_ref().is_some_and(|(cfg, (b, a))| cfg.as_deref().is_some_and(|c| crate::actions::boundary_may_read_in(c, b, a, &crate::actions::From::Device, k).is_ok()));
            for (key, conn) in st.conns.iter() {
                let Some(&watches) = linked.get(key) else { continue };
                for s in streams.iter().filter(|s| conn.watching.contains(&s.key) && allow(watches, &s.key)) { let _ = conn.tx.send(Msg::Stream(s.clone())); }
                let Some(asked) = st.sides_asked.get(key).filter(|_| conn.knows.iter().any(|k| k == peerproto::SIDES)) else { continue };
                for s in sides.iter().filter(|s| asked.contains(&s.key) && allow(watches || st.by_window.contains(key), &s.key)) { let _ = conn.tx.send(Msg::Side(s.clone())); }
            }
        }

        if st.view_dirty && st.view_at.is_none_or(|t| now.duration_since(t) >= VIEW_EVERY) {
            st.view_dirty = false;
            st.view_at = Some(now);
            let view = inner.view(&st);
            drop(st);
            (inner.hooks.emit)(&view);
            st = inner.lock();
        }

        if st.cache_dirty && st.cached_at.is_none_or(|t| now.duration_since(t) >= CACHE_EVERY) {
            st.cache_dirty = false;
            st.cached_at = Some(now);
            let cache: HashMap<String, Cached> = st.replicas.iter().filter(|(k, _)| Inner::is_linked(&st, k)).map(|(k, v)| (k.clone(), v.clone())).collect();
            drop(st);
            save_cache(&inner.dir, &cache);
            inner.prune_pages();
            st = inner.lock();
        }

        // Woken when the next feed is due, rather than at the next look after it.
        let next = if st.cfg.enabled { feeds_behind(&st).into_iter().filter_map(|(_, _, at)| at).min() } else { None };
        wait = next.map_or(FEEDER_WAIT, |t| t.saturating_duration_since(Instant::now()).clamp(Duration::from_millis(5), FEEDER_WAIT));
        let (locked, next_frame) = inner.send_terminals(st, Instant::now());
        st = locked;
        wait = next_frame.map_or(wait, |d| wait.min(d.max(Duration::from_millis(5))));
    }
}

/// The linked devices that heard back and whose last feed is from an earlier board, each with its
/// connection serial and when its next may go (None: now).
fn feeds_behind(st: &State) -> Vec<(String, u64, Option<Instant>)> {
    st.conns
        .iter()
        .filter(|(k, c)| c.heard && c.fed_board != st.boards && Inner::is_linked(st, k))
        .map(|(k, c)| (k.clone(), c.serial, feed_due(st.board_at, c.fed_at, feed_every(c.kind.as_deref()))))
        .collect()
}

/// When a device's next feed may go, None for now: once the board has settled, and `every`
/// after the last one that went to it.
fn feed_due(board_at: Option<Instant>, fed_at: Option<Instant>, every: Duration) -> Option<Instant> {
    board_at.map(|t| t + SETTLE).max(fed_at.map(|t| t + every))
}

/// How often a device of this kind, as its hello said, is sent a feed.
fn feed_every(kind: Option<&str>) -> Duration {
    if peerproto::watches(kind) {
        WATCHER_FEED_EVERY
    } else {
        FEED_EVERY
    }
}

/// Sends `snap`, cut from board `boards`, to the exact `(key, serial)` connections in `to`: each
/// what changed since its last feed. A connection replaced during snapshot construction is skipped
/// so the next pass builds a snapshot matching its capabilities.
fn send_feeds(st: &mut State, snap: &Snapshot, to: &[(String, u64)], boards: u64, now: Instant, proof: Option<&codealong_peer::replication::Checkpoint>) {
    let linked: HashSet<String> = st.linked.iter().map(|l| l.key.clone()).collect();
    for (key, serial) in to {
        let Some(conn) = st.conns.get_mut(key).filter(|c| c.serial == *serial && c.heard && linked.contains(key)) else { continue };
        conn.fed_board = boards;
        if let Some(msg) = conn.outbox.next(snap) {
            // By its name and short id, as devices.log names it: two devices can share a name.
            if crate::perf::enabled() {
                crate::perf::log(&peerfeed::perf_line(&format!("{} ({})", conn.name, short_of(key)), &msg));
            }
            let _ = conn.tx.send(Msg::Feed(msg));
            replication::after_feed(conn, proof, key);
            conn.fed_at = Some(now);
        }
    }
}

/// One connection, from the hello to the end. `ask_link` asks to link as soon as the proofs
/// check out, with a link code's secret when there is one.
#[allow(clippy::too_many_arguments)]
fn run(inner: Arc<Inner>, wire: Wire, via: Via, dialed: bool, expect: Option<PublicKey>, peer_user: Option<String>, addr: Option<IpAddr>, ask_link: Option<Option<String>>, gen: u64) {
    // A person on the other device waits on what comes through here.
    crate::os::system::user_initiated_thread();
    let Wire { reader, mut writer, set_timeout, close } = wire;
    let close: Arc<dyn Fn() + Send + Sync> = Arc::from(close);
    let Some(me) = inner.me.get() else {
        close();
        return;
    };
    let (queue, rx) = sync_channel::<Going>(QUEUE_MAX);
    let closer = Closer::new(close.clone());
    let tx = Out::new(queue, closer.clone());
    // This connection's requests running now (`REQUESTS_MAX`).
    let running = Arc::new(AtomicUsize::new(0));
    {
        let (close, closer) = (close.clone(), closer.clone());
        let waiting = tx.waiting.clone();
        std::thread::Builder::new()
            .name("peer-writer".into())
            .spawn(move || {
                loop {
                    let (line, counted) = match rx.recv_timeout(PING_EVERY) {
                        Ok(Going::Msg(m)) => (m.line(), false),
                        Ok(Going::Line(line)) => (line, true),
                        Err(RecvTimeoutError::Timeout) => (Msg::Ping.line(), false),
                        Err(RecvTimeoutError::Disconnected) => break,
                    };
                    let written = writer.write_all(line.as_bytes()).and_then(|_| writer.flush());
                    // An answer's bytes stop waiting once it's written.
                    if counted {
                        waiting.fetch_sub(line.len(), Ordering::SeqCst);
                    }
                    if let Err(e) = written {
                        closer.close(format!("writing to it failed: {e}"));
                        break;
                    }
                }
                close();
            })
            .ok();
    }
    let mut reader = BufReader::with_capacity(64 * 1024, reader);
    set_timeout(Some(HANDSHAKE_TIMEOUT));
    let my_nonce = peerproto::nonce();
    let my_name = inner.my_name(&inner.lock());
    let _ = tx.send(Msg::Hello { v: VERSION, key: me.hex.clone(), name: my_name, app: APP.into(), nonce: my_nonce.clone(), kind: Some(peerproto::MAC.into()), knows: peerproto::KNOWS.map(String::from).to_vec() });
    let shook = (|| -> std::result::Result<(PublicKey, String, String, Option<String>, Vec<String>), String> {
        let Ok(Some(Msg::Hello { v, key, name, app, nonce, kind, knows })) = peerproto::read_msg(&mut reader) else { return Err("no hello".into()) };
        if v != VERSION {
            return Err(format!("{name} speaks version {v} of Codealong's protocol; update Codealong on both devices."));
        }
        let key = peerproto::parse_key(&key).map_err(|e| e.to_string())?;
        if key == me.key || expect.is_some_and(|e| e != key) {
            return Err("not the device expected".into());
        }
        let _ = tx.send(Msg::Proof { sig: peerproto::prove(&me.secret, &nonce, &key).map_err(|e| e.to_string())? });
        let Ok(Some(Msg::Proof { sig })) = peerproto::read_msg(&mut reader) else { return Err("no proof".into()) };
        peerproto::check_proof(&key, &sig, &my_nonce, &me.key).map_err(|e| e.to_string())?;
        Ok((key, name, app, kind, knows))
    })();
    let Ok((key, name, app, kind, knows)) = shook else {
        drop(tx);
        close();
        return;
    };
    set_timeout(Some(IDLE_TIMEOUT));
    let hex = peerproto::key_hex(&key);
    let serial = inner.ids.fetch_add(1, Ordering::SeqCst);
    {
        let mut st = inner.lock();
        if inner.gen.load(Ordering::SeqCst) != gen || !st.cfg.enabled {
            drop(st);
            drop(tx);
            close();
            return;
        }
        if let Some(old) = st.conns.get(&hex) {
            // Both devices may dial at once. Each keeps the connection the lower key dialed, so
            // both keep the same one; two dialed by the same device, the newer.
            let keep_new = old.dialed == dialed || (dialed == (me.key.as_bytes() < key.as_bytes()));
            if !keep_new {
                drop(st);
                drop(tx);
                close();
                return;
            }
            old.close.close(format!("a newer connection to it took its place, {}", via_words(via)));
            retire_pending(&mut st, Some(&hex), &format!("{name} reconnected."));
        }
        let linked = Inner::is_linked(&st, &hex);
        // Whether a linked device only watches is settled when you link it, not by each hello: a
        // phone's requests are yours (actions.rs `From::Phone`), so a Mac saying it's a phone now
        // doesn't make it one, and a phone stays one. Within that, it's the kind it says.
        let kind = match st.linked.iter().find(|l| l.key == hex) {
            Some(l) if peerproto::watches(l.kind.as_deref()) != peerproto::watches(kind.as_deref()) => {
                log_device(&format!("{} {name} ({}) said it's a {}, but was linked as a {}: taken as linked\n", crate::perf::stamp(), short_of(&hex), kind.as_deref().unwrap_or(peerproto::MAC), l.kind.as_deref().unwrap_or(peerproto::MAC)));
                l.kind.clone()
            }
            _ => kind,
        };
        if linked {
            let tailnet = addr.filter(|_| via == Via::Tailscale);
            if st.linked.iter().any(|l| l.key == hex && (l.name != name || l.kind != kind || (tailnet.is_some() && l.tailnet != tailnet))) {
                // Only its name, kind and address as they are now: one that can't be saved is a
                // notice, and the old ones do meanwhile.
                let _ = inner.change_linked(&mut st, |linked| {
                    if let Some(l) = linked.iter_mut().find(|l| l.key == hex) {
                        l.name = name.clone();
                        l.kind = kind.clone();
                        l.tailnet = tailnet.or(l.tailnet);
                    }
                });
            }
            st.boards += 1;
            st.board_at = None;
        }
        // What it doesn't know any more, back on another build, goes from the copy kept of it.
        if let Some(c) = st.replicas.get_mut(&hex).filter(|_| linked) {
            c.replica.heard_from(&knows);
            c.replica_gen = c.replica_gen.wrapping_add(1);
            c.archived_cache = None;
        }
        // A device that knows how gets only what changed since its copy of this one's last feed.
        let resume = (linked && knows.iter().any(|k| k == peerproto::HAVE)).then(|| st.replicas.get(&hex).map(|c| c.replica.have())).flatten().filter(|h| !h.is_empty());
        let trusted = st.linked.iter().find(|l| l.key == hex).is_some_and(Linked::watches);
        st.conns.insert(hex.clone(), Conn { serial, dialed, via, peer_user, addr, tx: tx.clone(), close: closer.clone(), name: name.clone(), app, kind, watching: HashSet::new(), heard: false, linked_there: false, since: now_ms(), outbox: Outbox::for_device_trusted(&knows, trusted), knows, fed_board: 0, fed_at: None });
        st.view_dirty = true;
        if let Some(lanes) = resume {
            let _ = tx.send(Msg::Have { lanes });
        }
        let _ = tx.send(Msg::Standing { linked });
        if let Some(secret) = ask_link {
            st.asking.insert(hex.clone());
            let _ = tx.send(Msg::LinkAsk { secret });
        }
    }
    inner.wake.notify_all();

    let opened = Instant::now();
    let ended = loop {
        match peerproto::read_msg(&mut reader) {
            Ok(Some(msg)) => handle(&inner, &hex, serial, &tx, &running, msg),
            Ok(None) => break None,
            Err(e) => break Some(e),
        }
    };

    let mut st = inner.lock();
    let linked = Inner::is_linked(&st, &hex);
    if st.conns.get(&hex).is_some_and(|c| c.serial == serial) {
        st.conns.remove(&hex);
        replication::disconnected(&mut st, &hex);
        st.asks.retain(|a| a.key != hex);
        st.asking.remove(&hex);
        // A phone sends no feed, so all that's kept for it is when it was last here.
        if linked {
            st.replicas.entry(hex.clone()).or_default().last_seen = now_ms();
            st.cache_dirty = true;
        }
        retire_pending(&mut st, Some(&hex), &format!("{name} went away."));
        st.view_dirty = true;
    }
    drop(st);
    inner.wake.notify_all();
    // Only a linked device's: one on your tailnet that isn't keeps a connection only to be found.
    if linked {
        log_closed(&name, &hex, via, opened.elapsed(), &closer.why().unwrap_or_else(|| ended_why(ended.as_ref())));
    }
    drop(tx);
    close();
}

/// Why a connection ended that this device didn't close, from how its reader stopped.
fn ended_why(e: Option<&std::io::Error>) -> String {
    use std::io::ErrorKind;
    match e {
        None => "it closed the connection".into(),
        // A read timeout: TCP's says it would block, iroh's that it timed out (codealong-peer's net.rs).
        Some(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => format!("nothing came from it for {} s", IDLE_TIMEOUT.as_secs()),
        Some(e) => format!("reading from it failed: {e}"),
    }
}

/// The way a connection goes, for words about it.
fn via_words(via: Via) -> &'static str {
    match via {
        Via::Tailscale => "over Tailscale",
        Via::Iroh => "through iroh",
        Via::Test => "in a test",
    }
}

/// How long a connection was open, for its line in devices.log: 12 s, 3 min 4 s, 2 h 5 min.
fn open_for(d: Duration) -> String {
    let s = d.as_secs();
    match s {
        0..=59 => format!("{s} s"),
        60..=3599 => format!("{} min {} s", s / 60, s % 60),
        _ => format!("{} h {} min", s / 3600, s % 3600 / 60),
    }
}

fn handle(inner: &Arc<Inner>, key: &str, serial: u64, tx: &Out, running: &Arc<AtomicUsize>, msg: Msg) {
    // A connection that was replaced or closed is on its way out: it's owed nothing.
    if !inner.lock().conns.get(key).is_some_and(|c| c.serial == serial) {
        return;
    }
    match msg {
        Msg::PersonalTodos { update } => personal::receive(inner, key, serial, update),
        Msg::Dashboards { update } => dashboards::receive(inner, key, serial, *update),
        Msg::Replica { update } => replication::receive(inner, key, serial, *update),
        Msg::Feed(f) => {
            let mut st = inner.lock();
            if Inner::is_linked(&st, key) {
                let c = st.replicas.entry(key.to_string()).or_default();
                c.direct(f);
                st.view_dirty = true;
                st.cache_dirty = true;
            }
        }
        // Which sessions' replies this connection wants as they're written: authorized against
        // boundary groups for non-watching peers before registering in `conn.watching`.
        Msg::Req { id, method, params } if method == codealong_peer::api::SESSION_WATCH || method == codealong_peer::api::TERMINAL_WATCH => {
            let res = if method == codealong_peer::api::SESSION_WATCH { inner.watch_sessions(key, serial, params) } else { inner.watch_terminal(key, serial, params) };
            let reply = match res {
                Ok(()) => Msg::Res { id, ok: true, result: None, error: None },
                Err(e) => Msg::Res { id, ok: false, result: None, error: Some(e) },
            };
            let _ = tx.send(reply);
            return;
        }
        Msg::Req { id, method, params } => {
            // Proving its key opens a connection for any device, so a device that isn't linked
            // is answered here, before anything is started for it (`answer` checks again, for
            // one unlinked while its request waited).
            let stranger = {
                let st = inner.lock();
                (!Inner::is_linked(&st, key)).then(|| inner.my_name(&st))
            };
            if let Some(me) = stranger {
                let _ = tx.send(Msg::Res { id, ok: false, result: None, error: Some(format!("{me} isn't linked with this device.")) });
                return;
            }
            if running.fetch_add(1, Ordering::SeqCst) >= REQUESTS_MAX {
                running.fetch_sub(1, Ordering::SeqCst);
                tx.close.close(format!("it had more than {REQUESTS_MAX} requests running here at once"));
                return;
            }
            let place = Running(running.clone());
            let (inner, key, out) = (inner.clone(), key.to_string(), tx.clone());
            #[cfg(test)]
            inner.requests.fetch_add(1, Ordering::SeqCst);
            let started = std::thread::Builder::new().name("peer-request".into()).spawn(move || {
                crate::os::system::user_initiated_thread();
                let reply = match inner.answer(&key, &method, params) {
                    Ok(v) => Msg::Res { id, ok: true, result: Some(v), error: None },
                    Err(e) => Msg::Res { id, ok: false, result: None, error: Some(e) },
                };
                // Its place is kept until the answer is in words and counted (`Out::answer`), so
                // no more requests run than may while big answers are being written.
                let _ = out.answer(reply);
                drop(place);
            });
            if started.is_err() {
                let _ = tx.send(Msg::Res { id, ok: false, result: None, error: Some("This device is too busy to answer; try again in a moment.".into()) });
            }
            return;
        }
        Msg::Res { id, ok, result, error } => {
            let mut st = inner.lock();
            if st.pending.get(&id).is_some_and(|(k, _)| k == key) {
                if let Some((_, s)) = st.pending.remove(&id) {
                    if s.is_archived() {
                        if let Some(n) = st.archived_peer_in_flight.get_mut(key) {
                            *n = n.saturating_sub(1);
                        }
                    }
                    s.send(if ok { Ok(result.unwrap_or(Value::Null)) } else { Err(error.unwrap_or_else(|| "The other device said no.".into())) });
                }
            }
            return;
        }
        Msg::Standing { linked } => replication::standing(&mut inner.lock(), key, serial, linked),
        Msg::LinkAsk { secret } => {
            let mut st = inner.lock();
            let Some(conn) = st.conns.get(key) else { return };
            let (name, via, theirs) = (conn.name.clone(), conn.via, conn.peer_user.clone());
            let accept = if Inner::is_linked(&st, key) {
                Some(true)
            } else if let Some(secret) = secret {
                // A link code made here, used once, in time.
                let now = now_ms();
                st.codes.retain(|(_, until)| *until > now);
                let found = st.codes.iter().position(|(s, _)| *s == secret);
                if let Some(i) = found {
                    st.codes.remove(i);
                }
                Some(found.is_some())
            } else if theirs.is_some() && theirs == st.my_user {
                // Your own device on your tailnet: you answer here (`answer_link`).
                let code = match (inner.me.get(), peerproto::parse_key(key)) {
                    (Some(m), Ok(k)) => peerproto::link_code(&m.key, &k),
                    _ => String::new(),
                };
                st.asks.retain(|a| a.key != key);
                st.asks.push(Ask { key: key.to_string(), name: name.clone(), code });
                st.view_dirty = true;
                None
            } else {
                Some(false)
            };
            if let Some(accepted) = accept {
                // A link this device can't keep is answered no (the notice says why).
                let accepted = accepted && inner.add_linked(&mut st, key, &name, via).is_ok();
                let _ = tx.send(Msg::LinkAnswer { accepted });
                if accepted {
                    let _ = tx.send(Msg::Standing { linked: true });
                }
            }
        }
        Msg::LinkAnswer { accepted } => {
            let mut st = inner.lock();
            if st.asking.remove(key) {
                if accepted {
                    let (name, via) = st.conns.get(key).map(|c| (c.name.clone(), c.via)).unwrap_or(("device".into(), Via::Test));
                    match inner.add_linked(&mut st, key, &name, via) {
                        Ok(()) => {
                            let _ = tx.send(Msg::Standing { linked: true });
                        }
                        Err(e) => {
                            // It said yes, but this device can't keep the link: it's told to
                            // forget this one too, so neither trusts the other.
                            let _ = tx.send(Msg::Unlinked);
                            st.link_failed.insert(key.to_string(), format!("{name} isn't linked: {e}"));
                        }
                    }
                }
                st.view_dirty = true;
            }
        }
        Msg::Unlinked => {
            let mut st = inner.lock();
            if Inner::is_linked(&st, key) {
                // One that can't be taken off the list stays on it, as devices.json has it, and
                // the notice says why.
                let _ = inner.forget(&mut st, key);
            }
            if let Some(c) = st.conns.get_mut(key) {
                c.linked_there = false;
                c.outbox.restart();
            }
            drop(st);
            inner.prune_pages();
        }
        Msg::Ping => {
            let _ = tx.send(Msg::Pong);
            return;
        }
        Msg::Have { lanes } => {
            let mut st = inner.lock();
            if Inner::is_linked(&st, key) {
                if let Some(c) = st.conns.get_mut(key) {
                    c.outbox.resume(lanes);
                }
            }
            return;
        }
        // Another Mac's replies aren't shown here yet: its panel reads the conversation.
        Msg::Stream(_) => return,
        // A terminal there that a window here shows (remote_terminals.rs).
        Msg::Terminal(frame) => {
            if Inner::is_linked(&inner.lock(), key) {
                crate::remote_terminals::frame(short_of(key), frame);
            }
            return;
        }
        // A listening heard at one of the two Macs for a session on the other (farear.rs).
        Msg::Ears(ears) => {
            if Inner::is_linked(&inner.lock(), key) {
                crate::farear::arrived(short_of(key), ears);
            }
            return;
        }
        // A side conversation asked about here, of a session there.
        Msg::Side(mut side) => {
            let linked = Inner::is_linked(&inner.lock(), key);
            if linked {
                side.key = peerfeed::remote_key(short_of(key), &side.key);
                (inner.hooks.side)(side);
            }
            return;
        }
        Msg::Pong | Msg::Hello { .. } | Msg::Proof { .. } | Msg::Unknown => return,
    }
    inner.wake.notify_all();
}

/// Finds your devices on your tailnet, listens there, and dials the ones not connected.
fn tailnet_loop(inner: Arc<Inner>, gen: u64) {
    crate::os::system::utility_thread();
    let mut listener: Option<(IpAddr, u16, std::net::TcpListener)> = None;
    let mut first_seen: HashMap<IpAddr, Instant> = HashMap::new();
    let dialing: Arc<Mutex<HashSet<IpAddr>>> = Arc::new(Mutex::new(HashSet::new()));
    let mut looked: Option<Instant> = None;
    while inner.gen.load(Ordering::SeqCst) == gen {
        if looked.is_none_or(|t| t.elapsed() >= TAILNET_EVERY) {
            looked = Some(Instant::now());
            let port = inner.lock().cfg.port;
            match tailnet::status() {
                Ok(s) => {
                    let ip = s.my_ipv4().filter(|_| s.running);
                    // Listen on this device's tailnet address, and follow it if it changes.
                    if listener.as_ref().map(|(i, p, _)| (*i, *p)) != ip.map(|i| (i, port)) {
                        listener = None;
                        if let Some(ip) = ip {
                            match tailnet::listen(ip, port) {
                                Ok(l) => listener = Some((ip, port, l)),
                                Err(e) => inner.lock().tailnet_error = Some(format!("{e:#}")),
                            }
                        }
                    }
                    let mut st = inner.lock();
                    st.listening = listener.as_ref().map(|(i, p, _)| format!("{i}:{p}"));
                    if listener.is_some() {
                        st.tailnet_error = None;
                    }
                    st.my_user = Some(s.me.user.clone()).filter(|u| !u.is_empty());
                    let connected: HashSet<IpAddr> = st.conns.values().filter_map(|c| c.addr).collect();
                    drop(st);
                    let mine = s.my_devices();
                    first_seen.retain(|ip, _| mine.iter().any(|(_, i)| i == ip));
                    for (node, peer_ip) in mine {
                        let seen = *first_seen.entry(peer_ip).or_insert_with(Instant::now);
                        let lower = ip.is_some_and(|me| ip_before(me, peer_ip));
                        if connected.contains(&peer_ip) || !(lower || seen.elapsed() >= DIAL_ANYWAY_AFTER) {
                            continue;
                        }
                        if !dialing.lock().map(|mut d| d.insert(peer_ip)).unwrap_or(false) {
                            continue;
                        }
                        let (inner, dialing, user) = (inner.clone(), dialing.clone(), node.user.clone());
                        std::thread::spawn(move || {
                            if let Ok(w) = tailnet::dial(peer_ip, port).and_then(Wire::tcp) {
                                // `run` returns when the connection ends; the address is free to
                                // dial again as soon as it's connected, since that's checked.
                                if let Ok(mut d) = dialing.lock() {
                                    d.remove(&peer_ip);
                                }
                                run(inner, w, Via::Tailscale, true, None, Some(user), Some(peer_ip), None, gen);
                            } else if let Ok(mut d) = dialing.lock() {
                                d.remove(&peer_ip);
                            }
                        });
                    }
                    let mut st = inner.lock();
                    st.tailnet = Some(s);
                    st.view_dirty = true;
                }
                Err(e) => {
                    listener = None;
                    let mut st = inner.lock();
                    st.tailnet = None;
                    st.listening = None;
                    st.tailnet_error = Some(format!("{e:#}"));
                    st.view_dirty = true;
                }
            }
            inner.wake.notify_all();
        }
        if let Some((_, _, l)) = &listener {
            while let Ok((stream, from)) = l.accept() {
                let inner = inner.clone();
                std::thread::spawn(move || accept_tailnet(inner, stream, from.ip(), gen));
            }
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// A connection from the tailnet: only from a machine of yours.
fn accept_tailnet(inner: Arc<Inner>, stream: TcpStream, from: IpAddr, gen: u64) {
    let Ok(who) = tailnet::whois(from) else { return };
    let mine = inner.lock().my_user.clone();
    if mine.as_deref() != Some(who.user.as_str()) {
        return;
    }
    if let Ok(w) = Wire::tcp(stream) {
        run(inner, w, Via::Tailscale, false, None, Some(who.user), Some(from), None, gen);
    }
}

/// The name you gave this device in System Settings › General › Sharing.
fn computer_name() -> String {
    crate::procs::run("/usr/sbin/scutil", &["--get", "ComputerName"], None, Duration::from_secs(3)).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).unwrap_or_else(|| "This device".into())
}

fn ip_before(a: IpAddr, b: IpAddr) -> bool {
    match (a, b) {
        (IpAddr::V4(a), IpAddr::V4(b)) => a.octets() < b.octets(),
        (a, b) => a.to_string() < b.to_string(),
    }
}

/// Starts iroh, takes connections from it, and dials linked devices that aren't connected.
fn iroh_loop(inner: Arc<Inner>, gen: u64) {
    let Some(me) = inner.me.get() else { return };
    inner.lock().iroh = "starting".into();
    inner.lock().view_dirty = true;
    inner.wake.notify_all();
    let iroh = match Iroh::start(me.secret.clone()) {
        Ok(i) => Arc::new(i),
        Err(e) => {
            inner.lock().iroh = format!("{e:#}");
            inner.lock().view_dirty = true;
            inner.wake.notify_all();
            return;
        }
    };
    if inner.gen.load(Ordering::SeqCst) != gen {
        iroh.close();
        return;
    }
    if let Ok(mut slot) = inner.iroh.lock() {
        *slot = Some(iroh.clone());
    }
    {
        let (inner, iroh) = (inner.clone(), iroh.clone());
        std::thread::Builder::new()
            .name("peers-iroh-accept".into())
            .spawn(move || {
                while let Some(incoming) = iroh.accept() {
                    if inner.gen.load(Ordering::SeqCst) != gen {
                        break;
                    }
                    let (inner, iroh) = (inner.clone(), iroh.clone());
                    std::thread::spawn(move || {
                        if let Ok((key, wire)) = iroh.finish(incoming) {
                            run(inner, wire, Via::Iroh, false, Some(key), None, None, None, gen);
                        }
                    });
                }
            })
            .ok();
    }
    let online = iroh.online(Duration::from_secs(20));
    inner.lock().iroh = if online { "online".into() } else { "offline".into() };
    inner.lock().view_dirty = true;
    inner.wake.notify_all();

    // Linked devices that aren't connected, tried through iroh after the tailnet has had its turn,
    // then less often each time one doesn't answer, up to every ten minutes.
    let mut wait: HashMap<String, (Instant, Duration)> = HashMap::new();
    let started = Instant::now();
    let dialing: Arc<Mutex<HashSet<String>>> = Arc::new(Mutex::new(HashSet::new()));
    while inner.gen.load(Ordering::SeqCst) == gen {
        std::thread::sleep(Duration::from_secs(1));
        if started.elapsed() < IROH_FIRST_DIAL {
            continue;
        }
        let todo: Vec<String> = {
            let st = inner.lock();
            st.linked.iter().filter(|l| !st.conns.contains_key(&l.key) && !l.watches()).map(|l| l.key.clone()).collect()
        };
        for hex in todo {
            if wait.get(&hex).is_some_and(|(at, d)| at.elapsed() < *d) {
                continue;
            }
            let backoff = wait.get(&hex).map(|(_, d)| (*d * 2).min(Duration::from_secs(600))).unwrap_or(IROH_DIAL_EVERY);
            wait.insert(hex.clone(), (Instant::now(), backoff));
            let Ok(key) = peerproto::parse_key(&hex) else { continue };
            if !dialing.lock().map(|mut d| d.insert(hex.clone())).unwrap_or(false) {
                continue;
            }
            let (inner, iroh, dialing) = (inner.clone(), iroh.clone(), dialing.clone());
            std::thread::spawn(move || {
                let wire = iroh.connect(key);
                if let Ok(mut d) = dialing.lock() {
                    d.remove(&hex);
                }
                if let Ok(wire) = wire {
                    run(inner, wire, Via::Iroh, true, Some(key), None, None, None, gen);
                }
            });
        }
        // A device that connected any way starts its wait over.
        let st = inner.lock();
        wait.retain(|k, _| !st.conns.contains_key(k));
    }
}

/// Every connection to a linked device that closed, how long it was open and why, in
/// devices.log: a device that drops out of view here for a moment says why there, and its side
/// of it is in its own devices.log.
fn log_closed(name: &str, hex: &str, via: Via, open: Duration, why: &str) {
    log_device(&format!("{} {name} ({}) connection {} closed after {}: {why}\n", crate::perf::stamp(), short_of(hex), via_words(via), open_for(open)));
}

/// How big `devices.log` grows before moving to `devices.log.1`.
const DEVICES_LOG_MAX: u64 = 2 << 20;

/// A line in `~/Library/Logs/Codealong/devices.log`. Not from tests, whose devices are their own.
fn log_device(line: &str) {
    if crate::os::in_tests() {
        return;
    }
    append_device_log(&crate::config::logs_dir().join("devices.log"), line, DEVICES_LOG_MAX);
}

fn append_device_log(path: &Path, line: &str, max_bytes: u64) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    crate::store::rotate_log(path, max_bytes);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = f.write_all(line.as_bytes());
    }
}

fn linked_path(dir: &Path) -> PathBuf {
    dir.join("devices.json")
}

fn cache_path(dir: &Path) -> PathBuf {
    dir.join("device-feeds.json")
}

/// `devices.json`, the devices this one trusts.
#[derive(Serialize, Deserialize, Default)]
struct LinkedFile {
    #[serde(default)]
    linked: Vec<Linked>,
}

/// The devices this one trusts. A devices.json that doesn't read trusts none, and is left as it
/// is with a notice, rather than read as none linked and saved over (`store::load_whole`).
fn load_linked(dir: &Path) -> Vec<Linked> {
    crate::store::load_whole::<LinkedFile>(&linked_path(dir), "a list of linked devices").linked
}

/// Writes devices.json for you alone to read; a failure is also a notice (`store::save_whole_private`).
fn save_linked(dir: &Path, linked: &[Linked]) -> Result<()> {
    crate::store::save_whole_private(&linked_path(dir), &LinkedFile { linked: linked.to_vec() })
}

/// Read leniently: what each device last said is a cache, filled again as each connects.
fn load_cache(dir: &Path) -> HashMap<String, Cached> {
    let mut cache: HashMap<String, Cached> = crate::store::read_or_default(&cache_path(dir));
    cache.values_mut().for_each(Cached::restore);
    cache
}

fn save_cache(dir: &Path, cache: &HashMap<String, Cached>) {
    if let Ok(text) = serde_json::to_string(cache) {
        let _ = crate::store::write(&cache_path(dir), text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Session, Status};
    use serde_json::json;
    use std::net::TcpListener;

    /// A Mac from before linked bot settings is never sent a request it can't parse: it's told to
    /// update, and nothing goes to it. One that knows them is asked; its moves and wake schedules
    /// are asked as before.
    #[test]
    fn a_mac_from_before_linked_bot_settings_is_told_to_update_and_sent_nothing() {
        let peers = Peers::for_tests();
        let key = "a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f9".to_string();
        let short = short_of(&key).to_string();
        let (tx, rx) = sync_channel::<Going>(4);
        let older: Vec<String> = peerproto::KNOWS.iter().filter(|k| **k != peerproto::BOT_SETTINGS).map(|k| k.to_string()).collect();
        {
            let mut st = peers.0.lock();
            st.linked.push(Linked { key: key.clone(), name: "Kestrel".into(), linked_at: 1, via: "test".into(), color: None, kind: Some(peerproto::MAC.into()), tailnet: None, notify: None });
            st.conns.insert(key.clone(), Conn {
                serial: 1, dialed: false, via: Via::Test, peer_user: None, addr: None,
                tx: Out::new(tx, Closer::new(Arc::new(|| {}))), close: Closer::new(Arc::new(|| {})),
                name: "Kestrel".into(), app: "0.40.0".into(), kind: Some(peerproto::MAC.into()), watching: HashSet::new(),
                heard: true, linked_there: true, since: 1, outbox: Outbox::for_device_trusted(&older, false), knows: older,
                fed_board: 0, fed_at: None,
            });
        }
        let bot = format!("@{short}:b-1");
        let read = crate::bots::home::remote_settings(&peers, &bot, None).unwrap_err().to_string();
        assert_eq!(read, "Update Codealong on Kestrel to change this bot from here.");
        let edit = crate::bots::Bot { name: "Patrol".into(), ..Default::default() };
        let saved = crate::bots::home::remote_settings(&peers, &bot, Some(edit)).unwrap_err().to_string();
        assert_eq!(saved, read);
        assert!(rx.try_recv().is_err(), "nothing went to the older Mac");
        assert_eq!(peers.knows(&short, peerproto::BOT_HOME), Some(true), "its moves and wake schedules are still asked of it");
    }

    #[test]
    fn a_device_that_leaves_big_answers_waiting_is_let_go() {
        let (tx, rx) = sync_channel::<Going>(QUEUE_MAX);
        let closed = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let shut = closed.clone();
        let out = Out::new(tx, Closer::new(Arc::new(move || shut.store(true, Ordering::SeqCst))));
        let big = |id| Msg::Res { id, ok: true, result: Some(json!("x".repeat(QUEUE_BYTES_MAX / 2))), error: None };
        out.answer(big(1)).unwrap();
        assert!(out.waiting.load(Ordering::SeqCst) > QUEUE_BYTES_MAX / 2);
        out.send(Msg::Ping).unwrap();
        assert!(!closed.load(Ordering::SeqCst), "half the bytes, and a message that isn't an answer");
        assert!(out.answer(big(2)).is_err());
        assert!(closed.load(Ordering::SeqCst));
        assert_eq!(out.close.why().as_deref(), Some("it fell behind: more than 64 MB of answers waited to go to it"));
        // What was refused isn't counted as waiting.
        assert!(out.waiting.load(Ordering::SeqCst) < QUEUE_BYTES_MAX);
        assert!(matches!(rx.try_recv(), Ok(Going::Line(_))));
    }

    #[test]
    fn a_closed_connection_says_why_by_the_first_reason_given() {
        let closes = Arc::new(AtomicUsize::new(0));
        let counted = closes.clone();
        let closer = Closer::new(Arc::new(move || _ = counted.fetch_add(1, Ordering::SeqCst)));
        assert_eq!(closer.why(), None, "not closed here: its reader says how it ended");
        closer.close("it had more than 32 requests running here at once");
        // Its writer, failing once the connection is shut, closes it again.
        closer.clone().close("writing to it failed: Broken pipe");
        assert_eq!(closer.why().as_deref(), Some("it had more than 32 requests running here at once"));
        assert_eq!(closes.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn a_connection_closed_over_there_says_how_its_reader_stopped() {
        use std::io::{Error, ErrorKind};
        assert_eq!(ended_why(None), "it closed the connection");
        assert_eq!(ended_why(Some(&Error::from(ErrorKind::WouldBlock))), "nothing came from it for 80 s");
        assert_eq!(ended_why(Some(&Error::new(ErrorKind::TimedOut, "The other device went quiet."))), "nothing came from it for 80 s");
        assert_eq!(ended_why(Some(&Error::new(ErrorKind::ConnectionReset, "reset"))), "reading from it failed: reset");
        assert_eq!((open_for(Duration::from_secs(12)), open_for(Duration::from_secs(184)), open_for(Duration::from_secs(7_500))), ("12 s".into(), "3 min 4 s".into(), "2 h 5 min".into()));
    }

    pub(super) fn session(key: &str, status: Status) -> Session {
        Session { status, pid: Some(7), status_since: Some(1), last_activity: 1, last_prompt_at: 1, open_target: String::new(), ..crate::fixtures::session(key) }
    }

    pub(super) fn lane(id: &str, sessions: Vec<Session>) -> Lane {
        Lane { callsign: "c".into(), ..crate::fixtures::lane(id, sessions) }
    }

    pub(super) struct Device {
        pub(super) peers: Peers,
        pub(super) board: Arc<Mutex<Board>>,
        views: Arc<Mutex<Vec<DevicesView>>>,
        asked: Arc<Mutex<Vec<(String, Value)>>>,
        /// The side conversations of other devices' sessions its windows were handed.
        sides: Arc<Mutex<Vec<Side>>>,
        pub(super) dir: PathBuf,
    }

    /// What a device said last is shown before it connects again, so a copy kept by a build from
    /// before `Session::need` says why its sessions need you as it's loaded.
    #[test]
    fn a_kept_feed_from_before_needs_reads_them_as_its_loaded() {
        let dir = std::env::temp_dir().join(format!("codealong-peers-{}-kept-needs", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let waits = Session { status: Status::Needs, excerpt: Some("Bash · `make`".into()), ..crate::fixtures::session("claude:claude:s2") };
        let kept = Cached { replica: Replica { lanes: vec![crate::fixtures::lane("/Users/sam/app", vec![waits])], ..Replica::default() }, ..Cached::default() };
        save_cache(&dir, &HashMap::from([("mini".to_string(), kept)]));
        assert!(!std::fs::read_to_string(cache_path(&dir)).unwrap().contains("\"need\""));
        assert_eq!(load_cache(&dir)["mini"].replica.lanes[0].sessions[0].need, Some(crate::model::Need::Approval));
        let _ = std::fs::remove_dir_all(&dir);
    }

    pub(super) fn device(name: &str, lanes: Vec<Lane>) -> Device {
        device_where(name, lanes, |_| {})
    }

    /// A device whose folder `before` gets ready before it starts.
    fn device_where(name: &str, lanes: Vec<Lane>, before: impl FnOnce(&Path)) -> Device {
        // Tests run side by side; each device gets a folder of its own.
        static N: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!("codealong-peers-{}-{name}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        before(&dir);
        let cfg = DevicesCfg { enabled: true, name: name.into(), tailscale: false, iroh: false, ..DevicesCfg::default() };
        // The board carries `[devices]`, as the engine's does, so publishing it keeps them on.
        let board = Arc::new(Mutex::new(Board { lanes, devices: cfg.clone(), ..Board::default() }));
        let views = Arc::new(Mutex::new(Vec::new()));
        let asked = Arc::new(Mutex::new(Vec::new()));
        let sides = Arc::new(Mutex::new(Vec::new()));
        let (b, b_ans, v, a, sd) = (board.clone(), board.clone(), views.clone(), asked.clone(), sides.clone());
        let hooks = Hooks {
            snapshot: Box::new(move || {
                let mut snap = b.lock().unwrap().clone();
                let archived = crate::archived::ArchivedIndex::extract(&mut snap);
                (Arc::new(snap), Arc::new(archived))
            }),
            answer: Box::new(move |method, params, watching| {
                a.lock().unwrap().push((method.to_string(), json!({ "params": params, "watching": watching })));
                match method {
                    "machine-pulse" => Ok(json!(crate::pulse::Pulse { per_minute: 3, network: Some(Default::default()), ..Default::default() })),
                    "machine-pulse-card" => Ok(json!(crate::pulse::Card::default())),
                    "ledger-report" => Ok(json!({ "cost": crate::ledger::Report::default(), "analytics": null })),
                    "archived-sessions" => {
                        let query: crate::archived::ArchivedQuery = serde_json::from_value(params).map_err(|e| e.to_string())?;
                        let mut snap = b_ans.lock().unwrap().clone();
                        let archived = crate::archived::ArchivedIndex::extract(&mut snap);
                        let mut page = archived.query(&query);
                        page.items = page.items.into_iter().map(|e| peerfeed::shareable_entry(&e, &snap.pinned)).collect();
                        serde_json::to_value(page).map_err(|e| e.to_string())
                    }
                    "session-page" => Ok(json!({ "items": [], "before": null, "after": 0, "key": params["key"] })),
                    // A session that presented a film of three parts, which comes as any device sends one.
                    codealong_peer::api::SESSION_FILES => Ok(json!({ "bundles": [{ "cursor": 40, "n": 1, "at": 9, "caption": "The tour", "files": [{ "path": "/w/tour.mp4", "shown": "/w/tour.mp4", "name": "tour.mp4", "kind": "file", "size": FILM, "changed": 7 }] }] })),
                    codealong_peer::api::SESSION_FILE_STAT => Ok(json!(vec![Value::Null; params["files"].as_array().map_or(0, Vec::len)])),
                    codealong_peer::api::SESSION_FOLDER_LIST => Ok(json!({ "folder": { "path": "/w/renders", "name": "renders", "kind": "folder", "protected": params["asked"] != json!(true) }, "entries": [] })),
                    codealong_peer::api::SESSION_FOLDER_TREE => Ok(json!({ "folders": [{ "way": "", "files": [{ "name": "hero.png", "size": 4 }] }, { "way": "light", "files": [], "shut": true }] })),
                    codealong_peer::api::SENT_FILE => {
                        let from = params["from"].as_u64().unwrap().min(FILM);
                        let bytes = vec![b'f'; (FILM - from).min(codealong_peer::api::FILE_PART_BYTES as u64) as usize];
                        Ok(json!({ "data": data_encoding::BASE64.encode(&bytes), "size": FILM, "changed": 7 }))
                    }
                    "search" => Ok(json!({ "hits": [{ "key": "claude:claude:s1", "snippet": "the webhook", "you": true, "at": 5 }], "building": false, "off": false })),
                    "session-send" | codealong_peer::api::AGENT_MESSAGE => Ok(json!({ "message": "Sent.", "opened": false })),
                    "session-stream" | "side-get" | "side-close" | "side-forget" => Ok(Value::Null),
                    codealong_peer::api::BOT_HOME => Ok(params["device"].clone()),
                    "bot-conversation" => Ok(json!({ "entries": [{ "kind": "post", "at": 2, "text": "PR #7 waits on you.", "session": "claude:claude:s2", "n": 1 }], "start": 0 })),
                    "bot-send" | "bot-answer" => Ok(json!({ "message": "Sent to Security.", "entry": { "kind": "you", "at": 3, "text": params["text"] } })),
                    "bot-pause" if params["paused"] == json!(true) => Ok(json!({ "message": "Security's schedules are paused." })),
                    "bot-pause" => Ok(json!({ "message": "Security's schedules wake it again." })),
                    "bot-fresh" => Ok(json!({ "message": "A new session takes over for Security." })),
                    "bot-dismiss" if params["ask_id"] == "ask-gone" => Err("That ask of Security's isn't open any more: it's already answered or dismissed.".into()),
                    "bot-dismiss" => Ok(json!({ "message": "Dismissed Security's ask." })),
                    "side-ask" => Ok(json!({ "id": "9-1", "key": params["key"], "turns": [{ "question": params["text"], "at": 3 }], "running": true })),
                    "side-past" => Ok(json!([{ "id": "7-1", "key": params["key"], "title": "s2", "startedAt": 1, "lastAt": 2, "turns": [{ "question": "Why?", "answer": "Because it is.", "done": true, "at": 1 }] }])),
                    "session-rename" | "mark-seen" | "session-archive" | "terminal-watch" => Ok(Value::Null),
                    "terminal-input" | codealong_peer::api::SESSION_RUN | codealong_peer::api::SESSION_ANSWER | codealong_peer::api::SESSION_ACCEPT_ALL | codealong_peer::api::BOT_DESKTOP => Ok(json!(true)),
                    "call-plan" | "call-start" | "call-now" | "call-end" => Ok(json!({ "id": "c1", "with": "bot:b-1" })),
                    "session-emblem" => Ok(json!({ "emblem": { "emoji": params["emoji"], "name": "" }, "given": true })),
                    // As a Mac does that knows it, asked to end work under way; else as one from
                    // before it does (and a stop timeout or nested operation error reaches the
                    // caller without archiving).
                    "session-done" if params["key"] == "claude:claude:stuck" => Err("Its turn didn't stop: The agent didn't finish stopping its turn in time.".into()),
                    "session-done" if params["key"] == "claude:claude:nested-unknown" => Err("Its turn didn't stop: adapter doesn't know how to session/delete.".into()),
                    "session-done" if params["key"] == "claude:claude:quoted-done" => Err("Its turn didn't stop: helper doesn't know how to session-done.".into()),
                    "session-done" if params["key"] == "claude:claude:longer-done" => Err("Codealong on this device doesn't know how to session-done-extra yet; update it here.".into()),
                    "session-done" if params["stop"] == true => Ok(json!({ "done": true, "message": "Done with “s2”: its turn is stopped and it's archived.", "noted": false })),
                    "session-done" => Err("Codealong on this device doesn't know how to session-done yet; update it here.".into()),
                    // A request that takes a while, as a side question does.
                    "slow" => {
                        std::thread::sleep(Duration::from_millis(800));
                        Ok(Value::Null)
                    }
                    "start-options" => Ok(json!({ "accounts": [{ "name": "claude", "harness": "claude", "places": [{ "place": "background", "label": "Background" }], "chosen": null, "unavailable": null, "defaultModel": "opus", "preferred": true }], "codexProjects": [], "claudeModels": [{ "id": "opus", "label": "Opus" }] })),
                    "session-listen" => Ok(Value::Null),
                    _ => Err(format!("no {method}")),
                }
            }),
            emit: Box::new(move |view| v.lock().unwrap().push(view.clone())),
            side: Box::new(move |s| sd.lock().unwrap().push(s)),
        };
        let peers = Peers::with_key(dir.clone(), SecretKey::generate(), hooks);
        peers.configure(&cfg);
        peers.0.lock().my_user = Some("sam@example.com".into());
        Device { peers, board, views, asked, sides, dir }
    }

    /// Joins two devices over a loopback TCP connection, as the tailnet would, both machines Sam's.
    pub(super) fn join(a: &Device, b: &Device) {
        join_as(a, "sam@example.com", b, "sam@example.com");
    }

    /// Joins two devices, `a` on `a_user`'s machine and `b` on `b_user`'s, as `tailscale whois`
    /// would tell each about the other.
    fn join_as(a: &Device, a_user: &str, b: &Device, b_user: &str) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let dialer = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let (accepted, _) = l.accept().unwrap();
        a.peers.attach(Wire::tcp(dialer).unwrap(), Via::Test, true, None, Some(b_user.into()), None);
        b.peers.attach(Wire::tcp(accepted).unwrap(), Via::Test, false, None, Some(a_user.into()), None);
    }

    pub(super) fn until(what: &str, f: impl Fn() -> bool) {
        let end = Instant::now() + Duration::from_secs(10);
        while Instant::now() < end {
            if f() {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("timed out waiting for {what}");
    }

    pub(super) fn key_of(m: &Device) -> String {
        m.peers.0.me.get().unwrap().hex.clone()
    }

    pub(super) fn link(a: &Device, b: &Device) {
        until("b to be found", || a.peers.view().found.iter().any(|f| f.key == key_of(b)));
        let code = a.peers.link(&key_of(b)).unwrap();
        until("b to be asked", || b.peers.view().asks.iter().any(|x| x.key == key_of(a)));
        assert_eq!(b.peers.view().asks[0].code, code, "both devices show the same code");
        b.peers.answer_link(&key_of(a), true).unwrap();
        until("both linked", || a.peers.view().devices.iter().any(|d| d.online && d.key == key_of(b)) && b.peers.view().devices.iter().any(|d| d.online && d.key == key_of(a)));
    }

    /// The phone's client (codealong-peer's device that only watches) links with a Mac's link
    /// code, gets its feed, reads through the Mac's own functions, and is refused what needs
    /// remote control there.
    /// A loopback connection to `mac`, as a phone's reconnect through iroh would reach it.
    fn reconnect(mac: &Device) -> Wire {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let dialer = TcpStream::connect(("127.0.0.1", l.local_addr().unwrap().port())).unwrap();
        let (accepted, _) = l.accept().unwrap();
        mac.peers.attach(Wire::tcp(accepted).unwrap(), Via::Test, false, None, None, None);
        Wire::tcp(dialer).unwrap()
    }

    #[test]
    fn a_phone_is_fed_sooner_than_a_mac_once_the_board_settles() {
        let t = Instant::now();
        // Nothing went to it yet: once the board settles, or at once when a feed was asked for
        // (a device just linked).
        assert_eq!(feed_due(Some(t), None, FEED_EVERY), Some(t + SETTLE));
        assert_eq!(feed_due(None, None, FEED_EVERY), None);
        // A feed went to it just before the board changed: a Mac waits a second after that one,
        // a phone or a tablet a quarter.
        let fed = t - Duration::from_millis(50);
        assert_eq!(feed_due(Some(t), Some(fed), feed_every(Some(peerproto::MAC))), Some(fed + FEED_EVERY));
        assert_eq!(feed_due(Some(t), Some(fed), feed_every(Some(peerproto::PHONE))), Some(fed + WATCHER_FEED_EVERY));
        assert_eq!(feed_every(Some(peerproto::TABLET)), WATCHER_FEED_EVERY);
        // A device from before hellos said what it is is a Mac.
        assert_eq!(feed_every(None), FEED_EVERY);
    }

    #[test]
    fn a_watching_device_links_with_a_code_and_reads() {
        let mac = device("Mini", vec![lane("/Users/sam/app", vec![session("claude:claude:s2", Status::Needs)])]);
        // A link code as Settings › Devices makes one, without starting iroh.
        let secret = "00112233445566778899".to_string();
        mac.peers.0.lock().codes.push((secret.clone(), now_ms() + LINK_CODE_FOR_MS));
        let code = Ticket { key: mac.peers.0.me.get().unwrap().key, secret }.encode();

        let dir = mac.dir.with_extension("phone");
        let phone = codealong_peer::client::Client::new(dir.clone(), SecretKey::generate(), "iPhone".into(), "0.1.0".into(), peerproto::PHONE, Box::new(|| {}));
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let dialer = TcpStream::connect(("127.0.0.1", l.local_addr().unwrap().port())).unwrap();
        let (accepted, _) = l.accept().unwrap();
        // The Mac takes it as it takes a connection through iroh: from no tailnet user.
        mac.peers.attach(Wire::tcp(accepted).unwrap(), Via::Test, false, None, None, None);
        assert_eq!(phone.link_wire(&code, Wire::tcp(dialer).unwrap()).unwrap(), "Mini");

        // Listed as a phone, apart from the devices whose boards the views show.
        until("the Mac to list the phone", || mac.peers.view().phones.iter().any(|d| d.name == "iPhone" && d.online && d.kind == "phone"));
        assert!(mac.peers.view().devices.is_empty());
        assert!(mac.peers.0.lock().linked[0].watches(), "devices.json remembers it's a phone");
        until("the Mac's feed", || phone.with_feeds(|f| f.first().is_some_and(|(_, r)| r.lanes.len() == 1)));
        let d = phone.devices().remove(0);
        assert!(d.online && d.linked_back && !d.remote_control, "{d:?}");
        assert_eq!(d.name, "Mini");
        assert_eq!(phone.with_feeds(|f| f[0].1.lanes[0].sessions[0].status), Status::Needs);

        let page = phone.page(&d.short, "claude:claude:s2", None).unwrap();
        assert!(page.items.is_empty() && page.before.is_none());
        assert_eq!(mac.asked.lock().unwrap().last().unwrap().1["params"]["key"], "claude:claude:s2");
        let refused = phone.send(&d.short, "claude:claude:s2", "hi", false).unwrap_err();
        assert!(refused.contains("Remote control is off on Mini"), "{refused}");
        // Naming a session changes how it's listed, not what its agent does: it needs no remote
        // control.
        phone.rename(&d.short, "claude:claude:s2", "Fix the build").unwrap();
        // Asked by a phone, which runs no agents: what it sends is its user's own.
        assert_eq!(*mac.asked.lock().unwrap().last().unwrap(), ("session-rename".to_string(), json!({ "params": { "key": "claude:claude:s2", "name": "Fix the build" }, "watching": true })));
        // Where it could start a session reads without remote control; starting one needs it.
        let options = phone.start_options(&d.short).unwrap();
        assert_eq!((options.accounts[0].name.as_str(), options.accounts[0].places[0].place), ("claude", codealong_peer::api::Place::Background));
        let spec = codealong_peer::api::StartSpec { lane_id: "/Users/sam/app".into(), account: "claude".into(), place: codealong_peer::api::Place::Background, prompt: "Fix the build".into(), model: None, effort: None, worktree: false, todos: vec![], from: None, helper: false, report: false, incognito: false };
        assert!(phone.start_session(&d.short, &spec).unwrap_err().contains("Remote control is off on Mini"));
        // A phone has nothing to search, so a search on the Mac doesn't ask it.
        assert!(mac.peers.search(&["webhook".into()]).is_empty());

        // Gone, it's remembered with when it was last here.
        assert_eq!(phone.with_feeds(|f| f[0].1.rev), 1, "one whole feed so far");
        phone.stop();
        until("the Mac to see the phone go", || mac.peers.view().phones.first().is_some_and(|p| !p.online && p.last_seen.is_some()));

        // Back after the Mac changed: it picks up where its copy left off, rather than taking
        // everything again.
        mac.board.lock().unwrap().lanes[0].sessions[0].status = Status::Unread;
        mac.peers.publish(&mac.board.lock().unwrap());
        phone.connect_wire(reconnect(&mac), mac.peers.0.me.get().unwrap().key);
        until("the change to arrive", || phone.with_feeds(|f| f[0].1.lanes.first().is_some_and(|l| l.sessions[0].status == Status::Unread)));
        assert_eq!(phone.with_feeds(|f| f[0].1.rev), 2, "only what changed, after its Have");

        // A reply being written reaches the phone watching its session, and goes with the turn.
        assert!(phone.watch(&d.short, &["claude:claude:s2".to_string()]));
        mac.peers.stream(codealong_peer::api::Stream { key: "claude:claude:s2".into(), text: "Looking at the build".into(), tool: None });
        until("the reply", || phone.stream(&d.short, "claude:claude:s2").is_some_and(|s| s.text == "Looking at the build"));
        mac.peers.stream(codealong_peer::api::Stream { key: "claude:claude:s2".into(), text: String::new(), tool: None });
        until("the turn's end", || phone.stream(&d.short, "claude:claude:s2").is_none());
        // Stopping a turn acts on the session, so it needs remote control there, and so does
        // being done with it, which closes its terminal.
        assert!(phone.cancel(&d.short, "claude:claude:s2").unwrap_err().contains("Remote control is off on Mini"));
        assert!(phone.done(&d.short, "claude:claude:s2", false).unwrap_err().contains("Remote control is off on Mini"));

        // A Mac that forgot the phone without saying so (its list edited): the phone still has
        // it, and a new code links them again.
        {
            let mut st = mac.peers.0.lock();
            let key = st.linked[0].key.clone();
            mac.peers.0.forget(&mut st, &key).unwrap();
        }
        phone.connect_wire(reconnect(&mac), mac.peers.0.me.get().unwrap().key);
        until("the phone to hear it's forgotten", || phone.devices().first().is_some_and(|d| d.online && !d.linked_back));
        let secret = "99887766554433221100".to_string();
        mac.peers.0.lock().codes.push((secret.clone(), now_ms() + LINK_CODE_FOR_MS));
        let again = Ticket { key: mac.peers.0.me.get().unwrap().key, secret }.encode();
        assert_eq!(phone.link_wire(&again, reconnect(&mac)).unwrap(), "Mini");
        until("linked again on both sides", || mac.peers.view().phones.first().is_some_and(|p| p.online) && phone.devices().first().is_some_and(|d| d.linked_back));

        // Unlinking on the phone unlinks the Mac too.
        phone.unlink(&d.key).unwrap();
        until("the Mac to forget the phone", || mac.peers.view().phones.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Where your phone takes notifications is kept with its link, told on each connection and as it
    /// changes, and goes with the link, from either side.
    #[test]
    fn a_phone_says_where_it_takes_notifications_until_its_unlinked() {
        use codealong_peer::api::{params::NotifyMe, NotifyStands};
        let mac = device("Mini", vec![]);
        *mac.peers.0.test_config.lock().unwrap() = Some(Ok(Arc::default()));
        let secret = "00112233445566778899".to_string();
        mac.peers.0.lock().codes.push((secret.clone(), now_ms() + LINK_CODE_FOR_MS));
        let code = Ticket { key: mac.peers.0.me.get().unwrap().key, secret }.encode();
        let phone = codealong_peer::client::Client::new(mac.dir.with_extension("phone"), SecretKey::generate(), "iPhone".into(), "0.1.0".into(), peerproto::PHONE, Box::new(|| {}));
        let at = NotifyMe { token: "c0ffee".into(), app: "dev.example.app".into(), team: "ATLAS12345".into(), sandbox: true, seal: "0f".repeat(32) };
        let says = Arc::new(Mutex::new(at.clone()));
        let now = says.clone();
        phone.notices_at(move |_| Some(now.lock().unwrap().clone()));
        assert_eq!(phone.link_wire(&code, reconnect(&mac)).unwrap(), "Mini");
        let kept = || mac.peers.phones_notified().into_iter().map(|p| (p.name, p.at)).collect::<Vec<_>>();
        until("the Mac to keep it", || kept() == [("iPhone".to_string(), at.clone())]);
        assert_eq!(load_linked(&mac.dir)[0].notify.as_ref(), Some(&at), "for the next launch too");
        if !crate::os::is_windows() {
            assert_eq!(crate::os::files::mode_of(&std::fs::metadata(linked_path(&mac.dir)).unwrap()) & 0o777, 0o600, "only yours to read");
        }
        // This Mac isn't set to tell it anything, which the phone hears.
        until("why it's told nothing", || phone.notices(&key_of(&mac)).is_some_and(|s: NotifyStands| s.why.is_some_and(|w| w.contains("through = \"codealong\""))));

        // Another token takes its place; Apple having let go of the first says nothing of this one.
        let first = mac.peers.phones_notified().remove(0);
        *says.lock().unwrap() = NotifyMe { token: "beef".into(), ..at.clone() };
        phone.notices_changed();
        until("the new token", || kept().first().is_some_and(|(_, at)| at.token == "beef"));
        mac.peers.notify_no_more(&first);
        assert_eq!(kept().len(), 1);
        mac.peers.notify_no_more(&mac.peers.phones_notified().remove(0));
        assert!(kept().is_empty() && mac.peers.0.lock().linked.len() == 1, "it's linked still");

        // Said again, then turned off there.
        phone.notices_changed();
        until("it again", || kept().len() == 1);
        *says.lock().unwrap() = NotifyMe::default();
        phone.notices_changed();
        until("it to take none", || kept().is_empty());

        *says.lock().unwrap() = at.clone();
        phone.notices_changed();
        until("it once more", || kept().len() == 1);
        phone.unlink(&key_of(&mac)).unwrap();
        until("the link to go, and that with it", || mac.peers.0.lock().linked.is_empty() && kept().is_empty());

        // Nothing that isn't what it says goes into a request to Apple, and no Mac is told this way.
        let ask = |watching, at: NotifyMe| mac.peers.0.notify_me("none", watching, serde_json::to_value(at).unwrap());
        for wrong in [NotifyMe { token: "../x".into(), ..at.clone() }, NotifyMe { app: "a\nb".into(), ..at.clone() }, NotifyMe { team: "me".into(), ..at.clone() }, NotifyMe { seal: "0f".into(), ..at.clone() }] {
            assert!(ask(true, wrong).is_err());
        }
        assert!(ask(true, at.clone()).is_ok() && ask(false, at).unwrap_err().contains("Only your linked phone"));
        // Nor is one told anything by a machine whose [devices] is turned off.
        assert_eq!(mac.peers.short().as_deref(), Some(short_of(&key_of(&mac))));
        mac.peers.configure(&DevicesCfg::default());
        assert_eq!(mac.peers.short(), None);
    }

    /// A phone's requests are yours (actions.rs `From::Phone`): it can run a command for a
    /// session. A device linked as a Mac that comes back with the same key saying it's a phone
    /// isn't taken for one, so what it asks stays another Mac's.
    #[test]
    fn a_device_linked_as_a_mac_stays_one_whatever_its_hello_says() {
        let mac = device("Mini", vec![lane("/Users/sam/app", vec![session("claude:claude:s2", Status::Needs)])]);
        let on = DevicesCfg { remote_control: true, ..mac.peers.0.lock().cfg.clone() };
        mac.board.lock().unwrap().devices = on.clone();
        mac.peers.configure(&on);
        let secret = "00112233445566778899".to_string();
        mac.peers.0.lock().codes.push((secret.clone(), now_ms() + LINK_CODE_FOR_MS));
        let code = Ticket { key: mac.peers.0.me.get().unwrap().key, secret }.encode();
        let dir = mac.dir.with_extension("book");
        let key = SecretKey::generate();
        let book = codealong_peer::client::Client::new(dir.clone(), key.clone(), "Book".into(), "0.1.0".into(), peerproto::MAC, Box::new(|| {}));
        assert_eq!(book.link_wire(&code, reconnect(&mac)).unwrap(), "Mini");
        until("the Mac to link it", || mac.peers.0.lock().linked.iter().any(|l| l.name == "Book"));
        assert!(!mac.peers.0.lock().linked[0].watches());
        book.stop();
        let hex = mac.peers.0.lock().linked[0].key.clone();
        until("the Mac to see it go", || !mac.peers.0.lock().conns.contains_key(&hex));

        let posing = codealong_peer::client::Client::new(dir.clone(), key, "Book".into(), "0.1.0".into(), peerproto::PHONE, Box::new(|| {}));
        posing.connect_wire(reconnect(&mac), mac.peers.0.me.get().unwrap().key);
        until("it to be back", || posing.devices().first().is_some_and(|d| d.online && d.linked_back));
        let d = posing.devices().remove(0);
        posing.rename(&d.short, "claude:claude:s2", "Fix the build").unwrap();
        assert_eq!(mac.asked.lock().unwrap().last().unwrap().1["watching"], json!(false), "asked as a Mac, not as your phone");
        assert!(!mac.peers.0.lock().linked[0].watches(), "devices.json still has it as a Mac");
        assert!(mac.peers.view().phones.is_empty());
        posing.stop();
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A phone keeps a Mac's bots from its feed and reads their conversations as any linked device
    /// may, and writes to them, as yours, only once remote control is on there.
    /// A frame as a terminal here makes it: the rows `lines` from the top, whole or not.
    fn term_frame(seq: u64, full: bool, lines: &[(u16, &str)]) -> crate::terminals::Frame {
        use crate::terminals::screen;
        let lines = lines.iter().map(|(y, t)| screen::Line { y: *y, runs: vec![screen::Run { x: 0, look: 0, cells: t.chars().map(String::from).collect() }] }).collect();
        screen::Frame { id: "t-1".into(), seq, cols: 20, rows: 3, full, lines, looks: vec![screen::Look::default()], cursor: None, fg: 0xffffff, bg: 0, scroll: screen::Scroll::default(), mouse: false }
    }

    #[test]
    fn a_phone_watches_a_terminal_and_types_into_it_with_remote_control_on() {
        let mac = device("Mini", vec![lane("/Users/sam/app", vec![session("claude:claude:s2", Status::Needs)])]);
        let secret = "00112233445566778899".to_string();
        mac.peers.0.lock().codes.push((secret.clone(), now_ms() + LINK_CODE_FOR_MS));
        let code = Ticket { key: mac.peers.0.me.get().unwrap().key, secret }.encode();
        let phone = codealong_peer::client::Client::new(mac.dir.with_extension("phone"), SecretKey::generate(), "iPhone".into(), "0.1.0".into(), peerproto::PHONE, Box::new(|| {}));
        assert_eq!(phone.link_wire(&code, reconnect(&mac)).unwrap(), "Mini");
        let d = phone.devices().remove(0);
        until("the Mac's hello", || phone.knows_terminals(&d.short));
        // Nothing is sent of a terminal nobody watches.
        mac.peers.terminal(&term_frame(1, true, &[(0, "before")]));
        assert!(phone.terminal_screen(&d.short, "t-1").is_none());

        // Watching reads, so it needs no remote control; the terminal is watched for every device.
        phone.terminal_watch(&d.short, "claude:claude:s2", "t-1", true).unwrap();
        let (method, asked) = mac.asked.lock().unwrap().last().cloned().unwrap();
        assert_eq!((method.as_str(), &asked["params"]), ("terminal-watch", &json!({ "key": "claude:claude:s2", "id": "t-1", "on": true })));
        // What changed before a whole frame came can't be drawn, so it isn't sent.
        mac.peers.terminal(&term_frame(2, false, &[(1, "early")]));
        mac.peers.terminal(&term_frame(3, true, &[(0, "Continue? [y/N]")]));
        until("the whole frame", || phone.terminal_screen(&d.short, "t-1").is_some_and(|s| s.whole));
        assert_eq!(phone.terminal_screen(&d.short, "t-1").unwrap().text(), ["Continue? [y/N]", "", ""]);
        // What changed comes after, merged.
        mac.peers.terminal(&term_frame(4, false, &[(1, "y")]));
        mac.peers.terminal(&term_frame(5, false, &[(2, "Restoring…")]));
        until("what changed", || phone.terminal_screen(&d.short, "t-1").is_some_and(|s| s.text() == ["Continue? [y/N]", "y", "Restoring…"]));

        // Typing acts as you, so it needs remote control there.
        let enter = codealong_peer::terminal::Input::Key { code: "Enter".into(), text: None, unshifted: None, mods: Default::default(), action: Default::default() };
        let typed = phone.terminal_input(&d.short, "claude:claude:s2", "t-1", vec![enter.clone()], None, false);
        assert!(typed.unwrap_err().contains("Remote control is off on Mini"));
        let on = DevicesCfg { remote_control: true, ..mac.peers.0.lock().cfg.clone() };
        mac.board.lock().unwrap().devices = on.clone();
        mac.peers.configure(&on);
        assert!(phone.terminal_input(&d.short, "claude:claude:s2", "t-1", vec![enter], None, false).unwrap());
        let (method, asked) = mac.asked.lock().unwrap().last().cloned().unwrap();
        assert_eq!((method.as_str(), &asked["params"]["inputs"], &asked["watching"]), ("terminal-input", &json!([{ "kind": "key", "code": "Enter", "mods": {} }]), &json!(true)));

        // Stopped, nothing more of it is kept or sent.
        phone.terminal_watch(&d.short, "claude:claude:s2", "t-1", false).unwrap();
        assert_eq!(mac.asked.lock().unwrap().last().unwrap().1["params"]["on"], json!(false));
        assert!(phone.terminal_screen(&d.short, "t-1").is_none());
        assert!(!mac.peers.0.lock().terminals.watched("t-1", Instant::now()));

        // Unlinked while it watches, it's sent nothing more of it.
        phone.terminal_watch(&d.short, "claude:claude:s2", "t-1", true).unwrap();
        assert!(mac.peers.0.lock().terminals.watched("t-1", Instant::now()));
        {
            let mut st = mac.peers.0.lock();
            let key = st.linked[0].key.clone();
            mac.peers.0.forget(&mut st, &key).unwrap();
        }
        assert!(!mac.peers.0.lock().terminals.watched("t-1", Instant::now()));
    }

    #[test]
    fn a_phone_that_hears_is_the_ear_of_a_session_here() {
        use crate::ear::Event;
        use codealong_peer::client::{Client, EarAsk};
        use codealong_peer::ears::Ears;
        let mac = device("Mini", vec![lane("/Users/sam/app", vec![session("claude:claude:s2", Status::Idle)])]);
        let on = DevicesCfg { remote_control: true, ..mac.peers.0.lock().cfg.clone() };
        mac.board.lock().unwrap().devices = on.clone();
        mac.peers.configure(&on);
        let joined = |name: &str, ear: Option<std::sync::mpsc::Sender<EarAsk>>| {
            let secret = format!("0011223344556677{:04}", name.len());
            mac.peers.0.lock().codes.push((secret.clone(), now_ms() + LINK_CODE_FOR_MS));
            let code = Ticket { key: mac.peers.0.me.get().unwrap().key, secret }.encode();
            let phone = Client::new(mac.dir.with_extension(name), SecretKey::generate(), name.into(), "0.1.0".into(), peerproto::PHONE, Box::new(|| {}));
            if let Some(tx) = ear {
                let tx = std::sync::Mutex::new(tx);
                phone.hears(move |_, ask| match &ask {
                    EarAsk::Start { listening, .. } if listening == "l-no" => Err("The microphone is turned off for Codealong.".into()),
                    _ => tx.lock().unwrap().send(ask).map_err(|e| e.to_string()),
                });
            }
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            let dialer = TcpStream::connect(("127.0.0.1", l.local_addr().unwrap().port())).unwrap();
            mac.peers.attach(Wire::tcp(l.accept().unwrap().0).unwrap(), Via::Test, false, None, None, None);
            phone.link_wire(&code, Wire::tcp(dialer).unwrap()).unwrap();
            let short = phone.key()[..10].to_string();
            until("the phone's hello", || mac.peers.knows(&short, peerproto::PRS) == Some(true));
            (phone, short)
        };
        let (tx, asked) = std::sync::mpsc::channel();
        let (phone, short) = joined("hears", Some(tx));
        let there = phone.devices().remove(0).short;
        assert_eq!(mac.peers.knows(&short, peerproto::HEARS), Some(true));
        assert!(phone.takes_ears(&there) && mac.peers.watches(&short));
        // What it asks says which phone it is, for the Mac to hear with that one.
        phone.listen(&there, "claude:claude:s2", json!({ "mic": true, "role": "talk" })).unwrap();
        let (method, asks) = mac.asked.lock().unwrap().last().cloned().unwrap();
        let asks = &asks["params"];
        assert_eq!((method.as_str(), &asks["device"], &asks["on"], &asks["ask"]["role"]), ("session-listen", &json!(short), &json!(true), &json!("talk")));

        // Asked to hear for it, it does, and for no other. When it can't, it says why.
        let start = |id: &str, key: &str| mac.peers.ask(&short, "ear-start", json!({ "listening": id, "key": key, "hints": ["Kestrel"] }), Duration::from_secs(5));
        start("l-1", "claude:claude:s2").unwrap();
        assert_eq!(asked.recv().unwrap(), EarAsk::Start { listening: "l-1".into(), key: "claude:claude:s2".into(), hints: vec!["Kestrel".into()] });
        assert!(start("l-no", "claude:claude:s3").unwrap_err().contains("only when it's asked to there"));
        phone.listen(&there, "claude:claude:s3", json!({ "mic": true, "role": "notes" })).unwrap();
        assert!(start("l-no", "claude:claude:s3").unwrap_err().contains("microphone is turned off"));

        // What it hears comes to the listening as a Mac's would, and it's told where that stands.
        let heard = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let kept = heard.clone();
        crate::farear::hear_from(&short, "l-1", "claude:claude:s2", move |e| kept.lock().unwrap().push(e));
        let said = Event::Final { source: "You".into(), text: "Keep retrying.".into(), at: 1_000, until: 2_000 };
        assert!(phone.heard(&there, "l-1", vec![serde_json::to_value(&said).unwrap()]));
        until("what the phone heard", || *heard.lock().unwrap() == [said.clone()]);
        assert!(mac.peers.ears(&short, Ears::Glance { listening: "l-1".into(), session: "claude:claude:s2".into(), glance: Some(json!({ "cue": "Ask about the date" })) }));
        until("where it stands", || phone.listenings(&there).first().is_some_and(|l| (l.session.as_str(), &l.glance["cue"]) == ("claude:claude:s2", &json!("Ask about the date"))));
        mac.peers.ears(&short, Ears::Glance { listening: "l-1".into(), session: "claude:claude:s2".into(), glance: None });
        until("its end", || phone.listenings(&there).is_empty());
        // Ending one names it, since its session can have begun another since.
        phone.end_listening(&there, "claude:claude:s2", "l-1").unwrap();
        let (_, asks) = mac.asked.lock().unwrap().last().cloned().unwrap();
        assert_eq!((&asks["params"]["on"], &asks["params"]["listening"]), (&json!(false), &json!("l-1")));
        assert!(!phone.heard(&there, "l-1", vec![serde_json::to_value(&said).unwrap()]), "nothing more is heard for it");
        mac.peers.ask(&short, "ear-stop", json!({ "listening": "l-1", "done": true }), Duration::from_secs(5)).unwrap();
        assert_eq!(asked.recv().unwrap(), EarAsk::Stop { listening: "l-1".into(), done: true });

        // A phone whose app hears nothing doesn't say it does, and refuses as it always has.
        let (deaf, short) = joined("deaf-one", None);
        assert_eq!(mac.peers.knows(&short, peerproto::HEARS), Some(false));
        let refused = mac.peers.ask(&short, "ear-start", json!({ "listening": "l-2", "key": "claude:claude:s2" }), Duration::from_secs(5)).unwrap_err();
        assert!(refused.contains("only watches"), "{refused}");
        drop(deaf);
    }

    /// Another of your Macs' windows use a terminal here as your phone does (remote_terminals.rs
    /// there): its frames go on to the windows watching it, and typing into it, reading it, opening
    /// and closing one need remote control here, from a Mac that says its command never asks for
    /// them (`proto::MAC_TERMINALS`). One from before, which would pass on what an agent asked, is
    /// told to update.
    #[test]
    fn what_one_macs_ear_hears_goes_in_order_to_the_mac_whose_session_listens() {
        use crate::ear::Event;
        use codealong_peer::ears::Ears;
        let mini = device("Mini", vec![]);
        let book = device("Book", vec![]);
        join(&book, &mini);
        link(&book, &mini);
        let (mini_short, book_short) = (short_of(&key_of(&mini)).to_string(), short_of(&key_of(&book)).to_string());
        until("the Mini's hello", || book.peers.knows(&mini_short, peerproto::EARS) == Some(true));
        // A session on the Mini hears with the Book's ear (farear.rs): what the Book hears goes
        // there as it's heard, in the order heard.
        let heard = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let kept = heard.clone();
        crate::farear::hear_from(&book_short, "l-ears", "claude:claude:s2", move |e| kept.lock().unwrap().push(e));
        let events = [
            Event::Partial { source: "Them".into(), text: "and one".into() },
            Event::Partial { source: "Them".into(), text: String::new() },
            Event::Final { source: "Them".into(), text: "And one more thing.".into(), at: 1_000, until: 2_000 },
        ];
        let handed = |e: &Event| Ears::Heard { listening: "l-ears".into(), events: vec![serde_json::to_value(e).unwrap()] };
        for e in &events {
            assert!(book.peers.ears(&mini_short, handed(e)));
        }
        until("what the Book heard, at the Mini", || heard.lock().unwrap().len() == events.len());
        assert_eq!(*heard.lock().unwrap(), events.to_vec());
        // Only what the Mac it hears with hands over is taken.
        crate::farear::arrived("0000000000", handed(&events[0]));
        assert_eq!(heard.lock().unwrap().len(), events.len());
        // A Mac that doesn't say it knows how is handed nothing.
        book.peers.0.lock().conns.get_mut(&key_of(&mini)).unwrap().knows.retain(|w| w != peerproto::EARS);
        assert!(!book.peers.ears(&mini_short, handed(&events[0])));
    }

    #[test]
    fn another_macs_windows_watch_a_terminal_here_and_type_into_it() {
        let mini = device("Mini", vec![lane("/Users/sam/app", vec![session("claude:claude:s2", Status::Needs)])]);
        let book = device("Book", vec![]);
        join(&book, &mini);
        link(&book, &mini);
        let short = short_of(&key_of(&mini)).to_string();
        until("the Mini's hello", || book.peers.knows(&short, peerproto::MAC_TERMINALS) == Some(true));
        assert!(book.peers.view().devices[0].terminals, "the windows show its sessions' terminals");

        // A window on the Book shows the Mini's terminal t-1 (as listing and watching do there).
        let id = peerfeed::remote_key(&short, "t-1");
        let tab = codealong_peer::terminal::Tab { id: "t-1".into(), shell: "zsh".into(), running: true, ..Default::default() };
        crate::remote_terminals::with_shown(|s| {
            s.on_listed(&short, "claude:claude:s2", &[tab]);
            assert!(s.on_watch(&id, "main", true, Instant::now()).unwrap().ask.is_some());
        });
        let watch = json!({ "key": "claude:claude:s2", "id": "t-1", "on": true });
        book.peers.ask(&short, "terminal-watch", watch, Duration::from_secs(5)).unwrap();
        mini.peers.terminal(&term_frame(1, true, &[(0, "$ make")]));
        mini.peers.terminal(&term_frame(2, false, &[(1, "ok")]));
        until("its screen on the Book", || {
            crate::remote_terminals::with_shown(|s| s.kept(&id)).is_some_and(|f| {
                let mut screen = codealong_peer::terminal::Screen::default();
                screen.apply(f);
                screen.text() == ["$ make", "ok", ""]
            })
        });

        // Typing acts as you there, so it needs remote control on at the Mini.
        let typed = json!({ "key": "claude:claude:s2", "id": "t-1", "inputs": [{ "kind": "mouse", "action": "down", "button": "left", "x": 4.0, "y": 8.0, "mods": {} }] });
        let refused = book.peers.ask(&short, "terminal-input", typed.clone(), Duration::from_secs(5)).unwrap_err();
        assert!(refused.contains("Remote control is off on Mini"), "{refused}");
        let on = DevicesCfg { remote_control: true, ..mini.peers.0.lock().cfg.clone() };
        mini.board.lock().unwrap().devices = on.clone();
        mini.peers.configure(&on);
        assert_eq!(book.peers.ask(&short, "terminal-input", typed, Duration::from_secs(5)).unwrap(), json!(true));
        let (method, asked) = mini.asked.lock().unwrap().last().cloned().unwrap();
        assert_eq!((method.as_str(), &asked["params"]["inputs"][0]["kind"], &asked["watching"]), ("terminal-input", &json!("mouse"), &json!(false)));

        // A Mac from before says nothing of it: what it passes on may be an agent's there.
        let secret = "00112233445566778899".to_string();
        mini.peers.0.lock().codes.push((secret.clone(), now_ms() + LINK_CODE_FOR_MS));
        let code = Ticket { key: mini.peers.0.me.get().unwrap().key, secret }.encode();
        let older = codealong_peer::client::Client::new(mini.dir.with_extension("older"), SecretKey::generate(), "Studio".into(), "0.1.0".into(), peerproto::MAC, Box::new(|| {}));
        assert_eq!(older.link_wire(&code, reconnect(&mini)).unwrap(), "Mini");
        let d = older.devices().remove(0);
        until("the Mini's hello", || older.knows_terminals(&d.short));
        let before = mini.asked.lock().unwrap().len();
        let refused = older.terminal_open(&d.short, "claude:claude:s2", None).unwrap_err();
        assert!(refused.contains("Update Codealong on Studio to use Mini's terminals from there."), "{refused}");
        assert_eq!(mini.asked.lock().unwrap().len(), before, "the Mini never ran it");
        // Watching it still reads, as it did.
        older.terminal_watch(&d.short, "claude:claude:s2", "t-1", true).unwrap();
    }

    /// Another of your Macs' windows can run commands (`SESSION_RUN`) and allow `Run in your
    /// terminal` prompts (`SESSION_ANSWER` on a `run-*` id) here once it advertises `proto::MAC_RUN`
    /// and remote control is on. An older Mac without `MAC_RUN` is told to update (while denying a
    /// terminal prompt or allowing a normal tool call still works), and a phone is unaffected.
    #[test]
    fn another_macs_windows_run_commands_and_allow_terminal_prompts() {
        let mini = device("Mini", vec![lane("/Users/sam/app", vec![session("claude:claude:s2", Status::Needs)])]);
        let book = device("Book", vec![]);
        join(&book, &mini);
        link(&book, &mini);
        let short = short_of(&key_of(&mini)).to_string();
        until("the Mini's hello", || book.peers.knows(&short, peerproto::MAC_RUN) == Some(true));
        assert!(book.peers.view().devices[0].runs, "the windows enable Run and ! for its sessions");

        let run_req = json!({ "key": "claude:claude:s2", "text": "! make", "folder": "/Users/sam/app" });
        let allow_run = json!({ "key": "claude:claude:s2", "id": "run-42", "answer": "allow" });
        let deny_run = json!({ "key": "claude:claude:s2", "id": "run-42", "answer": "deny" });
        let allow_tool = json!({ "key": "claude:claude:s2", "id": "tool-1", "answer": "allow" });
        // Both need remote control on at the Mini.
        assert!(book.peers.ask(&short, codealong_peer::api::SESSION_RUN, run_req.clone(), Duration::from_secs(5)).unwrap_err().contains("Remote control is off on Mini"));
        assert!(book.peers.ask(&short, codealong_peer::api::SESSION_ANSWER, allow_run.clone(), Duration::from_secs(5)).unwrap_err().contains("Remote control is off on Mini"));

        let on = DevicesCfg { remote_control: true, ..mini.peers.0.lock().cfg.clone() };
        mini.board.lock().unwrap().devices = on.clone();
        mini.peers.configure(&on);
        assert_eq!(book.peers.ask(&short, codealong_peer::api::SESSION_RUN, run_req.clone(), Duration::from_secs(5)).unwrap(), json!(true));
        assert_eq!(book.peers.ask(&short, codealong_peer::api::SESSION_ANSWER, allow_run.clone(), Duration::from_secs(5)).unwrap(), json!(true));

        // An older Mac (without `MAC_RUN`) is refused for both, while denying a terminal prompt
        // and allowing a regular tool call still go through.
        let secret = "11223344556677889900".to_string();
        mini.peers.0.lock().codes.push((secret.clone(), now_ms() + LINK_CODE_FOR_MS));
        let code = Ticket { key: mini.peers.0.me.get().unwrap().key, secret }.encode();
        let older = codealong_peer::client::Client::new(mini.dir.with_extension("older-run"), SecretKey::generate(), "Studio".into(), "0.1.0".into(), peerproto::MAC, Box::new(|| {}));
        assert_eq!(older.link_wire(&code, reconnect(&mini)).unwrap(), "Mini");
        let d = older.devices().remove(0);
        until("the Mini's hello", || older.knows_terminals(&d.short));
        let before = mini.asked.lock().unwrap().len();
        let err = older.ask(&d.short, codealong_peer::api::SESSION_RUN, run_req.clone(), Duration::from_secs(5)).unwrap_err();
        assert!(err.contains("Update Codealong on Studio to run commands on Mini from there."), "{err}");
        let err = older.ask(&d.short, codealong_peer::api::SESSION_ANSWER, allow_run.clone(), Duration::from_secs(5)).unwrap_err();
        assert!(err.contains("Update Codealong on Studio to allow commands in Mini's terminal from there."), "{err}");
        assert_eq!(mini.asked.lock().unwrap().len(), before, "the Mini never ran either");
        assert_eq!(older.ask(&d.short, codealong_peer::api::SESSION_ANSWER, deny_run, Duration::from_secs(5)).unwrap(), json!(true));
        assert_eq!(older.ask(&d.short, codealong_peer::api::SESSION_ANSWER, allow_tool, Duration::from_secs(5)).unwrap(), json!(true));

        // A linked phone (which does not advertise `MAC_RUN`) can still do both.
        let secret = "22334455667788990011".to_string();
        mini.peers.0.lock().codes.push((secret.clone(), now_ms() + LINK_CODE_FOR_MS));
        let code = Ticket { key: mini.peers.0.me.get().unwrap().key, secret }.encode();
        let phone = codealong_peer::client::Client::new(mini.dir.with_extension("phone-run"), SecretKey::generate(), "iPhone".into(), "0.1.0".into(), peerproto::PHONE, Box::new(|| {}));
        assert_eq!(phone.link_wire(&code, reconnect(&mini)).unwrap(), "Mini");
        let pd = phone.devices().remove(0);
        until("the Mini's hello", || phone.knows_terminals(&pd.short));
        assert_eq!(phone.ask(&pd.short, codealong_peer::api::SESSION_RUN, run_req, Duration::from_secs(5)).unwrap(), json!(true));
        assert_eq!(phone.ask(&pd.short, codealong_peer::api::SESSION_ANSWER, allow_run, Duration::from_secs(5)).unwrap(), json!(true));
    }

    /// Another Mac's windows can toggle Accept all (`SESSION_ACCEPT_ALL`) here only once it
    /// advertises `proto::MAC_ACCEPT_ALL` and remote control is on. An older Mac without that word
    /// is refused before the handler runs (since its command would forward an agent's unknown
    /// request), while a phone is unaffected.
    #[test]
    fn another_macs_windows_toggle_accept_all_only_with_capability() {
        let mini = device("Mini", vec![lane("/Users/sam/app", vec![session("antigravity:antigravity:s2", Status::Needs)])]);
        let book = device("Book", vec![]);
        join(&book, &mini);
        link(&book, &mini);
        let short = short_of(&key_of(&mini)).to_string();
        until("the Mini's hello", || book.peers.knows(&short, peerproto::MAC_ACCEPT_ALL) == Some(true));

        let req = json!({ "key": "antigravity:antigravity:s2", "on": true });
        assert!(book.peers.ask(&short, codealong_peer::api::SESSION_ACCEPT_ALL, req.clone(), Duration::from_secs(5)).unwrap_err().contains("Remote control is off on Mini"));

        let on = DevicesCfg { remote_control: true, ..mini.peers.0.lock().cfg.clone() };
        mini.board.lock().unwrap().devices = on.clone();
        mini.peers.configure(&on);
        assert_eq!(book.peers.ask(&short, codealong_peer::api::SESSION_ACCEPT_ALL, req.clone(), Duration::from_secs(5)).unwrap(), json!(true));

        // An older Mac (without `MAC_ACCEPT_ALL`) is refused before `mini.asked` runs.
        let secret = "33445566778899001122".to_string();
        mini.peers.0.lock().codes.push((secret.clone(), now_ms() + LINK_CODE_FOR_MS));
        let code = Ticket { key: mini.peers.0.me.get().unwrap().key, secret }.encode();
        let older = codealong_peer::client::Client::new(mini.dir.with_extension("older-accept-all"), SecretKey::generate(), "Studio".into(), "0.1.0".into(), peerproto::MAC, Box::new(|| {}));
        assert_eq!(older.link_wire(&code, reconnect(&mini)).unwrap(), "Mini");
        let d = older.devices().remove(0);
        until("the Mini's hello", || older.knows_terminals(&d.short));
        let before = mini.asked.lock().unwrap().len();
        let err = older.ask(&d.short, codealong_peer::api::SESSION_ACCEPT_ALL, req.clone(), Duration::from_secs(5)).unwrap_err();
        assert!(err.contains("Update Codealong on Studio to toggle Accept all on Mini from there."), "{err}");
        assert_eq!(mini.asked.lock().unwrap().len(), before, "the Mini never ran it");

        // A linked phone (which does not advertise `MAC_ACCEPT_ALL`) still succeeds.
        let secret = "44556677889900112233".to_string();
        mini.peers.0.lock().codes.push((secret.clone(), now_ms() + LINK_CODE_FOR_MS));
        let code = Ticket { key: mini.peers.0.me.get().unwrap().key, secret }.encode();
        let phone = codealong_peer::client::Client::new(mini.dir.with_extension("phone-accept-all"), SecretKey::generate(), "iPhone".into(), "0.1.0".into(), peerproto::PHONE, Box::new(|| {}));
        assert_eq!(phone.link_wire(&code, reconnect(&mini)).unwrap(), "Mini");
        let pd = phone.devices().remove(0);
        until("the Mini's hello", || phone.knows_terminals(&pd.short));
        assert_eq!(phone.ask(&pd.short, codealong_peer::api::SESSION_ACCEPT_ALL, req, Duration::from_secs(5)).unwrap(), json!(true));
    }

    /// Another Mac's windows can archive sessions from a bot's ask (`BOT_DESKTOP` `archive_ask`)
    /// only when both Macs advertise `proto::BOT_ARCHIVE` and remote control is on. An older Mac
    /// without that word is refused on both sides (before sending on the sender, and before running
    /// the handler on the receiver).
    #[test]
    fn another_macs_windows_archive_a_bots_ask_only_with_capability() {
        let mini = device("Mini", vec![lane("/Users/sam/app", vec![session("claude:claude:s2", Status::Idle)])]);
        let book = device("Book", vec![]);
        join(&book, &mini);
        link(&book, &mini);
        let short = short_of(&key_of(&mini)).to_string();
        until("the Mini's hello", || book.peers.knows(&short, peerproto::BOT_ARCHIVE) == Some(true));

        let req = json!({ "archive_ask": { "bot_id": "b-watch", "ask": "ask-a", "keys": ["claude:claude:s2"] } });
        let engine = crate::engine::Handle::for_tests();
        assert!(crate::actions::run_on(&engine, &book.peers, codealong_peer::api::BOT_DESKTOP, Some(&short), req.clone()).unwrap_err().contains("Remote control is off on Mini"));

        let on = DevicesCfg { remote_control: true, ..mini.peers.0.lock().cfg.clone() };
        mini.board.lock().unwrap().devices = on.clone();
        mini.peers.configure(&on);
        assert_eq!(crate::actions::run_on(&engine, &book.peers, codealong_peer::api::BOT_DESKTOP, Some(&short), req.clone()).unwrap(), json!(true));

        // An older receiver (without `BOT_ARCHIVE`) is refused before sending.
        book.peers.0.lock().conns.get_mut(&key_of(&mini)).unwrap().knows.retain(|w| w != peerproto::BOT_ARCHIVE);
        let before = mini.asked.lock().unwrap().len();
        let err = crate::actions::run_on(&engine, &book.peers, codealong_peer::api::BOT_DESKTOP, Some(&short), req.clone()).unwrap_err();
        assert!(err.contains("Update Codealong on Mini to archive sessions from a bot's ask there."), "{err}");
        assert_eq!(mini.asked.lock().unwrap().len(), before, "the Mini never ran it");

        // An older sender (without `BOT_ARCHIVE`) is refused by `peers/answer.rs` before `mini.asked` runs.
        let secret = "55667788990011223344".to_string();
        mini.peers.0.lock().codes.push((secret.clone(), now_ms() + LINK_CODE_FOR_MS));
        let code = Ticket { key: mini.peers.0.me.get().unwrap().key, secret }.encode();
        let older = codealong_peer::client::Client::new(mini.dir.with_extension("older-bot-archive"), SecretKey::generate(), "Studio".into(), "0.1.0".into(), peerproto::MAC, Box::new(|| {}));
        assert_eq!(older.link_wire(&code, reconnect(&mini)).unwrap(), "Mini");
        let d = older.devices().remove(0);
        until("the Mini's hello", || older.knows_terminals(&d.short));
        let before = mini.asked.lock().unwrap().len();
        let err = older.ask(&d.short, codealong_peer::api::BOT_DESKTOP, req, Duration::from_secs(5)).unwrap_err();
        assert!(err.contains("Update Codealong on Studio to archive sessions from Mini's bots from there."), "{err}");
        assert_eq!(mini.asked.lock().unwrap().len(), before, "the Mini never ran it");
    }

    /// Another Mac's windows call this one's sessions as a phone does, each Mac saying it knows how
    /// (`proto::MAC_CALLS`); the one whose windows ask says nobody else there does.
    #[test]
    fn another_macs_windows_call_a_session_here() {
        use crate::actions::ask_device;
        use codealong_peer::api;
        let mini = device("Mini", vec![lane("/Users/sam/app", vec![session("claude:claude:s2", Status::Needs)])]);
        let book = device("Book", vec![]);
        join(&book, &mini);
        link(&book, &mini);
        let (short, here) = (short_of(&key_of(&mini)).to_string(), key_of(&book));
        until("the Mini's hello", || book.peers.knows(&short, peerproto::MAC_CALLS) == Some(true));
        let start = json!({ "key": "claude:claude:s2", "offer": "v=0" });
        // What's said on a call is told the session, so starting one needs remote control there.
        assert!(ask_device(&book.peers, api::CALL_START, &short, start.clone()).unwrap_err().contains("Remote control is off on Mini"));
        let on = DevicesCfg { remote_control: true, ..mini.peers.0.lock().cfg.clone() };
        mini.board.lock().unwrap().devices = on.clone();
        mini.peers.configure(&on);
        let last = || mini.asked.lock().unwrap().last().cloned().unwrap();
        for (method, params) in [(api::CALL_PLAN, json!({ "key": "claude:claude:s2" })), (api::CALL_START, start), (api::CALL_NOW, json!({ "call": "c1", "seen": 0 })), (api::CALL_END, json!({ "call": "c1" }))] {
            let answer = ask_device(&book.peers, method, &short, params.clone()).unwrap();
            assert_eq!((last().0.as_str(), &last().1["watching"]), (method, &json!(true)), "yours, as from a phone");
            if method != api::CALL_END {
                assert_eq!(answer, json!({ "id": peerfeed::remote_key(&short, "c1"), "with": peerfeed::remote_key(&short, "bot:b-1") }), "{method}");
            }
            // By a Mac that doesn't say only its windows ask, it's as an agent's.
            let knows = |on: bool| {
                let mut st = mini.peers.0.lock();
                let knows = &mut st.conns.get_mut(&here).unwrap().knows;
                knows.retain(|k| k != peerproto::MAC_CALLS);
                knows.extend(on.then(|| peerproto::MAC_CALLS.to_string()));
            };
            knows(false);
            ask_device(&book.peers, method, &short, params).unwrap();
            assert_eq!((last().0.as_str(), &last().1["watching"]), (method, &json!(false)));
            knows(true);
        }
        // One from before isn't asked.
        book.peers.0.lock().conns.get_mut(&key_of(&mini)).unwrap().knows.retain(|k| k != peerproto::MAC_CALLS);
        let before = mini.asked.lock().unwrap().len();
        assert_eq!(ask_device(&book.peers, api::CALL_PLAN, &short, json!({ "key": "claude:claude:s2" })).unwrap_err(), "Update Codealong on Mini to talk with its sessions from here.");
        assert_eq!(mini.asked.lock().unwrap().len(), before);
    }

    #[test]
    fn a_mac_watching_a_terminal_is_sent_it_only_while_it_may_read_the_session() {
        let mut s = session("claude:personal:s3", Status::Needs);
        s.account = "personal".into();
        let mac = device("Mini", vec![lane("/Users/sam/app", vec![s])]);
        let mut cfg = crate::config::Config::default();
        cfg.boundaries.push(crate::config::BoundaryCfg { name: "Work".into(), accounts: vec!["work".into()], ..Default::default() });
        *mac.peers.0.test_config.lock().unwrap() = Some(Ok(Arc::new(cfg)));
        let secret = "00112233445566778899".to_string();
        mac.peers.0.lock().codes.push((secret.clone(), now_ms() + LINK_CODE_FOR_MS));
        let code = Ticket { key: mac.peers.0.me.get().unwrap().key, secret }.encode();
        let other = codealong_peer::client::Client::new(mac.dir.with_extension("other"), SecretKey::generate(), "Studio".into(), "0.1.0".into(), peerproto::MAC, Box::new(|| {}));
        assert_eq!(other.link_wire(&code, reconnect(&mac)).unwrap(), "Mini");
        let d = other.devices().remove(0);
        until("the Mac's hello", || other.knows_terminals(&d.short));
        other.terminal_watch(&d.short, "claude:personal:s3", "t-1", true).unwrap();
        mac.peers.terminal(&term_frame(1, true, &[(0, "$ make")]));
        until("the whole frame", || other.terminal_screen(&d.short, "t-1").is_some_and(|s| s.whole));

        // Its session goes into a boundary group: what its terminal shows stops going to the Mac,
        // and watching it again is refused.
        mac.board.lock().unwrap().lanes[0].sessions[0].account = "work".into();
        mac.peers.terminal(&term_frame(2, false, &[(1, "the work secret")]));
        // Several of its sends' worth of time (peers/terms.rs `SEND_EVERY`).
        std::thread::sleep(Duration::from_millis(600));
        assert_eq!(other.terminal_screen(&d.short, "t-1").unwrap().text(), ["$ make", "", ""]);
        assert!(other.terminal_watch(&d.short, "claude:personal:s3", "t-1", true).unwrap_err().contains("Work"));
    }

    #[test]
    fn a_phone_keeps_a_macs_bots_and_writes_to_them_with_remote_control_on() {
        let mac = device("Mini", vec![lane("/Users/sam/app", vec![session("claude:claude:s2", Status::Idle)])]);
        let ask = crate::bots::voice::OpenAsk { at: 7, question: "Merge it?".into(), choices: vec!["Yes".into(), "Not yet".into()], session: "claude:claude:s2".into(), ..Default::default() };
        mac.board.lock().unwrap().bots = vec![crate::bots::Item {
            bot: crate::bots::Bot { id: "b-1".into(), slug: "security".into(), name: "Security".into(), ..crate::bots::Bot::default() },
            session: Some("claude:claude:s2".into()),
            asks: vec![ask.clone()],
            said: Some(2),
            ..crate::bots::Item::default()
        }];
        let secret = "00112233445566778899".to_string();
        mac.peers.0.lock().codes.push((secret.clone(), now_ms() + LINK_CODE_FOR_MS));
        let code = Ticket { key: mac.peers.0.me.get().unwrap().key, secret }.encode();
        let dir = mac.dir.with_extension("phone");
        let phone = codealong_peer::client::Client::new(dir.clone(), SecretKey::generate(), "iPhone".into(), "0.1.0".into(), peerproto::PHONE, Box::new(|| {}));
        assert_eq!(phone.link_wire(&code, reconnect(&mac)).unwrap(), "Mini");
        let d = phone.devices().remove(0);
        until("the Mac's bots", || phone.with_feeds(|f| f.first().is_some_and(|(_, r)| r.bots.len() == 1)));
        let card = phone.with_feeds(|f| f[0].1.bots[0].clone());
        assert_eq!((card.id.as_str(), card.name.as_str(), card.session.as_deref(), card.ask.as_ref(), card.said), ("b-1", "Security", Some("claude:claude:s2"), Some(&ask), Some(2)));

        let page = phone.bot_conversation(&d.short, "b-1", None, 0).unwrap();
        assert_eq!((page.entries[0].kind, page.entries[0].text.as_str()), (codealong_peer::bots::BotEntryKind::Post, "PR #7 waits on you."));
        assert!(phone.bot_send(&d.short, "b-1", "Merge it").unwrap_err().contains("Remote control is off on Mini"));
        assert!(phone.bot_answer(&d.short, "b-1", 7, "Yes").unwrap_err().contains("Remote control is off on Mini"));
        assert!(phone.bot_pause(&d.short, "b-1", true).unwrap_err().contains("Remote control is off on Mini"));
        assert!(phone.bot_fresh(&d.short, "b-1").unwrap_err().contains("Remote control is off on Mini"));
        assert!(phone.bot_dismiss(&d.short, "b-1", Some("ask-1"), 7, "").unwrap_err().contains("Remote control is off on Mini"));
        let on = DevicesCfg { remote_control: true, ..mac.peers.0.lock().cfg.clone() };
        mac.board.lock().unwrap().devices = on.clone();
        mac.peers.configure(&on);
        let sent = phone.bot_send(&d.short, "b-1", "Merge it").unwrap();
        assert_eq!((sent.message.as_str(), sent.entry.text.as_str()), ("Sent to Security.", "Merge it"));
        let (method, asked) = mac.asked.lock().unwrap().last().cloned().unwrap();
        assert_eq!((method.as_str(), &asked["params"], &asked["watching"]), ("bot-send", &json!({ "bot": "b-1", "text": "Merge it" }), &json!(true)), "asked as your phone");
        assert_eq!(phone.bot_answer(&d.short, "b-1", 7, "Yes").unwrap().entry.text, "Yes");
        assert_eq!(mac.asked.lock().unwrap().last().unwrap().1["params"], json!({ "bot": "b-1", "at": 7, "text": "Yes" }));
        // Paused and resumed, and started afresh, as your phone.
        assert_eq!(phone.bot_pause(&d.short, "b-1", true).unwrap().message, "Security's schedules are paused.");
        let (method, asked) = mac.asked.lock().unwrap().last().cloned().unwrap();
        assert_eq!((method.as_str(), &asked["params"], &asked["watching"]), ("bot-pause", &json!({ "bot": "b-1", "paused": true }), &json!(true)));
        assert_eq!(phone.bot_pause(&d.short, "b-1", false).unwrap().message, "Security's schedules wake it again.");
        assert_eq!(mac.asked.lock().unwrap().last().unwrap().1["params"], json!({ "bot": "b-1", "paused": false }));
        assert_eq!(phone.bot_fresh(&d.short, "b-1").unwrap().message, "A new session takes over for Security.");
        let (method, asked) = mac.asked.lock().unwrap().last().cloned().unwrap();
        assert_eq!((method.as_str(), &asked["params"]), ("bot-fresh", &json!({ "bot": "b-1" })));
        // An ask dismissed, by its id with a reason, or by when it was asked for one from before
        // asks had ids; one that's closed already is refused in the Mac's words.
        assert_eq!(phone.bot_dismiss(&d.short, "b-1", Some("ask-1"), 7, "Done by hand").unwrap().message, "Dismissed Security's ask.");
        let (method, asked) = mac.asked.lock().unwrap().last().cloned().unwrap();
        assert_eq!((method.as_str(), &asked["params"], &asked["watching"]), ("bot-dismiss", &json!({ "bot": "b-1", "ask_id": "ask-1", "at": 7, "reason": "Done by hand" }), &json!(true)));
        assert!(phone.bot_dismiss(&d.short, "b-1", None, 7, "").is_ok());
        assert_eq!(mac.asked.lock().unwrap().last().unwrap().1["params"], json!({ "bot": "b-1", "at": 7 }));
        assert!(phone.bot_dismiss(&d.short, "b-1", Some("ask-gone"), 7, "").unwrap_err().contains("isn't open any more"));
        phone.stop();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_watching_device_follows_the_side_conversations_it_asks_about() {
        use codealong_peer::api::SideTurn;
        let mac = device("Mini", vec![lane("/Users/sam/app", vec![session("claude:claude:s2", Status::Needs)])]);
        let secret = "00112233445566778899".to_string();
        mac.peers.0.lock().codes.push((secret.clone(), now_ms() + LINK_CODE_FOR_MS));
        let code = Ticket { key: mac.peers.0.me.get().unwrap().key, secret }.encode();
        let dir = mac.dir.with_extension("phone");
        let phone = codealong_peer::client::Client::new(dir.clone(), SecretKey::generate(), "iPhone".into(), "0.1.0".into(), peerproto::PHONE, Box::new(|| {}));
        assert_eq!(phone.link_wire(&code, reconnect(&mac)).unwrap(), "Mini");
        let d = phone.devices().remove(0);
        let side = |answer: &str| Side { id: "7-1".into(), key: "claude:claude:s2".into(), turns: vec![SideTurn { question: "Why?".into(), answer: answer.into(), ..Default::default() }], running: true, ..Default::default() };

        // Nothing goes to it before it asks about them; read, it has none open.
        mac.peers.side(&side("Not yet"));
        assert_eq!(phone.side_get(&d.short, "claude:claude:s2").unwrap(), None);
        assert_eq!(phone.side(&d.short, "claude:claude:s2"), None);
        // From then on each change goes, as the Mac's windows are told.
        mac.peers.side(&side("Because"));
        until("the answer as it's written", || phone.side(&d.short, "claude:claude:s2").is_some_and(|s| s.turns[0].answer == "Because"));
        // Closed while its copy answers, it's read by its id until it has answered.
        mac.peers.side(&Side { key: "claude:claude:s2".into(), ..Side::default() });
        mac.peers.side(&Side { closed: true, ..side("Because it") });
        until("the close", || phone.side_closing(&d.short, "7-1").is_some_and(|s| s.running));
        assert_eq!(phone.side(&d.short, "claude:claude:s2"), None);
        // It answered while the two were apart, so nothing told of it: what's kept says so.
        assert_eq!(phone.side_past(&d.short, "claude:claude:s2").unwrap()[0].turns[0].answer, "Because it is.");
        assert_eq!(phone.side_closing(&d.short, "7-1"), None);
        // Asking acts as the session may, so it needs remote control there.
        assert!(phone.side_ask(&d.short, "claude:claude:s2", "And then?", None).unwrap_err().contains("Remote control is off on Mini"));
        let on = DevicesCfg { remote_control: true, ..mac.peers.0.lock().cfg.clone() };
        mac.board.lock().unwrap().devices = on.clone();
        mac.peers.configure(&on);
        let asked = phone.side_ask(&d.short, "claude:claude:s2", "And then?", None).unwrap();
        assert_eq!(phone.side(&d.short, "claude:claude:s2"), Some(asked));
        // Closed, it's gone at once, and what said it was open, come late, is dropped.
        phone.side_close(&d.short, "claude:claude:s2").unwrap();
        assert_eq!(phone.side(&d.short, "claude:claude:s2"), None);
        mac.peers.side(&Side { id: "9-1".into(), ..side("Late") });
        mac.peers.side(&Side { id: "11-1".into(), closed: true, ..side("After it") });
        until("what came after", || phone.side_closing(&d.short, "11-1").is_some());
        assert_eq!(phone.side(&d.short, "claude:claude:s2"), None);
        // Deleted while it answers, it's gone, and what it says as it stops is dropped.
        mac.peers.side(&Side { id: "8-1".into(), closed: true, ..side("Because it") });
        until("the close", || phone.side_closing(&d.short, "8-1").is_some());
        phone.side_forget(&d.short, "claude:claude:s2", "8-1").unwrap();
        assert_eq!(phone.side_closing(&d.short, "8-1"), None);
        mac.peers.side(&Side { id: "8-1".into(), closed: true, running: false, ..side("Because it is.") });
        mac.peers.side(&Side { id: "10-1".into(), ..side("Then this.") });
        until("what came after", || phone.side(&d.short, "claude:claude:s2").is_some_and(|s| s.turns[0].answer == "Then this."));
        assert_eq!(phone.side_closing(&d.short, "8-1"), None);
        phone.unlink(&d.key).unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_late_disconnect_requests_the_missed_offer_and_rejects_an_altered_board() {
        use codealong_peer::replication::{Checkpoint, Exchange, board_hash};
        let a = device("Source", vec![]);
        let b = device("Carrier", vec![]);
        let c = device("Reader", vec![]);
        let (source, carrier, reader) = (key_of(&a), key_of(&b), key_of(&c));
        // The carrier and reader are connected before the source disconnects.
        for peer in [&a, &b] { join(peer, &c); link(peer, &c); }
        until("reader has a direct feed", || c.peers.0.lock().replicas.contains_key(&source));
        until("carrier linked back", || c.peers.view().devices.iter().any(|d| d.key == carrier && d.linked_back));
        let serial = c.peers.0.lock().conns[&carrier].serial;
        let at = now_ms();
        replication::receive(&c.peers.0, &carrier, serial, Exchange::Offer { author: source.clone(), at });
        {
            let st = c.peers.0.lock();
            assert_eq!(st.replicas[&source].offered.get(&carrier), Some(&at));
            assert!(st.replicas[&source].indirect.is_none());
            st.conns[&source].close.close("sleep");
        }
        until("fetch after disconnect", || {
            let st = c.peers.0.lock();
            !st.conns.contains_key(&source) && st.replicas[&source].offered.is_empty()
        });
        let proof = Checkpoint::sign(&a.peers.0.me.get().unwrap().secret, vec![carrier.clone(), reader], at, board_hash(&[], &[], &[]));
        let send = |lanes| replication::receive(&c.peers.0, &carrier, serial, Exchange::Board {
            proof: proof.clone(), lanes, usage: vec![], prs: vec![],
        });
        send(vec![lane("/forged", vec![])]);
        assert!(c.peers.0.lock().replicas[&source].indirect.is_none());
        send(vec![]);
        assert_eq!(c.peers.0.lock().replicas[&source].indirect.as_ref().unwrap().generated_at, at);
    }

    #[test]
    fn team_offers_cannot_infer_unlinks_from_an_unreadable_list() {
        let broken = device_where("Desk", vec![], |dir| std::fs::write(linked_path(dir), "{").unwrap());
        assert!(broken.peers.desktops().is_none());
        assert_eq!(device("Fresh", vec![]).peers.desktops(), Some(vec![]));
    }

    #[test]
    fn team_offers_require_a_current_mutual_desktop_link_and_capability() {
        let a = device("Laptop", vec![]);
        let b = device("Desk", vec![]);
        let key = key_of(&b);
        join(&a, &b);
        assert!(!replication::team_desktop(&a.peers.0.lock(), &key, None));
        link(&a, &b);
        let mut st = a.peers.0.lock();
        let serial = st.conns[&key].serial;
        assert!(replication::team_desktop(&st, &key, Some(serial)));
        assert!(!replication::team_desktop(&st, &key, Some(serial + 1)));
        st.linked[0].kind = Some(peerproto::PHONE.into());
        assert!(!replication::team_desktop(&st, &key, None));
        st.linked[0].kind = Some(peerproto::MAC.into());
        st.conns.get_mut(&key).unwrap().linked_there = false;
        assert!(!replication::team_desktop(&st, &key, None));
        st.conns.get_mut(&key).unwrap().linked_there = true;
        st.conns.get_mut(&key).unwrap().knows.retain(|k| k != peerproto::TEAM_LINK);
        assert!(!replication::team_desktop(&st, &key, None));
    }

    #[test]
    fn personal_todos_require_two_opted_in_computers_and_both_can_edit() {
        use crate::todos::{TodoStore, Todo};
        let a = device("Book", vec![]);
        let b = device("Desk", vec![]);
        let enable = |dev: &Device, on: bool| {
            let mut cfg = dev.peers.0.lock().cfg.clone();
            cfg.sync_todos = on;
            dev.peers.configure(&cfg);
        };
        let write = |dev: &Device, title: &str| {
            let path = dev.dir.join("todos.json");
            let _lock = crate::store::lock(&path).unwrap();
            let mut s: TodoStore = crate::store::read(&path, "list").unwrap().unwrap_or_default();
            if s.todos.is_empty() { s.todos.push(Todo { id: "test".into(), ..Default::default() }); }
            s.todos[0].title = title.into();
            crate::store::write(&path, serde_json::to_string(&s).unwrap()).unwrap();
        };
        let read = |dev: &Device| crate::store::read::<TodoStore>(&dev.dir.join("todos.json"), "list").unwrap()
            .and_then(|s| s.todos.first().map(|t| t.title.clone()));
        write(&a, "Plan");
        enable(&a, true);
        join(&a, &b);
        link(&a, &b);
        until("linked without a subscription", || b.peers.0.lock().personal.readers.contains_key(&key_of(&a)));
        assert_eq!(read(&b), None);
        enable(&b, true);
        until("private todo", || read(&b).as_deref() == Some("Plan"));
        write(&b, "Revised");
        until("edit from second computer", || read(&a).as_deref() == Some("Revised"));
        enable(&b, false);
        until("stopped", || !a.peers.0.lock().personal.readers.contains_key(&key_of(&b)));
        assert_eq!(read(&b).as_deref(), Some("Revised"));
    }

    #[test]
    fn dashboard_replication_needs_both_desktops_and_follows_edits_and_removals() {
        use crate::dashboards::{Op, apply_in};
        let a = device("Book", vec![]);
        let b = device("Desk", vec![]);
        let folder = a.dir.join("dashboards");
        let made = apply_in(&folder, Op::Create { name: "Incidents".into(), project: "Example".into(), keeper: None, pinned: false }, 1).unwrap();
        let enable = |dev: &Device, on: bool| {
            let mut cfg = dev.peers.0.lock().cfg.clone();
            cfg.sync_dashboards = on;
            dev.peers.configure(&cfg);
        };
        enable(&a, true);
        join(&a, &b);
        link(&a, &b);
        assert!(b.peers.remote_dashboard_list("Example", 1).is_empty());
        enable(&b, true);
        let here = || b.peers.remote_dashboard_list("Example", 2);
        until("published dashboard", || here().len() == 1);
        let copy = here().remove(0);
        assert_eq!(copy.name, "Incidents · Book");
        assert!(copy.id.starts_with('@') && crate::dashboards::check::id(&copy.id).is_err());
        assert!(b.peers.remote_dashboard_list("Elsewhere", 2).is_empty());
        apply_in(&folder, Op::Rename { id: made.id.clone(), name: "Availability".into() }, 2).unwrap();
        until("name follows", || here().first().is_some_and(|d| d.name.starts_with("Availability")));
        let body = serde_json::from_value(json!({
            "title":"Update", "content":{"kind":"note","text":"Resolved"}, "staleAfter":"1h"
        })).unwrap();
        apply_in(&folder, Op::Put { id: made.id.clone(), section: "status".into(), body, by: crate::dashboards::Writer::You }, 3).unwrap();
        let listed = |at| b.peers.remote_dashboard_list("Example", at).remove(0);
        until("section edit reaches the reader", || listed(3).sections == 1);
        let whole = b.peers.remote_dashboard(&copy.id).unwrap();
        assert_eq!(whole.name, listed(3).name);
        assert_eq!(whole.sections[0].body.title, "Update");
        assert_eq!(listed(3).stale, 0);
        assert_eq!(listed(3_600_004).stale, 1);
        enable(&b, false);
        assert!(here().is_empty());
        enable(&b, true);
        until("resubscribed", || here().len() == 1);
        apply_in(&folder, Op::Delete { id: made.id }, 4).unwrap();
        until("empty inventory removes old dashboard", || here().is_empty());
    }

    #[test]
    fn an_opted_in_desktop_brings_a_dashboard_to_a_reader_that_missed_its_publisher() {
        use crate::dashboards::{Op, apply_in};
        let book = device("Book", vec![]);
        let desk = device("Desk", vec![]);
        let mini = device("Mini", vec![]);
        for d in [&book, &desk, &mini] {
            let mut cfg = d.peers.0.lock().cfg.clone();
            cfg.sync_dashboards = true;
            d.peers.configure(&cfg);
        }
        for (a, b) in [(&book, &desk), (&desk, &mini), (&book, &mini)] {
            join(a, b);
            link(a, b);
        }
        for d in [&book, &mini] {
            desk.peers.0.lock().conns[&key_of(d)].close.close("sleep");
            until("desk away", || !desk.peers.0.lock().conns.contains_key(&key_of(d)) && !d.peers.0.lock().conns.contains_key(&key_of(&desk)));
        }
        apply_in(&book.dir.join("dashboards"), Op::Create { name: "Progress".into(), project: "Web".into(), keeper: None, pinned: false }, 1).unwrap();
        let copies = |d: &Device| d.peers.remote_dashboard_list("Web", 1);
        until("copy on intermediary", || copies(&mini).len() == 1);
        book.peers.0.lock().conns[&key_of(&mini)].close.close("sleep");
        until("publisher offline", || mini.peers.0.lock().conns.is_empty());
        assert!(copies(&desk).is_empty());
        join(&desk, &mini);
        until("forwarded dashboard", || copies(&desk).len() == 1);
        assert_eq!(copies(&desk)[0].id, copies(&mini)[0].id);
        assert_eq!(copies(&desk)[0].name, "Progress · Book");
        desk.peers.unlink(&key_of(&book)).unwrap();
        assert!(copies(&desk).is_empty());
    }

    #[test]
    fn desktop_replication_catches_up_from_a_third_mac_without_live_access() {
        catch_up_from_third_mac(false);
    }

    #[test]
    fn desktop_replication_preserves_an_earlier_direct_checkpoint() {
        catch_up_from_third_mac(true);
    }

    fn catch_up_from_third_mac(sealed: bool) {
        let book = device("Book", vec![lane("/app", vec![session("claude:claude:s", Status::Working)])]);
        let mini = device("Mini", vec![]);
        let desk = device("Desk", vec![]);
        let source = key_of(&book);
        let to = key_of(&desk);
        let bridge = key_of(&mini);
        for (a, b) in [(&book, &desk), (&mini, &desk)] {
            join(a, b);
            link(a, b);
        }
        until("direct board", || !desk.peers.view().lanes.is_empty());
        let sleep = |a: &Device, b: &Device| {
            a.peers.0.lock().conns[&key_of(b)].close.close("sleep");
            until("both ends closed", || !a.peers.0.lock().conns.contains_key(&key_of(b)) && !b.peers.0.lock().conns.contains_key(&key_of(a)));
        };
        // Adding the second reader makes Book sign its feed for both readers.
        // Control which side of Desk's disconnect gets the first checkpoint.
        if sealed {
            join(&book, &mini);
            link(&book, &mini);
            until("direct checkpoint", || desk.peers.0.lock().replicas[&source].proof.is_some());
        }
        sleep(&desk, &book);
        sleep(&desk, &mini);
        let before = desk.peers.0.lock().replicas[&source].clone();
        assert_eq!(before.proof.is_some(), sealed);
        if !sealed {
            join(&book, &mini);
            link(&book, &mini);
        }
        let revision = before.replica.generated_at + 1;
        {
            let mut b = book.board.lock().unwrap();
            b.generated_at = revision;
            b.lanes[0].sessions[0].status = Status::Unread;
            book.peers.publish(&b);
        }
        until("a checkpoint for the sleeping desktop", || {
            mini.peers.0.lock().replicas.get(&source).and_then(|c| c.proof.as_ref())
                .is_some_and(|p| p.stamp.revision == revision && p.permits(&bridge, &to))
        });
        sleep(&book, &mini);
        join(&desk, &mini);
        until("newer offline card", || desk.peers.view().lanes.iter().any(|l| l.sessions[0].status == Status::Unread));
        let view = desk.peers.view();
        assert!(!view.lanes[0].device.as_ref().unwrap().online);
        assert!(!view.devices.iter().find(|d| d.key == source).unwrap().online);
        let cache = desk.peers.0.lock().replicas[&source].clone();
        assert_eq!(cache.last_seen, before.last_seen);
        assert_eq!(cache.replica.lanes[0].sessions[0].status, Status::Working);
        assert_eq!(cache.indirect.as_ref().unwrap().generated_at, revision);
        if sealed {
            assert_eq!(cache.proof.unwrap().stamp, before.proof.unwrap().stamp);
        } else {
            assert!(cache.proof.is_none());
        }
        assert!(mini.asked.lock().unwrap().is_empty());
        assert!(desk.peers.ask(short_of(&source), "session-page", json!({}), Duration::from_secs(1)).is_err());
        join(&desk, &book);
        until("direct feed replaces offline card", || desk.peers.0.lock().replicas[&source].indirect.is_none());
        assert_eq!(desk.peers.view().lanes[0].sessions[0].status, Status::Unread);
    }

    #[test]
    fn linked_macs_share_their_boards_and_answer_each_other() {
        let a = device("Book", vec![lane("/a", vec![session("claude:claude:s1", Status::Working)])]);
        let b = device("Mini", vec![lane("/Users/sam/app", vec![session("claude:claude:s2", Status::Needs)])]);
        join(&a, &b);
        // Found on the tailnet, but nothing is shared before they're linked.
        until("a to find b", || a.peers.view().found.len() == 1);
        assert!(a.peers.view().lanes.is_empty() && a.peers.view().devices.is_empty());
        link(&a, &b);

        // Each gets the other's worktrees, with keys that name the device they're on.
        let b_short = short_of(&key_of(&b)).to_string();
        until("a to get b's lanes", || a.peers.view().lanes.len() == 1);
        let lanes = a.peers.view().lanes;
        assert_eq!(lanes[0].id, format!("@{b_short}:/Users/sam/app"));
        assert_eq!(lanes[0].sessions[0].key, format!("@{b_short}:claude:claude:s2"));
        until("b to get a's lanes", || b.peers.view().lanes.len() == 1);
        assert_eq!(a.peers.view().devices[0].name, "Mini");

        // A change on the Mini shows on the MacBook.
        b.board.lock().unwrap().lanes[0].sessions[0].status = Status::Unread;
        b.peers.publish(&b.board.lock().unwrap());
        until("the change to arrive", || a.peers.view().lanes.first().is_some_and(|l| l.sessions[0].status == Status::Unread));

        // Asking the Mini runs its own function, with its own key.
        let page = a.peers.ask(&b_short, "session-page", json!({ "key": "claude:claude:s2" }), Duration::from_secs(5)).unwrap();
        assert_eq!(page["key"], "claude:claude:s2");
        let found = a.peers.search(&["webhook".into()]);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].found.as_ref().unwrap().hits[0].key, format!("@{b_short}:claude:claude:s1"));

        // Acting on a session needs remote control on at the device asked.
        let refused = a.peers.ask(&b_short, "session-send", json!({ "key": "claude:claude:s2", "text": "hi" }), Duration::from_secs(5)).unwrap_err();
        assert!(refused.contains("Remote control is off on Mini"), "{refused}");
        assert!(!b.asked.lock().unwrap().iter().any(|(m, _)| m == "session-send"), "the Mini never ran it");
        assert!(a.peers.view().devices[0].delegation);
        for method in [codealong_peer::api::AGENT_MESSAGE, codealong_peer::api::HELPER_START, codealong_peer::api::HELPER_DONE, codealong_peer::api::BOT_DESKTOP, codealong_peer::api::BOT_HOME] {
            let refused = a.peers.ask(&b_short, method, json!({}), Duration::from_secs(5)).unwrap_err();
            assert!(refused.contains("Remote control is off on Mini"), "{method}: {refused}");
        }
        // So does drawing a session's emblem, which runs the Mini's drawing account; an emblem
        // given is only how the session's shown.
        let refused = a.peers.ask(&b_short, "session-emblem-draw", json!({ "key": "claude:claude:s2", "words": "a heron" }), Duration::from_secs(5)).unwrap_err();
        assert!(refused.contains("Remote control is off on Mini"), "{refused}");
        assert!(!b.asked.lock().unwrap().iter().any(|(m, _)| m == "session-emblem-draw"), "the Mini never drew");
        a.peers.ask(&b_short, "session-emblem", json!({ "key": "claude:claude:s2", "emoji": "🦩" }), Duration::from_secs(5)).unwrap();
        let on = DevicesCfg { remote_control: true, ..b.peers.0.lock().cfg.clone() };
        b.board.lock().unwrap().devices = on.clone();
        b.peers.configure(&on);
        let sent = a.peers.ask(&b_short, "session-send", json!({ "key": "claude:claude:s2", "text": "hi" }), Duration::from_secs(5)).unwrap();
        assert_eq!(sent["message"], "Sent.");
        // An agent on the other Mac may have asked it: what it sends isn't taken as yours.
        assert_eq!(b.asked.lock().unwrap().last().unwrap().1["watching"], false);

        // A move ticket belongs to the authenticated source, even if it supplies another id.
        let stamped = crate::actions::ask_device(&a.peers, codealong_peer::api::BOT_HOME, &b_short, json!({ "device": "third" })).unwrap();
        assert_eq!(stamped, short_of(&key_of(&a)));

        // The receiving machine derives the return address from the connection.
        a.peers.ask(&b_short, codealong_peer::api::AGENT_MESSAGE, json!({ "device": "third", "key": "claude:claude:s2", "text": "hi" }), Duration::from_secs(5)).unwrap();
        assert_eq!(b.asked.lock().unwrap().last().unwrap().1["params"]["device"], short_of(&key_of(&a)));
        let mut h = session("claude:claude:h", Status::Working);
        let parent = peerfeed::remote_key(short_of(&key_of(&a)), "bot:b");
        h.helper = Some(crate::model::Helper { parent: Some(parent.clone()), report: true, ..Default::default() });
        h.delegation = Some("ticket".into());
        b.board.lock().unwrap().lanes[0].sessions.push(h);
        b.peers.publish(&b.board.lock().unwrap());
        until("a to see its helper on b", || a.peers.view().lanes.iter().flat_map(|l| &l.sessions).any(|h| {
            h.delegation.as_deref() == Some("ticket") && h.helper.as_ref().and_then(|h| h.parent.as_ref()) == Some(&parent)
        }));

        // A desktop can still address the session itself on a Mac from before DELEGATION.
        let mut item = crate::bots::Item::default();
        item.bot.id = "b".into();
        item.session = Some("claude:claude:s2".into());
        b.board.lock().unwrap().bots = vec![item];
        b.peers.publish(&b.board.lock().unwrap());
        let bot_key = peerfeed::remote_key(&b_short, "claude:claude:s2");
        until("a to see b's bot", || a.peers.bot_for_session(&bot_key).is_some());
        a.peers.0.lock().conns.get_mut(&key_of(&b)).unwrap().knows.retain(|w| w != peerproto::DELEGATION);
        assert!(a.peers.bot_for_session(&bot_key).is_none());
        let engine = crate::engine::Handle::for_tests();
        let legacy = crate::actions::run(&engine, &a.peers, codealong_peer::api::SESSION_SEND, &bot_key, json!({ "text": "hi" })).unwrap();
        assert_eq!(legacy["message"], "Sent.");

        // The link is kept on disk on both sides.
        assert!(load_linked(&a.dir).iter().any(|l| l.key == key_of(&b) && l.name == "Mini"));
        assert!(load_linked(&b.dir).iter().any(|l| l.key == key_of(&a)));
        assert!(!a.views.lock().unwrap().is_empty(), "the windows got views");

        // Unlinking on one side unlinks both, and the lanes go.
        a.peers.unlink(&key_of(&b)).unwrap();
        until("b to forget a", || b.peers.view().devices.is_empty());
        assert!(a.peers.view().lanes.is_empty());
        assert!(a.peers.ask(&b_short, "search", json!({}), Duration::from_secs(1)).is_err());
        for m in [&a, &b] {
            let _ = std::fs::remove_dir_all(&m.dir);
        }
    }

    #[test]
    fn a_side_conversation_asked_about_from_another_machine_goes_to_it_as_it_changes() {
        use codealong_peer::api::SideTurn;
        let a = device("Book", vec![]);
        let b = device("Mini", vec![lane("/Users/sam/app", vec![session("claude:claude:s2", Status::Needs)])]);
        join(&a, &b);
        link(&a, &b);
        let b_short = short_of(&key_of(&b)).to_string();
        let side = |answer: &str| Side { id: "7-1".into(), key: "claude:claude:s2".into(), turns: vec![SideTurn { question: "Why?".into(), answer: answer.into(), ..Default::default() }], running: true, ..Default::default() };
        // Nothing of the Mini's side conversations goes to the Book before it asks about them.
        b.peers.side(&side("Not yet"));
        a.peers.ask(&b_short, "side-get", json!({ "key": "claude:claude:s2" }), Duration::from_secs(5)).unwrap();
        // From then on each change goes, by the key the session has on the Book; another
        // session's doesn't.
        b.peers.side(&Side { key: "claude:claude:other".into(), ..side("Elsewhere") });
        b.peers.side(&side("Because"));
        b.peers.side(&Side { running: false, ..side("Because it is.") });
        until("the answer", || a.sides.lock().unwrap().iter().any(|s| !s.running));
        let got = a.sides.lock().unwrap().clone();
        assert!(got.iter().all(|s| s.key == format!("@{b_short}:claude:claude:s2")), "{got:?}");
        assert!(!got.iter().any(|s| s.turns[0].answer == "Not yet"), "{got:?}");
        assert_eq!(got.last().unwrap().turns[0].answer, "Because it is.");
        // Connected again, the Book still gets what it asked about, without asking again.
        let serial = |d: &Device| d.peers.0.lock().conns.values().next().map(|c| c.serial);
        let before = serial(&b);
        join(&a, &b);
        until("the new connection", || serial(&b) != before && serial(&b).is_some());
        b.peers.side(&Side { turns: vec![SideTurn { question: "And now?".into(), answer: "Still.".into(), ..Default::default() }], ..side("") });
        until("what it said since", || a.sides.lock().unwrap().iter().any(|s| s.turns[0].answer == "Still."));
        for m in [&a, &b] {
            let _ = std::fs::remove_dir_all(&m.dir);
        }
    }

    /// A boundary group's session on another Mac is read in this Mac's windows, which say it's you
    /// asking, and what's said on the side there comes back to them. An agent's command here, or a
    /// Mac from before that says nothing, is answered as one outside the group is.
    #[test]
    fn a_boundary_groups_session_on_another_mac_is_read_in_your_windows_and_not_by_an_agent() {
        use crate::actions::{run, run_as, run_on, From, On};
        use codealong_peer::api::{self, SideTurn};
        let a = device("Book", vec![]);
        let walled = "claude:work:s2";
        let b = device("Mini", vec![lane("/Users/sam/app", vec![Session { account: "work".into(), ..session(walled, Status::Needs) }])]);
        let mut cfg = crate::config::Config::default();
        cfg.boundaries.push(crate::config::BoundaryCfg {
            name: "Work".into(),
            accounts: vec!["work".into()],
            ..Default::default()
        });
        *b.peers.0.test_config.lock().unwrap() = Some(Ok(Arc::new(cfg)));
        join(&a, &b);
        link(&a, &b);
        let (short, book) = (short_of(&key_of(&b)).to_string(), key_of(&a));
        until("the Mini's hello", || a.peers.knows(&short, peerproto::SIDES) == Some(true));
        let (engine, key) = (crate::engine::Handle::over(Board::default()), peerfeed::remote_key(&short, walled));
        let yours = |method: &str| b.asked.lock().unwrap().iter().rfind(|(m, _)| m == method).unwrap().1["watching"].clone();
        let follows = || b.peers.0.lock().sides_asked.get(&book).is_some_and(|k| k.contains(walled));

        // An agent's command, one no session was found for, and a Mac from before.
        for from in [From::Command(Some("claude:claude:s1".into())), From::Command(None)] {
            run_as(&engine, &a.peers, &from, api::SESSION_PAGE, On::Key(&key), json!({ "byWindow": true })).unwrap();
            assert_eq!(yours(api::SESSION_PAGE), json!(false), "{from:?}, whatever it says of itself");
        }
        a.peers.ask(&short, api::SIDE_GET, json!({ "key": walled }), Duration::from_secs(5)).unwrap();
        assert_eq!((yours(api::SIDE_GET), follows()), (json!(false), false));
        // One whose command passes on what it's given by hand (`codealong devices ask`), a claim to
        // be a window among it, as a build that doesn't say `MAC_READS` does.
        let says = |on: bool| {
            let mut st = b.peers.0.lock();
            let knows = &mut st.conns.get_mut(&book).unwrap().knows;
            knows.retain(|k| k != peerproto::MAC_READS);
            knows.extend(on.then(|| peerproto::MAC_READS.to_string()));
        };
        says(false);
        for (method, params) in [(api::SESSION_PAGE, json!({ "key": walled })), (api::SIDE_GET, json!({ "key": walled })), (api::BOT_CONVERSATION, json!({ "bot": "b-1" }))] {
            let mut params = params;
            params["byWindow"] = json!(true);
            a.peers.ask(&short, method, params, Duration::from_secs(5)).unwrap();
            assert_eq!(yours(method), json!(false), "{method}");
        }
        let watch = json!({ "key": walled, "id": "t-1", "on": true, "byWindow": true });
        assert!(a.peers.ask(&short, api::TERMINAL_WATCH, watch, Duration::from_secs(5)).unwrap_err().contains("boundary"));
        assert!(!follows() && b.peers.0.lock().by_window.is_empty());
        says(true);

        // Your windows, for the session and for a bot.
        run(&engine, &a.peers, api::SESSION_PAGE, &key, json!({})).unwrap();
        run_on(&engine, &a.peers, api::BOT_CONVERSATION, Some(&short), json!({ "bot": "b-1" })).unwrap();
        run(&engine, &a.peers, api::SIDE_GET, &key, json!({})).unwrap();
        assert_eq!((yours(api::SESSION_PAGE), yours(api::BOT_CONVERSATION), yours(api::SIDE_GET), follows()), (json!(true), json!(true), json!(true), true));
        // What goes to the windows goes on being sent, over the next connection too.
        let side = |answer: &str| Side { id: "7-1".into(), key: walled.into(), turns: vec![SideTurn { question: "Why?".into(), answer: answer.into(), ..Default::default() }], running: true, ..Default::default() };
        let came = |answer: &str| a.sides.lock().unwrap().iter().any(|s| s.key == key && s.turns[0].answer == answer);
        b.peers.side(&side("Because"));
        until("the answer", || came("Because"));
        let serial = || b.peers.0.lock().conns.values().next().map(|c| c.serial);
        let before = serial();
        join(&a, &b);
        until("the new connection", || serial() != before && serial().is_some());
        b.peers.side(&side("Still"));
        until("what it said since", || came("Still"));

        // Unlinked, nothing of that is kept for it.
        a.peers.unlink(&key_of(&b)).unwrap();
        until("the Mini to forget the Book", || b.peers.view().devices.is_empty());
        assert!(!follows() && b.peers.0.lock().by_window.is_empty());
        for m in [&a, &b] {
            let _ = std::fs::remove_dir_all(&m.dir);
        }
    }

    #[test]
    fn a_side_conversation_queued_to_go_keeps_what_happened_in_order() {
        use codealong_peer::api::SideTurn;
        let open = |id: &str, answer: &str| Side { id: id.into(), key: "k".into(), turns: vec![SideTurn { question: "Why?".into(), answer: answer.into(), ..Default::default() }], running: true, ..Default::default() };
        let gone = || Side { key: "k".into(), ..Default::default() };
        let mut queue = Vec::new();
        side_queued(&mut queue, open("a", "Be"));
        side_queued(&mut queue, open("a", "Because"));
        // Closed while it answers: none open, and the one closed still answering.
        side_queued(&mut queue, gone());
        side_queued(&mut queue, Side { closed: true, ..open("a", "Because it") });
        // Another asked and closed after it.
        side_queued(&mut queue, open("b", "Yes"));
        side_queued(&mut queue, gone());
        side_queued(&mut queue, Side { closed: true, running: false, ..open("a", "Because it is.") });
        let said: Vec<(&str, bool, &str)> = queue.iter().map(|s| (s.id.as_str(), s.closed, s.turns.first().map_or("", |t| t.answer.as_str()))).collect();
        // The latest of each, after what happened before it: none is open at the end.
        assert_eq!(said, [("a", false, "Because"), ("b", false, "Yes"), ("", false, ""), ("a", true, "Because it is.")]);
    }

    #[test]
    fn a_linked_machine_says_how_busy_it_is_and_follows_it() {
        use crate::model::{Load, LoadLevel};
        let load = |level, per_cpu| Load { level, per_cpu: Some(per_cpu), cpus: 8, memory_free: Some(50), memory_short: false, cpu_level: Some(level), memory_level: Some(LoadLevel::Calm), cpu_idle: None, disk: None };
        let a = device("Book", vec![]);
        let b = device("Mini", vec![]);
        b.board.lock().unwrap().load = Some(load(LoadLevel::Calm, 0.3));
        join(&a, &b);
        link(&a, &b);
        until("a to hear b is calm", || a.peers.view().devices.first().is_some_and(|d| d.load == Some(load(LoadLevel::Calm, 0.3))));
        assert_eq!(a.peers.view().machines.others.first().and_then(|m| m.load), Some(LoadLevel::Calm));
        // A change of b's load alone goes out with its next board.
        b.board.lock().unwrap().load = Some(load(LoadLevel::Strained, 27.0));
        b.peers.publish(&b.board.lock().unwrap());
        until("a to hear b is strained", || a.peers.view().devices.first().is_some_and(|d| d.load.as_ref().is_some_and(|l| l.level == LoadLevel::Strained)));
        assert_eq!(a.peers.view().machines.others.first().and_then(|m| m.load), Some(LoadLevel::Strained));
    }

    #[test]
    fn linked_machines_say_where_they_stand_for_the_automations_they_share() {
        use crate::config::AutomationsRank;
        let a = device("Book", vec![]);
        let b = device("Mini", vec![]);
        let backup = DevicesCfg { automations: AutomationsRank::Backup, ..b.peers.0.lock().cfg.clone() };
        b.board.lock().unwrap().devices = backup.clone();
        b.peers.configure(&backup);
        join(&a, &b);
        link(&a, &b);
        // Each knows itself, and the other as its feed says, for the engine (shared.rs).
        until("a to hear where b stands", || a.peers.view().machines.others.iter().any(|m| m.key == key_of(&b) && m.rank == AutomationsRank::Backup && m.online));
        let mine = a.peers.view().machines.me.unwrap();
        assert_eq!((mine.key, mine.rank), (key_of(&a), AutomationsRank::First));
        assert_eq!(a.peers.view().devices[0].automations, Some(AutomationsRank::Backup), "Settings shows it");
        until("b to hear where a stands", || b.peers.view().machines.others.iter().any(|m| m.name == "Book" && m.rank == AutomationsRank::First));
        // Switching to Never goes over the wire with offload_only so peers see Never too.
        let never = DevicesCfg { automations: AutomationsRank::Never, ..a.peers.0.lock().cfg.clone() };
        a.board.lock().unwrap().devices = never.clone();
        a.peers.configure(&never);
        a.peers.publish(&a.board.lock().unwrap());
        until("b to hear a is never", || b.peers.view().machines.others.iter().any(|m| m.name == "Book" && m.rank == AutomationsRank::Never));
        assert_eq!(b.peers.view().devices[0].automations, Some(AutomationsRank::Never));
        // Off, a machine shares nothing.
        let off = DevicesCfg { enabled: false, ..a.peers.0.lock().cfg.clone() };
        a.peers.configure(&off);
        assert_eq!(a.peers.view().machines, crate::shared::Machines::default());
        for m in [&a, &b] {
            let _ = std::fs::remove_dir_all(&m.dir);
        }
    }

    /// A schedule shared from one machine reaches the other with its runs there, whose sessions the
    /// other finds among that machine's worktrees, as the rows under a schedule look them up.
    #[test]
    fn a_shared_schedules_runs_on_one_machine_are_found_on_the_other() {
        let a = device("Book", vec![]);
        let b = device("Mini", vec![lane("/Users/sam/infra", vec![session("claude:claude:run1", Status::Idle)])]);
        let schedule = crate::schedules::Schedule { id: "s-1".into(), name: "Triage".into(), runs_on: crate::schedules::RunsOn::One { prefer: String::new() }, ..Default::default() };
        let run = crate::schedules::RunRecord { at: 5, why: "9:00".into(), session: Some("claude:claude:run1".into()), ..Default::default() };
        let copy = codealong_peer::schedules::SharedSchedule { id: "s-1".into(), schedule: serde_json::to_value(&schedule).unwrap(), able: true, runs: vec![serde_json::to_value(&run).unwrap()], ..Default::default() };
        b.board.lock().unwrap().shared_schedules = codealong_peer::schedules::Shared { list: vec![copy], gone: Vec::new() };
        join(&a, &b);
        link(&a, &b);
        until("a to get b's schedule", || a.peers.view().machines.others.iter().any(|m| m.schedules.get("s-1").is_some_and(|x| !x.runs.is_empty())));
        until("a to get b's lanes", || a.peers.view().lanes.len() == 1);
        let view = a.peers.view();
        let runs = crate::schedules::machines::their_runs("s-1", &view.machines);
        let keys: Vec<&str> = view.lanes.iter().flat_map(|l| l.sessions.iter().map(|s| s.key.as_str())).collect();
        assert_eq!(runs.len(), 1);
        assert!(keys.contains(&runs[0].session.as_deref().unwrap()), "{runs:?} among {keys:?}");
        for m in [&a, &b] {
            let _ = std::fs::remove_dir_all(&m.dir);
        }
    }

    #[test]
    fn a_session_on_a_mac_that_wont_end_it_is_still_done_with() {
        let a = device("Book", vec![]);
        let b = device("Mini", vec![lane("/Users/sam/app", vec![Session { title: "Fix login".into(), ..session("claude:claude:s2", Status::Unread) }])]);
        join(&a, &b);
        link(&a, &b);
        until("a to get b's lanes", || a.peers.view().lanes.len() == 1);
        let engine = crate::engine::Handle::over(Board { lanes: a.peers.view().lanes, ..Board::default() });
        let key = format!("@{}:claude:claude:s2", short_of(&key_of(&b)));
        let done = |stop: bool| crate::actions::run(&engine, &a.peers, codealong_peer::api::SESSION_DONE, &key, codealong_peer::api::params::Done { stop, ..Default::default() }).unwrap();
        let asked = || b.asked.lock().unwrap().iter().map(|(m, p)| (m.clone(), p["params"].clone())).collect::<Vec<_>>();
        let organized = || vec![("mark-seen".to_string(), json!({ "keys": ["claude:claude:s2"] })), ("session-archive".to_string(), json!({ "key": "claude:claude:s2", "archived": true }))];

        // Remote control off: the Mini ends nothing, but marks it seen and archives it, and Done
        // says why its terminal is still open.
        let answer = done(false);
        assert_eq!((answer["done"].clone(), answer["noted"].clone()), (json!(true), json!(true)), "{answer}");
        assert_eq!(answer["message"], "Done with “Fix login”: it's archived, but still open on Mini. Remote control is off on Mini; turn it on there in Settings › Devices.");
        assert_eq!(asked(), organized(), "the Mini never ran Done");

        // Remote control on, at a Mini from before it knew Done: the same, and it says to update it.
        let on = DevicesCfg { remote_control: true, ..b.peers.0.lock().cfg.clone() };
        b.board.lock().unwrap().devices = on.clone();
        b.peers.configure(&on);
        b.asked.lock().unwrap().clear();
        let answer = done(false);
        assert_eq!(answer["message"], "Done with “Fix login”: it's archived, but still open on Mini. Codealong there is from before it could be asked to close it: update it on Mini.");
        assert_eq!(asked(), [vec![("session-done".to_string(), json!({ "key": "claude:claude:s2", "stop": false }))], organized()].concat());

        // A Mini that knows it does it all, and its answer stands.
        b.asked.lock().unwrap().clear();
        let answer = done(true);
        assert_eq!(answer, json!({ "done": true, "message": "Done with “s2”: its turn is stopped and it's archived.", "noted": false }));
        assert_eq!(asked(), vec![("session-done".to_string(), json!({ "key": "claude:claude:s2", "stop": true }))]);

        // A stop timeout or nested error containing `UNKNOWN` for another operation must reach
        // the caller without falling back to `mark-seen` + `session-archive`.
        b.asked.lock().unwrap().clear();
        let stuck_key = format!("@{}:claude:claude:stuck", short_of(&key_of(&b)));
        let err = crate::actions::run(&engine, &a.peers, codealong_peer::api::SESSION_DONE, &stuck_key, codealong_peer::api::params::Done { stop: true, ..Default::default() }).unwrap_err();
        assert!(err.contains("Its turn didn't stop"), "{err}");
        assert_eq!(asked(), vec![("session-done".to_string(), json!({ "key": "claude:claude:stuck", "stop": true }))]);

        b.asked.lock().unwrap().clear();
        let nested_key = format!("@{}:claude:claude:nested-unknown", short_of(&key_of(&b)));
        let err = crate::actions::run(&engine, &a.peers, codealong_peer::api::SESSION_DONE, &nested_key, codealong_peer::api::params::Done { stop: true, ..Default::default() }).unwrap_err();
        assert!(err.contains("session/delete"), "{err}");
        assert_eq!(asked(), vec![("session-done".to_string(), json!({ "key": "claude:claude:nested-unknown", "stop": true }))]);

        // Even a nested error quoting `doesn't know how to session-done`, or an unknown reply for
        // a longer operation name starting with `session-done`, must not trigger `done_anyway`.
        for (own, needle) in [("claude:claude:quoted-done", "helper doesn't know how to session-done"), ("claude:claude:longer-done", "session-done-extra")] {
            b.asked.lock().unwrap().clear();
            let k = format!("@{}:{own}", short_of(&key_of(&b)));
            let err = crate::actions::run(&engine, &a.peers, codealong_peer::api::SESSION_DONE, &k, codealong_peer::api::params::Done { stop: true, ..Default::default() }).unwrap_err();
            assert!(err.contains(needle), "{err}");
            assert_eq!(asked(), vec![("session-done".to_string(), json!({ "key": own, "stop": true }))]);
        }
        for m in [&a, &b] {
            let _ = std::fs::remove_dir_all(&m.dir);
        }
    }

    #[test]
    fn saying_no_links_nothing_and_strangers_cant_ask() {
        let a = device("Book", vec![]);
        let b = device("Mini", vec![]);
        join(&a, &b);
        until("a to find b", || a.peers.view().found.len() == 1);
        a.peers.link(&key_of(&b)).unwrap();
        until("b to be asked", || !b.peers.view().asks.is_empty());
        b.peers.answer_link(&key_of(&a), false).unwrap();
        until("a to stop asking", || !a.peers.view().found[0].asking);
        assert!(a.peers.view().devices.is_empty() && b.peers.view().devices.is_empty());

        // A device that isn't yours on the tailnet (another user) isn't found and can't ask.
        let c = device("Alex", vec![]);
        c.peers.0.lock().my_user = Some("alex@example.com".into());
        join_as(&c, "alex@example.com", &a, "sam@example.com");
        until("a to see c connected", || a.peers.0.lock().conns.len() == 2);
        assert_eq!(a.peers.view().found.len(), 1, "only b");
        let alex_key = key_of(&c);
        let a_key = key_of(&a);
        let tx = c.peers.0.lock().conns.get(&a_key).unwrap().tx.clone();
        tx.send(Msg::LinkAsk { secret: None }).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        assert!(a.peers.view().asks.is_empty() && !a.peers.view().devices.iter().any(|d| d.key == alex_key));
        for m in [&a, &b, &c] {
            let _ = std::fs::remove_dir_all(&m.dir);
        }
    }

    #[test]
    fn a_device_stays_linked_until_devices_json_no_longer_has_it() {
        let a = device("Book", vec![]);
        let b = device("Mini", vec![]);
        join(&a, &b);
        link(&a, &b);
        let (a_key, b_key) = (key_of(&a), key_of(&b));
        // devices.json can't be replaced (a folder in its place, as a full disk would refuse it).
        let file = linked_path(&a.dir);
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir(&file).unwrap();
        let e = a.peers.unlink(&b_key).unwrap_err();
        assert!(e.starts_with("Mini is still linked: Couldn't write ") && e.contains("devices.json"), "{e}");
        assert!(crate::store::problems(&a.dir).iter().any(|(f, why)| f == "devices.json" && e.ends_with(why.as_str())), "a notice says so too");
        // Still trusted here, as the next launch would have it, and the Mini wasn't told otherwise.
        assert!(a.peers.view().devices.iter().any(|d| d.key == b_key));
        std::thread::sleep(Duration::from_millis(300));
        assert!(b.peers.view().devices.iter().any(|d| d.key == a_key && d.linked_back));
        // A color that can't be saved isn't taken either.
        assert!(a.peers.set_color(&b_key, Some("green".into())).is_err());
        assert_eq!(a.peers.view().devices[0].color, color_of(&Linked { color: None, ..a.peers.0.lock().linked[0].clone() }));

        // Once it can be written, the unlink goes through on both.
        std::fs::remove_dir(&file).unwrap();
        a.peers.unlink(&b_key).unwrap();
        assert!(load_linked(&a.dir).is_empty() && a.peers.view().devices.is_empty());
        until("b to forget a", || b.peers.view().devices.is_empty());
        assert!(crate::store::problems(&a.dir).is_empty());
        for m in [&a, &b] {
            let _ = std::fs::remove_dir_all(&m.dir);
        }
    }

    #[test]
    fn a_devices_json_that_does_not_read_trusts_no_one_and_links_no_one() {
        let newer = r#"{"linked": {"by-key": {}}}"#;
        let a = device_where("Book", vec![], |dir| std::fs::write(linked_path(dir), newer).unwrap());
        let b = device("Mini", vec![]);
        assert!(a.peers.view().devices.is_empty());
        assert!(crate::store::problems(&a.dir).iter().any(|(f, why)| f == "devices.json" && why.starts_with("devices.json doesn't read as a list of linked devices")));
        join(&a, &b);
        until("b to find a", || b.peers.view().found.iter().any(|f| f.key == key_of(&a)));
        b.peers.link(&key_of(&a)).unwrap();
        until("a to be asked", || !a.peers.view().asks.is_empty());
        let e = a.peers.answer_link(&key_of(&b), true).unwrap_err();
        assert!(e.starts_with("Mini isn't linked: devices.json doesn't read as a list of linked devices"), "{e}");
        // The Mini heard no, and nothing was written over the file.
        until("b to stop asking", || !b.peers.view().found[0].asking);
        assert!(a.peers.view().devices.is_empty() && b.peers.view().devices.is_empty());
        assert_eq!(std::fs::read_to_string(linked_path(&a.dir)).unwrap(), newer);
        for m in [&a, &b] {
            let _ = std::fs::remove_dir_all(&m.dir);
        }
    }

    /// Sends a request over `from`'s connection to `to` as `ask` would, without `ask`'s check that
    /// they're linked, and gives back where its answer arrives.
    fn ask_anyway(from: &Device, to: &Device, id: u64, method: &str) -> std::sync::mpsc::Receiver<std::result::Result<Value, String>> {
        let to_key = key_of(to);
        let (s, r) = channel();
        let mut st = from.peers.0.lock();
        st.pending.insert(id, (to_key.clone(), PendingTx::One(s)));
        st.conns.get(&to_key).unwrap().tx.send(Msg::Req { id, method: method.into(), params: json!({ "key": "claude:claude:s1" }) }).unwrap();
        r
    }

    #[test]
    fn a_device_that_isnt_linked_is_refused_without_anything_started_for_it() {
        let a = device("Book", vec![]);
        let c = device("Alex", vec![]);
        join(&c, &a);
        until("connected", || a.peers.0.lock().conns.len() == 1 && c.peers.0.lock().conns.len() == 1);
        // Its key proved, but not linked: every request is answered no, and no thread is started.
        let answers: Vec<_> = (0..200).map(|i| ask_anyway(&c, &a, 1_000_000 + i, "session-page")).collect();
        for r in answers {
            assert_eq!(r.recv_timeout(Duration::from_secs(5)).unwrap().unwrap_err(), "Book isn't linked with this device.");
        }
        assert_eq!(a.peers.0.requests.load(Ordering::SeqCst), 0);
        assert!(a.asked.lock().unwrap().is_empty());
        // Linked, its requests run.
        link(&c, &a);
        let page = c.peers.ask(short_of(&key_of(&a)), "session-page", json!({ "key": "claude:claude:s1" }), Duration::from_secs(5)).unwrap();
        assert_eq!(page["key"], "claude:claude:s1");
        assert_eq!(a.peers.0.requests.load(Ordering::SeqCst), 1);
        for m in [&a, &c] {
            let _ = std::fs::remove_dir_all(&m.dir);
        }
    }

    #[test]
    fn a_device_that_asks_and_never_reads_is_cut_off() {
        let a = device("Book", vec![]);
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let stream = TcpStream::connect(("127.0.0.1", l.local_addr().unwrap().port())).unwrap();
        let (accepted, _) = l.accept().unwrap();
        a.peers.attach(Wire::tcp(accepted).unwrap(), Via::Test, false, None, None, None);
        // Its side of the hello and the proofs, by hand.
        let secret = SecretKey::generate();
        let hex = peerproto::key_hex(&secret.public());
        let (mut w, mut r) = (stream.try_clone().unwrap(), BufReader::new(stream));
        let hello = Msg::Hello { v: VERSION, key: hex.clone(), name: "Stranger".into(), app: "0".into(), nonce: peerproto::nonce(), kind: Some(peerproto::MAC.into()), knows: vec![] };
        w.write_all(hello.line().as_bytes()).unwrap();
        let Ok(Some(Msg::Hello { key: mac, nonce, .. })) = peerproto::read_msg(&mut r) else { panic!("no hello") };
        let sig = peerproto::prove(&secret, &nonce, &peerproto::parse_key(&mac).unwrap()).unwrap();
        w.write_all(Msg::Proof { sig }.line().as_bytes()).unwrap();
        assert!(matches!(peerproto::read_msg(&mut r), Ok(Some(Msg::Proof { .. }))));
        until("connected", || a.peers.0.lock().conns.contains_key(&hex));
        // It asks and asks, and reads none of the answers.
        let flood = std::thread::spawn(move || {
            let line = Msg::Req { id: 1, method: "session-page".into(), params: json!({}) }.line();
            (0..2_000_000).any(|_| w.write_all(line.as_bytes()).is_err())
        });
        until("the Mac to let it go", || !a.peers.0.lock().conns.contains_key(&hex));
        assert!(flood.join().unwrap(), "its connection is closed");
        assert_eq!(a.peers.0.requests.load(Ordering::SeqCst), 0);
        let _ = std::fs::remove_dir_all(&a.dir);
    }

    #[test]
    fn a_linked_device_asking_for_too_much_at_once_is_cut_off() {
        let a = device("Book", vec![]);
        let b = device("Mini", vec![]);
        join(&a, &b);
        link(&a, &b);
        let answers: Vec<_> = (0..REQUESTS_MAX as u64 + 8).map(|i| ask_anyway(&a, &b, 1_000_000 + i, "slow")).collect();
        until("the Mini to let it go", || b.peers.0.lock().conns.is_empty());
        assert_eq!(b.peers.0.requests.load(Ordering::SeqCst), REQUESTS_MAX as u64, "no more than that ran");
        assert!(answers.iter().any(|r| r.recv_timeout(Duration::from_secs(5)).unwrap().is_err_and(|e| e.ends_with("went away."))));
        for m in [&a, &b] {
            let _ = std::fs::remove_dir_all(&m.dir);
        }
    }

    #[test]
    fn a_link_code_links_once() {
        let a = device("Book", vec![]);
        let b = device("Office", vec![]);
        // Not on the same tailnet account: only a link code will do.
        b.peers.0.lock().my_user = Some("work@example.com".into());
        // Link codes need iroh on; the code's secret is what's checked, so the transport here is
        // loopback all the same.
        a.peers.0.lock().cfg.iroh = true;
        let code = a.peers.link_code().unwrap();
        let t = Ticket::decode(&code).unwrap();
        assert_eq!(t.key, a.peers.0.me.get().unwrap().key);
        join(&b, &a);
        until("connected", || a.peers.0.lock().conns.len() == 1);
        let a_key = key_of(&a);
        let tx = b.peers.0.lock().conns.get(&a_key).unwrap().tx.clone();
        b.peers.0.lock().asking.insert(a_key.clone());
        tx.send(Msg::LinkAsk { secret: Some(t.secret.clone()) }).unwrap();
        until("linked by code", || a.peers.view().devices.len() == 1 && b.peers.view().devices.len() == 1);
        // The code is used up.
        assert!(a.peers.0.lock().codes.is_empty());
        for m in [&a, &b] {
            let _ = std::fs::remove_dir_all(&m.dir);
        }
    }

    #[test]
    fn other_devices_worktrees_go_into_this_devices_projects_by_repo() {
        let projects = vec![
            ProjectCfg { name: "Spur".into(), repos: vec!["github.com/spurhq/*".into()], folders: vec![], chrome_profile: None, default: None, decisions: None, routing_prompt: None, default_bot: None, icon: None, env: Default::default(), archive: None },
            ProjectCfg { name: "Spruce".into(), repos: vec!["github.com/sprucehq/*".into()], folders: vec![], chrome_profile: None, default: None, decisions: None, routing_prompt: None, default_bot: None, icon: None, env: Default::default(), archive: None },
            ProjectCfg { name: "Notes".into(), repos: vec![], folders: vec!["~/notes".into()], chrome_profile: None, default: None, decisions: None, routing_prompt: None, default_bot: None, icon: None, env: Default::default(), archive: None },
        ];
        let with = |slug: Option<&str>, project: &str, hidden: bool| {
            let mut l = lane("/x", vec![]);
            l.repo_slug = slug.map(str::to_string);
            l.project = project.into();
            l.hidden = hidden;
            l
        };
        let none = HashMap::new();
        // The Mac mini calls it "spurhq" (or has no project for it at all): here it's Spur.
        let mut l = with(Some("SpurHQ/spur"), "spurhq", false);
        project_here(&mut l, &projects, &none);
        assert_eq!(l.project, "Spur");
        let mut l = with(Some("spurhq/beacon"), "Elsewhere", true);
        project_here(&mut l, &projects, &none);
        assert_eq!((l.project.as_str(), l.hidden), ("Spur", false), "out of Elsewhere, and shown");
        // Its checkout still has the org's old name; GitHub's name for it now is Spruce's.
        let mut l = with(Some("sparkhq/spark"), "sparkhq", false);
        project_here(&mut l, &projects, &none);
        assert_eq!(l.project, "sparkhq", "nothing here says it's the same repo");
        l.repo_slug_now = Some("sprucehq/spark".into());
        project_here(&mut l, &projects, &none);
        assert_eq!(l.project, "Spruce");
        // Where this device's own worktrees of the repo are comes first: a project that has
        // the repo by its folder, or by the old name that this device's own checkout has.
        let mut mine = with(Some("acme/notes"), "Notes", false);
        let mut old = with(Some("sparkhq/spark"), "sparkhq", false);
        old.repo_slug_now = Some("sprucehq/spark".into());
        let here = repos_here(&[mine.clone(), old, with(Some("acme/app"), "Elsewhere", true)]);
        let mut l = with(Some("acme/notes"), "Acme", false);
        project_here(&mut l, &projects, &here);
        assert_eq!(l.project, "Notes");
        let mut l = with(Some("SpruceHQ/spark"), "Spruce", false);
        project_here(&mut l, &[], &here);
        assert_eq!(l.project, "sparkhq", "the Mac mini's view of the MacBook's worktree");
        // Elsewhere isn't a project: its repos go by the rest.
        let mut l = with(Some("acme/app"), "Acme", false);
        project_here(&mut l, &projects, &here);
        assert_eq!(l.project, "Acme");
        mine.project = "Elsewhere".into();
        assert!(!repos_here(&[mine]).contains_key("acme/notes"));
        // No repo to go by: a project of the same name takes it.
        let mut l = with(None, "notes", false);
        project_here(&mut l, &projects, &none);
        assert_eq!(l.project, "Notes");
        // Nothing here matches: it keeps the other device's project, or stays in Elsewhere.
        let mut l = with(Some("acme/app"), "Acme", false);
        project_here(&mut l, &projects, &none);
        assert_eq!(l.project, "Acme");
        let mut l = with(Some("acme/app"), "Elsewhere", true);
        project_here(&mut l, &projects, &none);
        assert_eq!((l.project.as_str(), l.hidden), ("Elsewhere", true));
    }

    #[test]
    fn another_devices_projects_are_read_as_it_names_them() {
        let with = |id: &str, slug: Option<&str>, project: &str, origin: crate::model::Origin| {
            let mut l = lane(id, vec![]);
            (l.path, l.repo_slug, l.project, l.origin) = (id.into(), slug.map(str::to_string), project.into(), origin);
            l
        };
        use crate::model::Origin::{Main, Other};
        let mut renamed = with("/r/api", Some("northwind/api-old"), "Northwind", Main);
        renamed.repo_slug_now = Some("northwind/api".into());
        let mut chats = with("/r/chats", None, "Kestrel", Main);
        chats.starts_chats = true;
        let lanes = [
            with("/r/app", Some("northwind/app"), "Northwind", Main),
            with("/r/app-fix", Some("northwind/app"), "Northwind", Other),
            renamed,
            // No GitHub remote: its folder there, once.
            with("/r/notes", None, "Atlas", Main),
            with("/r/notes-wt", None, "Atlas", Other),
            with("/r/scratch", Some("me/scratch"), "Elsewhere", Main),
            chats,
        ];
        let p = |name: &str, repos: &[&str]| ProjectThere { name: name.into(), repos: repos.iter().map(|r| r.to_string()).collect() };
        assert_eq!(projects_there(&lanes), vec![p("Northwind", &["github.com/northwind/app", "github.com/northwind/api"]), p("Atlas", &["/r/notes"])]);
    }

    #[test]
    fn a_devices_worktrees_are_current_once_a_feed_came_on_its_connection() {
        assert!(!caught_up(None, 2_000), "not connected");
        assert!(!caught_up(Some(3_000), 2_000), "connected, its last feed from before");
        assert!(caught_up(Some(3_000), 3_000));
        assert!(caught_up(Some(3_000), 4_000));
    }

    #[test]
    fn a_device_is_out_of_reach_from_here_only_where_what_reaches_it_says_so() {
        use view::cut_off;
        let cfg = |tailscale: bool, iroh: bool| DevicesCfg { enabled: true, tailscale, iroh, ..DevicesCfg::default() };
        let tailnet_only = cfg(true, false);
        assert_eq!(cut_off(&tailnet_only, "stopped", true, "off", false), Some(CutOff::Tailnet));
        assert_eq!(cut_off(&tailnet_only, "missing", false, "off", false), Some(CutOff::Tailnet));
        assert_eq!(cut_off(&tailnet_only, "stopped", false, "off", false), None, "Tailscale hasn't said yet");
        assert_eq!(cut_off(&tailnet_only, "running", true, "off", false), None, "it's the other that's away");
        assert_eq!(cut_off(&tailnet_only, "stopped", true, "off", true), None, "another device is connected");
        // iroh goes past the tailnet, so only its own word counts, whatever Tailscale says.
        let both = cfg(true, true);
        assert_eq!(cut_off(&both, "stopped", true, "online", false), None);
        assert_eq!(cut_off(&both, "running", true, "offline", false), Some(CutOff::Internet));
        assert_eq!(cut_off(&both, "stopped", true, "starting", false), None);
        assert_eq!(cut_off(&both, "stopped", true, "it couldn't bind", false), Some(CutOff::Tailnet), "iroh didn't start");
        assert_eq!(cut_off(&cfg(false, false), "off", false, "off", false), None);
        assert_eq!(cut_off(&DevicesCfg { enabled: false, ..tailnet_only }, "stopped", true, "off", false), None);
    }

    /// One that has just connected hasn't said yet whether it has this machine linked, which its
    /// panels would say it doesn't for that moment.
    #[test]
    fn a_device_is_said_to_have_unlinked_this_one_only_once_it_has_said_so() {
        let (a, b) = (device("Book", vec![]), device("Mini", vec![]));
        join(&a, &b);
        link(&a, &b);
        let key = key_of(&b);
        until("both links", || a.peers.0.lock().conns.get(&key).is_some_and(|c| c.heard && c.linked_there));
        let says = |heard: bool, linked_there: bool| {
            let mut st = a.peers.0.lock();
            let c = st.conns.get_mut(&key).unwrap();
            (c.heard, c.linked_there) = (heard, linked_there);
            a.peers.0.view(&st).devices[0].linked_back
        };
        assert!(says(false, false));
        assert!(!says(true, false));
        assert!(says(true, true));
    }

    /// Its address on the tailnet is kept, in devices.json too, once it's connected another way or
    /// not at all, and moves with it.
    #[test]
    fn a_device_keeps_the_tailnet_address_it_last_connected_from() {
        let a = device("Book", vec![]);
        let b = device("Mini", vec![]);
        join(&a, &b);
        link(&a, &b);
        let kept = || a.peers.0.lock().linked[0].tailnet;
        assert_eq!(kept(), None, "never connected over the tailnet");
        let over = |via: Via, addr: Option<IpAddr>| {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            let dialer = TcpStream::connect(("127.0.0.1", l.local_addr().unwrap().port())).unwrap();
            let (accepted, _) = l.accept().unwrap();
            a.peers.0.lock().conns.clear();
            b.peers.0.lock().conns.clear();
            a.peers.attach(Wire::tcp(dialer).unwrap(), via, true, None, Some("sam@example.com".into()), addr);
            b.peers.attach(Wire::tcp(accepted).unwrap(), Via::Test, false, None, Some("sam@example.com".into()), None);
            until("the connection", || a.peers.0.lock().conns.get(&key_of(&b)).is_some_and(|c| c.via == via && c.addr == addr));
        };
        let at = |last: u8| Some(IpAddr::from([100, 101, 1, last]));
        over(Via::Tailscale, at(2));
        assert_eq!(kept(), at(2));
        over(Via::Iroh, None);
        assert_eq!(kept(), at(2), "it's the same machine through iroh");
        over(Via::Tailscale, at(7));
        assert_eq!(kept(), at(7), "it moved");
        assert!(std::fs::read_to_string(a.dir.join("devices.json")).unwrap().contains("100.101.1.7"));
    }

    #[test]
    fn a_devices_screen_is_where_your_tailnet_has_it_now() {
        let node = |name: &str, last: u8, os: &str, online: bool, user: &str| tailnet::Node {
            id: name.into(),
            name: name.into(),
            dns: format!("{name}.tail1234.ts.net"),
            ips: vec![IpAddr::from([100, 101, 1, last]), format!("fd7a:115c:a1e0::{last}").parse().unwrap()],
            os: os.into(),
            online,
            user: user.into(),
        };
        let mine = "sam@example.com";
        let mut status = tailnet::Status {
            running: true,
            tailnet: mine.into(),
            me: node("book", 1, "macOS", true, mine),
            peers: vec![node("mini", 2, "macOS", true, mine), node("box", 3, "linux", true, mine), node("old", 4, "macOS", false, mine), node("alexs", 5, "macOS", true, "alex@example.com")],
        };
        let at = |last: u8| Some(IpAddr::from([100, 101, 1, last]));
        assert_eq!(screen_of(at(2), Some(&status)), Some(DeviceScreen { host: "mini.tail1234.ts.net".into(), addresses: status.peers[0].ips.clone() }));
        assert_eq!(screen_of(at(3), Some(&status)), None, "Linux has no Screen Sharing");
        assert_eq!(screen_of(at(4), Some(&status)), None, "it's away");
        assert_eq!(screen_of(at(5), Some(&status)), None, "somebody else's now");
        assert_eq!(screen_of(at(9), Some(&status)), None, "it left the tailnet");
        assert_eq!(screen_of(None, Some(&status)), None, "never connected over the tailnet");
        // A tailnet without MagicDNS names no machine: its address does.
        status.peers[0].dns = String::new();
        assert_eq!(screen_of(at(2), Some(&status)).unwrap().host, "100.101.1.2");
        status.running = false;
        assert_eq!(screen_of(at(2), Some(&status)), None, "Tailscale is off here");
    }

    #[test]
    fn devices_have_a_color_their_key_picks_until_you_choose() {
        let l = |key: &str, color: Option<&str>| Linked { key: key.into(), name: "d".into(), linked_at: 0, via: String::new(), color: color.map(str::to_string), kind: None, tailnet: None, notify: None };
        // The same key picks the same color everywhere, never red or gray.
        assert_eq!(color_of(&l("00ab", None)), "purple");
        assert_eq!(color_of(&l("01ab", None)), "teal");
        assert!(!["red", "gray"].contains(&color_of(&l("ff00", None)).as_str()));
        assert_eq!(color_of(&l("00ab", Some("red"))), "red");
        assert_eq!(color_of(&l("00ab", Some("plaid"))), "purple", "an unknown color is ignored");

        let a = device("Book", vec![]);
        let b = device("Mini", vec![lane("/x", vec![])]);
        join(&a, &b);
        link(&a, &b);
        let bk = key_of(&b);
        until("b's lanes", || a.peers.view().lanes.len() == 1);
        a.peers.set_color(&bk, Some("green".into())).unwrap();
        assert!(a.peers.set_color(&bk, Some("plaid".into())).is_err());
        let view = a.peers.view();
        assert_eq!(view.devices[0].color, "green");
        let tag = view.lanes[0].device.clone().unwrap();
        assert_eq!((tag.color.as_str(), tag.name.as_str(), tag.online), ("green", "Mini", true));
        assert_eq!(load_linked(&a.dir)[0].color.as_deref(), Some("green"), "kept on disk");
        for m in [&a, &b] {
            let _ = std::fs::remove_dir_all(&m.dir);
        }
    }

    #[test]
    fn both_macs_keep_the_same_connection_when_both_dial() {
        let a = device("Book", vec![]);
        let b = device("Mini", vec![]);
        join(&a, &b);
        join(&b, &a);
        std::thread::sleep(Duration::from_millis(500));
        until("one connection each", || a.peers.0.lock().conns.len() == 1 && b.peers.0.lock().conns.len() == 1);
        // Whichever survived, the two ends agree: one side dialed it and the other didn't.
        let (ad, bd) = (a.peers.0.lock().conns.values().next().unwrap().dialed, b.peers.0.lock().conns.values().next().unwrap().dialed);
        assert_ne!(ad, bd);
        for m in [&a, &b] {
            let _ = std::fs::remove_dir_all(&m.dir);
        }
    }

    /// How big the film a stand-in session presented is: two whole parts and a bit.
    const FILM: u64 = 2 * codealong_peer::api::FILE_PART_BYTES as u64 + 100;

    /// A session's files on another machine, over a connection: what it presented, a folder looked
    /// into, and a film brought here a part at a time, as a window asks (calls.rs). A Mac from
    /// before is told to update, and still asked for what it always sent.
    #[test]
    fn a_linked_macs_files_come_as_its_sessions_name_them() {
        use codealong_peer::api::{self, FileAt};
        let a = device("Book", vec![]);
        let b = device("Mini", vec![lane("/Users/sam/app", vec![session("claude:claude:s2", Status::Needs)])]);
        join(&a, &b);
        link(&a, &b);
        let engine = crate::engine::Handle::over(Board::default());
        let key = format!("@{}:claude:claude:s2", short_of(&key_of(&b)));
        let ask = |name: &str, params: Value| crate::actions::run(&engine, &a.peers, name, &key, params);
        let files: api::SessionFiles = crate::actions::typed(ask(api::SESSION_FILES, json!({})).unwrap()).unwrap();
        assert_eq!((files.bundles[0].caption.as_deref(), files.bundles[0].files[0].size), (Some("The tour"), FILM));
        let at = FileAt { cursor: 40, n: 1, path: "/w/tour.mp4".into(), ..Default::default() };
        let kept = crate::fixtures::scratch("peers-pulled");
        let pull = |asked| crate::actions::pull_to(&kept, &engine, &a.peers, &key, &at, asked);
        assert_eq!((pull(false).unwrap().got, pull(false).unwrap().path), (api::FILE_PART_BYTES as u64, None));
        let whole = pull(false).unwrap();
        assert_eq!(std::fs::metadata(whole.path.unwrap()).unwrap().len(), FILM);
        // Asked by the key it has there, and not as asked for: nobody clicked.
        let sent = b.asked.lock().unwrap().iter().rfind(|(m, _)| m == api::SENT_FILE).unwrap().1["params"].clone();
        assert_eq!((sent["key"].as_str(), sent["path"].as_str(), sent.get("asked")), (Some("claude:claude:s2"), Some("/w/tour.mp4"), None));
        let list = |asked| crate::actions::typed::<api::FolderList>(ask(api::SESSION_FOLDER_LIST, json!({ "at": { "path": "/w/renders" }, "asked": asked })).unwrap()).unwrap();
        assert_eq!((list(false).folder.protected, list(true).folder.protected), (true, false));
        // All that's under it, only of a Mac that says it can.
        let under = || ask(api::SESSION_FOLDER_TREE, json!({ "at": { "path": "/w/renders" } }));
        let tree: api::FolderTree = crate::actions::typed(under().unwrap()).unwrap();
        assert_eq!(tree.folders.iter().map(|f| (f.way.as_str(), f.files.len(), f.shut)).collect::<Vec<_>>(), [("", 1, false), ("light", 0, true)]);
        a.peers.0.lock().conns.get_mut(&key_of(&b)).unwrap().knows.retain(|w| w != peerproto::FOLDER_TREE);
        assert_eq!(under().unwrap_err(), "Update Codealong on Mini to look inside a folder's own folders from here.");

        // What its bot said has its pictures asked for by the bot and when, of a Mac that finds them so.
        let bots = format!("@{}:bot:b-1", short_of(&key_of(&b)));
        let of_bots = || crate::actions::run(&engine, &a.peers, api::SENT_FILE, &bots, json!({ "cursor": 20, "n": api::BOT_SAID, "path": "/w/hero.png", "from": 0 }));
        assert!(of_bots().is_ok());
        let sent = b.asked.lock().unwrap().iter().rfind(|(m, _)| m == api::SENT_FILE).unwrap().1.clone();
        assert_eq!((&sent["params"]["key"], &sent["params"]["cursor"], &sent["params"]["n"], &sent["watching"]), (&json!("bot:b-1"), &json!(20), &json!(api::BOT_SAID), &json!(true)), "as you there, not as an agent");
        a.peers.0.lock().conns.get_mut(&key_of(&b)).unwrap().knows.retain(|w| w != peerproto::BOT_SAID);
        assert_eq!(of_bots().unwrap_err(), "Update Codealong on Mini to show the pictures in its bots' messages here.");

        a.peers.0.lock().conns.get_mut(&key_of(&b)).unwrap().knows.retain(|w| w != peerproto::SESSION_FILES);
        let before = b.asked.lock().unwrap().len();
        for (name, params) in [(api::SESSION_FILES, json!({})), (api::SESSION_FILE_STAT, json!({ "files": [] })), (api::SESSION_FOLDER_LIST, json!({})), (api::SENT_FILE, json!({ "path": "/w/a.png", "asked": true }))] {
            assert_eq!(ask(name, params).unwrap_err(), "Update Codealong on Mini to look through its sessions' files from here.", "{name}");
        }
        assert_eq!(b.asked.lock().unwrap().len(), before, "nothing went to the older Mac");
        assert!(ask(api::SENT_FILE, json!({ "path": "/w/a.png", "from": 0 })).is_ok());
        for m in [&a, &b] {
            let _ = std::fs::remove_dir_all(&m.dir);
        }
    }

    #[test]
    fn ledger_reports_are_reads_and_only_go_to_computers_that_know_them() {
        let a = device("Book", vec![]);
        let b = device("Mini", vec![]);
        join(&a, &b);
        link(&a, &b);
        let short = short_of(&key_of(&b)).to_string();
        let ask = || crate::actions::ask_device(&a.peers, codealong_peer::api::LEDGER_REPORT, &short, crate::actions::params::LedgerReport {
            days: 30, account: Some("atlas".into()), analytics: true,
        });
        let report: crate::analytics::DeviceReport = crate::actions::typed(ask().unwrap()).unwrap();
        assert_eq!(report.cost.total.calls, 0);
        assert_eq!(b.asked.lock().unwrap().last().unwrap().1["params"], json!({ "days": 30, "account": "atlas", "analytics": true }));
        a.peers.0.lock().conns.get_mut(&key_of(&b)).unwrap().knows.retain(|w| w != peerproto::LEDGER_REPORT);
        assert!(ask().unwrap_err().contains("Update Codealong on Mini"));
        assert_eq!(b.asked.lock().unwrap().iter().filter(|(method, _)| method == "ledger-report").count(), 1);
    }

    #[test]
    fn a_machines_heartbeat_is_asked_only_of_one_that_knows_to_answer() {
        use codealong_peer::api;
        let a = device("Book", vec![]);
        let b = device("Mini", vec![]);
        join(&a, &b);
        link(&a, &b);
        let short = short_of(&key_of(&b)).to_string();
        let ask = |name| crate::actions::ask_device(&a.peers, name, &short, json!({}));
        let beats: crate::pulse::Pulse = crate::actions::typed(ask(api::MACHINE_PULSE).unwrap()).unwrap();
        assert_eq!((beats.per_minute, beats.network), (3, Some(Default::default())));
        crate::actions::typed::<crate::pulse::Card>(ask(api::MACHINE_PULSE_CARD).unwrap()).unwrap();
        a.peers.0.lock().conns.get_mut(&key_of(&b)).unwrap().knows.retain(|w| w != peerproto::MACHINE_PULSE);
        let before = b.asked.lock().unwrap().len();
        for name in [api::MACHINE_PULSE, api::MACHINE_PULSE_CARD] {
            assert_eq!(ask(name).unwrap_err(), "Update Codealong on Mini to see its model calls here.");
        }
        assert_eq!(b.asked.lock().unwrap().len(), before, "nothing went to the older machine");
        for m in [&a, &b] {
            let _ = std::fs::remove_dir_all(&m.dir);
        }
    }

    #[test]
    fn linked_devices_serve_archived_sessions_on_demand_and_keep_older_replicas_searchable() {
        let mut mini_lane = lane("/mini/app", vec![
            session("claude:claude:live1", Status::Idle),
            Session { archived: true, title: "Fix billing webhooks".into(), last_activity: 5_000, ..session("claude:claude:arch1", Status::Stopped) },
            Session { archived: true, title: "Database failover notes".into(), last_activity: 4_000, ..session("claude:claude:arch2", Status::Stopped) },
        ]);
        mini_lane.project = "WorkOnMini".into();
        mini_lane.repo_slug = Some("acme/app".into());

        let mut book_lane = lane("/book/app", vec![]);
        book_lane.project = "Acme".into();
        book_lane.repo_slug = Some("acme/app".into());

        let a = device("Book", vec![book_lane]);
        let b = device("Mini", vec![mini_lane]);
        {
            let mut b_board = b.board.lock().unwrap();
            let pr: crate::model::PrItem = serde_json::from_value(json!({
                "key": "acme/app#42",
                "repoSlug": "acme/app",
                "repo": "app",
                "project": "WorkOnMini",
                "number": 42,
                "title": "Webhooks",
                "url": "https://github.com/acme/app/pull/42",
                "state": "open",
                "author": "sam",
                "mine": true,
                "reviewRequested": false,
                "head": "webhooks",
                "base": "main",
                "checks": { "passed": 1, "failed": 0, "pending": 0, "skipped": 0, "failing": [] },
                "merge": "clean",
                "additions": 1,
                "deletions": 0,
                "changedFiles": 1,
                "createdAt": 1,
                "updatedAt": 10,
                "mergedAt": null,
                "closedAt": null,
                "lanes": ["/mini/app"],
                "sessions": [{ "key": "claude:claude:arch1", "lane": "/mini/app" }]
            }))
            .expect("PR fixture");
            b_board.generated_at = 20;
            b_board.prs = vec![pr];
        }
        // Publish Book's board once so `repos_here` knows `acme/app` -> `Acme`.
        {
            let snap = a.board.lock().unwrap().clone();
            a.peers.publish(&snap);
        }
        join(&a, &b);
        link(&a, &b);
        let short_b = short_of(&key_of(&b)).to_string();
        until("mini feed with archived counts", || {
            let v = a.peers.view();
            v.devices.first().is_some_and(|d| d.archived_on_demand && d.archived_counts.get("Acme") == Some(&2))
        });

        // Live feed omits archived sessions while preserving PR link to the archived session.
        let view = a.peers.view();
        assert_eq!(view.lanes[0].sessions.iter().map(|s| s.key.as_str()).collect::<Vec<_>>(), [format!("@{short_b}:claude:claude:live1")]);
        let pr_keys: Vec<String> = view.pr_sessions.get("acme/app#42").cloned().unwrap_or_default().into_iter().map(|s| s.key).collect();
        assert_eq!(pr_keys, [format!("@{short_b}:claude:claude:arch1")]);

        // 1. Project-filtered search crosses `project_here` ("Acme" on Book -> "WorkOnMini" on Mini),
        //    and searching by the receiving Mac's displayed project name ("Acme") matches Mini's rows.
        let q = crate::archived::ArchivedQuery { project: Some("Acme".into()), query: Some("webhooks".into()), ..Default::default() };
        let pages = a.peers.archived_sessions(&q).unwrap();
        let merged = crate::archived::merge_query_pages(&q, pages);
        assert_eq!(merged.total, 1);
        assert_eq!(merged.items[0].session.key, format!("@{short_b}:claude:claude:arch1"));
        assert_eq!(merged.items[0].lane.project, "Acme");
        assert_eq!(merged.items[0].lane.device.as_ref().map(|d| d.short.as_str()), Some(short_b.as_str()));

        let by_local_project = crate::archived::ArchivedQuery { query: Some("Acme failover".into()), ..Default::default() };
        let merged_proj = crate::archived::merge_query_pages(&by_local_project, a.peers.archived_sessions(&by_local_project).unwrap());
        assert_eq!(merged_proj.items.iter().map(|e| e.session.key.as_str()).collect::<Vec<_>>(), [format!("@{short_b}:claude:claude:arch2")]);

        // 1b. Ranked search applies Book's `rank_project` ("Acme") before Mini truncates to limit=1.
        {
            let mut other_lane = lane("/mini/other", vec![
                Session { archived: true, title: "Fix billing webhooks".into(), last_activity: 9_000, ..session("claude:claude:other1", Status::Stopped) },
            ]);
            other_lane.project = "Unrelated".into();
            let mut b_board = b.board.lock().unwrap();
            b_board.lanes.push(other_lane);
            b_board.archived_rev = 4;
            let snap = b_board.clone();
            drop(b_board);
            b.peers.publish(&snap);
        }
        until("mini archived_rev propagates to DeviceView", || a.peers.view().devices.first().is_some_and(|d| d.archived_rev == 4));
        let ranked_q = crate::archived::ArchivedQuery {
            query: Some("webhooks".into()),
            rank_project: Some("Acme".into()),
            now: Some(10_000),
            limit: Some(1),
            ..Default::default()
        };
        let ranked = crate::archived::merge_query_pages(&ranked_q, a.peers.archived_sessions(&ranked_q).unwrap());
        assert_eq!(ranked.items[0].session.key, format!("@{short_b}:claude:claude:arch1"));

        // 2. Explicit remote key hydration resolves archived PR session on demand.
        let key_q = crate::archived::ArchivedQuery { keys: Some(vec![format!("@{short_b}:claude:claude:arch1")]), ..Default::default() };
        let hydrated = crate::archived::merge_query_pages(&key_q, a.peers.archived_sessions(&key_q).unwrap());
        assert_eq!(hydrated.items.len(), 1);
        assert_eq!(hydrated.items[0].session.title, "Fix billing webhooks");

        // 3. Devices filter excluding Mini skips querying it.
        let local_only = crate::archived::ArchivedQuery { devices: Some(vec!["local".into()]), ..Default::default() };
        assert!(a.peers.archived_sessions(&local_only).unwrap().is_empty());

        // 4. An older peer (cached replica with `archived_on_demand: false` and archived rows inline
        // in `replica.lanes`) remains searchable, honors device/lane filters, and caches its index.
        let old_key = "11223344556677889900aabbccddeeff11223344556677889900aabbccddeeff".to_string();
        let old_short = short_of(&old_key).to_string();
        {
            let mut old_lane = lane("/old/app", vec![
                Session { archived: true, title: "Legacy archive note".into(), last_activity: 6_000, ..session("claude:claude:legacy1", Status::Stopped) },
            ]);
            old_lane.repo_slug = Some("acme/app".into());
            old_lane.project = "OldProject".into();
            let mut st = a.peers.0.lock();
            st.linked.push(Linked { key: old_key.clone(), name: "OldMac".into(), linked_at: 1, via: "lan".into(), color: None, kind: None, tailnet: None, notify: None });
            st.replicas.insert(
                old_key.clone(),
                Cached { last_seen: 10, fed_at: 10, replica: Replica { lanes: vec![old_lane], archived_on_demand: false, ..Replica::default() }, ..Default::default() },
            );
        }
        // Excluded devices do not match or populate the legacy replica cache.
        assert!(a.peers.archived_sessions(&local_only).unwrap().is_empty());
        assert!(a.peers.0.lock().replicas[&old_key].archived_cache.is_none());
        let wrong_lane = crate::archived::ArchivedQuery { lane_ids: Some(vec![format!("@{old_short}:/other")]), ..Default::default() };
        assert!(a.peers.archived_sessions(&wrong_lane).unwrap().is_empty());

        let legacy_q = crate::archived::ArchivedQuery { project: Some("Acme".into()), query: Some("legacy".into()), ..Default::default() };
        let legacy_res = crate::archived::merge_query_pages(&legacy_q, a.peers.archived_sessions(&legacy_q).unwrap());
        assert_eq!(legacy_res.items.iter().map(|e| e.session.key.as_str()).collect::<Vec<_>>(), [format!("@{old_short}:claude:claude:legacy1")]);
        let cached_ptr = a.peers.0.lock().replicas[&old_key].archived_cache.as_ref().unwrap().index.as_ref().unwrap().clone();
        let _ = a.peers.archived_sessions(&legacy_q).unwrap();
        let cached_ptr2 = a.peers.0.lock().replicas[&old_key].archived_cache.as_ref().unwrap().index.as_ref().unwrap().clone();
        assert!(Arc::ptr_eq(&cached_ptr, &cached_ptr2), "unchanged legacy replica should reuse cached ArchivedIndex");

        // Changing `repos_here` via `publish` invalidates the cached replica archive index.
        {
            let mut book_board = a.board.lock().unwrap();
            book_board.lanes[0].project = "AcmeRenamed".into();
            let snap = book_board.clone();
            drop(book_board);
            a.peers.publish(&snap);
        }
        let renamed_q = crate::archived::ArchivedQuery { project: Some("AcmeRenamed".into()), query: Some("legacy".into()), ..Default::default() };
        let renamed_res = crate::archived::merge_query_pages(&renamed_q, a.peers.archived_sessions(&renamed_q).unwrap());
        assert_eq!(renamed_res.items.len(), 1);
        let cached_ptr3 = a.peers.0.lock().replicas[&old_key].archived_cache.as_ref().unwrap().index.as_ref().unwrap().clone();
        assert!(!Arc::ptr_eq(&cached_ptr, &cached_ptr3), "projects_gen bump must rebuild cached ArchivedIndex");

        for m in [&a, &b] {
            let _ = std::fs::remove_dir_all(&m.dir);
        }
    }

    #[test]
    fn remote_archived_rpc_propagates_peer_error_and_bounds_concurrency() {
        let dir_a = crate::fixtures::scratch("peers-arch-err-a");
        let dir_b = crate::fixtures::scratch("peers-arch-err-b");
        let fail_mode = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let in_flight = Arc::new(AtomicUsize::new(0));
        let max_seen = Arc::new(AtomicUsize::new(0));
        let gate = Arc::new((Mutex::new(false), Condvar::new()));

        let b_board = Arc::new(Mutex::new(Board {
            lanes: vec![lane("/mini/app", vec![Session { archived: true, title: "Slow archive".into(), last_activity: 1_000, ..session("claude:claude:s1", Status::Stopped) }])],
            ..Board::default()
        }));
        let a = device("Book", vec![]);
        let b = {
            let board = b_board.clone();
            let fail_mode = fail_mode.clone();
            let in_flight = in_flight.clone();
            let max_seen = max_seen.clone();
            let gate = gate.clone();
            let views = Arc::new(Mutex::new(Vec::new()));
            let v = views.clone();
            let hooks = Hooks {
                snapshot: Box::new(move || {
                    let mut b = board.lock().unwrap().clone();
                    let idx = crate::archived::ArchivedIndex::extract(&mut b);
                    (Arc::new(b), Arc::new(idx))
                }),
                answer: Box::new(move |method, _params, _watching| {
                    if method == codealong_peer::api::ARCHIVED_SESSIONS {
                        if fail_mode.load(Ordering::SeqCst) {
                            return Err("archive store unavailable".into());
                        }
                        let cur = in_flight.fetch_add(1, Ordering::SeqCst) + 1;
                        max_seen.fetch_max(cur, Ordering::SeqCst);
                        let (lock, cv) = &*gate;
                        let mut open = lock.lock().unwrap();
                        while !*open {
                            open = cv.wait(open).unwrap();
                        }
                        drop(open);
                        in_flight.fetch_sub(1, Ordering::SeqCst);
                        return Ok(serde_json::to_value(crate::archived::ArchivedPage::default()).unwrap());
                    }
                    Err("unexpected".into())
                }),
                emit: Box::new(move |view| v.lock().unwrap().push(view.clone())),
                side: Box::new(|_| {}),
            };
            let peers = Peers::with_key(dir_b.to_path_buf(), SecretKey::generate(), hooks);
            peers.configure(&DevicesCfg { enabled: true, name: "Mini".into(), remote_control: true, tailscale: false, iroh: false, ..Default::default() });
            peers.0.lock().my_user = Some("sam@example.com".into());
            Device { dir: dir_b.to_path_buf(), peers, board: b_board, views, asked: Arc::default(), sides: Arc::default() }
        };
        join(&a, &b);
        link(&a, &b);
        until("mini feed with archived count", || a.peers.view().devices.first().is_some_and(|d| d.archived_on_demand && d.archived_counts.values().sum::<usize>() == 1));

        // 1. Connected peer RPC error propagates as Err instead of being silently dropped.
        let q = crate::archived::ArchivedQuery::default();
        let err = a.peers.archived_sessions(&q).unwrap_err();
        assert!(err.contains("archive store unavailable"), "{err}");

        // 2. Concurrent archive RPC fan-out is bounded non-blockingly by ARCHIVED_RPC_MAX:
        //    at most ARCHIVED_RPC_MAX requests enter the peer while excess callers fail fast
        //    instead of parking socket RPC pool workers.
        fail_mode.store(false, Ordering::SeqCst);
        let handles: Vec<_> = (0..(ARCHIVED_RPC_MAX + 4))
            .map(|_| {
                let p = a.peers.clone();
                let q = q.clone();
                std::thread::spawn(move || p.archived_sessions(&q))
            })
            .collect();
        until("permit limit reached", || in_flight.load(Ordering::SeqCst) == ARCHIVED_RPC_MAX);
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(max_seen.load(Ordering::SeqCst), ARCHIVED_RPC_MAX);
        {
            let (lock, cv) = &*gate;
            *lock.lock().unwrap() = true;
            cv.notify_all();
        }
        let mut ok_count = 0;
        let mut busy_count = 0;
        for h in handles {
            match h.join().unwrap() {
                Ok(_) => ok_count += 1,
                Err(e) => {
                    assert!(e.contains("Too many archived searches"), "unexpected err: {e}");
                    busy_count += 1;
                }
            }
        }
        assert!(ok_count >= ARCHIVED_RPC_MAX && ok_count + busy_count == ARCHIVED_RPC_MAX + 4);

        // 3. Two-peer early failure holds per-peer capacity on the slow peer until completion
        //    so repeated failing batches cannot exceed ARCHIVED_RPC_MAX on the slow peer.
        let c_fail = {
            let board = Arc::new(Mutex::new(Board {
                lanes: vec![lane("/fail/app", vec![Session { archived: true, title: "Fail archive".into(), last_activity: 1_000, ..session("claude:claude:f1", Status::Stopped) }])],
                ..Board::default()
            }));
            let b_ref = board.clone();
            let views = Arc::new(Mutex::new(Vec::new()));
            let v = views.clone();
            let dir_c = crate::fixtures::scratch("peers-arch-err-c");
            let hooks = Hooks {
                snapshot: Box::new(move || {
                    let mut b = b_ref.lock().unwrap().clone();
                    let idx = crate::archived::ArchivedIndex::extract(&mut b);
                    (Arc::new(b), Arc::new(idx))
                }),
                answer: Box::new(|_, _, _| Err("fast peer error".into())),
                emit: Box::new(move |view| v.lock().unwrap().push(view.clone())),
                side: Box::new(|_| {}),
            };
            let peers = Peers::with_key(dir_c.to_path_buf(), SecretKey::generate(), hooks);
            peers.configure(&DevicesCfg { enabled: true, name: "FailMac".into(), remote_control: true, tailscale: false, iroh: false, ..Default::default() });
            peers.0.lock().my_user = Some("sam@example.com".into());
            Device { dir: dir_c.to_path_buf(), peers, board, views, asked: Arc::default(), sides: Arc::default() }
        };
        join(&a, &c_fail);
        link(&a, &c_fail);
        until("c_fail feed", || a.peers.view().devices.len() == 2 && a.peers.view().devices.iter().all(|d| d.archived_on_demand));
        {
            let (lock, _) = &*gate;
            *lock.lock().unwrap() = false;
        }
        in_flight.store(0, Ordering::SeqCst);
        max_seen.store(0, Ordering::SeqCst);
        let mut saw_fast_err = 0;
        let mut saw_busy_err = 0;
        for _ in 0..(ARCHIVED_RPC_MAX + 3) {
            let err = a.peers.archived_sessions(&q).unwrap_err();
            if err.contains("Too many archived searches") {
                saw_busy_err += 1;
            } else {
                assert!(err.contains("fast peer error"), "{err}");
                saw_fast_err += 1;
            }
        }
        assert_eq!(saw_fast_err, ARCHIVED_RPC_MAX);
        assert_eq!(saw_busy_err, 3);
        assert!(max_seen.load(Ordering::SeqCst) <= ARCHIVED_RPC_MAX);
        {
            let (lock, cv) = &*gate;
            *lock.lock().unwrap() = true;
            cv.notify_all();
        }
        until("slow peer replies drain abandoned slots", || {
            let st = a.peers.0.lock();
            st.archived_peer_in_flight.get(&key_of(&b)).copied().unwrap_or(0) == 0
        });

        // 4. Unlinking a peer while its connection remains open prevents sending archived RPCs to it.
        let b_key = key_of(&b);
        let before_reqs = b.peers.0.requests.load(Ordering::SeqCst);
        a.peers.unlink(&b_key).unwrap();
        assert!(a.peers.0.lock().conns.contains_key(&b_key), "unlink keeps connection open");
        let only_b = crate::archived::ArchivedQuery { devices: Some(vec![short_of(&b_key).into()]), ..Default::default() };
        assert!(a.peers.archived_sessions(&only_b).unwrap().is_empty());
        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(b.peers.0.requests.load(Ordering::SeqCst), before_reqs, "unlinked peer must receive zero archived RPCs");

        // 5. Real transport-enabling `configure` marks view_dirty again after blocking key/name
        //    setup completes so a pre-setup feeder flush cannot leave emitted views without `me.key`.
        let dir_cfg = a.dir.with_extension("cfg-dirty");
        let _ = std::fs::remove_dir_all(&dir_cfg);
        std::fs::create_dir_all(&dir_cfg).unwrap();
        let cfg_views: Arc<Mutex<Vec<DevicesView>>> = Arc::default();
        let flushed = Arc::new((Mutex::new(false), Condvar::new()));
        let cfg_views_e = cfg_views.clone();
        let flushed_e = flushed.clone();
        let fresh = Peers::new(
            dir_cfg.clone(),
            Hooks {
                snapshot: Box::new(|| (Arc::new(Board::default()), Arc::new(crate::archived::ArchivedIndex::default()))),
                answer: Box::new(|_, _, _| Ok(Value::Null)),
                emit: Box::new(move |v| {
                    cfg_views_e.lock().unwrap().push(v.clone());
                    if v.enabled && v.me.key.is_empty() {
                        let (l, cv) = &*flushed_e;
                        *l.lock().unwrap() = true;
                        cv.notify_all();
                    }
                }),
                side: Box::new(|_| {}),
            },
        );
        let generated_key = SecretKey::generate();
        let expected_hex = generated_key.public().to_string();
        let fresh_t = fresh.clone();
        let flushed_w = flushed.clone();
        let cfg_thread = std::thread::spawn(move || {
            fresh_t.configure_with(
                &DevicesCfg { enabled: true, tailscale: false, iroh: false, ..Default::default() },
                || "LoadedMac".into(),
                move || {
                    let (l, cv) = &*flushed_w;
                    let mut g = l.lock().unwrap();
                    while !*g {
                        g = cv.wait(g).unwrap();
                    }
                    Ok(generated_key)
                },
            );
        });
        until("post-setup view with me.key emitted", || {
            cfg_views.lock().unwrap().last().is_some_and(|v| v.me.key == expected_hex && v.me.name == "LoadedMac")
        });
        cfg_thread.join().unwrap();

        let _ = std::fs::remove_dir_all(&dir_cfg);
        let _ = std::fs::remove_dir_all(&c_fail.dir);
        let _ = std::fs::remove_dir_all(&dir_a);
        let _ = std::fs::remove_dir_all(&a.dir);
        let _ = std::fs::remove_dir_all(&b.dir);
    }

    #[test]
    fn session_watch_and_side_subscriptions_enforce_boundary_for_mac_and_allow_phone() {
        let mut work_s = session("claude:work:secret-1", Status::Working);
        work_s.account = "work".into();
        work_s.excerpt = Some("top secret work excerpt".into());
        let mut ok_s = session("claude:personal:ok-1", Status::Working);
        ok_s.account = "personal".into();
        let mut marker_s = session("claude:open:marker-1", Status::Working);
        marker_s.account = "open".into();
        let dir_host = std::env::temp_dir().join(format!("codealong-peers-watch-boundary-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir_host);
        std::fs::create_dir_all(&dir_host).unwrap();
        let mut work_lane = lane("/p/work", vec![work_s, ok_s, marker_s]);
        work_lane.detail = Some("sensitive lane detail".into());
        let host_board = Arc::new(Mutex::new(Board { lanes: vec![work_lane], ..Board::default() }));
        let hb = host_board.clone();
        let saw_registered_before_answer = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let saw_reg_c = saw_registered_before_answer.clone();
        let host_ref: Arc<OnceLock<Peers>> = Arc::default();
        let host_ref_c = host_ref.clone();
        let host = Peers::new(
            dir_host.clone(),
            Hooks {
                snapshot: Box::new(move || (Arc::new(hb.lock().unwrap().clone()), Arc::new(crate::archived::ArchivedIndex::default()))),
                answer: Box::new(move |method, params, _| {
                    if method == codealong_peer::api::SIDE_GET && params.get("key").and_then(Value::as_str) == Some("claude:personal:ok-1") {
                        if let Some(p) = host_ref_c.get() {
                            if p.0.lock().sides_asked.values().any(|s| s.contains("claude:personal:ok-1")) {
                                saw_reg_c.store(true, Ordering::SeqCst);
                            }
                        }
                    }
                    Ok(Value::Null)
                }),
                emit: Box::new(|_| {}),
                side: Box::new(|_| {}),
            },
        );
        let _ = host_ref.set(host.clone());
        host.0.set_key(SecretKey::generate());
        host.configure(&DevicesCfg { enabled: true, name: "Host".into(), remote_control: true, tailscale: false, iroh: false, ..Default::default() });
        let mut cfg = crate::config::Config::default();
        cfg.boundaries.push(crate::config::BoundaryCfg {
            name: "Work".into(),
            accounts: vec!["work".into()],
            ..Default::default()
        });
        *host.0.test_config.lock().unwrap() = Some(Ok(Arc::new(cfg.clone())));

        // Connect a restricted Mac client and a trusted Phone client to `host`.
        let connect_client = |label: &str, kind: &str, secret: &str| {
            let secret = secret.to_string();
            host.0.lock().codes.push((secret.clone(), now_ms() + LINK_CODE_FOR_MS));
            let code = Ticket { key: host.0.me.get().unwrap().key, secret }.encode();
            let cdir = dir_host.join(label);
            let client = codealong_peer::client::Client::new(cdir, SecretKey::generate(), label.into(), "0.1.0".into(), kind, Box::new(|| {}));
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            let dialer = TcpStream::connect(("127.0.0.1", l.local_addr().unwrap().port())).unwrap();
            let (accepted, _) = l.accept().unwrap();
            host.attach(Wire::tcp(accepted).unwrap(), Via::Test, false, None, None, None);
            assert_eq!(client.link_wire(&code, Wire::tcp(dialer).unwrap()).unwrap(), "Host");
            until("client feed", || client.devices().first().is_some_and(|d| d.online));
            let short = client.devices()[0].short.clone();
            (client, short)
        };
        let (mac, mac_short) = connect_client("mac", peerproto::MAC, "00112233445566778899");
        let (phone, phone_short) = connect_client("phone", peerproto::PHONE, "11223344556677889900");

        // 0a. Modern linked Mac (`Peers`, advertising `ARCHIVED`) receives `archived_on_demand`
        //     live feed with veiled boundary sessions and cleared lane detail.
        let modern_mac = device("ModernMac", vec![]);
        let host_hex = peerproto::key_hex(&host.0.me.get().unwrap().key);
        {
            let secret = "22334455667788990011".to_string();
            host.0.lock().codes.push((secret.clone(), now_ms() + LINK_CODE_FOR_MS));
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            let dialer = TcpStream::connect(("127.0.0.1", l.local_addr().unwrap().port())).unwrap();
            let (accepted, _) = l.accept().unwrap();
            host.attach(Wire::tcp(accepted).unwrap(), Via::Test, false, None, None, None);
            modern_mac.peers.attach(Wire::tcp(dialer).unwrap(), Via::Test, true, Some(host.0.me.get().unwrap().key), None, None);
            until("modern mac connected", || modern_mac.peers.0.lock().conns.contains_key(&host_hex));
            let tx = modern_mac.peers.0.lock().conns.get(&host_hex).unwrap().tx.clone();
            modern_mac.peers.0.lock().asking.insert(host_hex.clone());
            tx.send(Msg::LinkAsk { secret: Some(secret) }).unwrap();
        }
        until("modern mac archived_on_demand feed", || {
            modern_mac
                .peers
                .0
                .lock()
                .replicas
                .get(&host_hex)
                .is_some_and(|c| c.replica.archived_on_demand && !c.replica.lanes.is_empty())
        });
        {
            let st = modern_mac.peers.0.lock();
            let rep = &st.replicas.get(&host_hex).unwrap().replica;
            assert!(rep.archived_on_demand, "modern desktop peer must exercise ARCHIVED feed path");
            assert_eq!(rep.lanes[0].detail, None);
            let work = rep.lanes[0].sessions.iter().find(|s| s.key == "claude:work:secret-1").unwrap();
            assert_eq!(work.excerpt, None);
        }

        // 0b. Legacy Mac (`Client`, omitting `ARCHIVED`) receives veiled inline feed, while
        //     trusted Phone receives unveiled feed.
        until("mac feed lanes", || mac.with_feeds(|fs| fs.first().is_some_and(|(_, r)| !r.lanes.is_empty())));
        until("phone feed lanes", || phone.with_feeds(|fs| fs.first().is_some_and(|(_, r)| !r.lanes.is_empty())));
        let mac_lanes = mac.with_feeds(|fs| fs[0].1.lanes.clone());
        assert_eq!(mac_lanes[0].detail, None);
        let mac_work = mac_lanes[0].sessions.iter().find(|s| s.key == "claude:work:secret-1").unwrap();
        assert_eq!(mac_work.excerpt, None);
        let phone_lanes = phone.with_feeds(|fs| fs[0].1.lanes.clone());
        assert_eq!(phone_lanes[0].detail.as_deref(), Some("sensitive lane detail"));
        let phone_work = phone_lanes[0].sessions.iter().find(|s| s.key == "claude:work:secret-1").unwrap();
        assert_eq!(phone_work.excerpt.as_deref(), Some("top secret work excerpt"));

        // 0c. If a legacy Mac reconnects with `ARCHIVED` (new serial) while a legacy-only snapshot
        //     (without `snap.veiled`) is being built, `send_feeds` skips the replaced connection
        //     instead of sending unveiled live text via `unwrap_or(snap)`.
        {
            let mut st = State::default();
            let dev_key = "mac-reconn".to_string();
            st.linked.push(Linked { key: dev_key.clone(), name: "Mac".into(), linked_at: 1, via: "test".into(), color: None, kind: Some(peerproto::MAC.into()), tailnet: None, notify: None });
            let (tx, rx) = sync_channel::<Going>(4);
            let modern_knows: Vec<String> = peerproto::KNOWS.into_iter().map(String::from).collect();
            st.conns.insert(
                dev_key.clone(),
                Conn {
                    serial: 2,
                    dialed: false,
                    via: Via::Test,
                    peer_user: None,
                    addr: None,
                    tx: Out::new(tx, Closer::new(Arc::new(|| {}))),
                    close: Closer::new(Arc::new(|| {})),
                    name: "Mac".into(),
                    app: "0.40.0".into(),
                    kind: Some(peerproto::MAC.into()),
                    watching: HashSet::new(),
                    heard: true,
                    linked_there: true,
                    since: 1,
                    outbox: Outbox::for_device_trusted(&modern_knows, false),
                    knows: modern_knows,
                    fed_board: 0,
                    fed_at: None,
                },
            );
            let snap_legacy_only = peerfeed::snapshot_with_archived_for(
                &host_board.lock().unwrap(),
                &crate::archived::ArchivedIndex::default(),
                DeviceInfo { name: "Host".into(), app: APP.into(), remote_control: true, loading: false, prs_loading: false, shares: None, offload_only: false, load: None, queue: None },
                false,
                false,
                true,
                Some(&cfg),
            );
            send_feeds(&mut st, &snap_legacy_only, &[(dev_key.clone(), 1)], 1, Instant::now(), None);
            assert!(rx.try_recv().is_err(), "replaced connection serial must not receive snapshot built for old serial");
            assert_eq!(st.conns.get(&dev_key).unwrap().fed_board, 0, "skipped connection must remain behind so next pass builds veiled live feed");
        }

        // 1. Restricted Mac cannot watch protected session; trusted Phone can and receives streams.
        assert!(!mac.watch(&mac_short, &["claude:work:secret-1".to_string()]));
        assert!(phone.watch(&phone_short, &["claude:work:secret-1".to_string()]));
        host.stream(codealong_peer::api::Stream { key: "claude:work:secret-1".into(), text: "secret stream".into(), tool: None });
        until("phone gets protected stream", || phone.stream(&phone_short, "claude:work:secret-1").is_some_and(|s| s.text == "secret stream"));
        assert!(mac.stream(&mac_short, "claude:work:secret-1").is_none());

        // 2. Restricted Mac CAN watch non-boundary sessions, then stops receiving Msg::Stream once
        //    its account is added to the boundary group dynamically. Wait on an allowed marker
        //    stream in the same flush batch instead of a wall-clock sleep shorter than STREAM_EVERY.
        assert!(mac.watch(&mac_short, &["claude:personal:ok-1".to_string(), "claude:open:marker-1".to_string()]));
        host.stream(codealong_peer::api::Stream { key: "claude:personal:ok-1".into(), text: "before boundary".into(), tool: None });
        until("mac gets allowed stream", || mac.stream(&mac_short, "claude:personal:ok-1").is_some_and(|s| s.text == "before boundary"));
        cfg.boundaries[0].accounts.push("personal".into());
        *host.0.test_config.lock().unwrap() = Some(Ok(Arc::new(cfg.clone())));
        host.stream(codealong_peer::api::Stream { key: "claude:personal:ok-1".into(), text: "after boundary".into(), tool: None });
        host.stream(codealong_peer::api::Stream { key: "claude:open:marker-1".into(), text: "marker after boundary".into(), tool: None });
        until("marker stream flushed", || mac.stream(&mac_short, "claude:open:marker-1").is_some_and(|s| s.text == "marker after boundary"));
        assert_eq!(mac.stream(&mac_short, "claude:personal:ok-1").map(|s| s.text), Some("before boundary".into()));

        // 3. Restricted Mac calling SIDE_CLOSE on a protected session must NOT subscribe to sides_asked;
        //    authorized SIDE_GET registers BEFORE hooks.answer executes.
        cfg.boundaries[0].accounts.retain(|a| a == "work");
        *host.0.test_config.lock().unwrap() = Some(Ok(Arc::new(cfg)));
        let _ = mac.side_close(&mac_short, "claude:work:secret-1");
        let mac_key = host.0.lock().linked.iter().find(|l| !l.watches()).unwrap().key.clone();
        assert!(!host.0.lock().sides_asked.get(&mac_key).is_some_and(|s| s.contains("claude:work:secret-1")));
        let _ = mac.side_get(&mac_short, "claude:personal:ok-1");
        assert!(saw_registered_before_answer.load(Ordering::SeqCst), "authorized side subscription must register before handler runs");

        mac.stop();
        phone.stop();
        let _ = std::fs::remove_dir_all(&modern_mac.dir);
        let _ = std::fs::remove_dir_all(&dir_host);
    }

    #[test]
    fn reconnect_and_configure_retire_pending_and_archived_slots() {
        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        let arrived = Arc::new(AtomicUsize::new(0));
        let dir_b = std::env::temp_dir().join(format!("codealong-peers-recon-b-{}", std::process::id()));
        let dir_b2 = std::env::temp_dir().join(format!("codealong-peers-recon-b2-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir_b);
        let _ = std::fs::remove_dir_all(&dir_b2);
        std::fs::create_dir_all(&dir_b).unwrap();
        std::fs::create_dir_all(&dir_b2).unwrap();
        let mut b_board_val = Board {
            lanes: vec![lane("/p/b", vec![Session { archived: true, title: "Slow".into(), last_activity: 1_000, ..session("claude:claude:slow", Status::Stopped) }])],
            ..Board::default()
        };
        let b_idx = Arc::new(crate::archived::ArchivedIndex::extract(&mut b_board_val));
        let b_board = Arc::new(Mutex::new(b_board_val));
        let b_secret = SecretKey::generate();
        let make_b = |dir: PathBuf, secret: SecretKey| {
            let gate_b = gate.clone();
            let arr_b = arrived.clone();
            let bb = b_board.clone();
            let bi = b_idx.clone();
            let b_peers = Peers::new(
                dir.clone(),
                Hooks {
                    snapshot: Box::new(move || (Arc::new(bb.lock().unwrap().clone()), bi.clone())),
                    answer: Box::new(move |method, _, _| {
                        if method == codealong_peer::api::ARCHIVED_SESSIONS {
                            arr_b.fetch_add(1, Ordering::SeqCst);
                            let (l, cv) = &*gate_b;
                            let mut g = l.lock().unwrap();
                            while !*g { g = cv.wait(g).unwrap(); }
                            return Ok(serde_json::to_value(crate::archived::ArchivedPage::default()).unwrap());
                        }
                        Ok(Value::Null)
                    }),
                    emit: Box::new(|_| {}),
                    side: Box::new(|_| {}),
                },
            );
            b_peers.0.set_key(secret);
            b_peers.configure(&DevicesCfg { enabled: true, name: "Mini".into(), remote_control: true, tailscale: false, iroh: false, ..Default::default() });
            b_peers.0.lock().my_user = Some("sam@example.com".into());
            Device { peers: b_peers, board: b_board.clone(), views: Arc::default(), asked: Arc::default(), sides: Arc::default(), dir }
        };
        let b = make_b(dir_b, b_secret.clone());
        let a = device("Book", vec![]);
        join(&a, &b);
        link(&a, &b);
        until("b replica synced", || a.peers.0.lock().replicas.get(&key_of(&b)).is_some_and(|c| c.replica.archived_on_demand));

        // 1. Saturate ARCHIVED_RPC_MAX requests in flight, then attach a second connection with
        //    Mini's key while `b` keeps the old socket open so `a` deterministically hits the
        //    connection-replacement path (`retire_pending` -> "Mini reconnected.") before EOF.
        let _ = std::fs::copy(linked_path(&b.dir), linked_path(&dir_b2));
        let b2 = make_b(dir_b2, b_secret);
        let q = crate::archived::ArchivedQuery::default();
        let mut threads = Vec::new();
        for _ in 0..ARCHIVED_RPC_MAX {
            let p = a.peers.clone();
            let qc = q.clone();
            threads.push(std::thread::spawn(move || p.archived_sessions(&qc)));
        }
        until("all ARCHIVED_RPC_MAX in flight", || arrived.load(Ordering::SeqCst) == ARCHIVED_RPC_MAX);
        join(&a, &b2);
        for t in threads {
            let err = t.join().unwrap().unwrap_err();
            assert!(err.contains("reconnected"), "expected prompt reconnect failure: {err}");
        }
        assert!(a.peers.0.lock().pending.is_empty(), "pending entries must be retired on replacement");
        assert_eq!(a.peers.0.lock().archived_peer_in_flight.get(&key_of(&b)).copied().unwrap_or(0), 0);

        // Release gate and verify replacement connection serves archived_sessions cleanly.
        {
            let (l, cv) = &*gate;
            *l.lock().unwrap() = true;
            cv.notify_all();
        }
        assert!(a.peers.archived_sessions(&q).is_ok());

        // 2. Re-arm gate and verify `configure` drain retires pending requests immediately.
        {
            let (l, _) = &*gate;
            *l.lock().unwrap() = false;
        }
        arrived.store(0, Ordering::SeqCst);
        let p = a.peers.clone();
        let qc = q.clone();
        let t = std::thread::spawn(move || p.archived_sessions(&qc));
        until("1 request in flight before configure", || arrived.load(Ordering::SeqCst) == 1);
        a.peers.configure(&DevicesCfg { enabled: false, name: "Book".into(), ..Default::default() });
        let err = t.join().unwrap().unwrap_err();
        assert!(err.contains("changed here"), "expected configure drain failure: {err}");
        assert!(a.peers.0.lock().pending.is_empty());

        {
            let (l, cv) = &*gate;
            *l.lock().unwrap() = true;
            cv.notify_all();
        }
        let _ = std::fs::remove_dir_all(&a.dir);
        let _ = std::fs::remove_dir_all(&b.dir);
        let _ = std::fs::remove_dir_all(&b2.dir);
    }

    #[test]
    fn archived_peer_honors_prompt_sort_and_remapped_projects() {
        let mk_arch = |key: &str, title: &str, act: i64, prompt: i64| Session {
            archived: true,
            title: title.into(),
            last_activity: act,
            last_prompt_at: prompt,
            ..session(key, Status::Stopped)
        };
        let mut l1 = lane("/mini/n1", vec![mk_arch("claude:claude:s1", "Deploy alpha", 2_000, 2_000), mk_arch("claude:claude:s2", "Deploy beta", 3_000, 1_000), mk_arch("claude:claude:s3", "Deploy gamma", 1_000, 3_000)]);
        l1.project = "OldNorth".into();
        l1.repo_slug = Some("acme/n1".into());
        let mut l2 = lane("/mini/n2", vec![mk_arch("claude:claude:s4", "Deploy delta", 1_500, 1_500)]);
        l2.project = "OldEast".into();
        l2.repo_slug = Some("acme/n2".into());

        let mut b_board_val = Board { lanes: vec![l1, l2], ..Board::default() };
        let b_idx = Arc::new(crate::archived::ArchivedIndex::extract(&mut b_board_val));
        let b_board = Arc::new(Mutex::new(b_board_val));
        let dir_b = std::env::temp_dir().join(format!("codealong-peers-arch-b-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir_b);
        std::fs::create_dir_all(&dir_b).unwrap();
        let (bb, bi_snap, bi) = (b_board.clone(), b_idx.clone(), b_idx.clone());
        let b_peers = Peers::new(
            dir_b.clone(),
            Hooks {
                snapshot: Box::new(move || (Arc::new(bb.lock().unwrap().clone()), bi_snap.clone())),
                answer: Box::new(move |method, params, _| {
                    if method == codealong_peer::api::ARCHIVED_SESSIONS {
                        let q: crate::archived::ArchivedQuery = serde_json::from_value(params).unwrap();
                        return Ok(serde_json::to_value(bi.query(&q)).unwrap());
                    }
                    Ok(Value::Null)
                }),
                emit: Box::new(|_| {}),
                side: Box::new(|_| {}),
            },
        );
        b_peers.0.set_key(SecretKey::generate());
        b_peers.configure(&DevicesCfg { enabled: true, name: "Mini".into(), remote_control: true, tailscale: false, iroh: false, ..Default::default() });
        b_peers.0.lock().my_user = Some("sam@example.com".into());
        let b = Device { peers: b_peers, board: b_board, views: Arc::default(), asked: Arc::default(), sides: Arc::default(), dir: dir_b };
        let a = device("Book", vec![]);
        join(&a, &b);
        link(&a, &b);
        until("b synced", || a.peers.0.lock().replicas.get(&key_of(&b)).is_some_and(|c| c.replica.lanes.len() == 2));
        {
            let mut st = a.peers.0.lock();
            st.repos_here = HashMap::from([("acme/n1".into(), "Northwind".into()), ("acme/n2".into(), "Eastwind".into())]);
            st.projects_gen += 1;
        }
        // 1. Multi-page LastPromptAt ordering where activity (s2=3000, s1=2000, s3=1000) differs from
        //    prompt time (s3=3000, s1=2000, s2=1000).
        let q1 = crate::archived::ArchivedQuery {
            project: Some("Northwind".into()),
            sort_by: Some(crate::archived::ArchivedSort::LastPromptAt),
            limit: Some(1),
            ..Default::default()
        };
        let p1 = crate::archived::merge_query_pages(&q1, a.peers.archived_sessions(&q1).unwrap());
        assert_eq!(p1.total, 3);
        assert!(p1.items[0].session.key.ends_with(":s3"), "page 1 must pick highest last_prompt_at (s3): {:?}", p1.items);
        let q2 = crate::archived::ArchivedQuery { cursor: p1.next_cursor.clone(), ..q1.clone() };
        let p2 = crate::archived::merge_query_pages(&q2, a.peers.archived_sessions(&q2).unwrap());
        assert!(p2.items[0].session.key.ends_with(":s1"), "page 2 must pick s1: {:?}", p2.items);
        let q3 = crate::archived::ArchivedQuery { cursor: p2.next_cursor.clone(), ..q1 };
        let p3 = crate::archived::merge_query_pages(&q3, a.peers.archived_sessions(&q3).unwrap());
        assert!(p3.items[0].session.key.ends_with(":s2"), "page 3 must pick s2: {:?}", p3.items);

        // 2. Remapped project names match `Northwind alpha` and reject pre-remap `OldNorth`.
        let q_north_zero = crate::archived::ArchivedQuery { query: Some("Northwind alpha".into()), limit: Some(0), ..Default::default() };
        assert_eq!(crate::archived::merge_query_pages(&q_north_zero, a.peers.archived_sessions(&q_north_zero).unwrap()).total, 1);
        let q_north_full = crate::archived::ArchivedQuery { query: Some("Northwind alpha".into()), limit: Some(10), ..Default::default() };
        let p_nf = crate::archived::merge_query_pages(&q_north_full, a.peers.archived_sessions(&q_north_full).unwrap());
        assert_eq!((p_nf.total, p_nf.items.len()), (1, 1));
        for lim in [0usize, 10] {
            let q_old = crate::archived::ArchivedQuery { query: Some("OldNorth".into()), limit: Some(lim), ..Default::default() };
            let p_old = crate::archived::merge_query_pages(&q_old, a.peers.archived_sessions(&q_old).unwrap());
            assert_eq!(p_old.total, 0, "pre-remap OldNorth must not match at limit={lim}");
            assert!(p_old.items.is_empty());
        }

        let _ = std::fs::remove_dir_all(&a.dir);
        let _ = std::fs::remove_dir_all(&b.dir);
    }

    #[test]
    fn devices_log_rotates_once_it_reaches_its_limit() {
        let dir = crate::fixtures::scratch("devices-log-rotate");
        let path = dir.join("devices.log");
        append_device_log(&path, "first line\n", 20);
        append_device_log(&path, "second line\n", 20);
        assert!(!dir.join("devices.log.1").exists());
        append_device_log(&path, "third line\n", 20);
        assert_eq!(std::fs::read_to_string(dir.join("devices.log.1")).unwrap(), "first line\nsecond line\n");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "third line\n");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
