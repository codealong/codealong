//! How a prompt reaches a session, and what it holds until its turn ends. Asked by send.rs,
//! wakeask.rs, actions/session.rs.
//!
//! A capability of every harness's adapter (`Adapter` extends it).

use std::sync::Arc;

use anyhow::{bail, Result};
use codealong_peer::api::{Sent, Unqueued, Way};

use super::{turn_running, Base, Ctx, Switch};
use crate::attachments;
use crate::config::AccountCfg;
use crate::model::{Session, Status};
use crate::send::quoted;

/// How a prompt reaches a session, and what it holds until its turn ends.
pub trait Sending: Base {
    /// The ways a prompt can reach the session, best first (`send.rs` tries them in order):
    /// typed into its terminal, a new terminal that resumes it, or a way of the harness's own,
    /// a type of its module's that sends by it (`send::Own`). None: Codealong can't send it
    /// anything, and says to open it.
    fn routes(&self, _account: &AccountCfg, _session: &Session) -> Vec<Route> {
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
        bail!("{} can't send what it holds for {} any sooner.", self.harness().word(), quoted(&session.title))
    }

    /// Takes a message it holds until the session's turn ends (`id`, one of `Session::queued`)
    /// out of what's held, so it never goes: Remove beside a message already sent. Says what
    /// happened, with the others it held that went back in where taking one out took them all.
    /// Only a harness that lists what it holds has any.
    fn remove_queued(&self, _ctx: &Ctx, session: &Session, _id: &str) -> Result<Unqueued> {
        bail!("{} can't take back what it holds for {}.", self.harness().word(), quoted(&session.title))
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

/// How a prompt reaches a session, tried in order until one works.
#[derive(Debug, Clone)]
pub enum Route {
    /// Pasted into the session's terminal tab, then Return.
    Type { pid: u32 },
    /// Not running: a new terminal resumes it with the prompt.
    Resume,
    /// A way in of the harness's own, which its module sends by.
    Own(Arc<dyn Own>),
}

impl Route {
    /// What goes this way lands in the session's own box as if typed there: its terminal, or a
    /// harness's own way that pastes into it (`Own::as_typed`, a background job's box), so a
    /// harness's command goes in as one.
    pub fn as_typed(&self) -> bool {
        match self {
            Route::Type { .. } => true,
            Route::Own(own) => own.as_typed(),
            Route::Resume => false,
        }
    }
}

/// One of a harness's own ways in, as its adapter lists it (`Adapter::routes`): its background
/// service, a socket its sessions listen on, its app. The harness's module has the type, and
/// with it everything about how a prompt goes that way.
pub trait Own: std::fmt::Debug + Send + Sync {
    /// What it comes to, for the session's box to say before you send (`way_in`). The words
    /// go to other devices too, so they're codealong-peer's.
    fn way(&self) -> Way;

    /// Whether another agent's message may go this way: one that tells the session whose the
    /// message is, or posts it with nobody needed at this Mac. Not one where it would read as
    /// the session's user's own words, or that leaves the prompt for someone to send.
    fn takes_agents(&self) -> bool;

    /// What goes this way lands in the session's own box as if typed there (a background job's
    /// terminal), so a prompt that starts with `!` runs in the session's shell (`shell_command`).
    /// Not a way that hands the agent the words, or opens an app with them.
    fn as_typed(&self) -> bool {
        false
    }

    /// A command of yours led by `!` sent this way runs in the session's own shell, as its
    /// harness's box runs one, rather than going to the agent as words: pasted into its box
    /// (`as_typed`), or by a way of the harness's own to run a command in the session, which
    /// `deliver` takes when `Delivery::shell_command` says so.
    fn runs_shell_commands(&self) -> bool {
        self.as_typed()
    }

    /// Nothing takes the prompt this way: the harness takes none from outside, and it's only
    /// left on the clipboard for someone at this Mac to paste. An agent is told as much.
    fn leaves_it_to_paste(&self) -> bool {
        false
    }

    /// What goes this way goes in under the dialog of another session's message the session holds
    /// for your OK and leaves it up: no key reaches its terminal, and it won't hold this message
    /// too (`bypasses`: it may claim the session's class, `Delivery::bypasses`). `past_held_routes`.
    fn goes_past_a_held_message(&self, _session: &Session, _bypasses: bool) -> bool {
        false
    }

    /// Sends the message this way, and says how it went.
    fn deliver(&self, d: &Delivery) -> Result<Sent>;

    /// The app this way goes through sets the model and effort level the session's next turn
    /// runs on, running or not (`switch`).
    fn switches(&self) -> bool {
        false
    }

    /// Switches the session to a model or an effort level this way, for it alone, and says the
    /// one it's on now, which may be the nearest the model takes. Only where `switches`.
    fn switch(&self, session: &Session, _account: &AccountCfg, to: Switch) -> Result<String> {
        bail!("{} can't be switched to another {} this way.", quoted(&session.title), to.what())
    }
}

impl<T: Own + 'static> From<T> for Route {
    fn from(own: T) -> Route {
        Route::Own(Arc::new(own))
    }
}

/// Two ways in are the same, for a test, when they read the same.
#[cfg(test)]
impl PartialEq for Route {
    fn eq(&self, other: &Route) -> bool {
        format!("{self:?}") == format!("{other:?}")
    }
}

/// What a harness's own way in is handed to send.
pub struct Delivery<'a> {
    pub session: &'a Session,
    pub account: &'a AccountCfg,
    /// The text as the session gets it, before its attachments are written out for the way in.
    pub text: &'a str,
    /// An agent's message: the name its sender's session goes by, for a way in that says whose
    /// a message is. None for yours.
    pub agent: Option<&'a str>,
    /// Whether its sender skips permission prompts itself, so that the message may say so to a
    /// session that skips them too: you, or an agent whose own session does.
    pub bypasses: bool,
    /// Sent now, while the session's turn runs: into that turn at once, by the harness's own way
    /// to (`harness::steerable`), rather than once the step it's on ends.
    pub now: bool,
    /// Why typing into the session's terminal didn't work, when that was tried first.
    pub untyped: Option<&'a str>,
}

impl Delivery<'_> {
    pub fn from_agent(&self) -> bool {
        self.agent.is_some()
    }

    /// A command of yours led by `!`, for the session's own shell: it comes only a way that
    /// `runs_shell_commands` (`shell_routes`). An agent's message, or Codealong's, starts with
    /// who it's from, so it's never one.
    pub fn shell_command(&self) -> bool {
        self.agent.is_none() && shell_command(self.text)
    }

    /// The session's title as a sentence names it.
    pub fn title(&self) -> String {
        quoted(&self.session.title)
    }

    /// The session is in the middle of a turn, and takes the prompt after it.
    pub fn busy(&self) -> bool {
        mid_turn(self.session)
    }
}

/// Whether a session is in the middle of a turn, stuck in one too, so a prompt goes in once the
/// step it's on ends. One working only on what its turn left running in the background
/// (`Session::waits_in_background`) takes it as a new turn at once.
pub fn mid_turn(session: &Session) -> bool {
    (session.status == Status::Working && !session.waits_in_background()) || turn_running(session)
}

/// Whether a prompt is a command for the session's own shell: it starts with `!`, which Claude
/// Code's box takes as one (bash mode), running it in the session and handing the agent what it
/// prints. A prompt that opens with an image isn't one: the `!` is the image's, which Claude
/// Code's box gets as a mention (`Adapter::typed_attachments`), so it goes any way a prompt does.
pub fn shell_command(text: &str) -> bool {
    let text = text.trim_start();
    text.starts_with('!') && !attachments::leads_with_link(text)
}
