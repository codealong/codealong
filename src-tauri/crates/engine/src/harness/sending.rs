//! How a prompt reaches a session, and what it holds until its turn ends. Asked by send.rs,
//! wakeask.rs, actions/session.rs.
//!
//! A capability of every harness's adapter (`Adapter` extends it). Its methods are still on
//! `Adapter` until they move here, as .claude/rules/adding-a-harness.md lists them; a new one goes
//! here.

use super::Base;

/// How a prompt reaches a session, and what it holds until its turn ends.
pub trait Sending: Base {
    /// Takes a batch of a reply its hook handed the server as the session writes it
    /// (`server::Request::MessageShown`), for the account whose folder is `home`. The server asks
    /// every adapter until one has; by default none is its hook's, and it says false.
    fn reply_shown(&self, _hook: &serde_json::Value, _home: &str) -> bool {
        false
    }
}
