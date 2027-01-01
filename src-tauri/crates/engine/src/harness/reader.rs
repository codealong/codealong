//! How the engine reads a harness's sessions for the board: the `Reader` each harness has, which
//! `Adapter::reader` makes and the engine keeps without looking inside, what it reads by
//! (`Look`), and what a read comes to (`Applied`, `NewLines`). harness.rs re-exports them.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::config::AccountCfg;
use crate::model::{Harness, Session, Usage};
use crate::state::SeenState;

use super::ScanPool;

/// Tells the engine a reader has something new that no file change will say (`Adapter::reader`).
pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// What a reader goes by as it reads: how far back sessions go, and what you've seen, pinned,
/// archived, or targeted by an active schedule in Codealong.
pub struct Look<'a> {
    pub seen: &'a SeenState,
    /// Sessions quiet since before then aren't read, unless they're pinned or kept (`kept_ids`).
    pub since: i64,
    pub now: i64,
    /// The processes on this Mac, listed once for every reader that looks (`procs::Listing`):
    /// in the engine, as of its last tick, listed off its thread.
    pub ps: crate::procs::Listing,
    /// Additional session keys (`<harness>:<account>:<id>`) kept loaded past `since` alongside
    /// pinned sessions (unfinished `To::Session` schedule targets).
    pub keep: Option<&'a HashSet<String>>,
}

impl Look<'_> {
    /// Session ids to keep loaded past `since` for one account: pinned sessions plus any extra
    /// keys carried in `keep` (such as active `To::Session` schedule targets).
    pub fn kept_ids(&self, harness: &str, account: &str) -> HashSet<String> {
        let mut ids = self.seen.pinned_ids(harness, account);
        if let Some(keep) = self.keep {
            let prefix = format!("{harness}:{account}:");
            ids.extend(keep.iter().filter_map(|k| k.strip_prefix(&prefix).map(str::to_string)));
        }
        ids
    }

    /// Whether a session was archived in Codealong and hasn't been active since.
    pub fn archived_here(&self, key: &str, last_activity: i64) -> bool {
        self.seen.archived_at(key).is_some_and(|at| last_activity <= at)
    }

    /// `archived_here`, for a harness with an archive of its own: only one archived in Codealong
    /// as the harness kept it (`ArchivedSession::only_here`), since the harness's own says the rest.
    pub fn archived_only_here(&self, key: &str, last_activity: i64) -> bool {
        self.seen.archived.iter().any(|a| a.key == key && a.only_here && last_activity <= a.at)
    }
}

/// What a read came to, for the engine to act on.
#[derive(Default)]
pub struct Applied {
    /// Something the board shows changed.
    pub dirty: bool,
    /// A session is there that wasn't before: its folder may have no lane yet.
    pub added: bool,
    /// Lines sessions wrote since the last read, which the engine checks for the PRs, Chrome
    /// tabs and worktrees they worked on.
    pub lines: Vec<NewLines>,
    /// Records read for the first time, with their sessions' keys, whose lines so far aren't in
    /// `lines`: a copy of a session moved here, or one resumed from before the window, has its
    /// whole conversation in it, and its subagents' logs theirs. The engine reads each once, off
    /// its thread, for what it reads every record for (`Engine::read_found_logs`).
    pub found: Vec<(PathBuf, String)>,
}

impl Applied {
    pub fn and(&mut self, other: Applied) {
        self.dirty |= other.dirty;
        self.added |= other.added;
        self.lines.extend(other.lines);
        self.found.extend(other.found);
    }
}

/// A stretch of a session's record written since it was last read.
pub struct NewLines {
    pub path: PathBuf,
    pub from: u64,
    pub to: u64,
    /// The session's key.
    pub key: String,
}

/// A harness's sessions on this Mac, read and kept for the board (`Adapter::reader`). Every
/// method gets the accounts config.toml has for the harness, or one of them.
pub trait Reader: Send {
    fn harness(&self) -> Harness;

