//! A terminal of Codealong's own as the board lists it: codealong-terminals runs them.

use serde::Serialize;

/// A terminal as the board lists it.
#[derive(Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(optional_fields))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "TerminalGlance"))]
#[serde(rename_all = "camelCase")]
pub struct Glance {
    pub id: String,
    /// The session it's for.
    pub session: String,
    /// The title its program set (OSC 0 or 2), if any.
    pub title: String,
    /// The shell's name (`zsh`), or a command's first word.
    pub shell: String,
    /// The command it runs, when it was opened for one rather than for a shell.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// Where it started, or where its shell last said it is (OSC 7).
    pub folder: String,
    pub started_at: i64,
    /// Its process hasn't ended.
    pub running: bool,
    /// How its process ended: its status, or 128 and the signal that ended it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exit: Option<i32>,
    /// The program in front, when it isn't the shell itself (`vim`, `npm`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub program: Option<String>,
    /// When its program last rang the bell.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bell_at: Option<i64>,
    /// Its device (`/dev/ttys012`): a session whose process has it runs here.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub tty: String,
    /// The session's own process runs in it: it's where the session lives, opened to start or
    /// resume it in Codealong's terminal (launch/codealong.rs), not a terminal beside it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub hosts: bool,
    /// What its program waits on you to type, as it asks it: the text before the cursor
    /// (`Continue? [y/N]`), once it has gone quiet with nothing under it at work (`Asking`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asks: Option<String>,
    /// Since when it has asked: when its program last printed, or something was typed into it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asks_since: Option<i64>,
    /// A persistent command runner for this session (terminal_runner.rs): reused across Run clicks
    /// and `!` commands so `cd` and shell variables carry across steps.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub runner: bool,
    /// True while a persistent runner is executing a command; false when idle and ready for the
    /// next Run click.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub busy: bool,
    /// When the runner's latest command started, so a drawer showing a reused runner tab knows to
    /// surface it again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_at: Option<i64>,
}
