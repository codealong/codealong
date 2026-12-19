//! Stopping a session's turn, or the session itself. Asked by idle.rs, actions/done.rs,
//! actions/session.rs, handoff.rs, hibernate.rs.
//!
//! A capability of every harness's adapter (`Adapter` extends it). Its methods are still on
//! `Adapter` until they move here, as .claude/rules/adding-a-harness.md lists them; a new one goes
//! here.

use super::Base;

/// Stopping a session's turn, or the session itself.
pub trait Stopping: Base {}
