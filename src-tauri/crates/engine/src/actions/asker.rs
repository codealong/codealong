//! Who makes a window's call, and what asking another device for it takes (linked.rs).

use crate::{engine, peers};

/// What a request of another device runs with: the server's engine, your other devices, and who
/// made the call it's for.
pub struct Asker<'a> {
    pub engine: &'a engine::Handle,
    pub peers: &'a peers::Peers,
    pub caller: &'a Caller,
}

/// Who made a `calls::call` request, verified at the server socket (`server.rs`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Caller {
    /// Direct in-process call (tests only; socket calls always resolve to `Pid` or `Unverified`).
    #[default]
    User,
    /// Socket connection from OS process `pid` (`os::sock::peer_pid`).
    Pid(u32),
    /// The same, for a call in the name of this build's app (`server::Request::Call`'s `engine`)
    /// from a process the server has no view of now: the app, in the moment before its view is
    /// connected again. What only a window may do isn't done for it either, but it's told so in
    /// words the app knows (calls/who.rs `app_only`), and asks again once it's connected.
    Connecting(u32),
    /// Socket connection whose OS peer PID could not be read (`os::sock::peer_pid` returned None).
    Unverified,
    /// Known agent session key (for tests).
    Agent(String),
}
