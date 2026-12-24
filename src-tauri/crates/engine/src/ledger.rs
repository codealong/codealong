//! The token ledger: what every model call on this Mac used, kept for as long as you keep
//! Codealong, and what that cost. Harnesses delete their records (Claude Code its transcripts
//! after about 30 days), so the history over months is this file's, `ledger.sqlite` next to the
//! config. It's SQLite rather than one of store.rs's JSON files: it holds a row per call, hundreds
//! of thousands of them, read by day, account, model, folder and session.
//!
//! Each harness says where its calls are recorded (`Adapter::token_files`, `token_use`,
//! `token_uses_since`). Records only grow at the end, so each file is read whole once and after
//! that from where the last read stopped, as search.rs reads them. A background thread reads
//! them after launch (`spawn`), oldest file first, and every minute after. While a window shows
//! the heartbeat (pulse.rs `wanted`), the files the file watcher hears written are read as it
//! hears them too (`nudge_files`), so its beats come seconds after their calls, not a minute.
//!
//! One call is often written more than once: Claude Code writes a reply's usage again on each
//! line of it as it streams, the first copies short of the final count, and copies a
//! conversation's lines into a fork, a session moved to another account and a side question.
//! So a call is one row by the harness's own name for it, kept with the largest count of each
//! kind of token any copy has, and with the session that wrote it first: reading the oldest
//! files first gives a copied call to the session it came from.
//!
//! What's kept is tokens, not dollars: a report prices them (prices.rs) as it's asked, so a
//! change in prices reprices the whole history. What was really paid is a report's too: an
//! account's plan (`monthly` in config.toml) a day's share at a time, Claude's extra usage as
//! its usage endpoint reports it (`note_extra`), what a harness recorded a call cost (OpenCode,
//! from your provider), and an account that pays by the token (`per_token`) at API prices.
//!
//! Codealong's own requests to decision models (decisions.rs) are kept here too, a row each in
//! a table of their own (`jev`, from when Jev was the only one; `note_jev`), by the feature that
//! asked and the provider and model that answered: they belong to no session or account, and
//! Settings › Decisions reports them (`jev_report`), not the Analytics window.
//!
//! With `[experimental] analytics` on, the same file keeps what came in to each session and who
//! from (turns.rs, which gives each call its turn), where each session came from (began.rs) and
//! how the sessions you marked done stood (dismissed.rs). Their tables are made here, with the
//! rest, and stay empty while it's off; a report groups its calls by them only while it's on
//! (`Report::origins`, `Report::hands`). Off, nothing is read or kept for it: no turn, prompt,
//! beginning or dismissal. One thing is the ledger's own either way: as it reads a call it notes
//! whether a subagent made it (`calls.sub`), which is what the call's record says of it, as its
//! speed is.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::config::AccountCfg;
use crate::prices::{self, Price, Tier, Used};
use crate::util::{now_ms, DAY_MS};

/// What one model call used, as a harness's records say.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TokenUse {
    /// The harness's own name for the call, the same in every record that copies it: Claude's
    /// message and request IDs, a Codex token count's time and running total, OpenCode's
    /// message ID.
    pub id: String,
    pub at: i64,
    /// The key of the session it was for (`Session::key_for`).
    pub session: String,
    /// Where the session was working.
    pub folder: String,
    pub model: String,
    /// Input tokens read neither from the cache nor into it.
    pub input: u64,
    pub cache_read: u64,
    /// Written to the cache for five minutes.
    pub cache_write: u64,
    /// Written to the cache for an hour.
    pub cache_write_1h: u64,
    /// Output, thinking included.
    pub output: u64,
    /// The thinking part of `output`, where the harness says.
    pub reasoning: u64,
    /// The speed tier it ran on: standard, fast (Claude's fast mode, OpenAI's priority tier), or
    /// OpenAI's Ultrafast tier.
    pub tier: Tier,
    pub searches: u64,
    /// What the harness recorded it cost, in dollars (OpenCode does, from your provider's prices).
    pub cost: Option<f64>,
    /// A subagent made it, for its session: its record says so (Claude Code's `isSidechain`), or
    /// names a parent (`TokenState::parent`).
    pub sub: bool,
}

impl TokenUse {
    /// The whole prompt: what decides whether a long-context price applies.
    pub fn prompt(&self) -> u64 {
        self.input + self.cache_read + self.cache_write + self.cache_write_1h
    }
}

/// One record file of model calls (`Adapter::token_files`). `folder` and `parent` seed
/// `TokenState` for harnesses whose lines don't carry them (Antigravity keeps both in
/// `conversation_summaries.db`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TokenFile {
    pub path: PathBuf,
    pub session: String,
    pub folder: String,
    pub parent: String,
    /// Which reading of its lines its harness's `token_use` is, a number raised when a change to
    /// it counts calls already read for another session: a file read by another reading is read
    /// again from its start, once (`read_file_with`).
    pub reading: u32,
}

impl TokenFile {
    pub fn new(path: PathBuf, session: String) -> Self {
        Self { path, session, ..Default::default() }
    }
}

/// What earlier lines of a record said, carried from line to line and from one read to the
/// next: the folder and model lines name once for many calls, Codex's running total.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "TokenStateWire", into = "TokenStateWire")]
pub struct TokenState {
    /// The file's session, from the listing each read.
    pub session: String,
    pub folder: String,
    pub model: String,
    pub tier: Tier,
    pub total: u64,
    /// The session whose work this record's calls are, when that's another's than the file's
    /// own: a subagent's, by its parent's ID.
    pub parent: String,
    /// The reading the file was read by (`TokenFile::reading`).
    pub reading: u32,
}

/// On-disk cursor shape for `TokenState` in `file_cursors.state`.
///
/// Keeps `"fast"` as a boolean (`false` for standard, `true` for fast or ultrafast) and writes
/// `"tier": "ultrafast"` only when ultrafast: older cursors saved with `"fast": true` read as
/// `Tier::Fast`, and an older build reading a cursor saved on Ultrafast still parses every field
/// and sees `fast: true` instead of discarding the cursor state.
#[derive(Serialize, Deserialize)]
struct TokenStateWire {
    #[serde(default)]
    folder: String,
    #[serde(default)]
    model: String,
    #[serde(default)]
    fast: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tier: Option<String>,
    #[serde(default)]
    total: u64,
    #[serde(default)]
    parent: String,
    #[serde(default)]
    reading: u32,
}

impl From<TokenStateWire> for TokenState {
    fn from(w: TokenStateWire) -> Self {
        let tier = w.tier.as_deref().and_then(Tier::from_name).unwrap_or(if w.fast { Tier::Fast } else { Tier::Standard });
        Self { session: String::new(), folder: w.folder, model: w.model, tier, total: w.total, parent: w.parent, reading: w.reading }
    }
}

impl From<TokenState> for TokenStateWire {
    fn from(s: TokenState) -> Self {
        Self {
            folder: s.folder,
            model: s.model,
            fast: s.tier != Tier::Standard,
            tier: (s.tier == Tier::Ultrafast).then(|| "ultrafast".to_string()),
            total: s.total,
            parent: s.parent,
            reading: s.reading,
        }
    }
}

impl TokenState {
    /// The key of the session the calls go to: the file's, or its parent's when it has one, in
    /// the same harness and account.
    pub fn owner(&self) -> String {
        match (self.parent.is_empty(), self.session.rsplit_once(':')) {
            (false, Some((prefix, _))) => format!("{prefix}:{}", self.parent),
            _ => self.session.clone(),
        }
    }
}

/// The ledger's file. A test's is a scratch file of its own process: tests run in your home and
/// go by your config.toml, so one that archived a made-up session with analytics on noted it in
/// your ledger, and reports listed it among the sessions you left (2026-11-28).
pub fn path() -> PathBuf {
    if crate::os::in_tests() {
        return std::env::temp_dir().join(format!("codealong-ledger-{}.sqlite", std::process::id()));
    }
    crate::config::support_dir().join("ledger.sqlite")
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS sessions (
  id INTEGER PRIMARY KEY,
  key TEXT NOT NULL UNIQUE,
  account TEXT NOT NULL,
  folder TEXT NOT NULL DEFAULT '',
  began TEXT,
  began_by TEXT,
  title TEXT,
  started INTEGER
);
CREATE TABLE IF NOT EXISTS calls (
  id INTEGER PRIMARY KEY,
  at INTEGER NOT NULL,
  session INTEGER NOT NULL,
  model TEXT NOT NULL,
  input INTEGER NOT NULL DEFAULT 0,
  cache_read INTEGER NOT NULL DEFAULT 0,
  cache_write INTEGER NOT NULL DEFAULT 0,
  cache_write_1h INTEGER NOT NULL DEFAULT 0,
  output INTEGER NOT NULL DEFAULT 0,
  reasoning INTEGER NOT NULL DEFAULT 0,
  fast INTEGER NOT NULL DEFAULT 0,
  searches INTEGER NOT NULL DEFAULT 0,
  prompt INTEGER NOT NULL DEFAULT 0,
  cost REAL,
  turn INTEGER,
  sub INTEGER
);
CREATE INDEX IF NOT EXISTS calls_at ON calls(at);
CREATE INDEX IF NOT EXISTS calls_session ON calls(session);
CREATE TABLE IF NOT EXISTS file_cursors (
  reader TEXT NOT NULL,
  path TEXT NOT NULL,
  offset INTEGER NOT NULL,
  size INTEGER NOT NULL,
  mtime INTEGER NOT NULL,
  state TEXT NOT NULL DEFAULT '{}',
  PRIMARY KEY (reader, path)
);
CREATE TABLE IF NOT EXISTS parents (
  key TEXT PRIMARY KEY,
  parent TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS extra (
  account TEXT NOT NULL,
  at INTEGER NOT NULL,
  used REAL NOT NULL,
  monthly_limit REAL,
  currency TEXT NOT NULL,
  PRIMARY KEY (account, at)
);
CREATE TABLE IF NOT EXISTS jev (
  at INTEGER NOT NULL,
  feature TEXT NOT NULL,
  model TEXT NOT NULL,
  input INTEGER NOT NULL DEFAULT 0,
  output INTEGER NOT NULL DEFAULT 0,
  provider TEXT,
  cached INTEGER NOT NULL DEFAULT 0,
  cache_write INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS jev_at ON jev(at);
CREATE TABLE IF NOT EXISTS turns (
  id INTEGER PRIMARY KEY,
  session INTEGER NOT NULL,
  at INTEGER NOT NULL,
  source TEXT NOT NULL,
  kind TEXT NOT NULL,
  sender TEXT,
  mid INTEGER NOT NULL DEFAULT 0,
  after_stop INTEGER NOT NULL DEFAULT 0,
  picked TEXT,
  chars INTEGER NOT NULL DEFAULT 0,
  opening TEXT,
  text TEXT,
  before TEXT,
  stance TEXT,
  stance_p REAL,
  read_by TEXT,
  counts_as TEXT,
  seq INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS turns_session ON turns(session, at);
CREATE INDEX IF NOT EXISTS turns_at ON turns(at);
CREATE TABLE IF NOT EXISTS dismissals (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  at INTEGER NOT NULL,
  session TEXT NOT NULL,
  title TEXT NOT NULL DEFAULT '',
  account TEXT NOT NULL DEFAULT '',
  folder TEXT NOT NULL DEFAULT '',
  what TEXT NOT NULL,
  by TEXT NOT NULL,
  by_key TEXT,
  standing TEXT NOT NULL,
  why TEXT NOT NULL DEFAULT '',
  unread INTEGER NOT NULL DEFAULT 0,
  undone INTEGER
);
CREATE INDEX IF NOT EXISTS dismissals_at ON dismissals(at);
CREATE INDEX IF NOT EXISTS dismissals_session ON dismissals(session);
CREATE TABLE IF NOT EXISTS answers (
  at INTEGER NOT NULL,
  session TEXT NOT NULL,
  answer TEXT NOT NULL,
  what TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS answers_at ON answers(at);
CREATE TABLE IF NOT EXISTS meta (
  key TEXT PRIMARY KEY,
  value TEXT NOT NULL
);
";

/// Columns a ledger from before them has its tables without: what `began.rs` notes of each
/// session, what `turns.rs` says of each call, and which provider answered a request to a
/// decision model (NULL from before: TypeSafe, the only one then). SQLite adds a column to a table
/// in place, every row reading NULL for it, or the default given.
const ADDED: [(&str, &str, &str); 10] = [
    ("turns", "seq", "INTEGER NOT NULL DEFAULT 0"),
    ("sessions", "began", "TEXT"),
    ("sessions", "began_by", "TEXT"),
    ("sessions", "title", "TEXT"),
    ("sessions", "started", "INTEGER"),
    ("calls", "turn", "INTEGER"),
    ("calls", "sub", "INTEGER"),
    ("jev", "provider", "TEXT"),
    ("jev", "cached", "INTEGER NOT NULL DEFAULT 0"),
    ("jev", "cache_write", "INTEGER NOT NULL DEFAULT 0"),
];

fn add_columns(db: &Connection) -> Result<()> {
    for (table, column, kind) in ADDED {
        let has: bool = db.query_row("SELECT count(*) FROM pragma_table_info(?1) WHERE name = ?2", [table, column], |r| r.get::<_, i64>(0)).map(|n| n > 0)?;
        if !has {
            db.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} {kind}"))?;
        }
    }
    Ok(())
}

/// A ledger that's gone with its connection, for tests.
#[cfg(test)]
pub fn in_memory() -> Connection {
    let db = Connection::open_in_memory().expect("an in-memory database opens");
    db.execute_batch(SCHEMA).expect("the schema is valid");
    db
}

/// A note the ledger keeps of itself (`meta`): what's been read through, what a pass has done.
pub fn meta(db: &Connection, key: &str) -> Result<Option<String>> {
    Ok(db.query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0)).optional()?)
}

pub fn set_meta(db: &Connection, key: &str, value: &str) -> Result<()> {
    db.execute("INSERT INTO meta (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value", params![key, value])?;
    Ok(())
}

/// A session's row, made if it has none yet: its id. A folder given goes over one it had.
pub fn session_row(db: &Connection, key: &str, account: &str, folder: &str) -> Result<i64> {
    db.prepare_cached("INSERT INTO sessions (key, account, folder) VALUES (?1, ?2, ?3) ON CONFLICT(key) DO UPDATE SET folder = CASE WHEN excluded.folder != '' THEN excluded.folder ELSE folder END")?
        .execute(params![key, account, folder])?;
    Ok(db.prepare_cached("SELECT id FROM sessions WHERE key = ?1")?.query_row([key], |r| r.get(0))?)
}

/// Moves any rows from the legacy twin offset tables (`files` for tokens, `turn_files` for turns)
/// into the unified `file_cursors` table and drops the legacy tables. Serializes concurrent
/// openers in a single `BEGIN IMMEDIATE` transaction so a second connection never races into
/// `no such table` after the first drops a legacy table. Safe to run on every open.
fn migrate_file_cursors(db: &mut Connection) -> Result<()> {
    migrate_file_cursors_with(db, || {})
}

fn migrate_file_cursors_with(db: &mut Connection, before_tx: impl FnOnce()) -> Result<()> {
    let has_legacy: bool = db
        .query_row("SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name IN ('files', 'turn_files')", [], |r| r.get::<_, i64>(0))
        .map(|n| n > 0)?;
    if !has_legacy {
        return Ok(());
    }
    before_tx();
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    for (legacy, reader) in [("files", CURSOR_TOKENS), ("turn_files", CURSOR_TURNS)] {
        let exists: bool = tx
            .query_row("SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = ?1", [legacy], |r| r.get::<_, i64>(0))
            .map(|n| n > 0)?;
        if exists {
            tx.execute(
                &format!(
                    "INSERT OR IGNORE INTO file_cursors (reader, path, offset, size, mtime, state) \
                     SELECT ?1, path, offset, size, mtime, state FROM {legacy}"
                ),
                [reader],
            )?;
            tx.execute_batch(&format!("DROP TABLE {legacy}"))?;
        }
    }
    tx.commit()?;
    Ok(())
}

pub fn open(path: &Path) -> Result<Connection> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut db = Connection::open(path).with_context(|| format!("Couldn't open {}", path.display()))?;
    db.busy_timeout(Duration::from_secs(10))?;
    // A transaction takes the write lock as it begins, waiting out another process's write as the
    // timeout lets it. Every one here writes, and some look something up first (a call's session,
    // up its parents): taken at the first write instead, the lock is refused at once when another
    // wrote since that look, and the timeout doesn't apply.
    db.set_transaction_behavior(rusqlite::TransactionBehavior::Immediate);
    db.pragma_update(None, "journal_mode", "WAL")?;
    db.execute_batch(SCHEMA)?;
    add_columns(&db)?;
    migrate_file_cursors(&mut db)?;
    Ok(db)
}

/// The app's ledger, opened on first use.
fn shared() -> &'static Mutex<Option<Connection>> {
    static DB: OnceLock<Mutex<Option<Connection>>> = OnceLock::new();
    DB.get_or_init(|| Mutex::new(None))
}

