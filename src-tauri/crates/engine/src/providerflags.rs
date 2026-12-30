//! The checked prefix of each append-only provider record. Cold readers still inspect their
//! tails; this cache keeps old unflagged history from being read again at every launch or
//! settings reload. Reader scans flush together through store.rs, merging with other processes.
//! A changed file identity, truncation or same-length rewrite starts over. Bump the filename
//! when the harnesses' flag rules change, so an older negative result cannot hide a new signal.
//! v2 (2026-12-29) flags only a refusal that ended its turn, where v1 flagged one its agent went on
//! after too: what v1 found unflagged still is, so only what it flagged is read again (`from_v1`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;
use serde::{Deserialize, Serialize};

const WHAT: &str = "checked provider records";
type Entries = BTreeMap<PathBuf, Entry>;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
struct Stamp {
    len: u64,
    modified: Option<SystemTime>,
    created: Option<SystemTime>,
}

impl Stamp {
    fn read(path: &Path) -> std::io::Result<Self> {
        let m = std::fs::metadata(path)?;
        Ok(Self { len: m.len(), modified: m.modified().ok(), created: m.created().ok() })
    }

    fn follows(&self, before: &Self) -> bool {
        self.created == before.created && (self == before || self.len > before.len)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
struct Entry {
    stamp: Stamp,
    end: u64,
    flagged: bool,
}

/// Only trust a result for the same prefix, or one extended by an append. Failed reads are
/// never cached as unflagged. `floor` may skip bytes the incremental parser already checked.
fn checked(before: Option<&Entry>, stamp: Stamp, floor: u64, end: u64, scan: impl FnOnce(u64, u64) -> std::io::Result<bool>) -> std::io::Result<Entry> {
    let before = before.filter(|p| stamp.follows(&p.stamp) && p.end <= end);
    let from = before.map_or(floor, |p| p.end.max(floor));
    let flagged = before.is_some_and(|p| p.flagged) || (from < end && scan(from, end)?);
    Ok(Entry { stamp, end, flagged })
}

#[derive(Default)]
struct Cache {
    entries: Entries,
    pending: Entries,
}

fn path() -> PathBuf { crate::config::support_dir().join("provider-flags-v2.json") }

fn cache() -> &'static Mutex<Cache> {
    static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(load(&path(), &crate::config::support_dir().join("provider-flags-v1.json"))))
}

/// What's kept in `path`, or, until that's written, what `v1` found.
fn load(path: &Path, v1: &Path) -> Cache {
    if path.exists() {
        return Cache { entries: crate::store::load_whole(path, WHAT), ..Cache::default() };
    }
    // Retire after v0.70, with `from_v1`: v0.68 is the first to write v2, and a Mac that comes to
    // it later than that only has its records read whole once more. v1 is left where it is, for a
    // build from before v2 run beside this one.
    let entries = from_v1(crate::store::load_whole(v1, WHAT));
    // To be written whole with the first scan's: the next launch reads only `path`.
    Cache { pending: entries.clone(), entries }
}

fn from_v1(mut entries: Entries) -> Entries {
    entries.retain(|_, e| !e.flagged);
    entries
}

pub fn before(path: &Path, floor: u64, end: u64, markers: &[&str], flagged: impl Fn(&serde_json::Value) -> bool) -> bool {
    // Parser fixtures mustn't read or change this Mac's cache; the cache has its own tests.
    if crate::os::in_tests() { return crate::util::flagged_before(path, floor, end, markers, flagged).unwrap_or(false); }
    let Ok(stamp) = Stamp::read(path) else { return false };
    let prior = cache().lock().unwrap_or_else(|e| e.into_inner()).entries.get(path).cloned();
    // Don't hold the cache lock over file reads: the harness readers parse in parallel.
    let Ok(entry) = checked(prior.as_ref(), stamp.clone(), floor, end, |from, to| crate::util::flagged_before(path, from, to, markers, flagged)) else { return false };
    let found = entry.flagged;
    if prior.as_ref() != Some(&entry) && Stamp::read(path).ok().as_ref() == Some(&stamp) {
        let mut c = cache().lock().unwrap_or_else(|e| e.into_inner());
        c.entries.insert(path.to_path_buf(), entry.clone());
        c.pending.insert(path.to_path_buf(), entry);
    }
    found
}

fn save(path: &Path, pending: &Entries) -> anyhow::Result<Entries> {
    crate::store::change(path, WHAT, |entries: &mut Entries| {
        entries.extend(pending.clone());
        // Deleted or archived records mustn't accumulate forever. An unreadable path stays:
        // lack of permission is not evidence the record was deleted.
        entries.retain(|p, _| p.try_exists().unwrap_or(true));
        true
    })
}

fn flush_cache(cache: &Mutex<Cache>, persist: impl FnOnce(&Entries) -> anyhow::Result<Entries>) {
    let snapshot = {
        let c = cache.lock().unwrap_or_else(|e| e.into_inner());
        if c.pending.is_empty() {
            return;
        }
        c.pending.clone()
    };
    if let Ok(mut entries) = persist(&snapshot) {
        let mut c = cache.lock().unwrap_or_else(|e| e.into_inner());
        // Keep entries added or advanced by another reader while `persist` was writing.
        c.pending.retain(|k, v| snapshot.get(k) != Some(v));
        entries.extend(c.pending.clone());
        c.entries = entries;
    }
}

