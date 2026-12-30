//! How a prompt reaches a session, and what it holds until its turn ends. Asked by send.rs,
//! wakeask.rs, actions/session.rs.
//!
//! A capability of every harness's adapter (`Adapter` extends it).

use anyhow::{bail, Result};
use codealong_peer::api::Unqueued;

use super::{Base, Ctx};
use crate::config::AccountCfg;
use crate::model::Session;

/// How a prompt reaches a session, and what it holds until its turn ends.
pub trait Sending: Base {
    /// The ways a prompt can reach the session, best first (`send.rs` tries them in order):
    /// typed into its terminal, a new terminal that resumes it, or a way of the harness's own,
    /// a type of its module's that sends by it (`send::Own`). None: Codealong can't send it
    /// anything, and says to open it.
    fn routes(&self, _account: &AccountCfg, _session: &Session) -> Vec<crate::send::Route> {
        Vec::new()
    }

    /// How a prompt typed into the session's terminal names its attachments: as paths it can
    /// read, or the way the harness itself mentions files.
    fn typed_attachments(&self) -> crate::attachments::Style {
        crate::attachments::Style::Path
    }

    /// Whether a prompt led by `!` typed into the session's terminal runs the rest in its own
    /// shell, as its box takes one (Claude Code's bash mode, Codex's shell command), rather than
    /// going to the agent as words: a command of yours for its shell is typed there then
    /// (`send::shell_routes`).
    fn typed_shell_commands(&self) -> bool {
        false
    }

    /// Whether the session's input box may still hold text of its own, which what's typed
    /// would be added to: the box is cleared first then.
    fn clears_before_typing(&self, _account: &AccountCfg, _session: &Session) -> bool {
        false
    }

    /// Whether the harness has a way in of its own for another session's message (one of its
    /// `routes` that `takes_agents`), which tells the session whose it is. An agent's message
    /// then goes only that way: typed into the terminal it would read as the user's own words.
    fn takes_messages(&self) -> bool {
        false
    }

    /// Whether a running turn takes in a held message between steps (rather than waiting for the
    /// turn to end).
    fn takes_between_steps(&self) -> bool {
        false
    }

    /// Whether what you send can reach the agent in the turn it's taking at once, rather than
    /// once the step it's on ends: its box's Send now. Asked of every session whose turn is
    /// running each time the board is put together, so it only looks, cheaply. `send` carries it
    /// out by the way the prompt goes: `sends_now_with` where it's typed, the Codex app's steer,
    /// OpenCode's `steer` delivery.
    fn steers(&self, _ctx: &Ctx, _session: &Session) -> bool {
        false
    }

    /// The keys typed after a prompt in place of Return to send it now (`steers`): characters
    /// as typing writes them. None where Return already sends it into the running turn.
    fn sends_now_with(&self) -> Option<&'static str> {
        None
    }

    /// The id a message just typed into the session, or handed it, since `since` (ms) went under
    /// in what its harness holds until the turn ends (`Session::queued`), for the window to show
    /// it there (`Sent::queued`). None where the harness lists nothing, or didn't hold it. It may
    /// wait a moment for the harness to write it.
    fn queued_as(&self, _account: &AccountCfg, _session: &Session, _text: &str, _since: i64) -> Option<String> {
        None
    }

    /// Sends a message it holds until the session's turn ends (`id`, one of `Session::queued`)
    /// into the turn it's taking now, and takes it out of what's held: Send now for a message
    /// already sent. Says what happened. Only a harness that lists what it holds has any.
    fn steer_queued(&self, _ctx: &Ctx, session: &Session, _id: &str) -> Result<String> {
        bail!("{} can't send what it holds for {} any sooner.", self.harness().word(), crate::send::quoted(&session.title))
    }

    /// Takes a message it holds until the session's turn ends (`id`, one of `Session::queued`)
    /// out of what's held, so it never goes: Remove beside a message already sent. Says what
    /// happened, with the others it held that went back in where taking one out took them all.
    /// Only a harness that lists what it holds has any.
    fn remove_queued(&self, _ctx: &Ctx, session: &Session, _id: &str) -> Result<Unqueued> {
        bail!("{} can't take back what it holds for {}.", self.harness().word(), crate::send::quoted(&session.title))
    }

    /// Whether `steer_queued` can stop the step the turn is on, a reply or a command cut short, as
    /// a stop does, rather than handing the message in beside it: then it goes in stops.log.
    fn steer_queued_stops(&self) -> bool {
        false
    }

    /// Whether the session, which isn't running, would hold another agent's message for its
    /// user if it ran, by the mode its files say it last ran in: a message from a sender that
    /// doesn't skip permission prompts, to one that does. It's resumed on such a message only
    /// when it wouldn't (send/wake.rs `wakes`), so true wherever Codealong can't tell. A harness
    /// without a way in for other sessions' messages (`takes_messages`) gets them typed, and
    /// holds none.
    fn would_hold_messages(&self, _ctx: &Ctx, _session: &Session) -> bool {
        self.takes_messages()
    }

    /// Takes a batch of a reply its hook handed the server as the session writes it
    /// (`server::Request::MessageShown`), for the account whose folder is `home`. The server asks
    /// every adapter until one has; by default none is its hook's, and it says false.
    fn reply_shown(&self, _hook: &serde_json::Value, _home: &str) -> bool {
        false
    }
}
