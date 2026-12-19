//! What a session waits on you for, and answering it. Asked by actions/prompts.rs, wakeask.rs,
//! autoreview, board/headlines.rs.
//!
//! A capability of every harness's adapter (`Adapter` extends it). Its methods are still on
//! `Adapter` until they move here, as .claude/rules/adding-a-harness.md lists them; a new one goes
//! here.

use std::path::Path;

use super::Base;
use crate::model::Session;

/// What a session waits on you for, and answering it.
pub trait Approvals: Base {
    /// What runs a hook event that is this harness's own (`codealong session hook <event>`, as
    /// the hooks Codealong puts in its accounts run it), handed the hook's input and the
    /// account's folder: the command asks every adapter and runs the one it gets. None for an
    /// event that isn't its own, which by default is every event. Each event is one harness's
    /// (a test holds them apart), so the order the adapters are asked in doesn't matter.
    fn hook_runner(&self, _event: &str) -> Option<fn(&serde_json::Value, &Path)> {
        None
    }

    /// Holds a permission request its hook handed the server (`server::Request::PermissionAsk`)
    /// until it's answered, or lets it go, writing the hook its reply on `out` either way. The
    /// server asks every adapter until one has; by default none is its hook's, and it says false.
    #[allow(clippy::too_many_arguments)]
    fn hold_ask(&self, _engine: &crate::engine::Handle, _hook: &serde_json::Value, _pid: Option<u32>, _home: Option<&str>, _at: Option<i64>, _from: Option<u64>, _out: &mut crate::os::sock::UnixStream) -> bool {
        false
    }

    /// Lays a permission request its hook holds in the server over its session as the engine
    /// reads it (engine/sessions.rs): it needs you, for that call. By default it holds none.
    fn overlay_held(&self, _session: &mut Session) {}
}
