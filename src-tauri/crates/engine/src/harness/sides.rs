//! Throwaway conversations: a copy of a session's to ask things of on the side, or one of its own
//! about a PR. Asked by side.rs, autoreview/verify.rs, bots/draft.rs.
//!
//! A capability of every harness's adapter (`Adapter` extends it).

use std::path::Path;

use anyhow::{bail, Result};

use super::{Base, Ctx};
use crate::model::Session;

/// Throwaway conversations: a copy of a session's to ask things of on the side, or one of its own
/// about a PR.
pub trait Sides: Base {
    /// A throwaway copy of the session's conversation as far as it's written, to ask things of
    /// on the side while the session carries on, unaware: the process that runs the copy in
    /// `cwd` and how to talk to it (side.rs). The copy may do what the session itself may
    /// without asking, and no more: it has nobody to ask, so what would ask is refused. The
    /// harness keeps no record of it.
    fn side(&self, _ctx: &Ctx, _session: &Session, _cwd: &Path) -> Result<crate::side::Recipe> {
        bail!("{} has no side conversations.", self.harness().word())
    }

    /// Whether this harness supports a read-only conversation of its own (`fresh_side`).
    fn supports_fresh_side(&self) -> bool {
        false
    }

    /// A throwaway conversation of its own, not a copy of any session: what asks about a PR
    /// (side.rs `ask_pr`). The process that runs it in `cwd`, told `rules` with its first
    /// question, able to read the files in `reads` too, on the model and effort in `on` (the
    /// account's own where they're none), and how to talk to it. It may only look:
    /// it runs read-only where the harness has that, and otherwise in the usual mode with nobody
    /// to ask, where what would ask is refused but the lookups the adapter lets through (and
    /// tells it of). The harness keeps no record of it.
    /// `src/harness.ts` `FRESH_SIDES` lists the harnesses that have one.
    fn fresh_side(&self, _ctx: &Ctx, _cwd: &Path, _rules: &str, _reads: &Path, _on: crate::side::RunsOn) -> Result<crate::side::Recipe> {
        bail!("{} can't answer questions about a PR here.", self.harness().word())
    }

    /// A throwaway conversation that only writes, for something worked out from what it's told
    /// alone (bots/draft.rs): as `fresh_side`, which it is where the harness has no way to go
    /// without tools, and offered by the same harnesses. `cwd` is an empty folder.
    fn words_only(&self, ctx: &Ctx, cwd: &Path, rules: &str, on: crate::side::RunsOn) -> Result<crate::side::Recipe> {
        self.fresh_side(ctx, cwd, rules, cwd, on)
    }
}
