//! Side conversations: something asked about a session without telling the session. Codealong
//! runs a throwaway copy of the session's conversation as far as it's written (Claude Code: a
//! headless fork that keeps no record; Codex: an ephemeral fork of the thread; Antigravity: a
//! fresh headless `agy -p` stream-json run seeded with the session's transcript, whose throwaway
//! `conversation_id` is hidden from Codealong's board), asks the copy,
//! and shows what it says beside the session. The session never hears of it and carries on. The
//! copy may do what the session itself may without asking (`Adapter::side`), and is told to look
//! and answer, changing something only when a question asks for that change in so many words: as
//! Codex's own `/side` has it. Claude Code and Codex keep no record of the copy; Antigravity's
//! throwaway run writes a record of its own that Codealong filters out (`antigravity/side.rs`). Closing it gives the
//! session's box back at once, but a copy that's answering answers what it was asked first and
//! only then ends (`close`, `Side::closed`), so an answer asked for is never lost to a close;
//! quitting Codealong is the end of it.
//!
//! What was asked and answered is Codealong's to keep (`sides.json`), so a side conversation
//! can be read after it's closed (`past`, a closed one still answering as it answers), with what
//! the copy did to answer. A question asked as one is read goes on in it, in a new copy told what
//! was said (`Reading`).
//!
//! A PR's questions are a side conversation too, by the PR's key (`ask_pr`): nobody's copy, but a
//! conversation of its own on an account you pick (`Adapter::fresh_side`), in a checkout of the
//! PR's repo here, handed the PR's description, discussion and whole diff to read, since it may
//! run little or nothing of `gh` (Claude Code's only its lookups, `claude/side.rs`
//! `PR_LOOKUPS`). It only looks, and is kept, closed and read as a session's is.
//!
//! Each harness says how its copy runs and how to talk to it (`Adapter::side`: a `Recipe`, the
//! process and a `Dialect` for its lines). This module runs the processes, keeps what was asked
//! and answered, and tells the windows as an answer is written. A session has one side
//! conversation open at a time, and any number closed and still answering; what's asked while the
//! copy answers waits its turn.
//!
//! Every side conversation is behind one lock, which the windows take to ask about theirs, so
//! nothing is written to a copy under it: a copy's lines are put in order for a thread of its own
//! to write (`Proc::out`), however long the copy takes to read them.
//!
//! The board lists each session's side conversations, kept and open, without what was said
//! (`glances`, `Board::sides`): its row counts them and lists the one answering under it, as it
//! does its helpers, and its header names each. The board is made again whenever that list would
//! change (`init`'s `changed`), not as an answer is written.
//!
//! Finishing what it was asked is a turn ending: the session waits on you for it until you've
//! seen it (`Open::answered_at`, `board::apply_side_answer`). A question asked of it, or Close
//! with nothing left to answer, says you've read it. A PR's has no session to wait on you.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::config::Config;
use crate::model::{Board, Lane, Origin, PrItem};
use crate::rpc;
use crate::store;
use crate::util::{now_ms, truncate};

/// What a copy is told before its first question, so it answers instead of carrying on with
/// the work it remembers. Codex's `/side` says much the same to its copy.
pub const RULES: &str = "This is a side conversation. Everything before this is a copy of a conversation that carries on elsewhere without you: it's here for reference only. Don't continue, finish or repeat any task, plan or tool call from it. Answer what's asked from here on, briefly. You may read files and run commands that only look, to answer well. Don't change files, git state, settings or anything else unless what's asked here asks for that change in so many words; then make only that change, keep it small, and keep out of the way of the work the main conversation is doing. When what's asked is more than that, such as carrying out a plan or work of many steps, don't start it here: say in a line that /fork, then what to do, typed in this box, has another copy of the conversation do it in the background, told what was said here, or that you can tell the main conversation to. Don't start subagents. Nothing said here reaches the main conversation unless what's asked here asks you to tell it something: then send it that, written for it to act on, since it never saw what was said here, and say in a line that you did.";

/// The rules a copy of session `key` is told (`RULES`), with how to tell that session something:
/// the `codealong` command, which says it's from the session's side conversation (`SIDE_VAR`).
pub fn rules(key: &str) -> String {
    format!("{RULES} The main conversation is Codealong session {key}; `codealong session send {key} \"<the message>\"`, run as a command of its own, tells it, saying it comes from its side conversation.")
}

/// Set on every copy to a secret of its own (`spawn`), which `codealong session send` run by the
/// copy hands on (cli/session.rs `session_send`): a message to its session that carries it is the
/// side conversation's (`sent_by_copy`). A secret rather than the session's key, which any other
/// session's agent could name to have its message claim what the side conversation's may. A PR's
/// conversation has one too, and no session to tell.
pub const SIDE_VAR: &str = "CODEALONG_SIDE";

/// How long a copy that isn't answering is kept running for a follow-up.
const IDLE: Duration = Duration::from_secs(15 * 60);

/// How many side conversations are kept to read later, the latest ones.
const KEPT: usize = 300;

/// How many of a turn's tool calls are kept, the first ones.
const TOOLS: usize = 200;

/// A side conversation, a question and its answer, and one as it's kept: the types another
/// device reads them in too (`Msg::Side`, `api::SIDE_GET`, `api::SIDE_PAST`).
pub use codealong_peer::api::{Side, SideKept as Kept, SideTurn as Turn};
pub use codealong_model::side::Glance;

/// What a line from a copy's process means.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// More of the answer.
    Said(String),
    /// A tool it started, as a line.
    Tool(String),
    /// The answer is finished, or it ended with this in the way.
    Done(Option<String>),
    /// A native mid-turn steer (`Dialect::steer`) took over the running turn: the active turn
    /// ends cleanly and the front queued turn becomes active without sending `Dialect::ask`.
    Steered,
}

/// How a dialect handles sending a prompt immediately while a turn is running.
#[derive(Debug, Clone, PartialEq)]
pub enum Steer {
    /// Native mid-turn steer is in flight (Codex `turn/steer`, Antigravity `agy acp` concurrent
    /// `session/prompt`): `Event::Steered` confirms it took over, or the dialect interrupts the
    /// active turn so `Event::Done` starts the queued prompt.
    Pending(Vec<Value>),
    /// Interrupt the active turn first (Claude Code `control_request` interrupt, or a dialect
    /// still handshaking); once `Event::Done` arrives (synchronously in `0` or later), `side.rs`
    /// immediately starts the queued prompt via `Dialect::ask`.
    InterruptFirst(Vec<Event>, Vec<Value>),
}

/// How to talk to one harness's copy: JSON lines to its stdin, JSON lines from its stdout.
/// It only turns lines into lines, so it's tested without a process.
pub trait Dialect: Send {
    /// What to write as the process starts.
    fn open(&mut self) -> Vec<Value>;
    /// What to write to ask it `text`. The first question may wait in here until the copy is
    /// made (`hear` then writes it).
    fn ask(&mut self, text: &str) -> Vec<Value>;
    /// What a line it wrote means, and what to write back.
    fn hear(&mut self, line: &Value) -> (Vec<Event>, Vec<Value>);
    /// Stops the active turn cleanly, keeping the copy alive for follow-ups. Returns any
    /// synchronous events (e.g. cancelling a prompt buffered before handshake finished) and lines
    /// to write to the copy.
    fn interrupt(&mut self) -> (Vec<Event>, Vec<Value>) {
        (Vec::new(), Vec::new())
    }
    /// Sends `text` immediately while a turn is running (native steer or interrupt-first).
    fn steer(&mut self, _text: &str) -> Steer {
        let (events, lines) = self.interrupt();
        Steer::InterruptFirst(events, lines)
    }
}

/// The process that runs a copy (`Adapter::side`).
pub struct Recipe {
    /// Found on the PATH Codealong gives the programs it runs, unless it's a path.
    pub program: PathBuf,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    /// What it mustn't inherit from the app.
    pub unset: Vec<&'static str>,
    pub dialect: Box<dyn Dialect>,
}

struct Proc {
    /// Which of the session's copies this is: a line from an earlier one is dropped.
    id: u64,
    pid: u32,
    /// Its process, which ends with this.
    client: rpc::Client,
    dialect: Box<dyn Dialect>,
    /// The lines to write to it, a batch at a time, in the order they're made: its writer
    /// (`writer`) writes them, and ends once this goes.
    out: Sender<Vec<Value>>,
    /// What its environment has in `SIDE_VAR`.
    secret: String,
    /// Every session key this copy has been associated with (its original key at spawn time plus
    /// any moved-to copy keys from `follow`), so a running copy instructed with the pre-move key
    /// still authenticates as `Sender::Side` after its session moves.
    keys: Vec<String>,
}

struct QueuedTurn {
    id: String,
    sent: String,
    pending_id: Option<String>,
}

struct Open {
    side: Side,
    /// The session's title, for the record.
    title: String,
    started_at: i64,
    /// What was asked while it was answering, in order: the turns after the one it's on, each
    /// keyed by its `Turn::id`, paired with the open question id (if any) on the main session
    /// when that turn was submitted.
    queue: VecDeque<QueuedTurn>,
    /// The open answerable question id on the main session when the currently running turn was
    /// asked, so a side reply meant for question A never resolves a newer question B.
    pending_id: Option<String>,
    proc: Option<Proc>,
    used: Instant,
    /// When it finished what it was asked (`finished`), for its session to wait on you for, until
    /// it's asked again or closed with nothing left to answer.
    answered_at: Option<i64>,
    /// The user explicitly stopped the running turn (`stop`): keep partial output, mark it
    /// `"Stopped."`, don't mark `answered_at`, and escalate a second stop to ending the copy.
    stopping: bool,
    /// The running turn is being interrupted/steered for a Send-now prompt at the front of `queue`,
    /// so its completion ends cleanly without an interrupt error and immediately starts the prompt.
    redirecting: bool,
}

impl Open {
    fn new(side: Side, title: String, started_at: i64, proc: Option<Proc>) -> Self {
        Self { side, title, started_at, queue: VecDeque::new(), pending_id: None, proc, used: Instant::now(), answered_at: None, stopping: false, redirecting: false }
    }
}

#[derive(Default)]
struct State {
    open: HashMap<String, Open>,
    /// The ones closed while their copies answered, until the copies have answered.
    closing: Vec<Open>,
    /// What's kept of each one closed with nothing to answer, by id, while that's written to
    /// sides.json (`put_away`): a question asked of it meanwhile goes on from this (`ask_with`).
    keeping: HashMap<String, Kept>,
    /// PIDs of one-shot background helpers (`run_recipe_once`) currently running, so `runs(pid)`
    /// keeps their harness processes off the board and out of permission hooks.
    oneshot_pids: std::collections::HashSet<u32>,
    /// Copies the server's previous build started that still ran as this one began
    /// (`side-copies.json`, `take_over_copies`).
    inherited: Vec<Running>,
    next: u64,
    /// Monotonic revision counter stamped onto every `Side` emitted to windows (`Side::rev`).
    rev: u64,
}

/// Wall-clock microseconds since Unix epoch, used as a floor for `State::rev` so `Side::rev`
/// stays strictly monotonic across server restarts while remaining an exact JS `number`
/// (`< Number.MAX_SAFE_INTEGER`, 2^53 - 1) until the year 2255.
fn now_us() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_micros().min(u64::MAX as u128) as u64)
        .unwrap_or(0)
}

impl State {
    fn next_rev(&mut self) -> u64 {
        self.next_rev_at(now_us())
    }

    fn next_rev_at(&mut self, now_us: u64) -> u64 {
        self.rev = self.rev.saturating_add(1).max(now_us.max(1));
        self.rev
    }

    /// Floors `self.rev` past a saved conversation's `last_at` millisecond timestamp (+1 ms -> µs)
    /// so reopening it after a server restart advances `rev` even if the wall clock stepped back.
    fn floor_rev_from_kept(&mut self, last_at_ms: i64) {
        let floor = (last_at_ms.max(0) as u64).saturating_add(1).saturating_mul(1_000);
        self.rev = self.rev.max(floor);
    }
    /// The side conversation copy `id` answers: its open one or one closed while it answered,
    /// resolved by the stable copy `id` so a session move (`follow`) that rekeys an open copy
    /// never strands its running process's output or exit callbacks.
    fn of_copy(&mut self, id: u64) -> Option<&mut Open> {
        self.open.values_mut().chain(&mut self.closing).find(|o| o.proc.as_ref().is_some_and(|p| p.id == id))
    }

    /// The open ones and those closed while they answer, as the board lists them, by key.
    fn glances(&self) -> Vec<(String, Glance)> {
        self.open.values().chain(&self.closing).filter(|o| !o.side.turns.is_empty()).map(|o| (o.side.key.clone(), glance_of_open(o))).collect()
    }

    /// The copies' processes, those of one-shot helpers too: what `runs` goes by, with `inherited`.
    fn copies(&self) -> impl Iterator<Item = u32> + '_ {
        let open = self.open.values().chain(&self.closing).filter_map(|o| o.proc.as_ref().map(|p| p.pid));
        self.oneshot_pids.iter().copied().chain(open)
    }

    /// Takes out the one closed while it answered whose record is `id`.
    fn take_closing(&mut self, id: &str) -> Option<Open> {
        let at = self.closing.iter().position(|o| o.side.id == id)?;
        Some(self.closing.remove(at))
    }

    /// Takes out the one closed while it answered whose session is `key` and record is `id`.
    fn take_closing_for(&mut self, key: &str, id: &str) -> Option<Open> {
        let at = self.closing.iter().position(|o| o.side.key == key && o.side.id == id)?;
        Some(self.closing.remove(at))
    }

    /// `take_closing`, once it has answered all it was asked: one asked again as it was read,
    /// and closed again, is answering again.
    fn take_answered(&mut self, id: &str) -> Option<Open> {
        let at = self.closing.iter().position(|o| o.side.id == id && !o.side.running)?;
        Some(self.closing.remove(at))
    }
}

fn state() -> std::sync::MutexGuard<'static, State> {
    the_state().lock().unwrap_or_else(|e| e.into_inner())
}

fn the_state() -> &'static Mutex<State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE.get_or_init(Default::default)
}

/// What the engine's thread asks of the state (`glances`, `runs`), as it was just before a copy's
/// process is started under the state's lock: a start takes as long as the Mac does to load its
/// program, and every change waits on that thread.
struct Before {
    /// `State::glances`.
    glances: Vec<(String, Glance)>,
    /// `State::runs`.
    copies: Vec<u32>,
    inherited: Vec<Running>,
}

/// There while a copy is being started.
type BeforeStart = Mutex<Option<Before>>;

static STARTING: BeforeStart = Mutex::new(None);

/// A start under the lock, noted in its `BeforeStart` from `of` until it's dropped.
struct Starting<'a>(&'a BeforeStart);

impl Starting<'_> {
    fn of<'a>(st: &State, before: &'a BeforeStart) -> Starting<'a> {
        *before.lock().unwrap_or_else(|e| e.into_inner()) = Some(Before { glances: st.glances(), copies: st.copies().collect(), inherited: st.inherited.clone() });
        Starting(before)
    }
}

impl Drop for Starting<'_> {
    fn drop(&mut self) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

/// What `is` says of the state, or while a copy is being started, what `was` says of it just
/// before. Anything else done under the lock is over in moments, and waited for.
fn unless_starting<T>(state: &Mutex<State>, before: &BeforeStart, is: impl Fn(&State) -> T, was: impl Fn(&Before) -> T) -> T {
    loop {
        match state.try_lock() {
            Ok(st) => return is(&st),
            Err(std::sync::TryLockError::Poisoned(e)) => return is(&e.into_inner()),
            Err(std::sync::TryLockError::WouldBlock) => {}
        }
        if let Some(before) = before.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            return was(before);
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// What `glances` lists of the open ones, without waiting for a copy that's being started: once
/// that's over the board is composed again (`changed`).
fn live_glances(state: &Mutex<State>, before: &BeforeStart) -> Vec<(String, Glance)> {
    unless_starting(state, before, State::glances, |was| was.glances.clone())
}

/// Runs `f` while a copy's process is being started, here one that never gets going by itself: for
/// other modules' tests of what mustn't wait for it.
#[cfg(test)]
pub(crate) fn while_starting<T>(f: impl FnOnce() -> T) -> T {
    let st = state();
    let _starting = Starting::of(&st, &STARTING);
    f()
}

type Notify = Box<dyn Fn(Side) + Send + Sync>;
static NOTIFY: OnceLock<Notify> = OnceLock::new();
static CHANGED: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

/// Whether what's asked and answered is kept (`sides.json`): by the app, not by a check from
/// the command line or a test.
static KEEPS: AtomicBool = AtomicBool::new(false);

/// Whether the server is keeping side conversations on disk (`KEEPS`).
pub fn keeps() -> bool {
    KEEPS.load(Ordering::Relaxed)
}

/// Tells `notify` whenever a side conversation changes, and `changed` whenever what `glances`
/// lists may have (one asked, answered, ended, closed or forgotten), keeps them to read later,
/// and ends copies left idle.
pub fn init(notify: impl Fn(Side) + Send + Sync + 'static, changed: impl Fn() + Send + Sync + 'static) {
    if NOTIFY.set(Box::new(notify)).is_err() {
        return;
    }
    let _ = CHANGED.set(Box::new(changed));
    KEEPS.store(true, Ordering::Relaxed);
    std::thread::spawn(|| loop {
        std::thread::sleep(Duration::from_secs(60));
        end_idle(IDLE);
    });
}

fn notify(side: Side) {
    if let Some(f) = NOTIFY.get() {
        f(side);
    }
}

/// What `glances` lists may have changed.
fn changed() {
    if let Some(f) = CHANGED.get() {
        f();
    }
}

/// Every side conversation, kept, open or closed and still answering, as the board lists them
/// (`Glance`): by the session's or PR's key, the latest started first.
pub fn glances() -> BTreeMap<String, Vec<Glance>> {
    glances_of(&kept_glances(), live_glances(the_state(), &STARTING))
}

/// The kept ones and the open ones by key, an open one in place of what's kept of it, the latest
/// started first.
fn glances_of(kept: &[(String, Glance)], open: Vec<(String, Glance)>) -> BTreeMap<String, Vec<Glance>> {
    let mut by: BTreeMap<String, Vec<Glance>> = BTreeMap::new();
    let still: Vec<(String, Glance)> = kept.iter().filter(|(_, k)| !open.iter().any(|(_, o)| o.id == k.id)).cloned().collect();
    for (key, g) in still.into_iter().chain(open) {
        by.entry(key).or_default().push(g);
    }
    for list in by.values_mut() {
        list.sort_by(|a, b| b.started_at.cmp(&a.started_at).then_with(|| b.id.cmp(&a.id)));
    }
    by
}

fn glance_of_open(o: &Open) -> Glance {
    let s = &o.side;
    let last_at = s.turns.iter().map(|t| t.at).max().unwrap_or(o.started_at);
    Glance { id: s.id.clone(), question: first_line(s.turns.first().map_or("", |t| t.question.as_str())), asked: s.turns.len(), running: s.running, open: !s.closed, started_at: o.started_at, last_at, answered_at: o.answered_at }
}

fn glance_of_kept(k: &Kept) -> Glance {
    Glance { id: k.id.clone(), question: first_line(k.turns.first().map_or("", |t| t.question.as_str())), asked: k.turns.len(), running: false, open: false, started_at: k.started_at, last_at: k.last_at, answered_at: k.answered_at }
}

fn first_line(text: &str) -> String {
    truncate(text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or(""), 200)
}

/// What's kept, as `glances` lists it: sides.json read once, and again after each change made
/// here (`keep`, `forget`). Read under the lock, so a read that began before a change can't put
/// back what the change replaced.
fn kept_glances() -> Vec<(String, Glance)> {
    let mut cache = kept_cache();
    cache.get_or_insert_with(|| load(&store_path()).iter().map(|k| (k.key.clone(), glance_of_kept(k))).collect()).clone()
}

fn kept_cache() -> std::sync::MutexGuard<'static, Option<Vec<(String, Glance)>>> {
    static CACHE: Mutex<Option<Vec<(String, Glance)>>> = Mutex::new(None);
    CACHE.lock().unwrap_or_else(|e| e.into_inner())
}

/// The session's side conversation, if it has one.
pub fn get(key: &str) -> Option<Side> {
    state().open.get(key).map(|o| o.side.clone()).filter(|s| !s.turns.is_empty())
}

/// Whether `pid` is a copy's process, a closed one's still answering too, or one the server's
/// previous build started. Claude Code lists a copy among an account's live sessions while it
/// runs, and Codealong's own permission hook hears from it: neither is a session.
///
/// It doesn't wait for a copy that's being started: the engine's thread asks it of every session
/// Claude Code lists. That copy itself, which may be up and listed before its start is over, is told
/// by what it was started with (`started_as_copy`).
pub fn runs(pid: u32) -> bool {
    runs_in(the_state(), &STARTING, pid, started_as_copy)
}

fn runs_in(state: &Mutex<State>, before: &BeforeStart, pid: u32, being_started: impl Fn(u32) -> bool) -> bool {
    let inherited = |all: &[Running]| is_running(all, pid, crate::procs::proc_start_ms);
    unless_starting(
        state,
        before,
        |st| st.copies().any(|p| p == pid) || inherited(&st.inherited),
        |was| was.copies.contains(&pid) || inherited(&was.inherited) || being_started(pid),
    )
}

/// Whether this server started `pid` as a copy: a child of its own with a copy's secret in its
/// environment (`SIDE_VAR`). What a copy starts has the secret too, and another parent.
fn started_as_copy(pid: u32) -> bool {
    crate::procs::parent_pid(pid) == Some(std::process::id()) && crate::procs::environment(pid).is_some_and(|env| env.contains_key(SIDE_VAR))
}

/// A copy goes on with its turn when the server that started it becomes a new build (serve.rs
/// `hand_over`), which doesn't take it over: Claude Code's ran on for over half a minute with its
/// input and output closed, still listed among the account's live sessions (2.1.334,
/// 2026-12-02), and the new build knew nothing of it. So each copy's process is written down as
/// it starts (`note_running`), by its start time too, which a later process given the same pid
/// doesn't share, and the next build reads the ones still running (`take_over_copies`).
const COPIES_WHAT: &str = "the processes of the side conversations' copies";

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
struct Running {
    pid: u32,
    started: i64,
}

/// Takes in the copies the server's previous build started that still run, for `runs`: called by
/// the server before the engine's first scan (serve.rs `start`), which would list one otherwise.
pub fn take_over_copies() {
    state().inherited = still_running(&store::read_or_default::<Vec<Running>>(&copies_path()), crate::procs::proc_start_ms);
}

fn copies_path() -> PathBuf {
    crate::config::support_dir().join("side-copies.json")
}

/// The ones of `all` still running, by `start_of` (a process's start time).
fn still_running(all: &[Running], start_of: impl Fn(u32) -> Option<i64>) -> Vec<Running> {
    all.iter().copied().filter(|r| start_of(r.pid) == Some(r.started)).collect()
}

/// Whether `pid` is one of `all`, still running.
fn is_running(all: &[Running], pid: u32, start_of: impl Fn(u32) -> Option<i64>) -> bool {
    all.iter().any(|r| r.pid == pid && start_of(pid) == Some(r.started))
}

/// Writes down copy process `pid` in `path`, letting go of the ones that have ended.
fn note_running(path: &Path, pid: u32) {
    let Some(started) = crate::procs::proc_start_ms(pid) else { return };
    let _ = store::noted(path, store::change(path, COPIES_WHAT, |all: &mut Vec<Running>| {
        *all = still_running(all, crate::procs::proc_start_ms);
        all.push(Running { pid, started });
        true
    }));
}

/// Finds the live open or closing side conversation owned by `key` (or moved from `key`) whose
/// running copy carries `secret` (`SIDE_VAR`).
fn find_copy<'a>(st: &'a State, key: &str, secret: &str) -> Option<&'a Open> {
    if secret.is_empty() {
        return None;
    }
    st.open.values().chain(&st.closing).find(|o| {
        o.proc
            .as_ref()
            .is_some_and(|p| p.secret == secret && (o.side.key == key || p.keys.iter().any(|k| k == key)))
    })
}

