//! What becomes of a PR's news while its primary session isn't running, as the board shows it:
//! the engine's nudges.rs works it out.

use serde::{Deserialize, Serialize};

/// What becomes of a PR's news while its primary session, a session on this Mac, isn't running
/// (`stopped_primaries`): what `due` goes by, and what the PR's card says under its switch.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "PrStopped"))]
#[serde(rename_all = "camelCase")]
pub enum Stopped {
    /// It's resumed out of sight to be told, or told where its harness takes a message while it
    /// doesn't run (send.rs `tell_waking`).
    Resumes,
    /// Not while another of the PR's sessions runs.
    Beside,
    /// Not at all.
    Never,
}
