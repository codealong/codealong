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
    pub ended: bool,
    /// Why it ended, when it wasn't you who hung up.
    pub why_ended: Option<String>,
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
}
