//! An ear on another Mac (codealong-peer's `ears`): a session on one of your Macs listening
//! (listen.rs) to a meeting you're in at another. You ask for it at the Mac you're at, whose
//! windows show the other's sessions beside its own; that Mac hears, through its microphone and
//! what it plays, and the Mac whose session listens runs the listening as one of its own, its
//! transcript and notes beside the session. A half on each Mac:
//!
//! - Lending, at the Mac you're at. Asking a session on another Mac to listen (`listen_there`)
//!   lends it this Mac's ear first (`Lent`, kept in lent-ears.json). That Mac then asks for it
//!   (`api::EAR_START`), and this one hears for that listening and only for it, handing over what
//!   it hears as it's heard (`Ears::Heard`). Nothing else turns this Mac's microphone on for
//!   another Mac: one that asks for an ear it wasn't lent is refused (`on_start`). The board here
//!   lists a lent ear's listening under the session's key (`glances`), so the windows show it
//!   hearing and the recording light is on, with what the other Mac shows its own windows of it
//!   (`Ears::Shown`, `Ears::Glance`). Stop here stops this Mac hearing at once, whatever the
//!   other says or whether it can be told.
//! - Borrowing, at the Mac whose session listens. Its listening hears with a `Borrowed` ear in
//!   place of a helper of its own, through the same doors: what's heard comes to listen.rs's
//!   `heard` as the helper's events would, in the order heard. Losing the other Mac is the helper
//!   stopping: nothing is heard until it's back, when it's asked again, and the transcript says
//!   some of what was said is missing, as it does when a helper is started again.
//!
//! A lent ear stops when the Mac it hears for is lost (what it heard can't be handed over), and
//! hears again only when that Mac asks once it's back. What's heard goes only between your own
//! linked Macs that say they know `proto::EARS`.
//!
//! A phone of yours lends its ear the same way, where there's no Mac: it asks for the listening
//! (actions/device.rs `listen`), and is asked in turn to hear, with its microphone and speech
//! recognition of its own, when it says it can (`proto::HEARS`).

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use anyhow::Result;
use codealong_peer::api;
use codealong_peer::ears::Ears;
use codealong_peer::proto as peerproto;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::actions::{self, params};
use crate::config::support_dir;
use crate::ear::{self, Ear, Event, Refused};
use crate::engine::Handle;
use crate::listen::{self, Ask, Glance};
use crate::peerfeed::remote_key;
use crate::peers::Peers;
use crate::{store, util};

/// What a refusal of a borrowed ear says it was (ear.rs `Refused::code`): the other Mac didn't
/// hear, for whatever reason it gave.
pub const ELSEWHERE: &str = "elsewhere";

/// How long a lent ear is kept after it was asked for, at the most: a listening goes on no longer
/// than eight hours (listen.rs), and one that ended while the two Macs were apart is never said to
/// have ended here.
const LENT_FOR_MS: i64 = 9 * 60 * 60 * 1000;

/// This Mac's ear, lent to another Mac for a listening of one of that Mac's sessions, as asked
/// for in a window here, as lent-ears.json keeps it.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Lent {
    /// The Mac whose session listens, by its short id, and the session's key there.
    pub device: String,
    pub key: String,
    /// The id that Mac gave the listening, once it has asked for the ear; empty until then.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub listening: String,
    /// What to hear, as asked here: this Mac's microphone, its audio, some apps'.
    pub ask: Ask,
    pub at: i64,
}

#[derive(Serialize, Deserialize, Default)]
struct File {
    #[serde(default)]
    lent: Vec<Lent>,
}

fn path() -> PathBuf {
    support_dir().join("lent-ears.json")
}

/// A lent ear hearing now, for the listening it's filed under.
struct Lending {
    device: String,
    /// Which start of it this is, so a helper that stopped by itself doesn't take a later one
    /// with it.
    start: u64,
    /// None while it's starting.
    ear: Option<Ear>,
}

/// An ear borrowed from another Mac, for the listening it's filed under: what's heard there
/// goes to `on`.
struct Borrowing {
    device: String,
    /// The key of the session that listens, now: one that went on as a copy has another
    /// (`moved`).
    session: String,
    on: Arc<Mutex<Box<dyn FnMut(Event) + Send>>>,
}