pub(crate) fn with_db<R>(f: impl FnOnce(&Connection) -> Result<R>) -> Result<R> {
    let mut slot = shared().lock().unwrap_or_else(|e| e.into_inner());
    if slot.is_none() {
        *slot = Some(open(&path())?);
    }
    f(slot.as_ref().expect("opened above"))
}

/// When the ledger last caught up with every record this launch, and whether its first read of
/// them all ever is still going: a ledger that wasn't there at launch is being filled.
static CAUGHT_UP: AtomicI64 = AtomicI64::new(0);
static FILLING: AtomicBool = AtomicBool::new(false);

/// When the ledger last read anything: every record, or the files the watcher heard written.
static HEARD: AtomicI64 = AtomicI64::new(0);

/// What the background thread is asked for.
enum Nudge {
    /// Read every record now (`nudge`).
    All,
    /// Read these files, which the file watcher heard written (`nudge_files`).
    Files(Vec<PathBuf>),
}

/// The files the last read of every record found, by path, with the account each is of (its place
/// in that read's list) and what reading it needs. A file the watcher hears written is read alone
/// only if it's here: one that's new waits for the next read of them all, which finds it.
type Known = HashMap<PathBuf, (usize, TokenFile)>;

/// How long the thread waits, once the watcher has heard a file written, for the rest of what's
/// being written before it reads: a reply streams into its record a line at a time.
const GATHER: Duration = Duration::from_millis(750);

fn nudger() -> &'static Mutex<Option<Sender<Nudge>>> {
    static TX: OnceLock<Mutex<Option<Sender<Nudge>>>> = OnceLock::new();
    TX.get_or_init(|| Mutex::new(None))
}

/// Reads every account's records after `delay`, then what's new every minute or when nudged, and
/// in between the files the watcher hears written, when it's asked to (`between_reads`).
/// `board` supplies the latest plan readings for the heartbeat at each pass.
/// `project_of` says the projects a session on the board may be about, by its key
/// (`decisions::session_projects`), for which decision model may read its prompts (stance.rs
/// `pass`).
pub fn spawn(
    delay: Duration,
    board: impl Fn() -> std::sync::Arc<crate::model::Board> + Send + 'static,
    project_of: impl Fn(&str) -> Option<Vec<Option<String>>> + Send + 'static,
) {
    let (tx, rx) = channel::<Nudge>();
    *nudger().lock().unwrap_or_else(|e| e.into_inner()) = Some(tx);
    FILLING.store(!path().exists(), Ordering::Relaxed);
    std::thread::spawn(move || {
        crate::os::system::utility_thread();
        std::thread::sleep(delay);
        // A connection of its own: the windows' reports read through the shared one meanwhile,
        // which WAL lets them do while this one writes.
        let db = match open(&path()) {
            Ok(db) => db,
            Err(e) => {
                *problem_slot().lock().unwrap_or_else(|e| e.into_inner()) = Some(format!("The token ledger couldn't open: {e:#}"));
                return;
            }
        };
        let mut known = Known::new();
        loop {
            let t = Instant::now();
            let config = crate::config::current().ok();
            let accounts = config.as_deref().map(crate::harness::all_accounts).unwrap_or_default();
            let analytics = config.as_ref().is_some_and(|c| c.experimental.analytics);
            // Calls read before a subagent's were told apart are read again, once, for that.
            if analytics {
                if let Err(e) = reread_for_subagents(&db) {
                    eprintln!("The token ledger couldn't start over for subagents' calls: {e:#}");
                }
            }
            if let Some(cfg) = config {
                if let Err(e) = crate::pulse::plans::record(&db, &cfg.accounts, &board().usage, now_ms()) {
                    eprintln!("The token ledger couldn't record recent plan usage: {e:#}");
                }
            }
            let mut caught = catch_up_with(&db, &accounts, 0, Some(&mut known));
            HEARD.store(now_ms(), Ordering::Relaxed);
            if analytics {
                crate::turns::pass(&db, &accounts, &mut caught);
            }
            *problem_slot().lock().unwrap_or_else(|e| e.into_inner()) = caught.problem();
            CAUGHT_UP.store(now_ms(), Ordering::Relaxed);
            FILLING.store(false, Ordering::Relaxed);
            if caught.read > 0 {
                crate::perf::log(&format!("token ledger: read {} MB in {:?}", caught.read / (1024 * 1024), t.elapsed()));
            }
            // Last, and after the numbers are said to be caught up: a read asks a decision model,
            // a few prompts at a time, and takes as long as it answers.
            if analytics {
                crate::stance::pass(&db, &project_of);
            }
            if !between_reads(&db, &rx, &accounts, &known) {
                break;
            }
        }
    });
}

/// Waits a minute for the next read of every record, or until one's asked for, reading on their
/// own meanwhile the files the watcher hears written. False once nothing can ask any more.
fn between_reads(db: &Connection, rx: &Receiver<Nudge>, accounts: &[AccountCfg], known: &Known) -> bool {
    let due = Instant::now() + Duration::from_secs(60);
    // Files written all the time never hold off the next read of them all past its minute.
    while Instant::now() < due {
        let mut paths = match rx.recv_timeout(due.saturating_duration_since(Instant::now())) {
            Ok(Nudge::Files(paths)) => paths,
            Ok(Nudge::All) | Err(RecvTimeoutError::Timeout) => break,
            Err(RecvTimeoutError::Disconnected) => return false,
        };
        std::thread::sleep(GATHER);
        let mut all = false;
        while let Ok(n) = rx.try_recv() {
            match n {
                Nudge::All => all = true,
                Nudge::Files(more) => paths.extend(more),
            }
        }
        if all {
            break;
        }
        // What it couldn't read, the next read of them all reads again, and says.
        read_heard(db, accounts, known, paths);
        HEARD.store(now_ms(), Ordering::Relaxed);
    }
    while rx.try_recv().is_ok() {}
    true
}

/// When the app's ledger last caught up with every record (0 before its first read ends), and
/// whether that first read of them all is still going.
pub fn caught_up() -> (i64, bool) {
    (CAUGHT_UP.load(Ordering::Relaxed), FILLING.load(Ordering::Relaxed))
}

fn problem_slot() -> &'static Mutex<Option<String>> {
    static SLOT: OnceLock<Mutex<Option<String>>> = OnceLock::new();
    SLOT.get_or_init(|| Mutex::new(None))
}

/// What the last read of the records couldn't read, in words, for a notice and the Analytics
/// window: its numbers leave those records out until a read gets them.
pub fn problem() -> Option<String> {
    problem_slot().lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// When the ledger last read anything (0 before its first read): every record, or the files the
/// watcher heard written.
pub fn heard() -> i64 {
    HEARD.load(Ordering::Relaxed)
}

/// Asks the background thread to read what's new now: the Analytics window is opening.
pub fn nudge() {
    send(Nudge::All);
}

/// Asks the background thread to read these files now, which the file watcher heard written: a
/// window shows the heartbeat (pulse.rs `wanted`). Those it doesn't know yet wait for its next
/// read of every record.
pub fn nudge_files(paths: Vec<PathBuf>) {
    #[cfg(test)]
    let Some(paths) = KEPT.with(|k| match k.borrow_mut().as_mut() {
        Some(kept) => {
            kept.extend(paths);
            None
        }
        None => Some(paths),
    }) else {
        return;
    };
    send(Nudge::Files(paths));
}

#[cfg(test)]
thread_local! {
    /// What `nudge_files` was handed on this thread while a test keeps it (`nudged_while`).
    static KEPT: std::cell::RefCell<Option<Vec<PathBuf>>> = const { std::cell::RefCell::new(None) };
}

/// What `f` handed `nudge_files` on this thread, kept from the ledger's.
#[cfg(test)]
pub fn nudged_while(f: impl FnOnce()) -> Vec<PathBuf> {
    KEPT.with(|k| *k.borrow_mut() = Some(Vec::new()));
    f();
    KEPT.with(|k| k.borrow_mut().take()).unwrap_or_default()
}

fn send(n: Nudge) {
    if let Some(tx) = nudger().lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        let _ = tx.send(n);
    }
}

/// The call's row ID: its harness's name for it, hashed. Not the account's: a copy in another
/// account's records (a session moved there) is the same call.
pub(crate) fn row_id(harness: &str, id: &str) -> i64 {
    let h = Sha256::digest(format!("{harness}:{id}").as_bytes());
    i64::from_be_bytes(h[..8].try_into().expect("eight bytes"))
}

pub(crate) const CURSOR_TOKENS: &str = "tokens";
pub(crate) const CURSOR_TURNS: &str = "turns";

/// Shared incremental cursor row persisted in `file_cursors` for both the token ledger (`tokens`)
/// and the turn reader (`turns`).
pub(crate) struct FileCursor {
    pub offset: u64,
    pub size: u64,
    pub mtime: i64,
    pub state: String,
}

pub(crate) fn cursor_get(db: &Connection, reader: &str, path: &str) -> Result<Option<FileCursor>> {
    Ok(db
        .prepare_cached("SELECT offset, size, mtime, state FROM file_cursors WHERE reader = ?1 AND path = ?2")?
        .query_row(params![reader, path], |r| Ok(FileCursor { offset: r.get::<_, i64>(0)? as u64, size: r.get::<_, i64>(1)? as u64, mtime: r.get(2)?, state: r.get(3)? }))
        .optional()?)
}

pub(crate) fn cursor_put(db: &Connection, reader: &str, path: &str, offset: i64, size: i64, mtime: i64, state: &str) -> Result<()> {
    db.prepare_cached(
        "INSERT INTO file_cursors (reader, path, offset, size, mtime, state) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(reader, path) DO UPDATE SET offset = excluded.offset, size = excluded.size, mtime = excluded.mtime, state = excluded.state",
    )?
    .execute(params![reader, path, offset, size, mtime, state])?;
    Ok(())
}

struct FileRow {
    offset: u64,
    size: u64,
    mtime: i64,
    state: TokenState,
}

fn file_row(db: &Connection, path: &str) -> Result<Option<FileRow>> {
    Ok(cursor_get(db, CURSOR_TOKENS, path)?.map(|c| FileRow {
        offset: c.offset,
        size: c.size,
        mtime: c.mtime,
        state: serde_json::from_str(&c.state).unwrap_or_default(),
    }))
}

/// What a read of every record did: how many bytes it read, and what it couldn't read.
#[derive(Debug, Default)]
pub struct Caught {
    pub read: u64,
    pub failed: Vec<String>,
}

impl Caught {
    /// The failures in a sentence, or none.
    pub fn problem(&self) -> Option<String> {
        let first = self.failed.first()?;
        Some(match self.failed.len() {
            1 => format!("Couldn't read what a session used: {first}"),
            n => format!("Couldn't read what sessions used from {n} records, the first {first}"),
        })
    }
}

/// Has every record read again from its start, once, the first time analytics are on: a call
/// read before then doesn't say whether a subagent made it (`calls.sub`), and a call read again
/// keeps its row and gains that.
pub fn reread_for_subagents(db: &Connection) -> Result<()> {
    if meta(db, "subagents")?.is_some() {
        return Ok(());
    }
    // With what its lines had said forgotten too: a record read from its start starts as new. A
    // Codex rollout that ended on its priority tier would have its earlier calls read as fast
    // otherwise, for good, since a call keeps the fastest it was ever read as. A database's
    // calls are asked for again from the first too (`read_rows`).
    db.execute("UPDATE file_cursors SET offset = 0, size = 0, mtime = 0, state = '{}' WHERE reader = ?1", [CURSOR_TOKENS])?;
    set_meta(db, "subagents", "1")
}

