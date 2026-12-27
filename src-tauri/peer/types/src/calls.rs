//! A call: talking with a session or a bot out loud, both ways at once (the engine's call.rs), as
//! the window or the device it's made from is told of it. What's said goes between the one you call
//! from and the voice's provider, never between your devices: the Mac whose session it is hands on
//! the offer of the one calling and the voice's answer (`CallAnswer`), then says how the call
//! stands (`CallNow`).

use serde::{Deserialize, Serialize};

use crate::model::Emblem;

/// Where a call is with whoever you called.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum CallPhase {
    #[default]
    Connecting,
    Listening,
    /// They're at work, on what you asked or something else.
    Working,
    /// They wait on you at a prompt, to be answered by hand.
    ByHand,
}

/// Something said on a call, as its captions have it.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CallLine {
    pub mine: bool,
    pub text: String,
    /// Still being said.
    pub saying: bool,
}

/// Who a call would be with and on whose voice, to say before it begins.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CallPlan {
    /// A session's key, or a bot's with no session (the engine's `bots::stand_in_key`).
    pub with: String,
    pub name: String,
    /// It's a bot, whose face is drawn as one.
    pub bot: bool,
    pub face: Option<Emblem>,
    /// The account whose plan speaks, and whose servers the audio goes to.
    pub account: String,
    pub audio_goes_to: String,
}

/// The call as it is, for the one it's made from.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CallNow {
    pub id: String,
    #[serde(flatten)]
    pub plan: CallPlan,
    pub started_at: i64,
    pub phase: CallPhase,
    /// What they wait on you for, by hand.
    pub waits_for: Option<String>,
    pub lines: Vec<CallLine>,
    /// Where it is among what waits on you, for a talk with the whole queue.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub queue: Option<CallQueue>,
    pub ended: bool,
    /// Why it ended, when it wasn't you who hung up.
    pub why_ended: Option<String>,
}

/// Who a talk with everything that waits on you is with, in place of a session's key; with a
/// project after a colon, with what waits in it, and with several, a line each, in any of them.
pub const QUEUE: &str = "queue";

/// Where a talk with the queue stands (the engine's call/queue.rs).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(default, rename_all = "camelCase")]
pub struct CallQueue {
    /// The one it's on, by its row's key: a session's, a PR's, or `todo:<id>`.
    pub at: Option<String>,
    pub title: String,
    /// How many still wait, the one it's on among them, and how many were dealt with on it.
    pub left: u32,
    pub dealt: u32,
    /// What it's about to do, each with the time you have to stop it, the latest last.
    pub acts: Vec<CallAct>,
    /// What it asked a session on the side and waits to hear, by title.
    pub asked: Vec<String>,
    /// How many times you've asked to see one, and which the last was, by its row's key: a phone opens
    /// its page as the count goes up.
    pub opened: u32,
    pub open: Option<String>,
}

/// Something a talk is about to do as you, once its time runs out: Cancel, on screen or said,
/// stops it.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CallAct {
    pub id: String,
    /// What, for its button: "Merge #409, Retry webhooks once".
    pub label: String,
    /// The row it's about, by key; empty for several.
    pub key: String,
    /// How long it had, and what was left of it as this was told, which stands still while `held`:
    /// you're speaking, or what you said is being worked out.
    pub for_ms: i64,
    pub left_ms: i64,
    pub held: bool,
    /// When that was left (this Mac's clock), so an answer of the same act later counts on from it.
    pub at: i64,
}

/// The answer to a caller's offer, with the call it's on.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CallAnswer {
    pub sdp: String,
    pub call: CallNow,
}

/// How a call stands (`api::CALL_NOW`), and which change of it that is, to ask on from.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct CallStands {
    pub change: u64,
    pub call: CallNow,
    /// The Mac's clock as it answered, which a phone's can differ from: how much of an act's time is
    /// left goes by it (`CallAct::at`).
    pub now: i64,
}