#[derive(Default)]
struct State {
    peers: Option<Peers>,
    engine: Option<Handle>,
    /// What lent-ears.json says, as last read or written.
    lent: Option<Vec<Lent>>,
    lending: HashMap<String, Lending>,
    starts: u64,
    /// Where each lent ear's listening stands, as its Mac last said, by its session's key here.
    told: HashMap<String, Glance>,
    borrowed: HashMap<String, Borrowing>,
    /// Where each listening here that hears with another Mac's ear stood when that Mac was last
    /// told, by the Mac and the listening, with its session's key then.
    sent: HashMap<(String, String), (String, String)>,
}

fn state() -> MutexGuard<'static, State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// Starts both halves in the server, with your other devices and the engine whose board lists
/// what's lent.
pub fn start(engine: Handle, peers: Peers) {
    let mut st = state();
    st.engine = Some(engine);
    st.peers = Some(peers);
}

fn peers() -> Option<Peers> {
    state().peers.clone()
}

fn changed() {
    let engine = state().engine.clone();
    if let Some(engine) = engine {
        engine.listenings_changed();
    }
}

fn words(e: anyhow::Error) -> String {
    format!("{e:#}")
}

// Lending.

/// What's lent, as lent-ears.json says.
fn lent() -> Vec<Lent> {
    if let Some(lent) = state().lent.clone() {
        return lent;
    }
    let lent = store::read_or_default::<File>(&path()).lent;
    state().lent = Some(lent.clone());
    lent
}

/// Changes what's lent, and says what `f` made of it.
fn change<R>(f: impl FnOnce(&mut Vec<Lent>) -> R) -> Result<R> {
    let mut out = None;
    let mut now = None;
    store::change(&path(), "a list of ears lent to your other Macs", |file: &mut File| {
        out = Some(f(&mut file.lent));
        now = Some(file.lent.clone());
        true
    })?;
    state().lent = now;
    out.ok_or_else(|| anyhow::anyhow!("lent-ears.json wasn't changed."))
}

/// Has session `key` on Mac `device` listen as `params` (actions.rs `params::Listen`) ask, with
/// this Mac's ear, or with `on` false end its listening, by asking that Mac (`ask`): what it
/// answers. This Mac's ear is lent before that Mac is asked, which asks for it as it starts the
/// listening, and taken back if it doesn't start; ending it, this Mac stops hearing first,
/// whatever that Mac says or whether it can be asked.
pub fn listen_there(device: &str, key: &str, params: Value, ask: impl FnOnce(Value) -> Result<Value, String>) -> Result<Value, String> {
    let p: params::Listen = serde_json::from_value(params.clone()).map_err(|e| e.to_string())?;
    if !p.on {
        take_back(device, key);
        return ask(params).map_err(|e| format!("This Mac stopped hearing for it. {e}"));
    }
    lend(device, key, &p.ask)?;
    let went = ask(params);
    if went.is_err() {
        take_back(device, key);
    }
    went
}

/// Lends this Mac's ear to Mac `device` for session `key` there, to hear what `ask` names.
fn lend(device: &str, key: &str, ask: &Ask) -> Result<(), String> {
    let cfg = crate::config::current().map_err(words)?;
    listen::turned_on(&cfg).map_err(words)?;
    if ask.file.is_some() {
        return Err("A recording is heard on the Mac whose session listens: have it listen there.".into());
    }
    ask.sources().map_err(words)?;
    let lent = Lent { device: device.to_string(), key: key.to_string(), listening: String::new(), ask: ask.clone(), at: util::now_ms() };
    let free = change(|all| {
        let free = !all.iter().any(|l| l.device == lent.device && l.key == lent.key);
        if free {
            all.push(lent);
        }
        free
    })
    .map_err(words)?;
    if !free {
        return Err("That session is listening with this Mac's ear already.".into());
    }
    changed();
    Ok(())
}

/// Takes back this Mac's ear from session `key` on Mac `device`: it stops hearing for it now.
pub fn take_back(device: &str, key: &str) {
    let gone = change(|all| {
        let gone: Vec<Lent> = all.iter().filter(|l| l.device == device && l.key == key).cloned().collect();
        all.retain(|l| !(l.device == device && l.key == key));
        gone
    })
    .unwrap_or_default();
    let ears: Vec<Ear> = {
        let mut st = state();
        st.told.remove(&remote_key(device, key));
        gone.iter().filter_map(|l| st.lending.remove(&l.listening)).filter_map(|l| l.ear).collect()
    };
    for ear in ears {
        ear.stop();
    }
    changed();
}