/// The id of the copy of session `key` that runs with `secret` (`SIDE_VAR`): its open side
/// conversation's, or a closed one's still answering. None where `secret` is none of theirs:
/// a copy that has ended sends nothing, though what it left running still has the variable.
pub fn sent_by_copy(key: &str, secret: &str) -> Option<String> {
    find_copy(&state(), key, secret).map(|o| o.side.id.clone())
}

/// The open answerable question id that was active on session `key` when the turn currently
/// running in the copy with `secret` (`SIDE_VAR`) was asked (`Open::pending_id`).
pub fn copy_pending_id(key: &str, secret: &str) -> Option<String> {
    find_copy(&state(), key, secret).and_then(|o| o.pending_id.clone())
}

/// Asks the session's copy `text`, making the copy when there's none, and returns the side
/// conversation with the question in it. The answer comes through `init`'s `notify`. Asked as a
/// window shows one of the session's side conversations (`from`, its id), it goes on in that
/// one (`Reading`). `pending_id` records the main session's currently open answerable question id
/// at the moment the user asked, so any side reply sent during that turn can resolve only that
/// exact question and never hijack a later question.
pub fn ask(board: &Board, cfg: &Config, key: &str, text: &str, from: Option<&str>, pending_id: Option<String>, now: bool) -> Result<Side> {
    let text = text.trim();
    if text.is_empty() {
        bail!("Ask it something: /side, then your question.");
    }
    let kept_in = store_path();
    ask_with_opts(key, text, reading(from, &kept_in), None, pending_id, now, || recipe(board, cfg, key))
}

/// The side conversation a window showed as a question was asked, which the question goes on in:
/// asked while you read one, it's for that one, not for a new copy that knows none of it
/// (2026-10-25). It's the open one from then on, and the one open before is closed, as Close
/// closes it. A closed one still answering is asked as its copy answers; any other gets a new
/// copy, told first what was asked and answered in it (`goes_on_from`).
struct Reading<'a> {
    id: &'a str,
    /// Where what's kept of it is read (`sides.json`).
    kept_in: &'a Path,
}

fn reading<'a>(from: Option<&'a str>, kept_in: &'a Path) -> Option<Reading<'a>> {
    Some(Reading { id: from.map(str::trim).filter(|id| !id.is_empty())?, kept_in })
}

/// What a question to a deleted side conversation is told.
const DELETED: &str = "That side conversation has been deleted. Ask again to start a new one.";

/// What a new copy is asked first when its side conversation was asked things before, by a copy
/// that has ended: what was asked and answered, then the question. The copy is of the session as
/// it is now, which may have gone on since.
fn goes_on_from(turns: &[Turn], text: &str) -> String {
    format!("This side conversation began with an earlier copy of the conversation, which has ended, so the conversation above may have gone on since. What you were asked there, and what you answered, oldest first:\n{}\nGo on from there. What you're asked now:\n\n{text}", said(turns, true))
}

/// What a fork of the session is asked first when it's forked from side conversation `id`
/// (`/fork` in its box, actions.rs `fork`): what was asked and answered there, which the session
/// never saw, then `text`, what the fork is to do. It's told which session it was forked from,
/// so that what it's asked can have it tell that one something, and nothing more: it carries on
/// unaware unless it's asked to.
pub fn fork_prompt(key: &str, id: &str, text: &str) -> Result<String> {
    let text = text.trim();
    if text.is_empty() {
        bail!("Say what the copy should do: /fork, then what to do.");
    }
    let Some(turns) = said_in(key, id, &store_path()) else { bail!("That side conversation has been deleted, so there's nothing to fork it with.") };
    Ok(forked_with(key, &turns, text))
}

fn forked_with(key: &str, turns: &[Turn], text: &str) -> String {
    format!("Before this copy of the conversation was made, I asked another copy of it some questions on the side, which the original conversation never saw. What I asked there, and what it answered, oldest first:\n{}\nThe original conversation carries on without you, as Codealong session {key}. What I want from you now:\n\n{text}", said(turns, false))
}

/// Side conversation `id` of `key`'s questions and answers, as far as they've gone: the open one,
/// one closed and still answering, one being kept, or what's kept in `kept_in`. None once it's
/// been deleted.
fn said_in(key: &str, id: &str, kept_in: &Path) -> Option<Vec<Turn>> {
    let live = {
        let st = state();
        let open = st.open.get(key).into_iter().chain(&st.closing).find(|o| o.side.key == key && o.side.id == id).map(|o| o.side.turns.clone());
        open.or_else(|| st.keeping.get(id).filter(|k| k.key == key).map(|k| k.turns.clone()))
    };
    live.or_else(|| past_in(kept_in, key).into_iter().find(|k| k.id == id).map(|k| k.turns))
}

/// What was asked and answered in a side conversation, oldest first, each in tags of its own.
/// What was pasted with a question goes as its path to a copy (`paths`), as it did then
/// (`ask_with`), and as it was typed to a fork, whose start makes of it what it makes of any
/// prompt's (Claude Code's `background_args`, which knows only the folder and name).
fn said(turns: &[Turn], paths: bool) -> String {
    let mut said = String::new();
    for t in turns {
        let answer = t.answer.trim();
        let answer = match &t.error {
            // Still being answered: a fork made meanwhile has what's written so far.
            _ if !t.done && answer.is_empty() => "(Not answered yet.)".to_string(),
            _ if !t.done => format!("{answer}\n(Still being answered.)"),
            _ if !answer.is_empty() => answer.to_string(),
            Some(why) => format!("(No answer: {why})"),
            None => "(No answer.)".to_string(),
        };
        let question = t.question.trim();
        let question = if paths { crate::attachments::expand(question, crate::attachments::Style::Path) } else { question.to_string() };
        said.push_str(&format!("\n<question>\n{question}\n</question>\n<answer>\n{answer}\n</answer>\n"));
    }
    said
}

/// The model and effort a conversation of its own runs on, as the agent menu picks them with its
/// account (`Adapter::fresh_side`); none for the account's own.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RunsOn<'a> {
    pub model: Option<&'a str>,
    pub effort: Option<&'a str>,
}

/// Asks about a PR in a conversation of its own (`key` is the PR's, `owner/name#number`): an
/// agent on `account`, on the model and effort in `on`, that reads the PR and the code around it
/// and changes nothing (`Adapter::fresh_side`), made when there's none, as a session's copy is.
/// From there it's a side conversation like a session's, asked, closed, kept and read the same
/// way by the PR's key, and nobody's copy: the PR and GitHub hear nothing of it. A question asked
/// while one is open goes to it, on whatever it was made on, and one asked as a window shows
/// another (`from`) goes on in that one, as a session's does.
/// Normalizes a PR conversation's model and effort, falling back to the account's configured
/// default effort (`[harnesses.<h>]` or `[[accounts]] effort`) when no explicit effort was picked.
fn resolved_pr_on<'a>(cfg: &'a Config, account: &str, on: RunsOn<'a>) -> RunsOn<'a> {
    let acct = cfg.accounts.iter().find(|a| a.name == account);
    RunsOn {
        model: on.model.map(str::trim).filter(|m| !m.is_empty()),
        effort: on.effort.map(str::trim).filter(|e| !e.is_empty()).or_else(|| acct.and_then(|a| cfg.default_effort_for(a))),
    }
}

pub fn ask_pr(board: &Board, cfg: &Config, key: &str, account: &str, on: RunsOn, text: &str, from: Option<&str>) -> Result<Side> {
    let text = text.trim();
    if text.is_empty() {
        bail!("Ask it something about the PR.");
    }
    let on = resolved_pr_on(cfg, account, on);
    if let Some(m) = on.model.filter(|m| !crate::start::valid_model(m)) {
        bail!("{m:?} isn't a model name Codealong can start an agent on.");
    }
    if let Some(e) = on.effort.filter(|e| !crate::start::effort_levels().contains(e)) {
        bail!("{e:?} isn't an effort level Codealong knows.");
    }
    let kept_in = store_path();
    ask_with(key, text, reading(from, &kept_in), Some((account, on)), || pr_recipe(board, cfg, key, account, on))
}

/// Asks `key`'s side conversation `text`, the open one or the one being read, making its process
/// with `made` when there's none, on the account, model and effort the asker chose, where they
/// chose them.
fn ask_with(key: &str, text: &str, reading: Option<Reading>, chosen: Option<(&str, RunsOn)>, made: impl FnOnce() -> Result<(Recipe, PathBuf, String)>) -> Result<Side> {
    ask_with_opts(key, text, reading, chosen, None, false, made)
}

#[cfg(test)]
fn ask_with_pending(key: &str, text: &str, reading: Option<Reading>, chosen: Option<(&str, RunsOn)>, pending_id: Option<String>, made: impl FnOnce() -> Result<(Recipe, PathBuf, String)>) -> Result<Side> {
    ask_with_opts(key, text, reading, chosen, pending_id, false, made)
}

fn ask_with_opts(key: &str, text: &str, reading: Option<Reading>, chosen: Option<(&str, RunsOn)>, pending_id: Option<String>, send_now: bool, made: impl FnOnce() -> Result<(Recipe, PathBuf, String)>) -> Result<Side> {
    // Pasted files and screenshots go as their paths, which the copy reads, as they do to a session
    // (send.rs); the question shows as it was typed.
    let sent = crate::attachments::expand(text, crate::attachments::Style::Path);
    // One read that's the open one is simply asked.
    let is_open = |st: &State, id: &str| st.open.get(key).is_some_and(|o| o.side.id == id);
    let (reading, has_copy, keeping) = {
        let st = state();
        let reading = reading.filter(|r| !is_open(&st, r.id));
        let has_copy = match &reading {
            Some(r) => st.closing.iter().any(|o| o.side.key == key && o.side.id == r.id),
            None => st.open.get(key).is_some_and(|o| o.proc.is_some()),
        };
        let keeping = reading.as_ref().and_then(|r| st.keeping.get(r.id).filter(|k| k.key == key).cloned());
        (reading, has_copy, keeping)
    };
    // What's kept of one read whose copy has gone, read only now: a copy leaves the closing ones
    // once what it said is kept (`heard`, `stopped`, `end_idle`), and one closed with nothing to
    // answer is among those being kept until it is (`put_away`), so this has all of it. None for
    // one that was closing then, and none in it once another window deleted it.
    let kept = reading.as_ref().filter(|_| !has_copy).map(|r| keeping.or_else(|| past_in(r.kept_in, key).into_iter().find(|k| k.id == r.id)));
    // Made outside the lock: it reads the session's record, or asks GitHub about the PR.
    let made = if has_copy { None } else { Some(made()?) };
    let now = now_ms();
    let (side, closed, kept_now) = {
        let mut st = state();
        st.next += 1;
        let id = st.next;
        // What's read, to be the open one: one closed with its copy still answering, else what's
        // kept of it, which needs a new copy. Nothing's changed until that has started.
        let again = match reading.filter(|r| !is_open(&st, r.id)) {
            None => None,
            Some(r) => {
                let answers = st.closing.iter().any(|o| o.side.key == key && o.side.id == r.id && o.proc.is_some());
                Some(match answers.then(|| st.take_closing_for(key, r.id)).flatten() {
                    Some(mut o) => {
                        o.side.closed = false;
                        o
                    }
                    None => match kept {
                        Some(Some(k)) => {
                            st.floor_rev_from_kept(k.last_at);
                            Open::new(Side { id: k.id, key: key.to_string(), turns: k.turns, ended: true, ..Default::default() }, k.title, k.started_at, None)
                        }
                        Some(None) => bail!(DELETED),
                        // It was closing, and its copy has ended since.
                        None => bail!("Its copy just ended. Ask again."),
                    },
                })
            }
        };
        let copy = match &again {
            Some(o) if o.proc.is_some() => None,
            None if st.open.get(key).is_some_and(|o| o.proc.is_some()) => None,
            _ => {
                let Some((recipe, cwd, title)) = made else { bail!("Its copy just ended. Ask again.") };
                let _starting = Starting::of(&st, &STARTING);
                Some((spawn(key, id, recipe, &cwd)?, title))
            }
        };
        let closed = again.and_then(|o| {
            let closed = take_open(&mut st, key, true);
            st.open.insert(key.to_string(), o);
            closed
        });
        let turn_id = format!("{now}-t{id}");
        let rev = st.next_rev();
        let o = st.open.entry(key.to_string()).or_insert_with(|| Open::new(Side { key: key.to_string(), ..Default::default() }, String::new(), now, None));
        let mut sent = sent;
        if let Some((copy, title)) = copy {
            // A new copy goes on in the open one where that was asked things before (its copy
            // ended, or it's one read again), told what was said; else it's a new side
            // conversation, and the last one is among the kept ones.
            let (account, on) = chosen.map_or((None, RunsOn::default()), |(a, on)| (Some(a), on));
            let turns = std::mem::take(&mut o.side.turns);
            let id = if turns.is_empty() {
                o.started_at = now;
                format!("{now}-{id}")
            } else {
                sent = goes_on_from(&turns, &sent);
                o.side.id.clone()
            };
            o.side = Side { id, key: key.to_string(), turns, account: account.map(String::from), model: on.model.map(String::from), effort: on.effort.map(String::from), ..Default::default() };
            o.title = title;
            o.queue.clear();
            o.stopping = false;
            o.redirecting = false;
            o.proc = Some(copy);
        }
        o.used = Instant::now();
        o.answered_at = None;
        o.side.rev = rev;
        let turn = Turn { id: Some(turn_id.clone()), question: text.to_string(), at: now, ..Default::default() };
        let mut kept_now = None;
        if o.side.running {
            let q = QueuedTurn { id: turn_id, sent, pending_id };
            if send_now {
                kept_now = start_steer(o, turn, q);
            } else {
                o.side.turns.push(turn);
                o.queue.push_back(q);
            }
        } else {
            o.side.turns.push(turn);
            o.side.running = true;
            o.stopping = false;
            o.redirecting = false;
            o.pending_id = pending_id;
            if let Some(p) = o.proc.as_mut() {
                let lines = p.dialect.ask(&sent);
                write(p, &lines);
            }
        }
        (o.side.clone(), closed, kept_now)
    };
    // The one open before is closed, and the one asked shows in its place.
    if let Some(away) = closed {
        put_away(away);
    }
    keep(kept_now);
    notify(side.clone());
    changed();
    Ok(side)
}

/// Inserts `turn` and `q` immediately after the active turn and steers/interrupts the running
/// copy to handle `q` next. Returns `Some(Kept)` if a synchronous event completed a turn.
fn start_steer(o: &mut Open, turn: Turn, q: QueuedTurn) -> Option<Kept> {
    let after_active = o.side.turns.iter().position(|t| !t.done).map_or(o.side.turns.len(), |i| i + 1);
    o.side.turns.insert(after_active, turn);
    let sent = q.sent.clone();
    o.queue.push_front(q);
    o.redirecting = true;
    o.stopping = false;
    let Some(p) = o.proc.as_mut() else { return None };
    match p.dialect.steer(&sent) {
        Steer::Pending(lines) => {
            write(p, &lines);
            None
        }
        Steer::InterruptFirst(events, lines) => {
            write(p, &lines);
            let ended = events.iter().any(|e| matches!(e, Event::Done(_) | Event::Steered));
            for e in events {
                apply(o, e);
            }
            ended.then(|| kept_of(o)).flatten()
        }
    }
}

