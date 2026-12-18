//! The meeting on offer, as the windows show it: the engine's meetings.rs offers it.

use serde::{Deserialize, Serialize};

use crate::ear::Meeting;

/// The meeting on offer, as the windows show it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "MeetingOffer"))]
#[serde(rename_all = "camelCase")]
pub struct Offer {
    #[serde(flatten)]
    pub meeting: Meeting,
    /// You took it, and its session is being started: nothing's hearing yet.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub taking: bool,
}