/// `api::EAR_START`, from Mac `from`: hears for its listening, with this Mac's ear as it was
/// lent, once it's sure it was lent for it. A start for a listening already hearing here starts
/// it again: the helper there may have stopped by itself, or the two Macs lost each other.
pub fn on_start(from: &str, p: &params::EarStart) -> Result<(), String> {
    let Some(lent) = bind(from, &p.listening, &p.key)? else {
        return Err("The Mac you asked from hears for a session on another Mac only when it's asked to in its own windows. Ask there.".into());
    };
    let cfg = crate::config::current().map_err(words)?;
    let spec = ear::Spec { sources: lent.ask.sources().map_err(words)?, locale: cfg.voice.locale.trim().to_string(), hints: p.hints.clone() };
    let (was, start) = {
        let mut st = state();
        st.starts += 1;
        let start = st.starts;
        let was = st.lending.insert(p.listening.clone(), Lending { device: from.to_string(), start, ear: None }).and_then(|l| l.ear);
        (was, start)
    };
    if let Some(was) = was {
        was.stop();
    }
    let (device, id) = (from.to_string(), p.listening.clone());
    match Ear::start(&spec, move |event| heard_here(&device, &id, start, event)) {
        Ok(ear) => {
            let mut st = state();
            match st.lending.get_mut(&p.listening).filter(|l| l.start == start) {
                Some(l) => l.ear = Some(ear),
                // Stopped or started again while it was starting: this one goes.
                None => drop(ear),
            }
        }
        Err(refused) => {
            let mut st = state();
            if st.lending.get(&p.listening).is_some_and(|l| l.start == start) {
                st.lending.remove(&p.listening);
            }
            return Err(listen::refusal(refused).to_string());
        }
    }
    changed();
    Ok(())
}

/// The ear lent to Mac `from` for its listening `id` of session `key` there: filed under the
/// listening as that Mac first asks for it, with the key the session has there now.
fn bind(from: &str, id: &str, key: &str) -> Result<Option<Lent>, String> {
    if id.is_empty() {
        return Ok(None);
    }
    change(|all| {
        let at = all.iter().position(|l| l.device == from && l.listening == id).or_else(|| all.iter().position(|l| l.device == from && l.key == key && l.listening.is_empty()))?;
        let l = &mut all[at];
        l.listening = id.to_string();
        if !key.is_empty() {
            l.key = key.to_string();
        }
        Some(l.clone())
    })
    .map_err(words)
}

/// What a lent ear heard, for listening `id` of Mac `device`: handed over as it's heard. On the
/// helper's reader thread.
fn heard_here(device: &str, id: &str, start: u64, event: Event) {
    let closed = matches!(event, Event::Closed { .. });
    let went = match (peers(), serde_json::to_value(&event)) {
        (Some(peers), Ok(event)) => peers.ears(device, Ears::Heard { listening: id.to_string(), events: vec![event] }),
        _ => false,
    };
    if closed {
        let mut st = state();
        if st.lending.get(id).is_some_and(|l| l.start == start) {
            st.lending.remove(id);
        }
        drop(st);
        changed();
    } else if !went {
        // The Mac it hears for is lost: nothing heard can reach it, so nothing more is heard.
        // Stopped on a thread of its own, since stopping waits for this one's last words.
        let ear = {
            let mut st = state();
            match st.lending.get_mut(id).filter(|l| l.start == start) {
                Some(l) => l.ear.take(),
                None => None,
            }
        };
        if let Some(ear) = ear {
            let id = id.to_string();
            std::thread::spawn(move || {
                ear.stop();
                let mut st = state();
                if st.lending.get(&id).is_some_and(|l| l.start == start) {
                    st.lending.remove(&id);
                }
                drop(st);
                changed();
            });
        }
    }
}

