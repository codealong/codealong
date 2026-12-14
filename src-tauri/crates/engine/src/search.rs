//! Searching what was said in sessions: your prompts and the agents' replies, for sessions
//! active in the last `[search] days`. Tool calls, their output and compaction summaries stay
//! out; they're most of a transcript's bytes and would match nearly anything.
//!
//! The engine reads only each transcript's head and tail, so the text is gathered here, in an
//! index of its own. Transcripts and rollouts only grow at the end, so each file is read whole
//! once and after that from where the last read stopped. A background thread builds the index
//! after launch (`spawn_warmer`), newest files first; a search catches up only files it has
//! already read, so it never waits on a first read. What it read is kept for the next server
//! (saved.rs): the warmer's first pass takes it back and reads only what was written since.

mod saved;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};

use crate::config::AccountCfg;
use crate::harness;
use crate::model::Harness;
use crate::util::{now_ms, DAY_MS};

/// A message longer than this is cut: a paste can be hundreds of kilobytes.
const MAX_TEXT: usize = 32 * 1024;
/// How long a list of files stands before a search lists them again.
const RELIST_EVERY: Duration = Duration::from_secs(20);
/// How many bytes before where a file was read to tell it's still the same file (`mark_at`).
const MARK: u64 = 1024;
/// How old the saved index may get while the index changes (`Store::save_if_due`). It's saved
/// as the server ends or becomes a new build too, but not when it's ended without a word (a
/// crash, launchd's SIGTERM at logout): the next server then reads again what was written in
/// at most this long, where it would read every record without it. Each save writes the whole
/// index, so not every minute.
const SAVE_EVERY: Duration = Duration::from_secs(30 * 60);

/// What a search asks of the index: the accounts, and how many days back.
#[derive(Clone, PartialEq, Default)]
pub struct Scope {
    pub accounts: Vec<AccountCfg>,
    pub days: u32,
}

#[derive(Clone)]
struct Entry {
    at: i64,
    you: bool,
    text: String,
    /// `text` lowercased with its runs of whitespace made single spaces, for matching words and
    /// the phrase they make.
    lower: String,
}

impl Entry {
    fn new(at: i64, you: bool, mut text: String) -> Entry {
        if text.len() > MAX_TEXT {
            let mut cut = MAX_TEXT;
            while !text.is_char_boundary(cut) {
                cut -= 1;
            }
            text.truncate(cut);
        }
        let lower = text.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
        Entry { at, you, text, lower }
    }
}

/// Shared immutable text of one session file (a transcript, a rollout), stored as append-only
/// entry chunks so incremental appends share earlier entries and strings without copying them.
#[derive(Clone)]
struct FileText {
    key: String,
    chunks: Vec<Arc<[Entry]>>,
}

impl FileText {
    fn new(key: String) -> Self {
        FileText { key, chunks: Vec::new() }
    }

    fn entries(&self) -> impl Iterator<Item = &Entry> + Clone {
        self.chunks.iter().flat_map(|c| c.iter())
    }

    fn last(&self) -> Option<&Entry> {
        self.chunks.last().and_then(|c| c.last())
    }
}

/// Writer-side tracking for an indexed file: keeps `offset` and `harness` outside the shared
/// `Arc<FileText>` so tool-call-only appends advance `offset` in place without cloning `FileText`.
struct FileState {
    harness: Harness,
    offset: u64,
    /// Which file was read (`os::files::id`, of which `catch_up` compares the inode, since the
    /// device is numbered anew as the Mac starts), when it had last been written then (`written`),
    /// and its bytes before `offset` (`mark_at`): a file at the path that isn't that one, one written
    /// since without growing (a secret scrubbed from it, say), or one whose bytes there changed is
    /// read again from the start (`catch_up`).
    id: Option<(u64, u64)>,
    modified: Option<i64>,
    mark: [u8; 32],
    text: Arc<FileText>,
}

impl FileState {
    fn new(key: String, harness: Harness) -> Self {
        FileState { harness, offset: 0, id: None, modified: None, mark: [0; 32], text: Arc::new(FileText::new(key)) }
    }

    /// Whether the file, as `meta` has it now, may hold more or other than what was read: longer
    /// or shorter, or written since without either.
    fn behind(&self, meta: &std::fs::Metadata) -> bool {
        meta.len() != self.offset || self.modified.is_some_and(|m| written(meta) != Some(m))
    }
}

/// Writer-side cursor and per-session shared snapshots for one account whose harness keeps
/// messages in a database (`Adapter::said`).
#[derive(Default)]
struct AccountRows {
    /// The newest write read, so the next read takes only later ones.
    after: i64,
    /// Session key → immutable shared snapshot of that session's messages.
    sessions: HashMap<String, Arc<SessionRows>>,
}

/// One database-backed session's messages, sharing unchanged `Entry` values via `Arc`.
#[derive(Clone)]
struct SessionRows {
    key: String,
    msgs: HashMap<String, Arc<Entry>>,
}

/// Immutable point-in-time search snapshot shared across concurrent readers with zero I/O or
/// writer-lock contention. Individual unchanged segments are shared via `Arc`.
#[derive(Default)]
struct Snapshot {
    days: u32,
    ready: bool,
    files: Vec<Arc<FileText>>,
    rows: Vec<Arc<SessionRows>>,
}

#[derive(Default)]
struct Index {
    scope: Scope,
    files: HashMap<PathBuf, FileState>,
    rows: HashMap<String, AccountRows>,
    listed: Vec<(PathBuf, String, Harness)>,
    listed_at: Option<Instant>,
    /// At least one `catch_up_rows` pass has completed for the current scope.
    rows_ready: bool,
    /// Every listed file has been read once and the initial database rows pass has completed.
    ready: bool,
    /// The warmer has begun taking back the saved index for this scope (saved.rs), and hasn't
    /// finished that pass: a save before then would leave out what it hasn't taken back yet.
    saved_looked: bool,
    saved_waiting: bool,
}

/// Single-writer ingestion state paired with a lock-free reader `Snapshot` slot.
#[derive(Default)]
struct Store {
    writer: Mutex<Index>,
    snapshot: RwLock<Arc<Snapshot>>,
    /// Where the index is kept between servers (saved.rs); none for a test's own store.
    saved: Option<PathBuf>,
    /// The last save, held through the next one so two never cross.
    saves: Mutex<Saves>,
}

#[derive(Default)]
struct Saves {
    /// When the saved index was written, by this server or the one before it.
    at: Option<i64>,
    /// What the index held then (`Index::held`): one that hasn't changed isn't saved again.
    held: Option<(usize, u64)>,
}

impl Store {
    fn current(&self) -> Arc<Snapshot> {
        self.snapshot.read().map(|s| Arc::clone(&s)).unwrap_or_default()
    }

    /// Publishes `snap` to readers; callers must hold `self.writer` so snapshots always land in
    /// writer order (lock order is strictly `writer -> snapshot`, and the replaced snapshot drops
    /// outside the `snapshot` write lock).
    fn publish(&self, snap: Arc<Snapshot>) {
        let _old = match self.snapshot.write() {
            Ok(mut slot) => std::mem::replace(&mut *slot, snap),
            Err(poisoned) => std::mem::replace(&mut *poisoned.into_inner(), snap),
        };
    }

    fn configure(&self, scope: Scope) -> bool {
        let mut ix = self.writer.lock().unwrap_or_else(|e| e.into_inner());
        let changed = ix.rescope(scope);
        self.publish(ix.snapshot());
        changed
    }

    /// Reads every file not read yet, one at a time, publishing immutable snapshots as files land
    /// so concurrent readers never block on disk or SQLite I/O.
    fn warm(&self) {
        self.warm_with(|| {});
    }

    /// `warm`, and how many bytes of the records it read. The first pass for a scope starts each
    /// file from what the saved index has of it, if it's still the same file (`catch_up`).
    fn warm_with(&self, before_rows: impl FnOnce()) -> u64 {
        let (pending, look): (Vec<(PathBuf, String, Harness)>, bool) = {
            let mut ix = self.writer.lock().unwrap_or_else(|e| e.into_inner());
            ix.relist(true);
            self.publish(ix.snapshot());
            let look = self.saved.is_some() && ix.scope.days > 0 && !std::mem::replace(&mut ix.saved_looked, true);
            ix.saved_waiting |= look;
            (ix.listed.iter().filter(|(p, _, _)| !ix.files.contains_key(p)).cloned().collect(), look)
        };
        let t = Instant::now();
        let mut kept = if look { self.take_saved() } else { HashMap::new() };
        if look && kept.is_empty() {
            // Nothing to take back, so nothing a save now would leave out.
            self.writer.lock().unwrap_or_else(|e| e.into_inner()).saved_waiting = false;
        }
        let loaded = t.elapsed();
        let (mut read, mut taken) = (0u64, 0usize);
        for (path, key, harness) in pending {
            // Read outside the writer lock, then insert and publish: readers never wait on I/O.
            let mut file = kept.remove(&path).filter(|k| k.key == key).map_or_else(|| FileState::new(key, harness), |k| k.into_state(harness));
            let n = catch_up(&path, &mut file);
            read += n;
            // Less than all of it: the rest was the saved index's.
            taken += usize::from(n < file.offset);
            let mut ix = self.writer.lock().unwrap_or_else(|e| e.into_inner());
            if ix.listed.iter().any(|(p, _, _)| *p == path) {
                ix.files.entry(path).or_insert(file);
            }
            self.publish(ix.snapshot());
        }
        let file_count = {
            let mut ix = self.writer.lock().unwrap_or_else(|e| e.into_inner());
            before_rows();
            ix.catch_up_rows();
            ix.saved_waiting = false;
            self.publish(ix.snapshot());
            ix.files.len()
        };
        let from_saved = if look { format!(", {taken} of them from the saved index, read in {loaded:?}") } else { String::new() };
        crate::perf::log(&format!("search index: read {} MB in {:?}, {} files{from_saved}", read / (1024 * 1024), t.elapsed(), file_count));
        read
    }

    /// What the last server saved of the index, by path.
    fn take_saved(&self) -> HashMap<PathBuf, saved::Kept> {
        let Some(at) = &self.saved else { return HashMap::new() };
        let mut saves = self.saves.lock().unwrap_or_else(|e| e.into_inner());
        // Under `saves`, so no save of this server's is under way.
        saved::clear_leftovers(at);
        let Some((saved_at, files)) = saved::load(at) else { return HashMap::new() };
        saves.at = Some(saved_at);
        files.into_iter().map(|k| (k.path(), k)).collect()
    }

    /// Saves the index for the next server when it has changed since the last save and `due`
    /// says to, given when that was. How many bytes and files it saved; none when it didn't.
    fn save_when(&self, due: impl FnOnce(Option<i64>) -> bool) -> Option<anyhow::Result<(u64, usize)>> {
        let at = self.saved.as_ref()?;
        let mut saves = self.saves.lock().unwrap_or_else(|e| e.into_inner());
        let (files, held) = {
            let ix = self.writer.lock().unwrap_or_else(|e| e.into_inner());
            if ix.scope.days == 0 && ix.listed_at.is_some() {
                // Search is off: nothing that was said is kept, a save cut short neither.
                let _ = std::fs::remove_file(at);
                saved::clear_leftovers(at);
                *saves = Saves::default();
                return None;
            }
            if !ix.saved_looked || ix.saved_waiting {
                return None;
            }
            let held = ix.held();
            if saves.held == Some(held) || !due(saves.at) {
                return None;
            }
            (ix.kept(), held)
        };
        let now = now_ms();
        let saved = saved::save(at, now, &files).map(|bytes| (bytes, files.len()));
        if saved.is_ok() {
            *saves = Saves { at: Some(now), held: Some(held) };
        }
        Some(saved)
    }