/// Reads every account's records into `db`, each file from where it was left. Each file's calls
/// go in with one transaction, so a report never waits long on it.
pub fn catch_up(db: &Connection, accounts: &[AccountCfg]) -> Caught {
    catch_up_since(db, accounts, 0)
}

/// `catch_up`, leaving out files last written before `since`: for a check of recent days
/// (`--snapshot --tokens`), which needn't read years of records.
pub fn catch_up_since(db: &Connection, accounts: &[AccountCfg], since: i64) -> Caught {
    catch_up_with(db, accounts, since, None)
}

/// `catch_up_since`, noting in `known` the files it found, for the files the watcher hears
/// written to be read on their own until the next (`read_heard`).
fn catch_up_with(db: &Connection, accounts: &[AccountCfg], since: i64, known: Option<&mut Known>) -> Caught {
    let mut files = Vec::new();
    for (i, account) in accounts.iter().enumerate() {
        let Some(adapter) = crate::harness::of(account) else { continue };
        for file in adapter.token_files(account) {
            let Ok(meta) = std::fs::metadata(&file.path) else { continue };
            if since > 0 && crate::util::mtime_ms(&file.path).unwrap_or(0) < since {
                continue;
            }
            files.push((meta.created().ok(), i, file));
        }
    }
    // Oldest first, every account's together: a call a later file copies (a fork, a session
    // moved to another account) stays with the session it came from.
    files.sort_by_key(|f| f.0);
    if let Some(known) = known {
        *known = files.iter().map(|(_, i, f)| (f.path.clone(), (*i, f.clone()))).collect();
    }
    let mut caught = Caught::default();
    for (_, i, file) in &files {
        read_one(db, &accounts[*i], file, &mut caught);
    }
    for account in accounts {
        let Some(adapter) = crate::harness::of(account) else { continue };
        if let Err(e) = read_rows(db, account, adapter.harness().config(), &|after| adapter.token_uses_since(account, after.max(since))) {
            caught.failed.push(format!("{}'s calls: {e:#}", account.name));
        }
    }
    caught
}

/// Reads one of `account`'s record files into `db` from where it was left, noting in `caught`
/// how much it read or why it couldn't.
fn read_one(db: &Connection, account: &AccountCfg, file: &TokenFile, caught: &mut Caught) {
    let Some(adapter) = crate::harness::of(account) else { return };
    match read_file(db, account, adapter.harness().config(), file, &|line, st| adapter.token_use(line, st), &|p| adapter.token_model(p)) {
        Ok(n) => caught.read += n,
        // Deleted since it was listed, as Claude Code deletes old transcripts: nothing to read.
        Err(e) if e.downcast_ref::<std::io::Error>().is_some_and(|e| e.kind() == std::io::ErrorKind::NotFound) => {}
        Err(e) => caught.failed.push(format!("{}: {e:#}", crate::util::tilde(&file.path))),
    }
}

/// Reads the files the watcher heard written among those the last read of every record found,
/// each from where it was left; the rest wait for the next, as do the calls a harness keeps in a
/// database (`token_uses_since`).
fn read_heard(db: &Connection, accounts: &[AccountCfg], known: &Known, mut paths: Vec<PathBuf>) -> Caught {
    paths.sort();
    paths.dedup();
    let mut caught = Caught::default();
    for (i, file) in paths.iter().filter_map(|p| known.get(p)) {
        if let Some(account) = accounts.get(*i) {
            read_one(db, account, file, &mut caught);
        }
    }
    caught
}

/// Reads one file from where the last read stopped, a line at a time, up to its last whole
/// line. A file that got shorter was written anew and is read from the start.
fn read_file(
    db: &Connection,
    account: &AccountCfg,
    tag: &str,
    token_file: &TokenFile,
    parse: &dyn Fn(&[u8], &mut TokenState) -> Option<TokenUse>,
    fallback_model: &dyn Fn(&Path) -> Option<String>,
) -> Result<u64> {
    read_file_with(db, account, tag, token_file, parse, fallback_model, || {})
}

fn read_file_with(
    db: &Connection,
    account: &AccountCfg,
    tag: &str,
    token_file: &TokenFile,
    parse: &dyn Fn(&[u8], &mut TokenState) -> Option<TokenUse>,
    fallback_model: &dyn Fn(&Path) -> Option<String>,
    before_tail: impl FnOnce(),
) -> Result<u64> {
    let path = &token_file.path;
    let file = std::fs::File::open(path)?;
    let meta = file.metadata()?;
    let size = meta.len();
    let mtime = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis() as i64).unwrap_or(0);
    let key = path.to_string_lossy().to_string();
    // Read by another reading of its lines, it's read again from its start as a file not read
    // before: its calls keep their rows, and go where this reading counts them (`move_to_root`).
    let had = file_row(db, &key)?.filter(|f| f.state.reading == token_file.reading);
    if had.as_ref().is_some_and(|f| f.size == size && f.mtime == mtime) {
        return Ok(0);
    }
    let (offset, mut state) = match had {
        Some(f) => (f.offset, f.state),
        None => (0, TokenState::default()),
    };
    let seed_state = |st: &mut TokenState| {
        st.session = token_file.session.clone();
        st.reading = token_file.reading;
        if !token_file.folder.is_empty() {
            st.folder = token_file.folder.clone();
        }
        if !token_file.parent.is_empty() {
            st.parent = token_file.parent.clone();
        }
    };
    seed_state(&mut state);
    before_tail();
    let mut uses = Vec::new();
    let tailed = crate::tailer::tail_file(file, offset, crate::tailer::MAX_LINE_BYTES, |ev| match ev {
        crate::tailer::TailEvent::Reset => {
            state = TokenState::default();
            seed_state(&mut state);
            uses.clear();
        }
        crate::tailer::TailEvent::Line(line) => {
            if let Some(u) = parse(line, &mut state) {
                uses.push(u);
            }
        }
    })?;
    if uses.iter().any(|u| u.model.is_empty()) {
        let found = fallback_model(path).filter(|m| !m.is_empty()).or_else(|| (!state.model.is_empty()).then(|| state.model.clone()));
        if state.model.is_empty() {
            if let Some(m) = &found {
                state.model = m.clone();
            }
        }
        // Only save a real model in `state.model`: a transient lookup miss uses the harness tag
        // for this batch without locking out a retry on the next read.
        let model = found.unwrap_or_else(|| tag.to_string());
        for u in &mut uses {
            if u.model.is_empty() {
                u.model = model.clone();
            }
        }
    }
    let tx = db.unchecked_transaction()?;
    // A subagent's record names its parent, which may be a subagent too: the chain leads its calls
    // to the session at its root (`put_uses`). Records are read oldest first, so a parent's own
    // parent is known before its subagents' calls come.
    if !state.parent.is_empty() {
        tx.execute("INSERT OR REPLACE INTO parents (key, parent) VALUES (?1, ?2)", params![&token_file.session, state.owner()])?;
    } else if offset == 0 || tailed.reset {
        tx.execute("DELETE FROM parents WHERE key = ?1", [&token_file.session])?;
    }
    put_uses(&tx, account, tag, &uses)?;
    if !state.parent.is_empty() {
        move_to_root(&tx, &account.name, &token_file.session)?;
    }
    cursor_put(&tx, CURSOR_TOKENS, &key, tailed.offset as i64, tailed.file_len as i64, mtime, &serde_json::to_string(&state)?)?;
    tx.commit()?;
    Ok(tailed.read)
}

/// Reads the calls a harness keeps in a database, from the newest write the last read saw.
fn read_rows(db: &Connection, account: &AccountCfg, tag: &str, since: &dyn Fn(i64) -> std::result::Result<(Vec<TokenUse>, i64), String>) -> Result<()> {
    let key = format!("{tag}:{}#rows", account.name);
    let after = file_row(db, &key)?.map(|f| f.offset as i64).unwrap_or(0);
    let (uses, newest) = since(after).map_err(anyhow::Error::msg)?;
    if uses.is_empty() && newest == after {
        return Ok(());
    }
    let tx = db.unchecked_transaction()?;
    put_uses(&tx, account, tag, &uses)?;
    cursor_put(&tx, CURSOR_TOKENS, &key, newest.max(after), 0, 0, "{}")?;
    tx.commit()?;
    Ok(())
}

/// The session a session's calls count for: its own, or followed up its parents to the one at
/// the root.
fn root_of(db: &Connection, key: &str) -> Result<String> {
    let mut parent_of = db.prepare_cached("SELECT parent FROM parents WHERE key = ?1")?;
    let mut at = key.to_string();
    for _ in 0..16 {
        match parent_of.query_row([&at], |r| r.get::<_, String>(0)).optional()? {
            Some(up) if up != at => at = up,
            _ => break,
        }
    }
    Ok(at)
}

/// Moves the calls a record's own session has to the one they count for now that the record
/// names a parent: the ones read before it did, as a Codex guardian review's were before the
/// reading that finds its parent. A call read again keeps the session it went in with
/// (`put_uses`), so this is what moves them. They go as a subagent's, and take the turn they were
/// made in there.
fn move_to_root(db: &Connection, account: &str, key: &str) -> Result<()> {
    let Some(own) = db.prepare_cached("SELECT id FROM sessions WHERE key = ?1")?.query_row([key], |r| r.get::<_, i64>(0)).optional()? else {
        return Ok(());
    };
    let root = root_of(db, key)?;
    if root == key {
        return Ok(());
    }
    let to = session_row(db, &root, account, "")?;
    if db.prepare_cached("UPDATE calls SET session = ?2, sub = 1, turn = NULL WHERE session = ?1")?.execute(params![own, to])? > 0 {
        crate::turns::take_turns(db, to)?;
    }
    Ok(())
}

fn put_uses(db: &Connection, account: &AccountCfg, tag: &str, uses: &[TokenUse]) -> Result<()> {
    // Each call's session, followed up its parents to the one at the root.
    let mut roots: HashMap<String, String> = HashMap::new();
    let mut root = |key: &str| -> Result<String> {
        if let Some(r) = roots.get(key) {
            return Ok(r.clone());
        }
        let at = root_of(db, key)?;
        roots.insert(key.to_string(), at.clone());
        Ok(at)
    };
    let uses: Vec<TokenUse> = uses
        .iter()
        .map(|u| {
            let session = root(&u.session)?;
            Ok(TokenUse { sub: u.sub || session != u.session, session, ..u.clone() })
        })
        .collect::<Result<_>>()?;
    let uses = &uses[..];
    let mut sessions: HashMap<String, i64> = HashMap::new();
    let mut folders: HashMap<String, String> = HashMap::new();
    for u in uses {
        if !u.folder.is_empty() {
            folders.insert(u.session.clone(), u.folder.clone());
        }
    }
    let mut add_session = db.prepare_cached("INSERT INTO sessions (key, account, folder) VALUES (?1, ?2, ?3) ON CONFLICT(key) DO UPDATE SET folder = CASE WHEN excluded.folder != '' THEN excluded.folder ELSE folder END")?;
    let mut session_id = db.prepare_cached("SELECT id FROM sessions WHERE key = ?1")?;
    let mut add = db.prepare_cached(
        "INSERT INTO calls (id, at, session, model, input, cache_read, cache_write, cache_write_1h, output, reasoning, fast, searches, prompt, cost, sub)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
         ON CONFLICT(id) DO UPDATE SET
           sub = max(coalesce(sub, 0), excluded.sub),
           input = max(input, excluded.input), cache_read = max(cache_read, excluded.cache_read),
           cache_write = max(cache_write, excluded.cache_write), cache_write_1h = max(cache_write_1h, excluded.cache_write_1h),
           output = max(output, excluded.output), reasoning = max(reasoning, excluded.reasoning),
           searches = max(searches, excluded.searches), prompt = max(prompt, excluded.prompt),
           fast = max(fast, excluded.fast), cost = coalesce(excluded.cost, cost)",
    )?;
    for u in uses {
        let sid = match sessions.get(&u.session) {
            Some(id) => *id,
            None => {
                add_session.execute(params![u.session, account.name, folders.get(&u.session).cloned().unwrap_or_default()])?;
                let id: i64 = session_id.query_row([&u.session], |r| r.get(0))?;
                sessions.insert(u.session.clone(), id);
                id
            }
        };
        add.execute(params![
            row_id(tag, &u.id),
            u.at,
            sid,
            u.model,
            u.input as i64,
            u.cache_read as i64,
            u.cache_write as i64,
            u.cache_write_1h as i64,
            u.output as i64,
            u.reasoning as i64,
            u.tier.code(),
            u.searches as i64,
            u.prompt() as i64,
            u.cost,
            u.sub as i64,
        ])?;
    }
    Ok(())
}

/// Claude's extra usage this billing period, as its usage endpoint reported it at `at`. A
/// reading the same as the last is kept only after six hours, so the file doesn't grow with each
/// two-minute read.
pub fn note_extra(account: &str, at: i64, used: f64, monthly_limit: Option<f64>, currency: &str) {
    let done = with_db(|db| note_extra_in(db, account, at, used, monthly_limit, currency));
    if let Err(e) = done {
        eprintln!("The token ledger couldn't note {account}'s extra usage: {e:#}");
    }
}

