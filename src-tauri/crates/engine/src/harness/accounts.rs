//! Its accounts: finding them on this Mac, whether it's installed and signed in, and setting up a
//! new one. Asked by detect.rs, usage.rs, signin.rs, signinrun.rs, setup.rs.
//!
//! A capability of every harness's adapter (`Adapter` extends it). Its methods are still on
//! `Adapter` until they move here, as .claude/rules/adding-a-harness.md lists them; a new one goes
//! here.

use super::Base;

/// Its accounts: finding them on this Mac, whether it's installed and signed in, and setting up a
/// new one.
pub trait Accounts: Base {}