/// One write after a reader's scan, including when a snapshot exits immediately afterwards.
/// Unreadable cache files stay untouched and produce the usual store notice.
pub fn flush() {
    if crate::os::in_tests() { return; }
    static FLUSHING: Mutex<()> = Mutex::new(());
    let _guard = FLUSHING.lock().unwrap_or_else(|e| e.into_inner());
    let p = path();
    flush_cache(cache(), |pending| crate::store::noted(&p, save(&p, pending)));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stamp(len: u64, tick: u64) -> Stamp {
        Stamp { len, modified: Some(SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(tick)), created: Some(SystemTime::UNIX_EPOCH) }
    }

    #[test]
    fn restarts_and_appends_reuse_only_the_checked_prefix() {
        let dir = crate::store::test_dir("provider-flag-cache");
        let path = dir.join("flags.json");
        let key = dir.join("atlas.jsonl");
        std::fs::write(&key, "").unwrap();
        let first = checked(None, stamp(100, 1), 0, 80, |from, to| { assert_eq!((from, to), (0, 80)); Ok(false) }).unwrap();
        save(&path, &Entries::from([(key.clone(), first)])).unwrap();
        let entries: Entries = crate::store::read(&path, WHAT).unwrap().unwrap();
        let same = checked(entries.get(&key), stamp(100, 1), 0, 80, |_, _| panic!("unchanged history was read again")).unwrap();
        let more = checked(Some(&same), stamp(200, 2), 0, 180, |from, to| { assert_eq!((from, to), (80, 180)); Ok(true) }).unwrap();
        assert!(more.flagged);
        assert!(checked(Some(&more), stamp(300, 3), 0, 280, |_, _| panic!("known flag was scanned again")).unwrap().flagged);
        for changed in [stamp(90, 2), stamp(100, 2), Stamp { created: None, ..stamp(200, 2) }] {
            let read = checked(Some(&same), changed, 0, 70, |from, _| { assert_eq!(from, 0); Ok(true) }).unwrap();
            assert!(read.flagged);
        }
        assert!(checked(Some(&same), stamp(200, 2), 0, 180, |_, _| Err(std::io::ErrorKind::UnexpectedEof.into())).is_err());
        // A snapshot and the app merge their entries; a broken file is never overwritten.
        let other = dir.join("kestrel.jsonl");
        std::fs::write(&other, "").unwrap();
        save(&path, &Entries::from([(other.clone(), more)])).unwrap();
        assert_eq!(crate::store::read::<Entries>(&path, WHAT).unwrap().unwrap().len(), 2);
        std::fs::remove_file(&other).unwrap();
        assert_eq!(save(&path, &Entries::new()).unwrap().len(), 1);
        std::fs::write(&path, "{").unwrap();
        assert!(save(&path, &entries).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn only_what_v1_flagged_is_read_again() {
        let dir = crate::store::test_dir("provider-flag-v1");
        let (v1, v2) = (dir.join("v1.json"), dir.join("v2.json"));
        let (clear, flagged) = (dir.join("atlas.jsonl"), dir.join("kestrel.jsonl"));
        let entry = |flagged| Entry { stamp: stamp(100, 1), end: 80, flagged };
        for key in [&clear, &flagged] {
            std::fs::write(key, "").unwrap();
        }
        save(&v1, &Entries::from([(clear.clone(), entry(false)), (flagged.clone(), entry(true))])).unwrap();
        let cache = Mutex::new(load(&v2, &v1));
        assert_eq!(cache.lock().unwrap().entries, Entries::from([(clear.clone(), entry(false))]));
        // The first write holds them all, so the next launch, which reads only v2, has them.
        flush_cache(&cache, |pending| save(&v2, pending));
        save(&v1, &Entries::from([(clear.clone(), entry(true))])).unwrap();
        assert_eq!(load(&v2, &v1).entries, Entries::from([(clear, entry(false))]));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn flush_releases_cache_lock_and_keeps_concurrent_updates() {
        let a = PathBuf::from("/tmp/a.jsonl");
        let b = PathBuf::from("/tmp/b.jsonl");
        let c_path = PathBuf::from("/tmp/c.jsonl");
        let e1 = Entry { stamp: stamp(100, 1), end: 80, flagged: false };
        let e2 = Entry { stamp: stamp(200, 2), end: 180, flagged: true };
        let e3 = Entry { stamp: stamp(50, 1), end: 40, flagged: false };
        let cache = Mutex::new(Cache {
            entries: Entries::from([(a.clone(), e1.clone()), (b.clone(), e1.clone())]),
            pending: Entries::from([(a.clone(), e1.clone()), (b.clone(), e1.clone())]),
        });
        flush_cache(&cache, |snapshot| {
            assert_eq!(snapshot.len(), 2);
            // The cache lock must not be held while disk I/O runs.
            let mut guard = cache.try_lock().expect("cache lock must be released during persist");
            guard.entries.insert(b.clone(), e2.clone());
            guard.pending.insert(b.clone(), e2.clone());
            guard.entries.insert(c_path.clone(), e3.clone());
            guard.pending.insert(c_path.clone(), e3.clone());
            Ok(snapshot.clone())
        });
        let guard = cache.lock().unwrap();
        assert!(!guard.pending.contains_key(&a), "unchanged flushed entry is cleared");
        assert_eq!(guard.pending.get(&b), Some(&e2), "entry updated mid-flush stays pending");
        assert_eq!(guard.pending.get(&c_path), Some(&e3), "entry added mid-flush stays pending");
        assert_eq!(guard.entries.get(&a), Some(&e1));
        assert_eq!(guard.entries.get(&b), Some(&e2), "newer entry overrides flushed snapshot");
        assert_eq!(guard.entries.get(&c_path), Some(&e3));
    }
}
