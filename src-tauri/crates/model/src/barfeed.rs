//! The todos that wait on you, as the board carries them: the engine's barfeed.rs works them out
//! and feeds the bar.

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BarTodo {
    pub id: String,
    pub title: String,
    /// Empty until you pick one or link a worktree.
    pub project: String,
    /// The worktree a session for it starts in: the first one linked to it.
    pub callsign: Option<String>,
    /// The day it's due, as `2026-10-03`.
    pub due: Option<String>,
    /// Since when it waits on you, epoch milliseconds: a todo due from the start of its day, here,
    /// so the most overdue comes first; a ready one from when it was made.
    pub since: i64,
    /// Its place in your order, which the queue goes by for ready todos (src/queue.ts `byPlace`).
    pub order: usize,
}

/// The todos that wait on you (`todo_lists`), worked out once as the board is composed
/// (`Board::todo_queue`): the bar's feed takes them from there, and so do the windows that go
/// through them, the main window's Todo panel and the waiting window, so all of them go by one
/// rule.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(default)]
pub struct TodoQueue {
    /// Due by `[queue] due_within` days from today: the most overdue first.
    pub due: Vec<BarTodo>,
    /// Ready to start but for those, in your order.
    pub ready: Vec<BarTodo>,
}
