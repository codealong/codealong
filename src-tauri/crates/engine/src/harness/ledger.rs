//! What each model call used. Asked by ledger.rs.
//!
//! A capability of every harness's adapter (`Adapter` extends it).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::Base;
use crate::config::AccountCfg;
use crate::prices::Tier;

/// What each model call used.
pub trait Ledger: Base {
    /// Whether it records what its calls used where Codealong can read it. The Analytics window
    /// names the accounts whose harness doesn't.
    fn records_tokens(&self) -> bool {
        false
    }

    /// Its records of what model calls used, as files of lines that only grow, every one there
    /// is, each with the key of the session it's for (and its folder and parent session when the
    /// lines themselves don't carry them). The ledger reads each whole once, then on from where it
    /// stopped.
    fn token_files(&self, _account: &AccountCfg) -> Vec<TokenFile> {
        Vec::new()
    }

    /// What one line of such a file says a model call used, if it says that. `state` carries
    /// what earlier lines said (the folder, the model, a running total) from line to line and
    /// from one read to the next; a line that can say nothing of the kind is passed over before
    /// it's parsed.
    fn token_use(&self, _line: &[u8], _state: &mut TokenState) -> Option<TokenUse> {
        None
    }

    /// The model a record's calls ran on, read from a companion file only when a line that
    /// reported tokens named no model and none was carried over yet (Antigravity's older
    /// transcripts, whose model is in `conversations/<id>.db`).
    fn token_model(&self, _path: &Path) -> Option<String> {
        None
    }

    /// What model calls used, where the harness keeps them in a database rather than files: the
    /// ones written after `after` (ms), and when the newest of them was written; or why the
    /// database couldn't be read, which the Analytics window and a notice say.
    fn token_uses_since(&self, _account: &AccountCfg, after: i64) -> std::result::Result<(Vec<TokenUse>, i64), String> {
        Ok((Vec::new(), after))
    }
}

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