fn note_extra_in(db: &Connection, account: &str, at: i64, used: f64, monthly_limit: Option<f64>, currency: &str) -> Result<()> {
    let last: Option<(i64, f64)> = db.query_row("SELECT at, used FROM extra WHERE account = ?1 ORDER BY at DESC LIMIT 1", [account], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
    if last.is_some_and(|(t, u)| (u - used).abs() < 1e-9 && at - t < 6 * 3600 * 1000) {
        return Ok(());
    }
    db.execute("INSERT OR REPLACE INTO extra (account, at, used, monthly_limit, currency) VALUES (?1, ?2, ?3, ?4, ?5)", params![account, at, used, monthly_limit, currency])?;
    Ok(())
}

// ---- Reports ----

/// Tokens of each kind.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "LedgerTokens"))]
#[serde(rename_all = "camelCase")]
pub struct Tokens {
    pub input: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub output: u64,
    pub reasoning: u64,
}

impl Tokens {
    pub fn total(&self) -> u64 {
        self.input + self.cache_read + self.cache_write + self.output
    }
    fn add(&mut self, o: &Tokens) {
        self.input += o.input;
        self.cache_read += o.cache_read;
        self.cache_write += o.cache_write;
        self.output += o.output;
        self.reasoning += o.reasoning;
    }
}

/// What a group of calls used and cost.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Spent {
    /// The account, model, folder or session key the row is for; empty for a total.
    pub key: String,
    /// What it would have cost at API prices, in dollars, its unpriced calls left out.
    pub api: f64,
    /// What was really paid for it by the token: what the harness recorded, or an account's
    /// that pays by the token, at API prices. A plan's share and extra usage are the report's.
    pub paid: f64,
    pub tokens: Tokens,
    pub calls: u64,
    /// Tokens of calls no price was found for.
    pub unpriced: u64,
    /// The newest call.
    pub last_at: i64,
    /// The session's account, for a session's row.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    /// The session's folder, for a session's row.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
}

impl Spent {
    fn add(&mut self, o: &Spent) {
        self.api += o.api;
        self.paid += o.paid;
        self.tokens.add(&o.tokens);
        self.calls += o.calls;
        self.unpriced += o.unpriced;
        self.last_at = self.last_at.max(o.last_at);
    }
}

/// One day, local time.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "TokenDay"))]
#[serde(rename_all = "camelCase")]
pub struct Day {
    /// `2026-10-12`.
    pub day: String,
    /// At API prices, by account.
    pub api: BTreeMap<String, f64>,
    /// The parts of paid shared by every computer on one subscription. The chart counts
    /// these once and keeps every computer's per-call charges.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub plans: BTreeMap<String, f64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub extra: BTreeMap<String, f64>,
    /// Really paid: each plan's share of its month, extra usage, and by the token.
    pub paid: f64,
    pub tokens: u64,
}

/// What an account paid in the report's days, by kind.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "TokenPaid"))]
#[serde(rename_all = "camelCase")]
pub struct Paid {
    pub account: String,
    /// Its `monthly` setting.
    pub monthly: Option<f64>,
    pub per_token: bool,
    /// The plan's share of the days.
    pub plan: f64,
    /// Claude's extra usage in the days, as its readings went up.
    pub extra: f64,
    /// The latest extra usage reading: this period's total and its monthly limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extra_now: Option<(f64, Option<f64>)>,
    /// By the token: recorded, or at API prices for a `per_token` account.
    pub tokens: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "TokenReport"))]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub days: Vec<Day>,
    pub total: Spent,
    /// What was really paid in all, plans and extra usage included.
    pub paid: f64,
    pub accounts: Vec<Spent>,
    pub models: Vec<Spent>,
    pub folders: Vec<Spent>,
    /// The sessions that cost the most, at most `SESSIONS` of them.
    pub sessions: Vec<Spent>,
    pub paying: Vec<Paid>,
    /// Models with calls no price was found for.
    pub unpriced: Vec<String>,
    /// Accounts whose harness records no tokens Codealong can read.
    pub untracked: Vec<String>,
    /// When the ledger last caught up with every record; 0 before its first read ends.
    pub as_of: i64,
    pub filling: bool,
    /// What the last read of the records couldn't read (`problem`), which these numbers leave out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    /// By how each session began (began.rs `Began::word`: `you`, `fork`, `agent`, `helper`,
    /// `review`, `schedule`, `headless`), an empty key for the sessions nothing was noted of.
    /// Empty while `[experimental] analytics` is off, and so are the two below.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub origins: Vec<Spent>,
    /// By who began the turn each call was made in (turns.rs `Source::word`: `you`, `agent`,
    /// `codealong`), a turn the session began itself counted with the one it follows; an empty
    /// key for calls whose turn isn't known.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hands: Vec<Spent>,
    /// What subagents' calls came to, of the calls known to be a subagent's or not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subagents: Option<Spent>,
}

const SESSIONS: usize = 200;

/// The grouped sums a report prices: a day, session, model, speed and prompt size each.
struct Group {
    day: String,
    session: String,
    account: String,
    folder: String,
    model: String,
    tier: Tier,
    prompt: u64,
    tokens: Tokens,
    cache_write_1h: u64,
    searches: u64,
    calls: u64,
    recorded: Option<f64>,
    last_at: i64,
    /// How its session began (`sessions.began`), who began the turn it was made in
    /// (`turns.counts_as`) and whether a subagent made it; empty and None where not known.
    began: String,
    hand: String,
    sub: Option<bool>,
}

