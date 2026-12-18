//! A meeting in the person's calendar, as the board and the windows show it: the engine's ear.rs
//! reads it through codealong-ear.

use serde::{Deserialize, Serialize};

/// An event in the person's calendar that has a time of day and wasn't called off, as the helper
/// reads it from macOS's own (EventKit): times in milliseconds since 1970.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(optional_fields))]
#[serde(rename_all = "camelCase", default)]
pub struct Meeting {
    /// What its server names it with when it starts, which tells the occurrences of one that
    /// repeats apart, and is the same for its copy in each calendar that has it (meetings.rs
    /// `counted`).
    pub id: String,
    pub title: String,
    pub start: i64,
    pub end: i64,
    /// The calendar it's in, by name, and by the id that stays when it's renamed.
    pub calendar: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub calendar_id: String,
    /// The others in it, by name, or by address where the calendar has no name for them
    /// (`meetings`).
    pub attendees: Vec<String>,
    /// What the person answered in this calendar's copy of it: no, or yes (a maybe too).
    /// Neither while they haven't.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub declined: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub accepted: bool,
    /// The link to its call, found in its link, its place or its notes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    /// For one that repeats, what its occurrences share.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub series: Option<String>,
    /// Not from the calendar: one you had Codealong listen to as it began (meetings.rs `now`),
    /// which has when it started and no end to go by.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub unplanned: bool,
}
