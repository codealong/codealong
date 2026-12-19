//! Copies of a session: a fork, and Edit from here. Asked by start.rs, harness/caps.rs.
//!
//! A capability of every harness's adapter (`Adapter` extends it). Its methods are still on
//! `Adapter` until they move here, as .claude/rules/adding-a-harness.md lists them; a new one goes
//! here.

use super::Base;

/// Copies of a session: a fork, and Edit from here.
pub trait Forks: Base {}