/// Which calls a report sums: those since a time, for one account or all, or one session's.
enum Calls<'a> {
    Since(i64, Option<&'a str>),
    Session(&'a str),
}

/// The calls, summed by day, session, model, speed, how far their prompts went past the sizes
/// some model's prices change above (prices.rs `thresholds`: priced as a prompt just past the
/// last one passed) and whether the harness recorded a cost, so each sum is priced one way.
/// With `analytics`, also by how the session began, who began the call's turn and whether a
/// subagent made it; without, the query is what it was before there were any.
fn groups(db: &Connection, calls: Calls, thresholds: &[u64], analytics: bool) -> Result<Vec<Group>> {
    let step = match thresholds {
        [] => "0".to_string(),
        _ => format!("CASE {} ELSE 0 END", thresholds.iter().rev().map(|t| format!("WHEN c.prompt > {t} THEN {}", t + 1)).collect::<Vec<_>>().join(" ")),
    };
    // Written out for each, so SQLite looks a session's calls up by its index.
    let (filter, args): (&str, Vec<rusqlite::types::Value>) = match calls {
        Calls::Since(from, None) => ("c.at >= ?1", vec![from.into()]),
        Calls::Since(from, Some(account)) => ("c.at >= ?1 AND s.account = ?2", vec![from.into(), account.to_string().into()]),
        Calls::Session(key) => ("c.session = (SELECT id FROM sessions WHERE key = ?1)", vec![key.to_string().into()]),
    };
    let (more, join, by) = match analytics {
        true => ("coalesce(s.began, '') AS began, coalesce(t.counts_as, '') AS hand, c.sub AS sub", "LEFT JOIN turns t ON t.id = c.turn", ", hand, sub"),
        false => ("'' AS began, '' AS hand, NULL AS sub", "", ""),
    };
    let sql = format!(
        "SELECT date(c.at / 1000, 'unixepoch', 'localtime') AS day, s.key, s.account, s.folder, c.model, c.fast, {step} AS step,
                sum(c.input), sum(c.cache_read), sum(c.cache_write), sum(c.cache_write_1h), sum(c.output), sum(c.reasoning),
                sum(c.searches), count(*), sum(c.cost), max(c.at), coalesce(c.cost, 0) > 0 AS recorded,
                {more}
         FROM calls c JOIN sessions s ON s.id = c.session {join}
         WHERE {filter}
         GROUP BY day, c.session, c.model, c.fast, step, recorded{by}"
    );
    let mut stmt = db.prepare(&sql)?;
    let rows = stmt.query_map(rusqlite::params_from_iter(args), |r| {
        let cache_write: i64 = r.get(9)?;
        let cache_write_1h: i64 = r.get(10)?;
        Ok(Group {
            day: r.get(0)?,
            session: r.get(1)?,
            account: r.get(2)?,
            folder: r.get(3)?,
            model: r.get(4)?,
            tier: Tier::from_code(r.get::<_, i64>(5)?),
            prompt: r.get::<_, i64>(6)? as u64,
            tokens: Tokens {
                input: r.get::<_, i64>(7)? as u64,
                cache_read: r.get::<_, i64>(8)? as u64,
                cache_write: (cache_write + cache_write_1h) as u64,
                output: r.get::<_, i64>(11)? as u64,
                reasoning: r.get::<_, i64>(12)? as u64,
            },
            cache_write_1h: cache_write_1h as u64,
            searches: r.get::<_, i64>(13)? as u64,
            calls: r.get::<_, i64>(14)? as u64,
            recorded: r.get::<_, Option<f64>>(15)?.filter(|_| r.get::<_, i64>(17).is_ok_and(|x| x != 0)),
            last_at: r.get(16)?,
            began: r.get(18)?,
            hand: r.get(19)?,
            sub: r.get::<_, Option<i64>>(20)?.map(|x| x != 0),
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// A group priced: at API prices (what the harness recorded, when it recorded a cost), and what
/// was paid for it by the token.
fn price_group(g: &Group, price: Option<&Price>, per_token: bool) -> Spent {
    let used = Used {
        input: g.tokens.input,
        cache_read: g.tokens.cache_read,
        cache_write: g.tokens.cache_write - g.cache_write_1h,
        cache_write_1h: g.cache_write_1h,
        output: g.tokens.output,
        searches: g.searches,
        prompt: g.prompt,
        tier: g.tier,
    };
    let recorded = g.recorded.filter(|c| *c > 0.0);
    let api = recorded.or_else(|| price.and_then(|p| prices::cost(p, &used)));
    let paid = recorded.or(if per_token { api } else { None }).unwrap_or(0.0);
    Spent {
        key: String::new(),
        api: api.unwrap_or(0.0),
        paid,
        tokens: g.tokens,
        calls: g.calls,
        unpriced: if api.is_none() { g.tokens.total() } else { 0 },
        last_at: g.last_at,
        account: None,
        folder: None,
    }
}

/// What the calls since `from` came to at API prices, priced as a report prices them, and how
/// many of their tokens no price was found for: the heartbeat's card (pulse.rs).
pub(crate) fn api_since(db: &Connection, overrides: &BTreeMap<String, Price>, from: i64) -> Result<(f64, u64)> {
    let mut found: HashMap<String, Option<Price>> = HashMap::new();
    let (mut api, mut unpriced) = (0.0, 0);
    for g in groups(db, Calls::Since(from, None), &prices::thresholds(overrides), false)? {
        let price = found.entry(g.model.clone()).or_insert_with(|| prices::price_of(&g.model, overrides)).as_ref();
        let s = price_group(&g, price, false);
        api += s.api;
        unpriced += s.unpriced;
    }
    Ok((api, unpriced))
}

/// The local date `days` days before today's, and the dates from it through today.
fn day_range(db: &Connection, days: u32) -> Result<Vec<String>> {
    let first: String = db.query_row("SELECT date('now', 'localtime', ?1)", [format!("-{} days", days.max(1) - 1)], |r| r.get(0))?;
    let today: String = db.query_row("SELECT date('now', 'localtime')", [], |r| r.get(0))?;
    let mut out = vec![first];
    while out.last().is_some_and(|d| *d < today) && out.len() < 20_000 {
        let next = next_day(out.last().expect("not empty"));
        out.push(next);
    }
    Ok(out)
}

/// `2026-10-12` → `2026-10-13`.
pub fn next_day(day: &str) -> String {
    let mut it = day.split('-').map(|p| p.parse::<u32>().unwrap_or(1));
    let (mut y, mut m, mut d) = (it.next().unwrap_or(1970), it.next().unwrap_or(1), it.next().unwrap_or(1));
    d += 1;
    if d > days_in_month(y, m) {
        d = 1;
        m += 1;
        if m > 12 {
            m = 1;
            y += 1;
        }
    }
    format!("{y:04}-{m:02}-{d:02}")
}

pub fn days_in_month(y: u32, m: u32) -> u32 {
    match m {
        2 if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// A day's share of a month's price.
fn plan_share(day: &str, monthly: f64) -> f64 {
    let mut it = day.split('-').map(|p| p.parse::<u32>().unwrap_or(1));
    let (y, m) = (it.next().unwrap_or(1970), it.next().unwrap_or(1));
    monthly / days_in_month(y, m) as f64
}

/// What every call in the last `days` days (today and the days before it) used and cost, for
/// one account or all of them, and what was paid.
pub fn report(days: u32, account: Option<&str>) -> Result<Report> {
    let cfg = crate::config::current()?;
    let mut r = with_db(|db| report_in(db, &cfg, days, account, now_ms()))?;
    r.as_of = CAUGHT_UP.load(Ordering::Relaxed);
    r.filling = FILLING.load(Ordering::Relaxed);
    r.problem = problem();
    Ok(r)
}

pub fn report_in(db: &Connection, cfg: &crate::config::Config, days: u32, account: Option<&str>, now: i64) -> Result<Report> {
    let dates = day_range(db, days)?;
    // A day's calls start at its local midnight, at most a day and a bit before its date in UTC.
    let from = now - (days.max(1) as i64 + 1) * DAY_MS;
    let first = dates.first().cloned().unwrap_or_default();
    let accounts: Vec<&AccountCfg> = cfg.accounts.iter().filter(|a| account.is_none_or(|n| n == a.name)).collect();
    let per_token: HashMap<&str, bool> = accounts.iter().map(|a| (a.name.as_str(), a.per_token)).collect();
    let mut price_cache: HashMap<String, Option<Price>> = HashMap::new();
    let mut unpriced: BTreeMap<String, ()> = BTreeMap::new();

    let mut total = Spent::default();
    let mut by_account: BTreeMap<String, Spent> = BTreeMap::new();
    let mut by_model: BTreeMap<String, Spent> = BTreeMap::new();
    let mut by_folder: BTreeMap<String, Spent> = BTreeMap::new();
    let mut by_session: HashMap<String, Spent> = HashMap::new();
    let analytics = cfg.experimental.analytics;
    let mut by_began: BTreeMap<String, Spent> = BTreeMap::new();
    let mut by_hand: BTreeMap<String, Spent> = BTreeMap::new();
    let mut subagents = Spent { key: "subagents".into(), ..Default::default() };
    let mut by_day: BTreeMap<String, Day> = dates.iter().map(|d| (d.clone(), Day { day: d.clone(), ..Default::default() })).collect();
    let mut paying: BTreeMap<String, Paid> = accounts
        .iter()
        .map(|a| (a.name.clone(), Paid { account: a.name.clone(), monthly: a.monthly, per_token: a.per_token, ..Default::default() }))
        .collect();

    for g in groups(db, Calls::Since(from, account), &prices::thresholds(&cfg.prices), analytics)? {
        if g.day < first {
            continue;
        }
        let price = price_cache.entry(g.model.clone()).or_insert_with(|| prices::price_of(&g.model, &cfg.prices)).as_ref();
        let s = price_group(&g, price, per_token.get(g.account.as_str()).copied().unwrap_or(false));
        if s.unpriced > 0 {
            unpriced.insert(g.model.clone(), ());
        }
        total.add(&s);
        by_account.entry(g.account.clone()).or_insert_with(|| Spent { key: g.account.clone(), ..Default::default() }).add(&s);
        by_model.entry(g.model.clone()).or_insert_with(|| Spent { key: g.model.clone(), ..Default::default() }).add(&s);
        by_folder.entry(g.folder.clone()).or_insert_with(|| Spent { key: g.folder.clone(), ..Default::default() }).add(&s);
        if analytics {
            by_began.entry(g.began.clone()).or_insert_with(|| Spent { key: g.began.clone(), ..Default::default() }).add(&s);
            by_hand.entry(g.hand.clone()).or_insert_with(|| Spent { key: g.hand.clone(), ..Default::default() }).add(&s);
            if g.sub == Some(true) {
                subagents.add(&s);
            }
        }
        by_session
            .entry(g.session.clone())
            .or_insert_with(|| Spent { key: g.session.clone(), account: Some(g.account.clone()), folder: Some(g.folder.clone()), ..Default::default() })
            .add(&s);
        if let Some(d) = by_day.get_mut(&g.day) {
            *d.api.entry(g.account.clone()).or_insert(0.0) += s.api;
            d.paid += s.paid;
            d.tokens += s.tokens.total();
        }
        if let Some(p) = paying.get_mut(&g.account) {
            p.tokens += s.paid;
        }
    }

    // Plans, a day's share at a time, and extra usage as its readings went up.
    for a in &accounts {
        let p = paying.get_mut(&a.name).expect("every account has a row");
        if let Some(monthly) = a.monthly.filter(|m| *m > 0.0) {
            for d in by_day.values_mut() {
                let share = plan_share(&d.day, monthly);
                d.plans.insert(a.name.clone(), share);
                d.paid += share;
                p.plan += share;
            }
        }
        let mut stmt = db.prepare_cached("SELECT at, used, monthly_limit, date(at / 1000, 'unixepoch', 'localtime') FROM extra WHERE account = ?1 ORDER BY at")?;
        let readings = stmt.query_map([&a.name], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, f64>(1)?, r.get::<_, Option<f64>>(2)?, r.get::<_, String>(3)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
        let mut before: Option<f64> = None;
        for (_, used, limit, day) in &readings {
            // A reading below the last is a new billing period, its whole amount new.
            let added = match before {
                Some(b) if *used >= b => used - b,
                _ => *used,
            };
            before = Some(*used);
            if added > 0.0 && *day >= first {
                if let Some(d) = by_day.get_mut(day) {
                    *d.extra.entry(a.name.clone()).or_default() += added;
                    d.paid += added;
                }
                p.extra += added;
            }
            p.extra_now = Some((*used, *limit));
        }
        // An account's row says all it paid, its plan and extra usage with what it paid by the
        // token, as the days do; an account that used nothing in them still paid for its plan.
        let more = p.plan + p.extra;
        if more > 0.0 {
            by_account.entry(a.name.clone()).or_insert_with(|| Spent { key: a.name.clone(), ..Default::default() }).paid += more;
        }
    }

    let paid = by_day.values().map(|d| d.paid).sum();
    let untracked = accounts.iter().filter(|a| crate::harness::of(a).is_none_or(|h| !h.records_tokens())).map(|a| a.name.clone()).collect();
    let by_cost = |m: BTreeMap<String, Spent>| {
        let mut v: Vec<Spent> = m.into_values().collect();
        v.sort_by(|a, b| b.api.total_cmp(&a.api).then(b.tokens.total().cmp(&a.tokens.total())));
        v
    };
    let mut sessions: Vec<Spent> = by_session.into_values().collect();
    sessions.sort_by(|a, b| b.api.total_cmp(&a.api).then(b.last_at.cmp(&a.last_at)));
    sessions.truncate(SESSIONS);
    Ok(Report {
        days: by_day.into_values().collect(),
        total,
        paid,
        accounts: by_cost(by_account),
        models: by_cost(by_model),
        folders: by_cost(by_folder),
        sessions,
        paying: paying.into_values().collect(),
        unpriced: unpriced.into_keys().collect(),
        untracked,
        as_of: 0,
        filling: false,
        problem: None,
        origins: by_cost(by_began),
        hands: by_cost(by_hand),
        subagents: analytics.then_some(subagents),
    })
}

/// What one session used and cost, by model, its subagents' calls included.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SessionSpent {
    pub total: Spent,
    pub models: Vec<Spent>,
}

pub fn session(key: &str) -> Result<SessionSpent> {
    let cfg = crate::config::current()?;
    with_db(|db| session_in(db, &cfg, key))
}

pub fn session_in(db: &Connection, cfg: &crate::config::Config, key: &str) -> Result<SessionSpent> {
    let mut total = Spent { key: key.to_string(), ..Default::default() };
    let mut models: BTreeMap<String, Spent> = BTreeMap::new();
    for g in groups(db, Calls::Session(key), &prices::thresholds(&cfg.prices), false)? {
        let per_token = cfg.accounts.iter().any(|a| a.name == g.account && a.per_token);
        let s = price_group(&g, prices::price_of(&g.model, &cfg.prices).as_ref(), per_token);
        total.add(&s);
        models.entry(g.model.clone()).or_insert_with(|| Spent { key: g.model.clone(), ..Default::default() }).add(&s);
    }
    let mut models: Vec<Spent> = models.into_values().collect();
    models.sort_by(|a, b| b.api.total_cmp(&a.api));
    Ok(SessionSpent { total, models })
}

// ---- Decision models ----

/// One request to a decision model: when, what asked it (`jev::Feature::name`), the provider
/// and model that answered, and its tokens.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct JevUse {
    pub at: i64,
    pub feature: String,
    pub provider: String,
    pub model: String,
    pub tokens: crate::decisions::Tokens,
}

/// Keeps a request to a decision model. A thread of its own writes it, on a connection of its own, so an
/// answer never waits on the ledger: the quick panel's suggestions wait on theirs, and the read
/// of every account's records holds the ledger's writes a file at a time. A process that ends
/// right after asking (a snapshot) may end before its row is written.
pub fn note_jev(u: JevUse) {
    static TX: OnceLock<Mutex<Sender<JevUse>>> = OnceLock::new();
    let tx = TX.get_or_init(|| {
        let (tx, rx) = channel::<JevUse>();
        std::thread::spawn(move || {
            crate::os::system::utility_thread();
            let mut db = None;
            for u in rx {
                let problem = keep_jev(&mut db, &u, || open_for_jev(&path()));
                *jev_problem_slot().lock().unwrap_or_else(|e| e.into_inner()) = problem;
            }
        });
        Mutex::new(tx)
    });
    let _ = tx.lock().unwrap_or_else(|e| e.into_inner()).send(u);
}

/// How long a request waits for another's write to end. Its row is written once, on a thread
/// nothing waits for, and the thread reading the records in writes at the lowest priority: at a
/// load of 890 on ten cores a read of 3 MB took 42 s (2026-12-23), and a request that waited
/// `open`'s ten seconds beside it was left out of the counts.
const JEV_WAIT: Duration = Duration::from_secs(120);

fn open_for_jev(path: &Path) -> Result<Connection> {
    let db = open(path)?;
    db.busy_timeout(JEV_WAIT)?;
    Ok(db)
}

/// Writes a request to Jev, opening the ledger first when it isn't open: one that couldn't open
/// (a full disk) is tried again with the next request, so counting starts again once it can. Why
/// it wasn't kept, when it wasn't.
fn keep_jev(db: &mut Option<Connection>, u: &JevUse, open: impl FnOnce() -> Result<Connection>) -> Option<String> {
    let kept = match db.take().map_or_else(open, Ok) {
        Ok(d) => {
            let kept = put_jev(&d, u);
            *db = Some(d);
            kept
        }
        Err(e) => Err(e),
    };
    kept.err().map(|e| format!("Codealong couldn't keep a request to a decision model in the token ledger, so Settings › Decisions leaves it out: {e:#}"))
}

fn jev_problem_slot() -> &'static Mutex<Option<String>> {
    static SLOT: OnceLock<Mutex<Option<String>>> = OnceLock::new();
    SLOT.get_or_init(|| Mutex::new(None))
}

/// Why the last request to Jev wasn't kept, until one is again: for a notice.
pub fn jev_problem() -> Option<String> {
    jev_problem_slot().lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn put_jev(db: &Connection, u: &JevUse) -> Result<()> {
    let t = &u.tokens;
    db.execute(
        "INSERT INTO jev (at, feature, provider, model, input, output, cached, cache_write) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![u.at, u.feature, u.provider, u.model, t.input as i64, t.output as i64, t.cached as i64, t.cache_write as i64],
    )?;
    Ok(())
}

/// What decision models' requests for one feature, or on one model, used on a day: their input
/// tokens, which are what the providers charge for, and what those cost at each one's prices.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct JevUsed {
    pub requests: u64,
    pub tokens: u64,
    pub cost: f64,
}

impl JevUsed {
    fn add(&mut self, requests: u64, tokens: u64, cost: f64) {
        self.requests += requests;
        self.tokens += tokens;
        self.cost += cost;
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct JevDay {
    pub day: String,
    /// By the feature that asked (`jev::Feature::name`); one that asked nothing that day isn't here.
    pub features: BTreeMap<String, JevUsed>,
    /// By the model that answered, as `<provider>:<model>` (`typesafe:jev-1.14.0`).
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub models: BTreeMap<String, JevUsed>,
}

/// What decision models' requests used, for Settings › Decisions.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct JevReport {
    /// Each of the report's days, oldest first and today last.
    pub days: Vec<JevDay>,
    /// When the ledger kept its first request to Jev, if it has: none before it were counted.
    pub since: Option<i64>,
}

/// What decision models' requests used each of the last `days` days, today's included.
pub fn jev_report(days: u32) -> Result<JevReport> {
    with_db(|db| jev_report_in(db, days, now_ms()))
}

pub fn jev_report_in(db: &Connection, days: u32, now: i64) -> Result<JevReport> {
    let dates = day_range(db, days)?;
    // A day's requests start at its local midnight, at most a day and a bit before its date in UTC.
    let from = now - (days.max(1) as i64 + 1) * DAY_MS;
    // Priced by provider, whose prices differ; a row from before providers were kept is TypeSafe's.
    let mut stmt = db.prepare(
        "SELECT date(at / 1000, 'unixepoch', 'localtime') AS day, feature, coalesce(provider, 'typesafe') AS p, model, count(*), sum(input), sum(cached), sum(cache_write), sum(output) \
         FROM jev WHERE at >= ?1 GROUP BY day, feature, p, model",
    )?;
    let rows = stmt.query_map([from], |r| {
        let n = |i: usize| r.get::<_, i64>(i).map(|v| v.max(0) as u64);
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, n(4)?, crate::decisions::Tokens { input: n(5)?, cached: n(6)?, cache_write: n(7)?, output: n(8)? }))
    })?;
    let mut by_day: BTreeMap<String, JevDay> = BTreeMap::new();
    for row in rows {
        let (day, feature, provider, model, requests, tokens) = row?;
        let cost = crate::decisions::cost(&provider, &tokens);
        let d = by_day.entry(day).or_default();
        d.features.entry(feature).or_default().add(requests, tokens.input, cost);
        d.models.entry(format!("{provider}:{model}")).or_default().add(requests, tokens.input, cost);
    }
    let since = db.query_row("SELECT min(at) FROM jev", [], |r| r.get::<_, Option<i64>>(0))?;
    let days = dates.into_iter().map(|day| JevDay { day: day.clone(), ..by_day.remove(&day).unwrap_or_default() }).collect();
    Ok(JevReport { days, since })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

    fn account(name: &str) -> AccountCfg {
        AccountCfg { name: name.into(), harness: "claude".into(), home: "~/.claude".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None }
    }

    fn call(id: &str, session: &str, at: i64, input: u64, output: u64) -> TokenUse {
        TokenUse { id: id.into(), at, session: session.into(), folder: "/work/app".into(), model: "claude-opus-5-5".into(), input, output, ..Default::default() }
    }

    fn db() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(SCHEMA).unwrap();
        db
    }

    /// What a test notes (an archive's dismissal, a turn) goes into a scratch ledger, never the
    /// one in Codealong's folder under your home.
    #[test]
    fn a_test_never_writes_the_ledger_in_your_home() {
        let file = path();
        assert!(file.starts_with(std::env::temp_dir()), "{}", file.display());
        assert!(!file.starts_with(crate::config::support_dir()), "{}", file.display());
        with_db(|db| set_meta(db, "test-note", "kept here")).unwrap();
        assert_eq!(with_db(|db| meta(db, "test-note")).unwrap().as_deref(), Some("kept here"));
        assert!(file.exists());
    }

    /// While a window shows the heartbeat, the files the watcher hears written are read on their
    /// own, each from where the last read left it, and no others; one the last read of every
    /// record didn't find waits for the next.
    #[test]
    fn the_files_the_watcher_heard_are_read_alone_and_a_new_one_waits() {
        let home = crate::fixtures::scratch("ledger-heard");
        let dir = home.join("sessions/2026/12/14");
        std::fs::create_dir_all(&dir).unwrap();
        let kestrel = AccountCfg { harness: "codex".into(), home: home.to_string_lossy().into_owned(), ..account("kestrel") };
        let accounts = std::slice::from_ref(&kestrel);
        let rollout = |id: &str| dir.join(format!("rollout-2026-12-14T13-26-00-01a27000-0000-7000-8000-0000000000{id}.jsonl"));
        let meta = |id: &str| format!(r#"{{"type":"session_meta","payload":{{"id":"01a27000-0000-7000-8000-0000000000{id}","cwd":"/Users/me/projects/northwind-app"}}}}"#);
        let call = |at: &str, total: u64| format!(r#"{{"timestamp":"2026-12-14T21:{at}.000Z","type":"event_msg","payload":{{"type":"token_count","info":{{"total_token_usage":{{"total_tokens":{total}}},"last_token_usage":{{"input_tokens":100,"output_tokens":10}}}}}}}}"#);
        let add = |id: &str, line: String| {
            use std::io::Write;
            let mut f = std::fs::OpenOptions::new().create(true).append(true).open(rollout(id)).unwrap();
            writeln!(f, "{line}").unwrap();
        };
        let calls = |db: &Connection| db.query_row("SELECT count(*) FROM calls", [], |r| r.get::<_, i64>(0)).unwrap();
        for id in ["a1", "b2"] {
            add(id, meta(id));
        }
        add("a1", call("26:10", 110));
        add("b2", call("26:20", 110));
        let db = db();
        let mut known = Known::new();
        assert!(catch_up_with(&db, accounts, 0, Some(&mut known)).failed.is_empty());
        assert_eq!((calls(&db), known.len()), (2, 2));

        add("a1", call("27:10", 220));
        add("b2", call("27:20", 220));
        add("c3", meta("c3"));
        add("c3", call("27:30", 110));
        let heard = read_heard(&db, accounts, &known, vec![rollout("a1"), rollout("a1"), rollout("c3"), home.join("elsewhere.jsonl")]);
        assert!(heard.failed.is_empty() && heard.read > 0);
        assert_eq!(calls(&db), 3, "a1's new call, and not b2's, which nobody heard, nor c3's, which is new");

        assert!(catch_up_with(&db, accounts, 0, Some(&mut known)).failed.is_empty());
        assert_eq!((calls(&db), known.len()), (5, 3), "the next read of every record reads the rest, and knows c3 from then on");
    }

    #[test]
    fn a_call_written_several_times_is_one_with_the_largest_counts() {
        let db = db();
        let a = account("claude");
        let now = now_ms();
        // The first copy of a streamed reply has the output so far; the last, all of it.
        put_uses(&db, &a, "claude", &[call("msg_1:req_1", "claude:claude:s1", now, 10, 5), call("msg_1:req_1", "claude:claude:s1", now, 10, 900)]).unwrap();
        // A fork copies it into its own transcript; it stays the first session's.
        put_uses(&db, &a, "claude", &[call("msg_1:req_1", "claude:claude:fork", now, 10, 900)]).unwrap();
        let (n, out, session): (i64, i64, String) = db.query_row("SELECT count(*), max(output), s.key FROM calls c JOIN sessions s ON s.id = c.session", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap();
        assert_eq!((n, out, session.as_str()), (1, 900, "claude:claude:s1"));
    }

    #[test]
    fn a_report_prices_calls_by_day_account_model_folder_and_session() {
        let db = db();
        let now = now_ms();
        put_uses(&db, &account("claude"), "claude", &[call("a", "claude:claude:s1", now, 1_000_000, 0), call("b", "claude:claude:s2", now, 0, 1_000_000)]).unwrap();
        let cfg = Config { accounts: vec![account("claude")], ..Default::default() };
        let r = report_in(&db, &cfg, 7, None, now).unwrap();
        // Claude Opus 5.5: $4 a million in, $20 out.
        assert!((r.total.api - 24.0).abs() < 1e-9, "{}", r.total.api);
        assert_eq!(r.days.len(), 7);
        assert!((r.days.last().unwrap().api["claude"] - 24.0).abs() < 1e-9);
        assert_eq!(r.sessions.iter().map(|s| s.key.as_str()).collect::<Vec<_>>(), ["claude:claude:s2", "claude:claude:s1"]);
        assert_eq!(r.folders[0].key, "/work/app");
        assert_eq!(r.paid, 0.0, "a plan with no price set pays nothing the report knows of");
    }

    #[test]
    fn an_unknown_model_is_unpriced_not_free() {
        let db = db();
        let now = now_ms();
        let mut c = call("a", "codex:codex:t", now, 500, 500);
        c.model = "gpt-0-unknown".into();
        put_uses(&db, &account("codex"), "codex", &[c]).unwrap();
        let r = report_in(&db, &Config { accounts: vec![account("codex")], ..Default::default() }, 7, None, now).unwrap();
        assert_eq!(r.unpriced, ["gpt-0-unknown"]);
        assert_eq!(r.total.unpriced, 1000);
        assert_eq!(r.total.api, 0.0);
    }

    #[test]
    fn paid_is_a_plans_daily_share_extra_usage_as_it_rises_and_per_token_accounts_at_api_prices() {
        let db = db();
        let now = now_ms();
        let mut plan = account("claude");
        plan.monthly = Some(310.0);
        let mut api = account("work");
        api.per_token = true;
        put_uses(&db, &api, "claude", &[call("x", "claude:work:s", now, 1_000_000, 0)]).unwrap();
        // $5 of extra usage this period when first read, $7 later today.
        note_extra_in(&db, "claude", now - 1000, 5.0, Some(100.0), "USD").unwrap();
        note_extra_in(&db, "claude", now, 7.0, Some(100.0), "USD").unwrap();
        let cfg = Config { accounts: vec![plan, api], ..Default::default() };
        let r = report_in(&db, &cfg, 1, None, now).unwrap();
        let claude = r.paying.iter().find(|p| p.account == "claude").unwrap();
        let today = r.days.last().unwrap().day.clone();
        let share = plan_share(&today, 310.0);
        assert!((claude.plan - share).abs() < 1e-9);
        assert!((claude.extra - 7.0).abs() < 1e-9);
        assert_eq!(claude.extra_now, Some((7.0, Some(100.0))));
        assert_eq!(r.days[0].plans["claude"], share);
        assert_eq!(r.days[0].extra["claude"], 7.0);
        assert!(!r.days[0].plans.contains_key("work"));
        let work = r.paying.iter().find(|p| p.account == "work").unwrap();
        assert!((work.tokens - 4.0).abs() < 1e-9);
        assert!((r.paid - (share + 7.0 + 4.0)).abs() < 1e-9, "{}", r.paid);
    }

    #[test]
    fn a_recorded_cost_prices_its_own_calls_alone() {
        // One call a provider charged for, one a subscription's sign-in recorded as 0: the second
        // is priced from its tokens.
        let db = db();
        let now = now_ms();
        let mut paid = call("a", "opencode:opencode:s", now, 1_000_000, 0);
        paid.cost = Some(0.5);
        let mut free = call("b", "opencode:opencode:s", now, 1_000_000, 0);
        free.cost = Some(0.0);
        put_uses(&db, &account("opencode"), "opencode", &[paid, free]).unwrap();
        let r = report_in(&db, &Config { accounts: vec![account("opencode")], ..Default::default() }, 1, None, now).unwrap();
        assert!((r.total.api - (0.5 + 4.0)).abs() < 1e-9, "{}", r.total.api);
        assert!((r.total.paid - 0.5).abs() < 1e-9, "{}", r.total.paid);
    }

    #[test]
    fn a_long_prompt_threshold_from_config_toml_prices_by_it() {
        let db = db();
        let now = now_ms();
        let mut c = call("a", "claude:claude:s", now, 80_000, 0);
        c.model = "my-model".into();
        put_uses(&db, &account("claude"), "claude", &[c]).unwrap();
        let mut cfg = Config { accounts: vec![account("claude")], ..Default::default() };
        let rates = |input: f64| prices::Rates { input: Some(input), output: Some(1.0), ..Default::default() };
        cfg.prices.insert("my-model".into(), Price { rates: rates(1.0), above: Some(prices::Above { tokens: 64_000, rates: rates(10.0), ..Default::default() }), ..Default::default() });
        let r = report_in(&db, &cfg, 1, None, now).unwrap();
        assert!((r.total.api - 0.8).abs() < 1e-9, "{}", r.total.api);
    }

    #[test]
    fn an_accounts_row_says_all_it_paid() {
        let db = db();
        let now = now_ms();
        let mut plan = account("claude");
        plan.monthly = Some(310.0);
        let idle = AccountCfg { monthly: Some(31.0), ..account("spare") };
        put_uses(&db, &plan, "claude", &[call("a", "claude:claude:s", now, 10, 10)]).unwrap();
        let r = report_in(&db, &Config { accounts: vec![plan, idle], ..Default::default() }, 1, None, now).unwrap();
        let today = r.days.last().unwrap().day.clone();
        let row = |name: &str| r.accounts.iter().find(|a| a.key == name).unwrap().paid;
        assert!((row("claude") - plan_share(&today, 310.0)).abs() < 1e-9);
        // An account that used nothing still paid its plan.
        assert!((row("spare") - plan_share(&today, 31.0)).abs() < 1e-9);
    }

    #[test]
    fn a_sessions_calls_are_looked_up_by_its_index() {
        let db = db();
        let plan: Vec<String> = db
            .prepare("EXPLAIN QUERY PLAN SELECT * FROM calls c JOIN sessions s ON s.id = c.session WHERE c.session = (SELECT id FROM sessions WHERE key = ?1)")
            .unwrap()
            .query_map(["k"], |r| r.get::<_, String>(3))
            .unwrap()
            .flatten()
            .collect();
        assert!(plan.iter().any(|p| p.contains("calls_session")), "{plan:?}");
    }

    #[test]
    fn extra_usage_that_falls_starts_a_new_period() {
        let db = db();
        let now = now_ms();
        let mut plan = account("claude");
        plan.monthly = None;
        note_extra_in(&db, "claude", now - 3000, 40.0, None, "USD").unwrap();
        note_extra_in(&db, "claude", now - 2000, 2.0, None, "USD").unwrap();
        let r = report_in(&db, &Config { accounts: vec![plan], ..Default::default() }, 1, None, now).unwrap();
        assert!((r.paying[0].extra - 42.0).abs() < 1e-9);
    }

    #[test]
    fn records_are_read_again_once_for_subagents_calls_as_if_new() {
        let db = in_memory();
        // A rollout read to its end, on its priority tier by then, and a database's rows.
        cursor_put(&db, CURSOR_TOKENS, "/r/rollout.jsonl", 900, 900, 5, "{\"fast\":true,\"total\":4200}").unwrap();
        cursor_put(&db, CURSOR_TOKENS, "opencode:opencode#rows", 77, 0, 0, "{}").unwrap();
        // A turns cursor must not be touched when resetting token cursors.
        cursor_put(&db, CURSOR_TURNS, "/r/rollout.jsonl", 500, 900, 5, "{}").unwrap();
        reread_for_subagents(&db).unwrap();
        let row = |reader: &str, path: &str| {
            let c = cursor_get(&db, reader, path).unwrap().unwrap();
            (c.offset as i64, c.size as i64, c.state)
        };
        // From its start, with nothing carried over from where it ended: its early calls aren't
        // read as fast, nor its first skipped for a total already seen.
        assert_eq!(row(CURSOR_TOKENS, "/r/rollout.jsonl"), (0, 0, "{}".into()));
        assert_eq!(file_row(&db, "/r/rollout.jsonl").unwrap().unwrap().state, TokenState::default());
        assert_eq!(row(CURSOR_TOKENS, "opencode:opencode#rows").0, 0, "a database's calls are asked for again from the first");
        assert_eq!(row(CURSOR_TURNS, "/r/rollout.jsonl").0, 500, "turns cursor stays untouched");
        // Only once.
        cursor_put(&db, CURSOR_TOKENS, "/r/rollout.jsonl", 900, 900, 5, "{}").unwrap();
        reread_for_subagents(&db).unwrap();
        assert_eq!(row(CURSOR_TOKENS, "/r/rollout.jsonl").0, 900);
    }

    #[test]
    fn migrate_file_cursors_preserves_legacy_files_and_turn_files() {
        let mut db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE files (path TEXT PRIMARY KEY, offset INTEGER NOT NULL, size INTEGER NOT NULL, mtime INTEGER NOT NULL, state TEXT NOT NULL DEFAULT '{}');
             CREATE TABLE turn_files (path TEXT PRIMARY KEY, offset INTEGER NOT NULL, size INTEGER NOT NULL, mtime INTEGER NOT NULL, state TEXT NOT NULL DEFAULT '{}');
             INSERT INTO files VALUES ('/a.jsonl', 120, 200, 9, '{\"fast\":true}');
             INSERT INTO turn_files VALUES ('/a.jsonl', 80, 200, 9, '{\"session\":\"s1\"}');",
        )
        .unwrap();
        db.execute_batch(SCHEMA).unwrap();
        migrate_file_cursors(&mut db).unwrap();
        let tok = cursor_get(&db, CURSOR_TOKENS, "/a.jsonl").unwrap().unwrap();
        let trn = cursor_get(&db, CURSOR_TURNS, "/a.jsonl").unwrap().unwrap();
        assert_eq!((tok.offset, tok.size, tok.mtime, tok.state.as_str()), (120, 200, 9, "{\"fast\":true}"));
        assert_eq!((trn.offset, trn.size, trn.mtime, trn.state.as_str()), (80, 200, 9, "{\"session\":\"s1\"}"));
        // Legacy tables are gone and re-running migration is a no-op.
        migrate_file_cursors(&mut db).unwrap();
        let legacy: i64 = db
            .query_row("SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name IN ('files', 'turn_files')", [], |r| r.get(0))
            .unwrap();
        assert_eq!(legacy, 0);
    }

    #[test]
    fn migrate_file_cursors_serializes_concurrent_connections_on_upgrade() {
        use std::sync::{Arc, Barrier};

        let seed_legacy = |path: &Path| {
            let db = Connection::open(path).unwrap();
            db.pragma_update(None, "journal_mode", "WAL").unwrap();
            db.execute_batch(
                "CREATE TABLE files (path TEXT PRIMARY KEY, offset INTEGER NOT NULL, size INTEGER NOT NULL, mtime INTEGER NOT NULL, state TEXT NOT NULL DEFAULT '{}');
                 CREATE TABLE turn_files (path TEXT PRIMARY KEY, offset INTEGER NOT NULL, size INTEGER NOT NULL, mtime INTEGER NOT NULL, state TEXT NOT NULL DEFAULT '{}');
                 INSERT INTO files VALUES ('/tok.jsonl', 120, 200, 9, '{\"fast\":true}');
                 INSERT INTO turn_files VALUES ('/trn.jsonl', 80, 200, 9, '{\"session\":\"s1\"}');",
            )
            .unwrap();
        };

        // Deterministic race: both connections pass the outer existence probe before either enters
        // `BEGIN IMMEDIATE`, then serialize inside the transaction without failing on `DROP TABLE`.
        let dir = crate::fixtures::scratch("ledger-migrate-race");
        let path1 = dir.join("deterministic.db");
        seed_legacy(&path1);
        let setup = Connection::open(&path1).unwrap();
        setup.execute_batch(SCHEMA).unwrap();
        drop(setup);

        let barrier = Arc::new(Barrier::new(2));
        let handles: Vec<_> = (0..2)
            .map(|_| {
                let (p, b) = (path1.clone(), Arc::clone(&barrier));
                std::thread::spawn(move || {
                    let mut db = Connection::open(&p).unwrap();
                    db.busy_timeout(Duration::from_secs(10)).unwrap();
                    migrate_file_cursors_with(&mut db, || {
                        b.wait();
                    })
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap().unwrap();
        }
        let check = Connection::open(&path1).unwrap();
        let tok = cursor_get(&check, CURSOR_TOKENS, "/tok.jsonl").unwrap().unwrap();
        let trn = cursor_get(&check, CURSOR_TURNS, "/trn.jsonl").unwrap().unwrap();
        assert_eq!((tok.offset, tok.state.as_str()), (120, "{\"fast\":true}"));
        assert_eq!((trn.offset, trn.state.as_str()), (80, "{\"session\":\"s1\"}"));

        // Full `open(&path)` concurrency from two threads upgrading the same legacy ledger.
        let path2 = dir.join("open-race.db");
        seed_legacy(&path2);
        let open_barrier = Arc::new(Barrier::new(2));
        let openers: Vec<_> = (0..2)
            .map(|_| {
                let (p, b) = (path2.clone(), Arc::clone(&open_barrier));
                std::thread::spawn(move || {
                    b.wait();
                    open(&p)
                })
            })
            .collect();
        let mut conns = Vec::new();
        for h in openers {
            conns.push(h.join().unwrap().unwrap());
        }
        let tok2 = cursor_get(&conns[0], CURSOR_TOKENS, "/tok.jsonl").unwrap().unwrap();
        let trn2 = cursor_get(&conns[1], CURSOR_TURNS, "/trn.jsonl").unwrap().unwrap();
        assert_eq!((tok2.offset, tok2.size, tok2.state.as_str()), (120, 200, "{\"fast\":true}"));
        assert_eq!((trn2.offset, trn2.size, trn2.state.as_str()), (80, 200, "{\"session\":\"s1\"}"));
    }

    #[test]
    fn read_file_resets_stale_token_state_when_file_shrinks_before_or_after_metadata() {
        let dir = crate::fixtures::scratch("ledger-truncation-reset");
        let file = dir.join("rollout.jsonl");
        let db = db();
        let a = account("codex");
        let tf = TokenFile::new(file.clone(), "codex:codex:leaf".into());
        let no_model = |_: &Path| None;
        let parse = |line: &[u8], st: &mut TokenState| {
            let text = std::str::from_utf8(line).ok()?.trim();
            if text == "fast" {
                st.tier = Tier::Fast;
                return None;
            }
            if let Some(parent) = text.strip_prefix("parent ") {
                st.parent = parent.to_string();
                return None;
            }
            if let Some(rest) = text.strip_prefix("call ") {
                let mut parts = rest.split_whitespace();
                let id = parts.next()?.to_string();
                let total: u64 = parts.next()?.parse().ok()?;
                if total != 0 && total == st.total {
                    return None;
                }
                st.total = total;
                return Some(TokenUse {
                    id,
                    at: now_ms(),
                    session: st.owner(),
                    model: "m".into(),
                    input: total,
                    tier: st.tier,
                    sub: !st.parent.is_empty(),
                    ..Default::default()
                });
            }
            None
        };

        // Pass 1: rollout sets fast=true, parent=oldroot, total=500, and grows past 200 bytes.
        let pad = format!("# {}\n", "x".repeat(200));
        std::fs::write(&file, format!("fast\nparent oldroot\ncall c1 500\n{pad}")).unwrap();
        read_file(&db, &a, "codex", &tf, &parse, &no_model).unwrap();

        // Pass 2 (mid-open race): file first grows so `file.metadata()` sees size >= offset, then
        // truncates in-place before `tail_file` checks length so `TailEvent::Reset` fires.
        std::fs::write(&file, format!("fast\nparent oldroot\ncall c1 500\n{pad}# more\n")).unwrap();
        let replacement = "call c2 500\n";
        read_file_with(&db, &a, "codex", &tf, &parse, &no_model, || {
            std::fs::write(&file, replacement).unwrap();
        })
        .unwrap();

        // c2 must NOT be dropped by stale total=500, nor inherit stale fast=true or parent=oldroot.
        let c2: (String, i64, i64) = db
            .query_row("SELECT s.key, c.fast, c.sub FROM calls c JOIN sessions s ON s.id = c.session WHERE c.id = ?1", [row_id("codex", "c2")], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap();
        assert_eq!(c2, ("codex:codex:leaf".into(), 0, 0));
        let cursor = file_row(&db, &file.to_string_lossy()).unwrap().unwrap();
        assert_eq!((cursor.offset, cursor.size, cursor.state.tier, cursor.state.parent.as_str()), (replacement.len() as u64, replacement.len() as u64, Tier::Standard, ""));

        // Pass 3 (truncation observed before tail_file): first append `fast` and `parent` past
        // the saved offset so they actually populate cursor state and `parents`, then replace with
        // a shorter file and assert the pre-check resets both.
        std::fs::write(&file, format!("{replacement}fast\nparent oldroot\n{pad}")).unwrap();
        read_file(&db, &a, "codex", &tf, &parse, &no_model).unwrap();
        let cursor = file_row(&db, &file.to_string_lossy()).unwrap().unwrap();
        assert_eq!((cursor.state.tier, cursor.state.parent.as_str()), (Tier::Fast, "oldroot"));
        let parent_rows: i64 = db
            .query_row("SELECT count(*) FROM parents WHERE key = ?1", ["codex:codex:leaf"], |r| r.get(0))
            .unwrap();
        assert_eq!(parent_rows, 1);
        let shorter = "call c3 500\n";
        std::fs::write(&file, shorter).unwrap();
        read_file(&db, &a, "codex", &tf, &parse, &no_model).unwrap();
        let c3: (String, i64, i64) = db
            .query_row("SELECT s.key, c.fast, c.sub FROM calls c JOIN sessions s ON s.id = c.session WHERE c.id = ?1", [row_id("codex", "c3")], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap();
        assert_eq!(c3, ("codex:codex:leaf".into(), 0, 0));
        let parent_rows: i64 = db
            .query_row("SELECT count(*) FROM parents WHERE key = ?1", ["codex:codex:leaf"], |r| r.get(0))
            .unwrap();
        assert_eq!(parent_rows, 0);
        let cursor = file_row(&db, &file.to_string_lossy()).unwrap().unwrap();
        assert_eq!((cursor.offset, cursor.size, cursor.state.tier, cursor.state.parent.as_str()), (shorter.len() as u64, shorter.len() as u64, Tier::Standard, ""));
    }

    #[test]
    fn calls_fast_stores_tier_codes_0_1_2_and_remains_readable_by_older_builds() {
        let db = db();
        let a = AccountCfg { harness: "codex".into(), ..account("codex") };
        let now = now_ms();
        let make = |id: &str, input: u64, tier: Tier| TokenUse {
            model: "gpt-6.2-astra".into(),
            tier,
            ..call(id, "codex:codex:t1", now, input, 0)
        };
        put_uses(
            &db,
            &a,
            "codex",
            &[
                make("std", 100_000, Tier::Standard),
                make("fast", 100_000, Tier::Fast),
                make("uf", 100_000, Tier::Ultrafast),
                make("uf_long", 300_000, Tier::Ultrafast),
            ],
        )
        .unwrap();

        let code = |id: &str| db.query_row("SELECT fast FROM calls WHERE id = ?1", [row_id("codex", id)], |r| r.get::<_, i64>(0)).unwrap();
        assert_eq!((code("std"), code("fast"), code("uf"), code("uf_long")), (0, 1, 2, 2));

        // Re-reading a call at a lower tier (e.g. by an older build or another copy) keeps 2 via max().
        put_uses(&db, &a, "codex", &[make("uf", 100_000, Tier::Fast), make("uf", 100_000, Tier::Standard)]).unwrap();
        assert_eq!(code("uf"), 2);

        // An older build reads `calls.fast` as `r.get::<_, i64>(5)? != 0`: a 2 succeeds without
        // error and is read as fast (true), never failing or dropping the row.
        let older_fast: Vec<(i64, bool)> = db
            .prepare("SELECT c.fast, c.fast != 0 FROM calls c GROUP BY c.fast ORDER BY c.fast")
            .unwrap()
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(0)? != 0)))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();
        assert_eq!(older_fast, vec![(0, false), (1, true), (2, true)]);

        // Current build prices each tier separately: gpt-6.2-astra short 100k input = $0.80 + $1.60 + $2.40,
        // plus long (>272k) 300k input on Ultrafast = 0.3 * $48 = $14.40.
        let expected = 0.1 * (8.0 + 16.0 + 24.0) + 0.3 * 48.0;
        let cfg = Config { accounts: vec![a], ..Default::default() };
        let r = report_in(&db, &cfg, 1, None, now).unwrap();
        assert!((r.total.api - expected).abs() < 1e-9, "{} != {expected}", r.total.api);
        let s = session_in(&db, &cfg, "codex:codex:t1").unwrap();
        assert!((s.total.api - expected).abs() < 1e-9, "{} != {expected}", s.total.api);
    }

    #[test]
    fn cursors_saved_with_legacy_fast_bool_and_ultrafast_tier_both_work() {
        let dir = crate::fixtures::scratch("ledger-cursor-tier");
        let db = db();
        let a = AccountCfg { harness: "codex".into(), ..account("codex") };
        let no_model = |_: &Path| None;
        let parse = |line: &[u8], st: &mut TokenState| {
            let text = std::str::from_utf8(line).ok()?.trim();
            if text == "ultrafast" {
                st.tier = Tier::Ultrafast;
                return None;
            }
            if let Some(id) = text.strip_prefix("call ") {
                return Some(TokenUse { id: id.into(), at: now_ms(), session: st.owner(), model: st.model.clone(), input: 1_000_000, tier: st.tier, ..Default::default() });
            }
            None
        };

        // 1. A cursor saved by an older build with `"fast": true` (and `"fast": false`) deserializes
        // cleanly and resumes with Tier::Fast so appended calls get calls.fast == 1.
        let legacy_file = dir.join("legacy.jsonl");
        let prefix = "prior line\n";
        std::fs::write(&legacy_file, format!("{prefix}call after_legacy\n")).unwrap();
        cursor_put(
            &db,
            CURSOR_TOKENS,
            &legacy_file.to_string_lossy(),
            prefix.len() as i64,
            prefix.len() as i64,
            0,
            r#"{"folder":"/work/app","model":"gpt-6.2-astra","fast":true,"total":100,"parent":"","reading":1}"#,
        )
        .unwrap();
        let row = file_row(&db, &legacy_file.to_string_lossy()).unwrap().unwrap();
        assert_eq!((row.state.tier, row.state.model.as_str(), row.state.total, row.state.reading), (Tier::Fast, "gpt-6.2-astra", 100, 1));
        cursor_put(&db, CURSOR_TOKENS, "/legacy-false.jsonl", 10, 10, 0, r#"{"fast":false}"#).unwrap();
        assert_eq!(file_row(&db, "/legacy-false.jsonl").unwrap().unwrap().state.tier, Tier::Standard);

        let tf = TokenFile { path: legacy_file.clone(), session: "codex:codex:legacy".into(), reading: 1, ..Default::default() };
        read_file(&db, &a, "codex", &tf, &parse, &no_model).unwrap();
        let fast_code: i64 = db.query_row("SELECT fast FROM calls WHERE id = ?1", [row_id("codex", "after_legacy")], |r| r.get(0)).unwrap();
        assert_eq!(fast_code, 1);

        // 2. A cursor saved on Ultrafast resumes as Tier::Ultrafast, and an older build's struct
        // (with `fast: bool` and no `tier` field) still parses it without losing cursor state.
        let uf_file = dir.join("uf.jsonl");
        std::fs::write(&uf_file, "ultrafast\ncall uf1\n").unwrap();
        let uf_tf = TokenFile { path: uf_file.clone(), session: "codex:codex:uf".into(), folder: "/work/app".into(), reading: 1, ..Default::default() };
        read_file(&db, &a, "codex", &uf_tf, &parse, &no_model).unwrap();
        let raw_state = cursor_get(&db, CURSOR_TOKENS, &uf_file.to_string_lossy()).unwrap().unwrap().state;

        #[derive(Deserialize, PartialEq, Debug)]
        struct OlderTokenState {
            #[serde(default)]
            folder: String,
            #[serde(default)]
            model: String,
            #[serde(default)]
            fast: bool,
            #[serde(default)]
            total: u64,
            #[serde(default)]
            parent: String,
            #[serde(default)]
            reading: u32,
        }
        let older: OlderTokenState = serde_json::from_str(&raw_state).expect("older build must parse Ultrafast cursor");
        assert_eq!((older.fast, older.folder.as_str(), older.reading), (true, "/work/app", 1));

        // Appending another call resumes on Tier::Ultrafast (calls.fast == 2).
        std::fs::write(&uf_file, "ultrafast\ncall uf1\ncall uf2\n").unwrap();
        read_file(&db, &a, "codex", &uf_tf, &parse, &no_model).unwrap();
        let uf2: i64 = db.query_row("SELECT fast FROM calls WHERE id = ?1", [row_id("codex", "uf2")], |r| r.get(0)).unwrap();
        assert_eq!(uf2, 2);

        // 3. An unknown future tier name with `"fast": true` falls back to Tier::Fast without
        // wiping the rest of the cursor state.
        cursor_put(&db, CURSOR_TOKENS, "/future.jsonl", 50, 50, 0, r#"{"folder":"/work/app","fast":true,"tier":"hyper","reading":1}"#).unwrap();
        let future = file_row(&db, "/future.jsonl").unwrap().unwrap().state;
        assert_eq!((future.tier, future.folder.as_str(), future.reading), (Tier::Fast, "/work/app", 1));
    }

    #[test]
    fn a_file_is_read_on_from_where_it_stopped_and_again_when_written_anew() {
        let dir = std::env::temp_dir().join(format!("codealong-ledger-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("t.jsonl");
        std::fs::write(&file, "1\n2\n").unwrap();
        let db = db();
        let a = account("claude");
        let parse = |line: &[u8], st: &mut TokenState| {
            let n: u64 = std::str::from_utf8(line).ok()?.trim().parse().ok()?;
            Some(TokenUse { id: n.to_string(), at: now_ms(), session: st.session.clone(), model: "m".into(), input: n, ..Default::default() })
        };
        let tf = TokenFile::new(file.clone(), "k".into());
        let no_model = |_: &Path| None;
        read_file(&db, &a, "t", &tf, &parse, &no_model).unwrap();
        // A line still being written isn't read until it ends.
        std::fs::write(&file, "1\n2\n3\n4").unwrap();
        read_file(&db, &a, "t", &tf, &parse, &no_model).unwrap();
        let n: i64 = db.query_row("SELECT count(*) FROM calls", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 3);
        std::fs::write(&file, "9\n").unwrap();
        read_file(&db, &a, "t", &tf, &parse, &no_model).unwrap();
        let n: i64 = db.query_row("SELECT count(*) FROM calls", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 4);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A transaction that looks something up before it writes (a call's session, up its parents)
    /// holds the write lock from its start. Were it taken at the first write, another process's
    /// write in between would turn this one away at once as "database is locked".
    #[test]
    fn a_transaction_that_reads_before_it_writes_keeps_other_writers_out_from_its_start() {
        let dir = std::env::temp_dir().join(format!("codealong-ledger-immediate-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("ledger.sqlite");
        let (ours, theirs) = (open(&path).unwrap(), open(&path).unwrap());
        theirs.busy_timeout(Duration::ZERO).unwrap();

        let tx = ours.unchecked_transaction().unwrap();
        assert_eq!(meta(&tx, "seen").unwrap(), None);
        assert!(set_meta(&theirs, "other", "1").is_err(), "another connection wrote inside a transaction under way");
        set_meta(&tx, "seen", "1").unwrap();
        tx.commit().unwrap();

        set_meta(&theirs, "other", "1").unwrap();
        assert_eq!((meta(&ours, "seen").unwrap().as_deref(), meta(&ours, "other").unwrap().as_deref()), (Some("1"), Some("1")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_subagents_subagent_counts_for_the_session_at_the_root() {
        let dir = std::env::temp_dir().join(format!("codealong-ledger-tree-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = db();
        let a = account("codex");
        // Each file's first line names its parent, the rest are calls.
        let parse = |line: &[u8], st: &mut TokenState| {
            let text = std::str::from_utf8(line).ok()?.trim().to_string();
            if let Some(parent) = text.strip_prefix("parent ") {
                st.parent = parent.to_string();
                return None;
            }
            Some(TokenUse { id: text, at: now_ms(), session: st.owner(), model: "m".into(), input: 1, ..Default::default() })
        };
        let no_model = |_: &Path| None;
        for (name, body) in [("child", "parent root\nc1\n"), ("grandchild", "parent child\ng1\ng2\n")] {
            let file = dir.join(name);
            std::fs::write(&file, body).unwrap();
            let tf = TokenFile::new(file, format!("codex:codex:{name}"));
            read_file(&db, &a, "codex", &tf, &parse, &no_model).unwrap();
        }
        let owners: Vec<String> = db.prepare("SELECT DISTINCT s.key FROM calls c JOIN sessions s ON s.id = c.session").unwrap().query_map([], |r| r.get(0)).unwrap().flatten().collect();
        assert_eq!(owners, ["codex:codex:root"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn calls_read_before_a_record_named_its_parent_go_to_its_root_when_its_read_again() {
        let dir = std::env::temp_dir().join(format!("codealong-ledger-late-parent-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = db();
        let a = account("codex");
        let parse = |line: &[u8], st: &mut TokenState| {
            let text = std::str::from_utf8(line).ok()?.trim().to_string();
            if let Some(parent) = text.strip_prefix("parent ") {
                st.parent = parent.to_string();
                return None;
            }
            Some(TokenUse { id: text, at: 2000, session: st.owner(), model: "m".into(), input: 1, sub: !st.parent.is_empty(), ..Default::default() })
        };
        let no_model = |_: &Path| None;
        // The thread's turn you began, which its review's calls were made in.
        let thread = session_row(&db, "codex:codex:thread", "codex", "/work/atlas").unwrap();
        db.execute("INSERT INTO turns (session, at, source, kind) VALUES (?1, 1000, 'you', 'prompt')", [thread]).unwrap();
        let file = dir.join("review");
        std::fs::write(&file, "r1\nr2\n").unwrap();
        let tf = TokenFile::new(file.clone(), "codex:codex:review".into());
        read_file(&db, &a, "codex", &tf, &parse, &no_model).unwrap();
        let calls = || -> Vec<(String, i64, Option<String>)> {
            db.prepare("SELECT s.key, c.sub, t.source FROM calls c JOIN sessions s ON s.id = c.session LEFT JOIN turns t ON t.id = c.turn ORDER BY c.id")
                .unwrap()
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
                .unwrap()
                .flatten()
                .collect()
        };
        assert_eq!(calls(), vec![("codex:codex:review".into(), 0, None); 2], "read as its own while its record names no parent");
        // A reading that finds its parent reads it again from its start: the file's parent line
        // stands for what that reading finds.
        std::fs::write(&file, "parent thread\nr1\nr2\n").unwrap();
        let tf = TokenFile { reading: 1, ..tf };
        read_file(&db, &a, "codex", &tf, &parse, &no_model).unwrap();
        assert_eq!(calls(), vec![("codex:codex:thread".into(), 1, Some("you".into())); 2], "its thread's, as a subagent's, in the turn they were made in");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn seeded_folder_and_parent_and_lazy_fallback_model_fill_a_files_calls() {
        let dir = std::env::temp_dir().join(format!("codealong-ledger-seed-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("c.jsonl");
        std::fs::write(&file, "1\n2\n").unwrap();
        let db = db();
        let a = AccountCfg { harness: "antigravity".into(), ..account("antigravity") };
        let tf = TokenFile { path: file.clone(), session: "antigravity:antigravity:sub".into(), folder: "/work/repo".into(), parent: "root".into(), reading: 0 };
        let parse = |line: &[u8], st: &mut TokenState| {
            let n: u64 = std::str::from_utf8(line).ok()?.trim().parse().ok()?;
            Some(TokenUse { id: format!("s:{n}"), at: now_ms(), session: st.owner(), folder: st.folder.clone(), model: st.model.clone(), input: n, sub: !st.parent.is_empty(), ..Default::default() })
        };
        let calls = std::cell::Cell::new(0usize);
        let fallback = |_: &Path| {
            calls.set(calls.get() + 1);
            Some("gemini-4-neon-high".into())
        };
        read_file(&db, &a, "antigravity", &tf, &parse, &fallback).unwrap();
        assert_eq!(calls.get(), 1);
        // Appending a new line reuses the saved model without asking the companion DB again.
        std::fs::write(&file, "1\n2\n3\n").unwrap();
        read_file(&db, &a, "antigravity", &tf, &parse, &fallback).unwrap();
        assert_eq!(calls.get(), 1);
        let row: (String, String, String, i64) = db
            .query_row("SELECT s.key, s.folder, c.model, sum(c.sub) FROM calls c JOIN sessions s ON s.id = c.session", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .unwrap();
        assert_eq!(row, ("antigravity:antigravity:root".into(), "/work/repo".into(), "gemini-4-neon-high".into(), 3));

        // A failed lookup falls back to the harness tag without saving it into state.model, so a
        // later read retries and resolves the real model.
        let file2 = dir.join("c2.jsonl");
        std::fs::write(&file2, "10\n").unwrap();
        let tf2 = TokenFile::new(file2.clone(), "antigravity:antigravity:c2".into());
        read_file(&db, &a, "antigravity", &tf2, &parse, &|_| None).unwrap();
        assert_eq!(file_row(&db, &file2.to_string_lossy()).unwrap().unwrap().state.model, "");
        std::fs::write(&file2, "10\n20\n").unwrap();
        read_file(&db, &a, "antigravity", &tf2, &parse, &|_| Some("gemini-4-neon-high".into())).unwrap();
        let models: Vec<String> = db
            .prepare("SELECT c.model FROM calls c JOIN sessions s ON s.id = c.session WHERE s.key = 'antigravity:antigravity:c2' ORDER BY c.input")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .flatten()
            .collect();
        assert_eq!(models, ["antigravity", "gemini-4-neon-high"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn days_step_over_months_and_leap_years() {
        assert_eq!(next_day("2026-10-31"), "2026-11-01");
        assert_eq!(next_day("2026-12-31"), "2027-01-01");
        assert_eq!(next_day("2028-02-28"), "2028-02-29");
        assert_eq!(next_day("2026-02-28"), "2026-03-01");
    }

    #[test]
    fn decision_requests_are_summed_by_day_feature_and_model_and_priced_by_their_provider() {
        let db = db();
        let now = now_ms();
        let jev = |at: i64, feature: &str, input: u64| JevUse { at, feature: feature.into(), provider: "typesafe".into(), model: "jev-1.14.0".into(), tokens: crate::decisions::Tokens { input, output: 20, ..Default::default() } };
        assert_eq!(jev_report_in(&db, 7, now).unwrap().since, None);
        put_jev(&db, &jev(now - 40 * DAY_MS, "sessions", 9_999)).unwrap();
        put_jev(&db, &jev(now - 3 * DAY_MS, "quick_panel", 36_000)).unwrap();
        put_jev(&db, &jev(now - 3 * DAY_MS, "quick_panel", 34_000)).unwrap();
        put_jev(&db, &jev(now - 1_000, "sessions", 2_500)).unwrap();

        let r = jev_report_in(&db, 7, now).unwrap();
        let today: String = db.query_row("SELECT date('now', 'localtime')", [], |r| r.get(0)).unwrap();
        assert_eq!((r.days.len(), r.days.last().map(|d| d.day.as_str())), (7, Some(today.as_str())));
        let sum = |feature: &str| r.days.iter().filter_map(|d| d.features.get(feature)).fold(JevUsed::default(), |a, u| JevUsed { requests: a.requests + u.requests, tokens: a.tokens + u.tokens, cost: a.cost + u.cost });
        let quick = sum("quick_panel");
        assert_eq!((quick.requests, quick.tokens), (2, 70_000));
        assert!((quick.cost - 70_000.0 * 0.042 / 1e6).abs() < 1e-12);
        // The request before the report's days isn't in it, but says since when there are any.
        assert_eq!((sum("sessions").requests, sum("sessions").tokens), (1, 2_500));
        assert_eq!(r.since, Some(now - 40 * DAY_MS));
        // Another provider's at its own prices, by model as well as by feature; a row from before
        // providers were kept is TypeSafe's.
        let luna = JevUse { provider: "openai".into(), model: "gpt-6-luna".into(), tokens: crate::decisions::Tokens { input: 10_000, cached: 4_000, cache_write: 0, output: 30 }, ..jev(now - 1_000, "sessions", 0) };
        put_jev(&db, &luna).unwrap();
        db.execute("INSERT INTO jev (at, feature, model, input, output) VALUES (?1, 'todos', 'jev-1.13.0', 1000000, 0)", [now - 1_000]).unwrap();
        let r = jev_report_in(&db, 7, now).unwrap();
        let today = r.days.last().unwrap();
        let luna = &today.models["openai:gpt-6-luna"];
        assert_eq!((luna.requests, luna.tokens), (1, 10_000));
        assert!((luna.cost - (6_000.0 * 0.10 + 4_000.0 * 0.01) / 1e6).abs() < 1e-12, "{}", luna.cost);
        assert!((today.models["typesafe:jev-1.13.0"].cost - 0.042).abs() < 1e-12);
        assert_eq!((today.features["sessions"].requests, today.features["sessions"].tokens), (2, 12_500));
    }

    /// The thread reading the records in held the lock for longer than `open` waits (2026-12-23),
    /// and a request to a decision model wasn't counted.
    #[test]
    fn a_request_to_jev_waits_out_a_longer_write_than_others_do() {
        let path = crate::fixtures::scratch("ledger-jev-waits").join("ledger.sqlite");
        let waits = |db: &Connection| db.query_row("PRAGMA busy_timeout", [], |r| r.get::<_, i64>(0)).unwrap();
        assert_eq!(waits(&open_for_jev(&path).unwrap()), JEV_WAIT.as_millis() as i64);
        assert!(JEV_WAIT.as_millis() as i64 > waits(&open(&path).unwrap()));
    }

    #[test]
    fn a_ledger_that_wouldnt_open_is_tried_again_with_the_next_request_to_jev() {
        let u = JevUse { at: now_ms(), feature: "sessions".into(), provider: "typesafe".into(), model: "jev-1.14.0".into(), tokens: crate::decisions::Tokens { input: 2_500, output: 20, ..Default::default() } };
        let mut open = None;
        let problem = keep_jev(&mut open, &u, || anyhow::bail!("disk full"));
        assert!(problem.is_some_and(|p| p.contains("disk full")), "says why");
        assert!(open.is_none());
        assert_eq!(keep_jev(&mut open, &u, || Ok(db())), None);
        assert_eq!(keep_jev(&mut open, &u, || panic!("opened again")), None);
        let kept: i64 = open.unwrap().query_row("SELECT count(*) FROM jev", [], |r| r.get(0)).unwrap();
        assert_eq!(kept, 2);
    }
}
