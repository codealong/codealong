//! Starting a session: where each account on a device can start one and on what (`StartOptions`,
//! answering `START_OPTIONS`), what a start asks for (`StartSpec`) and how it went (`Started`), and
//! where a session that isn't running goes on (`ResumeIn`), with the modes each place has for it
//! (`ResumeModes`).

use serde::{Deserialize, Serialize};

use crate::model::{Harness, SessionMode};
use crate::usage::Meter;

/// Where a new session runs.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "kebab-case")]
pub enum Place {
    /// A new terminal window running the account's command.
    Terminal,
    /// Started without anything coming forward: Claude Code's background service (`--bg`), with
    /// no terminal, where `attach` opens one later; for a harness with no background service of
    /// its own, a terminal opened behind your windows.
    Background,
    /// The Claude app's new-session page, with the folder and prompt filled in.
    ClaudeApp,
    /// A new thread in the Codex app, with the folder and prompt filled in.
    CodexApp,
    /// In Codealong itself, through the account's Agent Client Protocol adapter (acp.rs).
    Codealong,
}

impl Place {
    pub const ALL: [Place; 5] = [Place::Terminal, Place::Background, Place::ClaudeApp, Place::CodexApp, Place::Codealong];

    /// As config.toml and the command line write it.
    pub fn word(self) -> &'static str {
        match self {
            Place::Terminal => "terminal",
            Place::Background => "background",
            Place::ClaudeApp => "claude-app",
            Place::CodexApp => "codex-app",
            Place::Codealong => "codealong",
        }
    }

    pub fn from_word(w: &str) -> Option<Place> {
        Place::ALL.into_iter().find(|p| p.word() == w.trim())
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ModelOption {
    /// What `--model` gets.
    pub id: String,
    pub label: String,
    /// Effort levels this model accepts when narrower than the account's list (Codex's
    /// `models_cache.json` `supported_reasoning_levels`, where only newer models offer `ultra` or
    /// `persistent`). Empty means the account's full effort list applies.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub efforts: Vec<String>,
}

impl ModelOption {
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self { id: id.into(), label: label.into(), efforts: Vec::new() }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PlaceOption {
    pub place: Place,
    /// The app's name, the way buttons say it: Ghostty, Claude app, Codex app.
    pub label: String,
    /// For `Background`: the account's harness has no background service of its own, so the
    /// session starts in a terminal opened behind your windows. False where the Mac runs such a
    /// session in tmux with no tab instead, as Linux does.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub behind: bool,
    /// For `Background`: it goes under the harness's own background service (Claude Code's).
    /// Missing from Macs before 2026-10-23.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub service: bool,
    /// The repos' main checkouts on the device's board that a session started here moves out of
    /// into a worktree of its own before it changes anything (Claude Code's background jobs),
    /// so it can start in one that holds other work without joining it. Missing from Macs
    /// before 2026-11-16, whose sessions start where new work goes as for any other place.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub isolates_in: Vec<String>,
    /// The modes a session that goes on here can be put in (`ResumeIn::mode`). None where it takes
    /// none (an app, a harness Codealong asks for none), and from Macs before 2027-01-01.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub modes: Option<ResumeModes>,
}

/// The modes a session that isn't running can go on in at one place, and the one it goes on in
/// when it's asked for none, which isn't always the one it last ran in.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ResumeModes {
    /// Each with the `id` it's asked for by, in its harness's order.
    pub offered: Vec<SessionMode>,
    /// The ones, by id, that a session that last ran in one goes on in.
    pub kept: Vec<String>,
    /// The one, by id, that any other goes on in. None where nothing says.
    #[cfg_attr(feature = "ts-bindings", ts(optional = nullable))]
    pub otherwise: Option<String>,
}

impl ResumeModes {
    /// The mode a session that last ran in `ran` goes on in when it's asked for none, as the
    /// windows say it too (`start.ts` `goesOnInMode`). A record names a mode with no id where
    /// nothing switches it there, so it goes by the name.
    pub fn goes_on_in(&self, ran: Option<&SessionMode>) -> Option<&SessionMode> {
        let kept = ran.and_then(|ran| self.offered.iter().find(|m| m.label == ran.label && self.kept.contains(&m.id)));
        kept.or_else(|| self.offered.iter().find(|m| Some(&m.id) == self.otherwise.as_ref()))
    }
}

/// An account as the new-session sheet offers it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct StartAccount {
    pub name: String,
    pub harness: Harness,
    /// Where this account can start a session, the usual place first: the one its `start`
    /// setting names, when it has one.
    pub places: Vec<PlaceOption>,
    /// The place its `start` setting names. A start goes there rather than where the last
    /// one went.
    pub chosen: Option<Place>,
    /// Why there's nowhere, when `places` is empty.
    pub unavailable: Option<String>,
    /// The model a session starts on without `--model`: the account's settings.json `model`.
    pub default_model: Option<String>,
    /// The effort level a start without `--effort` resolves to: the account's own `effort`,
    /// else `[harnesses.<harness>] effort`, else the harness's own config (`settings.json`'s
    /// `effortLevel`, `config.toml`'s `model_reasoning_effort`). Missing from Macs before 2026-12-06.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional = nullable))]
    pub default_effort: Option<String>,
    /// Where `default_effort` comes from: `"account"` (`[[accounts]] effort`), `"harness"`
    /// (`[harnesses.<harness>] effort`), or `"native"` (the harness's own config file).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional = nullable))]
    pub default_effort_from: Option<String>,
    /// Kept for peers of older builds that read `preferred` on `StartAccount`.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub preferred: bool,
    /// The models a start on its command line can ask for, as the harness takes them; none when
    /// it takes none, or from a device that lists only Claude Code's (`claude_models`).
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub models: Vec<ModelOption>,
    /// The effort levels a start on its command line can ask for, lowest first.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub efforts: Vec<ModelOption>,
    /// Its command line makes a new worktree for a session when asked.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub worktree: bool,
    /// Codealong itself can make a new worktree for a session on this device when the harness or
    /// place doesn't (`worktree.rs`). Missing from Macs before 2026-11-20.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub codealong_worktree: bool,
    /// Of `places`, where one of its sessions that isn't running can go on (`ResumeIn`), in the
    /// same order. Missing from devices before 2026-10-06, which resume one only in a terminal.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub resumes: Vec<Place>,
    /// Its running sessions that Codealong types into can be switched to another of `models`
    /// (`session-model`); those Codealong runs can be, whatever their harness. Missing from Macs
    /// before 2026-10-06.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub switches_model: bool,
    /// Its running sessions that Codealong types into can be switched to another of `efforts`
    /// (`session-effort`); those Codealong runs can be where their agent offers the level.
    /// Missing from Macs before 2026-10-14.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub switches_effort: bool,
    /// Its harness takes those switches typed while a turn runs, for the turn's next step, where
    /// others wait for the turn to end (`session-model`, `session-effort`). Missing from Macs
    /// before 2026-11-10, which switch a session only between turns.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub switches_mid_turn: bool,
    /// Its sessions that go on in its app (`Way::CodexApp`) can be switched to another of
    /// `models` and `efforts` there, running or not, from their next turn (`session-model`,
    /// `session-effort`). Missing from Macs before 2026-10-17.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub switches_in_app: bool,
    /// Where Auto and routing groups pass over this account for one with more room (1 to 100
    /// percent); None is 90%. Missing from Macs before 2026-10-14.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage_cap: Option<u8>,
    /// The room (percent) below `usage_cap` that Auto and routing groups leave for the sessions
    /// already running on it (`[routing] buffer`); None is 5. Missing from Macs before 2026-10-19.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub buffer: Option<u8>,
}

