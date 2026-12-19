//! The models and effort levels a start or a switch can ask for. Asked by start.rs, route.rs,
//! exhausted.rs, agentmove.rs, send.rs.
//!
//! A capability of every harness's adapter (`Adapter` extends it). Its methods are still on
//! `Adapter` until they move here, as .claude/rules/adding-a-harness.md lists them; a new one goes
//! here.

use super::Base;

/// The models and effort levels a start or a switch can ask for.
pub trait Models: Base {}