/// Stops the running side conversation turn for `key` (the open one, or `from` when viewing a
/// closed one still answering), draining and returning any queued question texts so the caller can
/// put them back in the composer box. First stop sends a graceful in-process interrupt keeping the
/// copy alive; a second stop while already stopping force-ends a wedged copy.
pub fn stop(key: &str, from: Option<&str>) -> Result<Vec<String>> {
    let from = from.map(str::trim).filter(|id| !id.is_empty());
    let (returned, side, kept, killed, closed_done) = {
        let mut st = state();
        let rev = st.next_rev();
        let o = match from {
            Some(id) if !st.open.get(key).is_some_and(|o| o.side.id == id) => st.closing.iter_mut().find(|o| o.side.key == key && o.side.id == id),
            _ => st.open.get_mut(key),
        };
        let Some(o) = o else { return Ok(Vec::new()) };
        if !o.side.running {
            return Ok(Vec::new());
        }
        // Drain queued turns after the active turn so Stop never fires queued prompts unexpectedly.
        let mut returned = Vec::new();
        if let Some(active) = o.side.turns.iter().position(|t| !t.done) {
            let mut i = active + 1;
            while i < o.side.turns.len() {
                if !o.side.turns[i].done {
                    returned.push(o.side.turns.remove(i).question);
                } else {
                    i += 1;
                }
            }
        }
        o.queue.clear();
        o.used = Instant::now();
        o.side.rev = rev;
        let (kept, killed) = if o.stopping || o.proc.is_none() {
            // Second stop while still stopping (or copy already gone): end the copy cleanly.
            let killed = o.proc.take();
            if let Some(t) = current(&mut o.side) {
                t.done = true;
                t.tool = None;
                t.answer = t.answer.trim().to_string();
                t.error = Some("Stopped.".into());
            }
            o.stopping = false;
            o.redirecting = false;
            o.side.ended = true;
            finished_as(o, false);
            (kept_of(o), killed)
        } else {
            o.stopping = true;
            o.redirecting = false;
            let (events, lines) = o.proc.as_mut().unwrap().dialect.interrupt();
            write(o.proc.as_mut().unwrap(), &lines);
            let ended = events.iter().any(|e| matches!(e, Event::Done(_) | Event::Steered));
            for e in events {
                apply(o, e);
            }
            (ended.then(|| kept_of(o)).flatten(), None)
        };
        let side = o.side.clone();
        let closed_done = side.closed && !side.running;
        (returned, side, kept, killed, closed_done)
    };
    if let Some(p) = killed {
        end(p);
    }
    let ended = kept.is_some();
    keep(kept);
    if closed_done {
        if let Some(answered) = state().take_answered(&side.id) {
            if let Some(p) = answered.proc {
                end(p);
            }
        }
    }
    notify(side);
    if ended || !returned.is_empty() {
        changed();
    }
    Ok(returned)
}

/// Finds the open or closing side conversation for `key` holding queued turn `turn_id`.
fn find_queued<'a>(st: &'a mut State, key: &str, turn_id: &str) -> Option<&'a mut Open> {
    if st.open.get(key).is_some_and(|o| o.queue.iter().any(|q| q.id == turn_id)) {
        return st.open.get_mut(key);
    }
    st.closing.iter_mut().find(|o| o.side.key == key && o.queue.iter().any(|q| q.id == turn_id))
}

/// Removes a queued question (`turn_id`) from `key`'s side conversation, returning its question
/// text so the caller can edit or discard it.
pub fn unqueue(key: &str, turn_id: &str) -> Result<String> {
    let (question, side) = {
        let mut st = state();
        let rev = st.next_rev();
        let Some(o) = find_queued(&mut st, key, turn_id) else {
            bail!("That question has already started.");
        };
        let q_pos = o.queue.iter().position(|q| q.id == turn_id).unwrap();
        o.queue.remove(q_pos);
        let t_pos = o.side.turns.iter().position(|t| !t.done && t.id.as_deref() == Some(turn_id));
        let question = match t_pos {
            Some(i) => o.side.turns.remove(i).question,
            None => bail!("That question has already started."),
        };
        o.used = Instant::now();
        o.side.rev = rev;
        (question, o.side.clone())
    };
    notify(side);
    changed();
    Ok(question)
}

/// Sends an already-queued question (`turn_id`) immediately in `key`'s running side conversation,
/// moving it ahead of any other queued questions and steering/interrupting the active turn.
pub fn steer_queued(key: &str, turn_id: &str) -> Result<Side> {
    let (side, kept) = {
        let mut st = state();
        let rev = st.next_rev();
        let Some(o) = find_queued(&mut st, key, turn_id) else {
            bail!("That question has already started.");
        };
        let q_pos = o.queue.iter().position(|q| q.id == turn_id).unwrap();
        let q = o.queue.remove(q_pos).unwrap();
        let Some(t_pos) = o.side.turns.iter().position(|t| !t.done && t.id.as_deref() == Some(turn_id)) else {
            o.queue.insert(q_pos, q);
            bail!("That question has already started.");
        };
        let turn = o.side.turns.remove(t_pos);
        o.used = Instant::now();
        o.side.rev = rev;
        let kept = start_steer(o, turn, q);
        (o.side.clone(), kept)
    };
    let ended = kept.is_some();
    keep(kept);
    notify(side.clone());
    if ended {
        changed();
    }
    Ok(side)
}

/// Closes the session's side conversation: it's no longer the open one, and what was said is
/// kept to read. A copy that's answering answers what it was asked first and then ends (`heard`),
/// read meanwhile where the kept ones are: you close one to have the box back for the session,
/// not to lose the answer. One idle ends now.
pub fn close(key: &str) {
    close_as(key, true);
}

/// Closes it and ends its copy now, whatever it hadn't answered: for a check from the command
/// line, which leaves no copy running behind it.
pub fn close_now(key: &str) {
    close_as(key, false);
}

fn close_as(key: &str, finish: bool) {
    let Some(away) = take_open(&mut state(), key, finish) else { return };
    // Gone from above its box, and still answering where it's read, if it is.
    notify(Side { key: key.to_string(), ..Default::default() });
    put_away(away);
    changed();
}

/// What `take_open` took, to put away outside the lock (`put_away`).
struct Away {
    /// What's kept of one with nothing to answer, among those being kept until it is.
    kept: Option<Kept>,
    /// Its copy, to end.
    proc: Option<Proc>,
    /// One closed and still answering, for the windows to hear of.
    closing: Option<Side>,
}

/// Takes the session's open side conversation out of the open ones, if it has one: among the
/// closed ones still answering when its copy is answering and may `finish`, else ended, what's
/// kept of it among those being kept (`State::keeping`) until `put_away` has kept it.
fn take_open(st: &mut State, key: &str, finish: bool) -> Option<Away> {
    let mut o = st.open.remove(key)?;
    if finish && o.side.running && o.proc.is_some() {
        o.side.closed = true;
        o.side.rev = st.next_rev();
        let side = o.side.clone();
        st.closing.push(o);
        return Some(Away { kept: None, proc: None, closing: Some(side) });
    }
    cut_short(&mut o.side);
    // Closed with nothing left to answer, it has been read: its session doesn't wait on you for it.
    o.answered_at = None;
    let kept = kept_of(&o);
    if let Some(k) = &kept {
        st.keeping.insert(k.id.clone(), k.clone());
    }
    Some(Away { kept, proc: o.proc, closing: None })
}

/// Puts away what `take_open` took, outside the lock: one ended is kept and its copy ended, and
/// the windows hear of one still answering.
fn put_away(away: Away) {
    if let Some(k) = away.kept {
        keep(Some(k.clone()));
        // Unless it was asked again and closed again meanwhile, which is kept in its turn.
        let mut st = state();
        if st.keeping.get(&k.id) == Some(&k) {
            st.keeping.remove(&k.id);
        }
    }
    if let Some(p) = away.proc {
        end(p);
    }
    if let Some(side) = away.closing {
        notify(side);
    }
}

/// Ends the turns a closing leaves without their answer, saying so.
fn cut_short(side: &mut Side) {
    for t in side.turns.iter_mut().filter(|t| !t.done) {
        t.done = true;
        t.tool = None;
        t.answer = t.answer.trim().to_string();
        t.error = Some(if t.answer.is_empty() { "Closed before it answered." } else { "Closed before it finished." }.to_string());
    }
}

/// The side conversations kept for a session, the latest first: the one that's open too, as far
/// as it's been answered, and the ones closed and still answering as they are, unanswered
/// questions and all.
pub fn past(key: &str) -> Vec<Kept> {
    let closing: Vec<Kept> = state().closing.iter().filter(|o| o.side.key == key).map(as_it_is).collect();
    with_closing(past_in(&store_path(), key), closing)
}

/// What's kept for a session with the ones still answering in place of what's kept of them, the
/// latest first.
fn with_closing(kept: Vec<Kept>, closing: Vec<Kept>) -> Vec<Kept> {
    let mut all: Vec<Kept> = kept.into_iter().filter(|k| !closing.iter().any(|c| c.id == k.id)).collect();
    all.extend(closing);
    all.sort_by_key(|k| std::cmp::Reverse(k.last_at));
    all
}

/// Forgets a kept side conversation belonging to `key`, and stops it if it was closed and is still answering.
pub fn forget(key: &str, id: &str) -> Result<()> {
    forget_with_path(&store_path(), key, id)
}

fn forget_with_path(path: &Path, key: &str, id: &str) -> Result<()> {
    forget_with_path_hook(path, key, id, || {})
}

/// Coordinates ownership verification, closing-process removal, tombstone installation, and disk
/// deletion under `persist()` (locking strictly `persist()` -> `state()`) so a concurrent
/// `follow_with_path` cannot slip between ownership verification and cleanup, and a wrong-owner
/// call neither touches another session's conversation nor installs a tombstone in `forgotten`.
fn forget_with_path_hook(path: &Path, key: &str, id: &str, after_owner_check: impl FnOnce()) -> Result<()> {
    let (stopped, forgot) = {
        let mut p = persist();
        let on_disk = store::read::<Vec<Kept>>(path, WHAT)?.unwrap_or_default();
        let st = state();
        let Some(owner) = verified_forget_owner(&p, &st, &on_disk, key, id) else {
            return Ok(());
        };
        drop(st);
        after_owner_check();
        let mut st = state();
        let mut stopped = st.take_closing_for(&owner, id);
        if let Some(o) = stopped.as_mut() {
            o.side.rev = st.next_rev();
        }
        if st.keeping.get(id).is_some_and(|k| k.key == owner) {
            st.keeping.remove(id);
        }
        drop(st);
        p.forgotten.insert((key.to_string(), id.to_string()));
        p.forgotten.insert((owner.clone(), id.to_string()));
        let forgot = forget_in(path, &owner, id);
        *kept_cache() = None;
        (stopped, forgot)
    };
    if let Some(mut o) = stopped {
        if let Some(proc) = o.proc.take() {
            end(proc);
        }
        o.side.running = false;
        notify(o.side);
    }
    changed();
    forgot
}

/// Stops the one closed and still answering whose session is `key` and record is `id`, if there is
/// one: forgotten, what it would say isn't wanted either.
#[cfg(test)]
fn stop_closing(key: &str, id: &str) {
    let stopped = {
        let mut st = state();
        let mut stopped = st.take_closing_for(key, id);
        if let Some(o) = stopped.as_mut() {
            o.side.rev = st.next_rev();
        }
        stopped
    };
    if let Some(mut o) = stopped {
        if let Some(p) = o.proc.take() {
            end(p);
        }
        o.side.running = false;
        notify(o.side);
    }
}

// ---- keeping ----

fn store_path() -> PathBuf {
    crate::config::support_dir().join("sides.json")
}

/// What the file holds, for the error when it doesn't read as that.
const WHAT: &str = "a list of side conversations";

/// What's kept, to show: a file that doesn't parse shows as nothing kept. Only a change to it
/// is turned away (`keep_in`, `forget_in`).
fn load(path: &Path) -> Vec<Kept> {
    store::read_or_default(path)
}

/// A side conversation as it's read while it answers: every turn, as far as it's gone.
fn as_it_is(o: &Open) -> Kept {
    let last_at = o.side.turns.iter().map(|t| t.at).max().unwrap_or(o.started_at);
    Kept { id: o.side.id.clone(), key: o.side.key.clone(), title: o.title.clone(), started_at: o.started_at, last_at, turns: o.side.turns.clone(), answering: true, answered_at: None }
}

/// A side conversation as it's kept: the turns that have ended. None before the first has.
fn kept_of(o: &Open) -> Option<Kept> {
    let turns: Vec<Turn> = o.side.turns.iter().filter(|t| t.done).map(|t| Turn { tool: None, ..t.clone() }).collect();
    // Cover `o.side.rev` so reopening after a restart advances past the revision actually emitted
    // even if the wall clock rolled back before the answer was saved.
    let last_at = now_ms().max((o.side.rev / 1_000) as i64);
    (!turns.is_empty()).then(|| Kept { id: o.side.id.clone(), key: o.side.key.clone(), title: o.title.clone(), started_at: o.started_at, last_at, turns, answering: false, answered_at: o.answered_at })
}

fn keep(kept: Option<Kept>) {
    if let Some(k) = kept.filter(|_| KEEPS.load(Ordering::Relaxed)) {
        // Nobody waits on this as a turn ends, so a failure is a notice.
        let path = store_path();
        let _ = store::noted(&path, keep_at(&path, k));
        *kept_cache() = None;
    }
}

/// Persistence state shared by `keep_at`, `forget_at`, and `follow_with_path` under one lock so
/// a `heard` or `stopped` callback that cloned `Kept` before `follow` cannot write the completed
/// conversation back under the archived source key, and a forgotten `(key, id)` is never resurrected.
#[derive(Default)]
struct Persist {
    forgotten: std::collections::BTreeSet<(String, String)>,
    /// Completed session moves (`from -> copy`, chain-compressed) used to reconcile in-flight
    /// `keep_at` writes under the persistence lock.
    moved_to: HashMap<String, String>,
    /// Specific conversation IDs that actually moved (`id -> set of historical session keys`),
    /// so `forget(old_key, id)` only redirects to the moved target for conversations that genuinely
    /// belonged to `old_key` — never a conversation created later on the target session.
    moved_ids: HashMap<String, std::collections::HashSet<String>>,
}

static PERSIST: OnceLock<Mutex<Persist>> = OnceLock::new();

fn persist() -> std::sync::MutexGuard<'static, Persist> {
    PERSIST.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// Resolves the verified current owner for `forget(key, id)` while `persist()` and `state()` are
/// held:
/// - If conversation `id` is recorded as having moved from `key`, returns its current destination
///   (`moved_to[key]`, or `key` if a move-back returned it to `key`).
/// - Otherwise returns `Some(key)` ONLY when `(key, id)` actually exists in `state` (`open`,
///   `closing`, or `keeping`) or in `on_disk` (`sides.json`).
/// - Returns `None` for any unverified / wrong-owner call so no closing copy is touched, no disk
///   record is deleted, and no tombstone is installed in `Persist::forgotten`.
fn verified_forget_owner(p: &Persist, st: &State, on_disk: &[Kept], key: &str, id: &str) -> Option<String> {
    if p.moved_ids.get(id).is_some_and(|owners| owners.contains(key)) {
        return Some(p.moved_to.get(key).cloned().unwrap_or_else(|| key.to_string()));
    }
    let owns_locally = st.open.get(key).is_some_and(|o| o.side.id == id)
        || st.closing.iter().any(|o| o.side.key == key && o.side.id == id)
        || st.keeping.get(id).is_some_and(|k| k.key == key)
        || on_disk.iter().any(|k| k.key == key && k.id == id);
    owns_locally.then(|| key.to_string())
}

/// Keeps it at `path`, resolving any move recorded by `follow` under the persistence lock, unless
/// it's been forgotten for its session.
fn keep_at(path: &Path, mut kept: Kept) -> Result<()> {
    let mut p = persist();
    if let Some(moved) = p.moved_to.get(&kept.key).cloned() {
        let owners = p.moved_ids.entry(kept.id.clone()).or_default();
        owners.insert(kept.key.clone());
        owners.insert(moved.clone());
        kept.key = moved;
    }
    if p.forgotten.contains(&(kept.key.clone(), kept.id.clone())) {
        return Ok(());
    }
    keep_in(path, kept)
}

/// Forgets `id` belonging to `key` at `path`, verifying ownership under `persist()`.
#[cfg(test)]
fn forget_at(path: &Path, key: &str, id: &str) -> Result<()> {
    forget_with_path(path, key, id)
}

/// Writes a side conversation in place of what was kept of it, the latest last, and lets the
/// oldest go past `KEPT`. A conversation only grows, so one with fewer turns than what's kept of
/// it was made before that and written late (a close's, behind the answers of a copy that went
/// on from it), and so was one with as many made earlier (a turn's end, behind the close that came
/// just after it and said it was read): it's left out. A file that doesn't parse is an error and
/// is left as it is: every conversation kept so far is in it.
fn keep_in(path: &Path, kept: Kept) -> Result<()> {
    store::change(path, WHAT, |all: &mut Vec<Kept>| {
        if all.iter().any(|k| k.id == kept.id && (k.turns.len(), k.last_at) > (kept.turns.len(), kept.last_at)) {
            return false;
        }
        all.retain(|k| k.id != kept.id);
        all.push(kept);
        let extra = all.len().saturating_sub(KEPT);
        all.drain(..extra);
        true
    })?;
    Ok(())
}

fn past_in(path: &Path, key: &str) -> Vec<Kept> {
    let mut of: Vec<Kept> = load(path).into_iter().filter(|k| k.key == key).collect();
    of.sort_by_key(|k| std::cmp::Reverse(k.last_at));
    of
}

fn forget_in(path: &Path, key: &str, id: &str) -> Result<()> {
    store::change(path, WHAT, |all: &mut Vec<Kept>| {
        let before = all.len();
        all.retain(|k| !(k.key == key && k.id == id));
        all.len() != before
    })?;
    Ok(())
}

/// Moves side conversations kept for `from` over to `copy` in `path`. True when any changed.
#[cfg(test)]
fn follow_in(path: &Path, from: &str, copy: &str) -> Result<bool> {
    Ok(!follow_in_ids(path, from, copy)?.is_empty())
}

/// Like `follow_in`, returning the specific conversation IDs whose key moved from `from` to `copy`.
fn follow_in_ids(path: &Path, from: &str, copy: &str) -> Result<Vec<String>> {
    if from.is_empty() || copy.is_empty() || from == copy || !path.exists() {
        return Ok(Vec::new());
    }
    let mut moved = Vec::new();
    store::change(path, WHAT, |all: &mut Vec<Kept>| {
        for k in all.iter_mut() {
            if k.key == from {
                k.key = copy.to_string();
                moved.push(k.id.clone());
            }
        }
        !moved.is_empty()
    })?;
    Ok(moved)
}

/// Moves every side conversation of session `from` (kept on disk, open, or closing) over to
/// `copy`, so side Q&As travel with a moved session instead of staying on its archived stub.
/// Returns `Err` if persisting the re-keyed disk store failed so handover recovery can retry.
pub fn follow(from: &str, copy: &str) -> Result<()> {
    let path = KEEPS.load(Ordering::Relaxed).then(store_path);
    follow_with_path(from, copy, path.as_deref())
}

