//! What reading the command line's chats (`read_cli_chats`) keeps for the next read, by the
//! chat's folder: what each database said, and where each chat's records are.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::{cli_transcript, find_transcript, read_sidecar, Meta, Sidecar};

/// What reading the command line's chats keeps for the next read, by the chat's folder.
///
/// `read`: what each database said (`read_meta`), with when the database was last written
/// (`store_written`) when it was read. Opening a chat's database takes a millisecond or more, and
/// every read of the chats opened each one the window holds: 124 of them took 135 to 550 ms on
/// the engine's thread (2026-11-14), every couple of seconds while the app or a chat was writing.
///
/// `located`: where each chat's records are (`Located`), for every chat, in the window or not.
#[derive(Default)]
pub struct Metas {
    pub(super) read: HashMap<PathBuf, (i64, Meta)>,
    pub(super) located: HashMap<PathBuf, Located>,
}

impl Metas {
    pub fn new() -> Self {
        Self::default()
    }
}

/// What a chat's `meta.json` says and where its transcript is, as of when its database and its
/// `meta.json` were last written: looked for again only once either was written since. A chat
/// without a folder in its `meta.json` (one from before 2026.08.11, or a subagent's, which has no
/// `meta.json`) has its transcript searched for under every project's folder (`find_transcript`),
/// and every read of the chats did that for each, though they're read again whenever the app
/// writes its database, about once a minute while it's open: 34 such chats among 466 project
/// folders took 40 ms of a 60 ms read, on the engine's thread, none written in ten days or more
/// (2026-11-30).
pub(super) struct Located {
    written: (i64, Option<i64>),
    side: Sidecar,
    /// The transcript the search found, for a chat without a folder.
    found: Option<PathBuf>,
}

/// Where a chat's records are (`Located`): what was found before while nothing was written since,
/// else looked for again. One with a folder has its transcript's path from it, there or not yet.
pub(super) fn locate(home: &Path, id: &str, dir: &Path, at: i64, was: Option<Located>) -> (Sidecar, Option<PathBuf>, Located) {
    let written = (at, crate::util::mtime_ms(&dir.join("meta.json")));
    let located = match was {
        Some(l) if l.written == written => l,
        _ => {
            let side = read_sidecar(dir);
            let found = if side.cwd.is_none() { find_transcript(home, id) } else { None };
            Located { written, side, found }
        }
    };
    let transcript = match located.side.cwd {
        Some(_) => cli_transcript(home, id, &located.side),
        None => located.found.clone(),
    };
    (located.side.clone(), transcript, located)
}
