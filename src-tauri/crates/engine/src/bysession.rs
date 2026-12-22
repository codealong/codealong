//! A file of what agents put on sessions, by the session's key, while the session hasn't moved
//! on: tags (tags.rs) and replies suggested (suggestions.rs) are each one, and so are the files
//! each presented (presented.rs), which stay whatever it does. Putting one on in
//! place of another, taking away those not put on again since a time while keeping what moved
//! each session on in their place (`Kept::gone`, for `codealong changes`), leaving out what's
//! older than a week as the file changes, and the file as last read, read again when it changes.
//! Each file keeps its own name, lock and copy: a `File` of its own, in a static.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

use anyhow::Result;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::board::MovedOn;
use crate::store;

/// What's put on a session, with when.
pub trait Stamped {
    /// When it was put on, by the clock of the session's Mac.
    fn at(&self) -> i64;
}

/// What such a file holds.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Kept<T> {
    /// By the key of the session it's on.
    #[serde(default = "BTreeMap::new")]
    pub sessions: BTreeMap<String, T>,
    /// What moved on the sessions whose ones the engine took away (`File::forget`), by their
    /// keys, until they're given one again, and a week at most.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub gone: BTreeMap<String, MovedOn>,
}

// By hand: derived, it would ask what's put on to have a default too.
impl<T> Default for Kept<T> {
    fn default() -> Self {
        Kept { sessions: BTreeMap::new(), gone: BTreeMap::new() }
    }
}

/// One such file: what it holds, for the error when it doesn't read as that; how long what's put
/// on is kept; and the copy last read, by the file's time and length.
pub struct File<T> {
    what: &'static str,
    keep_ms: i64,
    cache: Mutex<Option<((i64, u64), Arc<Kept<T>>)>>,
}

impl<T> File<T> {
    pub const fn new(what: &'static str, keep_ms: i64) -> Self {
        File { what, keep_ms, cache: Mutex::new(None) }
    }
}

impl<T: Stamped + Clone + PartialEq + Serialize + DeserializeOwned> File<T> {
    /// Puts `item` on the session `key`, in place of any it had, or with none takes its away, and
    /// forgets what moved it on before. Says whether that changed anything.
    pub fn set(&self, path: &Path, key: &str, item: Option<T>, now: i64) -> Result<bool> {
        let mut changed = false;
        self.change(path, now, |s| {
            let moved = s.gone.remove(key).is_some();
            changed = match item {
                Some(t) => s.sessions.insert(key.to_string(), t.clone()).is_none_or(|old| old != t),
                None => s.sessions.remove(key).is_some(),
            };
            changed || moved
        })?;
        Ok(changed)
    }

    /// Puts on the session `key` what `f` makes of what it had, read and written in one step.
    pub fn update(&self, path: &Path, key: &str, now: i64, f: impl FnOnce(Option<T>) -> T) -> Result<()> {
        self.change(path, now, |s| {
            let was = s.sessions.remove(key);
            s.sessions.insert(key.to_string(), f(was));
            true
        })
    }

    /// Takes away what's on these sessions, when it was put on at the time given with each, so
    /// that what's been put on again since stays, keeping what moved each session on in its
    /// place. Says whether that changed anything.
    pub fn forget(&self, path: &Path, stale: &[(String, i64, MovedOn)], now: i64) -> Result<bool> {
        let mut changed = false;
        self.change(path, now, |s| {
            for (key, at, moved) in stale {
                if s.sessions.get(key).is_some_and(|t| t.at() == *at) {
                    s.sessions.remove(key);
                    s.gone.insert(key.clone(), *moved);
                    changed = true;
                }
            }
            changed
        })?;
        Ok(changed)
    }

    /// Reads the file, changes it and writes it back in one step under its lock, leaving out
    /// what's older than its keep, unless `f` says nothing changed. A file that doesn't parse is
    /// an error and is left as it is. The copy last read is dropped, so the board shows the change
    /// at once.
    fn change(&self, path: &Path, now: i64, f: impl FnOnce(&mut Kept<T>) -> bool) -> Result<()> {
        let keep = self.keep_ms;
        let done = store::change(path, self.what, |s: &mut Kept<T>| {
            let changed = f(s);
            if changed {
                s.sessions.retain(|_, t| now - t.at() < keep);
                s.gone.retain(|_, m| now - m.at() < keep);
            }
            changed
        });
        *self.cache.lock().unwrap_or_else(|e| e.into_inner()) = None;
        store::noted(path, done).map(|_| ())
    }

    /// The file as last read, read again when it changed on disk. One that doesn't parse shows as
    /// nothing put on.
    pub fn current(&self, path: &Path) -> Arc<Kept<T>> {
        let stamp = std::fs::metadata(path).ok().map(|m| (crate::util::mtime_ms(path).unwrap_or(0), m.len())).unwrap_or((0, 0));
        let mut slot = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((at, kept)) = slot.as_ref() {
            if *at == stamp {
                return kept.clone();
            }
        }
        let kept = Arc::new(if stamp == (0, 0) { Kept::default() } else { store::read_or_default(path) });
        *slot = Some((stamp, kept.clone()));
        kept
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
    struct Put {
        at: i64,
    }

    impl Stamped for Put {
        fn at(&self) -> i64 {
            self.at
        }
    }

    /// tags.json and suggestions.json read and write as they did before they shared this: the
    /// sessions always, what moved them on only when there's some, and a file with neither reads
    /// as nothing put on.
    #[test]
    fn a_file_keeps_the_shape_tags_and_suggestions_had() {
        let mut kept = Kept::<Put>::default();
        kept.sessions.insert("claude:claude:a".into(), Put { at: 7 });
        assert_eq!(serde_json::to_string(&kept).unwrap(), r#"{"sessions":{"claude:claude:a":{"at":7}}}"#);
        assert_eq!(serde_json::from_str::<Kept<Put>>("{}").unwrap(), Kept::default());
    }
}
