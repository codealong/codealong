//! Naming a session where the harness keeps its name. Asked by engine/handle.rs, harness/caps.rs.
//!
//! A capability of every harness's adapter (`Adapter` extends it). Its methods are still on
//! `Adapter` until they move here, as .claude/rules/adding-a-harness.md lists them; a new one goes
//! here.

use super::Base;

/// Naming a session where the harness keeps its name.
pub trait Renaming: Base {}
