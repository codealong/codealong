//! What a request or a window's call runs with, and who made it.

use std::sync::{Arc, Mutex};

use crate::{autoreview, engine, peers};

/// What a call runs with: the server's engine, your other devices, the automatic reviewer, and
/// who invoked the call.
#[derive(Clone)]
pub struct Ctx {
    pub engine: engine::Handle,
    pub peers: peers::Peers,
    pub reviews: Arc<Mutex<autoreview::Reviewer>>,
    pub caller: Caller,
}

/// Who made a `calls::call` request, verified at the server socket (`server.rs`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Caller {
    /// Direct in-process call (tests only; socket calls always resolve to `Pid` or `Unverified`).
    #[default]
    User,
    /// Socket connection from OS process `pid` (`os::sock::peer_pid`).
    Pid(u32),
    /// Socket connection whose OS peer PID could not be read (`os::sock::peer_pid` returned None).
    Unverified,
    /// Known agent session key (for tests).
    Agent(String),
}
