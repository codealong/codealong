//! What its records show a session did besides talking, read as text: the folders it worked in, the
//! PRs it made, the branches it pushed, the pages it made, and whose a credit line is. Asked by
//! engine/records.rs, prlinks.rs, artifacts.rs, github.rs.
//!
//! A capability of every harness's adapter (`Adapter` extends it). Its methods are still on
//! `Adapter` until they move here, as .claude/rules/adding-a-harness.md lists them; a new one goes
//! here.

use std::collections::HashMap;

use super::Base;
use crate::config::AccountCfg;
use crate::model::Session;

/// What its records show a session did besides talking, read as text: the folders it worked in, the
/// PRs it made, the branches it pushed, the pages it made, and whose a credit line is.
pub trait Links: Base {
    /// Text a line of another harness's records has when it may name a session of this one that
    /// an agent started there by running its command (`children_in`): the engine decodes only
    /// lines with one of these. None by default, where no agent starts one that way.
    fn child_needles(&self) -> &'static [&'static str] {
        &[]
    }

    /// The IDs of sessions of this harness a line of another session's records names as started
    /// there (engine/records.rs), for `link_children`. None by default.
    fn children_in(&self, _line: &str) -> Vec<String> {
        Vec::new()
    }

    /// Links the sessions of this harness that other sessions started (`children_in`, kept by
    /// the session that named them in `links`) to the session that started them, as its
    /// helpers, with `cache` keeping what was found once the process that started one has gone
    /// (engine/sessions.rs). Nothing by default.
    fn link_children(&self, _sessions: &mut [Session], _accounts: &[AccountCfg], _ps: &[crate::procs::PsLine], _links: &HashMap<String, Vec<String>>, _seen: &crate::state::SeenState, _cache: &std::sync::Mutex<HashMap<String, String>>) {}
}
