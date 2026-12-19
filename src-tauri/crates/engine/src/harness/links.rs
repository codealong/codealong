//! What its records show a session did besides talking, read as text: the folders it worked in, the
//! PRs it made, the branches it pushed, the pages it made, and whose a credit line is. Asked by
//! engine/records.rs, prlinks.rs, artifacts.rs, github.rs.
//!
//! A capability of every harness's adapter (`Adapter` extends it). Its methods are still on
//! `Adapter` until they move here, as .claude/rules/adding-a-harness.md lists them; a new one goes
//! here.

use super::Base;

/// What its records show a session did besides talking, read as text: the folders it worked in, the
/// PRs it made, the branches it pushed, the pages it made, and whose a credit line is.
pub trait Links: Base {}