/// `api::EAR_STOP`, from Mac `from`: stops hearing for its listening once the last words heard
/// are on their way, and with `done`, forgets it was lent for it.
pub fn on_stop(from: &str, p: &params::EarStop) {
    let ear = {
        let mut st = state();
        let theirs = st.lending.get(&p.listening).is_some_and(|l| l.device == from);
        if theirs { st.lending.remove(&p.listening).and_then(|l| l.ear) } else { None }
    };
    if let Some(ear) = ear {
        ear.stop();
    }
    if p.done {
        let gone = change(|all| {
            let gone: Vec<String> = all.iter().filter(|l| l.device == from && l.listening == p.listening).map(|l| l.key.clone()).collect();
            all.retain(|l| !(l.device == from && l.listening == p.listening));
            gone
        })
        .unwrap_or_default();
        let mut st = state();
        for key in gone {
            st.told.remove(&remote_key(from, &key));
        }
    }
    changed();
}

/// The listenings this Mac's ear is lent for, by their sessions' keys here (`@<short>:<key>`),
/// as the other Mac last said each stands; before it has, or while it's away, as asked here,
/// with what holds it up. One lent so long ago its listening must have ended is forgotten.
pub fn glances() -> BTreeMap<String, Glance> {
    let now = util::now_ms();
    let all = lent();
    if all.iter().any(|l| now - l.at > LENT_FOR_MS) {
        let _ = change(|all| all.retain(|l| now - l.at <= LENT_FOR_MS));
    }
    let peers = peers();
    let (told, hearing): (HashMap<String, Glance>, Vec<String>) = {
        let st = state();
        (st.told.clone(), st.lending.iter().filter(|(_, l)| l.ear.is_some()).map(|(id, _)| id.clone()).collect())
    };
    all.into_iter()
        .filter(|l| now - l.at <= LENT_FOR_MS)
        .map(|l| {
            let key = remote_key(&l.device, &l.key);
            let name = peers.as_ref().map(|p| p.name(&l.device)).unwrap_or_else(|| "The other Mac".into());
            let connected = peers.as_ref().is_some_and(|p| p.knows(&l.device, peerproto::EARS).is_some());
            let mut glance = told.get(&key).cloned().unwrap_or_else(|| Glance {
                id: l.listening.clone(),
                started_at: l.at,
                role: l.ask.role,
                mic: l.ask.mic,
                playback: l.ask.system || !l.ask.apps.is_empty(),
                apps: l.ask.apps.clone(),
                ..Glance::default()
            });
            // Its paths and where it's heard are that Mac's: here is where it's heard.
            glance.transcript.clear();
            glance.notes.clear();
            glance.heard_on = None;
            if !connected {
                glance.problem = Some(format!("{name} isn't connected. This Mac hears for it again once it is."));
            } else if !hearing.contains(&l.listening) && glance.problem.is_none() {
                glance.waiting = Some(format!("Starting on {name}…"));
            }
            (key, glance)
        })
        .collect()
}

/// Files the ears lent to Mac `from` for its listening `listening` under `session`, the key its
/// session has there now: one that went on as a copy under another (listen.rs `goes_on_as`) is
/// followed. Whether any is lent for it.
fn rekey(all: &mut [Lent], from: &str, listening: &str, session: &str) -> bool {
    let mut any = false;
    for l in all.iter_mut().filter(|l| l.device == from && !l.listening.is_empty() && l.listening == listening) {
        l.key = session.to_string();
        any = true;
    }
    any
}

/// Whether this Mac's ear is lent to Mac `from` for its listening `listening`, now of its session
/// `session`: the key it's lent under, and where it stands, follow the session to that one.
fn follow(from: &str, listening: &str, session: &str) -> bool {
    let all = lent();
    let Some(was) = all.iter().find(|l| l.device == from && !l.listening.is_empty() && l.listening == listening).map(|l| l.key.clone()) else { return false };
    if was != session && change(|all| rekey(all, from, listening, session)).is_ok() {
        let mut st = state();
        if let Some(glance) = st.told.remove(&remote_key(from, &was)) {
            st.told.insert(remote_key(from, session), glance);
        }
        drop(st);
        changed();
    }
    true
}

/// What Mac `from` showed its windows of its `listening`, which this Mac's ear is lent for: shown
/// here, under the key its session has here.
fn shown_here(from: &str, listening: &str, event: &str, mut payload: Value) {
    if ![listen::HEARING, listen::LEVEL, listen::NOTES_WRITTEN].contains(&event) {
        return;
    }
    let Some(session) = payload.get("session").and_then(Value::as_str).map(str::to_string) else { return };
    if !follow(from, listening, &session) {
        return;
    }
    payload["session"] = Value::String(remote_key(from, &session));
    crate::views::emit(event, &payload);
}

