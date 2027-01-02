//! A device that only watches: it links with devices by their link codes, keeps each one's feed,
//! and asks them things (a page of a conversation, what a session waits on you for, and, where
//! remote control is on, to send a prompt, answer an approval or ask on the side), but has no
//! board to share and answers nothing but a Mac whose session listens with its ear (`hears`). The phone app (codealong-ios) runs one, and the engine's tests run one against
//! its peers.rs.
//!
//! It keeps what it knows in a folder of its own, in the shapes the Mac app uses for the same
//! things: `devices.json` for the devices it's linked with and `device-feeds.json` for what each
//! last said, so it shows the last feeds at once, before it has connected.
//!
//! Threads and channels, like the engine: `start` binds an iroh endpoint and keeps a connection to
//! each linked device, a thread reading and one writing for each; `stop` closes them all, as the
//! phone does when it goes to the background.

use std::collections::{HashMap, HashSet};
use std::io::{BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::Result;
use iroh::{PublicKey, SecretKey};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::api::{self, params};
use crate::calls::{CallAnswer, CallPlan, CallStands};
use crate::feed::Replica;
use crate::net::{Iroh, Ticket};
use crate::proto::{self, Msg, VERSION};
use crate::terminal;
use crate::wire::Wire;

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(15);
/// A connection with nothing coming in for this long is gone; the other device pings well within it.
const IDLE_TIMEOUT: Duration = Duration::from_secs(80);
const PING_EVERY: Duration = Duration::from_secs(25);
/// A linked device that didn't answer is dialed again after this, then twice as long each time
/// up to `DIAL_MAX`: a phone is open for minutes, so it can't wait as long as a Mac does.
const DIAL_FIRST: Duration = Duration::from_secs(2);
const DIAL_MAX: Duration = Duration::from_secs(60);
const LINK_WAIT: Duration = Duration::from_secs(20);
const SAVE_EVERY: Duration = Duration::from_secs(30);
/// How long a read may take, and a request that acts on a session, which can type into a
/// terminal or wait on the Codex app.
const READ_WAIT: Duration = Duration::from_secs(15);
/// Jev answers in a second or two, but the Mac may be busy.
const ROUTE_WAIT: Duration = Duration::from_secs(20);
const ACT_WAIT: Duration = Duration::from_secs(40);
/// How long a start is given, here and by a Mac's own engine (actions.rs): one in the Codex app
/// makes the thread (up to 20 s), finds the window that takes it (up to 18 s, and a new thread's
/// window took 13 s once, its MCP servers starting), and waits for that window's answer (up to
/// 12 s), as the engine's codex/ipc.rs `codex_start_turn` does.
pub const START_WAIT: Duration = Duration::from_secs(60);
/// How long being done with a session is given: removing a worktree its harness made can take
/// most of a minute there, as the engine's actions.rs waits for it.
const DONE_WAIT: Duration = Duration::from_secs(75);
/// How long archiving what a bot's ask offers is given: a worktree made for each session can go with
/// it, a repo's own teardown taking a minute or more.
const ARCHIVE_WAIT: Duration = Duration::from_secs(300);
/// How long a PR's detail, review or merge is given: each is GitHub requests on the Mac, one after
/// another (a merge and then its branch's deletion, a review after looking for your draft), each
/// allowed a minute there.
const PR_WAIT: Duration = Duration::from_secs(150);
/// How long having a session listen may take: its Mac answers once this device hears, which may
/// wait on you to allow the microphone, and the session, started for it maybe, has been told.
const LISTEN_WAIT: Duration = Duration::from_secs(150);
/// How long a call's voice may take to answer: its provider's own start, and the Mac's.
const CALL_WAIT: Duration = Duration::from_secs(45);
/// How long a Mac may take to say how a call stands, which it keeps back some seconds while nothing
/// changes.
const CALL_NOW_WAIT: Duration = Duration::from_secs(25);
/// How long an image is given to go one way or the other: a few megabytes, over whatever
/// connection the phone has.
const IMAGE_WAIT: Duration = Duration::from_secs(60);

/// The requests about a Mac's terminals, which only a Mac that says `proto::TERMINALS` is asked.
const TERMINAL_REQUESTS: [&str; 5] = [api::SESSION_TERMINALS, api::TERMINAL_WATCH, api::TERMINAL_INPUT, api::TERMINAL_OPEN, api::TERMINAL_RESIZE];

/// A device this one is linked with, as `devices.json` keeps it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Linked {
    /// The device key, as hex.
    pub key: String,
    pub name: String,
    pub linked_at: i64,
}

#[derive(Serialize, Deserialize, Default)]
struct LinkedFile {
    linked: Vec<Linked>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
struct Cached {
    last_seen: i64,
    replica: Replica,
}

/// A linked device, as an app shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub key: String,
    /// The first five bytes of its key, as hex: what its keys carry here (`feed::remote_key`).
    pub short: String,
    pub name: String,
    pub online: bool,
    /// When the connection opened.
    pub since: Option<i64>,
    /// When it last said anything.
    pub last_seen: Option<i64>,
    /// It takes prompts, answers and starts from the devices it's linked with.
    pub remote_control: bool,
    pub app: String,
    /// Its first scan hasn't finished.
    pub loading: bool,
    /// It has this device on its list too; false only when it forgot this one.
    pub linked_back: bool,
}

struct Conn {
    serial: u64,
    /// What the other device knows beyond version 1, from its hello.
    knows: Vec<String>,
    tx: Sender<Msg>,
    /// Ends the connection: its reader stops, so nothing more is taken from it.
    close: Arc<dyn Fn() + Send + Sync>,
    name: String,
    app: String,
    linked_there: bool,
    since: i64,
}

#[derive(Default)]
struct State {
    running: bool,
    linked: Vec<Linked>,
    replicas: HashMap<String, Cached>,
    conns: HashMap<String, Conn>,
    /// Requests waiting for an answer, by id: the device asked, and where its answer goes.
    pending: HashMap<u64, (String, Sender<std::result::Result<Value, String>>)>,
    /// Link codes in use: the device's key, and where its answer goes.
    linking: HashMap<String, Sender<std::result::Result<String, String>>>,
    /// Replies being written in sessions this device watches, by device key, then session key.
    streams: HashMap<String, HashMap<String, api::Stream>>,
    /// Side conversations of the sessions this device asked about, as each device last said, by
    /// device key.
    sides: HashMap<String, Sides>,
    /// The screens of the terminals this device watches (`terminal_watch`), by device key, then
    /// terminal id, kept from the frames each sends (`Msg::Terminal`).
    terminals: HashMap<String, HashMap<String, terminal::Screen>>,
    /// The listenings this device asked its Macs for and hasn't ended (`Client::listen`): it hears
    /// for these alone.
    lent: Vec<Lent>,
    /// Where each of them stands, as its Mac last said, by device key, then the listening's id.
    listenings: HashMap<String, HashMap<String, Listening>>,
    /// What each Mac last answered on being told where this device takes notifications
    /// (`Client::notices`), by device key, while it's connected.
    notices: HashMap<String, api::NotifyStands>,
    cache_dirty: bool,
}

impl State {
    /// Where `device` says its `listening`, of its session `session`, stands; none once it's over.
    fn stands(&mut self, device: &str, listening: String, session: String, glance: Option<Value>) {
        // The session may have gone on as a copy, under another key, which ending it names.
        if let Some(l) = self.lent.iter_mut().find(|l| l.device == device && l.listening == listening) {
            l.session = session.clone();
        }
        let theirs = self.listenings.entry(device.to_string()).or_default();
        match glance {
            Some(glance) => theirs.insert(listening.clone(), Listening { id: listening, session, glance }),
            None => theirs.remove(&listening),
        };
    }
}

/// This device's ear, lent for the listening of a session as it was asked for here (the engine's
/// farear.rs `Lent`).
struct Lent {
    /// The Mac's device key, and its session's key there now.
    device: String,
    session: String,
    /// The Mac's id for the listening, once it has asked for the ear; empty until then.
    listening: String,
    /// The connection it last asked on (`Conn::serial`): on one made since, that Mac takes nothing
    /// heard until it has asked again.
    on: u64,
}

/// Files the ear lent to `device` under its `listening`, as that Mac first asks for it, with the
/// key its session has there now: whether it was lent for it. Nothing else turns the microphone on.
fn bind(lent: &mut [Lent], device: &str, on: u64, listening: &str, session: &str) -> bool {
    let at = lent.iter().position(|l| l.device == device && l.listening == listening).or_else(|| lent.iter().position(|l| l.device == device && l.session == session && l.listening.is_empty()));
    let Some(l) = at.map(|at| &mut lent[at]) else { return false };
    (l.listening, l.on) = (listening.to_string(), on);
    if !session.is_empty() {
        l.session = session.to_string();
    }
    true
}

/// Where a listening this device hears for stands.
#[derive(Clone, Debug, PartialEq)]
pub struct Listening {
    /// The Mac's id for it, as it asked for the ear.
    pub id: String,
    /// The key its session has there now: one that goes on as a copy has another.
    pub session: String,
    /// As codealong-model's `listen::Glance` writes itself.
    pub glance: Value,
}

/// What a Mac asks of this device's ear, for a listening it asked that Mac for (`Client::listen`).
#[derive(Clone, Debug, PartialEq)]
pub enum EarAsk {
    /// Hear, and hand what's heard over (`Client::heard`): words likely to be said come with it.
    Start { listening: String, key: String, hints: Vec<String> },
    /// Stop once the last words heard are handed over, for good (`done`) or until asked again.
    Stop { listening: String, done: bool },
}

impl EarAsk {
    /// As the engine's actions.rs `params::EarStart` and `params::EarStop` write themselves.
    fn of(method: &str, params: &Value) -> Option<EarAsk> {
        let text = |key: &str| params.get(key).and_then(Value::as_str).map(String::from);
        let listening = text("listening").filter(|id| !id.is_empty())?;
        match method {
            api::EAR_START => {
                let hints = params.get("hints").and_then(Value::as_array).into_iter().flatten().filter_map(|h| h.as_str().map(String::from)).collect();
                Some(EarAsk::Start { listening, key: text("key").unwrap_or_default(), hints })
            }
            api::EAR_STOP => Some(EarAsk::Stop { listening, done: params.get("done").and_then(Value::as_bool).unwrap_or(false) }),
            _ => None,
        }
    }
}

/// This device's ear: does what the Mac, by its key, asks of it, or says why not.
type Hear = dyn Fn(&str, EarAsk) -> std::result::Result<(), String> + Send + Sync;

/// Where this device takes what the Mac, by its key, tells it (`api::NOTIFY_ME`): with no token when
/// it takes nothing any more, and none when there's nothing to say, as before you turned it on.
type NoticesAt = dyn Fn(&str) -> Option<params::NotifyMe> + Send + Sync;

/// High-water mark for a closed or stopped side conversation, by id. Compares the server's
/// monotonic `rev` when non-zero so stopping or unqueueing (which shrinks `turns`) never causes a
/// reopened follow-up with the same or fewer turns to be dropped as stale; falls back to
/// `turns.len()` for older peers that don't send `rev`.
#[derive(Clone, Copy, Default)]
struct SideStamp {
    turns: usize,
    rev: u64,
}

impl SideStamp {
    const FORGOTTEN: Self = Self { turns: usize::MAX, rev: u64::MAX };

    fn of(side: &api::Side) -> Self {
        Self { turns: side.turns.len(), rev: side.rev }
    }

    fn merge(prev: Option<Self>, next: Self) -> Self {
        let Some(prev) = prev else { return next };
        if prev.turns == usize::MAX {
            return Self::FORGOTTEN;
        }
        if prev.rev > 0 && next.rev > 0 {
            if next.rev >= prev.rev { next } else { prev }
        } else {
            Self { turns: prev.turns.max(next.turns), rev: prev.rev.max(next.rev) }
        }
    }

    fn covers(self, side: &api::Side) -> bool {
        if self.turns == usize::MAX {
            return true;
        }
        if self.rev > 0 && side.rev > 0 {
            side.rev <= self.rev
        } else {
            side.turns.len() <= self.turns
        }
    }
}

/// One device's side conversations, as it last said (`Msg::Side`) or was read: each session's
/// open one, and the ones closed while their copies answer. What it says comes from more than one
/// thread there (a copy's, a close), so what says less than it said before came late, and is
/// dropped, as the Mac's windows drop it (src/side.ts).
#[derive(Default)]
struct Sides {
    /// By session key.
    open: HashMap<String, api::Side>,
    /// By id.
    closing: HashMap<String, api::Side>,
    /// High-water mark of each conversation as it closed, and each closed one as it stopped
    /// answering, by id: one is open again only once it's asked again (or advances `rev`).
    closed_at: HashMap<String, SideStamp>,
    stopped_at: HashMap<String, SideStamp>,
    /// How often each session's were told of, so a read that answers after one was is dropped:
    /// what was told is newer.
    told: HashMap<String, u64>,
}

