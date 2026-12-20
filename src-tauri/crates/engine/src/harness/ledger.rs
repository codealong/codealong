//! What each model call used. Asked by ledger.rs.
//!
//! A capability of every harness's adapter (`Adapter` extends it).

use std::path::Path;

use super::Base;
use crate::config::AccountCfg;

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
    fn token_files(&self, _account: &AccountCfg) -> Vec<crate::ledger::TokenFile> {
        Vec::new()
    }

    /// What one line of such a file says a model call used, if it says that. `state` carries
    /// what earlier lines said (the folder, the model, a running total) from line to line and
    /// from one read to the next; a line that can say nothing of the kind is passed over before
    /// it's parsed.
    fn token_use(&self, _line: &[u8], _state: &mut crate::ledger::TokenState) -> Option<crate::ledger::TokenUse> {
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
    fn token_uses_since(&self, _account: &AccountCfg, after: i64) -> std::result::Result<(Vec<crate::ledger::TokenUse>, i64), String> {
        Ok((Vec::new(), after))
    }
}
