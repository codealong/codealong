//! A side conversation as the board lists it, without what was said: the engine's side.rs runs
//! them.

use serde::{Deserialize, Serialize};

/// A side conversation as the board lists it (`glances`): what it was first asked, how far it
/// went and whether its copy is answering, without what was said. The windows list it under its
/// session (src/ui/LaneRow.tsx `SideRow`) and in its header, and read the rest as they show it.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "SideGlance"))]
#[serde(rename_all = "camelCase")]
pub struct Glance {
    /// Its record's id (`Side::id`, `Kept::id`).
    pub id: String,
    /// The first line of what it was first asked.
    pub question: String,
    /// How many questions it's been asked.
    pub asked: usize,
    /// Its copy is answering.
    pub running: bool,
    /// It's the session's open one, which shows above its box until it's closed: its copy is
    /// there to ask, or ended and hasn't been closed.
    pub open: bool,
    pub started_at: i64,
    /// When it was last asked, or what was kept of it was written.
    pub last_at: i64,
    /// When it finished what it was asked, until it's read (`Open::answered_at`), and on the board
    /// until you've seen its session since (board.rs `settle_sides`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answered_at: Option<i64>,
}