impl Sides {
    fn take(&mut self, side: api::Side) {
        let mark = SideStamp::of(&side);
        if side.closed {
            if self.stopped_at.get(&side.id).is_some_and(|m| m.covers(&side)) {
                return;
            }
            // Don't let an older buffered closing snapshot overwrite newer progress for this ID.
            if self.closing.get(&side.id).is_some_and(|c| c.rev > 0 && side.rev > 0 && side.rev < c.rev) {
                return;
            }
            // Open again with a question more (or newer revision) since.
            let open = self.open.get(&side.key).filter(|o| o.id == side.id);
            let open_newer = open.is_some_and(|o| if o.rev > 0 && side.rev > 0 { o.rev > side.rev } else { o.turns.len() > side.turns.len() });
            if open_newer {
                return;
            }
            if open.is_some() {
                self.open.remove(&side.key);
            }
            let next = SideStamp::merge(self.closed_at.get(&side.id).copied(), mark);
            self.closed_at.insert(side.id.clone(), next);
            if !side.running {
                let stopped = SideStamp::merge(self.stopped_at.get(&side.id).copied(), mark);
                self.stopped_at.insert(side.id.clone(), stopped);
            }
            self.closing.insert(side.id.clone(), side);
        } else if side.turns.is_empty() {
            self.open.remove(&side.key);
        } else if !self.closed_at.get(&side.id).is_some_and(|m| m.covers(&side)) {
            // Don't let a delayed `Msg::Side` (e.g. running rev 12) overwrite a newer cached
            // snapshot for the same ID (e.g. completed answer rev 13 from `side_get`).
            if self.open.get(&side.key).is_some_and(|o| o.id == side.id && o.rev > 0 && side.rev > 0 && side.rev < o.rev) {
                return;
            }
            // Asked again as it was read, one closed is the open one.
            self.closing.remove(&side.id);
            self.open.insert(side.key.clone(), side);
        }
    }

    /// Gone for good: what it says as it stops is dropped.
    fn forget(&mut self, id: &str) {
        self.closing.remove(id);
        self.stopped_at.insert(id.to_string(), SideStamp::FORGOTTEN);
    }

    fn told(&self, key: &str) -> u64 {
        self.told.get(key).copied().unwrap_or(0)
    }
}

struct Inner {
    secret: SecretKey,
    key: PublicKey,
    hex: String,
    name: String,
    app: String,
    /// `proto::PHONE` or `proto::TABLET`: Macs don't dial a device that only watches, or ask it to search.
    kind: String,
    dir: PathBuf,
    on_change: Box<dyn Fn() + Send + Sync>,
    st: Mutex<State>,
    /// Goes up with every stop, so the threads of an earlier start end.
    gen: AtomicU64,
    ids: AtomicU64,
    iroh: Mutex<Option<Arc<Iroh>>>,
    /// Held while an image goes to a Mac (`keep_image`): one at a time, since one whose answer
    /// doesn't come in time stays queued on its connection, and they'd pile up.
    sending_image: std::sync::Mutex<()>,
    /// This device's ear, once its app hands it one (`Client::hears`).
    ear: std::sync::OnceLock<Box<Hear>>,
    /// Where it takes notifications, once its app says how to ask (`Client::notices_at`).
    notices_at: std::sync::OnceLock<Box<NoticesAt>>,
    /// Held from asking that until the Mac has answered, so the last a Mac is told is how it is.
    telling_notices: std::sync::Mutex<()>,
}

#[derive(Clone)]
pub struct Client(Arc<Inner>);

impl Client {
    /// A client with this device's key, its name, app version and kind (`proto::PHONE` or
    /// `proto::TABLET`) as the other devices see them, keeping its files in `dir`. `on_change` is
    /// called, on some thread, whenever what `devices` and `with_feeds` give may have changed.
    pub fn new(dir: PathBuf, secret: SecretKey, name: String, app: String, kind: &str, on_change: Box<dyn Fn() + Send + Sync>) -> Client {
        let key = secret.public();
        let st = State { linked: load_linked(&dir), replicas: load_cache(&dir), ..Default::default() };
        Client(Arc::new(Inner { hex: proto::key_hex(&key), key, secret, name, app, kind: kind.to_string(), dir, on_change, st: Mutex::new(st), gen: AtomicU64::new(0), ids: AtomicU64::new(1), iroh: Mutex::new(None), sending_image: std::sync::Mutex::new(()), ear: std::sync::OnceLock::new(), notices_at: std::sync::OnceLock::new(), telling_notices: std::sync::Mutex::new(()) }))
    }

    /// Hands this device's ear to the listenings of its Macs' sessions it asks for (`listen`), and
    /// says so to the Macs it connects to from then. `ear` runs on a thread of its own, and its
    /// answer is the Mac's: a start is answered once it hears.
    pub fn hears(&self, ear: impl Fn(&str, EarAsk) -> std::result::Result<(), String> + Send + Sync + 'static) {
        let _ = self.0.ear.set(Box::new(ear));
    }

    /// Has session `key` on `device` listen as `ask` says (the engine's listen.rs `Ask`), with this
    /// device's ear. The ear is lent before the Mac is asked, which asks for it before it answers,
    /// and taken back if that doesn't start one. Answers the listening, as the engine's listen.rs
    /// `Listening` writes itself: `session` is its session's key there now.
    pub fn listen(&self, device: &str, key: &str, ask: Value) -> std::result::Result<Value, String> {
        let hex = self.linked_key(device)?;
        let take_back = || self.0.lock().lent.retain(|l| !(l.device == hex && l.session == key));
        take_back();
        self.0.lock().lent.push(Lent { device: hex.clone(), session: key.to_string(), listening: String::new(), on: 0 });
        let went = self.ask(device, api::SESSION_LISTEN, json!({ "key": key, "on": true, "ask": ask }), LISTEN_WAIT);
        match &went {
            Err(_) => take_back(),
            // Told of it, the session may have gone on as a copy, under another key.
            Ok(listening) => {
                let said = |k: &str| listening.get(k).and_then(Value::as_str).filter(|s| !s.is_empty());
                if let (Some(id), Some(session)) = (said("id"), said("session")) {
                    self.0.lock().lent.iter_mut().filter(|l| l.device == hex && l.listening == id).for_each(|l| l.session = session.to_string());
                }
            }
        }
        went
    }

    /// Lends this device's ear again for `listening` of session `key` on `device`, asked for before
    /// this client was made (the app was ended meanwhile) and not over there: that Mac asks for the
    /// ear once it's back, and is handed what it hasn't got.
    pub fn lend_again(&self, device: &str, key: &str, listening: &str) {
        let Ok(hex) = self.linked_key(device) else { return };
        let mut st = self.0.lock();
        if !listening.is_empty() && !st.lent.iter().any(|l| l.device == hex && l.listening == listening) {
            st.lent.push(Lent { device: hex, session: key.to_string(), listening: listening.to_string(), on: 0 });
        }
    }

    /// Ends `listening` of session `key` on `device`, or with it empty (its Mac never named it),
    /// whatever that session listens to. The ear is taken back first, whatever that Mac says or
    /// whether it can be asked.
    pub fn end_listening(&self, device: &str, key: &str, listening: &str) -> std::result::Result<Value, String> {
        let hex = self.linked_key(device)?;
        self.0.lock().lent.retain(|l| l.device != hex || if listening.is_empty() { l.session != key } else { l.listening != listening });
        self.ask(device, api::SESSION_LISTEN, json!({ "key": key, "on": false, "ask": {}, "listening": listening }), ACT_WAIT)
    }

    /// Has the Macs tell this device what asks you something there (`api::NOTIFY_ME`): each that can
    /// is told where as it connects, from then, by asking `at`, on a thread of its own.
    pub fn notices_at(&self, at: impl Fn(&str) -> Option<params::NotifyMe> + Send + Sync + 'static) {
        let _ = self.0.notices_at.set(Box::new(at));
    }

    /// Tells every Mac connected now again, what `notices_at` answers having changed: another token,
    /// or notifications turned on or off here.
    pub fn notices_changed(&self) {
        let here: Vec<String> = self.0.lock().conns.iter().filter(|(_, c)| c.linked_there).map(|(k, _)| k.clone()).collect();
        for key in here {
            tell_notices(&self.0, key);
        }
    }

    /// Whether `device` said as it connected that it can tell this one what asks you something there
    /// (`proto::PHONE_NOTICES`): not while it's away.
    pub fn gives_notices(&self, device: &str) -> bool {
        self.0.lock().conns.iter().any(|(key, c)| (key == device || short_of(key) == device) && c.knows.iter().any(|k| k == proto::PHONE_NOTICES))
    }

    /// Whether `device` tells this one what asks you something there, as it answered on this
    /// connection: none while it hasn't been told where, or is from before it could be.
    pub fn notices(&self, device: &str) -> Option<api::NotifyStands> {
        self.0.lock().notices.iter().find(|(key, _)| *key == device || short_of(key) == device).map(|(_, s)| s.clone())
    }

    /// The device key of `device`, a linked one's or its short id.
    fn linked_key(&self, device: &str) -> std::result::Result<String, String> {
        self.0.lock().linked.iter().find(|l| l.key == device || short_of(&l.key) == device).map(|l| l.key.clone()).ok_or_else(|| "That device isn't linked with this one any more.".into())
    }

    /// Whether `device` said as it connected that its sessions listen with a phone's ear
    /// (`proto::PHONE_EARS`), and lets this one ask: not while it's away.
    pub fn takes_ears(&self, device: &str) -> bool {
        self.0.lock().conns.iter().any(|(key, c)| (key == device || short_of(key) == device) && c.knows.iter().any(|k| k == proto::PHONE_EARS))
    }

    /// Whether `device` said as it connected that a phone can call its sessions (`proto::PHONE_CALLS`):
    /// not while it's away.
    pub fn takes_calls(&self, device: &str) -> bool {
        self.0.lock().conns.iter().any(|(key, c)| (key == device || short_of(key) == device) && c.knows.iter().any(|k| k == proto::PHONE_CALLS))
    }

    /// Who a call to `key` on `device`, a session's key there or `bot:<id>`, would be with, and on
    /// whose voice, or why there can't be one.
    pub fn call_plan(&self, device: &str, key: &str) -> std::result::Result<CallPlan, String> {
        read(self.ask(device, api::CALL_PLAN, of(params::Session { key: key.into() }), READ_WAIT)?)
    }

    /// Calls `key` on `device` with this device's WebRTC `offer`: the voice's answer to it.
    pub fn call(&self, device: &str, key: &str, offer: &str) -> std::result::Result<CallAnswer, String> {
        read(self.ask(device, api::CALL_START, of(params::CallStart { key: key.into(), offer: offer.into() }), CALL_WAIT)?)
    }

    /// How call `call` on `device` stands, once it's changed since `seen` or some seconds have gone
    /// by. That Mac takes being asked as this device being on the call still.
    pub fn call_now(&self, device: &str, call: &str, seen: u64) -> std::result::Result<CallStands, String> {
        read(self.ask(device, api::CALL_NOW, of(params::CallNow { call: call.into(), seen }), CALL_NOW_WAIT)?)
    }

    /// Whether `device`'s sessions and bots can be made Loud (`proto::HEARD`): not while it's away.
    pub fn takes_loud(&self, device: &str) -> bool {
        self.0.lock().conns.iter().any(|(key, c)| (key == device || short_of(key) == device) && c.knows.iter().any(|k| k == proto::HEARD))
    }

    /// Whether `device` takes your answers to what a PR asks you, and archives what a bot's ask offers,
    /// from here (`proto::PHONE_ASKS`): not while it's away.
    pub fn takes_asks(&self, device: &str) -> bool {
        self.0.lock().conns.iter().any(|(key, c)| (key == device || short_of(key) == device) && c.knows.iter().any(|k| k == proto::PHONE_ASKS))
    }

    /// Whether `device` merges the PR a bot's ask offers from here (`proto::PHONE_MERGES`): not while it's
    /// away.
    pub fn takes_merges(&self, device: &str) -> bool {
        self.0.lock().conns.iter().any(|(key, c)| (key == device || short_of(key) == device) && c.knows.iter().any(|k| k == proto::PHONE_MERGES))
    }

    /// Whether `device` can talk with you about everything that waits on you (`proto::QUEUE_TALK`): a
    /// call to `calls::QUEUE` there.
    pub fn talks_queue(&self, device: &str) -> bool {
        self.0.lock().conns.iter().any(|(key, c)| (key == device || short_of(key) == device) && c.knows.iter().any(|k| k == proto::QUEUE_TALK))
    }

    /// Stops something a talk with the queue on `device` is about to do, has it done now, or takes the
    /// talk to another row.
    pub fn call_queue(&self, device: &str, ask: params::CallQueue) -> std::result::Result<(), String> {
        self.ask(device, api::CALL_QUEUE, of(ask), READ_WAIT).map(|_| ())
    }

    /// Hangs up call `call` on `device`.
    pub fn end_call(&self, device: &str, call: &str) -> std::result::Result<(), String> {
        self.ask(device, api::CALL_END, of(params::CallEnd { call: call.into() }), READ_WAIT).map(|_| ())
    }

    /// Hands `device` what this device's ear heard for its `listening`, each an event as the
    /// engine's ear.rs `Event` writes itself, in order: whether it went. It doesn't for one the ear
    /// isn't lent for any more, nor on a connection made since that Mac last asked for it, which
    /// would drop it: it asks again once it's back.
    pub fn heard(&self, device: &str, listening: &str, events: Vec<Value>) -> bool {
        let st = self.0.lock();
        let conn = st.conns.iter().find(|(key, _)| *key == device || short_of(key) == device);
        conn.filter(|(key, c)| st.lent.iter().any(|l| l.device == **key && l.listening == listening && l.on == c.serial)).is_some_and(|(_, c)| c.tx.send(Msg::Ears(crate::ears::Ears::Heard { listening: listening.into(), events })).is_ok())
    }

    /// Where the listenings of `device`'s sessions that hear with this device's ear stand.
    pub fn listenings(&self, device: &str) -> Vec<Listening> {
        let st = self.0.lock();
        st.listenings.iter().find(|(key, _)| *key == device || short_of(key) == device).map(|(_, l)| l.values().cloned().collect()).unwrap_or_default()
    }

    /// This device's key, as hex.
    pub fn key(&self) -> String {
        self.0.hex.clone()
    }