    /// Saves the index when it has changed and the saved one is `SAVE_EVERY` old.
    fn save_if_due(&self) {
        let t = Instant::now();
        let now = now_ms();
        said_saved(self.save_when(|at| at.is_none_or(|at| now - at >= SAVE_EVERY.as_millis() as i64)), t.elapsed());
    }

    /// Refreshes already-indexed files and DB rows if no writer is currently ingesting; never
    /// blocks readers behind an active warmer or another reader's refresh.
    fn try_refresh(&self) {
        self.try_refresh_with(|| {});
    }

    fn try_refresh_with(&self, before_publish: impl FnOnce()) {
        let Ok(mut ix) = self.writer.try_lock() else { return };
        if ix.scope.days == 0 {
            return;
        }
        ix.read_new();
        let snap = ix.snapshot();
        before_publish();
        self.publish(snap);
    }

    fn find(&self, words: &[String], limit: usize) -> Found {
        self.find_where(words, limit, |_| true)
    }

    fn find_where(&self, words: &[String], limit: usize, wanted: impl Fn(&str) -> bool) -> Found {
        self.try_refresh();
        let snap = self.current();
        if snap.days == 0 {
            return Found { hits: Vec::new(), building: false, off: true };
        }
        let hits = snap.search(words, limit, now_ms(), wanted);
        Found { hits, building: !snap.ready, off: false }
    }

    fn related(&self, text: &str, limit: usize, wanted: impl Fn(&str) -> bool) -> Vec<Related> {
        let words = keywords(text);
        if words.is_empty() {
            return Vec::new();
        }
        self.try_refresh();
        let snap = self.current();
        if snap.days == 0 {
            return Vec::new();
        }
        snap.related(&words, limit, now_ms(), wanted)
    }
}

pub use codealong_peer::api::{Found, Hit};

fn store() -> &'static Store {
    static STORE: OnceLock<Store> = OnceLock::new();
    // Tests keep their saved indexes in folders of their own.
    STORE.get_or_init(|| Store { saved: (!crate::os::in_tests()).then(saved::path), ..Store::default() })
}

fn warmer() -> &'static Mutex<Option<Sender<()>>> {
    static WARMER: OnceLock<Mutex<Option<Sender<()>>>> = OnceLock::new();
    WARMER.get_or_init(|| Mutex::new(None))
}

/// Sets the accounts and days to search; a change starts the index over. The engine calls it
/// whenever config.toml loads.
pub fn configure(scope: Scope) {
    let changed = store().configure(scope);
    if changed {
        if let Some(tx) = warmer().lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            let _ = tx.send(());
        }
    }
}

/// Builds the index in the background, at low priority, after `delay` (the engine's first
/// scan and git have the Mac then), and again whenever `configure` changes what to search.
pub fn spawn_warmer(delay: Duration) {
    let (tx, rx) = channel::<()>();
    *warmer().lock().unwrap_or_else(|e| e.into_inner()) = Some(tx);
    std::thread::spawn(move || {
        crate::os::system::utility_thread();
        std::thread::sleep(delay);
        loop {
            warm();
            store().save_if_due();
            // Caught up; wait for a new scope, or look for new files now and then.
            match rx.recv_timeout(Duration::from_secs(60)) {
                Ok(()) | Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(_) => break,
            }
            while rx.try_recv().is_ok() {}
        }
    });
}

/// Reads every file not read yet, one at a time, letting searches in between.
fn warm() {
    store().warm();
}

/// Saves the index for the next server while `meanwhile` runs, for a server about to end or
/// become a new build (the apps quitting first), then waits up to `within` more for the save. One
/// cut short leaves the saved index as it was, and the next server reads what it lacks.
pub fn saved_while<T>(within: Duration, meanwhile: impl FnOnce() -> T) -> T {
    let (tx, rx) = channel();
    let saving = std::thread::Builder::new().name("codealong-search-save".into()).spawn(move || {
        let t = Instant::now();
        let saved = store().save_when(|_| true);
        let _ = tx.send((saved, t.elapsed()));
    });
    let out = meanwhile();
    if saving.is_ok() {
        match rx.recv_timeout(within) {
            Ok((saved, took)) => said_saved(saved, took),
            Err(_) => eprintln!("The search index wasn't saved in time; the next server reads what the last save left out."),
        }
    }
    out
}

/// Puts a save of the index in the perf log, or why it failed in the server's log.
fn said_saved(saved: Option<anyhow::Result<(u64, usize)>>, took: Duration) {
    match saved {
        Some(Ok((bytes, files))) => crate::perf::log(&format!("search index: saved {} MB, {files} files, in {took:?}", bytes / (1024 * 1024))),
        Some(Err(e)) => eprintln!("Couldn't save the search index: {e}"),
        None => {}
    }
}

/// Searches the index as it stands, after reading what's been added to files already read (if no
/// writer is already ingesting). Never blocks on a concurrent warmer or ingestion pass.
pub fn find(words: &[String], limit: usize) -> Found {
    store().find(words, limit)
}

/// Like `find`, restricting candidate sessions to those `wanted` accepts before truncating to `limit`.
pub fn find_where(words: &[String], limit: usize, wanted: impl Fn(&str) -> bool) -> Found {
    store().find_where(words, limit, wanted)
}

/// A session whose prompts and replies share words with something typed, for Jev to weigh where
/// it goes (route.rs).
#[derive(Debug, Clone, PartialEq)]
pub struct Related {
    pub key: String,
    /// The words its best messages share, as `keywords` has them.
    pub shared: Vec<String>,
    /// Its messages that share the most, the best first: whether you wrote it, and a line around
    /// the words.
    pub lines: Vec<(bool, String)>,
}

/// The sessions `wanted` takes whose messages share the most telling of `text`'s words
/// (`keywords`), at most `limit` of them. Unlike `find`, a message needn't have every word: what's
/// typed to route is a sentence, and few messages have all of its words. Each message is weighed
/// on its own, since a long conversation has nearly every word somewhere in it.
pub fn related(text: &str, limit: usize, wanted: impl Fn(&str) -> bool) -> Vec<Related> {
    store().related(text, limit, wanted)
}

/// The most of a text's words `related` searches by, the first ones: a message's are bits of a `u32`
/// (`words_in`).
const KEYWORDS: usize = 16;

/// Words that say nothing of what a message is about. Shorter words are left out anyway.
const COMMON: &[&str] = &[
    "about", "after", "again", "all", "also", "and", "any", "are", "aren", "before", "been", "being", "both", "but", "can", "could", "did", "didn", "does", "doesn", "doing", "don", "done", "each", "for", "from", "get", "got", "had", "has", "have", "here", "how", "into", "isn", "it's", "its", "just", "let", "lets", "like", "make", "more", "most", "need", "not", "now", "one", "only", "other", "our", "out", "over", "please", "should", "some", "still", "such", "sure", "than", "that", "the", "their", "them", "then", "there", "these", "they", "thing", "things", "this", "those", "too", "use", "very", "want", "was", "wasn", "way", "were", "what", "when", "where", "which", "who", "why", "will", "with", "won", "would", "yet", "you", "your",
];

/// The words of `text` that may say what it's about, for `related`: in lower case, of three
/// letters or more and none of `COMMON`, each cut to what its other forms start with (`stem`),
/// once, at most `KEYWORDS`. Attachments are left out. Words split as route.rs splits them to
/// find a repo's name, so `spark-infra` stays one.
pub fn keywords(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for w in crate::attachments::without(text).split(|c: char| !(c.is_alphanumeric() || matches!(c, '-' | '_' | '.'))) {
        let w = w.trim_matches(|c| matches!(c, '-' | '_' | '.')).to_lowercase();
        if w.chars().count() < 3 || COMMON.contains(&w.as_str()) {
            continue;
        }
        let w = stem(&w).to_string();
        if !out.contains(&w) {
            out.push(w);
        }
        if out.len() == KEYWORDS {
            break;
        }
    }
    out
}

/// A word without the ending its other forms don't share, where four letters or more are left:
/// `wraps` finds "wrapping", `killed` finds "kills", `messages` finds "message".
fn stem(w: &str) -> &str {
    ["ing", "es", "ed", "s"].iter().filter_map(|end| w.strip_suffix(end)).find(|s| s.chars().count() >= 4).unwrap_or(w)
}

/// Which of the words `ac` looks for start a word of `text`, as bits: "retry" is in "retrying",
/// not in "pretty".
fn words_in(text: &str, ac: &aho_corasick::AhoCorasick) -> u32 {
    let mut found = 0;
    for m in ac.find_overlapping_iter(text) {
        // A match of one UTF-8 string in another starts on a character.
        if !text[..m.start()].chars().next_back().is_some_and(char::is_alphanumeric) {
            found |= 1 << m.pattern().as_usize();
        }
    }
    found
}

/// The most messages of a session `related` gives, and how many messages a word may be in, as a
/// share of them, and still tell which is meant: of 40,000 messages here (2026-10-22), "say",
/// "since" and "last" were each in 7 to 9%, "schedule", "watch" and "hide" in 1 to 4%.
const RELATED_LINES: usize = 2;
const TELLING_SHARE: usize = 20;

/// Default hit cap for quick-panel and cross-device searches.
pub const TYPED_LIMIT: usize = 200;

/// Hit cap for CLI `sessions` and legacy socket `Request::Search` queries, which apply
/// `--project`/`--account`/`--archived` filters after transcript hits return.
pub const CLI_LIMIT: usize = 1000;

/// What a window, the CLI, or another device finds for the words it typed: tidied (`tidy`),
/// at most `limit` sessions (`TYPED_LIMIT` when omitted), and timed in the perf log.
pub fn typed(words: &[String], limit: Option<usize>) -> Found {
    typed_where(words, limit, |_| true)
}

/// Like `typed`, filtering candidate sessions with `wanted` before truncating to `limit` so
/// boundary-protected hits cannot crowd out permitted ones.
pub fn typed_where(words: &[String], limit: Option<usize>, wanted: impl Fn(&str) -> bool) -> Found {
    let words = tidy(words);
    let t = Instant::now();
    let found = find_where(&words, limit.unwrap_or(TYPED_LIMIT), wanted);
    if crate::perf::enabled() {
        crate::perf::log(&format!("search: {} words, {} sessions in {} ms", words.len(), found.hits.len(), t.elapsed().as_millis()));
    }
    found
}