/// Where Mac `from` says its `listening`, of its session `session`, stands, for one this Mac's
/// ear is lent for.
fn told_here(from: &str, listening: &str, session: &str, glance: Option<Value>) {
    if !follow(from, listening, session) {
        return;
    }
    let key = remote_key(from, session);
    {
        let mut st = state();
        match glance.and_then(|g| serde_json::from_value::<Glance>(g).ok()) {
            Some(g) => st.told.insert(key, g),
            None => st.told.remove(&key),
        };
    }
    changed();
}

// Borrowing.

/// An ear on another Mac that a listening here hears with (listen.rs), in place of a helper of
/// its own: stopped, finished or dropped, the other Mac is asked to stop hearing.
pub struct Borrowed {
    device: String,
    listening: String,
    /// The connection to that Mac it was asked on: one made since knows nothing of it.
    serial: Option<u64>,
    over: bool,
}

/// Whether Mac `device` can be asked for its ear now: it's connected, and knows how.
pub fn reachable(device: &str) -> bool {
    peers().is_some_and(|p| p.knows(device, peerproto::EARS) == Some(true))
}

/// Whether `device` is a phone that hears for a listening here.
pub fn is_phone(device: &str) -> bool {
    peers().is_some_and(|p| p.knows(device, peerproto::HEARS) == Some(true))
}

/// Whether ending session `key`'s listening ends `l`, or, where `only` names one, whether it's that
/// one, whatever key its session has now: a phone ends one it was apart from, whose session can
/// have begun another since.
pub fn to_end(l: &listen::Listening, key: &str, only: &str) -> bool {
    l.ended_at.is_none() && if only.is_empty() { l.session == key } else { l.id == only }
}

/// Why `l` may hear with another device's ear no more: it needs remote control on here for as long
/// as it goes on, as it did to begin (`api::Reach::Control`), since it tells its session what's
/// said there. One that hears with this Mac's own ear needs none.
pub fn turned_off(l: &listen::Listening, cfg: &crate::config::Config) -> Option<&'static str> {
    (l.ear_on.is_some() && !cfg.devices.remote_control).then_some("remote control was turned off")
}

/// What Mac `device` is called, for words about it.
pub fn name(device: &str) -> String {
    peers().map(|p| p.name(device)).unwrap_or_else(|| "another Mac".into())
}

/// Asks Mac `device` to hear for listening `id` of session `session` here, with `hints`, words
/// likely to be said: it returns once that Mac hears, and what it hears goes to `on` as it's
/// heard, as a helper's events would.
pub fn borrow(device: &str, id: &str, session: &str, hints: Vec<String>, on: impl FnMut(Event) + Send + 'static) -> std::result::Result<Borrowed, Refused> {
    let refused = |message: String| Refused { code: ELSEWHERE.into(), message };
    let peers = peers().ok_or_else(|| refused("Codealong isn't linked with your other devices yet.".into()))?;
    match peers.knows(device, peerproto::EARS) {
        None => return Err(refused(format!("{} isn't connected.", peers.name(device)))),
        Some(false) => return Err(refused(format!("Update Codealong on {} to listen with it.", peers.name(device)))),
        Some(true) => {}
    }
    let serial = peers.serial(device);
    state().borrowed.insert(id.to_string(), Borrowing { device: device.to_string(), session: session.to_string(), on: Arc::new(Mutex::new(Box::new(on))) });
    let asked = actions::ask_device(&peers, api::EAR_START, device, params::EarStart { listening: id.to_string(), key: session.to_string(), hints, ..params::EarStart::default() });
    if let Err(e) = asked {
        state().borrowed.remove(id);
        return Err(refused(e));
    }
    Ok(Borrowed { device: device.to_string(), listening: id.to_string(), serial, over: false })
}

impl Borrowed {
    /// Whether the Mac it hears at was lost since it was asked: it's away, or back on a
    /// connection of its own, which knows nothing of this.
    pub fn lost(&self) -> bool {
        let now = peers().and_then(|p| p.serial(&self.device));
        now.is_none() || now != self.serial
    }

