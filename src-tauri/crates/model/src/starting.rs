//! A start whose session isn't on the board yet, as the board lists it: the engine's starting.rs
//! keeps them and reads their screens.

use serde::{Deserialize, Serialize};

/// A start whose session isn't on the board yet, as the windows list it under the session that
/// asked for it (`Board.starting`).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Starting {
    /// When it was started (`Pending::at`): which start it is, in the same worktree too.
    pub at: i64,
    pub account: String,
    /// Its harness's word (Codex), for its line.
    pub harness: String,
    /// The worktree it was started in (a lane id), and that worktree's name.
    pub lane: String,
    pub place: String,
    /// Started as a helper of the session (`codealong start --helper`).
    #[serde(default)]
    pub helper: bool,
    /// How its prompt opens (`origins::opening`): its line's title until its session has one.
    #[serde(default)]
    pub opens: Option<String>,
    /// The terminal it was started in (`apps.terminal`), where it's found, when it was.
    #[serde(default)]
    pub terminal: Option<String>,
    /// It's gone a few minutes without its session (`Pending::stuck`).
    #[serde(default)]
    pub stuck: bool,
    /// What its terminal shows at its foot (`foot`), when that was read.
    #[serde(default)]
    pub screen: Option<String>,
    /// Its harness's process, found in its terminal as its screen was last read by its prompt in
    /// its command line (`process_of`, `runs_it`): what shows its tab, presses keys there and
    /// closes it. None until then, and where it was found only as the one terminal that began in
    /// its worktree then, which could be another's once the helper's own has gone: that one's
    /// screen is read, but nothing is done to it.
    #[serde(default)]
    pub pid: Option<u32>,
    /// What its screen offers to pick from (`choices`), once it's stuck, to answer it with.
    #[serde(default)]
    pub choices: Vec<Choice>,
}

/// One of the choices a terminal UI's screen lists, as it numbers it.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct Choice {
    pub number: u8,
    pub words: String,
}
