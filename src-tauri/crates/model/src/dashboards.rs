//! A dashboard a bot keeps, as the board lists it with the bot: the engine's dashboards/ keeps
//! the dashboards and asks their bots to write them again.

use serde::{Deserialize, Serialize};

/// A dashboard a bot keeps, as its settings list it.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "DashKept"))]
pub struct Kept {
    pub id: String,
    pub name: String,
    /// The project it's in, as the app names it, or All projects.
    pub project: String,
}
