//! Archiving a session in the harness itself, and deleting it for good. Asked by engine/handle.rs,
//! engine/open.rs, engine/sessions.rs, actions/done.rs.
//!
//! A capability of every harness's adapter (`Adapter` extends it).

use anyhow::{bail, Result};

use super::{Base, Ctx};
use crate::config::AccountCfg;
use crate::model::Session;

/// Archiving a session in the harness itself, and deleting it for good.
pub trait Archiving: Base {
    /// Archives a session in the harness itself, or takes it out of its archive, where the
    /// harness has one another program can reach. Elsewhere a session is archived in Codealong
    /// only, until it's active again, and so is one the harness won't archive just now: then it
    /// says why, which Mark as done passes on.
    fn archive(&self, _account: &AccountCfg, _id: &str, _archived: bool) -> Result<Option<String>> {
        Ok(None)
    }

    /// How its old conversations go once `[sessions] keep_conversations` says to (retention.rs);
    /// None for one that can't be told to delete them.
    fn retention(&self) -> Option<&dyn super::Retention> {
        None
    }

    /// Whether Delete can remove a session of this harness for good (`delete`): its menu offers it
    /// only where this says so (harness/caps.rs `HarnessCaps::deletes`).
    fn deletes(&self) -> bool {
        false
    }

    /// Deletes `s`'s conversation where the harness keeps it, so it's gone from the harness and
    /// from Codealong's lists, which read it there (actions/done.rs `Leave::Delete`, once it has
    /// ended and been archived). Says what went; an error where it can't, which Delete passes on.
    fn delete(&self, _ctx: &Ctx, s: &Session) -> Result<String> {
        bail!("{} keeps no way for another program to delete “{}”.", self.harness().word(), s.title)
    }

    /// Whether this harness tracks archives natively (`archive` archives in the harness itself),
    /// so Codealong defers to the harness's own archive state unless Codealong archived it
    /// `only_here` (`ArchivedSession::only_here`).
    fn has_own_archive(&self) -> bool {
        false
    }
}