    /// Stops it hearing for now, once its last words are here: whether that Mac said it had.
    pub fn stop(mut self) -> bool {
        self.ask_stop(false)
    }

    /// Stops it hearing for good, its listening ended, once its last words are here.
    pub fn finish(mut self) -> bool {
        self.ask_stop(true)
    }

    fn ask_stop(&mut self, done: bool) -> bool {
        self.over = true;
        let went = peers().is_some_and(|p| actions::ask_device(&p, api::EAR_STOP, &self.device, params::EarStop { listening: self.listening.clone(), done, ..params::EarStop::default() }).is_ok());
        state().borrowed.remove(&self.listening);
        went
    }
}

impl Drop for Borrowed {
    fn drop(&mut self) {
        if self.over {
            return;
        }
        state().borrowed.remove(&self.listening);
        // Asked on a thread of its own: it's dropped where waiting on another Mac would hold up
        // what's heard here. Whether it went doesn't matter: a Mac that can't be asked has lost
        // this one, and stops hearing for it by itself.
        let (device, listening) = (self.device.clone(), self.listening.clone());
        std::thread::spawn(move || {
            if let Some(p) = peers() {
                let _ = actions::ask_device(&p, api::EAR_STOP, &device, params::EarStop { listening, done: false, ..params::EarStop::default() });
            }
        });
    }
}

/// Listening `id` here went on with a copy of its session, under `key` (listen.rs `goes_on_as`):
/// what its windows are shown, and where it stands, go to the Mac whose ear it hears with under
/// that key, which that Mac follows.
pub fn moved(id: &str, key: &str) {
    if let Some(b) = state().borrowed.get_mut(id) {
        b.session = key.to_string();
    }
}

/// Whether the device whose ear a listening hears with may be shown what session `key` says: its
/// notes, its cue. A Mac a boundary group keeps from reading the session isn't (actions.rs
/// `READS_TEXT`), though it hears; a phone runs no agents, so it's you who reads there (`phone`,
/// peers/answer.rs).
fn may_show(board: &crate::model::Board, phone: bool, key: &str) -> bool {
    crate::config::current().is_ok_and(|cfg| may_show_in(&cfg, board, phone, key))
}

fn may_show_in(cfg: &crate::config::Config, board: &crate::model::Board, phone: bool, key: &str) -> bool {
    let from = if phone { actions::From::Phone } else { actions::From::Device };
    actions::boundary_may_read_in(cfg, board, &crate::archived::ArchivedIndex::default(), &from, key).is_ok()
}

/// Tells Mac `device` that listening `id` here, which heard with its ear, has ended, when that ear
/// isn't hearing for it now: it forgets it was asked. On a thread of its own; whether it went
/// doesn't matter, since a lent ear is forgotten in time anyway (`LENT_FOR_MS`).
pub fn done_with(device: &str, id: &str) {
    let (device, listening) = (device.to_string(), id.to_string());
    std::thread::spawn(move || {
        if let Some(p) = peers() {
            let _ = actions::ask_device(&p, api::EAR_STOP, &device, params::EarStop { listening, done: true, ..params::EarStop::default() });
        }
    });
}

/// A step of a listening heard at one of two Macs for a session on the other, from Mac `from`
/// (peers.rs, on that connection's reader, in order).
pub fn arrived(from: &str, ears: Ears) {
    match ears {
        Ears::Heard { listening, events } => {
            let Some(on) = state().borrowed.get(&listening).filter(|b| b.device == from).map(|b| b.on.clone()) else { return };
            let mut on = on.lock().unwrap_or_else(|e| e.into_inner());
            for event in events.into_iter().filter_map(|e| serde_json::from_value::<Event>(e).ok()) {
                on(event);
            }
        }
        Ears::Shown { listening, event, payload } => shown_here(from, &listening, &event, payload),
        Ears::Glance { listening, session, glance } => told_here(from, &listening, &session, glance),
    }
}

/// Shows the Mac whose ear a listening here hears with what this Mac's windows are shown of it
/// (`event`, whose payload names the session), so its windows show it too.
pub fn relay<T: Serialize>(event: &str, payload: &T) {
    let Ok(payload) = serde_json::to_value(payload) else { return };
    let Some(session) = payload.get("session").and_then(Value::as_str) else { return };
    let (going, engine) = {
        let st = state();
        (relaying(&st.borrowed, session), st.engine.clone())
    };
    let (Some(peers), Some(engine)) = (peers(), engine) else { return };
    if going.is_empty() {
        return;
    }
    let board = engine.snapshot().0;
    for (listening, device) in going {
        // A phone shows only where a listening stands (`Ears::Glance`).
        if peers.watches(&device) || !may_show(&board, false, session) {
            continue;
        }
        peers.ears(&device, Ears::Shown { listening, event: event.to_string(), payload: payload.clone() });
    }
}

