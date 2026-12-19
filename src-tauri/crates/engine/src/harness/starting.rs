//! Starting a session: where it can, what a terminal types, its app, and the worktree around it.
//! Asked by start.rs, worktree.rs, cleanup.rs.
//!
//! A capability of every harness's adapter (`Adapter` extends it). Its methods are still on
//! `Adapter` until they move here, as .claude/rules/adding-a-harness.md lists them; a new one goes
//! here.

use super::Base;

/// Starting a session: where it can, what a terminal types, its app, and the worktree around it.
pub trait Starting: Base {
    /// Which app `place` is, by its bundle ID, where it's this harness's own app
    /// (`Place::ClaudeApp`, `Place::CodexApp`), so the app a start went to can be asked to come
    /// forward (the app's quick.rs `start_app`). None for any other place, which by default is
    /// every place.
    fn place_bundle(&self, _place: crate::start::Place) -> Option<&'static str> {
        None
    }
}
