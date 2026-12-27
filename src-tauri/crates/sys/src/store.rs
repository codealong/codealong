//! Codealong's small JSON files next to the config (todos.json, state.json, origins.json…),
//! read, changed and written one way. The app and the `codealong` command share them, at times
//! as different builds, so three things hold for every one:
//!
//! - A file that's there but doesn't parse is an error that names it, never an empty default: an
//!   older build that meets a newer file's shape must not write its own idea of empty over it.
//! - A write goes through a temporary file beside the target with a name of its own, then a
//!   rename, so a reader never sees half a file and two writers never share a temporary file.
//! - A read-modify-write (`change`) holds an advisory lock on `<file>.lock`, which keeps other
//!   processes out as well as this one's other threads.

use std::io::Write;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use anyhow::{bail, Result};
use serde::de::DeserializeOwned;
use serde::Serialize;

/// The file's name, for messages: the folder is the same for all of them.
fn name(path: &Path) -> String {
    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
}

/// `<file><suffix>` beside the file.
fn beside(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    path.with_file_name(name)
}

/// The file's text, or none when there's no file.
pub fn text(path: &Path) -> Result<Option<String>> {
    match std::fs::read_to_string(path) {
        Ok(t) => Ok(Some(t)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => bail!("Couldn't read {}: {e}", path.display()),
    }
}

/// A file's text as a value. `what` says what the file holds ("a todo list"), for the error.
pub fn parse<T: DeserializeOwned>(path: &Path, what: &str, text: &str) -> Result<T> {
    match serde_json::from_str(text) {
        Ok(v) => Ok(v),
        Err(e) => bail!("{} doesn't read as {what} ({e}). Codealong won't change it until it does.", name(path)),
    }
}

/// The file's value, or none when there's no file. A file that doesn't parse is an error, so
/// whoever goes on to write knows not to.
pub fn read<T: DeserializeOwned>(path: &Path, what: &str) -> Result<Option<T>> {
    text(path)?.map(|t| parse(path, what, &t)).transpose()
}

/// The file's value, or the default when there's no file or it doesn't parse. For showing what
/// a file says, and for caches and the like that are fine to start over: whatever is read this
/// way and saved again replaces a file that didn't parse. A file of yours that the app keeps in
/// memory and saves whole is read with `load_whole` instead.
pub fn read_or_default<T: DeserializeOwned + Default>(path: &Path) -> T {
    std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

/// Caches a parsed JSON file across polling ticks while its on-disk `FileStamp` stays unchanged.
/// Only files whose modification time is at least `RACY_WINDOW` older than the read time are
/// cached (git's racy-clean rule), so rapid same-tick overwrites on coarse-mtime filesystems are
/// never served stale.
pub struct Cached<T> {
    slot: Mutex<Option<CachedEntry<T>>>,
}

struct CachedEntry<T> {
    path: PathBuf,
    stamp: crate::os::files::FileStamp,
    value: Arc<T>,
}

const RACY_WINDOW: Duration = Duration::from_secs(2);

impl<T> Default for Cached<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> Cached<T> {
    pub const fn new() -> Self {
        Self { slot: Mutex::new(None) }
    }

    /// Reads and caches `path` (default when missing, error when unparseable), reusing the parsed
    /// value while the file's `FileStamp` is unchanged.
    pub fn read(&self, path: &Path, what: &str) -> Result<Arc<T>>
    where
        T: DeserializeOwned + Default,
    {
        self.read_at(path, what, SystemTime::now(), false)
    }

    /// Like `read`, returning the default instead of an error when `path` cannot be read or parsed
    /// (never caching a failed parse).
    pub fn read_or_default(&self, path: &Path) -> Arc<T>
    where
        T: DeserializeOwned + Default,
    {
        self.read_at(path, "", SystemTime::now(), true).unwrap_or_else(|_| Arc::new(T::default()))
    }

    fn read_at(&self, path: &Path, what: &str, now: SystemTime, lenient: bool) -> Result<Arc<T>>
    where
        T: DeserializeOwned + Default,
    {
        if let Some(current) = crate::os::files::stamp(path) {
            let g = self.slot.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(entry) = g.as_ref() {
                if entry.path == path && entry.stamp == current {
                    return Ok(Arc::clone(&entry.value));
                }
            }
        }
        let mut f = match std::fs::File::open(path) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                *self.slot.lock().unwrap_or_else(|e| e.into_inner()) = None;
                return Ok(Arc::new(T::default()));
            }
            Err(_) if lenient => return Ok(Arc::new(T::default())),
            Err(e) => bail!("Couldn't read {}: {e}", path.display()),
        };
        let file_stamp = crate::os::files::stamp_file(&f);
        let mut text = String::new();
        if let Err(e) = std::io::Read::read_to_string(&mut f, &mut text) {
            if lenient {
                return Ok(Arc::new(T::default()));
            }
            bail!("Couldn't read {}: {e}", path.display());
        }
        let value = match parse::<T>(path, what, &text) {
            Ok(v) => v,
            Err(_) if lenient => return Ok(Arc::new(T::default())),
            Err(e) => return Err(e),
        };
        let arc = Arc::new(value);
        if let Some(st) = file_stamp.filter(|s| s.modified.is_some_and(|m| now.duration_since(m).is_ok_and(|age| age >= RACY_WINDOW))) {
            *self.slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(CachedEntry {
                path: path.to_path_buf(),
                stamp: st,
                value: Arc::clone(&arc),
            });
        }
        Ok(arc)
    }
}