/// The listenings of session `session` here that hear with another Mac's ear, and those Macs.
fn relaying(borrowed: &HashMap<String, Borrowing>, session: &str) -> Vec<(String, String)> {
    borrowed.iter().filter(|(_, b)| b.session == session).map(|(id, b)| (id.clone(), b.device.clone())).collect()
}

/// Tells each Mac whose ear a listening here hears with where it stands now, as `board` lists it
/// (`Board::listenings`), when that changed since it was last told; and that it isn't hearing any
/// more, once it's not. A Mac a boundary group keeps from the session is told only that it hears.
pub fn relay_glances(board: &crate::model::Board) {
    // Before this one's lock: the devices have one of their own.
    let mut phones: Vec<String> = state().borrowed.values().map(|b| b.device.clone()).collect();
    let peers = peers();
    phones.retain(|d| peers.as_ref().is_some_and(|p| p.watches(d)));
    let going = {
        let mut st = state();
        let mut now: HashMap<(String, String), (String, String)> = HashMap::new();
        for (id, b) in &st.borrowed {
            let Some(glance) = board.listenings.get(&b.session) else { continue };
            let glance = match may_show(board, phones.contains(&b.device), &b.session) {
                true => glance.clone(),
                false => Glance { cue: None, cue_at: 0, ..glance.clone() },
            };
            if let Ok(json) = serde_json::to_string(&glance) {
                now.insert((b.device.clone(), id.clone()), (b.session.clone(), json));
            }
        }
        let mut going: Vec<(String, String, String, Option<Value>)> = now
            .iter()
            .filter(|(at, told)| st.sent.get(*at) != Some(*told))
            .map(|((device, id), (session, json))| (device.clone(), id.clone(), session.clone(), serde_json::from_str(json).ok()))
            .collect();
        going.extend(st.sent.iter().filter(|(at, _)| !now.contains_key(*at)).map(|((device, id), (session, _))| (device.clone(), id.clone(), session.clone(), None)));
        st.sent = now;
        going
    };
    let Some(peers) = peers else { return };
    for (device, listening, session, glance) in going {
        peers.ears(&device, Ears::Glance { listening, session, glance });
    }
}

