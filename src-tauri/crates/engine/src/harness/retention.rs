//! How long a harness keeps its conversations, for `[sessions] keep_conversations` (retention.rs).
//!
//! A capability an adapter has or hasn't: `Archiving::retention` gives it for a harness whose old
//! conversations can go by themselves, either because it deletes them itself after a number of days
//! it can be told (Claude Code), or because it deletes one it's asked to (Codex). One without it
//! keeps what it keeps, whatever the setting says, and Settings says so.

use anyhow::Result;

use crate::config::AccountCfg;

/// A conversation last active before the day asked about.
#[derive(Debug, Clone, PartialEq)]
pub struct Past {
    /// Its session's id.
    pub id: String,
    /// When it was last active: when its record was last written to.
    pub at: i64,
    /// What its record takes on disk.
    pub bytes: u64,
    /// Why the harness's own records keep it (pinned in its app, a schedule of its writes to it).
    pub held: Option<String>,
}

pub trait Retention: Sync {
    /// The conversations `account` keeps that were last active before `before`.
    fn past(&self, account: &AccountCfg, before: i64) -> Result<Vec<Past>>;

    /// How they go.
    fn way(&self) -> Way<'_>;
}

pub enum Way<'a> {
    /// The harness deletes them itself after a number of days, which it can be told.
    Itself(&'a dyn Itself),
    /// Codealong asks the harness to delete each.
    Asked(&'a dyn Asked),
}

pub trait Itself: Sync {
    /// The days `account`'s own settings say, or None where they leave it to the default.
    fn days_set(&self, account: &AccountCfg) -> Result<Option<u32>>;

    /// The days it keeps them when nothing says.
    fn default_days(&self) -> u32;

    /// Tells it `days`, or with None, to go by its default again.
    fn set_days(&self, account: &AccountCfg, days: Option<u32>) -> Result<()>;
}

pub trait Asked: Sync {
    /// Deletes those of `ids` nothing active since `before` still needs, a few seconds' worth at a
    /// time, and says what came of each: why it stayed, or None once it's gone. One it leaves out
    /// wasn't got to; an error is none of them.
    fn delete_past(&self, account: &AccountCfg, ids: &[String], before: i64) -> Result<Vec<(String, Option<String>)>>;
}
