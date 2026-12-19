//! An account's plan limits: its usage, and the resets its provider grants. Asked by usage.rs,
//! engine/polls.rs, engine/publish.rs, resets.rs.
//!
//! A capability of every harness's adapter (`Adapter` extends it). Its methods are still on
//! `Adapter` until they move here, as .claude/rules/adding-a-harness.md lists them; a new one goes
//! here.

use super::Base;

/// An account's plan limits: its usage, and the resets its provider grants.
pub trait Limits: Base {}
