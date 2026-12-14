//! The search index kept between servers: what each file read so far said, and how far it was
//! read, so a server that starts (one that became a new build, 18 to 51 times a day on a Mac where
//! Codealong is worked on) reads only what was written since, not every record again. Built from
//! scratch, the index read 5.6 GB for 1,420 files, in 7 s at a calm load and 67 to 111 s at a load
//! of 330 to 540, and search found only part of what it should until then (2026-12-07).
//!
//! It holds what was said in sessions, so it's in Codealong's cache folder, only yours to read,
//! written whole in one step (store.rs `write_private`). A file's part is taken back only while
//! it's the same file, which `catch_up` checks before it reads on: its inode (`os::files::id`; not
//! its device, numbered anew each time the Mac starts), at least as long as it was read to, not
//! written since unless it grew, and
//! the bytes just before where the read stopped as they were, kept as a digest since they're as
//! often a tool's output, which isn't kept (`FileState::mark`); otherwise it's read again from the
//! start. What the
//! warmer doesn't list now (older than `[search] days`, or gone) isn't taken back, so it isn't
//! saved again either. A saved index that doesn't read as this build's is passed over, and the
//! index built as if there were none.
//!
//! On that Mac it came to 41 MB for 1,893 files, written in 0.06 s, and the next server read
//! 0.9 MB of records where it would have read 5.7 GB (2026-12-08, a debug build at a load of 250).
//!
//! The database-backed harnesses' rows (`Adapter::said`, OpenCode's) aren't kept: a server asks
//! the database for them again as it starts, a query for the messages alone rather than a read
//! of whole records. There were none on that Mac (0.5 ms), and 20,000 messages of 2 KB in 400
//! sessions, more than a fortnight of heavy use, took 2.8 s in a debug build.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use super::{Entry, FileState, FileText, MAX_TEXT};
use crate::model::Harness;

/// What a saved index starts with, before its `Head`.
const MAGIC: &[u8; 8] = b"casearch";
/// What's kept, and how. Raise it whenever that changes, or what `Adapter::prose` takes from a
/// line does: an index saved by a build of another version is read again from the records.
const VERSION: u32 = 1;

/// Where the index is kept between servers.
pub(super) fn path() -> PathBuf {
    crate::config::cache_dir().join("search-index")
}

#[derive(Serialize, Deserialize)]
struct Head {
    version: u32,
    /// `MAX_TEXT` as it was: messages were cut to it.
    max_text: u32,
    /// When it was saved, for `Store::save_if_due`.
    saved_at: i64,
}

/// One file's part, as it's written.
#[derive(Serialize)]
struct Out<'a> {
    path: &'a str,
    key: &'a str,
    id: (u64, u64),
    modified: Option<i64>,
    offset: u64,
    mark: [u8; 32],
    entries: Vec<(i64, bool, &'a str)>,
}

/// One file's part, as it's read back.
#[derive(Deserialize)]
pub(super) struct Kept {
    path: String,
    pub(super) key: String,
    id: (u64, u64),
    modified: Option<i64>,
    offset: u64,
    mark: [u8; 32],
    entries: Vec<(i64, bool, String)>,
}

impl Kept {
    pub(super) fn path(&self) -> PathBuf {
        PathBuf::from(&self.path)
    }

    /// What the index holds for it: what it said, as read up to where the last server stopped.
    /// `catch_up` reads on from there, or from the start if it isn't the same file.
    pub(super) fn into_state(self, harness: Harness) -> FileState {
        let mut text = FileText::new(self.key);
        let entries: Vec<Entry> = self.entries.into_iter().map(|(at, you, text)| Entry::new(at, you, text)).collect();
        if !entries.is_empty() {
            text.chunks.push(Arc::from(entries));
        }
        FileState { harness, offset: self.offset, id: Some(self.id), modified: self.modified, mark: self.mark, text: Arc::new(text) }
    }
}

/// A file read so far, as `Index::kept` hands it over to be saved.
pub(super) struct Keep {
    pub(super) path: PathBuf,
    pub(super) id: (u64, u64),
    pub(super) modified: Option<i64>,
    pub(super) offset: u64,
    pub(super) mark: [u8; 32],
    pub(super) text: Arc<FileText>,
}

/// The index as it was saved, and when; none when there's none, or it doesn't read as one this
/// build saved.
pub(super) fn load(at: &Path) -> Option<(i64, Vec<Kept>)> {
    let bytes = std::fs::read(at).ok()?;
    let (head, rest) = postcard::take_from_bytes::<Head>(bytes.strip_prefix(MAGIC)?).ok()?;
    if head.version != VERSION || head.max_text as usize != MAX_TEXT {
        return None;
    }
    Some((head.saved_at, postcard::from_bytes(rest).ok()?))
}

/// Saves `files` as the index, in one step and only yours to read. How many bytes it took.
pub(super) fn save(at: &Path, saved_at: i64, files: &[Keep]) -> Result<u64> {
    let out: Vec<Out> = files
        .iter()
        .filter_map(|f| {
            Some(Out {
                path: f.path.to_str()?,
                key: &f.text.key,
                id: f.id,
                modified: f.modified,
                offset: f.offset,
                mark: f.mark,
                entries: f.text.entries().map(|e| (e.at, e.you, e.text.as_str())).collect(),
            })
        })
        .collect();
    let mut bytes = MAGIC.to_vec();
    bytes.extend(postcard::to_allocvec(&Head { version: VERSION, max_text: MAX_TEXT as u32, saved_at })?);
    bytes.extend(postcard::to_allocvec(&out)?);
    crate::store::write_private(at, &bytes)?;
    Ok(bytes.len() as u64)
}

/// Takes away what a save cut short left beside the index (store.rs names its temporary files
/// `<file>.<pid>.<n>.tmp`): a server that became a new build, or was ended, while it saved. Only
/// before this process's first save, so none of its own is under way, and none of a process
/// that's still there: a `codealong` command that searches without the server takes the index
/// back too, while the server may be saving it.
pub(super) fn clear_leftovers(at: &Path) {
    let (Some(dir), Some(name)) = (at.parent(), at.file_name().and_then(|n| n.to_str())) else { return };
    let Ok(listed) = std::fs::read_dir(dir) else { return };
    let ours = format!("{name}.");
    for f in listed.flatten() {
        let n = f.file_name();
        let Some(pid) = n.to_str().and_then(|n| n.strip_prefix(&ours)?.strip_suffix(".tmp")?.split('.').next()?.parse::<u32>().ok()) else { continue };
        if pid == std::process::id() || !crate::procs::pid_alive(pid) {
            let _ = std::fs::remove_file(f.path());
        }
    }
}
