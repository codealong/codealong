//! The small rows Codealong writes in the ledger as something happens: a call you allowed, how a
//! session stood as you left it, a request to a decision model, a reading of extra usage. A
//! thread of its own writes them, on a connection of its own, in the order they came, so nothing
//! that has one to write waits on the file (allowing a call, archiving a session, sending a
//! message to an archived one), and each can wait out a long write.
//!
//! The thread reading every account's records in (`ledger::spawn`) holds the file's one write
//! lock a file at a time, and it runs at a low priority: with the Mac busy, a transaction of some
//! milliseconds' work can take more than ten seconds. These rows were written where they happened
//! once, each waiting `open`'s ten seconds and then dropped (seen 2026-11 and 2026-12-27).
//!
//! A row's time is when it happened, so whoever notes one reads the clock before handing it over.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, SendError, Sender};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Duration;

use anyhow::{anyhow, Result};
use rusqlite::Connection;

/// How long a row waits for another's write to end. It's written once, on a thread nothing waits
/// for: at a load of 890 on ten cores a read of 3 MB of records took 42 s (2026-12-23), and at 570
/// one of 2 MB took 67 s (2026-12-27).
const WAIT: Duration = Duration::from_secs(120);

/// How long a process about to end, or to become a new build, waits for what's still to be
/// written: they've been going in all the while it was closing what else it had open, and a
/// server that's long about quitting is ended (serve.rs `QUIT_WAIT`).
const LAST_WAIT: Duration = Duration::from_secs(2);

type Write = Box<dyn FnOnce(&Connection) -> Result<()> + Send>;
type Ended = Box<dyn FnOnce(Result<()>) + Send>;

/// A row to write, and who's told how that went.
struct Note {
    write: Write,
    ended: Ended,
    _left: Left,
}

/// How many are still to be written, and word of each that no longer is.
type Count = Arc<(Mutex<usize>, Condvar)>;

/// One still to be written, counted until it's dropped: written, given up on, or gone with a
/// thread that panicked.
struct Left(Count);

impl Left {
    fn one_more(count: &Count) -> Left {
        *count.0.lock().unwrap_or_else(|e| e.into_inner()) += 1;
        Left(count.clone())
    }
}

impl Drop for Left {
    fn drop(&mut self) {
        *self.0 .0.lock().unwrap_or_else(|e| e.into_inner()) -= 1;
        self.0 .1.notify_all();
    }
}

struct Notes {
    tx: Mutex<Sender<Note>>,
    left: Count,
}

impl Notes {
    fn start(path: PathBuf) -> Notes {
        let (tx, rx) = channel();
        // Not at the low priority the records are read in at: a row is moments of work, and the
        // others' writes wait while it's going in. A thread that couldn't start drops `rx`, and
        // each note is then told so.
        if let Err(e) = std::thread::Builder::new().name("ledger-notes".into()).spawn(move || write_each(rx, &path)) {
            eprintln!("Couldn't start the thread that writes notes in the token ledger: {e}");
        }
        Notes { tx: Mutex::new(tx), left: Count::default() }
    }

    fn note(&self, write: Write, ended: Ended) {
        let note = Note { write, ended, _left: Left::one_more(&self.left) };
        let sent = self.tx.lock().unwrap_or_else(|e| e.into_inner()).send(note);
        if let Err(SendError(note)) = sent {
            (note.ended)(Err(anyhow!("the thread that writes them has stopped")));
        }
    }

    /// Waits up to `within` for what's still to be written: how many are left.
    fn finish(&self, within: Duration) -> usize {
        let (count, ended) = &*self.left;
        let left = count.lock().unwrap_or_else(|e| e.into_inner());
        *ended.wait_timeout_while(left, within, |n| *n > 0).unwrap_or_else(|e| e.into_inner()).0
    }
}

/// Writes each row as it comes. A ledger that couldn't open (a full disk) is tried again with the
/// next, so they're kept again once it can.
fn write_each(rx: Receiver<Note>, path: &Path) {
    let mut db = None;
    for note in rx {
        let kept = opened(&mut db, path).and_then(note.write);
        (note.ended)(kept);
    }
}

fn opened<'a>(db: &'a mut Option<Connection>, path: &Path) -> Result<&'a Connection> {
    if db.is_none() {
        *db = Some(super::open_waiting(path, WAIT)?);
    }
    Ok(db.as_ref().expect("opened above"))
}

static NOTES: OnceLock<Notes> = OnceLock::new();

/// Writes a row in the ledger, off to the side. One that couldn't be written is said in the log
/// after `failing` ("Couldn't note …"), and nothing more: what it's about has happened either way.
pub fn note(failing: String, write: impl FnOnce(&Connection) -> Result<()> + Send + 'static) {
    note_then(write, move |kept| {
        if let Err(e) = kept {
            eprintln!("{failing}: {e:#}");
        }
    });
}

/// `note`, telling `ended` whether it was written.
pub fn note_then(write: impl FnOnce(&Connection) -> Result<()> + Send + 'static, ended: impl FnOnce(Result<()>) + Send + 'static) {
    NOTES.get_or_init(|| Notes::start(super::path())).note(Box::new(write), Box::new(ended));
}

