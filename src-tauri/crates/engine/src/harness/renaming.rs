//! Naming a session where the harness keeps its name. Asked by engine/handle.rs, harness/caps.rs.
//!
//! A capability of every harness's adapter (`Adapter` extends it).

use std::path::PathBuf;

use anyhow::{bail, Result};

use super::{Base, Ctx, RenameSupport};
use crate::model::Session;

/// Naming a session where the harness keeps its name.
pub trait Renaming: Base {
    /// Whether `rename` is supported, and whether it applies to archived sessions too.
    fn rename_support(&self) -> RenameSupport {
        RenameSupport::None
    }

    /// Short note for the rename dialog explaining where this harness stores session names.
    fn name_kept(&self) -> &'static str {
        ""
    }

    /// Names the session where the harness keeps its name, so the harness shows it too, and
    /// returns the files that changed, for the engine to read again at once. `name` is one line
    /// (`session_name`).
    fn rename(&self, _ctx: &Ctx, _session: &Session, _name: &str) -> Result<Vec<PathBuf>> {
        bail!("Codealong can't rename {} sessions yet.", self.harness().word())
    }
}
