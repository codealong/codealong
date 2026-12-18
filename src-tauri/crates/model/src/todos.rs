//! A todo as the board and todos.json have it, and how what's written by hand is read: the
//! engine's todos.rs keeps the list and changes it.

use codealong_sys::util::{civil_from_days, days_from_civil};
use serde::{Deserialize, Deserializer, Serialize};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "kebab-case")]
pub enum TodoStatus {
    #[default]
    Todo,
    /// An agent is on it. The other spellings are for lists written by hand or by an agent.
    #[serde(alias = "in_progress", alias = "inprogress", alias = "doing")]
    InProgress,
    #[serde(alias = "complete", alias = "completed")]
    Done,
}

/// A todo marked as waiting, on something outside the list.
#[derive(Serialize, Clone, PartialEq, Debug, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Waiting {
    /// What it waits for, in a few words. Can be empty.
    pub note: String,
    /// When it was marked; 0 when written by hand without a time.
    pub since: i64,
}

/// A todo marked as ready for review: the agent's part of its work is done, and it waits on your
/// verdict (a look, a test, a merge).
#[derive(Serialize, Clone, PartialEq, Debug, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TodoReview {
    /// What to look at, in a few words. Can be empty.
    pub note: String,
    /// When it was marked; 0 when written by hand without a time.
    pub since: i64,
}

/// A wait, or a review, as it's written: `{"note": …, "since": …}`, or by hand just the note, or
/// `true`; `false` is none.
#[derive(Deserialize)]
#[serde(untagged)]
enum WaitingIn {
    Flag(bool),
    Note(String),
    Full {
        #[serde(default)]
        note: String,
        #[serde(default)]
        since: i64,
    },
}

impl WaitingIn {
    fn into_waiting(self) -> Option<Waiting> {
        match self {
            WaitingIn::Flag(false) => None,
            WaitingIn::Flag(true) => Some(Waiting::default()),
            WaitingIn::Note(note) => Some(Waiting { note, since: 0 }),
            WaitingIn::Full { note, since } => Some(Waiting { note, since }),
        }
    }
}

/// A todo's `waiting`: none when it's missing, null or false. A change to a todo reads its
/// `waiting` by it too (the engine's `TodoPatch`).
pub fn waiting_field<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Waiting>, D::Error> {
    Ok(Option::<WaitingIn>::deserialize(d)?.and_then(WaitingIn::into_waiting))
}

/// A todo's `review`, written as a wait is: none when it's missing, null or false. A change to a
/// todo reads its `review` by it too.
pub fn review_field<'de, D: Deserializer<'de>>(d: D) -> Result<Option<TodoReview>, D::Error> {
    Ok(waiting_field(d)?.map(|w| TodoReview { note: w.note, since: w.since }))
}

/// A due date made usable: `2026-10-03` (`2026-10-3` too), or a time on that day
/// (`2026-10-03T09:00:00Z`) as the day. Anything else, or a day the calendar doesn't have, is
/// none.
pub fn clean_due(s: &str) -> Option<String> {
    let day = s.trim().split(['T', ' ']).next()?;
    let mut parts = day.split('-').map(|p| p.parse::<i64>().ok().filter(|_| !p.is_empty() && p.len() <= 4));
    let (y, m, d) = (parts.next()??, parts.next()??, parts.next()??);
    if parts.next().is_some() || !(1970..=9999).contains(&y) || !(1..=12).contains(&m) || d < 1 {
        return None;
    }
    // A day past the month's end comes back as a day of the next month.
    if civil_from_days(days_from_civil(y, m, d)) != (y, m, d) {
        return None;
    }
    Some(format!("{y:04}-{m:02}-{d:02}"))
}

/// A todo's `due` as it's read: any date `clean_due` takes, and nothing for anything else, so a
/// list written by hand never fails to read for its dates.
fn due_field<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    Ok(Option::<serde_json::Value>::deserialize(d)?.as_ref().and_then(|v| v.as_str()).and_then(clean_due))
}

/// A start in the Claude or Codex app, waiting for its session to show up.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PendingStart {
    /// The worktree it started in.
    pub lane: String,
    /// `claude` or `codex`.
    pub harness: String,
    pub account: String,
    pub at: i64,
}

/// A todo's primary session (see the top of the engine's todos.rs).
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "TodoPrimary"))]
#[serde(rename_all = "camelCase")]
pub struct Primary {
    /// Its key.
    pub session: String,
    /// When it became the primary one.
    #[serde(default)]
    pub since: i64,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Todo {
    /// Letters, digits, `-` and `_`. One written by hand without an id, or with other
    /// characters, gets one when it's read.
    #[serde(default)]
    pub id: String,
    /// The project it belongs to; empty until you pick one or link a worktree.
    #[serde(default)]
    pub project: String,
    #[serde(default)]
    pub title: String,
    /// Plain text. Images are `![…](images/<name>)`; see attachments.rs.
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub status: TodoStatus,
    /// Label ids, in the order you added them.
    #[serde(default)]
    pub labels: Vec<String>,
    /// Worktrees (lane ids) it's linked to.
    #[serde(default)]
    pub worktrees: Vec<String>,
    /// Session keys it's linked to.
    #[serde(default)]
    pub sessions: Vec<String>,
    #[serde(default)]
    pub created_at: i64,
    #[serde(default)]
    pub updated_at: i64,
    #[serde(default)]
    pub done_at: Option<i64>,
    #[serde(default)]
    pub pending: Vec<PendingStart>,
    /// Todos this one waits on, by id, in the order you added them. It's blocked until each
    /// is done. An id whose todo was deleted stays, so the delete can be undone, and is
    /// otherwise ignored.
    #[serde(default)]
    pub depends_on: Vec<String>,
    /// Marked as waiting, on something outside the list. Left out when it isn't.
    #[serde(default, deserialize_with = "waiting_field", skip_serializing_if = "Option::is_none")]
    pub waiting: Option<Waiting>,
    /// Marked as ready for review: only an in-progress todo is. Left out when it isn't, so a
    /// build from before reads the file as it did.
    #[serde(default, deserialize_with = "review_field", skip_serializing_if = "Option::is_none")]
    pub review: Option<TodoReview>,
    /// The day it's due, as `2026-10-03`. A done todo keeps it. Left out when it has none.
    #[serde(default, deserialize_with = "due_field", skip_serializing_if = "Option::is_none")]
    pub due: Option<String>,
    /// Its primary session, kept after that session stops as the one that had it last. Left out
    /// when it has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub primary: Option<Primary>,
    /// When it was archived (see the top of the engine's todos.rs). Left out when it isn't, so a build from
    /// before reads the file as it did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archived_at: Option<i64>,
    /// Out of what waits on you (the notch's queue, barfeed.rs) until then, epoch milliseconds,
    /// as a snoozed session is. Its due date stays as it is. Left out when it isn't snoozed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snoozed_until: Option<i64>,
    // An imported item has no local links to check against team sharing rules.
    // Never re-publish it when this computer shares its own personal summaries.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub private_copy: bool,
}
