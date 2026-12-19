//! A running session's model, effort level and mode. Asked by send.rs `switch`, cycle.rs,
//! acp_answers.rs.
//!
//! A capability of every harness's adapter (`Adapter` extends it). Its methods are still on
//! `Adapter` until they move here, as .claude/rules/adding-a-harness.md lists them; a new one goes
//! here.

use super::Base;

/// A running session's model, effort level and mode.
pub trait Switching: Base {}