    /// Binds this device's iroh endpoint and keeps a connection to each linked device, until `stop`.
    pub fn start(&self) -> Result<()> {
        let inner = &self.0;
        {
            let mut st = inner.lock();
            if st.running {
                return Ok(());
            }
            st.running = true;
        }
        let gen = inner.gen.load(Ordering::SeqCst);
        let iroh = match Iroh::start(inner.secret.clone()) {
            Ok(i) => Arc::new(i),
            Err(e) => {
                inner.lock().running = false;
                return Err(e);
            }
        };
        *inner.iroh.lock().unwrap_or_else(|e| e.into_inner()) = Some(iroh.clone());
        let i = inner.clone();
        std::thread::Builder::new().name("client-dialer".into()).spawn(move || dial_loop(i, iroh, gen))?;
        Ok(())
    }

    /// Closes every connection and the endpoint, and saves what it knows.
    pub fn stop(&self) {
        let inner = &self.0;
        inner.gen.fetch_add(1, Ordering::SeqCst);
        let closes: Vec<Arc<dyn Fn() + Send + Sync>> = {
            let mut st = inner.lock();
            st.running = false;
            let now = now_ms();
            let keys: Vec<String> = st.conns.keys().cloned().collect();
            for k in &keys {
                if let Some(c) = st.replicas.get_mut(k) {
                    c.last_seen = now;
                }
            }
            st.cache_dirty = true;
            // One that ends meanwhile says so to nobody.
            st.listenings.clear();
            st.notices.clear();
            st.conns.drain().map(|(_, c)| c.close).collect()
        };
        for close in closes {
            close();
        }
        if let Some(iroh) = inner.iroh.lock().unwrap_or_else(|e| e.into_inner()).take() {
            iroh.close();
        }
        inner.save_cache();
        inner.changed();
    }

    /// Links with the device whose link code this is: dials it through iroh and presents the
    /// code's secret. Returns the device's name.
    pub fn link(&self, code: &str) -> std::result::Result<String, String> {
        let t = Ticket::decode(code).map_err(|e| e.to_string())?;
        if let Some(name) = self.already_linked(&t)? {
            return Ok(name);
        }
        let iroh = self.0.iroh.lock().unwrap_or_else(|e| e.into_inner()).clone().ok_or("Codealong isn't connected yet; try again in a moment.")?;
        let wire = iroh.connect(t.key).map_err(|e| format!("Couldn't reach that device: {e:#}"))?;
        self.link_over(t, wire)
    }

    /// Links over a connection made some other way: a loopback one in a test, say.
    pub fn link_wire(&self, code: &str, wire: Wire) -> std::result::Result<String, String> {
        let t = Ticket::decode(code).map_err(|e| e.to_string())?;
        if let Some(name) = self.already_linked(&t)? {
            return Ok(name);
        }
        self.link_over(t, wire)
    }

    /// The device's name when a code for it would change nothing: it's linked here, and a live
    /// connection says it has this device too. Otherwise the code goes to it, since it may have
    /// forgotten this device (its list was edited, or this device's key changed).
    fn already_linked(&self, t: &Ticket) -> std::result::Result<Option<String>, String> {
        if t.key == self.0.key {
            return Err("That's this device's own key.".into());
        }
        let hex = proto::key_hex(&t.key);
        let st = self.0.lock();
        let both = st.linked.iter().any(|l| l.key == hex) && st.conns.get(&hex).is_some_and(|c| c.linked_there);
        Ok(both.then(|| self.0.name_of(&st, &hex)))
    }

    fn link_over(&self, t: Ticket, wire: Wire) -> std::result::Result<String, String> {
        let inner = &self.0;
        let hex = proto::key_hex(&t.key);
        let (tx, rx) = channel();
        {
            let mut st = inner.lock();
            st.running = true;
            st.linking.insert(hex.clone(), tx);
        }
        let (i, gen) = (inner.clone(), inner.gen.load(Ordering::SeqCst));
        std::thread::spawn(move || run(i, wire, t.key, Some(t.secret), gen));
        let got = rx.recv_timeout(LINK_WAIT).unwrap_or_else(|_| Err("The other device didn't answer in time.".into()));
        inner.lock().linking.remove(&hex);
        got
    }

    /// Runs a connection to a linked device made some other way: a TCP stream on the tailnet, or
    /// a loopback one in a test.
    pub fn connect_wire(&self, wire: Wire, key: PublicKey) {
        let inner = self.0.clone();
        inner.lock().running = true;
        let gen = inner.gen.load(Ordering::SeqCst);
        std::thread::spawn(move || run(inner, wire, key, None, gen));
    }

    /// Unlinks a device, here and, when it's connected, there.
    pub fn unlink(&self, key: &str) -> std::result::Result<(), String> {
        let inner = &self.0;
        let mut st = inner.lock();
        if !st.linked.iter().any(|l| l.key == key) {
            return Err("That device isn't linked.".into());
        }
        if let Some(c) = st.conns.get(key) {
            let _ = c.tx.send(Msg::Unlinked);
            let _ = c.tx.send(Msg::Standing { linked: false });
        }
        inner.forget(&mut st, key);
        drop(st);
        inner.changed();
        Ok(())
    }

    /// Asks a linked device, by its key or short id, to run a request, and waits for its answer.
    /// One that acts and isn't answered in time may still be done there, and says so, so that
    /// it isn't asked for twice.
    pub fn ask(&self, device: &str, method: &str, params: Value, timeout: Duration) -> std::result::Result<Value, String> {
        let acts = api::reach(method) == Some(api::Reach::Control);
        let inner = &self.0;
        let (id, rx, name) = {
            let mut st = inner.lock();
            let Some(key) = st.linked.iter().find(|l| l.key == device || short_of(&l.key) == device).map(|l| l.key.clone()) else {
                return Err("That device isn't linked with this one any more.".into());
            };
            let name = inner.name_of(&st, &key);
            let Some(conn) = st.conns.get(&key) else {
                return Err(format!("{name} isn't connected."));
            };
            if matches!(method, api::TODO_LIST | api::TODO_CHANGE) && !conn.knows.iter().any(|k| k == proto::TODO_LIST) {
                return Err(format!("Update Codealong on {name} to use Todos."));
            }
            if method == api::SENT_FILE && params.get("asset").is_some() && !conn.knows.iter().any(|k| k == proto::HTML_ASSETS) {
                return Err(format!("Update Codealong on {name} to load local files in HTML previews."));
            }
            let names_more = method == api::SENT_FILE && (params.get("entry").is_some() || params.get("asked").is_some());
            if (names_more || matches!(method, api::SESSION_FILES | api::SESSION_FILE_STAT | api::SESSION_FOLDER_LIST)) && !conn.knows.iter().any(|k| k == proto::SESSION_FILES) {
                return Err(format!("Update Codealong on {name} to look through its sessions' files from here."));
            }
            if method == api::SESSION_FOLDER_TREE && !conn.knows.iter().any(|k| k == proto::FOLDER_TREE) {
                return Err(format!("Update Codealong on {name} to look inside a folder's own folders from here."));
            }
            if TERMINAL_REQUESTS.contains(&method) && !conn.knows.iter().any(|k| k == proto::TERMINALS) {
                return Err(format!("Update Codealong on {name} to use its terminals from here."));
            }
            if method == api::SESSION_LISTEN && !conn.knows.iter().any(|k| k == proto::PHONE_EARS) {
                return Err(format!("Update Codealong on {name} to have its sessions listen from here."));
            }
            if method.starts_with("call-") && !conn.knows.iter().any(|k| k == proto::PHONE_CALLS) {
                return Err(format!("Update Codealong on {name} to talk with its sessions from here."));
            }
            let tx = conn.tx.clone();
            let id = inner.ids.fetch_add(1, Ordering::SeqCst);
            let (s, r) = channel();
            st.pending.insert(id, (key, s));
            let _ = tx.send(Msg::Req { id, method: method.to_string(), params });
            (id, r, name)
        };
        match rx.recv_timeout(timeout) {
            Ok(r) => r,
            Err(_) => {
                inner.lock().pending.remove(&id);
                Err(if acts { format!("{name} didn't answer in time, so it may still have done it: look before you ask again.") } else { format!("{name} didn't answer in time.") })
            }
        }
    }

    /// The device's todos, read when the phone shows them.
    pub fn todo_list(&self, device: &str, done: bool) -> std::result::Result<Vec<api::TodoCard>, String> {
        read(self.ask(device, api::TODO_LIST, of(params::TodoList { done }), READ_WAIT)?)
    }

    pub fn todo_change(&self, device: &str, change: params::TodoChange) -> std::result::Result<(), String> {
        self.ask(device, api::TODO_CHANGE, of(change), ACT_WAIT).map(|_| ())
    }

    /// A page of a session's conversation on `device`, back from `before` (from the newest when
    /// none). `key` is the session's key there.
    pub fn page(&self, device: &str, key: &str, before: Option<u64>) -> std::result::Result<api::Page, String> {
        read(self.ask(device, api::SESSION_PAGE, of(params::Page { key: key.into(), before }), READ_WAIT)?)
    }

    /// Sessions on `device` whose prompts and replies have every word. Keys are the device's own.
    pub fn search(&self, device: &str, words: &[String]) -> std::result::Result<api::Found, String> {
        read(self.ask(device, api::SEARCH, of(params::Search { words: words.to_vec(), limit: None }), READ_WAIT)?)
    }

    /// Where `text` goes on `device`'s board, as its quick panel would suggest (`api::Route`), in
    /// `project` (its name there; empty for all). Session keys and lane ids are the device's own.
    pub fn route(&self, device: &str, project: &str, text: &str) -> std::result::Result<api::Route, String> {
        read(self.ask(device, api::ROUTE, of(params::Route { project: project.into(), text: text.into() }), ROUTE_WAIT)?)
    }

    /// What a session on `device` said and did after `after`.
    pub fn newer(&self, device: &str, key: &str, after: u64) -> std::result::Result<api::Page, String> {
        read(self.ask(device, api::SESSION_NEWER, of(params::Newer { key: key.into(), after }), READ_WAIT)?)
    }

    /// What a session on `device` waits on you to allow, when it's a tool call it can answer.
    pub fn pending(&self, device: &str, key: &str) -> std::result::Result<Option<api::Pending>, String> {
        read(self.ask(device, api::SESSION_PENDING, of(params::Session { key: key.into() }), READ_WAIT)?)
    }

    /// Answers what a session on `device` waits on, if it's still call `answer.id`: allows or
    /// denies it, answers the questions it asks (`answers`), or denies it saying what to do
    /// instead (`message`). `key` is the session's key there. Says how it went.
    pub fn answer(&self, device: &str, key: &str, answer: params::Answer) -> std::result::Result<String, String> {
        read(self.ask(device, api::SESSION_ANSWER, of(params::Answer { key: key.into(), ..answer }), ACT_WAIT)?)
    }

    /// Sends a session on `device` a prompt, where it runs there; with `now`, into the turn it's
    /// taking at once (one whose feed says `steerable`).
    pub fn send(&self, device: &str, key: &str, text: &str, now: bool) -> std::result::Result<api::Sent, String> {
        read(self.ask(device, api::SESSION_SEND, of(params::Send { key: key.into(), text: text.into(), now, ..Default::default() }), ACT_WAIT)?)
    }

    /// How a message sent to a session on `device` would reach it, or None for one Codealong runs
    /// there.
    pub fn way(&self, device: &str, key: &str) -> std::result::Result<Option<api::Way>, String> {
        read(self.ask(device, api::SESSION_WAY, of(params::Session { key: key.into() }), READ_WAIT)?)
    }

    /// Goes on with a session on `device` that isn't running, where `resume` says, on `prompt`
    /// when it isn't empty. Says how it went, as a send does.
    pub fn resume(&self, device: &str, key: &str, resume: api::ResumeIn, prompt: &str) -> std::result::Result<api::Sent, String> {
        read(self.ask(device, api::SESSION_RESUME, of(params::Resume { key: key.into(), resume, prompt: prompt.into(), ..Default::default() }), ACT_WAIT)?)
    }

    /// Switches a running session on `device` to another of its account's models, for it alone.
    /// Says what happened.
    pub fn switch_model(&self, device: &str, key: &str, model: &str) -> std::result::Result<String, String> {
        read(self.ask(device, api::SESSION_MODEL, of(params::Model { key: key.into(), model: model.into() }), ACT_WAIT)?)
    }

    /// Switches a running session on `device` to another of its account's effort levels, for it
    /// alone. Says what happened.
    pub fn switch_effort(&self, device: &str, key: &str, effort: &str) -> std::result::Result<String, String> {
        read(self.ask(device, api::SESSION_EFFORT, of(params::Effort { key: key.into(), effort: effort.into() }), ACT_WAIT)?)
    }

    /// Switches a session `device` runs itself to another of the modes its agent offers, by its
    /// id, for it alone. Says what happened, and the mode it's in now.
    pub fn switch_mode(&self, device: &str, key: &str, mode: &str) -> std::result::Result<api::ModeSwitched, String> {
        read(self.ask(device, api::SESSION_MODE, of(params::Mode { key: key.into(), mode: mode.into() }), ACT_WAIT)?)
    }

    /// Turns Codealong's automatic acceptance of tool-call permission requests on or off for a
    /// hosted session on `device`. Says what happened.
    pub fn set_accept_all(&self, device: &str, key: &str, on: bool) -> std::result::Result<String, String> {
        read(self.ask(device, api::SESSION_ACCEPT_ALL, of(params::AcceptAll { key: key.into(), on }), ACT_WAIT)?)
    }

    /// Names a session on `device` where its harness keeps its name.
    pub fn rename(&self, device: &str, key: &str, name: &str) -> std::result::Result<(), String> {
        self.ask(device, api::SESSION_RENAME, of(params::Rename { key: key.into(), name: name.into() }), ACT_WAIT).map(|_| ())
    }

    pub fn archive(&self, device: &str, key: &str, archived: bool) -> std::result::Result<(), String> {
        self.ask(device, api::SESSION_ARCHIVE, of(params::Archive { key: key.into(), archived }), ACT_WAIT).map(|_| ())
    }

