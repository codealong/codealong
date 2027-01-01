//! The schedules a harness keeps itself, outside Codealong's. Asked by the Schedules view
//! (schedules/harnesses.rs), which opens their links through the app (`open_link`).
//!
//! A capability of every harness's adapter (`Adapter` extends it).

use anyhow::{bail, Result};
use serde::Serialize;

use super::Base;
use crate::config::AccountCfg;
use crate::model::{Harness, Session};

/// The schedules a harness keeps itself, outside Codealong's.
pub trait Schedules: Base {
    /// The schedules the harness keeps itself for the account, outside Codealong's, for the
    /// Schedules view to list (schedules/harnesses.rs): what its sessions (`sessions`, the
    /// account's on the board) scheduled inside their processes, or what its app runs on a
    /// schedule. Read when a window asks, so it may read records.
    fn own_schedules(&self, _account: &AccountCfg, _sessions: &[&Session], _now: i64) -> Vec<Kept> {
        Vec::new()
    }

    /// Opens a link one of its `own_schedules` gave (`Kept::link`) where it lives: its app.
    fn open_link(&self, _url: &str) -> Result<()> {
        bail!("{} has no links to open.", self.harness().word())
    }
}

/// A schedule a harness keeps, as the Schedules view lists it (`src/types.ts` `HarnessSchedule`).
#[derive(Serialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "HarnessSchedule"))]
#[serde(rename_all = "camelCase")]
pub struct Kept {
    /// Unique among them: the harness, the account and its own id.
    pub key: String,
    pub harness: Harness,
    pub account: String,
    /// Its id where it's kept: a cron job's, an automation's.
    pub id: String,
    /// What the harness calls it: Loop, Cron job, Heartbeat, Automation.
    pub kind: String,
    pub name: String,
    pub prompt: String,
    pub when_words: String,
    /// When it runs next, where that can be told.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub next_at: Option<i64>,
    pub paused: bool,
    /// The session it wakes, or sends its runs to, where the board has it.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub session: Option<String>,
    /// The folders its runs start sessions in, for one that starts its own: the projects it's in.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub folders: Vec<String>,
    /// A link that opens it where it lives (`Adapter::open_link`).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub link: Option<String>,
    /// What keeps it going, in a sentence: only while a process runs, or an app is open.
    pub lasts: String,
    /// Why it can't run, where its harness would skip it every time: a Codex heartbeat whose
    /// thread is gone (codex/automations.rs).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub problem: Option<String>,
}