/// Seeds the process-global search store with synthetic session rows for isolated subprocess tests.
#[cfg(test)]
pub(crate) fn seed_for_tests(sessions: impl IntoIterator<Item = (String, i64, String)>) {
    let store = store();
    let mut ix = store.writer.lock().unwrap_or_else(|e| e.into_inner());
    *ix = Index { scope: Scope { accounts: Vec::new(), days: 14 }, listed_at: Some(Instant::now()), rows_ready: true, ready: true, ..Index::default() };
    let account = ix.rows.entry("test".into()).or_default();
    for (i, (key, at, text)) in sessions.into_iter().enumerate() {
        let mut msgs = HashMap::new();
        msgs.insert(format!("m{i}"), Arc::new(Entry::new(at, true, text)));
        account.sessions.insert(key.clone(), Arc::new(SessionRows { key, msgs }));
    }
    store.publish(ix.snapshot());
}

/// Words as typed, made ready to search by: trimmed, in lower case, the empty ones gone.
pub fn tidy(words: &[String]) -> Vec<String> {
    words.iter().map(|w| w.trim().to_lowercase()).filter(|w| !w.is_empty()).collect()
}

/// Builds the whole index now and searches it: for the command, when the app isn't running.
pub fn find_now(scope: Scope, words: &[String], limit: usize) -> Found {
    build_now(scope);
    find(words, limit)
}

/// Like `find_now`, filtering candidate sessions with `wanted` before truncating to `limit`.
pub fn find_now_where(scope: Scope, words: &[String], limit: usize, wanted: impl Fn(&str) -> bool) -> Found {
    build_now(scope);
    find_where(words, limit, wanted)
}

/// Builds the whole index now, as the app does in the background: for a check of what's searched
/// without the app.
pub fn build_now(scope: Scope) {
    configure(scope);
    warm();
}

impl Index {
    /// Captures an immutable snapshot by cloning `Arc` pointers to each file and per-session row
    /// segment.
    fn snapshot(&self) -> Arc<Snapshot> {
        Arc::new(Snapshot {
            days: self.scope.days,
            ready: self.ready,
            files: self.files.values().map(|f| Arc::clone(&f.text)).collect(),
            rows: self.rows.values().flat_map(|a| a.sessions.values().cloned()).collect(),
        })
    }

    /// The files read so far, for saving: the ones `catch_up` can tell again.
    fn kept(&self) -> Vec<saved::Keep> {
        let kept = |(path, f): (&PathBuf, &FileState)| Some(saved::Keep { path: path.clone(), id: f.id?, modified: f.modified, offset: f.offset, mark: f.mark, text: Arc::clone(&f.text) });
        self.files.iter().filter(|(_, f)| f.offset > 0).filter_map(kept).collect()
    }

    /// What the index holds, enough to tell it has changed: how many files, read how far.
    fn held(&self) -> (usize, u64) {
        (self.files.len(), self.files.values().map(|f| f.offset).sum())
    }

    fn update_ready(&mut self) {
        self.ready = (self.scope.days == 0 || self.rows_ready)
            && self.listed.iter().all(|(p, _, _)| self.files.contains_key(p));
    }

    /// Searches `scope` from now on, and starts over unless it's what this one searched: the same
    /// accounts in another order (the usage bar's chips, dragged) keep everything read. Whether it
    /// started over.
    fn rescope(&mut self, scope: Scope) -> bool {
        if self.scope.days == scope.days && crate::config::same_accounts(&self.scope.accounts, &scope.accounts) {
            self.scope = scope;
            return false;
        }
        *self = Index { scope, ..Index::default() };
        true
    }

    /// Lists the records in scope that are files (`Adapter::search_files`), unless the list is
    /// fresh. Files that fell out of scope are dropped.
    fn relist(&mut self, force: bool) {
        if !force && self.listed_at.is_some_and(|t| t.elapsed() < RELIST_EVERY) {
            return;
        }
        self.listed_at = Some(Instant::now());
        let since = now_ms() - self.scope.days as i64 * DAY_MS;
        let mut listed: Vec<(PathBuf, String, Harness, i64)> = Vec::new();
        if self.scope.days > 0 {
            for a in &self.scope.accounts {
                let Some(adapter) = harness::of(a) else { continue };
                listed.extend(adapter.search_files(a, since).into_iter().map(|(p, key, m)| (p, key, adapter.harness(), m)));
            }
        }
        // The newest first, so the warmer reads what you're likeliest to look for first.
        listed.sort_by(|a, b| b.3.cmp(&a.3));
        self.listed = listed.into_iter().map(|(p, k, harness, _)| (p, k, harness)).collect();
        let keep: std::collections::HashSet<&PathBuf> = self.listed.iter().map(|(p, _, _)| p).collect();
        self.files.retain(|p, _| keep.contains(p));
        self.update_ready();
    }

    /// Lists the files again when that's due, and reads what's been added to the ones read
    /// already and to the rows. Unchanged files and tool-call-only appends share existing
    /// `Arc<FileText>` segments; prose appends add a new chunk without copying prior entries.
    fn read_new(&mut self) {
        self.relist(false);
        let known: Vec<PathBuf> = self.listed.iter().map(|(p, _, _)| p.clone()).filter(|p| self.files.contains_key(p)).collect();
        for p in known {
            let changed = self.files.get(&p).is_some_and(|f| std::fs::metadata(&p).is_ok_and(|m| f.behind(&m)));
            if changed {
                if let Some(f) = self.files.get_mut(&p) {
                    catch_up(&p, f);
                }
            }
        }
        self.catch_up_rows();
    }

    /// Reads what was said since the last read where messages are rows (`Adapter::said`).
    /// Only modified sessions clone their message-id map, while untouched sessions and entries
    /// stay shared via `Arc`.
    fn catch_up_rows(&mut self) {
        if self.scope.days > 0 {
            let since = now_ms() - self.scope.days as i64 * DAY_MS;
            for a in self.scope.accounts.clone() {
                let Some(adapter) = harness::of(&a) else { continue };
                let after = self.rows.get(&a.name).map_or(0, |t| t.after);
                let said = adapter.said(&a, since, after);
                if said.is_empty() {
                    continue;
                }
                let account = self.rows.entry(a.name.clone()).or_default();
                for m in said {
                    account.after = account.after.max(m.updated);
                    let key = crate::model::Session::key_for(adapter.harness(), &a.name, &m.session);
                    let session = account
                        .sessions
                        .entry(key.clone())
                        .or_insert_with(|| Arc::new(SessionRows { key, msgs: HashMap::new() }));
                    Arc::make_mut(session).msgs.insert(m.id, Arc::new(Entry::new(m.at, m.you, m.text)));
                }
            }
            self.rows_ready = true;
        }
        self.update_ready();
    }

    #[cfg(test)]
    fn search(&self, words: &[String], limit: usize, now: i64) -> Vec<Hit> {
        self.snapshot().search(words, limit, now, |_| true)
    }

    #[cfg(test)]
    fn related(&self, words: &[String], limit: usize, now: i64, wanted: impl Fn(&str) -> bool) -> Vec<Related> {
        self.snapshot().related(words, limit, now, wanted)
    }
}

impl Snapshot {
    /// The sessions whose messages have every word, at most `limit` of them: the ones the windows
    /// rank first (`kept_first`), so a common word's hundreds of old mentions don't push out the
    /// session that said it an hour ago.
    fn search(&self, words: &[String], limit: usize, now: i64, wanted: impl Fn(&str) -> bool) -> Vec<Hit> {
        if words.is_empty() {
            return Vec::new();
        }
        let mut hits: Vec<(f64, Hit)> = Vec::new();
        for f in &self.files {
            if !wanted(&f.key) {
                continue;
            }
            if let Some(h) = hit(&f.key, f.entries(), words) {
                hits.push((kept_first(h.score, f.entries().map(|e| e.at).max().unwrap_or(0), now), h));
            }
        }
        for s in &self.rows {
            if !wanted(&s.key) {
                continue;
            }
            if let Some(h) = hit(&s.key, s.msgs.values().map(Arc::as_ref), words) {
                hits.push((kept_first(h.score, s.msgs.values().map(|e| e.at).max().unwrap_or(0), now), h));
            }
        }
        hits.sort_by(|(a, x), (b, y)| a.total_cmp(b).then(y.at.cmp(&x.at)).then_with(|| x.key.cmp(&y.key)));
        hits.truncate(limit);
        hits.into_iter().map(|(_, h)| h).collect()
    }

    /// The sessions whose messages share the most telling of `words`, at most `limit`. A word
    /// counts by how rare it is among all the messages, `ln(messages / messages with it)²`, so a
    /// rare word outweighs a few common ones, and not at all in more than a `TELLING_SHARE`th of
    /// them; a message by the words it has, less the
    /// longer it is (a long one has more words of every kind), and only with two telling words, or
    /// every one when there are fewer. A session counts its best message and half its next, the
    /// latest first among equals. Only sessions `wanted` takes are ranked, so others can't crowd
    /// them out, but every message counts toward how rare a word is.
    fn related(&self, words: &[String], limit: usize, now: i64, wanted: impl Fn(&str) -> bool) -> Vec<Related> {
        let Ok(ac) = aho_corasick::AhoCorasick::new(words) else { return Vec::new() };
        let sessions: Vec<(&str, Vec<&Entry>)> = self
            .files
            .iter()
            .map(|f| (f.key.as_str(), f.entries().collect()))
            .chain(self.rows.iter().map(|s| (s.key.as_str(), s.msgs.values().map(Arc::as_ref).collect())))
            .collect();
        let has: Vec<Vec<u32>> = sessions.iter().map(|(_, msgs)| msgs.iter().map(|e| words_in(&e.lower, &ac)).collect()).collect();
        let n: usize = has.iter().map(Vec::len).sum();
        let weight: Vec<f64> = (0..words.len())
            .map(|w| {
                let with = has.iter().flatten().filter(|m| *m & (1 << w) != 0).count();
                if with == 0 || with * TELLING_SHARE > n.max(2 * TELLING_SHARE) {
                    0.0
                } else {
                    (n as f64 / with as f64).ln().max(0.1).powi(2)
                }
            })
            .collect();
        let telling: u32 = (0..words.len()).filter(|w| weight[*w] > 0.0).fold(0, |m, w| m | 1 << w);
        if telling == 0 {
            return Vec::new();
        }
        let enough = telling.count_ones().min(2);
        let mean = sessions.iter().flat_map(|(_, msgs)| msgs.iter().map(|e| e.lower.len())).sum::<usize>() as f64 / n.max(1) as f64;
        let bits = |m: u32| (0..words.len()).filter(move |w| m & (1 << w) != 0);
        // Each session's messages with enough telling words, the best first.
        let mut found: Vec<(f64, i64, usize, Vec<(f64, &Entry, u32)>)> = sessions
            .iter()
            .enumerate()
            .filter(|(_, (key, _))| wanted(key))
            .filter_map(|(i, (_, msgs))| {
                let mut best: Vec<(f64, &Entry, u32)> = msgs
                    .iter()
                    .zip(&has[i])
                    .filter(|(_, m)| (**m & telling).count_ones() >= enough)
                    .map(|(e, m)| (bits(m & telling).map(|w| weight[w]).sum::<f64>() / (1.0 + e.lower.len() as f64 / mean.max(1.0)).sqrt(), *e, m & telling))
                    .collect();
                if best.is_empty() {
                    return None;
                }
                best.sort_by(|a, b| b.0.total_cmp(&a.0).then(b.1.at.cmp(&a.1.at)));
                let score = best[0].0 + best.get(1).map_or(0.0, |b| b.0 / 2.0);
                let latest = msgs.iter().map(|e| e.at).max().unwrap_or(0).min(now);
                best.truncate(RELATED_LINES * 2);
                Some((score, latest, i, best))
            })
            .collect();
        found.sort_by(|a, b| b.0.total_cmp(&a.0).then(b.1.cmp(&a.1)).then_with(|| sessions[a.2].0.cmp(sessions[b.2].0)));
        found.truncate(limit);
        found
            .into_iter()
            .map(|(_, _, i, best)| {
                let mut lines: Vec<(bool, String)> = Vec::new();
                let mut shared = 0;
                for (_, e, m) in best {
                    let line = snippet(&e.text, &bits(m).map(|w| words[w].clone()).collect::<Vec<_>>());
                    if !lines.iter().any(|(_, l)| *l == line) {
                        lines.push((e.you, line));
                        shared |= m;
                    }
                    if lines.len() == RELATED_LINES {
                        break;
                    }
                }
                Related { key: sessions[i].0.to_string(), shared: bits(shared).map(|w| words[w].clone()).collect(), lines }
            })
            .collect()
    }
}