    /// Marks sessions on `device` seen, so Your turn clears there and everywhere else.
    pub fn mark_seen(&self, device: &str, keys: &[String]) -> std::result::Result<(), String> {
        self.ask(device, api::MARK_SEEN, of(params::Keys { keys: keys.to_vec() }), ACT_WAIT).map(|_| ())
    }

    /// Marks sessions on `device` unread, so each is Your turn again there and everywhere else
    /// until it's seen or prompted.
    pub fn mark_unread(&self, device: &str, keys: &[String]) -> std::result::Result<(), String> {
        self.ask(device, api::MARK_UNREAD, of(params::Keys { keys: keys.to_vec() }), ACT_WAIT).map(|_| ())
    }

    /// Snoozes sessions on `device` until `until` (ms since the epoch), or wakes them with none:
    /// each leaves Needs you and Your turn there and everywhere else until then.
    pub fn snooze(&self, device: &str, keys: &[String], until: Option<i64>) -> std::result::Result<(), String> {
        self.ask(device, api::SESSION_SNOOZE, of(params::Snooze { keys: keys.to_vec(), until, ..Default::default() }), ACT_WAIT).map(|_| ())
    }

    /// Quiets sessions on `device`, or makes them heard again: a quiet one's turns don't wait on
    /// you there or anywhere else, and it waits on you only when it needs you.
    pub fn quiet(&self, device: &str, keys: &[String], quiet: bool) -> std::result::Result<(), String> {
        self.ask(device, api::SESSION_QUIET, of(params::Quiet { keys: keys.to_vec(), quiet }), ACT_WAIT).map(|_| ())
    }

    /// Moves sessions on `device` to the top of what waits on you, or back to their places: every
    /// queue there and everywhere else goes to them first, until you take them up.
    pub fn raise(&self, device: &str, keys: &[String], raised: bool) -> std::result::Result<(), String> {
        self.ask(device, api::SESSION_RAISE, of(params::Raise { keys: keys.to_vec(), raised, ..Default::default() }), ACT_WAIT).map(|_| ())
    }

    /// Says the work of sessions on `device` is urgent, or clears it: each goes ahead of the rest
    /// every time it waits on you, there and everywhere else, until its work is finished.
    pub fn urgent(&self, device: &str, keys: &[String], urgent: bool) -> std::result::Result<(), String> {
        self.ask(device, api::SESSION_URGENT, of(params::Urgent { keys: keys.to_vec(), urgent }), ACT_WAIT).map(|_| ())
    }

    /// Makes sessions on `device` Loud, or takes that off: each goes ahead every time it waits on
    /// you, there and everywhere else, until you say otherwise.
    pub fn loud(&self, device: &str, keys: &[String], loud: bool) -> std::result::Result<(), String> {
        self.ask(device, api::SESSION_LOUD, of(params::Loud { keys: keys.to_vec(), loud }), ACT_WAIT).map(|_| ())
    }

    /// Pins sessions on `device` at the top of its pinned ones, or unpins them: the Sessions view
    /// there lists them first, and the devices it tells list them as pinned.
    pub fn pin(&self, device: &str, keys: &[String], pinned: bool) -> std::result::Result<(), String> {
        self.ask(device, api::SESSION_PIN, of(params::Pin { keys: keys.to_vec(), pinned }), ACT_WAIT).map(|_| ())
    }

    /// A PR's description, reviews, comments and changed files, as `device`'s `gh` reads them
    /// from GitHub: two GitHub requests there, so it's given as long as an act.
    pub fn pr_detail(&self, device: &str, repo: &str, number: u64) -> std::result::Result<crate::pr::Detail, String> {
        read(self.ask(device, api::PR_DETAIL, of(params::Pr { repo: repo.into(), number }), PR_WAIT)?)
    }

    /// What a PR's merge box offers you, as `device`'s `gh` reads it.
    pub fn pr_merge_box(&self, device: &str, repo: &str, number: u64) -> std::result::Result<crate::pr::MergeBox, String> {
        read(self.ask(device, api::PR_MERGE_BOX, of(params::Pr { repo: repo.into(), number }), ACT_WAIT)?)
    }

    /// Reviews a PR as you on GitHub, through `device`'s `gh`. `draft` is the stamp of the draft
    /// review shown with it (`pr::Draft::stamp`), none for none shown. Only a Mac that checks it
    /// (`proto::PR_DRAFTS`) is asked: one from before would submit any draft of yours unseen.
    pub fn pr_review(&self, device: &str, repo: &str, number: u64, verdict: crate::pr::Verdict, body: &str, draft: Option<&str>) -> std::result::Result<crate::pr::Reviewed, String> {
        let hex = self.key_of(device).ok_or("That device isn't linked.")?;
        let checks = self.0.lock().conns.get(&hex).map(|c| (c.name.clone(), c.knows.iter().any(|k| k == proto::PR_DRAFTS)));
        if let Some((name, false)) = checks {
            return Err(format!("Update Codealong on {name} to review from here: its version would submit a draft review of yours without checking it's the one shown."));
        }
        let asked = self.ask(device, api::PR_REVIEW, of(params::PrReview { repo: repo.into(), number, verdict, body: body.into(), draft: draft.map(String::from) }), PR_WAIT)?;
        // Macs before the draft was said answer the time the board showed it.
        Ok(serde_json::from_value(asked).unwrap_or_default())
    }

    /// Posts `text`, your answers to `questions` that `pr` (`owner/name#12`) asks you, as your comment
    /// on it through `device`'s `gh`, and puts them away there.
    pub fn pr_answer(&self, device: &str, pr: &str, questions: &[String], text: &str) -> std::result::Result<(), String> {
        self.taken(device, proto::PHONE_ASKS, "to answer what a pull request asks from here")?;
        self.ask(device, api::PR_ANSWER, of(params::PrAnswer { pr: pr.into(), questions: questions.to_vec(), text: text.into() }), PR_WAIT).map(|_| ())
    }

    /// Puts `questions` that `pr` asks you away on `device`, telling nobody.
    pub fn pr_questions_away(&self, device: &str, pr: &str, questions: &[String]) -> std::result::Result<(), String> {
        self.taken(device, proto::PHONE_ASKS, "to put a pull request's questions away from here")?;
        self.ask(device, api::PR_QUESTIONS_AWAY, of(params::PrQuestionsAway { pr: pr.into(), questions: questions.to_vec() }), ACT_WAIT).map(|_| ())
    }

    /// Why a connected `device` isn't asked what takes `word`: it's from before. One that's away or not
    /// linked is left to `ask` to say so.
    fn taken(&self, device: &str, word: &str, to: &str) -> std::result::Result<(), String> {
        let st = self.0.lock();
        match st.conns.iter().find(|(key, _)| *key == device || short_of(key) == device) {
            Some((_, c)) if !c.knows.iter().any(|k| k == word) => Err(format!("Update Codealong on {} {to}.", c.name)),
            _ => Ok(()),
        }
    }

    /// Does what a PR's merge box does, as you on GitHub, through `device`'s `gh`.
    pub fn pr_merge(&self, device: &str, repo: &str, number: u64, id: &str, op: crate::pr::Op) -> std::result::Result<crate::pr::Merged, String> {
        read(self.ask(device, api::PR_MERGE, of(params::PrMerge { repo: repo.into(), number, id: id.into(), op }), PR_WAIT)?)
    }

    /// Keeps an image on `device` for a prompt to it (`api::IMAGE_KEEP`): how the prompt refers
    /// to it.
    pub fn keep_image(&self, device: &str, name: &str, bytes: &[u8]) -> std::result::Result<api::Kept, String> {
        // Refused here: one past the line's length would close the connection, and with it
        // everything else under way on it.
        if bytes.len() > api::IMAGE_MAX_BYTES {
            return Err(format!("That image is over {} MB.", api::IMAGE_MAX_BYTES / (1024 * 1024)));
        }
        let _one_at_a_time = self.0.sending_image.lock().unwrap_or_else(|e| e.into_inner());
        read(self.ask(device, api::IMAGE_KEEP, of(params::Keep { name: name.into(), data: data_encoding::BASE64.encode(bytes) }), IMAGE_WAIT)?)
    }

    /// An image a prompt on `device` refers to (`images/<hash>.<ext>`): its bytes.
    pub fn read_image(&self, device: &str, path: &str) -> std::result::Result<Vec<u8>, String> {
        let image: api::Image = read(self.ask(device, api::IMAGE_READ, of(params::ImageRead { path: path.into() }), IMAGE_WAIT)?)?;
        data_encoding::BASE64.decode(image.data.as_bytes()).map_err(|_| "The image didn't arrive whole.".to_string())
    }

    /// A part of a file a session's agent on `device` handed you (`api::SENT_FILE`): its bytes, and
    /// the part as `device` answered it, for how big the file is and when it changed.
    pub fn sent_file(&self, device: &str, file: &params::SentFile) -> std::result::Result<(Vec<u8>, api::FilePart), String> {
        let part: api::FilePart = read(self.ask(device, api::SENT_FILE, of(file), IMAGE_WAIT)?)?;
        let bytes = data_encoding::BASE64.decode(part.data.as_bytes()).map_err(|_| "The file didn't arrive whole.".to_string())?;
        Ok((bytes, part))
    }

    /// Snoozes your review of PRs on `device` (`owner/name#number`) until `until`, or wakes it.
    pub fn pr_snooze(&self, device: &str, keys: &[String], until: Option<i64>) -> std::result::Result<(), String> {
        self.ask(device, api::PR_SNOOZE, of(params::Snooze { keys: keys.to_vec(), until, ..Default::default() }), ACT_WAIT).map(|_| ())
    }

    /// Where each of `device`'s accounts can start a session, and the models it can ask for.
    pub fn start_options(&self, device: &str) -> std::result::Result<api::StartOptions, String> {
        read(self.ask(device, api::START_OPTIONS, json!({}), READ_WAIT)?)
    }

    /// Starts a session on `device`, in one of its worktrees (`spec.lane_id`, its own id there).
    pub fn start_session(&self, device: &str, spec: &api::StartSpec) -> std::result::Result<api::Started, String> {
        read(self.ask(device, api::START, of(params::Start { spec: spec.clone() }), START_WAIT)?)
    }

    /// Forks a session on `device` into a copy that goes on without a window there, on `prompt`
    /// when it isn't empty.
    pub fn fork(&self, device: &str, key: &str, prompt: &str) -> std::result::Result<api::Started, String> {
        read(self.ask(device, api::SESSION_FORK, of(params::Fork { key: key.into(), prompt: prompt.into(), side: None, point: None }), ACT_WAIT)?)
    }

    /// Done with a session on `device`: it ends as far as that Mac can end it, and is marked seen
    /// and archived there. Work under way holds it (`done` false, `message` says what) unless
    /// `stop` ends that too. Macs before 2026-10-07 refuse it as a request they don't know.
    pub fn done(&self, device: &str, key: &str, stop: bool) -> std::result::Result<api::Done, String> {
        read(self.ask(device, api::SESSION_DONE, of(params::Done { key: key.into(), stop, ..Default::default() }), DONE_WAIT)?)
    }

    /// Asks `device` to send the replies of these sessions (keys there) as they're written, in
    /// place of any it sent before; none stops them. Also reads where each stands now, since
    /// only what's written from here on is sent. Says false when the device doesn't know how.
    pub fn watch(&self, device: &str, keys: &[String]) -> bool {
        let Some(hex) = self.key_of(device) else { return false };
        let knows = self.0.lock().conns.get(&hex).is_some_and(|c| c.knows.iter().any(|k| k == proto::WATCH));
        if !knows {
            return false;
        }
        if self.ask(&hex, api::SESSION_WATCH, of(params::Keys { keys: keys.to_vec() }), READ_WAIT).is_err() {
            return false;
        }
        for key in keys {
            if let Ok(Some(s)) = self.ask(&hex, api::SESSION_STREAM, of(params::Session { key: key.clone() }), READ_WAIT).and_then(read::<Option<api::Stream>>) {
                let mut st = self.0.lock();
                if !(s.text.is_empty() && s.tool.is_none()) {
                    st.streams.entry(hex.clone()).or_default().insert(key.clone(), s);
                }
            }
        }
        self.0.changed();
        true
    }

    /// The reply a watched session on `device` is writing, if it is.
    pub fn stream(&self, device: &str, key: &str) -> Option<api::Stream> {
        let hex = self.key_of(device)?;
        self.0.lock().streams.get(&hex).and_then(|m| m.get(key)).cloned()
    }

    /// Whether `device` answers the requests about its terminals (`proto::TERMINALS`), as far as
    /// its connection says: false while it isn't connected.
    pub fn knows_terminals(&self, device: &str) -> bool {
        let Some(hex) = self.key_of(device) else { return false };
        self.0.lock().conns.get(&hex).is_some_and(|c| c.knows.iter().any(|k| k == proto::TERMINALS))
    }

    /// The terminals of Codealong's own under a session on `device` (`key` there).
    pub fn terminals(&self, device: &str, key: &str) -> std::result::Result<Vec<terminal::Tab>, String> {
        read(self.ask(device, api::SESSION_TERMINALS, of(params::Session { key: key.into() }), READ_WAIT)?)
    }

