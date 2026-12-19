//! How a prompt reaches a session, and what it holds until its turn ends. Asked by send.rs,
//! wakeask.rs, actions/session.rs.
//!
//! A capability of every harness's adapter (`Adapter` extends it). Its methods are still on
//! `Adapter` until they move here, as .claude/rules/adding-a-harness.md lists them; a new one goes
//! here.

use super::Base;

/// How a prompt reaches a session, and what it holds until its turn ends.
pub trait Sending: Base {}
