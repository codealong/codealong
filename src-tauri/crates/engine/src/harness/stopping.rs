//! Stopping a session's turn, or the session itself. Asked by idle.rs, actions/done.rs,
//! actions/session.rs, handoff.rs, hibernate.rs.
//!
//! A capability of every harness's adapter (`Adapter` extends it).

use anyhow::{bail, Result};

use super::{Base, Ctx};
use crate::model::Session;

/// Stopping a session's turn, or the session itself.
pub trait Stopping: Base {
    /// The command that, typed into a running session's terminal, ends it the harness's own way,
    /// cleaning up the worktree it made for it (`Session::own_worktree`), where a hangup would
    /// leave that behind. Mark as done types it for a session with such a worktree
    /// (`idle::ending`). None where there's no such command.
    fn exit_command(&self) -> Option<&'static str> {
        None
    }

    /// Answers the question its exit command, typed into `s`, asks about the worktree `s` holds
    /// by keeping it, as Mark as done does (`idle::exit`): keeping loses nothing, and Codealong
    /// then removes the worktree itself where its own check finds nothing in it would be lost
    /// (cleanup.rs `after_end`), since what the harness asks about doesn't say. Err where it
    /// isn't asking that, or can't be answered from here.
    fn exit_keep(&self, _ctx: &Ctx, _s: &Session) -> Result<()> {
        bail!("{} doesn't ask about a worktree as it exits.", self.harness().word())
    }

    /// Ends a live session that has no terminal of its own (a background job), keeping its
    /// conversation to resume later. A session in a terminal closes with its tab (idle.rs).
    /// Returns what happened, in a sentence.
    fn stop(&self, _ctx: &Ctx, _session: &Session) -> Result<String> {
        bail!("Codealong can't close this {} session; close it where it runs.", self.harness().word())
    }

    /// Whether `interrupt` can reach the session where it runs, asked of every session whose
    /// turn is running each time the board is put together, so it only looks, cheaply.
    fn interrupts(&self, _ctx: &Ctx, _session: &Session) -> bool {
        false
    }

    /// Stops the turn the session is taking, as its own Stop or Escape would, and leaves the
    /// session running. Returns what happened, in a sentence.
    fn interrupt(&self, _ctx: &Ctx, _session: &Session) -> Result<String> {
        bail!("Codealong can't stop this {} session; open it to stop it there.", self.harness().word())
    }
}