    /// Watches the terminal `id` under a session on `device`, or stops with `on` false: its
    /// frames come from then on and its screen is kept (`terminal_screen`). Said again before
    /// `terminal::WATCH_FOR` is up, or the Mac stops sending them; a screen already kept is kept
    /// through that, and through the connection going and coming back, until the Mac's next
    /// whole frame.
    pub fn terminal_watch(&self, device: &str, key: &str, id: &str, on: bool) -> std::result::Result<(), String> {
        let hex = self.key_of(device).ok_or("That device isn't linked with this one any more.")?;
        // Kept before asking, so the whole frame the Mac sends as it starts isn't dropped.
        if on {
            self.0.lock().terminals.entry(hex.clone()).or_default().entry(id.to_string()).or_default();
        } else if let Some(t) = self.0.lock().terminals.get_mut(&hex) {
            t.remove(id);
        }
        let asked = self.ask(&hex, api::TERMINAL_WATCH, of(params::TerminalWatch { key: key.into(), id: id.into(), on }), READ_WAIT).map(|_| ());
        if on && asked.is_err() {
            if let Some(t) = self.0.lock().terminals.get_mut(&hex) {
                t.remove(id);
            }
        }
        asked
    }

    /// The screen of a terminal this device watches on `device`, as its frames have drawn it.
    pub fn terminal_screen(&self, device: &str, id: &str) -> Option<terminal::Screen> {
        let hex = self.key_of(device)?;
        self.0.lock().terminals.get(&hex).and_then(|t| t.get(id)).cloned()
    }

    /// How many frames of a watched terminal have been taken in, which changes as its screen does:
    /// a view that polls reads the screen again only when it has.
    pub fn terminal_rev(&self, device: &str, id: &str) -> Option<u64> {
        let hex = self.key_of(device)?;
        self.0.lock().terminals.get(&hex).and_then(|t| t.get(id)).map(|s| s.rev)
    }

    /// Types into the terminal `id` under a session on `device`: `inputs` in order, then `paste`.
    /// False when the paste was held back because it would run commands as it's pasted, which
    /// `force` sends anyway. Needs remote control there.
    pub fn terminal_input(&self, device: &str, key: &str, id: &str, inputs: Vec<terminal::Input>, paste: Option<String>, force: bool) -> std::result::Result<bool, String> {
        read(self.ask(device, api::TERMINAL_INPUT, of(params::TerminalInput { key: key.into(), id: id.into(), inputs, paste, force }), ACT_WAIT)?)
    }

    /// Opens a new shell under a session on `device`, in the folder it works in, at `size` when
    /// given. Needs remote control there.
    pub fn terminal_open(&self, device: &str, key: &str, size: Option<terminal::Size>) -> std::result::Result<terminal::Tab, String> {
        read(self.ask(device, api::TERMINAL_OPEN, of(params::TerminalOpen { key: key.into(), size, cell: None }), ACT_WAIT)?)
    }

    /// Sizes the terminal `id` under a session on `device` to `size`. Needs remote control there.
    pub fn terminal_resize(&self, device: &str, key: &str, id: &str, size: terminal::Size) -> std::result::Result<(), String> {
        self.ask(device, api::TERMINAL_RESIZE, of(params::TerminalResize { key: key.into(), id: id.into(), size, cell: None }), ACT_WAIT).map(|_| ())
    }

    /// Stops the turn a session on `device` is taking (one whose feed says `stoppable`). Says what
    /// happened; None from Macs before 2026-09-29, which stop only sessions Codealong runs.
    pub fn cancel(&self, device: &str, key: &str) -> std::result::Result<Option<String>, String> {
        read(self.ask(device, api::SESSION_CANCEL, of(params::Session { key: key.into() }), ACT_WAIT)?)
    }

    /// Asks a session's side conversation on `device` (`key` there) `text`: a throwaway copy of
    /// its conversation answers there, and the session carries on, unaware. `from` goes on in one
    /// kept from before (`api::SideKept::id`), which only a Mac that says `proto::SIDE_FROM` is
    /// asked: one from before would ask a new copy that knows none of it. The side conversation
    /// with the question in it is `side`'s from then on, and the answer comes there as it's
    /// written. Macs before 2026-10-23 refuse it as a request they don't know.
    pub fn side_ask(&self, device: &str, key: &str, text: &str, from: Option<&str>) -> std::result::Result<api::Side, String> {
        let hex = self.key_of(device).ok_or("That device isn't linked.")?;
        if from.is_some() {
            let checks = self.0.lock().conns.get(&hex).map(|c| (c.name.clone(), c.knows.iter().any(|k| k == proto::SIDE_FROM)));
            if let Some((name, false)) = checks {
                return Err(format!("Update Codealong on {name} to go on with a side conversation from before from here: its version would ask a new copy that knows none of it."));
            }
        }
        let told = self.side_told(&hex, key);
        let side: api::Side = read(self.ask(&hex, api::SIDE_ASK, of(params::Side { key: key.into(), text: text.into(), from: from.map(String::from), seen: false, now: false }), ACT_WAIT)?)?;
        self.side_read(&hex, key, told, Some(side.clone()));
        Ok(side)
    }

    /// A session's open side conversation on `device`, read from it now, as `side` has it from
    /// then on: one begun before, or gone on, or closed, while the two weren't connected.
    pub fn side_get(&self, device: &str, key: &str) -> std::result::Result<Option<api::Side>, String> {
        let hex = self.key_of(device).ok_or("That device isn't linked.")?;
        let told = self.side_told(&hex, key);
        let side: Option<api::Side> = read(self.ask(&hex, api::SIDE_GET, of(params::Session { key: key.into() }), READ_WAIT)?)?;
        self.side_read(&hex, key, told, side.clone());
        Ok(side)
    }

    /// The side conversations kept for a session on `device`, the latest first: the open one too,
    /// as far as it's been answered. One closed while its copy answered that what's kept says has
    /// answered, or has no more, did so while the two weren't connected, with nothing told of it
    /// here: it's let go of (`side_closing`), unless the device told of the session's since.
    pub fn side_past(&self, device: &str, key: &str) -> std::result::Result<Vec<api::SideKept>, String> {
        let hex = self.key_of(device).ok_or("That device isn't linked.")?;
        let told = self.side_told(&hex, key);
        let kept: Vec<api::SideKept> = read(self.ask(&hex, api::SIDE_PAST, of(params::Session { key: key.into() }), READ_WAIT)?)?;
        let mut st = self.0.lock();
        if let Some(sides) = st.sides.get_mut(&hex).filter(|s| s.told(key) == told) {
            let done: Vec<String> = sides.closing.values().filter(|c| c.key == key && !kept.iter().any(|k| k.id == c.id && k.answering)).map(|c| c.id.clone()).collect();
            for id in done {
                if let Some(c) = sides.closing.remove(&id) {
                    let stopped = SideStamp::merge(sides.stopped_at.get(&id).copied(), SideStamp::of(&c));
                    sides.stopped_at.insert(id, stopped);
                }
            }
        }
        drop(st);
        self.0.changed();
        Ok(kept)
    }

    /// Closes a session's side conversation on `device`: a copy that's answering answers what it
    /// was asked before it ends, as `side_closing` has it, and what was said is kept.
    pub fn side_close(&self, device: &str, key: &str) -> std::result::Result<(), String> {
        let hex = self.key_of(device).ok_or("That device isn't linked.")?;
        let told = self.side_told(&hex, key);
        self.ask(&hex, api::SIDE_CLOSE, of(params::Session { key: key.into() }), ACT_WAIT)?;
        let mut st = self.0.lock();
        if let Some(sides) = st.sides.get_mut(&hex).filter(|s| s.told(key) == told) {
            // It's open again only once it's asked again: what said it was open came before.
            if let Some(open) = sides.open.remove(key) {
                let next = SideStamp::merge(sides.closed_at.get(&open.id).copied(), SideStamp::of(&open));
                sides.closed_at.insert(open.id, next);
            }
        }
        drop(st);
        self.0.changed();
        Ok(())
    }

    /// Forgets one of a session's kept side conversations on `device`, stopping it if it was
    /// closed and is still answering.
    pub fn side_forget(&self, device: &str, key: &str, id: &str) -> std::result::Result<(), String> {
        let hex = self.key_of(device).ok_or("That device isn't linked.")?;
        self.ask(&hex, api::SIDE_FORGET, of(params::SideForget { key: key.into(), id: id.into() }), ACT_WAIT)?;
        // Before anything was told of it too: what it says as it stops comes after.
        self.0.lock().sides.entry(hex).or_default().forget(id);
        self.0.changed();
        Ok(())
    }

    /// A session's open side conversation on `device`, as that device last said, once it's been
    /// asked about here (`side_ask`, `side_get`, `side_close`); none when it has none.
    pub fn side(&self, device: &str, key: &str) -> Option<api::Side> {
        let hex = self.key_of(device)?;
        self.0.lock().sides.get(&hex).and_then(|s| s.open.get(key)).cloned()
    }

    /// A side conversation on `device` closed while its copy answered, by id, as that device last
    /// said: `running` until it has answered.
    pub fn side_closing(&self, device: &str, id: &str) -> Option<api::Side> {
        let hex = self.key_of(device)?;
        self.0.lock().sides.get(&hex).and_then(|s| s.closing.get(id)).cloned()
    }

    /// A page of a bot's conversation on `device` (`bot`, its `BotCard::id` there): its last
    /// `limit` entries (0 for the windows' page, `bots::PAGE`), or with `before` those before that
    /// entry (`BotConversation::start` of the page after). Macs before 2026-12-10 refuse it as a
    /// request they don't know.
    pub fn bot_conversation(&self, device: &str, bot: &str, before: Option<u32>, limit: u32) -> std::result::Result<api::BotConversation, String> {
        read(self.ask(device, api::BOT_CONVERSATION, of(params::BotPage { bot: bot.into(), before, limit }), READ_WAIT)?)
    }

    /// Writes `text` to a bot on `device`, as yours: its session gets it once it can, or a session
    /// starts for it. Says where it went, and the entry it put in the bot's conversation.
    pub fn bot_send(&self, device: &str, bot: &str, text: &str) -> std::result::Result<api::BotSent, String> {
        read(self.ask(device, api::BOT_SEND, of(params::BotSend { bot: bot.into(), text: text.into() }), ACT_WAIT)?)
    }

    /// Answers a bot's open question on `device` (`at`, its `BotAsk::at`) with `text`, one of its
    /// choices or words of your own. Refused when that question has been answered since, or the
    /// bot asked another.
    pub fn bot_answer(&self, device: &str, bot: &str, at: i64, text: &str) -> std::result::Result<api::BotSent, String> {
        read(self.ask(device, api::BOT_ANSWER, of(params::BotAnswer { bot: bot.into(), at, text: text.into(), ..Default::default() }), ACT_WAIT)?)
    }

    /// Pauses a bot on `device`, so the schedules that wake it are skipped, or with `paused` false
    /// lets them wake it again. Says what came of it, as the Mac's windows do; the card shows it
    /// once the feed brings it (`BotCard::paused`). A Mac from before it refuses it as a request it
    /// doesn't know.
    pub fn bot_pause(&self, device: &str, bot: &str, paused: bool) -> std::result::Result<api::BotChanged, String> {
        read(self.ask(device, api::BOT_PAUSE, of(params::BotPause { bot: bot.into(), paused }), ACT_WAIT)?)
    }

    /// Starts a bot's session on `device` afresh: a new one takes over now, going on from its
    /// notes, or with none, one starts. Says what came of it, as `bot_pause` does.
    pub fn bot_fresh(&self, device: &str, bot: &str) -> std::result::Result<api::BotChanged, String> {
        read(self.ask(device, api::BOT_FRESH, of(params::BotFresh { bot: bot.into() }), ACT_WAIT)?)
    }

    /// Dismisses a bot's open ask on `device`: by `ask_id` (its `BotAsk::id`), or with none by
    /// `at` (its `BotAsk::at`) for one from before asks had ids, with `reason` (may be empty) for
    /// the bot. It closes in the bot's conversation and the bot is told to drop it. Refused when
    /// it's been answered or dismissed since; a Mac from before it refuses it as a request it
    /// doesn't know.
    pub fn bot_dismiss(&self, device: &str, bot: &str, ask_id: Option<&str>, at: i64, reason: &str) -> std::result::Result<api::BotChanged, String> {
        let p = params::BotDismiss { bot: bot.into(), ask_id: ask_id.map(str::to_string), at, reason: reason.into() };
        read(self.ask(device, api::BOT_DISMISS, of(p), ACT_WAIT)?)
    }

    /// Archives `keys` (sessions there) of those bot `bot`'s open ask `ask_id` on `device` offers, at
    /// your tap. Says what was archived and what was kept open; refused when nothing could be.
    pub fn bot_ask_archive(&self, device: &str, bot: &str, ask_id: &str, keys: &[String]) -> std::result::Result<api::BotChanged, String> {
        self.taken(device, proto::PHONE_ASKS, "to archive what its bots offer from here")?;
        read(self.ask(device, api::BOT_ASK_ARCHIVE, of(params::BotAskArchive { bot: bot.into(), ask_id: ask_id.into(), keys: keys.to_vec() }), ARCHIVE_WAIT)?)
    }

    /// Merges the PR bot `bot`'s open ask `ask_id` on `device` offers, shown at commit `head`, or puts it in
    /// its queue, at your tap. Says what came of it; refused, with why, where GitHub's rules don't let it
    /// or it has moved on, the ask left open.
    pub fn bot_ask_merge(&self, device: &str, bot: &str, ask_id: &str, head: &str) -> std::result::Result<api::BotChanged, String> {
        self.taken(device, proto::PHONE_MERGES, "to merge what its bots ask about from here")?;
        read(self.ask(device, api::BOT_ASK_MERGE, of(params::BotAskMerge { bot: bot.into(), ask_id: ask_id.into(), head: head.into() }), PR_WAIT)?)
    }

    fn side_told(&self, hex: &str, key: &str) -> u64 {
        self.0.lock().sides.get(hex).map_or(0, |s| s.told(key))
    }