/// A model group from `[[routing.groups]]` that starts and reviews can pick in place of one
/// account.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct RoutingGroup {
    pub name: String,
    pub strategy: String,
    pub members: Vec<GroupMember>,
    /// Whom a start on it goes on now: the account it picks first, then the one it would without
    /// that one, and so on, each account once (`start/groups.rs` `note_picks`). None when none of
    /// its accounts can start a session. Missing from devices before 2027-01-02, whose first picks
    /// are asked for apart (`ask_picks`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub picks: Vec<AutoPick>,
}

/// Why Auto or a routing group starts the account it does: its weekly limit resets soonest, so its
/// room is the first to be lost (`reset`); its burn rate to its reset leads (`pace`); it has the
/// most room (`room`); or it's its turn, or there are no numbers to go by (`first`).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "kebab-case")]
pub enum AutoReason {
    Reset,
    Pace,
    Room,
    #[default]
    First,
}

/// An account Auto or a routing group would start, on what and why.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct AutoPick {
    pub account: String,
    pub reason: AutoReason,
    /// The reset it goes by, for `reset` and `pace`.
    pub resets_at: Option<i64>,
    /// The model to ask for: the group member's, else the one to fall back to where the account's
    /// own is nearly used up (`spent`). None for the account's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The effort level the group member names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// The limit of the account's own model that's nearly used up, where no member names a model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spent: Option<Meter>,
    /// It isn't of the harness Auto prefers, whose accounts are all out of room or can't start.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub fallback: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct GroupMember {
    pub account: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub model: String,
    /// The effort level its sessions start at; empty for the account's own. Missing from Macs
    /// before 2026-10-19.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub effort: String,
}