/// Hears what Mac `device` hands over for listening `id` of session `session` here, as a borrowed
/// ear does, without asking it to hear: for tests of what goes between two Macs.
#[cfg(test)]
pub(crate) fn hear_from(device: &str, id: &str, session: &str, on: impl FnMut(Event) + Send + 'static) {
    state().borrowed.insert(id.to_string(), Borrowing { device: device.to_string(), session: session.to_string(), on: Arc::new(Mutex::new(Box::new(on))) });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_listening_that_goes_on_with_a_copy_of_its_session_is_followed_on_both_macs() {
        // At the session's Mac: what its windows are shown goes to the Mac whose ear it hears
        // with, under the key its session has now.
        hear_from("book000001", "l-moves", "claude:claude:before", |_| {});
        moved("l-moves", "claude:claude:after");
        let st = state();
        assert_eq!(relaying(&st.borrowed, "claude:claude:after"), vec![("l-moves".to_string(), "book000001".to_string())]);
        assert!(relaying(&st.borrowed, "claude:claude:before").is_empty());
        drop(st);
        // At the Mac whose ear it is: the ear lent for that listening is filed under that key,
        // whatever another Mac says of it, and one not yet asked for isn't taken for it.
        let lent = |device: &str, key: &str, listening: &str| Lent { device: device.into(), key: key.into(), listening: listening.into(), ..Lent::default() };
        let mut all = vec![lent("mini000001", "claude:claude:before", "l-moves"), lent("mini000002", "claude:claude:before", "l-moves"), lent("mini000001", "claude:claude:other", "")];
        assert!(rekey(&mut all, "mini000001", "l-moves", "claude:claude:after"));
        assert_eq!(all.iter().map(|l| l.key.as_str()).collect::<Vec<_>>(), vec!["claude:claude:after", "claude:claude:before", "claude:claude:other"]);
        assert!(!rekey(&mut all, "mini000001", "", "claude:claude:after"));
    }

    #[test]
    fn ending_a_listening_by_its_id_leaves_the_one_its_session_has_begun_since() {
        let of = |id: &str, session: &str, ended_at: Option<i64>| listen::Listening { id: id.into(), session: session.into(), ended_at, ..Default::default() };
        let all = [of("l-old", "claude:claude:a", Some(5)), of("l-new", "claude:claude:a", None), of("l-moved", "claude:claude:copy", None)];
        let ends = |key: &str, only: &str| all.iter().find(|l| to_end(l, key, only)).map(|l| l.id.as_str());
        assert_eq!(ends("claude:claude:a", ""), Some("l-new"));
        assert_eq!(ends("claude:claude:a", "l-old"), None, "it's over, and the newer isn't what was meant");
        assert_eq!(ends("claude:claude:before", "l-moved"), Some("l-moved"));
        assert_eq!(ends("claude:claude:b", ""), None);
    }

    #[test]
    fn remote_control_turned_off_ends_what_hears_with_another_devices_ear_and_nothing_else() {
        use listen::{Hearer, Listening, Step, Talking};
        const NOW: i64 = 1_000_000_000_000;
        let mut cfg = crate::config::Config::default();
        let here = Listening { id: "l-here".into(), session: "claude:claude:a".into(), started_at: NOW - 60_000, heard_at: NOW - 2000, told_at: NOW - 60_000, lines: 4, told: 4, ..Default::default() };
        let there = Listening { ear_on: Some("phone00001".into()), on_phone: true, ..here.clone() };
        cfg.devices.remote_control = true;
        assert_eq!((turned_off(&here, &cfg), turned_off(&there, &cfg)), (None, None));
        cfg.devices.remote_control = false;
        let step = |l: &Listening, hearer| listen::step(l, hearer, NOW, 20_000, turned_off(l, &cfg), Talking::default());
        // Whatever its session is doing, or whether the board has it.
        for hearer in [Some(Hearer { busy: false, live: true }), Some(Hearer { busy: true, live: true }), None] {
            assert_eq!(step(&there, hearer), Step::End("remote control was turned off".into()));
        }
        let idle = Some(Hearer { busy: false, live: true });
        assert_eq!(step(&here, idle), Step::Wait);
        // Ended, its session is told so, with what was said before.
        assert_eq!(step(&Listening { ended_at: Some(NOW), lines: 5, ..there }, idle), Step::Tell { from: 5, to: 5, last: true });
    }

    #[test]
    fn what_a_session_in_a_boundary_group_says_is_shown_on_your_phone_and_not_another_mac() {
        use crate::config::{BoundaryCfg, Config};
        let cfg = Config { boundaries: vec![BoundaryCfg { name: "Northwind".into(), accounts: vec!["northwind".into()], ..Default::default() }], ..Default::default() };
        let of = |account: &str, id: &str| crate::model::Session { account: account.into(), ..crate::fixtures::session(id) };
        let board = crate::model::Board { lanes: vec![crate::fixtures::lane("/work/app", vec![of("northwind", "claude:northwind:one"), of("claude", "claude:claude:two")])], ..Default::default() };
        assert!(may_show_in(&cfg, &board, true, "claude:northwind:one"), "a coach there has its lines read on your phone");
        assert!(!may_show_in(&cfg, &board, false, "claude:northwind:one"));
    }

    #[test]
    fn an_event_heard_goes_to_another_mac_and_reads_back_as_it_was() {
        let events = [
            Event::Partial { source: "You".into(), text: "and one".into() },
            Event::Final { source: "Them".into(), text: "And one more thing.".into(), at: 1_000, until: 2_000 },
            Event::Level { source: "Them".into(), level: 0.25 },
            Event::Ready,
            Event::Failed(Refused { code: "denied".into(), message: "No.".into() }),
            Event::Closed { last_words: vec!["gone".into()] },
        ];
        for event in events {
            let went = serde_json::to_value(&event).unwrap();
            assert_eq!(serde_json::from_value::<Event>(went).unwrap(), event);
        }
    }
}
