//! Going on with a session that isn't running, or whose turn a lost connection ended. Asked by
//! start.rs `resume`, engine/open.rs, hibernate.rs, reconnect.rs.
//!
//! A capability of every harness's adapter (`Adapter` extends it). Its methods are still on
//! `Adapter` until they move here, as .claude/rules/adding-a-harness.md lists them; a new one goes
//! here.

use super::Base;

/// Going on with a session that isn't running, or whose turn a lost connection ended.
pub trait Resuming: Base {}
