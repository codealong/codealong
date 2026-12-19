//! A session's processes and the commands they run: which session a process is, what it left
//! running in the background, and what keeps its process. Asked by cli/whoami.rs, cli/hygiene.rs,
//! hygiene.rs, actions/session.rs.
//!
//! A capability of every harness's adapter (`Adapter` extends it). Its methods are still on
//! `Adapter` until they move here, as .claude/rules/adding-a-harness.md lists them; a new one goes
//! here.

use super::Base;

/// A session's processes and the commands they run: which session a process is, what it left
/// running in the background, and what keeps its process.
pub trait Processes: Base {}
