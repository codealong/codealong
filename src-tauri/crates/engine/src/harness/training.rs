//! Whether the account's provider may train its models on what the account sends. Asked by
//! training.rs.
//!
//! A capability of every harness's adapter (`Adapter` extends it). Its methods are still on
//! `Adapter` until they move here, as .claude/rules/adding-a-harness.md lists them; a new one goes
//! here.

use super::Base;

/// Whether the account's provider may train its models on what the account sends.
pub trait Training: Base {}
