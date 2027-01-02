//! What a send comes to, as the engine's send.rs hands it back (it re-exports what's here under
//! the names it had): the prompt went where the session lives (`sent`), to its bot (`to_bot`), or
//! into a window for someone to send from there (`opened`), as `Sent`, which goes back to other
//! devices too and so is codealong-peer's; and the errors a send ends on that its callers tell
//! apart (`WaitsOnItsUser`, `DeliveryUncertain`, `SessionMoved`).

use codealong_peer_types::api::Sent;

use crate::marks::quoted;

/// The prompt went, where it lives.
pub fn sent(message: String) -> Sent {
    Sent { message, opened: false, fell_back: false, uncertain: false, queued: None, to_bot: false }
}

/// The prompt went to the session's bot instead, which takes it in the session it keeps going.
pub fn to_bot(message: String) -> Sent {
    Sent { to_bot: true, ..sent(message) }
}

/// The prompt is in a window that came forward, for someone to send from there.
pub fn opened(message: String) -> Sent {
    Sent { message, opened: true, fell_back: false, uncertain: false, queued: None, to_bot: false }
}

/// Why nothing was sent to a session: it waits on its user to answer a prompt (send.rs
/// `waits_on_you`). `to` is the resolved recipient session key (after any move forwarding) so the
/// outbox stores the message under the live copy's key; `agent` says the message was an agent's or
/// a side conversation's, which is told it's the session's user who answers; you're told to answer
/// it yourself.
#[derive(Debug, Clone)]
pub struct WaitsOnItsUser {
    pub to: String,
    pub title: String,
    pub agent: bool,
}

impl std::fmt::Display for WaitsOnItsUser {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.agent {
            true => write!(f, "{} is waiting on its user to answer a prompt, so nothing was sent. Try again once they have.", quoted(&self.title)),
            false => write!(f, "{} is waiting on you; open it to answer.", quoted(&self.title)),
        }
    }
}

impl std::error::Error for WaitsOnItsUser {}

/// Typed error signaling that ownership of an outbound message became uncertain across persistent
/// stores (e.g., `acp/queue.rs` wrote a tentative entry to `hosted.json` and failed to roll it
/// back when a prompt opened). Both callers and `outbox.rs` suppress retries and duplicates so
/// at most one store can recover the message.
#[derive(Debug, Clone)]
pub struct DeliveryUncertain(pub String);

impl std::fmt::Display for DeliveryUncertain {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for DeliveryUncertain {}

/// Typed error returned by the engine's send.rs (`ensure_not_moved`) when a session moved to a
/// newer copy, so `outbox::send_now` (bound strictly to its claimed recipient) treats a
/// mid-dispatch move as non-delivery rather than forwarding past a permission-escalating move.
#[derive(Debug, Clone)]
pub struct SessionMoved {
    pub from: String,
    pub to: String,
    pub message: String,
    /// Authoritative handover permission-escalation verdict from `origins::MoveLeg`, when recorded.
    pub escalates: Option<bool>,
}

impl std::fmt::Display for SessionMoved {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for SessionMoved {}
