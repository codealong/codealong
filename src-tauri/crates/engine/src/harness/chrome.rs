//! Driving Chrome: the account's profile, its setup, and the browser calls in its records. Asked by
//! chrome.rs, chrometabs.rs, usage.rs.
//!
//! A capability of every harness's adapter (`Adapter` extends it). Its methods are still on
//! `Adapter` until they move here, as .claude/rules/adding-a-harness.md lists them; a new one goes
//! here.

use super::Base;

/// Driving Chrome: the account's profile, its setup, and the browser calls in its records.
pub trait Chrome: Base {}
