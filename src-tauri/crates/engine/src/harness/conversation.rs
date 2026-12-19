//! A session's panel: its conversation page by page, what it's writing ahead of its record, and the
//! calls of its turn. Asked by transcript.rs, actions/prompts.rs, cli/whoami.rs, cycle.rs.
//!
//! A capability of every harness's adapter (`Adapter` extends it). Its methods are still on
//! `Adapter` until they move here, as .claude/rules/adding-a-harness.md lists them; a new one goes
//! here.

use super::Base;

/// A session's panel: its conversation page by page, what it's writing ahead of its record, and the
/// calls of its turn.
pub trait Conversation: Base {}
