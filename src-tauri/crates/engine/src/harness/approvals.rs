//! What a session waits on you for, and answering it. Asked by actions/prompts.rs, wakeask.rs,
//! autoreview, board/headlines.rs.
//!
//! A capability of every harness's adapter (`Adapter` extends it). Its methods are still on
//! `Adapter` until they move here, as .claude/rules/adding-a-harness.md lists them; a new one goes
//! here.

use super::Base;

/// What a session waits on you for, and answering it.
pub trait Approvals: Base {}
