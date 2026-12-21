//! A listening as the board lists it, and what its session is asked to make of what it hears: the
//! engine's listen.rs runs them.

use serde::{Deserialize, Serialize};

/// What the session is asked to make of what it hears.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "ListeningRole"))]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// Keeps notes of the meeting in a file: decisions, who does what, open questions.
    #[default]
    Notes,
    /// Coaches you through it: each reply a few short lines to glance at while you talk.
    Coach,
    /// Files a todo for each thing asked for (a bug, a fix, a feature), and with
    /// `Listening::start` starts a session on each.
    Requests,
    /// Does what you wrote (`Listening::prompt`).
    Custom,
    /// Works with you as you talk to it: what you say is yours, as if you'd typed it, told as
    /// you pause rather than every so often, and it's no meeting of yours. A window's Listen…
    /// asks for this one first (asked 2026-12-21); a meeting from your calendar is still Notes.
    Talk,
}

/// A listening as the board lists it, under its session's key.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(optional_fields))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "ListeningGlance"))]
#[serde(rename_all = "camelCase", default)]
pub struct Glance {
    pub id: String,
    pub started_at: i64,
    pub role: Role,
    /// What it hears: the microphone, the Mac's audio, and the apps when it's only some.
    pub mic: bool,
    pub playback: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub apps: Vec<String>,
    /// You're on speakers, as it was heard to be (echo.rs): the microphone hears the others too,
    /// and what of You's repeats Them's is left out of the transcript (`Repeats`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub speakers: bool,
    pub transcript: String,
    pub notes: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub waiting: Option<String>,
    /// The latest thing its session said that wasn't nothing (`says_nothing`), and when: what a
    /// coach wants you to see now.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cue: Option<String>,
    pub cue_at: i64,
    /// It was started ahead of its session (`start_ahead`), which is still on its way: what it's
    /// called until then, its meeting's name. The board lists it under no session's key (an
    /// empty one), since it has none yet, and the windows show it as hearing all the same.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub starting: Option<String>,
    /// The Mac it hears with, by name, when that's another of yours: the one it was asked for at,
    /// where you are (the engine's farear.rs).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub heard_on: Option<String>,
}