    /// Takes what a read said of a session's open side conversation (none: it has none), unless
    /// the device told of it since `told`, which is newer.
    fn side_read(&self, hex: &str, key: &str, told: u64, side: Option<api::Side>) {
        let mut st = self.0.lock();
        let sides = st.sides.entry(hex.to_string()).or_default();
        if sides.told(key) != told {
            return;
        }
        sides.take(side.unwrap_or_else(|| api::Side { key: key.into(), ..Default::default() }));
        drop(st);
        self.0.changed();
    }

    /// A linked device's whole key, from it or its short id.
    fn key_of(&self, device: &str) -> Option<String> {
        self.0.lock().linked.iter().find(|l| l.key == device || short_of(&l.key) == device).map(|l| l.key.clone())
    }

    /// The linked devices, in the order they were linked.
    pub fn devices(&self) -> Vec<Device> {
        let st = self.0.lock();
        self.0.devices(&st)
    }

    /// Runs `f` over each linked device and the last feed it sent, in the order they were linked.
    pub fn with_feeds<R>(&self, f: impl FnOnce(&[(Device, &Replica)]) -> R) -> R {
        let st = self.0.lock();
        let empty = Replica::default();
        let pairs: Vec<(Device, &Replica)> = self.0.devices(&st).into_iter().map(|d| {
            let r = st.replicas.get(&d.key).map(|c| &c.replica).unwrap_or(&empty);
            (d, r)
        }).collect();
        f(&pairs)
    }
}

/// An answer read as what the request returns.
/// A request's params as the JSON it carries.
fn of(p: impl Serialize) -> Value {
    serde_json::to_value(p).unwrap_or_default()
}

fn read<T: serde::de::DeserializeOwned>(v: Value) -> std::result::Result<T, String> {
    serde_json::from_value(v).map_err(|e| format!("The other device's answer didn't read: {e}"))
}

/// A key's short id: its first five bytes, as hex.
fn short_of(hex: &str) -> &str {
    &hex[..hex.len().min(10)]
}

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

impl Inner {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.st.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn changed(&self) {
        (self.on_change)();
    }

    fn name_of(&self, st: &State, key: &str) -> String {
        st.replicas.get(key).map(|c| c.replica.device.name.clone()).filter(|n| !n.is_empty())
            .or_else(|| st.conns.get(key).map(|c| c.name.clone()))
            .or_else(|| st.linked.iter().find(|l| l.key == key).map(|l| l.name.clone()))
            .unwrap_or_else(|| "The other device".into())
    }

    fn devices(&self, st: &State) -> Vec<Device> {
        st.linked
            .iter()
            .map(|l| {
                let conn = st.conns.get(&l.key);
                let cached = st.replicas.get(&l.key);
                Device {
                    key: l.key.clone(),
                    short: short_of(&l.key).to_string(),
                    name: self.name_of(st, &l.key),
                    online: conn.is_some(),
                    since: conn.map(|c| c.since),
                    last_seen: cached.map(|c| c.last_seen).filter(|t| *t > 0),
                    remote_control: cached.is_some_and(|c| c.replica.device.remote_control),
                    app: conn.map(|c| c.app.clone()).or_else(|| cached.map(|c| c.replica.device.app.clone())).unwrap_or_default(),
                    loading: cached.is_some_and(|c| c.replica.device.loading),
                    linked_back: conn.is_none_or(|c| c.linked_there),
                }
            })
            .collect()
    }

    fn forget(&self, st: &mut State, key: &str) {
        st.linked.retain(|l| l.key != key);
        st.replicas.remove(key);
        st.sides.remove(key);
        st.lent.retain(|l| l.device != key);
        st.listenings.remove(key);
        st.notices.remove(key);
        save_linked(&self.dir, &st.linked);
        st.cache_dirty = true;
    }

    fn save_cache(&self) {
        let cache = {
            let mut st = self.lock();
            if !st.cache_dirty {
                return;
            }
            st.cache_dirty = false;
            let linked: HashSet<&String> = st.linked.iter().map(|l| &l.key).collect();
            st.replicas.iter().filter(|(k, _)| linked.contains(k)).map(|(k, v)| (k.clone(), v.clone())).collect::<HashMap<_, _>>()
        };
        write_json(&self.dir.join("device-feeds.json"), &cache);
    }
}

