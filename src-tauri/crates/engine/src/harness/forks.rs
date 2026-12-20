//! Copies of a session: background forks and copies a window opens. Asked by start.rs, harness/caps.rs.
//!
//! A capability of every harness's adapter (`Adapter` extends it).

use std::path::Path;

use anyhow::{bail, Result};

use super::{Base, Ctx, Typed};
use crate::model::Session;

/// Copies of a session: background forks and copies a window opens.
pub trait Forks: Base {
    /// A copy of the session's conversation as far as it's written, to go on with in a new
    /// terminal while the session itself carries on: what to type there. `name`, when given, titles
    /// the copy where the harness accepts one (`board::fork_title`). A harness that copies through
    /// a service has made the copy by the time this returns.
    fn fork(&self, _ctx: &Ctx, _session: &Session, _name: Option<&str>) -> Result<Typed> {
        bail!("{} can't fork a session.", self.harness().word())
    }

    /// A copy of the session's conversation as far as it's written that goes on with no window
    /// coming forward: a background job, or a session a service or Codealong runs. It starts in
    /// `cwd` on `prompt`, when that isn't empty (attachments not yet expanded), and otherwise
    /// waits for one. `name`, when given, titles the copy where the harness accepts one
    /// (`board::fork_title`). Returns the copy's key, when the harness has said it.
    fn fork_background(&self, _ctx: &Ctx, _session: &Session, _cwd: &Path, _prompt: &str, _name: Option<&str>) -> Result<Option<String>> {
        bail!("{} can't fork a session in the background.", self.harness().word())
    }

    /// Whether `fork_from` (Fork from here) is supported for this harness.
    fn supports_edit_from(&self) -> bool {
        false
    }

    /// Opens a copy at a message or the end. A cut before a prompt leaves it for the
    /// window to put in the copy's box, unless a command or Rewind supplied a replacement.
    /// The first prompt has no history, so its replacement starts a fresh hosted session.
    fn fork_from(&self, _ctx: &Ctx, _session: &Session, _cwd: &Path, _point: crate::api::ForkPoint, _prompt: &str, _name: Option<&str>) -> Result<Option<String>> {
        bail!("{} can't fork a session from an earlier message.", self.harness().word())
    }
}
