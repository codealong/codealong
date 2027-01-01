//! What a session waits on you for, and answering it. Asked by actions/prompts.rs, wakeask.rs,
//! autoreview, board/headlines.rs.
//!
//! A capability of every harness's adapter (`Adapter` extends it).

use std::path::Path;

use anyhow::{bail, Result};
use codealong_peer::api::{Answer, Pending};

use super::{Base, Ctx};
use crate::model::Session;

/// What a session waits on you for, and answering it.
pub trait Approvals: Base {
    /// The verb phrase used in headlines when a session waits on an approval (`board/headlines.rs`).
    fn approval_phrase(&self) -> &'static str {
        "asks for approval"
    }

    /// What the session waits on you to allow, if anything. Only asked of sessions that need you.
    fn pending(&self, _ctx: &Ctx, _session: &Session) -> Option<Pending> {
        None
    }

    /// Answers the pending request `id`, checking first that it's still the one waiting.
    /// Returns what happened, in a sentence.
    fn answer(&self, _ctx: &Ctx, _session: &Session, _id: &str, _answer: Answer) -> Result<String> {
        bail!("Answer it in {}: Codealong can't answer it from here.", self.harness().word())
    }

    /// Whether denying the pending request `id` ends the turn, as a stop does, so it goes in
    /// stops.log: a call's prompt answered No does; something the turn goes on past (a message
    /// held for you) doesn't.
    fn deny_stops(&self, _id: &str) -> bool {
        true
    }

    /// Denies the pending request `id` and tells it `words` in the same answer, as what to do
    /// instead, so it goes on with them in the turn it's taking. None where the harness can't
    /// take words with a deny: actions.rs then denies it and sends them once it no longer waits.
    fn deny_saying(&self, _ctx: &Ctx, _session: &Session, _id: &str, _words: &str) -> Result<Option<String>> {
        Ok(None)
    }

    /// Allows what an automatic review's session `session` waits on, where it's something
    /// Codealong allows a reviewer itself (autoreview.rs `Job::Allow`): a web search, which a
    /// review looks things up with, and which Cursor's command line asks about every time.
    /// Says what it allowed; None when it waits on something else, which stays yours to answer.
    fn allow_for_review(&self, _ctx: &Ctx, _session: &Session) -> Result<Option<String>> {
        Ok(None)
    }

    /// Answers the questions of the pending request `id` (`Pending::questions`): `answers` has
    /// each answered question's text for a key, and a choice's label, several for a question
    /// that takes more, or words of your own. Returns what happened, in a sentence.
    fn answer_questions(&self, _ctx: &Ctx, _session: &Session, _id: &str, _answers: &serde_json::Value) -> Result<String> {
        bail!("Answer it in {}: Codealong can't answer it from here.", self.harness().word())
    }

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
    /// `changed` is called whenever what's held does.
    #[allow(clippy::too_many_arguments)]
    fn hold_ask(&self, _changed: &dyn Fn(), _hook: &serde_json::Value, _pid: Option<u32>, _home: Option<&str>, _at: Option<i64>, _from: Option<u64>, _out: &mut crate::os::sock::UnixStream) -> bool {
        false
    }

    /// Lays a permission request its hook holds in the server over its session as the engine
    /// reads it (engine/sessions.rs): it needs you, for that call. By default it holds none.
    fn overlay_held(&self, _session: &mut Session) {}
}
