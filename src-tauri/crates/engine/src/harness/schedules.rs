//! The schedules a harness keeps itself, outside Codealong's. Asked by the Schedules view
//! (schedules/harnesses.rs), which opens their links through the app (`open_link`).
//!
//! A capability of every harness's adapter (`Adapter` extends it).

use anyhow::{bail, Result};

use super::Base;
use crate::config::AccountCfg;
use crate::model::Session;

/// The schedules a harness keeps itself, outside Codealong's.
pub trait Schedules: Base {
    /// The schedules the harness keeps itself for the account, outside Codealong's, for the
    /// Schedules view to list (schedules/harnesses.rs): what its sessions (`sessions`, the
    /// account's on the board) scheduled inside their processes, or what its app runs on a
    /// schedule. Read when a window asks, so it may read records.
    fn own_schedules(&self, _account: &AccountCfg, _sessions: &[&Session], _now: i64) -> Vec<crate::schedules::harnesses::Kept> {
        Vec::new()
    }

    /// Opens a link one of its `own_schedules` gave (`Kept::link`) where it lives: its app.
    fn open_link(&self, _url: &str) -> Result<()> {
        bail!("{} has no links to open.", self.harness().word())
    }
}
