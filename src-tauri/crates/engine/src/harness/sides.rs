//! Throwaway conversations: a copy of a session's to ask things of on the side, or one of its own
//! about a PR. Asked by side.rs, autoreview/verify.rs.
//!
//! A capability of every harness's adapter (`Adapter` extends it). Its methods are still on
//! `Adapter` until they move here, as .claude/rules/adding-a-harness.md lists them; a new one goes
//! here.

use super::Base;

/// Throwaway conversations: a copy of a session's to ask things of on the side, or one of its own
/// about a PR.
pub trait Sides: Base {}