/// Moves `path` to `<path>.1` once it reaches `max_bytes`, keeping one old copy so a log file
/// stays bounded on disk.
pub fn rotate_log(path: &Path, max_bytes: u64) {
    if std::fs::metadata(path).is_ok_and(|m| m.len() >= max_bytes) {
        let mut rotated = path.as_os_str().to_owned();
        rotated.push(".1");
        let _ = std::fs::rename(path, rotated);
    }
}

/// Writes a file in one step: a temporary file beside it, then a rename over it.
pub fn write(path: &Path, bytes: impl AsRef<[u8]>) -> Result<()> {
    put(path, bytes.as_ref(), 0o666, false)
}

/// `write`, for a file only you may read.
pub fn write_private(path: &Path, bytes: impl AsRef<[u8]>) -> Result<()> {
    put(path, bytes.as_ref(), 0o600, false)
}

/// `write_private`, synced to disk before rename: for harness settings and state files.
pub fn write_private_synced(path: &Path, bytes: impl AsRef<[u8]>) -> Result<()> {
    put(path, bytes.as_ref(), 0o600, true)
}

/// Writes a value as indented JSON, in one step.
pub fn save<T: Serialize + ?Sized>(path: &Path, value: &T) -> Result<()> {
    write(path, serde_json::to_vec_pretty(value)?)
}

fn put(path: &Path, bytes: &[u8], mode: u32, sync: bool) -> Result<()> {
    // Named by process and write: two writers of one file, in one process or two, each have
    // their own, where a shared `<file>.tmp` let one rename the other's half-written text.
    static WRITES: AtomicU64 = AtomicU64::new(0);
    let tmp = beside(path, &format!(".{}.{}.tmp", std::process::id(), WRITES.fetch_add(1, Ordering::Relaxed)));
    let done = (|| {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        // One a process of the same number left behind would keep its own permissions.
        let _ = std::fs::remove_file(&tmp);
        let mut f = crate::os::files::create_mode(std::fs::OpenOptions::new().write(true).create_new(true), mode).open(&tmp)?;
        f.write_all(bytes)?;
        if sync {
            f.sync_all()?;
        }
        drop(f);
        std::fs::rename(&tmp, path)
    })();
    if let Err(e) = done {
        let _ = std::fs::remove_file(&tmp);
        bail!("Couldn't write {}: {e}", path.display());
    }
    Ok(())
}