/// Keeps a connection to each linked device while the client runs: dials the ones that aren't
/// connected at once, then less often each time one doesn't answer.
fn dial_loop(inner: Arc<Inner>, iroh: Arc<Iroh>, gen: u64) {
    let mut wait: HashMap<String, (Instant, Duration)> = HashMap::new();
    let dialing: Arc<Mutex<HashSet<String>>> = Arc::new(Mutex::new(HashSet::new()));
    let mut saved = Instant::now();
    while inner.gen.load(Ordering::SeqCst) == gen {
        let todo: Vec<String> = {
            let st = inner.lock();
            st.linked.iter().filter(|l| !st.conns.contains_key(&l.key) && !st.linking.contains_key(&l.key)).map(|l| l.key.clone()).collect()
        };
        for hex in todo {
            if wait.get(&hex).is_some_and(|(at, d)| at.elapsed() < *d) {
                continue;
            }
            let next = wait.get(&hex).map(|(_, d)| (*d * 2).min(DIAL_MAX)).unwrap_or(DIAL_FIRST);
            wait.insert(hex.clone(), (Instant::now(), next));
            let Ok(key) = proto::parse_key(&hex) else { continue };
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
                    run(inner, wire, key, None, gen);
                }
            });
        }
        // A device that's connected starts its wait over once it goes away.
        {
            let st = inner.lock();
            wait.retain(|k, _| !st.conns.contains_key(k));
        }
        if saved.elapsed() >= SAVE_EVERY {
            saved = Instant::now();
            inner.save_cache();
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// One connection, from the hello to the end. With `secret`, it asks to link with that link
/// code's secret once the proofs check out.
fn run(inner: Arc<Inner>, wire: Wire, expect: PublicKey, secret: Option<String>, gen: u64) {
    // Only the connection that asks to link answers for the link: an earlier one to the same
    // device, closed as this one opens, has nothing to say about it.
    let linking = secret.is_some();
    let Wire { reader, mut writer, set_timeout, close, ends } = wire;
    let close: Arc<dyn Fn() + Send + Sync> = Arc::from(close);
    let hex = proto::key_hex(&expect);
    let (tx, rx) = channel::<Msg>();
    {
        let close = close.clone();
        std::thread::Builder::new()
            .name("client-writer".into())
            .spawn(move || {
                loop {
                    let msg = match rx.recv_timeout(PING_EVERY) {
                        Ok(m) => m,
                        Err(RecvTimeoutError::Timeout) => Msg::Ping,
                        Err(RecvTimeoutError::Disconnected) => break,
                    };
                    if writer.write_all(msg.line().as_bytes()).and_then(|_| writer.flush()).is_err() {
                        break;
                    }
                }
                close();
            })
            .ok();
    }
    let mut reader = BufReader::with_capacity(64 * 1024, reader);
    set_timeout(Some(HANDSHAKE_TIMEOUT));
    let my_nonce = proto::hello_nonce();
    let knows = watcher_knows(inner.ear.get().is_some());
    let _ = tx.send(Msg::Hello { v: VERSION, key: inner.hex.clone(), name: inner.name.clone(), app: inner.app.clone(), nonce: my_nonce.clone(), kind: Some(inner.kind.clone()), knows });
    let shook = (|| -> std::result::Result<(String, String, Vec<String>), String> {
        let Ok(Some(Msg::Hello { v, key, name, app, nonce, knows, .. })) = proto::read_msg(&mut reader) else { return Err("The other device didn't say hello.".into()) };
        if v != VERSION {
            return Err(format!("{name} speaks version {v} of Codealong's protocol; update Codealong there or here."));
        }
        let key = proto::parse_key(&key).map_err(|e| e.to_string())?;
        if key != expect {
            return Err("That isn't the device expected.".into());
        }
        // No `does` is kept with its links: it reaches its devices through iroh, which proves the keys.
        let ends = proto::proof_ends(ends, &nonce, false).map_err(|e| e.to_string())?;
        let _ = tx.send(Msg::Proof { sig: proto::prove(&inner.secret, &nonce, &key, ends).map_err(|e| e.to_string())? });
        let Ok(Some(Msg::Proof { sig })) = proto::read_msg(&mut reader) else { return Err("The other device didn't prove it holds its key.".into()) };
        proto::check_proof(&key, &sig, &my_nonce, &inner.key, ends).map_err(|e| e.to_string())?;
        Ok((name, app, knows))
    })();
    let (name, app, knows) = match shook {
        Ok(v) => v,
        Err(e) => {
            if linking {
                if let Some(s) = inner.lock().linking.remove(&hex) {
                    let _ = s.send(Err(e));
                }
            }
            drop(tx);
            close();
            return;
        }
    };
    set_timeout(Some(IDLE_TIMEOUT));
    let serial = inner.ids.fetch_add(1, Ordering::SeqCst);
    {
        let mut st = inner.lock();
        if inner.gen.load(Ordering::SeqCst) != gen || !st.running {
            drop(st);
            drop(tx);
            close();
            return;
        }
        if let Some(old) = st.conns.remove(&hex) {
            (old.close)();
        }
        let linked = st.linked.iter().any(|l| l.key == hex);
        if let Some(l) = st.linked.iter_mut().find(|l| l.key == hex && l.name != name) {
            l.name = name.clone();
            save_linked(&inner.dir, &st.linked);
        }
        // What this device still has of the other's last feed, so only what changed since comes.
        let resume = (linked && knows.iter().any(|k| k == proto::HAVE)).then(|| st.replicas.get(&hex).map(|c| c.replica.have())).flatten().filter(|h| !h.is_empty());
        // A feed that resumes sends no PR list, so one kept from a build that sent one is let go
        // when this one won't send any: its reviews would show and fail to act.
        if let Some(c) = st.replicas.get_mut(&hex) {
            c.replica.heard_from(&knows);
        }
        st.conns.insert(hex.clone(), Conn { serial, knows, tx: tx.clone(), close: close.clone(), name: name.clone(), app, linked_there: false, since: now_ms() });
        // Before the standing, which the other side's first feed waits for.
        if let Some(lanes) = resume {
            let _ = tx.send(Msg::Have { lanes });
        }
        let _ = tx.send(Msg::Standing { linked });
        if let Some(secret) = secret {
            let _ = tx.send(Msg::LinkAsk { secret: Some(secret), commit: None });
        }
    }
    inner.changed();

    while let Ok(Some(msg)) = proto::read_msg(&mut reader) {
        handle(&inner, &hex, serial, &tx, msg);
    }

    let mut st = inner.lock();
    if st.conns.get(&hex).is_some_and(|c| c.serial == serial) {
        st.conns.remove(&hex);
        if let Some(c) = st.replicas.get_mut(&hex) {
            c.last_seen = now_ms();
            st.cache_dirty = true;
        }
        let gone: Vec<u64> = st.pending.iter().filter(|(_, (k, _))| *k == hex).map(|(id, _)| *id).collect();
        for id in gone {
            if let Some((_, s)) = st.pending.remove(&id) {
                let _ = s.send(Err(format!("{name} went away.")));
            }
        }
        if linking {
            if let Some(s) = st.linking.remove(&hex) {
                let _ = s.send(Err(format!("{name} went away before it answered.")));
            }
        }
        // A reply half written when the connection went is no longer being written, as far as
        // this device can tell.
        st.streams.remove(&hex);
        st.listenings.remove(&hex);
        st.notices.remove(&hex);
    }
    drop(st);
    inner.changed();
    drop(tx);
    close();
}

/// Answers a device's request: a Mac this one is linked with may ask for its ear (`ask`), and
/// there's nothing else to ask of a device that only watches.
fn answer(inner: &Arc<Inner>, st: &mut State, key: &str, tx: &Sender<Msg>, id: u64, ask: Option<EarAsk>) {
    let on = st.conns.get(key).map_or(0, |c| c.serial);
    let no = |why: String| {
        let _ = tx.send(Msg::Res { id, ok: false, result: None, error: Some(why) });
    };
    let Some(ask) = ask.filter(|_| inner.ear.get().is_some() && st.linked.iter().any(|l| l.key == key)) else {
        return no(format!("{} only watches, so it has nothing to answer.", inner.name));
    };
    // Only for a listening asked for here and not ended: a Mac that missed its end, being away,
    // asks for the ear again once it's back.
    if let EarAsk::Start { listening, key: session, .. } = &ask {
        if !bind(&mut st.lent, key, on, listening, session) {
            return no(format!("{} hears for a session only when it's asked to there.", inner.name));
        }
    }
    let over = match &ask {
        EarAsk::Stop { listening, done: true } => Some(listening.clone()),
        _ => None,
    };
    // On a thread of its own: starting to hear can wait on the person.
    let (inner, tx, key) = (inner.clone(), tx.clone(), key.to_string());
    std::thread::spawn(move || {
        let got = inner.ear.get().map_or_else(|| Err("It has no ear.".into()), |ear| ear(&key, ask));
        // Its last words are on their way by now (`heard`): it's lent for that one no more.
        if let Some(over) = over {
            inner.lock().lent.retain(|l| !(l.device == key && l.listening == over));
        }
        let _ = tx.send(Msg::Res { id, ok: got.is_ok(), result: Some(Value::Null), error: got.err() });
    });
}

/// Tells the Mac, by its key, where this device takes notifications, if it can be told and there's
/// anything to say. On a thread of its own: the one that reads from that Mac reads its answer too.
fn tell_notices(inner: &Arc<Inner>, key: String) {
    let knows = inner.lock().conns.get(&key).is_some_and(|c| c.knows.iter().any(|k| k == proto::PHONE_NOTICES));
    if !knows || inner.notices_at.get().is_none() {
        return;
    }
    let client = Client(inner.clone());
    std::thread::spawn(move || {
        let one = client.0.telling_notices.lock().unwrap_or_else(|e| e.into_inner());
        let Some(at) = client.0.notices_at.get().and_then(|at| at(&key)) else { return };
        let on = !at.token.is_empty();
        // Not taken, it's told again as it next connects, or once something changes here.
        let stands = client.ask(&key, api::NOTIFY_ME, of(at), READ_WAIT).and_then(read::<api::NotifyStands>).ok();
        drop(one);
        let mut st = client.0.lock();
        match stands.filter(|_| on && st.conns.contains_key(&key)) {
            Some(stands) => st.notices.insert(key, stands),
            None => st.notices.remove(&key),
        };
        drop(st);
        client.0.changed();
    });
}

fn handle(inner: &Arc<Inner>, key: &str, serial: u64, tx: &Sender<Msg>, msg: Msg) {
    let mut st = inner.lock();
    // A connection that was replaced or closed is on its way out: it's owed nothing.
    if !st.conns.get(key).is_some_and(|c| c.serial == serial) {
        return;
    }
    match msg {
        Msg::Feed(f) => {
            if !st.linked.iter().any(|l| l.key == key) {
                return;
            }
            let c = st.replicas.entry(key.to_string()).or_default();
            c.replica.apply(f);
            c.last_seen = now_ms();
            st.cache_dirty = true;
        }
        Msg::Req { id, method, params } => {
            answer(inner, &mut st, key, tx, id, EarAsk::of(&method, &params));
            return;
        }
        Msg::Res { id, ok, result, error } => {
            if st.pending.get(&id).is_some_and(|(k, _)| k == key) {
                if let Some((_, s)) = st.pending.remove(&id) {
                    let _ = s.send(if ok { Ok(result.unwrap_or(Value::Null)) } else { Err(error.unwrap_or_else(|| "The other device said no.".into())) });
                }
            }
            return;
        }
        Msg::Standing { linked } => {
            if let Some(c) = st.conns.get_mut(key) {
                c.linked_there = linked;
            }
            if linked && st.linked.iter().any(|l| l.key == key) {
                drop(st);
                tell_notices(inner, key.to_string());
                return inner.changed();
            }
        }
        Msg::LinkAsk { .. } => {
            // This device makes no link codes and has no one to ask, so only a device it's linked
            // with already hears yes.
            let accepted = st.linked.iter().any(|l| l.key == key);
            let _ = tx.send(Msg::LinkAnswer { accepted });
            return;
        }
        Msg::LinkAnswer { accepted } => {
            let waiter = st.linking.remove(key);
            if accepted {
                let name = st.conns.get(key).map(|c| c.name.clone()).unwrap_or_default();
                if !st.linked.iter().any(|l| l.key == key) {
                    st.linked.push(Linked { key: key.to_string(), name: name.clone(), linked_at: now_ms() });
                    save_linked(&inner.dir, &st.linked);
                }
                let _ = tx.send(Msg::Standing { linked: true });
                if let Some(w) = waiter {
                    let _ = w.send(Ok(name));
                }
            } else if let Some(w) = waiter {
                let _ = w.send(Err("The other device didn't take that code; make a new one there.".into()));
            }
        }
        Msg::Unlinked => {
            if st.linked.iter().any(|l| l.key == key) {
                inner.forget(&mut st, key);
            }
            if let Some(c) = st.conns.get_mut(key) {
                c.linked_there = false;
            }
        }
        Msg::Ping => {
            let _ = tx.send(Msg::Pong);
            return;
        }
        Msg::Stream(s) => {
            let replies = st.streams.entry(key.to_string()).or_default();
            // Both empty: the turn ended.
            if s.text.is_empty() && s.tool.is_none() {
                replies.remove(&s.key);
            } else {
                replies.insert(s.key.clone(), s);
            }
        }
        // A frame of a terminal this device watches, drawn by whoever shows it as it polls
        // (`terminal_rev`): many a second while its program prints, too often to read the feeds
        // again for each.
        Msg::Terminal(frame) => {
            if let Some(screen) = st.terminals.get_mut(key).and_then(|t| t.get_mut(&frame.id)) {
                screen.apply(frame);
            }
            return;
        }
        Msg::Side(side) => {
            let sides = st.sides.entry(key.to_string()).or_default();
            *sides.told.entry(side.key.clone()).or_default() += 1;
            sides.take(side);
        }
        // This device has no feed to pick up.
        Msg::Have { .. } => return,
        // What this device hears, it shows itself: a Mac's word is wanted only for where a
        // listening stands.
        Msg::Ears(crate::ears::Ears::Glance { listening, session, glance }) => st.stands(key, listening, session, glance),
        Msg::Ears(_) => return,
        Msg::PersonalTodos { .. } | Msg::Dashboards { .. } | Msg::Replica { .. } | Msg::LinkStep { .. } | Msg::Pong | Msg::Hello { .. } | Msg::Proof { .. } | Msg::Unknown => return,
    }
    drop(st);
    inner.changed();
}

fn load_linked(dir: &Path) -> Vec<Linked> {
    std::fs::read(dir.join("devices.json")).ok().and_then(|b| serde_json::from_slice::<LinkedFile>(&b).ok()).map(|f| f.linked).unwrap_or_default()
}

fn save_linked(dir: &Path, linked: &[Linked]) {
    write_json(&dir.join("devices.json"), &LinkedFile { linked: linked.to_vec() });
}

/// The feeds kept from the last launch. One kept by a build from before `Session::need` says
/// none, and is shown before its device connects again: it's read from the rest
/// (`Replica::fill_needs`).
fn load_cache(dir: &Path) -> HashMap<String, Cached> {
    let mut cache: HashMap<String, Cached> = std::fs::read(dir.join("device-feeds.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    cache.values_mut().for_each(|c| c.replica.fill_needs());
    cache
}

/// Writes a file whole or not at all: to a temporary file first, then renamed over the old one.
fn write_json<T: Serialize>(path: &Path, v: &T) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let Ok(bytes) = serde_json::to_vec(v) else { return };
    let tmp = path.with_extension("json.tmp");
    if std::fs::write(&tmp, bytes).is_ok() {
        let _ = std::fs::rename(tmp, path);
    }
}

/// Capabilities a watching client (`Client`, iOS/iPadOS) advertises in `Msg::Hello`.
/// A device that only watches runs no schedules and does not yet query archives on demand, so it
/// opts out of `proto::SCHEDULES` and `proto::ARCHIVED` and continues receiving archived rows
/// inline on `FeedMsg::lanes`. It reads what a bot says along a turn of yours (`proto::BOT_ALONG`):
/// the phone folds a turn's updates into a line, as the windows do (codealong-ios 2026-12-21). One
/// whose app handed it an ear says it hears (`proto::HEARS`).
fn watcher_knows(hears: bool) -> Vec<String> {
    proto::KNOWS.into_iter().chain(hears.then_some(proto::HEARS)).filter(|k| !matches!(*k, proto::PHONE_EARS | proto::PHONE_CALLS | proto::MAC_CALLS | proto::QUEUE_TALK | proto::LINK_DIGITS | proto::PHONE_NOTICES | proto::PHONE_ASKS | proto::PHONE_MERGES | proto::DASHBOARDS | proto::REPLICA | proto::SCHEDULES | proto::ARCHIVED | proto::ARCHIVED_HINTS | proto::TODO_LIST | proto::MAC_TERMINALS | proto::MAC_RUN | proto::MAC_ACCEPT_ALL | proto::MAC_READS | proto::BOT_ARCHIVE | proto::LET_OUT)).map(String::from).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_links_and_feeds_across_launches() {
        let dir = crate::fixtures::scratch("client");
        let key = SecretKey::generate().public();
        let hex = proto::key_hex(&key);
        save_linked(&dir, &[Linked { key: hex.clone(), name: "Mac mini".into(), linked_at: 1 }]);
        let mut replica = Replica::default();
        replica.device.name = "Gwen's Mac mini".into();
        replica.device.remote_control = true;
        let waits = crate::model::Session { status: crate::model::Status::Needs, excerpt: Some("Bash · `make`".into()), ..crate::fixtures::session("claude:claude:a") };
        replica.lanes = vec![crate::fixtures::lane("/Users/me/projects/northwind-app", vec![waits])];
        write_json(&dir.join("device-feeds.json"), &HashMap::from([(hex.clone(), Cached { last_seen: 5, replica })]));

        let c = Client::new(dir.clone(), SecretKey::generate(), "iPhone".into(), "0.1.0".into(), proto::PHONE, Box::new(|| {}));
        let d = c.devices();
        assert_eq!(d.len(), 1);
        assert_eq!((d[0].name.as_str(), d[0].online, d[0].remote_control, d[0].last_seen), ("Gwen's Mac mini", false, true, Some(5)));
        assert_eq!(d[0].short, &hex[..10]);
        // A feed kept from before a session said why it needs you says so once it's loaded.
        assert_eq!(c.with_feeds(|f| f[0].1.lanes[0].sessions[0].need), Some(crate::model::Need::Approval));
        assert!(c.ask(&hex[..10], "session-page", Value::Null, Duration::from_millis(10)).unwrap_err().contains("isn't connected"));
        c.unlink(&hex).unwrap();
        assert!(Client::new(dir.clone(), SecretKey::generate(), "iPhone".into(), "0.1.0".into(), proto::PHONE, Box::new(|| {})).devices().is_empty());
    }

    #[test]
    fn an_older_mac_is_not_asked_for_todos_or_html_assets() {
        let dir = crate::fixtures::scratch("old-todos");
        let key = proto::key_hex(&SecretKey::generate().public());
        save_linked(&dir, &[Linked { key: key.clone(), name: "Mini".into(), linked_at: 1 }]);
        let client = Client::new(dir.to_path_buf(), SecretKey::generate(), "Phone".into(), "1".into(), proto::PHONE, Box::new(|| {}));
        let (tx, rx) = channel();
        client.0.lock().conns.insert(key.clone(), Conn { serial: 1, knows: vec![proto::BOTS.into()], tx, close: Arc::new(|| {}), name: "Mini".into(), app: "1".into(), linked_there: true, since: 1 });
        for method in [api::TODO_LIST, api::TODO_CHANGE] {
            assert!(client.ask(&key, method, json!({}), Duration::ZERO).unwrap_err().contains("Update Codealong"));
        }
        assert!(client.ask(&key, api::SENT_FILE, json!({"file":0, "asset":"cover.png"}), Duration::ZERO).unwrap_err().contains("Update Codealong"));
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn it_hears_only_for_a_listening_asked_for_here_until_its_ended() {
        let dir = crate::fixtures::scratch("lent-ear");
        let mini = proto::key_hex(&SecretKey::generate().public());
        save_linked(&dir, &[Linked { key: mini.clone(), name: "Mini".into(), linked_at: 1 }]);
        let client = Client::new(dir.to_path_buf(), SecretKey::generate(), "Phone".into(), "1".into(), proto::PHONE, Box::new(|| {}));
        let (heard, asked) = channel();
        let heard = Mutex::new(heard);
        let (hearing, last_words) = (client.clone(), Arc::new(AtomicU64::new(0)));
        let went = last_words.clone();
        client.hears(move |mac, ask| {
            // What it was in the middle of hearing goes as it's told to stop.
            if let EarAsk::Stop { listening, .. } = &ask {
                went.fetch_add(u64::from(hearing.heard(mac, listening, vec![json!({ "event": "final" })])), Ordering::SeqCst);
            }
            heard.lock().map(|h| h.send(ask).unwrap()).map_err(|_| "Poisoned".into())
        });
        let (tx, rx) = channel();
        let on = |knows: &str| client.0.lock().conns.insert(mini.clone(), Conn { serial: 1, knows: vec![knows.into()], tx: tx.clone(), close: Arc::new(|| {}), name: "Mini".into(), app: "1".into(), linked_there: true, since: 1 });
        let talk = || json!({ "mic": true, "role": "talk" });
        // What the Mac asks of the ear, and what it's told.
        let ask = |method: &str, listening: &str, session: &str| {
            handle(&client.0, &mini, 1, &tx, Msg::Req { id: 7, method: method.into(), params: json!({ "listening": listening, "key": session, "done": true }) });
            loop {
                if let Msg::Res { id: 7, ok, .. } = rx.recv_timeout(Duration::from_secs(5)).unwrap() {
                    return ok;
                }
            }
        };
        // Has it listen, the Mac answering `yes`, or that it can't, once `meanwhile` has been.
        let listen = |yes: Option<Value>, meanwhile: &dyn Fn()| {
            std::thread::scope(|s| {
                let going = s.spawn(|| client.listen(&mini[..10], "claude:claude:a", talk()));
                let id = loop {
                    if let Some(id) = client.0.lock().pending.keys().next().copied() {
                        break id;
                    }
                    std::thread::sleep(Duration::from_millis(2));
                };
                meanwhile();
                handle(&client.0, &mini, 1, &tx, Msg::Res { id, ok: yes.is_some(), result: yes, error: None });
                going.join().unwrap()
            })
        };

        // A Mac from before isn't asked, and nothing it asks is heard for.
        on(proto::EARS);
        assert!(!client.takes_ears(&mini));
        assert!(client.listen(&mini, "claude:claude:a", talk()).unwrap_err().contains("Update Codealong on Mini"));
        // Nor is one called that has no calls from a phone.
        assert!(!client.takes_calls(&mini) && client.call(&mini, "claude:claude:a", "v=0").unwrap_err().contains("to talk with its sessions from here"));
        on(proto::PHONE_CALLS);
        assert!(client.takes_calls(&mini));
        assert!(!client.takes_loud(&mini));
        on(proto::HEARD);
        assert!(client.takes_loud(&mini));
        // Nor sent your answers to a PR, or what to archive of a bot's ask.
        let refused = client.pr_answer(&mini, "northwind/web#12", &["Five retries?".into()], "Five.").unwrap_err();
        assert!(!client.takes_asks(&mini) && refused == "Update Codealong on Mini to answer what a pull request asks from here.", "{refused}");
        assert!(client.bot_ask_archive(&mini, "b-1", "ask-a", &["claude:claude:a".into()]).unwrap_err().starts_with("Update Codealong on Mini"));
        assert!(client.pr_questions_away(&mini, "northwind/web#12", &[]).unwrap_err().starts_with("Update Codealong on Mini"));
        on(proto::PHONE_ASKS);
        assert!(client.takes_asks(&mini));
        // One that takes those can be from before it merged what a bot's ask offers.
        let refused = client.bot_ask_merge(&mini, "b-1", "ask-a", "1a2b3c4d").unwrap_err();
        assert!(!client.takes_merges(&mini) && refused == "Update Codealong on Mini to merge what its bots ask about from here.", "{refused}");
        on(proto::PHONE_MERGES);
        assert!(client.takes_merges(&mini));
        on(proto::PHONE_EARS);
        assert!(client.takes_ears(&mini));
        assert!(!ask(api::EAR_START, "l-1", "claude:claude:a"), "it was never asked for");
        assert!(asked.try_recv().is_err());

        // Asked for here, it hears, again after the two lost each other, and by the listening once
        // its session has gone on under another key.
        listen(Some(Value::Null), &|| assert!(ask(api::EAR_START, "l-1", "claude:claude:a"))).unwrap();
        assert!(!ask(api::EAR_START, "l-2", "claude:claude:a"), "it's lent for the one");
        let glance = |session: &str, glance: Option<Value>| handle(&client.0, &mini, 1, &tx, Msg::Ears(crate::ears::Ears::Glance { listening: "l-1".into(), session: session.into(), glance }));
        glance("claude:claude:a", Some(json!({ "cue": "" })));
        glance("claude:claude:copy", Some(json!({ "cue": "Ask when" })));
        assert_eq!(client.listenings(&mini), [Listening { id: "l-1".into(), session: "claude:claude:copy".into(), glance: json!({ "cue": "Ask when" }) }]);
        assert!(ask(api::EAR_START, "l-1", "claude:claude:copy"));
        glance("claude:claude:copy", None);
        assert!(client.listenings(&mini).is_empty());

        // Ended by its Mac, and one that didn't start: neither is heard for again.
        assert!(ask(api::EAR_STOP, "l-1", "") && last_words.load(Ordering::SeqCst) == 1);
        assert!(!ask(api::EAR_START, "l-1", "claude:claude:copy"));
        assert!(listen(None, &|| assert!(ask(api::EAR_START, "l-3", "claude:claude:a"))).is_err());
        assert!(!ask(api::EAR_START, "l-3", "claude:claude:a"));

        // Ended here while its Mac was away, which asks for the ear once it's back. Its session went
        // on as a copy as it was told of the listening.
        listen(Some(json!({ "id": "l-4", "session": "claude:claude:copy" })), &|| assert!(ask(api::EAR_START, "l-4", "claude:claude:a"))).unwrap();
        while asked.try_recv().is_ok() {}
        // What it hears goes on the connection it was asked on, and on one made since only once the
        // Mac has asked again.
        let words = || vec![json!({ "event": "final", "source": "You", "text": "Not yet.", "at": 1, "until": 2 })];
        assert!(client.heard(&mini, "l-4", words()) && !client.heard(&mini, "l-1", words()));
        client.0.lock().conns.get_mut(&mini).unwrap().serial = 2;
        assert!(!client.heard(&mini, "l-4", words()));
        client.0.lock().conns.get_mut(&mini).unwrap().serial = 1;
        client.0.lock().conns.clear();
        assert!(client.end_listening(&mini, "claude:claude:before", "l-4").unwrap_err().contains("isn't connected"));
        on(proto::PHONE_EARS);
        assert!(!client.heard(&mini, "l-4", words()), "it's lent for it no more");

        // One from before the app was ended, with words its Mac hasn't got: they go once it asks.
        assert!(!ask(api::EAR_START, "l-5", "claude:claude:a"));
        client.lend_again(&mini, "claude:claude:a", "l-5");
        client.lend_again(&mini, "claude:claude:a", "");
        assert!(!client.heard(&mini, "l-5", words()) && !ask(api::EAR_START, "l-6", "claude:claude:a"));
        assert!(ask(api::EAR_START, "l-5", "claude:claude:a") && client.heard(&mini, "l-5", words()));
        while asked.try_recv().is_ok() {}
        assert!(!ask(api::EAR_START, "l-4", "claude:claude:a"));
        assert!(asked.try_recv().is_err());
    }

    #[test]
    fn each_mac_is_told_where_this_device_takes_notifications_as_it_connects_and_as_that_changes() {
        let dir = crate::fixtures::scratch("notices-at");
        let [mini, old] = [0; 2].map(|_| proto::key_hex(&SecretKey::generate().public()));
        save_linked(&dir, &[&mini, &old].map(|key| Linked { key: key.clone(), name: "Mini".into(), linked_at: 1 }));
        let client = Client::new(dir.to_path_buf(), SecretKey::generate(), "Phone".into(), "1".into(), proto::PHONE, Box::new(|| {}));
        let (tx, rx) = channel();
        let connect = |key: &str, knows: &str| {
            client.0.lock().conns.insert(key.into(), Conn { serial: 1, knows: vec![knows.into()], tx: tx.clone(), close: Arc::new(|| {}), name: "Mini".into(), app: "1".into(), linked_there: false, since: 1 });
            handle(&client.0, key, 1, &tx, Msg::Standing { linked: true });
        };
        // What the Mac is asked next, answered as `why` says.
        let told = |why: Option<&str>| {
            let Ok(Msg::Req { id, method, params }) = rx.recv_timeout(Duration::from_secs(5)) else { panic!("it wasn't told") };
            assert_eq!(method, api::NOTIFY_ME);
            handle(&client.0, &mini, 1, &tx, Msg::Res { id, ok: true, result: Some(of(api::NotifyStands { why: why.map(String::from) })), error: None });
            serde_json::from_value::<params::NotifyMe>(params).unwrap()
        };
        let until = |stands: Option<api::NotifyStands>| {
            let end = Instant::now() + Duration::from_secs(5);
            while client.notices(&mini[..10]) != stands {
                assert!(Instant::now() < end, "{:?}", client.notices(&mini));
                std::thread::sleep(Duration::from_millis(2));
            }
        };

        // Before its app says how to ask, and to a Mac from before it, nothing's said.
        connect(&mini, proto::PHONE_NOTICES);
        let token = Arc::new(Mutex::new(Some("a1".to_string())));
        let now = token.clone();
        client.notices_at(move |mac| now.lock().unwrap().clone().map(|token| params::NotifyMe { token, seal: mac.into(), ..Default::default() }));
        connect(&old, proto::BOTS);
        client.notices_changed();
        assert_eq!(told(Some("No key.")), params::NotifyMe { token: "a1".into(), seal: mini.clone(), ..Default::default() }, "each by its own key");
        until(Some(api::NotifyStands { why: Some("No key.".into()) }));
        assert!(client.gives_notices(&mini) && !client.gives_notices(&old));

        // As it connects again, and once that's changed here.
        connect(&mini, proto::PHONE_NOTICES);
        assert_eq!(told(None).token, "a1");
        until(Some(api::NotifyStands { why: None }));
        *token.lock().unwrap() = Some(String::new());
        client.notices_changed();
        assert_eq!(told(None).token, "", "it takes none any more");
        until(None);
        // With nothing to say yet, it says nothing.
        *token.lock().unwrap() = None;
        client.notices_changed();
        assert!(rx.recv_timeout(Duration::from_millis(100)).is_err());
    }

    #[test]
    fn a_side_conversation_told_of_late_is_left_as_it_is_now() {
        let side = |answers: &[&str]| api::Side { id: "7-1".into(), key: "k".into(), turns: answers.iter().map(|a| api::SideTurn { question: "Why?".into(), answer: (*a).into(), ..Default::default() }).collect(), running: true, ..Default::default() };
        let mut sides = Sides::default();
        sides.take(side(&["Be"]));
        // Closed while it answers: none open, and the closed one answering.
        sides.take(api::Side { closed: true, ..side(&["Because"]) });
        assert!(sides.open.is_empty() && sides.closing["7-1"].running);
        // What said it was open before it closed, come late.
        sides.take(side(&["Because"]));
        assert!(sides.open.is_empty());
        // It answered, and then what said it was answering came late.
        sides.take(api::Side { closed: true, running: false, ..side(&["Because it is."]) });
        sides.take(api::Side { closed: true, ..side(&["Because it"]) });
        assert!(!sides.closing["7-1"].running);
        assert_eq!(sides.closing["7-1"].turns[0].answer, "Because it is.");
        // Asked again as it was read, it's the open one.
        sides.take(side(&["Because it is.", ""]));
        assert_eq!(sides.open["k"].turns.len(), 2);
        assert!(sides.closing.is_empty());
        // None open.
        sides.take(api::Side { key: "k".into(), ..Default::default() });
        assert!(sides.open.is_empty());
        // Deleted, before anything was told of it, it stays gone as it stops.
        let mut sides = Sides::default();
        sides.forget("7-1");
        sides.take(api::Side { closed: true, running: false, ..side(&["Because it is."]) });
        assert!(sides.closing.is_empty());

        // With `Side::rev`: closing with 1 active + 1 queued turn (turns=2, rev=10), stopping on
        // the Mac (draining the queue to turns=1, rev=11), then reopening the same ID with a
        // follow-up (turns=2, rev=12) and its completed answer (turns=2, rev=13) must all be
        // accepted, while a stale pre-close update (rev=9) is still dropped.
        let mut sides = Sides::default();
        sides.take(api::Side { closed: true, rev: 10, ..side(&["half", ""]) });
        assert_eq!(sides.closing["7-1"].turns.len(), 2);
        sides.take(api::Side { closed: true, running: false, rev: 11, ..side(&["half"]) });
        assert_eq!(sides.closing["7-1"].turns.len(), 1);
        assert!(!sides.closing["7-1"].running);
        // Stale pre-close open update is dropped.
        sides.take(api::Side { rev: 9, ..side(&["half", ""]) });
        assert!(sides.open.is_empty());
        // Follow-up reopens the same ID with 2 turns again (same length as at close, newer rev).
        sides.take(api::Side { rev: 12, ..side(&["half", ""]) });
        assert!(sides.closing.is_empty());
        assert_eq!(sides.open["k"].turns.len(), 2);
        assert_eq!(sides.open["k"].rev, 12);
        // Completed answer for that follow-up is accepted too.
        sides.take(api::Side { running: false, rev: 13, ..side(&["half", "Here!"]) });
        assert!(!sides.open["k"].running);
        assert_eq!(sides.open["k"].turns[1].answer, "Here!");
        // A delayed running snapshot (rev 12) arriving after the completed answer (rev 13) must
        // not erase the answer from `open`.
        sides.take(api::Side { running: true, rev: 12, ..side(&["half", ""]) });
        assert!(!sides.open["k"].running);
        assert_eq!(sides.open["k"].rev, 13);
        assert_eq!(sides.open["k"].turns[1].answer, "Here!");
        // Similarly, an older running closing snapshot must not overwrite newer closing progress.
        sides.take(api::Side { closed: true, running: true, rev: 15, ..side(&["half", "Here!", "more"]) });
        sides.take(api::Side { closed: true, running: true, rev: 14, ..side(&["half", "Here!", ""]) });
        assert_eq!(sides.closing["7-1"].rev, 15);
        assert_eq!(sides.closing["7-1"].turns[2].answer, "more");
        // Reopening across a Mac server restart also works when `rev` advances monotonically.
        sides.take(api::Side { closed: true, running: false, rev: 1_797_000_000_000_000, ..side(&["half", "Here!"]) });
        assert!(sides.open.is_empty());
        sides.take(api::Side { rev: 1_797_000_000_500_000, ..side(&["half", "Here!", ""]) });
        assert_eq!(sides.open["k"].turns.len(), 3);
        sides.take(api::Side { running: false, rev: 1_797_000_000_600_000, ..side(&["half", "Here!", "After restart!"]) });
        assert_eq!(sides.open["k"].turns[2].answer, "After restart!");
    }

    #[test]
    fn watching_client_opts_out_of_schedules_and_on_demand_archived() {
        let knows = watcher_knows(false);
        assert!(!knows.iter().any(|k| k == proto::SCHEDULES));
        assert!(!knows.iter().any(|k| k == proto::ARCHIVED));
        assert!(!knows.iter().any(|k| k == proto::TODO_LIST));
        assert!(!knows.iter().any(|k| k == proto::MAC_ACCEPT_ALL));
        assert!(!knows.iter().any(|k| k == proto::BOT_ARCHIVE || k == proto::PHONE_ASKS || k == proto::PHONE_MERGES));
        assert!(!knows.iter().any(|k| k == proto::PHONE_CALLS || k == proto::MAC_CALLS), "a phone can't be called");
        assert!(!knows.iter().any(|k| k == proto::PHONE_NOTICES), "nor told where another takes notifications");
        assert!(!knows.iter().any(|k| k == proto::LINK_DIGITS), "a phone links with a link code");
        assert!(proto::KNOWS.contains(&proto::TODO_LIST));
        assert!(proto::KNOWS.contains(&proto::MAC_ACCEPT_ALL));
        assert!(proto::KNOWS.contains(&proto::BOT_ARCHIVE));
        assert!(proto::KNOWS.contains(&proto::PHONE_CALLS));
        assert!(knows.iter().any(|k| k == proto::PRS));
        assert!(knows.iter().any(|k| k == proto::BOTS), "a phone keeps a Mac's bots");
        assert!(knows.iter().any(|k| k == proto::BOT_ALONG), "a phone folds a bot's updates along a turn");
    }
}