/// Waits a moment for the rows still to be written, for a process about to end or to become a new
/// build. Those the ledger is held from for longer are lost, and it says how many.
pub fn finish_notes() {
    let left = NOTES.get().map_or(0, |n| n.finish(LAST_WAIT));
    if left > 0 {
        eprintln!("Ending with {left} of the token ledger's notes not written: it was held by another write.");
    }
}

/// Waits for every row noted so far, for a test to read them. The time is a guard against
/// hanging, not a measure.
#[cfg(test)]
pub fn notes_written() {
    let left = NOTES.get().map_or(0, |n| n.finish(Duration::from_secs(600)));
    assert_eq!(left, 0, "notes the ledger never took");
}

/// Runs `f` while another connection holds the tests' ledger for a write, as the thread reading
/// the records in does, and lets go once the clock has moved on: that connection, every note
/// written, and the times `f` ran between.
#[cfg(test)]
pub fn while_held(f: impl FnOnce()) -> (Connection, std::ops::RangeInclusive<i64>) {
    let other = super::open_waiting(&super::path(), Duration::from_secs(600)).unwrap();
    other.execute_batch("BEGIN IMMEDIATE").unwrap();
    let before = crate::util::now_ms();
    f();
    let after = crate::util::now_ms();
    while crate::util::now_ms() == after {
        std::thread::yield_now();
    }
    other.execute_batch("COMMIT").unwrap();
    notes_written();
    (other, before..=after)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ledger::{meta, open, set_meta};

    const HANGS: Duration = Duration::from_secs(600);

    /// Notes `value` in `notes`, and hears whether it was written.
    fn set(notes: &Notes, value: &'static str) -> Receiver<Result<()>> {
        let (tx, rx) = channel();
        notes.note(Box::new(move |db| set_meta(db, "noted", value)), Box::new(move |kept| tx.send(kept).unwrap()));
        rx
    }

    #[test]
    fn a_note_waits_out_anothers_write_and_nobody_waits_for_it() {
        let dir = crate::fixtures::scratch("ledger-notes-held");
        let path = dir.join("ledger.sqlite");
        let other = open(&path).unwrap();
        other.execute_batch("BEGIN IMMEDIATE").unwrap();
        let notes = Notes::start(path);
        let (first, second) = (set(&notes, "first"), set(&notes, "second"));
        // Both are taken while the lock is held, and neither is written or given up on. A server
        // ending now says how many it leaves.
        assert_eq!(notes.finish(Duration::ZERO), 2);
        assert_eq!(meta(&other, "noted").unwrap(), None);
        other.execute_batch("COMMIT").unwrap();
        assert_eq!(notes.finish(HANGS), 0);
        first.recv().unwrap().unwrap();
        second.recv().unwrap().unwrap();
        assert_eq!(meta(&other, "noted").unwrap().as_deref(), Some("second"), "in the order they came");
    }

    /// The thread reading the records in held the lock for longer than `open` waits (2026-12-23,
    /// 2026-12-27), and what was noted beside it wasn't kept.
    #[test]
    fn a_note_waits_out_a_longer_write_than_others_do() {
        let dir = crate::fixtures::scratch("ledger-notes-wait");
        let path = dir.join("ledger.sqlite");
        let waits = |db: &Connection| db.query_row("PRAGMA busy_timeout", [], |r| r.get::<_, i64>(0)).unwrap();
        let mut db = None;
        assert_eq!(waits(opened(&mut db, &path).unwrap()), WAIT.as_millis() as i64);
        assert!(WAIT.as_millis() as i64 > waits(&open(&path).unwrap()));
    }

    #[test]
    fn a_ledger_that_wouldnt_open_is_tried_again_with_the_next_note() {
        let dir = crate::fixtures::scratch("ledger-notes-unopened");
        // A folder where the file goes can't be opened as one.
        let path = dir.join("ledger.sqlite");
        std::fs::create_dir(&path).unwrap();
        let notes = Notes::start(path.clone());
        let why = set(&notes, "lost").recv().unwrap().unwrap_err();
        assert!(format!("{why:#}").contains("Couldn't open"), "{why:#}");
        std::fs::remove_dir(&path).unwrap();
        set(&notes, "kept").recv().unwrap().unwrap();
        assert_eq!(meta(&open(&path).unwrap(), "noted").unwrap().as_deref(), Some("kept"));
    }

    #[test]
    fn a_note_after_the_thread_has_stopped_is_told_so_and_not_waited_for() {
        let dir = crate::fixtures::scratch("ledger-notes-stopped");
        let notes = Notes::start(dir.join("ledger.sqlite"));
        notes.note(Box::new(|_| panic!("a write that panics, for the test")), Box::new(|_| {}));
        // The panic takes the thread, and the notes waiting on it are dropped or refused.
        assert_eq!(notes.finish(HANGS), 0);
        assert!(!set(&notes, "late").recv().is_ok_and(|kept| kept.is_ok()));
        assert_eq!(notes.finish(HANGS), 0);
    }
}
