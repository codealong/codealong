//! Side conversations as devices share them (`Msg::Side`, `api::SIDE_ASK`, `api::SIDE_GET`,
//! `api::SIDE_PAST`): each question and its answer, the live side conversation, and what Codealong
//! keeps to read later.

use serde::{Deserialize, Serialize};

fn is_zero(n: &u64) -> bool {
    *n == 0
}

/// One question in a side conversation, and its answer.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SideTurn {
    /// Stable id for acting on a queued turn (`side-unqueue`, `side-steer`) without racing on index.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub question: String,
    /// The answer so far.
    #[serde(default)]
    pub answer: String,
    /// What the copy did to answer: its tool calls, a line each, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<String>,
    /// The tool it's running now, as a line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    #[serde(default)]
    pub done: bool,
    /// Why it ended without an answer, or with half of one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// When it was asked.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub at: i64,
}

/// A session's side conversation, as the windows show it (the engine's side.rs). With no turns
/// there is none: the session's open one has gone.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(optional_fields))]
#[serde(rename_all = "camelCase", default)]
pub struct Side {
    /// Which of the session's side conversations: its record's id (`SideKept`).
    pub id: String,
    /// The session it's about.
    pub key: String,
    pub turns: Vec<SideTurn>,
    /// The copy is answering.
    pub running: bool,
    /// The copy is gone (it sat idle, or stopped): what was said can still be read, and the
    /// next question goes to a new copy, told what was said.
    pub ended: bool,
    /// The account whose agent answers, where that's chosen: a PR's conversation's. A session's
    /// copy answers on the session's own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    /// The model and effort it answers on, where they were chosen with the account; none for the
    /// account's own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// It was closed while its copy answered, and the copy answers what it was asked before it
    /// ends: no longer the session's open one, it's read where the kept ones are (`SIDE_PAST`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub closed: bool,
    /// Monotonic revision bumped on every state change of this side conversation (ask, stop,
    /// unqueue, steer, close, reopen, streaming event) so windows can tell stale out-of-order
    /// events apart even when stop/unqueue shrinks `turns`.
    #[serde(default, skip_serializing_if = "is_zero")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub rev: u64,
}

/// A side conversation as Codealong keeps it, to read once its copy is gone: the turns that
/// ended, with or without an answer.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SideKept {
    pub id: String,
    /// The session it was about.
    pub key: String,
    /// The session's title when it was asked.
    #[serde(default)]
    pub title: String,
    pub started_at: i64,
    /// When it was last asked or answered.
    pub last_at: i64,
    pub turns: Vec<SideTurn>,
    /// It was closed while its copy answered, and the copy is answering still: read as it is
    /// (`SIDE_PAST`), never kept so.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub answering: bool,
    /// When it finished answering, until it was asked again or closed with nothing left to
    /// answer: what its session waits on you for (`model::Session::side_answer`). None in what
    /// was kept before 2026-10-30, none of which waits on you.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answered_at: Option<i64>,
}
