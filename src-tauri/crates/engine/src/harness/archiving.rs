//! Archiving a session in the harness itself, and deleting it for good. Asked by engine/handle.rs,
//! engine/open.rs, engine/sessions.rs, actions/done.rs.
//!
//! A capability of every harness's adapter (`Adapter` extends it). Its methods are still on
//! `Adapter` until they move here, as .claude/rules/adding-a-harness.md lists them; a new one goes
//! here.

use super::Base;

/// Archiving a session in the harness itself, and deleting it for good.
pub trait Archiving: Base {}