/// The session's hit when every word is somewhere in what was said: the message that matched
/// best, the latest among equals.
fn hit<'a>(key: &str, entries: impl Iterator<Item = &'a Entry> + Clone, words: &[String]) -> Option<Hit> {
    if !words.iter().all(|w| entries.clone().any(|e| has_word(&e.lower, w, words.len()))) {
        return None;
    }
    let (score, _, best) = entries.map(|e| (match_score(e, words), words.iter().filter(|w| has_word(&e.lower, w, words.len())).count(), e)).max_by_key(|(s, n, e)| (*s, *n, e.at))?;
    Some(Hit { key: key.to_string(), snippet: snippet(&best.text, words), you: best.you, at: best.at, score })
}

/// Where the windows rank a session found by what was said in it, the lowest first, as the quick
/// panel weighs it (src/quick.ts `searchCost`): how many times its age has doubled, in hours since
/// its last message, and a quarter of a doubling more for each point its best line (`score`)
/// is short of `BEST_SCORE`. The panel counts the age from the session's last activity, which its
/// last message seldom trails by much.
fn kept_first(score: u8, latest: i64, now: i64) -> f64 {
    const HOUR_MS: f64 = 60.0 * 60.0 * 1000.0;
    f64::from(BEST_SCORE - score.min(BEST_SCORE)) / 4.0 + (1.0 + (now - latest).max(0) as f64 / HOUR_MS).log2()
}

/// What `match_score` gives at best: the words as typed, by you.
const BEST_SCORE: u8 = 7;

/// How well one message matches: the words as typed, in order, beat all of them apart, which
/// beat only some; and where a message has them all, what you wrote beats what the agent did.
/// Among messages with only some, the latest stands for the session.
fn match_score(e: &Entry, words: &[String]) -> u8 {
    let short = |w: &String| w.chars().count() <= 2;
    let level = if words.len() > 1 && has_edged(&e.lower, &words.join(" "), short(&words[0]), short(&words[words.len() - 1])) {
        3
    } else if words.iter().all(|w| has_word(&e.lower, w, words.len())) {
        2
    } else if words.iter().any(|w| has_word(&e.lower, w, words.len())) {
        1
    } else {
        0
    };
    level * 2 + u8::from(e.you && level >= 2)
}

/// Whether `text` has `word`. Among other words, a word of one or two letters counts only
/// whole ("class c" shouldn't match every message with a c in it); alone it's a search as you
/// type and matches anywhere. The same rule as `wordAt` in src/quick.ts.
pub fn has_word(text: &str, word: &str, of: usize) -> bool {
    let whole = of > 1 && word.chars().count() <= 2;
    has_edged(text, word, whole, whole)
}

/// Whether `text` has `needle`, starting a word when `start` and ending one when `end`.
fn has_edged(text: &str, needle: &str, start: bool, end: bool) -> bool {
    if !start && !end {
        return text.contains(needle);
    }
    let edge = |c: Option<char>| !c.is_some_and(char::is_alphanumeric);
    text.match_indices(needle).any(|(i, _)| (!start || edge(text[..i].chars().next_back())) && (!end || edge(text[i + needle.len()..].chars().next())))
}

/// One line of `text` around the first of `words` in it, with an ellipsis where it's cut.
pub fn snippet(text: &str, words: &[String]) -> String {
    const BEFORE: usize = 40;
    const LEN: usize = 160;
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ").replace("**", "");
    let lower = line.to_lowercase();
    // Lowercasing can change a string's length (rarely, outside ASCII); then positions in one
    // don't hold in the other, and the line starts from the top.
    let at = if lower.len() == line.len() { words.iter().filter_map(|w| lower.find(w.as_str())).min().unwrap_or(0) } else { 0 };
    let chars: Vec<(usize, char)> = line.char_indices().collect();
    let at_char = chars.iter().position(|(i, _)| *i >= at).unwrap_or(0);
    let mut start = at_char.saturating_sub(BEFORE);
    // Start on a word, unless that goes back to the beginning anyway.
    if start > 0 {
        while start < at_char && chars[start - 1].1 != ' ' {
            start += 1;
        }
    }
    let end = (start + LEN).min(chars.len());
    let body: String = chars[start..end].iter().map(|(_, c)| c).collect();
    format!("{}{}{}", if start > 0 { "…" } else { "" }, body.trim(), if end < chars.len() { "…" } else { "" })
}

/// Reads a file from where the last read stopped to its last complete line. Returns how many
/// bytes it read. A file that got shorter is read again from the top. Lines longer than
/// `tailer::MAX_LINE_BYTES` (16 MiB, matching `transcript::LINE_MAX`) are skipped in chunks
/// without buffering them whole.
fn catch_up(path: &Path, f: &mut FileState) -> u64 {
    catch_up_capped(path, f, crate::tailer::MAX_LINE_BYTES)
}

fn catch_up_capped(path: &Path, f: &mut FileState, cap: usize) -> u64 {
    let Ok(file) = std::fs::File::open(path) else { return 0 };
    let Ok(meta) = file.metadata() else { return 0 };
    let id = crate::os::files::id(&file);
    // Another file at the path (one written anew and moved there), this one written over without
    // growing, or written over before where the read stopped: what was read of it isn't what's
    // there now. Another file is told by its inode alone, not its device: a volume's device number
    // is given as it mounts, and one Mac's home volume was 16777233 before a restart and 16777231
    // after, so every part a saved index took back was read again from the start (6.8 GB for
    // 1,676 of 1,677 files, 65 s, 2026-12-13).
    let other = matches!((f.id, id), (Some(was), Some(is)) if was.1 != is.1);
    let rewritten = meta.len() == f.offset && f.modified.is_some_and(|m| written(&meta) != Some(m));
    if f.offset > 0 && (other || rewritten || mark_at(&file, f.offset) != Some(f.mark)) {
        *f = FileState::new(f.text.key.clone(), f.harness);
    }
    let Ok(probe) = file.try_clone() else { return 0 };
    let before = f.offset;
    let read = catch_up_with(f, meta.len(), |start, on_event| crate::tailer::tail_file(file, start, cap, on_event));
    if f.offset != before || f.id != id {
        f.id = id;
        f.mark = mark_at(&probe, f.offset).unwrap_or_default();
        // After the read: what was written while it read is at or before `offset`, or makes the
        // file longer than it.
        f.modified = probe.metadata().ok().and_then(|m| written(&m));
    }
    read
}

/// When a file was last written, in nanoseconds.
fn written(meta: &std::fs::Metadata) -> Option<i64> {
    Some(meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos() as i64)
}

/// A digest of a file's last `MARK` bytes before `offset` (fewer near its start), or none if it's
/// shorter. A digest, not the bytes, which are often a tool's output: the saved index keeps that
/// out as the index does.
fn mark_at(mut file: &std::fs::File, offset: u64) -> Option<[u8; 32]> {
    use sha2::{Digest, Sha256};
    use std::io::{Read, Seek, SeekFrom};
    let n = offset.min(MARK);
    file.seek(SeekFrom::Start(offset - n)).ok()?;
    let mut mark = vec![0; n as usize];
    file.read_exact(&mut mark).ok()?;
    Some(Sha256::digest(&mark).into())
}