fn follow_with_path(from: &str, copy: &str, path: Option<&Path>) -> Result<()> {
    if from.is_empty() || copy.is_empty() || from == copy {
        return Ok(());
    }
    let mut any = false;
    let mut disk_err: Option<anyhow::Error> = None;
    {
        // Lock strictly `persist()` -> `state()` (matching `forget_with_path_hook`) so a move
        // cannot slip between `forget`'s ownership check and its closing/disk cleanup.
        let mut p = persist();
        let mut moved_ids: Vec<String> = Vec::new();
        {
            let mut st = state();
            let rekey = |o: &mut Open| {
                o.side.key = copy.to_string();
                o.pending_id = None;
                for q in &mut o.queue {
                    q.pending_id = None;
                }
                if let Some(p) = o.proc.as_mut() {
                    if !p.keys.iter().any(|k| k == from) {
                        p.keys.push(from.to_string());
                    }
                    if !p.keys.iter().any(|k| k == copy) {
                        p.keys.push(copy.to_string());
                    }
                }
            };
            if !st.open.contains_key(copy) {
                if let Some(mut open) = st.open.remove(from) {
                    moved_ids.push(open.side.id.clone());
                    rekey(&mut open);
                    st.open.insert(copy.to_string(), open);
                    any = true;
                }
            }
            for o in &mut st.closing {
                if o.side.key == from {
                    moved_ids.push(o.side.id.clone());
                    rekey(o);
                    any = true;
                }
            }
            for k in st.keeping.values_mut() {
                if k.key == from {
                    moved_ids.push(k.id.clone());
                    k.key = copy.to_string();
                    any = true;
                }
            }
        }
        for dst in p.moved_to.values_mut() {
            if dst == from {
                *dst = copy.to_string();
            }
        }
        p.moved_to.insert(from.to_string(), copy.to_string());
        // A round trip (`A -> B -> A`) makes `A` active again rather than a self-looping alias.
        p.moved_to.retain(|k, v| k != v);
        let moved_forgotten: Vec<String> = p.forgotten.iter().filter(|(k, _)| k == from).map(|(_, id)| id.clone()).collect();
        for id in moved_forgotten {
            p.forgotten.insert((copy.to_string(), id));
        }
        if let Some(path) = path {
            match follow_in_ids(path, from, copy) {
                Ok(disk_ids) if !disk_ids.is_empty() => {
                    moved_ids.extend(disk_ids);
                    *kept_cache() = None;
                    any = true;
                }
                Ok(_) => {}
                Err(e) => {
                    eprintln!("Couldn't move side conversations from {from} to {copy}: {e:#}");
                    disk_err = Some(e);
                }
            }
        }
        for id in moved_ids {
            let owners = p.moved_ids.entry(id).or_default();
            owners.insert(from.to_string());
            owners.insert(copy.to_string());
        }
    }
    if any {
        changed();
    }
    match disk_err {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

// ---- the copies ----

/// How the session's copy runs, and where (in its own folder, or its worktree's when that
/// folder is gone), and the session's title.
fn recipe(board: &Board, cfg: &Config, key: &str) -> Result<(Recipe, PathBuf, String)> {
    let (s, account) = crate::harness::find(board, cfg, key)?;
    account.ensure_on()?;
    let lane = board.lanes.iter().find(|l| l.sessions.iter().any(|x| x.key == key && x.visitor.is_none())).or_else(|| board.lanes.iter().find(|l| l.sessions.iter().any(|x| x.key == key)));
    let cwd = match lane {
        _ if Path::new(&s.cwd).is_dir() => PathBuf::from(&s.cwd),
        Some(l) if Path::new(&l.path).is_dir() => PathBuf::from(&l.path),
        _ => bail!("Its folder is gone, so a copy of it has nowhere to run."),
    };
    let recipe = crate::harness::adapter(s.harness).side(&crate::harness::Ctx::of(&account), s, &cwd)?;
    Ok((recipe, cwd, s.title.clone()))
}

// ---- a PR's conversation ----

/// How a PR's conversation runs: on `account`, on the model and effort in `on`, in a checkout of the PR's repo here
/// (`pr_folder`), told what the PR is (`pr_rules`) and handed its description, discussion and
/// whole diff to read (github.rs `for_reading`), fetched afresh for each new conversation, since
/// the PR may have moved on. Its title, for the record, is the PR's.
fn pr_recipe(board: &Board, cfg: &Config, key: &str, account: &str, on: RunsOn) -> Result<(Recipe, PathBuf, String)> {
    let Some(pr) = board.prs.iter().find(|p| p.key == key) else { bail!("Codealong doesn't list {key} any more.") };
    let Some(a) = cfg.accounts.iter().find(|a| a.name == account) else { bail!("There's no account named {account} in config.toml.") };
    a.ensure_on()?;
    let Some(adapter) = crate::harness::of(a) else { bail!("Codealong doesn't know {account}'s harness, {}.", a.harness) };
    let (md, diff, _) = crate::github::for_reading(pr)?;
    let reads = reading_dir(pr);
    std::fs::create_dir_all(&reads).and_then(|_| std::fs::write(reads.join("pr.md"), md)).and_then(|_| std::fs::write(reads.join("pr.diff"), diff)).with_context(|| format!("Couldn't write #{}'s diff for it to read.", pr.number))?;
    tidy_readings(&reads, Duration::from_secs(7 * 24 * 3600));
    let (folder, holds) = pr_folder(board, pr);
    let rules = pr_rules(pr, folder.as_deref(), holds, &reads);
    let cwd = folder.unwrap_or_else(|| reads.clone());
    let recipe = adapter.fresh_side(&crate::harness::Ctx::of(a), &cwd, &rules, &reads, on)?;
    Ok((recipe, cwd, format!("#{} {}", pr.number, pr.title)))
}

/// Where what a PR's conversation reads is written: a folder of its own under Codealong's, by
/// the PR's repo and number (`+` is in no owner's or repo's name).
fn reading_dir(pr: &PrItem) -> PathBuf {
    crate::config::support_dir().join("pr-reading").join(format!("{}+{}", pr.repo_slug.replace('/', "+"), pr.number))
}

/// Lets the PRs' readings that nothing has written to for `age` go, but `keep`: each is a PR's
/// whole diff, which a new conversation fetches again anyway. Best done: one left is only space.
fn tidy_readings(keep: &Path, age: Duration) {
    let Some(all) = keep.parent().and_then(|p| std::fs::read_dir(p).ok()) else { return };
    for e in all.flatten() {
        let old = e.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|d| d > age));
        if old && e.path() != keep {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

/// Where a PR's conversation runs, and whether that folder has the PR's branch checked out: a
/// worktree on this Mac that holds it, else the repo's main checkout, else any worktree of the
/// repo, as a review started from the PR's card picks one (src/review.ts `reviewLane`). None
/// where this Mac has no checkout of the repo.
fn pr_folder(board: &Board, pr: &PrItem) -> (Option<PathBuf>, bool) {
    match pr_lane(board, pr) {
        Some((l, holds)) => (Some(PathBuf::from(&l.path)), holds),
        None => (None, false),
    }
}

/// The worktree `pr_folder` names, and whether it holds the PR's branch: where an automatic
/// review of the PR starts too (autoreview.rs).
pub fn pr_lane<'a>(board: &'a Board, pr: &PrItem) -> Option<(&'a Lane, bool)> {
    let here: Vec<&Lane> = board.lanes.iter().filter(|l| l.device.is_none() && Path::new(&l.path).is_dir()).collect();
    if let Some(l) = here.iter().find(|l| pr.lanes.contains(&l.id) && l.branch.as_deref() == Some(pr.head.as_str())) {
        return Some((l, true));
    }
    let of_repo: Vec<&Lane> = here.into_iter().filter(|l| [&l.repo_slug, &l.repo_slug_now].iter().any(|s| s.as_deref() == Some(pr.repo_slug.as_str()))).collect();
    of_repo.iter().find(|l| l.origin == Origin::Main).or(of_repo.first()).map(|l| (*l, false))
}

/// What a PR's conversation is told before its first question: what the PR is, where to read
/// it, what the folder it's in holds, and that it only looks. It's for someone reviewing the PR,
/// so it answers briefly and says where in the code.
fn pr_rules(pr: &PrItem, folder: Option<&Path>, holds: bool, reads: &Path) -> String {
    let reads = reads.display();
    let base = pr.base.as_deref().unwrap_or("its base branch");
    let what = format!("You're answering questions about pull request #{} in {}, “{}” ({}), which merges {} into {base}, from someone reviewing it.", pr.number, pr.repo_slug, pr.title, pr.url, pr.head);
    let read = format!("Its description, reviews, comments and files are in {reads}/pr.md, and its whole diff is in {reads}/pr.diff: read what you need of them before answering.");
    let here = match folder {
        Some(_) if holds => "The folder you're in has its branch checked out, so the code here is the PR's.".to_string(),
        Some(_) => format!("The folder you're in is a checkout of {} without its branch: the code here is what the PR changes, and its changes are only in the diff.", pr.repo_slug),
        None => format!("There's no checkout of {} on this machine, so the diff is all of its code you have.", pr.repo_slug),
    };
    format!("{what} {read} {here} Read files and run commands that only look, to answer well. Don't change files, git state or anything else, don't push, and don't comment on GitHub: if you're asked to change something, say what you'd change instead. Don't start subagents. Answer briefly, and say where in the code (path and line) when it helps.")
}

fn spawn(key: &str, id: u64, recipe: Recipe, cwd: &Path) -> Result<Proc> {
    let failed = || format!("Couldn't start {} for a side conversation.", recipe.program.display());
    let mut cmd = crate::procs::command(&recipe.program, crate::procs::user_path(), Some(cwd)).with_context(failed)?;
    cmd.args(&recipe.args);
    for (k, v) in &recipe.env {
        cmd.env(k, v);
    }
    for k in &recipe.unset {
        cmd.env_remove(k);
    }
    let mut bytes = [0u8; 16];
    crate::os::system::random_bytes(&mut bytes);
    let secret: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    cmd.env(SIDE_VAR, &secret);
    // Every line it writes is the dialect's to make sense of, the answers to what the dialect
    // asked too: nothing is asked through the client, which only carries the lines.
    let client = rpc::Client::spawn(cmd, rpc::Stderr::Tail, rpc::Wire::Bare, move |_, line| match line {
        rpc::Heard::Line(v) => heard(id, v),
        // What it last complained of, for when it ends without answering.
        rpc::Heard::Closed(said) => stopped(id, said.last().map(String::as_str).unwrap_or("")),
    })
    .with_context(failed)?;
    // Only the server has a build after it; a check from the command line doesn't.
    if keeps() {
        note_running(&copies_path(), client.pid());
    }
    let out = writer(client.link());
    let mut proc = Proc { id, pid: client.pid(), client, dialect: recipe.dialect, out, secret, keys: vec![key.to_string()] };
    let lines = proc.dialect.open();
    write(&mut proc, &lines);
    Ok(proc)
}

/// The thread that writes a copy's lines, as `write` hands them over, until the copy's `Proc`
/// goes. A line it can't take (in the 10 seconds a write may wait) leaves the rest of its batch
/// unwritten: its process is going, or has stopped reading, and the reader's end says so.
fn writer(link: std::sync::Arc<rpc::Link>) -> Sender<Vec<Value>> {
    let (out, lines) = channel::<Vec<Value>>();
    std::thread::spawn(move || {
        for batch in lines {
            for l in &batch {
                if link.send(l).is_err() {
                    break;
                }
            }
        }
    });
    out
}

/// Hands lines to the copy's writer, in order after those before them. Done under the lock, it
/// waits on nothing.
fn write(p: &mut Proc, lines: &[Value]) {
    if !lines.is_empty() {
        // A writer that's gone went with its process.
        let _ = p.out.send(lines.to_vec());
    }
}

/// A line from copy `id` of the session's conversation.
fn heard(id: u64, line: &Value) {
    heard_with_keep(id, line, keep);
}

fn heard_with_keep(id: u64, line: &Value, write_kept: impl FnOnce(Option<Kept>)) {
    let (side, kept) = {
        let mut st = state();
        let rev = st.next_rev();
        let Some(o) = st.of_copy(id) else { return };
        let Some(p) = o.proc.as_mut() else { return };
        let (events, replies) = p.dialect.hear(line);
        write(p, &replies);
        if events.is_empty() {
            return;
        }
        // Heard from: a closed one at work on a long answer isn't stuck (`end_idle`).
        o.used = Instant::now();
        // Kept as each turn ends, so quitting loses only an answer half written.
        let ended = events.iter().any(|e| matches!(e, Event::Done(_) | Event::Steered));
        for e in events {
            apply(o, e);
        }
        o.side.rev = rev;
        (o.side.clone(), if ended { kept_of(o) } else { None })
    };
    let ended = kept.is_some();
    write_kept(kept);
    // One closed while it answered has answered all it was asked: its copy's done. It leaves the
    // closing ones only once what it said is kept, so a question asked as it's read finds it in
    // one or the other (`ask_with`). Asked meanwhile, it's open again or answering again, its
    // copy going on, and the windows have been told so.
    if side.closed && !side.running {
        let Some(answered) = state().take_answered(&side.id) else { return };
        if let Some(p) = answered.proc {
            end(p);
        }
    }
    notify(side);
    if ended {
        changed();
    }
}

/// The turn the copy is on: the first without its answer.
fn current(side: &mut Side) -> Option<&mut Turn> {
    side.turns.iter_mut().find(|t| !t.done)
}

fn apply(o: &mut Open, e: Event) {
    match e {
        Event::Said(more) => {
            if let Some(t) = current(&mut o.side) {
                // An answer begins at its first word, whatever came before a tool call.
                if !(t.answer.is_empty() && more.trim().is_empty()) {
                    t.answer.push_str(&more);
                }
                t.tool = None;
            }
        }
        Event::Tool(line) => {
            if let Some(t) = current(&mut o.side) {
                let line = truncate(line.lines().next().unwrap_or("").trim(), 120);
                if t.tools.len() < TOOLS {
                    t.tools.push(line.clone());
                }
                t.tool = Some(line);
            }
        }
        Event::Steered => {
            if let Some(t) = current(&mut o.side) {
                t.done = true;
                t.tool = None;
                t.answer = t.answer.trim().to_string();
                t.error = None;
            }
            o.redirecting = false;
            o.stopping = false;
            o.used = Instant::now();
            if let Some(next) = o.queue.pop_front() {
                o.pending_id = next.pending_id;
            }
        }
        Event::Done(error) => {
            let was_stopping = o.stopping;
            let was_redirecting = o.redirecting;
            o.stopping = false;
            o.redirecting = false;
            if let Some(t) = current(&mut o.side) {
                t.done = true;
                t.tool = None;
                t.answer = t.answer.trim().to_string();
                t.error = if was_stopping {
                    Some("Stopped.".into())
                } else if was_redirecting {
                    None
                } else {
                    error
                };
            }
            o.used = Instant::now();
            match (o.queue.pop_front(), o.proc.as_mut()) {
                (Some(next), Some(p)) => {
                    o.pending_id = next.pending_id;
                    let lines = p.dialect.ask(&next.sent);
                    write(p, &lines);
                }
                _ => finished_as(o, !was_stopping),
            }
        }
    }
}

/// It has answered all it was asked, or never will: that's for you to read, as a turn that ended
/// is (`board::apply_side_answer`).
fn finished(o: &mut Open) {
    finished_as(o, true);
}

fn finished_as(o: &mut Open, mark_answered: bool) {
    if mark_answered && o.side.running {
        o.answered_at = Some(now_ms());
    }
    o.side.running = false;
    o.pending_id = None;
}

/// Copy `id`'s process ended: what it hadn't answered never will be.
fn stopped(id: u64, complaint: &str) {
    stopped_with_keep(id, complaint, keep);
}

fn stopped_with_keep(id: u64, complaint: &str, write_kept: impl FnOnce(Option<Kept>)) {
    let (side, kept) = {
        let mut st = state();
        let rev = st.next_rev();
        let Some(o) = st.of_copy(id) else { return };
        // Dropped, which reaps its process.
        o.proc = None;
        let why = if complaint.is_empty() { "The copy stopped before it answered.".to_string() } else { format!("The copy stopped: {}", truncate(complaint, 300)) };
        for t in o.side.turns.iter_mut().filter(|t| !t.done) {
            t.done = true;
            t.tool = None;
            t.error = Some(why.clone());
        }
        o.queue.clear();
        finished(o);
        o.side.ended = true;
        o.side.rev = rev;
        (o.side.clone(), kept_of(o))
    };
    write_kept(kept);
    // Out of the closing ones once it's kept, as `heard` takes one.
    if side.closed {
        state().take_closing(&side.id);
    }
    notify(side);
    changed();
}

/// Ends the copies that have sat idle for `idle`: their processes hold a conversation's worth
/// of memory each. What was said stays to read. A closed one that nothing has come from for as
/// long is stuck, with nobody watching it, and ends too.
fn end_idle(idle: Duration) {
    let mut ended = Vec::new();
    // A stuck one is stopped where it is, its copy taken so that nothing more is heard from it
    // nor asked of it, and leaves the closing ones only once what it said is kept, as `heard`
    // has one leave (`ask_with`).
    let stuck: Vec<(String, Option<Kept>, Option<Proc>)> = {
        let mut st = state();
        let rev = st.next_rev();
        for o in st.open.values_mut() {
            if o.side.running || o.used.elapsed() < idle {
                continue;
            }
            if let Some(p) = o.proc.take() {
                end(p);
                o.side.ended = true;
                o.side.rev = rev;
                ended.push(o.side.clone());
            }
        }
        st.closing
            .iter_mut()
            .filter(|o| o.used.elapsed() >= idle)
            .map(|o| {
                for t in o.side.turns.iter_mut().filter(|t| !t.done) {
                    t.done = true;
                    t.tool = None;
                    t.answer = t.answer.trim().to_string();
                    t.error = Some(format!("Stopped: once closed, nothing came from it for {} minutes.", idle.as_secs() / 60));
                }
                finished(o);
                o.side.ended = true;
                o.side.rev = rev;
                (o.side.id.clone(), kept_of(o), o.proc.take())
            })
            .collect()
    };
    let any = !ended.is_empty() || !stuck.is_empty();
    for (id, kept, proc) in stuck {
        if let Some(p) = proc {
            end(p);
        }
        keep(kept);
        if let Some(o) = state().take_closing(&id) {
            ended.push(o.side);
        }
    }
    for side in ended {
        notify(side);
    }
    if any {
        changed();
    }
}

/// Ends a copy's process: its input closes, which both harnesses' processes leave on, and it's
/// killed if it's still there a moment later (mid-answer, say).
fn end(p: Proc) {
    p.client.end(Duration::from_millis(1500));
}

// ---- one-shot headless helper runs (review verification & PR triage) ----

/// Guard that removes a one-shot helper's PID from `State::oneshot_pids` however the run exits.
struct OneshotPid(u32);

impl Drop for OneshotPid {
    fn drop(&mut self) {
        state().oneshot_pids.remove(&self.0);
    }
}

/// Runs a single prompt against a throwaway headless `Recipe`, waiting up to `timeout` for the
/// turn to finish, and always tears down the child process before returning. Tracks its PID in
/// `State::oneshot_pids` while running so `runs(pid)` hides it from live-session scans.
pub fn run_recipe_once(mut recipe: Recipe, cwd: &Path, prompt: &str, timeout: Duration) -> Result<(String, Vec<String>)> {
    let failed = || format!("Couldn't start {} for a helper run.", recipe.program.display());
    let mut cmd = crate::procs::command(&recipe.program, crate::procs::user_path(), Some(cwd)).with_context(failed)?;
    cmd.args(&recipe.args);
    for (k, v) in &recipe.env {
        cmd.env(k, v);
    }
    for k in &recipe.unset {
        cmd.env_remove(k);
    }
    enum Msg {
        Line(Value),
        Closed(String),
    }
    let (tx, rx) = channel::<Msg>();
    let client = rpc::Client::spawn(cmd, rpc::Stderr::Tail, rpc::Wire::Bare, move |_, line| {
        let msg = match line {
            rpc::Heard::Line(v) => Msg::Line(v.clone()),
            rpc::Heard::Closed(said) => Msg::Closed(said.last().cloned().unwrap_or_default()),
        };
        let _ = tx.send(msg);
    })
    .with_context(failed)?;
    let pid = client.pid();
    state().oneshot_pids.insert(pid);
    let _pid_guard = OneshotPid(pid);
    if keeps() {
        note_running(&copies_path(), pid);
    }
    let link = client.link();
    let send_batch = |batch: &[Value]| -> Result<()> {
        for l in batch {
            link.send(l).map_err(|e| anyhow::anyhow!("helper write failed: {e}"))?;
        }
        Ok(())
    };
    let open_lines = recipe.dialect.open();
    let ask_lines = recipe.dialect.ask(prompt);
    let res = (|| -> Result<(String, Vec<String>)> {
        send_batch(&open_lines)?;
        send_batch(&ask_lines)?;
        let deadline = Instant::now() + timeout;
        let mut answer = String::new();
        let mut tools: Vec<String> = Vec::new();
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                bail!("The helper timed out after {} seconds.", timeout.as_secs());
            }
            match rx.recv_timeout(left) {
                Ok(Msg::Line(v)) => {
                    let (events, replies) = recipe.dialect.hear(&v);
                    if !replies.is_empty() {
                        send_batch(&replies)?;
                    }
                    for e in events {
                        match e {
                            Event::Said(more) => {
                                if !(answer.is_empty() && more.trim().is_empty()) {
                                    answer.push_str(&more);
                                }
                            }
                            Event::Tool(line) => {
                                if tools.len() < TOOLS {
                                    tools.push(truncate(line.lines().next().unwrap_or("").trim(), 120));
                                }
                            }
                            Event::Done(Some(err)) => bail!("{err}"),
                            Event::Done(None) => return Ok((answer.trim().to_string(), tools)),
                            Event::Steered => {}
                        }
                    }
                }
                Ok(Msg::Closed(why)) => {
                    let trimmed = answer.trim().to_string();
                    if !trimmed.is_empty() && why.is_empty() {
                        return Ok((trimmed, tools));
                    }
                    if why.is_empty() {
                        bail!("The helper stopped before it answered.");
                    }
                    bail!("The helper stopped: {}", truncate(&why, 300));
                }
                Err(_) => bail!("The helper timed out after {} seconds.", timeout.as_secs()),
            }
        }
    })();
    client.end(Duration::from_millis(1500));
    res
}