    /// Reads every account's sessions afresh: at launch, and when config.toml changes.
    fn scan(&mut self, accounts: &[AccountCfg], look: &Look);

    /// Reads every account's sessions afresh on `pool` so harnesses, accounts and records share
    /// one bounded thread budget. Returns labels for any accounts whose scan panicked so the
    /// engine can surface a background notice (`Trouble::Scan`) while keeping the other accounts'
    /// sessions. Defaults to `scan` for readers without internal parallelism.
    fn scan_in(&mut self, accounts: &[AccountCfg], look: &Look, _pool: &ScanPool<'_, '_>) -> Vec<String> {
        self.scan(accounts, look);
        Vec::new()
    }

    /// Whether `scan` inspects `look.ps`, so `Engine::scan_sessions` can list processes in
    /// parallel with readers that don't need them.
    fn needs_processes(&self) -> bool {
        false
    }

    /// The folders to watch for an account's changes, each with whether everything under it
    /// counts.
    fn watch(&self, account: &AccountCfg) -> Vec<(PathBuf, bool)>;

    /// Whether a changed path is the account's own, to hand to `apply`, rather than a file in
    /// some worktree.
    fn owns(&self, account: &AccountCfg, path: &Path) -> bool;

    /// Takes in an account's files that changed.
    fn apply(&mut self, account: &AccountCfg, paths: &[PathBuf], look: &Look) -> Applied;

    /// Every ten seconds: what the watcher doesn't say of the files (one a writer holds open).
    fn tick(&mut self, _accounts: &[AccountCfg], _look: &Look) -> Applied {
        Applied::default()
    }

    /// After each tick, once the processes are listed, off the engine's thread (`look.ps`): which
    /// processes came or went, and what they run, hold or show in a terminal.
    fn processes(&mut self, _accounts: &[AccountCfg], _look: &Look) -> Applied {
        Applied::default()
    }

    /// Every second or two, so it only looks, cheaply: a database whose writes the watcher
    /// never hears.
    fn glance(&mut self, _accounts: &[AccountCfg], _look: &Look) -> Applied {
        Applied::default()
    }

    /// What a read off the engine's thread came to, as it wakes the engine (`Wake`): None when
    /// there's none to take in. A reader that reads on the engine's thread has none.
    fn landed(&mut self) -> Option<Applied> {
        None
    }

    /// Has what `apply` was just handed read by now, for a caller that waits for the board that
    /// shows it (a rename), where the reader reads off the engine's thread.
    fn finish(&mut self, _accounts: &[AccountCfg], _look: &Look) -> Applied {
        Applied::default()
    }

    /// Asks what only a running service knows, off the engine's thread, and wakes the engine
    /// when it has answered. Asked at launch and on each tick.
    fn poll(&mut self, _accounts: &[AccountCfg]) {}

    /// Archives made or undone in Codealong changed what's to be read.
    fn archives_changed(&mut self, _accounts: &[AccountCfg], _look: &Look) {}

    /// An account's sessions for the board, as of `look.now`.
    fn sessions(&self, account: &AccountCfg, look: &Look) -> Vec<Session>;

    /// Live processes of zero-turn sessions kept off the board (`(cwd, pid)`),
    /// so worktree cleanup and lock checks still treat their checkout as occupied.
    fn live_unlisted(&self, _account: &AccountCfg, _look: &Look) -> Vec<(String, Option<u32>)> {
        Vec::new()
    }

    /// The folders sessions ran in, for the lanes that show them.
    fn cwds(&self) -> Vec<String>;

    /// Each session's record that's a file of lines, with the session's key: the engine
    /// searches them for the worktrees and PRs a session worked on. A subagent's log counts for
    /// its session.
    fn logs(&self) -> Vec<(PathBuf, String)> {
        Vec::new()
    }

    /// An account's plan usage, when it comes with what's read anyway.
    fn usage(&self, _account: &AccountCfg, _now: i64) -> Option<Usage> {
        None
    }
}
