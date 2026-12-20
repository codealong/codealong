//! Copies of a session: a fork, and Edit from here. Asked by start.rs, harness/caps.rs.
//!
//! A capability of every harness's adapter (`Adapter` extends it).

use std::path::Path;

use anyhow::{bail, Result};

use super::{Base, Ctx, Typed};
use crate::model::Session;

/// Copies of a session: a fork, and Edit from here.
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

    /// Whether `fork_from` (Edit from here) is supported for this harness.
    fn supports_edit_from(&self) -> bool {
        false
    }

    /// What Edit from here does: a copy of the session's conversation up to just before your
    /// prompt at `cursor` (its item's `cursor` in `conversation`), going on with no window coming
    /// forward in `cwd` on `prompt`, your edit of that prompt. `name`, when given, titles the copy
    /// where the harness accepts one (`board::fork_title`). The session itself is left as it
    /// is, and so are the files: only the conversation goes back. Returns the copy's key, when the
    /// harness has said it. A prompt with nothing of the agent's before it can't be gone back to
    /// this way: the copy would have nothing in it. `src/harness.ts` `EDITS` lists the harnesses
    /// that have one. Rewind to this question goes back the same way from your answers to a
    /// call's questions (its result's `cursor`), `prompt` being your new answers: the copy has the
    /// call that asked, without its result.
    fn fork_from(&self, _ctx: &Ctx, _session: &Session, _cwd: &Path, _cursor: u64, _prompt: &str, _name: Option<&str>) -> Result<Option<String>> {
        bail!("{} can't fork a session from an earlier message.", self.harness().word())
    }
}