fn catch_up_with(
    f: &mut FileState,
    len: u64,
    tail: impl FnOnce(u64, &mut dyn FnMut(crate::tailer::TailEvent<'_>)) -> std::io::Result<crate::tailer::TailResult>,
) -> u64 {
    if len == f.offset {
        return 0;
    }
    let harness = f.harness;
    let mut new_entries: Vec<Entry> = Vec::new();
    let mut prev_last = f.text.last();
    let Ok(tailed) = tail(f.offset, &mut |ev| match ev {
        crate::tailer::TailEvent::Reset => {
            prev_last = None;
            new_entries.clear();
        }
        crate::tailer::TailEvent::Line(buf) => {
            if let Some(e) = entry_of(buf, harness) {
                let last = new_entries.last().or(prev_last);
                // Newer Codex versions record a message as an event and as an item.
                if last.is_some_and(|l| l.you == e.you && l.text == e.text) {
                    return;
                }
                new_entries.push(e);
            }
        }
    }) else {
        return 0;
    };
    f.offset = tailed.offset;
    if tailed.reset {
        let mut fresh = FileText::new(f.text.key.clone());
        if !new_entries.is_empty() {
            fresh.chunks.push(Arc::from(new_entries));
        }
        f.text = Arc::new(fresh);
    } else if !new_entries.is_empty() {
        Arc::make_mut(&mut f.text).chunks.push(Arc::from(new_entries));
    }
    tailed.read
}

/// The prose on one line of a harness's record, if it has any (`Adapter::prose`).
fn entry_of(line: &[u8], harness: Harness) -> Option<Entry> {
    harness::adapter(harness).prose(line).map(|(at, you, text)| Entry::new(at, you, text))
}

#[cfg(test)]
mod tests {


    use super::*;

    fn words(s: &str) -> Vec<String> {
        s.split_whitespace().map(str::to_lowercase).collect()
    }

    fn file_state(key: &str, entries: Vec<Entry>) -> FileState {
        let mut text = FileText::new(key.into());
        if !entries.is_empty() {
            text.chunks.push(Arc::from(entries));
        }
        FileState { text: Arc::new(text), ..FileState::new(key.into(), Harness::Claude) }
    }

    fn test_account(name: &str, harness: &str, home: String) -> AccountCfg {
        AccountCfg { name: name.into(), harness: harness.into(), home, command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None }
    }

    fn init_opencode_db(dir: &Path) -> rusqlite::Connection {
        let conn = rusqlite::Connection::open(dir.join("opencode.db")).unwrap();
        conn.execute_batch(
            "CREATE TABLE session_v2 (id TEXT PRIMARY KEY, parent_id TEXT, fork_session_id TEXT, time_created INTEGER, time_updated INTEGER);
             CREATE TABLE session_message (id TEXT PRIMARY KEY, session_id TEXT, type TEXT, time_created INTEGER, time_updated INTEGER, data TEXT);",
        )
        .unwrap();
        conn
    }

    #[test]
    fn reads_prompts_and_replies_but_not_tools() {
        let dir = crate::fixtures::scratch("search");
        let path = dir.join("s.jsonl");
        let lines = [
            r#"{"type":"user","timestamp":"2026-09-24T10:00:00Z","origin":{"kind":"human"},"message":{"role":"user","content":"Fix the webhook retries"}}"#,
            r#"{"type":"assistant","timestamp":"2026-09-24T10:00:05Z","message":{"role":"assistant","content":[{"type":"text","text":"The retry loop lives in stripe.ts."},{"type":"tool_use","id":"t1","name":"Bash","input":{"command":"grep zebra"}}]}}"#,
            r#"{"type":"user","timestamp":"2026-09-24T10:00:06Z","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","content":"zebra everywhere"}]}}"#,
            r#"{"type":"user","timestamp":"2026-09-24T10:01:00Z","origin":{"kind":"task-notification"},"message":{"role":"user","content":"giraffe finished"}}"#,
            r#"{"type":"user","timestamp":"2026-09-24T10:02:00Z","isCompactSummary":true,"message":{"role":"user","content":"okapi summary"}}"#,
        ];
        // The last line isn't finished yet.
        std::fs::write(&path, format!("{}\n{}", lines.join("\n"), r#"{"type":"assistant","message":{"content":[{"type":"text","text":"half"#)).unwrap();
        let mut f = FileState::new("claude:claude:s".into(), Harness::Claude);
        catch_up(&path, &mut f);
        assert_eq!(f.text.entries().map(|e| (e.you, e.text.as_str())).collect::<Vec<_>>(), vec![(true, "Fix the webhook retries"), (false, "The retry loop lives in stripe.ts.")]);
        for w in ["zebra", "giraffe", "okapi", "half"] {
            assert!(hit(&f.text.key, f.text.entries(), &words(w)).is_none(), "{w} shouldn't match");
        }
        let h = hit(&f.text.key, f.text.entries(), &words("webhook stripe")).unwrap();
        assert_eq!(h.snippet, "The retry loop lives in stripe.ts.");

        // The rest of the line arrives, then more: only the new bytes are read.
        let more = r#"{"type":"assistant","timestamp":"2026-09-24T10:03:00Z","message":{"content":[{"type":"text","text":"Done, both webhook and stripe fixed."}]}}"#;
        std::fs::write(&path, format!("{}\n{}\n", lines.join("\n"), more)).unwrap();
        let before = f.offset;
        assert_eq!(catch_up(&path, &mut f), std::fs::metadata(&path).unwrap().len() - before);
        let h = hit(&f.text.key, f.text.entries(), &words("webhook stripe")).unwrap();
        assert_eq!(h.snippet, "Done, both webhook and stripe fixed.");
    }

    #[test]
    fn accounts_in_another_order_keep_what_was_read() {
        let scope = |names: &[&str], days: u32| Scope { accounts: names.iter().map(|n| test_account(n, "claude", format!("~/.{n}"))).collect(), days };
        let mut ix = Index { scope: scope(&["a", "b"], 14), rows_ready: true, ready: true, ..Index::default() };
        ix.files.insert(PathBuf::from("/s.jsonl"), FileState { offset: 10, ..FileState::new("claude:a:s".into(), Harness::Claude) });
        assert!(!ix.rescope(scope(&["b", "a"], 14)));
        assert!(ix.ready && ix.rows_ready && ix.files.len() == 1);
        assert_eq!(ix.scope.accounts[0].name, "b", "it searches them in the new order");
        // Another account, or other days, start it over.
        assert!(ix.rescope(scope(&["b"], 14)));
        assert!(!ix.ready && !ix.rows_ready && ix.files.is_empty());
        assert!(ix.rescope(scope(&["b"], 7)));
    }

    #[test]
    fn reads_codex_messages_once() {
        let lines = [
            r#"{"timestamp":"2026-09-24T21:22:53.397Z","type":"event_msg","payload":{"type":"item_completed","item":{"type":"UserMessage","content":[{"type":"text","text":"Generate app logos"}]}}}"#,
            r#"{"timestamp":"2026-09-24T21:22:56.753Z","type":"event_msg","payload":{"type":"item_completed","item":{"type":"AgentMessage","content":[{"type":"Text","text":"I'll use the imagegen skill."}]}}}"#,
            r#"{"timestamp":"2026-09-24T21:22:56.754Z","type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"I'll use the imagegen skill."}]}}"#,
            r#"{"timestamp":"2026-09-24T21:22:57Z","type":"event_msg","payload":{"type":"agent_message","message":"I'll use the imagegen skill."}}"#,
        ];
        let entries: Vec<Entry> = lines.iter().filter_map(|l| entry_of(l.as_bytes(), Harness::Codex)).collect();
        assert_eq!(entries.len(), 3);
        assert!(entries[0].you && !entries[1].you);
    }

    #[test]
    fn short_words_count_whole_and_phrases_rank_first() {
        let e = |you: bool, t: &str| Entry::new(0, you, t.to_string());
        let scattered = [e(true, "Which class is it?"), e(false, "Claude checked it.")];
        assert!(hit("a", scattered.iter(), &words("class c")).is_none(), "the c in Claude isn't the word c");
        assert!(has_word("co", "co", 1), "alone, a short word matches anywhere");
        assert!(has_word("see claude", "c", 1));

        let apart = [e(false, "C is for the class of service."), e(true, "Plan the merge")];
        let phrase = [e(true, "Check our class\nC status and plan")];
        let a = hit("a", apart.iter(), &words("class c")).unwrap();
        let p = hit("p", phrase.iter(), &words("class c")).unwrap();
        assert!(p.score > a.score);
        assert_eq!(p.score, BEST_SCORE, "the words as typed, by you, score the best");
        assert!(p.you && p.snippet.contains("class C status"));
        let cleanup = [e(true, "the class cleanup, c too")];
        assert!(hit("c", cleanup.iter(), &words("class c")).unwrap().score < p.score, "class cleanup isn't the phrase class c");
    }

    #[test]
    fn keeps_the_sessions_the_windows_rank_first() {
        const HOUR: i64 = 60 * 60 * 1000;
        let now = 1_790_200_000_000;
        let file = |key: &str, ago: i64, you: bool, text: &str| file_state(key, vec![Entry::new(now - ago, you, text.to_string())]);
        let mut ix = Index::default();
        // Three weeks ago, the words as typed by you; an hour ago, by the agent among others.
        ix.files.insert(PathBuf::from("/old.jsonl"), file("old", 21 * 24 * HOUR, true, "the harbor watch"));
        ix.files.insert(PathBuf::from("/new.jsonl"), file("new", HOUR, false, "watch the harbor"));
        let keys = |ix: &Index, limit| ix.search(&words("harbor watch"), limit, now).into_iter().map(|h| h.key).collect::<Vec<_>>();
        assert_eq!(keys(&ix, 1), vec!["new"], "the recent mention is kept over the old phrase");
        assert_eq!(keys(&ix, 9), vec!["new", "old"]);
        // As old as each other, the better line comes first.
        ix.files.insert(PathBuf::from("/peer.jsonl"), file("peer", HOUR, true, "the harbor watch"));
        assert_eq!(keys(&ix, 2), vec!["peer", "new"]);
        // The session's last message counts, not when its best line was said.
        Arc::make_mut(&mut ix.files.get_mut(Path::new("/old.jsonl")).unwrap().text).chunks.push(Arc::from(vec![Entry::new(now, false, "done".into())]));
        assert_eq!(keys(&ix, 1), vec!["old"]);
    }

    #[test]
    fn keywords_leave_out_common_and_short_words_and_attachments() {
        assert_eq!(keywords("Can you fix the flaky retry test in spark-infra? It's the one we saw."), ["fix", "flaky", "retry", "test", "spark-infra", "saw"]);
        assert_eq!(keywords("Make it like ![image](images/0123456789abcdef.png) Retry, retry."), ["retry"]);
        assert_eq!(keywords("it wraps the messages it killed, uses notes"), ["wrap", "messag", "kill", "uses", "note"], "endings go where four letters stay");
        assert!(keywords("do it now").is_empty());
    }

    #[test]
    fn related_sessions_have_messages_with_the_telling_words_not_all_of_them() {
        let now = 1_790_200_000_000;
        let file = |key: &str, said: &[(bool, &str)]| file_state(key, said.iter().map(|(you, t)| Entry::new(now - 1_000, *you, t.to_string())).collect());
        let mut ix = Index::default();
        ix.files.insert(PathBuf::from("/webhook.jsonl"), file("webhook", &[(true, "The Stripe webhook retries twice"), (false, "Retrying with backoff in stripe.ts now.")]));
        ix.files.insert(PathBuf::from("/stripe.jsonl"), file("stripe", &[(true, "Update the stripe plan names, then retry the sync")]));
        ix.files.insert(PathBuf::from("/pretty.jsonl"), file("pretty", &[(false, "pretty output, backoff aside")]));
        // Eighty messages in all, five of them with "fix".
        for i in 0..76 {
            let filler = if i < 5 { format!("fix the build {i}") } else { format!("release notes {i}") };
            ix.files.insert(PathBuf::from(format!("/f{i}.jsonl")), file(&format!("f{i}"), &[(true, &filler)]));
        }
        let words = keywords("fix the webhook retry backoff for stripe");
        let all = |_: &str| true;
        let found = ix.related(&words, 5, now, all);
        // "fix" is in one message of sixteen, too many to tell which is meant; the rest are in
        // one to three. A message with one of them doesn't do while there are others.
        assert_eq!(found.iter().map(|r| r.key.as_str()).collect::<Vec<_>>(), ["webhook", "stripe"]);
        assert_eq!(found[0].shared, ["webhook", "retry", "backoff", "stripe"]);
        // The message with the most of the rarest words first; retry starts "retrying", not
        // "retries" or "pretty".
        assert_eq!(found[0].lines, [(false, "Retrying with backoff in stripe.ts now.".to_string()), (true, "The Stripe webhook retries twice".to_string())]);
        assert_eq!(found[1].shared, ["retry", "stripe"]);
        // ...unless one is all there is to share. The shorter message comes first.
        assert_eq!(ix.related(&keywords("fix the backoff"), 5, now, all).iter().map(|r| r.key.as_str()).collect::<Vec<_>>(), ["pretty", "webhook"]);
        assert!(ix.related(&keywords("fix it"), 5, now, all).is_empty(), "nothing telling, nothing found");
        // Only the sessions wanted are ranked, so one left out takes no place from them, but its
        // messages still say how rare a word is.
        assert_eq!(ix.related(&words, 1, now, |k| k != "webhook").iter().map(|r| r.key.as_str()).collect::<Vec<_>>(), ["stripe"]);
        assert!(ix.related(&keywords("fix the webhook backoff"), 5, now, |k| k == "pretty").is_empty(), "pretty shares backoff alone while webhook is still a word");
    }

    #[test]
    fn a_long_conversation_with_every_word_apart_loses_to_a_message_with_them_together() {
        let now = 1_790_200_000_000;
        let file = |key: &str, said: Vec<String>| file_state(key, said.into_iter().map(|t| Entry::new(now - 1_000, true, t)).collect());
        let mut ix = Index::default();
        let mut long: Vec<String> = (0..30).map(|i| format!("step {i} of the plan")).collect();
        long.extend(["the overflow is fine".into(), "chips are fine".into(), "the strip is fine".into()]);
        ix.files.insert(PathBuf::from("/long.jsonl"), file("long", long));
        ix.files.insert(PathBuf::from("/short.jsonl"), file("short", vec!["The strip's overflow wraps its chips".into()]));
        let found = ix.related(&keywords("the overflow on the strip wraps when there are many chips"), 5, now, |_| true);
        assert_eq!(found.iter().map(|r| r.key.as_str()).collect::<Vec<_>>(), ["short"], "no message of the long one has two of the words");
    }

    #[test]
    fn snippets_start_near_the_match() {
        let text = format!("{} the needle is here and the line goes on", "word ".repeat(40));
        let s = snippet(&text, &words("needle"));
        assert!(s.starts_with('…'));
        assert!(s.contains("the needle is here"));
        assert!(!s.starts_with("…ord"), "starts on a whole word: {s}");
        assert_eq!(snippet("Short   and\nsweet", &words("sweet")), "Short and sweet");
    }

    #[test]
    fn readers_finish_while_writer_ingestion_is_held() {
        use std::sync::Barrier;

        let store = Arc::new(Store::default());
        {
            let mut ix = store.writer.lock().unwrap();
            ix.scope.days = 14;
            ix.rows_ready = true;
            ix.ready = true;
            ix.files.insert(
                PathBuf::from("/live.jsonl"),
                FileState { offset: 10, ..file_state("claude:a:live", vec![Entry::new(now_ms() - 1_000, true, "Webhook retry backoff strategy".into())]) },
            );
            store.publish(ix.snapshot());
        }

        let writer_entered = Arc::new(Barrier::new(2));
        let release_writer = Arc::new(Barrier::new(2));
        let (s_writer, entered_w, release_w) = (Arc::clone(&store), Arc::clone(&writer_entered), Arc::clone(&release_writer));
        let writer = std::thread::spawn(move || {
            let _guard = s_writer.writer.lock().unwrap();
            entered_w.wait();
            // Hold the writer lock until the reader proves it finished without blocking.
            release_w.wait();
        });

        writer_entered.wait();
        let found = store.find(&words("webhook backoff"), 10);
        assert_eq!(found.hits.iter().map(|h| h.key.as_str()).collect::<Vec<_>>(), ["claude:a:live"]);
        assert!(!found.building && !found.off);
        let rel = store.related("fix webhook retry backoff", 5, |_| true);
        assert_eq!(rel.iter().map(|r| r.key.as_str()).collect::<Vec<_>>(), ["claude:a:live"]);

        release_writer.wait();
        writer.join().unwrap();
    }

    #[test]
    fn publish_stays_serialized_under_writer_lock_so_configure_cannot_be_overwritten() {
        use std::sync::Barrier;

        let store = Arc::new(Store::default());
        {
            let mut ix = store.writer.lock().unwrap();
            ix.scope.days = 14;
            ix.rows_ready = true;
            ix.ready = true;
            ix.files.insert(
                PathBuf::from("/stale.jsonl"),
                FileState { offset: 10, ..file_state("claude:a:stale", vec![Entry::new(now_ms() - 1_000, true, "harbor signal".into())]) },
            );
            store.publish(ix.snapshot());
        }

        let started = Arc::new(Barrier::new(2));
        let s_cfg = Arc::clone(&store);
        let started_cfg = Arc::clone(&started);
        let mut cfg_thread = None;

        store.try_refresh_with(|| {
            // The writer lock must still be held at publish time so configure(days = 0) cannot
            // slip in, publish an empty snapshot, and then be overwritten by this refresh.
            assert!(store.writer.try_lock().is_err(), "try_refresh must hold writer through publish");
            cfg_thread = Some(std::thread::spawn(move || {
                started_cfg.wait();
                s_cfg.configure(Scope { accounts: Vec::new(), days: 0 });
            }));
            started.wait();
        });
        cfg_thread.unwrap().join().unwrap();

        let found = store.find(&words("harbor signal"), 10);
        assert!(found.off, "configure(days = 0) must not be overwritten by an older refresh");
        assert!(found.hits.is_empty());
    }

    #[test]
    fn database_only_scope_stays_building_until_first_rows_read_finishes() {
        use std::sync::Barrier;

        let dir = crate::fixtures::scratch("search-db-only-ready");
        let conn = init_opencode_db(&dir);
        let now = now_ms();
        conn.execute("INSERT INTO session_v2 VALUES ('s1', NULL, NULL, ?1, ?1)", [now - 1_000]).unwrap();
        conn.execute(
            "INSERT INTO session_message VALUES ('m1', 's1', 'user', ?1, ?1, ?2)",
            rusqlite::params![now - 1_000, r#"{"text":"opencode db query needle"}"#],
        )
        .unwrap();
        drop(conn);

        let store = Arc::new(Store::default());
        store.configure(Scope { accounts: vec![test_account("oc", "opencode", dir.to_string_lossy().into_owned())], days: 14 });

        let at_rows = Arc::new(Barrier::new(2));
        let resume_rows = Arc::new(Barrier::new(2));
        let (s_warm, at_w, resume_w) = (Arc::clone(&store), Arc::clone(&at_rows), Arc::clone(&resume_rows));
        let warmer = std::thread::spawn(move || {
            s_warm.warm_with(|| {
                // Held inside the writer lock right before the first SQLite catch_up_rows().
                at_w.wait();
                resume_w.wait();
            });
        });

        at_rows.wait();
        let during = store.find(&words("opencode needle"), 10);
        assert!(during.building, "DB-only scope must report building=true before first catch_up_rows completes");
        assert!(!during.off);

        resume_rows.wait();
        warmer.join().unwrap();

        let after = store.find(&words("opencode needle"), 10);
        assert!(!after.building && !after.off);
        assert_eq!(after.hits.iter().map(|h| h.key.as_str()).collect::<Vec<_>>(), ["opencode:oc:s1"]);
    }

    #[test]
    fn incremental_file_refresh_shares_unchanged_text_and_prior_chunks() {
        use std::io::Write;

        let dir = crate::fixtures::scratch("search-cow-file");
        let path = dir.join("s.jsonl");
        let prompt = r#"{"type":"user","timestamp":"2026-09-24T10:00:00Z","origin":{"kind":"human"},"message":{"role":"user","content":"first message"}}"#;
        std::fs::write(&path, format!("{prompt}\n")).unwrap();

        let mut f = FileState::new("claude:claude:s".into(), Harness::Claude);
        catch_up(&path, &mut f);
        let snap1 = Arc::clone(&f.text);
        let chunk0 = Arc::clone(&snap1.chunks[0]);

        // Appending a tool-result-only line advances offset without cloning FileText at all.
        let tool_only = r#"{"type":"user","timestamp":"2026-09-24T10:00:05Z","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","content":"ignored tool output"}]}}"#;
        let mut out = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        writeln!(out, "{tool_only}").unwrap();
        drop(out);

        let before = f.offset;
        assert!(catch_up(&path, &mut f) > 0);
        assert!(f.offset > before);
        assert!(Arc::ptr_eq(&snap1, &f.text), "tool-call-only append must not clone FileText");

        // Appending a prose line adds a new chunk while sharing prior chunks without copying them.
        let reply = r#"{"type":"assistant","timestamp":"2026-09-24T10:00:10Z","message":{"role":"assistant","content":[{"type":"text","text":"second message"}]}}"#;
        let mut out = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        writeln!(out, "{reply}").unwrap();
        drop(out);

        assert!(catch_up(&path, &mut f) > 0);
        assert!(!Arc::ptr_eq(&snap1, &f.text));
        assert_eq!(f.text.chunks.len(), 2);
        assert!(Arc::ptr_eq(&chunk0, &f.text.chunks[0]), "prior chunk entries must stay shared");
        assert_eq!(f.text.entries().map(|e| e.text.as_str()).collect::<Vec<_>>(), vec!["first message", "second message"]);
    }

    #[test]
    fn incremental_row_refresh_shares_untouched_sessions_and_entries() {
        let dir = crate::fixtures::scratch("search-cow-rows");
        let conn = init_opencode_db(&dir);
        let now = now_ms();
        conn.execute("INSERT INTO session_v2 VALUES ('s1', NULL, NULL, ?1, ?1)", [now - 5_000]).unwrap();
        conn.execute("INSERT INTO session_v2 VALUES ('s2', NULL, NULL, ?1, ?1)", [now - 5_000]).unwrap();
        conn.execute("INSERT INTO session_message VALUES ('m1', 's1', 'user', ?1, ?1, ?2)", rusqlite::params![now - 5_000, r#"{"text":"session one initial"}"#]).unwrap();
        conn.execute("INSERT INTO session_message VALUES ('m2', 's2', 'user', ?1, ?1, ?2)", rusqlite::params![now - 5_000, r#"{"text":"session two untouched"}"#]).unwrap();

        let mut ix = Index {
            scope: Scope { accounts: vec![test_account("oc", "opencode", dir.to_string_lossy().into_owned())], days: 14 },
            ..Index::default()
        };
        ix.catch_up_rows();
        // Hold a snapshot so every Arc has strong_count == 2 (forcing CoW where mutated).
        let snap1 = ix.snapshot();
        let s1_before = snap1.rows.iter().find(|s| s.key == "opencode:oc:s1").cloned().unwrap();
        let s2_before = snap1.rows.iter().find(|s| s.key == "opencode:oc:s2").cloned().unwrap();
        let m1_before = Arc::clone(s1_before.msgs.get("m1").unwrap());

        // Stream a new message into s1 only.
        conn.execute("UPDATE session_v2 SET time_updated = ?1 WHERE id = 's1'", [now - 1_000]).unwrap();
        conn.execute("INSERT INTO session_message VALUES ('m3', 's1', 'user', ?1, ?1, ?2)", rusqlite::params![now - 1_000, r#"{"text":"session one follow up"}"#]).unwrap();
        drop(conn);

        ix.catch_up_rows();
        let snap2 = ix.snapshot();
        let s1_after = snap2.rows.iter().find(|s| s.key == "opencode:oc:s1").cloned().unwrap();
        let s2_after = snap2.rows.iter().find(|s| s.key == "opencode:oc:s2").cloned().unwrap();

        assert!(Arc::ptr_eq(&s2_before, &s2_after), "untouched session must share the same Arc<SessionRows>");
        assert!(!Arc::ptr_eq(&s1_before, &s1_after));
        assert!(Arc::ptr_eq(&m1_before, s1_after.msgs.get("m1").unwrap()), "untouched entry in modified session must stay shared");
        assert_eq!(s1_after.msgs.get("m3").unwrap().text, "session one follow up");
    }

    #[test]
    fn catch_up_skips_oversized_line_spanning_multiple_reader_buffers() {
        assert_eq!(crate::tailer::MAX_LINE_BYTES, 16 * 1024 * 1024, "search line cap must match transcript::LINE_MAX");
        let dir = crate::fixtures::scratch("search-oversized-line");
        let path = dir.join("s.jsonl");
        let small1 = r#"{"type":"user","timestamp":"2026-09-24T10:00:00Z","origin":{"kind":"human"},"message":{"role":"user","content":"alpha signal"}}"#;
        // Larger than 2x the 256 KiB BufReader buffer so draining spans multiple refills.
        let huge = format!(r#"{{"type":"user","timestamp":"2026-09-24T10:01:00Z","message":{{"role":"user","content":"{}"}}}}"#, "x".repeat(600 * 1024));
        let small2 = r#"{"type":"user","timestamp":"2026-09-24T10:02:00Z","origin":{"kind":"human"},"message":{"role":"user","content":"omega signal"}}"#;
        std::fs::write(&path, format!("{small1}\n{huge}\n{small2}\n")).unwrap();

        let mut f = FileState::new("claude:claude:s".into(), Harness::Claude);
        let read = catch_up_capped(&path, &mut f, 300 * 1024);
        assert_eq!(read, std::fs::metadata(&path).unwrap().len());
        assert_eq!(f.text.entries().map(|e| e.text.as_str()).collect::<Vec<_>>(), vec!["alpha signal", "omega signal"]);
    }

    #[test]
    fn catch_up_rolls_back_entries_on_read_error_so_retry_does_not_duplicate() {
        let m1 = r#"{"type":"user","timestamp":"2026-09-24T10:00:00Z","origin":{"kind":"human"},"message":{"role":"user","content":"first distinct message"}}"#;
        let m2 = r#"{"type":"assistant","timestamp":"2026-09-24T10:00:05Z","message":{"role":"assistant","content":[{"type":"text","text":"second distinct message"}]}}"#;
        let body = format!("{m1}\n{m2}\n");
        let len = body.len() as u64;
        let mut f = FileState::new("claude:claude:err".into(), Harness::Claude);

        // Inject a read error AFTER both distinct messages were emitted to the callback.
        let read_err = catch_up_with(&mut f, len, |start, on_event| {
            assert_eq!(start, 0);
            on_event(crate::tailer::TailEvent::Line(m1.as_bytes()));
            on_event(crate::tailer::TailEvent::Line(m2.as_bytes()));
            Err(std::io::Error::other("injected read failure"))
        });
        assert_eq!(read_err, 0);
        assert_eq!(f.offset, 0);
        assert_eq!(f.text.entries().count(), 0, "failed pass must not retain partial entries");

        // Retrying succeeds and records each distinct message exactly once.
        let read_ok = catch_up_with(&mut f, len, |start, on_event| {
            assert_eq!(start, 0);
            on_event(crate::tailer::TailEvent::Line(m1.as_bytes()));
            on_event(crate::tailer::TailEvent::Line(m2.as_bytes()));
            Ok(crate::tailer::TailResult { offset: len, read: len, file_len: len, reset: false, skipped_oversized: 0 })
        });
        assert_eq!(read_ok, len);
        assert_eq!(f.offset, len);
        assert_eq!(f.text.entries().map(|e| e.text.as_str()).collect::<Vec<_>>(), vec!["first distinct message", "second distinct message"]);
    }

    #[test]
    fn catch_up_replaces_entries_on_truncation_even_after_failed_retry_or_mid_open_reset() {
        let old1 = r#"{"type":"user","timestamp":"2026-09-24T10:00:00Z","origin":{"kind":"human"},"message":{"role":"user","content":"stale first"}}"#;
        let old2 = r#"{"type":"assistant","timestamp":"2026-09-24T10:00:05Z","message":{"role":"assistant","content":[{"type":"text","text":"shared boundary text"}]}}"#;
        let rep = r#"{"type":"assistant","timestamp":"2026-09-24T10:01:00Z","message":{"role":"assistant","content":[{"type":"text","text":"shared boundary text"}]}}"#;
        let rep2 = r#"{"type":"user","timestamp":"2026-09-24T10:01:05Z","origin":{"kind":"human"},"message":{"role":"user","content":"replacement second"}}"#;

        let dir = crate::fixtures::scratch("search-truncation-reset");
        let path = dir.join("s.jsonl");
        std::fs::write(&path, format!("{old1}\n{old2}\n")).unwrap();
        let mut f = FileState::new("claude:claude:trunc".into(), Harness::Claude);
        catch_up(&path, &mut f);
        let old_offset = f.offset;
        assert_eq!(f.text.entries().map(|e| e.text.as_str()).collect::<Vec<_>>(), vec!["stale first", "shared boundary text"]);

        // Case A: file shrinks below f.offset, but the tail pass fails; f.offset must stay un-zeroed
        // so the subsequent retry still resets f.text instead of appending onto old entries.
        let rep_body = format!("{rep}\n");
        let rep_len = rep_body.len() as u64;
        assert!(rep_len < old_offset);
        let failed = catch_up_with(&mut f, rep_len, |start, _| {
            assert_eq!(start, old_offset);
            Err(std::io::Error::other("transient read error"))
        });
        assert_eq!(failed, 0);
        assert_eq!(f.offset, old_offset, "failed truncated read must not zero f.offset before replacing f.text");
        assert_eq!(f.text.entries().map(|e| e.text.as_str()).collect::<Vec<_>>(), vec!["stale first", "shared boundary text"]);

        // Retry with the truncated file replaces old entries through `TailEvent::Reset` (and keeps
        // `shared boundary text` rather than falsely deduplicating it against the old file's last entry).
        std::fs::write(&path, &rep_body).unwrap();
        catch_up(&path, &mut f);
        assert_eq!(f.offset, rep_len);
        assert_eq!(f.text.entries().map(|e| e.text.as_str()).collect::<Vec<_>>(), vec!["shared boundary text"]);

        // Case B: mid-open truncation where metadata saw len > f.offset, then the open file shrank
        // before tail_file checked length so `TailEvent::Reset` fires before the replacement line.
        let pad = format!("{old1}\n{old2}\n{rep2}\n");
        std::fs::write(&path, &pad).unwrap();
        catch_up(&path, &mut f);
        let grown_offset = f.offset;
        // Grow past grown_offset so catch_up_with enters tail() instead of returning early at len == f.offset.
        std::fs::write(&path, format!("{pad}{old1}\n")).unwrap();
        let replacement2 = format!("{rep2}\n");
        assert!((replacement2.len() as u64) < grown_offset);
        let open_file = std::fs::File::open(&path).unwrap();
        let stat_len = open_file.metadata().unwrap().len();
        assert!(stat_len > grown_offset);
        // Truncate the same inode in place after metadata() so tail_file emits TailEvent::Reset.
        std::fs::write(&path, &replacement2).unwrap();
        let read = catch_up_with(&mut f, stat_len, |start, on_event| {
            crate::tailer::tail_file(open_file, start, crate::tailer::MAX_LINE_BYTES, on_event)
        });
        assert_eq!(read, replacement2.len() as u64);
        assert_eq!(f.offset, replacement2.len() as u64);
        assert_eq!(f.text.entries().map(|e| e.text.as_str()).collect::<Vec<_>>(), vec!["replacement second"]);

        // Case C: truncating to 0 bytes clears f.offset and f.text through `TailEvent::Reset`.
        std::fs::write(&path, "").unwrap();
        assert_eq!(catch_up(&path, &mut f), 0);
        assert_eq!(f.offset, 0);
        assert_eq!(f.text.entries().count(), 0);
    }

    /// A transcript's lines saying `said`, yours or the agent's, as Claude Code writes them.
    fn transcript(said: &[(bool, &str)]) -> String {
        said.iter()
            .map(|(you, text)| {
                if *you {
                    format!(r#"{{"type":"user","timestamp":"2026-12-01T10:00:00Z","origin":{{"kind":"human"}},"message":{{"role":"user","content":"{text}"}}}}"#) + "\n"
                } else {
                    format!(r#"{{"type":"assistant","timestamp":"2026-12-01T10:00:05Z","message":{{"role":"assistant","content":[{{"type":"text","text":"{text}"}}]}}}}"#) + "\n"
                }
            })
            .collect()
    }

    /// A Claude Code account whose transcripts are in `home`, searched `days` back.
    fn claude_scope(home: &Path, days: u32) -> Scope {
        Scope { accounts: vec![test_account("cc", "claude", home.to_string_lossy().into_owned())], days }
    }

    /// A server's index, kept between servers in `cache`.
    fn saving_store(cache: &Path, scope: Scope) -> Store {
        let store = Store { saved: Some(cache.join("search-index")), ..Store::default() };
        store.configure(scope);
        store
    }

    fn found(store: &Store, said: &str) -> Vec<String> {
        store.find(&words(said), 10).hits.into_iter().map(|h| h.key).collect()
    }

    #[test]
    fn a_saved_index_is_taken_back_and_only_what_was_added_since_is_read() {
        use std::io::Write;
        let (home, cache) = (crate::fixtures::scratch("search-saved-home"), crate::fixtures::scratch("search-saved-cache"));
        let dir = home.join("projects/p");
        std::fs::create_dir_all(&dir).unwrap();
        let a = transcript(&[(true, "light the harbor lantern"), (false, "The lantern is lit.")]);
        // b ends on what a tool printed, which the index leaves out, and so does what's saved.
        let tool = r#"{"type":"user","timestamp":"2026-12-01T10:00:06Z","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","content":"token=hushhush-4471"}]}}"#;
        let b = transcript(&[(true, "find the quartz compass")]) + tool + "\n";
        std::fs::write(dir.join("a.jsonl"), &a).unwrap();
        std::fs::write(dir.join("b.jsonl"), &b).unwrap();

        let first = saving_store(&cache, claude_scope(&home, 14));
        assert_eq!(first.warm_with(|| {}), (a.len() + b.len()) as u64);
        assert!(matches!(first.save_when(|_| true), Some(Ok((_, 2)))));
        assert!(first.save_when(|_| true).is_none(), "an index that hasn't changed isn't saved again");
        assert!(!String::from_utf8_lossy(&std::fs::read(cache.join("search-index")).unwrap()).contains("hushhush"));

        // The next server, after more was said in one of them.
        let more = transcript(&[(false, "The lantern is trimmed.")]);
        std::fs::OpenOptions::new().append(true).open(dir.join("a.jsonl")).unwrap().write_all(more.as_bytes()).unwrap();
        let next = saving_store(&cache, claude_scope(&home, 14));
        assert_eq!(next.warm_with(|| {}), more.len() as u64, "only what was added is read");
        let key = |id: &str| crate::model::Session::key_for(Harness::Claude, "cc", id);
        assert_eq!(found(&next, "harbor lantern"), [key("a")]);
        assert_eq!(found(&next, "lantern trimmed"), [key("a")]);
        assert_eq!(found(&next, "quartz compass"), [key("b")]);
        assert!(!next.find(&words("quartz"), 10).building);
        // What it took back goes into its own save.
        assert!(matches!(next.save_when(|_| true), Some(Ok((_, 2)))));
        let (_, kept) = saved::load(&cache.join("search-index")).unwrap();
        assert_eq!(kept.into_iter().find(|k| k.key == key("a")).unwrap().into_state(Harness::Claude).text.entries().count(), 3);
    }

    #[test]
    fn a_saved_index_is_taken_back_after_the_mac_restarts_and_numbers_its_volumes_anew() {
        use std::io::Write;
        let (home, cache) = (crate::fixtures::scratch("search-saved-restart"), crate::fixtures::scratch("search-saved-restart-cache"));
        let dir = home.join("projects/p");
        std::fs::create_dir_all(&dir).unwrap();
        let a = transcript(&[(true, "wind the brass clock"), (false, "The clock is wound.")]);
        std::fs::write(dir.join("a.jsonl"), &a).unwrap();
        let first = saving_store(&cache, claude_scope(&home, 14));
        assert_eq!(first.warm_with(|| {}), a.len() as u64);
        first.save_when(|_| true).unwrap().unwrap();

        // The Mac starts again: the same file, its inode as it was, on a volume with another number.
        let at = cache.join("search-index");
        let (saved_at, kept) = saved::load(&at).unwrap();
        let renumbered: Vec<saved::Keep> = kept
            .into_iter()
            .map(|k| {
                let path = k.path();
                let st = k.into_state(Harness::Claude);
                let (dev, ino) = st.id.unwrap();
                saved::Keep { path, id: (dev + 2, ino), modified: st.modified, offset: st.offset, mark: st.mark, text: st.text }
            })
            .collect();
        saved::save(&at, saved_at, &renumbered).unwrap();

        let more = transcript(&[(false, "It chimes on the hour.")]);
        std::fs::OpenOptions::new().append(true).open(dir.join("a.jsonl")).unwrap().write_all(more.as_bytes()).unwrap();
        let next = saving_store(&cache, claude_scope(&home, 14));
        assert_eq!(next.warm_with(|| {}), more.len() as u64, "only what was added is read");
        let key = crate::model::Session::key_for(Harness::Claude, "cc", "a");
        assert_eq!(found(&next, "brass clock"), [key.clone()]);
        assert_eq!(found(&next, "chimes hour"), [key]);
    }

    #[test]
    fn a_shrunk_replaced_or_rewritten_file_is_read_again_from_the_start() {
        let (home, cache) = (crate::fixtures::scratch("search-saved-replaced"), crate::fixtures::scratch("search-saved-replaced-cache"));
        let dir = home.join("projects/p");
        std::fs::create_dir_all(&dir).unwrap();
        for (id, said) in [("a", "anchor chain"), ("b", "beacon tower"), ("c", "cobalt kettle")] {
            std::fs::write(dir.join(format!("{id}.jsonl")), transcript(&[(true, said), (false, "Noted, and done.")])).unwrap();
        }
        // d's reply is longer than the bytes `mark_at` looks at.
        let reply = "Steady as she goes. ".repeat(80);
        std::fs::write(dir.join("d.jsonl"), transcript(&[(true, "dune sand"), (false, &reply)])).unwrap();
        let first = saving_store(&cache, claude_scope(&home, 14));
        first.warm_with(|| {});
        first.save_when(|_| true).unwrap().unwrap();

        // a: another, longer file moved into its place; b: written over, shorter; c: written over
        // in place, longer, so only its bytes before where it was read to tell (a record's lines
        // each have ids and times of their own, so another line never ends as the last read did).
        let a = transcript(&[(true, "anvil spark"), (false, "Struck it twice."), (true, "and once more")]);
        std::fs::write(dir.join("a.part"), &a).unwrap();
        std::fs::rename(dir.join("a.part"), dir.join("a.jsonl")).unwrap();
        let b = transcript(&[(true, "bell")]);
        std::fs::write(dir.join("b.jsonl"), &b).unwrap();
        let c = transcript(&[(true, "copper kettle"), (false, "Noted, then done."), (true, "then tea")]);
        std::fs::write(dir.join("c.jsonl"), &c).unwrap();
        // d: written over in place as long as it was, its end as it was: a word scrubbed from it.
        let d = transcript(&[(true, "tide sand"), (false, &reply)]);
        std::fs::write(dir.join("d.jsonl"), &d).unwrap();
        crate::os::files::set_modified(&dir.join("d.jsonl"), std::time::SystemTime::now() + Duration::from_secs(60)).unwrap();

        let next = saving_store(&cache, claude_scope(&home, 14));
        assert_eq!(next.warm_with(|| {}), (a.len() + b.len() + c.len() + d.len()) as u64, "each is read whole");
        let key = |id: &str| crate::model::Session::key_for(Harness::Claude, "cc", id);
        for store in [&next, &first] {
            // The server that was running reads them again too.
            for gone in ["anchor", "beacon", "cobalt", "dune"] {
                assert!(found(store, gone).is_empty(), "{gone} was said in a file that's gone");
            }
            assert_eq!(found(store, "anvil spark"), [key("a")]);
            assert_eq!(found(store, "bell"), [key("b")]);
            assert_eq!(found(store, "copper kettle"), [key("c")]);
            assert_eq!(found(store, "tide sand"), [key("d")]);
        }
    }

    #[test]
    fn a_saved_index_that_doesnt_read_is_passed_over() {
        let (home, cache) = (crate::fixtures::scratch("search-saved-corrupt"), crate::fixtures::scratch("search-saved-corrupt-cache"));
        let dir = home.join("projects/p");
        std::fs::create_dir_all(&dir).unwrap();
        let a = transcript(&[(true, "velvet rope")]);
        std::fs::write(dir.join("a.jsonl"), &a).unwrap();
        let saved_at = cache.join("search-index");
        let first = saving_store(&cache, claude_scope(&home, 14));
        first.warm_with(|| {});
        first.save_when(|_| true).unwrap().unwrap();
        let whole = std::fs::read(&saved_at).unwrap();

        // Cut short, not an index at all, and none: each is read again from the records. A save
        // this process or one that's gone didn't finish is taken away, and one a process still
        // there is writing (the server, for a command searching without it) is left alone.
        let leftover = |pid: u32| cache.join(format!("search-index.{pid}.7.tmp"));
        let (alive, _) = crate::procs::parent_and_name(std::process::id()).unwrap();
        for bad in [whole[..whole.len() / 2].to_vec(), b"not an index".to_vec(), Vec::new()] {
            std::fs::write(&saved_at, &bad).unwrap();
            for pid in [std::process::id(), 99_999_999, alive] {
                std::fs::write(leftover(pid), &whole).unwrap();
            }
            let next = saving_store(&cache, claude_scope(&home, 14));
            assert_eq!(next.warm_with(|| {}), a.len() as u64);
            assert_eq!(found(&next, "velvet rope").len(), 1);
            assert!(!leftover(std::process::id()).exists() && !leftover(99_999_999).exists());
            assert!(leftover(alive).exists());
            // ...and saved again whole.
            assert!(matches!(next.save_when(|_| true), Some(Ok((_, 1)))));
        }
    }

    #[test]
    fn files_past_the_day_limit_are_neither_taken_back_nor_kept() {
        let (home, cache) = (crate::fixtures::scratch("search-saved-days"), crate::fixtures::scratch("search-saved-days-cache"));
        let dir = home.join("projects/p");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("new.jsonl"), transcript(&[(true, "fresh meadow")])).unwrap();
        std::fs::write(dir.join("old.jsonl"), transcript(&[(true, "stale meadow")])).unwrap();
        crate::os::files::set_modified(&dir.join("old.jsonl"), std::time::SystemTime::now() - Duration::from_secs(20 * 24 * 60 * 60)).unwrap();
        let saved_at = cache.join("search-index");
        let keys = || saved::load(&saved_at).map(|(_, kept)| kept.into_iter().map(|k| k.key).collect::<Vec<_>>());
        let key = |id: &str| crate::model::Session::key_for(Harness::Claude, "cc", id);

        let month = saving_store(&cache, claude_scope(&home, 30));
        month.warm_with(|| {});
        month.save_when(|_| true).unwrap().unwrap();
        assert_eq!(keys().map(|mut k| { k.sort(); k }), Some(vec![key("new"), key("old")]));

        // Searched two weeks back, the old one is neither found nor kept.
        let fortnight = saving_store(&cache, claude_scope(&home, 14));
        fortnight.warm_with(|| {});
        assert_eq!(found(&fortnight, "meadow"), [key("new")]);
        fortnight.save_when(|_| true).unwrap().unwrap();
        assert_eq!(keys(), Some(vec![key("new")]));

        // Searching turned off keeps nothing that was said, a save cut short neither.
        let leftover = cache.join("search-index.99999999.3.tmp");
        std::fs::copy(&saved_at, &leftover).unwrap();
        let off = saving_store(&cache, claude_scope(&home, 0));
        off.warm_with(|| {});
        assert!(off.save_when(|_| true).is_none());
        assert!(!saved_at.exists() && !leftover.exists());
    }

    #[test]
    fn nothing_is_saved_before_the_saved_index_is_taken_back() {
        let (home, cache) = (crate::fixtures::scratch("search-saved-early"), crate::fixtures::scratch("search-saved-early-cache"));
        let dir = home.join("projects/p");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.jsonl"), transcript(&[(true, "early bird")])).unwrap();
        let first = saving_store(&cache, claude_scope(&home, 14));
        first.warm_with(|| {});
        first.save_when(|_| true).unwrap().unwrap();
        let whole = std::fs::read(cache.join("search-index")).unwrap();

        // A server asked to quit before its warmer's first pass would save an empty index over it.
        let next = saving_store(&cache, claude_scope(&home, 14));
        assert!(next.save_when(|_| true).is_none());
        assert_eq!(std::fs::read(cache.join("search-index")).unwrap(), whole);
        // Nor while that pass is under way: what it hasn't taken back yet would be left out.
        next.warm_with(|| assert!(next.writer.try_lock().is_err()));
        {
            let mut ix = next.writer.lock().unwrap();
            ix.saved_waiting = true;
            drop(ix);
            assert!(next.save_when(|_| true).is_none());
            next.writer.lock().unwrap().saved_waiting = false;
        }
        assert!(next.save_when(|_| true).is_some());
    }

    /// What the saved index comes to on this Mac's real records, and what reading the database
    /// rows costs a server as it starts. Nothing of yours is written but a copy in the temp folder.
    ///
    ///   cd src-tauri && cargo test --release -p codealong-engine --lib search::tests::saved_index_on_real_data -- --ignored --nocapture
    #[test]
    #[ignore = "reads this Mac's sessions; run by hand"]
    fn saved_index_on_real_data() {
        let cfg = crate::config::current().unwrap();
        let cache = crate::fixtures::scratch("search-saved-real");
        let scope = Scope { accounts: harness::all_accounts(&cfg), days: cfg.search.days };
        let built = saving_store(&cache, scope.clone());
        let t = Instant::now();
        let read = built.warm_with(|| {});
        eprintln!("built from the records: {} MB in {:?}", read / (1024 * 1024), t.elapsed());
        let t = Instant::now();
        let (bytes, files) = built.save_when(|_| true).unwrap().unwrap();
        eprintln!("saved {files} files, {:.1} MB, in {:?}", bytes as f64 / (1024.0 * 1024.0), t.elapsed());
        let t = Instant::now();
        let next = saving_store(&cache, scope.clone());
        let read = next.warm_with(|| {});
        eprintln!("taken back, then read on: {} KB in {:?}", read / 1024, t.elapsed());
        let mut rows = Index { scope, ..Index::default() };
        let t = Instant::now();
        rows.catch_up_rows();
        eprintln!("database rows: {} sessions in {:?}", rows.rows.values().map(|a| a.sessions.len()).sum::<usize>(), t.elapsed());
    }
}
