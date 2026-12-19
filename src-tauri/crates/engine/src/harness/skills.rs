//! The skills an account reads, where Codealong's goes, and how a prompt runs one. Asked by
//! skills.rs, install.rs.
//!
//! A capability of every harness's adapter (`Adapter` extends it). Its methods are still on
//! `Adapter` until they move here, as .claude/rules/adding-a-harness.md lists them; a new one goes
//! here.

use super::Base;

/// The skills an account reads, where Codealong's goes, and how a prompt runs one.
pub trait Skills: Base {}
