//! A listening that hears with another Mac's ear, as the two Macs tell each other of it
//! (`Msg::Ears`): you're at one Mac, in a meeting, and the session that listens runs on another.
//! The Mac you're at hears (its microphone, what it plays) and hands what it heard to the Mac whose
//! session listens (`Ears::Heard`), which runs the listening as it would one of its own: the
//! transcript, telling the session, its notes. That Mac hands back what its windows are shown of
//! the listening (`Ears::Shown`) and where it stands (`Ears::Glance`), so the windows at the Mac
//! you're at show it too. Each goes only to a Mac that says it knows `proto::EARS`.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// One step of a listening heard on another Mac.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "kind", rename_all = "kebab-case", rename_all_fields = "camelCase")]
pub enum Ears {
    /// From the Mac that hears to the Mac whose session listens: what its ear heard for
    /// `listening` (the id that Mac gave it), each an event as the engine's ear.rs `Event` writes
    /// itself, in the order heard.
    Heard { listening: String, events: Vec<Value> },
    /// From the Mac whose session listens back to the Mac that hears: an event its windows were
    /// shown of `listening` (`event`, the name they hear it by, and what it carried), whose
    /// `session` is the key the session has there now: one that went on as a copy has another.
    Shown { listening: String, event: String, payload: Value },
    /// From the Mac whose session listens back to the Mac that hears: where `listening`, of
    /// `session` (its key there now), stands, as the board there lists it, or None once it's not
    /// hearing any more.
    Glance { listening: String, session: String, glance: Option<Value> },
}
