//! Whether a session skips permission prompts, or one started would. Asked by send.rs,
//! agentmove.rs, engine/handover.rs.
//!
//! A capability of every harness's adapter (`Adapter` extends it). Its methods are still on
//! `Adapter` until they move here, as .claude/rules/adding-a-harness.md lists them; a new one goes
//! here.

use super::Base;

/// Whether a session skips permission prompts, or one started would.
pub trait Permissions: Base {}
