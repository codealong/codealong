//! Starting a session: where it can, what a terminal types, its app, and the worktree around it.
//! Asked by start.rs, worktree.rs, cleanup.rs.
//!
//! A capability of every harness's adapter (`Adapter` extends it). Its methods are still on
//! `Adapter` until they move here, as .claude/rules/adding-a-harness.md lists them; a new one goes
//! here.

use super::Base;

/// Starting a session: where it can, what a terminal types, its app, and the worktree around it.
pub trait Starting: Base {}
