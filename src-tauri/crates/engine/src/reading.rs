//! The conversations your windows are reading, by the files their sessions' records are in, so
//! each window is told as soon as one grows (`record-grew`) and reads what's new
//! (actions/prompts.rs `newer`). A window otherwise reads it as the board says the session did something: a
//! new line waited for the watcher's batch to go quiet, the engine's thread, the board and its
//! push, a second in the middle and three at worst (2026-12-25), and a turn's steps came in lumps.
//!
//! It's known by the reads: a session's record is watched for from its first until none has asked
//! for it in `KEPT_MS`, when the board still says. Nothing is read here. A database holds every
//! session of an account, so a change to one says nothing of which, and those go by the board
//! alone, as another device's sessions do.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::Serialize;

use crate::engine::Handle;
use crate::harness;

/// How long after its last read a conversation counts as read.
const KEPT_MS: i64 = 10 * 60_000;
/// How long until the files of one whose record wasn't there yet are looked for again.
const LOOK_AGAIN_MS: i64 = 5_000;

/// What the windows are told as a session's record grows.
#[derive(Serialize)]
struct Grew<'a> {
    key: &'a str,
}

/// A conversation being read: the files its record is in, and when it was last read and its files
/// last looked for.
struct Open {
    files: Vec<PathBuf>,
    read: i64,
    looked: i64,
}

#[derive(Default)]
struct Reading(HashMap<String, Open>);

impl Reading {
    /// Notes a read of the session `key`: whether its record's files are still to be found.
    fn read(&mut self, key: &str, now: i64) -> bool {
        self.0.retain(|_, o| now - o.read < KEPT_MS);
        let o = self.0.entry(key.to_string()).or_insert(Open { files: Vec::new(), read: now, looked: i64::MIN / 2 });
        o.read = now;
        let look = o.files.is_empty() && now - o.looked >= LOOK_AGAIN_MS;
        if look {
            o.looked = now;
        }
        look
    }

    fn found(&mut self, key: &str, files: Vec<PathBuf>) {
        if let Some(o) = self.0.get_mut(key) {
            o.files = files;
        }
    }

    /// The sessions being read whose records are among `paths`.
    fn grown(&self, paths: &[PathBuf], now: i64) -> Vec<&str> {
        self.0.iter().filter(|(_, o)| now - o.read < KEPT_MS && o.files.iter().any(|f| paths.contains(f))).map(|(k, _)| k.as_str()).collect()
    }
}

static READING: Mutex<Option<Reading>> = Mutex::new(None);

fn reading<T>(f: impl FnOnce(&mut Reading) -> T) -> Option<T> {
    READING.lock().ok().map(|mut r| f(r.get_or_insert_default()))
}

/// A window read the conversation of `key`, a session on this device. Its record's files are found
/// off its read's thread: a harness can walk its folders for them.
pub(crate) fn note(engine: &Handle, key: &str) {
    if reading(|r| r.read(key, crate::util::now_ms())) != Some(true) {
        return;
    }
    let (engine, key) = (engine.clone(), key.to_string());
    crate::throttle::background("codealong-reading", move || (files_of(&engine, &key), key), |found| {
        if let Some((files, key)) = found {
            reading(|r| r.found(&key, files));
        }
    });
}

/// The files the session `key`'s record is in, but for a database, by the paths the watcher has
/// for them too: a folder on the way can be a link.
fn files_of(engine: &Handle, key: &str) -> Vec<PathBuf> {
    let (board, archived) = engine.snapshot();
    let Ok(cfg) = crate::config::current() else { return Vec::new() };
    let Ok((s, account)) = harness::find_with(&board, &archived, &cfg, key) else { return Vec::new() };
    let adapter = harness::adapter(s.harness);
    let database = |p: &Path| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| adapter.databases().contains(&n));
    let mut files: Vec<PathBuf> = adapter.records(&account, s).into_iter().filter(|p| !database(p) && p.is_file()).collect();
    let real: Vec<PathBuf> = files.iter().filter_map(|p| dunce::canonicalize(p).ok()).filter(|p| !files.contains(p)).collect();
    files.extend(real);
    files
}

/// The watcher saw `paths` change: the windows are told which conversations they're reading grew.
/// On the watcher's own thread, ahead of the engine's batches, so it only looks them up.
pub(crate) fn changed(paths: &[PathBuf]) {
    let now = crate::util::now_ms();
    let grown = reading(|r| if r.0.is_empty() { Vec::new() } else { r.grown(paths, now).into_iter().map(String::from).collect() }).unwrap_or_default();
    for key in &grown {
        crate::views::emit("record-grew", &Grew { key });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: i64 = 1_790_200_000_000;
    fn p(s: &str) -> PathBuf {
        PathBuf::from(s)
    }

    #[test]
    fn a_conversation_being_read_is_known_by_its_records_files() {
        let mut r = Reading::default();
        assert!(r.read("claude:atlas:a", T), "its files are to be found");
        assert!(!r.read("claude:atlas:a", T + 10), "which one read is on already");
        r.found("claude:atlas:a", vec![p("/h/a.jsonl"), p("/real/a.jsonl")]);
        r.read("claude:atlas:b", T);
        r.found("claude:atlas:b", vec![p("/h/b.jsonl")]);
        assert_eq!(r.grown(&[p("/h/x"), p("/real/a.jsonl")], T + 20), ["claude:atlas:a"]);
        assert!(r.grown(&[p("/h/c.jsonl")], T + 20).is_empty());
        // One nobody reads any more isn't told of, and goes with the next read of another.
        assert!(r.grown(&[p("/h/a.jsonl")], T + 10 + KEPT_MS).is_empty());
        r.read("claude:atlas:b", T + 10 + KEPT_MS);
        assert_eq!(r.0.len(), 1);
    }

    #[test]
    fn a_record_that_isnt_there_yet_is_looked_for_again_as_its_read_goes_on() {
        let mut r = Reading::default();
        assert!(r.read("k", T));
        r.found("k", Vec::new());
        assert!(!r.read("k", T + LOOK_AGAIN_MS - 1));
        assert!(r.read("k", T + LOOK_AGAIN_MS));
        r.found("k", vec![p("/h/k.jsonl")]);
        assert!(!r.read("k", T + 60_000));
    }
}
