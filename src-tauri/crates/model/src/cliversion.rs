//! Where an account's command line stands against the newest there is, as the board and the
//! windows show it: the engine's cliversion.rs reads it and brings one up to date.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// One account's command line, for the board. Accounts of one harness usually run the same
/// program, and each says so for itself.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CliVersion {
    pub account: String,
    /// The version here, as the program says it; none when it isn't found or doesn't say.
    pub installed: Option<String>,
    /// The newest one that what installed it has. One that can't be read keeps the last that was.
    pub latest: Option<String>,
    /// `latest` is newer than `installed`.
    pub outdated: bool,
    /// What brings it up to date, as you'd type it: `codex update`, `brew upgrade --cask codex`.
    /// None where Codealong doesn't know how it was installed.
    pub update: Option<String>,
    /// Why there's a version it can't say, in words.
    pub note: Option<String>,
    /// The program's file as it was read, and when that was last written, for the engine to see
    /// it replaced meanwhile. The engine's own: not sent to windows.
    #[serde(skip)]
    pub file: Option<(PathBuf, i64)>,
}