/// An advisory lock on `<file>.lock`, held through a read-modify-write of the file so no two
/// writers, here or in another process, write over each other's change. Released when dropped.
/// Whoever holds it must not ask for it again (nor call `change` on the file): each asking
/// opens the lock's file anew, and would wait on itself.
pub struct Lock(#[allow(dead_code)] std::fs::File);

pub fn lock(path: &Path) -> Result<Lock> {
    let open = || {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::OpenOptions::new().create(true).write(true).open(beside(path, ".lock"))
    };
    let f = match open() {
        Ok(f) => f,
        Err(e) => bail!("Couldn't lock {}: {e}", name(path)),
    };
    // Waits for the other holder.
    while let Err(e) = f.lock() {
        // A signal that arrives while it waits isn't a reason to give up.
        if e.kind() != std::io::ErrorKind::Interrupted {
            bail!("Couldn't lock {}: {e}", name(path));
        }
    }
    Ok(Lock(f))
}

/// Reads the file under its lock (the default when there's none yet), lets `f` change the
/// value, and saves it when `f` says it changed. Returns the value as it is afterwards. A file
/// that doesn't parse is an error and is left as it is.
pub fn change<T: DeserializeOwned + Serialize + Default>(path: &Path, what: &str, f: impl FnOnce(&mut T) -> bool) -> Result<T> {
    let _lock = lock(path)?;
    let mut value: T = read(path, what)?.unwrap_or_default();
    if f(&mut value) {
        save(path, &value)?;
    }
    Ok(value)
}

/// Files `load_whole` found there and couldn't read, with why: nothing saves over them.
static UNREAD: Mutex<BTreeMap<PathBuf, String>> = Mutex::new(BTreeMap::new());

/// Reads a file of yours that a part of the app reads once, keeps in memory and saves whole as
/// it changes (`save_whole`): the cards pinned to the desktop, the sessions kept there, the
/// devices linked with this one, Jev's answers about todos. The default when there's no file.
/// One that's there and doesn't read is the default too, so that part starts empty, but the
/// file is remembered and left as it is (`save_whole` won't write over it), and a notice says
/// why (`problems`).
pub fn load_whole<T: DeserializeOwned + Default>(path: &Path, what: &str) -> T {
    let mut unread = UNREAD.lock().unwrap_or_else(|e| e.into_inner());
    match read(path, what) {
        Ok(value) => {
            unread.remove(path);
            value.unwrap_or_default()
        }
        Err(e) => {
            let why = format!("{e:#}");
            unread.insert(path.to_path_buf(), why.clone());
            let _ = noted(path, Err::<(), _>(anyhow::anyhow!(why)));
            T::default()
        }
    }
}

/// Whether `load_whole` found the file there and couldn't read it: what was loaded from it is
/// the default, not what the file holds.
pub fn unread(path: &Path) -> bool {
    UNREAD.lock().unwrap_or_else(|e| e.into_inner()).contains_key(path)
}

/// Saves the whole of a value `load_whole` read, in one step, and notes how it went (`noted`),
/// for a part of the app that saves in the background. Refused while the file is one that didn't
/// read when it was loaded: what's in memory started from empty, so saving it would lose what
/// the file holds. Once that file is gone (removed by hand), there's nothing left to lose.
pub fn save_whole<T: Serialize + DeserializeOwned>(path: &Path, value: &T) -> Result<()> {
    save_whole_with(path, value, |bytes| write(path, bytes))
}

/// `save_whole`, for a file only you may read.
pub fn save_whole_private<T: Serialize + DeserializeOwned>(path: &Path, value: &T) -> Result<()> {
    save_whole_with(path, value, |bytes| write_private(path, bytes))
}

fn save_whole_with<T: Serialize + DeserializeOwned>(path: &Path, value: &T, write: impl FnOnce(Vec<u8>) -> Result<()>) -> Result<()> {
    let mut unread = UNREAD.lock().unwrap_or_else(|e| e.into_inner());
    let done = match unread.get(path) {
        Some(why) if path.symlink_metadata().is_ok() => {
            // Fixed by hand since, it holds what this run never read, so it's still not written
            // over; read again at the next launch, it's used as it is.
            if read::<T>(path, "").is_ok() {
                Err(anyhow::anyhow!("{} was fixed after Codealong found it didn't read; quit and reopen Codealong to use it. Until then, changes to it aren't saved.", name(path)))
            } else {
                Err(anyhow::anyhow!("{why} Until then, changes to it aren't saved."))
            }
        }
        _ => {
            unread.remove(path);
            serde_json::to_vec_pretty(value).map_err(Into::into).and_then(write)
        }
    };
    noted(path, done)
}

/// Changes nobody waited on that couldn't be made, by file, with the file's time and size then.
static FAILED: Mutex<BTreeMap<PathBuf, (Stamp, String)>> = Mutex::new(BTreeMap::new());

type Stamp = Option<(Option<SystemTime>, u64)>;

fn stamp(path: &Path) -> Stamp {
    std::fs::metadata(path).ok().map(|m| (m.modified().ok(), m.len()))
}

/// Notes how a change went that was made in the background, where nobody waits to hear its
/// error: a failure is kept for `problems`, which the engine says as notices, until a change to
/// the file goes through. Returns the result as it came.
pub fn noted<T>(path: &Path, done: Result<T>) -> Result<T> {
    let mut failed = FAILED.lock().unwrap_or_else(|e| e.into_inner());
    match &done {
        Ok(_) => {
            failed.remove(path);
        }
        Err(e) => {
            failed.insert(path.to_path_buf(), (stamp(path), format!("{e:#}")));
        }
    }
    done
}

/// The files in a folder whose last noted change couldn't be made, each by name with why. Only
/// while the file is as it was then: one fixed or deleted since is no problem any more.
pub fn problems(dir: &Path) -> Vec<(String, String)> {
    let failed = FAILED.lock().unwrap_or_else(|e| e.into_inner());
    failed.iter().filter(|(p, (at, _))| p.parent() == Some(dir) && stamp(p) == *at).map(|(p, (_, why))| (name(p), why.clone())).collect()
}

/// A folder of a test's own under the temporary folder, emptied.
#[cfg(any(test, feature = "in-tests"))]
pub fn test_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("codealong-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }

    #[test]
    fn a_missing_file_reads_as_none_and_changes_from_the_default() {
        let dir = test_dir("store-missing");
        let path = dir.join("sub/list.json");
        assert_eq!(text(&path).unwrap(), None);
        assert_eq!(read::<Vec<String>>(&path, "a list").unwrap(), None);
        assert!(read_or_default::<Vec<String>>(&path).is_empty());
        // Nothing is written, nor the file made, when nothing changed.
        assert!(change(&path, "a list", |_: &mut Vec<String>| false).unwrap().is_empty());
        assert!(!path.exists());
        let after = change(&path, "a list", |l: &mut Vec<String>| {
            l.push("a".into());
            true
        });
        assert_eq!(after.unwrap(), ["a"]);
        assert_eq!(read::<Vec<String>>(&path, "a list").unwrap().unwrap(), ["a"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_file_that_does_not_parse_is_an_error_and_is_left_as_it_is() {
        let dir = test_dir("store-unreadable");
        let path = dir.join("list.json");
        // Another build's shape, and a write cut short.
        for bytes in [r#"{"version": 2, "items": ["a"]}"#, r#"["a", "b"#, ""] {
            std::fs::write(&path, bytes).unwrap();
            let e = read::<Vec<String>>(&path, "a list").unwrap_err().to_string();
            assert!(e.starts_with("list.json doesn't read as a list (") && e.ends_with("Codealong won't change it until it does."), "{e}");
            let mut ran = false;
            let e = change(&path, "a list", |l: &mut Vec<String>| {
                ran = true;
                l.push("c".into());
                true
            });
            assert!(e.unwrap_err().to_string().starts_with("list.json doesn't read as a list"));
            assert!(!ran, "the change isn't made to an empty stand-in");
            assert_eq!(std::fs::read_to_string(&path).unwrap(), bytes);
            // Only what's shown, or fine to start over, reads as empty.
            assert!(read_or_default::<Vec<String>>(&path).is_empty());
        }
        assert_eq!(files(&dir), ["list.json", "list.json.lock"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_write_replaces_the_file_in_one_step_and_leaves_no_temporary_file() {
        let dir = test_dir("store-write");
        let path = dir.join("list.json");
        change(&path, "a list", |l: &mut Vec<String>| {
            l.push("a".into());
            true
        })
        .unwrap();
        // Indented, as these files have always been written.
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "[\n  \"a\"\n]");
        assert_eq!(files(&dir), ["list.json", "list.json.lock"]);

        // Readable as any file this process makes is, unless it's private.
        let mode = |name: &str| crate::os::files::mode_of(&std::fs::metadata(dir.join(name)).unwrap()) & 0o777;
        std::fs::write(dir.join("plain.json"), "[]").unwrap();
        write(&path, "[]").unwrap();
        write_private(&dir.join("private.json"), b"{}").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "[]");
        // Only POSIX has modes: on Windows a file in your profile is yours alone already.
        if cfg!(unix) {
            assert_eq!((mode("list.json"), mode("private.json")), (mode("plain.json"), 0o600));
        }
        std::fs::remove_file(dir.join("plain.json")).unwrap();
        assert_eq!(files(&dir), ["list.json", "list.json.lock", "private.json"]);

        // A write that can't land says which file, and leaves nothing behind.
        std::fs::create_dir(dir.join("taken.json")).unwrap();
        let e = write(&dir.join("taken.json"), "[]").unwrap_err().to_string();
        assert!(e.starts_with("Couldn't write ") && e.contains("taken.json"), "{e}");
        assert_eq!(files(&dir), ["list.json", "list.json.lock", "private.json", "taken.json"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_background_change_that_fails_is_a_problem_until_one_lands_or_the_file_is_fixed() {
        let dir = test_dir("store-problems");
        let path = dir.join("list.json");
        let add = || {
            noted(&path, change(&path, "a list", |l: &mut Vec<String>| {
                l.push("a".into());
                true
            }))
        };
        add().unwrap();
        assert!(problems(&dir).is_empty());
        std::fs::write(&path, "[").unwrap();
        let e = add().unwrap_err().to_string();
        assert_eq!(problems(&dir), [("list.json".to_string(), e)]);
        // Another folder's files aren't this one's problems.
        assert!(problems(&dir.join("sub")).is_empty());
        // Fixed by hand: no longer a problem, before any change is made.
        std::fs::write(&path, "[\"b\", \"c\"]").unwrap();
        assert!(problems(&dir).is_empty());
        std::fs::write(&path, "{").unwrap();
        add().unwrap_err();
        assert_eq!(problems(&dir).len(), 1);
        std::fs::remove_file(&path).unwrap();
        assert!(problems(&dir).is_empty());
        add().unwrap();
        assert!(problems(&dir).is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_whole_file_that_did_not_read_is_never_saved_over() {
        let dir = test_dir("store-whole");
        let path = dir.join("pins.json");
        // None yet: empty, and saved as it changes.
        assert!(load_whole::<Vec<String>>(&path, "pinned cards").is_empty());
        save_whole(&path, &vec!["a".to_string()]).unwrap();
        assert_eq!(load_whole::<Vec<String>>(&path, "pinned cards"), ["a"]);
        assert!(problems(&dir).is_empty());

        // A newer build's shape reads as empty, but stays as it is, and the notice says so.
        let newer = r#"{"version": 2, "pins": ["a"]}"#;
        std::fs::write(&path, newer).unwrap();
        assert!(load_whole::<Vec<String>>(&path, "pinned cards").is_empty());
        let said = problems(&dir);
        assert_eq!(said.len(), 1);
        assert!(said[0].1.starts_with("pins.json doesn't read as pinned cards ("), "{said:?}");
        let e = save_whole(&path, &vec!["b".to_string()]).unwrap_err().to_string();
        assert!(e.starts_with("pins.json doesn't read as pinned cards (") && e.ends_with("Until then, changes to it aren't saved."), "{e}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), newer);
        assert_eq!(problems(&dir), [("pins.json".to_string(), e)]);

        // Fixed by hand, it holds what this run never read: still not saved over until a launch reads it.
        std::fs::write(&path, r#"["a", "c"]"#).unwrap();
        let e = save_whole(&path, &vec!["b".to_string()]).unwrap_err().to_string();
        assert!(e.contains("was fixed after Codealong found it didn't read; quit and reopen Codealong"), "{e}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), r#"["a", "c"]"#);
        assert_eq!(problems(&dir).len(), 1);
        assert_eq!(load_whole::<Vec<String>>(&path, "pinned cards"), ["a", "c"]);
        save_whole(&path, &vec!["a".to_string(), "c".to_string(), "d".to_string()]).unwrap();
        assert!(problems(&dir).is_empty());

        // Removed by hand, there's nothing left to lose.
        std::fs::write(&path, "[").unwrap();
        assert!(load_whole::<Vec<String>>(&path, "pinned cards").is_empty());
        std::fs::remove_file(&path).unwrap();
        save_whole(&path, &vec!["e".to_string()]).unwrap();
        assert_eq!(load_whole::<Vec<String>>(&path, "pinned cards"), ["e"]);
        assert!(problems(&dir).is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn changes_from_two_threads_both_land() {
        let dir = test_dir("store-threads");
        let path = dir.join("list.json");
        let each = 40;
        let threads: Vec<_> = ["a", "b"]
            .into_iter()
            .map(|who| {
                let path = path.clone();
                std::thread::spawn(move || {
                    for i in 0..each {
                        change(&path, "a list", |l: &mut Vec<String>| {
                            l.push(format!("{who}{i}"));
                            true
                        })
                        .unwrap();
                    }
                })
            })
            .collect();
        for t in threads {
            t.join().unwrap();
        }
        let all: Vec<String> = read(&path, "a list").unwrap().unwrap();
        assert_eq!(all.len(), 2 * each);
        for who in ["a", "b"] {
            let of: Vec<&String> = all.iter().filter(|s| s.starts_with(who)).collect();
            assert_eq!(of.len(), each);
            assert!(of.windows(2).all(|w| w[0][1..].parse::<usize>().unwrap() < w[1][1..].parse::<usize>().unwrap()), "each thread's in its order");
        }
        assert_eq!(files(&dir), ["list.json", "list.json.lock"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn rotate_log_moves_file_once_it_reaches_the_limit() {
        let dir = test_dir("store-rotate");
        let path = dir.join("sample.log");
        let rotated = dir.join("sample.log.1");
        std::fs::write(&path, "0123456789").unwrap();
        rotate_log(&path, 20);
        assert!(path.exists() && !rotated.exists(), "under limit stays put");
        rotate_log(&path, 10);
        assert!(!path.exists());
        assert_eq!(std::fs::read_to_string(&rotated).unwrap(), "0123456789");
        std::fs::write(&path, "new-entry-0123456789").unwrap();
        rotate_log(&path, 10);
        assert_eq!(std::fs::read_to_string(&rotated).unwrap(), "new-entry-0123456789");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn cached_reuses_settled_file_and_invalidates_on_change_or_racy_write() {
        let dir = test_dir("store-cached");
        let path = dir.join("items.json");
        let cache: Cached<Vec<String>> = Cached::new();

        // Missing file returns default without poisoning the cache.
        assert!(cache.read(&path, "a list").unwrap().is_empty());

        // Freshly written file (< RACY_WINDOW old) is NOT cached, so a same-tick overwrite is seen.
        std::fs::write(&path, r#"["aaa"]"#).unwrap();
        let a = cache.read(&path, "a list").unwrap();
        assert_eq!(*a, ["aaa"]);
        std::fs::write(&path, r#"["bbb"]"#).unwrap();
        let b = cache.read(&path, "a list").unwrap();
        assert_eq!(*b, ["bbb"]);

        // Once older than RACY_WINDOW, repeated reads reuse the exact Arc without re-parsing.
        let past = SystemTime::now() - Duration::from_secs(10);
        crate::os::files::set_modified(&path, past).unwrap();
        let first = cache.read(&path, "a list").unwrap();
        let second = cache.read(&path, "a list").unwrap();
        assert!(Arc::ptr_eq(&first, &second), "settled unchanged file must hit cache");

        // Replacing the file via atomic store::save invalidates immediately.
        save(&path, &vec!["ccc".to_string()]).unwrap();
        let third = cache.read(&path, "a list").unwrap();
        assert_eq!(*third, ["ccc"]);
        assert!(!Arc::ptr_eq(&first, &third));

        // Corrupt JSON is never cached even in lenient mode.
        std::fs::write(&path, "[").unwrap();
        crate::os::files::set_modified(&path, past).unwrap();
        assert!(cache.read(&path, "a list").is_err());
        assert!(cache.read_or_default(&path).is_empty());
        std::fs::write(&path, r#"["ddd"]"#).unwrap();
        crate::os::files::set_modified(&path, past).unwrap();
        assert_eq!(*cache.read_or_default(&path), ["ddd"]);

        std::fs::remove_dir_all(&dir).unwrap();
    }
}
