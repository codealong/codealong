//! Where a session that improves Codealong goes, as the board shows it: the engine's
//! improve_model.rs finds it.

use serde::{Deserialize, Serialize};

/// Where a session that improves Codealong goes, on the board.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Improve {
    /// The project Codealong's source is in, when it's in one of yours.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// The worktree the session starts in: the source's main checkout, or another of its
    /// worktrees when the main checkout isn't on the board.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lane_id: Option<String>,
    /// Codealong's source, found in a folder Codealong searches but in none of your projects: a
    /// project can be made for it. None when the source is in a project, or isn't on this Mac.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<Source>,
    /// This app is the Codealong people install (a release, `updates::enabled`), not a build of
    /// the source: a change made to the source never shows in it, so the panel suggests setting
    /// up Codealong Dev first, which an agent can do (agentTasks.ts `devSetupTask`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub installed: bool,
}

/// A checkout of Codealong's source in none of your projects.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "ImproveSource"))]
#[serde(rename_all = "camelCase")]
pub struct Source {
    /// Its main checkout's folder.
    pub root: String,
    /// `github.com/owner/name`, as `[[projects]] repos` name repos, when it has a remote; a
    /// project for a checkout with none lists its folder instead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
}