/// Runs a read-only one-shot conversation of its own (`Adapter::fresh_side`, supported by Claude
/// Code and Codex) in `cwd`, returning its final answer text.
pub fn run_fresh_once(account: &crate::config::AccountCfg, cwd: &Path, rules: &str, reads: &Path, on: RunsOn, prompt: &str, timeout: Duration) -> Result<String> {
    account.ensure_on()?;
    let Some(adapter) = crate::harness::of(account) else { bail!("Codealong doesn't know {}'s harness, {}.", account.name, account.harness) };
    let recipe = adapter.fresh_side(&crate::harness::Ctx::of(account), cwd, rules, reads, on)?;
    run_recipe_once(recipe, cwd, prompt, timeout).map(|(answer, _)| answer)
}

/// Runs a read-only one-shot fork of session `key` (`Adapter::side`), without touching the user's
/// open side conversation or making the session wait on the user. When `record_label` is `Some`,
/// the finished turn is kept quietly in `sides.json` (`answered_at: None`) so the user can
/// inspect what the triage helper saw and decided.
pub fn run_session_once(board: &Board, cfg: &Config, key: &str, prompt: &str, record_label: Option<&str>, timeout: Duration) -> Result<String> {
    let (recipe, cwd, title) = recipe(board, cfg, key)?;
    let started_at = now_ms();
    let (answer, tools) = run_recipe_once(recipe, &cwd, prompt, timeout)?;
    if let Some(label) = record_label {
        let now = now_ms();
        let id = {
            let mut st = state();
            st.next += 1;
            format!("{started_at}-triage-{}", st.next)
        };
        let turn = Turn { id: None, question: label.to_string(), answer: answer.clone(), done: true, error: None, tool: None, tools, at: started_at };
        keep(Some(Kept { id, key: key.to_string(), title, started_at, last_at: now, turns: vec![turn], answering: false, answered_at: None }));
        changed();
    }
    Ok(answer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A copy that answers with what it's asked, a word a line: `cat` gives its lines back.
    struct Echo;

    impl Dialect for Echo {
        fn open(&mut self) -> Vec<Value> {
            Vec::new()
        }
        fn ask(&mut self, text: &str) -> Vec<Value> {
            vec![json!({ "tool": "looking" }), json!({ "say": format!("You asked: {text}") }), json!({ "done": true })]
        }
        fn hear(&mut self, line: &Value) -> (Vec<Event>, Vec<Value>) {
            let text = |k: &str| line.get(k).and_then(Value::as_str).map(String::from);
            let events = match (text("say"), text("tool")) {
                (Some(s), _) => vec![Event::Said(s)],
                (_, Some(t)) => vec![Event::Tool(t)],
                _ => vec![Event::Done(None)],
            };
            (events, Vec::new())
        }
    }

    fn open_with(key: &str, program: &str, args: &[&str]) -> u64 {
        let recipe = Recipe { program: program.into(), args: args.iter().map(|a| a.to_string()).collect(), env: Vec::new(), unset: Vec::new(), dialect: Box::new(Echo) };
        let mut st = state();
        st.next += 1;
        let id = st.next;
        let proc = spawn(key, id, recipe, Path::new("/")).unwrap();
        st.open.insert(key.to_string(), Open::new(Side { id: format!("t-{id}"), key: key.to_string(), ..Default::default() }, "A session".into(), 1, Some(proc)));
        id
    }

    /// Asks as `ask` does once the copy is there.
    fn put(key: &str, text: &str) {
        let mut st = state();
        st.next += 1;
        let tid = format!("t-{}", st.next);
        let o = st.open.get_mut(key).unwrap();
        o.side.turns.push(Turn { id: Some(tid.clone()), question: text.into(), ..Default::default() });
        if o.side.running {
            o.queue.push_back(QueuedTurn { id: tid, sent: text.into(), pending_id: None });
        } else {
            o.side.running = true;
            let p = o.proc.as_mut().unwrap();
            let lines = p.dialect.ask(text);
            write(p, &lines);
        }
    }

    fn wait_for(key: &str, f: impl Fn(&Side) -> bool) -> Side {
        for _ in 0..200 {
            if let Some(s) = state().open.get(key).map(|o| o.side.clone()).filter(|s| f(s)) {
                return s;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        panic!("the side conversation never got there: {:?}", state().open.get(key).map(|o| o.side.clone()));
    }

    /// The board is composed with the side conversations as they were while a copy's process is
    /// being started, which is done under their lock and takes as long as the Mac does: here the
    /// lock is held, as by one that never gets going, until the board has its list.
    #[test]
    fn a_copy_being_started_doesnt_hold_up_what_the_board_lists() {
        // Its own, which no other test's board lists.
        static SIDES: OnceLock<Mutex<State>> = OnceLock::new();
        static BEFORE: BeforeStart = Mutex::new(None);
        let sides = SIDES.get_or_init(Default::default);
        let listed = || live_glances(sides, &BEFORE).into_iter().map(|(_, g)| g.question).collect::<Vec<_>>();
        let asked = |question: &str| {
            let turns = vec![Turn { question: question.into(), at: 7, ..Default::default() }];
            Open::new(Side { id: "1".into(), key: "s".into(), turns, ..Default::default() }, String::new(), 7, None)
        };
        let mut st = sides.lock().unwrap();
        st.open.insert("s".into(), asked("Which port is it on?"));
        let starting = Starting::of(&st, &BEFORE);
        let (tx, board) = channel();
        std::thread::spawn(move || tx.send(listed()));
        // Not a time limit: only how long a broken test hangs before it fails.
        assert_eq!(board.recv_timeout(Duration::from_secs(60)).expect("it waited for the start"), ["Which port is it on?"]);
        // Once it's over, as they are.
        st.open.insert("s".into(), asked("And the host?"));
        drop(starting);
        drop(st);
        assert_eq!(listed(), ["And the host?"]);
    }

    /// Which processes are copies is known while one is being started, from just before it, and of
    /// that one, which may be listed as a session before its start is over, by what it was started
    /// with.
    #[test]
    fn a_copy_being_started_is_told_from_a_session() {
        let (one_shot, starting, session) = (41, 42, 43);
        let sides: Mutex<State> = Mutex::new(State { oneshot_pids: [one_shot].into(), ..Default::default() });
        let before: BeforeStart = Mutex::new(None);
        let copies = || [one_shot, starting, session].map(|pid| runs_in(&sides, &before, pid, |p| p == starting));
        assert_eq!(copies(), [true, false, false], "none being started");
        let st = sides.lock().unwrap();
        let _starting = Starting::of(&st, &before);
        assert_eq!(copies(), [true, true, false]);
    }

    /// The program of the test below: there until its input closes.
    #[test]
    #[ignore = "the other half of a_copy_is_known_by_what_it_was_started_with"]
    fn waits_for_its_input_to_close() {
        let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
    }

    #[test]
    fn a_copy_is_known_by_what_it_was_started_with() {
        let started = |secret: bool| {
            // This program: macOS says nothing of the environment of its own (`cat`, `sleep`).
            let mut itself = std::process::Command::new(std::env::current_exe().unwrap());
            itself.args(["--exact", "side::tests::waits_for_its_input_to_close", "--ignored"]).env_remove(SIDE_VAR).env("CODEALONG_TEST_UP", "1");
            if secret {
                itself.env(SIDE_VAR, "5ec2e7");
            }
            crate::os::procs::spawn(itself.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null())).unwrap()
        };
        let (mut copy, mut other) = (started(true), started(false));
        // For a moment after a start Linux has none for it yet, or the starter's.
        let its_own = |pid: u32| crate::procs::environment(pid).is_some_and(|env| env.contains_key("CODEALONG_TEST_UP"));
        // Not a time limit: only how long a broken test hangs before it fails.
        let hung = Instant::now() + Duration::from_secs(60);
        let up = loop {
            if its_own(copy.id()) && its_own(other.id()) {
                break true;
            }
            let ended = [&mut copy, &mut other].into_iter().any(|c| !matches!(c.try_wait(), Ok(None)));
            if ended || Instant::now() > hung {
                break false;
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        let said = [copy.id(), other.id(), std::process::id()].map(started_as_copy);
        for child in [&mut copy, &mut other] {
            let _ = (child.kill(), child.wait());
        }
        assert!(up, "both ran, each with an environment to read");
        assert_eq!(said, [true, false, false]);
    }

    #[test]
    fn answers_in_the_order_asked() {
        let key = "test:side:order";
        open_with(key, &crate::procs::posix_tool("cat"), &[]);
        put(key, "one");
        put(key, "two");
        let side = wait_for(key, |s| !s.running);
        assert_eq!(side.turns.iter().map(|t| t.answer.as_str()).collect::<Vec<_>>(), ["You asked: one", "You asked: two"]);
        assert!(side.turns.iter().all(|t| t.done && t.tool.is_none() && t.error.is_none()));
        assert!(get(key).is_some());
        let (pid, secret) = state().open.get(key).unwrap().proc.as_ref().map(|p| (p.pid, p.secret.clone())).unwrap();
        assert!(runs(pid));
        // While it runs, what it says to its session with its secret is the side conversation's;
        // without it, or to another session, it's anyone's.
        assert_eq!(secret.len(), 32);
        assert_eq!(sent_by_copy(key, &secret).as_deref(), Some(side.id.as_str()));
        assert!(sent_by_copy(key, "").is_none() && sent_by_copy(key, "0123").is_none() && sent_by_copy("test:side:another", &secret).is_none());
        close(key);
        assert!(get(key).is_none() && !runs(pid) && sent_by_copy(key, &secret).is_none());
    }

    /// Each copy has its secret in its environment, for what it runs to hand on (`SIDE_VAR`):
    /// this one answers with it.
    #[test]
    fn a_copy_has_its_secret_in_its_environment() {
        let key = "test:side:secret";
        open_with(key, &crate::procs::posix_tool("sh"), &["-c", "read -r a; read -r b; read -r c; printf '{\"say\":\"%s\"}\\n{\"done\":true}\\n' \"$CODEALONG_SIDE\"; cat"]);
        let secret = state().open.get(key).unwrap().proc.as_ref().unwrap().secret.clone();
        put(key, "What's yours?");
        let side = wait_for(key, |s| !s.running);
        assert_eq!(side.turns[0].answer, secret);
        close(key);
    }

    /// A session's copy is told how to tell that session something, and that it's to only when
    /// it's asked to; a PR's conversation is told nothing of the kind.
    #[test]
    fn a_copy_is_told_how_to_tell_its_session_something() {
        let told = rules("claude:claude2:abc");
        assert!(told.starts_with(RULES) && told.contains("`codealong session send claude:claude2:abc \"<the message>\"`"));
        assert!(RULES.contains("unless what's asked here asks you to tell it something"));
        assert!(!pr_rules(&pr(), None, false, Path::new("/reads")).contains("codealong session send"));
    }

    /// A copy that doesn't read what it's asked holds up no other side conversation, nor the
    /// windows asking about them: what's written to it is written outside the lock they share.
    #[test]
    fn a_stuck_copy_holds_up_no_other() {
        let (stuck, other) = ("test:side:stuck", "test:side:other");
        open_with(stuck, &crate::procs::posix_tool("sleep"), &["600"]);
        open_with(other, &crate::procs::posix_tool("cat"), &[]);
        let started = Instant::now();
        // More than the 64 KB its input holds.
        put(stuck, &"x".repeat(1 << 20));
        put(other, "one");
        let side = wait_for(other, |s| !s.running);
        assert!(started.elapsed() < Duration::from_secs(3), "{:?}", started.elapsed());
        assert_eq!(side.turns[0].answer, "You asked: one");
        assert!(get(stuck).is_some_and(|s| s.running));
        close_now(stuck);
        close(other);
        assert!(get(stuck).is_none() && !state().closing.iter().any(|o| o.side.key == stuck));
    }

    #[test]
    fn a_copy_that_stops_says_why() {
        let key = "test:side:stops";
        open_with(key, &crate::procs::posix_tool("sh"), &["-c", "echo 'No conversation found' >&2; sleep 0.2"]);
        put(key, "anyone there?");
        let side = wait_for(key, |s| s.ended);
        assert!(!side.running);
        assert_eq!(side.turns[0].error.as_deref(), Some("The copy stopped: No conversation found"));
        assert!(state().open.get(key).unwrap().proc.is_none());
        // That it never will answer is for you to read, as an answer is.
        assert!(state().open.get(key).unwrap().answered_at.is_some());
        close(key);
    }

    #[test]
    fn an_idle_copy_ends_and_keeps_what_was_said() {
        let key = "test:side:idle";
        open_with(key, &crate::procs::posix_tool("cat"), &[]);
        put(key, "one");
        wait_for(key, |s| !s.running);
        // Only this test's copy: the others' are answering, or closed.
        std::thread::sleep(Duration::from_millis(30));
        {
            let mut st = state();
            let o = st.open.get_mut(key).unwrap();
            o.used = Instant::now() - Duration::from_secs(3600);
        }
        end_idle(Duration::from_secs(60));
        let side = get(key).unwrap();
        assert!(side.ended);
        assert_eq!(side.turns[0].answer, "You asked: one");
        close(key);
    }

    /// Word that a closed copy has answered all it was asked comes after what it said is kept
    /// (`heard`): asked again meanwhile and closed again, it's answering again, and the word
    /// doesn't end it.
    #[test]
    fn one_asked_again_and_closed_again_is_not_taken_for_answered() {
        let mut st = State::default();
        st.closing.push(Open::new(Side { id: "a".into(), key: "claude:c:1".into(), running: true, closed: true, ..Default::default() }, String::new(), 1, None));
        assert!(st.take_answered("a").is_none());
        st.closing[0].side.running = false;
        assert!(st.take_answered("a").is_some() && st.closing.is_empty());
    }

    /// Closed with nothing to answer, a side conversation is among those being kept until
    /// sides.json has it: a question asked of it meanwhile goes on from all it said, not from
    /// what the file had before.
    #[test]
    fn a_question_asked_while_one_closed_is_being_kept_goes_on_from_all_it_said() {
        let key = "test:side:being-kept";
        open_with(key, &crate::procs::posix_tool("cat"), &[]);
        put(key, "one");
        let first = wait_for(key, |s| !s.running);
        // Closed, and not kept yet: `put_away` hasn't run.
        let Some(away) = take_open(&mut state(), key, true) else { panic!("nothing open") };
        assert!(away.closing.is_none() && state().keeping.contains_key(&first.id));
        let nowhere = store::test_dir("sides-being-kept").join("sides.json");
        let side = ask_with(key, "two", Some(Reading { id: &first.id, kept_in: &nowhere }), None, echo).unwrap();
        assert_eq!((side.id.as_str(), side.turns.len()), (first.id.as_str(), 2));
        put_away(away);
        assert!(!state().keeping.contains_key(&first.id));
        let side = wait_for(key, |s| !s.running);
        assert!(side.turns[1].answer.contains("<question>\none\n</question>\n<answer>\nYou asked: one\n</answer>"), "{}", side.turns[1].answer);
        close(key);
    }

    /// A copy that answers as `Echo` does, as `ask_with` makes one.
    fn echo() -> Result<(Recipe, PathBuf, String)> {
        Ok((Recipe { program: crate::procs::posix_tool("cat").into(), args: Vec::new(), env: Vec::new(), unset: Vec::new(), dialect: Box::new(Echo) }, PathBuf::from("/"), "A session".into()))
    }

    /// A copy that takes a moment over each line it's sent, a tenth of a second.
    fn slowly() -> Result<(Recipe, PathBuf, String)> {
        let args = ["-c", "while read -r l; do sleep 0.1; printf '%s\\n' \"$l\"; done"].map(String::from).to_vec();
        Ok((Recipe { program: crate::procs::posix_tool("sh").into(), args, env: Vec::new(), unset: Vec::new(), dialect: Box::new(Echo) }, PathBuf::from("/"), "A session".into()))
    }

    /// What its session goes by to wait on you for it: when it finished what it was asked.
    fn answered_at(key: &str) -> Option<i64> {
        state().open.get(key).and_then(|o| o.answered_at)
    }

    #[test]
    fn its_session_waits_on_you_once_it_has_answered_all_it_was_asked() {
        let key = "test:side:answers";
        ask_with(key, "one", None, None, slowly).unwrap();
        ask_with(key, "two", None, None, slowly).unwrap();
        // The first answer isn't the end of what it was asked.
        wait_for(key, |s| s.turns[0].done);
        assert_eq!(answered_at(key), None);
        wait_for(key, |s| !s.running);
        let at = answered_at(key);
        assert!(at.is_some());
        // The board goes by it, and it's kept, so a restart doesn't lose it.
        let o = |f: &dyn Fn(&Open) -> Option<i64>| f(state().open.get(key).unwrap());
        assert_eq!(o(&|o| glance_of_open(o).answered_at), at);
        assert_eq!(o(&|o| kept_of(o).unwrap().answered_at), at);
        // Asked again, what it said before has been read.
        ask_with(key, "three", None, None, slowly).unwrap();
        assert_eq!(answered_at(key), None);
        wait_for(key, |s| !s.running);
        assert!(answered_at(key).is_some());
        // Closed with nothing left to answer, it has been read too, and what's kept says so.
        let away = take_open(&mut state(), key, true).unwrap();
        assert_eq!(away.kept.as_ref().map(|k| k.answered_at), Some(None));
        put_away(away);
    }

    #[test]
    fn a_copy_with_nothing_to_answer_has_nothing_for_you_to_read() {
        let mut o = Open::new(Side { id: "a".into(), key: "claude:c:1".into(), running: true, ..Default::default() }, "A session".into(), 1, None);
        finished(&mut o);
        assert!(o.answered_at.is_some());
        // Ending again, once it's stopped answering, says nothing new.
        o.answered_at = None;
        finished(&mut o);
        assert_eq!(o.answered_at, None);
    }

    /// One closed to have the box back goes on answering, which is when it's left for you to find:
    /// what's kept of it once it has answered is all that's left of it.
    #[test]
    fn one_closed_while_it_answers_keeps_its_answer_for_you_to_read() {
        let mut o = Open::new(Side { id: "a".into(), key: "claude:c:1".into(), turns: vec![Turn { question: "one".into(), ..Default::default() }], running: true, closed: true, ..Default::default() }, "A session".into(), 1, None);
        apply(&mut o, Event::Done(None));
        assert!(!o.side.running && o.answered_at.is_some());
        assert_eq!(kept_of(&o).unwrap().answered_at, o.answered_at);
    }

    /// Asked while you read one that's closed, a question goes on in it, not in a new copy that
    /// knows none of it: the new copy is told what was asked and answered there first, and the one
    /// open before is closed.
    #[test]
    fn a_question_asked_as_one_is_read_goes_on_in_it() {
        let key = "test:side:goes-on";
        open_with(key, &crate::procs::posix_tool("cat"), &[]);
        put(key, "what's open?");
        let before = wait_for(key, |s| !s.running);
        let before_pid = state().open.get(key).unwrap().proc.as_ref().unwrap().pid;
        let turn = |question: &str, answer: &str, error: Option<&str>| Turn { question: question.into(), answer: answer.into(), error: error.map(String::from), done: true, at: 2, ..Default::default() };
        let kept_in = store::test_dir("sides-goes-on").join("sides.json");
        keep_in(&kept_in, Kept { id: "k1".into(), key: key.into(), title: "A session".into(), started_at: 2, last_at: 3, turns: vec![turn("which commits need a review? images/0123456789abcdef.png", "#177 and #182.", None), turn("who wrote them?", "", Some("Closed before it answered."))], answering: false, answered_at: None }).unwrap();
        // One deleted meanwhile is said to be, and nothing changes.
        let gone = ask_with(key, "and now?", Some(Reading { id: "k0", kept_in: &kept_in }), None, echo).unwrap_err();
        assert_eq!(gone.to_string(), DELETED);
        assert_eq!(get(key).unwrap().id, before.id);
        let side = ask_with(key, "who reviews them?", Some(Reading { id: "k1", kept_in: &kept_in }), None, echo).unwrap();
        assert_eq!(side.id, "k1");
        assert_eq!(side.turns.iter().map(|t| t.question.as_str()).collect::<Vec<_>>(), ["which commits need a review? images/0123456789abcdef.png", "who wrote them?", "who reviews them?"]);
        // The one open before ended, as Close ends one that isn't answering.
        assert!(!runs(before_pid));
        let side = wait_for(key, |s| !s.running);
        let answer = &side.turns[2].answer;
        assert!(answer.starts_with("You asked: This side conversation began with an earlier copy"), "{answer}");
        // What was pasted with a question goes as its path, as it did then.
        let image = format!("{}/0123456789abcdef.png", crate::attachments::images_dir().display());
        assert!(answer.contains(&format!("<question>\nwhich commits need a review? {}\n</question>\n<answer>\n#177 and #182.\n</answer>\n\n<question>\nwho wrote them?\n</question>\n<answer>\n(No answer: Closed before it answered.)\n</answer>", image)), "{answer}");
        assert!(answer.ends_with("What you're asked now:\n\nwho reviews them?"), "{answer}");
        // What's shown and kept is what was typed.
        assert_eq!(state().open.get(key).map(|o| (o.started_at, kept_of(o).unwrap().turns.len())), Some((2, 3)));
        close(key);
    }

    /// `/fork` in a side conversation's box: the session's copy is told what was asked and answered
    /// in the one shown, open or kept, as far as it's gone, then what to do, and which session it
    /// was forked from, so it can be asked to tell that one.
    #[test]
    fn a_fork_from_a_side_conversation_is_told_what_was_said_there() {
        let key = "test:side:fork";
        open_with(key, &crate::procs::posix_tool("cat"), &[]);
        put(key, "what's left before the release?");
        let open = wait_for(key, |s| !s.running);
        let kept_in = store::test_dir("sides-fork").join("sides.json");
        let prompt = forked_with(key, &said_in(key, &open.id, &kept_in).unwrap(), "Do all of it, then tell the main session.");
        assert!(prompt.starts_with("Before this copy of the conversation was made, I asked another copy of it some questions on the side, which the original conversation never saw."), "{prompt}");
        assert!(prompt.contains("\n<question>\nwhat's left before the release?\n</question>\n<answer>\nYou asked: what's left before the release?\n</answer>\n"), "{prompt}");
        assert!(prompt.ends_with(&format!("as Codealong session {key}. What I want from you now:\n\nDo all of it, then tell the main session.")), "{prompt}");
        // One kept, by its session's key alone; one deleted is nowhere.
        let turn = Turn { question: "which PRs?".into(), answer: "#12 and #14.".into(), done: true, ..Default::default() };
        keep_in(&kept_in, Kept { id: "k1".into(), key: key.into(), title: "A session".into(), started_at: 1, last_at: 2, turns: vec![turn], answering: false, answered_at: None }).unwrap();
        assert_eq!(said_in(key, "k1", &kept_in).map(|t| t[0].answer.clone()).as_deref(), Some("#12 and #14."));
        assert!(said_in("test:side:another", "k1", &kept_in).is_none());
        assert!(said_in(key, "k0", &kept_in).is_none());
        // A question still being answered says so.
        let answering = [Turn { question: "and the docs?".into(), answer: "The guide needs".into(), ..Default::default() }, Turn { question: "and then?".into(), ..Default::default() }];
        assert!(said(&answering, false).contains("<answer>\nThe guide needs\n(Still being answered.)\n</answer>"), "{}", said(&answering, false));
        assert!(said(&answering, false).contains("<answer>\n(Not answered yet.)\n</answer>"), "{}", said(&answering, false));
        // What was pasted with a question goes as it was typed, for the fork's start to attach as
        // it attaches a prompt's (`background_args`), which a full path would get past.
        let pasted = [Turn { question: "what's wrong here? images/0123456789abcdef.png".into(), answer: "The gate.".into(), done: true, ..Default::default() }];
        let prompt = forked_with(key, &pasted, "Fix it.");
        assert!(prompt.contains("<question>\nwhat's wrong here? images/0123456789abcdef.png\n</question>"), "{prompt}");
        assert_eq!(crate::attachments::kinds(&prompt), (true, false));
        // It's asked to do something.
        assert_eq!(fork_prompt(key, &open.id, "  ").unwrap_err().to_string(), "Say what the copy should do: /fork, then what to do.");
        close(key);
    }

    /// A question to an open one whose copy has ended goes on in it, in a new copy told what was
    /// said.
    #[test]
    fn a_question_to_one_whose_copy_ended_goes_on_in_it() {
        let key = "test:side:ended";
        open_with(key, &crate::procs::posix_tool("cat"), &[]);
        put(key, "one");
        let first = wait_for(key, |s| !s.running);
        {
            let mut st = state();
            let o = st.open.get_mut(key).unwrap();
            end(o.proc.take().unwrap());
            o.side.ended = true;
        }
        let side = ask_with(key, "two", None, None, echo).unwrap();
        assert_eq!((side.id.as_str(), side.ended), (first.id.as_str(), false));
        let side = wait_for(key, |s| !s.running);
        assert_eq!(side.turns[0].answer, "You asked: one");
        assert!(side.turns[1].answer.contains("<question>\none\n</question>\n<answer>\nYou asked: one\n</answer>"), "{}", side.turns[1].answer);
        close(key);
    }

    /// Asked again as it's read, one closed while its copy answers is the open one again, and its
    /// copy takes the question once it has answered: no new copy is made.
    #[test]
    fn a_question_to_one_closed_and_still_answering_goes_to_its_copy() {
        let key = "test:side:reopened";
        // Each line comes back almost half a second after it went, so it's still answering.
        open_with(key, &crate::procs::posix_tool("sh"), &["-c", "while read -r l; do sleep 0.4; printf '%s\\n' \"$l\"; done"]);
        put(key, "one");
        let (id, pid) = state().open.get(key).map(|o| (o.side.id.clone(), o.proc.as_ref().unwrap().pid)).unwrap();
        close(key);
        assert!(get(key).is_none() && closing_of(key).is_some());
        let nowhere = store::test_dir("sides-reopened").join("sides.json");
        let side = ask_with(key, "two", Some(Reading { id: &id, kept_in: &nowhere }), None, || bail!("No new copy is wanted.")).unwrap();
        assert_eq!((side.id.as_str(), side.closed, side.running), (id.as_str(), false, true));
        assert!(closing_of(key).is_none() && runs(pid));
        let side = wait_for(key, |s| !s.running);
        assert_eq!(side.turns.iter().map(|t| t.answer.as_str()).collect::<Vec<_>>(), ["You asked: one", "You asked: two"]);
        close(key);
    }

    /// What `notify` told the windows, from the first test that asks: every test's, so each
    /// looks for its own key.
    fn told() -> &'static Mutex<Vec<Side>> {
        static TOLD: Mutex<Vec<Side>> = Mutex::new(Vec::new());
        let _ = NOTIFY.set(Box::new(|side| TOLD.lock().unwrap_or_else(|e| e.into_inner()).push(side)));
        &TOLD
    }

    /// The last the windows were told of `key`'s side conversation closed while it answered, once
    /// it has stopped answering.
    fn told_closed(key: &str) -> Side {
        for _ in 0..200 {
            let last = told().lock().unwrap_or_else(|e| e.into_inner()).iter().rev().find(|s| s.key == key && s.closed).cloned();
            if let Some(side) = last.filter(|s| !s.running) {
                return side;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        panic!("the closed side conversation never stopped answering");
    }

    fn closing_of(key: &str) -> Option<Glance> {
        state().closing.iter().find(|o| o.side.key == key).map(glance_of_open)
    }

    #[test]
    fn a_copy_closed_while_it_answers_answers_what_it_was_asked_and_then_ends() {
        let key = "test:side:closing";
        told();
        // An answer that takes a moment: each line comes back a fifth of a second after it went.
        open_with(key, &crate::procs::posix_tool("sh"), &["-c", "while read -r l; do sleep 0.2; printf '%s\\n' \"$l\"; done"]);
        put(key, "one");
        put(key, "two");
        let pid = state().open.get(key).unwrap().proc.as_ref().unwrap().pid;
        close(key);
        // The session has no side conversation open, and the copy goes on, listed as answering
        // and read where the kept ones are, both questions in it.
        assert!(get(key).is_none() && runs(pid));
        let g = closing_of(key).unwrap();
        assert_eq!((g.asked, g.running, g.open), (2, true, false));
        let read = state().closing.iter().find(|o| o.side.key == key).map(as_it_is).unwrap();
        assert_eq!(read.turns.iter().map(|t| t.question.as_str()).collect::<Vec<_>>(), ["one", "two"]);
        // Read as answering, so a window that opens now says so.
        assert!(read.answering);
        let side = told_closed(key);
        assert_eq!(side.turns.iter().map(|t| (t.answer.as_str(), t.done, t.error.as_deref())).collect::<Vec<_>>(), [("You asked: one", true, None), ("You asked: two", true, None)]);
        // Then it's gone: its copy ended, and what it said is kept.
        assert!(closing_of(key).is_none() && !runs(pid) && get(key).is_none());
    }

    #[test]
    fn a_closed_copy_that_answers_nothing_is_stopped() {
        let key = "test:side:closed-stuck";
        told();
        open_with(key, &crate::procs::posix_tool("sleep"), &["600"]);
        put(key, "anyone there?");
        let pid = state().open.get(key).unwrap().proc.as_ref().unwrap().pid;
        close(key);
        assert!(runs(pid));
        // Answering, it isn't idle, however long ago it was asked.
        end_idle(Duration::from_secs(60));
        assert!(closing_of(key).is_some());
        if let Some(o) = state().closing.iter_mut().find(|o| o.side.key == key) {
            o.used = Instant::now() - Duration::from_secs(3600);
        }
        end_idle(Duration::from_secs(60));
        let side = told_closed(key);
        assert!(side.turns[0].done && side.turns[0].error.as_deref().is_some_and(|e| e.starts_with("Stopped: once closed, nothing came from it for")), "{:?}", side.turns[0]);
        assert!(closing_of(key).is_none() && !runs(pid));
    }

    #[test]
    fn forgetting_a_closed_copy_still_answering_stops_it() {
        let key = "test:side:closed-forgotten";
        told();
        open_with(key, &crate::procs::posix_tool("sleep"), &["600"]);
        put(key, "anyone there?");
        let pid = state().open.get(key).unwrap().proc.as_ref().unwrap().pid;
        close(key);
        let id = state().closing.iter().find(|o| o.side.key == key).unwrap().side.id.clone();
        stop_closing("test:side:other-caller", &id);
        assert!(closing_of(key).is_some() && runs(pid), "wrong session key must not stop closing copy");
        stop_closing(key, &id);
        assert!(closing_of(key).is_none() && !runs(pid));
        assert!(!told_closed(key).running);
    }

    /// Delete on one closed and still answering, as a turn of its ends: the turn's keeping can't
    /// bring it back.
    #[test]
    fn a_turn_kept_after_its_conversation_is_forgotten_stays_forgotten() {
        let dir = store::test_dir("sides-forgotten");
        let path = dir.join("sides.json");
        let kept = |id: &str, answer: &str| Kept { id: id.into(), key: "claude:c:1".into(), title: "A session".into(), started_at: 1, last_at: 2, turns: vec![Turn { question: "why?".into(), answer: answer.into(), done: true, at: 1, ..Default::default() }], answering: false, answered_at: None };
        let id = format!("forgotten-{}", std::process::id());
        keep_at(&path, kept(&id, "Because.")).unwrap();
        keep_at(&path, kept("other", "No.")).unwrap();
        // A mismatched session key must neither delete the owner's record nor poison `forgotten`.
        forget_at(&path, "claude:other:2", &id).unwrap();
        assert_eq!(load(&path).len(), 2);
        keep_at(&path, kept(&id, "Still kept after wrong-key forget.")).unwrap();
        assert_eq!(past_in(&path, "claude:c:1").iter().find(|k| k.id == id).unwrap().turns[0].answer, "Still kept after wrong-key forget.");
        forget_at(&path, "claude:c:1", &id).unwrap();
        keep_at(&path, kept(&id, "Because, and more.")).unwrap();
        assert_eq!(load(&path).iter().map(|k| k.id.as_str()).collect::<Vec<_>>(), ["other"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn whats_read_of_a_session_has_the_ones_still_answering_in_place_of_whats_kept_of_them() {
        let kept = |id: &str, last_at: i64, done: bool| Kept { id: id.into(), key: "claude:c:1".into(), title: "A session".into(), started_at: 1, last_at, turns: vec![Turn { question: "why?".into(), done, at: last_at, ..Default::default() }], answering: false, answered_at: None };
        let all = with_closing(vec![kept("b", 20, true), kept("a", 10, true)], vec![Kept { answering: true, ..kept("a", 30, false) }]);
        assert_eq!(all.iter().map(|k| (k.id.as_str(), k.last_at, k.turns[0].done, k.answering)).collect::<Vec<_>>(), [("a", 30, false, true), ("b", 20, true, false)]);
        // What's kept never says it's answering.
        assert!(!serde_json::to_value(&all[1]).unwrap().as_object().unwrap().contains_key("answering"));
    }

    #[test]
    fn an_answer_starts_at_its_first_word() {
        let mut o = Open::new(Side { id: "s1".into(), key: "claude:c:1".into(), turns: vec![Turn { question: "q".into(), at: 5, ..Default::default() }, Turn { question: "next".into(), at: 6, ..Default::default() }], running: true, ..Default::default() }, "A session".into(), 5, None);
        assert_eq!(kept_of(&o), None);
        for e in [Event::Said("\n\n".into()), Event::Tool("Read · `a.rs`\nmore".into()), Event::Said("It ".into()), Event::Tool("Bash · `git status`".into())] {
            apply(&mut o, e);
        }
        assert_eq!(o.side.turns[0].tool.as_deref(), Some("Bash · `git status`"));
        for e in [Event::Said("does.\n".into()), Event::Done(None)] {
            apply(&mut o, e);
        }
        let answered = Turn { id: None, question: "q".into(), answer: "It does.".into(), tools: vec!["Read · `a.rs`".into(), "Bash · `git status`".into()], tool: None, done: true, error: None, at: 5 };
        assert_eq!(o.side.turns[0], answered);
        assert!(!o.side.running);
        // What's kept is what has ended: the question still waiting isn't in it.
        let kept = kept_of(&o).unwrap();
        assert_eq!((kept.id.as_str(), kept.key.as_str(), kept.title.as_str(), kept.started_at), ("s1", "claude:c:1", "A session", 5));
        assert_eq!(kept.turns, [answered]);
    }

    #[test]
    fn side_conversations_are_kept_to_read_later() {
        let dir = std::env::temp_dir().join(format!("codealong-sides-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("sides.json");
        let kept = |id: &str, key: &str, last_at: i64, answer: &str| Kept { id: id.into(), key: key.into(), title: "A session".into(), started_at: 1, last_at, turns: vec![Turn { question: "why?".into(), answer: answer.into(), done: true, at: 1, ..Default::default() }], answering: false, answered_at: None };
        assert!(past_in(&path, "claude:c:1").is_empty());
        keep_in(&path, kept("a", "claude:c:1", 10, "Because.")).unwrap();
        keep_in(&path, kept("b", "codex:x:2", 20, "No.")).unwrap();
        keep_in(&path, kept("c", "claude:c:1", 30, "Yes.")).unwrap();
        // A follow-up is written in place of what was kept of its conversation.
        keep_in(&path, kept("a", "claude:c:1", 40, "Because, and more.")).unwrap();
        let of = past_in(&path, "claude:c:1");
        assert_eq!(of.iter().map(|k| (k.id.as_str(), k.turns[0].answer.as_str())).collect::<Vec<_>>(), [("a", "Because, and more."), ("c", "Yes.")]);
        assert_eq!(load(&path).len(), 3);
        forget_in(&path, "claude:c:1", "a").unwrap();
        assert_eq!(past_in(&path, "claude:c:1").iter().map(|k| k.id.as_str()).collect::<Vec<_>>(), ["c"]);
        // Only the latest are kept.
        for i in 0..KEPT + 5 {
            keep_in(&path, kept(&format!("n{i}"), "claude:c:9", 100 + i as i64, "ok")).unwrap();
        }
        let all = load(&path);
        assert_eq!(all.len(), KEPT);
        assert_eq!((all[0].id.as_str(), all[KEPT - 1].id.clone()), ("n5", format!("n{}", KEPT + 4)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_board_lists_each_sessions_side_conversations_the_open_one_in_place_of_what_was_kept() {
        let turn = |q: &str, at: i64, done: bool| Turn { question: q.into(), done, at, ..Default::default() };
        let kept = |id: &str, key: &str, started_at: i64| Kept { id: id.into(), key: key.into(), title: "A session".into(), started_at, last_at: started_at + 1, turns: vec![turn("\n  Why is it slow?\nIt was fast.", started_at, true)], answering: false, answered_at: None };
        let all: Vec<(String, Glance)> = [kept("a", "claude:c:1", 10), kept("b", "claude:c:1", 50), kept("c", "codex:x:2", 30)].iter().map(|k| (k.key.clone(), glance_of_kept(k))).collect();
        assert_eq!(all[0].1, Glance { id: "a".into(), question: "Why is it slow?".into(), asked: 1, running: false, open: false, started_at: 10, last_at: 11, answered_at: None });
        // `a` asked again: its copy answers the second question.
        let o = Open::new(Side { id: "a".into(), key: "claude:c:1".into(), turns: vec![turn("Why is it slow?", 10, true), turn("And now?", 70, false)], running: true, ..Default::default() }, "A session".into(), 10, None);
        let by = glances_of(&all, vec![(o.side.key.clone(), glance_of_open(&o))]);
        let of = |key: &str| by[key].iter().map(|g| (g.id.as_str(), g.asked, g.running, g.open, g.last_at)).collect::<Vec<_>>();
        assert_eq!(of("claude:c:1"), [("b", 1, false, false, 51), ("a", 2, true, true, 70)]);
        assert_eq!(of("codex:x:2"), [("c", 1, false, false, 31)]);
        assert_eq!(by.len(), 2);
    }

    /// What's kept of a conversation that went on is never written over by a record of it from
    /// before, written late: a close's, say, behind the answers of a copy that went on from it.
    #[test]
    fn a_record_from_before_written_late_leaves_what_went_on_kept() {
        let path = store::test_dir("sides-written-late").join("sides.json");
        let turn = |q: &str| Turn { question: q.into(), answer: "Yes.".into(), done: true, at: 1, ..Default::default() };
        let kept = |turns: Vec<Turn>| Kept { id: "a".into(), key: "claude:c:1".into(), title: "A session".into(), started_at: 1, last_at: 2, turns, answering: false, answered_at: None };
        keep_in(&path, kept(vec![turn("one"), turn("two")])).unwrap();
        keep_in(&path, kept(vec![turn("one")])).unwrap();
        assert_eq!(past_in(&path, "claude:c:1").iter().map(|k| k.turns.len()).collect::<Vec<_>>(), [2]);
        // Closed as its last turn ended, what the turn's end made comes late: it's still read.
        let closed = Kept { last_at: 9, answered_at: None, ..kept(vec![turn("one"), turn("two")]) };
        keep_in(&path, closed.clone()).unwrap();
        keep_in(&path, Kept { last_at: 8, answered_at: Some(8), ..closed }).unwrap();
        assert_eq!(past_in(&path, "claude:c:1").iter().map(|k| k.answered_at).collect::<Vec<_>>(), [None]);
    }

    /// sides.json holds every conversation kept: one that doesn't read (another build's shape, a
    /// write cut short) isn't started over from the turn that just ended.
    #[test]
    fn a_kept_file_that_does_not_read_is_never_written_over() {
        let dir = store::test_dir("sides-unreadable");
        let path = dir.join("sides.json");
        let kept = |id: &str| Kept { id: id.into(), key: "claude:c:1".into(), title: "A session".into(), started_at: 1, last_at: 2, turns: vec![Turn { question: "why?".into(), answer: "Because.".into(), done: true, at: 1, ..Default::default() }], answering: false, answered_at: None };
        keep_in(&path, kept("a")).unwrap();
        for bytes in [r#"{"version":2,"kept":[]}"#, r#"[{"id":"a","key":"claude:c:1","#] {
            std::fs::write(&path, bytes).unwrap();
            let e = keep_in(&path, kept("b")).unwrap_err().to_string();
            assert!(e.starts_with("sides.json doesn't read as a list of side conversations"), "{e}");
            assert!(forget_in(&path, "claude:c:1", "a").is_err());
            assert_eq!(std::fs::read_to_string(&path).unwrap(), bytes);
            // Nothing to show meanwhile.
            assert!(past_in(&path, "claude:c:1").is_empty());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// PR #7 of `o/r`, on the branch `feat`, held by the worktree `/held`.
    fn pr() -> PrItem {
        use crate::model::{Checks, Merge, PrState};
        PrItem { key: "o/r#7".into(), repo_slug: "o/r".into(), repo: "r".into(), project: "P".into(), number: 7, title: "Add teams".into(), url: "https://github.com/o/r/pull/7".into(), state: PrState::Open, author: Some("ana".into()), mine: false, review_requested: true, requested_by: None, requested_at: None, reviewers_asked: Vec::new(), team_asks: Vec::new(), asked: None, snoozed_until: None, snoozed_wake: None, nudge: false, nudge_by_default: false, watched: false, review_first: false, waits_to_merge: false, taken_over: false, primary: None, primary_by: None, head: "feat".into(), base: Some("main".into()), checks: Checks::default(), merge: Merge::Unknown, additions: 1, deletions: 0, changed_files: 1, created_at: 0, updated_at: 0, merged_at: None, closed_at: None, lanes: vec!["held".into()], sessions: Vec::new(), head_oid: None, authored_by: None, labels: Vec::new(), auto_review: None, last_review: None, stale_approval: None, turn: None, deploy: None, shared_review: Default::default() }
    }

    #[test]
    fn a_prs_conversation_runs_where_its_branch_is_else_in_a_checkout_of_its_repo() {
        use crate::fixtures::{lane, scratch};
        let dir = scratch("pr-folder");
        let at = |name: &str| {
            let p = dir.join(name);
            std::fs::create_dir_all(&p).unwrap();
            p.to_string_lossy().into_owned()
        };
        let of = |id: &str, path: String, slug: &str, branch: &str, origin: Origin| Lane { path, repo_slug: Some(slug.into()), branch: Some(branch.into()), origin, ..lane(id, Vec::new()) };
        let (main, other, held) = (of("main", at("main"), "o/r", "main", Origin::Main), of("other", at("other"), "o/r", "x", Origin::Script), of("held", at("held"), "o/r", "feat", Origin::Script));
        let elsewhere = of("else", at("else"), "o/else", "main", Origin::Main);
        let board = |lanes: Vec<Lane>| Board { lanes, ..Default::default() };
        let pr = pr();
        assert_eq!(pr_folder(&board(vec![main.clone(), held.clone()]), &pr), (Some(PathBuf::from(&held.path)), true));
        // A worktree that held it and has moved on to another branch doesn't hold it now.
        let moved = Lane { branch: Some("next".into()), ..held.clone() };
        assert_eq!(pr_folder(&board(vec![other.clone(), moved, main.clone()]), &pr), (Some(PathBuf::from(&main.path)), false));
        // Without the main checkout, any of the repo's; one under the repo's old name too.
        let renamed = Lane { repo_slug: Some("o/old".into()), repo_slug_now: Some("o/r".into()), ..other.clone() };
        assert_eq!(pr_folder(&board(vec![elsewhere.clone(), renamed]), &pr), (Some(PathBuf::from(&other.path)), false));
        // Another device's worktree, or a folder that's gone, is no place to run.
        let theirs = Lane { device: Some(crate::model::DeviceTag { name: "Mini".into(), short: "M".into(), color: "blue".into(), online: true, last_seen: None }), ..held.clone() };
        let gone = Lane { path: dir.join("gone").to_string_lossy().into_owned(), ..main.clone() };
        assert_eq!(pr_folder(&board(vec![theirs, gone, elsewhere]), &pr), (None, false));
    }

    #[test]
    fn a_prs_conversation_is_told_what_it_is_where_to_read_it_and_to_only_look() {
        let pr = pr();
        let reads = Path::new("/support/pr-reading/o+r+7");
        let rules = pr_rules(&pr, Some(Path::new("/held")), true, reads);
        assert!(rules.starts_with("You're answering questions about pull request #7 in o/r, “Add teams” (https://github.com/o/r/pull/7), which merges feat into main, from someone reviewing it."), "{rules}");
        assert!(rules.contains("/support/pr-reading/o+r+7/pr.md") && rules.contains("/support/pr-reading/o+r+7/pr.diff"));
        assert!(rules.contains("has its branch checked out") && rules.contains("don't comment on GitHub"));
        assert!(pr_rules(&pr, Some(Path::new("/main")), false, reads).contains("a checkout of o/r without its branch"));
        assert!(pr_rules(&pr, None, false, reads).contains("no checkout of o/r on this machine"));
        assert_eq!(reading_dir(&pr).file_name().unwrap(), "o+r+7");
    }

    #[test]
    fn closing_at_once_keeps_what_was_asked_and_says_what_it_cut_short() {
        let turn = |question: &str, answer: &str, done: bool| Turn { question: question.into(), answer: answer.into(), done, tool: (!done).then(|| "Read · `a.rs`".to_string()), ..Default::default() };
        let mut o = Open::new(Side { id: "s1".into(), key: "claude:c:1".into(), turns: vec![turn("one", "Done.", true), turn("two", "Half of ", false), turn("three", "", false)], running: true, ..Default::default() }, "A session".into(), 5, None);
        cut_short(&mut o.side);
        let kept = kept_of(&o).unwrap();
        assert_eq!(kept.turns.iter().map(|t| (t.answer.as_str(), t.error.as_deref())).collect::<Vec<_>>(), [("Done.", None), ("Half of", Some("Closed before it finished.")), ("", Some("Closed before it answered."))]);
        assert!(kept.turns.iter().all(|t| t.done && t.tool.is_none()));
    }

    #[cfg(unix)]
    #[test]
    fn run_recipe_once_reads_answer_and_clears_oneshot_pid() {
        let recipe = Recipe { program: "cat".into(), args: Vec::new(), env: Vec::new(), unset: Vec::new(), dialect: Box::new(Echo) };
        let (answer, tools) = run_recipe_once(recipe, Path::new("/"), "check this", Duration::from_secs(10)).unwrap();
        assert_eq!(answer, "You asked: check this");
        assert_eq!(tools, vec!["looking".to_string()]);
        assert!(state().oneshot_pids.is_empty(), "pid guard clears after run");
    }

    /// A copy the server's previous build started runs on once it has become this one: this one
    /// knows it from what the last wrote down, by its pid and start time, until it ends.
    #[test]
    fn a_copy_the_last_build_started_is_known_until_it_ends() {
        let path = crate::store::test_dir("side-copies").join("side-copies.json");
        let mut copy = std::process::Command::new(crate::procs::posix_tool("sleep")).arg("30").spawn().unwrap();
        let pid = copy.id();
        note_running(&path, pid);
        let inherited = still_running(&store::read_or_default::<Vec<Running>>(&path), crate::procs::proc_start_ms);
        assert!(is_running(&inherited, pid, crate::procs::proc_start_ms));
        assert!(!is_running(&inherited, pid, |_| Some(1)), "a later process given its pid isn't it");
        // What keeps it out of the account's live sessions and the permission hook.
        state().inherited.extend(inherited.iter().copied());
        assert!(runs(pid));
        copy.kill().unwrap();
        copy.wait().unwrap();
        assert!(!runs(pid), "it has ended");
        state().inherited.retain(|r| r.pid != pid);
        note_running(&path, std::process::id());
        let saved: Vec<Running> = store::read_or_default(&path);
        assert_eq!(saved.iter().map(|r| r.pid).collect::<Vec<_>>(), [std::process::id()], "the one that ended is let go");
    }

    #[test]
    fn follow_in_rekeys_kept_side_conversations_from_moved_session_to_copy() {
        let dir = crate::store::test_dir("side-follow");
        let path = dir.join("sides.json");
        let kept = vec![
            Kept { id: "s1".into(), key: "claude:one:from".into(), title: "Work".into(), started_at: 10, last_at: 20, turns: vec![], answering: false, answered_at: None },
            Kept { id: "s2".into(), key: "claude:one:other".into(), title: "Other".into(), started_at: 15, last_at: 25, turns: vec![], answering: false, answered_at: None },
        ];
        crate::store::save_whole(&path, &kept).unwrap();
        assert!(follow_in(&path, "claude:one:from", "claude:two:copy").unwrap());
        assert!(!follow_in(&path, "claude:one:from", "claude:two:copy").unwrap(), "idempotent once moved");
        let after: Vec<Kept> = crate::store::read_or_default(&path);
        assert_eq!(after.iter().map(|k| (k.id.as_str(), k.key.as_str())).collect::<Vec<_>>(), vec![("s1", "claude:two:copy"), ("s2", "claude:one:other")]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn ask_with_ignores_closing_and_keeping_conversations_of_other_sessions() {
        let dir = crate::store::test_dir("side-ask-owner");
        let kept_in = dir.join("sides.json");
        let keeping_id = "other-keeping-1";
        let owner_key = "claude:work:secret-owner";
        let caller_key = "claude:personal:caller";

        // Start a real running copy that stays answering across `close`, so `proc.is_some()` and
        // `answers` would be true if `ask_with` failed to check `o.side.key == key`.
        open_with(owner_key, &crate::procs::posix_tool("sh"), &["-c", "while read -r l; do sleep 0.4; printf '%s\\n' \"$l\"; done"]);
        put(owner_key, "one");
        let (closing_id, pid) = state().open.get(owner_key).map(|o| (o.side.id.clone(), o.proc.as_ref().unwrap().pid)).unwrap();
        close(owner_key);
        assert!(closing_of(owner_key).is_some() && runs(pid));

        {
            let mut st = state();
            st.keeping.insert(
                keeping_id.into(),
                Kept {
                    id: keeping_id.into(),
                    key: owner_key.into(),
                    title: "Secret kept".into(),
                    started_at: 11,
                    last_at: 12,
                    turns: vec![Turn { question: "kept q".into(), answer: "kept a".into(), done: true, ..Default::default() }],
                    answering: false,
                    answered_at: None,
                },
            );
        }

        let err_closing = ask_with(caller_key, "steal closing", Some(Reading { id: &closing_id, kept_in: &kept_in }), None, || {
            Ok((Recipe { program: "cat".into(), args: Vec::new(), env: Vec::new(), unset: Vec::new(), dialect: Box::new(Echo) }, PathBuf::from("/"), "Caller".into()))
        })
        .unwrap_err();
        assert_eq!(err_closing.to_string(), DELETED);

        let err_keeping = ask_with(caller_key, "steal keeping", Some(Reading { id: keeping_id, kept_in: &kept_in }), None, || {
            Ok((Recipe { program: "cat".into(), args: Vec::new(), env: Vec::new(), unset: Vec::new(), dialect: Box::new(Echo) }, PathBuf::from("/"), "Caller".into()))
        })
        .unwrap_err();
        assert_eq!(err_keeping.to_string(), DELETED);

        // Wrong-key forget must leave both the owner's closing copy and keeping entry intact.
        stop_closing(caller_key, &closing_id);
        {
            let st = state();
            assert!(st.closing.iter().any(|o| o.side.key == owner_key && o.side.id == closing_id && o.proc.is_some()), "owner live closing copy must stay intact");
            assert!(st.keeping.get(keeping_id).is_some_and(|k| k.key == owner_key), "owner keeping entry must stay intact");
            assert!(!st.open.contains_key(caller_key), "caller must not open stolen conversation");
        }

        // The owner itself can still reopen its live closing copy on the same process.
        let reopened = ask_with(owner_key, "two", Some(Reading { id: &closing_id, kept_in: &kept_in }), None, || bail!("No new copy is wanted.")).unwrap();
        assert_eq!((reopened.id.as_str(), reopened.closed, reopened.running), (closing_id.as_str(), false, true));
        assert!(closing_of(owner_key).is_none() && runs(pid));
        let done = wait_for(owner_key, |s| !s.running);
        assert_eq!(done.turns.iter().map(|t| t.answer.as_str()).collect::<Vec<_>>(), ["You asked: one", "You asked: two"]);
        close(owner_key);
        state().keeping.remove(keeping_id);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn side_tracks_intended_pending_id_per_turn_and_clears_when_idle() {
        let dir = crate::store::test_dir("side-pending-gates");
        let gate1 = dir.join("gate-1");
        let gate2 = dir.join("gate-2");
        let script = format!(
            "n=0; while IFS= read -r l; do case \"$l\" in *'\"done\"'*) n=$((n+1)); g=\"{}/gate-$n\"; while [ ! -f \"$g\" ]; do sleep 0.01; done;; esac; printf '%s\\n' \"$l\"; done",
            dir.display()
        );
        let key = "claude:work:pending-track";
        let recipe = || Ok((Recipe { program: crate::procs::posix_tool("sh").into(), args: vec!["-c".into(), script.clone()], env: Vec::new(), unset: Vec::new(), dialect: Box::new(Echo) }, PathBuf::from("/"), "Track".into()));

        // Turn 1 is gated on `gate-1`: deterministically holds `ask-1`.
        ask_with_pending(key, "first question", None, None, Some("ask-1".into()), recipe).unwrap();
        let secret = state().open.get(key).unwrap().proc.as_ref().unwrap().secret.clone();
        assert_eq!(copy_pending_id(key, &secret).as_deref(), Some("ask-1"));

        // Queue turn 2 with `ask-2` while turn 1 is still gated: active turn remains `ask-1`.
        ask_with_pending(key, "second question", None, None, Some("ask-2".into()), || bail!("reuses live copy")).unwrap();
        assert_eq!(copy_pending_id(key, &secret).as_deref(), Some("ask-1"));

        // Release turn 1 while turn 2 stays gated on `gate-2`: deterministically transitions to `ask-2`.
        std::fs::write(&gate1, "go").unwrap();
        let _ = wait_for(key, |s| s.turns.first().is_some_and(|t| t.done));
        assert_eq!(copy_pending_id(key, &secret).as_deref(), Some("ask-2"));

        // Release turn 2: once idle, `pending_id` clears to `None`.
        std::fs::write(&gate2, "go").unwrap();
        let done = wait_for(key, |s| !s.running);
        assert_eq!(done.turns.len(), 2);
        assert_eq!(copy_pending_id(key, &secret), None);

        close(key);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn follow_preserves_running_copy_authentication_for_old_key() {
        let old_key = "claude:one:move-auth-old";
        let new_key = "claude:two:move-auth-copy";
        let side = ask_with_pending(old_key, "check rollout", None, None, Some("ask-old".into()), echo).unwrap();
        let secret = state().open.get(old_key).unwrap().proc.as_ref().unwrap().secret.clone();
        let _ = wait_for(old_key, |s| !s.running);

        // Move the session: `follow` rekeys the side conversation to `new_key`, clears pre-move
        // `pending_id`, and keeps the running copy's secret valid for `old_key` (which its prompt
        // still tells it to message) as well as `new_key`.
        follow(old_key, new_key).unwrap();
        assert_eq!(sent_by_copy(old_key, &secret).as_deref(), Some(side.id.as_str()));
        assert_eq!(sent_by_copy(new_key, &secret).as_deref(), Some(side.id.as_str()));
        assert_eq!(sent_by_copy("claude:other:unrelated", &secret), None);
        assert_eq!(copy_pending_id(old_key, &secret), None);

        // End-to-end sender identification + move forwarding + delivery hold on waiting copy.
        use crate::model::{Harness, Need, Session, Status};
        let sender = crate::send::Sender::Side(sent_by_copy(old_key, &secret));
        let old = Session { title: "Northwind deploy plan".into(), live: false, status: Status::Stopped, ..Session::new(Harness::Claude, "one", "move-auth-old") };
        let copy = Session { title: "Northwind deploy plan".into(), live: true, hosted: true, status: Status::Needs, need: Some(Need::Question), ..Session::new(Harness::Claude, "two", "move-auth-copy") };
        let board = Board { lanes: vec![crate::fixtures::lane("/work", vec![old.clone(), copy.clone()])], ..Board::default() };
        let mut cfg = Config::default();
        cfg.accounts.push(crate::config::AccountCfg { name: "two".into(), harness: "claude".into(), home: "~/.claude2".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None });
        let mut origins = crate::origins::Store::default();
        origins.chains.push(crate::origins::MoveChain {
            legs: vec![
                crate::origins::MoveLeg { id: 1, key: old_key.into(), at: 1, seen_through: None, escalates: None, from_skips: None, phase: crate::origins::MovePhase::Committed, legacy_provisional: false, unpersisted: false },
                crate::origins::MoveLeg { id: 2, key: new_key.into(), at: 2, seen_through: None, escalates: None, from_skips: None, phase: crate::origins::MovePhase::Committed, legacy_provisional: false, unpersisted: false },
            ],
        });
        let (target, _) = crate::send::resolve_moved_target(&origins, &board, old_key, &sender).unwrap();
        assert_eq!(target, new_key);
        let err = crate::send::send(&board, &cfg, &target, "Canary first", sender, false).unwrap_err();
        let waits = err.downcast_ref::<crate::send::WaitsOnItsUser>().expect("moved waiting copy must return WaitsOnItsUser");
        assert_eq!(waits.to, new_key);

        close(new_key);
    }

    #[test]
    fn pr_ask_applies_configured_default_effort_and_respects_explicit_pick() {
        let mut cfg = Config::default();
        cfg.accounts.push(crate::config::AccountCfg { name: "claude".into(), harness: "claude".into(), home: "~/.claude".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None });
        cfg.accounts.push(crate::config::AccountCfg { name: "claude-work".into(), harness: "claude".into(), home: "~/.claude-work".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: Some("low".into()) });
        cfg.harnesses.insert("claude".into(), crate::config::HarnessCfg { effort: Some("high".into()) });

        assert_eq!(resolved_pr_on(&cfg, "claude", RunsOn::default()).effort, Some("high"));
        assert_eq!(resolved_pr_on(&cfg, "claude-work", RunsOn::default()).effort, Some("low"));
        assert_eq!(resolved_pr_on(&cfg, "claude-work", RunsOn { model: Some("opus"), effort: Some("max") }).effort, Some("max"));
        cfg.harnesses.clear();
        assert_eq!(resolved_pr_on(&cfg, "claude", RunsOn::default()).effort, None);
    }

    #[test]
    fn follow_mid_turn_delivers_both_gated_answers_under_the_new_key() {
        let dir = crate::store::test_dir("side-follow-mid-turn");
        let gate1 = dir.join("gate-1");
        let gate2 = dir.join("gate-2");
        let script = format!(
            "n=0; while IFS= read -r l; do case \"$l\" in *'\"done\"'*) n=$((n+1)); g=\"{}/gate-$n\"; while [ ! -f \"$g\" ]; do sleep 0.01; done;; esac; printf '%s\\n' \"$l\"; done",
            dir.display()
        );
        let old_key = "claude:one:move-mid-old";
        let new_key = "claude:two:move-mid-copy";
        let recipe = || Ok((Recipe { program: crate::procs::posix_tool("sh").into(), args: vec!["-c".into(), script.clone()], env: Vec::new(), unset: Vec::new(), dialect: Box::new(Echo) }, PathBuf::from("/"), "Mid-turn move".into()));

        // Start turn 1 gated on `gate-1` and queue turn 2 gated on `gate-2`.
        ask_with_pending(old_key, "first turn", None, None, None, recipe).unwrap();
        ask_with_pending(old_key, "second turn", None, None, None, || bail!("reuses live copy")).unwrap();

        // Move the session while turn 1 is still in flight; `heard` callbacks must resolve the
        // moved open copy by its stable process id so both turns complete under `new_key`.
        follow(old_key, new_key).unwrap();
        assert!(get(old_key).is_none());
        assert!(get(new_key).is_some_and(|s| s.running));

        std::fs::write(&gate1, "go").unwrap();
        let after_first = wait_for(new_key, |s| s.turns.first().is_some_and(|t| t.done));
        assert_eq!(after_first.turns[0].answer, "You asked: first turn");
        assert!(after_first.running, "queued second turn must start under the new key");

        std::fs::write(&gate2, "go").unwrap();
        let done = wait_for(new_key, |s| !s.running);
        assert_eq!(done.turns.iter().map(|t| t.answer.as_str()).collect::<Vec<_>>(), ["You asked: first turn", "You asked: second turn"]);

        close(new_key);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn gated_heard_and_stopped_writes_after_follow_persist_under_moved_key() {
        let dir = crate::store::test_dir("side-follow-persist-race");
        let path = dir.join("sides.json");
        let old_key = "claude:one:persist-race-old";
        let mid_key = "claude:two:persist-race-mid";
        let new_key = "claude:three:persist-race-new";
        // Silent child process so we drive `heard_with_keep` and `stopped_with_keep` deterministically.
        let silent = || {
            Ok((
                Recipe {
                    program: crate::procs::posix_tool("sh").into(),
                    args: vec!["-c".into(), "sleep 30".into()],
                    env: Vec::new(),
                    unset: Vec::new(),
                    dialect: Box::new(Echo),
                },
                PathBuf::from("/"),
                "Persist race".into(),
            ))
        };

        // Case 1: `heard` finishes a turn and clones `Kept` with `old_key`, unlocks `state()`,
        // then `follow_with_path` moves `old_key -> mid_key -> new_key` on disk BEFORE `keep_at`
        // runs. `keep_at` must resolve the moved key under the persistence lock and write under
        // `new_key`, never under `old_key`.
        let side = ask_with_pending(old_key, "what happened?", None, None, None, silent).unwrap();
        let proc_id = state().open.get(old_key).unwrap().proc.as_ref().unwrap().id;
        heard_with_keep(proc_id, &json!({ "say": "All set." }), |_| {});
        heard_with_keep(proc_id, &json!({ "done": true }), |kept| {
            let k = kept.expect("finished turn produces Kept");
            assert_eq!(k.key, old_key, "callback cloned Kept before follow ran");
            // Simulate `follow` + `follow_in` finishing in the gap between unlocking `state()` and writing `sides.json`.
            follow_with_path(old_key, mid_key, Some(&path)).unwrap();
            follow_with_path(mid_key, new_key, Some(&path)).unwrap();
            keep_at(&path, k).unwrap();
        });
        assert!(past_in(&path, old_key).is_empty(), "moved conversation must not be written under archived source");
        assert!(past_in(&path, mid_key).is_empty(), "chained move must resolve to latest target");
        let persisted = past_in(&path, new_key);
        assert_eq!(persisted.len(), 1);
        assert_eq!(persisted[0].id, side.id);
        assert_eq!(persisted[0].turns[0].answer, "All set.");

        // Case 2: `stopped` clones `Kept` with the old key right before another move completes on disk.
        let final_key = "claude:four:persist-race-final";
        stopped_with_keep(proc_id, "eof", |kept| {
            let k = kept.expect("stopped produces Kept");
            assert_eq!(k.key, new_key);
            follow_with_path(new_key, final_key, Some(&path)).unwrap();
            keep_at(&path, k).unwrap();
        });
        assert!(past_in(&path, new_key).is_empty(), "exit callback must not write back under pre-move key");
        let after_stop = past_in(&path, final_key);
        assert_eq!(after_stop.len(), 1);
        assert_eq!(after_stop[0].id, side.id);

        close(final_key);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn forget_verifies_conversation_id_ownership_across_session_moves() {
        let dir = crate::store::test_dir("side-forget-ownership");
        let path = dir.join("sides.json");
        let old_key = "claude:one:forget-own-a";
        let new_key = "claude:two:forget-own-b";
        let silent = || {
            Ok((
                Recipe {
                    program: crate::procs::posix_tool("sh").into(),
                    args: vec!["-c".into(), "sleep 30".into()],
                    env: Vec::new(),
                    unset: Vec::new(),
                    dialect: Box::new(Echo),
                },
                PathBuf::from("/"),
                "Forget own".into(),
            ))
        };

        // 1. Start a side conversation `id_a` on `old_key`, close it while still answering (moves
        // to `closing`), then move `old_key -> new_key`. `forget(old_key, id_a)` must verify `id_a`
        // moved from `old_key` -> `new_key`, stop its running closing copy on `new_key`, and delete
        // its persisted record on `new_key`.
        let side_a = ask_with_pending(old_key, "from A", None, None, None, silent).unwrap();
        close(old_key);
        assert!(state().closing.iter().any(|o| o.side.id == side_a.id && o.side.key == old_key));
        keep_at(&path, Kept { id: side_a.id.clone(), key: old_key.into(), title: "A".into(), started_at: 1, last_at: 2, turns: vec![Turn { id: None, question: "from A".into(), answer: "ok".into(), done: true, error: None, tool: None, tools: vec![], at: 1 }], answering: false, answered_at: None }).unwrap();
        follow_with_path(old_key, new_key, Some(&path)).unwrap();
        assert!(state().closing.iter().any(|o| o.side.id == side_a.id && o.side.key == new_key));

        forget_with_path(&path, old_key, &side_a.id).unwrap();
        assert!(!state().closing.iter().any(|o| o.side.id == side_a.id), "closing copy on B must be stopped");
        assert!(past_in(&path, new_key).iter().all(|k| k.id != side_a.id), "moved record on B must be deleted");

        // 2. Create a brand-new conversation `id_b` on `new_key` AFTER `old_key -> new_key`:
        // `forget(old_key, id_b)` must NOT stop or delete `id_b` AND must NOT install a tombstone
        // in `forgotten`, so when `new_key` later moves back to `old_key`, subsequent turns of
        // `id_b` still save under `old_key`.
        let id_b = "conv-created-on-b";
        keep_at(&path, Kept { id: id_b.into(), key: new_key.into(), title: "B".into(), started_at: 10, last_at: 20, turns: vec![Turn { id: None, question: "on B".into(), answer: "yes".into(), done: true, error: None, tool: None, tools: vec![], at: 10 }], answering: false, answered_at: None }).unwrap();
        forget_with_path(&path, old_key, id_b).unwrap();
        assert!(past_in(&path, new_key).iter().any(|k| k.id == id_b), "conversation created on B after move must stay untouched");

        follow_with_path(new_key, old_key, Some(&path)).unwrap();
        keep_at(
            &path,
            Kept {
                id: id_b.into(),
                key: old_key.into(),
                title: "B".into(),
                started_at: 10,
                last_at: 30,
                turns: vec![
                    Turn { id: None, question: "on B".into(), answer: "yes".into(), done: true, error: None, tool: None, tools: vec![], at: 10 },
                    Turn { id: None, question: "back on A".into(), answer: "still saved".into(), done: true, error: None, tool: None, tools: vec![], at: 25 },
                ],
                answering: false,
                answered_at: None,
            },
        )
        .unwrap();
        let moved_back = past_in(&path, old_key);
        let saved_b = moved_back.iter().find(|k| k.id == id_b).expect("subsequent turn after move-back must not be swallowed by a wrong-owner tombstone");
        assert_eq!(saved_b.turns.len(), 2);
        assert_eq!(saved_b.turns[1].answer, "still saved");

        // 3. A concurrent `follow_with_path` racing between `forget`'s ownership check and its
        // closing/disk cleanup cannot slip in between: `persist()` serializes the whole forget so
        // the closing copy is stopped and deleted cleanly on both keys.
        let race_old = "claude:one:forget-race-a";
        let race_new = "claude:two:forget-race-b";
        let race_side = ask_with_pending(race_old, "racing", None, None, None, silent).unwrap();
        close(race_old);
        keep_at(
            &path,
            Kept {
                id: race_side.id.clone(),
                key: race_old.into(),
                title: "Race".into(),
                started_at: 40,
                last_at: 45,
                turns: vec![Turn { id: None, question: "racing".into(), answer: "in flight".into(), done: true, error: None, tool: None, tools: vec![], at: 40 }],
                answering: false,
                answered_at: None,
            },
        )
        .unwrap();
        let (follow_handle_tx, follow_handle_rx) = std::sync::mpsc::channel();
        let follow_path = path.clone();
        forget_with_path_hook(&path, race_old, &race_side.id, || {
            // Directly prove `persist()` is held across ownership verification and cleanup (no
            // wall-clock sleep or timeout), so `follow_with_path` cannot slip in between.
            assert!(
                PERSIST.get().expect("persist initialized").try_lock().is_err(),
                "persist() must remain locked between ownership check and cleanup"
            );
            let h = std::thread::spawn(move || {
                follow_with_path(race_old, race_new, Some(&follow_path)).unwrap();
            });
            follow_handle_tx.send(h).unwrap();
        })
        .unwrap();
        follow_handle_rx.recv().unwrap().join().unwrap();
        assert!(!state().closing.iter().any(|o| o.side.id == race_side.id), "closing copy must be stopped despite concurrent follow");
        assert!(past_in(&path, race_old).iter().all(|k| k.id != race_side.id), "record on old key must be deleted");
        assert!(past_in(&path, race_new).iter().all(|k| k.id != race_side.id), "record must not survive on moved key");

        // Finding 3 (PR #507): `follow_with_path` propagates disk parse/write failure so handover
        // stays pending, and repairing `sides.json` lets replay finish the transfer!
        let retry_path = dir.join("sides-retry.json");
        std::fs::write(&retry_path, "{corrupt json").unwrap();
        assert!(follow_with_path("claude:one:fail-a", "codex:two:fail-b", Some(&retry_path)).is_err(), "corrupt sides.json must propagate Err");
        let kept_fail = Kept {
            id: "side-retry-1".into(),
            key: "claude:one:fail-a".into(),
            title: "Retry".into(),
            started_at: 10,
            last_at: 20,
            turns: vec![],
            answering: false,
            answered_at: None,
        };
        std::fs::write(&retry_path, serde_json::to_string(&vec![kept_fail]).unwrap()).unwrap();
        follow_with_path("claude:one:fail-a", "codex:two:fail-b", Some(&retry_path)).unwrap();
        assert!(past_in(&retry_path, "codex:two:fail-b").iter().any(|k| k.id == "side-retry-1"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A dialect controlled from tests: `ask` leaves the turn open until we send an interrupt or
    /// steer line back through `cat`.
    struct Controllable {
        native_steer: bool,
    }

    impl Dialect for Controllable {
        fn open(&mut self) -> Vec<Value> {
            Vec::new()
        }
        fn ask(&mut self, text: &str) -> Vec<Value> {
            vec![json!({ "started": text })]
        }
        fn interrupt(&mut self) -> (Vec<Event>, Vec<Value>) {
            (Vec::new(), vec![json!({ "interrupted": true })])
        }
        fn steer(&mut self, text: &str) -> Steer {
            if self.native_steer {
                Steer::Pending(vec![json!({ "steered": text })])
            } else {
                let (ev, lines) = self.interrupt();
                Steer::InterruptFirst(ev, lines)
            }
        }
        fn hear(&mut self, line: &Value) -> (Vec<Event>, Vec<Value>) {
            if let Some(s) = line.get("started").and_then(Value::as_str) {
                return (vec![Event::Said(format!("working:{s}"))], Vec::new());
            }
            if line.get("interrupted").is_some() {
                return (vec![Event::Done(Some("interrupted".into()))], Vec::new());
            }
            if let Some(s) = line.get("steered").and_then(Value::as_str) {
                return (vec![Event::Steered, Event::Said(format!("steered:{s}")), Event::Done(None)], Vec::new());
            }
            (Vec::new(), Vec::new())
        }
    }

    fn controllable(native_steer: bool) -> Result<(Recipe, PathBuf, String)> {
        Ok((
            Recipe { program: crate::procs::posix_tool("cat").into(), args: Vec::new(), env: Vec::new(), unset: Vec::new(), dialect: Box::new(Controllable { native_steer }) },
            PathBuf::from("/"),
            "A session".into(),
        ))
    }

    #[test]
    fn stop_drains_queued_turns_marks_stopped_and_keeps_copy_alive() {
        let key = "test:side:stop-drain";
        ask_with_opts(key, "first", None, None, None, false, || controllable(false)).unwrap();
        wait_for(key, |s| s.turns[0].answer == "working:first");
        ask_with_opts(key, "second", None, None, None, false, || controllable(false)).unwrap();
        let s = ask_with_opts(key, "third", None, None, None, false, || controllable(false)).unwrap();
        assert_eq!(s.turns.len(), 3);

        // Unqueue middle item ("second") first.
        let q2_id = s.turns[1].id.clone().unwrap();
        assert_eq!(unqueue(key, &q2_id).unwrap(), "second");
        assert_eq!(get(key).unwrap().turns.iter().map(|t| t.question.as_str()).collect::<Vec<_>>(), ["first", "third"]);
        // Active turn cannot be unqueued.
        let t0_id = s.turns[0].id.clone().unwrap();
        assert!(unqueue(key, &t0_id).is_err());

        // Stop interrupts "first" and returns remaining queued ("third").
        let returned = stop(key, None).unwrap();
        assert_eq!(returned, vec!["third".to_string()]);
        let done = wait_for(key, |s| !s.running);
        assert_eq!(done.turns.len(), 1);
        assert_eq!(done.turns[0].answer, "working:first");
        assert_eq!(done.turns[0].error.as_deref(), Some("Stopped."));
        assert!(!done.ended, "graceful stop keeps copy alive");
        assert_eq!(answered_at(key), None, "manual stop does not mark unread answer");

        // Follow-up still runs on the live copy.
        ask_with_opts(key, "after stop", None, None, None, false, || controllable(false)).unwrap();
        wait_for(key, |s| s.turns.len() == 2 && s.turns[1].answer == "working:after stop");
        close_now(key);
    }

    #[test]
    fn send_now_and_steer_queued_work_for_both_interrupt_first_and_native_steer() {
        // 1. Interrupt-first dialect (Claude Code pattern).
        let k1 = "test:side:steer-interrupt";
        ask_with_opts(k1, "first", None, None, None, false, || controllable(false)).unwrap();
        wait_for(k1, |s| s.turns[0].answer == "working:first");
        ask_with_opts(k1, "queued-1", None, None, None, false, || controllable(false)).unwrap();
        let s = ask_with_opts(k1, "queued-2", None, None, None, false, || controllable(false)).unwrap();
        let q2_id = s.turns[2].id.clone().unwrap();
        steer_queued(k1, &q2_id).unwrap();
        // Turn 0 ends cleanly without an error, queued-2 jumps ahead of queued-1 and starts immediately!
        let mid = wait_for(k1, |s| s.turns[0].done && s.turns[1].answer == "working:queued-2");
        assert_eq!(mid.turns.iter().map(|t| t.question.as_str()).collect::<Vec<_>>(), ["first", "queued-2", "queued-1"]);
        assert_eq!(mid.turns[0].error, None, "redirected turn finishes cleanly without error");
        close_now(k1);

        // 2. Native steer dialect (Codex / Antigravity ACP pattern) via ask_now.
        let k2 = "test:side:steer-native";
        ask_with_opts(k2, "first", None, None, None, false, || controllable(true)).unwrap();
        wait_for(k2, |s| s.turns[0].answer == "working:first");
        ask_with_opts(k2, "later", None, None, None, false, || controllable(true)).unwrap();
        ask_with_opts(k2, "now!", None, None, None, true, || controllable(true)).unwrap();
        let after = wait_for(k2, |s| s.turns[0].done && s.turns[1].done && s.turns[2].answer == "working:later");
        assert_eq!(after.turns.iter().map(|t| t.question.as_str()).collect::<Vec<_>>(), ["first", "now!", "later"]);
        assert_eq!(after.turns[0].error, None);
        assert_eq!(after.turns[1].answer, "steered:now!");
        close_now(k2);
    }

    #[test]
    fn side_rev_is_monotonic_across_restarts_and_reopening_saved_id() {
        // 1. Within a server process and across a restart (fresh `State::default()`).
        let t0 = 1_797_000_000_000_000_u64;
        let mut before_restart = State::default();
        let r1 = before_restart.next_rev_at(t0);
        let r2 = before_restart.next_rev_at(t0);
        assert_eq!(r1, t0);
        assert_eq!(r2, t0 + 1, "bursts within the same microsecond stay strictly increasing");

        let mut after_restart = State::default();
        let r3 = after_restart.next_rev_at(t0 + 200_000);
        assert!(r3 > r2, "new server process advances rev past pre-restart rev");

        // Even if the wall clock stepped backward across a restart, reopening a `Kept` record
        // floors `rev` past its saved `last_at` millisecond.
        let mut clock_back = State::default();
        let saved_ms = (t0 / 1_000) as i64;
        clock_back.floor_rev_from_kept(saved_ms);
        let r4 = clock_back.next_rev_at(t0 - 5_000_000);
        assert!(r4 > r2, "reopen floor keeps rev strictly above any pre-restart rev from saved_ms");

        // Even if the wall clock stepped backward BEFORE `kept_of` saved the closing answer (so
        // `now_ms()` is behind the pre-rollback `rev`), `kept_of` persists a `last_at` covering
        // `o.side.rev` and reopening after restart floors past the revision actually emitted.
        let pre_rollback_rev = (now_ms() as u64 + 60_000) * 1_000 + 850;
        let rolled_back_open = Open::new(
            Side {
                id: "rollback-save".into(),
                key: "test:side:rollback".into(),
                turns: vec![Turn { id: Some("t1".into()), question: "q".into(), answer: "a".into(), done: true, ..Default::default() }],
                closed: true,
                rev: pre_rollback_rev,
                ..Default::default()
            },
            "A session".into(),
            1,
            None,
        );
        let saved_after_rollback = kept_of(&rolled_back_open).unwrap();
        assert!(saved_after_rollback.last_at >= (pre_rollback_rev / 1_000) as i64);
        let mut after_rollback_restart = State::default();
        after_rollback_restart.floor_rev_from_kept(saved_after_rollback.last_at);
        let reopened_rev = after_rollback_restart.next_rev_at(now_us());
        assert!(reopened_rev > pre_rollback_rev, "reopened rev {reopened_rev} must beat pre-rollback emitted rev {pre_rollback_rev}");

        // 2. End-to-end reopen of a saved `Kept` ID from `sides.json` with `last_at` ahead of wall clock.
        let key = "test:side:reopen-restart-rev";
        let kept_in = store::test_dir("side-reopen-restart").join("sides.json");
        let saved_ms = now_ms() + 5;
        let pre_restart_max_rev = (saved_ms as u64) * 1_000 + 999;
        keep_at(
            &kept_in,
            Kept {
                id: "saved-restart-1".into(),
                key: key.into(),
                title: "A session".into(),
                started_at: saved_ms - 1_000,
                last_at: saved_ms,
                turns: vec![Turn { id: Some("t1".into()), question: "before restart".into(), answer: "Saved.".into(), done: true, error: None, tool: None, tools: vec![], at: saved_ms - 1_000 }],
                answering: false,
                answered_at: None,
            },
        )
        .unwrap();

        let reopened = ask_with_opts(key, "after restart", Some(Reading { id: "saved-restart-1", kept_in: &kept_in }), None, None, false, || controllable(false)).unwrap();
        assert_eq!(reopened.id, "saved-restart-1");
        assert!(reopened.rev > pre_restart_max_rev, "reopened rev {} must exceed pre-restart rev {}", reopened.rev, pre_restart_max_rev);

        let progressed = wait_for(key, |s| s.turns.len() == 2 && s.turns[1].answer.contains("after restart"));
        assert!(progressed.rev > reopened.rev, "subsequent update rev {} must exceed reopened rev {}", progressed.rev, reopened.rev);
        close_now(key);
    }
}
