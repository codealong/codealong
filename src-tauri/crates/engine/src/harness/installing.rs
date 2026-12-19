//! Codealong going into an account (as a plugin, its permission hook, its MCP server), and the MCP
//! servers the account has. Asked by install.rs, mcp.rs.
//!
//! A capability of every harness's adapter (`Adapter` extends it). Its methods are still on
//! `Adapter` until they move here, as .claude/rules/adding-a-harness.md lists them; a new one goes
//! here.

use super::Base;

/// Codealong going into an account (as a plugin, its permission hook, its MCP server), and the MCP
/// servers the account has.
pub trait Installing: Base {}