/// Where a session that isn't running goes on, and on what: a place its account starts sessions
/// in (`StartAccount::resumes`), with the model and effort where that place takes them, as a
/// start's are (`StartSpec`). None of them is the account's own. And in which of the modes that
/// place offers (`PlaceOption::modes`, by id), none being the one it goes on in by itself: asked
/// only of a device that says it takes one (`proto::RESUME_MODE`), since an older one would go on
/// without a word in another.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ResumeIn {
    pub place: Place,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional = nullable))]
    pub mode: Option<String>,
}

impl Default for ResumeIn {
    /// A new terminal, on the account's own model: how a session went on before there was a choice.
    fn default() -> ResumeIn {
        ResumeIn { place: Place::Terminal, model: None, effort: None, mode: None }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct StartOptions {
    /// In config order.
    pub accounts: Vec<StartAccount>,
    /// Folders the Codex app has as projects. A thread started anywhere else adds one.
    pub codex_projects: Vec<String>,
    /// The models a Claude Code start in the terminal can ask for.
    pub claude_models: Vec<ModelOption>,
    /// The effort levels a Claude Code start can ask for, as `--effort` takes them. Missing from
    /// devices that don't know `effort` yet, which start on the account's own.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub claude_efforts: Vec<ModelOption>,
    /// Model groups (`[[routing.groups]]` in config.toml) that starts and reviews can pick.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<RoutingGroup>,
    /// The group Auto starts from (`[routing] auto`), when one is set.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub auto_group: String,
    /// The group Auto starts from in a project, by the project's name, over `auto_group` there
    /// (`[[projects]] default`). Missing from devices that don't know it, whose Auto goes by
    /// `auto_group` everywhere.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub project_defaults: std::collections::BTreeMap<String, String>,
    /// Whom Auto starts now where it goes by no group, in the order a group's `picks` are.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub auto_picks: Vec<AutoPick>,
    /// Whom a new review goes to now, for each reviewer the settings name that's Auto or a group.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub reviewers: Vec<ReviewerPick>,
}

/// Whom Auto or a routing group has review a PR now (`StartOptions::reviewers`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct ReviewerPick {
    /// The group the settings name; empty for Auto.
    pub group: String,
    /// The model they name with it; empty for none.
    pub model: String,
    /// The project whose own group Auto goes by there; empty for the rest.
    #[serde(skip_serializing_if = "String::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub project: String,
    /// The account it picks; empty where none of a project's own group can review now.
    pub account: String,
}

/// What the sheet asks for.
#[derive(Serialize, Deserialize, Clone, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct StartSpec {
    pub lane_id: String,
    pub account: String,
    pub place: Place,
    #[serde(default)]
    pub prompt: String,
    /// `--model` for a terminal start; None starts on the account's default.
    #[serde(default)]
    pub model: Option<String>,
    /// `--effort` for a Claude Code start; None starts on the account's own (settings.json's
    /// `effortLevel`, or the model's).
    #[serde(default)]
    pub effort: Option<String>,
    /// A terminal start in a new worktree Claude Code makes (`--worktree`). The apps have
    /// their own worktree choice on their new-session pages.
    #[serde(default)]
    pub worktree: bool,
    /// The todos this session is for, which it's linked to once it starts: one, or several
    /// started together on one prompt. Older windows and commands send one as `todo`.
    #[serde(default, alias = "todo", deserialize_with = "one_or_more")]
    pub todos: Vec<String>,
    /// The session that asked for it, by key: `codealong start` run by an agent. The new session
    /// is marked as started by it (`Session::origin`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// It's a helper of `from` (`codealong start --helper`): it works for that session's agent,
    /// not for you (`Session::helper`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub helper: bool,
    /// A helper whose `from` is told when its turn ends or it waits on its user
    /// (`codealong start --helper --report`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub report: bool,
    /// Kept apart from your other sessions, as the ones it starts are with it
    /// (`Session::incognito`). What a session in an incognito group starts is in it without
    /// saying so.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub incognito: bool,
    /// `auto` or the routing group a window had pick `account` (`RoutingGroup::picks`), so the
    /// start can see the account may still take it (`start/groups.rs` `ensure_may_take`). None for
    /// an account picked by name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picked_by: Option<String>,
}

/// A list of todo ids, or the one id (or null) that `todo` held.
fn one_or_more<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Ids {
        One(String),
        More(Vec<String>),
    }
    Ok(match Option::<Ids>::deserialize(d)? {
        None => Vec::new(),
        Some(Ids::One(id)) => vec![id],
        Some(Ids::More(ids)) => ids,
    })
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Started {
    /// The new session's key when Codealong chose its ID, so the board can select it as soon
    /// as it shows.
    pub key: Option<String>,
    /// What to do next, when the app is waiting on you.
    pub message: Option<String>,
}
