//! Talking with a session out loud, both ways at once: a voice that hears you and speaks, on one
//! of your accounts. Asked by call.rs, which is the only one to.
//!
//! A capability of every harness's adapter (`Adapter` extends it).

use anyhow::{bail, Result};

use super::Base;
use crate::config::AccountCfg;

/// A voice that hears and speaks at once, on a plan its account already has.
pub trait Voices: Base {
    /// Whether its accounts can give a call its voice (`dial`).
    fn speaks(&self) -> bool {
        false
    }

    /// Whose servers a call's audio goes to, as the call says before it begins.
    fn audio_goes_to(&self) -> &'static str {
        ""
    }

    /// Starts a voice on `account` for the window that has the microphone: `ask.offer` is that
    /// window's WebRTC offer, and the answer to it comes back with the line. The audio goes between
    /// the window and the provider, never through here. What it hears comes to `on`, from a thread
    /// of its own, which mustn't ask anything of the line there. The voice knows nothing of any
    /// session: what you ask of it comes as `Heard::Asked`, and it says what it's given to.
    fn dial(&self, _account: &AccountCfg, _ask: &Dial, _on: Box<dyn Fn(Heard) + Send + Sync>) -> Result<(Box<dyn Line>, String)> {
        bail!("{} has no voice for a call.", self.harness().word())
    }
}

/// What a voice is started with (`Voices::dial`): the window's WebRTC offer, and what it's told
/// before anything is said, which it has to go by: who it is, how it goes about it, and where things
/// stand (`prompt`).
pub struct Dial {
    pub offer: String,
    pub prompt: String,
}

/// What a voice hears and says, as its line tells it.
#[derive(Debug, Clone, PartialEq)]
pub enum Heard {
    Connected,
    /// More of what you (`mine`) or the voice are saying.
    Saying { mine: bool, more: String },
    /// All of what one of you just said.
    Said { mine: bool, text: String },
    /// What you want passed on, in your words.
    Asked(String),
    /// The call is over at the provider's end, with why when it says.
    Over(Option<String>),
}

/// A call's voice, once it's connected (`Voices::dial`). It ends with this.
pub trait Line: Send + Sync {
    /// Has it say something, whether or not you asked: in its own words, so nothing that has to
    /// be exact goes only this way.
    fn say(&self, text: &str) -> Result<()>;
    /// Gives it something to go by from now on, saying nothing of it.
    fn tell(&self, text: &str) -> Result<()>;
    fn hang_up(&self);
}
